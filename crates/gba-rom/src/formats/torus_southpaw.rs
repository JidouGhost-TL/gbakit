//! Torus Games Southpaw 3D Texture/Sprite Mipmap Archive parser, decoder,
//! symmetric writer, and ROM scanner (`studio.torus-southpaw-tex-bank`).
//!
//! Structure:
//! - Contiguous **Descriptor Table** of `N >= 64` little-endian 64-byte (`0x40`)
//!   records (`table_start..table_end`), immediately followed with zero gap by:
//! - **Pixel / Mipmap Pool** (`pixel_base = table_end .. pixel_end`). All mipmap
//!   and column offsets are relative to `pixel_base`.
//! - Three 8bpp pixel encodings:
//!   1. **Column-span RLE sprites** (`(flags & 0x40) != 0` or `index == 0`):
//!      column offset table (`u32[mw]`), with `0` = transparent column,
//!      `0x0A, y_start, y_end, pixels...` = partial-height span, or `mh` raw
//!      8bpp pixels = full-height opaque column.
//!   2. **Column-raw walls** (`mip_offs[0] != 0` and `(flags & 0x40) == 0`):
//!      column offset table (`u32[mw]`) pointing to `mh` raw 8bpp pixels plus
//!      up to 8 wraparound guard bytes.
//!   3. **Uncompressed mipmapped flats/skies** (`mip_offs[0] == 0`, `mip_offs[1] > 0`):
//!      mip levels `1..num_mips` stored as raw `mw * mh` 8bpp pixel blocks.

use std::collections::HashSet;

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK};

/// Byte size of one Southpaw texture/sprite descriptor record (`0x40`).
pub const TORUS_REC_SIZE: usize = 0x40;
/// Minimum number of contiguous 64-byte records in a valid archive.
pub const MIN_RECORDS: usize = 64;
/// Minimum number of non-empty texture/sprite entries.
pub const MIN_NON_EMPTY: usize = 32;
/// Minimum number of aligned `(dim, dim, 8)` seeds required to trigger expansion.
pub const MIN_SEEDS: usize = 16;
/// Maximum width, height, or sprite origin value.
pub const MAX_DIM: u32 = 512;
/// Maximum number of mipmap levels per entry.
pub const MAX_MIPS: u32 = 8;
/// Number of sprite mip-0 entries verified during detection/parsing.
const VERIFY_SPRITE_LIMIT: usize = 50;
/// Default flags for entry 0 (entry 0 is always a sprite with omitted prefix).
const ENTRY0_DEFAULT_FLAGS: u32 = 0x0046;

/// Pixel encoding subtype of a Southpaw archive entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorusSubtype {
    /// Column-span RLE (or full-height opaque column) 8bpp sprite.
    Sprite,
    /// Column-raw 8bpp wall texture with wraparound guard bytes.
    Wall,
    /// Uncompressed 8bpp mipmapped flat/sky texture (mip 0 omitted).
    Flat,
    /// Empty descriptor slot (`height == width == num_mips == 0`).
    Empty,
}

/// Raw 64-byte (`0x40`) descriptor record in a Southpaw texture/sprite archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorusRecord {
    /// Pixel height (rows per column; `0` for empty slot, else `1..=512`).
    pub height: u32,
    /// Pixel width (number of columns; `0` for empty slot, else `1..=512`).
    pub width: u32,
    /// Number of mipmap levels (`0` for empty slot, else `1..=8`).
    pub num_mips: u32,
    /// Sprite X origin (`0..=512`; `0` for walls/flats).
    pub origin_x: u32,
    /// Sprite Y origin (`0..=512`; `0` for walls/flats).
    pub origin_y: u32,
    /// Mipmap offsets relative to `pixel_base` (`0xFFFF_FFFF` for empty slot).
    pub mip_offs: [u32; 8],
    /// 8-byte null-padded ASCII name belonging to entry `i + 1`.
    pub next_name: [u8; 8],
    /// Format/type flags belonging to entry `i + 1`.
    pub next_flags: u32,
}

