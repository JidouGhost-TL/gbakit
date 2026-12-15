//! Tonkin House Variable-Width MSB-Bitstream LZ77 scanner (`compress.tonkinhouse-lz`).
//!
//! Verified on *Hime Kishi Monogatari: Princess Blue* (`A3HJ`, `~635` streams, `~911 KiB` net-new
//! dark, `0` FP across control ROMs).
//!
//! Collects unique 2-byte aligned ROM pointer targets and **fully decompresses** each candidate
//! via [`gba_compress::decode_tonkinhouse_lz`] (`u32_le` header) or
//! [`gba_compress::decode_tonkinhouse_lz_u16`] (`u16_le` header `< 0x8000`), requiring:
//! - even uncompressed length in `32..=131072` bytes,
//! - genuine compression (`decoded_len * 10 >= consumed * 12`, `consumed >= 16`), and
//! - ROM-level consensus (`>= 24` verified streams totaling `>= 32 KiB` with `>= 35%` tight
//!   inter-stream packing within `<= 32` bytes).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use gba_compress::{
    decode_tonkinhouse_lz, decode_tonkinhouse_lz_u16, TONKINHOUSE_LZ_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_TONKINHOUSE_LZ};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum uncompressed byte length accepted by the scanner.
const MIN_UNCOMP_LEN: usize = 32;

/// Maximum uncompressed byte length accepted by the scanner (`128 KiB`).
const MAX_UNCOMP_LEN: usize = 128 * 1024;

/// Minimum compressed byte length accepted by the scanner.
const MIN_COMP_LEN: usize = 16;

/// Minimum verified streams per ROM for consensus acceptance.
const MIN_ROM_STREAM_COUNT: usize = 24;

/// Minimum total verified compressed bytes per ROM for consensus acceptance (`32 KiB`).
const MIN_ROM_TOTAL_BYTES: usize = 32 * 1024;

/// Validate a standalone `compress.tonkinhouse-lz` slice (`u32_le` or `u16_le` header).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if let Ok(dec) = decode_tonkinhouse_lz(slice, TONKINHOUSE_LZ_MAX_OUTPUT) {
        if dec.consumed == slice.len() && !dec.bytes.is_empty() {
            return Ok(());
        }
    }
    if let Ok(dec) = decode_tonkinhouse_lz_u16(slice, TONKINHOUSE_LZ_MAX_OUTPUT) {
        if dec.consumed == slice.len() && !dec.bytes.is_empty() {
            return Ok(());
        }
    }
    Err("tonkinhouse_lz failed exact u32/u16 slice validation".to_string())
}

