//! Climax Hot Wheels contiguous GFX bundles (`studio.climax-gfx-bundle`).
//!
//! ## Binary Layout
//! Each bundle consists of a contiguous ROM block `[ptr_pal .. desc_off + 48)` plus a
//! companion frame-pointer table `[ptr_meta .. ptr_meta + frame_count * 4)`:
//! - `[ptr_pal   .. ptr_tiles )`: BGR555 palette (`pal_size` in `0x20..=0x200`, multiple of 32)
//! - `[ptr_tiles .. tiles_end )`: 4bpp or 8bpp 8x8 GBA tiles (`tiles_size` in `32..=0x200000`, multiple of 32)
//! - `[tiles_end .. desc_off  )`: 16-bit GBA screenblock tilemap frames (`<= 0x20000` bytes)
//! - `[desc_off  .. desc_off+48)`: 48-byte [`ClimaxGfxDesc`]
//! - `[ptr_meta  .. ptr_meta + frame_count * 4)`: `u32[frame_count]` ROM pointers strictly into `[tiles_end, desc_off)`

use std::collections::HashSet;

use formatkit_core::{u16_at, u32_at, Error, Result};
use formatkit_pixel::{Alpha555Policy, Pixel16Format};

use super::{DetectedFormatExtent, FORMAT_ID_CLIMAX_GFX_BUNDLE};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Size of the trailing 48-byte Climax GFX descriptor struct.
pub const CLIMAX_GFX_DESC_SIZE: usize = 48;
/// Required `entry_stride` magic field at descriptor offset `+0x10`.
pub const CLIMAX_GFX_ENTRY_STRIDE: u32 = 0x0000_0020;
/// Minimum palette byte length (`16` BGR555 colors).
pub const MIN_PAL_SIZE: usize = 0x20;
/// Maximum palette byte length (`256` BGR555 colors).
pub const MAX_PAL_SIZE: usize = 0x200;
/// Maximum tileset byte length (`2 MiB`).
pub const MAX_TILES_SIZE: usize = 0x0020_0000;
/// Maximum tilemap region byte length (`128 KiB`).
pub const MAX_MAP_SIZE: usize = 0x0002_0000;
/// Maximum number of frames per bundle.
pub const MAX_FRAME_COUNT: u16 = 4096;

#[inline]
fn rgb555_to_rgba(c: u16, transparent: bool) -> [u8; 4] {
    if transparent {
        return [0, 0, 0, 0];
    }
    Pixel16Format::Bgr555(Alpha555Policy::Opaque).decode(c)
}

/// Parsed 48-byte trailing Climax GFX bundle descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClimaxGfxDesc {
    /// ROM pointer (`0x08xxxxxx`, 4-byte aligned) to BGR555 palette.
    pub ptr_pal: u32,
    /// Palette byte length (`0x20..=0x200`, multiple of 32).
    pub pal_size: u32,
    /// ROM pointer to 4bpp/8bpp tiles (must equal `ptr_pal + pal_size`).
    pub ptr_tiles: u32,
    /// Tileset byte length (`32..=0x200000`, multiple of 32).
    pub tiles_size: u32,
    /// Fixed stride field (must equal `0x20`).
    pub entry_stride: u32,
    /// ROM pointer (`0x08xxxxxx`, 4-byte aligned) to `u32[frame_count]` frame pointer table.
    pub ptr_meta: u32,
    /// Bits per pixel (`4` or `8`).
    pub bpp: u8,
    /// Padding byte (must be `0`).
    pub pad: u8,
    /// Width in 8x8 tiles (`> 0`).
    pub w_tiles: u8,
    /// Height in 8x8 tiles (`> 0`).
    pub h_tiles: u8,
    /// Number of animation/tilemap frames (`1..=4096`).
    pub frame_count: u16,
    /// Display/OAM flags.
    pub flags: u16,
    /// Trailing 16 reserved/metadata bytes (`+0x20..+0x30`).
    pub reserved: [u8; 16],
}

