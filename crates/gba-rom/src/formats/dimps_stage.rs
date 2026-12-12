//! Dimps GBA Engine contiguous background bundles (`studio.dimps-bg`) and full
//! *Sonic Advance 1 / 2 / 3* stage metatile & collision bundles (`studio.dimps-stage-map`) —
//! parsers, RGBA decoders, byte-identical writers, ROM validators, and 0%-FP scanners.
//!
//! ## 1. `studio.dimps-bg`
//! Data precedes its 28-byte descriptor struct in ROM with zero gaps:
//! `[Palette (pal_cnt * 2, align4)] [Tiles (tiles_sz)] [Tilemap (w*h*2 or w*h, align4)] [Desc (28B)]`
//!
//! ## 2. `studio.dimps-stage-map`
//! All payloads precede the trailing `0x64`-byte (`MapLayer0 + MapLayer1 + Collision`) triad:
//! - Variant A (`layout_bpp == 16`, *Sonic Advance 2 & 3*):
//!   `[Palette] [Tiles (+ optional anim tiles)] [Heightmaps] [Angles] [Flags] [Metatiles] [FG] [BG] [Triad]`
//! - Variant B (`layout_bpp == 8`, *Sonic Advance 1* & *2-in-1s*):
//!   `[Palette] [Tiles (+ optional anim tiles)] [Heightmaps] [Angles] [Metatiles] [FG] [BG] [Flags] [Triad]`

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_DIMPS_BG, FORMAT_ID_DIMPS_STAGE_MAP};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Size of the `studio.dimps-bg` trailing descriptor struct in bytes.
pub const BG_DESC_SIZE: usize = 28;
/// Size of one `MapLayer` descriptor inside `studio.dimps-stage-map` in bytes.
pub const MAP_LAYER_DESC_SIZE: usize = 0x24;
/// Size of the `Collision` descriptor inside `studio.dimps-stage-map` in bytes.
pub const COLLISION_DESC_SIZE: usize = 0x1C;
/// Total size of the `studio.dimps-stage-map` trailing descriptor triad (`0x64` = 100 bytes).
pub const STAGE_TRIAD_SIZE: usize = 0x64;
/// Maximum tileset size in bytes (`2 MiB`).
pub const MAX_TILES_SIZE: u32 = 0x0020_0000;
/// Maximum BG dimension in 8x8 tiles.
pub const MAX_BG_DIM: u16 = 512;
/// Maximum metatile dimension in 8x8 tiles.
pub const MAX_METATILE_DIM: u16 = 32;
/// Maximum stage layout dimension in metatiles.
pub const MAX_STAGE_DIM: u16 = 2048;
/// Maximum number of metatiles per stage.
pub const MAX_METATILES: usize = 4096;

#[inline]
fn align4_u32(v: u32) -> Option<u32> {
    let rem = v & 3;
    if rem == 0 {
        Some(v)
    } else {
        v.checked_add(4 - rem)
    }
}

/// Convert GBA RGB555 color to `[R, G, B, A]`.
#[inline]
fn rgb555_to_rgba(c: u16, transparent: bool) -> [u8; 4] {
    if transparent {
        return [0, 0, 0, 0];
    }
    let r = (((c & 0x1F) as u32 * 255) / 31) as u8;
    let g = ((((c >> 5) & 0x1F) as u32 * 255) / 31) as u8;
    let b = ((((c >> 10) & 0x1F) as u32 * 255) / 31) as u8;
    [r, g, b, 255]
}

// =============================================================================
// Format 1: studio.dimps-bg
// =============================================================================

/// Parsed 28-byte `studio.dimps-bg` trailing descriptor struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimpsBgDesc {
    /// Width in 8x8 tiles (`1..=512`).
    pub w_tiles: u16,
    /// Height in 8x8 tiles (`1..=512`).
    pub h_tiles: u16,
    /// Engine BG flags.
    pub flags: u32,
    /// ROM bus pointer (`0x08xxxxxx`) to tileset.
    pub tiles_ptr: u32,
    /// Tileset size in bytes (`> 0`, `% 32 == 0`, `<= 0x200000`).
    pub tiles_sz: u32,
    /// ROM bus pointer (`0x08xxxxxx`) to RGB555 palette.
    pub pal_ptr: u32,
    /// Destination palette index offset.
    pub pal_off: u16,
    /// Number of RGB555 colors (`1..=256`).
    pub pal_cnt: u16,
    /// ROM bus pointer (`0x08xxxxxx`) to tilemap.
    pub map_ptr: u32,
}

impl DimpsBgDesc {
    /// Parse a 28-byte descriptor from `slice[off..off + 28]`.
    pub fn parse_at(slice: &[u8], off: usize) -> Result<Self> {
        if off.checked_add(BG_DESC_SIZE).is_none_or(|e| e > slice.len()) {
            return Err(Error::Truncated {
                offset: off,
                needed: BG_DESC_SIZE,
                available: slice.len().saturating_sub(off),
            });
        }
        Ok(Self {
            w_tiles: u16_at(slice, off)?,
            h_tiles: u16_at(slice, off + 2)?,
            flags: u32_at(slice, off + 4)?,
            tiles_ptr: u32_at(slice, off + 8)?,
            tiles_sz: u32_at(slice, off + 12)?,
            pal_ptr: u32_at(slice, off + 16)?,
            pal_off: u16_at(slice, off + 20)?,
            pal_cnt: u16_at(slice, off + 22)?,
            map_ptr: u32_at(slice, off + 24)?,
        })
    }

    /// Serialize this 28-byte descriptor back to its exact little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; BG_DESC_SIZE] {
        let mut out = [0u8; BG_DESC_SIZE];
        out[0x00..0x02].copy_from_slice(&self.w_tiles.to_le_bytes());
        out[0x02..0x04].copy_from_slice(&self.h_tiles.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.flags.to_le_bytes());
        out[0x08..0x0C].copy_from_slice(&self.tiles_ptr.to_le_bytes());
        out[0x0C..0x10].copy_from_slice(&self.tiles_sz.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.pal_ptr.to_le_bytes());
        out[0x14..0x16].copy_from_slice(&self.pal_off.to_le_bytes());
        out[0x16..0x18].copy_from_slice(&self.pal_cnt.to_le_bytes());
        out[0x18..0x1C].copy_from_slice(&self.map_ptr.to_le_bytes());
        out
    }
}

