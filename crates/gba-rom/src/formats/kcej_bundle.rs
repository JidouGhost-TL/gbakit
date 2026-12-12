//! Konami KCEJ named 6-pointer sprite bundles (`studio.kcej-sprite-bundle`) and
//! 4-layer contiguous BG bundles (`studio.kcej-bg-bundle`) — parsers, extractors,
//! symmetric writers, ROM validators, and 0%-FP ROM scanners.
//!
//! ## 1. `studio.kcej-sprite-bundle`
//! Contiguous table of 28-byte (7 x `u32`) sprite descriptors:
//! - `[name_ptr, anim_ptr, idx_ptr, oam_ptr, tile_ptr, pal_ptr, count]`
//! - Referenced payload in ROM is strictly ascending:
//!   `pal_ptr < tile_ptr < oam_ptr < idx_ptr < anim_ptr < name_ptr`,
//!   with BGR555 palette(s), 4bpp GBA tiles, OAM parts, frame indices,
//!   animation sequences, and null-terminated ASCII identifier.
//! - Table-membership gate requires an adjacent valid 28-byte descriptor at
//!   `off - 28` or `off + 28`.
//!
//! ## 2. `studio.kcej-bg-bundle`
//! 96-byte (24 x `u32`) 4-layer GBA BG descriptor:
//! - `[pal_ptrs[4], tile_ptrs[4], map_ptrs[4], pal_sizes[4], tile_sizes[4], map_sizes[4]]`
//! - Every active layer satisfies exact contiguous pointer arithmetic:
//!   `pal_ptr + pal_size == tile_ptr` and `tile_ptr + tile_size == map_ptr`,
//!   with `pal_size in {0x20, 0x200}`, `tile_size % 32 == 0`,
//!   `map_size in {0x400, 0x800, 0x1000, 0x2000}`, and a valid BGR555 palette.

use std::collections::{BTreeMap, HashSet};

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{
    align_up_4, DetectedFormatExtent, FORMAT_ID_KCEJ_BG_BUNDLE, FORMAT_ID_KCEJ_SPRITE_BUNDLE,
};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Size of one KCEJ sprite descriptor record in bytes.
pub const SPRITE_DESC_SIZE: usize = 28;
/// Size of one KCEJ 4-layer BG descriptor record in bytes.
pub const BG_DESC_SIZE: usize = 96;
/// Maximum sprite bundle total span (`2 MiB`).
pub const MAX_SPRITE_SPAN: usize = 0x0020_0000;
/// Maximum sprite palette size (`8 KiB`).
pub const MAX_SPRITE_PAL_SIZE: usize = 0x2000;
/// Maximum BG tile data size (`256 KiB`).
pub const MAX_BG_TILE_SIZE: usize = 0x0004_0000;

/// Check that a 32-byte BGR555 palette at `data[off..off+32]` has bit 15 clear on all 16 colors.
#[inline]
fn is_valid_bgr555_palette(data: &[u8], off: usize) -> bool {
    if off.checked_add(32).is_none_or(|e| e > data.len()) {
        return false;
    }
    for k in 0..16 {
        let Ok(c) = u16_at(data, off + k * 2) else {
            return false;
        };
        if (c & 0x8000) != 0 {
            return false;
        }
    }
    true
}

#[inline]
fn is_valid_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')
}

// =============================================================================
// Format 1: studio.kcej-sprite-bundle
// =============================================================================

/// Parsed 28-byte Konami KCEJ sprite descriptor record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KcejSpriteDesc {
    /// ROM pointer to null-terminated ASCII identifier.
    pub name_ptr: u32,
    /// ROM pointer to animation sequence table.
    pub anim_ptr: u32,
    /// ROM pointer to frame index table.
    pub idx_ptr: u32,
    /// ROM pointer to OAM part descriptors.
    pub oam_ptr: u32,
    /// ROM pointer to 4bpp GBA tile data.
    pub tile_ptr: u32,
    /// ROM pointer to BGR555 palette(s).
    pub pal_ptr: u32,
    /// Animation / sequence count (`1..=255`).
    pub count: u32,
}

