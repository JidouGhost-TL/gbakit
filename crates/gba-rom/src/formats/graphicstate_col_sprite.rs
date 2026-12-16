//! Graphic State Column-Span Sprite Bank parser, 8bpp bitmap decoder, symmetric writer, and
//! 0%-FP ROM scanner (`gfx.graphicstate-col-sprite`).
//!
//! ## Retail Verification
//! Verified across both retail Graphic State column-span sprite ROMs (0 FP across all 1,704
//! other ROMs in the 1,706-ROM corpus):
//! - *Dark Arena* (`ADAE`): `1,390 / 1,390` sprites (`2.972 MiB` total, `+2.182 MiB` net-new)
//! - *Cruis'n Velocity* (`ACFE`): `358` sprites (`0.519 MiB` total)
//!
//! ## Binary Layout
//! Sprites are indexed by `0x08xxxxxx` ROM pointer tables (`>= 8` entries). Each sprite is a
//! self-contained Doom `patch_t`-like column-span structure:
//! - `+0x00..+0x02`: `width: u16 LE` (`1..=256`)
//! - `+0x02..+0x04`: `height: u16 LE` (`1..=256`)
//! - `+0x04..+0x06`: `left: i16 LE` (horizontal anchor)
//! - `+0x06..+0x08`: `top: i16 LE` (vertical anchor)
//! - `+0x08..+0x08 + width * 2`: `col_offsets[0..width]: [u16 LE]` relative to `+0x08`,
//!   with `col_offsets[0] == width * 2` and strictly increasing `col_offsets[x + 1] > col_offsets[x]`.
//! - Column `x` at `+0x08 + col_offsets[x]`: `(y_top: u8, len: u8, pixels: [u8; len])`, where
//!   `col_offsets[x] + 2 + len == col_offsets[x + 1]` for every `x < width - 1`.
//! - Exact consumed byte length: `8 + col_offsets[width - 1] + 2 + len_last`.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_GRAPHICSTATE_COL_SPRITE};
use crate::HEADER_SIZE;

/// Minimum pointer-table entries required to accept a Graphic State sprite bank (0%-FP guard).
const MIN_TABLE_ENTRIES: usize = 8;

/// Maximum sprite width or height accepted.
const MAX_DIM: usize = 256;

/// Maximum absolute anchor coordinate accepted.
const MAX_ANCHOR: u16 = 512;

/// GBA ROM address base (`0x0800_0000`).
const ROM_BASE: u32 = 0x0800_0000;

/// Parsed Graphic State column-span sprite (`gfx.graphicstate-col-sprite`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicStateColSprite {
    /// Sprite width in pixels (`1..=256`).
    pub width: u16,
    /// Sprite height in pixels (`1..=256`).
    pub height: u16,
    /// Signed horizontal origin offset.
    pub left: i16,
    /// Signed vertical origin offset.
    pub top: i16,
    /// Column byte offsets relative to `data[8]` (`col_offsets[0] == width * 2`).
    pub col_offsets: Vec<u16>,
    /// Raw column-span payload bytes (`data[8 + width * 2 .. consumed_end]`).
    pub col_data: Vec<u8>,
    /// Exact consumed byte length of this sprite.
    pub consumed_end: usize,
}

