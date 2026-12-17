//! Mind's Eye Productions OAM sprite tile bank parser and 0%-FP ROM scanner
//! (`studio.mindseye-sprite-bank`).
//!
//! Verified from Thumb disassembly in *Sheep* (`AEPP` `0x080004F0` / `0x08014CFC` / `0x0801549C`
//! and `AHIJ`):
//! - Each ROM embeds a 96-byte GBA OAM sprite byte-size lookup table (`24 * u32 LE`):
//!   `[0x20, 0x80, 0x200, 0x800, 0x40, 0x80, 0x100, 0x400, 0x40, 0x80, 0x100, 0x400]` repeated
//!   twice.
//! - Literal pools referencing the size table are immediately preceded by the ROM pointer to the
//!   packed sprite bank base (`0x08091CF8` in `AEPP`, `0x080CCE00` in `AHIJ`).
//! - Animation descriptor tables consist of `rows * cols` 12-byte entries immediately followed by
//!   an 8-byte trailer `(u8 rows, u8 cols, u16 0, u32 table_rom_ptr)`:
//!   - If `entry[5] & 0x80 != 0`: single compressed sprite at `base + (u32_le(entry[8..12]) & 0x003FFFFF)`
//!     with uncompressed length `SIZE_TBL[entry[5] & 0x7F]`, compressed as a headerless
//!     `compress.mindseye-lz` bitstream.
//!   - If `entry[5] & 0x80 == 0`: meta-sprite with `sub_cnt = entry[5]` 8-byte OAM sub-descriptors
//!     at ROM pointer `u32_le(entry[8..12])`; each 8-byte sub-descriptor references a headerless
//!     `compress.mindseye-lz` sprite at `base + (u32_le(sub[4..8]) & 0x003FFFFF)` with uncompressed
//!     length `SIZE_TBL[sub[2] & 0x7F]`.

#![forbid(unsafe_code)]

use std::collections::HashMap;

use formatkit_core::{u32_at, Error, Result};
use gba_compress::decode_mindseye_lz_raw_with_stats;

use super::{DetectedFormatExtent, FORMAT_ID_MINDSEYE_SPRITE_BANK};
use crate::HEADER_SIZE;

const GBA_ROM_BASE: u32 = 0x0800_0000;
const REL_OFFSET_MASK: u32 = 0x003F_FFFF;

/// Canonical 24-entry GBA OAM sprite size table (96 bytes).
pub const MINDSEYE_OAM_SIZE_TABLE: [u32; 24] = [
    0x0020, 0x0080, 0x0200, 0x0800, 0x0040, 0x0080, 0x0100, 0x0400, 0x0040, 0x0080, 0x0100,
    0x0400, 0x0020, 0x0080, 0x0200, 0x0800, 0x0040, 0x0080, 0x0100, 0x0400, 0x0040, 0x0080,
    0x0100, 0x0400,
];

/// Minimum verified compressed sprites required to admit a bank (0% FP guarantee).
const MIN_VERIFIED_SPRITES: usize = 16;
/// Minimum merged contiguous bank size in bytes.
const MIN_BANK_BYTES: usize = 4096;

/// Summary of a parsed Mind's Eye sprite bank span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MindseyeSpriteBankSummary {
    /// ROM offset where the contiguous bank starts.
    pub offset: usize,
    /// Total byte length of the contiguous bank.
    pub size: usize,
    /// Number of unique verified headerless `compress.mindseye-lz` sprites inside the bank.
    pub sprite_count: usize,
}

