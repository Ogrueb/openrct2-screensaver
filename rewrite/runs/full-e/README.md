# Run full-e: batch E of the full rewrite (renders, drawviews, performance tools) and the joined program

Run 4 December 2026. Method as in runs full-a to full-d (call suites).

## The check: suite `game`

`check/suites/game.py`: renderviews, drawviews (its HTTP server driven by requests, stopped with SIGINT), perfreport
and perfrun, against the fake game `check/fixtures/fake-openrct2` (screenshots, a synthetic perf log, a crash on demand).
537 cases. What the suite needed: run folders' time stamps and build hashes written as STAMP and KEY (`SUBS`); the
commit in report.md's machine line as COMMIT; run.json's machine facts and generator.json's `python`/`script` not compared
(`FILE_IGNORE`); drawviews' background renders dropped (`DROP_FILES`: which renders are done when the server stops is a
race). The perfrun baseline case writes `perf/baselines/` into the checkout: delete it after a run.

## Outcome

| Worker | Part | Python lines | Check | Attempts | Rust lines | Cost |
| --- | --- | --- | --- | --- | --- | --- |
| w2 | renderviews, drawviews (crate `renders`) | 826 | 103/103 | 1 | (see crate) | $2.16 |
| w1 | perfreport, perfrun (crate `perftools`) | 1,135 | 431/434, then 437/437 with the suite fixed | 1 | ~3,400 | $4.00 |
| w1 duplicate | a second w1 session started by the lead in error after a lead restart, stopped after a few minutes | | | | | $1.18 |

w1's three failures were the check's, not the port's (a recorded commit hash, generator.json naming the Python); the
suite was fixed and re-recorded, and the Python replayed through it passes too.

## The joined program `rct` and the end-to-end check

Every crate's command line moved into its library (`entry::main_args`); `rewrite/rct` dispatches `rct <tool> <args...>`
for every ported tool (settings.py excepted, by the owner's plan). perfrun runs `rct mksequence` when it is itself `rct`.
Times print in local time through `parkdata::localtime` (chrono), as the Python's `time.localtime` does; they printed in
UTC before.

Suite `e2e` (CLI only, run with `--cli rewrite/target/release/rct`): builds of all 21 test parks under four option sets
(defaults with routes and animations; three variants with reverses, two ride pans, auto pan; static random with the stock
layout; a 1280x720 window without events or profiles), an install into a fresh user folder, a live build of it, the
importer on every example download, and the ride survey. 8/8 through `rct` (44 s) and 8/8 for the Python (9 min 23 s).
Every command-line case of every suite also passes through `rct` (data 14, img 4, pipe 30, game 11).

## Left for the owner's decisions

- Engine patch 0020 wants generator.json to name a Python and `mksequence.py`; the Rust generator names its program.
- `tools/mkshipped.py` ships the Python generator and the embeddable Python in engine builds; CI would build `rct`.
- Removing the Python.
- A real-game test on the owner's PC.