impl TorusRecord {
    /// Parse one 64-byte descriptor record from `data[off..off + 0x40]`.
    pub fn parse_at(data: &[u8], off: usize) -> Result<Self> {
        let end = off.checked_add(TORUS_REC_SIZE).ok_or(Error::Truncated {
            offset: off,
            needed: TORUS_REC_SIZE,
            available: data.len().saturating_sub(off),
        })?;
        if end > data.len() {
            return Err(Error::Truncated {
                offset: off,
                needed: end,
                available: data.len(),
            });
        }
        let height = u32_at(data, off)?;
        let width = u32_at(data, off + 4)?;
        let num_mips = u32_at(data, off + 8)?;
        let origin_x = u32_at(data, off + 12)?;
        let origin_y = u32_at(data, off + 16)?;
        let mut mip_offs = [0u32; 8];
        for (i, slot) in mip_offs.iter_mut().enumerate() {
            *slot = u32_at(data, off + 20 + i * 4)?;
        }
        let mut next_name = [0u8; 8];
        next_name.copy_from_slice(&data[off + 0x34..off + 0x3C]);
        let next_flags = u32_at(data, off + 0x3C)?;
        Ok(Self {
            height,
            width,
            num_mips,
            origin_x,
            origin_y,
            mip_offs,
            next_name,
            next_flags,
        })
    }

    /// Serialize this 64-byte descriptor record in little-endian wire format.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.num_mips.to_le_bytes());
        out.extend_from_slice(&self.origin_x.to_le_bytes());
        out.extend_from_slice(&self.origin_y.to_le_bytes());
        for &mo in &self.mip_offs {
            out.extend_from_slice(&mo.to_le_bytes());
        }
        out.extend_from_slice(&self.next_name);
        out.extend_from_slice(&self.next_flags.to_le_bytes());
    }

    /// Returns `true` if this record is a valid empty descriptor slot.
    #[must_use]
    pub const fn is_empty_slot(&self) -> bool {
        self.height == 0 && self.width == 0 && self.num_mips == 0 && self.mip_offs[0] == u32::MAX
    }
}

/// Decoded 8bpp row-major mipmap image from a Southpaw archive entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorusDecodedMip {
    /// Decoded mipmap width in pixels.
    pub width: usize,
    /// Decoded mipmap height in pixels.
    pub height: usize,
    /// Pixel encoding subtype.
    pub subtype: TorusSubtype,
    /// Row-major 8bpp palette-indexed pixels (`width * height` bytes).
    pub pixels_8bpp: Vec<u8>,
}

/// Parsed `studio.torus-southpaw-tex-bank` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorusSouthpawBank {
    /// Contiguous 64-byte descriptor records.
    pub records: Vec<TorusRecord>,
    /// Contiguous pixel/mipmap pool immediately following the descriptor table.
    pub pixel_pool: Vec<u8>,
    /// Exact consumed byte length (`records.len() * 0x40 + pixel_pool.len()`).
    pub consumed_end: usize,
}

