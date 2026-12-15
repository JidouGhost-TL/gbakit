//! Skyworks scanline-offset sprite bank parser and ROM scanner
//! (`gfx.skyworks-scanline-sprite`).
//!
//! Used in Skyworks / Majesco GBA racing engines (Quad Desert Fury, Monster Trucks,
//! 2 Games in 1 - Quad Desert Fury + Monster Trucks).
//!
//! ## Sprite Layout
//! - `0`: `height: u8` (`12..=160` scanlines)
//! - `1`: `x_origin: u8` (horizontal anchor/offset byte)
//! - `2 .. 2 + height * 2`: `row_offsets: [u16 LE; height]`
//!   - `row_offsets[0] == 2 + height * 2`
//!   - Strictly ascending: `1 <= row_offsets[r] - row_offsets[r - 1] <= 256`
//! - `row_offsets[r] .. row_offsets[r + 1]`: encoded 8bpp scanline span for row `r`.
//!
//! Sprites are stored contiguously back-to-back in banks; the scanner requires
//! `>= 4` back-to-back verified sprites whose last-row spans land directly on the
//! next sprite header (`1 <= next_off - (cur_off + last_row_off) <= 256`).

use formatkit_core::{u16_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_SKYWORKS_SCANLINE_SPRITE};

const SCAN_START: usize = 0x1000;
const MIN_HEIGHT: usize = 12;
const MAX_HEIGHT: usize = 160;
const MAX_ROW_LEN: usize = 256;
const MIN_BANK_SPRITES: usize = 4;

/// Parsed header and row-offset table of one Skyworks scanline-offset sprite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyworksScanlineSpriteHeader {
    /// Number of scanlines (`12..=160`).
    pub height: usize,
    /// Horizontal anchor/origin byte.
    pub x_origin: u8,
    /// Byte offsets of each scanline relative to the start of the sprite header.
    pub row_offsets: Vec<u16>,
    /// Offset of the last scanline (`row_offsets[height - 1]`).
    pub last_row_offset: usize,
    /// Byte length of the second-to-last scanline (`row_offsets[h - 1] - row_offsets[h - 2]`).
    pub prev_row_len: usize,
}

/// Parse and validate a Skyworks scanline-offset sprite header at `data[0]`.
pub fn parse_skyworks_sprite_header(data: &[u8]) -> Result<SkyworksScanlineSpriteHeader> {
    if data.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: data.len(),
        });
    }
    let height = usize::from(data[0]);
    if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
        return Err(Error::InvalidField {
            what: "Skyworks sprite height",
            value: height as u64,
        });
    }
    let x_origin = data[1];
    let first_off = 2 + height * 2;
    if data.len() < first_off + 4 {
        return Err(Error::Truncated {
            offset: 2,
            needed: height * 2 + 4,
            available: data.len().saturating_sub(2),
        });
    }

    let o0 = usize::from(u16_at(data, 2)?);
    if o0 != first_off {
        return Err(Error::InvalidField {
            what: "Skyworks sprite row_offsets[0]",
            value: o0 as u64,
        });
    }

    let mut row_offsets = Vec::with_capacity(height);
    row_offsets.push(o0 as u16);
    let mut prev = o0;
    let mut prev_row_len = 0usize;

    for r in 1..height {
        let cur = usize::from(u16_at(data, 2 + r * 2)?);
        let delta = cur.saturating_sub(prev);
        if cur <= prev || delta > MAX_ROW_LEN || cur >= data.len() {
            return Err(Error::InvalidField {
                what: "Skyworks sprite row_offset step",
                value: cur as u64,
            });
        }
        prev_row_len = delta;
        row_offsets.push(cur as u16);
        prev = cur;
    }

    Ok(SkyworksScanlineSpriteHeader {
        height,
        x_origin,
        row_offsets,
        last_row_offset: prev,
        prev_row_len,
    })
}