impl GraphicStateColSprite {
    /// Exact consumed byte length of this sprite.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse and strictly verify a Graphic State column-span sprite starting at `data[0]`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 12 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 12,
                available: data.len(),
            });
        }
        let width = u16_at(data, 0)?;
        let height = u16_at(data, 2)?;
        let left = u16_at(data, 4)? as i16;
        let top = u16_at(data, 6)? as i16;

        let w = usize::from(width);
        let h = usize::from(height);
        if w == 0
            || h == 0
            || w > MAX_DIM
            || h > MAX_DIM
            || left.unsigned_abs() > MAX_ANCHOR
            || top.unsigned_abs() > MAX_ANCHOR
        {
            return Err(Error::Malformed(
                "graphicstate_col_sprite: invalid header dimensions or anchor".into(),
            ));
        }

        let table_bytes = w * 2;
        if 8 + table_bytes + 2 > data.len() {
            return Err(Error::Truncated {
                offset: 8,
                needed: table_bytes + 2,
                available: data.len().saturating_sub(8),
            });
        }

        let mut col_offsets = Vec::with_capacity(w);
        for i in 0..w {
            col_offsets.push(u16_at(data, 8 + i * 2)?);
        }
        if usize::from(col_offsets[0]) != table_bytes {
            return Err(Error::Malformed(
                "graphicstate_col_sprite: col_offsets[0] != width * 2".into(),
            ));
        }

        // Verify every column 0..w-1 matches its exact (y_top, len, pixels[len]) span length.
        for x in 0..w - 1 {
            let c0 = usize::from(col_offsets[x]);
            let c1 = usize::from(col_offsets[x + 1]);
            if c1 <= c0 || 8 + c1 > data.len() {
                return Err(Error::Malformed(
                    "graphicstate_col_sprite: non-increasing or out-of-bounds col offset".into(),
                ));
            }
            let span_len = usize::from(data[8 + c0 + 1]);
            if c0 + 2 + span_len != c1 {
                return Err(Error::Malformed(
                    "graphicstate_col_sprite: column span length mismatch".into(),
                ));
            }
        }

        let last_off = usize::from(col_offsets[w - 1]);
        if 8 + last_off + 2 > data.len() {
            return Err(Error::Truncated {
                offset: 8 + last_off,
                needed: 2,
                available: data.len().saturating_sub(8 + last_off),
            });
        }
        let last_len = usize::from(data[8 + last_off + 1]);
        let consumed_end = 8 + last_off + 2 + last_len;
        if consumed_end > data.len() {
            return Err(Error::Truncated {
                offset: 8 + last_off + 2,
                needed: last_len,
                available: data.len().saturating_sub(8 + last_off + 2),
            });
        }

        Ok(Self {
            width,
            height,
            left,
            top,
            col_offsets,
            col_data: data[8 + table_bytes..consumed_end].to_vec(),
            consumed_end,
        })
    }

    /// Decode this sprite into a row-major `width * height` 8bpp palette-indexed bitmap
    /// (`0` = transparent background).
    #[must_use]
    pub fn decode_8bpp(&self) -> Vec<u8> {
        let w = usize::from(self.width);
        let h = usize::from(self.height);
        let mut img = vec![0u8; w * h];
        let table_bytes = w * 2;

        for x in 0..w {
            let rel = usize::from(self.col_offsets[x]).saturating_sub(table_bytes);
            if rel + 2 > self.col_data.len() {
                break;
            }
            let y0 = usize::from(self.col_data[rel]);
            let len = usize::from(self.col_data[rel + 1]);
            if rel + 2 + len > self.col_data.len() {
                break;
            }
            for dy in 0..len {
                let y = y0 + dy;
                if y < h {
                    img[y * w + x] = self.col_data[rel + 2 + dy];
                }
            }
        }
        img
    }

    /// Serialize this sprite back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&(self.left as u16).to_le_bytes());
        out.extend_from_slice(&(self.top as u16).to_le_bytes());
        for &c in &self.col_offsets {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&self.col_data);
        Ok(out)
    }
}

/// Validate a `gfx.graphicstate-col-sprite` extent (either a `sprite_ptr_table` or a
/// `col_span_sprite` payload starting with a valid [`GraphicStateColSprite`]) for
/// `gbakit map verify`.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if slice.len() < 12 {
        return Err("graphicstate-col-sprite: slice too short".into());
    }
    // Check if this is a ROM pointer table (all 0x08xxxxxx pointers).
    if slice.len() >= MIN_TABLE_ENTRIES * 4 && slice.len().is_multiple_of(4) {
        let all_rom_ptrs = slice.as_chunks::<4>().0.iter().all(|&c| {
            let v = u32::from_le_bytes(c);
            (ROM_BASE + HEADER_SIZE as u32..ROM_BASE + 0x0200_0000).contains(&v)
        });
        if all_rom_ptrs {
            return Ok(());
        }
    }
    // Otherwise it must begin with a strictly valid Graphic State column-span sprite.
    GraphicStateColSprite::parse(slice)
        .map(|_| ())
        .map_err(|e| format!("graphicstate-col-sprite: {e}"))
}

/// Fast structural verification returning `Some(consumed_end)` without allocating.
fn verify_sprite_size(rom: &[u8], offset: usize) -> Option<usize> {
    let slice = rom.get(offset..)?;
    if slice.len() < 12 {
        return None;
    }
    let w = usize::from(u16::from_le_bytes([slice[0], slice[1]]));
    let h = usize::from(u16::from_le_bytes([slice[2], slice[3]]));
    let left = u16::from_le_bytes([slice[4], slice[5]]) as i16;
    let top = u16::from_le_bytes([slice[6], slice[7]]) as i16;
    if w == 0
        || h == 0
        || w > MAX_DIM
        || h > MAX_DIM
        || left.unsigned_abs() > MAX_ANCHOR
        || top.unsigned_abs() > MAX_ANCHOR
    {
        return None;
    }
    let table_bytes = w * 2;
    if 8 + table_bytes + 2 > slice.len() {
        return None;
    }
    let c0 = usize::from(u16::from_le_bytes([slice[8], slice[9]]));
    if c0 != table_bytes {
        return None;
    }
    let mut prev = c0;
    for x in 1..w {
        let cur = usize::from(u16::from_le_bytes([slice[8 + x * 2], slice[8 + x * 2 + 1]]));
        if cur <= prev || 8 + cur > slice.len() {
            return None;
        }
        let span_len = usize::from(slice[8 + prev + 1]);
        if prev + 2 + span_len != cur {
            return None;
        }
        prev = cur;
    }
    if 8 + prev + 2 > slice.len() {
        return None;
    }
    let last_len = usize::from(slice[8 + prev + 1]);
    let consumed = 8 + prev + 2 + last_len;
    if consumed <= slice.len() {
        Some(consumed)
    } else {
        None
    }
}

