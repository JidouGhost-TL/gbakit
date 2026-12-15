//! AI / Hudson / Banpresto / Rocket Company `"ECD\x01"` / `"ECD\x00"` 10-bit ring-buffer LZSS
//! ROM scanner (`compress.ecd-lzss`).
//!
//! Discovers standalone `ECD\x01` (LZSS10 compressed) and `ECD\x00` (uncompressed raw, gated on
//! at least one verified `ECD\x01` stream in the same ROM) chunks verified by real clean-room
//! decompression.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_ecd_lzss_with_stats, encode_ecd_lzss, EcdLzssStats, EcdMode, ECD_LZSS_HEADER_LEN,
    ECD_LZSS_MAX_OUTPUT, MAGIC_ECD_LZSS, MAGIC_ECD_RAW,
};

use super::{DetectedFormatExtent, FORMAT_ID_ECD_LZSS};

const MIN_DECODED_BYTES: usize = 16;

/// Parsed `ECD\x00` / `ECD\x01` compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcdLzssAsset {
    /// Verbatim encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics and header metadata.
    pub stats: EcdLzssStats,
    /// Exact consumed byte length (`16 + comp_len`).
    pub consumed_end: usize,
}

impl EcdLzssAsset {
    /// Exact consumed byte length of this `ECD` stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this `ECD` stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_ecd_lzss_with_stats(&self.raw, ECD_LZSS_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`EcdLzssAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_ecd_lzss(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an `ECD\x00` / `ECD\x01` stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<EcdLzssAsset> {
    let (outcome, stats) = decode_ecd_lzss_with_stats(slice, ECD_LZSS_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES {
        return Err(Error::InvalidField {
            what: "ECD decoded_len too small",
            value: stats.decoded_len as u64,
        });
    }
    if stats.header.mode == EcdMode::Lzss && stats.matches == 0 {
        return Err(Error::InvalidField {
            what: "ECD LZSS has zero matches",
            value: 0,
        });
    }
    Ok(EcdLzssAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified `ECD\x01` and `ECD\x00` streams (`compress.ecd-lzss`).
pub fn scan_ecd_lzss(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + ECD_LZSS_HEADER_LEN + 4 {
        return found;
    }

    let mut lzss_hits = 0usize;
    let mut pos = 0x100usize;
    while pos + ECD_LZSS_HEADER_LEN <= rom.len() {
        let Some(rel) = rom[pos..]
            .windows(4)
            .position(|w| w == MAGIC_ECD_LZSS || w == MAGIC_ECD_RAW)
        else {
            break;
        };
        let off = pos + rel;
        if off + ECD_LZSS_HEADER_LEN > rom.len() {
            break;
        }
        if let Ok((_, stats)) = decode_ecd_lzss_with_stats(&rom[off..], ECD_LZSS_MAX_OUTPUT) {
            if stats.decoded_len >= MIN_DECODED_BYTES {
                match stats.header.mode {
                    EcdMode::Lzss if stats.matches >= 1 => {
                        lzss_hits += 1;
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_ECD_LZSS,
                            subkind: "ecd_lzss",
                            offset: off,
                            size: stats.consumed,
                        });
                        pos = off + stats.consumed;
                        continue;
                    }
                    EcdMode::Raw
                        if stats.header.raw_prefix_len == 0
                            || stats.header.raw_prefix_len == 8 =>
                    {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_ECD_LZSS,
                            subkind: "ecd_raw",
                            offset: off,
                            size: stats.consumed,
                        });
                        pos = off + stats.consumed;
                        continue;
                    }
                    _ => {}
                }
            }
        }
        pos = off + 4;
    }

    // Require at least 1 real decompressed ECD\x01 stream in the ROM so standalone ECD\x00
    // headers cannot false-positive on unrelated ROMs.
    if lzss_hits == 0 {
        found.clear();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_ecd_lzss() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for idx in 0..3u8 {
            let mut raw = Vec::new();
            for j in 0..24u8 {
                raw.extend_from_slice(&[idx, j, 0x00, 0x00, 0x00, 0x42, 0x42, 0x99]);
            }
            let asset = EcdLzssAsset::from_uncompressed(&raw).unwrap();
            assert_eq!(asset.decode().unwrap(), raw);
            let bytes = asset.to_bytes().unwrap();
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
            while (rom.len() & 3) != 0 {
                rom.push(0);
            }
        }

        let hits = scan_ecd_lzss(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
            assert_eq!(hit.format_id, FORMAT_ID_ECD_LZSS);
        }
    }
}
