//! Helixe Studios 64-bit / 32-bit Bitmask-RLE Level Tilebank Container parser, validator,
//! and 0%-FP ROM scanner (`studio.helixe-bitmask-tilebank`).
//!
//! ## Ghidra Verification
//! Clean-room reverse-engineered from *Tak 2: The Staff of Dreams* (`BT9E`, `FUN_08002768`,
//! `FUN_08005ba0`, `FUN_080059f8`) and verified across 13+ Helixe Studios GBA titles
//! (`AF6E`, `B44P`, `BCAE`, `BF2E`, `BICE`, `BINP`, `BIQE`, `BJNE`, `BJUE`, `BNEE`, `BNLE`,
//! `BT9E`, `BX6E`).
//!
//! ## Binary Layout (little-endian, GBA ROM bus base `0x0800_0000`)
//! A 32-byte `HelixeTilebankDesc` at `desc_off` holds 8 ROM pointers `[p0..p7]`:
//! - `p0`: compressed Bitmask-RLE tile payload blob (8bpp: 8-byte mask + literals; 4bpp: 4-byte
//!   mask + literals; each tile record 4-byte aligned)
//! - `p1`: `u32` word-offset table (`* 4`) indexing into `p0` (supports duplicate tile sharing)
//! - `p2`: `0` (8bpp mode) or secondary `u32` offset table of identical length (`p5 - p2 == p2 - p1`, 4bpp mode)
//! - `p3`: composite/layered tile list (`u16`)
//! - `p4`: composite/layered tile index table (`u16`)
//! - `p5`: animated-tile frame list (`u16`)
//! - `p6`: animated-tile start-index table (`u16`)
//! - `p7`: animated-tile speed/group table (`u8`)
//!
//! ## 0%-FP Mathematical Invariant
//! Every unique tile offset `o = tbl[k] * 4` in `p1` (sorted `u[0] < u[1] < ... < u[M-1]`)
//! MUST pack strictly contiguously from `0` to `p1 - p0` with exact Bitmask-RLE length:
//! `u[i + 1] - u[i] == align4(mask_bytes + (pixels - popcount(mask)))`.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;
use gba_compress::{helixe_tile_4bpp_aligned_len, helixe_tile_8bpp_aligned_len};