impl TorusSouthpawBank {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of descriptor entries (including empty slots).
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.records.len()
    }

    /// Name of entry `index` (from `records[index - 1].next_name`, or `"<entry_0>"`).
    #[must_use]
    pub fn entry_name(&self, index: usize) -> String {
        if index == 0 || index >= self.records.len() {
            return "<entry_0>".to_string();
        }
        let raw = &self.records[index - 1].next_name;
        let nul = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[..nul]).into_owned()
    }

    /// Flags word of entry `index` (from `records[index - 1].next_flags`, or `0x0046` for entry 0).
    #[must_use]
    pub fn entry_flags(&self, index: usize) -> u32 {
        if index == 0 || index >= self.records.len() {
            ENTRY0_DEFAULT_FLAGS
        } else {
            self.records[index - 1].next_flags
        }
    }

    /// Classify the encoding subtype of entry `index`.
    #[must_use]
    pub fn entry_subtype(&self, index: usize) -> TorusSubtype {
        let Some(rec) = self.records.get(index) else {
            return TorusSubtype::Empty;
        };
        if rec.width == 0 || rec.height == 0 || rec.num_mips == 0 {
            return TorusSubtype::Empty;
        }
        let fl_lo = self.entry_flags(index) & 0xFF;
        if rec.mip_offs[0] == 0
            && (matches!(fl_lo, 0x00 | 0x09 | 0x18) || (index > 0 && rec.mip_offs[1] > 0))
        {
            TorusSubtype::Flat
        } else if (fl_lo & 0x40) != 0 || index == 0 {
            TorusSubtype::Sprite
        } else {
            TorusSubtype::Wall
        }
    }

    /// Decode entry `index` at mip level `mip` into 8bpp row-major pixels.
    pub fn decode_entry(&self, index: usize, mip: usize) -> Result<Option<TorusDecodedMip>> {
        let Some(rec) = self.records.get(index) else {
            return Ok(None);
        };
        if rec.width == 0 || rec.height == 0 || mip >= rec.num_mips as usize || mip >= MAX_MIPS as usize
        {
            return Ok(None);
        }
        let subtype = self.entry_subtype(index);
        match subtype {
            TorusSubtype::Empty => Ok(None),
            TorusSubtype::Flat => {
                let m = mip.max(1);
                if m >= MAX_MIPS as usize || rec.mip_offs[m] == 0 {
                    return Ok(None);
                }
                let mw = (rec.width as usize >> m).max(1);
                let mh = (rec.height as usize >> m).max(1);
                let Some((pixels_8bpp, _)) =
                    decode_flat_mip(&self.pixel_pool, 0, rec.mip_offs[m] as usize, mw, mh)
                else {
                    return Err(Error::InvalidField {
                        what: "torus southpaw flat mipmap out of bounds",
                        value: rec.mip_offs[m] as u64,
                    });
                };
                Ok(Some(TorusDecodedMip {
                    width: mw,
                    height: mh,
                    subtype,
                    pixels_8bpp,
                }))
            }
            TorusSubtype::Sprite => {
                let mo = rec.mip_offs[mip];
                if mo == u32::MAX {
                    return Ok(None);
                }
                let mw = (rec.width as usize >> mip).max(1);
                let mh = (rec.height as usize >> mip).max(1);
                let Some((pixels_8bpp, _)) =
                    decode_sprite_mip(&self.pixel_pool, 0, mo as usize, mw, mh)
                else {
                    return Err(Error::InvalidField {
                        what: "torus southpaw sprite mipmap decode failed",
                        value: mo as u64,
                    });
                };
                Ok(Some(TorusDecodedMip {
                    width: mw,
                    height: mh,
                    subtype,
                    pixels_8bpp,
                }))
            }
            TorusSubtype::Wall => {
                let mo = rec.mip_offs[mip];
                if mo == u32::MAX {
                    return Ok(None);
                }
                let mw = (rec.width as usize >> mip).max(1);
                let mh = (rec.height as usize >> mip).max(1);
                let Some((pixels_8bpp, _)) =
                    decode_wall_mip(&self.pixel_pool, 0, mo as usize, mw, mh)
                else {
                    return Err(Error::InvalidField {
                        what: "torus southpaw wall mipmap decode failed",
                        value: mo as u64,
                    });
                };
                Ok(Some(TorusDecodedMip {
                    width: mw,
                    height: mh,
                    subtype,
                    pixels_8bpp,
                }))
            }
        }
    }

    /// Serialize back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let total = self
            .records
            .len()
            .checked_mul(TORUS_REC_SIZE)
            .and_then(|v| v.checked_add(self.pixel_pool.len()))
            .ok_or(Error::InvalidField {
                what: "torus southpaw serialized size overflow",
                value: self.records.len() as u64,
            })?;
        let mut out = Vec::with_capacity(total);
        for rec in &self.records {
            rec.write_to(&mut out);
        }
        out.extend_from_slice(&self.pixel_pool);
        Ok(out)
    }
}

#[inline]
fn is_ascii_name(raw: &[u8]) -> bool {
    if raw.is_empty() || !(32..127).contains(&raw[0]) {
        return false;
    }
    raw.iter().all(|&b| b == 0 || (32..127).contains(&b))
}

fn is_torus_rec(data: &[u8], off: usize) -> bool {
    let Some(end) = off.checked_add(TORUS_REC_SIZE) else {
        return false;
    };
    if end > data.len() {
        return false;
    }
    let Ok(h) = u32_at(data, off) else {
        return false;
    };
    let Ok(w) = u32_at(data, off + 4) else {
        return false;
    };
    let Ok(mips) = u32_at(data, off + 8) else {
        return false;
    };
    let Ok(ox) = u32_at(data, off + 12) else {
        return false;
    };
    let Ok(oy) = u32_at(data, off + 16) else {
        return false;
    };
    let Ok(m0) = u32_at(data, off + 20) else {
        return false;
    };
    if h == 0 && w == 0 && mips == 0 && m0 == u32::MAX {
        return true;
    }
    if (1..=MAX_DIM).contains(&h)
        && (1..=MAX_DIM).contains(&w)
        && (1..=MAX_MIPS).contains(&mips)
        && ox <= MAX_DIM
        && oy <= MAX_DIM
    {
        let mut max_off = m0;
        for i in 1..8 {
            let Ok(mo) = u32_at(data, off + 20 + i * 4) else {
                return false;
            };
            if mo > max_off {
                max_off = mo;
            }
        }
        if (max_off as usize) < data.len() {
            return true;
        }
    }
    false
}

