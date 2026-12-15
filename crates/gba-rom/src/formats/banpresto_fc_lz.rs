//! Banpresto `0xFC` Pattern-RLE + Absolute-Offset LZ scanner (`compress.banpresto-fc-lz`).
//!
//! Verified on *Dragon Drive - World D Break* (`A5GJ`, `FUN_08113afc` / `FUN_08113c44`),
//! recovering `1,913+` strictly adjacent compressed graphics/tilemap/palette streams.
//!
//! ## Zero-FP Architecture
//! 1. Collect all 4-byte-aligned GBA ROM pointer targets (`0x0802_0000..rom_end`).
//! 2. **ROM-level structural anchor gate:** require `>= 10` unique pointer targets that
//!    decompress cleanly via `decode_banpresto_fc_lz_with_stats` with:
//!    - `decompressed_len >= 256` and `(decompressed_len % 32) == 0` (GBA VRAM/palette alignment),
//!    - `decompressed_len > consumed`,
//!    - `fc_backrefs >= 2` AND `pat_repeats >= 3` (proving active use of both codec opcodes),
//!    - exact 0-byte adjacency (`ptr_targets.contains(&(tgt + consumed))`).
//! 3. Once anchored, emit all verified non-overlapping streams (strictly adjacent streams
//!    with 32-byte-aligned output `>= 32 B`, plus high-confidence non-adjacent pointer
//!    targets with `consumed >= 32`, `decompressed_len >= 256`, `fc_backrefs >= 2`,
//!    `pat_repeats >= 3`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::u32_at;
use gba_compress::{
    decode_banpresto_fc_lz, decode_banpresto_fc_lz_with_stats, BANPRESTO_FC_LZ_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_BANPRESTO_FC_LZ};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset for candidate asset targets (skips init/engine code).
const MIN_ASSET_OFFSET: usize = 0x2_0000;

/// Maximum decompressed size scanned for a single stream (`64 KiB`).
const MAX_SCAN_DEC_LEN: usize = 64 * 1024;

/// Maximum compressed scan window for a single stream (`64 KiB`).
const MAX_SCAN_COMP_WINDOW: usize = 64 * 1024;

/// Minimum strict adjacent anchor streams required to unlock a ROM.
const MIN_ANCHOR_STRICT: usize = 10;

/// Validate a standalone `compress.banpresto-fc-lz` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec =
        decode_banpresto_fc_lz(slice, BANPRESTO_FC_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "banpresto_fc_lz consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("banpresto_fc_lz decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Banpresto `0xFC` Pattern-RLE + Abs-LZ streams.
pub fn scan_banpresto_fc_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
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
            if tgt + 4 <= n {
                ptr_targets.insert(tgt);
            }
        }
        off += 4;
    }

    if ptr_targets.len() < MIN_ANCHOR_STRICT {
        return Vec::new();
    }

    // Phase 2: Probe pointer targets and count strict adjacent anchors.
    let mut strict_anchors = 0usize;
    // (start, consumed, is_strict_anchor, is_adjacent)
    let mut candidates: Vec<(usize, usize, bool, bool)> = Vec::new();

    for &tgt in &ptr_targets {
        // Skip odd-aligned Thumb function pointers (`fn_addr | 1` where `fn_addr` is `PUSH {..., lr}`).
        if (tgt & 1) == 1 && rom[tgt] == 0xB5 {
            continue;
        }
        let window_end = (tgt + MAX_SCAN_COMP_WINDOW).min(n);
        if let Ok((_, stats)) =
            decode_banpresto_fc_lz_with_stats(&rom[tgt..window_end], MAX_SCAN_DEC_LEN)
        {
            if stats.decompressed_len < 32 || (stats.decompressed_len % 32) != 0 {
                continue;
            }
            let end = tgt + stats.consumed;
            let is_adj = ptr_targets.contains(&end);
            let is_strict = stats.decompressed_len >= 256
                && stats.decompressed_len > stats.consumed
                && stats.fc_backrefs >= 2
                && stats.pat_repeats >= 3;

            if is_adj && is_strict {
                strict_anchors += 1;
                candidates.push((tgt, stats.consumed, true, true));
            } else if is_adj
                && stats.consumed >= 16
                && (stats.decompressed_len >= 32)
                && (stats.pat_repeats >= 1 || stats.decompressed_len == 32)
            {
                candidates.push((tgt, stats.consumed, false, true));
            } else if is_strict && stats.consumed >= 32 && (tgt & 1) == 0 {
                candidates.push((tgt, stats.consumed, true, false));
            }
        }
    }

    if strict_anchors < MIN_ANCHOR_STRICT {
        return Vec::new();
    }

    // Phase 3: Prefer strict adjacent streams first, then adjacent palettes/tables, then
    // non-adjacent strict streams; enforce strict non-overlap.
    candidates.sort_by_key(|&(start, consumed, is_strict, is_adj)| {
        let rank = match (is_adj, is_strict) {
            (true, true) => 0u8,
            (true, false) => 1u8,
            (false, true) => 2u8,
            (false, false) => 3u8,
        };
        (rank, start, std::cmp::Reverse(consumed))
    });

    let mut accepted: Vec<(usize, usize)> = Vec::new();
    for (start, consumed, _, _) in candidates {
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
            format_id: FORMAT_ID_BANPRESTO_FC_LZ,
            subkind: "banpresto_fc_lz",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_banpresto_fc_lz;

    #[test]
    fn scanner_anchors_on_strict_adjacent_streams_and_rejects_noise() {
        let mut rom = vec![0xFFu8; 0x3_0000];
        let mut payload_off = 0x2_2000usize;
        let mut ptr_off = 0x2_0000usize;

        for idx in 0..12u8 {
            let mut raw = Vec::with_capacity(512);
            raw.extend_from_slice(&[idx, idx.wrapping_add(1), 0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
            raw.extend(std::iter::repeat_n(0x00, 64));
            raw.extend_from_slice(&[idx, idx.wrapping_add(1), 0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
            raw.extend(std::iter::repeat_n(0xAA, 64));
            raw.extend_from_slice(&[idx, idx.wrapping_add(1), 0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
            raw.extend(std::iter::repeat_n(0x55, 64));
            while raw.len() < 512 {
                raw.push(0x00);
            }
            let enc = encode_banpresto_fc_lz(&raw).expect("encode");
            let ptr = ROM_BUS_BASE + payload_off as u32;
            rom[ptr_off..ptr_off + 4].copy_from_slice(&ptr.to_le_bytes());
            ptr_off += 4;
            rom[payload_off..payload_off + enc.len()].copy_from_slice(&enc);
            payload_off += enc.len();
        }
        // Final sentinel pointer right at payload_off so the last stream is also adjacent.
        let end_ptr = ROM_BUS_BASE + payload_off as u32;
        rom[ptr_off..ptr_off + 4].copy_from_slice(&end_ptr.to_le_bytes());

        let hits = scan_banpresto_fc_lz(&rom);
        assert_eq!(hits.len(), 12);
        for h in &hits {
            validate(&rom[h.offset..h.offset + h.size]).expect("validate");
        }

        let noise = vec![0x33u8; 0x3_0000];
        assert!(scan_banpresto_fc_lz(&noise).is_empty());
    }
}
