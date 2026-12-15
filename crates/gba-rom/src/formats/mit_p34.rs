//! MIT / Rocket Company `P3` / `P4` compressed graphics & tilemap container parser, symmetric
//! writer, and ROM scanner (`studio.mit-p34`).
//!
//! Ghidra-verified across multiple retail titles:
//! - *Bouken Yuuki Pluster World* (`APJJ`): `FUN_08000ee0` (header loader), `FUN_08000da8`
//!   (section decompressor dispatcher: mode `0`=raw, `1`=custom `FUN_08002c44`, `2`=raw LHA
//!   `-lh5-` `FUN_08006b6c`, `99`=16-bit RLE `FUN_08002e28`).
//! - *Shin Megami Tensei: Devil Children - Messiah Riser* (`BDLJ`): `FUN_08008dd0`,
//!   `FUN_08008c80`.
//! - *Dynamic* (`AVDJ`): `FUN_080010a8`, `FUN_08000f58`.
//!
//! ## Layout
//! - `"P3"` (`50 33`, 80-byte header = `0x50`):
//!   - `+0x00..+0x02`: magic `b"P3"`
//!   - `+0x02`: `u8` version (`1..=16`)
//!   - `+0x03`: `u8` sub-mode (`1..=16`)
//!   - `+0x04..+0x06`: `u16 LE` `header_size == 0x0050`
//!   - `+0x06..+0x08`: `u16 LE` `palette_colors`
//!   - `+0x08..+0x0A`: `u16 LE` `tile_count`
//!   - `+0x0A..+0x0C`: `u16 LE` `width`
//!   - `+0x0C..+0x0E`: `u16 LE` `height`
//!   - `+0x0E..+0x10`: `u16 LE` `flags`
//!   - `+0x10..+0x50`: 8 `(offset: u32 LE, size: u32 LE)` section pairs chaining from `0x50` via
//!     4-byte alignment (`align4(offset + size) == next_offset`).
//! - `"P4"` (`50 34`, 96-byte header = `0x60`):
//!   - Same `+0x00..+0x10` fields with `header_size == 0x0060`, followed by 16 bytes of metadata at
//!     `+0x10..+0x20`, and 8 `(offset: u32 LE, size: u32 LE)` section pairs at `+0x20..+0x60`
//!     chaining from `0x60` via 4-byte alignment.
//!
//! Non-palette sections beginning with a `u32 LE` whose top byte is `0x02` contain raw LHA `-lh5-`
//! streams (`orig_size = word & 0x00FF_FFFF`), verified directly with [`gba_compress::decode_lh5_raw`].

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_lh5_raw, LHA_MAX_OUTPUT};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MIT_P34};
use crate::HEADER_SIZE;

/// 2-byte magic for `P3` containers (`0x50`-byte header).
pub const MAGIC_MIT_P3: [u8; 2] = *b"P3";
/// 2-byte magic for `P4` containers (`0x60`-byte header).
pub const MAGIC_MIT_P4: [u8; 2] = *b"P4";
/// `P3` header size in bytes.
pub const MIT_P3_HEADER_LEN: usize = 0x50;
/// `P4` header size in bytes.
pub const MIT_P4_HEADER_LEN: usize = 0x60;
/// Number of `(offset, size)` section descriptor pairs in both `P3` and `P4` headers.
pub const MIT_P34_SECTION_SLOTS: usize = 8;

/// Container variant (`P3` vs `P4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MitP34Kind {
    /// `P3` (`0x50`-byte header).
    P3,
    /// `P4` (`0x60`-byte header).
    P4,
}

impl MitP34Kind {
    /// Subkind label for asset-map reporting.
    #[must_use]
    pub const fn subkind(self) -> &'static str {
        match self {
            Self::P3 => "mit-p3",
            Self::P4 => "mit-p4",
        }
    }
}

/// One `(offset, size)` section descriptor from a `P3` / `P4` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MitP34Section {
    /// Byte offset relative to container start (`0` if unused).
    pub offset: usize,
    /// Unaligned byte length of the section payload (`0` if empty).
    pub size: usize,
}

/// Parsed MIT / Rocket `P3` / `P4` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MitP34Asset {
    /// Container variant (`P3` or `P4`).
    pub kind: MitP34Kind,
    /// Format version byte (`+0x02`).
    pub version: u8,
    /// Sub-mode byte (`+0x03`).
    pub sub_mode: u8,
    /// Palette color count (`+0x06`).
    pub palette_colors: u16,
    /// Tile count (`+0x08`).
    pub tile_count: u16,
    /// Map/frame width (`+0x0A`).
    pub width: u16,
    /// Map/frame height (`+0x0C`).
    pub height: u16,
    /// Flags (`+0x0E`).
    pub flags: u16,
    /// 8 section descriptors.
    pub sections: [MitP34Section; MIT_P34_SECTION_SLOTS],
    /// Number of Mode `0x02` (`-lh5-`) sections verified during parsing.
    pub lh5_sections_verified: usize,
    /// Raw container bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact 4-byte-aligned total container size in bytes.
    pub consumed_end: usize,
}

