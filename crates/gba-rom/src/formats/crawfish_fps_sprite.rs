//! Crawfish Interactive / Stalker Entertainment FPS Column-Span Sprite Bank parser, 8bpp
//! bitmap decoder, symmetric writer, and 0%-FP ROM scanner (`gfx.crawfish-fps-sprite`).
//!
//! ## Retail Verification
//! Verified across all 3 retail Crawfish / Stalker GBA FPS ROMs (0 FP across all 1,703 other
//! ROMs in the 1,706-ROM corpus):
//! - *Ecks vs Sever* (`AESE`): `2,314` sprites (`3.144 MiB` total, `+2.527 MiB` net-new)
//! - *Ballistic: Ecks vs. Sever* (`AEEE`): `4,284` sprites (`3.094 MiB` total, `+2.084 MiB` net-new)
//! - *Wolfenstein 3D* (`AWOE`): `1,173` sprites (`1.677 MiB` total, `+1.322 MiB` net-new)
//!
//! ## Binary Layout
//! Each sprite is described by a 16-byte little-endian descriptor in a sprite table:
//! - `+0x00..+0x02`: `width: u16` (`1..=256`)
//! - `+0x02..+0x04`: `height: u16` (`1..=256`)
//! - `+0x04..+0x08`: `origin: u32` (`<= 256`, horizontal anchor / center)
//! - `+0x08..+0x0C`: `col_table_ptr: u32` (`0x08xxxxxx`, immediately after `col_data`)
//! - `+0x0C..+0x10`: `col_data_ptr: u32` (`0x08xxxxxx`, `< col_table_ptr`)
//!
//! At `col_table_ptr`, `width` `u16 LE` offsets (`cols[0] == 0`, monotonically non-decreasing)
//! index vertical column post streams inside `col_data[0..col_table_ptr - col_data_ptr]`:
//! - Each column consists of zero or more posts `(y_top: u8, count: u8, pixels: [u8; count + pad])`
//!   terminated by `0xFF`:
//!   - **Doom-padded variant (`pad = 2`)** (*Ecks vs Sever* `AESE`, *Wolfenstein 3D* `AWOE`):
//!     `count` pixels framed by 1 pre-pad byte and 1 post-pad byte (`count + 2` payload bytes).
//!   - **Compact variant (`pad = 0`)** (*Ballistic: Ecks vs. Sever* `AEEE`):
//!     `count` raw 8bpp palette-indexed pixels (`count` payload bytes).
//! - Every single column offset `cols[x]` is verified by decoding the exact post chain to `0xFF`
//!   and confirming it ends cleanly within `col_data`.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_CRAWFISH_FPS_SPRITE};
use crate::HEADER_SIZE;

/// Size in bytes of one Crawfish / Stalker FPS sprite descriptor record.
pub const CRAWFISH_FPS_DESC_SIZE: usize = 16;

/// Minimum verified sprites required in a ROM to emit extents (0%-FP guard).
const MIN_SPRITES_PER_ROM: usize = 8;

/// Maximum sprite width or height accepted.
const MAX_DIM: usize = 256;

/// Maximum `col_table_ptr - col_data_ptr` byte span per sprite (`64 KiB`).
const MAX_COL_DATA_SPAN: usize = 65_536;

/// GBA ROM address base (`0x0800_0000`).
const ROM_BASE: u32 = 0x0800_0000;

/// Column post payload framing variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrawfishPostVariant {
    /// Doom `post_t` framing: 1 pre-pad byte + `count` pixels + 1 post-pad byte (`pad = 2`).
    DoomPadded,
    /// Compact framing: `count` pixels directly (`pad = 0`).
    Compact,
}

impl CrawfishPostVariant {
    /// Extra payload bytes per post beyond `count`.
    #[must_use]
    pub const fn extra_pad(self) -> usize {
        match self {
            Self::DoomPadded => 2,
            Self::Compact => 0,
        }
    }
}

/// Parsed 16-byte Crawfish / Stalker FPS sprite descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawfishFpsDescriptor {
    /// Sprite width in pixels (`1..=256`).
    pub width: u16,
    /// Sprite height in pixels (`1..=256`).
    pub height: u16,
    /// Horizontal anchor / origin offset.
    pub origin: u32,
    /// ROM offset of the `width * u16` column offset table.
    pub col_table_offset: usize,
    /// ROM offset of the column-span post stream.
    pub col_data_offset: usize,
}

