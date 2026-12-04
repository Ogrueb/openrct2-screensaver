# w1 notes: the scoring stage (crate `spots`, rewrite/p2-spots)

Result: spots suite 231/231 (attempt 1: 209/231; attempt 2 passes; attempt 3 re-check after a cleanup), park suite 252/252 still,
clippy -D warnings clean (both crates), 7 unit tests pass. No forbidden file was read; the Python oracle was not run.

## Design
- `scene`: `Map` = built tiles (row-major order, each with its visible `Element`s) plus a 1001-wide slot index, surface and water arrays.
  `Element` carries a `Weight {share, active override}`; `split()` gives `Split {active, still}`. This replaces the Python `Piece(int)`
  subclass, `share`, `activeness` and `split`. `quiet_still_track` / `share_large_scenery` mutate the weights (still_track, large_scenery_once).
  `scene::load` does the chunk reading steps of op_spots in the stage's order.
- `options`: `Options::from_json` turns the request's JSON into typed fields (enums `Rotation`, `TrackActivity`); `angle_bias` is angle_weight.
- `bounds`: content_bounds, trimmed_range, screen_extent, fit_zoom, overview_zoom, fill_screen. `detailed_tiles` is the "2+ elements else all" rule used twice.
- `layers`: cell_layers -> `Vec<Layer>` of `Column`s (tile, still, active, top, weighted bases).
- `occlusion`: covers / hidden_tile as `occupies` / `is_hidden`; no cache (the driver computes each spot's hidden flags once per angle and reuses them for the aim).
- `fill`: `Backdrop` (map_floor), `Rasters` (frame_rasters + frame_fill). The dict of blocks is a dense `Canvas` of `Paint` states with the extent tracked; tables are flat prefix-sum vectors.
- `pool`: spot_pool -> `Pool {bounds, overview, detailed, size, levels: BTreeMap<zoom, Vec<Candidate>>}`; `Aimer` holds the weighted-mean-and-snap rule used for both the spot anchor and the visible aim.
- `picks`: spot_views up to the hold scores: `Spacing::apply` (spaced), `Ranked` (the sort tuple), tie_margin winner, culled scores. `Pick` carries hold_score.
- `report`: serde structs for the answer. `lib::analyze` is the entry; the driver only adds ok/found.
- Python's function-per-step helpers (gap, distance, map_size, share, activeness...) became methods or disappeared into the types above.

## parkread changes (all additive; park suite re-run: 252/252)
tiles.rs: `Stack` and `Spot` made public (Spot gained Hash/Debug), `column_row` public, new `collect_spots` (track_digest now calls it, same output),
new `Scene` + `scene()` (visible stacks, surface, water), `track_rides()`, `large_scenery_pieces()`. mod.rs: exports and `ParkFile::{scene, track_rides, large_scenery_pieces}`.

## Quirks kept
- Python's `sum` is compensated (3.12+): `exact::ExactSum` copies it. Without it 22 cases failed: weighted means of equal coordinates differed in the last bit and a frame-fill block boundary flipped. Used for every float sum in the Python.
- `round` is half-to-even everywhere (cell size, snapping, view positions, overview, zm, budget, fill_screen); `cx`, `cy` rounded to 2 places the same way.
- `levels` keeps a key for every zoom with spots even when no candidate survives; the culled hold share divides by that count (`len(levels)`).
- Dict order: tiles in row-major order, grids in first-seen order (offset 0 grid first), candidates in that order; ranked sort is a full tuple sort, descending (ties: larger zoom, larger index).
- Rotation compare for spacing uses the raw saved rotation (a saved value above 3 never equals a candidate's angle); `keep` returns it raw, `cycle` uses (saved + views so far) % 4, a fixed one `% 4` floored.
- tie_margin: first max of (active, rank) among the near-ties wins; the runner-up for `lead` is then the old first.
- Hidden test uses the layer's own `top`; `own` elements excluded by base-height span only on the spot's tiles.
- Wide-limit applies only when the overview zoom is positive; the overview's zoom is computed for 1920x1080 and rotation 0, the spot grid's screen_steps also for 1080 whatever `screen` is.
- most_common(1) tie in map_floor: the ground height met first wins. Map wider than 1001 reads the flat index (runs into the next row) as Python does.
- still_track: a ride missing from the track map counts as ride -1, which is "moving" only if a moving vehicle has ride -1.

## Decisions made alone
- Python errors (ZeroDivisionError, TypeError on an empty content box, IndexError past the grid, missing chunk 0x31 for track_activity != all) become `SpotsError` -> `ok:false`. Rotation/screen etc. are validated up front, where Python fails only when it reaches the use (e.g. a non-numeric `rotation` string).
- A tile index past 1001*1001 (corrupt file) is an error (Python indexes with it unguarded in places); maps over 4096 tiles wide are refused for the frame raster.
- Options come in already merged; the driver reads numbers or numeric strings, `int()` truncates.
- The no-water / no-map-size fallbacks of spot_pool are not implemented (the stage always passes both). Dependencies: only parkread, serde, serde_json.
- `Canvas` uses conservative fixed bounds; paints outside would be dropped (checked: none occur on the 21 parks).

## Not possible / not verified
Nothing blocked. Corrupt-file behaviour beyond the 21 parks is untested (no oracle for it by rule). Timing: full suite 38 s.
