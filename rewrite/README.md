# Rewrite pilot

Measures what an idiomatic rewrite of the project's Python into Rust costs, with the lead/worker method
from SC4D's pilot R1 (the handoff "Rewrite-pilot method", 4 December 2026, in the project files). A lead
session splits the code into modules with a clear input and output, writes a brief per module, and starts
one worker per module: a headless `claude -p` session in its own git worktree with only the shell. The
worker reads the Python, writes a Rust crate plus a driver that speaks `check/protocol.md`, runs the check,
lists which Python units it carried (its coverage list), writes notes, commits and stops. The lead prices the
worker's session from its transcript, sizes the coverage list in lines of Python, divides, reviews and
merges.

## Layout

| Path | What it is |
| --- | --- |
| `tools/lean_rust.py` | Starts one worker as a lean `claude -p` session and waits (from the handoff; paths unchanged). |
| `tools/score.py` | Prices sessions from Claude Code transcripts (`~/.claude/projects`), per model. |
| `tools/lead_usage.py` | Prices the lead from its session history, where its transcript is not in the container. |
| `tools/prices.json` | List prices, checked 2026-12-04 against platform.claude.com's pricing page. |
| `tools/pysize.py` | The size unit: code lines per top-level function or class (blank, comment and docstring lines left out). |
| `tools/coverage_size.py` | Joins a worker's coverage list to `pysize.py`: lines by yes / partial / no. |
| `check/` | The check: protocol, oracle, runner, generated inputs (`check/README.md`). |
| `runs/<run>/` | One run: briefs (`lean/`), the workers' attempts, coverage and notes, usage and the run note. |
| `<run>/` | The run's Rust crate (`p1-leaf/`: package `parkread`; `p2-spots/`: package `spots`, the view generator's scoring stage). |
| `estimate.md` | The full-rewrite cost estimate from both runs. |

## Differences from SC4D's setup

- Input: our own working Python, so the whole source is there (SC4D's C++ still borrowed constants and
  functions from the original game).
- Oracle: the Python itself, through `check/oracle.py`. Expected answers are cached outside the repository
  with the test parks (`~/rct-rewrite-data`); hidden material is that cache only.
- Unit: lines of Python replaced, counted by `tools/pysize.py`. The worker's coverage list is pre-filled with
  `pysize.py`'s unit names, so the join needs no hand pass (SC4D's lesson 5).
- Check runs are logged by the check itself (`run.py --log`), with a time per run (lesson 4), and the
  runner's last line is always a SUMMARY (lesson 2).
- Floats: none in the leaf modules' logic (one division by 100, compared by value). A later scoring stage
  would be compared within a small relative tolerance, a different pick counting as a pass when the two
  candidates' scores are within it (owner, 2026-12-04: the heuristics are serviceable, not tuned).

## Running a worker

    git worktree add -b p1-leaf-w1 ../wt-p1-leaf-w1 HEAD
    python3 rewrite/tools/lean_rust.py p1-leaf w1 --worktree ../wt-p1-leaf-w1 --dry-run
    date -u -Iseconds > rewrite/runs/p1-leaf/start-w1.txt
    python3 rewrite/tools/lean_rust.py p1-leaf w1 --worktree ../wt-p1-leaf-w1
    date -u -Iseconds > rewrite/runs/p1-leaf/end-w1.txt
    python3 rewrite/tools/score.py --since "$(cat rewrite/runs/p1-leaf/start-w1.txt)" \
        --prices rewrite/tools/prices.json --session "$(cat rewrite/runs/p1-leaf/lean/w1.session)" \
        --out rewrite/runs/p1-leaf/usage-w1.json
    python3 rewrite/tools/coverage_size.py rewrite/runs/p1-leaf/lean/w1-coverage.tsv --out rewrite/runs/p1-leaf/coverage-lines.json

Worker sign-in: cloud threads started from 4 December 2026 hold no sign-in a child process can inherit
(a child fails with "no usable OAuth, WIF, or API key"), so the launcher signs each worker in with a
long-lived token: `claude setup-token` on the owner's PC, saved in the project's cloud environment as
`RCT_WORKER_OAUTH_TOKEN` (not a `CLAUDE_CODE_` name, which sessions do not receive). `worker_env()` in
`tools/lean_rust.py` maps it to `CLAUDE_CODE_OAUTH_TOKEN` and drops the host markers (SC4D's workaround,
4 December 2026). Only threads started after the variable is saved get it; check with
`[ -n "$RCT_WORKER_OAUTH_TOKEN" ] && echo set`, never print it. Without it, `lean_rust.py` passes the
environment through, which works where `claude` is signed in (a PC terminal). An API key on promotional
credits does not work: those credits refuse requests that identify as Claude Code (tested 4 December 2026).

Score each worker before the machine that ran it goes away: transcripts live only in its `~/.claude/projects`.
