"""Call suite `gen` (batch B): the view generator's later stages in tools/mksequence.py (after the scoring stage of
pilot p2) and tools/districts.py. Scenarios: builds of the 21 test parks under option variants; each stage's
cases carry the Python's own input, so a port's stages are judged one at a time.

Large park data is passed by reference ({"__ref__": name}, protocol.md "Call suites"); the case's `refs` member
says how to rebuild it (see REFS below)."""
import json, os, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]

STAGES = ["spot_views", "spot_holds", "tower_views", "district_views", "grid_views", "spot_zoom", "companion_views",
          "cue_text", "is_cut", "place_cuts", "place_shows", "pan_tolerance", "plan_pan", "pan_pairs", "stretch_pans",
          "pan_speeds", "convex_hull", "box_hull", "outside_share", "track_parts", "track_run", "ride_pans",
          "route_cost", "in_route", "route_stops", "route_legs", "circuit_order", "path_fill", "pan_length",
          "nudge_pans", "bead_views", "pan_timing", "park_duration", "route_metrics", "screen_point",
          "screen_extent", "fit_zoom", "overview_zoom", "outside_content"]
DISTRICTS = ["above_water", "built_tops", "distance", "snap", "spot_points", "tower_points", "animation_points",
             "gaussian_blur", "basins", "merge_basins", "districts_of"]
TARGETS = ["mksequence." + s for s in STAGES] + ["districts." + s for s in DISTRICTS]
MAX_PER_FN = 400
MAX_PER_BUCKET = 2  # per variant and park

# Variants: each a build of the 21 parks with these [views] options over the playlist's.
VARIANTS = {
    "d": {},
    "static": {"motion": "static"},
    "picks": {"route": "picks", "circuit_reverse": True},
    "random": {"route": "random"},
    "var": {"circuit_variants": 3, "circuit_reverse": True, "variant_margin": 0.2},
    "auto": {"pan": "auto", "ride_pans": 2, "ride_status": "any"},
    "rides": {"only": "rides", "ride_pans": 2},
    "nodist": {"districts": False, "tower_views": 0, "nudge": 0.5, "bead_seconds": 4},
    "grid": {"method": "grid", "count": 5, "route": "picks"},
    "events": {"events": False, "pan_changes": "start", "inertia": True, "return_pan": False},
    "win": {"screen": [1280, 720], "window": [1280, 720], "park_cap": 60, "route_speed": 0.9, "pan": 0.4},
}

REFS = """counts, surface, heights: parkinfo.visible_element_counts of the park's chunk 0x30 (its 2nd, 3rd and 4th
values), heights after still_track (refs.still_track: the activity it was given, when present) and
large_scenery_once (refs.large_scenery: true); water: parkinfo.water_heights; rasters: frame_rasters(heights,
surface, water, map size, refs.pool_opts); trackRides, trackRidesAll, trackPieces, largeScenery, vehicles, rides:
parkinfo's track_rides(r), track_rides(r, invisible=True), track_pieces, large_scenery_pieces, parse_vehicles,
parse_rides. refs.park is {"file", "member"}: the .park file or the zip and its member."""


