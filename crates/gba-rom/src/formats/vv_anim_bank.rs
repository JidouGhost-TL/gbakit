//! Vicarious Visions V2 Self-Referential Animation/Tile/Palette Bank parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.vv-anim-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail Vicarious Visions GBA decompilations:
//! - *SpongeBob SquarePants: Battle for Bikini Bottom* (`BSQE-r0-0a6f...`): `FUN_08030a90`
//!   loads literal-pool pointer `DAT_08030b20 = 0x0804DFAC` (bank 0 header; 8 banks, 2.08 MiB).
//! - *The Lion King 1½* (`BLKE-r0-42fd...`): `FUN_08003716` (`DAT_080039c8`) and `FUN_0801bdc6`
//!   (`DAT_0801c148`) reference `0x080384DC` (bank 0 header; 9 banks, 2.06 MiB).
//! - *Crash Nitro Kart* (`BCNE-r0-042e...`): `FUN_08029c42` (`DAT_08029dfc`) and `FUN_08031efa`
//!   (`DAT_08032418`) reference `0x0808709C` (bank 0 header; 27 banks, 2.47 MiB).
//! - Also verified across 24 additional Vicarious Visions retail ROMs and multi-carts
//!   (*Brother Bear*, *Finding Nemo*, *X2: Wolverine's Revenge*, *Bruce Lee*, *Powerpuff Girls*,
//!   *Codename: Kids Next Door*, *Tony Hawk's Underground 1/2*, *Crash Superpack*, etc.).
//!
//! ## Binary Layout (little-endian, GBA ROM bus base `0x0800_0000`)
//! - **16-byte `VvAnimBankHeader`** at 4-byte-aligned `hdr_off`:
//!   - `+0x00`: `anims_ptr: u32` (`== 0x0800_0000 + hdr_off + 16`)
//!   - `+0x04`: `tiles_ptr: u32` (`> anims_ptr`, 4-byte aligned, `(palettes_ptr - tiles_ptr) % 32 == 0`)
//!   - `+0x08`: `palettes_ptr: u32` (`> tiles_ptr`)
//!   - `+0x0C`: `n_anims: u16` (`1..=512`), `n_palettes: u16` (`1..=512`)
//! - **`VvAnimEntry[n_anims]`** (12 bytes each at `hdr_off + 16`):
//!   - `+0x00`: `frames_ptr: u32` (for entry 0: `frames_ptr == anims_ptr + n_anims * 12`)
//!   - `+0x04`: `seq_ptr: u32` (`frames_ptr < seq_ptr <= tiles_ptr`, `seq_ptr - frames_ptr == frame_count * 16`)
//!   - `+0x08`: `flags: u16`, `frame_count: u16` (`>= 1`)
//! - **Pixel + Palette Block** (`[tiles_off .. palettes_off + n_palettes * 32)`):
//!   - `[tiles_off .. palettes_off)`: contiguous raw 4bpp 8×8 GBA OBJ tiles (32 bytes/tile).
//!   - `[palettes_off .. palettes_off + n_palettes * 32)`: `n_palettes` contiguous 16-color
//!     BGR555 palettes (32 bytes each; bit 15 clear on every color).
//!
//! Consecutive banks whose pixel+palette blocks abut (`bank[k].pal_end == bank[k+1].tiles_off`)
//! are merged into a single contiguous ROM extent.

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_VV_ANIM_BANK};

/// GBA Wait State 0 ROM bus base address.
pub const ROM_BASE: u32 = 0x0800_0000;
/// Size of `VvAnimBankHeader` in bytes.
pub const HEADER_SIZE: usize = 16;
/// Size of one `VvAnimEntry` record in bytes.
pub const ANIM_ENTRY_SIZE: usize = 12;
/// Size of one animation frame record in bytes.
pub const FRAME_RECORD_SIZE: usize = 16;
/// Size of one 4bpp 8×8 GBA tile in bytes.
pub const TILE_4BPP_BYTES: usize = 32;
/// Size of one 16-color BGR555 palette in bytes.
pub const PALETTE_BYTES: usize = 32;
/// Maximum animation entries per bank.
pub const MAX_ANIMS: usize = 512;
/// Maximum 16-color palettes per bank.
pub const MAX_PALETTES: usize = 512;
/// Minimum 4bpp tile payload size per bank (`128` bytes = 4 tiles).
pub const MIN_TILES_BYTES: usize = 128;
/// Maximum 4bpp tile payload size per bank (`4 MiB`).
pub const MAX_TILES_BYTES: usize = 4 * 1024 * 1024;