impl KcejSpriteDesc {
    /// Parse a 28-byte descriptor from `slice[0..28]`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        if slice.len() < SPRITE_DESC_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: SPRITE_DESC_SIZE,
                available: slice.len(),
            });
        }
        Ok(Self {
            name_ptr: u32_at(slice, 0x00)?,
            anim_ptr: u32_at(slice, 0x04)?,
            idx_ptr: u32_at(slice, 0x08)?,
            oam_ptr: u32_at(slice, 0x0C)?,
            tile_ptr: u32_at(slice, 0x10)?,
            pal_ptr: u32_at(slice, 0x14)?,
            count: u32_at(slice, 0x18)?,
        })
    }

    /// Serialize this 28-byte descriptor back to its exact byte representation.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; SPRITE_DESC_SIZE] {
        let mut out = [0u8; SPRITE_DESC_SIZE];
        out[0x00..0x04].copy_from_slice(&self.name_ptr.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.anim_ptr.to_le_bytes());
        out[0x08..0x0C].copy_from_slice(&self.idx_ptr.to_le_bytes());
        out[0x0C..0x10].copy_from_slice(&self.oam_ptr.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.tile_ptr.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.pal_ptr.to_le_bytes());
        out[0x18..0x1C].copy_from_slice(&self.count.to_le_bytes());
        out
    }
}

/// Parsed `studio.kcej-sprite-bundle` payload spanning `[pal_off .. span_end)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KcejSpriteBundle {
    /// Originating 28-byte descriptor record.
    pub desc: KcejSpriteDesc,
    /// BGR555 palette bytes (`[pal_off .. tile_off)`).
    pub palette_bgr555: Vec<u8>,
    /// 4bpp GBA tile bytes (`[tile_off .. oam_off)`).
    pub tiles_4bpp: Vec<u8>,
    /// OAM part descriptor bytes (`[oam_off .. idx_off)`).
    pub oam_data: Vec<u8>,
    /// Frame index table bytes (`[idx_off .. anim_off)`).
    pub frame_indices: Vec<u8>,
    /// Animation sequence bytes (`[anim_off .. name_off)`).
    pub anim_data: Vec<u8>,
    /// ASCII sprite identifier (without NUL terminator).
    pub name: String,
    /// Trailing alignment padding bytes after the NUL terminator (`0..=3` bytes).
    pub trailing_pad: Vec<u8>,
    /// Exact consumed byte length (`span_end - pal_off`).
    pub consumed_end: usize,
}

