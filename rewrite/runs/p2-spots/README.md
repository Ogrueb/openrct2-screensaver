# Run p2-spots: the view generator's scoring stage in Rust

Run 4 December 2026 in a cloud thread, with the p1-leaf method (`rewrite/README.md`). The lead built a new check
suite first, then one lean worker (Claude Sonnet 5.5, `claude -p` with the shell only, signed in through
`RCT_WORKER_OAUTH_TOKEN`) wrote the crate `rewrite/p2-spots` (package `spots`) on top of p1's `parkread`.

## What the stage is

`tools/mksequence.py` from a park's tiles to its picked close-ups, as `resolve_park` runs it for a generated park:
`visible_element_counts`, `still_track` and `large_scenery_once` (when the options ask), `content_bounds`,
`spot_pool` (cells on two grids at every zoom, `cell_layers`, the element weights with the `activity` split and count
cap, the hidden share per angle, the frame rasters and fill, the fill factor relative to the level's best quarter) and
`spot_views` up to its picks and hold scores (budget, spacing, detail weighting `(detail_span·cell/size)²`, zoom turns,
`tie_margin`, culled scores). Not `spot_holds`, `district_views` or `tower_views` (later stages).

## The check (`check/README.md`, `protocol.md` "Suite spots")

231 cases: 21 test parks (as p1's) × 11 option variants covering every branch the stage has. The oracle runs the
Python itself (`op_spots`: the stage's prefix, then `spot_views` with the later stages off and `spot_holds` replaced
to read the hold scores). Comparison (`judge_spots` in `run.py`), per the owner's decision: float results within 1%
relative, candidates matched by spot in any order, a candidate on one side only forgiven at a threshold
(`min_score`, `fill_min`), and a different pick passing as a near-tie when the expected pick led by ≤ 1% and the two
ranks agree within 1%. Checked before the run: the oracle against its own cache 231/231; a mutant serving the cache
back with shuffled candidates and 1e-9 noise passes, one with scores 5% off or a pick dropped fails every case.

## Outcome

| | Check | Attempts | Turns | Wall time | Rust (code lines) | Clippy / tests |
| --- | --- | --- | --- | --- | --- | --- |
| w1 | spots 231/231, park 252/252 still | 3 (209/231, then 231, 231 after cleanup) | 37 | 14 min 31 s | 1,574 | clean / 7 pass |

The first run's 22 failures had one cause, found by the worker: CPython 3.12+ `sum()` of floats is compensated
(Neumaier), so a weighted mean of equal coordinates came out exact in Python and one bit off in Rust, which moved
a frame-fill block boundary (a `floor`). `exact.rs` reproduces Python's sum; every later float stage will need it.
The final run used none of the judge's leeway (0 borderline candidates, 0 near-tie picks; `run.py` now prints the
count), so with Python's summation the Rust lands within float noise of the Python everywhere. Lead's review: both suites re-run from the merged tree (same counts), clippy `-D warnings` and
tests on both crates, `forbid(unsafe_code)`, dependencies `parkread`, `serde`, `serde_json` only; the worker's 36
shell commands scanned for forbidden reading (cache, registry, running the oracle): none. Its changes to `parkread`
are additive (public `Scene`, `track_rides`, `large_scenery_pieces` readers; `w1-notes.md`).

## Cost

Priced at list prices (`tools/prices.json`): the worker by `tools/score.py` from its transcript (agrees with the
run's reported $1.686), the lead by `tools/lead_usage.py` from this thread's session history, split at the
worker's start (07:45:21 UTC).

| Part | Cost | Messages / tokens |
| --- | --- | --- |
| (a) Check building, lead, 07:23-07:45 (incl. copying the parks, the oracle op, the judge, filling 231 cases, mutant tests, the brief) | **$2.73** | 39 / 6.8M |
| (b) Worker w1 | **$1.69** | 35 / 3.25M |
| Lead from the launch to 08:03 (waiting, scoring, review) | $0.84 | 16 / 3.4M |
| Run | **$5.26** | |

Lines (`coverage-lines-w1.json`): low 361 (units marked yes), high 632 (with `spot_views` and `<module>`, both
partial: `<module>` is 172 lines of which the stage uses about 15, `spot_views` 99 of which it carries about 80);
a fair middle is about 455.

| Per 1,000 lines | low size 361 | middle 455 | high size 632 |
| --- | --- | --- | --- |
| Worker | $4.67 | $3.71 | $2.67 |
| Worker + lead run | $7.00 | $5.56 | $4.00 |
| Check building | $7.57 | $6.01 | $4.33 |
| All-in | $14.57 | $11.56 | $8.32 |

Against p1-leaf (workers $2.06-2.29, all-in about $5 per 1,000 lines, check pre-built): the worker costs 1.2-2× per
line, and a check built for the purpose costs about as much as the worker and its lead together.

Caveats: one run, Sonnet 5.5 only; the lead's output tokens are under-counted in the session history (p1-leaf's
note); the lead messages after 08:03 (this note, the full-rewrite estimate, the PR) are not in the figures.
Transcripts: the project files' `rewrite-p2-spots/transcripts/`.
