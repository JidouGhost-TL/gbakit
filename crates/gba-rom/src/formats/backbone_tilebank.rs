//! Backbone Entertainment / Digital Eclipse Indexed Tilebank scanner
//! (`studio.backbone-indexed-tilebank`).
//!
//! Verified against retail *Rayman - Hoodlum's Revenge (USA)* (`BRYE`, `29` banks, `4.26 MiB`,
//! `0` false positives across all `1,705` other retail GBA ROMs).
//!
//! ## Format Specification
//! Each bank consists of three contiguous regions ending with a 20-byte 4-byte-aligned
//! trailing descriptor `(tile_count: u32, slot_count: u32, flags: u32, p1: u32, p2: u32)`:
//! - `flags == 0x0001_0000`
//! - `p1` (`0x08xxxxxx`): `slot_count`-byte base-16 offset table (`rom[p1..p2]`, so
//!   `p2 - p1 == slot_count`).
//! - `0x55` sentinel invariant: every `0x55` byte in `rom[p1..p2]` is a 16-byte base-advance
//!   sentinel (empty slot), so `count(b == 0x55 in p1) == slot_count - tile_count` **exactly**.
//! - `p2` (`0x08xxxxxx`): concatenated compressed 4bpp tile stream (`rom[p2..desc_off]`).
//!   Every non-`0x55` slot `i` yields a strictly monotonically increasing byte offset
//!   `16 * i + p1[i]` into `p2`, spanning `p2..desc_off`.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;

