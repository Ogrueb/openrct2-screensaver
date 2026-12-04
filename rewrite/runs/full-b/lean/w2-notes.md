# w2 notes: the generator's routes and pans (crate `routes`, rewrite/routes)

No forbidden file was read; the Python oracle was not run (only the check). The CLI has no tool: `routes-cli` exits 2.

## Design
- `view::View`: a view is a struct with the members the stages read typed (`x y z`, optional `zoom hold rotation pan`, the flags
  `overview fixed bead`, `ride ride_end`, `animation`, `show`, `cue`, `why`, `panChanges`, `zoomThreshold`, `showAt`) and a flattened
  `extra` table for everything else (`_pool`, `_spot`, `_district`, `_leg`, `_variants`, ...), kept in order and untouched. Only keys the Python sets
  are written (every optional member is skipped when `None`). `zoom` and `hold` are optional because some inputs carry views with only x, y, z
  (a "rides only" build); reading a missing one is an `Err` where Python raises KeyError.
- In-place changes: stages take `&mut [View]`, change the given views like the Python's dicts, and return a new `Vec<View>` where Python returns a new list
  (`ride_pans`, `bead_views`, `circuit_order`, `route_stops`, `pan_timing`, `place_*`). The driver answers with the result and with `args` (views after the call).
  Python compares dicts by value in a few places (`v not in rest`, `out.index(b)`, `kept`): done with `View: PartialEq` on live state.
  `pan_timing` works on indices of the input slice (the Python's `id(v)` dicts become index vectors), as do `route_stops`, `circuit_order`, `ride_pans`.
- `opts::Opts`: serde struct of the ~45 options these stages read (ints truncated like `int()`); `tolerance`, `threshold_or_tolerance`, `fill_screen`, `angle_weight`.
- `geometry`: `screen_point`, `convex_hull`, `box_hull`, `outside_share`, `pan_length`, `Eye`, `ContentBox`.
- `track`: `Tiles` (an insertion-ordered tile map), `track_parts`, `track_run` (the `accept` callback is a `FnMut` closure returning `Result<bool>`).
- `rides`: `ride_pans` (judge, floating/visible tests, the pair views, `why` reports). `parkscene`: `Ordered` dict, `track_data` (the visible
  track's rides and build directions in file order, read from chunk 0x30 like `track_rides`/`track_pieces`), `RideScene`.
- `pans`: `plan_pan`, `pan_pairs` (indices, `Pair`), `stretch_pans`, `pan_speeds`, `pan_timing`, `park_duration`.
- `circuit`: `route_cost`, `route_stops`, `route_legs`, `circuit_order`, `route_metrics` (+ `next_permutation`, walking `itertools.permutations` order).
- `placement`: `path_fill`, `nudge_pans`, `bead_views` (+ `Candidate`, `Levels`).
- `events`: `spot_zoom`, `companion_views`, `cue_text`, `place_cuts`, `place_shows`.
- Driver (`src/bin/routes-driver.rs`, `src/driver/{convert,parks}.rs`): park data from the request's `refs` (`parks::Loaded`: the `spots::scene::Map` with still_track /
  large_scenery applied as refs say, ordered track, vehicles, rides, rasters painted once per park and pool options). Python's `heights`, `surface` and `water` all
  come from the one `Map`; `hidden_tile` is `spots::occlusion::is_hidden`; `frame_fill` is `Rasters::fill`; `frame_void` is `1 - Rasters::fill(land = 1)` (same arithmetic).

## Changes to other crates
- `spots` (p2-spots/src/lib.rs): `mod fill;` and `mod occlusion;` made `pub mod` (two one-word changes). Nothing else.
- Dependency beyond the list: `parkdata` (full-a's crate): `read_park_bytes` (zip members, "latest" choice), the companion functions
  (`animation_spots`, `find_show`, `centre`, `show_action`) and `profiles::definitions`, which `companion_views` is built on. Re-porting those would only duplicate them.
- The driver does not use `rctcall::serve`: `rctcall::Call` has no `refs` member and the park data is rebuilt from it. The driver has its own 40-line loop with the same
  envelope (`hello`, env, `Answer`/`Failure`). Suggestion for the lead: add `refs: Value` to `rctcall::Call` so every gen driver can use `serve`.

## Quirks kept
- float sums are Neumaier (`num::exact_sum`): path lengths, circuit costs, hold totals, route lengths; `round` is half-even (`round_to` through exact decimal formatting,
  `round_int` through `round_ties_even`); `%` and `//` floor.
- `math.hypot`/`dist` of whole numbers is the root of the exact sum of squares (what CPython's extended-precision norm gives); other inputs use libm's.
- Dict orders: track tiles and pieces keep first-insertion order of the file (tile by tile, y-major), so equal-size track parts keep their order in `track_parts`
  and `along` sums the pieces in file order. `failed` reasons keep first-failure order.
- `track_run`: path runs end to start (goal first); pair sort is the reverse tuple sort; `ride_pans` runs are sorted by the whole tuple.
- `pan_speeds` numbers the return pan's `to` with the length of the full list, cut views included.
- `route_stops` drops a fixed animation view that has a cue (it is in no list it returns); `_leg` is popped only from route members unless it returns early.
- `circuit_order`: `rest` and `first` are found by dict equality; `_variants` is stored as a snapshot of the arranged lists (the Python's holds live dicts, including the
  first view itself: a cycle no encoder can send, so no case reaches it).
- `companion_views`: `spot.get("z")` of 0 counts as absent; rotation ties go to the park's own angle; the `view`/`path` branch of a show reads `surface` by the flat index.
- `bead_views`: `level` is found by candidate equality over the levels in order, as `c in levels[lv]`.
- `pan_timing`: unpinned stills include the overview; `views[2:]` of the current list.

## Decisions made alone
- Views missing x, y or a required number of an option are errors. Float x/y/z in a view (never seen) are an error too.
- `stretch_pans` stops with an error after 5 million 100 ms steps (the Python would loop forever on a zero tolerance).
- `cue_text` has no case: written from the source, `%d` truncates, `%.0f` is half-even, `str()` of nested values approximates Python's.
- A `Rasters` per (park, pool options) is cached in the driver; maps are cached for the last four parks.

## For the next worker
Public API: `routes::{View, Opts}`; `routes::geometry::{screen_point, pan_length, convex_hull, box_hull, outside_share, Eye, ContentBox}`; `routes::pans::{plan_pan, pan_pairs,
stretch_pans, pan_speeds, pan_timing, park_duration}`; `routes::circuit::{route_cost, route_legs, route_stops, circuit_order, route_metrics}`;
`routes::rides::ride_pans(&mut views, &RideScene, Option<&ContentBox>, &Opts, Option<&Rasters>)`; `routes::placement::{path_fill, nudge_pans, bead_views}`;
`routes::events::{companion_views, place_cuts, place_shows, spot_zoom, cue_text}`; `routes::parkscene::track_data(&ParkFile)`.
Stages that the Python runs in `resolve_park` order: ride_pans, circuit_order, nudge_pans, bead_views, route_stops, pan_timing, stretch_pans, park_duration.