fn merge_intervals(mut intervals: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if intervals.is_empty() {
        return intervals;
    }
    intervals.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(intervals.len());
    for (s, e) in intervals {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

/// Scan a GBA ROM image for verified Graphic State column-span sprite banks
/// (`gfx.graphicstate-col-sprite`).
pub fn scan_graphicstate_col_sprite(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let n = rom.len();
    if n < HEADER_SIZE + MIN_TABLE_ENTRIES * 4 {
        return out;
    }
    let rom_end = ROM_BASE + (n as u32);

    let mut sprite_spans: Vec<(usize, usize)> = Vec::new();
    let mut table_spans: Vec<(usize, usize)> = Vec::new();

    let mut pos = HEADER_SIZE;
    while pos + 16 <= n {
        // Fast prefilter: 4 consecutive 0x08xxxxxx pointers.
        if rom[pos + 3] == 0x08
            && rom[pos + 7] == 0x08
            && rom[pos + 11] == 0x08
            && rom[pos + 15] == 0x08
        {
            let mut ok4 = true;
            for k in 0..4 {
                let v = u32_at(rom, pos + k * 4).unwrap_or(0);
                if v < ROM_BASE + (HEADER_SIZE as u32)
                    || v >= rom_end
                    || verify_sprite_size(rom, (v - ROM_BASE) as usize).is_none()
                {
                    ok4 = false;
                    break;
                }
            }
            if ok4 {
                let mut k = 0usize;
                let mut local_spans: Vec<(usize, usize)> = Vec::new();
                while pos + (k + 1) * 4 <= n {
                    let v = u32_at(rom, pos + k * 4).unwrap_or(0);
                    if v >= ROM_BASE + (HEADER_SIZE as u32) && v < rom_end {
                        let target = (v - ROM_BASE) as usize;
                        if let Some(sz) = verify_sprite_size(rom, target) {
                            local_spans.push((target, target + sz));
                            k += 1;
                            continue;
                        }
                    }
                    break;
                }
                if k >= MIN_TABLE_ENTRIES {
                    sprite_spans.extend_from_slice(&local_spans);
                    table_spans.push((pos, pos + k * 4));
                }
                pos += k.max(1) * 4;
                continue;
            }
        }
        pos += 4;
    }

    if sprite_spans.is_empty() {
        return out;
    }

    for (s, e) in merge_intervals(sprite_spans) {
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_GRAPHICSTATE_COL_SPRITE,
            subkind: "col_span_sprite",
            offset: s,
            size: e - s,
        });
    }
    for (s, e) in merge_intervals(table_spans) {
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_GRAPHICSTATE_COL_SPRITE,
            subkind: "sprite_ptr_table",
            offset: s,
            size: e - s,
        });
    }
    out.sort_by_key(|e| (e.offset, e.size));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_decode_and_scan_graphicstate_col_sprite() {
        // Build a 3-column Graphic State sprite (w=3, h=10, left=1, top=2)
        // col_offsets = [6, 9, 14]
        // col 0: y=3, len=1, pix=[0xAA] (3B)
        // col 1: y=2, len=3, pix=[0xBB, 0xCC, 0xDD] (5B)
        // col 2: y=4, len=2, pix=[0xEE, 0xFF] (4B)
        let mut blob = Vec::new();
        blob.extend_from_slice(&3u16.to_le_bytes());
        blob.extend_from_slice(&10u16.to_le_bytes());
        blob.extend_from_slice(&1u16.to_le_bytes());
        blob.extend_from_slice(&2u16.to_le_bytes());
        for c in [6u16, 9, 14] {
            blob.extend_from_slice(&c.to_le_bytes());
        }
        blob.extend_from_slice(&[3, 1, 0xAA, 2, 3, 0xBB, 0xCC, 0xDD, 4, 2, 0xEE, 0xFF]);

        let spr = GraphicStateColSprite::parse(&blob).expect("parse");
        assert_eq!(spr.consumed_end, blob.len());
        assert_eq!(spr.to_bytes().expect("to_bytes"), blob);

        let bmp = spr.decode_8bpp();
        assert_eq!(bmp[3 * 3], 0xAA);
        assert_eq!(bmp[2 * 3 + 1], 0xBB);
        assert_eq!(bmp[3 * 3 + 1], 0xCC);
        assert_eq!(bmp[4 * 3 + 1], 0xDD);
        assert_eq!(bmp[4 * 3 + 2], 0xEE);
        assert_eq!(bmp[5 * 3 + 2], 0xFF);

        // Build synthetic ROM with 8 sprites + pointer table
        let mut rom = vec![0u8; 0x200];
        let mut ptrs = Vec::new();
        for _ in 0..8 {
            ptrs.push(ROM_BASE + rom.len() as u32);
            rom.extend_from_slice(&blob);
        }
        while (rom.len() & 3) != 0 {
            rom.push(0);
        }
        let tbl_start = rom.len();
        for p in ptrs {
            rom.extend_from_slice(&p.to_le_bytes());
        }

        let hits = scan_graphicstate_col_sprite(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, 8 * blob.len());
        assert_eq!(hits[1].offset, tbl_start);
        assert_eq!(hits[1].size, 8 * 4);
    }
}
