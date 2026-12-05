//! Orbital Media 8bpp isometric tile-cache bank parser, symmetric writer, and ROM scanner
//! (`studio.orbital-tiles`).
//!
//! Structure:
//! - Bank table: contiguous array of `>= 8` 12-byte little-endian descriptors:
//!   `{ tile_data_va: u32, meta_ptr_array_va: u32, entry_count: u32 }`
//! - Invariants:
//!   - `bank[i + 1].meta_ptr_array_va == bank[i].meta_ptr_array_va + bank[i].entry_count * 4`.
//!   - Every `tile_data_va` is a 4-byte-aligned GBA ROM pointer (`0x0800_0000..`) stepping
//!     strictly monotonically (all decreasing or all increasing) by multiples of `64` bytes
//!     (one 8bpp 8x8 GBA tile).
//!   - Every bank begins with a blank 64-byte tile #0 (`[0u8; 64]`).
//!   - Every pointer inside each bank's `meta_ptr_array_va` points into the ROM image.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_ORBITAL_TILES};

/// GBA ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Size of one 8bpp 8x8 GBA tile in bytes.
pub const TILE_8BPP_BYTES: usize = 64;
/// Minimum number of contiguous bank descriptors required in a verified bank table.
pub const MIN_BANK_ENTRIES: usize = 8;
/// Minimum byte length of a verified tile-cache bank region (`16` tiles = `1 KiB`).
pub const MIN_TILE_BANK_BYTES: usize = 16 * TILE_8BPP_BYTES;
/// Maximum plausible `entry_count` in a single bank descriptor.
const MAX_ENTRY_COUNT: u32 = 65_536;

/// One 12-byte descriptor in an Orbital Media tile-cache bank table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrbitalBankDescriptor {
    /// GBA ROM virtual address (`0x08xxxxxx`) of this bank's 8bpp tile data.
    pub tile_data_va: u32,
    /// GBA ROM virtual address (`0x08xxxxxx`) of this bank's `u32` metadata pointer array.
    pub meta_ptr_array_va: u32,
    /// Number of entries in this bank's metadata pointer array.
    pub entry_count: u32,
}

/// Parsed contiguous Orbital Media 8bpp isometric tile-cache bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrbitalTileBank {
    /// Raw 8bpp tile data (exact multiple of 64 bytes; tile #0 is blank).
    pub data: Vec<u8>,
    /// Exact consumed byte length (`data.len()`).
    pub consumed_end: usize,
}

impl OrbitalTileBank {
    /// Exact consumed byte length of this tile-cache bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of 8bpp 8x8 tiles in this bank.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.data.len() / TILE_8BPP_BYTES
    }

    /// Borrow 8bpp tile `index` (`64` bytes).
    #[must_use]
    pub fn tile(&self, index: usize) -> Option<&[u8]> {
        let start = index.checked_mul(TILE_8BPP_BYTES)?;
        let end = start.checked_add(TILE_8BPP_BYTES)?;
        self.data.get(start..end)
    }

    /// Serialize this tile-cache bank back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.data.len() < MIN_TILE_BANK_BYTES || !self.data.len().is_multiple_of(TILE_8BPP_BYTES)
        {
            return Err(Error::InvalidField {
                what: "Orbital tile bank length",
                value: self.data.len() as u64,
            });
        }
        Ok(self.data.clone())
    }
}

#[inline]
fn va_to_rom_offset(va: u32, rom_len: usize) -> Option<usize> {
    let off = va.checked_sub(ROM_BASE)? as usize;
    (off < rom_len).then_some(off)
}

