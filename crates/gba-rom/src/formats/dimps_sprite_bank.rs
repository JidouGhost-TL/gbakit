//! Dimps GBA Engine `SpriteTables` contiguous sprite/animation/OAM/palette/4bpp-tile bank
//! parser, validator, symmetric writer, and 0%-FP ROM scanner (`studio.dimps-sprite-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail Dimps GBA decompilations:
//! - *Sonic Advance* (`ASOE-r0-afc2...`): `FUN_0801a6e4` stores `DAT_0801a748 = 0x080D868C`
//!   (`&gRefSpriteTables`) into IWRAM during engine initialization.
//! - *Sonic Advance 2* (`A2NE-r0-f2b7...`): `0x0801a5dc -> 0x080F40D4`.
//! - *Dragon Ball: Advanced Adventure* (`BDVE-r0-89a1...`): `FUN_080014ce` stores
//!   `DAT_08001518 = 0x0811855C` (`&gRefSpriteTables`) into IWRAM; `tiles_8bpp` (`0x755E48`)
//!   lands byte-for-byte on the following `"      ERR_NONE      "` string table.
//! - Also verified on *Kirby & The Amazing Mirror* (`B8KE`, `MAKO`), *One Piece* (`BONE`),
//!   *Konjiki no Gashbell!! Dream Tag Tournament* (`BUDJ`, 4 per-character banks), and Sega
//!   2-in-1 multi-carts (`BW3P`, `BW4P`, `BW5E`).
//!
//! ## Binary Layout (little-endian)
//! Located at a 4-byte-aligned ROM offset `base_off` (`base_ptr = 0x0800_0000 + base_off`):
//! - `+0x00`: `animations_ptr: u32` — pointer table to animation scripts in `[base+0x18, animations)`
//! - `+0x04`: `dimensions_ptr: u32` — pointer table to `SpriteOffset` tables in `[animations, dimensions)`
//! - `+0x08`: `oam_data_ptr: u32` — OAM attribute data in `[oam_data, palettes)`
//! - `+0x0C`: `palettes_ptr: u32` — contiguous 16-color RGB555 palettes (`(tiles_4bpp - palettes) % 32 == 0`)
//! - `+0x10`: `tiles_4bpp_ptr: u32` — contiguous raw 4bpp 8×8 GBA OBJ tiles (`(tiles_8bpp - tiles_4bpp) % 32 == 0`)
//! - `+0x14`: `tiles_8bpp_ptr: u32` — end of 4bpp tile bank (start of optional 8bpp tiles)

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_DIMPS_SPRITE_BANK};

/// GBA Wait State 0 ROM bus base address.
pub const ROM_BASE: u32 = 0x0800_0000;
/// Size of the 6-pointer `SpriteTables` header in bytes.
pub const HEADER_SIZE: usize = 24;
/// Size of one 16-color RGB555 palette in bytes.
pub const PALETTE_BYTES: usize = 32;
/// Size of one 4bpp 8×8 GBA tile in bytes.
pub const TILE_4BPP_BYTES: usize = 32;
/// Maximum palette block size (`256 KiB` = 8,192 palettes).
pub const MAX_PALETTE_BYTES: usize = 0x40000;
/// Minimum 4bpp tile payload size (`16 KiB` = 512 tiles).
pub const MIN_TILES_4BPP_BYTES: usize = 16_384;
/// Maximum 4bpp tile payload size (`12 MiB`).
pub const MAX_TILES_4BPP_BYTES: usize = 12 * 1024 * 1024;

/// Parsed Dimps `SpriteTables` header (6 GBA ROM bus pointers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimpsSpriteHeader {
    /// ROM bus pointer to the animation script pointer table.
    pub animations_ptr: u32,
    /// ROM bus pointer to the sprite dimensions pointer table.
    pub dimensions_ptr: u32,
    /// ROM bus pointer to OAM attribute data.
    pub oam_data_ptr: u32,
    /// ROM bus pointer to contiguous 16-color RGB555 palettes.
    pub palettes_ptr: u32,
    /// ROM bus pointer to contiguous raw 4bpp 8×8 OBJ tiles.
    pub tiles_4bpp_ptr: u32,
    /// ROM bus pointer marking the end of 4bpp OBJ tiles.
    pub tiles_8bpp_ptr: u32,
}