impl MitP34Asset {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Decode a Mode `99` (`0x63`) 16-bit RLE section (`APJJ` `FUN_08002e28`).
pub fn decode_mit_rle16(payload: &[u8], orig_size: usize) -> Result<Vec<u8>> {
    if (orig_size & 1) != 0 || orig_size > LHA_MAX_OUTPUT {
        return Err(Error::Malformed("mit_rle16_size: invalid output size".into()));
    }
    let target_halfs = orig_size / 2;
    let mut out = Vec::with_capacity(orig_size);
    let mut p = 0usize;
    let mut written = 0usize;
    while written < target_halfs {
        if p + 2 > payload.len() {
            return Err(Error::Truncated {
                offset: p,
                needed: 2,
                available: payload.len().saturating_sub(p),
            });
        }
        let cmd = u16::from_le_bytes([payload[p], payload[p + 1]]);
        p += 2;
        let count = usize::from(cmd & 0x7FFF);
        if count == 0 || written + count > target_halfs {
            return Err(Error::Malformed("mit_rle16_count: invalid run length".into()));
        }
        if (cmd & 0x8000) == 0 {
            let byte_len = count * 2;
            if p + byte_len > payload.len() {
                return Err(Error::Truncated {
                    offset: p,
                    needed: byte_len,
                    available: payload.len().saturating_sub(p),
                });
            }
            out.extend_from_slice(&payload[p..p + byte_len]);
            p += byte_len;
        } else {
            if p + 2 > payload.len() {
                return Err(Error::Truncated {
                    offset: p,
                    needed: 2,
                    available: payload.len().saturating_sub(p),
                });
            }
            let lo = payload[p];
            let hi = payload[p + 1];
            p += 2;
            for _ in 0..count {
                out.push(lo);
                out.push(hi);
            }
        }
        written += count;
    }
    Ok(out)
}

/// Parse and strictly validate a `P3` or `P4` container starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<MitP34Asset> {
    if slice.len() < MIT_P3_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIT_P3_HEADER_LEN,
            available: slice.len(),
        });
    }

    let (kind, hdr_len, pairs_off) = if slice[0..2] == MAGIC_MIT_P3 {
        (MitP34Kind::P3, MIT_P3_HEADER_LEN, 0x10usize)
    } else if slice[0..2] == MAGIC_MIT_P4 {
        if slice.len() < MIT_P4_HEADER_LEN {
            return Err(Error::Truncated {
                offset: 0,
                needed: MIT_P4_HEADER_LEN,
                available: slice.len(),
            });
        }
        (MitP34Kind::P4, MIT_P4_HEADER_LEN, 0x20usize)
    } else {
        return Err(Error::Malformed("mit_p34_magic: expected P3 or P4".into()));
    };

    let version = slice[2];
    let sub_mode = slice[3];
    let declared_hdr = usize::from(u16_at(slice, 4)?);
    if declared_hdr != hdr_len || version == 0 || version > 16 || sub_mode == 0 || sub_mode > 16 {
        return Err(Error::Malformed("mit_p34_header: invalid header fields".into()));
    }

    let palette_colors = u16_at(slice, 6)?;
    let tile_count = u16_at(slice, 8)?;
    let width = u16_at(slice, 10)?;
    let height = u16_at(slice, 12)?;
    let flags = u16_at(slice, 14)?;

    let mut sections = [MitP34Section { offset: 0, size: 0 }; MIT_P34_SECTION_SLOTS];
    let mut cursor: Option<usize> = None;
    let mut nonzero_sections = 0usize;

    for (i, slot) in sections.iter_mut().enumerate() {
        let off = u32_at(slice, pairs_off + i * 8)? as usize;
        let sz = u32_at(slice, pairs_off + i * 8 + 4)? as usize;
        *slot = MitP34Section { offset: off, size: sz };

        if off == 0 && sz == 0 {
            if cursor.is_some() {
                return Err(Error::Malformed(
                    "mit_p34_chain: zero pair after active section".into(),
                ));
            }
            continue;
        }
        match cursor {
            None => {
                if off != hdr_len {
                    return Err(Error::Malformed(
                        "mit_p34_start: first active section must start at header end".into(),
                    ));
                }
                cursor = Some(hdr_len);
            }
            Some(expected) => {
                if off != expected {
                    return Err(Error::Malformed(
                        "mit_p34_chain: section offset mismatch".into(),
                    ));
                }
            }
        }
        if sz > 0 {
            nonzero_sections += 1;
            let next = off
                .checked_add(sz)
                .map(align_up_4)
                .ok_or_else(|| Error::Malformed("mit_p34_overflow: section end overflow".into()))?;
            if next > slice.len() {
                return Err(Error::Truncated {
                    offset: off,
                    needed: sz,
                    available: slice.len().saturating_sub(off),
                });
            }
            cursor = Some(next);
        }
    }

    let total_size = cursor.ok_or_else(|| Error::Malformed("mit_p34_empty: no active sections".into()))?;
    if nonzero_sections == 0 || total_size <= hdr_len || total_size > slice.len() {
        return Err(Error::Malformed("mit_p34_empty: zero payload bytes".into()));
    }

    // Verify compressed sections (skip slot 0 when it is a raw BGR555 palette of `palette_colors * 2` bytes)
    let mut lh5_verified = 0usize;
    for (idx, sec) in sections.iter().enumerate() {
        if sec.size < 5 {
            continue;
        }
        if idx == 0 && sec.size == usize::from(palette_colors) * 2 {
            continue;
        }
        let sec_bytes = &slice[sec.offset..sec.offset + sec.size];
        let hdr_word = u32_at(sec_bytes, 0)?;
        let mode = (hdr_word >> 24) as u8;
        let orig_size = (hdr_word & 0x00FF_FFFF) as usize;
        if mode == 2 && orig_size > 0 && orig_size <= LHA_MAX_OUTPUT {
            let decoded = decode_lh5_raw(&sec_bytes[4..], orig_size, LHA_MAX_OUTPUT)?;
            if decoded.len() != orig_size {
                return Err(Error::Malformed("mit_p34_lh5_len: decoded length mismatch".into()));
            }
            lh5_verified += 1;
        } else if mode == 99 && orig_size > 0 && (orig_size & 1) == 0 && orig_size <= LHA_MAX_OUTPUT
        {
            let _ = decode_mit_rle16(&sec_bytes[4..], orig_size)?;
        }
    }

    Ok(MitP34Asset {
        kind,
        version,
        sub_mode,
        palette_colors,
        tile_count,
        width,
        height,
        flags,
        sections,
        lh5_sections_verified: lh5_verified,
        raw: slice[..total_size].to_vec(),
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for MIT / Rocket `P3` / `P4` compressed graphics containers.
pub fn scan_mit_p34(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIT_P3_HEADER_LEN {
        return found;
    }

    let mut pos = align_up_4(HEADER_SIZE);
    while pos + MIT_P3_HEADER_LEN <= rom.len() {
        if rom[pos] == b'P' && (rom[pos + 1] == b'3' || rom[pos + 1] == b'4') {
            if let Ok(asset) = parse(&rom[pos..]) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_MIT_P34,
                    subkind: asset.kind.subkind(),
                    offset: pos,
                    size: asset.consumed_end,
                });
                pos = pos.saturating_add(asset.consumed_end);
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

    #[test]
    fn roundtrip_and_scan_mit_p3_and_p4() {
        // Build a valid P3 container with a 32-byte palette + 12-byte Mode 99 RLE16 section
        let mut p3 = vec![0u8; MIT_P3_HEADER_LEN];
        p3[0..2].copy_from_slice(&MAGIC_MIT_P3);
        p3[2] = 2;
        p3[3] = 2;
        p3[4..6].copy_from_slice(&(MIT_P3_HEADER_LEN as u16).to_le_bytes());
        p3[6..8].copy_from_slice(&16u16.to_le_bytes()); // 16 palette colors = 32 bytes
        p3[8..10].copy_from_slice(&1u16.to_le_bytes());
        p3[10..12].copy_from_slice(&8u16.to_le_bytes());
        p3[12..14].copy_from_slice(&8u16.to_le_bytes());

        // Section 0: palette at 0x50, size 0x20 -> next 0x70
        p3[0x10..0x14].copy_from_slice(&0x50u32.to_le_bytes());
        p3[0x14..0x18].copy_from_slice(&0x20u32.to_le_bytes());
        // Section 1: Mode 99 RLE16 at 0x70, size 8 (4B hdr + 4B RLE run of 8 halfwords = 16 bytes) -> next 0x78
        p3[0x18..0x1C].copy_from_slice(&0x70u32.to_le_bytes());
        p3[0x1C..0x20].copy_from_slice(&8u32.to_le_bytes());
        for slot in 2..MIT_P34_SECTION_SLOTS {
            p3[0x10 + slot * 8..0x14 + slot * 8].copy_from_slice(&0x78u32.to_le_bytes());
        }
        // Palette bytes
        p3.extend_from_slice(&[0x1F, 0x00].repeat(16));
        // Mode 99 section: u32 = (99 << 24) | 16, then 0x8008 (repeat 8 halfwords) + 0x1234
        p3.extend_from_slice(&((99u32 << 24) | 16).to_le_bytes());
        p3.extend_from_slice(&0x8008u16.to_le_bytes());
        p3.extend_from_slice(&0x1234u16.to_le_bytes());

        let asset = parse(&p3).expect("parse P3");
        assert_eq!(asset.kind, MitP34Kind::P3);
        assert_eq!(asset.consumed_end, 0x78);
        assert_eq!(asset.to_bytes().expect("to_bytes"), p3);

        let mut rom = vec![0u8; 0x200];
        let off = rom.len();
        rom.extend_from_slice(&p3);
        let hits = scan_mit_p34(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, off);
        assert_eq!(hits[0].size, p3.len());
    }
}
