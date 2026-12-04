# Driver protocol, version 1

A driver is a program that the check starts once and keeps for the whole run. The check writes one JSON
request per line to its standard input and reads exactly one JSON answer line back for each. Standard
error is ignored. A driver must answer every request, flush after every answer, and never print anything
else on standard output.

This file defines what the answers hold, never how to compute them: the Python code you are rewriting is
the source for that.

## Every answer

- The first request is `{"op": "hello"}`. Answer `{"ok": true, "protocol": 1, "name": "<anything>"}`.
- Every other answer has `ok` (boolean) and `found` (boolean).
  - `ok: true, found: true`: the payload fields named below are present.
  - `ok: true, found: false`: the input does not hold what the operation reads (for example a park with no
    rides chunk). No payload.
  - `ok: false, found: true`: the input is there but the reader rejects it (any error the Python code
    raises: a bad header, a truncated body, a corrupt frame). No payload. An `error` string may say why;
    it is free text and never compared.
- An operation the driver does not implement yet: `{"ok": false, "found": true, "error": "unsupported"}`.
- Requests carry `path`, an absolute path to the input file. Read the file; never write next to it.

## Suite `zstd`

### `decompress`
Request: `{"op": "decompress", "path": "..."}`. Decompress the whole file as `tools/unzstd.py`'s `decode`
does (one or more frames, skippable frames skipped; zero bytes in gives zero bytes out). Payload:

- `size`: the length of the output in bytes.
- `sha256`: the lowercase hex SHA-256 of the output.

## Suite `park`

Requests: `{"op": "<op>", "path": "...", "name": "<file name>"}`. The file is an OpenRCT2 `.park` file,
read as `tools/parkinfo.py`'s `load` does (any compression the header names: 0 none, 1 gzip, 2 zstd). If
`load` would fail, the answer is `ok: false`. "Chunk N" below is the chunk with that id in the chunk table;
when it is missing the answer is `found: false`. Integers are JSON integers; Python tuples are JSON arrays.

### `report`
Payload: `report`, the object `parkinfo.report(name, data)` prints, with `name` the request's `name`,
exactly as `json.dumps(..., default=str)` would give it after parsing back: same members, same values.
`found` is always true. Where `report` stores the string `"parse error: ..."` for the park chunk, only the
prefix `parse error` is compared.

### `tiles` (chunk 0x30)
Payload:

- `mapSize`: `[w, h]` as `visible_element_counts` returns them.
- `elements`: `{"count": n, "sha256": hex}` over the text built from `visible_element_counts`: one line per
  tile that has an entry, ordered by y then x, each `x,y,count,sum,top,` followed by that tile's elements
  as `base:clearance:type` joined with `;`, in the order the elements were stored, each line ended by
  `\n`, the whole text UTF-8. `count` is the number of lines. Example line: `12,40,2,30,24,14:16:1;16:24:3`.
- `surface`: `{"sha256": hex, "nonZero": n, "sum": n}` of the 1001 × 1001 surface byte array
  (`sha256` over its 1,002,001 bytes, `nonZero` the count of nonzero bytes, `sum` the sum of all bytes).
- `water`: the same three values for `water_heights`' byte array.

### `tracks` (chunk 0x30)
Four members, each `{"count": n, "sha256": hex}` over lines of comma-separated decimal integers, one line
per dictionary entry, sorted by the key (x, then y, then base height), each line the key's values followed
by the value's, ended by `\n`:

- `trackRides`: `track_rides(r)`, lines `x,y,z,ride`.
- `trackRidesAll`: `track_rides(r, invisible=True)`, lines `x,y,z,ride`.
- `trackPieces`: `track_pieces(r)`, lines `x,y,z,ride,direction`.
- `largeScenery`: `large_scenery_pieces(r)`, lines `x,y,z,object,piece`.

### `vehicles` (chunk 0x31)
Payload: `vehicles`, `parse_vehicles(r)` as a list of `[x, y, z, ride, velocity, orientation]`, in order.

### `rides` (chunk 0x32)
Payload: `rides`, `parse_rides(r, version)` with `version` the header's target version, as an object keyed
by the ride index in decimal; each ride has the members `parse_rides` sets: `type`, `subtype`, `mode`,
`status`, `flags`, `customName`, `nameNumber`, `stations`, `segmentLength`, `overallView` (`[x, y]`),
`trains`, `cars`, `maxSpeed`, `averageSpeed`, `excitement` (a number, compared by value), `buildDate`,
`customers`, `totalCustomers`, `name`.