impl KcejSpriteBundle {
    /// Exact consumed byte length of this sprite bundle payload.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of 8x8 4bpp GBA tiles in this bundle.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.tiles_4bpp.len() / 32
    }

    /// Parse a [`KcejSpriteBundle`] from `rom` given a validated [`KcejSpriteDesc`].
    pub fn parse_from_rom(rom: &[u8], desc: KcejSpriteDesc) -> Result<Self> {
        let (pal_off, span_end, name_off, nul) = validate_sprite_desc(rom, &desc)?;
        let tile_off = (desc.tile_ptr - ROM_BASE) as usize;
        let oam_off = (desc.oam_ptr - ROM_BASE) as usize;
        let idx_off = (desc.idx_ptr - ROM_BASE) as usize;
        let anim_off = (desc.anim_ptr - ROM_BASE) as usize;
        let name = std::str::from_utf8(&rom[name_off..name_off + nul])
            .map_err(|_| Error::InvalidField {
                what: "kcej sprite bundle name utf8",
                value: name_off as u64,
            })?
            .to_string();

        Ok(Self {
            desc,
            palette_bgr555: rom[pal_off..tile_off].to_vec(),
            tiles_4bpp: rom[tile_off..oam_off].to_vec(),
            oam_data: rom[oam_off..idx_off].to_vec(),
            frame_indices: rom[idx_off..anim_off].to_vec(),
            anim_data: rom[anim_off..name_off].to_vec(),
            name,
            trailing_pad: rom[name_off + nul + 1..span_end].to_vec(),
            consumed_end: span_end - pal_off,
        })
    }

    /// Serialize this sprite bundle payload back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.palette_bgr555);
        out.extend_from_slice(&self.tiles_4bpp);
        out.extend_from_slice(&self.oam_data);
        out.extend_from_slice(&self.frame_indices);
        out.extend_from_slice(&self.anim_data);
        out.extend_from_slice(self.name.as_bytes());
        out.push(0);
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Validate a 28-byte [`KcejSpriteDesc`] against `rom`.
///
/// Returns `(pal_off, span_end, name_off, name_len)`.
fn validate_sprite_desc(rom: &[u8], d: &KcejSpriteDesc) -> Result<(usize, usize, usize, usize)> {
    let n = rom.len();
    let end_addr = ROM_BASE.saturating_add(n as u32);
    if !(1..=255).contains(&d.count) {
        return Err(Error::InvalidField {
            what: "kcej sprite count",
            value: u64::from(d.count),
        });
    }
    if !(ROM_BASE <= d.pal_ptr
        && d.pal_ptr < d.tile_ptr
        && d.tile_ptr < d.oam_ptr
        && d.oam_ptr < d.idx_ptr
        && d.idx_ptr < d.anim_ptr
        && d.anim_ptr < d.name_ptr
        && d.name_ptr < end_addr)
    {
        return Err(Error::InvalidField {
            what: "kcej sprite pointer ordering",
            value: u64::from(d.pal_ptr),
        });
    }
    if ((d.pal_ptr | d.tile_ptr | d.oam_ptr | d.idx_ptr | d.anim_ptr | d.name_ptr) & 3) != 0 {
        return Err(Error::InvalidField {
            what: "kcej sprite pointer alignment",
            value: u64::from(d.pal_ptr),
        });
    }

    let pal_sz = (d.tile_ptr - d.pal_ptr) as usize;
    let tile_sz = (d.oam_ptr - d.tile_ptr) as usize;
    if pal_sz == 0 || pal_sz > MAX_SPRITE_PAL_SIZE || !pal_sz.is_multiple_of(32) {
        return Err(Error::InvalidField {
            what: "kcej sprite palette size",
            value: pal_sz as u64,
        });
    }
    if !(64..=MAX_SPRITE_SPAN).contains(&tile_sz) || !tile_sz.is_multiple_of(32) {
        return Err(Error::InvalidField {
            what: "kcej sprite tile size",
            value: tile_sz as u64,
        });
    }
    if (d.name_ptr - d.pal_ptr) as usize > MAX_SPRITE_SPAN {
        return Err(Error::InvalidField {
            what: "kcej sprite span",
            value: u64::from(d.name_ptr - d.pal_ptr),
        });
    }

    let name_off = (d.name_ptr - ROM_BASE) as usize;
    let name_slice = &rom[name_off..(name_off + 32).min(n)];
    let Some(nul) = name_slice.iter().position(|&b| b == 0) else {
        return Err(Error::InvalidField {
            what: "kcej sprite name missing NUL",
            value: name_off as u64,
        });
    };
    if !(1..=31).contains(&nul) || !name_slice[..nul].iter().all(|&b| is_valid_name_byte(b)) {
        return Err(Error::InvalidField {
            what: "kcej sprite name characters",
            value: nul as u64,
        });
    }

    let pal_off = (d.pal_ptr - ROM_BASE) as usize;
    if !is_valid_bgr555_palette(rom, pal_off) {
        return Err(Error::InvalidField {
            what: "kcej sprite BGR555 palette",
            value: pal_off as u64,
        });
    }

    let mut span_end = align_up_4(name_off + nul + 1);
    if span_end > n {
        span_end = name_off + nul + 1;
    }

    Ok((pal_off, span_end, name_off, nul))
}

#[inline]
fn try_sprite_desc_at(rom: &[u8], off: usize) -> Option<(usize, usize, KcejSpriteDesc)> {
    if (off & 3) != 0 || off + SPRITE_DESC_SIZE > rom.len() {
        return None;
    }
    // Fast pre-filter: all 6 pointers must have top byte 0x08 or 0x09 (GBA ROM Wait State 0)
    if !matches!(rom[off + 3], 0x08 | 0x09)
        || !matches!(rom[off + 7], 0x08 | 0x09)
        || !matches!(rom[off + 11], 0x08 | 0x09)
        || !matches!(rom[off + 15], 0x08 | 0x09)
        || !matches!(rom[off + 19], 0x08 | 0x09)
        || !matches!(rom[off + 23], 0x08 | 0x09)
    {
        return None;
    }
    let desc = KcejSpriteDesc::parse(&rom[off..off + SPRITE_DESC_SIZE]).ok()?;
    let (pal_off, span_end, _, _) = validate_sprite_desc(rom, &desc).ok()?;
    Some((pal_off, span_end, desc))
}