/// Validate a `DimpsBgDesc` located at bus address `struct_addr`.
/// Returns `Some(map_bpp)` (`16` or `8`) if all 0%-FP invariants hold.
fn validate_bg_desc(desc: &DimpsBgDesc, struct_addr: u32) -> Option<u8> {
    if !(ROM_BASE <= desc.pal_ptr
        && desc.pal_ptr < desc.tiles_ptr
        && desc.tiles_ptr < desc.map_ptr
        && desc.map_ptr < struct_addr)
    {
        return None;
    }
    if desc.tiles_sz == 0 || (desc.tiles_sz & 0x1F) != 0 || desc.tiles_sz > MAX_TILES_SIZE {
        return None;
    }
    if desc.tiles_ptr.checked_add(desc.tiles_sz) != Some(desc.map_ptr) {
        return None;
    }
    if desc.pal_cnt == 0 || desc.pal_cnt > 256 {
        return None;
    }
    let pal_end = desc.pal_ptr.checked_add((desc.pal_cnt as u32) * 2)?;
    if pal_end != desc.tiles_ptr && align4_u32(pal_end) != Some(desc.tiles_ptr) {
        return None;
    }
    if desc.w_tiles == 0
        || desc.w_tiles > MAX_BG_DIM
        || desc.h_tiles == 0
        || desc.h_tiles > MAX_BG_DIM
    {
        return None;
    }
    let map_sz = struct_addr - desc.map_ptr;
    let cells = (desc.w_tiles as u32) * (desc.h_tiles as u32);
    let cells16 = cells * 2;
    if map_sz == cells16 || align4_u32(cells16) == Some(map_sz) {
        Some(16)
    } else if map_sz == cells || align4_u32(cells) == Some(map_sz) {
        Some(8)
    } else {
        None
    }
}

/// Parsed `studio.dimps-bg` contiguous background bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimpsBg {
    /// Trailing 28-byte descriptor struct.
    pub desc: DimpsBgDesc,
    /// Tilemap bits per entry (`16` for standard GBA screenblock, `8` for affine map).
    pub map_bpp: u8,
    /// RGB555 palette bytes (`pal_cnt * 2`).
    pub palette_rgb555: Vec<u8>,
    /// Optional 4-byte alignment padding between palette and tiles (`0` or `2` bytes).
    pub pal_pad: Vec<u8>,
    /// GBA 4bpp or 8bpp tile data (`tiles_sz` bytes).
    pub tiles: Vec<u8>,
    /// Tilemap entries (`w_tiles * h_tiles * (map_bpp / 8)` bytes).
    pub tilemap: Vec<u8>,
    /// Optional 4-byte alignment padding between tilemap and trailing descriptor (`0..=3` bytes).
    pub map_pad: Vec<u8>,
    /// Exact consumed byte length of the full bundle (including trailing 28-byte descriptor).
    pub consumed_end: usize,
}

impl DimpsBg {
    /// Exact consumed byte length of this BG bundle.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Render this Dimps BG bundle to an RGBA8888 image `(rgba_bytes, width_px, height_px)`.
    pub fn decode_rgba(&self) -> Result<(Vec<u8>, usize, usize)> {
        let w_t = self.desc.w_tiles as usize;
        let h_t = self.desc.h_tiles as usize;
        let w_px = w_t * 8;
        let h_px = h_t * 8;
        let pal_cnt = self.desc.pal_cnt as usize;
        let mut pal = Vec::with_capacity(pal_cnt);
        for k in 0..pal_cnt {
            let c = u16_at(&self.palette_rgb555, k * 2)?;
            pal.push(rgb555_to_rgba(c, k == 0));
        }

        let is_8bpp = if self.map_bpp == 16 {
            let mut max_idx = 0usize;
            let mut has_pal_banks = false;
            for k in 0..(w_t * h_t) {
                let entry = u16_at(&self.tilemap, k * 2)?;
                let tidx = (entry & 0x3FF) as usize;
                if tidx > max_idx {
                    max_idx = tidx;
                }
                if (entry >> 12) != 0 {
                    has_pal_banks = true;
                }
            }
            !has_pal_banks && pal_cnt > 16 && (max_idx + 1) * 64 <= self.tiles.len()
        } else {
            true
        };

        let tile_stride = if is_8bpp { 64 } else { 32 };
        let mut rgba = vec![0u8; w_px * h_px * 4];
        for ty in 0..h_t {
            for tx in 0..w_t {
                let (tidx, hflip, vflip, pbank) = if self.map_bpp == 16 {
                    let entry = u16_at(&self.tilemap, (ty * w_t + tx) * 2)?;
                    (
                        (entry & 0x3FF) as usize,
                        (entry & 0x400) != 0,
                        (entry & 0x800) != 0,
                        ((entry >> 12) & 0xF) as usize,
                    )
                } else {
                    (self.tilemap[ty * w_t + tx] as usize, false, false, 0)
                };
                let t_off = tidx * tile_stride;
                if t_off + tile_stride > self.tiles.len() {
                    continue;
                }
                for py in 0..8 {
                    for px in 0..8 {
                        let ci = if is_8bpp {
                            self.tiles[t_off + py * 8 + px] as usize
                        } else {
                            let b = self.tiles[t_off + py * 4 + (px / 2)];
                            let nib = if (px & 1) == 0 { b & 0xF } else { b >> 4 };
                            pbank * 16 + (nib as usize)
                        };
                        if ci >= pal.len() {
                            continue;
                        }
                        let dx = if hflip { 7 - px } else { px };
                        let dy = if vflip { 7 - py } else { py };
                        let off4 = ((ty * 8 + dy) * w_px + (tx * 8 + dx)) * 4;
                        rgba[off4..off4 + 4].copy_from_slice(&pal[ci]);
                    }
                }
            }
        }
        Ok((rgba, w_px, h_px))
    }

    /// Serialize this BG bundle back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.palette_rgb555);
        out.extend_from_slice(&self.pal_pad);
        out.extend_from_slice(&self.tiles);
        out.extend_from_slice(&self.tilemap);
        out.extend_from_slice(&self.map_pad);
        out.extend_from_slice(&self.desc.to_bytes());
        Ok(out)
    }
}

