//! TOSE / Nintendo `MDTP` self-framed escape-`0xFF` RLE map-plane parser, symmetric writer,
//! and 0%-FP ROM scanner (`compress.tose-mdtp`).
//!
//! Verified on *Densetsu no Stafy 2* (`AVFJ`) and *Densetsu no Stafy 3* (`B3DJ`).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_tose_mdtp_with_stats, encode_tose_mdtp, ToseMdtpStats, MAGIC_TOSE_MDTP,
    TOSE_MDTP_MAX_OUTPUT, TOSE_MDTP_MIN_LEN,
};

use super::{DetectedFormatExtent, FORMAT_ID_TOSE_MDTP};
use crate::HEADER_SIZE;

const MAX_SCAN_COMP_BYTES: usize = 32 * 1024;
const MAX_SCAN_OUT_BYTES: usize = 128 * 1024;
const MIN_SCAN_COMP_BYTES: usize = 12;
const MIN_SCAN_OUT_BYTES: usize = 64;
const MIN_ROM_STREAMS: usize = 2;

/// Parsed TOSE `MDTP`...`MDTP` compressed map-plane stream (`compress.tose-mdtp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToseMdtpAsset {
    /// Raw encoded bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: ToseMdtpStats,
    /// Exact consumed byte length (including both 4-byte `"MDTP"` markers).
    pub consumed_end: usize,
}

impl ToseMdtpAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw map-plane bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_tose_mdtp_with_stats(&self.raw, TOSE_MDTP_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Compress raw bytes into a [`ToseMdtpAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_tose_mdtp(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a TOSE `MDTP`...`MDTP` stream at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<ToseMdtpAsset> {
    let (outcome, stats) = decode_tose_mdtp_with_stats(slice, TOSE_MDTP_MAX_OUTPUT)?;
    if outcome.consumed < TOSE_MDTP_MIN_LEN {
        return Err(Error::InvalidField {
            what: "tose_mdtp_stream",
            value: outcome.consumed as u64,
        });
    }
    Ok(ToseMdtpAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for fully decompression-verified TOSE `MDTP`...`MDTP` map-plane streams.
#[must_use]
pub fn scan_tose_mdtp(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_SCAN_COMP_BYTES {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut pos = HEADER_SIZE;

    while pos + MIN_SCAN_COMP_BYTES <= rom.len() {
        if rom[pos..pos + 4] != MAGIC_TOSE_MDTP {
            pos += 1;
            continue;
        }
        let end_bound = (pos + MAX_SCAN_COMP_BYTES).min(rom.len());
        if let Ok((outcome, stats)) =
            decode_tose_mdtp_with_stats(&rom[pos..end_bound], MAX_SCAN_OUT_BYTES)
        {
            if outcome.consumed >= MIN_SCAN_COMP_BYTES
                && stats.output_len >= MIN_SCAN_OUT_BYTES
                && stats.rle_ops >= 1
                && stats.output_len.is_multiple_of(16)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_TOSE_MDTP,
                    offset: pos,
                    size: outcome.consumed,
                    subkind: "tose_mdtp_rle",
                });
                pos += outcome.consumed;
                continue;
            }
        }
        pos += 4;
    }

    if found.len() < MIN_ROM_STREAMS {
        return Vec::new();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_detects_adjacent_mdtp_streams() {
        let mut rom = vec![0u8; 4096];
        let s1 = encode_tose_mdtp(&vec![0x00u8; 256]).expect("enc 1");
        let s2 = encode_tose_mdtp(&vec![0x41u8; 512]).expect("enc 2");
        rom[0x200..0x200 + s1.len()].copy_from_slice(&s1);
        rom[0x200 + s1.len()..0x200 + s1.len() + s2.len()].copy_from_slice(&s2);

        let hits = scan_tose_mdtp(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, s1.len());
        assert_eq!(hits[1].offset, 0x200 + s1.len());
        assert_eq!(hits[1].size, s2.len());
    }

    #[test]
    fn scanner_rejects_single_isolated_stream() {
        let mut rom = vec![0u8; 4096];
        let s1 = encode_tose_mdtp(&vec![0x00u8; 256]).expect("enc 1");
        rom[0x200..0x200 + s1.len()].copy_from_slice(&s1);
        assert!(scan_tose_mdtp(&rom).is_empty());
    }
}
