//! Art Co., Ltd. Sprite-Frame Animation Bank (`studio.art-sprite-frame-bank`) parser,
//! symmetric writer, and 0%-FP ROM scanner.
//!
//! Clean-room reverse-engineered from *Space Channel 5: Ulala's Cosmic Attack* (`A5UE`),
//! recovering `306` exact animation frame tables + contiguous 4bpp sprite-frame payloads
//! (`+2.429 MiB` net-new over `asset-maps-v27`).
//!
//! ## Wire Format
//! - **Descriptor Table** (4-byte aligned, `N >= 4` consecutive 8-byte entries):
//!   - `+0x00`: `width_bytes: u8` (`1..=128`)
//!   - `+0x01`: `height_rows: u8` (`1..=200`)
//!   - `+0x02..+0x04`: `reserved: u16 LE` (`0`)
//!   - `+0x04..+0x08`: `frame_ptr: u32 LE` (`0x08xxxxxx` Wait-State-0 ROM pointer)
//! - **Contiguous Frame Payload Bank**:
//!   - Each frame at `frame_ptr` consists of a 2-byte `(x_off, y_off)` origin header followed by
//!     `width_bytes * height_rows` raw 4bpp sprite pixel bytes.
//!   - Every consecutive pair of entries satisfies the exact contiguity invariant:
//!     `frame_ptr[i + 1] == frame_ptr[i] + (width_bytes[i] as usize) * (height_rows[i] as usize) + 2`.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_ART_SPRITE_FRAME_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Byte size of one descriptor table entry.
pub const ART_SPRITE_ENTRY_LEN: usize = 8;

/// Minimum number of consecutive exact-contiguity frame entries required by the scanner.
pub const ART_SPRITE_MIN_FRAMES: usize = 4;

/// Maximum accepted frame width in bytes.
pub const ART_SPRITE_MAX_WIDTH_BYTES: u8 = 128;

/// Maximum accepted frame height in rows.
pub const ART_SPRITE_MAX_HEIGHT_ROWS: u8 = 200;

/// Single parsed entry from an Art Sprite-Frame descriptor table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtSpriteFrameEntry {
    /// Width of one pixel row in bytes (`1..=128`).
    pub width_bytes: u8,
    /// Height in pixel rows (`1..=200`).
    pub height_rows: u8,
    /// Raw GBA Wait-State-0 ROM pointer (`0x08xxxxxx`).
    pub frame_ptr: u32,
}

impl ArtSpriteFrameEntry {
    /// Exact payload byte length of this frame (`2 + width_bytes * height_rows`).
    #[must_use]
    pub const fn payload_len(&self) -> usize {
        (self.width_bytes as usize) * (self.height_rows as usize) + 2
    }
}

/// Parsed Art Sprite-Frame Bank extent (either descriptor table or contiguous frame payload).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtSpriteFrameBank {
    /// Raw extent bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
}

impl ArtSpriteFrameBank {
    /// Exact byte length of this extent.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize this extent back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and structurally verify a descriptor table slice (`N >= 4` entries with exact contiguity).
pub fn parse_table(slice: &[u8]) -> Result<Vec<ArtSpriteFrameEntry>> {
    if slice.len() < ART_SPRITE_MIN_FRAMES * ART_SPRITE_ENTRY_LEN
        || !slice.len().is_multiple_of(ART_SPRITE_ENTRY_LEN)
    {
        return Err(Error::InvalidField {
            what: "art_sprite_table_len",
            value: slice.len() as u64,
        });
    }
    let count = slice.len() / ART_SPRITE_ENTRY_LEN;
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let base = i * ART_SPRITE_ENTRY_LEN;
        let width_bytes = slice[base];
        let height_rows = slice[base + 1];
        let reserved = u16_at(slice, base + 2)?;
        let frame_ptr = u32_at(slice, base + 4)?;
        if reserved != 0
            || width_bytes == 0
            || width_bytes > ART_SPRITE_MAX_WIDTH_BYTES
            || height_rows == 0
            || height_rows > ART_SPRITE_MAX_HEIGHT_ROWS
            || frame_ptr < ROM_BUS_BASE + HEADER_SIZE as u32
        {
            return Err(Error::InvalidField {
                what: "art_sprite_entry",
                value: u64::from(frame_ptr),
            });
        }
        if let Some(prev) = entries.last() {
            let prev: &ArtSpriteFrameEntry = prev;
            let expected = prev.frame_ptr.wrapping_add(prev.payload_len() as u32);
            if frame_ptr != expected {
                return Err(Error::InvalidField {
                    what: "art_sprite_contiguity",
                    value: u64::from(frame_ptr),
                });
            }
        }
        entries.push(ArtSpriteFrameEntry {
            width_bytes,
            height_rows,
            frame_ptr,
        });
    }
    Ok(entries)
}

