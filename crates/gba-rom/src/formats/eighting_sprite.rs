//! Eighting 4bpp Column-Nibble Compressed Sprite Frame (`studio.eighting-sprite-frame`).
//!
//! Used by Namco / Eighting *Tekken Advance* (`ATKE`, 5,535 frames / 5.11 MiB).
//!
//! ## Layout
//! - Byte `0`: `oam_count` (`1..=32`)
//! - Byte `1`: `tile_count` (`1..=255`, must equal `sum(piece.w * piece.h)`)
//! - Bytes `2..4`: bounding-box / anchor metadata (`u8`, `u8`)
//! - Bytes `4 .. 4 + oam_count * 4`: `oam_count` 4-byte OAM piece descriptors:
//!   - `[dx: i8, dy: i8, hw: u8, tile_off: u8]`
//!   - `hw` encodes GBA OAM `(height_tiles << 4) | width_tiles` where `(w, h)` is a valid
//!     GBA OAM shape/size (`0x11, 0x22, 0x44, 0x88, 0x12, 0x14, 0x24, 0x48, 0x21, 0x41,
//!     0x42, 0x84`).
//!   - `tile_off` equals the running cumulative tile offset of all preceding pieces.
//! - Bytes `4 + oam_count * 4 ..`: `compress.eighting-4bpp` bitstream decoding to exactly
//!   `tile_count * 32` bytes of 4bpp GBA tiles.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{decode_eighting_4bpp_with_stats, Eighting4bppStats};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_EIGHTING_SPRITE_FRAME};
use crate::ROM_BUS_BASE;

/// Minimum verified pointer-backed frames required in a ROM to admit Eighting sprite frames.
const MIN_ROM_FRAMES: usize = 8;

/// Maximum OAM pieces in a single Eighting sprite frame.
const MAX_OAM_COUNT: usize = 32;

/// Returns `true` iff `hw` encodes a valid GBA hardware OAM `(h_tiles << 4) | w_tiles` size.
#[must_use]
const fn is_valid_gba_oam_hw(hw: u8) -> bool {
    matches!(
        hw,
        0x11 | 0x22 | 0x44 | 0x88 | 0x12 | 0x14 | 0x24 | 0x48 | 0x21 | 0x41 | 0x42 | 0x84
    )
}

/// One OAM piece descriptor in an Eighting sprite frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EightingOamPiece {
    /// Signed X offset in pixels.
    pub dx: i8,
    /// Signed Y offset in pixels.
    pub dy: i8,
    /// Packed `(height_tiles << 4) | width_tiles`.
    pub hw: u8,
    /// Cumulative 4bpp tile offset within the frame.
    pub tile_offset: u8,
}