impl ClimaxGfxDesc {
    /// Parse a 48-byte descriptor at `slice[off..off + 48]`.
    pub fn parse_at(slice: &[u8], off: usize) -> Result<Self> {
        if off.checked_add(CLIMAX_GFX_DESC_SIZE).is_none_or(|e| e > slice.len()) {
            return Err(Error::Truncated {
                offset: off,
                needed: CLIMAX_GFX_DESC_SIZE,
                available: slice.len().saturating_sub(off),
            });
        }
        let mut reserved = [0u8; 16];
        reserved.copy_from_slice(&slice[off + 0x20..off + 0x30]);
        Ok(Self {
            ptr_pal: u32_at(slice, off)?,
            pal_size: u32_at(slice, off + 0x04)?,
            ptr_tiles: u32_at(slice, off + 0x08)?,
            tiles_size: u32_at(slice, off + 0x0C)?,
            entry_stride: u32_at(slice, off + 0x10)?,
            ptr_meta: u32_at(slice, off + 0x14)?,
            bpp: slice[off + 0x18],
            pad: slice[off + 0x19],
            w_tiles: slice[off + 0x1A],
            h_tiles: slice[off + 0x1B],
            frame_count: u16_at(slice, off + 0x1C)?,
            flags: u16_at(slice, off + 0x1E)?,
            reserved,
        })
    }

    /// Serialize this 48-byte descriptor back to its exact byte representation.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; CLIMAX_GFX_DESC_SIZE] {
        let mut out = [0u8; CLIMAX_GFX_DESC_SIZE];
        out[0x00..0x04].copy_from_slice(&self.ptr_pal.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.pal_size.to_le_bytes());
        out[0x08..0x0C].copy_from_slice(&self.ptr_tiles.to_le_bytes());
        out[0x0C..0x10].copy_from_slice(&self.tiles_size.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.entry_stride.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.ptr_meta.to_le_bytes());
        out[0x18] = self.bpp;
        out[0x19] = self.pad;
        out[0x1A] = self.w_tiles;
        out[0x1B] = self.h_tiles;
        out[0x1C..0x1E].copy_from_slice(&self.frame_count.to_le_bytes());
        out[0x1E..0x20].copy_from_slice(&self.flags.to_le_bytes());
        out[0x20..0x30].copy_from_slice(&self.reserved);
        out
    }

    /// Validate self-contained descriptor header fields (without ROM bounds).
    fn validate_fields(&self) -> bool {
        let pal_sz = self.pal_size as usize;
        let til_sz = self.tiles_size as usize;
        self.entry_stride == CLIMAX_GFX_ENTRY_STRIDE
            && self.ptr_pal >= ROM_BASE
            && (self.ptr_pal & 3) == 0
            && (MIN_PAL_SIZE..=MAX_PAL_SIZE).contains(&pal_sz)
            && (pal_sz & 0x1F) == 0
            && self.ptr_pal.checked_add(self.pal_size) == Some(self.ptr_tiles)
            && (32..=MAX_TILES_SIZE).contains(&til_sz)
            && (til_sz & 0x1F) == 0
            && self.ptr_meta >= ROM_BASE
            && (self.ptr_meta & 3) == 0
            && matches!(self.bpp, 4 | 8)
            && self.pad == 0
            && self.w_tiles > 0
            && self.h_tiles > 0
            && (1..=MAX_FRAME_COUNT).contains(&self.frame_count)
    }
}

/// Parsed companion frame-pointer table `[ptr_meta .. ptr_meta + frame_count * 4)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClimaxGfxFrameTable {
    /// ROM pointers (`0x08xxxxxx`) to each frame's 16-bit GBA screenblock tilemap.
    pub frame_ptrs: Vec<u32>,
    /// Exact consumed byte length (`frame_ptrs.len() * 4`).
    pub consumed_end: usize,
}

