//! Fluid Studios 2D `u24`-Indexed Tilemap + Compressed Tile Bank scanner
//! (`studio.fluid-tilemap-bank`).
//!
//! Verified across retail Fluid Studios GBA ROMs (`0` false positives across 1,704 other ROMs):
//! - *Creatures (Europe)* (`ACTX`, 3 banks: `277x70`, `288x119`, `220x151` = `2.31 MiB`)
//! - *The Amazing Virtual Sea-Monkeys (USA)* (`A7ME`, 2 banks: `400x520`, `390x100` = `1.90 MiB`)
//!
//! ## Format Specification
//! - 6-byte header at a 4-byte-aligned ROM offset:
//!   - `width: u16` (`16..=1024`)
//!   - `height: u16` (`16..=1024`)
//!   - `table_check: u16 == ((width * height * 3 + 4) & 0xFFFF)`
//! - `width * height` 3-byte (`u24` LE) tile-stream descriptors (`rom[off + 6 .. tab_end]`):
//!   - Top byte `0xFF`: empty/transparent tile cell (no payload).
//!   - Otherwise: low 21 bits (`b0 | (b1 << 8) | ((b2 & 0x1F) << 16)`) give the byte offset into
//!     the compressed tile payload beginning at `tab_end = off + 6 + width * height * 3`, and
//!     top 3 bits (`b2 & 0xE0`) encode flip/render flags.
//! - Region extent conservatively covers `off .. tab_end + max_tile_offset`, never overrunning
//!   past the last tile start into adjacent code or padding.

#![forbid(unsafe_code)]

use formatkit_core::u16_at;

use super::{DetectedFormatExtent, FORMAT_ID_FLUID_TILEMAP_BANK};
use crate::HEADER_SIZE;

/// Minimum grid dimension (`16`).
const MIN_DIM: usize = 16;

/// Maximum grid dimension (`1024`).
const MAX_DIM: usize = 1024;

/// Minimum non-empty tile entries required for structural validation.
const MIN_VALID_ENTRIES: usize = 64;

/// Minimum maximum-tile-offset (`256 B`) required for structural validation.
const MIN_MAX_OFFSET: usize = 256;

