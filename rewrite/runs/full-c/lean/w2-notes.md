# w2 notes: importparks.py and bundle.py (crate `imports`)

Result: pipe suite, `--only importparks.,bundle.,cli:importparks,cli:bundle`: 179/179 (attempt 1). Clippy `-D warnings` clean, 5 unit tests.

## Design
- `importer` (downloads, naming, import_one, name_parks, playlist text, `run`, `install_loose`), `owners` (installed.json record, loose object
  installation), `convert` (the openrct2 subprocess), `bundle` (export / import_bundle / find_park / safe_member / sha256), `record`
  (typed `Record`, one download's outcome), `paths` (slug, edits_path, default_user_dir, relpath, `walk` = os.walk order), `pretty`
  (`json.dump(indent=1, ensure_ascii=False)` text), `error::Error`.
- The Python's `args` Namespace is `importer::ImportState {openrct2, force, known, owners, claimed, installed}`; the driver converts it
  both ways (answers carry the changed Namespace/owners/records as `args`).
- Records are one flat `Record` with optional members (the Python dict grows as the import proceeds); `objects: Option<Option<_>>`
  keeps the Python's absent / null / list. Owners are `IndexMap<String, Owner>`.
- Library functions that print take `&mut dyn Write`; `run` echoes progress there.
- Small edit to parkread (p1-leaf/src/park/mod.rs): re-exports `read_park_section`, `read_scenario_section`, `read_object_table`,
  `read_packed_objects` (park_facts needs them). No behaviour change.

## Quirks kept
- Echo line: folder clipped to 60 code points and padded to 60 (`%-60s`).
- Parks sorted by (mtime, size) descending, stable; the first that converts wins; `skipped` returns before objects are installed (record keeps `objects: null`).
- `installed_objects` and `find_park` walk in directory-listing order (unsorted), as os.walk does; first identifier wins.
- Loose object with an empty identifier is never recorded as installed, so it is copied again each time.
- `.DAT` id: `rstrip()` over Latin-1 whitespace. Export keeps `dict(e, file=...)` key position; bundle zip is written to `.tmp` and the half-written file stays on a failed export, as with the Python's `with`.
- openrct2 failure text: ANSI codes and C0 controls removed, "N objects missing" counts duplicates, shows unique ids; exit code is negative for a signal.
- A missing/unrunnable openrct2 becomes the warning `[Errno 2] No such file or directory` style text (os error code and message).

## Decisions made alone
- Non-text `id` in a .parkobj is treated as no id (Python would keep the value). A corrupt installed.json whose `files` is not a table of `{id, sources}` is an error (Python fails later, in a similar place), a non-table document falls back to scanning the folder like the Python.
- `indexmap` added (ordered owners; already in the workspace via textkit). `sha2`, `regex`, `zip`, `serde`.
- CLI argument parsing is a small hand-written argparse imitation in imports-cli (prefixes of long options, `--opt=value`, `-oVALUE`, one run of positionals); help text is approximate (argparse wrapping not reproduced). Errors exit 2 (usage) or 1.
- `bundle.created` is UTC "now" (the check runs with TZ=UTC); python uses local time.
- No driver wiring for `run`, `export`, `import_bundle`, `install_loose`, `install_objects` (no cases; they take callables/echo); they are exercised through the CLI cases.
- Nothing forbidden was read.

## API for later workers
`imports::importer::{downloads, download_name, file_slug, gzipped, park_facts, known_hashes, import_one(path, &mut ImportState, user_dir, library, previous, &Catalogue), name_parks, write_playlist, run(&RunOptions, &Catalogue, &mut dyn Write) -> RunResult, install_loose(path, Option<&Path>) -> (new, old paths)}`;
`imports::owners::{load_owners, save_owners, installed_objects, install_objects, object_id}`; `imports::bundle::{export, import_bundle, find_park, safe_member}`;
`imports::paths::{slug, edits_path, default_user_dir, relpath, walk}`.
