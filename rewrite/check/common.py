"""Shared by the check's scripts: where the data lives and which cases exist."""
import os, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PARK_OPS = ("report", "tiles", "tracks", "vehicles", "rides", "objects", "interface")


def data_dir(argv):
    """The data folder: --data DIR, else $RCT_REWRITE_DATA, else ~/rct-rewrite-data. It holds
    private parks and the expected answers, so it must not be inside the repository."""
    if "--data" in argv:
        d = Path(argv[argv.index("--data") + 1])
    else:
        d = Path(os.environ.get("RCT_REWRITE_DATA") or Path.home() / "rct-rewrite-data")
    d = d.expanduser().resolve()
    if d == ROOT or ROOT in d.parents:
        sys.exit(f"the data folder {d} is inside the repository; put it elsewhere (--data or RCT_REWRITE_DATA)")
    return d


def park_files(data):
    return sorted((data / "parks").glob("*.park"))


def cases(data, suite):
    """[(case id, request)] for a suite, in a fixed order. Request paths are absolute."""
    out = []
    if suite == "zstd":
        for f in sorted((data / "gen" / "zstd").glob("*.zst")):
            out.append((f"z/{f.stem}", {"op": "decompress", "path": str(f)}))
    elif suite == "park":
        files = [("p", f) for f in park_files(data)] + [("v", f) for f in sorted((data / "gen" / "park").glob("*.park"))]
        for tag, f in files:
            for op in PARK_OPS:
                out.append((f"{tag}/{op}/{f.stem}", {"op": op, "path": str(f), "name": f.name}))
    else:
        sys.exit(f"unknown suite {suite!r} (zstd or park)")
    return out
