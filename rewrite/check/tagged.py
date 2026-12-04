"""Tagged JSON: Python values as JSON that keeps the types a port must reproduce (protocol.md "Tagged values").

Plain JSON for None, booleans, ints, finite floats, strings, lists and dicts with string keys. Everything
else is an object with one member whose name starts with "__":

    {"__tuple__": [...]}                 a tuple
    {"__set__": [...]}                   a set or frozenset, items sorted by their JSON text
    {"__dict__": [[k, v], ...]}          a dict with a key that is not a string, in insertion order
    {"__float__": "nan"|"inf"|"-inf"}    a float JSON cannot hold
    {"__bytes__": "<base64>"}            bytes or bytearray (in requests: up to 4096 bytes)
    {"__bytes__": {"path": "..."}}       in requests, longer bytes: read them from the file
    {"__bytes__": {"len": n, "sha256": hex}}   in expected answers: the digest of the bytes' canonical form
                                         (canon: gzip and .park bodies uncompressed, PNG pixels unfiltered)
    {"__array__": {"type": "B", "len": n, "sha256": hex}}  an array.array (digest over its bytes)
    {"__obj__": "<class name>", "fields": {...}}   an instance of a project class: its __dict__ (or slots)
    {"__ref__": "<name>"}                a value the request names instead of carrying (park data: see the suite)
    {"__path__": "..."}                  a pathlib path

Comparison (`same`): tuples as lists, paths as strings; Unix times (1.5e9-2.5e9 s, 1.5e12-2.5e12 ms) within a
week; ints exactly, a float against a number within a relative tolerance (1% by default,
absolute 1e-9 near zero), strings exactly, lists item by item, dicts by the same key set.
"""
import array, base64, hashlib, json, math, pathlib

BYTES_INLINE = 4096


def canon(b):
    """Bytes as they are compared: a gzip stream by its contents (its header holds a time), a .park file by
    its header (less the compressed size and checksum) and its body uncompressed, a PNG by its header,
    palette and unfiltered pixels; anything else as it is."""
    import gzip, struct, zlib
    try:
        if b[:2] == b"\x1f\x8b":
            return b"gzip:" + canon(gzip.decompress(b))
        if b[:4] == b"PARK" and len(b) >= 64:
            magic, target, minv, n, usize, comp, csize = struct.unpack_from("<IIIIQIQ", b, 0)
            body = b[64 + 20 * n:]
            body = gzip.decompress(body) if comp == 1 else body
            return b"park:" + struct.pack("<IIIIQI", magic, target, minv, n, usize, comp) + b[64:64 + 20 * n] + body
        if b[:8] == b"\x89PNG\r\n\x1a\n":
            return b"png:" + png_pixels(b)
    except Exception:
        pass
    return b