impl ClimaxGfxFrameTable {
    /// Exact consumed byte length of this frame pointer table.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse a companion frame pointer table from `slice`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        if slice.len() < 4 || (slice.len() & 3) != 0 {
            return Err(Error::InvalidField {
                what: "climax_gfx_frame_table_len",
                value: slice.len() as u64,
            });
        }
        let count = slice.len() / 4;
        if count > MAX_FRAME_COUNT as usize {
            return Err(Error::InvalidField {
                what: "climax_gfx_frame_count",
                value: count as u64,
            });
        }
        let mut frame_ptrs = Vec::with_capacity(count);
        for i in 0..count {
            let ptr = u32_at(slice, i * 4)?;
            if ptr < ROM_BASE {
                return Err(Error::InvalidField {
                    what: "climax_gfx_frame_ptr",
                    value: u64::from(ptr),
                });
            }
            frame_ptrs.push(ptr);
        }
        Ok(Self {
            frame_ptrs,
            consumed_end: slice.len(),
        })
    }

    /// Serialize this frame pointer table back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.frame_ptrs.len() * 4);
        for &ptr in &self.frame_ptrs {
            out.extend_from_slice(&ptr.to_le_bytes());
        }
        Ok(out)
    }
}

/// Parsed `studio.climax-gfx-bundle` contiguous graphics bundle `[ptr_pal .. desc_off + 48)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClimaxGfxBundle {
    /// Trailing 48-byte descriptor.
    pub desc: ClimaxGfxDesc,
    /// BGR555 palette bytes (`pal_size` bytes).
    pub palette_bgr555: Vec<u8>,
    /// 4bpp or 8bpp 8x8 GBA tile bytes (`tiles_size` bytes).
    pub tiles: Vec<u8>,
    /// Raw 16-bit GBA screenblock tilemap frame region (`[tiles_end .. desc_off)`).
    pub tilemaps: Vec<u8>,
    /// Exact consumed byte length of the contiguous bundle (including trailing 48-byte descriptor).
    pub consumed_end: usize,
}

impl ClimaxGfxBundle {
    /// Exact consumed byte length of this contiguous bundle.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this bundle back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.palette_bgr555);
        out.extend_from_slice(&self.tiles);
        out.extend_from_slice(&self.tilemaps);
        out.extend_from_slice(&self.desc.to_bytes());
        Ok(out)
    }

    /// Render frame `frame_idx` (using `frame_ptrs` from the companion [`ClimaxGfxFrameTable`])
    /// to an RGBA8888 pixel buffer `(rgba_bytes, width_px, height_px)`.
    pub fn decode_frame_rgba(
        &self,
        frame_ptrs: &[u32],
        frame_idx: usize,
    ) -> Result<(Vec<u8>, usize, usize)> {
        if frame_ptrs.is_empty() {
            return Err(Error::InvalidField {
                what: "climax_gfx_empty_frame_ptrs",
                value: 0,
            });
        }
        let f_ptr = frame_ptrs[frame_idx.min(frame_ptrs.len() - 1)];
        let tiles_end_addr = self
            .desc
            .ptr_tiles
            .checked_add(self.desc.tiles_size)
            .ok_or(Error::InvalidField {
                what: "climax_gfx_tiles_end_overflow",
                value: u64::from(self.desc.ptr_tiles),
            })?;
        if f_ptr < tiles_end_addr {
            return Err(Error::InvalidField {
                what: "climax_gfx_frame_ptr_before_tilemaps",
                value: u64::from(f_ptr),
            });
        }
        let map_rel = (f_ptr - tiles_end_addr) as usize;

        let pal_count = self.palette_bgr555.len() / 2;
        let mut pal = Vec::with_capacity(pal_count);
        for i in 0..pal_count {
            let c = u16_at(&self.palette_bgr555, i * 2)?;
            pal.push(rgb555_to_rgba(c, i % 16 == 0));
        }

        let tile_sz = if self.desc.bpp == 4 { 32 } else { 64 };
        let num_tiles = self.tiles.len() / tile_sz;
        let wt = self.desc.w_tiles as usize;
        let ht = self.desc.h_tiles as usize;
        let w_px = wt * 8;
        let h_px = ht * 8;
        let mut rgba = vec![0u8; w_px * h_px * 4];

        for ty in 0..ht {
            for tx in 0..wt {
                let m_off = map_rel + (ty * wt + tx) * 2;
                if m_off + 2 > self.tilemaps.len() {
                    continue;
                }
                let entry = u16_at(&self.tilemaps, m_off)?;
                let tidx = (entry & 0x03FF) as usize;
                let hflip = (entry & 0x0400) != 0;
                let vflip = (entry & 0x0800) != 0;
                let pbank = ((entry >> 12) & 0x0F) as usize;
                if tidx >= num_tiles {
                    continue;
                }
                let t_off = tidx * tile_sz;
                for py in 0..8 {
                    for px in 0..8 {
                        let ci = if self.desc.bpp == 4 {
                            let byte = self.tiles[t_off + py * 4 + (px / 2)];
                            let nib = if (px & 1) == 0 { byte & 0x0F } else { byte >> 4 };
                            pbank * 16 + (nib as usize)
                        } else {
                            self.tiles[t_off + py * 8 + px] as usize
                        };
                        if ci >= pal.len() {
                            continue;
                        }
                        let dx = if hflip { 7 - px } else { px };
                        let dy = if vflip { 7 - py } else { py };
                        let o4 = ((ty * 8 + dy) * w_px + (tx * 8 + dx)) * 4;
                        rgba[o4..o4 + 4].copy_from_slice(&pal[ci]);
                    }
                }
            }
        }

        Ok((rgba, w_px, h_px))
    }
}