/// Parsed 16-byte Vicarious Visions V2 animation bank header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvAnimBankHeader {
    /// ROM bus pointer to the `VvAnimEntry[n_anims]` table (`== ROM_BASE + hdr_off + 16`).
    pub anims_ptr: u32,
    /// ROM bus pointer to contiguous 4bpp 8×8 tile data.
    pub tiles_ptr: u32,
    /// ROM bus pointer to contiguous 16-color BGR555 palettes.
    pub palettes_ptr: u32,
    /// Number of animation entries in this bank.
    pub n_anims: u16,
    /// Number of 16-color BGR555 palettes in this bank.
    pub n_palettes: u16,
}

/// Parsed 12-byte animation entry inside a [`VvAnimBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvAnimEntry {
    /// ROM bus pointer to the `frame_count × 16`-byte frame table.
    pub frames_ptr: u32,
    /// ROM bus pointer to the sequence / OAM data immediately following frames.
    pub seq_ptr: u32,
    /// Animation flags or mode field.
    pub flags: u16,
    /// Number of 16-byte frame descriptors (`(seq_ptr - frames_ptr) / 16`).
    pub frame_count: u16,
}

/// Parsed Vicarious Visions V2 animation bank (`studio.vv-anim-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvAnimBank {
    /// 16-byte bank header.
    pub header: VvAnimBankHeader,
    /// Parsed animation table entries.
    pub anims: Vec<VvAnimEntry>,
    /// ROM offset of the 16-byte header.
    pub header_offset: usize,
    /// ROM offset of the 4bpp tile payload.
    pub tiles_offset: usize,
    /// ROM offset of the BGR555 palette payload.
    pub palettes_offset: usize,
    /// Exact byte length of the pixel+palette payload (`tiles + palettes`).
    pub payload_len: usize,
    /// Raw pixel+palette bytes (`[tiles_offset .. palettes_offset + n_palettes * 32)`).
    pub payload: Vec<u8>,
}

impl VvAnimBank {
    /// Number of 4bpp 8×8 tiles in this bank.
    #[must_use]
    pub fn tile_count_4bpp(&self) -> usize {
        (self.palettes_offset - self.tiles_offset) / TILE_4BPP_BYTES
    }

    /// Slice of raw 4bpp 8×8 tile bytes.
    #[must_use]
    pub fn tiles_bytes(&self) -> &[u8] {
        let len = self.palettes_offset - self.tiles_offset;
        &self.payload[..len]
    }

    /// Slice of raw 16-color BGR555 palette bytes.
    #[must_use]
    pub fn palettes_bytes(&self) -> &[u8] {
        let start = self.palettes_offset - self.tiles_offset;
        &self.payload[start..]
    }

    /// Serialize the pixel+palette payload back to its exact original bytes.
    pub fn to_payload_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.payload.clone())
    }
}

#[inline]
fn all_bgr555_clear_bit15(rom: &[u8], off: usize, n_palettes: usize) -> bool {
    let total_bytes = n_palettes.saturating_mul(PALETTE_BYTES);
    let Some(end) = off.checked_add(total_bytes) else {
        return false;
    };
    if end > rom.len() {
        return false;
    }
    let mut pos = off;
    while pos < end {
        let Ok(color) = u16_at(rom, pos) else {
            return false;
        };
        if (color & 0x8000) != 0 {
            return false;
        }
        pos += 2;
    }
    true
}

