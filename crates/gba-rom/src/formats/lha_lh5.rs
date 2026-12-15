//! LHA / LZH (`-lh5-`, `-lh4-`, `-lh0-`) archive member parser, symmetric writer, and
//! CRC-16-verified ROM scanner (`compress.lha-lh5`).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_lha_with_stats, detect_lha, encode_lha_lh5, LhaStats, LHA_MAX_OUTPUT,
    LHA_MIN_HEADER_LEN, MAGIC_LH0, MAGIC_LH4, MAGIC_LH5,
};

use super::{DetectedFormatExtent, FORMAT_ID_LHA_LH5};
use crate::HEADER_SIZE;

/// Parsed standalone Level-0 LHA (`-lh5-` / `-lh4-` / `-lh0-`) archive member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LhaAsset {
    /// Raw encoded LHA archive member bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics and parsed header.
    pub stats: LhaStats,
    /// Exact consumed byte length (`2 + header_size + comp_size`).
    pub consumed_end: usize,
}

impl LhaAsset {
    /// Exact consumed byte length of this LHA member.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this LHA member into raw bytes (verifying header checksum and CRC-16-IBM).
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_lha_with_stats(&self.raw, LHA_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`LhaAsset`] (`-lh5-`).
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_lha_lh5(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Level-0 LHA archive member starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<LhaAsset> {
    let (outcome, stats) = decode_lha_with_stats(slice, LHA_MAX_OUTPUT)?;
    Ok(LhaAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for CRC-16-verified Level-0 LHA (`-lh5-` / `-lh4-` / `-lh0-`) members.
pub fn scan_lha_lh5(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + LHA_MIN_HEADER_LEN {
        return found;
    }

    let mut pos = HEADER_SIZE + 2;
    while pos + 5 <= rom.len() {
        // Fast scan for "-lh" prefix
        let Some(rel) = rom[pos..].windows(3).position(|w| w == b"-lh") else {
            break;
        };
        let magic_pos = pos + rel;
        if magic_pos + 5 > rom.len() {
            break;
        }
        let tag = &rom[magic_pos..magic_pos + 5];
        if tag == MAGIC_LH5 || tag == MAGIC_LH4 || tag == MAGIC_LH0 {
            let member_off = magic_pos - 2;
            if member_off >= HEADER_SIZE && detect_lha(&rom[member_off..]) {
                if let Ok((_, stats)) = decode_lha_with_stats(&rom[member_off..], LHA_MAX_OUTPUT) {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_LHA_LH5,
                        subkind: "lha-lh5",
                        offset: member_off,
                        size: stats.consumed,
                    });
                    pos = member_off.saturating_add(stats.consumed).saturating_add(2);
                    continue;
                }
            }
        }
        pos = magic_pos.saturating_add(3);
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_lha_lh5() {
        let mut rom = vec![0u8; 0x200];
        let sample = b"LHA_ARCHIVE_MEMBER_DATA_0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ".to_vec();
        let asset = LhaAsset::from_uncompressed(&sample).expect("encode");
        assert_eq!(asset.decode().expect("decode"), sample);
        let bytes = asset.to_bytes().expect("to_bytes");

        let off1 = rom.len();
        rom.extend_from_slice(&bytes);
        rom.push(0x00); // unaligned gap
        let off2 = rom.len();
        rom.extend_from_slice(&bytes);

        let hits = scan_lha_lh5(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, bytes.len());
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, bytes.len());
    }

    #[test]
    fn rejects_noise() {
        let noise: Vec<u8> = (0..4096usize)
            .map(|i| ((i.wrapping_mul(1103515245).wrapping_add(12345)) >> 16) as u8)
            .collect();
        assert!(scan_lha_lh5(&noise).is_empty());
    }
}