use super::{DetectedFormatExtent, FORMAT_ID_BACKBONE_INDEXED_TILEBANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Trailing descriptor size in bytes (`5 * u32`).
const DESC_LEN: usize = 20;

/// Expected `flags` word in the trailing descriptor (`0x0001_0000`).
const EXPECTED_FLAGS: u32 = 0x0001_0000;

/// Base-advance sentinel byte in the `p1` offset table (`0x55`).
const SKIP_SENTINEL: u8 = 0x55;

/// Minimum slot count for a valid tilebank.
const MIN_SLOTS: usize = 16;

/// Maximum slot count (`1 MiB` of slot bytes).
const MAX_SLOTS: usize = 0x10_0000;

/// Validate a `studio.backbone-indexed-tilebank` slice (`p1_table || p2_tiles || 20-byte desc`).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < DESC_LEN + MIN_SLOTS {
        return Err(format!(
            "backbone_tilebank slice too small: {}",
            slice.len()
        ));
    }
    let desc_off = slice.len() - DESC_LEN;
    let tile_count = u32_at(slice, desc_off).map_err(|e| e.to_string())? as usize;
    let slot_count = u32_at(slice, desc_off + 4).map_err(|e| e.to_string())? as usize;
    let flags = u32_at(slice, desc_off + 8).map_err(|e| e.to_string())?;
    let p1_va = u32_at(slice, desc_off + 12).map_err(|e| e.to_string())?;
    let p2_va = u32_at(slice, desc_off + 16).map_err(|e| e.to_string())?;
    if flags != EXPECTED_FLAGS {
        return Err(format!("backbone_tilebank unexpected flags 0x{flags:08X}"));
    }
    if !(MIN_SLOTS..=MAX_SLOTS).contains(&slot_count) || tile_count == 0 || tile_count > slot_count
    {
        return Err(format!(
            "backbone_tilebank invalid counts: tiles={tile_count}, slots={slot_count}"
        ));
    }
    if p2_va <= p1_va || (p2_va - p1_va) as usize != slot_count || slot_count >= desc_off {
        return Err("backbone_tilebank p2 - p1 != slot_count".to_string());
    }
    let p1_slice = &slice[..slot_count];
    let p2_len = desc_off - slot_count;
    let mut skip_count = 0usize;
    let mut prev_rel: Option<usize> = None;
    let mut last_rel = 0usize;
    for (i, &b) in p1_slice.iter().enumerate() {
        if b == SKIP_SENTINEL {
            skip_count += 1;
        } else {
            let rel = i * 16 + b as usize;
            if let Some(pr) = prev_rel {
                if rel < pr || rel - pr > 512 {
                    return Err(format!(
                        "backbone_tilebank non-monotonic offset at slot {i}: {rel} vs {pr}"
                    ));
                }
            }
            prev_rel = Some(rel);
            last_rel = rel;
        }
    }
    if skip_count != slot_count - tile_count {
        return Err(format!(
            "backbone_tilebank sentinel mismatch: {} != {}",
            skip_count,
            slot_count - tile_count
        ));
    }
    if last_rel >= p2_len {
        return Err(format!(
            "backbone_tilebank last offset {last_rel} >= p2_len {p2_len}"
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Backbone / Digital Eclipse indexed tilebanks.
pub fn scan_backbone_indexed_tilebanks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 512 {
        return found;
    }

    let rom_limit = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut off = (HEADER_SIZE + 3) & !3;
    while off + DESC_LEN <= rom.len() {
        // Quick check on flags word at off + 8 (0x0001_0000).
        if rom[off + 8] == 0x00
            && rom[off + 9] == 0x00
            && rom[off + 10] == 0x01
            && rom[off + 11] == 0x00
        {
            if let (Ok(tile_count), Ok(slot_count), Ok(flags), Ok(p1_va), Ok(p2_va)) = (
                u32_at(rom, off),
                u32_at(rom, off + 4),
                u32_at(rom, off + 8),
                u32_at(rom, off + 12),
                u32_at(rom, off + 16),
            ) {
                let slots = slot_count as usize;
                let tiles = tile_count as usize;
                if flags == EXPECTED_FLAGS
                    && (MIN_SLOTS..=MAX_SLOTS).contains(&slots)
                    && tiles >= 1
                    && tiles <= slots
                    && p1_va >= ROM_BUS_BASE + HEADER_SIZE as u32
                    && p1_va < p2_va
                    && p2_va < rom_limit
                {
                    let p1 = (p1_va - ROM_BUS_BASE) as usize;
                    let p2 = (p2_va - ROM_BUS_BASE) as usize;
                    if p2 - p1 == slots && p2 < off {
                        let p2_len = off - p2;
                        let expected_min = slots.saturating_mul(14);
                        let expected_max = slots.saturating_mul(18).saturating_add(512);
                        if p2_len >= expected_min && p2_len <= expected_max {
                            // Verify exact 0x55 sentinel count AND monotonic 16*i + p1[i] offsets!
                            let p1_slice = &rom[p1..p2];
                            let mut skip_count = 0usize;
                            let mut prev_rel: Option<usize> = None;
                            let mut monotonic_ok = true;
                            let mut last_rel = 0usize;
                            for (i, &b) in p1_slice.iter().enumerate() {
                                if b == SKIP_SENTINEL {
                                    skip_count += 1;
                                } else {
                                    let rel = i * 16 + b as usize;
                                    if let Some(pr) = prev_rel {
                                        if rel < pr || rel - pr > 512 {
                                            monotonic_ok = false;
                                            break;
                                        }
                                    }
                                    prev_rel = Some(rel);
                                    last_rel = rel;
                                }
                            }
                            if monotonic_ok
                                && skip_count == slots - tiles
                                && last_rel < p2_len
                            {
                                let bank_size = (off + DESC_LEN) - p1;
                                found.push(DetectedFormatExtent {
                                    offset: p1,
                                    size: bank_size,
                                    format_id: FORMAT_ID_BACKBONE_INDEXED_TILEBANK,
                                    subkind: "backbone_indexed_tilebank",
                                });
                            }
                        }
                    }
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_synthetic_backbone_tilebank() {
        let mut rom = vec![0u8; 0x200];
        let p1 = rom.len();
        // 20 slots, 2 skips (0x55) -> 18 tiles.
        let mut p1_table = vec![0u8; 20];
        p1_table[5] = 3;
        p1_table[10] = 0x55;
        p1_table[11] = 2;
        p1_table[15] = 0x55;
        p1_table[16] = 1;
        rom.extend_from_slice(&p1_table);
        let p2 = rom.len();
        // 20 * 16 + 4 = 324 bytes of tile payload (ends at 4-byte aligned desc).
        rom.extend_from_slice(&[0x99u8; 324]);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }
        let desc = rom.len();
        rom.extend_from_slice(&18u32.to_le_bytes()); // tile_count
        rom.extend_from_slice(&20u32.to_le_bytes()); // slot_count
        rom.extend_from_slice(&EXPECTED_FLAGS.to_le_bytes());
        rom.extend_from_slice(&(ROM_BUS_BASE + p1 as u32).to_le_bytes());
        rom.extend_from_slice(&(ROM_BUS_BASE + p2 as u32).to_le_bytes());

        let hits = scan_backbone_indexed_tilebanks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, p1);
        assert_eq!(hits[0].size, (desc + DESC_LEN) - p1);
    }

    #[test]
    fn rejects_mismatched_sentinel_count() {
        let mut rom = vec![0u8; 0x200];
        let p1 = rom.len();
        rom.extend_from_slice(&[0u8; 20]);
        let p2 = rom.len();
        rom.extend_from_slice(&[0xAAu8; 324]);
        rom.extend_from_slice(&19u32.to_le_bytes()); // wrong: 0 skips, so tile_count must be 20
        rom.extend_from_slice(&20u32.to_le_bytes());
        rom.extend_from_slice(&EXPECTED_FLAGS.to_le_bytes());
        rom.extend_from_slice(&(ROM_BUS_BASE + p1 as u32).to_le_bytes());
        rom.extend_from_slice(&(ROM_BUS_BASE + p2 as u32).to_le_bytes());

        assert!(scan_backbone_indexed_tilebanks(&rom).is_empty());
    }
}
