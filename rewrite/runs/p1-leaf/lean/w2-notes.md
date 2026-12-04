# w2 notes: the .park reader

Result: park suite 252/252 on attempt 1; zstd suite 100/100 still; clippy -D warnings clean; 11 unit tests pass.

## Design
`parkread::park` (src/park/): `ParkFile` (container.rs: header, chunk table in a BTreeMap, decompressed body; `chunk(id)` gives a `Cursor`),
`Cursor` (cursor.rs: typed little-endian reads, `take` clamps like slicing, positions may run past the end), gzip.rs, tiles.rs, rides.rs,
vehicles.rs, objects.rs, sections.rs (scenario, park, preview, interface), plugin_json.rs, report.rs. `ParkFile` has one method per driver op
(`tiles`, `tracks`, `vehicles`, `rides`, `objects`, `interface`, `report`), each `Result<Option<_>>` (None = chunk missing) with serde-serializable results;
the driver only merges them into the answer.
- The four tile functions (`visible_element_counts`, `water_heights`, `parse_tiles`, track/large-scenery) share a `TileTable` with one iterator over `Placed {tile, element}`;
  the Python's `tile_idx` bookkeeping lives in that iterator. Dicts keyed by tile tuples became a Vec of per-tile stacks (elements arrive in tile order, so no map is needed)
  and a BTreeMap keyed by a `Spot {x, y, base}` struct.
- Python's `parse_rides` closure/`skip_array(lambda)` became `Cursor::skip_array(fallback_len)`: the per-element lambdas only read raw bytes, so arithmetic replaces the loops.
- Both branches of `parse_park`'s `version <= 6` are identical; merged.
- Objects: `ObjectRef` enum, `ObjectTable` keeps first-seen order with replacement (Python dict).
- w1's modules untouched. lib.rs gained `pub mod park`; driver rewritten to dispatch the park ops (w1's decompress/hello kept).

## Quirks kept
- Readers are not bounded by chunk length; a chunk read runs on into later chunks. `raw` never fails (short slice), typed reads and strings do.
- Element table: `raw(n*16)` can be short; the last, partial record is read byte by byte and errors only for the bytes an operation actually touches (e.g. `u16` at +12).
- Water level `byte*2` above 255 is an error (bytearray assignment), only for surface elements within the 1001x1001 grid.
- Unknown `compression` values leave the body as stored; `usize` header field unchecked; magic checked, any short header an error.
- Objects: group count masked to 16 bits; DAT record shorter than 4 bytes errors, otherwise the name takes the bytes present; name trimmed with Python's `rstrip()` whitespace set (includes 0x1c-0x1f, 0x85, 0xa0).
- Entry end in `packed_spans` is start+size even when the data is short; reported size and sha are of the bytes actually present.
- Vehicles: stride search 64..1023, first stride where a 1 follows the last record and every record repeats its index; floor division by 32; no stride gives an empty list.
- Rides: ride record skipped to start+outer size when the array declares one; stations skipped to their own declared size; duplicate ride ids keep the last.
- `report`: park chunk failure becomes the string "parse error: ..." (only the prefix is compared); everything else propagates. Unknown entity type is an error. Object-type repeats replace.
- pluginStorage: my own JSON reader (plugin_json.rs) copies Python's json.loads/dumps as far as lengths go: NaN/Infinity accepted, `-0` is `0`, float repr rules
  (exponent form when exponent < -4 or >= 16, at least two exponent digits), ensure_ascii escapes (6 per non-printable UTF-16 unit, 0x7f included), duplicate keys keep the last value,
  ints over 4300 digits refused, non-objects and bad JSON become "unparsed (N bytes)" with N counted in characters of the lossily decoded string.

## Gzip (flate2 for raw deflate only; member loop is mine)
Checked against Python 3.13's `gzip.decompress` by hand-made inputs: several members concatenate; zero bytes after a member (any number) are skipped, including before the next member and at the end,
but not at the start; any other trailing byte is an error; bad CRC and bad length are errors; a truncated member or trailer is an error; empty input gives empty output; one byte of input is an error;
method other than 8 is an error; FEXTRA/FNAME/FCOMMENT/FHCRC are skipped (header CRC not verified, an unterminated name ends at end of data); reserved flag bits ignored.
Unit tests in gzip.rs cover the member/zero/CRC/trailing/truncation cases.

## Decisions made alone
- zstd bodies go through w1's decoder; Python's `unzstd.decompress` uses a system zstd, so behaviour on malformed zstd bodies may differ from the Python in cases the check does not hold.
- Plugin JSON nesting deeper than 900 is treated as unparsed (Python's recursion limit is near that); not testable here.
- Keys of pluginStorage with lone surrogates are converted lossily for output.
- Added dependencies: flate2 (allowed), serde with derive (derive for the result structs).
- Tiles with the cell index past 1001*1001 are skipped for surface/water as in Python; hash sizes fixed at 1,002,001.

## Not possible / not verified
Nothing blocked. Plugin JSON float/escape lengths were reasoned from Python's rules, with one unit test; the park cases do not exercise exotic values.
I did not read gzip.py (a gzip implementation); behaviours above come from running Python on crafted inputs.