/// Parse a `studio.dimps-bg` bundle from a self-contained slice `[pal_off .. struct_off + 28)`.
pub fn parse_bg(slice: &[u8]) -> Result<DimpsBg> {
    if slice.len() < BG_DESC_SIZE + 36 {
        return Err(Error::Truncated {
            offset: 0,
            needed: BG_DESC_SIZE + 36,
            available: slice.len(),
        });
    }
    let struct_off = slice.len() - BG_DESC_SIZE;
    let desc = DimpsBgDesc::parse_at(slice, struct_off)?;
    let struct_addr = desc
        .pal_ptr
        .checked_add(struct_off as u32)
        .ok_or(Error::InvalidField {
            what: "dimps-bg struct_addr overflow",
            value: desc.pal_ptr as u64,
        })?;
    let map_bpp = validate_bg_desc(&desc, struct_addr).ok_or(Error::InvalidField {
        what: "dimps-bg descriptor invariants",
        value: desc.pal_ptr as u64,
    })?;

    let pal_len = (desc.pal_cnt as usize) * 2;
    let tiles_off = (desc.tiles_ptr - desc.pal_ptr) as usize;
    let map_off = (desc.map_ptr - desc.pal_ptr) as usize;
    let map_data_len =
        (desc.w_tiles as usize) * (desc.h_tiles as usize) * if map_bpp == 16 { 2 } else { 1 };

    Ok(DimpsBg {
        desc,
        map_bpp,
        palette_rgb555: slice[..pal_len].to_vec(),
        pal_pad: slice[pal_len..tiles_off].to_vec(),
        tiles: slice[tiles_off..map_off].to_vec(),
        tilemap: slice[map_off..map_off + map_data_len].to_vec(),
        map_pad: slice[map_off + map_data_len..struct_off].to_vec(),
        consumed_end: slice.len(),
    })
}

/// Validate a `studio.dimps-bg` extent in-place in `rom` at `[offset .. offset + size)`,
/// checking exact ROM bus address alignment and byte-identical `to_bytes()` round-trip.
pub fn validate_bg_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let end = offset.checked_add(size).ok_or(Error::InvalidField {
        what: "dimps-bg extent overflow",
        value: offset as u64,
    })?;
    let slice = rom.get(offset..end).ok_or(Error::Truncated {
        offset,
        needed: size,
        available: rom.len().saturating_sub(offset),
    })?;
    let bg = parse_bg(slice)?;
    let expected_pal_ptr = ROM_BASE
        .checked_add(offset as u32)
        .ok_or(Error::InvalidField {
            what: "dimps-bg ROM bus address overflow",
            value: offset as u64,
        })?;
    if bg.desc.pal_ptr != expected_pal_ptr {
        return Err(Error::InvalidField {
            what: "dimps-bg pal_ptr ROM offset mismatch",
            value: bg.desc.pal_ptr as u64,
        });
    }
    let repacked = bg.to_bytes()?;
    if repacked != slice {
        return Err(Error::InvalidField {
            what: "dimps-bg byte-identical round-trip mismatch",
            value: repacked.len() as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM image for verified 0%-FP `studio.dimps-bg` bundles.
pub fn scan_dimps_bgs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 0x100 + BG_DESC_SIZE {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut off = 0x100usize;
    let limit = n - BG_DESC_SIZE;
    while off <= limit {
        let saddr = ROM_BASE + off as u32;
        let map_p = u32_at(rom, off + 24).unwrap_or(0);
        if ROM_BASE < map_p && map_p < saddr {
            let tiles_p = u32_at(rom, off + 8).unwrap_or(0);
            if ROM_BASE < tiles_p && tiles_p < map_p {
                if let Ok(desc) = DimpsBgDesc::parse_at(rom, off) {
                    if let Some(map_bpp) = validate_bg_desc(&desc, saddr) {
                        let start = (desc.pal_ptr - ROM_BASE) as usize;
                        let end = off + BG_DESC_SIZE;
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_DIMPS_BG,
                            subkind: if map_bpp == 16 { "bg_16bit" } else { "bg_8bit" },
                            offset: start,
                            size: end - start,
                        });
                    }
                }
            }
        }
        off += 4;
    }
    found
}

// =============================================================================
// Format 2: studio.dimps-stage-map
// =============================================================================

/// Parsed `0x24`-byte `MapLayer` descriptor inside a `studio.dimps-stage-map` triad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimpsMapLayerDesc {
    /// Metatile width in 8x8 tiles (typically 12).
    pub mt_w: u16,
    /// Metatile height in 8x8 tiles (typically 12).
    pub mt_h: u16,
    /// Animated tile metadata / flags.
    pub anim_or_flags: u32,
    /// Shared ROM pointer to 4bpp tileset.
    pub tiles_ptr: u32,
    /// Tileset byte size (`> 0`, `% 32 == 0`).
    pub tiles_sz: u32,
    /// Shared ROM pointer to RGB555 palette.
    pub pal_ptr: u32,
    /// Palette offset.
    pub pal_off: u16,
    /// Palette color count (`1..=256`).
    pub pal_cnt: u16,
    /// Shared ROM pointer to metatile array.
    pub metatiles_ptr: u32,
    /// ROM pointer to FG (layer 0) or BG (layer 1) layout grid.
    pub layout_ptr: u32,
    /// Stage width in metatiles.
    pub map_w: u16,
    /// Stage height in metatiles.
    pub map_h: u16,
}

impl DimpsMapLayerDesc {
    /// Parse a `0x24`-byte map layer descriptor from `slice[off..off + 0x24]`.
    pub fn parse_at(slice: &[u8], off: usize) -> Result<Self> {
        if off
            .checked_add(MAP_LAYER_DESC_SIZE)
            .is_none_or(|e| e > slice.len())
        {
            return Err(Error::Truncated {
                offset: off,
                needed: MAP_LAYER_DESC_SIZE,
                available: slice.len().saturating_sub(off),
            });
        }
        Ok(Self {
            mt_w: u16_at(slice, off)?,
            mt_h: u16_at(slice, off + 0x02)?,
            anim_or_flags: u32_at(slice, off + 0x04)?,
            tiles_ptr: u32_at(slice, off + 0x08)?,
            tiles_sz: u32_at(slice, off + 0x0C)?,
            pal_ptr: u32_at(slice, off + 0x10)?,
            pal_off: u16_at(slice, off + 0x14)?,
            pal_cnt: u16_at(slice, off + 0x16)?,
            metatiles_ptr: u32_at(slice, off + 0x18)?,
            layout_ptr: u32_at(slice, off + 0x1C)?,
            map_w: u16_at(slice, off + 0x20)?,
            map_h: u16_at(slice, off + 0x22)?,
        })
    }