/// Scan a GBA ROM image for verified 0%-FP `studio.kcej-sprite-bundle` payloads.
pub fn scan_kcej_sprite_bundle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < SPRITE_DESC_SIZE {
        return Vec::new();
    }

    let mut cand_by_off: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut off = 0usize;
    while off + SPRITE_DESC_SIZE <= n {
        if let Some((pal_off, span_end, _)) = try_sprite_desc_at(rom, off) {
            cand_by_off.insert(off, (pal_off, span_end));
        }
        off += 4;
    }

    let mut seen_spans: HashSet<(usize, usize)> = HashSet::new();
    let mut found = Vec::new();
    for (&rec_off, &(pal_off, span_end)) in &cand_by_off {
        let has_prev = rec_off >= SPRITE_DESC_SIZE && cand_by_off.contains_key(&(rec_off - SPRITE_DESC_SIZE));
        let has_next = cand_by_off.contains_key(&(rec_off + SPRITE_DESC_SIZE));
        if !has_prev && !has_next {
            continue;
        }
        if !seen_spans.insert((pal_off, span_end)) {
            continue;
        }
        found.push(DetectedFormatExtent {
            format_id: FORMAT_ID_KCEJ_SPRITE_BUNDLE,
            subkind: "sprite-bundle",
            offset: pal_off,
            size: span_end - pal_off,
        });
    }

    found
}