def png_pixels(b):
    import struct, zlib
    p, idat, head, extra = 8, b"", None, b""
    while p < len(b):
        n, = struct.unpack_from(">I", b, p)
        kind, data = b[p + 4:p + 8], b[p + 8:p + 8 + n]
        p += 12 + n
        if kind == b"IHDR":
            head = data[:10]
        elif kind == b"IDAT":
            idat += data
        elif kind in (b"PLTE", b"tRNS"):
            extra += kind + data
    w, h, depth, ctype = struct.unpack(">IIBB", head)
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    bpp = max(1, channels * depth // 8)
    stride = (w * channels * depth + 7) // 8
    raw, out, prev = zlib.decompress(idat), bytearray(), bytearray(stride)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            c = prev[i - bpp] if i >= bpp else 0
            up = prev[i]
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + up) & 255
            elif f == 3:
                line[i] = (line[i] + (a + up) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(up - c), abs(a - c), abs(a + up - 2 * c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
        out += line
        prev = line
    return head + extra + bytes(out)


def bytes_digest(b):
    c = canon(bytes(b))
    return {"__bytes__": {"len": len(c), "sha256": hashlib.sha256(c).hexdigest()}}


class Unencodable(Exception):
    pass


def encode(v, refs=None, depth=0, blobs=None):
    """blobs: a function storing bytes and returning a path (inputs: bytes over BYTES_INLINE go there and the
    value is {"__bytes__": {"path": ...}}). Without it (answers), every bytes value is its digest (bytes_digest)."""
    if depth > 200:
        raise Unencodable("too deep")
    if refs and id(v) in refs:
        return {"__ref__": refs[id(v)]}
    if v is None or isinstance(v, (bool, str)):
        return v
    if isinstance(v, int):
        return v
    if isinstance(v, float):
        if math.isnan(v):
            return {"__float__": "nan"}
        if math.isinf(v):
            return {"__float__": "inf" if v > 0 else "-inf"}
        return v
    if isinstance(v, list):
        return [encode(x, refs, depth + 1, blobs) for x in v]
    if isinstance(v, tuple):
        return {"__tuple__": [encode(x, refs, depth + 1, blobs) for x in v]}
    if isinstance(v, (set, frozenset)):
        items = [encode(x, refs, depth + 1, blobs) for x in v]
        return {"__set__": sorted(items, key=lambda x: json.dumps(x, sort_keys=True))}
    if isinstance(v, dict):
        if all(isinstance(k, str) for k in v):
            if any(k.startswith("__") and k.endswith("__") for k in v):
                return {"__dict__": [[k, encode(x, refs, depth + 1, blobs)] for k, x in v.items()]}
            return {k: encode(x, refs, depth + 1, blobs) for k, x in v.items()}
        return {"__dict__": [[encode(k, refs, depth + 1, blobs), encode(x, refs, depth + 1, blobs)] for k, x in v.items()]}
    if isinstance(v, (bytes, bytearray, memoryview)):
        b = bytes(v)
        if blobs is None:
            return bytes_digest(b)
        if len(b) <= BYTES_INLINE:
            return {"__bytes__": base64.b64encode(b).decode()}
        return {"__bytes__": {"path": blobs(b)}}
    if isinstance(v, array.array):
        b = v.tobytes()
        return {"__array__": {"type": v.typecode, "len": len(v), "sha256": hashlib.sha256(b).hexdigest()}}
    if isinstance(v, pathlib.PurePath):
        return {"__path__": str(v)}
    mod = type(v).__module__ or ""
    if mod in ("builtins", "io", "_io") or callable(v):
        raise Unencodable(type(v).__name__)
    fields = getattr(v, "__dict__", None)
    if fields is None and hasattr(type(v), "__slots__"):
        fields = {k: getattr(v, k) for k in type(v).__slots__ if hasattr(v, k)}
    if fields is None:
        raise Unencodable(type(v).__name__)
    return {"__obj__": type(v).__name__, "fields": {k: encode(x, refs, depth + 1, blobs) for k, x in fields.items()
                                                    if not k.startswith("_")}}


def decode(v, ref=None):
    """Back to Python (for the oracle's replay). Digests and objects cannot come back: Unencodable; refs
    come back through ref(name) when given."""
    if isinstance(v, list):
        return [decode(x, ref) for x in v]
    if isinstance(v, dict):
        if len(v) == 1:
            (k, x), = v.items()
            if k == "__tuple__":
                return tuple(decode(i, ref) for i in x)
            if k == "__set__":
                return {decode(i, ref) for i in x}
            if k == "__dict__":
                return {decode(a, ref): decode(b, ref) for a, b in x}
            if k == "__ref__" and ref:
                return ref(x)
            if k == "__float__":
                return float(x)
            if k == "__bytes__" and isinstance(x, str):
                return base64.b64decode(x)
            if k == "__bytes__" and isinstance(x, dict) and "path" in x:
                with open(x["path"], "rb") as f:
                    return f.read()
            if k == "__path__":
                return pathlib.Path(x)
            if k.startswith("__"):
                raise Unencodable(k)
        if "__obj__" in v:
            if v["__obj__"] == "Namespace":
                import argparse
                return argparse.Namespace(**{k: decode(x, ref) for k, x in v["fields"].items()})
            import sys
            for m in list(sys.modules.values()):  # a project class: made again from its fields
                cls = getattr(m, v["__obj__"], None)
                if isinstance(cls, type) and (getattr(m, "__file__", "") or "").replace("\\", "/").find("/tools/") >= 0:
                    obj = cls.__new__(cls)
                    for k, x in v["fields"].items():
                        setattr(obj, k, decode(x, ref))
                    return obj
            raise Unencodable("object")
        return {k: decode(x, ref) for k, x in v.items()}
    return v


TOL = 0.01


def num(x):
    return isinstance(x, (int, float)) and not isinstance(x, bool)


ISO_TIME = __import__("re").compile(r"\d{4}-\d\d-\d\d[T ]\d\d:\d\d(:\d\d(\.\d+)?)?(Z|[+-]\d\d:?\d\d)?")


def is_time(x):
    """Unix times in seconds, milliseconds or nanoseconds (written by the code from the clock, or a file's time):
    compared within a week."""
    return 1.5e9 <= x <= 2.5e9 or 1.5e12 <= x <= 2.5e12 or 1.5e18 <= x <= 2.5e18


def close(e, g, tol=TOL):
    if is_time(e) and is_time(g):
        return abs(e - g) <= 7 * 86400 * (1 if e < 1e11 else 1000 if e < 1e14 else 10 ** 9)
    if isinstance(e, int) and isinstance(g, int):
        return e == g
    if e == g:
        return True
    return abs(e - g) <= max(tol * max(abs(e), abs(g)), 1e-9)


def loose(v):
    """Tuples compare as lists and paths as strings: a port need not tag them in its answers."""
    if isinstance(v, list):
        return [loose(x) for x in v]
    if isinstance(v, dict):
        if len(v) == 1:
            (k, x), = v.items()
            if k == "__tuple__":
                return [loose(i) for i in x]
            if k == "__path__":
                return x
            if k == "__bytes__" and isinstance(x, str):
                return bytes_digest(base64.b64decode(x))
            if k == "__bytes__" and isinstance(x, dict) and "path" in x:
                with open(x["path"], "rb") as f:
                    return bytes_digest(f.read())
            if k == "__set__":
                return {"__set__": [loose(i) for i in x]}
            if k == "__dict__" and isinstance(x, list) and all(isinstance(p, list) and len(p) == 2 for p in x):
                return {"__dict__": [[loose(a), loose(b)] for a, b in x]}
        return {k: loose(x) for k, x in v.items()}
    return v


def same(e, g, path, out, tol=TOL, limit=8):
    """Appends differences (path, expected, got) to out; True when none."""
    n0 = len(out)
    _same(loose(e), loose(g), path, out, tol, limit)
    return len(out) == n0


def _short(v):
    s = json.dumps(v, sort_keys=True)
    return s if len(s) <= 160 else s[:157] + "..."


def _same(e, g, path, out, tol, limit):
    if len(out) >= limit:
        return
    if num(e) and num(g):
        if not close(e, g, tol):
            out.append((path, _short(e), _short(g)))
        return
    if isinstance(e, str) and isinstance(g, str) and e != g and ISO_TIME.fullmatch(e) and ISO_TIME.fullmatch(g):
        import datetime
        a, b = (datetime.datetime.fromisoformat(x.replace("Z", "+00:00")).replace(tzinfo=None) for x in (e, g))
        if abs((a - b).total_seconds()) > 7 * 86400:
            out.append((path, _short(e), _short(g)))
        return
    if isinstance(e, dict) and set(e) == {"__ref__"}:
        return  # park data the case passes by reference: an answer holding it is not compared there
    if isinstance(e, dict) and isinstance(g, dict):
        if set(e) == {"__float__"} or set(g) == {"__float__"}:
            if e != g:
                out.append((path, _short(e), _short(g)))
            return
        if set(e) == {"__set__"} and set(g) == {"__set__"}:
            ex = sorted(e["__set__"], key=lambda x: json.dumps(x, sort_keys=True))
            gx = sorted(g["__set__"], key=lambda x: json.dumps(x, sort_keys=True))
            return _same(ex, gx, path + ".set", out, tol, limit)
        if set(e) == {"__dict__"} and set(g) == {"__dict__"} and all(
                isinstance(p, list) and len(p) == 2 for p in g["__dict__"]):
            if len(e["__dict__"]) != len(g["__dict__"]):
                out.append((path + ".len", len(e["__dict__"]), len(g["__dict__"])))
                return
            gk = {json.dumps(k, sort_keys=True): v for k, v in g["__dict__"]}
            for k, v in e["__dict__"]:
                ks = json.dumps(k, sort_keys=True)
                if ks not in gk:
                    out.append((f"{path}[{ks}]", "present", "missing"))
                else:
                    _same(v, gk[ks], f"{path}[{ks}]", out, tol, limit)
            return
        missing, extra = set(e) - set(g), set(g) - set(e)
        if missing or extra:
            out.append((path + ".keys", "missing " + ",".join(sorted(missing))[:120] if missing else "",
                        "extra " + ",".join(sorted(extra))[:120] if extra else ""))
        for k in e:
            if k in g:
                _same(e[k], g[k], f"{path}.{k}", out, tol, limit)
        return
    if isinstance(e, list) and isinstance(g, list):
        if len(e) != len(g):
            out.append((path + ".len", len(e), len(g)))
        for i, (a, b) in enumerate(zip(e, g)):
            _same(a, b, f"{path}[{i}]", out, tol, limit)
        return
    if type(e) is not type(g) or e != g:
        out.append((path, _short(e), _short(g)))
