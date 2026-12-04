# p1-leaf: state at hand-over (2026-12-04)

Built and committed: the launcher (with `worker_env()`), scorer, prices, line sizer, coverage join, the
check (protocol, oracle, runner, generator) and the briefs (`lean/system.md`, `w1.md`, `w2.md`, pre-filled
coverage lists). Not run: no worker. The thread that built this started before `RCT_WORKER_OAUTH_TOKEN` existed.

A new thread runs it:

1. `[ -n "$RCT_WORKER_OAUTH_TOKEN" ] && echo set`. If unset, stop and say so.
2. Data folder (`~/rct-rewrite-data`, outside the repo): copy the test parks from the owner's PC into `parks/`.
   This run used the ten example parks (the `.park` inside each zip of `RCT\ExampleParks`, named
   `<zip stem>__<park file>`; Gardens of Light has two) and eleven from `RCT\MoreParks-library`: canary_mines,
   orbis_-_sky_castle, frontiers_keep, cibo_prefecture, salinity, viracocha, das_schloss_des_gehangten,
   hexenschloss, washington_state_fair, the_melting_orchestra (and the zips' parks give 21 in all).
   Then: `python3 -m venv ~/rct-rewrite-venv && ~/rct-rewrite-venv/bin/pip install zstandard`,
   `~/rct-rewrite-venv/bin/python rewrite/check/gen.py`, `run.py --suite zstd --fill`, `run.py --suite park --fill`,
   put `{"z/bad-cut00": "..."}` (reason in `check/README.md`) into `cache/zstd/excluded.json`, and run the oracle
   against its cache for both suites (`--driver "python3 rewrite/check/oracle.py"`): 100 and 252 cases must pass.
3. One Haiku call through `worker_env()` and the launcher's flags, then w1 per `rewrite/README.md` "Running a
   worker" (worktree, dry run, start/end files, launch, score, coverage join), review, merge; then w2 the same.
4. Run note `README.md` here: outcome, cost per worker and per 1,000 lines (low and high size), the lead's
   share, lower-bound caveats; then a PR.

Lead cost: in a thread of the 4 December shape the lead's model loop runs outside the container, so
`~/.claude/projects` holds no lead transcript and `score.py` sees only the workers (checked in the thread
that built this: the folder had tool results and no transcript). Write `lead_metered: false` into the run's
usage and the run note, or recover the lead's usage from the thread's session history as SC4D's
`lead_usage.py` does (PR 325 there; not ported). Every launcher that starts `claude` needs `worker_env()`.