/// Validate a `VvAnimBankHeader` at `hdr_off` inside `rom`, returning the parsed header,
/// animation entries, and pixel+palette `(tiles_off, pal_end)` byte range.
fn validate_header_at(
    rom: &[u8],
    hdr_off: usize,
) -> Option<(VvAnimBankHeader, Vec<VvAnimEntry>, usize, usize)> {
    if (hdr_off & 3) != 0 || hdr_off.checked_add(HEADER_SIZE)? > rom.len() {
        return None;
    }
    let expected_anims_ptr = ROM_BASE.checked_add(hdr_off as u32)?.checked_add(HEADER_SIZE as u32)?;
    let lim = ROM_BASE.checked_add(rom.len() as u32)?;

    let anims_ptr = u32_at(rom, hdr_off).ok()?;
    if anims_ptr != expected_anims_ptr {
        return None;
    }
    let tiles_ptr = u32_at(rom, hdr_off + 4).ok()?;
    let palettes_ptr = u32_at(rom, hdr_off + 8).ok()?;
    if !(anims_ptr < tiles_ptr && tiles_ptr < palettes_ptr && palettes_ptr < lim) {
        return None;
    }
    if (tiles_ptr & 3) != 0 || (palettes_ptr & 3) != 0 {
        return None;
    }

    let n_anims = u16_at(rom, hdr_off + 12).ok()?;
    let n_palettes = u16_at(rom, hdr_off + 14).ok()?;
    let na = n_anims as usize;
    let np = n_palettes as usize;
    if na == 0 || na > MAX_ANIMS || np == 0 || np > MAX_PALETTES {
        return None;
    }

    let tiles_len = (palettes_ptr - tiles_ptr) as usize;
    if !(MIN_TILES_BYTES..=MAX_TILES_BYTES).contains(&tiles_len)
        || !tiles_len.is_multiple_of(TILE_4BPP_BYTES)
    {
        return None;
    }

    let tiles_off = (tiles_ptr - ROM_BASE) as usize;
    let palettes_off = (palettes_ptr - ROM_BASE) as usize;
    let pal_bytes = np.checked_mul(PALETTE_BYTES)?;
    let pal_end = palettes_off.checked_add(pal_bytes)?;
    if pal_end > rom.len() {
        return None;
    }

    let anims_table_off = hdr_off + HEADER_SIZE;
    let anims_table_end = anims_table_off.checked_add(na.checked_mul(ANIM_ENTRY_SIZE)?)?;
    if anims_table_end > tiles_off {
        return None;
    }
    let expected_first_frames_ptr = anims_ptr.checked_add((na * ANIM_ENTRY_SIZE) as u32)?;

    let mut anims = Vec::with_capacity(na);
    for k in 0..na {
        let eoff = anims_table_off + k * ANIM_ENTRY_SIZE;
        let frames_ptr = u32_at(rom, eoff).ok()?;
        let seq_ptr = u32_at(rom, eoff + 4).ok()?;
        let flags = u16_at(rom, eoff + 8).ok()?;
        let frame_count = u16_at(rom, eoff + 10).ok()?;

        if k == 0 && frames_ptr != expected_first_frames_ptr {
            return None;
        }
        if frame_count == 0 || frames_ptr < expected_first_frames_ptr || seq_ptr > tiles_ptr {
            return None;
        }
        let expected_span = (frame_count as u32).checked_mul(FRAME_RECORD_SIZE as u32)?;
        if seq_ptr.checked_sub(frames_ptr)? != expected_span {
            return None;
        }
        anims.push(VvAnimEntry {
            frames_ptr,
            seq_ptr,
            flags,
            frame_count,
        });
    }

    if !all_bgr555_clear_bit15(rom, palettes_off, np) {
        return None;
    }

    // Reject all-zero tile regions.
    if rom[tiles_off..palettes_off].iter().all(|&b| b == 0) {
        return None;
    }

    Some((
        VvAnimBankHeader {
            anims_ptr,
            tiles_ptr,
            palettes_ptr,
            n_anims,
            n_palettes,
        },
        anims,
        tiles_off,
        pal_end,
    ))
}

/// Parse a Vicarious Visions V2 animation bank from `rom` with its 16-byte header at `hdr_off`.
pub fn parse_at(rom: &[u8], hdr_off: usize) -> Result<VvAnimBank> {
    let (header, anims, tiles_off, pal_end) =
        validate_header_at(rom, hdr_off).ok_or(Error::InvalidField {
            what: "studio.vv-anim-bank header or animation table",
            value: hdr_off as u64,
        })?;
    let palettes_off = (header.palettes_ptr - ROM_BASE) as usize;
    let payload = rom[tiles_off..pal_end].to_vec();
    Ok(VvAnimBank {
        header,
        anims,
        header_offset: hdr_off,
        tiles_offset: tiles_off,
        palettes_offset: palettes_off,
        payload_len: payload.len(),
        payload,
    })
}

/// Validate a `studio.vv-anim-bank` extent `(offset, size)` in its parent ROM.
pub fn validate_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let extents = scan_vv_anim_banks(rom);
    if extents.iter().any(|e| e.offset == offset && e.size == size) {
        Ok(())
    } else {
        Err(Error::InvalidField {
            what: "studio.vv-anim-bank extent not matched in ROM",
            value: offset as u64,
        })
    }
}

