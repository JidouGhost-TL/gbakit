//! Treasure GBA compressed BG & CHR graphics container parser, symmetric writer, and ROM scanner
//! (`studio.treasure-gfx`).
//!
//! Ghidra-verified on *Astro Boy - Omega Factor* (`BTAE`: `FUN_080cab00` BG container loader,
//! `FUN_080c5644` -> `FUN_080c5620` -> `FUN_080c53d0` byte-token LZSS decompressor), *Advance
//! Guardian Heroes* (`BAGJ`), and *Gunstar Super Heroes* (`BGXJ`).
//!
//! ## Layouts
//! ### BG Container (40-byte header = `0x28`)
//! - `+0x00`: `u16 LE` `bpp` (`4` or `8`)
//! - `+0x02`: `u16 LE` `flags`
//! - `+0x04`: `u32 LE` `uncomp_tiles`
//! - `+0x08`: `u32 LE` `comp_tiles` (`0` if uncompressed)
//! - `+0x0C`: `u32 LE` `uncomp_map`
//! - `+0x10`: `u32 LE` `comp_map` (`0` if uncompressed)
//! - `+0x14`: `u32 LE` `pal_size`
//! - `+0x18`: `u32 LE` `ptr_tiles == ROM_BUS_BASE + pos + 0x28`
//! - `+0x1C`: `u32 LE` `ptr_map` (`ptr_tiles + tiles_bytes`, aligned up to 4 bytes)
//! - `+0x20`: `u32 LE` `ptr_extra` (`ptr_map + map_bytes`, aligned up to 4 bytes)
//! - `+0x24`: `u32 LE` `ptr_pal` (`>= ptr_extra`; container ends at `ptr_pal + pal_size`)
//!
//! ### CHR Container (44-byte header = `0x2C`)
//! - `+0x00`: `u32 LE` `uncomp_size`
//! - `+0x04`: `u32 LE` `comp_size`
//! - `+0x14`: `u32 LE` `ptr_data == ROM_BUS_BASE + pos + 0x2C`
//! - Payload at `+0x2C..+0x2C + comp_size` is a Treasure byte-token LZSS stream (`compress.treasure-lz`).
//!
//! Every compressed payload is verified with [`gba_compress::decode_treasure_lz_sized`].

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_treasure_lz_sized, TREASURE_LZ_MAX_OUTPUT};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_TREASURE_GFX};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Header length of a Treasure BG container (`0x28`).
pub const TREASURE_BG_HEADER_LEN: usize = 0x28;
/// Header length of a Treasure CHR container (`0x2C`).
pub const TREASURE_CHR_HEADER_LEN: usize = 0x2C;

/// Variant of a Treasure compressed graphics container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreasureGfxKind {
    /// 40-byte BG container (tiles + tilemap + palette).
    Bg,
    /// 44-byte CHR/sprite container.
    Chr,
}

impl TreasureGfxKind {
    /// Subkind label for asset-map reporting.
    #[must_use]
    pub const fn subkind(self) -> &'static str {
        match self {
            Self::Bg => "treasure-bg",
            Self::Chr => "treasure-chr",
        }
    }
}

/// Parsed Treasure compressed graphics container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreasureGfxAsset {
    /// Container variant (`Bg` or `Chr`).
    pub kind: TreasureGfxKind,
    /// Raw container bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact total byte length of the container.
    pub consumed_end: usize,
}

