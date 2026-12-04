# w2 notes: renderviews.py and drawviews.py (crate `renders`)

Result: game suite, `--only renderviews.,drawviews.,cli/renderviews,cli/drawviews`: 103/103 (attempt 2 in w2-attempts.tsv; attempt 1
failed only the drawviews case's leftover temp file, see "Interrupt"). Clippy `-D warnings` clean, 7 unit tests, about 2,300 lines.
Run with `RCT_SCREENSAVER_ROOT=/home/user/openrct2-screensaver`. Nothing forbidden was opened.

## Design (rewrite/renders/src)
- `geometry` the three projections; `contact` overlay, route_overlay, total_frame, track_label, event_label, park_info, views_key;
  `playlist` `PlaylistPark` (typed read of a playlist's park, keeps the raw views for the places that print values as the file holds them);
  `sheet` file_hash, saved_rotation, the render command, `Reuse`, `run` (index.html, renders.json); `render_cli` the command line.
- `plan` `ContentBox`, `Plan`, `render_plan`, `park_box`; `screen` `default_screen` (a small configparser emulation: strict, lower-case keys,
  continuation lines, DEFAULT); `drawn` `DrawnView` and `clean_view`; `state` `DrawPark`, `PageState`, `page_state`;
  `store` `Store` (views file, `.bak.json`); `renders` `Renders` (per-file locks, background warm-up); `server` the HTTP server; `draw` the command line.
- Views are `routes::View` (typed); `pipeline`'s `scale_views`, `zoom_offset`, `load_edits`, `save_edits`, `pinned`, `build`, `Assets` are used as is.
  The contact sheet's page CSS/JS/legend are extracted verbatim from the Python's string constants into `src/assets/` (they are output text).

## Quirks kept
- `to_screen` of the sheet uses a true half (float), the drawing page's a floor division; Python `round` is half-even (`round_to` formats with the
  exact decimal expansion, then parses back); `min`/`max` with NaN keep the first argument as Python does; negative park numbers index from the end in POST.
- Caption values (`%s` of x, y, z, zoom) come from the raw JSON (`1` vs `1.0`); `views_key` hashes the raw views with sorted keys and `ensure_ascii`.
- Float sums (`parkTime` fallback, moving seconds) use `spots::exact::ExactSum`.
- `--park` filter keeps the original park index in file names; failed renders are listed with their command in the sheet.
- 400 replies carry the Python's message for missing parameters (`'park'`), unknown park (`no park 9`), the outside-the-map message (with `%g`).

## Interrupt
Ctrl+C: `ctrlc` handler (SIGINT only) stops starting renders, waits for a render under way to finish writing (up to 5 s), skips its rename (so the
`.tmp.png` stays, which is what the interrupted Python leaves: a daemon thread dies between the game's exit and `os.replace`), and exits 0.
Without the wait, the case saw a missing or empty temp file because the orphaned game process had not written yet.

## Decisions made alone
- Dependencies beyond the list: `ctrlc` 3 (safe SIGINT handler; no unsafe allowed and no libc) and `sha1` (allowed), `serde` derive.
- Times in index.html are UTC (std has no local time zone; the check runs with TZ=UTC and the clock is substituted).
- `--size` parse failure and a missing `--openrct2`/playlist exit with a message (status 1/2); usage text for a required positional shows `[playlist]`
  (the shared argparse emulation has no required positional), only visible with `-h`, which has no case.
- HTTP replies are HTTP/1.1 with `Connection: close`; unsupported methods get 501. `/` serves `tools/drawviews.html` from the project root.
- `default_screen` leaves out the Windows desktop-size branch (mode 2); on other systems the Python also gives no size there.
- The library takes typed arguments; the driver converts tagged values (`page_state` takes `DrawPark` list, the playlist's screen and the timing value).

## For a later worker
`renders::sheet::run(&Request, &mut dyn Write) -> Result<i32>`, `renders::draw::run(args, out, err) -> i32` (serves until interrupted),
`renders::render_cli::run`, `renders::plan::{render_plan, park_box, ContentBox}`, `renders::drawn::clean_view`, `renders::state::page_state`,
`renders::store::Store`, `renders::contact::*`. Project root comes from `parkdata::root::project_root`.