/// Decode a column-span RLE (or full-height opaque) sprite mipmap.
/// Returns `Some((pixels_8bpp, aligned_end_rel))`.
fn decode_sprite_mip(
    data: &[u8],
    pixel_base: usize,
    mip_off: usize,
    w: usize,
    h: usize,
) -> Option<(Vec<u8>, usize)> {
    let col_tbl_abs = pixel_base.checked_add(mip_off)?;
    let col_tbl_bytes = w.checked_mul(4)?;
    if col_tbl_abs.checked_add(col_tbl_bytes)? > data.len() {
        return None;
    }
    let mut out = vec![0u8; w.checked_mul(h)?];
    let mut max_end = mip_off.checked_add(col_tbl_bytes)?;
    for x in 0..w {
        let co = u32_at(data, col_tbl_abs + x * 4).ok()? as usize;
        if co == 0 {
            continue;
        }
        let p = pixel_base.checked_add(co)?;
        if p.checked_add(3)? > data.len() {
            return None;
        }
        let op = data[p];
        let col_end = if op == 0x0A {
            let y0 = data[p + 1] as usize;
            let y1 = data[p + 2] as usize;
            if y0 > y1 || y1 > h {
                return None;
            }
            let span_len = y1 - y0;
            if p.checked_add(3)?.checked_add(span_len)? > data.len() {
                return None;
            }
            for dy in 0..span_len {
                out[(y0 + dy) * w + x] = data[p + 3 + dy];
            }
            co.checked_add(3)?.checked_add(span_len)?
        } else {
            if p.checked_add(h)? > data.len() {
                return None;
            }
            for y in 0..h {
                out[y * w + x] = data[p + y];
            }
            co.checked_add(h)?
        };
        if col_end > max_end {
            max_end = col_end;
        }
    }
    Some((out, align_up_4(max_end)))
}

/// Decode a column-raw wall mipmap.
/// Returns `Some((pixels_8bpp, aligned_end_rel))`.
fn decode_wall_mip(
    data: &[u8],
    pixel_base: usize,
    mip_off: usize,
    w: usize,
    h: usize,
) -> Option<(Vec<u8>, usize)> {
    let col_tbl_abs = pixel_base.checked_add(mip_off)?;
    let col_tbl_bytes = w.checked_mul(4)?;
    if col_tbl_abs.checked_add(col_tbl_bytes)? > data.len() {
        return None;
    }
    let mut out = vec![0u8; w.checked_mul(h)?];
    let mut max_end = mip_off.checked_add(col_tbl_bytes)?;
    for x in 0..w {
        let co = u32_at(data, col_tbl_abs + x * 4).ok()? as usize;
        if co == 0 {
            continue;
        }
        let p = pixel_base.checked_add(co)?;
        if p.checked_add(h)? > data.len() {
            return None;
        }
        for y in 0..h {
            out[y * w + x] = data[p + y];
        }
        let col_end = co.checked_add(h)?;
        if col_end > max_end {
            max_end = col_end;
        }
    }
    Some((out, align_up_4(max_end)))
}

/// Decode an uncompressed 8bpp flat/sky mipmap.
/// Returns `Some((pixels_8bpp, aligned_end_rel))`.
fn decode_flat_mip(
    data: &[u8],
    pixel_base: usize,
    mip_off: usize,
    w: usize,
    h: usize,
) -> Option<(Vec<u8>, usize)> {
    let sz = w.checked_mul(h)?;
    let p = pixel_base.checked_add(mip_off)?;
    let end = p.checked_add(sz)?;
    if end > data.len() {
        return None;
    }
    Some((data[p..end].to_vec(), align_up_4(mip_off.checked_add(sz)?)))
}