impl TreasureGfxAsset {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this container back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Treasure BG container at `rom[pos..]` (verifying self-referencing
/// ROM pointers and decompressing all compressed sections).
pub fn parse_bg_at(rom: &[u8], pos: usize) -> Result<TreasureGfxAsset> {
    if pos + TREASURE_BG_HEADER_LEN > rom.len() {
        return Err(Error::Truncated {
            offset: pos,
            needed: TREASURE_BG_HEADER_LEN,
            available: rom.len().saturating_sub(pos),
        });
    }
    let slice = &rom[pos..];
    let expected_p0 = ROM_BUS_BASE
        .checked_add((pos + TREASURE_BG_HEADER_LEN) as u32)
        .ok_or_else(|| Error::Malformed("treasure_bg_addr: ROM address overflow".into()))?;
    let p0 = u32_at(slice, 0x18)?;
    if p0 != expected_p0 {
        return Err(Error::Malformed("treasure_bg_p0: ptr_tiles mismatch".into()));
    }

    let bpp = u16_at(slice, 0x00)?;
    if bpp != 4 && bpp != 8 {
        return Err(Error::Malformed("treasure_bg_bpp: expected 4 or 8".into()));
    }
    let uncomp_tiles = u32_at(slice, 0x04)? as usize;
    let comp_tiles = u32_at(slice, 0x08)? as usize;
    let uncomp_map = u32_at(slice, 0x0C)? as usize;
    let comp_map = u32_at(slice, 0x10)? as usize;
    let pal_size = u32_at(slice, 0x14)? as usize;

    if uncomp_tiles > TREASURE_LZ_MAX_OUTPUT
        || uncomp_map > TREASURE_LZ_MAX_OUTPUT
        || pal_size > 0x1000
    {
        return Err(Error::Malformed("treasure_bg_sizes: size out of bounds".into()));
    }

    let p1 = u32_at(slice, 0x1C)?;
    let p2 = u32_at(slice, 0x20)?;
    let p3 = u32_at(slice, 0x24)?;
    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    if !(p0 <= p1 && p1 <= p2 && p2 <= p3 && p3 <= rom_end_bus) {
        return Err(Error::Malformed("treasure_bg_ptrs: non-monotonic pointers".into()));
    }

    let tiles_stored = if comp_tiles > 0 { comp_tiles } else { uncomp_tiles };
    let map_stored = if comp_map > 0 { comp_map } else { uncomp_map };

    let off1 = (p1 - p0) as usize;
    let off2 = (p2 - p0) as usize;
    let off3 = (p3 - p0) as usize;
    if off1 < tiles_stored || off1 > tiles_stored + 4 {
        return Err(Error::Malformed("treasure_bg_p1: ptr_map gap mismatch".into()));
    }
    let map_rel = off2.saturating_sub(off1);
    if map_rel < map_stored || map_rel > map_stored + 4 {
        return Err(Error::Malformed("treasure_bg_p2: ptr_extra gap mismatch".into()));
    }

    let total_size = TREASURE_BG_HEADER_LEN
        .checked_add(off3)
        .and_then(|v| v.checked_add(pal_size))
        .ok_or_else(|| Error::Malformed("treasure_bg_end: size overflow".into()))?;
    if total_size <= TREASURE_BG_HEADER_LEN || pos + total_size > rom.len() {
        return Err(Error::Truncated {
            offset: pos,
            needed: total_size,
            available: rom.len().saturating_sub(pos),
        });
    }

    // Require at least one compressed section and verify full LZSS decompression
    if comp_tiles == 0 && comp_map == 0 {
        return Err(Error::Malformed(
            "treasure_bg_uncomp: no compressed sections".into(),
        ));
    }
    if comp_tiles > 0 {
        let _ = decode_treasure_lz_sized(
            &slice[TREASURE_BG_HEADER_LEN..],
            comp_tiles,
            uncomp_tiles,
            TREASURE_LZ_MAX_OUTPUT,
        )?;
    }
    if comp_map > 0 {
        let map_start = TREASURE_BG_HEADER_LEN + off1;
        let _ = decode_treasure_lz_sized(
            &slice[map_start..],
            comp_map,
            uncomp_map,
            TREASURE_LZ_MAX_OUTPUT,
        )?;
    }

    Ok(TreasureGfxAsset {
        kind: TreasureGfxKind::Bg,
        raw: slice[..total_size].to_vec(),
        consumed_end: total_size,
    })
}

/// Parse and strictly validate a Treasure CHR container at `rom[pos..]` (verifying self-referencing
/// ROM pointer and decompressing the payload with `decode_treasure_lz_sized`).
pub fn parse_chr_at(rom: &[u8], pos: usize) -> Result<TreasureGfxAsset> {
    if pos + TREASURE_CHR_HEADER_LEN > rom.len() {
        return Err(Error::Truncated {
            offset: pos,
            needed: TREASURE_CHR_HEADER_LEN,
            available: rom.len().saturating_sub(pos),
        });
    }
    let slice = &rom[pos..];
    let expected_p0 = ROM_BUS_BASE
        .checked_add((pos + TREASURE_CHR_HEADER_LEN) as u32)
        .ok_or_else(|| Error::Malformed("treasure_chr_addr: ROM address overflow".into()))?;
    let p0 = u32_at(slice, 0x14)?;
    if p0 != expected_p0 {
        return Err(Error::Malformed("treasure_chr_p0: ptr_data mismatch".into()));
    }

    let uncomp_size = u32_at(slice, 0x00)? as usize;
    let comp_size = u32_at(slice, 0x04)? as usize;
    if comp_size == 0 || uncomp_size == 0 || uncomp_size > TREASURE_LZ_MAX_OUTPUT {
        return Err(Error::Malformed("treasure_chr_sizes: invalid sizes".into()));
    }

    let total_size = TREASURE_CHR_HEADER_LEN
        .checked_add(comp_size)
        .ok_or_else(|| Error::Malformed("treasure_chr_end: size overflow".into()))?;
    if pos + total_size > rom.len() {
        return Err(Error::Truncated {
            offset: pos,
            needed: total_size,
            available: rom.len().saturating_sub(pos),
        });
    }

    let _ = decode_treasure_lz_sized(
        &slice[TREASURE_CHR_HEADER_LEN..],
        comp_size,
        uncomp_size,
        TREASURE_LZ_MAX_OUTPUT,
    )?;

    Ok(TreasureGfxAsset {
        kind: TreasureGfxKind::Chr,
        raw: slice[..total_size].to_vec(),
        consumed_end: total_size,
    })
}

/// Parse and strictly validate a Treasure BG or CHR container from an isolated slice starting at
/// `slice[0]` (used by `gbakit map verify` roundtrip verification).
pub fn parse(slice: &[u8]) -> Result<TreasureGfxAsset> {
    if slice.len() >= TREASURE_BG_HEADER_LEN {
        let p0 = u32_at(slice, 0x18)?;
        if p0 >= ROM_BUS_BASE + TREASURE_BG_HEADER_LEN as u32 {
            let bpp = u16_at(slice, 0x00)?;
            let uncomp_tiles = u32_at(slice, 0x04)? as usize;
            let comp_tiles = u32_at(slice, 0x08)? as usize;
            let uncomp_map = u32_at(slice, 0x0C)? as usize;
            let comp_map = u32_at(slice, 0x10)? as usize;
            let pal_size = u32_at(slice, 0x14)? as usize;
            let p1 = u32_at(slice, 0x1C)?;
            let p2 = u32_at(slice, 0x20)?;
            let p3 = u32_at(slice, 0x24)?;
            if (bpp == 4 || bpp == 8)
                && (comp_tiles > 0 || comp_map > 0)
                && p0 <= p1
                && p1 <= p2
                && p2 <= p3
                && pal_size <= 0x1000
            {
                let off1 = (p1 - p0) as usize;
                let off3 = (p3 - p0) as usize;
                if let Some(total_size) = TREASURE_BG_HEADER_LEN
                    .checked_add(off3)
                    .and_then(|v| v.checked_add(pal_size))
                {
                    if total_size <= slice.len() {
                        let tiles_ok = comp_tiles == 0
                            || decode_treasure_lz_sized(
                                &slice[TREASURE_BG_HEADER_LEN..],
                                comp_tiles,
                                uncomp_tiles,
                                TREASURE_LZ_MAX_OUTPUT,
                            )
                            .is_ok();
                        let map_ok = comp_map == 0
                            || (TREASURE_BG_HEADER_LEN + off1 <= slice.len()
                                && decode_treasure_lz_sized(
                                    &slice[TREASURE_BG_HEADER_LEN + off1..],
                                    comp_map,
                                    uncomp_map,
                                    TREASURE_LZ_MAX_OUTPUT,
                                )
                                .is_ok());
                        if tiles_ok && map_ok {
                            return Ok(TreasureGfxAsset {
                                kind: TreasureGfxKind::Bg,
                                raw: slice[..total_size].to_vec(),
                                consumed_end: total_size,
                            });
                        }
                    }
                }
            }
        }
    }
    if slice.len() >= TREASURE_CHR_HEADER_LEN {
        let p0 = u32_at(slice, 0x14)?;
        if p0 >= ROM_BUS_BASE + TREASURE_CHR_HEADER_LEN as u32 {
            let uncomp_size = u32_at(slice, 0x00)? as usize;
            let comp_size = u32_at(slice, 0x04)? as usize;
            if comp_size > 0
                && uncomp_size > 0
                && uncomp_size <= TREASURE_LZ_MAX_OUTPUT
                && TREASURE_CHR_HEADER_LEN + comp_size <= slice.len()
            {
                let _ = decode_treasure_lz_sized(
                    &slice[TREASURE_CHR_HEADER_LEN..],
                    comp_size,
                    uncomp_size,
                    TREASURE_LZ_MAX_OUTPUT,
                )?;
                let total_size = TREASURE_CHR_HEADER_LEN + comp_size;
                return Ok(TreasureGfxAsset {
                    kind: TreasureGfxKind::Chr,
                    raw: slice[..total_size].to_vec(),
                    consumed_end: total_size,
                });
            }
        }
    }
    Err(Error::Malformed(
        "treasure_gfx: slice is neither a valid Treasure BG nor CHR container".into(),
    ))
}

/// Scan a GBA ROM image for Treasure compressed BG and CHR graphics containers.
pub fn scan_treasure_gfx(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + TREASURE_CHR_HEADER_LEN {
        return found;
    }

    let mut pos = align_up_4(HEADER_SIZE);
    while pos + TREASURE_BG_HEADER_LEN <= rom.len() {
        if let Ok(asset) = parse_bg_at(rom, pos) {
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_TREASURE_GFX,
                subkind: asset.kind.subkind(),
                offset: pos,
                size: asset.consumed_end,
            });
            pos = align_up_4(pos.saturating_add(asset.consumed_end));
            continue;
        }
        if pos + TREASURE_CHR_HEADER_LEN <= rom.len() {
            if let Ok(asset) = parse_chr_at(rom, pos) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_TREASURE_GFX,
                    subkind: asset.kind.subkind(),
                    offset: pos,
                    size: asset.consumed_end,
                });
                pos = align_up_4(pos.saturating_add(asset.consumed_end));
                continue;
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_treasure_lz;

