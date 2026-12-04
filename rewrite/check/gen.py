#!/usr/bin/env python3
"""Writes the check's generated inputs into <data>/gen, from the real parks in <data>/parks.

    python3 rewrite/check/gen.py [--data DIR]

Needs the `zstandard` package (pip, outside the repository) to make zstd frames; the stdlib does
the rest. Deterministic: the same parks give the same files. Suites:

  gen/zstd/  zstd inputs for the `zstd` suite:
     park-<park>-l<level>.zst   a real park's decompressed body at several levels
     syn-<kind>.zst             synthetic data that drives each block and table type
     bad-<kind>.zst             corrupted frames (truncations, flipped bytes, bad headers)
  gen/park/  .park variants for the `park` suite:
     zstd-<park>.park           a real park rewritten with a zstd body (compression 2)
     raw-<park>.park            the same with an uncompressed body (compression 0)
     norides-<park>.park        the rides and entities chunks dropped from the chunk table
     cut<k>-<park>.park         truncated files; magic.park, garbage.park, empty.park
"""
import gzip, os, random, struct, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import parkinfo  # noqa: E402
from common import data_dir, park_files  # noqa: E402

try:
    import zstandard
except ImportError:
    sys.exit("gen.py needs the zstandard package: python3 -m pip install zstandard (in a venv outside the repository)")


def zc(data, level=3, **kw):
    extra = kw.pop("params", {})
    for k in ("write_checksum", "write_content_size"):
        if k in kw:
            extra[k] = int(kw.pop(k))
    params = zstandard.ZstdCompressionParameters.from_level(level, **extra)
    return zstandard.ZstdCompressor(compression_params=params, **kw).compress(data)


def streamed(data, level, chunk):
    """One frame written in flushed pieces: many blocks, no content size."""
    c = zstandard.ZstdCompressor(level=level, write_content_size=False)
    o = c.compressobj()
    out = b""
    for i in range(0, len(data), chunk):
        out += o.compress(data[i:i + chunk]) + o.flush(zstandard.COMPRESSOBJ_FLUSH_BLOCK)
    return out + o.flush()


def skippable(payload, n=0):
    return struct.pack("<II", 0x184D2A50 + n, len(payload)) + payload


def park_body(path):
    hdr, chunks, body = parkinfo.load(path.read_bytes())
    return body


def rewrite_park(data, comp, keep=None):
    """The park with its body stored with compression `comp` (0 none, 2 zstd), optionally only
    the chunk ids in `keep` listed."""
    hdr, chunks, body = parkinfo.load(data)
    magic, target, minv = struct.unpack_from("<III", data, 0)
    order = [c for c in sorted(chunks, key=lambda c: chunks[c][0]) if keep is None or c in keep]
    table = b"".join(struct.pack("<IQQ", c, *chunks[c]) for c in order)
    packed = {0: lambda b: b, 1: lambda b: gzip.compress(b, 6), 2: lambda b: zc(b, 3)}[comp](body)
    header = struct.pack("<IIIIQIQ", magic, target, minv, len(order), len(body), comp, len(packed))
    header += parkinfo.fnv1a(body) + bytes(64 - len(header) - 8)
    return header + table + packed


