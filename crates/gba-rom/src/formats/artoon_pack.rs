//! Artoon `0x753x` compressed stream parser, symmetric writer, and ROM scanner
//! (`compress.artoon-pack`).
//!
//! Supports Mode 3 (`0x7533`: split-plane 16-bit bitflag literal/RLE/ramp) and Mode 4 (`0x7534`:
//! Kosinski-variant LSB-first LZSS with 24-bit BE uncompressed size and `0x0000` EOF sentinel),
//! Ghidra-verified on *Pinobee & Phoebee* (`AP6J`) and *Pinobee - Wings of Adventure* (`APBE`).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_artoon_pack_with_stats, detect_artoon_pack, encode_artoon_pack, ArtoonPackMode,
    ArtoonPackStats, ARTOON_PACK_HEADER_LEN, ARTOON_PACK_MAX_OUTPUT, MAGIC_ARTOON_MODE3,
    MAGIC_ARTOON_MODE4,
};

use super::{DetectedFormatExtent, FORMAT_ID_ARTOON_PACK};
use crate::HEADER_SIZE;

/// Minimum Mode 3 streams required in a ROM when no Mode 4 stream is present (guards against
/// accidental 2-byte `0x7533` coincidences in unrelated ROMs).
const MIN_STANDALONE_MODE3_STREAMS: usize = 4;

/// Parsed standalone Artoon `0x7533` / `0x7534` compressed stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtoonPackAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics and header metadata.
    pub stats: ArtoonPackStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl ArtoonPackAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_artoon_pack_with_stats(&self.raw, ARTOON_PACK_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes as a Mode 4 (`0x7534`) [`ArtoonPackAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_artoon_pack(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an Artoon `0x7533` / `0x7534` stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ArtoonPackAsset> {
    let (outcome, stats) = decode_artoon_pack_with_stats(slice, ARTOON_PACK_MAX_OUTPUT)?;
    Ok(ArtoonPackAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for Artoon `0x7533` / `0x7534` compressed streams.
///
/// Streams in *Pinobee* ROMs are packed tightly without 4-byte alignment (e.g. `0x4E5D9A`,
/// `0x4E7A1F`), so this scanner searches byte-granularly for `33 75` / `34 75` and strictly
/// validates full decompression.
pub fn scan_artoon_pack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + ARTOON_PACK_HEADER_LEN + 3 {
        return found;
    }

    let m3 = MAGIC_ARTOON_MODE3.to_le_bytes();
    let m4 = MAGIC_ARTOON_MODE4.to_le_bytes();

    let mut mode4_count = 0usize;
    let mut mode3_count = 0usize;
    let mut pos = HEADER_SIZE;

    while pos + ARTOON_PACK_HEADER_LEN <= rom.len() {
        let b0 = rom[pos];
        let b1 = rom[pos + 1];
        if b1 == 0x75 && (b0 == m3[0] || b0 == m4[0]) && detect_artoon_pack(&rom[pos..]) {
            if let Ok((_, stats)) =
                decode_artoon_pack_with_stats(&rom[pos..], ARTOON_PACK_MAX_OUTPUT)
            {
                let keep = match stats.header.mode {
                    ArtoonPackMode::Mode4Lzss => stats.consumed >= 16,
                    ArtoonPackMode::Mode3SplitRle => stats.consumed >= 14 && stats.output_len >= 16,
                };
                if keep {
                    match stats.header.mode {
                        ArtoonPackMode::Mode4Lzss => mode4_count += 1,
                        ArtoonPackMode::Mode3SplitRle => mode3_count += 1,
                    }
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_ARTOON_PACK,
                        subkind: stats.header.mode.as_str(),
                        offset: pos,
                        size: stats.consumed,
                    });
                    pos = pos.saturating_add(stats.consumed);
                    continue;
                }
            }
        }
        pos += 1;
    }

    if mode4_count == 0 && mode3_count < MIN_STANDALONE_MODE3_STREAMS {
        found.clear();
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_artoon_pack() {
        let mut rom = vec![0u8; 0x200];
        let payload = b"ARTOON_PINOBEE_ASSET_DATA_0123456789_ARTOON_PINOBEE_ASSET_DATA".to_vec();
        let asset = ArtoonPackAsset::from_uncompressed(&payload).expect("encode");
        assert_eq!(asset.decode().expect("decode"), payload);
        let bytes = asset.to_bytes().expect("to_bytes");

        let off1 = rom.len() + 1; // intentionally unaligned
        rom.push(0xFF);
        rom.extend_from_slice(&bytes);
        let off2 = rom.len();
        rom.extend_from_slice(&bytes);

        let hits = scan_artoon_pack(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, bytes.len());
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, bytes.len());
    }
}