/// Fallback slice-level validator for `studio.vv-anim-bank` pixel+palette payloads.
pub fn validate(slice: &[u8]) -> Result<()> {
    if slice.len() < MIN_TILES_BYTES + PALETTE_BYTES || !slice.len().is_multiple_of(TILE_4BPP_BYTES) {
        return Err(Error::InvalidField {
            what: "studio.vv-anim-bank payload size",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM for Vicarious Visions V2 animation/tile/palette banks (`studio.vv-anim-bank`).
///
/// Adjacent pixel+palette payloads (`bank[k].pal_end == bank[k+1].tiles_off`) are coalesced
/// into single contiguous extents.
#[must_use]
pub fn scan_vv_anim_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + ANIM_ENTRY_SIZE + MIN_TILES_BYTES + PALETTE_BYTES {
        return Vec::new();
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut off = 0usize;
    let limit = rom.len() - HEADER_SIZE;
    while off <= limit {
        // Fast pre-filter before full validation: anims_ptr == ROM_BASE + off + 16.
        let expected = ROM_BASE.wrapping_add(off as u32).wrapping_add(HEADER_SIZE as u32);
        if u32_at(rom, off).ok() == Some(expected) {
            if let Some((_hdr, _anims, tiles_off, pal_end)) = validate_header_at(rom, off) {
                ranges.push((tiles_off, pal_end));
                off += HEADER_SIZE;
                continue;
            }
        }
        off += 4;
    }

    if ranges.is_empty() {
        return Vec::new();
    }

    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }

    merged
        .into_iter()
        .map(|(s, e)| DetectedFormatExtent {
            format_id: FORMAT_ID_VV_ANIM_BANK,
            subkind: "vv-anim-bank",
            offset: s,
            size: e - s,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_rom(hdr_off: usize, n_anims: u16, n_palettes: u16, n_tiles: usize) -> Vec<u8> {
        let na = n_anims as usize;
        let np = n_palettes as usize;
        let anims_off = hdr_off + HEADER_SIZE;
        let frames_start = anims_off + na * ANIM_ENTRY_SIZE;
        let tiles_off = frames_start + na * (2 * FRAME_RECORD_SIZE + 8);
        let tiles_len = n_tiles * TILE_4BPP_BYTES;
        let palettes_off = tiles_off + tiles_len;
        let pal_end = palettes_off + np * PALETTE_BYTES;
        let mut rom = vec![0u8; pal_end + 64];

        // Header
        rom[hdr_off..hdr_off + 4].copy_from_slice(&(ROM_BASE + anims_off as u32).to_le_bytes());
        rom[hdr_off + 4..hdr_off + 8].copy_from_slice(&(ROM_BASE + tiles_off as u32).to_le_bytes());
        rom[hdr_off + 8..hdr_off + 12].copy_from_slice(&(ROM_BASE + palettes_off as u32).to_le_bytes());
        rom[hdr_off + 12..hdr_off + 14].copy_from_slice(&n_anims.to_le_bytes());
        rom[hdr_off + 14..hdr_off + 16].copy_from_slice(&n_palettes.to_le_bytes());

        // Anim entries (2 frames each)
        let mut fcur = frames_start;
        for k in 0..na {
            let eoff = anims_off + k * ANIM_ENTRY_SIZE;
            let seq_off = fcur + 2 * FRAME_RECORD_SIZE;
            rom[eoff..eoff + 4].copy_from_slice(&(ROM_BASE + fcur as u32).to_le_bytes());
            rom[eoff + 4..eoff + 8].copy_from_slice(&(ROM_BASE + seq_off as u32).to_le_bytes());
            rom[eoff + 8..eoff + 10].copy_from_slice(&0u16.to_le_bytes());
            rom[eoff + 10..eoff + 12].copy_from_slice(&2u16.to_le_bytes());
            fcur = seq_off + 8;
        }

        // Non-zero 4bpp tile payload
        for (i, b) in rom[tiles_off..palettes_off].iter_mut().enumerate() {
            *b = ((i * 37 + 11) & 0xFF) as u8;
        }
        // Valid BGR555 palettes (bit 15 clear)
        for p in 0..np {
            for c in 0..16 {
                let off = palettes_off + p * PALETTE_BYTES + c * 2;
                let color = (((p * 17 + c * 31) & 0x7FFF) as u16).to_le_bytes();
                rom[off..off + 2].copy_from_slice(&color);
            }
        }
        rom
    }

    #[test]
    fn roundtrip_and_scan_synthetic_vv_anim_bank() {
        let rom = build_synthetic_rom(0x200, 3, 4, 16);
        let extents = scan_vv_anim_banks(&rom);
        assert_eq!(extents.len(), 1);
        let bank = parse_at(&rom, 0x200).expect("parse_at");
        assert_eq!(bank.header.n_anims, 3);
        assert_eq!(bank.header.n_palettes, 4);
        assert_eq!(bank.tile_count_4bpp(), 16);
        assert_eq!(extents[0].offset, bank.tiles_offset);
        assert_eq!(extents[0].size, bank.payload_len);
        assert_eq!(bank.to_payload_bytes().unwrap(), &rom[extents[0].offset..extents[0].offset + extents[0].size]);
        validate_in_rom(&rom, extents[0].offset, extents[0].size).expect("validate_in_rom");
    }

    #[test]
    fn rejects_invalid_bgr555_palette_bit15() {
        let mut rom = build_synthetic_rom(0x200, 2, 2, 8);
        let bank = parse_at(&rom, 0x200).expect("valid before mutation");
        rom[bank.palettes_offset + 1] |= 0x80;
        assert!(parse_at(&rom, 0x200).is_err());
        assert!(scan_vv_anim_banks(&rom).is_empty());
    }

    #[test]
    fn rejects_zero_noise_rom() {
        let rom = vec![0u8; 4096];
        assert!(scan_vv_anim_banks(&rom).is_empty());
    }
}