/// Validate a candidate descriptor table `data[start..end]` and compute its exact
/// `pixel_end` (relative to `data`, clamped to `data.len()`).
fn validate_table_and_compute_end(data: &[u8], start: usize, end: usize) -> Option<usize> {
    let cnt = (end - start) / TORUS_REC_SIZE;
    if cnt < MIN_RECORDS {
        return None;
    }

    let mut non_empty = 0usize;
    let mut ascii_names = 0usize;
    for i in 0..cnt {
        let rec_off = start + i * TORUS_REC_SIZE;
        let h = u32_at(data, rec_off).ok()?;
        let w = u32_at(data, rec_off + 4).ok()?;
        if w > 0 && h > 0 {
            non_empty += 1;
        }
        if is_ascii_name(&data[rec_off + 0x34..rec_off + 0x3C]) {
            ascii_names += 1;
        }
    }
    if non_empty < MIN_NON_EMPTY || ascii_names < cnt / 2 {
        return None;
    }

    let pixel_base = end;

    // Entry 0 must be a valid sprite with mip_offs[0] == 0.
    let e0_h = u32_at(data, start).ok()? as usize;
    let e0_w = u32_at(data, start + 4).ok()? as usize;
    let e0_mips = u32_at(data, start + 8).ok()? as usize;
    let e0_m0 = u32_at(data, start + 20).ok()? as usize;
    if e0_w == 0 || e0_h == 0 || e0_mips == 0 || e0_m0 != 0 {
        return None;
    }
    decode_sprite_mip(data, pixel_base, 0, e0_w, e0_h)?;

    let mut max_pixel_end = 0usize;
    let mut decoded_ok = 0usize;
    let mut decoded_checked = 0usize;

    for i in 0..cnt {
        let rec_off = start + i * TORUS_REC_SIZE;
        let h = u32_at(data, rec_off).ok()? as usize;
        let w = u32_at(data, rec_off + 4).ok()? as usize;
        let mips = (u32_at(data, rec_off + 8).ok()? as usize).min(MAX_MIPS as usize);
        if w == 0 || h == 0 || mips == 0 {
            continue;
        }
        let fl_lo = if i == 0 {
            ENTRY0_DEFAULT_FLAGS & 0xFF
        } else {
            u32_at(data, start + (i - 1) * TORUS_REC_SIZE + 0x3C).ok()? & 0xFF
        };
        let mut offs = [0u32; 8];
        for (m, slot) in offs.iter_mut().enumerate() {
            *slot = u32_at(data, rec_off + 20 + m * 4).ok()?;
        }

        if offs[0] == 0 && i > 0 && offs[1] > 0 {
            // Flat / Sky
            for (m, &mo_u32) in offs.iter().enumerate().take(mips).skip(1) {
                if mo_u32 > 0 {
                    let mw = (w >> m).max(1);
                    let mh = (h >> m).max(1);
                    let end_rel = align_up_4((mo_u32 as usize).saturating_add(mw * mh));
                    if end_rel > max_pixel_end {
                        max_pixel_end = end_rel;
                    }
                }
            }
        } else if (fl_lo & 0x40) != 0 || i == 0 {
            // Sprite
            for (m, &mo_u32) in offs.iter().enumerate().take(mips) {
                if mo_u32 == u32::MAX {
                    continue;
                }
                let mo = mo_u32 as usize;
                let mw = (w >> m).max(1);
                let mh = (h >> m).max(1);
                if m == 0 && decoded_checked < VERIFY_SPRITE_LIMIT {
                    decoded_checked += 1;
                    if let Some((_, end_rel)) = decode_sprite_mip(data, pixel_base, mo, mw, mh) {
                        decoded_ok += 1;
                        if end_rel > max_pixel_end {
                            max_pixel_end = end_rel;
                        }
                    }
                } else if let Some(tbl_abs) = pixel_base.checked_add(mo) {
                    if tbl_abs.saturating_add(mw * 4) <= data.len() {
                        let mut mc = 0usize;
                        for x in 0..mw {
                            let co = u32_at(data, tbl_abs + x * 4).ok()? as usize;
                            if co > mc {
                                mc = co;
                            }
                        }
                        if mc > 0 && pixel_base.saturating_add(mc).saturating_add(3) <= data.len() {
                            let p = pixel_base + mc;
                            let end_rel = if data[p] == 0x0A {
                                let y0 = data[p + 1] as usize;
                                let y1 = data[p + 2] as usize;
                                align_up_4(mc + 3 + y1.saturating_sub(y0))
                            } else {
                                align_up_4(mc + mh)
                            };
                            if end_rel > max_pixel_end {
                                max_pixel_end = end_rel;
                            }
                        }
                    }
                }
            }
        } else {
            // Wall
            for (m, &mo_u32) in offs.iter().enumerate().take(mips) {
                if mo_u32 == u32::MAX || (m > 0 && mo_u32 == 0) {
                    continue;
                }
                let mo = mo_u32 as usize;
                let mw = (w >> m).max(1);
                let mh = (h >> m).max(1);
                if let Some(tbl_abs) = pixel_base.checked_add(mo) {
                    if tbl_abs.saturating_add(mw * 4) <= data.len() {
                        let mut mc = 0usize;
                        for x in 0..mw {
                            let co = u32_at(data, tbl_abs + x * 4).ok()? as usize;
                            if co > mc {
                                mc = co;
                            }
                        }
                        if mc > 0 {
                            let end_rel = align_up_4(mc + mh + 8);
                            if end_rel > max_pixel_end {
                                max_pixel_end = end_rel;
                            }
                        }
                    }
                }
            }
        }
    }

    if decoded_checked == 0 || decoded_ok < decoded_checked {
        return None;
    }
    let pixel_end = pixel_base.saturating_add(max_pixel_end).min(data.len());
    if pixel_end <= pixel_base {
        return None;
    }
    Some(pixel_end)
}

