//! Standalone `RNC\x02` (Rob Northen Compression Method 2) asset parser, symmetric writer, and
//! CRC-16-verified ROM scanner (`compress.rnc2`).

use formatkit_core::Result;
use gba_compress::{
    decode_rnc2_with_stats, detect_rnc2, encode_rnc2, Rnc2Stats, MAGIC_RNC2, RNC2_HEADER_LEN,
    RNC2_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_RNC2};
use crate::HEADER_SIZE;

/// Parsed standalone `RNC\x02` compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rnc2Asset {
    /// Raw encoded `RNC\x02` stream bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Decode-time statistics and parsed 18-byte header.
    pub stats: Rnc2Stats,
    /// Exact consumed byte length (`18 + comp_size`).
    pub consumed_end: usize,
}

impl Rnc2Asset {
    /// Exact consumed byte length of this `RNC\x02` stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this `RNC\x02` stream into raw bytes (verifying both CRC-16 checksums).
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_rnc2_with_stats(&self.raw, RNC2_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`Rnc2Asset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_rnc2(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an `RNC\x02` stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<Rnc2Asset> {
    let (outcome, stats) = decode_rnc2_with_stats(slice, RNC2_MAX_OUTPUT)?;
    Ok(Rnc2Asset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for CRC-16-verified `RNC\x02` compressed streams.
pub fn scan_rnc2(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + RNC2_HEADER_LEN {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + RNC2_HEADER_LEN <= rom.len() {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == MAGIC_RNC2) else {
            break;
        };
        let idx = pos + rel;
        if idx + RNC2_HEADER_LEN > rom.len() {
            break;
        }
        if detect_rnc2(&rom[idx..]) {
            if let Ok((_, stats)) = decode_rnc2_with_stats(&rom[idx..], RNC2_MAX_OUTPUT) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_RNC2,
                    subkind: "rnc2",
                    offset: idx,
                    size: stats.consumed,
                });
                pos = idx.saturating_add(stats.consumed.max(4));
                continue;
            }
        }
        pos = idx.saturating_add(4);
    }

    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_valid_rnc2() -> Vec<u8> {
        let mut raw = Vec::new();
        for i in 0..24u8 {
            raw.extend_from_slice(&[i, 0xAA, 0xBB, 0xCC, 0xAA, 0xBB, 0xCC, i.wrapping_mul(3)]);
        }
        encode_rnc2(&raw).unwrap()
    }

    #[test]
    fn roundtrip_and_scan_rnc2() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for idx in 0..3u8 {
            let mut raw = Vec::new();
            for j in 0..20u8 {
                raw.extend_from_slice(&[idx, j, 0x11, 0x22, 0x11, 0x22, 0x33, 0x44]);
            }
            let asset = Rnc2Asset::from_uncompressed(&raw).unwrap();
            assert_eq!(asset.decode().unwrap(), raw);
            let bytes = asset.to_bytes().unwrap();
            // Place at unaligned as well as aligned offsets
            if idx == 1 {
                rom.push(0xFF);
            }
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
        }

        let hits = scan_rnc2(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.format_id, FORMAT_ID_RNC2);
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
        }
    }

    #[test]
    fn rejects_corrupt_rnc2_in_rom() {
        let mut rom = vec![0u8; 0x200];
        let mut bad = make_valid_rnc2();
        bad[15] ^= 0xFF; // corrupt comp_crc
        rom[0x100..0x100 + bad.len()].copy_from_slice(&bad);
        assert!(scan_rnc2(&rom).is_empty());
    }
}