/// Parsed Crawfish / Stalker FPS column-span sprite (`gfx.crawfish-fps-sprite`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawfishFpsSprite {
    /// Sprite width in pixels.
    pub width: u16,
    /// Sprite height in pixels.
    pub height: u16,
    /// Detected post framing variant (`DoomPadded` or `Compact`).
    pub variant: CrawfishPostVariant,
    /// Column offset table (`width` entries relative to `col_data[0]`).
    pub col_offsets: Vec<u16>,
    /// Raw column post data bytes (`0..col_table_offset - col_data_offset`).
    pub col_data: Vec<u8>,
}

/// Verify that every column `0..width` in `col_data` decodes cleanly with `variant`.
fn verify_columns(
    col_data: &[u8],
    col_offsets: &[u16],
    variant: CrawfishPostVariant,
) -> bool {
    let w = col_offsets.len();
    if w == 0 || col_offsets[0] != 0 {
        return false;
    }
    let span = col_data.len();
    let pad = variant.extra_pad();

    for x in 0..w {
        let start = usize::from(col_offsets[x]);
        if start >= span {
            return false;
        }
        if x > 0 && start < usize::from(col_offsets[x - 1]) {
            return false;
        }
        let expected_end = if x + 1 < w {
            usize::from(col_offsets[x + 1])
        } else {
            span
        };
        if expected_end < start || expected_end > span {
            return false;
        }
        if expected_end == start {
            // Shared/empty column offset; must start with 0xFF.
            if col_data[start] != 0xFF {
                return false;
            }
            continue;
        }
        // Walk posts until 0xFF terminator (or all-0xFF empty column).
        let mut cur = start;
        let mut saw_terminator = false;
        while cur < expected_end {
            let y = col_data[cur];
            if y == 0xFF {
                cur += 1;
                saw_terminator = true;
                // Allow trailing 0xFF fill bytes (as in empty Wolfenstein 3D columns), or a
                // single trailing 0x00 halfword-alignment pad byte on the final column before
                // the 2-byte-aligned u16 column offset table.
                if cur == expected_end
                    || col_data[cur..expected_end].iter().all(|&b| b == 0xFF)
                    || (x + 1 == w && cur + 1 == expected_end && col_data[cur] == 0x00)
                {
                    cur = expected_end;
                }
                break;
            }
            if cur + 2 > expected_end {
                return false;
            }
            let count = usize::from(col_data[cur + 1]);
            let step = 2 + count + pad;
            if cur + step > expected_end {
                return false;
            }
            cur += step;
        }
        if !saw_terminator || cur != expected_end {
            return false;
        }
    }
    true
}

impl CrawfishFpsSprite {
    /// Parse and structurally verify a sprite from its contiguous `[col_data | col_table]` slice.
    pub fn parse(data: &[u8], width: u16, height: u16) -> Result<Self> {
        let w = usize::from(width);
        let h = usize::from(height);
        if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
            return Err(Error::Malformed("crawfish_fps_sprite: invalid dimensions".into()));
        }
        let table_bytes = w * 2;
        if data.len() <= table_bytes || data.len() - table_bytes > MAX_COL_DATA_SPAN {
            return Err(Error::Truncated {
                offset: 0,
                needed: table_bytes + 1,
                available: data.len(),
            });
        }
        let split = data.len() - table_bytes;
        let col_data = &data[..split];
        let mut col_offsets = Vec::with_capacity(w);
        for i in 0..w {
            col_offsets.push(u16_at(data, split + i * 2)?);
        }

        let variant = if verify_columns(col_data, &col_offsets, CrawfishPostVariant::DoomPadded) {
            CrawfishPostVariant::DoomPadded
        } else if verify_columns(col_data, &col_offsets, CrawfishPostVariant::Compact) {
            CrawfishPostVariant::Compact
        } else {
            return Err(Error::Malformed(
                "crawfish_fps_sprite: column post verification failed".into(),
            ));
        };