/// Parse a `studio.climax-gfx-bundle` from a self-contained slice `[pal_off .. desc_off + 48)`.
pub fn parse(slice: &[u8]) -> Result<ClimaxGfxBundle> {
    let min_len = MIN_PAL_SIZE + 32 + CLIMAX_GFX_DESC_SIZE;
    if slice.len() < min_len {
        return Err(Error::Truncated {
            offset: 0,
            needed: min_len,
            available: slice.len(),
        });
    }

    let desc_off = slice.len() - CLIMAX_GFX_DESC_SIZE;
    let desc = ClimaxGfxDesc::parse_at(slice, desc_off)?;
    if !desc.validate_fields() {
        return Err(Error::InvalidField {
            what: "climax_gfx_desc",
            value: u64::from(desc.ptr_pal),
        });
    }

    let pal_sz = desc.pal_size as usize;
    let til_sz = desc.tiles_size as usize;
    let tiles_end = pal_sz.checked_add(til_sz).ok_or(Error::InvalidField {
        what: "climax_gfx_tiles_end_overflow",
        value: pal_sz as u64,
    })?;
    if tiles_end > desc_off || desc_off - tiles_end > MAX_MAP_SIZE {
        return Err(Error::InvalidField {
            what: "climax_gfx_map_region_size",
            value: desc_off.saturating_sub(tiles_end) as u64,
        });
    }

    Ok(ClimaxGfxBundle {
        desc,
        palette_bgr555: slice[..pal_sz].to_vec(),
        tiles: slice[pal_sz..tiles_end].to_vec(),
        tilemaps: slice[tiles_end..desc_off].to_vec(),
        consumed_end: slice.len(),
    })
}

/// Validate a 48-byte descriptor at `rom[desc_off..desc_off + 48]`.
///
/// Returns `Some((desc, pal_off, meta_off))` if every invariant (including all frame pointers
/// pointing strictly into `[tiles_end, desc_off)`) holds.
fn validate_desc_in_rom(rom: &[u8], desc_off: usize) -> Option<(ClimaxGfxDesc, usize, usize)> {
    let n = rom.len();
    if (desc_off & 3) != 0 || desc_off + CLIMAX_GFX_DESC_SIZE > n {
        return None;
    }
    let desc = ClimaxGfxDesc::parse_at(rom, desc_off).ok()?;
    if !desc.validate_fields() {
        return None;
    }

    let end_addr = ROM_BASE.saturating_add(n as u32);
    if desc.ptr_pal >= end_addr || desc.ptr_meta >= end_addr {
        return None;
    }
    let pal_off = (desc.ptr_pal - ROM_BASE) as usize;
    let til_off = (desc.ptr_tiles - ROM_BASE) as usize;
    let til_end = til_off.checked_add(desc.tiles_size as usize)?;
    if !(pal_off < desc_off && til_end <= desc_off && (desc_off - til_end) <= MAX_MAP_SIZE) {
        return None;
    }

    let meta_off = (desc.ptr_meta - ROM_BASE) as usize;
    let fc = desc.frame_count as usize;
    let meta_end = meta_off.checked_add(fc * 4)?;
    if meta_end > n {
        return None;
    }

    for i in 0..fc {
        let pt = u32_at(rom, meta_off + i * 4).ok()?;
        if pt < ROM_BASE {
            return None;
        }
        let f_off = (pt - ROM_BASE) as usize;
        if !(til_end <= f_off && f_off < desc_off) {
            return None;
        }
    }

    Some((desc, pal_off, meta_off))
}

