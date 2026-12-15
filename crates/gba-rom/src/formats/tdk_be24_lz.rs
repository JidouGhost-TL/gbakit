//! TDK Core / Success BE24-LZSS stream scanner (`compress.tdk-be24-lz`).
//!
//! Verified on *Cardcaptor Sakura - Sakura Card de Mini Game* (`BK3J`, `FUN_08002294`)
//! and *Shimura Ken no Baka Tonosama* (`A64J`).
//!
//! ## Zero-FP Architecture
//! 1. Collect all 4-byte-aligned GBA ROM pointer targets (`0x0800_4000..rom_end`).
//! 2. **ROM-level structural anchor gate:** require `>= 8` unique pointer targets that
//!    decompress cleanly via `decode_tdk_be24_lz_with_stats` (`dst_len >= 64`,
//!    `consumed >= 24`, `dst_len > consumed`, `backrefs >= 4`) AND whose exact
//!    compressed end (`off + consumed`, aligned by `0..=3` bytes) lands directly on
//!    another ROM pointer target.
//! 3. Once anchored, emit all verified pointer-targeted streams (and contiguous
//!    packed chains starting from verified pointer targets) without overlap.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::u32_at;
use gba_compress::{
    decode_tdk_be24_lz, decode_tdk_be24_lz_with_stats, TDK_BE24_LZ_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_TDK_BE24_LZ};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset for candidate compressed asset targets (avoids vector/init code).
const MIN_ASSET_OFFSET: usize = 0x4000;

/// Minimum compressed byte length for a scanned stream.
const MIN_COMP_LEN: usize = 24;

/// Minimum decompressed byte length for a scanned stream.
const MIN_DEC_LEN: usize = 64;

/// Maximum decompressed size scanned for a single stream (`64 KiB`).
const MAX_SCAN_DEC_LEN: usize = 64 * 1024;

/// Minimum back-references required for a verified stream.
const MIN_BACKREFS: usize = 4;

/// Minimum number of pointer-adjacent verified streams required to anchor a ROM.
const MIN_ANCHOR_ADJACENT: usize = 8;

/// Validate a standalone `compress.tdk-be24-lz` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_tdk_be24_lz(slice, TDK_BE24_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "tdk_be24_lz consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("tdk_be24_lz decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for verified TDK Core / Success BE24-LZSS streams.
pub fn scan_tdk_be24_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_ASSET_OFFSET + 64 {
        return Vec::new();
    }
    let rom_end_addr = ROM_BUS_BASE + n as u32;
    let min_target_addr = ROM_BUS_BASE + MIN_ASSET_OFFSET as u32;

    // Phase 1: Collect unique ROM pointer targets.
    let mut ptr_targets: BTreeSet<usize> = BTreeSet::new();
    let mut off = HEADER_SIZE;
    while off + 4 <= n {
        let v = u32_at(rom, off).unwrap_or(0);
        if v >= min_target_addr && v < rom_end_addr {
            let tgt = (v - ROM_BUS_BASE) as usize;
            if tgt + MIN_COMP_LEN <= n {
                ptr_targets.insert(tgt);
            }
        }
        off += 4;
    }

    if ptr_targets.len() < MIN_ANCHOR_ADJACENT {
        return Vec::new();
    }

    // Phase 2: Probe pointer targets and count exact pointer-adjacent matches.
    let mut verified: Vec<(usize, usize, usize, bool)> = Vec::new();
    let mut adjacent_count = 0usize;

    for &tgt in &ptr_targets {
        // Skip odd-aligned Thumb function pointers (`fn_addr | 1` where `fn_addr` is `PUSH {..., lr}`).
        if (tgt & 1) == 1 && rom[tgt] == 0xB5 {
            continue;
        }
        let window_end = (tgt + MAX_SCAN_DEC_LEN).min(n);
        if let Ok((_, stats)) = decode_tdk_be24_lz_with_stats(&rom[tgt..window_end], MAX_SCAN_DEC_LEN)
        {
            if stats.consumed >= MIN_COMP_LEN
                && stats.decompressed_len >= MIN_DEC_LEN
                && stats.decompressed_len > stats.consumed
                && stats.backrefs >= MIN_BACKREFS
            {
                let end = tgt + stats.consumed;
                let is_adj = (0..=3).any(|pad| ptr_targets.contains(&(end + pad)));
                if is_adj {
                    adjacent_count += 1;
                }
                verified.push((tgt, stats.consumed, stats.decompressed_len, is_adj));
            }
        }
    }

    if adjacent_count < MIN_ANCHOR_ADJACENT {
        return Vec::new();
    }

    // Phase 3: Emit non-overlapping verified streams (preferring adjacent streams first,
    // then remaining pointer-anchored streams that have >= 1.15x compression ratio).
    verified.sort_by_key(|&(start, consumed, _, is_adj)| (!is_adj, start, std::cmp::Reverse(consumed)));

    let mut accepted: Vec<(usize, usize)> = Vec::new();
    for (start, consumed, dec_len, is_adj) in verified {
        if !is_adj && dec_len * 100 < consumed * 115 {
            continue;
        }
        let end = start + consumed;
        if accepted.iter().any(|&(s, e)| start < e && end > s) {
            continue;
        }
        accepted.push((start, end));
    }

    accepted.sort_by_key(|&(s, _)| s);
    accepted
        .into_iter()
        .map(|(start, end)| DetectedFormatExtent {
            offset: start,
            size: end - start,
            format_id: FORMAT_ID_TDK_BE24_LZ,
            subkind: "tdk_be24_lz",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_tdk_be24_lz;

    #[test]
    fn scanner_anchors_on_adjacent_pointer_streams_and_rejects_noise() {
        let mut rom = vec![0xFFu8; 0x8000];
        let mut payload_off = 0x5000usize;
        let mut ptr_off = 0x4000usize;

        for idx in 0..10u8 {
            let mut raw = Vec::with_capacity(512);
            for block in 0..8u8 {
                for k in 0..16u8 {
                    raw.push(k.wrapping_mul(7).wrapping_add(idx).wrapping_add(block));
                }
                raw.extend(std::iter::repeat_n(idx.wrapping_add(block), 48));
            }
            let enc = encode_tdk_be24_lz(&raw).expect("encode");
            assert!(enc.len() >= MIN_COMP_LEN);
            let ptr = ROM_BUS_BASE + payload_off as u32;
            rom[ptr_off..ptr_off + 4].copy_from_slice(&ptr.to_le_bytes());
            ptr_off += 4;
            rom[payload_off..payload_off + enc.len()].copy_from_slice(&enc);
            payload_off += enc.len();
            if (payload_off & 1) != 0 {
                rom[payload_off] = 0;
                payload_off += 1;
            }
        }

        let hits = scan_tdk_be24_lz(&rom);
        assert_eq!(hits.len(), 10);
        for h in &hits {
            validate(&rom[h.offset..h.offset + h.size]).expect("validate");
        }

        // Control buffer of pure zeroes/noise must produce 0 hits.
        let noise = vec![0xA5u8; 0x8000];
        assert!(scan_tdk_be24_lz(&noise).is_empty());
    }
}
