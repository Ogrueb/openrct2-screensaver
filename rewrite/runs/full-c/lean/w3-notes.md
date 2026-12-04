# w3 notes: install, live tasks, `main`, bakelive (`rewrite/livetasks`, package `livetasks`)

Result: pipe suite, the part's full `--only`: **331/331** (attempt 1; the check holds 337 cases of those prefixes, six are
left out by the check itself). Clippy `-D warnings` clean, 8 unit tests. About 2,900 lines of Rust.
Run with `RCT_SCREENSAVER_ROOT=/home/user/openrct2-screensaver` (profile paths in answers hold the recording checkout).
Nothing forbidden was opened.

## Design (src/)
- `error.rs` `Error::{Value, Io}`; the other crates' errors convert into it, keeping their text. `message()` is never empty.
- `fsutil.rs` `write_json_atomic` (temp `<name>.<unique>.tmp` beside, rename, retry on PermissionDenied up to `wait`), `copy2`, `copy_tree`,
  `read_utf8`, `read_json`, plugin file / icons folder (from `parkdata::root::project_root`), `tool_program` (the cli path; from the driver it
  is the sibling `livetasks-cli`).
- `clock.rs` now, UTC date formatting. `registry.rs` generator.json, playlists.json, registered playlists, live paths, `check_installable`.
- `store.rs` `read_store`, `update_plugin_store(path, &StoreUpdate, pulled, camera_log, props_pulled)`; `StoreUpdate` (name, playlist,
  source, title_music) replaces the Python's result dict (the cases pass a partial one); `From<&Built>`.
- `edits.rs` pull/merge edits, pull/write props. `install.rs` `install`, `install_companions`, `built_from_result` (a result JSON or
  `load_built`'s object -> `pipeline::build::Built` without parks).
- `task.rs` `Task` (the result file of a bundle task: `note`, `note_with`, `write`, `finish`, `failed`) collapses `task_runner`'s closure pair and
  `task_failed`. `live.rs` `bake_live`, `live_build` (a `Report` holds the pane's states and messages; the build's progress callback updates it).
- `transfer.rs` `user_profile_files`, `live_export`, `live_import`. `parks.rs` `import_downloads`, `objects_notes`, `needs_import`,
  `read_park_list`, `add_one_park`, `live_add`, `draft_name`, `live_new`, `live_new_parks`, `live_copy`. `playlists.rs` entry_file,
  write_playlist_text, add_park_entry, new_playlist_target, forget_old_live. `gallery.rs` `Details`, `gallery_park_details`, `gallery_details`.
- `bakelive.rs` describe, bake, run. `cli.rs` the whole `mksequence` command line (`run(args, out, err) -> status`).
- Binaries: `livetasks-driver` (one `dispatch` match on the Python names), `livetasks-cli <mksequence|bakelive> args`.
- Each task is `fn task(...) -> Result<i32>`: an `Err` out of the function is where the Python raises before its `try`; inside, errors go to
  `Task::failed` / the build report and the status is 1.

## Public API for a later worker
`livetasks::{registry, store, edits, install, live, transfer, parks, playlists, gallery, bakelive, cli}` as listed above; library functions that
print take `&mut dyn Write`. `live::live_build(&Assets, name, user_dir, imported, out) -> Result<i32>`.

## Changes to other crates (one-liners)
- `pipeline::build_cli`: `spec()` public; new `user_dir_help()` (the `--user-dir` help names the real default folder, as the Python does).
- `pipeline::cli`: `Nargs::ZeroOrMore` (bakelive's `playlist` positional).
- `pipeline::resolve::all_track` public. `parkdata::companions::FILE_PREFIX` public.

## Quirks kept
- Python's `a or b` and truthiness: `--live-build ""` etc. count as absent; `registered_playlist` message wording "mksequence.py --install" kept.
- `write_playlists_list` sorts by `name.lower()` (stable); a playlist that is unreadable TOML is listed `missing`, a bad-UTF-8 one raises.
- `live_build`: after an imported build every park state gets a `warnings` member (the Python's `st.get("warnings", 0) - ...`); notes of park
  script restarts come newest-first; failure notes use the first `failed` state's name and key.
- `gallery_details` of an unreadable park carries the error text; a file shorter than the park header gives struct.error's wording.
- `live_import` of a file that is no zip says "File is not a zip file" (mapped from the zip crate's EOCD error).
- `add_park_entry`: the inline `park = [...]` list case rewrites the file with `tomlwrite.dumps` and the old header comment (leading `#` lines).
- The backup step of an import runs inside `imports::bundle::import_bundle`'s callback, which cannot fail; a failure there is raised right after.

## Decisions made alone
- generator.json: `python` = absolute path of `livetasks-cli` (or the sibling of the driver), `script` = `mksequence`.
- Local time (`time.localtime`/`strftime` in objects_notes, describe, import backups) is printed in UTC: the standard library has no zone and
  `chrono` was not added; the check runs with TZ=UTC. Real use in another zone shows UTC.
- Temp file names: `<name>.<pid/nanos/counter>.tmp`; the build's cleanup of `<result>.*.tmp` and `tmp*.tmp` older than a minute is the Python's.
- No driver arms for `task_failed`, `import_downloads`, `objects_notes`, `add_one_park` (they take callables; no cases).
- A non-object `edits` in the store is an error in `pull_edits` (Python: AttributeError); a non-string `folder` in settings.json is ignored.
- Dependencies: only the run's crates plus serde, serde_json.

## Not done / not covered
- Cases for `live_add` 000/002, `live_import` 001 and a few more are among the six the check leaves out; their paths (`openrct2` fake conversions,
  objects notes, `--live-new` with saves) ran through the cli cases that pass (live-add-list, live-new).
- `objects_notes` with files installed in the last day (the `installed` stamp) and `live_new_parks` with failing parks have no case.
