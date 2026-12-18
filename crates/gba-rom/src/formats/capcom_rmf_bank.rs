//! Capcom *Rockman & Forte* / *Mega Man & Bass* compressed asset bank parser and 0%-FP ROM
//! scanner (`studio.capcom-rmf-bank`).
//!
//! Verified from Thumb disassembly in *Rockman & Forte* (`AFCJ`, `0x08002880..0x08002A0C`) and
//! *Mega Man & Bass* (`A6ME`, `0x08002880..0x08002A0C`):
//! - An 8-byte-stride descriptor table stores `{ rel_off: u32 LE, decomp_size: u16 LE, flags: u16 LE }`
//!   entries (356 entries split across 256 + 100 in both retail ROMs).
//! - Each entry points to `data_base + rel_off`, where a headerless `compress.capcom-rmf-lz`
//!   bitstream decompresses to exactly `decomp_size` bytes.
//! - Consecutive unique streams are packed 4-byte-aligned back-to-back with zero gaps
//!   (`align_up_4(rel_off[k] + consumed[k]) == rel_off[k + 1]`).

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::decode_capcom_rmf_lz_raw_with_stats;

use super::{DetectedFormatExtent, FORMAT_ID_CAPCOM_RMF_BANK};
use crate::HEADER_SIZE;

const GBA_ROM_BASE: u32 = 0x0800_0000;
const ENTRY_SIZE: usize = 8;
/// Minimum verified entries required to admit a `studio.capcom-rmf-bank` (0% FP guarantee).
const MIN_ENTRIES: usize = 16;
/// Maximum entries scanned in one bank.
const MAX_ENTRIES: usize = 2048;
/// Code/literal-pool scan prefix for discovering `(table_ptr, data_base)` pairs (first 64 KiB).
const LITPOOL_SCAN_LIMIT: usize = 0x10000;

/// One descriptor entry in a `studio.capcom-rmf-bank`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapcomRmfEntry {
    /// Byte offset relative to `data_base`.
    pub rel_offset: usize,
    /// Expected decompressed byte size.
    pub decomp_size: usize,
    /// Exact compressed bytes consumed by `compress.capcom-rmf-lz`.
    pub comp_size: usize,
}

/// Parsed and fully verified `studio.capcom-rmf-bank`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapcomRmfBank {
    /// ROM offset of the 8-byte descriptor table.
    pub table_offset: usize,
    /// ROM offset of the compressed data bank base (`rel_offset == 0`).
    pub data_base: usize,
    /// Total byte length of the descriptor table (`entries.len() * 8`).
    pub table_size: usize,
    /// Total byte length of the compressed data bank (`max_end - data_base`).
    pub data_size: usize,
    /// Verified entries.
    pub entries: Vec<CapcomRmfEntry>,
}

