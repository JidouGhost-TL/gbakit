//! Razorback Developments Compact PuCrunch (`compress.razorback-pucrunch`) parser,
//! symmetric writer, and 0%-FP ROM scanner.
//!
//! Clean-room verified from ARM IWRAM disassembly at `BKNE 0x083ED778..0x083EDAA4` and matched
//! across *LEGO Knights' Kingdom* (`BKNE`), *2-in-1: LEGO Knights' Kingdom + Bionicle* (`BL5P`),
//! *Bionicle: Maze of Shadows* (`BILE`), and *Atomic Betty* (`BAWE`).

#![forbid(unsafe_code)]

use formatkit_core::Result;
use gba_compress::{
    decode_razorback_pucrunch_with_stats, encode_razorback_pucrunch, RazorbackPuCrunchStats,
    RAZORBACK_PUCRUNCH_ARM_SIG, RAZORBACK_PUCRUNCH_HEADER_LEN, RAZORBACK_PUCRUNCH_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_RAZORBACK_PUCRUNCH};
use crate::HEADER_SIZE;

/// Minimum decompressed output size (`32` bytes) accepted by the ROM scanner.
pub const RAZORBACK_PUCRUNCH_MIN_SCAN_OUTPUT: usize = 32;

/// Minimum compressed byte length (`16` bytes) accepted by the ROM scanner.
pub const RAZORBACK_PUCRUNCH_MIN_SCAN_COMP: usize = 16;

/// Parsed Razorback Compact PuCrunch stream asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RazorbackPuCrunchAsset {
    /// Raw compressed bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Decode-time statistics and parsed 6-byte header + RLE table.
    pub stats: RazorbackPuCrunchStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl RazorbackPuCrunchAsset {
    /// Exact consumed byte length of this compressed stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) =
            decode_razorback_pucrunch_with_stats(&self.raw, RAZORBACK_PUCRUNCH_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a [`RazorbackPuCrunchAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_razorback_pucrunch(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly verify a Razorback Compact PuCrunch stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<RazorbackPuCrunchAsset> {
    let (outcome, stats) =
        decode_razorback_pucrunch_with_stats(slice, RAZORBACK_PUCRUNCH_MAX_OUTPUT)?;
    Ok(RazorbackPuCrunchAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM for verified 0%-FP Razorback Compact PuCrunch streams.
///
/// Gated by the exact 32-byte ARM header-loader signature [`RAZORBACK_PUCRUNCH_ARM_SIG`]
/// so non-Razorback ROMs return immediately with `0` false positives.
pub fn scan_razorback_pucrunch(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + RAZORBACK_PUCRUNCH_HEADER_LEN + 2 {
        return found;
    }
    if !rom
        .windows(RAZORBACK_PUCRUNCH_ARM_SIG.len())
        .any(|w| w == RAZORBACK_PUCRUNCH_ARM_SIG)
    {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + 8 <= rom.len() {
        let esc = rom[pos];
        let esc_bits = rom[pos + 1];
        let max_gamma = rom[pos + 2];
        let max1_gamma = rom[pos + 3];
        let extra_bits = rom[pos + 4];
        let rle_count = rom[pos + 5];

        if (5..=8).contains(&max_gamma)
            && max1_gamma == (1u8 << (max_gamma - 1))
            && esc_bits <= 6
            && u16::from(esc) < (1u16 << esc_bits)
            && extra_bits <= 7
            && rle_count <= 32
        {
            if let Ok((outcome, _)) =
                decode_razorback_pucrunch_with_stats(&rom[pos..], 512 * 1024)
            {
                if outcome.bytes.len() >= RAZORBACK_PUCRUNCH_MIN_SCAN_OUTPUT
                    && outcome.consumed >= RAZORBACK_PUCRUNCH_MIN_SCAN_COMP
                    && outcome.consumed < outcome.bytes.len()
                {
                    found.push(DetectedFormatExtent {
                        offset: pos,
                        size: outcome.consumed,
                        format_id: FORMAT_ID_RAZORBACK_PUCRUNCH,
                        subkind: "razorback_pucrunch",
                    });
                    pos += outcome.consumed;
                    continue;
                }
            }
        }
        pos += 1;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_gated_scan() {
        let mut payload = Vec::new();
        for i in 0u8..32 {
            payload.extend_from_slice(&[i, i, i, i, i, i, i, i]);
        }
        let asset = RazorbackPuCrunchAsset::from_uncompressed(&payload).expect("encode");
        assert_eq!(asset.decode().expect("decode"), payload);
        assert_eq!(asset.to_bytes().expect("to_bytes"), asset.raw);

        // Without ARM signature: 0 detections.
        let mut rom = vec![0u8; 0x400];
        rom[0x200..0x200 + asset.raw.len()].copy_from_slice(&asset.raw);
        assert!(scan_razorback_pucrunch(&rom).is_empty());

        // With ARM signature: exact detection.
        rom[0x100..0x100 + RAZORBACK_PUCRUNCH_ARM_SIG.len()]
            .copy_from_slice(&RAZORBACK_PUCRUNCH_ARM_SIG);
        let hits = scan_razorback_pucrunch(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, asset.raw.len());
    }
}
