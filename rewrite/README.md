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
| `tools/prices.json` | List prices, checked 2026-12-04 against platform.claude.com's pricing page. |
| `tools/pysize.py` | The size unit: code lines per top-level function or class (blank, comment and docstring lines left out). |
| `tools/coverage_size.py` | Joins a worker's coverage list to `pysize.py`: lines by yes / partial / no. |
| `check/` | The check: protocol, oracle, runner, generated inputs (`check/README.md`). |
| `runs/<run>/` | One run: briefs (`lean/`), the workers' attempts, coverage and notes, usage and the run note. |
| `<run>/` | The run's Rust crate (`p1-leaf/`: package `parkread`). |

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

The child `claude -p` needs a credential it can use from the environment (an API key or a signed-in CLI).
In SC4D's cloud container it had one; in this project's cloud container (2026-12-04) it has none ("no usable
OAuth, WIF, or API key"), so workers cannot start there as subprocesses. Score each worker before the machine
that ran it goes away: transcripts live only in its `~/.claude/projects`.
