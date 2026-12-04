# Run p1-leaf: the zstd decoder and the .park reader in Rust

Run 4 December 2026 in a cloud thread, following `HANDOVER.md`. Two lean workers (Claude Sonnet 5.5,
`claude -p` with the shell only, signed in through `RCT_WORKER_OAUTH_TOKEN`), one after the other, each in
its own worktree; the lead reviewed and merged each branch.

## Outcome

Both workers finished on their first full check run, with nothing left to explain.

| Worker | Part | Check | Attempts | Turns | Wall time | Rust (code lines) | Clippy / tests |
| --- | --- | --- | --- | --- | --- | --- | --- |
| w1 | `tools/unzstd.py` → `parkread::zstd` | zstd 100/100 | 1 | 13 | 5 min 10 s | 749 | clean / 6 pass |
| w2 | `tools/parkinfo.py` (binary path) → `parkread::park` + driver | park 252/252, zstd 100/100 | 1 | 30 | 10 min 6 s | 1,667 (with the driver and tests) | clean / 11 pass |

Lead's review: both suites re-run from the merged worktrees (same counts), clippy `-D warnings` and
`cargo test` re-run, no `unsafe` beyond `forbid`, dependencies as allowed (w2 added `flate2`, used for raw
deflate only, and `serde`). Each worker's shell commands were scanned for forbidden reading (the cache
folder, `~/.cargo/registry`, `zstandard`, site-packages, OpenRCT2's source, the other worker's worktree):
none. The oracle filled the park cache with the project's own decoder (no `zstandard` and no `zstd` program
in the system Python's reach), so the park suite's zstd bodies were judged against `unzstd.decode` too.

Differences from the Python that the check holds no case for (from the notes): w1 turns four inputs on which
the Python hangs or runs out of memory into errors (a block header past the end, which is the excluded case
`z/bad-cut00`; a Huffman table over 24 bits; over 256 FSE-coded weights; an RLE offset code over 32). w2's
`pluginStorage` length follows `json.dumps`'s rules through its own small JSON reader, which the parks
exercise only lightly; on a PC with `zstandard` installed `parkinfo` would decode zstd bodies with the
library, so malformed zstd bodies could answer differently there. Gzip behaviours w2 checked against
Python 3.13 by hand: several members, zero padding after a member skipped, other trailing bytes an error,
a bad CRC an error (`lean/w2-notes.md`).

## Cost

Priced by `tools/score.py` from the workers' transcripts (`usage-w1.json`, `usage-w2.json`; list prices in
`tools/prices.json`). Lines are code lines of Python per `tools/pysize.py`, joined to each worker's coverage
list by `tools/coverage_size.py` (`coverage-lines-w1.json`, `-w2.json`): low = units marked yes, high = yes +
partial. No unit was unmatched or missing.

| Worker | Tokens | Cost | Python lines (low / high) | Per 1,000 lines (low size / high size) |
| --- | --- | --- | --- | --- |
| w1 | 469,033 | $0.58 | 342 / 378 | $1.71 / $1.54 |
| w2 | 1,848,473 | $1.21 | 442 / 497 | $2.75 / $2.44 |
| Workers | 2,317,506 | $1.80 | 784 / 875 | $2.29 / $2.06 |

The reported `total_cost_usd` of each `claude -p` run agrees with the transcript price ($0.584, $1.215).
w2's park file has 716 code lines in all; 219 are out of scope (the write side, download and naming helpers,
the CLI) and marked no.

Lead: see "Lead's share" below, metered after the final commit with `tools/lead_usage.py` from this
thread's session history.

## Caveats: these are lower bounds for a whole rewrite

- Leaf modules only: byte-level decoding with an exact oracle, a closed input format, and no floats. The
  scoring stages (view picking, fills, routes) are larger, float-heavy and compared within a tolerance; they
  will cost more per line.
- The briefs were written by a lead that had already read the code, the check was built beforehand (by the
  setup thread, whose cost is not in this run), and the coverage lists were pre-filled.
- One run per worker: no variance measured. Sonnet 5.5 only.
- The lead's share counts only this thread, not the earlier set-up thread.

## Lead's share

Metered with `tools/lead_usage.py` from this thread's session history (three pages of assistant events,
06:43 to 07:15 UTC, read after the run's commit; `usage-lead.json`): 41 API messages, 5,800,472 tokens,
**$2.52** (Claude Opus 5.5). That covers copying the parks, filling and verifying the caches, the sign-in
test, launching, scoring, reviewing and merging both workers, and writing this note; the few messages that
pushed the branch and opened the PR came after the read and are not in it.

| | Cost | Per 1,000 lines (low size / high size) |
| --- | --- | --- |
| Workers | $1.80 | $2.29 / $2.06 |
| Lead | $2.52 | $3.22 / $2.88 |
| Run | $4.32 | $5.51 / $4.94 |

The lead is 58% of the run. Caveat: the session history's usage records carry output counts from early in
each message's stream (41 messages show 641 output tokens in all, where the lead wrote several thousand), so
the lead's output is under-counted; at Opus's $20 per million output tokens, 20,000 missing tokens would add
about $0.40. Cache reads (5.6M tokens, $1.13) and cache writes ($1.38) are the bulk and are counted in full.
