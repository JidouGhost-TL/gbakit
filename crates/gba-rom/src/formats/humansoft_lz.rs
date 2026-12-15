//! Human Soft Prefix-Code LZ77 asset parser, symmetric writer, and ROM scanner
//! (`compress.humansoft-lz`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u32_at, Result};
use gba_compress::{
    decode_humansoft_lz_with_stats, detect_humansoft_lz, encode_humansoft_lz, HumanSoftLzStats,
    HUMANSOFT_LZ_ARM_SIG, HUMANSOFT_LZ_MAX_OUTPUT, HUMANSOFT_LZ_MIN_LEN,
};

use super::{DetectedFormatExtent, FORMAT_ID_HUMANSOFT_LZ};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum uncompressed size for pointer-discovered ROM streams.
const MIN_SCAN_OUTPUT: usize = 64;

/// Minimum compressed size for pointer-discovered ROM streams.
const MIN_SCAN_CONSUMED: usize = 24;

/// Parsed standalone Human Soft Prefix-Code LZ77 stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanSoftLzAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: HumanSoftLzStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl HumanSoftLzAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_humansoft_lz_with_stats(&self.raw, HUMANSOFT_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`HumanSoftLzAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_humansoft_lz(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Human Soft Prefix-Code LZ77 stream at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<HumanSoftLzAsset> {
    let (outcome, stats) = decode_humansoft_lz_with_stats(slice, HUMANSOFT_LZ_MAX_OUTPUT)?;
    Ok(HumanSoftLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for pointer-referenced Human Soft Prefix-Code LZ77 streams.
pub fn scan_humansoft_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + HUMANSOFT_LZ_MIN_LEN {
        return found;
    }

    let has_arm_sig = rom
        .windows(HUMANSOFT_LZ_ARM_SIG.len())
        .any(|w| w == HUMANSOFT_LZ_ARM_SIG);

    let rom_end_addr = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut ptrs = BTreeSet::new();
    let mut off = 0usize;
    while off + 4 <= rom.len() {
        let Ok(val) = u32_at(rom, off) else {
            break;
        };
        if val >= ROM_BUS_BASE + (HEADER_SIZE as u32) && val < rom_end_addr {
            let target = (val - ROM_BUS_BASE) as usize;
            if target + HUMANSOFT_LZ_MIN_LEN <= rom.len() {
                ptrs.insert(target);
            }
        }
        off += 4;
    }

    let mut candidates = Vec::new();
    let mut last_end = 0usize;
    for target in ptrs {
        if target < last_end {
            continue;
        }
        let slice = &rom[target..];
        if !detect_humansoft_lz(slice) {
            continue;
        }
        if let Ok((outcome, stats)) = decode_humansoft_lz_with_stats(slice, HUMANSOFT_LZ_MAX_OUTPUT)
        {
            if outcome.bytes.len() >= MIN_SCAN_OUTPUT
                && stats.consumed >= MIN_SCAN_CONSUMED
                && stats.consumed < outcome.bytes.len()
            {
                candidates.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_HUMANSOFT_LZ,
                    subkind: "humansoft-lz",
                    offset: target,
                    size: stats.consumed,
                });
                last_end = target.saturating_add(stats.consumed);
            }
        }
    }

    // Require at least 2 verified Kraft-complete streams unless the ARM decompressor signature
    // is explicitly present in the ROM.
    if candidates.len() >= 2 || (has_arm_sig && !candidates.is_empty()) {
        found = candidates;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_humansoft_lz() {
        let mut rom = vec![0u8; 0x300];
        let mut sample = Vec::new();
        for i in 0..48u8 {
            sample.extend_from_slice(&[i, 0x10, 0x20, 0x30, 0x10, 0x20, 0x30, i]);
        }
        let asset = HumanSoftLzAsset::from_uncompressed(&sample).expect("encode");
        assert_eq!(asset.decode().expect("decode"), sample);
        let bytes = asset.to_bytes().expect("to_bytes");

        let off1 = rom.len();
        rom.extend_from_slice(&bytes);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let off2 = rom.len();
        rom.extend_from_slice(&bytes);

        // Write ROM pointers to both streams
        rom[0x200..0x204].copy_from_slice(&(ROM_BUS_BASE + off1 as u32).to_le_bytes());
        rom[0x204..0x208].copy_from_slice(&(ROM_BUS_BASE + off2 as u32).to_le_bytes());

        let hits = scan_humansoft_lz(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, off1);
        assert_eq!(hits[0].size, asset.consumed_end());
        assert_eq!(hits[1].offset, off2);
        assert_eq!(hits[1].size, asset.consumed_end());
    }

    #[test]
    fn rejects_noise() {
        let noise: Vec<u8> = (0..4096usize)
            .map(|i| ((i.wrapping_mul(1103515245).wrapping_add(12345)) >> 16) as u8)
            .collect();
        assert!(scan_humansoft_lz(&noise).is_empty());
    }
}