    /// Serialize this `0x24`-byte map layer descriptor back to little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; MAP_LAYER_DESC_SIZE] {
        let mut out = [0u8; MAP_LAYER_DESC_SIZE];
        out[0x00..0x02].copy_from_slice(&self.mt_w.to_le_bytes());
        out[0x02..0x04].copy_from_slice(&self.mt_h.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.anim_or_flags.to_le_bytes());
        out[0x08..0x0C].copy_from_slice(&self.tiles_ptr.to_le_bytes());
        out[0x0C..0x10].copy_from_slice(&self.tiles_sz.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.pal_ptr.to_le_bytes());
        out[0x14..0x16].copy_from_slice(&self.pal_off.to_le_bytes());
        out[0x16..0x18].copy_from_slice(&self.pal_cnt.to_le_bytes());
        out[0x18..0x1C].copy_from_slice(&self.metatiles_ptr.to_le_bytes());
        out[0x1C..0x20].copy_from_slice(&self.layout_ptr.to_le_bytes());
        out[0x20..0x22].copy_from_slice(&self.map_w.to_le_bytes());
        out[0x22..0x24].copy_from_slice(&self.map_h.to_le_bytes());
        out
    }
}

/// Parsed `0x1C`-byte `Collision` descriptor inside a `studio.dimps-stage-map` triad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimpsCollisionDesc {
    /// ROM pointer to `N * 8`-byte collision heightmaps.
    pub heightmaps_ptr: u32,
    /// ROM pointer to `N * 1`-byte surface angles.
    pub angles_ptr: u32,
    /// Shared ROM pointer to metatile array (must match `MapLayer0.metatiles_ptr`).
    pub metatiles_ptr: u32,
    /// Shared ROM pointer to FG layout (must match `MapLayer0.layout_ptr`).
    pub fg_layout_ptr: u32,
    /// Shared ROM pointer to BG layout (must match `MapLayer1.layout_ptr`).
    pub bg_layout_ptr: u32,
    /// ROM pointer to 2-bit/tile collision flags.
    pub flags_ptr: u32,
    /// Stage width in metatiles (must match `MapLayer0.map_w`).
    pub map_w: u16,
    /// Stage height in metatiles (must match `MapLayer0.map_h`).
    pub map_h: u16,
}

impl DimpsCollisionDesc {
    /// Parse a `0x1C`-byte collision descriptor from `slice[off..off + 0x1C]`.
    pub fn parse_at(slice: &[u8], off: usize) -> Result<Self> {
        if off
            .checked_add(COLLISION_DESC_SIZE)
            .is_none_or(|e| e > slice.len())
        {
            return Err(Error::Truncated {
                offset: off,
                needed: COLLISION_DESC_SIZE,
                available: slice.len().saturating_sub(off),
            });
        }
        Ok(Self {
            heightmaps_ptr: u32_at(slice, off)?,
            angles_ptr: u32_at(slice, off + 0x04)?,
            metatiles_ptr: u32_at(slice, off + 0x08)?,
            fg_layout_ptr: u32_at(slice, off + 0x0C)?,
            bg_layout_ptr: u32_at(slice, off + 0x10)?,
            flags_ptr: u32_at(slice, off + 0x14)?,
            map_w: u16_at(slice, off + 0x18)?,
            map_h: u16_at(slice, off + 0x1A)?,
        })
    }

    /// Serialize this `0x1C`-byte collision descriptor back to little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; COLLISION_DESC_SIZE] {
        let mut out = [0u8; COLLISION_DESC_SIZE];
        out[0x00..0x04].copy_from_slice(&self.heightmaps_ptr.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.angles_ptr.to_le_bytes());
        out[0x08..0x0C].copy_from_slice(&self.metatiles_ptr.to_le_bytes());
        out[0x0C..0x10].copy_from_slice(&self.fg_layout_ptr.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.bg_layout_ptr.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.flags_ptr.to_le_bytes());
        out[0x18..0x1A].copy_from_slice(&self.map_w.to_le_bytes());
        out[0x1A..0x1C].copy_from_slice(&self.map_h.to_le_bytes());
        out
    }
}

/// Complete `0x64`-byte trailing descriptor triad (`MapLayer0 + MapLayer1 + Collision`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimpsStageTriad {
    pub layer0: DimpsMapLayerDesc,
    pub layer1: DimpsMapLayerDesc,
    pub collision: DimpsCollisionDesc,
}

impl DimpsStageTriad {
    /// Parse a `0x64`-byte triad from `slice[off..off + 0x64]`.
    pub fn parse_at(slice: &[u8], off: usize) -> Result<Self> {
        if off
            .checked_add(STAGE_TRIAD_SIZE)
            .is_none_or(|e| e > slice.len())
        {
            return Err(Error::Truncated {
                offset: off,
                needed: STAGE_TRIAD_SIZE,
                available: slice.len().saturating_sub(off),
            });
        }
        Ok(Self {
            layer0: DimpsMapLayerDesc::parse_at(slice, off)?,
            layer1: DimpsMapLayerDesc::parse_at(slice, off + MAP_LAYER_DESC_SIZE)?,
            collision: DimpsCollisionDesc::parse_at(slice, off + 2 * MAP_LAYER_DESC_SIZE)?,
        })
    }

    /// Serialize this `0x64`-byte triad back to its exact little-endian bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; STAGE_TRIAD_SIZE] {
        let mut out = [0u8; STAGE_TRIAD_SIZE];
        out[0x00..0x24].copy_from_slice(&self.layer0.to_bytes());
        out[0x24..0x48].copy_from_slice(&self.layer1.to_bytes());
        out[0x48..0x64].copy_from_slice(&self.collision.to_bytes());
        out
    }
}

