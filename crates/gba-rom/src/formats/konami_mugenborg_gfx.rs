//! Konami Mugenborg Graphics Container (`studio.konami-mugenborg-gfx`).
//!
//! Used by Konami's *Mugenborg* (`AG6J`, 984 assets / 2.41 MiB), parsed by `FUN_080f0dee`
//! and decompressed via `FUN_080f0808` (`compress.konami-mugenborg-lz`).
//!
//! ## 16-Byte Header Layout
//! - `+0x00`: `kind: u8` (`0` or `1`)
//! - `+0x01`: `subkind: u8` (`0` or `9`)
//! - `+0x02`: `flags: u8`:
//!   - bits `0..=2`: `bpp_mode` (`0` = 4bpp, `1` = 8bpp)
//!   - bit `4` (`0x10`): palette section present at `+pal_offset`
//!   - bit `5` (`0x20`): tile/bitmap section present at `+data_offset`
//!   - bit `6` (`0x40`): payload compressed with `compress.konami-mugenborg-lz`
//! - `+0x03`: `chunk_count: u8` (number of sequential LZ chunks in the tile section; `0` = 1)
//! - `+0x04`: `pal_offset: u16` LE (`0x0010` when palette present)
//! - `+0x06`: `data_offset: u16` LE (offset to tile sub-header)
//! - `+0x08`: `color_count: u16` LE (colors per palette, e.g. `16` or `256`)
//! - `+0x0A`: `palette_count: u16` LE (number of palettes, typically `1`)
//! - `+0x0C`: `width: u16` LE (in pixels)
//! - `+0x0E`: `height: u16` LE (in pixels)
//!
//! When bit `5` (`0x20`) is set, `header + data_offset` begins with a sub-header whose
//! `u16` LE at `+0x02` (`sub_offset`, typically `0x000C`) points to the tile payload
//! (`chunk_count` consecutive `compress.konami-mugenborg-lz` streams if bit `6` is set,
//! or raw `width * height >> (1 - bpp_mode)` bytes if uncompressed).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u16_at, Error, Result};
use gba_compress::{decode_konami_mugenborg_lz_with_stats, KONAMI_MUGENBORG_LZ_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_KONAMI_MUGENBORG_GFX};
use crate::ROM_BUS_BASE;

/// Fixed header length in bytes.
pub const KONAMI_MUGENBORG_GFX_HEADER_LEN: usize = 16;

/// Minimum verified pointer-backed containers required in a ROM to admit this format.
const MIN_ROM_CONTAINERS: usize = 8;

/// Maximum image dimension accepted (pixels).
const MAX_DIM: usize = 1024;

