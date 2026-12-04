"""Shared by the check's scripts: where the data lives and which cases exist."""
import os, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PARK_OPS = ("report", "tiles", "tracks", "vehicles", "rides", "objects", "interface")

# Suite `spots` (pilot p2): the options each case passes to the scoring stage, over the defaults
# (tools/mksequence.py VIEW_DEFAULTS). Each variant turns on branches the defaults leave off.
SPOT_VARIANTS = {
    "d": {},
    "keep": {"rotation": "keep"},
    "cycle": {"rotation": "cycle"},
    "rot2": {"rotation": 2, "grid_anchor": "map"},
    "vis": {"aim": "visible", "hide_own": True, "hide_weighted": True},
    "map": {"grid_anchor": "map", "falloff": "cell", "tie_margin": 0.05, "aim": "visible"},
    "still": {"track_activity": "moving", "large_scenery": "object"},
    "trk": {"track_activity": 0.5, "large_scenery": "object", "hide_own": True},
    "nofill": {"fill_min": 0, "fill_power": 0},
    "bias": {"angle_weights": [1, 0, 0.5, 1], "zoom_min": -1, "zoom_max": 2, "count": 12, "base_views": 3,
             "activity": 0.7, "count_cap": 0.75, "layer_gap": 0.3, "cell": 24},
    "win": {"screen": [1280, 720], "fill_window": 1.5, "fill_land": 0.5, "cover_share": 0.2, "floor_share": 0.4,
            "water_depth": 8, "min_score": 0.4, "angle_repeat": 0.3, "detail_span": 3, "budget_tiles": 128,
            "wide_limit": 0, "fill_min": 0.3, "fill_power": 1.5},
}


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


SPOT_KEYS = ("count", "cell", "zoom_min", "zoom_max", "base_views", "budget_tiles", "min_score", "count_cap",
             "layer_gap", "detail_span", "activity", "grid_anchor", "tie_margin", "wide_limit", "track_activity",
             "large_scenery", "aim", "screen", "fill_window", "fill_land", "cover_share", "floor_share",
             "water_depth", "fill_min", "fill_power", "hide_own", "hide_weighted", "falloff", "angle_repeat",
             "rotation", "angle_weights")


def spot_options(variant):
    """Every option the scoring stage reads: the generator's defaults with the variant over them."""
    sys.path.insert(0, str(ROOT / "tools"))
    import mksequence
    return {k: variant.get(k, mksequence.VIEW_DEFAULTS[k]) for k in SPOT_KEYS}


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
    elif suite == "spots":
        for f in park_files(data):
            for tag, opts in SPOT_VARIANTS.items():
                out.append((f"s/{tag}/{f.stem}", {"op": "spots", "path": str(f), "options": spot_options(opts)}))
    else:
        sys.exit(f"unknown suite {suite!r} (zstd, park or spots)")
    return out