/// Parse and decompression-verify a `studio.capcom-rmf-bank` given candidate `(table_offset, data_base)`.
pub fn parse_capcom_rmf_bank(
    rom: &[u8],
    table_offset: usize,
    data_base: usize,
) -> Result<CapcomRmfBank> {
    if table_offset < HEADER_SIZE
        || data_base < HEADER_SIZE
        || table_offset >= rom.len()
        || data_base >= rom.len()
        || (table_offset & 3) != 0
        || (data_base & 3) != 0
    {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank offsets",
            value: table_offset as u64,
        });
    }

    // Quick pre-check on entry 0: rel_offset == 0, decomp_size >= 32, flags == 0.
    if table_offset + ENTRY_SIZE * MIN_ENTRIES > rom.len() {
        return Err(Error::Truncated {
            offset: table_offset,
            needed: ENTRY_SIZE * MIN_ENTRIES,
            available: rom.len().saturating_sub(table_offset),
        });
    }
    let rel0 = u32_at(rom, table_offset)? as usize;
    let sz0 = usize::from(u16_at(rom, table_offset + 4)?);
    let fl0 = u16_at(rom, table_offset + 6)?;
    if rel0 != 0 || sz0 < 32 || fl0 != 0 {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank entry0",
            value: rel0 as u64,
        });
    }

    let mut entries = Vec::new();
    let mut max_end = data_base;

    for idx in 0..MAX_ENTRIES {
        let eoff = table_offset + idx * ENTRY_SIZE;
        if eoff + ENTRY_SIZE > rom.len() {
            break;
        }
        let rel = u32_at(rom, eoff)? as usize;
        let sz = usize::from(u16_at(rom, eoff + 4)?);
        let fl = u16_at(rom, eoff + 6)?;
        if sz == 0 || fl != 0 {
            break;
        }
        let Some(stream_off) = data_base.checked_add(rel) else {
            break;
        };
        if stream_off >= rom.len() || (rel & 3) != 0 {
            break;
        }
        let Ok((dec, _stats)) = decode_capcom_rmf_lz_raw_with_stats(&rom[stream_off..], sz) else {
            break;
        };
        let end = stream_off + dec.consumed;
        if end > max_end {
            max_end = end;
        }
        entries.push(CapcomRmfEntry {
            rel_offset: rel,
            decomp_size: sz,
            comp_size: dec.consumed,
        });
    }

    if entries.len() < MIN_ENTRIES {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank entry_count",
            value: entries.len() as u64,
        });
    }

    // Require exact 4-byte-aligned contiguous packing across every forward step (each stream is
    // followed by 0..=4 alignment/terminator pad bytes before the next 4B-aligned stream).
    let mut exact_adj = 0usize;
    let mut forward_steps = 0usize;
    for w in entries.windows(2) {
        if w[1].rel_offset > w[0].rel_offset {
            forward_steps += 1;
            let end = w[0].rel_offset + w[0].comp_size;
            if w[1].rel_offset >= end && w[1].rel_offset <= end + 4 {
                exact_adj += 1;
            }
        }
    }
    if forward_steps < MIN_ENTRIES / 2 || exact_adj != forward_steps {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank stream adjacency",
            value: exact_adj as u64,
        });
    }

    let table_size = entries.len() * ENTRY_SIZE;
    let data_size = max_end.saturating_sub(data_base);
    if data_size < 1024 {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank data_size",
            value: data_size as u64,
        });
    }
    // Table and data bank must not overlap.
    if table_offset < max_end && data_base < table_offset + table_size {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank overlap",
            value: table_offset as u64,
        });
    }

    Ok(CapcomRmfBank {
        table_offset,
        data_base,
        table_size,
        data_size,
        entries,
    })
}

fn rom_ptr_to_off(ptr: u32, rom_len: usize) -> Option<usize> {
    let off = ptr.checked_sub(GBA_ROM_BASE)? as usize;
    if off >= HEADER_SIZE && off < rom_len && (off & 3) == 0 {
        Some(off)
    } else {
        None
    }
}