use super::{DetectedFormatExtent, FORMAT_ID_HELIXE_BITMASK_TILEBANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Size of the 8-pointer `HelixeTilebankDesc` descriptor (`32` bytes).
pub const HELIXE_TILEBANK_DESC_SIZE: usize = 32;

/// Minimum logical tile entries in `p1`.
const MIN_TILE_ENTRIES: usize = 16;

/// Maximum logical tile entries in `p1`.
const MAX_TILE_ENTRIES: usize = 65_536;

/// Minimum unique compressed tiles required in `p0`.
const MIN_UNIQUE_TILES: usize = 8;

/// Maximum total byte span of one contiguous Helixe tilebank container (`2 MiB`).
const MAX_CONTAINER_SPAN: usize = 0x0020_0000;

#[inline]
fn tile_aligned_len(tile_bytes: &[u8], is_8bpp: bool) -> Option<usize> {
    if is_8bpp {
        helixe_tile_8bpp_aligned_len(tile_bytes)
    } else {
        helixe_tile_4bpp_aligned_len(tile_bytes)
    }
}

/// Verify that `tbl_slice` (array of `u32` word offsets `* 4`) maps into `blob` with every
/// unique tile packing strictly contiguously from `0` to `blob.len()` via exact Bitmask-RLE lengths.
fn verify_tile_blob_and_table(blob: &[u8], tbl_slice: &[u8], is_8bpp: bool) -> bool {
    if blob.len() < 32 || !blob.len().is_multiple_of(4) {
        return false;
    }
    if tbl_slice.len() < MIN_TILE_ENTRIES * 4 || !tbl_slice.len().is_multiple_of(4) {
        return false;
    }
    let n_entries = tbl_slice.len() / 4;
    if n_entries > MAX_TILE_ENTRIES {
        return false;
    }
    let mask_sz = if is_8bpp { 8 } else { 4 };
    let mut offsets: Vec<usize> = Vec::with_capacity(n_entries);
    for i in 0..n_entries {
        let w = u32_at(tbl_slice, i * 4).unwrap_or(u32::MAX) as usize;
        let Some(byte_off) = w.checked_mul(4) else {
            return false;
        };
        if byte_off + mask_sz > blob.len() {
            return false;
        }
        offsets.push(byte_off);
    }
    offsets.sort_unstable();
    offsets.dedup();
    if offsets.len() < MIN_UNIQUE_TILES || offsets[0] != 0 {
        return false;
    }

    for i in 0..offsets.len() {
        let cur = offsets[i];
        let Some(len) = tile_aligned_len(&blob[cur..], is_8bpp) else {
            return false;
        };
        let expected_next = if i + 1 < offsets.len() {
            offsets[i + 1]
        } else {
            blob.len()
        };
        if cur.saturating_add(len) != expected_next {
            return false;
        }
    }
    true
}

/// Validate a standalone `studio.helixe-bitmask-tilebank` slice.
///
/// Accepts both:
/// 1. Full contiguous container `rom[p0..desc_off + 32]` ending with the 32-byte descriptor.
/// 2. Split core `rom[p0..p1_end]` (compressed tiles immediately followed by `u32` offset table),
///    emitted when another tilebank is nested between `p7` and `p3`.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < 64 || !slice.len().is_multiple_of(4) {
        return Err(format!("helixe_tilebank invalid len {}", slice.len()));
    }

    // Mode 1: Full contiguous container ending with 32-byte `HelixeTilebankDesc`.
    if slice.len() > HELIXE_TILEBANK_DESC_SIZE {
        let desc_off = slice.len() - HELIXE_TILEBANK_DESC_SIZE;
        let p0 = u32_at(slice, desc_off).unwrap_or(0);
        let p1 = u32_at(slice, desc_off + 4).unwrap_or(0);
        let p2 = u32_at(slice, desc_off + 8).unwrap_or(0);
        let p5 = u32_at(slice, desc_off + 20).unwrap_or(0);
        if p0 >= ROM_BUS_BASE && p1 > p0 && p5 > p1 {
            let p1_rel = (p1 - p0) as usize;
            let p5_rel = (p5 - p0) as usize;
            if p5_rel <= desc_off {
                if p2 == 0 {
                    // 8bpp mode
                    if verify_tile_blob_and_table(&slice[..p1_rel], &slice[p1_rel..p5_rel], true) {
                        return Ok(());
                    }
                } else if p2 > p1 && p5 > p2 {
                    let p2_rel = (p2 - p0) as usize;
                    if p2_rel <= p5_rel
                        && (p5_rel - p2_rel) == (p2_rel - p1_rel)
                        && verify_tile_blob_and_table(
                            &slice[..p1_rel],
                            &slice[p1_rel..p2_rel],
                            false,
                        )
                    {
                        return Ok(());
                    }
                }
            }
        }
    }

    // Mode 2: Split core `rom[p0..p1_end]` (tiles immediately followed by `u32` offset table).
    for is_8bpp in [true, false] {
        let mut cur = 0usize;
        let mut tile_count = 0usize;
        while cur + 8 <= slice.len() {
            // Check if `cur` is the start of the `u32` offset table (`tbl[0] == 0` and
            // `tbl[1] * 4 == first_tile_len`).
            if tile_count >= MIN_UNIQUE_TILES && cur + MIN_TILE_ENTRIES * 4 <= slice.len() {
                let w0 = u32_at(slice, cur).unwrap_or(1);
                if w0 == 0 && verify_tile_blob_and_table(&slice[..cur], &slice[cur..], is_8bpp) {
                    return Ok(());
                }
            }
            let Some(len) = tile_aligned_len(&slice[cur..], is_8bpp) else {
                break;
            };
            cur += len;
            tile_count += 1;
        }
    }

    Err("helixe_bitmask_tilebank verification failed".to_string())
}

struct VerifiedBank {
    base: usize,
    p1_off: usize,
    tbl_end: usize,
    desc_off: usize,
    is_8bpp: bool,
    desc_contiguous: bool,
}