#[inline]
fn fast_check_sprite_at(rom: &[u8], pos: usize) -> Option<(usize, usize)> {
    let n = rom.len();
    let h = usize::from(*rom.get(pos)?);
    if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&h) {
        return None;
    }
    let first_off = 2 + h * 2;
    if pos + first_off + 8 > n {
        return None;
    }
    let o0 = usize::from(u16::from_le_bytes([rom[pos + 2], rom[pos + 3]]));
    if o0 != first_off {
        return None;
    }
    let mut prev = o0;
    let mut prev_delta = 0usize;
    for r in 1..h {
        let off = pos + 2 + r * 2;
        let cur = usize::from(u16::from_le_bytes([rom[off], rom[off + 1]]));
        if cur <= prev || cur - prev > MAX_ROW_LEN || pos + cur >= n {
            return None;
        }
        prev_delta = cur - prev;
        prev = cur;
    }
    Some((prev, prev_delta))
}

/// Scan a GBA ROM for contiguous Skyworks scanline-offset sprite banks (`>= 4` back-to-back sprites).
#[must_use]
pub fn scan_skyworks_scanline_sprites(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < SCAN_START + 64 {
        return Vec::new();
    }

    let mut sprites: Vec<(usize, usize, usize)> = Vec::new();
    let mut pos = SCAN_START;
    while pos + 32 < n {
        if let Some((last_off, prev_delta)) = fast_check_sprite_at(rom, pos) {
            sprites.push((pos, last_off, prev_delta));
            pos += last_off + 1;
            continue;
        }
        pos += 1;
    }

    let mut banks = Vec::new();
    let mut i = 0usize;
    while i < sprites.len() {
        let mut j = i;
        while j + 1 < sprites.len() {
            let (p_cur, last_off, _) = sprites[j];
            let p_nxt = sprites[j + 1].0;
            let last_start = p_cur + last_off;
            if p_nxt > last_start && p_nxt - last_start <= MAX_ROW_LEN {
                j += 1;
            } else {
                break;
            }
        }
        let count = j - i + 1;
        if count >= MIN_BANK_SPRITES {
            let start = sprites[i].0;
            let (p_last, last_off, prev_delta) = sprites[j];
            let tail = prev_delta.clamp(1, 64);
            let end = (p_last + last_off + tail).min(n);
            if end > start {
                banks.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_SKYWORKS_SCANLINE_SPRITE,
                    subkind: "skyworks_scanline_sprite_bank",
                    offset: start,
                    size: end - start,
                });
            }
        }
        i = j + 1;
    }

    banks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sprite(height: usize, row_len: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(height as u8);
        out.push(0xE0);
        let base = 2 + height * 2;
        for r in 0..height {
            let off = (base + r * row_len) as u16;
            out.extend_from_slice(&off.to_le_bytes());
        }
        for r in 0..height {
            out.extend(std::iter::repeat_n((r as u8).wrapping_add(0x40), row_len));
        }
        out
    }

    #[test]
    fn scans_contiguous_bank_of_four_sprites() {
        let mut rom = vec![0u8; 0x4000];
        let mut cursor = 0x1400usize;
        for i in 0..4 {
            let sp = make_sprite(16 + i * 2, 12);
            rom[cursor..cursor + sp.len()].copy_from_slice(&sp);
            cursor += sp.len();
        }
        let banks = scan_skyworks_scanline_sprites(&rom);
        assert_eq!(banks.len(), 1);
        assert_eq!(banks[0].offset, 0x1400);
        assert_eq!(banks[0].size, cursor - 0x1400);

        let hdr = parse_skyworks_sprite_header(&rom[0x1400..]).expect("parse sprite");
        assert_eq!(hdr.height, 16);
        assert_eq!(hdr.row_offsets[0], 34);
    }

    #[test]
    fn ignores_isolated_single_sprite() {
        let mut rom = vec![0u8; 0x4000];
        let sp = make_sprite(16, 12);
        rom[0x1400..0x1400 + sp.len()].copy_from_slice(&sp);
        assert!(scan_skyworks_scanline_sprites(&rom).is_empty());
    }
}