/// Validate triad invariants and return `Some((layout_bpp, num_metatiles))`.
fn validate_stage_triad(triad: &DimpsStageTriad, saddr: u32) -> Option<(u8, usize)> {
    let l0 = &triad.layer0;
    let l1 = &triad.layer1;
    let col = &triad.collision;

    if l0.tiles_ptr != l1.tiles_ptr
        || l0.pal_ptr != l1.pal_ptr
        || l0.metatiles_ptr != l1.metatiles_ptr
        || l0.metatiles_ptr != col.metatiles_ptr
        || l0.layout_ptr != col.fg_layout_ptr
        || l1.layout_ptr != col.bg_layout_ptr
        || l0.map_w != l1.map_w
        || l0.map_h != l1.map_h
        || l0.map_w != col.map_w
        || l0.map_h != col.map_h
    {
        return None;
    }

    let pp = l0.pal_ptr;
    let tp = l0.tiles_ptr;
    let mp = l0.metatiles_ptr;
    let lp0 = l0.layout_ptr;
    let lp1 = l1.layout_ptr;
    if !(ROM_BASE <= pp && pp < tp && tp < mp && mp < lp0 && lp0 < lp1 && lp1 < saddr) {
        return None;
    }

    if l0.pal_cnt == 0 || l0.pal_cnt > 256 || pp.checked_add((l0.pal_cnt as u32) * 2) != Some(tp) {
        return None;
    }
    if l0.tiles_sz == 0
        || (l0.tiles_sz & 0x1F) != 0
        || l0.tiles_sz > MAX_TILES_SIZE
        || tp.checked_add(l0.tiles_sz).is_none_or(|e| e > mp)
    {
        return None;
    }
    if l0.mt_w == 0
        || l0.mt_w > MAX_METATILE_DIM
        || l0.mt_h == 0
        || l0.mt_h > MAX_METATILE_DIM
        || l0.map_w == 0
        || l0.map_w > MAX_STAGE_DIM
        || l0.map_h == 0
        || l0.map_h > MAX_STAGE_DIM
    {
        return None;
    }

    let hmap_p = col.heightmaps_ptr;
    let ang_p = col.angles_ptr;
    let flg_p = col.flags_ptr;
    if !(tp + l0.tiles_sz <= hmap_p && hmap_p < ang_p && ang_p < mp) {
        return None;
    }
    if !(ang_p - hmap_p).is_multiple_of(8) {
        return None;
    }

    let grid_diff = lp1 - lp0;
    let cells = (l0.map_w as u32).checked_mul(l0.map_h as u32)?;
    let layout_bpp = if grid_diff == cells.checked_mul(2)? {
        if !(ang_p < flg_p && flg_p < mp) {
            return None;
        }
        if lp1.checked_add(grid_diff).is_none_or(|e| e > saddr) {
            return None;
        }
        16u8
    } else if grid_diff == cells {
        if !(lp1 < flg_p && flg_p < saddr) {
            return None;
        }
        if lp1.checked_add(grid_diff).is_none_or(|e| e > flg_p) {
            return None;
        }
        8u8
    } else {
        return None;
    };

    let mt_bytes = (l0.mt_w as usize) * (l0.mt_h as usize) * 2;
    let mt_span = (lp0 - mp) as usize;
    if mt_bytes == 0 || !mt_span.is_multiple_of(mt_bytes) {
        return None;
    }
    let num_metatiles = mt_span / mt_bytes;
    if num_metatiles == 0 || num_metatiles > MAX_METATILES {
        return None;
    }

    Some((layout_bpp, num_metatiles))
}

/// Verify that every cell in FG and BG layouts is `< num_metatiles` or empty sentinel
/// (`0xFFFF` for 16-bit, `0xFF` for 8-bit).
fn verify_stage_layout_cells(
    buf: &[u8],
    fg_off: usize,
    bg_off: usize,
    n_cells: usize,
    layout_bpp: u8,
    num_metatiles: usize,
) -> bool {
    let elem_sz = if layout_bpp == 16 { 2 } else { 1 };
    let grid_bytes = match n_cells.checked_mul(elem_sz) {
        Some(v) => v,
        None => return false,
    };
    for base in [fg_off, bg_off] {
        if base.checked_add(grid_bytes).is_none_or(|e| e > buf.len()) {
            return false;
        }
        if layout_bpp == 16 {
            for k in 0..n_cells {
                let Ok(v) = u16_at(buf, base + k * 2) else {
                    return false;
                };
                if v != 0xFFFF && (v as usize) >= num_metatiles {
                    return false;
                }
            }
        } else {
            for k in 0..n_cells {
                let v = buf[base + k];
                if v != 0xFF && (v as usize) >= num_metatiles {
                    return false;
                }
            }
        }
    }
    true
}

/// Parsed `studio.dimps-stage-map` complete stage bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimpsStageMap {
    /// Trailing `0x64`-byte descriptor triad (`MapLayer0 + MapLayer1 + Collision`).
    pub triad: DimpsStageTriad,
    /// Layout bits per cell (`16` = Variant A Sonic Advance 2/3; `8` = Variant B Sonic Advance 1/2-in-1s).
    pub layout_bpp: u8,
    /// Number of collision heightmap tiles (`(angles_ptr - heightmaps_ptr) / 8`).
    pub num_col_tiles: usize,
    /// Number of metatiles (`(fg_layout_ptr - metatiles_ptr) / (mt_w * mt_h * 2)`).
    pub num_metatiles: usize,
    /// RGB555 palette bytes (`pal_cnt * 2`).
    pub palette_rgb555: Vec<u8>,
    /// 4bpp GBA tileset bytes (`tiles_sz`).
    pub tiles_4bpp: Vec<u8>,
    /// Optional animated tiles / gap bytes between `tiles_ptr + tiles_sz` and `heightmaps_ptr`.
    pub post_tiles_gap: Vec<u8>,
    /// Collision heightmaps (`num_col_tiles * 8` bytes).
    pub heightmaps: Vec<u8>,
    /// Collision surface angles (including trailing alignment bytes up to next section).
    pub angles: Vec<u8>,
    /// 2-bit/tile collision flags (between `angles` and `metatiles` in Variant A, or between `bg_layout` and `triad` in Variant B).
    pub flags: Vec<u8>,
    /// Metatile definitions (`num_metatiles * mt_w * mt_h * 2` bytes).
    pub metatiles: Vec<u8>,
    /// Foreground stage layout (`map_w * map_h * (layout_bpp / 8)` bytes).
    pub fg_layout: Vec<u8>,
    /// Background stage layout (`map_w * map_h * (layout_bpp / 8)` bytes).
    pub bg_layout: Vec<u8>,
    /// Optional trailing alignment padding after `bg_layout` before `flags` (Variant B) or `triad` (Variant A).
    pub bg_pad: Vec<u8>,
    /// Exact consumed byte length of the full stage bundle (including trailing `0x64`-byte triad).
    pub consumed_end: usize,
}