def main(argv):
    data = data_dir(argv)
    parks = park_files(data)
    if not parks:
        sys.exit(f"no parks in {data / 'parks'}")
    rng = random.Random(20261204)
    zdir, pdir = data / "gen" / "zstd", data / "gen" / "park"
    zdir.mkdir(parents=True, exist_ok=True)
    pdir.mkdir(parents=True, exist_ok=True)

    def put(folder, name, blob):
        (folder / name).write_bytes(blob)

    by_size = sorted(parks, key=lambda p: p.stat().st_size)
    small = by_size[:6]
    # real bodies: the six smallest parks at four levels, the rest at level 3
    for p in parks:
        body = park_body(p)
        for level in ((-5, 1, 3, 19) if p in small else (3,)):
            put(zdir, f"park-{p.stem}-l{level}.zst", zc(body, level))
    base = park_body(small[0])
    put(zdir, "syn-park-streamed.zst", streamed(base, 6, 70_000))
    put(zdir, "syn-park-checksum.zst", zc(base, 9, write_checksum=True))
    put(zdir, "syn-park-nosize.zst", zc(base, 3, write_content_size=False))
    put(zdir, "syn-park-ldm.zst", zc(base, 19, params={"enable_ldm": True, "window_log": 24}))
    put(zdir, "syn-park-ultra.zst", zc(base, 22))
    put(zdir, "syn-park-smallwindow.zst", zc(base, 12, params={"window_log": 10}))
    text = b"".join(b"line %d of a park report: rides, guests and scenery\n" % i for i in range(4000))
    rand = bytes(rng.getrandbits(8) for _ in range(300_000))
    put(zdir, "syn-empty-frame.zst", zc(b""))
    put(zdir, "syn-one-byte.zst", zc(b"x"))
    put(zdir, "syn-text.zst", zc(text, 3))
    put(zdir, "syn-text-fast.zst", zc(text, -20))
    put(zdir, "syn-zeros.zst", zc(bytes(500_000), 3))
    put(zdir, "syn-random.zst", zc(rand, 3))
    put(zdir, "syn-mixed-streamed.zst", streamed(rand[:50_000] + bytes(90_000) + text + rand[50_000:120_000], 5, 30_000))
    put(zdir, "syn-two-frames.zst", zc(text[:20_000]) + zc(bytes(range(256)) * 200, 7))
    put(zdir, "syn-skippable.zst", skippable(b"note") + zc(text, 3) + skippable(b"", 15) + zc(b"tail"))
    put(zdir, "syn-only-skippable.zst", skippable(b"abc" * 10))
    put(zdir, "syn-empty-input.zst", b"")
    put(zdir, "syn-short-literals.zst", streamed(bytes(rng.choice(b"ab") for _ in range(60_000)), 3, 900))
    # corrupted frames, all from one mid-sized frame
    good = zc(text + rand[:40_000], 3)
    for k in range(20):
        put(zdir, f"bad-cut{k:02d}.zst", good[:max(1, len(good) * k // 20 + rng.randrange(7))])
    for k in range(20):
        b = bytearray(good)
        i = rng.randrange(4, len(b))
        b[i] ^= 1 << rng.randrange(8)
        put(zdir, f"bad-flip{k:02d}.zst", bytes(b))
    put(zdir, "bad-magic.zst", b"\x29" + good[1:])
    put(zdir, "bad-reserved-bit.zst", good[:4] + bytes([good[4] | 8]) + good[5:])
    put(zdir, "bad-dictionary.zst", zc(text, 3, dict_data=zstandard.ZstdCompressionDict(text[:5000], dict_type=zstandard.DICT_TYPE_RAWCONTENT)))
    put(zdir, "bad-trailing-garbage.zst", good + b"junk")

    # .park variants
    for p in small[:3]:
        raw = p.read_bytes()
        put(pdir, f"zstd-{p.stem}.park", rewrite_park(raw, 2))
    put(pdir, f"raw-{small[0].stem}.park", rewrite_park(small[0].read_bytes(), 0))
    first = small[1].read_bytes()
    _, chunks, _ = parkinfo.load(first)
    put(pdir, f"norides-{small[1].stem}.park", rewrite_park(first, 1, keep=set(chunks) - {0x31, 0x32}))
    put(pdir, f"nointerface-{small[1].stem}.park", rewrite_park(first, 1, keep=set(chunks) - {0x20, 0x39, 0x38}))
    for k, at in enumerate((10, 63, 80, 200, len(first) // 2, len(first) - 9)):
        put(pdir, f"cut{k}-{small[1].stem}.park", first[:at])
    put(pdir, "magic.park", b"KRAP" + first[4:])
    put(pdir, "garbage.park", bytes(rng.getrandbits(8) for _ in range(5000)))
    put(pdir, "empty.park", b"")
    print(f"gen.py: {len(list(zdir.iterdir()))} zstd inputs, {len(list(pdir.iterdir()))} park variants in {data / 'gen'}")


if __name__ == "__main__":
    main(sys.argv[1:])
