//! Will / comm-010 / Battle B-Daman 4-method compressed stream parser, symmetric writer, and
//! engine-gated 0%-FP ROM scanner (`compress.will-pack`).
//!
//! Strictly gated on the shared 26-byte Method 3 (`BitLz77`) and 18-byte Method 1 (`Lzss16`)
//! Thumb decompressor signatures verified across *Battle B-Daman - Fire Spirits!* (`BBME`),
//! *Legend of Dynamic - Goushouden* (`AVDJ`), *Hime Kishi Monogatari - Princess Blue* (`A3HJ`),
//! and sibling `comm-010` titles (`BPDJ`, `APJJ`, `BDLJ`, `BPQJ`, `B3PJ`, `APUJ`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_will_pack_with_stats, encode_will_pack, WillPackMethod, WillPackStats,
    WILL_PACK_HEADER32_LEN, WILL_PACK_MAX_OUTPUT,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_WILL_PACK};
use crate::HEADER_SIZE;

/// 26-byte Thumb signature from the Will-Pack Method 3 (`BitLz77`) long-match branch
/// (`BBME` `0x080C2AAE`, `AVDJ` `0x08001DFA`).
pub const WILL_PACK_M3_SIG: [u8; 26] = [
    0x0D, 0xE0, 0x0C, 0x20, 0xFF, 0xF7, 0xA3, 0xFF, 0x07, 0x49, 0x44, 0x18, 0x0B, 0x20, 0xFF,
    0xF7, 0x9E, 0xFF, 0x29, 0x1A, 0x01, 0x39, 0x28, 0x1C, 0x22, 0x1C,
];

/// 18-byte Thumb prologue from the Will-Pack Method 1 (`Lzss16`) decompressor
/// (`BBME` `0x080C2B28`, `AVDJ` `0x08002E64`).
pub const WILL_PACK_M1_SIG: [u8; 18] = [
    0xF0, 0xB5, 0x57, 0x46, 0x4E, 0x46, 0x45, 0x46, 0xE0, 0xB4, 0x85, 0xB0, 0x01, 0x90, 0x00,
    0x91, 0x02, 0x92,
];

const MIN_SCAN_ORIG_SIZE: usize = 32;
const MAX_SCAN_ORIG_SIZE: usize = 256 * 1024;
const MIN_SCAN_COMP_SIZE: usize = 12;

/// Detect whether `rom` embeds the Will-Pack 4-method decompressor engine.
#[must_use]
pub fn detect_will_pack_engine(rom: &[u8]) -> bool {
    rom.windows(WILL_PACK_M3_SIG.len())
        .any(|w| w == WILL_PACK_M3_SIG)
        && rom
            .windows(WILL_PACK_M1_SIG.len())
            .any(|w| w == WILL_PACK_M1_SIG)
}

