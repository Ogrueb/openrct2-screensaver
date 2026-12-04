use std::fmt;

/// Why a zstd stream was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZstdError {
    Truncated,
    NotZstd,
    ReservedHeaderBit,
    Dictionary,
    ReservedBlockType,
    BadBitstream,
    BadFseTable,
    BadHuffmanWeights,
    BadHuffmanStream,
    TreelessWithoutTable,
    RepeatedTableMissing,
    BadSymbol,
    BadRepeatOffset,
    OffsetBeforeStart,
    TooLarge,
}

impl fmt::Display for ZstdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Truncated => "input ends too early",
            Self::NotZstd => "not a zstd frame",
            Self::ReservedHeaderBit => "reserved frame header bit set",
            Self::Dictionary => "zstd dictionaries are not supported",
            Self::ReservedBlockType => "reserved block type",
            Self::BadBitstream => "corrupt bitstream",
            Self::BadFseTable => "corrupt FSE table description",
            Self::BadHuffmanWeights => "corrupt Huffman weights",
            Self::BadHuffmanStream => "corrupt Huffman stream",
            Self::TreelessWithoutTable => "treeless literals without a previous Huffman table",
            Self::RepeatedTableMissing => "repeated sequence table without a previous one",
            Self::BadSymbol => "symbol outside its code range",
            Self::BadRepeatOffset => "corrupt repeat offset",
            Self::OffsetBeforeStart => "match offset before the start of the frame",
            Self::TooLarge => "table too large to build",
        };
        f.write_str(text)
    }
}

impl std::error::Error for ZstdError {}