### `objects` (chunk 2, and chunk 0x80 when present)
Payload:

- `objects`: `parse_objects(r)`: an object keyed by type name, each a list of `[kind, identifier, x]`
  (`["dat", name, flags]` or `["json", identifier, version]`).
- `spans`: `objects_spans(r)` as a list of `[type, identifier, start, end]`.
- `packed`: `parse_packed` of chunk 0x80 as a list of `[kind, identifier, size]`, or `null` with no chunk 0x80.
- `packedSpans`: `packed_spans` of chunk 0x80 as a list of `[identifier or null, start, end, size, sha256]`,
  `size` and `sha256` of each entry's data, or `null` with no chunk 0x80.

### `interface` (chunk 0x20)
Payload: `interface`, `parse_interface(r)`: `{"viewX", "viewY", "zoom", "rotation"}`.

## Comparison

`ok` and `found` always; the payload only when both are true. Objects member by member (members the
expected answer lacks are ignored, so a driver may add its own), lists item by item, numbers by value,
booleans only equal booleans, strings exactly. `error` is never compared.

## Suite `spots` (pilot p2)

Request: `{"op": "spots", "path": "...", "options": {...}}`. The file is a `.park` file (read as the `park`
suite reads it). `options` holds every view option the stage reads (names and meanings as in
`tools/mksequence.py`'s `VIEW_DEFAULTS`), already merged over the defaults; a driver needs no defaults of its
own. Run the scoring stage as `resolve_park` runs it for a park with generated views, with these settings fixed:
`saved_rotation` is the park's saved rotation (`parse_interface`), `districts` is false and `tower_views` 0
(later stages, not part of this one). That is: `visible_element_counts` of chunk 0x30; `still_track` when
`track_activity` is not `"all"`; `large_scenery_once` when `large_scenery` is `"object"`; `spot_pool` with the
park's `water_heights` and `map_size`; then `spot_views`' picks. `found` is false when the park has no chunk 0x30
or no chunk 0x20.

Payload:

- `bounds`: `content_bounds` (`x0`, `y0`, `x1`, `y1`, `z0`, `z1`, `cx`, `cy`, `zm`), or `null` when the park has no
  content (`spot_pool` returns None); then `overview` is `null`, `levels` `{}` and `picks` `[]`, and nothing else is read.
- `size`: the pool's `size`; `detailed`: the number of tiles in the pool's `detailed`.
- `overview`: the pool's first view, `{"x", "y", "z", "zoom"}`.
- `levels`: an object keyed by zoom level in decimal (`"-2"`), each a list of that level's candidates in any order,
  each `{"score", "aim": [x, y, z], "cell", "rotation", "spotScore", "seen", "active", "spot": [x, y, z], "fill"}`:
  the candidate list's members in order (score after the fill factor, aim x/y/z, cell, rotation or `null` when
  rotation is not `"auto"`, the spot's own score, seen share, active share, the spot's anchor, frame fill).
- `picks`: the close-ups `spot_views` picks, in pick order (the overview not included), each `{"zoom", "cell",
  "rotation", "spot": [x, y, z], "x", "y", "z", "rank", "lead", "holdScore"}`: `rotation` the view's (as
  `spot_views` sets it for each `rotation` mode), `spot` the candidate's spot anchor, `x`/`y`/`z` the view's rounded
  position, `rank` and `lead` as in the pick's `why` but not rounded (`lead` `null` without a runner-up), and
  `holdScore` the hold score `spot_views` passes to `spot_holds` for that view.

Comparison for this suite (`run.py`, `judge_spots`): numbers that come from float arithmetic are compared within a
relative tolerance of 1% (scores, shares, fills, ranks, leads, hold scores); spot and aim coordinates within 0.01 tile
(z within 1 world unit); view positions and overview position within 1; `cx`, `cy` within 0.011; other integers
exactly. Candidates are matched by cell, rotation and spot, in any order. A candidate present on only one side passes
when its spot score is within the tolerance of `min_score` or its fill within it of `fill_min`. Picks are compared in
order; a different pick passes when the expected pick's `lead` is at most 1.01 and the two picks' ranks are within the
tolerance, and the picks after it are then not compared.

## Call suites (the full rewrite)

A call suite is recorded from the Python itself (`record.py`, suite files in `suites/`): the scenarios run with
the suite's target functions wrapped, and every call they make is a case, with the Python's answer cached. Cases
are in `<data>/calls/<suite>/cases.jsonl` (inputs; a port may read them, and their `blobs/`); answers are in
`<data>/cache/<suite>/` (hidden). `calls.py` judges a port: call cases through a driver, command-line cases
through the port's command-line program.