/// Scan a GBA ROM image for verified `studio.capcom-rmf-bank` descriptor tables and compressed
/// data banks.
#[must_use]
pub fn scan_capcom_rmf_bank(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x10000 {
        return Vec::new();
    }
    let scan_end = rom.len().min(LITPOOL_SCAN_LIMIT);
    let mut hits = Vec::new();
    let mut seen_bases = Vec::new();

    // Discover `(table_ptr, data_base)` pairs from nearby 4-byte-aligned ROM pointers in the
    // engine's literal pools (in AFCJ & A6ME they are 16 bytes apart at `0x2994` / `0x29A4`).
    let mut off = HEADER_SIZE;
    while off + 4 <= scan_end {
        let ptr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if let Some(tbl_off) = rom_ptr_to_off(ptr, rom.len()) {
            // Fast filter: entry 0 must have rel_off == 0, flags == 0, decomp_size >= 32.
            if tbl_off + ENTRY_SIZE * MIN_ENTRIES <= rom.len() {
                let rel0 = u32::from_le_bytes([
                    rom[tbl_off],
                    rom[tbl_off + 1],
                    rom[tbl_off + 2],
                    rom[tbl_off + 3],
                ]);
                let sz0 = u16::from_le_bytes([rom[tbl_off + 4], rom[tbl_off + 5]]);
                let fl0 = u16::from_le_bytes([rom[tbl_off + 6], rom[tbl_off + 7]]);
                if rel0 == 0 && sz0 >= 32 && fl0 == 0 {
                    // Look for companion `data_base` ROM pointer within +4..=+32 bytes.
                    let win_end = (off + 36).min(scan_end);
                    let mut p2_off = off + 4;
                    while p2_off + 4 <= win_end {
                        let ptr2 = u32::from_le_bytes([
                            rom[p2_off],
                            rom[p2_off + 1],
                            rom[p2_off + 2],
                            rom[p2_off + 3],
                        ]);
                        if let Some(base_off) = rom_ptr_to_off(ptr2, rom.len()) {
                            if base_off != tbl_off && !seen_bases.contains(&base_off) {
                                if let Ok(bank) = parse_capcom_rmf_bank(rom, tbl_off, base_off) {
                                    seen_bases.push(base_off);
                                    hits.push(DetectedFormatExtent {
                                        format_id: FORMAT_ID_CAPCOM_RMF_BANK,
                                        subkind: "descriptor_table",
                                        offset: bank.table_offset,
                                        size: bank.table_size,
                                    });
                                    hits.push(DetectedFormatExtent {
                                        format_id: FORMAT_ID_CAPCOM_RMF_BANK,
                                        subkind: "lz_data_bank",
                                        offset: bank.data_base,
                                        size: bank.data_size,
                                    });
                                }
                            }
                        }
                        p2_off += 4;
                    }
                }
            }
        }
        off += 4;
    }

    hits
}

/// Validate a standalone `studio.capcom-rmf-bank` descriptor table slice without full ROM context.
///
/// For full ROM-aware verification (both descriptor tables and compressed LZ data banks with
/// per-entry `compress.capcom-rmf-lz` decompression), use [`validate_in_rom`].
pub fn validate_descriptor_table_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < ENTRY_SIZE * MIN_ENTRIES || !slice.len().is_multiple_of(ENTRY_SIZE) {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank descriptor table size",
            value: slice.len() as u64,
        });
    }
    let count = slice.len() / ENTRY_SIZE;
    if count > MAX_ENTRIES {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank entry_count",
            value: count as u64,
        });
    }
    let rel0 = u32_at(slice, 0)? as usize;
    let sz0 = usize::from(u16_at(slice, 4)?);
    let fl0 = u16_at(slice, 6)?;
    if rel0 != 0 || sz0 < 32 || fl0 != 0 {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank entry0",
            value: rel0 as u64,
        });
    }
    let mut forward_steps = 0usize;
    let mut prev_rel = 0usize;
    for idx in 0..count {
        let eoff = idx * ENTRY_SIZE;
        let rel = u32_at(slice, eoff)? as usize;
        let sz = usize::from(u16_at(slice, eoff + 4)?);
        let fl = u16_at(slice, eoff + 6)?;
        if sz == 0 || fl != 0 || (rel & 3) != 0 {
            return Err(Error::InvalidField {
                what: "capcom-rmf-bank descriptor entry",
                value: idx as u64,
            });
        }
        if idx > 0 && rel > prev_rel {
            forward_steps += 1;
        }
        prev_rel = rel;
    }
    if forward_steps < MIN_ENTRIES / 2 {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank forward_steps",
            value: forward_steps as u64,
        });
    }
    Ok(())
}