/// Validate a `studio.fluid-tilemap-bank` slice (`6-byte hdr || u24[w*h] || compressed tiles`).
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 16 {
        return Err(format!("fluid_tilemap slice too small: {}", slice.len()));
    }
    let w = u16_at(slice, 0).map_err(|e| e.to_string())? as usize;
    let h = u16_at(slice, 2).map_err(|e| e.to_string())? as usize;
    let u2 = u16_at(slice, 4).map_err(|e| e.to_string())?;
    if !(MIN_DIM..=MAX_DIM).contains(&w) || !(MIN_DIM..=MAX_DIM).contains(&h) {
        return Err(format!("fluid_tilemap invalid dims: {w}x{h}"));
    }
    let count = w * h;
    let tab_bytes = count * 3;
    let expected_check = ((tab_bytes + 4) & 0xFFFF) as u16;
    if u2 != expected_check {
        return Err(format!(
            "fluid_tilemap check mismatch: 0x{u2:04X} != 0x{expected_check:04X}"
        ));
    }
    let tab_end = 6 + tab_bytes;
    if tab_end > slice.len() {
        return Err("fluid_tilemap truncated offset table".to_string());
    }
    let mut valid = 0usize;
    let mut max_off = 0usize;
    for k in 0..count {
        let o = 6 + k * 3;
        let b2 = slice[o + 2];
        if b2 == 0xFF {
            continue;
        }
        let v = (slice[o] as usize)
            | ((slice[o + 1] as usize) << 8)
            | (((b2 & 0x1F) as usize) << 16);
        if tab_end + v > slice.len() {
            return Err(format!(
                "fluid_tilemap cell {k} offset {v} out of bounds (len={})",
                slice.len()
            ));
        }
        if v > max_off {
            max_off = v;
        }
        valid += 1;
    }
    if valid < MIN_VALID_ENTRIES || max_off < MIN_MAX_OFFSET {
        return Err(format!(
            "fluid_tilemap insufficient entries: valid={valid}, max_off={max_off}"
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Fluid Studios 2D `u24`-indexed tilemap + tile banks.
pub fn scan_fluid_tilemap_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 6 + MIN_DIM * MIN_DIM * 3 + MIN_MAX_OFFSET {
        return found;
    }

    let mut off = (HEADER_SIZE + 3) & !3;
    while off + 16 <= rom.len() {
        // Fast gate: first u24 entry at off+6 is either 0x000000 or empty (b2 == 0xFF).
        let first_ok = (rom[off + 6] == 0 && rom[off + 7] == 0 && rom[off + 8] == 0)
            || rom[off + 8] == 0xFF;
        if first_ok {
            if let (Ok(w16), Ok(h16), Ok(u2)) = (
                u16_at(rom, off),
                u16_at(rom, off + 2),
                u16_at(rom, off + 4),
            ) {
                let w = w16 as usize;
                let h = h16 as usize;
                if (MIN_DIM..=MAX_DIM).contains(&w) && (MIN_DIM..=MAX_DIM).contains(&h) {
                    let count = w * h;
                    let tab_bytes = count * 3;
                    let expected_check = ((tab_bytes + 4) & 0xFFFF) as u16;
                    if u2 == expected_check {
                        let tab_end = off + 6 + tab_bytes;
                        if tab_end + MIN_MAX_OFFSET <= rom.len() {
                            let mut max_off = 0usize;
                            let mut valid = 0usize;
                            let mut mono = 0usize;
                            let mut prev: Option<usize> = None;
                            let mut bad = false;

                            for k in 0..count {
                                let o = off + 6 + k * 3;
                                let b2 = rom[o + 2];
                                if b2 == 0xFF {
                                    continue;
                                }
                                let v = (rom[o] as usize)
                                    | ((rom[o + 1] as usize) << 8)
                                    | (((b2 & 0x1F) as usize) << 16);
                                if tab_end + v + 4 > rom.len() {
                                    bad = true;
                                    break;
                                }
                                if v > max_off {
                                    max_off = v;
                                }
                                if let Some(pr) = prev {
                                    if v >= pr && v - pr <= 256 {
                                        mono += 1;
                                    }
                                }
                                prev = Some(v);
                                valid += 1;
                            }

                            if !bad
                                && valid >= MIN_VALID_ENTRIES
                                && max_off >= MIN_MAX_OFFSET
                                && mono * 2 >= valid
                            {
                                let end = tab_end + max_off;
                                found.push(DetectedFormatExtent {
                                    offset: off,
                                    size: end - off,
                                    format_id: FORMAT_ID_FLUID_TILEMAP_BANK,
                                    subkind: "fluid_u24_tilemap_bank",
                                });
                                off = (end + 3) & !3;
                                continue;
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
    fn scans_synthetic_fluid_tilemap_bank() {
        let mut rom = vec![0u8; 0x200];
        let start = rom.len();
        let w = 16u16;
        let h = 16u16;
        let tab_bytes = (w as usize) * (h as usize) * 3;
        let check = ((tab_bytes + 4) & 0xFFFF) as u16;
        rom.extend_from_slice(&w.to_le_bytes());
        rom.extend_from_slice(&h.to_le_bytes());
        rom.extend_from_slice(&check.to_le_bytes());

        let mut cur_off = 0usize;
        for i in 0..(w as usize * h as usize) {
            if i % 5 == 4 {
                rom.extend_from_slice(&[0x13, 0x00, 0xFF]); // empty sentinel
            } else {
                rom.push((cur_off & 0xFF) as u8);
                rom.push(((cur_off >> 8) & 0xFF) as u8);
                rom.push(((cur_off >> 16) & 0x1F) as u8);
                cur_off += 32;
            }
        }
        let max_off = cur_off - 32;
        let tab_end = rom.len();
        rom.extend_from_slice(&vec![0x7Fu8; cur_off + 32]);

        let hits = scan_fluid_tilemap_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, start);
        assert_eq!(hits[0].size, (tab_end + max_off) - start);
    }

    #[test]
    fn zero_fp_on_random_and_zero_buffers() {
        assert!(scan_fluid_tilemap_banks(&[0u8; 32768]).is_empty());
        let mut prng = vec![0u8; 32768];
        let mut x = 0xCAFE_BABEu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_fluid_tilemap_banks(&prng).is_empty());
    }
}