/// Parse a verified Orbital Media 8bpp tile-cache bank slice.
pub fn parse(slice: &[u8]) -> Result<OrbitalTileBank> {
    if slice.len() < MIN_TILE_BANK_BYTES {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_TILE_BANK_BYTES,
            available: slice.len(),
        });
    }
    if !slice.len().is_multiple_of(TILE_8BPP_BYTES) {
        return Err(Error::InvalidField {
            what: "Orbital tile bank must be 64-byte aligned",
            value: slice.len() as u64,
        });
    }
    if slice[..TILE_8BPP_BYTES] != [0u8; TILE_8BPP_BYTES] {
        return Err(Error::InvalidField {
            what: "Orbital tile bank tile #0 must be blank",
            value: 0,
        });
    }
    if !slice[TILE_8BPP_BYTES..].iter().any(|&b| b != 0) {
        return Err(Error::InvalidField {
            what: "Orbital tile bank payload is all zeros",
            value: slice.len() as u64,
        });
    }

    Ok(OrbitalTileBank {
        data: slice.to_vec(),
        consumed_end: slice.len(),
    })
}

/// Parse a contiguous Orbital Media 12-byte bank descriptor table starting at `rom[table_offset..]`.
#[must_use]
pub fn parse_bank_table(rom: &[u8], table_offset: usize) -> Option<Vec<OrbitalBankDescriptor>> {
    if table_offset + MIN_BANK_ENTRIES * 12 > rom.len() {
        return None;
    }

    let t0 = u32_at(rom, table_offset).ok()?;
    let m0 = u32_at(rom, table_offset + 4).ok()?;
    let c0 = u32_at(rom, table_offset + 8).ok()?;
    if (t0 & 3) != 0 || (m0 & 3) != 0 || c0 > MAX_ENTRY_COUNT {
        return None;
    }
    let t0_off = va_to_rom_offset(t0, rom.len())?;
    let m0_off = va_to_rom_offset(m0, rom.len())?;
    if m0_off.checked_add((c0 as usize).checked_mul(4)?)? > rom.len() {
        return None;
    }
    if t0_off + TILE_8BPP_BYTES > rom.len() || rom[t0_off..t0_off + TILE_8BPP_BYTES] != [0u8; 64] {
        return None;
    }

    let t1 = u32_at(rom, table_offset + 12).ok()?;
    let m1 = u32_at(rom, table_offset + 16).ok()?;
    let c1 = u32_at(rom, table_offset + 20).ok()?;
    let expected_m1 = m0.checked_add(c0.checked_mul(4)?)?;
    if m1 != expected_m1 || (t1 & 3) != 0 || c1 > MAX_ENTRY_COUNT || t1 == t0 {
        return None;
    }
    let descending = t1 < t0;
    let first_diff = if descending { t0 - t1 } else { t1 - t0 } as usize;
    if first_diff < TILE_8BPP_BYTES || !first_diff.is_multiple_of(TILE_8BPP_BYTES) {
        return None;
    }

    let mut entries = vec![OrbitalBankDescriptor {
        tile_data_va: t0,
        meta_ptr_array_va: m0,
        entry_count: c0,
    }];

    let mut cur = table_offset + 12;
    while cur + 12 <= rom.len() {
        let ti = u32_at(rom, cur).ok()?;
        let mi = u32_at(rom, cur + 4).ok()?;
        let ci = u32_at(rom, cur + 8).ok()?;
        let prev = *entries.last()?;

        let expected_mi = prev.meta_ptr_array_va.checked_add(prev.entry_count.checked_mul(4)?)?;
        if mi != expected_mi || (ti & 3) != 0 || ci > MAX_ENTRY_COUNT {
            break;
        }
        let Some(ti_off) = va_to_rom_offset(ti, rom.len()) else {
            break;
        };
        let Some(mi_off) = va_to_rom_offset(mi, rom.len()) else {
            break;
        };
        let Some(mi_end) = mi_off.checked_add((ci as usize).checked_mul(4)?) else {
            break;
        };
        if mi_end > rom.len() {
            break;
        }
        let step = if descending {
            if ti >= prev.tile_data_va {
                break;
            }
            (prev.tile_data_va - ti) as usize
        } else {
            if ti <= prev.tile_data_va {
                break;
            }
            (ti - prev.tile_data_va) as usize
        };
        if step < TILE_8BPP_BYTES || !step.is_multiple_of(TILE_8BPP_BYTES) {
            break;
        }
        if ti_off + TILE_8BPP_BYTES > rom.len() || rom[ti_off..ti_off + TILE_8BPP_BYTES] != [0u8; 64]
        {
            break;
        }

        entries.push(OrbitalBankDescriptor {
            tile_data_va: ti,
            meta_ptr_array_va: mi,
            entry_count: ci,
        });
        cur += 12;
    }

    if entries.len() < MIN_BANK_ENTRIES {
        return None;
    }

    // Validate total entry count and verify all metadata pointer array targets point inside ROM.
    let mut total_meta_ptrs = 0usize;
    for entry in &entries {
        total_meta_ptrs += entry.entry_count as usize;
        let m_off = va_to_rom_offset(entry.meta_ptr_array_va, rom.len())?;
        for i in 0..entry.entry_count as usize {
            let ptr = u32_at(rom, m_off + i * 4).ok()?;
            va_to_rom_offset(ptr, rom.len())?;
        }
    }
    if total_meta_ptrs < MIN_BANK_ENTRIES {
        return None;
    }

    Some(entries)
}