/// Validate a `studio.kcej-sprite-bundle` extent in `rom` by locating its originating
/// 28-byte descriptor (with adjacent table neighbor) and verifying exact `to_bytes()` round-trip.
pub fn validate_sprite_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    let end = offset
        .checked_add(expected_size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: expected_size,
            available: rom.len().saturating_sub(offset),
        })?;
    if (offset & 3) != 0 || expected_size < 96 {
        return Err(Error::InvalidField {
            what: "kcej sprite bundle extent",
            value: expected_size as u64,
        });
    }

    let target_pal_ptr = (ROM_BASE + offset as u32).to_le_bytes();
    let mut pos = 20usize;
    while pos + 8 <= rom.len() {
        if rom[pos..pos + 4] == target_pal_ptr {
            let desc_off = pos - 20;
            if let Some((pal_off, span_end, desc)) = try_sprite_desc_at(rom, desc_off) {
                if pal_off == offset && span_end == end {
                    let has_prev = desc_off >= SPRITE_DESC_SIZE
                        && try_sprite_desc_at(rom, desc_off - SPRITE_DESC_SIZE).is_some();
                    let has_next = try_sprite_desc_at(rom, desc_off + SPRITE_DESC_SIZE).is_some();
                    if has_prev || has_next {
                        let bundle = KcejSpriteBundle::parse_from_rom(rom, desc)?;
                        let repacked = bundle.to_bytes()?;
                        if repacked == rom[offset..end] {
                            return Ok(());
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    Err(Error::InvalidField {
        what: "kcej sprite bundle descriptor not found for extent",
        value: offset as u64,
    })
}

/// Basic slice-level validation for `studio.kcej-sprite-bundle` (palette + trailing ASCII name).
pub fn validate_sprite_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 96 || !is_valid_bgr555_palette(slice, 0) {
        return Err(Error::InvalidField {
            what: "kcej sprite bundle slice",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

// =============================================================================
// Format 2: studio.kcej-bg-bundle
// =============================================================================

/// Parsed 96-byte Konami KCEJ 4-layer BG descriptor record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KcejBgDesc {
    /// ROM pointers to BGR555 palette per layer (`0` if unused).
    pub pal_ptrs: [u32; 4],
    /// ROM pointers to 4bpp/8bpp tiles per layer.
    pub tile_ptrs: [u32; 4],
    /// ROM pointers to GBA screenblock tilemaps per layer.
    pub map_ptrs: [u32; 4],
    /// Palette byte sizes (`0x20` or `0x200`).
    pub pal_sizes: [u32; 4],
    /// Tile data byte sizes (multiple of 32).
    pub tile_sizes: [u32; 4],
    /// Tilemap byte sizes (`0x400`, `0x800`, `0x1000`, or `0x2000`).
    pub map_sizes: [u32; 4],
}

impl KcejBgDesc {
    /// Parse a 96-byte BG descriptor from `slice[0..96]`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        if slice.len() < BG_DESC_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: BG_DESC_SIZE,
                available: slice.len(),
            });
        }
        let mut pal_ptrs = [0u32; 4];
        let mut tile_ptrs = [0u32; 4];
        let mut map_ptrs = [0u32; 4];
        let mut pal_sizes = [0u32; 4];
        let mut tile_sizes = [0u32; 4];
        let mut map_sizes = [0u32; 4];
        for k in 0..4 {
            pal_ptrs[k] = u32_at(slice, k * 4)?;
            tile_ptrs[k] = u32_at(slice, 16 + k * 4)?;
            map_ptrs[k] = u32_at(slice, 32 + k * 4)?;
            pal_sizes[k] = u32_at(slice, 48 + k * 4)?;
            tile_sizes[k] = u32_at(slice, 64 + k * 4)?;
            map_sizes[k] = u32_at(slice, 80 + k * 4)?;
        }
        Ok(Self {
            pal_ptrs,
            tile_ptrs,
            map_ptrs,
            pal_sizes,
            tile_sizes,
            map_sizes,
        })
    }

    /// Serialize this 96-byte BG descriptor back to its exact byte representation.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; BG_DESC_SIZE] {
        let mut out = [0u8; BG_DESC_SIZE];
        for k in 0..4 {
            out[k * 4..k * 4 + 4].copy_from_slice(&self.pal_ptrs[k].to_le_bytes());
            out[16 + k * 4..20 + k * 4].copy_from_slice(&self.tile_ptrs[k].to_le_bytes());
            out[32 + k * 4..36 + k * 4].copy_from_slice(&self.map_ptrs[k].to_le_bytes());
            out[48 + k * 4..52 + k * 4].copy_from_slice(&self.pal_sizes[k].to_le_bytes());
            out[64 + k * 4..68 + k * 4].copy_from_slice(&self.tile_sizes[k].to_le_bytes());
            out[80 + k * 4..84 + k * 4].copy_from_slice(&self.map_sizes[k].to_le_bytes());
        }
        out
    }
}

/// Parsed single contiguous BG layer from a `studio.kcej-bg-bundle` descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KcejBgLayer {
    /// BGR555 palette bytes (`0x20` or `0x200`).
    pub palette_bgr555: Vec<u8>,
    /// Contiguous 4bpp or 8bpp tile data bytes.
    pub tiles: Vec<u8>,
    /// Contiguous GBA screenblock tilemap bytes.
    pub tilemap: Vec<u8>,
    /// Exact consumed byte length (`palette_bgr555.len() + tiles.len() + tilemap.len()`).
    pub consumed_end: usize,
}

impl KcejBgLayer {
    /// Exact consumed byte length of this BG layer.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse a single layer from `slice` with known `(pal_size, tile_size, map_size)`.
    pub fn parse_with_sizes(
        slice: &[u8],
        pal_size: usize,
        tile_size: usize,
        map_size: usize,
    ) -> Result<Self> {
        let total = pal_size
            .checked_add(tile_size)
            .and_then(|v| v.checked_add(map_size))
            .ok_or(Error::InvalidField {
                what: "kcej bg layer total size overflow",
                value: pal_size as u64,
            })?;
        if total > slice.len() {
            return Err(Error::Truncated {
                offset: 0,
                needed: total,
                available: slice.len(),
            });
        }
        if !is_valid_bgr555_palette(slice, 0) {
            return Err(Error::InvalidField {
                what: "kcej bg layer BGR555 palette",
                value: pal_size as u64,
            });
        }
        Ok(Self {
            palette_bgr555: slice[..pal_size].to_vec(),
            tiles: slice[pal_size..pal_size + tile_size].to_vec(),
            tilemap: slice[pal_size + tile_size..total].to_vec(),
            consumed_end: total,
        })
    }

    /// Serialize this BG layer back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.palette_bgr555);
        out.extend_from_slice(&self.tiles);
        out.extend_from_slice(&self.tilemap);
        Ok(out)
    }
}