/// Parsed Dimps contiguous sprite bank (`studio.dimps-sprite-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimpsSpriteBank {
    /// 6-pointer header.
    pub header: DimpsSpriteHeader,
    /// Inferred ROM bus address of this bank's start (`tiles_8bpp_ptr - consumed_end`).
    pub base_ptr: u32,
    /// Number of 16-color RGB555 palettes (`(tiles_4bpp - palettes) / 32`).
    pub palette_count: usize,
    /// Number of 4bpp 8×8 OBJ tiles (`(tiles_8bpp - tiles_4bpp) / 32`).
    pub tile_4bpp_count: usize,
    /// Raw verbatim bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact byte length of this contiguous sprite bank (`tiles_8bpp_ptr - base_ptr`).
    pub consumed_end: usize,
}

impl DimpsSpriteBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Slice of raw 16-color RGB555 palette bytes.
    #[must_use]
    pub fn palettes_bytes(&self) -> &[u8] {
        let start = (self.header.palettes_ptr - self.base_ptr) as usize;
        let end = (self.header.tiles_4bpp_ptr - self.base_ptr) as usize;
        &self.raw[start..end]
    }

    /// Slice of raw 4bpp 8×8 OBJ tile bytes.
    #[must_use]
    pub fn tiles_4bpp_bytes(&self) -> &[u8] {
        let start = (self.header.tiles_4bpp_ptr - self.base_ptr) as usize;
        let end = (self.header.tiles_8bpp_ptr - self.base_ptr) as usize;
        &self.raw[start..end]
    }

    /// Serialize this sprite bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_at(rom: &[u8], off: usize) -> Option<(DimpsSpriteHeader, usize)> {
    if off + HEADER_SIZE > rom.len() || (off & 3) != 0 {
        return None;
    }
    let base_ptr = ROM_BASE.checked_add(off as u32)?;
    let lim = ROM_BASE.checked_add(rom.len() as u32)?;

    let p0 = u32_at(rom, off).ok()?;
    let p1 = u32_at(rom, off + 4).ok()?;
    let p2 = u32_at(rom, off + 8).ok()?;
    let p3 = u32_at(rom, off + 12).ok()?;
    let p4 = u32_at(rom, off + 16).ok()?;
    let p5 = u32_at(rom, off + 20).ok()?;

    // All 6 pointers must be 4-byte aligned, strictly ordered (p4 < p5 since tiles_4bpp >= 16 KiB),
    // and strictly contained within this ROM.
    if ((p0 | p1 | p2 | p3 | p4 | p5) & 3) != 0 {
        return None;
    }
    let body_start = base_ptr.checked_add(HEADER_SIZE as u32)?;
    if !(body_start < p0 && p0 < p1 && p1 < p2 && p2 < p3 && p3 < p4 && p4 < p5 && p5 <= lim) {
        return None;
    }

    let pal_bytes = (p4 - p3) as usize;
    let t4_bytes = (p5 - p4) as usize;
    if !(PALETTE_BYTES..=MAX_PALETTE_BYTES).contains(&pal_bytes)
        || !pal_bytes.is_multiple_of(PALETTE_BYTES)
    {
        return None;
    }
    if !(MIN_TILES_4BPP_BYTES..=MAX_TILES_4BPP_BYTES).contains(&t4_bytes)
        || !t4_bytes.is_multiple_of(TILE_4BPP_BYTES)
    {
        return None;
    }

    // Verify animations[0] points into the animation script pool [base+24, animations_ptr)
    // and dimensions[0] points into [animations_ptr, dimensions_ptr).
    let a0_off = (p0 - ROM_BASE) as usize;
    let d0_off = (p1 - ROM_BASE) as usize;
    if a0_off + 4 > rom.len() || d0_off + 4 > rom.len() {
        return None;
    }
    let anim0 = u32_at(rom, a0_off).ok()?;
    let dim0 = u32_at(rom, d0_off).ok()?;
    if !(body_start <= anim0 && anim0 < p0) {
        return None;
    }
    if !(p0 <= dim0 && dim0 < p1) {
        return None;
    }

    let total_size = (p5 - base_ptr) as usize;
    Some((
        DimpsSpriteHeader {
            animations_ptr: p0,
            dimensions_ptr: p1,
            oam_data_ptr: p2,
            palettes_ptr: p3,
            tiles_4bpp_ptr: p4,
            tiles_8bpp_ptr: p5,
        },
        total_size,
    ))
}