/// Parsed standalone 32-bit-header Will-Pack stream (`compress.will-pack`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WillPackAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: WillPackStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl WillPackAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw uncompressed bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_will_pack_with_stats(&self.raw, WILL_PACK_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Compress raw bytes into a [`WillPackAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_will_pack(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a 32-bit-header Will-Pack stream at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<WillPackAsset> {
    let (outcome, stats) = decode_will_pack_with_stats(slice, WILL_PACK_MAX_OUTPUT)?;
    if stats.orig_size == 0 || outcome.consumed < WILL_PACK_HEADER32_LEN {
        return Err(Error::InvalidField {
            what: "will_pack_stream",
            value: stats.orig_size as u64,
        });
    }
    Ok(WillPackAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

fn validate_stream_at(rom: &[u8], off: usize) -> Option<WillPackStats> {
    if off + WILL_PACK_HEADER32_LEN + 4 > rom.len() {
        return None;
    }
    let method_byte = rom[off + 3];
    if !matches!(method_byte, 1..=3) {
        return None;
    }
    let orig_size = usize::from(rom[off])
        | (usize::from(rom[off + 1]) << 8)
        | (usize::from(rom[off + 2]) << 16);
    if !(MIN_SCAN_ORIG_SIZE..=MAX_SCAN_ORIG_SIZE).contains(&orig_size) {
        return None;
    }

    let (_, stats) = decode_will_pack_with_stats(&rom[off..], MAX_SCAN_ORIG_SIZE).ok()?;
    if stats.consumed < MIN_SCAN_COMP_SIZE {
        return None;
    }
    match stats.method {
        WillPackMethod::Raw => return None,
        WillPackMethod::Lzss16 | WillPackMethod::BitLz77 => {
            if stats.match_ops < 2 || stats.consumed >= stats.orig_size {
                return None;
            }
        }
        WillPackMethod::Lh5 => {
            if stats.consumed > stats.orig_size + 64 {
                return None;
            }
        }
    }
    Some(stats)
}

/// Scan a GBA ROM image for engine-gated, fully decompression-verified Will-Pack streams.
#[must_use]
pub fn scan_will_pack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 64 || !detect_will_pack_engine(rom) {
        return Vec::new();
    }

    let rom_end_addr = 0x0800_0000u32 + rom.len() as u32;
    let mut seeds = BTreeSet::new();
    for &chunk in rom[HEADER_SIZE..].as_chunks::<4>().0 {
        let addr = u32::from_le_bytes(chunk);
        if addr >= 0x0800_0000 + HEADER_SIZE as u32 && addr + 16 < rom_end_addr {
            seeds.insert((addr - 0x0800_0000) as usize);
        }
    }

    let mut raw_hits: Vec<(usize, usize, WillPackStats)> = Vec::new();
    let mut visited = BTreeSet::new();

    for seed in seeds {
        if visited.contains(&seed) {
            continue;
        }
        let Some(first_stats) = validate_stream_at(rom, seed) else {
            continue;
        };
        let mut cur = seed;
        let mut cur_stats = first_stats;
        loop {
            if !visited.insert(cur) {
                break;
            }
            let end = cur + cur_stats.consumed;
            raw_hits.push((cur, end, cur_stats));

            // Follow tightly packed contiguous streams (byte-adjacent or 4-byte aligned).
            let next_byte = end;
            let next_aligned = align_up_4(end);
            if !visited.contains(&next_byte) {
                if let Some(ns) = validate_stream_at(rom, next_byte) {
                    cur = next_byte;
                    cur_stats = ns;
                    continue;
                }
            }
            if next_aligned != next_byte
                && !visited.contains(&next_aligned)
                && rom[end..next_aligned].iter().all(|&b| b == 0 || b == 0xFF)
            {
                if let Some(ns) = validate_stream_at(rom, next_aligned) {
                    cur = next_aligned;
                    cur_stats = ns;
                    continue;
                }
            }
            break;
        }
    }

    raw_hits.sort_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));

    let mut out = Vec::new();
    let mut max_end = 0usize;
    for (start, end, stats) in raw_hits {
        if start < max_end {
            continue;
        }
        max_end = end;
        let subkind = match stats.method {
            WillPackMethod::Raw => "will_pack_raw",
            WillPackMethod::Lzss16 => "will_pack_lzss16",
            WillPackMethod::Lh5 => "will_pack_lh5",
            WillPackMethod::BitLz77 => "will_pack_bit_lz77",
        };
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_WILL_PACK,
            offset: start,
            size: end - start,
            subkind,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_rejects_rom_without_engine_signature() {
        let mut rom = vec![0u8; 4096];
        let payload = encode_will_pack(&[0x42u8; 256]).expect("encode");
        rom[0x400..0x400 + payload.len()].copy_from_slice(&payload);
        rom[0x200..0x204].copy_from_slice(&(0x0800_0400u32).to_le_bytes());
        assert!(scan_will_pack(&rom).is_empty());
    }

    #[test]
    fn scanner_detects_pointer_and_chained_streams_when_gated() {
        let mut rom = vec![0u8; 4096];
        rom[0x100..0x100 + WILL_PACK_M3_SIG.len()].copy_from_slice(&WILL_PACK_M3_SIG);
        rom[0x140..0x140 + WILL_PACK_M1_SIG.len()].copy_from_slice(&WILL_PACK_M1_SIG);
        let mut d1 = Vec::new();
        let mut d2 = Vec::new();
        for i in 0u8..8 {
            d1.extend_from_slice(b"BATTLE B-DAMAN FIRE SPIRITS! ");
            d1.push(i);
            d2.extend_from_slice(b"LEGEND OF DYNAMIC GOUSHOUDEN ");
            d2.push(i);
        }
        let p1 = encode_will_pack(&d1).expect("encode 1");
        let p2 = encode_will_pack(&d2).expect("encode 2");
        rom[0x400..0x400 + p1.len()].copy_from_slice(&p1);
        rom[0x400 + p1.len()..0x400 + p1.len() + p2.len()].copy_from_slice(&p2);
        rom[0x200..0x204].copy_from_slice(&(0x0800_0400u32).to_le_bytes());

        let hits = scan_will_pack(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, p1.len());
        assert_eq!(hits[1].offset, 0x400 + p1.len());
        assert_eq!(hits[1].size, p2.len());
    }
}
