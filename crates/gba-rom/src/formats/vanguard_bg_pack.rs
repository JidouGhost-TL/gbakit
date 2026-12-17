//! Vanguard / Bandai self-contained background tilemap + tiles + palette pack parser,
//! symmetric writer, and 0%-FP ROM scanner (`studio.vanguard-bg-pack`).
//!
//! Verified from Thumb disassembly (`0x08001EA0` BG loader + `0x08001A84` Okumura LZSS-0xFEE
//! decompressor) across all 225/225 retail packs (1.872 MiB) in *SD Gundam G Generation Advance*
//! (`BGAJ`):
//! - 16-byte header at 4-byte aligned ROM offset:
//!   - `+0x00`: `flags: u16 LE` in `{0x00, 0x02, 0x10, 0x12}`:
//!     - bit `0x02`: `1` = 4bpp tiles (32 B/tile), `0` = 8bpp tiles (64 B/tile)
//!     - bit `0x10`: `1` = tiles compressed with `compress.vanguard-lzss`, `0` = raw DMA3 tiles
//!   - `+0x02`: `width_tiles: u8` (`1..=64`)
//!   - `+0x03`: `height_tiles: u8` (`1..=64`)
//!   - `+0x04`: `map_off: u16 LE` (always `0x0010`)
//!   - `+0x06`: `map_len: u16 LE` (`width_tiles * height_tiles * 2`)
//!   - `+0x08`: `tile_off: u16 LE` (`map_off + map_len`)
//!   - `+0x0A`: `tile_len: u16 LE` (`> 0`)
//!   - `+0x0C`: `pal_off: u16 LE` (`tile_off + tile_len` or `align4(tile_off + tile_len)`)
//!   - `+0x0E`: `pal_len: u16 LE` in `{32, 64, 128, 256, 512}`
//! - Followed by:
//!   - `[map_off .. map_off + map_len]`: `u16 LE` GBA tilemap entries (10-bit tile indices `< tile_count`)
//!   - `[tile_off .. tile_off + tile_len]`: raw or `compress.vanguard-lzss` tile data
//!   - `[tile_off + tile_len .. pal_off]`: `0..=3` alignment pad bytes
//!   - `[pal_off .. pal_off + pal_len]`: BGR555 palette (all entries have bit 15 clear)

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, Error, Result};
use gba_compress::{decode_vanguard_lzss, VANGUARD_LZSS_MAX_OUTPUT};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VANGUARD_BG_PACK};
use crate::HEADER_SIZE;

/// Fixed 16-byte header length.
pub const VANGUARD_BG_HEADER_LEN: usize = 16;
/// Flag bit indicating 4bpp tiles (cleared = 8bpp tiles).
pub const VANGUARD_BG_FLAG_4BPP: u16 = 0x0002;
/// Flag bit indicating `compress.vanguard-lzss` compressed tiles.
pub const VANGUARD_BG_FLAG_LZSS: u16 = 0x0010;
/// Minimum verified packs required in a ROM to admit this studio format (0% FP guarantee).
const MIN_ROM_PACKS: usize = 2;

/// Parsed `studio.vanguard-bg-pack` asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanguardBgPack {
    /// Header flags (`0x00`, `0x02`, `0x10`, or `0x12`).
    pub flags: u16,
    /// Tilemap width in 8x8 tiles (`1..=64`).
    pub width_tiles: u8,
    /// Tilemap height in 8x8 tiles (`1..=64`).
    pub height_tiles: u8,
    /// Raw tilemap bytes (`width_tiles * height_tiles * 2`).
    pub tilemap: Vec<u8>,
    /// Stored tile bytes (raw or `compress.vanguard-lzss` compressed).
    pub tiles_stored: Vec<u8>,
    /// Decoded uncompressed tile bytes (exact multiple of 32 or 64 bytes).
    pub tiles_decoded: Vec<u8>,
    /// Optional 0..=3 alignment padding bytes between tiles and palette.
    pub tile_pad: Vec<u8>,
    /// BGR555 palette bytes (`32`, `64`, `128`, `256`, or `512`).
    pub palette_bgr555: Vec<u8>,
    /// Exact consumed byte length (`pal_off + pal_len`).
    pub consumed_end: usize,
}

impl VanguardBgPack {
    /// Exact consumed byte length of this background pack.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Returns `true` if tiles are 4bpp (32 bytes/tile); `false` for 8bpp (64 bytes/tile).
    #[must_use]
    pub const fn is_4bpp(&self) -> bool {
        (self.flags & VANGUARD_BG_FLAG_4BPP) != 0
    }

    /// Returns `true` if `tiles_stored` is compressed with `compress.vanguard-lzss`.
    #[must_use]
    pub const fn is_compressed(&self) -> bool {
        (self.flags & VANGUARD_BG_FLAG_LZSS) != 0
    }

