# w2: frames (tools/mkframe.py)

Result: img suite, `--only mkframe.,cli:mkframe`: 42/42 (all PNGs of the full command line match). Clippy clean, tests pass.

## Design
- `mt.rs`: CPython `random.Random(int)` (init_by_array, 53-bit `random`, `uniform`, `gauss` with cached value).
- `num.rs`: `pymod` (floor mod), `round` (half to even), `fsum` (Neumaier, used for the shading dot products), crop-span helper.
- `noise.rs`: `lattice`, `noise` (ragged/empty grid -> None), `Fractal` (the four octaves, replaces module global OCTAVES), `Periodic` (replaces the `periodic_noise` closure), `slubs`.
- `moulding.rs`: `Style` (table `STYLES`: gold/silver/wood), `Moulding` (height field, carvings, rinceau `Relief` built once in `Moulding::new` for silver, shading). The Python's global `style` became a parameter.
- `pieces.rs`: wood, velvets, Aero colours/corners/frost/gloss, gallery, `Linen`.
- `render.rs`: supersampled `render_with`, `texture`, `mirror`, `cut_frame`. `png.rs`: RGBA 8-bit writer (flate2, filter 0).
- `tool.rs`: `run(&Options, &mut dyn Write)`, `normpath`. `lib.rs`: `Error`, `project_root()`.

## Quirks kept
- `round` half-to-even everywhere (e.g. 12.5 -> 12 for the gallery cut at scale 1.25).
- Velvet generator is created once and shared across the three scales; frost generator is re-seeded per scale.
- Preview PNG is the last style rendered (wood) at scale 4, as in the Python.
- Tie-breaking of `min(sides, key=...)` keeps the first side.
- The closing line prints `[1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4]` and `normpath(out)`.

## Decisions
- `--marble`: Pillow exists in this environment, but Lanczos/gaussian-blur exactness is out of scope; the option is parsed, the output folder is created, then exit 1 with a message. Nothing in the check uses it.
- argparse imitated by hand (abbreviations, `--opt=value`, errors exit 2, `-h` text as Python 3.13 prints it).
- `marble()` (never called by the tool) not ported. `periodic_noise` returns a closure, so the driver has no entry for it (no case exists); `ramp`, `lattice`, `noise`, `fbm`, `_mix`, `aero_colours`, `_slubs` are served.
- Default `--out` is `<root>/plugin/icons`.

## For later workers
`frames::tool::run`, `frames::moulding::{Moulding, STYLES}`, `frames::noise::Fractal`, `frames::mt::Random`, `frames::project_root()`.
