//! Inti Creates 20-byte Self-Relative Graphics & Palette Bank parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.inti-creates-gfx-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail Inti Creates GBA decompilations:
//! - *Mega Man Zero* (`AZCE-r0-cf50...`): `FUN_08006326` indexes 20-byte (`* 0x14`)
//!   self-relative graphic descriptors, passing `desc + 0x00` to `FUN_08001574` (tile transfer)
//!   and `desc + 0x0C` to `FUN_0800179c` (palette transfer).
//! - *Mega Man Zero 4* (`B4ZE-r0-61c3...`): `FUN_0800249a` / `FUN_0800249c` resolve
//!   `*piVar6 + (int)piVar6` self-relative descriptor offsets.
//! - Also verified across *Rockman Zero* (`ARZJ`), *Mega Man Zero 2* (`A62E`),
//!   *Mega Man Zero 3* (`BZ3E`), *Mega Man Battle Chip Challenge* (`A89E`),
//!   *Crayon Shin-chan: Arashi o Yobu Cinemaland* (`BKCJ`), *Crayon Shin-chan: Densetsu o Yobu*
//!   (`BC2J`), and *Fantastic Children* (`BFCJ`).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `N` contiguous 20-byte (`5 × u32`) descriptor records (`2 <= N <= 2000`), where
//!   `entry[0].tile_rel == N * 20`:
//!   - `+0x00`: `tile_rel: u32` — byte offset to tile data relative to this entry's start (`k * 20 + tile_rel`)
//!   - `+0x04`: `tile_flags_and_size: u32` — low 24 bits = `tile_size` (`16 <= tile_size <= 0x80000`, 4-byte aligned);
//!     high byte = transfer/mode flags
//!   - `+0x08`: `vram_param: u32` — VRAM destination / transfer word count parameter
//!   - `+0x0C`: `pal_rel: u32` — byte offset to palette/trailer data relative to `k * 20 + 12`
//!   - `+0x10`: `pal_flags_and_size: u32` — low 16 bits = `pal_size` (`<= 0x4000`, even); high 16 bits = palette slot/flags
//! - Contiguous payload immediately follows the `N × 20`-byte descriptor table:
//!   - For every entry `k in 0..N`: `tile_off_k + tile_size_k == pal_off_k`, and
//!     for `k > 0`: `tile_off_k == prev_end` or `tile_off_k == align_up_4(prev_end)`.

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_INTI_CREATES_GFX_BANK};

/// Size of one Inti Creates self-relative graphics descriptor record in bytes.
pub const DESCRIPTOR_SIZE: usize = 20;
/// Minimum number of chained descriptor records in a valid bank.
pub const MIN_ENTRIES: usize = 2;
/// Maximum number of descriptor records in a valid bank.
pub const MAX_ENTRIES: usize = 2_000;
/// Minimum tile payload size per descriptor (`16` bytes).
pub const MIN_TILE_SIZE: usize = 16;
/// Maximum tile payload size per descriptor (`512 KiB`).
pub const MAX_TILE_SIZE: usize = 0x80000;
/// Maximum palette/trailer payload size per descriptor (`16 KiB`).
pub const MAX_PAL_SIZE: usize = 0x4000;
/// Minimum total bank byte size emitted by the ROM scanner.
pub const MIN_SCAN_BANK_BYTES: usize = 256;

/// Parsed 20-byte Inti Creates self-relative graphic descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntiCreatesGfxEntry {
    /// Self-relative byte offset to tile data (`entry_off + tile_rel`).
    pub tile_rel: u32,
    /// Raw flags-and-size word (`tile_size = tile_flags_and_size & 0x00FF_FFFF`).
    pub tile_flags_and_size: u32,
    /// VRAM destination / transfer parameter word.
    pub vram_param: u32,
    /// Self-relative byte offset to palette/trailer data (`entry_off + 12 + pal_rel`).
    pub pal_rel: u32,
    /// Raw palette flags-and-size word (`pal_size = pal_flags_and_size & 0xFFFF`).
    pub pal_flags_and_size: u32,
    /// Resolved byte offset of tile data from bank start.
    pub tile_offset: usize,
    /// Resolved byte length of tile data.
    pub tile_size: usize,
    /// Resolved byte offset of palette/trailer data from bank start.
    pub pal_offset: usize,
    /// Resolved byte length of palette/trailer data.
    pub pal_size: usize,
}

