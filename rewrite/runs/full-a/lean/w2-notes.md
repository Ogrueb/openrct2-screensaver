# w2 notes: user folder, live files, profiles, companions, NE catalogue, park download/naming

Result: data suite 1649/1649 (all of `--only`), attempt 1 and again after the clippy refactor; park suite 252/252 still;
clippy `-D warnings` clean for parkdata and parkread; 7 unit tests in parkdata/tests/units.rs.

## Design (crate `parkdata`)
- `userdata`, `livefile`, `profiles`, `companions`, `nedesigns`, `parkinfo/{archive,container,names,entries}`, plus helpers
  `pytext` (Python string/path rules: `isspace`, `strip`, `splitext`, `normpath`, `abspath`, floor division), `pyjson`
  (`json.dumps`: ensure_ascii, `", "`/`": "`, `indent=n`, float `repr`), `pyval` (truthiness, `int()`, `float()`, `==`,
  `dict.get` on `serde_json::Value`), `root::project_root` (RCT_SCREENSAVER_ROOT, else walk up from the executable to
  `tools/data/nedesigns.json`), `error::Error` (Io/Value/Park/Zip/Toml/Json).
- Profiles, storage data and spots stay `serde_json::Value`/`Map` (open-ended TOML/JSON). Decision: spots are maps, not a struct,
  because key presence matters in the Python (`merge_spots` sets absent keys to null, `levis_spots` sets `z: None`).
  The `Table` alias is a `serde_json::Map` with `preserve_order`; removals use `shift_remove` to keep order.
- `Catalogue` (NE catalogue) is an object passed to the naming functions; the driver builds it once. `companions::Definitions`
  (the Python's module-level SPOTS/SHOWS) is passed explicitly; the driver loads it lazily on first use with `profiles::load(profile_dir, user=true)`.
- Python's module `main`s: `nedesigns::main(args, &Catalogue, &mut dyn Write)` and `parkinfo::main(paths, out)`.
- TOML via the `toml` crate (feature preserve_order), converted to JSON values (datetimes become strings; no case has any).

## Public API a later worker needs
`userdata::{openrct2_dir, home, playlists, parks, clear_build}`; `livefile::{folder, file_name, path, baked_path, read, baked_until,
mark_baked, same_file, for_playlist, summary, list_all}`; `profiles::{load, read_folder, definitions, find, companion_settings, apply,
change_data, slug, new_stem, change, tiles, profile_dir}` (`change` takes `&mut dyn FnMut(&Path, &Table) -> Result<()>`);
`companions::{find, metadata, library, complete, animation_spots(&Definitions, &SpotQuery, report), find_show, build(&Definitions, &[BuildPark], out_dir, debug, host_file), ...}`;
`nedesigns::{Catalogue::{shipped, match_download}, norm, suffixes, entry}`; `parkinfo::{fnv1a, save, parkobj_json, Archive, latest, read_park_bytes,
clean_name .. display_name, park_entry, scan_folder, main}`.

## Changes to parkread (p1-leaf), none alters answers (park suite 252/252)
- `ParkFile::body()` accessor (decompressed body), used by `save`.
- New `park::Ordered<V>` (string-keyed map that serializes in push order). `Report.chunks`, `Report.objects`, `TileStats.by_type`/`invisible`
  and `PluginStorage::Sizes` now use it, and `plugin_json` keeps member order (first appearance, last value), so `parkinfo-cli`'s
  `json.dumps(indent=1)` text has Python's key order (the BTreeMaps had sorted it; the call suite compares dicts so it never showed).

## Quirks kept
- `livefile.read`: `version: true` or `1.0` counts as 1; `for_playlist` converts `saved` with `float()` rules (string numbers work, others raise); `baked_until` swallows every failure to 0.
- `file_name`: slice by code points (100), `lstrip(".")`; `mark_baked` writes via tmp + rename with `json.dump` default text.
- `nedesigns.match`: `strptime("%y%m%d")` regex copied (month/day may take one digit, prefix match then end check), two-digit years 69..99 are 19xx; ties in score give no match; `sorted(..., reverse=True)` stable.
- `slug_parts` split: a `-` is not a separator only when between two `_`. `title_case`, `archive_title` `(?<! )-(?! )` hand-written (no look-around).
- `\w` is `char::is_alphanumeric || '_'`, `str.isspace` set includes U+001C..U+001F (pytext). `\d` stays the regex crate's Unicode digit.
- `merge_spots`/`animation_spots`: `spot.pop("off")` is evaluated even when the override has `off`; `levis_spots` slices `(frames*2)[:count]` with negative-index rule; `Counter.most_common(1)` = first maximum.
- `Archive`: zip entry time = local time, taken as UTC (the check runs with TZ=UTC); folder walk sorts dirs/names and does not follow symlinked dirs; `latest` keeps the first of equal (mtime, size).
- `save`: chunk table re-read in file order (dict semantics for repeated ids), body sorted by offset; gzip level 6 via flate2 (bytes differ from Python's zlib maybe, compared by uncompressed body).
- `companions.metadata`: regexes run on the code as Python does (2000 characters of head); `version` falls back to a `ident = "x"` constant.

## Decisions made alone / not done
- `profiles.change` has no driver case (needs a Python callback); implemented in the library only, untested against Python.
- Integers in companion data are `i64`; floats where Python would do float arithmetic (e.g. a float `speed`, `startZ`) give an Err instead of a float result. No case has them.
- `nedesigns` regexes ignore Python's `$`-before-trailing-newline quirk and non-ASCII digits in `\d{3,5}` ids.
- `parkobj_json` uses serde_json (rejects NaN/Infinity and ints beyond 64 bits that Python's json accepts).
- Added dependencies (all in the allowed list): serde, serde_json, toml, regex, zip, flate2, sha1, unicode-normalization.
- Nothing forbidden was read.