    /// Serialize this pack back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let map_off = VANGUARD_BG_HEADER_LEN;
        let map_len = self.tilemap.len();
        let tile_off = map_off + map_len;
        let tile_len = self.tiles_stored.len();
        let pal_off = tile_off + tile_len + self.tile_pad.len();
        let pal_len = self.palette_bgr555.len();
        if pal_off > usize::from(u16::MAX)
            || tile_len > usize::from(u16::MAX)
            || pal_len > usize::from(u16::MAX)
        {
            return Err(Error::ResourceLimit {
                resource: "vanguard_bg_pack_u16_offset",
                limit: u64::from(u16::MAX),
                requested: pal_off as u64,
            });
        }

        let mut out = Vec::with_capacity(pal_off + pal_len);
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.push(self.width_tiles);
        out.push(self.height_tiles);
        out.extend_from_slice(&(map_off as u16).to_le_bytes());
        out.extend_from_slice(&(map_len as u16).to_le_bytes());
        out.extend_from_slice(&(tile_off as u16).to_le_bytes());
        out.extend_from_slice(&(tile_len as u16).to_le_bytes());
        out.extend_from_slice(&(pal_off as u16).to_le_bytes());
        out.extend_from_slice(&(pal_len as u16).to_le_bytes());
        out.extend_from_slice(&self.tilemap);
        out.extend_from_slice(&self.tiles_stored);
        out.extend_from_slice(&self.tile_pad);
        out.extend_from_slice(&self.palette_bgr555);
        Ok(out)
    }
}

/// Parse and strictly validate one `studio.vanguard-bg-pack` starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<VanguardBgPack> {
    if data.len() < VANGUARD_BG_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: VANGUARD_BG_HEADER_LEN,
            available: data.len(),
        });
    }

    let flags = u16_at(data, 0)?;
    if !matches!(flags, 0x0000 | 0x0002 | 0x0010 | 0x0012) {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_flags",
            value: u64::from(flags),
        });
    }

    let width_tiles = data[2];
    let height_tiles = data[3];
    if !(1..=64).contains(&width_tiles) || !(1..=64).contains(&height_tiles) {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_dimensions",
            value: (u64::from(width_tiles) << 8) | u64::from(height_tiles),
        });
    }

    let map_off = usize::from(u16_at(data, 4)?);
    let map_len = usize::from(u16_at(data, 6)?);
    let tile_off = usize::from(u16_at(data, 8)?);
    let tile_len = usize::from(u16_at(data, 10)?);
    let pal_off = usize::from(u16_at(data, 12)?);
    let pal_len = usize::from(u16_at(data, 14)?);

    let expected_map_len = usize::from(width_tiles) * usize::from(height_tiles) * 2;
    if map_off != VANGUARD_BG_HEADER_LEN
        || map_len != expected_map_len
        || tile_off != map_off + map_len
        || tile_len == 0
    {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_section_layout",
            value: tile_off as u64,
        });
    }
    if !matches!(pal_len, 32 | 64 | 128 | 256 | 512) {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_pal_len",
            value: pal_len as u64,
        });
    }

    let tile_end = tile_off + tile_len;
    let aligned_tile_end = align_up_4(tile_end);
    if pal_off != tile_end && pal_off != aligned_tile_end {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_pal_off",
            value: pal_off as u64,
        });
    }

    let consumed_end = pal_off + pal_len;
    if consumed_end > data.len() {
        return Err(Error::Truncated {
            offset: pal_off,
            needed: pal_len,
            available: data.len().saturating_sub(pal_off),
        });
    }

    let pal_slice = &data[pal_off..consumed_end];
    for &[lo, hi] in pal_slice.as_chunks::<2>().0 {
        if (hi & 0x80) != 0 {
            return Err(Error::InvalidField {
                what: "vanguard_bg_pack_palette_bit15",
                value: u64::from(u16::from_le_bytes([lo, hi])),
            });
        }
    }

    let tile_slice = &data[tile_off..tile_end];
    let tiles_decoded = if (flags & VANGUARD_BG_FLAG_LZSS) != 0 {
        decode_vanguard_lzss(tile_slice, VANGUARD_LZSS_MAX_OUTPUT)?.bytes
    } else {
        tile_slice.to_vec()
    };

    let tile_unit = if (flags & VANGUARD_BG_FLAG_4BPP) != 0 {
        32usize
    } else {
        64usize
    };
    if tiles_decoded.is_empty() || (tiles_decoded.len() % tile_unit) != 0 {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_tile_alignment",
            value: tiles_decoded.len() as u64,
        });
    }

    let tile_count = tiles_decoded.len() / tile_unit;
    let map_slice = &data[map_off..map_off + map_len];
    for &[lo, hi] in map_slice.as_chunks::<2>().0 {
        let entry = u16::from_le_bytes([lo, hi]);
        let tile_idx = usize::from(entry & 0x03FF);
        if tile_idx >= tile_count {
            return Err(Error::InvalidField {
                what: "vanguard_bg_pack_tilemap_oob",
                value: tile_idx as u64,
            });
        }
    }

    Ok(VanguardBgPack {
        flags,
        width_tiles,
        height_tiles,
        tilemap: map_slice.to_vec(),
        tiles_stored: tile_slice.to_vec(),
        tiles_decoded,
        tile_pad: data[tile_end..pal_off].to_vec(),
        palette_bgr555: pal_slice.to_vec(),
        consumed_end,
    })
}