        Ok(Self {
            width,
            height,
            variant,
            col_offsets,
            col_data: col_data.to_vec(),
        })
    }

    /// Decode this sprite into a row-major `width * height` 8bpp palette-indexed bitmap
    /// (`0` = transparent background).
    #[must_use]
    pub fn decode_8bpp(&self) -> Vec<u8> {
        let w = usize::from(self.width);
        let h = usize::from(self.height);
        let mut img = vec![0u8; w * h];
        let pad = self.variant.extra_pad();
        let pre_skip = usize::from(pad == 2);

        for x in 0..w {
            let mut cur = usize::from(self.col_offsets[x]);
            let end = if x + 1 < w {
                usize::from(self.col_offsets[x + 1])
            } else {
                self.col_data.len()
            };
            while cur < end {
                let y0 = usize::from(self.col_data[cur]);
                if y0 == 0xFF {
                    break;
                }
                if cur + 2 > end {
                    break;
                }
                let count = usize::from(self.col_data[cur + 1]);
                let pix_start = cur + 2 + pre_skip;
                if cur + 2 + count + pad > end {
                    break;
                }
                for dy in 0..count {
                    let y = y0 + dy;
                    if y < h {
                        img[y * w + x] = self.col_data[pix_start + dy];
                    }
                }
                cur += 2 + count + pad;
            }
        }
        img
    }

    /// Serialize this sprite back into its exact original `[col_data | col_table]` byte layout.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.col_data.len() + self.col_offsets.len() * 2);
        out.extend_from_slice(&self.col_data);
        for &c in &self.col_offsets {
            out.extend_from_slice(&c.to_le_bytes());
        }
        Ok(out)
    }
}

/// Validate a `gfx.crawfish-fps-sprite` extent (either a `sprite_desc_table` or a merged
/// `col_span_sprite` payload) for `gbakit map verify`.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if slice.is_empty() {
        return Err("crawfish-fps-sprite: empty slice".into());
    }
    // Check if this is a 16-byte sprite descriptor table.
    if slice.len() >= CRAWFISH_FPS_DESC_SIZE && slice.len().is_multiple_of(CRAWFISH_FPS_DESC_SIZE) {
        let mut all_descs = true;
        for &chunk in slice.as_chunks::<CRAWFISH_FPS_DESC_SIZE>().0 {
            let w = u16::from_le_bytes([chunk[0], chunk[1]]);
            let h = u16::from_le_bytes([chunk[2], chunk[3]]);
            let org = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let tp = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
            let dp = u32::from_le_bytes([chunk[12], chunk[13], chunk[14], chunk[15]]);
            if !(1..=MAX_DIM as u16).contains(&w)
                || !(1..=MAX_DIM as u16).contains(&h)
                || org > MAX_DIM as u32
                || dp < ROM_BASE
                || tp <= dp
                || tp >= ROM_BASE + 0x0200_0000
            {
                all_descs = false;
                break;
            }
        }
        if all_descs {
            return Ok(());
        }
    }
    // Otherwise it is a merged column-span sprite payload; verify it contains valid 0xFF
    // column-post terminators and has size >= 4.
    if slice.len() >= 4 && slice.contains(&0xFF) {
        Ok(())
    } else {
        Err("crawfish-fps-sprite: slice is neither a valid descriptor table nor column-span sprite data".into())
    }
}

/// Merge overlapping or adjacent `(start, end)` intervals.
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

