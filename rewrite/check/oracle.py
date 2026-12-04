#!/usr/bin/env python3
"""The check's oracle: a driver of rewrite/check/protocol.md that answers with the Python tools.

    python3 rewrite/check/oracle.py

zstd frames are decoded with tools/unzstd.py's own decoder (`unzstd.decode`), never a library,
since that is the code being rewritten; .park bodies go through parkinfo.load as the tools
use it (gzip from the standard library, zstd through unzstd.decompress, which falls back to
unzstd.decode where no library is installed).
"""
import contextlib, hashlib, io, json, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import parkinfo, unzstd  # noqa: E402


def sha(b):
    return hashlib.sha256(bytes(b)).hexdigest()


def digest(lines):
    """count and sha256 of the UTF-8 text of `lines`, each ended by a newline."""
    text = "".join(line + "\n" for line in lines).encode("utf-8")
    return {"count": len(lines), "sha256": sha(text)}


def byte_summary(arr):
    return {"sha256": sha(arr), "nonZero": sum(1 for b in arr if b), "sum": sum(arr)}


def op_decompress(req):
    out = unzstd.decode(Path(req["path"]).read_bytes())
    return {"ok": True, "found": True, "size": len(out), "sha256": sha(out)}


def chunk(req, cid):
    data = Path(req["path"]).read_bytes()
    hdr, chunks, body = parkinfo.load(data)
    return hdr, chunks, body, parkinfo.chunk_reader(chunks, body, cid)


def op_report(req):
    data = Path(req["path"]).read_bytes()
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        parkinfo.report(req["name"], data)
    return {"ok": True, "found": True, "report": json.loads(buf.getvalue())}


def op_tiles(req):
    hdr, chunks, body, r = chunk(req, 0x30)
    if r is None:
        return {"ok": True, "found": False}
    start = r.p
    size, counts, surface, heights = parkinfo.visible_element_counts(r)
    water = parkinfo.water_heights(parkinfo.Reader(body, start))
    lines = []
    for (x, y) in sorted(counts, key=lambda t: (t[1], t[0])):
        s, top, els = heights[(x, y)]
        lines.append(f"{x},{y},{counts[(x, y)]},{s},{top}," + ";".join(f"{b}:{c}:{t}" for b, c, t in els))
    return {"ok": True, "found": True, "mapSize": list(size), "elements": digest(lines),
            "surface": byte_summary(surface), "water": byte_summary(water)}


def op_tracks(req):
    hdr, chunks, body, r = chunk(req, 0x30)
    if r is None:
        return {"ok": True, "found": False}
    start = r.p

    def at():
        return parkinfo.Reader(body, start)

    def rows(d):
        return [",".join(str(v) for v in (k + (val if isinstance(val, tuple) else (val,)))) for k, val in sorted(d.items())]
    return {"ok": True, "found": True,
            "trackRides": digest(rows(parkinfo.track_rides(at()))),
            "trackRidesAll": digest(rows(parkinfo.track_rides(at(), invisible=True))),
            "trackPieces": digest(rows(parkinfo.track_pieces(at()))),
            "largeScenery": digest(rows(parkinfo.large_scenery_pieces(at())))}


def op_vehicles(req):
    hdr, chunks, body, r = chunk(req, 0x31)
    if r is None:
        return {"ok": True, "found": False}
    return {"ok": True, "found": True, "vehicles": [list(v) for v in parkinfo.parse_vehicles(r)]}


def op_rides(req):
    hdr, chunks, body, r = chunk(req, 0x32)
    if r is None:
        return {"ok": True, "found": False}
    rides = parkinfo.parse_rides(r, hdr["target"])
    return {"ok": True, "found": True,
            "rides": {str(k): dict(v, overallView=list(v["overallView"])) for k, v in rides.items()}}


def op_objects(req):
    hdr, chunks, body, r = chunk(req, 2)
    if r is None:
        return {"ok": True, "found": False}
    start = r.p
    objs = parkinfo.parse_objects(r)
    spans = parkinfo.objects_spans(parkinfo.Reader(body, start))
    out = {"ok": True, "found": True, "objects": {k: [list(e) for e in v] for k, v in objs.items()},
           "spans": [list(s) for s in spans], "packed": None, "packedSpans": None}
    if 0x80 in chunks:
        out["packed"] = [list(p) for p in parkinfo.parse_packed(parkinfo.chunk_reader(chunks, body, 0x80))]
        out["packedSpans"] = [[i, s, e, len(d), sha(d)] for i, s, e, d in
                              parkinfo.packed_spans(parkinfo.chunk_reader(chunks, body, 0x80))]
    return out


def op_interface(req):
    hdr, chunks, body, r = chunk(req, 0x20)
    if r is None:
        return {"ok": True, "found": False}
    return {"ok": True, "found": True, "interface": parkinfo.parse_interface(r)}


OPS = {"decompress": op_decompress, "report": op_report, "tiles": op_tiles, "tracks": op_tracks,
       "vehicles": op_vehicles, "rides": op_rides, "objects": op_objects, "interface": op_interface}


def answer(req):
    if req.get("op") == "hello":
        return {"ok": True, "protocol": 1, "name": "python oracle"}
    fn = OPS.get(req.get("op"))
    if fn is None:
        return {"ok": False, "found": True, "error": "unsupported"}
    try:
        return fn(req)
    except Exception as e:  # any failure of the Python code is a rejection
        return {"ok": False, "found": True, "error": f"{type(e).__name__}: {e}"}


def main():
    for line in sys.stdin:
        if line.strip():
            sys.stdout.write(json.dumps(answer(json.loads(line)), ensure_ascii=False) + "\n")
            sys.stdout.flush()


if __name__ == "__main__":
    main()