/// Parsed Eighting 4bpp compressed sprite frame (`studio.eighting-sprite-frame`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EightingSpriteFrame {
    /// OAM piece descriptors.
    pub pieces: Vec<EightingOamPiece>,
    /// Total 4bpp tile count (`sum(w * h)`).
    pub tile_count: u8,
    /// Header bytes 2..4 (bounding/anchor metadata).
    pub meta: [u8; 2],
    /// Decode statistics for the compressed 4bpp tile payload.
    pub stats: Eighting4bppStats,
    /// Verbatim frame bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl EightingSpriteFrame {
    /// Exact consumed byte length of this sprite frame.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this frame's 4bpp GBA tile payload.
    pub fn decode_tiles(&self) -> Result<Vec<u8>> {
        let header_len = 4 + self.pieces.len() * 4;
        let (outcome, _) =
            decode_eighting_4bpp_with_stats(&self.raw[header_len..], usize::from(self.tile_count))?;
        Ok(outcome.bytes)
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate one Eighting compressed sprite frame at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<EightingSpriteFrame> {
    if slice.len() < 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 8,
            available: slice.len(),
        });
    }
    let oam_count = usize::from(slice[0]);
    let tile_count = slice[1];
    if !(1..=MAX_OAM_COUNT).contains(&oam_count) || tile_count == 0 {
        return Err(Error::InvalidField {
            what: "Eighting sprite header counts",
            value: ((oam_count as u64) << 8) | u64::from(tile_count),
        });
    }
    let header_len = 4 + oam_count * 4;
    if header_len >= slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: header_len + 1,
            available: slice.len(),
        });
    }

    let mut pieces = Vec::with_capacity(oam_count);
    let mut running_tiles = 0usize;
    for i in 0..oam_count {
        let base = 4 + i * 4;
        let dx = slice[base] as i8;
        let dy = slice[base + 1] as i8;
        let hw = slice[base + 2];
        let tile_offset = slice[base + 3];
        if !is_valid_gba_oam_hw(hw) || usize::from(tile_offset) != running_tiles {
            return Err(Error::InvalidField {
                what: "Eighting OAM descriptor",
                value: u64::from(hw),
            });
        }
        let h = usize::from((hw >> 4) & 0x0F);
        let w = usize::from(hw & 0x0F);
        running_tiles += w * h;
        pieces.push(EightingOamPiece {
            dx,
            dy,
            hw,
            tile_offset,
        });
    }
    if running_tiles != usize::from(tile_count) {
        return Err(Error::InvalidField {
            what: "Eighting sprite tile_count mismatch",
            value: running_tiles as u64,
        });
    }

    let (outcome, stats) =
        decode_eighting_4bpp_with_stats(&slice[header_len..], usize::from(tile_count))?;
    if outcome.consumed == 0 {
        return Err(Error::InvalidField {
            what: "Eighting sprite empty compressed payload",
            value: 0,
        });
    }
    let consumed_end = header_len + outcome.consumed;
    Ok(EightingSpriteFrame {
        pieces,
        tile_count,
        meta: [slice[2], slice[3]],
        stats,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM for pointer-backed Eighting 4bpp compressed sprite frames
/// (`studio.eighting-sprite-frame`).
///
/// Requires `>= 8` validated frames whose exact decompressed end offset lands on another
/// ROM pointer target (either directly or 4-byte aligned), ensuring zero false positives
/// on non-Eighting ROMs.
pub fn scan_eighting_sprite_frames(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x10000 {
        return Vec::new();
    }

    let mut ptrs = BTreeSet::new();
    for &chunk in rom.as_chunks::<4>().0 {
        let word = u32::from_le_bytes(chunk);
        if word >= ROM_BUS_BASE {
            let off = (word - ROM_BUS_BASE) as usize;
            if off >= 0x4000 && off + 8 < rom.len() {
                ptrs.insert(off);
            }
        }
    }
    if ptrs.len() < MIN_ROM_FRAMES {
        return Vec::new();
    }

    let mut verified: Vec<(usize, usize)> = Vec::new();
    let mut exact_chain_hits = 0usize;

    for &off in &ptrs {
        let oam_count = usize::from(rom[off]);
        let tile_count = rom[off + 1];
        if !(1..=MAX_OAM_COUNT).contains(&oam_count) || tile_count == 0 {
            continue;
        }
        let header_len = 4 + oam_count * 4;
        if off + header_len >= rom.len() {
            continue;
        }
        // Fast OAM pre-check before running the decompressor.
        let mut ok = true;
        let mut running = 0usize;
        for i in 0..oam_count {
            let base = off + 4 + i * 4;
            let hw = rom[base + 2];
            let toff = rom[base + 3];
            if !is_valid_gba_oam_hw(hw) || usize::from(toff) != running {
                ok = false;
                break;
            }
            running += usize::from((hw >> 4) & 0x0F) * usize::from(hw & 0x0F);
        }
        if !ok || running != usize::from(tile_count) {
            continue;
        }

        if let Ok((outcome, _)) =
            decode_eighting_4bpp_with_stats(&rom[off + header_len..], usize::from(tile_count))
        {
            let size = header_len + outcome.consumed;
            let end = off + size;
            if end <= rom.len() && outcome.consumed > 0 {
                let chained = ptrs.contains(&end) || ptrs.contains(&align_up_4(end));
                if chained {
                    exact_chain_hits += 1;
                }
                verified.push((off, size));
            }
        }
    }

    if exact_chain_hits < MIN_ROM_FRAMES {
        return Vec::new();
    }

    // Emit non-overlapping frames in ascending offset order.
    let mut out = Vec::with_capacity(verified.len());
    let mut cursor = 0usize;
    for (off, size) in verified {
        if off < cursor {
            continue;
        }
        cursor = off + size;
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_EIGHTING_SPRITE_FRAME,
            subkind: "eighting_sprite_frame",
            offset: off,
            size,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_eighting_4bpp;

    #[test]
    fn parse_and_roundtrip_synthetic_frame() {
        let mut tiles = vec![0u8; 4 * 32];
        tiles[0..32].fill(0x21);
        tiles[64..96].fill(0x54);
        let comp = encode_eighting_4bpp(&tiles).unwrap();

        let mut frame = vec![1u8, 4u8, 0x10, 0x10, 0xF8, 0xF0, 0x22, 0x00];
        frame.extend_from_slice(&comp);

        let parsed = parse(&frame).unwrap();
        assert_eq!(parsed.consumed_end(), frame.len());
        assert_eq!(parsed.decode_tiles().unwrap(), tiles);
        assert_eq!(parsed.to_bytes().unwrap(), frame);
    }

    #[test]
    fn rejects_invalid_oam_hw() {
        let bad = [1u8, 3u8, 0, 0, 0, 0, 0x31, 0, 0, 0];
        assert!(parse(&bad).is_err());
    }
}