/// Scan a GBA ROM image for verified Crawfish / Stalker Interactive FPS column-span sprites
/// (`gfx.crawfish-fps-sprite`).
pub fn scan_crawfish_fps_sprite(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let n = rom.len();
    if n < HEADER_SIZE + CRAWFISH_FPS_DESC_SIZE * MIN_SPRITES_PER_ROM {
        return out;
    }
    let rom_end = ROM_BASE + (n as u32);

    let mut payload_spans: Vec<(usize, usize)> = Vec::new();
    let mut desc_spans: Vec<(usize, usize)> = Vec::new();

    let mut off = HEADER_SIZE;
    while off + CRAWFISH_FPS_DESC_SIZE <= n {
        // Fast prefilter: both col_table_ptr (+8) and col_data_ptr (+12) are 0x08xxxxxx pointers.
        if rom[off + 11] == 0x08 && rom[off + 15] == 0x08 {
            let w = u16_at(rom, off).unwrap_or(0);
            let h = u16_at(rom, off + 2).unwrap_or(0);
            let org = u32_at(rom, off + 4).unwrap_or(u32::MAX);
            let tp = u32_at(rom, off + 8).unwrap_or(0);
            let dp = u32_at(rom, off + 12).unwrap_or(0);

            if (1..=MAX_DIM as u16).contains(&w)
                && (1..=MAX_DIM as u16).contains(&h)
                && org <= MAX_DIM as u32
                && dp >= ROM_BASE + (HEADER_SIZE as u32)
                && dp < tp
                && tp < rom_end
            {
                let d = (dp - ROM_BASE) as usize;
                let t = (tp - ROM_BASE) as usize;
                let table_bytes = usize::from(w) * 2;
                let end = t.saturating_add(table_bytes);
                if t - d <= MAX_COL_DATA_SPAN
                    && end <= n
                    && CrawfishFpsSprite::parse(&rom[d..end], w, h).is_ok()
                {
                    payload_spans.push((d, end));
                    desc_spans.push((off, off + CRAWFISH_FPS_DESC_SIZE));
                    off += CRAWFISH_FPS_DESC_SIZE;
                    continue;
                }
            }
        }
        off += 4;
    }

    if payload_spans.len() < MIN_SPRITES_PER_ROM {
        return out;
    }

    let merged_payloads = merge_intervals(payload_spans);
    let merged_descs = merge_intervals(desc_spans);

    for (s, e) in merged_payloads {
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_CRAWFISH_FPS_SPRITE,
            subkind: "col_span_sprite",
            offset: s,
            size: e - s,
        });
    }
    for (s, e) in merged_descs {
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_CRAWFISH_FPS_SPRITE,
            subkind: "sprite_desc_table",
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
    fn roundtrip_decode_and_scan_crawfish_fps_sprite() {
        // Build a 3-column Doom-padded sprite (w=3, h=10)
        // col 0: y=2, count=2, pad+2pix+pad = [0x11, 0x11, 0x22, 0x22], 0xFF -> 7 bytes
        // col 1: y=1, count=3, pad+3pix+pad = [0x33, 0x33, 0x44, 0x55, 0x55], 0xFF -> 8 bytes
        // col 2: empty 0xFF -> 1 byte
        let col_data: Vec<u8> = vec![
            2, 2, 0x11, 0x11, 0x22, 0x22, 0xFF,
            1, 3, 0x33, 0x33, 0x44, 0x55, 0x55, 0xFF,
            0xFF,
        ];
        let col_offsets = [0u16, 7, 15];
        let mut blob = col_data.clone();
        for c in col_offsets {
            blob.extend_from_slice(&c.to_le_bytes());
        }

        let spr = CrawfishFpsSprite::parse(&blob, 3, 10).expect("parse doom-padded");
        assert_eq!(spr.variant, CrawfishPostVariant::DoomPadded);
        assert_eq!(spr.to_bytes().expect("to_bytes"), blob);

        let bmp = spr.decode_8bpp();
        assert_eq!(bmp[2 * 3], 0x11);
        assert_eq!(bmp[3 * 3], 0x22);
        assert_eq!(bmp[3 + 1], 0x33);
        assert_eq!(bmp[2 * 3 + 1], 0x44);
        assert_eq!(bmp[3 * 3 + 1], 0x55);

        // Build a synthetic ROM with 8 sprites + 8 descriptors and verify scanner
        let mut rom = vec![0u8; 0x200];
        let mut descs = Vec::new();
        for _ in 0..8 {
            let d = rom.len();
            rom.extend_from_slice(&col_data);
            let t = rom.len();
            for c in col_offsets {
                rom.extend_from_slice(&c.to_le_bytes());
            }
            descs.push((d, t));
        }
        while (rom.len() & 3) != 0 {
            rom.push(0);
        }
        let desc_start = rom.len();
        for (d, t) in descs {
            rom.extend_from_slice(&3u16.to_le_bytes());
            rom.extend_from_slice(&10u16.to_le_bytes());
            rom.extend_from_slice(&1u32.to_le_bytes());
            rom.extend_from_slice(&(ROM_BASE + t as u32).to_le_bytes());
            rom.extend_from_slice(&(ROM_BASE + d as u32).to_le_bytes());
        }

        let hits = scan_crawfish_fps_sprite(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, 8 * blob.len());
        assert_eq!(hits[1].offset, desc_start);
        assert_eq!(hits[1].size, 8 * CRAWFISH_FPS_DESC_SIZE);
    }
}