fn validate_in_rom_direct(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let end = offset
        .checked_add(size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        })?;
    let slice = &rom[offset..end];

    // Case 1: Contiguous GFX bundle `[pal_off .. desc_off + 48)`.
    if size >= MIN_PAL_SIZE + 32 + CLIMAX_GFX_DESC_SIZE {
        let desc_off = end - CLIMAX_GFX_DESC_SIZE;
        if let Some((_, pal_off, _)) = validate_desc_in_rom(rom, desc_off) {
            if pal_off == offset {
                let bundle = parse(slice)?;
                let repacked = bundle.to_bytes()?;
                if repacked == slice {
                    return Ok(());
                }
                return Err(Error::InvalidField {
                    what: "climax_gfx_bundle_roundtrip_mismatch",
                    value: repacked.len() as u64,
                });
            }
        }
    }

    // Case 2: Companion frame-pointer table `[meta_off .. meta_off + frame_count * 4)`.
    if (offset & 3) == 0 && size >= 4 && (size & 3) == 0 {
        let table = ClimaxGfxFrameTable::parse(slice)?;
        let repacked = table.to_bytes()?;
        if repacked != slice {
            return Err(Error::InvalidField {
                what: "climax_gfx_meta_roundtrip_mismatch",
                value: repacked.len() as u64,
            });
        }
        let target_meta = ROM_BASE + offset as u32;
        let expected_fc = (size / 4) as u16;
        // Locate a referencing descriptor whose `ptr_meta == target_meta`.
        let mut pos = 0x14usize;
        while pos + (CLIMAX_GFX_DESC_SIZE - 0x14) <= rom.len() {
            if u32_at(rom, pos).unwrap_or(0) == target_meta {
                let desc_off = pos - 0x14;
                if let Some((desc, _, _)) = validate_desc_in_rom(rom, desc_off) {
                    if desc.frame_count == expected_fc {
                        return Ok(());
                    }
                }
            }
            pos += 4;
        }
    }

    Err(Error::InvalidField {
        what: "climax_gfx_invalid_extent",
        value: offset as u64,
    })
}

/// Validate a `studio.climax-gfx-bundle` extent (main bundle or companion frame-pointer table)
/// in-place in `rom` at `[offset .. offset + size)` with byte-identical `to_bytes()` round-trip.
pub fn validate_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::InvalidField {
            what: "climax_gfx_validate_in_rom_failed",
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
    // Fallback for bank-switched multi-cart sub-ROMs.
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
        what: "climax_gfx_validate_in_rom_failed",
        value: offset as u64,
    })
}

