//! `"NSP8"` reverse-order LZ + RLE asset parser, symmetric writer, and ROM scanner
//! (`compress.nsp8`).
//!
//! Each block starts on a 4-byte boundary with a 12-byte header (`b"NSP8"`,
//! `u32 block_size`, `u32 mode` in `{0, 1, 4}`), followed by a reverse-order
//! token stream of exact span `4 + block_size` bytes. Modes `0` (16-bit) and `1`
//! (8-bit) support symmetric decode and encode; mode `4` (16-bit inter-frame delta)
//! is strictly span-validated and preserved verbatim.

use formatkit_core::Result;
use gba_compress::{
    decode_nsp8_with_stats, encode_nsp8, validate_nsp8_stream, Nsp8Mode, Nsp8Stats, MAGIC_NSP8,
    NSP8_HEADER_LEN, NSP8_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_NSP8};

/// Parsed `"NSP8"` compressed asset block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nsp8Asset {
    /// Raw encoded `"NSP8"` block bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Structural validation statistics and header metadata.
    pub stats: Nsp8Stats,
    /// Exact consumed byte length (`4 + block_size`).
    pub consumed_end: usize,
}

impl Nsp8Asset {
    /// Exact consumed byte length of this `"NSP8"` block.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress a self-contained mode `0` or mode `1` `"NSP8"` block.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_nsp8_with_stats(&self.raw, NSP8_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`Nsp8Asset`] (mode `0` or `1`).
    pub fn from_uncompressed(data: &[u8], mode: Nsp8Mode) -> Result<Self> {
        let raw = encode_nsp8(data, mode)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an `"NSP8"` block (modes `0`, `1`, or `4`) starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<Nsp8Asset> {
    let stats = validate_nsp8_stream(slice, NSP8_MAX_OUTPUT)?;
    if stats.header.mode != Nsp8Mode::DeltaWord16 {
        let _ = decode_nsp8_with_stats(&slice[..stats.consumed], NSP8_MAX_OUTPUT)?;
    }
    Ok(Nsp8Asset {
        raw: slice[..stats.consumed].to_vec(),
        stats,
        consumed_end: stats.consumed,
    })
}

/// Scan a GBA ROM image for verified 4-byte-aligned `"NSP8"` compressed blocks.
pub fn scan_nsp8(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + NSP8_HEADER_LEN {
        return found;
    }

    let mut off = 0x100usize;
    while off + NSP8_HEADER_LEN <= rom.len() {
        if rom[off..off + 4] == MAGIC_NSP8 {
            if let Ok(stats) = validate_nsp8_stream(&rom[off..], NSP8_MAX_OUTPUT) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_NSP8,
                    subkind: match stats.header.mode {
                        Nsp8Mode::Word16 => "nsp8_u16",
                        Nsp8Mode::Byte8 => "nsp8_u8",
                        Nsp8Mode::DeltaWord16 => "nsp8_delta",
                    },
                    offset: off,
                    size: stats.consumed,
                });
                let next = (off + stats.consumed + 3) & !3;
                off = next.max(off + 4);
                continue;
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_nsp8() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for (idx, mode) in [(0u8, Nsp8Mode::Byte8), (1u8, Nsp8Mode::Word16)] {
            let mut raw = Vec::new();
            for j in 0..24u8 {
                raw.extend_from_slice(&[idx, j, 0x00, 0x00, 0x00, 0x00, 0x33, 0x44]);
            }
            let asset = Nsp8Asset::from_uncompressed(&raw, mode).unwrap();
            assert_eq!(asset.decode().unwrap(), raw);
            let bytes = asset.to_bytes().unwrap();
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
            while (rom.len() & 3) != 0 {
                rom.push(0);
            }
        }

        let hits = scan_nsp8(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.format_id, FORMAT_ID_NSP8);
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
        }
    }
}
