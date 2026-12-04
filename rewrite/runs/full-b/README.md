# Run full-b: batch B of the full rewrite (the generator's later stages)

Run 4 December 2026. Method as in run full-a (call suites, `check/record.py`), with park data passed by reference.

## The check: suite `gen`

`check/suites/gen.py`: builds of the 21 test parks under 11 option variants (default, static, picks order, random
order, three circuit variants, auto pans with two ride pans, rides only, no districts, the grid method, events off,
a 1280x720 window), every call to the 39 stages of `mksequence.py` after the scoring stage and the 11 functions of
`districts.py` recorded with the Python's own input, at most 2 per stage, variant and park, 400 per stage. Large park
data (element counts, heights, water, track pieces, vehicles, rides, the frame rasters) is not stored in the cases:
it is passed as `{"__ref__": name}` and the request's `refs` says how to rebuild it from the park file (`REFS`,
`resolve_ref`). 8,280 cases, 600 MB, 19 minutes to record. Before the workers: the Python replayed through the protocol
passed all of them (18 grid cases needed the replay driver to pass a `**kwargs` parameter as keywords).

Fixes on the way: freed objects' ids were reused, so a value could be tagged with a stale reference name (the
recorder now keeps every named value alive); an answer that echoes park data passed by reference is not compared
there; cases are sorted by park, so a driver rebuilds each park once.

## Outcome

| Worker | Part | Python lines | Check | Attempts | Turns | Wall | Rust lines | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| w1 | spot, tower, district and grid views, screen helpers, districts.py (crate `viewgen`) | 775-796 | 1,898/1,898 | 1 (+1 after clippy) | 93 | 32 min | 3,267 | $4.13 |
| w2 | ride pans, circuit order, nudges, beads, pan timing, companion and event views (crate `routes`) | 798 | 6,382/6,382 | 1 | 86 | 32 min | 3,547 | $4.55 |

Both passed on their first full run, with no use of the float leeway visible in the results. Lead's review: both parts
re-run from the merged tree (1,898 and 6,382 pass), the earlier suites still pass (park 252, spots 231), clippy
`-D warnings` on the workspace, 54 tests pass, the workers' shell commands scanned (nothing forbidden: w1 read the
check's record.py and tagged.py, which are allowed). One conflict at the merge: both made a private module of `spots`
public. Not checked by a case: `cue_text` (no call in the builds; written from the source) and the `districts` tool's
command line (w1 ran it by hand: sane output, PNGs decode).

Notes for later batches (from the workers): `rctcall::Call` has no `refs` member, so both drivers have their own
request loop; CPython's set iteration order decides ties in the watershed, so `viewgen` emulates the set table.

Workers $8.69 for about 1,590 lines: $5.47 per 1,000 lines (the estimate's $5-11, at its low end).