/// Scan a GBA ROM image for verified 0%-FP `studio.climax-gfx-bundle` extents
/// (both contiguous GFX bundles and their companion frame-pointer tables).
pub fn scan_climax_gfx_bundles(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_PAL_SIZE + 32 + CLIMAX_GFX_DESC_SIZE {
        return Vec::new();
    }

    let mut bundles: Vec<DetectedFormatExtent> = Vec::new();
    let mut meta_candidates: Vec<(usize, usize)> = Vec::new();
    let mut seen_bundles: HashSet<(usize, usize)> = HashSet::new();

    // Anchor on 4-byte-aligned `entry_stride == 0x00000020` at `desc_off + 0x10`.
    let mut idx = 16usize;
    while idx + (CLIMAX_GFX_DESC_SIZE - 16) <= n {
        if u32_at(rom, idx).unwrap_or(0) == CLIMAX_GFX_ENTRY_STRIDE {
            let desc_off = idx - 16;
            if let Some((desc, pal_off, meta_off)) = validate_desc_in_rom(rom, desc_off) {
                let bundle_sz = (desc_off + CLIMAX_GFX_DESC_SIZE) - pal_off;
                if seen_bundles.insert((pal_off, bundle_sz)) {
                    bundles.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_CLIMAX_GFX_BUNDLE,
                        subkind: "climax_gfx_bundle",
                        offset: pal_off,
                        size: bundle_sz,
                    });
                }
                meta_candidates.push((meta_off, (desc.frame_count as usize) * 4));
            }
        }
        idx += 4;
    }

    // Deduplicate main bundles (keep largest on any overlap).
    bundles.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    let mut dedup: Vec<DetectedFormatExtent> = Vec::with_capacity(bundles.len() + meta_candidates.len());
    for hit in bundles {
        if let Some(prev) = dedup.last() {
            if hit.offset < prev.offset + prev.size {
                continue;
            }
        }
        dedup.push(hit);
    }

    // Emit companion frame-pointer tables that do not overlap any main bundle or each other.
    meta_candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut seen_meta: HashSet<(usize, usize)> = HashSet::new();
    let mut meta_extents: Vec<DetectedFormatExtent> = Vec::new();
    for (mo, msz) in meta_candidates {
        if !seen_meta.insert((mo, msz)) {
            continue;
        }
        let me = mo + msz;
        let overlaps_bundle = dedup
            .iter()
            .any(|b| mo < b.offset + b.size && b.offset < me);
        if overlaps_bundle {
            continue;
        }
        if let Some(prev) = meta_extents.last() {
            if mo < prev.offset + prev.size {
                continue;
            }
        }
        meta_extents.push(DetectedFormatExtent {
            format_id: FORMAT_ID_CLIMAX_GFX_BUNDLE,
            subkind: "climax_gfx_meta",
            offset: mo,
            size: msz,
        });
    }

    dedup.extend(meta_extents);
    dedup.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    dedup
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_climax_rom(bpp: u8) -> (Vec<u8>, usize, usize, usize, usize) {
        let mut rom = vec![0xFFu8; 0x2000];
        let pal_off = 0x200usize;
        let pal_size = if bpp == 4 { 0x20usize } else { 0x200usize };
        let tiles_off = pal_off + pal_size;
        let tile_sz = if bpp == 4 { 32usize } else { 64usize };
        let tiles_size = tile_sz * 4;
        let map_off = tiles_off + tiles_size;
        let wt = 2u8;
        let ht = 2u8;
        let frame_bytes = (wt as usize) * (ht as usize) * 2;
        let frame_count = 2u16;
        let desc_off = map_off + frame_bytes * (frame_count as usize);
        let meta_off = 0x1200usize;

        // Palette: color 1 = pure red (0x001F), color 2 = pure green (0x03E0)
        for i in 0..(pal_size / 2) {
            let c: u16 = match i {
                0 => 0x0000,
                1 => 0x001F,
                2 => 0x03E0,
                _ => 0x7FFF,
            };
            rom[pal_off + i * 2..pal_off + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }

        // Tiles: tile 0 filled with index 1, tile 1 filled with index 2
        if bpp == 4 {
            rom[tiles_off..tiles_off + 32].fill(0x11);
            rom[tiles_off + 32..tiles_off + 64].fill(0x22);
        } else {
            rom[tiles_off..tiles_off + 64].fill(1);
            rom[tiles_off + 64..tiles_off + 128].fill(2);
        }

        // Frame 0: tiles [0, 1, 0, 1]; Frame 1: tiles [1, 0, 1, 0] with hflip/vflip
        let f0_entries: [u16; 4] = [0, 1, 0, 1];
        let f1_entries: [u16; 4] = [1 | 0x0400, 0x0800, 1, 0];
        for (i, &e) in f0_entries.iter().enumerate() {
            rom[map_off + i * 2..map_off + i * 2 + 2].copy_from_slice(&e.to_le_bytes());
        }
        for (i, &e) in f1_entries.iter().enumerate() {
            let off = map_off + frame_bytes + i * 2;
            rom[off..off + 2].copy_from_slice(&e.to_le_bytes());
        }

        let desc = ClimaxGfxDesc {
            ptr_pal: ROM_BASE + pal_off as u32,
            pal_size: pal_size as u32,
            ptr_tiles: ROM_BASE + tiles_off as u32,
            tiles_size: tiles_size as u32,
            entry_stride: CLIMAX_GFX_ENTRY_STRIDE,
            ptr_meta: ROM_BASE + meta_off as u32,
            bpp,
            pad: 0,
            w_tiles: wt,
            h_tiles: ht,
            frame_count,
            flags: 0x0001,
            reserved: [0u8; 16],
        };
        rom[desc_off..desc_off + CLIMAX_GFX_DESC_SIZE].copy_from_slice(&desc.to_bytes());

        // Companion frame pointer table
        let f0_ptr = ROM_BASE + map_off as u32;
        let f1_ptr = ROM_BASE + (map_off + frame_bytes) as u32;
        rom[meta_off..meta_off + 4].copy_from_slice(&f0_ptr.to_le_bytes());
        rom[meta_off + 4..meta_off + 8].copy_from_slice(&f1_ptr.to_le_bytes());

        let bundle_size = (desc_off + CLIMAX_GFX_DESC_SIZE) - pal_off;
        (rom, pal_off, bundle_size, meta_off, (frame_count as usize) * 4)
    }

    #[test]
    fn parse_render_roundtrip_and_validate_4bpp_and_8bpp() {
        for bpp in [4u8, 8u8] {
            let (rom, pal_off, bundle_sz, meta_off, meta_sz) = build_synthetic_climax_rom(bpp);
            let bundle_slice = &rom[pal_off..pal_off + bundle_sz];
            let meta_slice = &rom[meta_off..meta_off + meta_sz];

            let bundle = parse(bundle_slice).unwrap();
            assert_eq!(bundle.desc.bpp, bpp);
            assert_eq!(bundle.consumed_end(), bundle_sz);
            assert_eq!(bundle.to_bytes().unwrap(), bundle_slice);

            let table = ClimaxGfxFrameTable::parse(meta_slice).unwrap();
            assert_eq!(table.frame_ptrs.len(), 2);
            assert_eq!(table.to_bytes().unwrap(), meta_slice);

            let (rgba, w, h) = bundle.decode_frame_rgba(&table.frame_ptrs, 0).unwrap();
            assert_eq!((w, h), (16, 16));
            assert_eq!(&rgba[0..4], &[255, 0, 0, 255]); // tile 0 -> color 1 = red
            assert_eq!(&rgba[8 * 4..8 * 4 + 4], &[0, 255, 0, 255]); // tile 1 -> color 2 = green

            assert!(validate_in_rom(&rom, pal_off, bundle_sz).is_ok());
            assert!(validate_in_rom(&rom, meta_off, meta_sz).is_ok());
        }
    }

    #[test]
    fn scanner_finds_bundle_and_meta_and_rejects_bad_ptrs() {
        let (mut rom, pal_off, bundle_sz, meta_off, meta_sz) = build_synthetic_climax_rom(4);
        let hits = scan_climax_gfx_bundles(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_CLIMAX_GFX_BUNDLE);
        assert_eq!(hits[0].subkind, "climax_gfx_bundle");
        assert_eq!(hits[0].offset, pal_off);
        assert_eq!(hits[0].size, bundle_sz);
        assert_eq!(hits[1].subkind, "climax_gfx_meta");
        assert_eq!(hits[1].offset, meta_off);
        assert_eq!(hits[1].size, meta_sz);

        // Corrupt a frame pointer to point outside [tiles_end, desc_off) -> rejected
        rom[meta_off..meta_off + 4].copy_from_slice(&(ROM_BASE + 0x10).to_le_bytes());
        assert!(scan_climax_gfx_bundles(&rom).is_empty());
        assert!(validate_in_rom(&rom, pal_off, bundle_sz).is_err());
    }
}
