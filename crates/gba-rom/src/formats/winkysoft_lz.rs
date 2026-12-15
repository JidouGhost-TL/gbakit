//! Winkysoft / Konami 13-bit Dual-Mode LZSS asset parser, symmetric writer, and
//! signature-gated self-relative bank ROM scanner (`compress.winkysoft-lz`).
//!
//! Verified from `BGIJ` (*Get Ride! Amdriver*) `FUN_08000e18` (decompressor) and `FUN_08001210`
//! (self-relative `u32` offset bank loader), shared across all 5 `comm-039` titles (`AIYJ`,
//! `BGIJ`, `BGJJ`, `AZEE`, `AM7J`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u32_at, Result};
use gba_compress::{
    decode_winkysoft_lz_with_stats, encode_winkysoft_lz, WinkysoftLzStats,
    WINKYSOFT_LZ_MAX_OUTPUT, WINKYSOFT_LZ_THUMB_SIG,
};

use super::{DetectedFormatExtent, FORMAT_ID_WINKYSOFT_LZ};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum uncompressed output accepted during ROM bank scanning.
const MIN_SCAN_OUTPUT: usize = 32;

/// Minimum compressed span accepted during ROM bank scanning.
const MIN_SCAN_CONSUMED: usize = 16;

/// Maximum self-relative `u32` table entry count accepted per bank.
const MAX_BANK_ENTRIES: usize = 4096;

/// Parsed standalone Winkysoft / Konami 13-bit Dual-Mode LZSS stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinkysoftLzAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: WinkysoftLzStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl WinkysoftLzAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_winkysoft_lz_with_stats(&self.raw, WINKYSOFT_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`WinkysoftLzAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_winkysoft_lz(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Winkysoft LZSS stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<WinkysoftLzAsset> {
    let (outcome, stats) = decode_winkysoft_lz_with_stats(slice, WINKYSOFT_LZ_MAX_OUTPUT)?;
    Ok(WinkysoftLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for Winkysoft LZSS streams indexed by self-relative `u32` offset banks.
///
/// Strictly gated on the presence of [`WINKYSOFT_LZ_THUMB_SIG`] in the ROM to guarantee 0% FP.
pub fn scan_winkysoft_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + WINKYSOFT_LZ_THUMB_SIG.len() {
        return found;
    }

    if !rom
        .windows(WINKYSOFT_LZ_THUMB_SIG.len())
        .any(|w| w == WINKYSOFT_LZ_THUMB_SIG)
    {
        return found;
    }

    let rom_end_addr = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut bank_ptrs = BTreeSet::new();
    let mut off = 0usize;
    while off + 4 <= rom.len() {
        let Ok(val) = u32_at(rom, off) else {
            break;
        };
        if val >= ROM_BUS_BASE + (HEADER_SIZE as u32) && val < rom_end_addr && (val & 3) == 0 {
            let target = (val - ROM_BUS_BASE) as usize;
            if target + 16 <= rom.len() {
                bank_ptrs.insert(target);
            }
        }
        off += 4;
    }

    let mut stream_targets = BTreeSet::new();
    for boff in bank_ptrs {
        let Ok(first) = u32_at(rom, boff) else {
            continue;
        };
        let first = first as usize;
        if first < 8 || (first & 3) != 0 {
            continue;
        }
        let count = first / 4;
        if count > MAX_BANK_ENTRIES || boff + first + 8 > rom.len() {
            continue;
        }
        let mut prev_target = boff + first;
        let mut valid_bank = true;
        let mut bank_targets = Vec::with_capacity(count);
        for i in 0..count {
            let Ok(rel) = u32_at(rom, boff + i * 4) else {
                valid_bank = false;
                break;
            };
            let Some(t) = (boff + i * 4).checked_add(rel as usize) else {
                valid_bank = false;
                break;
            };
            if t < prev_target || t > rom.len() {
                valid_bank = false;
                break;
            }
            prev_target = t;
            bank_targets.push(t);
        }
        if valid_bank {
            for t in bank_targets {
                if t + MIN_SCAN_CONSUMED <= rom.len() {
                    stream_targets.insert(t);
                }
            }
        }
    }

    let mut last_end = 0usize;
    for target in stream_targets {
        if target < last_end {
            continue;
        }
        if let Ok((outcome, stats)) =
            decode_winkysoft_lz_with_stats(&rom[target..], WINKYSOFT_LZ_MAX_OUTPUT)
        {
            if outcome.bytes.len() >= MIN_SCAN_OUTPUT
                && stats.consumed >= MIN_SCAN_CONSUMED
                && stats.consumed < outcome.bytes.len()
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_WINKYSOFT_LZ,
                    subkind: "winkysoft-lz",
                    offset: target,
                    size: stats.consumed,
                });
                last_end = target.saturating_add(stats.consumed);
            }
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_winkysoft_lz() {
        let mut rom = vec![0u8; 0x300];
        // Embed Thumb decompressor signature
        rom[0x180..0x180 + WINKYSOFT_LZ_THUMB_SIG.len()].copy_from_slice(&WINKYSOFT_LZ_THUMB_SIG);

        let mut sample = Vec::new();
        for i in 0..32u8 {
            sample.extend_from_slice(&[i, 0xAA, 0xBB, 0xCC, 0xAA, 0xBB, 0xCC, i]);
        }
        let asset = WinkysoftLzAsset::from_uncompressed(&sample).expect("encode");
        assert_eq!(asset.decode().expect("decode"), sample);
        let bytes = asset.to_bytes().expect("to_bytes");

        // Build a 2-entry self-relative u32 offset bank at 0x300
        let bank_off = rom.len();
        let s0_off = bank_off + 8;
        let s1_off = s0_off + bytes.len();
        rom.extend_from_slice(&((s0_off - bank_off) as u32).to_le_bytes());
        rom.extend_from_slice(&((s1_off - (bank_off + 4)) as u32).to_le_bytes());
        rom.extend_from_slice(&bytes);
        rom.extend_from_slice(&bytes);

        // Pointer to the bank at 0x200
        rom[0x200..0x204].copy_from_slice(&(ROM_BUS_BASE + bank_off as u32).to_le_bytes());

        let hits = scan_winkysoft_lz(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, s0_off);
        assert_eq!(hits[0].size, bytes.len());
        assert_eq!(hits[1].offset, s1_off);
        assert_eq!(hits[1].size, bytes.len());
    }

    #[test]
    fn rejects_rom_without_signature() {
        let noise: Vec<u8> = (0..4096usize)
            .map(|i| ((i.wrapping_mul(1103515245).wrapping_add(12345)) >> 16) as u8)
            .collect();
        assert!(scan_winkysoft_lz(&noise).is_empty());
    }
}