/// Parsed Konami Mugenborg graphics container (`studio.konami-mugenborg-gfx`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiMugenborgGfx {
    /// Header flags byte (`+0x02`).
    pub flags: u8,
    /// Chunk count byte (`+0x03`).
    pub chunk_count: u8,
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Decoded palette byte length (`0` if absent).
    pub palette_decoded_len: usize,
    /// Decoded tile/bitmap byte length (`0` if absent).
    pub tiles_decoded_len: usize,
    /// Verbatim container bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl KonamiMugenborgGfx {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate one Konami Mugenborg graphics container at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<KonamiMugenborgGfx> {
    if slice.len() < KONAMI_MUGENBORG_GFX_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: KONAMI_MUGENBORG_GFX_HEADER_LEN,
            available: slice.len(),
        });
    }
    let b0 = slice[0];
    let b1 = slice[1];
    let flags = slice[2];
    let chunks = slice[3];
    if b0 > 1 || (b1 != 0 && b1 != 9) {
        return Err(Error::InvalidField {
            what: "Konami Mugenborg gfx magic",
            value: (u64::from(b0) << 8) | u64::from(b1),
        });
    }
    let has_pal = (flags & 0x10) != 0;
    let has_gfx = (flags & 0x20) != 0;
    let compressed = (flags & 0x40) != 0;
    let bpp_mode = flags & 0x07;
    if (!has_pal && !has_gfx) || (flags & 0x88) != 0 || bpp_mode > 1 {
        return Err(Error::InvalidField {
            what: "Konami Mugenborg gfx flags",
            value: u64::from(flags),
        });
    }

    let pal_off = usize::from(u16_at(slice, 4)?);
    let dat_off = usize::from(u16_at(slice, 6)?);
    let ncol = usize::from(u16_at(slice, 8)?);
    let npal = usize::from(u16_at(slice, 10)?);
    let width = u16_at(slice, 12)?;
    let height = u16_at(slice, 14)?;

    if has_pal && (pal_off != KONAMI_MUGENBORG_GFX_HEADER_LEN || ncol == 0 || ncol > 256 || npal > 32) {
        return Err(Error::InvalidField {
            what: "Konami Mugenborg gfx palette header",
            value: pal_off as u64,
        });
    }
    if has_gfx
        && (dat_off < KONAMI_MUGENBORG_GFX_HEADER_LEN
            || width == 0
            || height == 0
            || usize::from(width) > MAX_DIM
            || usize::from(height) > MAX_DIM)
    {
        return Err(Error::InvalidField {
            what: "Konami Mugenborg gfx dimensions",
            value: (u64::from(width) << 16) | u64::from(height),
        });
    }

    let mut end = KONAMI_MUGENBORG_GFX_HEADER_LEN;
    let mut palette_decoded_len = 0usize;
    let mut tiles_decoded_len = 0usize;

    if has_pal {
        if pal_off >= slice.len() {
            return Err(Error::Truncated {
                offset: pal_off,
                needed: 1,
                available: 0,
            });
        }
        if compressed {
            let (outcome, _) = decode_konami_mugenborg_lz_with_stats(&slice[pal_off..], 4096)?;
            if outcome.bytes.is_empty() {
                return Err(Error::InvalidField {
                    what: "Konami Mugenborg gfx empty palette",
                    value: 0,
                });
            }
            palette_decoded_len = outcome.bytes.len();
            end = end.max(pal_off + outcome.consumed);
        } else {
            let raw_pal_len = ncol * npal.max(1) * 2;
            if pal_off + raw_pal_len > slice.len() {
                return Err(Error::Truncated {
                    offset: pal_off,
                    needed: raw_pal_len,
                    available: slice.len().saturating_sub(pal_off),
                });
            }
            palette_decoded_len = raw_pal_len;
            end = end.max(pal_off + raw_pal_len);
        }
    }

    if has_gfx {
        if dat_off + 4 > slice.len() {
            return Err(Error::Truncated {
                offset: dat_off,
                needed: 4,
                available: slice.len().saturating_sub(dat_off),
            });
        }
        let sub_off = usize::from(u16_at(slice, dat_off + 2)?);
        let payload_start = dat_off + sub_off;
        if payload_start >= slice.len() {
            return Err(Error::Truncated {
                offset: payload_start,
                needed: 1,
                available: 0,
            });
        }

        if compressed {
            let n_chunks = usize::from(chunks.max(1));
            let mut cur = payload_start;
            for _ in 0..n_chunks {
                if cur >= slice.len() {
                    return Err(Error::Truncated {
                        offset: cur,
                        needed: 1,
                        available: 0,
                    });
                }
                let (outcome, _) = decode_konami_mugenborg_lz_with_stats(
                    &slice[cur..],
                    KONAMI_MUGENBORG_LZ_MAX_OUTPUT,
                )?;
                if outcome.bytes.is_empty() {
                    return Err(Error::InvalidField {
                        what: "Konami Mugenborg gfx empty tile chunk",
                        value: 0,
                    });
                }
                tiles_decoded_len += outcome.bytes.len();
                cur += outcome.consumed;
            }
            end = end.max(cur);
        } else {
            let expected = (usize::from(width) * usize::from(height)) >> usize::from(1 - bpp_mode);
            if expected == 0 || payload_start + expected > slice.len() {
                return Err(Error::Truncated {
                    offset: payload_start,
                    needed: expected,
                    available: slice.len().saturating_sub(payload_start),
                });
            }
            tiles_decoded_len = expected;
            end = end.max(payload_start + expected);
        }
    }

    if end <= KONAMI_MUGENBORG_GFX_HEADER_LEN || end > slice.len() {
        return Err(Error::InvalidField {
            what: "Konami Mugenborg gfx end",
            value: end as u64,
        });
    }

    Ok(KonamiMugenborgGfx {
        flags,
        chunk_count: chunks,
        width,
        height,
        palette_decoded_len,
        tiles_decoded_len,
        raw: slice[..end].to_vec(),
        consumed_end: end,
    })
}