fn validate_in_rom_direct(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let _end = offset
        .checked_add(size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        })?;
    if size < ENTRY_SIZE * MIN_ENTRIES || (offset & 3) != 0 {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank extent",
            value: offset as u64,
        });
    }
    for ext in scan_capcom_rmf_bank(rom) {
        if ext.offset == offset && ext.size == size {
            return Ok(());
        }
    }
    Err(Error::InvalidField {
        what: "capcom-rmf-bank validate_in_rom failed",
        value: offset as u64,
    })
}

/// Validate a `studio.capcom-rmf-bank` descriptor table or compressed LZ data bank extent inside
/// `rom` (with bank-switched multi-cart sub-ROM fallback).
pub fn validate_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::InvalidField {
            what: "capcom-rmf-bank validate_in_rom failed",
            value: offset as u64,
        });
    };
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        });
    }
    if validate_in_rom_direct(rom, offset, size).is_ok() {
        return Ok(());
    }
    for sub in crate::scan_multicart_subroms(rom) {
        let Some(sub_end) = sub.offset.checked_add(sub.length) else {
            continue;
        };
        if sub_end <= rom.len() && offset >= sub.offset && end <= sub_end {
            let sub_slice = &rom[sub.offset..sub_end];
            if validate_in_rom_direct(sub_slice, offset - sub.offset, size).is_ok() {
                return Ok(());
            }
        }
    }
    Err(Error::InvalidField {
        what: "capcom-rmf-bank validate_in_rom failed",
        value: offset as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::super::align_up_4;
    use super::*;
    use gba_compress::encode_capcom_rmf_lz_raw;

    #[test]
    fn synthetic_bank_parses_and_scans() {
        let mut rom = vec![0u8; 0x20000];
        let tbl_off = 0x10400usize;
        let data_base = 0x12000usize;

        // Place literal pool pair in first 64 KiB.
        let lp = 0x2000usize;
        rom[lp..lp + 4].copy_from_slice(&(GBA_ROM_BASE + tbl_off as u32).to_le_bytes());
        rom[lp + 16..lp + 20].copy_from_slice(&(GBA_ROM_BASE + data_base as u32).to_le_bytes());

        let mut cur_rel = 0usize;
        for i in 0..20usize {
            let mut raw = vec![0u8; 512];
            for (j, b) in raw.iter_mut().enumerate() {
                *b = ((i * 37 + j * 13 + (j >> 2) * 7) & 0xFF) as u8;
            }
            let comp = encode_capcom_rmf_lz_raw(&raw).expect("encode");
            let eoff = tbl_off + i * ENTRY_SIZE;
            rom[eoff..eoff + 4].copy_from_slice(&(cur_rel as u32).to_le_bytes());
            rom[eoff + 4..eoff + 6].copy_from_slice(&(raw.len() as u16).to_le_bytes());
            rom[eoff + 6..eoff + 8].copy_from_slice(&0u16.to_le_bytes());
            let dst = data_base + cur_rel;
            rom[dst..dst + comp.len()].copy_from_slice(&comp);
            cur_rel = align_up_4(cur_rel + comp.len());
        }

        let bank = parse_capcom_rmf_bank(&rom, tbl_off, data_base).expect("parse bank");
        assert_eq!(bank.entries.len(), 20);
        assert_eq!(bank.table_size, 160);

        let hits = scan_capcom_rmf_bank(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, tbl_off);
        assert_eq!(hits[1].offset, data_base);

        // Both descriptor table and LZ data bank validate in ROM, while wrong extents fail.
        validate_in_rom(&rom, hits[0].offset, hits[0].size).expect("validate table in rom");
        validate_in_rom(&rom, hits[1].offset, hits[1].size).expect("validate data bank in rom");
        validate_descriptor_table_slice(&rom[hits[0].offset..hits[0].offset + hits[0].size])
            .expect("validate descriptor table slice");
        assert!(validate_in_rom(&rom, hits[0].offset, hits[0].size + 8).is_err());
        assert!(validate_in_rom(&rom, 0x1000, 256).is_err());
    }
}