/// Parsed Inti Creates 20-byte self-relative graphics bank (`studio.inti-creates-gfx-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntiCreatesGfxBank {
    /// Parsed 20-byte descriptor records.
    pub entries: Vec<IntiCreatesGfxEntry>,
    /// Raw verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length of this bank.
    pub consumed_end: usize,
}

impl IntiCreatesGfxBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Slice of raw tile bytes for entry `index`.
    #[must_use]
    pub fn entry_tiles(&self, index: usize) -> Option<&[u8]> {
        let e = self.entries.get(index)?;
        self.raw.get(e.tile_offset..e.tile_offset + e.tile_size)
    }

    /// Slice of raw palette/trailer bytes for entry `index`.
    #[must_use]
    pub fn entry_palette(&self, index: usize) -> Option<&[u8]> {
        let e = self.entries.get(index)?;
        self.raw.get(e.pal_offset..e.pal_offset + e.pal_size)
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(slice: &[u8]) -> Option<(Vec<IntiCreatesGfxEntry>, usize)> {
    if slice.len() < MIN_ENTRIES * DESCRIPTOR_SIZE {
        return None;
    }

    let w0 = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES * DESCRIPTOR_SIZE..=MAX_ENTRIES * DESCRIPTOR_SIZE).contains(&w0)
        || !w0.is_multiple_of(DESCRIPTOR_SIZE)
        || w0 >= slice.len()
    {
        return None;
    }
    let count = w0 / DESCRIPTOR_SIZE;

    let mut entries = Vec::with_capacity(count);
    let mut prev_end = w0;

    for k in 0..count {
        let eoff = k * DESCRIPTOR_SIZE;
        let tile_rel = u32_at(slice, eoff).ok()?;
        let tile_flags_and_size = u32_at(slice, eoff + 4).ok()?;
        let vram_param = u32_at(slice, eoff + 8).ok()?;
        let pal_rel = u32_at(slice, eoff + 12).ok()?;
        let pal_flags_and_size = u32_at(slice, eoff + 16).ok()?;

        let tile_size = (tile_flags_and_size & 0x00FF_FFFF) as usize;
        let pal_size = (pal_flags_and_size & 0xFFFF) as usize;
        if !(MIN_TILE_SIZE..=MAX_TILE_SIZE).contains(&tile_size) || (tile_size & 3) != 0 {
            return None;
        }
        if pal_size > MAX_PAL_SIZE || (pal_size & 1) != 0 {
            return None;
        }

        let tile_offset = eoff.checked_add(tile_rel as usize)?;
        let pal_offset = eoff.checked_add(12)?.checked_add(pal_rel as usize)?;

        if k == 0 {
            if tile_offset != w0 {
                return None;
            }
        } else if tile_offset != prev_end && tile_offset != align_up_4(prev_end) {
            return None;
        }

        if tile_offset.checked_add(tile_size)? != pal_offset {
            return None;
        }
        let entry_end = pal_offset.checked_add(pal_size)?;
        if entry_end > slice.len() {
            return None;
        }
        prev_end = entry_end;

        entries.push(IntiCreatesGfxEntry {
            tile_rel,
            tile_flags_and_size,
            vram_param,
            pal_rel,
            pal_flags_and_size,
            tile_offset,
            tile_size,
            pal_offset,
            pal_size,
        });
    }

    if prev_end <= w0 {
        return None;
    }

    Some((entries, prev_end))
}

