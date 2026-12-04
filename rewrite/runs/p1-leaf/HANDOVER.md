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
`~/.claude/projects` holds no lead transcript and `score.py` sees only the workers. Meter the lead with
`rewrite/tools/lead_usage.py`: page through the thread's own session history (the session-history tool,
`list_events` on this thread's session with kinds ["assistant"], limit 100, `before_id` back to the run's
start), save each page as JSON (or copy each message's id, time, model and usage counts into a TSV), then
`python3 rewrite/tools/lead_usage.py --prices rewrite/tools/prices.json --since <start> --out
rewrite/runs/p1-leaf/usage-lead.json <pages>`. Do it last, after the final commit, and say so in the note.
Tested on this thread's own events (two messages priced to the cent as by hand). Every launcher that starts
`claude` needs `worker_env()`.
