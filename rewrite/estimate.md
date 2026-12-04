# What a full rewrite of the Python into Rust would cost (estimate, 4 December 2026)

From two pilot runs: p1-leaf (`runs/p1-leaf/`: the zstd decoder and the .park reader, exact, check built
beforehand) and p2-spots (`runs/p2-spots/`: the view generator's scoring stage, float-heavy, check built in the
run and metered). List prices, Claude Sonnet 5.5 workers, a Claude Opus 5.5 lead. Sizes are code lines per
`tools/pysize.py` (blank, comment and docstring lines left out).

## Rates measured

| Run | Kind | Worker | Lead (run) | Check building | All-in per 1,000 lines |
| --- | --- | --- | --- | --- | --- |
| p1-leaf (784-875 lines) | exact, binary formats | $1.80 ($0.58 + $1.21) | $2.52 | not metered (earlier thread) | about $5, check excluded |
| p2-spots (361-632, middle 455) | float, heuristics | $1.69 | $0.84 | $2.73 | $8-15, middle $11.6 |

Per 1,000 lines: worker + lead $4.9-5.5 (p1) and $4.0-7.0 (p2); check building $4.3-7.6 (p2).

## What is left

`tools/` holds 11,118 code lines in 25 files (plus 1,670 in `tools/tests/`). Done by the pilots: about 1,300
(unzstd, parkinfo's reading path, the scoring stage). Remaining, grouped by how hard the code is to check:

| Group | Files (code lines) | Lines | Float-heavy | Oracle / check now |
| --- | --- | --- | --- | --- |
| A. Exact data and text | tomlwrite 320, companions 388, profiles 238, parkinfo rest 219, cameralog 210, bundle 195, livefile 72, bakelive 74, nedesigns 71, ridesurvey 95, viewstability 47, mkshipped 45, userdata 37 | 2,000 | no (cameralog a little) | unit tests for tomlwrite, profiles, livefile, bundle, mkshipped; no driver check |
| B. Later generation stages | mksequence: district and tower views, ride pans, circuit order, nudges, beads, pan timing (1,040); districts.py 540 | 1,580 | yes, and chained: each stage reads the last one's output | none; the p2 oracle pattern extends to each stage |
| C. Generator pipeline and live tasks | mksequence: resolve_park, build, install, the live build/import/export/add/new tasks, caching (1,990 + 172 module); importparks 341 | 2,500 | little | unit tests (livebuild, liveparks, parkcache, ...); outputs are file trees and JSON, so a check diffs trees; importparks needs `openrct2 convert` |
| D. Image generators | mkframe 552, mkicons 334, mkmenuicon 154 | 1,040 | yes (drawing) | none; a pixel compare with a tolerance |
| E. Game, server and performance tools | perfreport 487, perfrun 423, renderviews 381, drawviews 276 | 1,570 | perfreport (statistics) | perfreport, perfrun, renderviews have unit tests; perfrun and renderviews need the game (PC only) |
| (F. settings.py) | 1,082 | 1,082 | no | legacy tool to be removed once the park library is in the game: left out below |

## Estimate

Per group: worker + lead at a rate from the closer pilot, times a factor for what the pilots did not have; check
building separately.

| Group | Lines | Worker + lead | Check building | Low | Likely | High |
| --- | --- | --- | --- | --- | --- | --- |
| A exact | 2,000 | $5-7/kL (p1) | $2-5/kL (simple drivers; tests to reuse) | $14 | $20 | $30 |
| B generation | 1,580 | $5-11/kL (p2, × up to 1.5: chained stages, a route optimizer with near-ties) | $5-10/kL | $16 | $25 | $40 |
| C pipeline | 2,500 | $5-8/kL | $4-10/kL (tree diffs, a fake `openrct2`) | $22 | $32 | $50 |
| D images | 1,040 | $5-8/kL | $2-5/kL | $8 | $11 | $16 |
| E game and perf | 1,570 | $5-8/kL | $3-10/kL (PC runs for two of them) | $12 | $18 | $30 |
| Integration: one CLI, the shipped build (`mkshipped`, engine patch 0020 runs the generator), the lead across ~20 workers, re-runs | | | | $10 | $20 | $35 |
| Total (8,700 lines) | | | | **$80** | **$125** | **$200** |
| of which check building | | | | $30 | $50 | $70 |

Adding `settings.py` would add $10-20; porting the 1,670 lines of unit tests as Rust tests rather than replacing them
with checks about $5-10. The finished code so far (pilots included): about $10 ($4.32 p1 + $5.26 p2).

## Main uncertainties

- Check building is the largest unknown: one measurement ($2.73, for a stage with a clean input and output). The
  pipeline and live tasks (C) have file system effects, subprocesses and the game's own executable, where a check
  costs more than the code it checks; the PC-only tools (perfrun, renderviews) need the owner's machine.
- Chained float stages (B): every stage's oracle needs the previous stage's output as input, or the errors compound;
  the circuit order is an optimizer whose near-ties the 1% leeway may not cover. The pilot's stage needed no leeway at
  all once Python's compensated `sum` was copied, which is a good sign for the rest.
- Variance: one run per worker, one model. A worker that loops on a failing case could cost 2-3× its pilot figure.
- The lead's output tokens are under-counted in the session history, and the lead share per worker fell from p1
  ($1.26 a worker) to p2 ($0.84) as the method settled; a long run's coordination overhead is a guess.
- Scope: the plugin (TypeScript) and the engine patches (C++) are not Python and are not counted. Python's
  install-anywhere convenience (the shipped generator with an embedded Python on Windows) would be replaced by a
  binary per platform, which is release work outside these figures.