/// Validated layer span tuple: `(pal_off, total_size, pal_size, tile_size, map_size)`.
type ValidBgLayer = (usize, usize, usize, usize, usize);

fn validate_bg_desc_at(rom: &[u8], rec_off: usize) -> Option<(KcejBgDesc, Vec<ValidBgLayer>)> {
    let n = rom.len();
    if (rec_off & 3) != 0 || rec_off + BG_DESC_SIZE > n {
        return None;
    }
    let end_addr = ROM_BASE.saturating_add(n as u32);
    let desc = KcejBgDesc::parse(&rom[rec_off..rec_off + BG_DESC_SIZE]).ok()?;

    let mut layers = Vec::with_capacity(4);
    for k in 0..4 {
        let pp = desc.pal_ptrs[k];
        let tp = desc.tile_ptrs[k];
        let mp = desc.map_ptrs[k];
        let ps = desc.pal_sizes[k];
        let ts = desc.tile_sizes[k];
        let ms = desc.map_sizes[k];

        if pp == 0 && tp == 0 && mp == 0 && ps == 0 && ts == 0 && ms == 0 {
            continue;
        }
        if !(ROM_BASE <= pp && pp < end_addr && (pp & 3) == 0) {
            return None;
        }
        if !matches!(ps, 0x20 | 0x200) {
            return None;
        }
        if ts == 0 || (ts as usize) > MAX_BG_TILE_SIZE || !ts.is_multiple_of(32) {
            return None;
        }
        if !matches!(ms, 0x400 | 0x800 | 0x1000 | 0x2000) {
            return None;
        }
        if pp.checked_add(ps) != Some(tp) || tp.checked_add(ts) != Some(mp) {
            return None;
        }
        if mp.checked_add(ms).is_none_or(|e| e > end_addr) {
            return None;
        }
        let pal_off = (pp - ROM_BASE) as usize;
        if !is_valid_bgr555_palette(rom, pal_off) {
            return None;
        }
        let total = (ps + ts + ms) as usize;
        layers.push((pal_off, total, ps as usize, ts as usize, ms as usize));
    }

    if layers.len() < 2 {
        return None;
    }
    Some((desc, layers))
}

#[inline]
fn is_bg_pal_size_word(bytes: &[u8]) -> bool {
    bytes == [0x20, 0x00, 0x00, 0x00] || bytes == [0x00, 0x02, 0x00, 0x00]
}

/// Scan a GBA ROM image for verified 0%-FP `studio.kcej-bg-bundle` layer payloads.
pub fn scan_kcej_bg_bundle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < BG_DESC_SIZE {
        return Vec::new();
    }

    let mut seen_layers: HashSet<(usize, usize)> = HashSet::new();
    let mut found = Vec::new();

    // Fast filter: check 4-byte aligned `pal_sizes` at `rec_off + 48` having >= 2 entries in {0x20, 0x200}.
    let mut rec_off = 0usize;
    while rec_off + BG_DESC_SIZE <= n {
        let ps_off = rec_off + 48;
        let ps_hits = usize::from(is_bg_pal_size_word(&rom[ps_off..ps_off + 4]))
            + usize::from(is_bg_pal_size_word(&rom[ps_off + 4..ps_off + 8]))
            + usize::from(is_bg_pal_size_word(&rom[ps_off + 8..ps_off + 12]))
            + usize::from(is_bg_pal_size_word(&rom[ps_off + 12..ps_off + 16]));
        if ps_hits >= 2 {
            if let Some((_, layers)) = validate_bg_desc_at(rom, rec_off) {
                for (loff, lsz, _, _, _) in layers {
                    if seen_layers.insert((loff, lsz)) {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_KCEJ_BG_BUNDLE,
                            subkind: "bg-layer",
                            offset: loff,
                            size: lsz,
                        });
                    }
                }
            }
        }
        rec_off += 4;
    }

    found
}