### Call cases

Request: `{"op": "call", "fn": "<module>.<function>", "params": [names], "args": [values], "env": {...}}`. `fn`
names a function of `tools/<module>.py`; `args` are the values bound to its parameters, in order, defaults filled
in, as tagged values (below). Before the call, set the environment variables `env` lists (`HOME`,
`XDG_CONFIG_HOME`, `RCT_SCREENSAVER_HOME`) and remove the others of the three. Answer:

- `{"ok": true, "found": true, "result": <the return value, tagged>}`, plus
  - `"args": [every argument after the call, in order]` when the function changes an argument in place (a list
    or dict it was given); only the arguments the Python changed are compared;
  - `"stdout": "<text>"` when the function prints: what it printed (compared like a command's output, below).
    The driver itself must never print anything else on standard output.
- `{"ok": false, "found": true, "error": "..."}` where the Python raises an exception (any exception: its type
  is not compared).
- `{"ok": false, "found": true, "error": "unsupported"}` for a function the port does not carry: a failure.

Files: a case of a function that reads or writes files (the suite's `FS`) runs in a fresh folder the check makes
and fills with the files the Python's folder held before the call (paths in the request point into it); after
the call the check compares the folder's files with the Python's: same paths, JSON files by value (as answers
are), text files line by line (numbers within the tolerance), other files by their canonical bytes. Files over
1 MB are neither restored nor compared. The folder's own path inside text files is the same as in requests.

### Tagged values

Plain JSON for None, booleans, integers, finite floats, strings, lists, and dicts whose keys are all strings.
Otherwise an object with one member:

| Python | Tagged |
| --- | --- |
| tuple | `{"__tuple__": [...]}` |
| set, frozenset | `{"__set__": [...]}` (any order in answers) |
| dict with a non-string key | `{"__dict__": [[key, value], ...]}` |
| NaN, ±infinity | `{"__float__": "nan" \| "inf" \| "-inf"}` |
| bytes, bytearray | `{"__bytes__": "<base64>"}`; in requests, over 4096 bytes: `{"__bytes__": {"path": "<file to read>"}}` |
| pathlib path | `{"__path__": "..."}` |
| an object of a project class or argparse.Namespace | `{"__obj__": "<class>", "fields": {...}}` (public attributes) |

In answers a tuple may be a plain list and a path a plain string. `rewrite/rctcall` (Rust) reads and writes these.

### Command-line cases

The port's command-line program is run as `<program> <tool> <argv...>` with `<tool>` the Python tool's name
(`tomlwrite` for `tools/tomlwrite.py`), in a fresh folder holding the case's files (the working directory),
`HOME` and `XDG_CONFIG_HOME` pointing into a fresh home folder, `TZ=UTC`. Compared: success (exit status 0) or
failure, standard output (line by line; numbers within the tolerance, everything else exactly; the folders'
paths stand as `$ROOT`, `$HOME`, `$REPO`), and the files in the folder afterwards (as for call cases).
Standard error is not compared.

### Comparison

Numbers by value: integers exactly, a float against any number within 1% relative (1e-9 absolute near zero);
values that are Unix times (1.5e9-2.5e9 seconds, 1.5e12-2.5e12 milliseconds, 1.5e18-2.5e18 nanoseconds) within a week. Strings exactly;
lists item by item; dicts by the same keys (no extra members); sets in any order; bytes by their canonical form
(a gzip stream by its contents, a .park file by its header less the compressed size and checksum and its body
uncompressed, a PNG by its header, palette and unfiltered pixels).
Since batch B and C: date-times written as ISO 8601 text (`2026-12-04T10:14:51`) within a week; an expected
`{"__ref__": name}` (park data passed by reference, echoed in an answer) is not compared; PNG files by pixels (every
channel within 2, at most 0.05% of values further off); zip files member by member, each member as a file is; a suite
may list JSON members a port writes its own way (`FILE_IGNORE`, e.g. generator.json's `python` and `script`).

### Arguments

`args` follow the function's parameters in order, defaults filled in. A `*args` parameter is one list and a
`**kwargs` parameter one object, in their places. A case whose `refs` member is present passes large park data as
`{"__ref__": name}`; the suite file says how to rebuild each name from `refs` (gen.py `REFS`, `resolve_ref`).