fn size_table_bytes() -> [u8; 96] {
    let mut out = [0u8; 96];
    for (i, &v) in MINDSEYE_OAM_SIZE_TABLE.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn locate_sprite_bank_base(rom: &[u8], size_tbl_off: usize) -> Option<usize> {
    let needle = GBA_ROM_BASE.checked_add(size_tbl_off as u32)?.to_le_bytes();
    let mut counts: HashMap<usize, usize> = HashMap::new();
    let mut off = HEADER_SIZE;
    while off + 4 <= rom.len() {
        if rom[off..off + 4] == needle && off >= 4 {
            if let Ok(prev) = u32_at(rom, off - 4) {
                if prev >= GBA_ROM_BASE {
                    let candidate = (prev - GBA_ROM_BASE) as usize;
                    if candidate >= HEADER_SIZE && candidate < rom.len() {
                        *counts.entry(candidate).or_insert(0) += 1;
                    }
                }
            }
        }
        off += 4;
    }
    counts
        .into_iter()
        .filter(|&(_, count)| count >= 2)
        .max_by_key(|&(_, count)| count)
        .map(|(base, _)| base)
}

/// Validate a single headerless Mind's Eye LZ sprite at `rom[offset..]` with known `out_len`,
/// returning exact consumed compressed bytes.
pub fn verify_mindseye_sprite_at(rom: &[u8], offset: usize, out_len: usize) -> Result<usize> {
    if offset >= rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: 1,
            available: 0,
        });
    }
    let (_, stats) = decode_mindseye_lz_raw_with_stats(&rom[offset..], out_len)?;
    if stats.consumed == 0 || stats.decoded_len != out_len {
        return Err(Error::InvalidField {
            what: "Mind's Eye sprite decoded length",
            value: stats.decoded_len as u64,
        });
    }
    Ok(stats.consumed)
}