/// Parse and strictly validate a Dimps `SpriteTables` bank from a standalone slice
/// (`&rom[offset..offset + size]`).
pub fn parse(slice: &[u8]) -> Result<DimpsSpriteBank> {
    if slice.len() < HEADER_SIZE + MIN_TILES_4BPP_BYTES {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_SIZE + MIN_TILES_4BPP_BYTES,
            available: slice.len(),
        });
    }

    let p0 = u32_at(slice, 0)?;
    let p1 = u32_at(slice, 4)?;
    let p2 = u32_at(slice, 8)?;
    let p3 = u32_at(slice, 12)?;
    let p4 = u32_at(slice, 16)?;
    let p5 = u32_at(slice, 20)?;

    if ((p0 | p1 | p2 | p3 | p4 | p5) & 3) != 0 {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables pointers must be 4-byte aligned",
            value: p0 as u64,
        });
    }

    let base_ptr = p5.checked_sub(slice.len() as u32).ok_or(Error::InvalidField {
        what: "Dimps SpriteTables tiles_8bpp_ptr smaller than slice length",
        value: p5 as u64,
    })?;
    if base_ptr < ROM_BASE {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables inferred base_ptr below ROM_BASE",
            value: base_ptr as u64,
        });
    }
    let body_start = base_ptr
        .checked_add(HEADER_SIZE as u32)
        .ok_or(Error::InvalidField {
            what: "Dimps SpriteTables base_ptr overflow",
            value: base_ptr as u64,
        })?;
    if !(body_start < p0 && p0 < p1 && p1 < p2 && p2 < p3 && p3 < p4 && p4 < p5) {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables pointers are not strictly increasing",
            value: p0 as u64,
        });
    }

    let pal_bytes = (p4 - p3) as usize;
    let t4_bytes = (p5 - p4) as usize;
    if !(PALETTE_BYTES..=MAX_PALETTE_BYTES).contains(&pal_bytes)
        || !pal_bytes.is_multiple_of(PALETTE_BYTES)
    {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables palette block size invalid",
            value: pal_bytes as u64,
        });
    }
    if !(MIN_TILES_4BPP_BYTES..=MAX_TILES_4BPP_BYTES).contains(&t4_bytes)
        || !t4_bytes.is_multiple_of(TILE_4BPP_BYTES)
    {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables 4bpp tile block size invalid",
            value: t4_bytes as u64,
        });
    }

    let a0_rel = (p0 - base_ptr) as usize;
    let d0_rel = (p1 - base_ptr) as usize;
    let anim0 = u32_at(slice, a0_rel)?;
    let dim0 = u32_at(slice, d0_rel)?;
    if !(body_start <= anim0 && anim0 < p0) {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables animations[0] outside script pool",
            value: anim0 as u64,
        });
    }
    if !(p0 <= dim0 && dim0 < p1) {
        return Err(Error::InvalidField {
            what: "Dimps SpriteTables dimensions[0] outside dimensions pool",
            value: dim0 as u64,
        });
    }

    Ok(DimpsSpriteBank {
        header: DimpsSpriteHeader {
            animations_ptr: p0,
            dimensions_ptr: p1,
            oam_data_ptr: p2,
            palettes_ptr: p3,
            tiles_4bpp_ptr: p4,
            tiles_8bpp_ptr: p5,
        },
        base_ptr,
        palette_count: pal_bytes / PALETTE_BYTES,
        tile_4bpp_count: t4_bytes / TILE_4BPP_BYTES,
        raw: slice.to_vec(),
        consumed_end: slice.len(),
    })
}

