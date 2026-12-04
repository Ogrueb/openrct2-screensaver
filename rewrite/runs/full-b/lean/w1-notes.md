# w1 notes: the generator's later stages and districts.py (crate `viewgen`, rewrite/viewgen)

Result: gen suite 1898/1898 for my prefixes (attempt 1: 1898/1898 with the driver only; attempt 2 the same after clippy, tests and the CLI),
spots suite still 231/231, clippy `-D warnings` clean (viewgen and spots), 11 unit tests, about 3,300 lines of Rust.
No forbidden file was read; the Python oracle was not run.

## Design
- `options`: `ViewOptions` (wraps `spots::Options` plus `HoldOptions`, `DistrictViewOptions`, `TowerViewOptions`, `DistrictOptions` with the
  `districts.DEFAULTS` as fallbacks). Stages that need only some options parse only those (`HoldOptions` for `spot_holds`).
- `view`: `View` (typed keys x, y, z, zoom, overview, rotation, hold, fixed, why, `_spot`, `_district`, `_home`, `_tower`) and `Why`
  (`PickWhy`, `TowerWhy`, `OverviewWhy` with `DistrictSummary` and `TowerReport`). Serde reproduces exactly the keys the Python sets; the
  views of a case round-trip through it. `_district` is `Option<Option<i64>>` because a tower view with no close-up near it carries null.
- `generate::spot_views`: `spots::pool::build` + `spots::picks::choose`, views from the picks (`close_view`, rounding the `why` numbers to 3
  places), `spot_holds`, `district_views`, `tower_views`, hold split again. Returns `Generated {views, pool}`; the Python's `views[0]["_pool"]`
  is added by the driver (`pool_to`).
- `holds`, `screen`, `grid`, `district_views`, `tower_views`, `points` (spot/tower/animation points, snap, built tops, above_water),
  `watershed` (blur, basins, merge, districts_of), `pyset` (CPython set order), `draw` (Image, draw, PNG), `cli` (the `districts` tool),
  `source` (park file/zip to `spots::scene::Map`, `project_root` re-export), `json`.
- Python's function-per-step helpers collapsed: `gap`, `distance`, `spaced` live in spots; `angles_of`/`containing`/`district_of` are
  helpers in `district_views`; `find`/`connection` are closures in `districts_of`.

## Changes to other crates (all additive)
- spots: `pub mod exact;` and `pub mod fill;` (were private); `Pool` gained `pub rasters: Option<Rasters>` (the painted map, used by
  tower_views); `Pick` gained `spacing`, `detail`, `turn` (for `why`); `Rasters`/`Raster` derive Debug; `Map::replace_tiles` (above_water) and
  `Map::assume_open_map` (the CLI runs `spot_pool` without water or map size). The spots suite was re-run: 231/231.
- rctcall: untouched. Its `Call` has no `refs` member, which the gen cases need, so `viewgen-driver` has its own request loop (same
  protocol: hello, call, env handling, ok/found/result/args); it still uses `rctcall::tagged`, `Call`, `Answer`, `Failure`. If rctcall
  gains `refs`, the loop can be replaced by `rctcall::serve`.

## Quirks kept
- `sum()` is compensated: `ExactSum` for the kernel total, the hold totals, the group scores, the angle sums of districts.
- CPython `set` iteration order decides ties in the watershed (`max(near, key=peak)` and the order saddles are first met, which reaches the
  `saddles` dict and merge order): `pyset::IntSet` copies the table layout (8 slots, linear probes, perturb, resize at 3/5).
- `round` half-even everywhere; `round(x, n)` via exact decimal formatting (`pyround::round_to`).
- `district_views` errors where Python raises: a zero `seen`/score divisor (ZeroDivisionError), a missing candidate for a home angle when
  the change must be reverted (KeyError/TypeError), a missing `why` or `hold`.
- `merged` in the district summary is always 0 (the Python computes it after the removal; kept as computed).
- Empty dicts are plain `{}` in answers, non-empty ones `{"__dict__": [...]}` (the recorder's rule).
- `tower_ring` out of range: a negative index counts from the end, as in Python.
- `spot_points` runs the picker only (the Python's `spot_views(None, ...)` stops after holds when `counts` is None, whose holds are unused).
- `tower_views` returns null (no towers), false (none added) or true; the first `spot_holds` pass sets the holds before the failure, the
  driver writes the holds that were reached when it raises (as the Python mutates in place).

## Decisions made alone
- The CLI covers `districts <playlist> [-o] [--set] [--renders]`. `--renders` exits 1 with a missing-Pillow message (the Python first
  runs `mksequence.build`, which is another crate's; drawing on renders needs image compositing). Companion animations (the Python's
  `companions` + `companion_views`) are not read: `animation_points` takes them typed, the CLI passes none. There are no CLI cases for
  this tool in the gen suite, so the CLI was only run by hand on the 21-park playlist (output and PNGs sane, PNG decodes with Pillow).
  argparse's usage/help is imitated (help wrapped at 78 columns), errors exit 2.
- `view_defaults()` in `cli.rs` holds only the `VIEW_DEFAULTS` the stages read; unknown keys of the playlist's `[views]` pass through.
- Python's dict order is kept where it reaches output: tiles row-major, labels/peaks/saddles in creation order.
- Options are read like spots does (numbers or numeric strings, `int()` truncates).

## Not possible / not verified
- The CLI against the Python (no cases); PNG pixel-equality of the drawing is unverified (disc/ring edges use `f64::hypot` where Python's
  `math.hypot` may differ in the last bit).
- `outside_content` has no case in the suite; it follows the Python line by line.

## For the next worker (public API)
- `viewgen::generate::spot_views(&Map, &ViewOptions, Option<Pool>) -> Result<Option<Generated>>`; `Generated {views: Vec<View>, pool}`.
- `holds::spot_holds(&mut [Option<f64>], &[f64], &HoldOptions) -> Result<f64>`; `generate::hold_views` does it on `View`s.
- `district_views::district_views(&mut Vec<View>, &Pool, &Map, &ViewOptions)`, `tower_views::tower_views(&mut Vec<View>, &mut Vec<f64>, &Map, Option<&Rasters>, &ViewOptions)`.
- `points::{spot_points, tower_points, built_tops, snap, above_water, animation_points}`; `watershed::{gaussian_blur, basins, merge_basins, districts_of}`.
- `screen::{screen_extent, fit_zoom, overview_zoom, outside_content, screen_point}`; `grid::grid_views`.
- `source::{read_park, load_map, project_root}`; `cli::run(args, out, err) -> exit status`.