/// Scan `rom` for verified Mind's Eye Productions sprite banks (`studio.mindseye-sprite-bank`).
pub fn scan_mindseye_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_BANK_BYTES {
        return Vec::new();
    }
    let tbl_bytes = size_table_bytes();
    let Some(size_tbl_off) = find_subslice(rom, &tbl_bytes) else {
        return Vec::new();
    };
    let Some(base) = locate_sprite_bank_base(rom, size_tbl_off) else {
        return Vec::new();
    };

    let rom_end = GBA_ROM_BASE.saturating_add(rom.len() as u32);
    let mut decode_cache: HashMap<(usize, usize), Option<usize>> = HashMap::new();
    let mut verified_ranges: Vec<(usize, usize)> = Vec::new();

    let mut off = HEADER_SIZE;
    while off + 8 <= rom.len() {
        let Ok(w0) = u32_at(rom, off) else {
            break;
        };
        let Ok(ptr) = u32_at(rom, off + 4) else {
            break;
        };
        if (w0 >> 16) == 0 && ptr >= GBA_ROM_BASE && ptr < GBA_ROM_BASE + off as u32 {
            let r0 = (w0 & 0xFF) as usize;
            let r1 = ((w0 >> 8) & 0xFF) as usize;
            let cnt = r0 * r1;
            let tbl = (ptr - GBA_ROM_BASE) as usize;
            if (1..=2048).contains(&cnt) && off - tbl == cnt * 12 {
                let mut comp_entries: Vec<(usize, usize)> = Vec::new();
                let mut ok = true;
                for i in 0..cnt {
                    let e_off = tbl + i * 12;
                    let b5 = rom[e_off + 5];
                    let Ok(w2) = u32_at(rom, e_off + 8) else {
                        ok = false;
                        break;
                    };
                    if (b5 & 0x80) != 0 {
                        let idx_sz = usize::from(b5 & 0x7F);
                        let rel = (w2 & REL_OFFSET_MASK) as usize;
                        if idx_sz >= MINDSEYE_OAM_SIZE_TABLE.len() || base + rel >= rom.len() {
                            ok = false;
                            break;
                        }
                        comp_entries.push((base + rel, MINDSEYE_OAM_SIZE_TABLE[idx_sz] as usize));
                    } else {
                        let sub_cnt = usize::from(b5);
                        if sub_cnt == 0 {
                            continue;
                        }
                        if w2 < GBA_ROM_BASE || w2 >= rom_end {
                            ok = false;
                            break;
                        }
                        let sub_off = (w2 - GBA_ROM_BASE) as usize;
                        if sub_off.saturating_add(sub_cnt * 8) > rom.len() {
                            ok = false;
                            break;
                        }
                        for j in 0..sub_cnt {
                            let s_off = sub_off + j * 8;
                            let s_idx = usize::from(rom[s_off + 2] & 0x7F);
                            let Ok(sw1) = u32_at(rom, s_off + 4) else {
                                ok = false;
                                break;
                            };
                            let s_rel = (sw1 & REL_OFFSET_MASK) as usize;
                            if s_idx >= MINDSEYE_OAM_SIZE_TABLE.len() || base + s_rel >= rom.len() {
                                ok = false;
                                break;
                            }
                            comp_entries
                                .push((base + s_rel, MINDSEYE_OAM_SIZE_TABLE[s_idx] as usize));
                        }
                        if !ok {
                            break;
                        }
                    }
                }

                if ok && !comp_entries.is_empty() {
                    let mut table_ranges = Vec::with_capacity(comp_entries.len());
                    let mut all_decoded = true;
                    for (coff, olen) in comp_entries {
                        let cached = *decode_cache.entry((coff, olen)).or_insert_with(|| {
                            verify_mindseye_sprite_at(rom, coff, olen).ok()
                        });
                        if let Some(consumed) = cached {
                            table_ranges.push((coff, coff + consumed));
                        } else {
                            all_decoded = false;
                            break;
                        }
                    }
                    if all_decoded {
                        verified_ranges.extend(table_ranges);
                    }
                }
            }
        }
        off += 4;
    }

    if verified_ranges.len() < MIN_VERIFIED_SPRITES {
        return Vec::new();
    }

    verified_ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in verified_ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                if end > last.1 {
                    last.1 = end;
                }
                continue;
            }
        }
        merged.push((start, end));
    }

    let mut out = Vec::new();
    for (start, end) in merged {
        let size = end - start;
        if size >= MIN_BANK_BYTES {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_MINDSEYE_SPRITE_BANK,
                offset: start,
                size,
                subkind: "mindseye-sprite-bank",
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_mindseye_lz;

    #[test]
    fn scan_synthetic_mindseye_sprite_bank() {
        let mut rom = vec![0u8; 0x10000];
        // Place the 96-byte OAM size table at 0x1000.
        let size_tbl_off = 0x1000usize;
        rom[size_tbl_off..size_tbl_off + 96].copy_from_slice(&size_table_bytes());

        // Place two literal-pool pairs (bank_base_ptr, size_tbl_ptr).
        let bank_base = 0x4000usize;
        for &pool_off in &[0x200usize, 0x240usize] {
            rom[pool_off..pool_off + 4]
                .copy_from_slice(&(GBA_ROM_BASE + bank_base as u32).to_le_bytes());
            rom[pool_off + 4..pool_off + 8]
                .copy_from_slice(&(GBA_ROM_BASE + size_tbl_off as u32).to_le_bytes());
        }

        // Encode 20 headerless sprites of 512 bytes each (idx = 2 -> 0x200) back-to-back.
        let mut cursor = bank_base;
        let tbl_off = 0x2000usize;
        let sprite_count = 20usize;
        for i in 0..sprite_count {
            let mut raw = vec![0u8; 0x200];
            for (j, b) in raw.iter_mut().enumerate() {
                *b = ((i * 17 + j * 3) & 0xFF) as u8;
            }
            let enc = encode_mindseye_lz(&raw).expect("encode");
            let raw_stream = &enc[4..]; // strip 4-byte out_len header
            let rel = (cursor - bank_base) as u32;
            rom[cursor..cursor + raw_stream.len()].copy_from_slice(raw_stream);
            cursor += raw_stream.len();

            // Write 12-byte direct compressed sprite descriptor.
            let d = tbl_off + i * 12;
            rom[d + 5] = 0x80 | 2; // direct compressed, idx=2 (0x200 bytes)
            rom[d + 8..d + 12].copy_from_slice(&(0x00C0_0000 | rel).to_le_bytes());
        }
        // Write 8-byte table trailer right after the 20 entries.
        let trailer = tbl_off + sprite_count * 12;
        let w0 = (sprite_count as u32) | (1u32 << 8);
        rom[trailer..trailer + 4].copy_from_slice(&w0.to_le_bytes());
        rom[trailer + 4..trailer + 8]
            .copy_from_slice(&(GBA_ROM_BASE + tbl_off as u32).to_le_bytes());

        let found = scan_mindseye_sprite_banks(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_MINDSEYE_SPRITE_BANK);
        assert_eq!(found[0].offset, bank_base);
        assert_eq!(found[0].size, cursor - bank_base);
    }

    #[test]
    fn reject_random_rom() {
        let rom = vec![0x5Au8; 0x4000];
        assert!(scan_mindseye_sprite_banks(&rom).is_empty());
    }
}