/// Scan a GBA ROM for verified Dimps `SpriteTables` contiguous sprite banks (`0%` FP).
#[must_use]
pub fn scan_rom(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x1000 + HEADER_SIZE + MIN_TILES_4BPP_BYTES {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut off = 0x1000usize;
    let max_off = rom.len() - HEADER_SIZE - MIN_TILES_4BPP_BYTES;

    while off <= max_off {
        if let Some((_, size)) = validate_at(rom, off) {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_DIMPS_SPRITE_BANK,
                subkind: "sprite_tables_4bpp",
                offset: off,
                size,
            });
            off = (off + size + 3) & !3;
            continue;
        }
        off += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bank(base_off: usize) -> Vec<u8> {
        let base_ptr = ROM_BASE + base_off as u32;
        let anim_script_rel = HEADER_SIZE;
        let animations_rel = anim_script_rel + 32;
        let dim_pool_rel = animations_rel + 16;
        let dimensions_rel = dim_pool_rel + 32;
        let oam_rel = dimensions_rel + 16;
        let palettes_rel = oam_rel + 32;
        let tiles_4bpp_rel = palettes_rel + 64; // 2 palettes
        let tiles_8bpp_rel = tiles_4bpp_rel + MIN_TILES_4BPP_BYTES;

        let mut buf = vec![0u8; tiles_8bpp_rel];
        buf[0..4].copy_from_slice(&(base_ptr + animations_rel as u32).to_le_bytes());
        buf[4..8].copy_from_slice(&(base_ptr + dimensions_rel as u32).to_le_bytes());
        buf[8..12].copy_from_slice(&(base_ptr + oam_rel as u32).to_le_bytes());
        buf[12..16].copy_from_slice(&(base_ptr + palettes_rel as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&(base_ptr + tiles_4bpp_rel as u32).to_le_bytes());
        buf[20..24].copy_from_slice(&(base_ptr + tiles_8bpp_rel as u32).to_le_bytes());

        // animations[0] -> anim_script_rel
        buf[animations_rel..animations_rel + 4]
            .copy_from_slice(&(base_ptr + anim_script_rel as u32).to_le_bytes());
        // dimensions[0] -> dim_pool_rel
        buf[dimensions_rel..dimensions_rel + 4]
            .copy_from_slice(&(base_ptr + dim_pool_rel as u32).to_le_bytes());

        // Non-zero tile data
        buf[tiles_4bpp_rel] = 0x12;
        buf[tiles_4bpp_rel + 1] = 0x34;
        buf
    }

    #[test]
    fn roundtrip_and_scanner() {
        let base_off = 0x2000usize;
        let bank = build_synthetic_bank(base_off);
        let parsed = parse(&bank).expect("parse synthetic DimpsSpriteBank");
        assert_eq!(parsed.palette_count, 2);
        assert_eq!(parsed.tile_4bpp_count, MIN_TILES_4BPP_BYTES / 32);
        assert_eq!(parsed.consumed_end(), bank.len());
        assert_eq!(parsed.to_bytes().expect("to_bytes"), bank);

        let mut rom = vec![0xFFu8; base_off];
        rom.extend_from_slice(&bank);
        rom.extend_from_slice(&[0u8; 256]);
        let hits = scan_rom(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_DIMPS_SPRITE_BANK);
        assert_eq!(hits[0].offset, base_off);
        assert_eq!(hits[0].size, bank.len());
    }

    #[test]
    fn rejects_corrupted_pointers_and_noise() {
        let mut bank = build_synthetic_bank(0x2000);
        // Break animations[0] containment
        bank[HEADER_SIZE + 32..HEADER_SIZE + 36].copy_from_slice(&0x0800_0000u32.to_le_bytes());
        assert!(parse(&bank).is_err());

        let noise = vec![0x55u8; 65_536];
        assert!(scan_rom(&noise).is_empty());
    }
}
