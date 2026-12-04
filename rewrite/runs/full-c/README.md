# Run full-c: batch C of the full rewrite (the generator's pipeline, live tasks and importer)

Run 4 December 2026. Method as in runs full-a and full-b (call suites). Worker order: w2 (importer and bundles, which
need nothing new) alongside batch B; w1 (the build) once B was merged; w3 (install, live tasks, the whole `mksequence`
command line, bakelive) once w1 and w2 were merged.

## The check: suite `pipe`

`check/suites/pipe.py`: the unit tests, builds of a four-park playlist with and without editor edits, the park cache,
installs into a user folder, every live task the game starts (build, export, import, add, new, new from gallery picks,
gallery details, copy), imports of generated downloads, bundles out and in, ride survey and view stability; plus 30
command-line cases, each in a fresh folder. 942 cases, 5 minutes to record.

What the check needed (in `record.py`/`calls.py`, protocol.md "Call suites"):
- `setup` steps run by the Python make a command-line case's folder (an install before a live build), so a port is
  judged on the last command alone; `pre` steps run on the implementation under test, for state only it reads back.
- The park cache is each implementation's own (pickled in the Python, keyed on its own code): its pickles are neither
  restored nor compared (`DROP_FILES`); its names.json is shared.
- A fake `openrct2` (`check/fixtures/fake-openrct2`) converts "RCT saves" for the importer.
- Zips compared member by member; ISO date-times, nanosecond file times within a week; generator.json's `python` and
  `script` not compared (a port names itself); recording and replay folders at the same depth, so relative paths agree.
- 8 call cases excluded (cache/pipe/excluded.json, each with its reason): 4 read a cache earlier scenario builds wrote,
  4 need a park copy over 1 MB that cases do not carry. The Python replayed through the suite passes the other 934.

## Outcome

| Worker | Part | Python lines | Check | Attempts | Turns | Wall | Rust lines | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| w2 | importparks, bundle (crate `imports`) | 536 | 184/184 | 1 (+1 after clippy) | 35 | 10 min | 2,166 | $1.59 |
| w1 | mksequence from resolve_park to build, ridesurvey, viewstability (crate `pipeline`) | 1,155-1,327 | 419/419 | 1 | 177 | 34 min | 5,206 | $7.24 |
| w3 | install, live tasks, mksequence's command line, bakelive (crate `livetasks`) | 1,109 | 331/331 | 1 (+1 after clippy) | 75 | 17 min | 2,942 | $3.44 |

Every part passed on its first full run. Lead's review: each part re-run from the merged tree (184, 419, 331), the
`mksequence` command-line cases run through `livetasks-cli` as the whole tool (22/22), the gen, spots and park suites
still pass after w1's changes to `spots` (score jitter for viewstability) and `routes` (view x, y as floats), clippy
clean, the workers' shell commands scanned (nothing forbidden).

Left for the integration step: local times print in UTC (bakelive's "saved" times, the contact sheet's clock: no
time-zone dependency was added); generator.json names `livetasks-cli` and `mksequence`, which the engine's patch 0020
does not accept yet (it wants a Python and a `mksequence.py`); `mkshipped.py` (ships the Python generator with the
engine build) is not ported: what it ships changes with the Rust program. Answers hold the main checkout's path
(profile paths), so workers run the check with `RCT_SCREENSAVER_ROOT` set to it.

Workers $12.27 for about 2,890 lines: $4.25 per 1,000 lines.
