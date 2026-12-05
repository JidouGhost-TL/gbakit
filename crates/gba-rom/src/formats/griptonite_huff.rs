//! Griptonite / Amaze Entertainment Canonical Huffman (`0x20`) graphics container
//! parser, symmetric writer, and ROM scanner (`studio.griptonite-huff`).
//!
//! Layout (4-byte aligned):
//! - `+0x00`: `u32 LE` outer header (`0x20` mode byte + 24-bit exact uncompressed length)
//! - `+0x04`: `counts[M]` (`u8[M]`, `M` in `{18, 20}`)
//! - `+0x04 + M`: `offsets[M]` (`u8[M]`, cumulative prefix sums of `counts` mod 256)
//! - `+0x04 + 2*M`: `symbols[256]` (`u8[256]`, fixed 256-byte symbol table)
//! - `+0x04 + 2*M + 256`: LSB-first bit-packed canonical Huffman bitstream with zero
//!   trailing bits, padded with `0..3` bytes to 4-byte alignment.

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_griptonite_huff, parse_griptonite_huff_header, GriptoniteHuffHeader,
    GRIPTONITE_HUFF_MAX_OUTPUT, GRIPTONITE_HUFF_MIN_HEADER_LEN, GRIPTONITE_HUFF_MIN_SCAN_OUTPUT,
    GRIPTONITE_HUFF_MODE,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_GRIPTONITE_HUFF};

/// Parsed Griptonite Canonical Huffman (`0x20`) asset chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteHuffAsset {
    /// Validated canonical Huffman header and tables.
    pub header: GriptoniteHuffHeader,
    /// Exact compressed bitstream bytes (excluding header and alignment padding).
    pub bitstream: Vec<u8>,
    /// Trailing `0..=3` alignment padding bytes to the 4-byte boundary.
    pub trailing_pad: Vec<u8>,
    /// Exact consumed byte length including 4-byte alignment padding.
    pub consumed_end: usize,
}

impl GriptoniteHuffAsset {
    /// Exact consumed byte length of this chunk.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this chunk's canonical Huffman bitstream.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let raw = self.to_bytes()?;
        let outcome = decode_griptonite_huff(&raw, self.header.unpacked_size as usize)?;
        Ok(outcome.bytes)
    }

    /// Serialize this chunk back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        let hdr_word = u32::from(GRIPTONITE_HUFF_MODE) | (self.header.unpacked_size << 8);
        out.extend_from_slice(&hdr_word.to_le_bytes());
        out.extend_from_slice(&self.header.counts);
        out.extend_from_slice(&self.header.offsets);
        out.extend_from_slice(&self.header.symbols);
        out.extend_from_slice(&self.bitstream);
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Parse and verify a Griptonite Canonical Huffman (`0x20`) chunk starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<GriptoniteHuffAsset> {
    let header = parse_griptonite_huff_header(slice)?;
    let outcome = decode_griptonite_huff(slice, GRIPTONITE_HUFF_MAX_OUTPUT)?;
    if outcome.bytes.len() != header.unpacked_size as usize {
        return Err(Error::InvalidField {
            what: "Griptonite Huffman decoded length mismatch",
            value: outcome.bytes.len() as u64,
        });
    }
    let hdr_len = header.header_len();
    let aligned = align_up_4(outcome.consumed).min(slice.len());
    Ok(GriptoniteHuffAsset {
        header,
        bitstream: slice[hdr_len..outcome.consumed].to_vec(),
        trailing_pad: slice[outcome.consumed..aligned].to_vec(),
        consumed_end: aligned,
    })
}

/// Scan a GBA ROM image for verified Griptonite Canonical Huffman (`0x20`) chunks.
pub fn scan_griptonite_huff(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut off = 0x100usize;
    let min_stream_len = GRIPTONITE_HUFF_MIN_HEADER_LEN + 1;

    while off
        .checked_add(min_stream_len)
        .is_some_and(|end| end <= rom.len())
    {
        if rom[off] == GRIPTONITE_HUFF_MODE && rom[off + 4] <= 2 && rom[off + 5] <= 4 {
            let unpacked = usize::from(rom[off + 1])
                | (usize::from(rom[off + 2]) << 8)
                | (usize::from(rom[off + 3]) << 16);
            if (GRIPTONITE_HUFF_MIN_SCAN_OUTPUT..=GRIPTONITE_HUFF_MAX_OUTPUT).contains(&unpacked) {
                if let Ok(asset) = parse(&rom[off..]) {
                    let size = asset.consumed_end();
                    let subkind = if asset.header.max_bits == 18 {
                        "griptonite_huff18"
                    } else {
                        "griptonite_huff20"
                    };
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_GRIPTONITE_HUFF,
                        subkind,
                        offset: off,
                        size,
                    });
                    off = align_up_4(off.saturating_add(size.max(4)));
                    continue;
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_griptonite_huff;

    #[test]
    fn roundtrip_parse_and_scan() {
        let raw18 = [0x10u8, 0x20, 0x30, 0x10, 0x10, 0x40, 0x50, 0x10].repeat(32);
        let raw20 = [0xAAu8, 0xBB, 0xAA, 0xCC, 0xDD, 0xEE, 0xFF, 0xAA].repeat(24);
        let enc18 = encode_griptonite_huff(&raw18, 18).unwrap();
        let enc20 = encode_griptonite_huff(&raw20, 20).unwrap();

        let mut rom = vec![0u8; 0x200];
        let off18 = rom.len();
        rom.extend_from_slice(&enc18);
        // External 4-byte guard word as seen in retail ROMs
        rom.extend_from_slice(&0xCDCD_CDCDu32.to_le_bytes());
        let off20 = rom.len();
        rom.extend_from_slice(&enc20);
        rom.extend_from_slice(&[0u8; 0x40]);

        let scanned = scan_griptonite_huff(&rom);
        assert_eq!(scanned.len(), 2);
        assert_eq!(scanned[0].format_id, FORMAT_ID_GRIPTONITE_HUFF);
        assert_eq!(scanned[0].subkind, "griptonite_huff18");
        assert_eq!(scanned[0].offset, off18);
        assert_eq!(scanned[0].size, enc18.len());

        assert_eq!(scanned[1].format_id, FORMAT_ID_GRIPTONITE_HUFF);
        assert_eq!(scanned[1].subkind, "griptonite_huff20");
        assert_eq!(scanned[1].offset, off20);
        assert_eq!(scanned[1].size, enc20.len());

        let parsed18 = parse(&rom[off18..off18 + scanned[0].size]).unwrap();
        assert_eq!(parsed18.to_bytes().unwrap(), enc18);
        assert_eq!(parsed18.decode().unwrap(), raw18);

        let parsed20 = parse(&rom[off20..off20 + scanned[1].size]).unwrap();
        assert_eq!(parsed20.to_bytes().unwrap(), enc20);
        assert_eq!(parsed20.decode().unwrap(), raw20);
    }

    #[test]
    fn scanner_ignores_short_and_zero_roms() {
        assert!(scan_griptonite_huff(&[]).is_empty());
        assert!(scan_griptonite_huff(&vec![0u8; 4096]).is_empty());
        assert!(scan_griptonite_huff(&vec![0x20u8; 4096]).is_empty());
    }
}
