# w1 notes: the generator's build (`rewrite/pipeline`, package `pipeline`)

Result: pipe suite, the full `--only` of the part, **419/419** on the first full run (attempt 1 in w1-attempts.tsv).
Clippy `-D warnings` clean, `cargo test --release -p pipeline` 15 tests pass. About 5,200 lines of Rust.
Nothing forbidden was opened.

## Running the check

Profiles carry a `path` (`<root>/tools/../parks/<id>.toml`), and the expected answers hold the recording
machine's checkout (`/home/user/openrct2-screensaver`). In another checkout, `mksequence.prepare` (15 cases) differs
only in those `path` strings. I ran the logged run with `RCT_SCREENSAVER_ROOT=/home/user/openrct2-screensaver`
(read only), which makes them equal; run from that checkout, nothing is needed. Without the variable in my worktree
`prepare/000..015` (except 010) fail on `park_profiles.*.path` alone: that is not a behaviour difference.

## Design

Library modules (src/):
- `defaults.rs` VIEW_DEFAULTS as `view_defaults.json` (order kept), `Table` (= `serde_json::Map`), `Layout`, `merged_defaults`, constants.
- `error.rs` `Error::{Value(String), Io}`; every stage's error converts into `Value` with its message.
- `assets.rs` `Assets { catalogue, definitions }`: what the Python keeps as module state (NE catalogue; the profiles' spots/shows, which `companions` loads at import). The driver loads it once at start-up, as the Python does at import.
- `bounds.rs` trimmed_range, content box helpers. `edits.rs` slug, park_key, edits_path, load/save_edits, pinned, apply_live_edits.
- `park.rs` `Park` (the dict `resolve_park` returns, serde with the Python's key names, `data` skipped) and `Variant`.
- `resolve.rs` `resolve_park(entry, index, &Context, out) -> Park` (all of resolve_park: profile match, generated or listed or editor views, ride pans, route, beads/nudges, timing, companion views, settings for the editor).
- `settings.rs` park_settings, settings_changes, event_change, event_facts, park_settings_profiles, write_park_settings, zoom_offset, scale_views.
- `script.rs` `Script`, `write_script`. `playlist.rs` `playlist_data`. `props.rs` generation_values, apply_generation, apply_props, reorder_parks, playlist_name.
- `cache.rs` `ParkCache`, `code_version`, `digest`. `gallery.rs`. `build.rs` prepare, companion_context, changed_parks, build, load_built.
- `survey.rs` (ridesurvey: `survey`, `line`, `parks_of`, `run`), `stability.rs` (viewstability: `same`, `close_ups`, `run`), `build_cli.rs` (the plain-build part of mksequence's `main`: `run`, `report`), `cli.rs` (small argparse emulation: usage, wrapped help, errors with status 2, abbreviations, `--opt=value`, typed values, choices).
- Binaries: `pipeline-driver` (one `dispatch` match on the Python names; conversion of tagged park dicts, libraries, scenes lives there), `pipeline-cli <mksequence|ridesurvey|viewstability> args`.

How the Python collapsed: the dict-with-known-keys park became `Park`; the `ctx` dict of `prepare` became `Prepared` (the driver rebuilds the Python's dict incl. `context`); `build`'s progress callback is `Option<Hear>` (`FnMut(i, n, &Progress)`); mksequence's module globals SPOTS/SHOWS are `Assets.definitions` passed down; viewstability's `resolve_park(..., "plugin")` call builds a `Context` with empty edits, library and profiles.

## Public API for the next worker (install and live tasks)

- `pipeline::build::build(&Assets, &Request, Option<Hear>, &mut dyn Write) -> Result<Built>`; `Request::new(playlist_path, out_dir)` then set `seed, layout, use_edits, overrides, use_profiles, cache_dir, use_live, user_dir, skip_missing`. `Built { name, layout, dir, parks: Vec<Park>, playlist: Option<Value>, title_music, companion_dir, companions: Vec<Written>, source, live: Option<Value> }`. It writes script.txt, the parks, `<name>.result.json`, `.scores.json`, the plugin playlist and companions as the Python does. The Python's `dict` result is rebuilt in the driver (`mksequence.build` arm), `build_cli::report` prints it.
- `build::{prepare, companion_context, changed_parks, load_built}`, `resolve::resolve_park`, `props::*`, `settings::*`, `edits::*`, `gallery::*`, `Assets::load()`.
- `build_cli::run` accepts every option of the Python's parser (usage and help are right) but answers `error: --install ... is not supported by this build of the tool` (status 2) for `--install*`, `--live-*`, `--gallery-details`, `--to`, `--openrct2`, `--force`, `--camera-log`. `--user-dir` is passed to the build (live file lookup) but RCT_SCREENSAVER_HOME is not set from it.
- Project root: `parkdata::root::project_root` (RCT_SCREENSAVER_ROOT, else walk up from the executable).

## Changes to other crates (kept small)

- `p2-spots`: new `jitter.rs` (the Python's score jitter: Mersenne Twister seeded by a string, ported and tested against Python on an input that is not a case), `options.rs`/`pool.rs`/`lib.rs` read `jitter` and `jitter_seed` (used by viewstability), `sha2` added to its Cargo.toml.
- `routes`: `View.x` and `.y` are `f64` (editor views keep fractional camera positions) written back as integers when whole (`coordinate` serializer), `View::tile()`, `Deserialize` derives for the pieces that travel through `Park`. The routes suite still passes (2912/2912) after the change.

## Quirks kept

- Park cache: signature built as the Python does, including the swallowed `context` key (a comment hides it in the Python's source line); `.pkl` file names kept, but the content is JSON, own format (the check drops `*.pkl`, `code.txt`). `names.json` is shared and compared (mtime_ns within a week).
- `code_version` hashes the running executable's bytes (sha1) instead of the Python files; the cache only compares it with itself.
- `companion_context`'s digest is compared by value: reproduces the Python's `json.dumps(sort_keys=True)` including the tuple-keyed spots as `"('companion', 'park')"` strings.
- `--live` summary line: the Python's `... % join or "nothing to change"` binds the `or` to the whole string, so an empty summary prints `applied ()`; kept.
- viewstability: `statistics.mean` of integers is one exact division; `%.0f`/`%.1f` use Rust's exact round-half-even like C; `--runs 0` ends with "mean requires at least one data point" (status 1, as the traceback's exit).
- ridesurvey: `Counter.most_common` order (count descending, first seen first among ties); `int(box["cx"])` truncates toward zero; `seconds` written as `round(t, 1)`; the table line widths use `%-40s`/`%4d` semantics by characters.
- Python 3.13 argparse wording is copied (`-o, --out OUT`), help column = min(longest invocation + 4, 24). Standard error text is not compared by the check, and `-h` has no case: best effort.

## Decisions made alone

- A failing park read in ridesurvey prints `ERROR <message>` with this port's message (the Python's exception text can differ for unreadable parks; no case).
- `mksequence.map_size` has no driver arm (it takes a reader object, no case); the logic is private in resolve.rs.
- Library arguments of `resolve_park` are accepted as the Python's `{name: (label, code, meta)}`; cases only send `{}`/null.
- Dependencies: only the allowed ones (serde, serde_json preserve_order, sha1, sha2) plus the run's crates.

## Could not do / not covered

- No case for: `zoom_offset`, `scale_views`, `changed_parks`, `load_built`, `map_size`, `ridesurvey.line`, `ridesurvey.parks_of`; they are ported and wired (except map_size) from the Python source and by unit tests of their pieces only.
- `--install`, `--live-*`, `--gallery-details`: the next worker's.