impl DimpsStageMap {
    /// Exact consumed byte length of this stage bundle.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Render one metatile (`mt_w * 8` x `mt_h * 8` pixels) to an RGBA8888 canvas.
    pub fn decode_metatile_rgba(&self, mt_idx: usize) -> Result<(Vec<u8>, usize, usize)> {
        if mt_idx >= self.num_metatiles {
            return Err(Error::InvalidField {
                what: "dimps-stage-map metatile index out of range",
                value: mt_idx as u64,
            });
        }
        let mw = self.triad.layer0.mt_w as usize;
        let mh = self.triad.layer0.mt_h as usize;
        let w_px = mw * 8;
        let h_px = mh * 8;
        let pal_cnt = self.triad.layer0.pal_cnt as usize;
        let mut pal = Vec::with_capacity(pal_cnt);
        for k in 0..pal_cnt {
            let c = u16_at(&self.palette_rgb555, k * 2)?;
            pal.push(rgb555_to_rgba(c, k % 16 == 0));
        }

        let mt_off = mt_idx * mw * mh * 2;
        let mut rgba = vec![0u8; w_px * h_px * 4];
        for ty in 0..mh {
            for tx in 0..mw {
                let entry = u16_at(&self.metatiles, mt_off + (ty * mw + tx) * 2)?;
                let tidx = (entry & 0x3FF) as usize;
                let hflip = (entry & 0x400) != 0;
                let vflip = (entry & 0x800) != 0;
                let pbank = ((entry >> 12) & 0xF) as usize;
                let t_off = tidx * 32;
                if t_off + 32 > self.tiles_4bpp.len() {
                    continue;
                }
                for py in 0..8 {
                    for px in 0..8 {
                        let b = self.tiles_4bpp[t_off + py * 4 + (px / 2)];
                        let nib = if (px & 1) == 0 { b & 0xF } else { b >> 4 };
                        let ci = pbank * 16 + (nib as usize);
                        if ci >= pal.len() {
                            continue;
                        }
                        let dx = if hflip { 7 - px } else { px };
                        let dy = if vflip { 7 - py } else { py };
                        let off4 = ((ty * 8 + dy) * w_px + (tx * 8 + dx)) * 4;
                        rgba[off4..off4 + 4].copy_from_slice(&pal[ci]);
                    }
                }
            }
        }
        Ok((rgba, w_px, h_px))
    }

    /// Serialize this stage bundle back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.palette_rgb555);
        out.extend_from_slice(&self.tiles_4bpp);
        out.extend_from_slice(&self.post_tiles_gap);
        out.extend_from_slice(&self.heightmaps);
        out.extend_from_slice(&self.angles);
        if self.layout_bpp == 16 {
            out.extend_from_slice(&self.flags);
            out.extend_from_slice(&self.metatiles);
            out.extend_from_slice(&self.fg_layout);
            out.extend_from_slice(&self.bg_layout);
            out.extend_from_slice(&self.bg_pad);
        } else {
            out.extend_from_slice(&self.metatiles);
            out.extend_from_slice(&self.fg_layout);
            out.extend_from_slice(&self.bg_layout);
            out.extend_from_slice(&self.bg_pad);
            out.extend_from_slice(&self.flags);
        }
        out.extend_from_slice(&self.triad.to_bytes());
        Ok(out)
    }
}

/// Parse a `studio.dimps-stage-map` bundle from a self-contained slice `[pal_off .. saddr + 0x64)`.
pub fn parse_stage_map(slice: &[u8]) -> Result<DimpsStageMap> {
    if slice.len() < STAGE_TRIAD_SIZE + 64 {
        return Err(Error::Truncated {
            offset: 0,
            needed: STAGE_TRIAD_SIZE + 64,
            available: slice.len(),
        });
    }
    let struct_off = slice.len() - STAGE_TRIAD_SIZE;
    let triad = DimpsStageTriad::parse_at(slice, struct_off)?;
    let base_bus = triad.layer0.pal_ptr;
    let saddr = base_bus
        .checked_add(struct_off as u32)
        .ok_or(Error::InvalidField {
            what: "dimps-stage-map saddr overflow",
            value: base_bus as u64,
        })?;
    let (layout_bpp, num_metatiles) =
        validate_stage_triad(&triad, saddr).ok_or(Error::InvalidField {
            what: "dimps-stage-map triad invariants",
            value: base_bus as u64,
        })?;

    let tiles_off = (triad.layer0.tiles_ptr - base_bus) as usize;
    let tiles_end = tiles_off + triad.layer0.tiles_sz as usize;
    let hmap_off = (triad.collision.heightmaps_ptr - base_bus) as usize;
    let ang_off = (triad.collision.angles_ptr - base_bus) as usize;
    let flg_off = (triad.collision.flags_ptr - base_bus) as usize;
    let mt_off = (triad.layer0.metatiles_ptr - base_bus) as usize;
    let fg_off = (triad.layer0.layout_ptr - base_bus) as usize;
    let bg_off = (triad.layer1.layout_ptr - base_bus) as usize;
    let n_cells = (triad.layer0.map_w as usize) * (triad.layer0.map_h as usize);
    let grid_bytes = n_cells * if layout_bpp == 16 { 2 } else { 1 };

    if !verify_stage_layout_cells(slice, fg_off, bg_off, n_cells, layout_bpp, num_metatiles) {
        return Err(Error::InvalidField {
            what: "dimps-stage-map layout cell out of metatile bounds",
            value: num_metatiles as u64,
        });
    }

    let (angles, flags, bg_pad) = if layout_bpp == 16 {
        (
            slice[ang_off..flg_off].to_vec(),
            slice[flg_off..mt_off].to_vec(),
            slice[bg_off + grid_bytes..struct_off].to_vec(),
        )
    } else {
        (
            slice[ang_off..mt_off].to_vec(),
            slice[flg_off..struct_off].to_vec(),
            slice[bg_off + grid_bytes..flg_off].to_vec(),
        )
    };

    Ok(DimpsStageMap {
        triad,
        layout_bpp,
        num_col_tiles: (ang_off - hmap_off) / 8,
        num_metatiles,
        palette_rgb555: slice[..tiles_off].to_vec(),
        tiles_4bpp: slice[tiles_off..tiles_end].to_vec(),
        post_tiles_gap: slice[tiles_end..hmap_off].to_vec(),
        heightmaps: slice[hmap_off..ang_off].to_vec(),
        angles,
        flags,
        metatiles: slice[mt_off..fg_off].to_vec(),
        fg_layout: slice[fg_off..bg_off].to_vec(),
        bg_layout: slice[bg_off..bg_off + grid_bytes].to_vec(),
        bg_pad,
        consumed_end: slice.len(),
    })
}