/// Estimate the byte length of the highest-address tile bank from its metadata tilemap indices.
fn estimate_top_bank_bytes(
    rom: &[u8],
    top: OrbitalBankDescriptor,
    next_meta_ptr_va: Option<u32>,
) -> usize {
    if top.entry_count == 0 {
        return 0;
    }
    let Some(m_off) = va_to_rom_offset(top.meta_ptr_array_va, rom.len()) else {
        return 0;
    };
    let count = top.entry_count as usize;
    let mut ptrs = Vec::with_capacity(count);
    for i in 0..count {
        let Ok(p) = u32_at(rom, m_off + i * 4) else {
            return 0;
        };
        let Some(po) = va_to_rom_offset(p, rom.len()) else {
            return 0;
        };
        ptrs.push(po);
    }

    let mut max_tile_idx = 0usize;
    for i in 0..ptrs.len() {
        let start = ptrs[i];
        let end = if i + 1 < ptrs.len() {
            ptrs[i + 1]
        } else if let Some(next_va) = next_meta_ptr_va {
            va_to_rom_offset(next_va, rom.len()).unwrap_or(start)
        } else {
            start
        };
        if end <= start + 2 || end > rom.len() || end - start > 0x20000 {
            continue;
        }
        let mut pos = start + 2;
        while pos + 2 <= end {
            if let Ok(word) = u16_at(rom, pos) {
                let idx = usize::from(word & 0x3FFF);
                if idx != 0x3FFF && idx > max_tile_idx {
                    max_tile_idx = idx;
                }
            }
            pos += 2;
        }
    }

    if max_tile_idx == 0 {
        return 0;
    }
    let bytes = (max_tile_idx + 1) * TILE_8BPP_BYTES;
    let top_off = va_to_rom_offset(top.tile_data_va, rom.len()).unwrap_or(rom.len());
    if top_off + bytes <= rom.len() {
        bytes
    } else {
        0
    }
}