/// Parse and strictly validate an Inti Creates 20-byte self-relative graphics bank at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<IntiCreatesGfxBank> {
    let (entries, consumed_end) = validate_at(slice).ok_or(Error::InvalidField {
        what: "studio.inti-creates-gfx-bank descriptor table",
        value: slice.len() as u64,
    })?;
    Ok(IntiCreatesGfxBank {
        entries,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Validate a `studio.inti-creates-gfx-bank` slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for Inti Creates 20-byte self-relative graphics banks
/// (`studio.inti-creates-gfx-bank`).
#[must_use]
pub fn scan_inti_creates_gfx_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < MIN_SCAN_BANK_BYTES {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut off = 0usize;
    let limit = rom.len().saturating_sub(MIN_ENTRIES * DESCRIPTOR_SIZE);

    while off <= limit {
        // Fast pre-filter on entry 0 before full validation.
        if let Ok(w0) = u32_at(rom, off) {
            let w0_usize = w0 as usize;
            if (MIN_ENTRIES * DESCRIPTOR_SIZE..=MAX_ENTRIES * DESCRIPTOR_SIZE).contains(&w0_usize)
                && w0_usize.is_multiple_of(DESCRIPTOR_SIZE)
            {
                if let Some((_entries, end)) = validate_at(&rom[off..]) {
                    if end >= MIN_SCAN_BANK_BYTES {
                        out.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_INTI_CREATES_GFX_BANK,
                            subkind: "inti-creates-gfx-bank",
                            offset: off,
                            size: end,
                        });
                        off = align_up_4(off + end);
                        continue;
                    }
                }
            }
        }
        off += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bank(specs: &[(usize, usize)]) -> Vec<u8> {
        let count = specs.len();
        let table_size = count * DESCRIPTOR_SIZE;
        let mut payload = Vec::new();
        let mut table = Vec::with_capacity(table_size);

        for (k, &(tile_sz, pal_sz)) in specs.iter().enumerate() {
            let eoff = k * DESCRIPTOR_SIZE;
            let tile_off = table_size + payload.len();
            let pal_off = tile_off + tile_sz;
            let tile_rel = (tile_off - eoff) as u32;
            let tile_flags_and_size = 0x8000_0000u32 | (tile_sz as u32);
            let vram_param = 0x0020_0000u32 | ((tile_sz / 4) as u32);
            let pal_rel = (pal_off - (eoff + 12)) as u32;
            let pal_flags_and_size = 0x0400_0000u32 | (pal_sz as u32);

            table.extend_from_slice(&tile_rel.to_le_bytes());
            table.extend_from_slice(&tile_flags_and_size.to_le_bytes());
            table.extend_from_slice(&vram_param.to_le_bytes());
            table.extend_from_slice(&pal_rel.to_le_bytes());
            table.extend_from_slice(&pal_flags_and_size.to_le_bytes());

            payload.extend((0..tile_sz).map(|i| ((i + k * 13 + 1) & 0xFF) as u8));
            payload.extend((0..pal_sz).map(|i| ((i * 7 + k) & 0x7F) as u8));
        }

        let mut out = table;
        out.extend_from_slice(&payload);
        out
    }

    #[test]
    fn roundtrip_and_scan_synthetic_inti_creates_bank() {
        let bank_bytes = build_synthetic_bank(&[(0x100, 0x20), (0x180, 0x20), (0xC0, 0x40)]);
        let bank = parse(&bank_bytes).expect("parse");
        assert_eq!(bank.entries.len(), 3);
        assert_eq!(bank.consumed_end(), bank_bytes.len());
        assert_eq!(bank.entry_tiles(0).unwrap().len(), 0x100);
        assert_eq!(bank.entry_palette(2).unwrap().len(), 0x40);
        assert_eq!(bank.to_bytes().unwrap(), bank_bytes);

        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&bank_bytes);
        rom.extend_from_slice(&[0u8; 0x100]);
        let extents = scan_inti_creates_gfx_banks(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].offset, 0x100);
        assert_eq!(extents[0].size, bank_bytes.len());
    }

    #[test]
    fn rejects_broken_chaining() {
        let mut bank_bytes = build_synthetic_bank(&[(0x100, 0x20), (0x100, 0x20)]);
        // Corrupt entry 1's tile_rel by +4 bytes
        let bad = u32_at(&bank_bytes, 20).unwrap() + 4;
        bank_bytes[20..24].copy_from_slice(&bad.to_le_bytes());
        assert!(parse(&bank_bytes).is_err());
    }

    #[test]
    fn rejects_zero_noise() {
        let rom = vec![0u8; 4096];
        assert!(scan_inti_creates_gfx_banks(&rom).is_empty());
    }
}