    #[test]
    fn roundtrip_and_scan_treasure_bg_and_chr() {
        let mut rom = vec![0u8; 0x200];

        // 1. Construct a valid Treasure BG container at 0x200
        let bg_pos = rom.len();
        let tiles_raw = vec![0x11u8; 256];
        let map_raw = vec![0x22u8; 128];
        let tiles_comp = encode_treasure_lz(&tiles_raw).expect("encode tiles");
        let map_comp = encode_treasure_lz(&map_raw).expect("encode map");
        let p0 = ROM_BUS_BASE + (bg_pos + TREASURE_BG_HEADER_LEN) as u32;
        let p1 = p0 + tiles_comp.len() as u32;
        let p2 = p1 + map_comp.len() as u32;
        let p3 = p2;
        let pal_size = 32usize;

        let mut hdr = vec![0u8; TREASURE_BG_HEADER_LEN];
        hdr[0x00..0x02].copy_from_slice(&8u16.to_le_bytes());
        hdr[0x02..0x04].copy_from_slice(&0x0101u16.to_le_bytes());
        hdr[0x04..0x08].copy_from_slice(&(tiles_raw.len() as u32).to_le_bytes());
        hdr[0x08..0x0C].copy_from_slice(&(tiles_comp.len() as u32).to_le_bytes());
        hdr[0x0C..0x10].copy_from_slice(&(map_raw.len() as u32).to_le_bytes());
        hdr[0x10..0x14].copy_from_slice(&(map_comp.len() as u32).to_le_bytes());
        hdr[0x14..0x18].copy_from_slice(&(pal_size as u32).to_le_bytes());
        hdr[0x18..0x1C].copy_from_slice(&p0.to_le_bytes());
        hdr[0x1C..0x20].copy_from_slice(&p1.to_le_bytes());
        hdr[0x20..0x24].copy_from_slice(&p2.to_le_bytes());
        hdr[0x24..0x28].copy_from_slice(&p3.to_le_bytes());

        rom.extend_from_slice(&hdr);
        rom.extend_from_slice(&tiles_comp);
        rom.extend_from_slice(&map_comp);
        rom.extend_from_slice(&vec![0x55u8; pal_size]);
        while !rom.len().is_multiple_of(4) {
            rom.push(0);
        }

        // 2. Construct a valid Treasure CHR container
        let chr_pos = rom.len();
        let chr_raw = vec![0x33u8; 512];
        let chr_comp = encode_treasure_lz(&chr_raw).expect("encode chr");
        let chr_p0 = ROM_BUS_BASE + (chr_pos + TREASURE_CHR_HEADER_LEN) as u32;
        let mut chdr = vec![0u8; TREASURE_CHR_HEADER_LEN];
        chdr[0x00..0x04].copy_from_slice(&(chr_raw.len() as u32).to_le_bytes());
        chdr[0x04..0x08].copy_from_slice(&(chr_comp.len() as u32).to_le_bytes());
        chdr[0x14..0x18].copy_from_slice(&chr_p0.to_le_bytes());
        rom.extend_from_slice(&chdr);
        rom.extend_from_slice(&chr_comp);

        let hits = scan_treasure_gfx(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, bg_pos);
        assert_eq!(hits[0].subkind, "treasure-bg");
        assert_eq!(hits[1].offset, chr_pos);
        assert_eq!(hits[1].subkind, "treasure-chr");
    }
}