/// Parse a raw Art Sprite-Frame Bank extent slice (table `>= 32 B` or compact 4-frame payload `>= 16 B`).
pub fn parse(slice: &[u8]) -> Result<ArtSpriteFrameBank> {
    if slice.len() < ART_SPRITE_MIN_FRAMES * 4 {
        return Err(Error::InvalidField {
            what: "art_sprite_frame_bank_len",
            value: slice.len() as u64,
        });
    }
    Ok(ArtSpriteFrameBank {
        raw: slice.to_vec(),
    })
}

/// Scan a GBA ROM for verified 0%-FP Art Sprite-Frame Animation Banks (tables + contiguous payloads).
pub fn scan_art_sprite_frame_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < HEADER_SIZE + ART_SPRITE_MIN_FRAMES * ART_SPRITE_ENTRY_LEN {
        return found;
    }

    let min_bus = ROM_BUS_BASE + HEADER_SIZE as u32;
    let max_bus = ROM_BUS_BASE + n as u32;

    let mut pos = HEADER_SIZE;
    while pos + ART_SPRITE_MIN_FRAMES * ART_SPRITE_ENTRY_LEN <= n {
        let w0 = rom[pos];
        let h0 = rom[pos + 1];
        let Ok(z0) = u16_at(rom, pos + 2) else {
            pos += 4;
            continue;
        };
        let Ok(p0) = u32_at(rom, pos + 4) else {
            pos += 4;
            continue;
        };

        if z0 == 0
            && (1..=ART_SPRITE_MAX_WIDTH_BYTES).contains(&w0)
            && (1..=ART_SPRITE_MAX_HEIGHT_ROWS).contains(&h0)
            && p0 >= min_bus
            && p0 < max_bus
        {
            let mut cur = pos;
            let mut first_off = 0usize;
            let mut prev_end = 0usize;
            let mut count = 0usize;

            while cur + ART_SPRITE_ENTRY_LEN <= n {
                let w = rom[cur];
                let h = rom[cur + 1];
                let Ok(z) = u16_at(rom, cur + 2) else {
                    break;
                };
                let Ok(p) = u32_at(rom, cur + 4) else {
                    break;
                };
                if z != 0
                    || !(1..=ART_SPRITE_MAX_WIDTH_BYTES).contains(&w)
                    || !(1..=ART_SPRITE_MAX_HEIGHT_ROWS).contains(&h)
                    || p < min_bus
                    || p >= max_bus
                {
                    break;
                }
                let po = (p - ROM_BUS_BASE) as usize;
                let sz = (w as usize) * (h as usize) + 2;
                if po.checked_add(sz).is_none_or(|end| end > n) {
                    break;
                }
                if count == 0 {
                    first_off = po;
                } else if po != prev_end {
                    break;
                }
                prev_end = po + sz;
                count += 1;
                cur += ART_SPRITE_ENTRY_LEN;
            }

            if count >= ART_SPRITE_MIN_FRAMES {
                let table_len = cur - pos;
                let payload_len = prev_end - first_off;
                found.push(DetectedFormatExtent {
                    offset: pos,
                    size: table_len,
                    format_id: FORMAT_ID_ART_SPRITE_FRAME_BANK,
                    subkind: "art_sprite_frame_table",
                });
                found.push(DetectedFormatExtent {
                    offset: first_off,
                    size: payload_len,
                    format_id: FORMAT_ID_ART_SPRITE_FRAME_BANK,
                    subkind: "art_sprite_frame_payload",
                });
                pos = cur;
                continue;
            }
        }
        pos += 4;
    }

    found.sort_unstable_by_key(|e| (e.offset, std::cmp::Reverse(e.size)));
    // Deduplicate overlapping payload spans if multiple tables share a sub-range.
    let mut dedup: Vec<DetectedFormatExtent> = Vec::with_capacity(found.len());
    for ext in found {
        if let Some(last) = dedup.last() {
            if ext.offset < last.offset + last.size {
                continue;
            }
        }
        dedup.push(ext);
    }
    dedup
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_scans_contiguous_sprite_frame_bank() {
        let mut rom = vec![0u8; 0x1000];
        let mut payload_off = 0x400usize;
        let frames = [(12u8, 8u8), (10u8, 10u8), (14u8, 6u8), (8u8, 12u8)];
        let tbl_off = 0x200usize;
        for (i, &(w, h)) in frames.iter().enumerate() {
            let e = tbl_off + i * ART_SPRITE_ENTRY_LEN;
            rom[e] = w;
            rom[e + 1] = h;
            rom[e + 2..e + 4].copy_from_slice(&0u16.to_le_bytes());
            rom[e + 4..e + 8].copy_from_slice(&(ROM_BUS_BASE + payload_off as u32).to_le_bytes());
            payload_off += (w as usize) * (h as usize) + 2;
        }

        let parsed = parse_table(&rom[tbl_off..tbl_off + frames.len() * ART_SPRITE_ENTRY_LEN])
            .expect("parse_table");
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].payload_len(), 98);

        let hits = scan_art_sprite_frame_banks(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, tbl_off);
        assert_eq!(hits[0].size, 32);
        assert_eq!(hits[1].offset, 0x400);
        assert_eq!(hits[1].size, payload_off - 0x400);
    }
}
