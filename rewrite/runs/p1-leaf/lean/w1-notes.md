# w1 notes: zstd decoder

Result: zstd suite 100/100 on attempt 1; clippy -D warnings clean; 6 unit tests pass. About 900 lines of Rust.

## Design
Library `parkread`, module `zstd` (w2 adds a `park` module beside it and calls `parkread::zstd::decompress`).
- `error.rs` ZstdError enum; `bits.rs` BackBits; `fse.rs` FseTable (+ `Code` for the three sequence codes, predefined tables, description reader);
  `huffman.rs` HuffmanTable (weights, table, 1-stream decode); `literals.rs`; `block.rs` (FrameState, sequences, repeat offsets, match copy); `frame.rs` (frames, block loop, `decompress`).
- Python's tuples/dicts became structs (Cell, FseTable, HuffmanTable, FrameState); `Frame` became FrameState; the six `sequence_table`/`huffman_table` style helpers became methods.
- Slices are `&[u8]` with small helpers `window` (clamped slice), `byte_at` (IndexError -> Truncated), `le_value` (short `int.from_bytes`).
- Driver: hello, decompress (serde_json, sha2); the seven park ops answer unsupported.

## Quirks kept
- Short slices: raw blocks, raw literals, skippable-frame length, magic, block header, dictionary id read what exists.
- Literal runs longer than the literals left copy what is left; leftover literals appended after the sequences.
- Compressed block bit streams may end past the block's end only via `end` index check (needs data[end-1]); literals/tables read past the block end.
- Bits before the stream start read as zero; stream must end at position exactly 0.
- 4-stream literals: last stream size may be negative -> error; last count clamps at 0.
- Treeless literals reuse the frame's last Huffman table; repeat tables reuse the frame's last table (predefined/RLE count as "last").
- Content checksum skipped, window descriptor ignored, FCS ignored, regenerated sizes not checked.
- Mode-1 (RLE) sequence tables take any byte as the symbol: out-of-range code -> error.

## Decisions made alone (where Python hangs or explodes)
- Block header read at or past the end of input: Python loops forever on zero headers; I return Truncated.
- FSE-coded Huffman weights beyond 256 entries (Python would never end if a state reads zero bits): TooLarge.
- Huffman max_bits above 24 (Python would build a table of 2^25+ tuples): TooLarge.
- Offset codes above 32 from an RLE offset table: Python builds huge ints and always ends in "offset before start"; I give that error directly.
- Dependencies: serde_json and sha2 only.

## Not possible
Nothing blocked. cargo fmt not applied (rustfmt style not required).