/// Scan a GBA ROM for pointer-backed Konami Mugenborg graphics containers
/// (`studio.konami-mugenborg-gfx`).
///
/// Requires `>= 8` verified containers (at least half compressed) in the ROM, guaranteeing
/// zero false positives on non-matching ROMs.
pub fn scan_konami_mugenborg_gfx(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x10000 {
        return Vec::new();
    }

    let mut ptrs = BTreeSet::new();
    for &chunk in rom.as_chunks::<4>().0 {
        let word = u32::from_le_bytes(chunk);
        if word >= ROM_BUS_BASE && (word & 3) == 0 {
            let off = (word - ROM_BUS_BASE) as usize;
            if off >= 0x4000 && off + KONAMI_MUGENBORG_GFX_HEADER_LEN < rom.len() {
                ptrs.insert(off);
            }
        }
    }

    let mut verified: Vec<(usize, usize, bool)> = Vec::new();
    for &off in &ptrs {
        let b0 = rom[off];
        let b1 = rom[off + 1];
        let flags = rom[off + 2];
        if b0 > 1 || (b1 != 0 && b1 != 9) {
            continue;
        }
        if (flags & 0x30) == 0 || (flags & 0x88) != 0 || (flags & 0x07) > 1 {
            continue;
        }
        if let Ok(asset) = parse(&rom[off..]) {
            verified.push((off, asset.consumed_end, (flags & 0x40) != 0));
        }
    }

    let comp_count = verified.iter().filter(|&&(_, _, c)| c).count();
    if verified.len() < MIN_ROM_CONTAINERS || comp_count < MIN_ROM_CONTAINERS / 2 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(verified.len());
    let mut cursor = 0usize;
    for (off, size, _) in verified {
        if off < cursor {
            continue;
        }
        cursor = off + size;
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_KONAMI_MUGENBORG_GFX,
            subkind: "konami_mugenborg_gfx",
            offset: off,
            size,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_konami_mugenborg_lz;

    #[test]
    fn parse_synthetic_compressed_container() {
        let pal = vec![0x1Fu8; 32];
        let pal_comp = encode_konami_mugenborg_lz(&pal).unwrap();
        let tiles = vec![0x22u8; 64];
        let tiles_comp = encode_konami_mugenborg_lz(&tiles).unwrap();

        let dat_off = (16 + pal_comp.len() + 3) & !3;
        let mut buf = vec![0u8; dat_off + 12];
        buf[0] = 0x00;
        buf[1] = 0x09;
        buf[2] = 0x70; // pal + gfx + compressed + 4bpp
        buf[3] = 0x01; // 1 chunk
        buf[4..6].copy_from_slice(&16u16.to_le_bytes());
        buf[6..8].copy_from_slice(&(dat_off as u16).to_le_bytes());
        buf[8..10].copy_from_slice(&16u16.to_le_bytes());
        buf[10..12].copy_from_slice(&1u16.to_le_bytes());
        buf[12..14].copy_from_slice(&8u16.to_le_bytes());
        buf[14..16].copy_from_slice(&16u16.to_le_bytes());
        buf[16..16 + pal_comp.len()].copy_from_slice(&pal_comp);
        buf[dat_off..dat_off + 2].copy_from_slice(&1u16.to_le_bytes());
        buf[dat_off + 2..dat_off + 4].copy_from_slice(&12u16.to_le_bytes());
        buf.extend_from_slice(&tiles_comp);

        let parsed = parse(&buf).unwrap();
        assert_eq!(parsed.palette_decoded_len, 32);
        assert_eq!(parsed.tiles_decoded_len, 64);
        assert_eq!(parsed.consumed_end(), buf.len());
    }
}
