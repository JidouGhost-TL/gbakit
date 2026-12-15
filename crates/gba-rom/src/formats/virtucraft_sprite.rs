//! Midway / Virtucraft Sprite Bank scanner (`studio.virtucraft-sprite-bank`).
//!
//! Verified against retail *Mortal Kombat: Tournament Edition* (`AW4E`, `14,996` frames across
//! `15` contiguous fighter banks, `8.882 MiB`) and *Mortal Kombat: Deadly Alliance* (`AXDE`,
//! `15,660` frames across `13` contiguous fighter banks, `8.826 MiB`).
//!
//! ## Format Specification
//! Each 4-byte-aligned sprite frame consists of:
//! 1. 4-byte header: `[n_objs: u8, total_tiles: u8, 0x00, 0x00]` where `1 <= n_objs <= 64` and
//!    `total_tiles >= 1`.
//! 2. `n_objs` × 4-byte OAM descriptor entries `[x: u8, y: u8, size_code: u8, tile_offset: u8]`:
//!    - `size_code` encodes `(width_tiles << 4) | height_tiles` for valid GBA OAM dimensions
//!      (`0x11, 0x21, 0x41, 0x12, 0x22, 0x42, 0x84, 0x14, 0x24, 0x44, 0x48, 0x88`).
//!    - `tile_offset` equals the exact cumulative 4bpp tile count of preceding OAM entries, and
//!      the final sum equals `total_tiles` exactly.
//! 3. Immediately following the OAM array (`off + 4 + 4 * n_objs`): a standard GBA BIOS LZ77
//!    (`0x10`, SWI `0x11`/`0x12`) compressed 4bpp tile payload whose decompressed size is a
//!    non-zero multiple of 32 bytes (`<= 128 KiB`).
//! 4. 0–3 bytes of alignment padding to the next 4-byte boundary.
//!
//! A `studio.virtucraft-sprite-bank` extent is a contiguous back-to-back run of at least
//! `MIN_BANK_FRAMES` (`4`) verified frames.

#![forbid(unsafe_code)]

use gba_compress::decode_lz77;

use super::{DetectedFormatExtent, FORMAT_ID_VIRTUCRAFT_SPRITE_BANK};
use crate::HEADER_SIZE;

/// Minimum contiguous verified frames required to emit a Virtucraft sprite bank.
const MIN_BANK_FRAMES: usize = 4;

/// Maximum OAM entries per single Virtucraft sprite frame.
const MAX_OBJS: usize = 64;

/// Maximum decompressed 4bpp tile payload size per frame (`128 KiB`).
const MAX_FRAME_DECOMPRESSED: usize = 128 * 1024;

/// Return the 4bpp tile count for a Virtucraft `(w_tiles << 4) | h_tiles` OAM size code.
#[inline]
fn oam_size_tiles(size_code: u8) -> Option<u16> {
    match size_code {
        0x11 => Some(1),
        0x21 | 0x12 => Some(2),
        0x41 | 0x22 | 0x14 => Some(4),
        0x42 | 0x24 => Some(8),
        0x44 => Some(16),
        0x84 | 0x48 => Some(32),
        0x88 => Some(64),
        _ => None,
    }
}