/// Scan a GBA ROM image for verified Tonkin House variable-width MSB-bitstream LZ77 streams.
pub fn scan_tonkinhouse_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_ROM_TOTAL_BYTES {
        return Vec::new();
    }

    let rom_end_bus = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let min_target_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);

    // Collect unique 2-byte aligned ROM pointer targets.
    let mut ptrs: BTreeSet<usize> = BTreeSet::new();
    let mut pos = HEADER_SIZE & !3;
    while pos + 4 <= rom.len() {
        let v = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        if v >= min_target_bus && v < rom_end_bus && (v & 1) == 0 {
            let target = (v - ROM_BUS_BASE) as usize;
            if target + MIN_COMP_LEN <= rom.len() {
                ptrs.insert(target);
            }
        }
        pos += 4;
    }

    let mut candidates: Vec<(usize, usize, &'static str)> = Vec::new();

    for p in ptrs {
        // 1. Try u32_le header variant (FUN_080078b4).
        if p + 8 <= rom.len() {
            let usz = u32::from_le_bytes([rom[p], rom[p + 1], rom[p + 2], rom[p + 3]]) as usize;
            if (MIN_UNCOMP_LEN..=MAX_UNCOMP_LEN).contains(&usz) && (usz & 1) == 0 {
                let end = (p + usz + 4).min(rom.len());
                if let Ok(dec) = decode_tonkinhouse_lz(&rom[p..end], MAX_UNCOMP_LEN) {
                    if dec.consumed >= MIN_COMP_LEN && dec.bytes.len() * 10 >= dec.consumed * 12 {
                        candidates.push((p, dec.consumed, "tonkinhouse_lz_u32"));
                        continue;
                    }
                }
            }
        }

        // 2. Try u16_le header variant (FUN_08007828, `< 0x8000`).
        if p + 6 <= rom.len() {
            let usz16 = u16::from_le_bytes([rom[p], rom[p + 1]]) as usize;
            if (MIN_UNCOMP_LEN..0x8000).contains(&usz16) && (usz16 & 1) == 0 {
                let end = (p + usz16 + 2).min(rom.len());
                if let Ok(dec) = decode_tonkinhouse_lz_u16(&rom[p..end], MAX_UNCOMP_LEN) {
                    if dec.consumed >= MIN_COMP_LEN && dec.bytes.len() * 10 >= dec.consumed * 12 {
                        candidates.push((p, dec.consumed, "tonkinhouse_lz_u16"));
                    }
                }
            }
        }
    }

    if candidates.len() < MIN_ROM_STREAM_COUNT {
        return Vec::new();
    }

    // Deduplicate overlapping spans (keep earliest / non-overlapping).
    candidates.sort_by_key(|&(start, _, _)| start);
    let mut hits: Vec<DetectedFormatExtent> = Vec::with_capacity(candidates.len());
    let mut last_end = 0usize;
    for (start, size, subkind) in candidates {
        if start < last_end {
            continue;
        }
        hits.push(DetectedFormatExtent {
            offset: start,
            size,
            format_id: FORMAT_ID_TONKINHOUSE_LZ,
            subkind,
        });
        last_end = start + size;
    }

    let total_bytes: usize = hits.iter().map(|h| h.size).sum();
    if hits.len() < MIN_ROM_STREAM_COUNT || total_bytes < MIN_ROM_TOTAL_BYTES {
        return Vec::new();
    }

    // Tight-packing consensus gate: at least 35% of streams must be adjacent (within <= 32 bytes)
    // to another verified stream, eliminating coincidental isolated pointer matches.
    let mut adjacent = 0usize;
    for i in 0..hits.len() {
        let prev_close = i > 0 && hits[i].offset.saturating_sub(hits[i - 1].offset + hits[i - 1].size) <= 32;
        let next_close = i + 1 < hits.len()
            && hits[i + 1].offset.saturating_sub(hits[i].offset + hits[i].size) <= 32;
        if prev_close || next_close {
            adjacent += 1;
        }
    }
    if adjacent * 100 < hits.len() * 35 {
        return Vec::new();
    }

    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_tonkinhouse_lz;

    #[test]
    fn scans_synthetic_tonkinhouse_lz_rom() {
        let mut rom2 = vec![0u8; 0x400];
        let mut ptrs2 = Vec::new();
        for k in 0..30usize {
            let off = rom2.len();
            ptrs2.push(off);
            let mut raw = Vec::with_capacity(4096);
            let mut x = (0x1234_5678u32).wrapping_add(k as u32 * 97);
            for _ in 0..512usize {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                let b0 = (x >> 24) as u8;
                let b1 = (x >> 16) as u8;
                raw.extend_from_slice(&[b0, b1, b0, 0, 0, 0, 0, 0]);
            }
            let enc = encode_tonkinhouse_lz(&raw).unwrap();
            rom2.extend_from_slice(&enc);
            while (rom2.len() & 1) != 0 {
                rom2.push(0);
            }
        }
        while (rom2.len() & 3) != 0 {
            rom2.push(0);
        }
        for p in &ptrs2 {
            rom2.extend_from_slice(&(ROM_BUS_BASE + *p as u32).to_le_bytes());
        }

        let hits = scan_tonkinhouse_lz(&rom2);
        assert_eq!(hits.len(), 30);
        for h in &hits {
            assert!(validate(&rom2[h.offset..h.offset + h.size]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_zero_and_random_buffers() {
        assert!(scan_tonkinhouse_lz(&vec![0u8; 65536]).is_empty());
        let mut prng = vec![0u8; 65536];
        let mut x = 0x55AA_33CCu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_tonkinhouse_lz(&prng).is_empty());
    }
}