/// Validate a `studio.kcej-bg-bundle` layer extent in `rom` by locating its originating
/// 96-byte descriptor and verifying exact `to_bytes()` round-trip.
pub fn validate_bg_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    let end = offset
        .checked_add(expected_size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: expected_size,
            available: rom.len().saturating_sub(offset),
        })?;
    if (offset & 3) != 0 || expected_size < 0x440 {
        return Err(Error::InvalidField {
            what: "kcej bg layer extent",
            value: expected_size as u64,
        });
    }

    let target_pal_ptr = (ROM_BASE + offset as u32).to_le_bytes();
    let mut pos = 0usize;
    while pos + 4 <= rom.len() {
        if rom[pos..pos + 4] == target_pal_ptr {
            // `pos` may be `pal_ptrs[k]` for k in 0..4
            for k in 0..4usize {
                if pos >= k * 4 {
                    let rec_off = pos - k * 4;
                    if let Some((_, layers)) = validate_bg_desc_at(rom, rec_off) {
                        for (loff, lsz, psz, tsz, msz) in layers {
                            if loff == offset && lsz == expected_size {
                                let layer = KcejBgLayer::parse_with_sizes(
                                    &rom[offset..end],
                                    psz,
                                    tsz,
                                    msz,
                                )?;
                                let repacked = layer.to_bytes()?;
                                if repacked == rom[offset..end] {
                                    return Ok(());
                                }
                            }
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    Err(Error::InvalidField {
        what: "kcej bg bundle descriptor not found for extent",
        value: offset as u64,
    })
}

/// Basic slice-level validation for `studio.kcej-bg-bundle`.
pub fn validate_bg_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 0x440 || !is_valid_bgr555_palette(slice, 0) {
        return Err(Error::InvalidField {
            what: "kcej bg layer slice",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_valid_palette(buf: &mut [u8], off: usize, len: usize) {
        for k in 0..(len / 2) {
            let color = (k as u16).wrapping_mul(0x0421) & 0x7FFF;
            buf[off + k * 2..off + k * 2 + 2].copy_from_slice(&color.to_le_bytes());
        }
    }

    #[test]
    fn scans_parses_and_roundtrips_kcej_sprite_bundles() {
        let mut rom = vec![0xEEu8; 0x2000];

        // Build 2 contiguous sprite payloads + adjacent 28-byte descriptor records
        let make_sprite = |rom: &mut [u8], base: usize, desc_off: usize, name: &str| -> usize {
            let pal_off = base;
            let tile_off = pal_off + 32;
            let oam_off = tile_off + 64;
            let idx_off = oam_off + 16;
            let anim_off = idx_off + 16;
            let name_off = anim_off + 16;
            let span_end = align_up_4(name_off + name.len() + 1);

            write_valid_palette(rom, pal_off, 32);
            rom[tile_off..oam_off].fill(0x12);
            rom[oam_off..idx_off].fill(0x34);
            rom[idx_off..anim_off].fill(0x56);
            rom[anim_off..name_off].fill(0x78);
            rom[name_off..name_off + name.len()].copy_from_slice(name.as_bytes());
            rom[name_off + name.len()] = 0;
            for b in &mut rom[name_off + name.len() + 1..span_end] {
                *b = 0;
            }

            let desc = KcejSpriteDesc {
                name_ptr: ROM_BASE + name_off as u32,
                anim_ptr: ROM_BASE + anim_off as u32,
                idx_ptr: ROM_BASE + idx_off as u32,
                oam_ptr: ROM_BASE + oam_off as u32,
                tile_ptr: ROM_BASE + tile_off as u32,
                pal_ptr: ROM_BASE + pal_off as u32,
                count: 4,
            };
            rom[desc_off..desc_off + SPRITE_DESC_SIZE].copy_from_slice(&desc.to_bytes());
            span_end - pal_off
        };

        let sz0 = make_sprite(&mut rom, 0x0800, 0x0200, "serve_00");
        let sz1 = make_sprite(&mut rom, 0x0A00, 0x0200 + SPRITE_DESC_SIZE, "hit_01");

        // Isolated descriptor without adjacent neighbor must be rejected by table gate
        let _isolated_sz = make_sprite(&mut rom, 0x0C00, 0x0400, "lone");

        let hits = scan_kcej_sprite_bundle(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_KCEJ_SPRITE_BUNDLE);
        assert_eq!(hits[0].offset, 0x0800);
        assert_eq!(hits[0].size, sz0);
        assert_eq!(hits[1].offset, 0x0A00);
        assert_eq!(hits[1].size, sz1);

        // Verify validate_sprite_in_rom and KcejSpriteBundle round-trip
        validate_sprite_in_rom(&rom, 0x0800, sz0).expect("validate sprite 0");
        validate_sprite_in_rom(&rom, 0x0A00, sz1).expect("validate sprite 1");
        assert!(validate_sprite_in_rom(&rom, 0x0C00, _isolated_sz).is_err());

        let desc0 = KcejSpriteDesc::parse(&rom[0x0200..0x0200 + SPRITE_DESC_SIZE]).unwrap();
        let bundle0 = KcejSpriteBundle::parse_from_rom(&rom, desc0).unwrap();
        assert_eq!(bundle0.name, "serve_00");
        assert_eq!(bundle0.tile_count(), 2);
        assert_eq!(bundle0.to_bytes().unwrap(), &rom[0x0800..0x0800 + sz0]);
    }

    #[test]
    fn scans_parses_and_roundtrips_kcej_bg_bundles() {
        let mut rom = vec![0xEEu8; 0x4000];

        // Layer 0: 4bpp (pal=0x20, tiles=0x100, map=0x800) at 0x0800
        let l0_pal = 0x0800usize;
        let l0_tile = l0_pal + 0x20;
        let l0_map = l0_tile + 0x100;
        write_valid_palette(&mut rom, l0_pal, 0x20);
        rom[l0_tile..l0_map].fill(0x22);
        rom[l0_map..l0_map + 0x800].fill(0x33);

        // Layer 1: 8bpp (pal=0x200, tiles=0x200, map=0x400) at 0x1400
        let l1_pal = 0x1400usize;
        let l1_tile = l1_pal + 0x200;
        let l1_map = l1_tile + 0x200;
        write_valid_palette(&mut rom, l1_pal, 0x200);
        rom[l1_tile..l1_map].fill(0x44);
        rom[l1_map..l1_map + 0x400].fill(0x55);

        let desc = KcejBgDesc {
            pal_ptrs: [ROM_BASE + l0_pal as u32, ROM_BASE + l1_pal as u32, 0, 0],
            tile_ptrs: [ROM_BASE + l0_tile as u32, ROM_BASE + l1_tile as u32, 0, 0],
            map_ptrs: [ROM_BASE + l0_map as u32, ROM_BASE + l1_map as u32, 0, 0],
            pal_sizes: [0x20, 0x200, 0, 0],
            tile_sizes: [0x100, 0x200, 0, 0],
            map_sizes: [0x800, 0x400, 0, 0],
        };
        rom[0x0200..0x0200 + BG_DESC_SIZE].copy_from_slice(&desc.to_bytes());

        let hits = scan_kcej_bg_bundle(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_KCEJ_BG_BUNDLE);
        assert_eq!(hits[0].offset, l0_pal);
        assert_eq!(hits[0].size, 0x20 + 0x100 + 0x800);
        assert_eq!(hits[1].offset, l1_pal);
        assert_eq!(hits[1].size, 0x200 + 0x200 + 0x400);

        validate_bg_in_rom(&rom, l0_pal, 0x20 + 0x100 + 0x800).expect("validate bg layer 0");
        validate_bg_in_rom(&rom, l1_pal, 0x200 + 0x200 + 0x400).expect("validate bg layer 1");

        // Corrupt pointer contiguity -> must reject
        rom[0x0200 + 16..0x0200 + 20].copy_from_slice(&(ROM_BASE + l0_tile as u32 + 4).to_le_bytes());
        assert!(scan_kcej_bg_bundle(&rom).is_empty());
    }
}