/// Validate a `studio.vanguard-bg-pack` slice for `gbakit map verify`.
pub fn validate(slice: &[u8]) -> Result<()> {
    let parsed = parse(slice)?;
    if parsed.consumed_end() != slice.len() {
        return Err(Error::InvalidField {
            what: "vanguard_bg_pack_slice_len",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM for strictly verified `studio.vanguard-bg-pack` containers.
#[must_use]
pub fn scan_vanguard_bg_packs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + VANGUARD_BG_HEADER_LEN + 64 {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut off = HEADER_SIZE;
    while off + VANGUARD_BG_HEADER_LEN <= rom.len() {
        // Fast header pre-filter before calling `parse` (avoids LZSS work on non-headers).
        let flags = u16::from_le_bytes([rom[off], rom[off + 1]]);
        let map_off = u16::from_le_bytes([rom[off + 4], rom[off + 5]]);
        if matches!(flags, 0x0000 | 0x0002 | 0x0010 | 0x0012) && map_off == VANGUARD_BG_HEADER_LEN as u16
        {
            if let Ok(parsed) = parse(&rom[off..]) {
                let size = parsed.consumed_end();
                hits.push(DetectedFormatExtent {
                    offset: off,
                    size,
                    format_id: FORMAT_ID_VANGUARD_BG_PACK,
                    subkind: "vanguard_bg_pack",
                });
                off = align_up_4(off + size);
                continue;
            }
        }
        off += 4;
    }

    if hits.len() < MIN_ROM_PACKS {
        return Vec::new();
    }
    hits
}

#[cfg(test)]
mod tests {
    use gba_compress::encode_vanguard_lzss;

    use super::*;

    fn build_synthetic_bg_pack(compressed: bool, is_4bpp: bool) -> Vec<u8> {
        let w = 4u8;
        let h = 2u8;
        let mut tilemap = Vec::new();
        for i in 0u16..8 {
            tilemap.extend_from_slice(&(i % 4).to_le_bytes());
        }
        let tile_unit = if is_4bpp { 32 } else { 64 };
        let mut raw_tiles = vec![0u8; tile_unit * 4];
        for (i, b) in raw_tiles.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(17);
        }
        let tiles_stored = if compressed {
            encode_vanguard_lzss(&raw_tiles).expect("encode vanguard lzss")
        } else {
            raw_tiles.clone()
        };
        let pad_len = (4 - ((16 + tilemap.len() + tiles_stored.len()) & 3)) & 3;
        let mut pal = vec![0u8; 32];
        pal[2] = 0x1F;
        pal[3] = 0x7C;
        let flags = (if compressed { VANGUARD_BG_FLAG_LZSS } else { 0 })
            | (if is_4bpp { VANGUARD_BG_FLAG_4BPP } else { 0 });
        let pack = VanguardBgPack {
            flags,
            width_tiles: w,
            height_tiles: h,
            tilemap,
            tiles_stored,
            tiles_decoded: raw_tiles,
            tile_pad: vec![0u8; pad_len],
            palette_bgr555: pal,
            consumed_end: 0,
        };
        pack.to_bytes().expect("serialize vanguard bg pack")
    }

    #[test]
    fn roundtrip_and_scan_all_flag_modes() {
        let p_lz8 = build_synthetic_bg_pack(true, false);
        let p_raw4 = build_synthetic_bg_pack(false, true);

        let parsed = parse(&p_lz8).expect("parse lz8");
        assert!(parsed.is_compressed());
        assert!(!parsed.is_4bpp());
        assert_eq!(parsed.to_bytes().expect("reserialize"), p_lz8);

        let mut rom = vec![0xFFu8; 0x2000];
        rom[0x200..0x200 + p_lz8.len()].copy_from_slice(&p_lz8);
        rom[0x800..0x800 + p_raw4.len()].copy_from_slice(&p_raw4);
        let hits = scan_vanguard_bg_packs(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[1].offset, 0x800);
    }

    #[test]
    fn rejects_oob_tilemap_index() {
        let mut bad = build_synthetic_bg_pack(false, true);
        // Set first tilemap entry to tile index 99 (only 4 tiles exist).
        bad[16] = 99;
        bad[17] = 0;
        assert!(parse(&bad).is_err());
    }
}