def scenarios(rec):
    sys.path.insert(0, str(ROOT / "tools"))
    import parkinfo, mksequence, tomllib, tomlwrite
    # Context hooks: name the park data that stages receive, so cases carry a reference instead of megabytes.
    ctx = {}

    def hook(mod, name, after):
        orig = getattr(mod, name)

        def wrapped(*a, **kw):
            r = orig(*a, **kw)
            after(r, *a, **kw)
            return r
        setattr(mod, name, wrapped)
        return orig

    keep = []  # the named values stay alive while named, so their ids are not reused

    def name(obj, label):
        rec._refs[id(obj)] = label
        keep.append(obj)

    def on_counts(r, *a, **kw):
        _, counts, surface, heights = r
        name(counts, "counts"), name(surface, "surface"), name(heights, "heights")
    hook(parkinfo, "visible_element_counts", on_counts)
    hook(parkinfo, "water_heights", lambda r, *a, **kw: name(r, "water"))
    hook(parkinfo, "track_rides", lambda r, rd, invisible=False: name(r, "trackRidesAll" if invisible else "trackRides"))
    hook(parkinfo, "track_pieces", lambda r, *a: name(r, "trackPieces"))
    hook(parkinfo, "large_scenery_pieces", lambda r, *a: name(r, "largeScenery"))
    hook(parkinfo, "parse_vehicles", lambda r, *a: name(r, "vehicles"))
    hook(parkinfo, "parse_rides", lambda r, *a: name(r, "rides"))
    hook(mksequence, "still_track", lambda r, h, t, v, activity: rec.context.__setitem__("still_track", activity))
    hook(mksequence, "large_scenery_once", lambda r, *a: rec.context.__setitem__("large_scenery", True))

    def on_pool(r, counts, heights, surface, opts, water=None, map_wh=None):
        if r and r.get("rasters"):
            name(r["rasters"], "rasters")
            rec.context["pool_opts"] = rec.norm(__import__("tagged").encode(opts))
    hook(mksequence, "spot_pool", on_pool)
    orig_resolve = mksequence.resolve_park

    def resolve(entry, index, base_dir, *a, **kw):
        rec.bucket = (rec.variant, index)
        rec._refs = {}
        keep.clear()
        rec.context = {"park": {"file": os.path.abspath(os.path.join(base_dir, entry["file"])), "member": entry.get("member")}}
        return orig_resolve(entry, index, base_dir, *a, **kw)
    mksequence.resolve_park = resolve

    base = (rec.data / "playlists" / "all.toml").read_text(encoding="utf-8")
    for tag, opts in VARIANTS.items():
        data = tomllib.loads(base)
        data["views"] = dict(opts)
        p = rec.data / "playlists" / f"gen-{tag}.toml"
        p.write_text(tomlwrite.dumps(data), encoding="utf-8")
        print(f"  variant {tag}", file=sys.stderr)
        rec.variant = tag
        mksequence.build(str(p), str(rec.root / "out" / tag), use_live=False, use_edits=False)


_cache = {}


def resolve_ref(name, req, made):
    """The Python's own rebuild of a value passed by reference (calldriver.py; a port does the same in Rust)."""
    sys.path.insert(0, str(ROOT / "tools"))
    import parkinfo, mksequence, tagged
    refs = req.get("refs") or {}
    park = refs["park"]
    key = (park["file"], park.get("member"), json.dumps(refs.get("still_track")), bool(refs.get("large_scenery")))
    if key not in _cache:
        if len(_cache) > 8:
            _cache.clear()
        member, data = parkinfo.read_park_bytes(park["file"], park.get("member"))
        hdr, chunks, body = parkinfo.load(data)
        rd = lambda cid: parkinfo.chunk_reader(chunks, body, cid)
        _, counts, surface, heights = parkinfo.visible_element_counts(rd(0x30))
        if "still_track" in refs:
            mksequence.still_track(heights, parkinfo.track_rides(rd(0x30)), parkinfo.parse_vehicles(rd(0x31)), refs["still_track"])
        if refs.get("large_scenery"):
            mksequence.large_scenery_once(heights, parkinfo.large_scenery_pieces(rd(0x30)))
        water = parkinfo.water_heights(rd(0x30))
        _cache[key] = {"counts": counts, "surface": surface, "heights": heights, "water": water,
                       "trackRides": parkinfo.track_rides(rd(0x30)), "trackRidesAll": parkinfo.track_rides(rd(0x30), invisible=True),
                       "trackPieces": parkinfo.track_pieces(rd(0x30)), "largeScenery": parkinfo.large_scenery_pieces(rd(0x30)),
                       "vehicles": parkinfo.parse_vehicles(rd(0x31)),
                       "rides": parkinfo.parse_rides(rd(0x32), hdr["target"]) if rd(0x32) else {},
                       "size": mksequence.map_size(rd(0x30))}
    c = _cache[key]
    if name == "rasters":
        k = ("rasters", json.dumps(refs["pool_opts"], sort_keys=True))
        if k not in c:
            c[k] = mksequence.frame_rasters(c["heights"], c["surface"], c["water"], c["size"], tagged.decode(refs["pool_opts"]))
        return c[k]
    return c[name]
