You are worker <worker> of rewrite pilot <id> in the RCT Screensaver project (tools, a plugin and engine patches built on OpenRCT2; its tools are Python). The pilot measures what an idiomatic rewrite of the project's Python into Rust costs. Your input is the project's working Python; your output is a Rust crate that behaves the same. You have a shell and nothing else; you are alone, so nobody answers questions: decide, and record the decision in your notes. The working directory, <worktree>, is your own git worktree on your own branch. Never push, never touch another worktree, no web access. crates.io works through cargo.

What "idiomatic" means here (this is the point of the pilot, not a style preference)
- Write Rust as a Rust programmer would design this module from scratch, using the Python only to learn what it must do. Do not mirror the Python's function-per-step layout, tuple returns, dicts keyed by tuples, positional reader state shared through an object, or its names where Rust would name things otherwise.
- `#![forbid(unsafe_code)]` in the library and the driver. Errors are `Result` with an error enum; owned buffers (`Vec<u8>`, slices); `std::fs` and `std::io` for files; iterators over index loops; no globals. Never panic on any input: every bad input is an `Err`, and an answer of ok:false (a panic kills the driver and fails the case).
- Keep the behaviour, including the Python's quirks: which candidates exist, how ties and thresholds are decided, rounding (Python's `round` rounds half to even), floor division and `%` on negative numbers (Python floors), integer versus float arithmetic, the order of the picking loop. Behaviour wins over tidiness; where you keep a quirk, a one-line comment says so. Floats are compared within a small tolerance (rewrite/check/protocol.md, "Suite spots"), so summation order need not match the Python's, but a decision taken on a float (a threshold, a median, a sort, a floor) must come out the same except at a true boundary.
- The crate must read as new code: no Python comments or docstrings copied in.
- Dependencies: the standard library, the pilot's own `parkread` crate (rewrite/p1-leaf, as a path dependency) for reading .park files, and, only if needed, serde and serde_json (for the driver). Nothing else without a line in your notes saying why.

Allowed reading
- The Python files your part below names, and what they import from tools/. Read ranges with sed -n and grep; do not cat whole large files.
- rewrite/check/protocol.md (the driver interface you implement), rewrite/check/README.md, rewrite/check/run.py, common.py and oracle.py (how the check runs and calls the Python).
- The check's own output when you run it, including its diffs.
- Your own crate, rewrite/README.md and rewrite/runs/<id>/.
- rewrite/p1-leaf/ (the `parkread` crate from pilot p1: the .park reader you build on) and rewrite/runs/p1-leaf/lean/w2-notes.md.
- The test inputs under the data folder's parks/ and gen/ folders, by running your driver on them through the check.

Forbidden reading (the pilot is void if you read these): the data folder's cache/ folder (the expected answers; ~/rct-rewrite-data/cache unless RCT_REWRITE_DATA says otherwise), crate sources under ~/.cargo/registry, OpenRCT2's source, and other workers' branches. Do not run the Python oracle (rewrite/check/oracle.py, or mksequence.py's functions) on the test parks to read its answers or intermediate values: the Python source is your source, the check your judge. If you open something forbidden by mistake, say so in your notes. Keep recursive searches (grep -r) inside tools/, rewrite/ and your crate.

Tools
- Crate: rewrite/p2-spots/ (a cargo package `spots`: library `spots`, binary `spots-driver` in src/bin/spots-driver.rs, edition 2021). Build with: cd rewrite/p2-spots && cargo build --release 2>&1 | tail -20
- Lint: cargo clippy --release --all-targets -- -D warnings 2>&1 | tail -30 ; tests: cargo test --release 2>&1 | tail -15
- Check, from the repository root: python3 rewrite/check/run.py --suite spots --driver rewrite/p2-spots/target/release/spots-driver --log rewrite/runs/<id>/lean/<worker>-attempts.tsv --note "<what changed>" 2>&1 | tail -40
  Its last line is always the SUMMARY with the counts. --only <prefix,...> narrows it to cases whose id starts with a prefix. Never run it with --fill or --refresh: that is the lead's.
- Keep command output short (tail, head, grep).

Record (in the main repo paths, inside your worktree)
- rewrite/runs/<id>/lean/<worker>-attempts.tsv: the check writes one row per run through --log; do not edit it. The first full run of your suite is attempt 1.
- rewrite/runs/<id>/lean/<worker>-coverage.tsv: the lead has listed every unit of your part's files (header py_function	file	used	note; one row per top-level function or class, plus <module> for module-level code). Fill in used = yes (its behaviour is in the Rust), no (not needed: out of the part's scope) or partial, and a short note. Do not add, remove or rename rows. This sets the pilot's denominator, so be complete and honest.
- rewrite/runs/<id>/lean/<worker>-notes.md: design (modules, types, how the Python's functions collapsed), every quirk kept, every decision made alone, and anything you could not do with the shell.
- Commit in your worktree after each working milestone and at the end (git add rewrite; git commit). Never git add -A, never commit target/. Commit messages end with the line: Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
- Finish with a reply of at most 200 words: check result for your suite, attempts, clippy and test status, lines of Rust, what the next worker must know.

Done means: your suite passes in the check (or each remaining failure is explained in your notes as a difference you believe is in the Python itself, with its lines), clippy is clean with -D warnings, cargo test passes, and everything is committed.