/// Scan a GBA ROM image for verified Orbital Media 8bpp isometric tile-cache banks.
#[must_use]
pub fn scan_orbital_tiles(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < MIN_TILE_BANK_BYTES {
        return out;
    }

    let mut seen_spans = Vec::<(usize, usize)>::new();
    let mut off = 0usize;
    while off + MIN_BANK_ENTRIES * 12 <= rom.len() {
        if let Some(entries) = parse_bank_table(rom, off) {
            let count = entries.len();
            let min_va = entries
                .iter()
                .map(|e| e.tile_data_va)
                .min()
                .expect("entries non-empty");
            let max_idx = entries
                .iter()
                .enumerate()
                .max_by_key(|(_, e)| e.tile_data_va)
                .map(|(i, _)| i)
                .expect("entries non-empty");
            let top = entries[max_idx];
            let next_meta_first_ptr = entries
                .get(max_idx + 1)
                .filter(|e| e.entry_count > 0)
                .and_then(|e| va_to_rom_offset(e.meta_ptr_array_va, rom.len()))
                .and_then(|mo| u32_at(rom, mo).ok());

            let min_off = (min_va - ROM_BASE) as usize;
            let max_off = (top.tile_data_va - ROM_BASE) as usize;
            let top_extra = estimate_top_bank_bytes(rom, top, next_meta_first_ptr);
            let span_end = max_off + top_extra;
            let span_size = span_end.saturating_sub(min_off);

            if span_size >= MIN_TILE_BANK_BYTES
                && span_end <= rom.len()
                && parse(&rom[min_off..span_end]).is_ok()
                && !seen_spans.contains(&(min_off, span_size))
            {
                seen_spans.push((min_off, span_size));
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_ORBITAL_TILES,
                    subkind: "orbital-8bpp-tile-cache",
                    offset: min_off,
                    size: span_size,
                });
            }
            off += count * 12;
        } else {
            off += 4;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_synthetic_orbital_bank() {
        let mut rom = vec![0xFFu8; 0x8000];
        let bank_count = 8usize;
        let bank_stride = 0x400usize; // 16 tiles per bank
        let tiles_base = 0x2000usize;
        let meta_ptrs_base = 0x0400usize;
        let meta_data_base = 0x0800usize;
        let table_off = 0x0100usize;

        // Write 8 descending tile banks at tiles_base..tiles_base + 8 * 0x400
        for bi in 0..bank_count {
            let bank_off = tiles_base + (bank_count - 1 - bi) * bank_stride;
            // Blank tile #0 (64B of 0x00), non-zero tiles #1..#15
            rom[bank_off..bank_off + 64].fill(0);
            for b in &mut rom[bank_off + 64..bank_off + bank_stride] {
                *b = (bi as u8 + 1) * 7;
            }
        }

        // Write metadata pointer arrays + dummy tilemap metadata
        let mut m_cursor = meta_ptrs_base;
        let mut d_cursor = meta_data_base;
        for bi in 0..bank_count {
            let bank_off = tiles_base + (bank_count - 1 - bi) * bank_stride;
            let entry_count = 2u32;
            let tbl_pos = table_off + bi * 12;
            rom[tbl_pos..tbl_pos + 4].copy_from_slice(&(ROM_BASE + bank_off as u32).to_le_bytes());
            rom[tbl_pos + 4..tbl_pos + 8]
                .copy_from_slice(&(ROM_BASE + m_cursor as u32).to_le_bytes());
            rom[tbl_pos + 8..tbl_pos + 12].copy_from_slice(&entry_count.to_le_bytes());

            for _ in 0..entry_count {
                rom[m_cursor..m_cursor + 4]
                    .copy_from_slice(&(ROM_BASE + d_cursor as u32).to_le_bytes());
                m_cursor += 4;
                // Write small tilemap referencing tile #15
                rom[d_cursor..d_cursor + 2].copy_from_slice(&[2, 2]);
                rom[d_cursor + 2..d_cursor + 4].copy_from_slice(&15u16.to_le_bytes());
                rom[d_cursor + 4..d_cursor + 6].copy_from_slice(&14u16.to_le_bytes());
                d_cursor += 6;
            }
        }

        let found = scan_orbital_tiles(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, tiles_base);
        assert_eq!(found[0].size, bank_count * bank_stride);

        let slice = &rom[found[0].offset..found[0].offset + found[0].size];
        let parsed = parse(slice).expect("parse orbital tile bank");
        assert_eq!(parsed.tile_count(), bank_count * (bank_stride / 64));
        assert_eq!(parsed.tile(0), Some(&[0u8; 64][..]));
        assert_eq!(parsed.to_bytes().expect("repack"), slice);
    }

    #[test]
    fn rejects_invalid_and_truncated_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 512]).is_err());
        assert!(parse(&[0u8; MIN_TILE_BANK_BYTES]).is_err()); // all-zero rejected
        assert!(parse(&[1u8; MIN_TILE_BANK_BYTES]).is_err()); // non-blank tile #0 rejected
        let mut unaligned = vec![1u8; MIN_TILE_BANK_BYTES + 16];
        unaligned[..64].fill(0);
        assert!(parse(&unaligned).is_err());
    }
}