/// Parse a `studio.torus-southpaw-tex-bank` archive starting at byte 0 of `slice`.
pub fn parse(slice: &[u8]) -> Result<TorusSouthpawBank> {
    if slice.len() < MIN_RECORDS * TORUS_REC_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_RECORDS * TORUS_REC_SIZE,
            available: slice.len(),
        });
    }
    let mut end = 0usize;
    while is_torus_rec(slice, end) {
        end += TORUS_REC_SIZE;
    }
    let pixel_end = validate_table_and_compute_end(slice, 0, end).ok_or(Error::InvalidField {
        what: "torus southpaw texture archive header/pool validation failed",
        value: (end / TORUS_REC_SIZE) as u64,
    })?;

    let cnt = end / TORUS_REC_SIZE;
    let mut records = Vec::with_capacity(cnt);
    for i in 0..cnt {
        records.push(TorusRecord::parse_at(slice, i * TORUS_REC_SIZE)?);
    }
    let pixel_pool = slice[end..pixel_end].to_vec();
    Ok(TorusSouthpawBank {
        records,
        pixel_pool,
        consumed_end: pixel_end,
    })
}

/// Scan a GBA ROM image for `studio.torus-southpaw-tex-bank` archives.
#[must_use]
pub fn scan_torus_southpaw(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 12 + TORUS_REC_SIZE {
        return Vec::new();
    }

    // 1. Collect 4-byte aligned seed offsets matching (64,64,8), (128,128,8), or (32,32,8).
    let mut seeds = Vec::new();
    let limit = rom.len() - TORUS_REC_SIZE;
    let mut pos = 12usize;
    while pos <= limit {
        let h = u32_at(rom, pos).unwrap_or(0);
        if h == 64 || h == 128 || h == 32 {
            let w = u32_at(rom, pos + 4).unwrap_or(0);
            let mips = u32_at(rom, pos + 8).unwrap_or(0);
            if w == h && mips == 8 && is_ascii_name(&rom[pos - 12..pos - 4]) && is_torus_rec(rom, pos)
            {
                seeds.push(pos);
            }
        }
        pos += 4;
    }
    if seeds.len() < MIN_SEEDS {
        return Vec::new();
    }

    // 2. Expand each unvisited seed backward & forward in 0x40-byte steps and validate.
    let mut visited: HashSet<usize> = HashSet::new();
    let mut found = Vec::new();
    for seed in seeds {
        if visited.contains(&seed) {
            continue;
        }
        let mut start = seed;
        while start >= TORUS_REC_SIZE && is_torus_rec(rom, start - TORUS_REC_SIZE) {
            start -= TORUS_REC_SIZE;
        }
        let mut end = seed;
        while is_torus_rec(rom, end) {
            visited.insert(end);
            end += TORUS_REC_SIZE;
        }
        if let Some(pixel_end) = validate_table_and_compute_end(rom, start, end) {
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK,
                subkind: "torus_southpaw_tex_bank",
                offset: start,
                size: pixel_end - start,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a synthetic valid Torus Southpaw archive with sprites (both 0x0A partial
    /// spans and full-height opaque columns), walls, flats, and an empty slot.
    fn build_synthetic_torus_bank(num_records: usize) -> Vec<u8> {
        assert!(num_records >= MIN_RECORDS);
        let mut pool = Vec::new();

        // Entry 0: 8x8 sprite at mip_offs[0] = 0
        // col_offs[0..8]: col 0 = transparent (0), col 1 = 0x0A span (y0=2, y1=5),
        // col 2 = opaque full-height (8 bytes starting with 0x22 != 0x0A), rest = 0.
        let spr0_col1_off = 8 * 4;
        let spr0_col2_off = spr0_col1_off + 3 + 3; // 0x0A, y0=2, y1=5, 3 pixels
        for x in 0..8usize {
            let co: u32 = match x {
                1 => spr0_col1_off as u32,
                2 => spr0_col2_off as u32,
                _ => 0,
            };
            pool.extend_from_slice(&co.to_le_bytes());
        }
        // col 1: 0x0A span
        pool.extend_from_slice(&[0x0A, 2, 5, 0x11, 0x12, 0x13]);
        // col 2: full-height opaque (8 bytes, first != 0x0A)
        pool.extend_from_slice(&[0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29]);
        while pool.len() % 4 != 0 {
            pool.push(0);
        }

        // Wall entry (4x4, 1 mip): col table + 4 columns (each 4 bytes + 8 wrap guard)
        let wall_mip0_off = pool.len() as u32;
        let wall_col_base = pool.len() + 4 * 4;
        for x in 0..4usize {
            let co = (wall_col_base + x * 12) as u32;
            pool.extend_from_slice(&co.to_le_bytes());
        }
        for x in 0..4u8 {
            pool.extend_from_slice(&[0x40 + x, 0x50 + x, 0x60 + x, 0x70 + x]);
            pool.extend_from_slice(&[0x40 + x; 8]); // 8-byte wraparound guard
        }
        while pool.len() % 4 != 0 {
            pool.push(0);
        }

        // Flat entry (8x8, 2 mips; mip 0 = 0 omitted, mip 1 = 4x4 uncompressed)
        let flat_mip1_off = pool.len() as u32;
        for i in 0..16u8 {
            pool.push(0x80 + i);
        }
        while pool.len() % 4 != 0 {
            pool.push(0);
        }

        // Build records:
        // - record 0: 8x8 sprite (mip_offs[0] = 0)
        // - records 1..20: 64x64 8-mip sprites (seeds!) reusing spr0_col1_off/0 for mips
        //   Wait: for 64x64 sprite mip 0, we need a 64-entry col table in pool.
        let spr64_mip0_off = pool.len() as u32;
        let spr64_col0_off = (pool.len() + 64 * 4) as u32;
        for x in 0..64usize {
            let co = if x == 0 { spr64_col0_off } else { 0 };
            pool.extend_from_slice(&co.to_le_bytes());
        }
        pool.extend_from_slice(&[0x0A, 10, 14, 0xA1, 0xA2, 0xA3, 0xA4]);
        while pool.len() % 4 != 0 {
            pool.push(0);
        }

        let mut records = Vec::with_capacity(num_records);
        for i in 0..num_records {
            let mut next_name = [0u8; 8];
            let label = format!("TEX{i:04}");
            next_name[..label.len()].copy_from_slice(label.as_bytes());
            let next_flags = match i + 1 {
                25 => 0x0002, // wall
                26 => 0x0000, // flat
                _ => 0x0046,  // sprite
            };

            let rec = if i == 0 {
                TorusRecord {
                    height: 8,
                    width: 8,
                    num_mips: 1,
                    origin_x: 4,
                    origin_y: 8,
                    mip_offs: [0; 8],
                    next_name,
                    next_flags,
                }
            } else if i == 25 {
                // Wall
                TorusRecord {
                    height: 4,
                    width: 4,
                    num_mips: 1,
                    origin_x: 0,
                    origin_y: 0,
                    mip_offs: [wall_mip0_off, 0, 0, 0, 0, 0, 0, 0],
                    next_name,
                    next_flags,
                }
            } else if i == 26 {
                // Flat
                TorusRecord {
                    height: 8,
                    width: 8,
                    num_mips: 2,
                    origin_x: 0,
                    origin_y: 0,
                    mip_offs: [0, flat_mip1_off, 0, 0, 0, 0, 0, 0],
                    next_name,
                    next_flags,
                }
            } else if i == 27 {
                // Empty slot
                TorusRecord {
                    height: 0,
                    width: 0,
                    num_mips: 0,
                    origin_x: 0,
                    origin_y: 0,
                    mip_offs: [u32::MAX, 0, 0, 0, 0, 0, 0, 0],
                    next_name,
                    next_flags,
                }
            } else {
                // 64x64 8-mip sprite (creates >= 16 seeds)
                TorusRecord {
                    height: 64,
                    width: 64,
                    num_mips: 8,
                    origin_x: 32,
                    origin_y: 64,
                    mip_offs: [spr64_mip0_off, 0, 0, 0, 0, 0, 0, 0],
                    next_name,
                    next_flags,
                }
            };
            records.push(rec);
        }

        let mut out = Vec::with_capacity(records.len() * TORUS_REC_SIZE + pool.len());
        for rec in &records {
            rec.write_to(&mut out);
        }
        out.extend_from_slice(&pool);
        out
    }

    #[test]
    fn scan_parse_decode_and_roundtrip_synthetic_bank() {
        let bank_bytes = build_synthetic_torus_bank(70);
        let prefix = 0x100usize;
        let mut rom = vec![0xFFu8; prefix];
        rom.extend_from_slice(&bank_bytes);
        rom.extend_from_slice(&vec![0xFFu8; 0x200]);

        let found = scan_torus_southpaw(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK);
        assert_eq!(found[0].offset, prefix);
        assert_eq!(found[0].size, bank_bytes.len());

        let slice = &rom[found[0].offset..found[0].offset + found[0].size];
        let parsed = parse(slice).expect("parse synthetic bank");
        assert_eq!(parsed.entry_count(), 70);
        assert_eq!(parsed.consumed_end(), bank_bytes.len());
        assert_eq!(parsed.to_bytes().expect("repack"), slice);

        // Verify entry 0 sprite decoding (partial 0x0A span + full-height opaque col)
        assert_eq!(parsed.entry_name(0), "<entry_0>");
        assert_eq!(parsed.entry_subtype(0), TorusSubtype::Sprite);
        let mip0 = parsed.decode_entry(0, 0).expect("decode e0").expect("some");
        assert_eq!((mip0.width, mip0.height), (8, 8));
        assert_eq!(mip0.pixels_8bpp[2 * 8 + 1], 0x11);
        assert_eq!(mip0.pixels_8bpp[4 * 8 + 1], 0x13);
        assert_eq!(mip0.pixels_8bpp[2], 0x22);
        assert_eq!(mip0.pixels_8bpp[7 * 8 + 2], 0x29);

        // Verify wall decoding
        assert_eq!(parsed.entry_subtype(25), TorusSubtype::Wall);
        let wall = parsed.decode_entry(25, 0).expect("decode wall").expect("some");
        assert_eq!((wall.width, wall.height), (4, 4));
        assert_eq!(wall.pixels_8bpp[0], 0x40);
        assert_eq!(wall.pixels_8bpp[3 * 4 + 3], 0x73);

        // Verify flat decoding (mip 0 omitted -> decodes mip 1 = 4x4)
        assert_eq!(parsed.entry_subtype(26), TorusSubtype::Flat);
        let flat = parsed.decode_entry(26, 0).expect("decode flat").expect("some");
        assert_eq!((flat.width, flat.height), (4, 4));
        assert_eq!(flat.pixels_8bpp[0], 0x80);
        assert_eq!(flat.pixels_8bpp[15], 0x8F);

        // Verify empty slot
        assert_eq!(parsed.entry_subtype(27), TorusSubtype::Empty);
        assert!(parsed.decode_entry(27, 0).expect("empty").is_none());
    }

    #[test]
    fn rejects_short_or_random_roms() {
        assert!(scan_torus_southpaw(&[]).is_empty());
        assert!(scan_torus_southpaw(&vec![0u8; 4096]).is_empty());
        assert!(parse(&vec![0u8; 256]).is_err());
    }

    #[test]
    fn rejects_corrupted_sprite_span() {
        let mut bank_bytes = build_synthetic_torus_bank(70);
        // Corrupt entry 0's col 1 0x0A span so y1 = 99 > height (8)
        let pool_start = 70 * TORUS_REC_SIZE;
        bank_bytes[pool_start + 8 * 4 + 2] = 99;
        assert!(parse(&bank_bytes).is_err());
    }
}
