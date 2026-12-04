# Run full-a: batch A of the full rewrite (data and text modules)

Run 4 December 2026, the first batch of the full rewrite (`rewrite/estimate.md`, group A less the four tools that
need the generator: bakelive, bundle, ridesurvey, viewstability, and mkshipped, which go with batch C). Method as in
the pilots (`rewrite/README.md`), with a new kind of check built first.

## The check: call suites

Writing a driver protocol per module (the pilots' way) does not scale to 8,700 lines, so the check now records the
Python itself (`check/record.py`, `check/calls.py`, protocol.md "Call suites"): a suite names target functions and
scenarios (the unit tests, a full build of the 21 test parks, generated inputs); every call the scenarios make to a
target is a case, its arguments and answer stored as tagged JSON; functions that touch files run in a scratch folder
whose files are part of the case. Command-line cases run the tool in a fresh folder and compare its output and files.
A port answers through `rewrite/rctcall` (the driver loop and tagged values, written by the lead).

Suite `data`: 1,854 cases (75 functions, 14 command lines), 2 minutes to record. Checked before the workers: the Python
replayed through the protocol (`check/calldriver.py`, `check/pycli.py`) passes 1,854/1,854; a mutant answering with
numbers 5% off, strings changed and lists cut fails every case whose answer holds any of those.

## Outcome

| Worker | Part | Python lines | Check | Attempts | Turns | Wall | Rust lines | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| w1 | tomlwrite, cameralog (crate `textkit`) | 530 | 205/205 | 1 | 16 | 6 min | 1,707 | $0.98 |
| w2 | userdata, livefile, profiles, companions, nedesigns, parkinfo's naming and download half (crate `parkdata`) | 1,025-1,080 | 1,649/1,649 | 1 (+1 after cleanup) | 49 | 18 min | 3,550 | $2.66 |

Both passed on their first full run. Lead's review: both parts re-run from the merged tree (same counts), the park
and spots suites still pass (w2 changed parkread's report to keep the Python's member order), clippy `-D warnings` on
the workspace, 31 tests pass, the workers' shell commands scanned for forbidden reading (none: two listed the cargo
registry's cache folder names while waiting for a download). Not checked: `profiles.change` (takes a callback; batch
C's pipeline cases reach it).

Workers $3.65 for about 1,580 lines: $2.31 per 1,000 lines. The lead's share is metered at the end of the run.