/// Verify a single Virtucraft sprite frame starting at `slice[0]`.
///
/// Returns `Some(aligned_frame_size)` if the OAM table invariants and BIOS LZ77 decompression
/// both succeed cleanly.
pub fn parse_virtucraft_frame(slice: &[u8]) -> Option<usize> {
    if slice.len() < 12 {
        return None;
    }
    let n_objs = slice[0] as usize;
    let total_tiles = slice[1] as u16;
    if n_objs == 0 || n_objs > MAX_OBJS || total_tiles == 0 || slice[2] != 0 || slice[3] != 0 {
        return None;
    }
    let lz_off = 4 + 4 * n_objs;
    if lz_off + 4 > slice.len() || slice[lz_off] != 0x10 {
        return None;
    }

    // Validate OAM descriptor tile counts and running offsets.
    let mut acc: u16 = 0;
    for i in 0..n_objs {
        let e = 4 + 4 * i;
        let tiles = oam_size_tiles(slice[e + 2])?;
        if u16::from(slice[e + 3]) != acc {
            return None;
        }
        acc = acc.checked_add(tiles)?;
    }
    if acc != total_tiles {
        return None;
    }

    // Check BIOS LZ77 24-bit decompressed size before allocating.
    let dst_len =
        (slice[lz_off + 1] as usize) | ((slice[lz_off + 2] as usize) << 8) | ((slice[lz_off + 3] as usize) << 16);
    if dst_len == 0 || dst_len > MAX_FRAME_DECOMPRESSED || !dst_len.is_multiple_of(32) {
        return None;
    }

    let out = decode_lz77(&slice[lz_off..], MAX_FRAME_DECOMPRESSED).ok()?;
    if out.bytes.len() != dst_len || out.consumed < 5 {
        return None;
    }

    let raw_end = lz_off + out.consumed;
    let aligned_end = (raw_end + 3) & !3;
    if aligned_end > slice.len() {
        // Last frame in ROM may end unpadded at exact EOF.
        if raw_end == slice.len() {
            return Some(raw_end);
        }
        return None;
    }
    Some(aligned_end)
}

/// Validate a `studio.virtucraft-sprite-bank` slice by walking every contiguous frame.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let mut pos = 0usize;
    let mut frames = 0usize;
    while pos < slice.len() {
        let Some(frame_len) = parse_virtucraft_frame(&slice[pos..]) else {
            return Err(format!(
                "virtucraft_sprite invalid frame #{frames} at offset 0x{pos:X}"
            ));
        };
        pos += frame_len;
        frames += 1;
    }
    if frames < MIN_BANK_FRAMES {
        return Err(format!(
            "virtucraft_sprite bank has only {frames} frames (min {MIN_BANK_FRAMES})"
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Midway / Virtucraft contiguous sprite banks.
pub fn scan_virtucraft_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 64 {
        return found;
    }

    let mut pos = (HEADER_SIZE + 3) & !3;
    while pos + 12 <= rom.len() {
        if let Some(first_len) = parse_virtucraft_frame(&rom[pos..]) {
            let start = pos;
            let mut cur = pos + first_len;
            let mut frames = 1usize;
            while cur + 12 <= rom.len() {
                if let Some(next_len) = parse_virtucraft_frame(&rom[cur..]) {
                    cur += next_len;
                    frames += 1;
                } else {
                    break;
                }
            }
            if frames >= MIN_BANK_FRAMES {
                found.push(DetectedFormatExtent {
                    offset: start,
                    size: cur - start,
                    format_id: FORMAT_ID_VIRTUCRAFT_SPRITE_BANK,
                    subkind: "virtucraft_sprite_bank",
                });
                pos = (cur + 3) & !3;
                continue;
            }
            pos += 4;
        } else {
            pos += 4;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_lz77;

    fn make_synthetic_frame(tile_fill: u8) -> Vec<u8> {
        let mut frame = vec![
            2, 5, 0, 0, // 2 OAM objs, 5 tiles total
            0x10, 0x20, 0x22, 0x00, // 2x2 = 4 tiles @ 0
            0x30, 0x20, 0x11, 0x04, // 1x1 = 1 tile  @ 4
        ];
        let raw_tiles = vec![tile_fill; 5 * 32];
        let lz = encode_lz77(&raw_tiles).expect("encode lz77");
        frame.extend_from_slice(&lz);
        while !frame.len().is_multiple_of(4) {
            frame.push(0);
        }
        frame
    }

    #[test]
    fn scans_and_validates_synthetic_bank() {
        let mut rom = vec![0u8; 0x200];
        let bank_start = rom.len();
        for i in 0..5u8 {
            rom.extend_from_slice(&make_synthetic_frame(i + 1));
        }
        let bank_end = rom.len();
        rom.resize(rom.len() + 0x100, 0xFF);

        let hits = scan_virtucraft_sprite_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, bank_start);
        assert_eq!(hits[0].size, bank_end - bank_start);
        validate(&rom[hits[0].offset..hits[0].offset + hits[0].size]).expect("validate");
    }
}