/// Scan a GBA ROM for Helixe Studios 64-bit / 32-bit Bitmask-RLE Level Tilebank Containers.
#[must_use]
pub fn scan_helixe_bitmask_tilebanks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + 0x100 {
        return Vec::new();
    }
    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let mut banks: Vec<VerifiedBank> = Vec::new();

    let mut off = HEADER_SIZE;
    let scan_end = rom.len().saturating_sub(HELIXE_TILEBANK_DESC_SIZE);
    while off <= scan_end {
        let p0 = u32_at(rom, off).unwrap_or(0);
        let p1 = u32_at(rom, off + 4).unwrap_or(0);
        let desc_bus = ROM_BUS_BASE + off as u32;

        // Fast prefilter: `p0 < p1 < desc_bus`, both inside ROM, span <= 2 MiB.
        if p0 >= ROM_BUS_BASE + HEADER_SIZE as u32
            && p1 > p0
            && p1 < desc_bus
            && (desc_bus - p0) as usize <= MAX_CONTAINER_SPAN
        {
            let p2 = u32_at(rom, off + 8).unwrap_or(0);
            let p3 = u32_at(rom, off + 12).unwrap_or(0);
            let p4 = u32_at(rom, off + 16).unwrap_or(0);
            let p5 = u32_at(rom, off + 20).unwrap_or(0);
            let p6 = u32_at(rom, off + 24).unwrap_or(0);
            let p7 = u32_at(rom, off + 28).unwrap_or(0);

            // Structural pointer ordering check:
            // p5 > p1, p5 <= p6 <= p7 <= desc_bus, and p3/p4 in [p0, desc_bus] (or 0).
            let ptrs_valid = p5 > p1
                && p5 < rom_end_bus
                && p6 >= p5
                && p6 <= desc_bus
                && p7 >= p6
                && p7 <= desc_bus
                && (p3 == 0 || (p3 >= p0 && p3 <= desc_bus))
                && (p4 == 0 || (p4 >= p3 && p4 <= desc_bus));

            if ptrs_valid {
                let base = (p0 - ROM_BUS_BASE) as usize;
                let p1_off = (p1 - ROM_BUS_BASE) as usize;
                let p5_off = (p5 - ROM_BUS_BASE) as usize;

                // Determine 8bpp (`p2 == 0`) vs 4bpp (`p2 > p1 && p5 - p2 == p2 - p1`).
                let mode = if p2 == 0 {
                    Some((true, p5_off))
                } else if p2 > p1 && p5 > p2 {
                    let p2_off = (p2 - ROM_BUS_BASE) as usize;
                    if (p5_off - p2_off) == (p2_off - p1_off) {
                        Some((false, p2_off))
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some((is_8bpp, tbl_end)) = mode {
                    if tbl_end > p1_off
                        && verify_tile_blob_and_table(
                            &rom[base..p1_off],
                            &rom[p1_off..tbl_end],
                            is_8bpp,
                        )
                    {
                        let desc_contiguous = (p3 == 0 || p3 >= p7) && (p4 == 0 || p4 >= p3);
                        banks.push(VerifiedBank {
                            base,
                            p1_off,
                            tbl_end,
                            desc_off: off,
                            is_8bpp,
                            desc_contiguous,
                        });
                        off += HELIXE_TILEBANK_DESC_SIZE;
                        continue;
                    }
                }
            }
        }
        off += 4;
    }

    if banks.is_empty() {
        return Vec::new();
    }

    // Emit extents, guarding against nested banks (e.g. an 8bpp bank whose `p3`/`p4` sits
    // after a nested 4bpp bank, as in `BT9E`).
    let mut out: Vec<DetectedFormatExtent> = Vec::with_capacity(banks.len());
    for (idx, bank) in banks.iter().enumerate() {
        let full_end = bank.desc_off + HELIXE_TILEBANK_DESC_SIZE;
        let has_nested = banks.iter().enumerate().any(|(j, other)| {
            j != idx && other.base > bank.base && other.base < full_end
        });
        if bank.desc_contiguous && !has_nested {
            out.push(DetectedFormatExtent {
                offset: bank.base,
                size: full_end - bank.base,
                format_id: FORMAT_ID_HELIXE_BITMASK_TILEBANK,
                subkind: if bank.is_8bpp {
                    "helixe_tilebank_8bpp"
                } else {
                    "helixe_tilebank_4bpp"
                },
            });
        } else {
            // Emit the exact verified `[p0..tbl_end]` core (tiles + offset table).
            let _ = bank.p1_off;
            out.push(DetectedFormatExtent {
                offset: bank.base,
                size: bank.tbl_end - bank.base,
                format_id: FORMAT_ID_HELIXE_BITMASK_TILEBANK,
                subkind: if bank.is_8bpp {
                    "helixe_tilebank_8bpp_core"
                } else {
                    "helixe_tilebank_4bpp_core"
                },
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::{encode_helixe_tile_4bpp, encode_helixe_tile_8bpp};

    #[test]
    fn scans_and_validates_synthetic_8bpp_and_4bpp_banks() {
        let mut rom = vec![0u8; 0x8000];

        // Build an 8bpp bank with 16 unique tiles (20 logical entries, 4 duplicated).
        let base8 = 0x200usize;
        let mut cur = base8;
        let mut offs8 = Vec::new();
        for i in 0..16u8 {
            offs8.push(((cur - base8) / 4) as u32);
            let mut tile = [0u8; 64];
            for (j, b) in tile.iter_mut().enumerate() {
                *b = if j < 20 { i } else { i.wrapping_add((j / 4) as u8) };
            }
            let enc = encode_helixe_tile_8bpp(&tile);
            rom[cur..cur + enc.len()].copy_from_slice(&enc);
            cur += enc.len();
        }
        // Duplicate 4 logical entries pointing to earlier tiles.
        offs8.push(offs8[2]);
        offs8.push(offs8[5]);
        offs8.push(offs8[0]);
        offs8.push(offs8[11]);

        let p1_8 = cur;
        for &w in &offs8 {
            rom[cur..cur + 4].copy_from_slice(&w.to_le_bytes());
            cur += 4;
        }
        let p5_8 = cur;
        cur += 16;
        let p6_8 = cur;
        cur += 8;
        let p7_8 = cur;
        cur += 8;
        let p3_8 = cur;
        cur += 8;
        let p4_8 = cur;
        cur += 8;
        let desc8 = cur;
        let desc_words8: [u32; 8] = [
            ROM_BUS_BASE + base8 as u32,
            ROM_BUS_BASE + p1_8 as u32,
            0,
            ROM_BUS_BASE + p3_8 as u32,
            ROM_BUS_BASE + p4_8 as u32,
            ROM_BUS_BASE + p5_8 as u32,
            ROM_BUS_BASE + p6_8 as u32,
            ROM_BUS_BASE + p7_8 as u32,
        ];
        for (i, &w) in desc_words8.iter().enumerate() {
            rom[desc8 + i * 4..desc8 + i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }

        // Build a 4bpp bank right after.
        let base4 = desc8 + 64;
        let mut cur4 = base4;
        let mut offs4 = Vec::new();
        for i in 0..16u8 {
            offs4.push(((cur4 - base4) / 4) as u32);
            let mut tile = [0u8; 32];
            for (j, b) in tile.iter_mut().enumerate() {
                *b = if j < 10 { i } else { i.wrapping_mul(3) };
            }
            let enc = encode_helixe_tile_4bpp(&tile);
            rom[cur4..cur4 + enc.len()].copy_from_slice(&enc);
            cur4 += enc.len();
        }
        let p1_4 = cur4;
        for &w in &offs4 {
            rom[cur4..cur4 + 4].copy_from_slice(&w.to_le_bytes());
            cur4 += 4;
        }
        let p2_4 = cur4;
        for &w in &offs4 {
            rom[cur4..cur4 + 4].copy_from_slice(&w.to_le_bytes());
            cur4 += 4;
        }
        let p5_4 = cur4;
        cur4 += 16;
        let desc4 = cur4;
        let desc_words4: [u32; 8] = [
            ROM_BUS_BASE + base4 as u32,
            ROM_BUS_BASE + p1_4 as u32,
            ROM_BUS_BASE + p2_4 as u32,
            ROM_BUS_BASE + p5_4 as u32,
            ROM_BUS_BASE + p5_4 as u32,
            ROM_BUS_BASE + p5_4 as u32,
            ROM_BUS_BASE + p5_4 as u32,
            ROM_BUS_BASE + p5_4 as u32,
        ];
        for (i, &w) in desc_words4.iter().enumerate() {
            rom[desc4 + i * 4..desc4 + i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }

        let found = scan_helixe_bitmask_tilebanks(&rom);
        assert_eq!(found.len(), 2);
        for ext in &found {
            assert_eq!(ext.format_id, FORMAT_ID_HELIXE_BITMASK_TILEBANK);
            validate(&rom[ext.offset..ext.offset + ext.size]).expect("validate");
        }
    }
}
