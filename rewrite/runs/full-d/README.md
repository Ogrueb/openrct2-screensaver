# Run full-d: batch D of the full rewrite (image generators)

Run 4 December 2026, in parallel with the check building for batch B. Method as in run full-a (call suites,
`check/record.py`), with an image tolerance added to the check.

## The check: suite `img`

`check/suites/img.py`: the three generators' functions called on generated inputs, and their command lines run in a
fresh folder (every PNG they write compared). PNGs are compared by pixels: same size, colour type and palette, every
channel value within 2, at most 0.05% of them further off (antialiasing rounds float coverage). mkmenuicon writes a
C++ header (`ImageImporter.h` is generated for the case) compared as text. 132 cases; the Python replayed through the
protocol passes all of them.

## Outcome

| Worker | Part | Python lines | Check | Attempts | Wall | Rust lines | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- |
| w1 | mkicons, mkmenuicon (crate `icons`) | 488 | 90/90 | 1 | 4 min | 1,366 | $0.68 |
| w2 | mkframe (crate `frames`) | 525-541 | 42/42 | 1 (+2 after clippy) | 7 min | 1,405 | $0.88 |

Both passed pixel for pixel on their first full run. Lead's review: both re-run from the merged tree, clippy
`-D warnings` on the workspace, tests pass, the workers' shell commands scanned (only `python3 tools/mk*.py --help`,
to copy the help text: allowed). Not ported: mkframe's `--marble` (Pillow's Lanczos resampling and Gaussian blur; no
release path uses it: the frames ship as PNGs); the Rust CLI parses it and exits 1 with a message.

Workers $1.56 for about 1,020 lines: $1.53 per 1,000 lines.
