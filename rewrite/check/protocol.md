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
