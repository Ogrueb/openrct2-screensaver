# w1 notes: perfreport.py and perfrun.py (crate `perftools`)

Result: suite `game`, `--only perfreport.,perfrun.,cli/perfrun,cli/perfreport`: 431/434 (attempt 1). Clippy `-D warnings` clean,
10 unit tests, about 3400 lines of Rust. The three failures are explained below (a git commit and an installed file, not logic).

A note on the session: a second w1 session ran in this worktree for a few minutes before mine (its transcript is in
`~/.claude/projects`, it was stopped). It overwrote `stats.rs`, `label.rs` and `log.rs` while I was working; I rewrote those three from
my own text and did not use its versions. Nothing else of it is in the tree.

## Design

Library modules, all typed with serde where the Python used dicts:

- `log`: `Frame`, `Sample`, `Event`, `Log` (config kept in order), `parse_log`, `read_log`, `parse_load`, `py_int`, `py_float`.
- `label`: `label_frames(&Log, warmup) -> Vec<Labelled>` (a `Frame` plus `Labels`, serde-flattened to the Python's frame dict),
  `sim_size`. The Python labels the log's own frames in place (and shortens `interval`); the Rust returns labelled copies, and the
  driver hands the labelled frames back as the argument after the call for `label_frames` and `analyse_log` (the check compares it).
- `stats`: `rnd` (viewgen's `round_to`), `pct`, `median`, `mean` (`fmean`), Neumaier `sum` (spots' `exact_sum`), `FrameStats` with
  its ten headline accessors, `worst_frames`, `linear_fit`, `correlation`, `memory_stats`.
- `analysis`: `LogAnalysis`, `Detail` (analysis + repeat/meta/exit), `Report`, `Headline`, `CompareRow`; `analyse_log`, `switches`,
  `find_cells`, `summarise_cell`, `analyse_run`, `compare`, `compare_pairs`, `load_report`.
- `markdown`: `Cell`, `fmt`, `table`, `markdown(&Report, comparison, pairs)`.
- `report_cli::main(args, out, err) -> Result<i32>`: the `perfreport` command line (on `pipeline::cli`'s argparse emulation).
- `suite`: `Suite`, `Cell` (config tables, settings, build, flags, engine, playlist, rest in `extra`), `load_suite`, `merge_cell`,
  `cell_order<T>`, `Num` (a TOML number: seconds, warmup, cooldown print as Python's `str`).
- `ini`: `ini_value`, `patch_ini`. `sandbox`: `link_dir`, `remove_tree`, `make_sandbox`. `run`: `build_key`, `build_playlist`,
  `run_cell`, `machine_info`, `run` (cmd_run). `sample`: `park_size`, `spread`, `park_paths`, `sample`, `baseline`.
  `run_cli::main`: the `perfrun` command line (subcommands by hand).
- `generator`: the one place that finds the generator program: `RCT_GENERATOR` if set, else `livetasks-cli` beside the running
  executable; `generator::mksequence()` is a `Command` with the tool name `mksequence` already as first argument.

Public API for a later worker: `perftools::{report_cli::main, run_cli::main}` (both `(&[String], &mut dyn Write, &mut dyn Write) ->
Result<i32>`; an `Err` is the tool giving up: print it to standard error, exit 1), and the module functions above. Binaries:
`perftools-driver` (the call suite) and `perftools-cli perfreport|perfrun ...`.

## Quirks kept

- `round` half to even, floors, `%.1f` of floats, `%g` for the warm-up in the report's first line, Python `float()`/`int()` text rules in
  perf log lines (underscores, signs, `nan`), `str.split()` on Unicode space for config words, universal newlines when reading a log.
- A load event whose text starts with a stage (`a=1ms`) makes the Python's `text[:start - 1]` drop the last character: kept (`parse_load`).
- A stage like `read=..ms` matches the pattern and `float('..')` raises: `parse_load` and so `analyse_log` return `Err`.
- `compare_pairs` takes `pair[0]`, `pair[1]` of a pair that may be a text (its first two letters): kept in the command line.
- `merge_cell`: `flags` through `list()` (a text becomes its letters); the build options other than `set` and `layout` only enter the hash.
- `ini_value`: bare words only for `[A-Z_]+`; `patch_ini` splits lines as `str.splitlines()` does.
- `sample`: the written TOML does not escape paths or members (as the Python); `spread` with `count == 1` and more items is an error
  (ZeroDivisionError); the `skipped` line shows this reader's error text, not Python's.
- `cell.json`'s `seconds` comes from a one-second polling loop like the Python's, so a fast game reports 1.0.
- `json.dumps(..., sort_keys=True)` for the build key (nested keys sorted, Python float text, `ensure_ascii`), SHA-1, first 8 digits.
- report.json / run.json / cell.json: `json.dump(indent=1)` through `parkdata::pyjson`.

## Decisions made alone

- `suite.seconds`/`warmup`/`cooldown` may be TOML integers or floats (`Num`); `repeats` must be an integer (a float is an error where
  the Python's `range` raises). `engine` and `playlist` of a cell must be a string (or null for the playlist) already when cells are
  merged, where the Python would fail later at use; `name` must be a string when the cell runs.
- `run.json`'s machine facts: the `python` fact is the output of `python3 --version` (else "none"), `platform` is rebuilt as Python
  writes it on Linux (`/proc/sys/kernel/osrelease`, the architecture, `getconf GNU_LIBC_VERSION`), `processor` the architecture,
  `machine` the host name, `commit` from `git rev-parse --short HEAD` in the project root. They matter because `report.md`'s
  "Machine and build" line is compared as text; with these the line is identical to the Python's except for the commit.
- `kill -TERM` (a child process) stands for `Popen.terminate()` since `forbid(unsafe_code)` leaves no `libc::kill`; forced close is
  `Child::kill`. Windows paths (mklink junction, taskkill, PowerShell facts) are ported behind `cfg(windows)` and not compiled or
  run here.
- A negative or non-finite number of seconds in a suite becomes zero time or one year (no panic).
- `pipeline::cli` has one positional only: `perfrun run|sample` use it with a count check, `baseline` takes two words that way;
  their usage lines on a mistake therefore differ slightly from argparse's (standard error is not compared).
- Dependencies beyond the list: `indexmap` (serde) for ordered maps in the report, `livetasks` (its `clock` and `fsutil::copy2`),
  `pipeline` (its `cli` and `text`), `viewgen` (`round_to`), `spots` (`exact_sum`), `sha1`, `regex`.

## Remaining differences (not in the logic)

- `cli/perfrun-run`, `cli/perfrun-crash`, `cli/perfreport-run`: `commit` in run.json (ignored there) and in the `Machine and build`
  line of report.md / the printed report. The expected line holds the commit of the checkout when the cases were recorded
  (`7029667`); my binaries run from this worktree and read its HEAD (the check does not pass `RCT_SCREENSAVER_ROOT` to command lines;
  `project_root` walks up from the executable). It cannot match.
- `cli/perfrun-crash`: the installed `user/screensaver/generator.json` holds the interpreter and script path (`python`: Python's path,
  `script`: `tools/mksequence.py`); `livetasks` writes its own program and tool name there. That file is the generator's, and the game
  suite lists no `FILE_IGNORE` for it.
- `cli/perfrun-baseline` writes `perf/baselines/<suite>.json` under the project root, which for the check is this worktree's (untracked
  `perf/baselines/`, delete it after a run; do not `rm -rf perf`, it holds the tracked suites).

## Not done / not possible with the shell

- Windows branches are unbuilt. `perfrun run` without `--exe` for a non-dry run, a game that times out or needs a forced close, and
  `--engine`/`--baseline` options have no case; ported as read, not exercised.