/// Validate a `studio.dimps-stage-map` extent in-place in `rom` at `[offset .. offset + size)`,
/// checking exact ROM bus address alignment, cell integrity, and byte-identical `to_bytes()`.
pub fn validate_stage_map_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let end = offset.checked_add(size).ok_or(Error::InvalidField {
        what: "dimps-stage-map extent overflow",
        value: offset as u64,
    })?;
    let slice = rom.get(offset..end).ok_or(Error::Truncated {
        offset,
        needed: size,
        available: rom.len().saturating_sub(offset),
    })?;
    let stage = parse_stage_map(slice)?;
    let expected_pal_ptr = ROM_BASE
        .checked_add(offset as u32)
        .ok_or(Error::InvalidField {
            what: "dimps-stage-map ROM bus address overflow",
            value: offset as u64,
        })?;
    if stage.triad.layer0.pal_ptr != expected_pal_ptr {
        return Err(Error::InvalidField {
            what: "dimps-stage-map pal_ptr ROM offset mismatch",
            value: stage.triad.layer0.pal_ptr as u64,
        });
    }
    let repacked = stage.to_bytes()?;
    if repacked != slice {
        return Err(Error::InvalidField {
            what: "dimps-stage-map byte-identical round-trip mismatch",
            value: repacked.len() as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM image for verified 0%-FP `studio.dimps-stage-map` stage bundles.
pub fn scan_dimps_stage_maps(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 0x100 + STAGE_TRIAD_SIZE {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut off = 0x100usize;
    let limit = n - STAGE_TRIAD_SIZE;
    while off <= limit {
        // Fast pre-filter: Layer0.tiles_ptr == Layer1.tiles_ptr and Layer0.pal_ptr == Layer1.pal_ptr
        let tp0 = u32_at(rom, off + 0x08).unwrap_or(0);
        let tp1 = u32_at(rom, off + 0x2C).unwrap_or(1);
        if tp0 == tp1 && tp0 >= ROM_BASE {
            let pp0 = u32_at(rom, off + 0x10).unwrap_or(0);
            let pp1 = u32_at(rom, off + 0x34).unwrap_or(1);
            if pp0 == pp1 && pp0 >= ROM_BASE && pp0 < tp0 {
                let saddr = ROM_BASE + off as u32;
                if let Ok(triad) = DimpsStageTriad::parse_at(rom, off) {
                    if let Some((layout_bpp, num_metatiles)) = validate_stage_triad(&triad, saddr) {
                        let fg_off = (triad.layer0.layout_ptr - ROM_BASE) as usize;
                        let bg_off = (triad.layer1.layout_ptr - ROM_BASE) as usize;
                        let n_cells = (triad.layer0.map_w as usize) * (triad.layer0.map_h as usize);
                        if verify_stage_layout_cells(
                            rom,
                            fg_off,
                            bg_off,
                            n_cells,
                            layout_bpp,
                            num_metatiles,
                        ) {
                            let start = (triad.layer0.pal_ptr - ROM_BASE) as usize;
                            let end = off + STAGE_TRIAD_SIZE;
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_DIMPS_STAGE_MAP,
                                subkind: if layout_bpp == 16 {
                                    "stage_16bit"
                                } else {
                                    "stage_8bit"
                                },
                                offset: start,
                                size: end - start,
                            });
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
pub(crate) mod tests {
    use super::super::align_up_4;
    use super::*;

    /// Build a synthetic `studio.dimps-bg` placed at `base_off` in ROM.
    pub(crate) fn make_valid_dimps_bg(base_off: usize, map_bpp: u8) -> Vec<u8> {
        let pal_cnt: u16 = 15; // odd color count -> 30 bytes + 2 bytes align4 pad
        let w_tiles: u16 = 2;
        let h_tiles: u16 = 2;
        let tiles_sz: u32 = 64; // 2 tiles (4bpp) or 1 tile (8bpp)

        let pal_ptr = ROM_BASE + base_off as u32;
        let pal_bytes = (pal_cnt as usize) * 2;
        let pal_pad_len = align_up_4(pal_bytes) - pal_bytes;
        let tiles_ptr = pal_ptr + (pal_bytes + pal_pad_len) as u32;
        let map_ptr = tiles_ptr + tiles_sz;

        let mut out = Vec::new();
        // Palette: color 0 transparent, color 1 red, rest white
        out.extend_from_slice(&0x0000u16.to_le_bytes());
        out.extend_from_slice(&0x001Fu16.to_le_bytes());
        for _ in 2..pal_cnt {
            out.extend_from_slice(&0x7FFFu16.to_le_bytes());
        }
        out.resize(out.len() + pal_pad_len, 0x00);

        // Tiles
        let mut tiles = vec![0u8; tiles_sz as usize];
        tiles[0] = 0x01; // pixel (0,0) = color 1
        out.extend_from_slice(&tiles);

        // Tilemap
        if map_bpp == 16 {
            for _ in 0..(w_tiles * h_tiles) {
                out.extend_from_slice(&0u16.to_le_bytes());
            }
        } else {
            out.resize(out.len() + (w_tiles as usize) * (h_tiles as usize), 0u8);
        }
        while (out.len() & 3) != 0 {
            out.push(0x00);
        }

        let desc = DimpsBgDesc {
            w_tiles,
            h_tiles,
            flags: 0,
            tiles_ptr,
            tiles_sz,
            pal_ptr,
            pal_off: 0,
            pal_cnt,
            map_ptr,
        };
        out.extend_from_slice(&desc.to_bytes());
        out
    }

    /// Build a synthetic `studio.dimps-stage-map` placed at `base_off` in ROM.
    pub(crate) fn make_valid_dimps_stage(base_off: usize, layout_bpp: u8) -> Vec<u8> {
        let pal_cnt: u16 = 16;
        let tiles_sz: u32 = 64; // 2 x 4bpp tiles
        let mt_w: u16 = 2;
        let mt_h: u16 = 2;
        let num_mt: usize = 2;
        let map_w: u16 = 2;
        let map_h: u16 = 2;

        let mut out = Vec::new();
        let cur_bus = |buf: &[u8]| ROM_BASE + (base_off + buf.len()) as u32;

        // Palette (32 bytes)
        let pal_ptr = cur_bus(&out);
        out.extend_from_slice(&0x0000u16.to_le_bytes());
        out.extend_from_slice(&0x03E0u16.to_le_bytes()); // color 1 = green
        for _ in 2..pal_cnt {
            out.extend_from_slice(&0x7FFFu16.to_le_bytes());
        }

        // Tiles (64 bytes)
        let tiles_ptr = cur_bus(&out);
        let mut tiles = vec![0u8; tiles_sz as usize];
        tiles[0] = 0x11; // pixels 0,1 = color 1
        out.extend_from_slice(&tiles);

        // Optional anim tiles gap (4 bytes)
        out.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);

        // Heightmaps (2 col tiles * 8 bytes = 16 bytes)
        let heightmaps_ptr = cur_bus(&out);
        out.extend_from_slice(&[0x08u8; 16]);

        // Angles (4 bytes aligned)
        let angles_ptr = cur_bus(&out);
        out.extend_from_slice(&[0x00, 0x10, 0x00, 0x00]);

        let flags_ptr;
        let metatiles_ptr;
        let fg_layout_ptr;
        let bg_layout_ptr;

        if layout_bpp == 16 {
            // Variant A: Flags before Metatiles
            flags_ptr = cur_bus(&out);
            out.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]);

            metatiles_ptr = cur_bus(&out);
            for _ in 0..(num_mt * (mt_w as usize) * (mt_h as usize)) {
                out.extend_from_slice(&0u16.to_le_bytes());
            }

            fg_layout_ptr = cur_bus(&out);
            for cell in [0u16, 1, 0xFFFF, 0] {
                out.extend_from_slice(&cell.to_le_bytes());
            }

            bg_layout_ptr = cur_bus(&out);
            for cell in [1u16, 0, 1, 0xFFFF] {
                out.extend_from_slice(&cell.to_le_bytes());
            }
        } else {
            // Variant B: Flags after BG Layout
            metatiles_ptr = cur_bus(&out);
            for _ in 0..(num_mt * (mt_w as usize) * (mt_h as usize)) {
                out.extend_from_slice(&0u16.to_le_bytes());
            }

            fg_layout_ptr = cur_bus(&out);
            out.extend_from_slice(&[0u8, 1, 0xFF, 0]);

            bg_layout_ptr = cur_bus(&out);
            out.extend_from_slice(&[1u8, 0, 1, 0xFF]);

            flags_ptr = cur_bus(&out);
            out.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]);
        }

        let layer0 = DimpsMapLayerDesc {
            mt_w,
            mt_h,
            anim_or_flags: 0,
            tiles_ptr,
            tiles_sz,
            pal_ptr,
            pal_off: 0,
            pal_cnt,
            metatiles_ptr,
            layout_ptr: fg_layout_ptr,
            map_w,
            map_h,
        };
        let mut layer1 = layer0;
        layer1.layout_ptr = bg_layout_ptr;
        let collision = DimpsCollisionDesc {
            heightmaps_ptr,
            angles_ptr,
            metatiles_ptr,
            fg_layout_ptr,
            bg_layout_ptr,
            flags_ptr,
            map_w,
            map_h,
        };
        let triad = DimpsStageTriad {
            layer0,
            layer1,
            collision,
        };
        out.extend_from_slice(&triad.to_bytes());
        out
    }

    #[test]
    fn parses_roundtrips_and_decodes_dimps_bg_16_and_8() {
        for bpp in [16u8, 8u8] {
            let raw = make_valid_dimps_bg(0x200, bpp);
            let bg = parse_bg(&raw).expect("should parse valid Dimps BG");
            assert_eq!(bg.consumed_end(), raw.len());
            assert_eq!(bg.map_bpp, bpp);
            assert_eq!(bg.to_bytes().unwrap(), raw);

            let (rgba, w, h) = bg.decode_rgba().expect("should decode BG RGBA");
            assert_eq!((w, h), (16, 16));
            assert_eq!(rgba.len(), 16 * 16 * 4);
            // Pixel (0, 0) = color 1 (red)
            assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);

            let mut rom = vec![0xFFu8; 0x800];
            rom[0x200..0x200 + raw.len()].copy_from_slice(&raw);
            let hits = scan_dimps_bgs(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].format_id, FORMAT_ID_DIMPS_BG);
            assert_eq!(hits[0].offset, 0x200);
            assert_eq!(hits[0].size, raw.len());
            assert!(validate_bg_in_rom(&rom, 0x200, raw.len()).is_ok());
        }
    }

    #[test]
    fn parses_roundtrips_and_decodes_dimps_stage_variant_a_and_b() {
        for bpp in [16u8, 8u8] {
            let raw = make_valid_dimps_stage(0x300, bpp);
            let stage = parse_stage_map(&raw).expect("should parse valid Dimps stage");
            assert_eq!(stage.consumed_end(), raw.len());
            assert_eq!(stage.layout_bpp, bpp);
            assert_eq!(stage.num_metatiles, 2);
            assert_eq!(stage.num_col_tiles, 2);
            assert_eq!(stage.to_bytes().unwrap(), raw);

            let (rgba, w, h) = stage
                .decode_metatile_rgba(0)
                .expect("should decode metatile RGBA");
            assert_eq!((w, h), (16, 16));
            // Pixel (0, 0) = color 1 (green)
            assert_eq!(&rgba[0..4], &[0, 255, 0, 255]);

            let mut rom = vec![0xFFu8; 0x1000];
            rom[0x300..0x300 + raw.len()].copy_from_slice(&raw);
            let hits = scan_dimps_stage_maps(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].format_id, FORMAT_ID_DIMPS_STAGE_MAP);
            assert_eq!(hits[0].offset, 0x300);
            assert_eq!(hits[0].size, raw.len());
            assert!(validate_stage_map_in_rom(&rom, 0x300, raw.len()).is_ok());
        }
    }

    #[test]
    fn rejects_stage_with_out_of_bounds_layout_cell() {
        let mut raw = make_valid_dimps_stage(0x300, 16);
        // Overwrite first FG layout cell with 5 (>= num_metatiles=2 and != 0xFFFF)
        let stage = parse_stage_map(&raw).unwrap();
        let fg_off = (stage.triad.layer0.layout_ptr - stage.triad.layer0.pal_ptr) as usize;
        raw[fg_off..fg_off + 2].copy_from_slice(&5u16.to_le_bytes());
        assert!(parse_stage_map(&raw).is_err());

        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x300..0x300 + raw.len()].copy_from_slice(&raw);
        assert!(scan_dimps_stage_maps(&rom).is_empty());
    }
}
