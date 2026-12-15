//! Eighting 4bpp Column-Nibble Tile Compression (`compress.eighting-4bpp`).
//!
//! Used by Eighting GBA sprite engines (e.g. Namco/Eighting *Tekken Advance* `ATKE`) to
//! compress 8×8 4bpp GBA tiles (32 bytes per tile).
//!
//! ## Stream Format
//! Given a known `tile_count` (`1..=255` in sprite frames, up to `EIGHTING_4BPP_MAX_TILES`
//! in standalone streams):
//! - A running 4-bit palette index `cur_nib` starts at `0`.
//! - A 1-byte nibble buffer (`nib_buf`, `has_hi`) supplies 4-bit nibbles LSB-first (low nibble
//!   first, high nibble second) on demand across the entire stream.
//! - A tile-presence flag byte is read every 8 tiles (LSB-first):
//!   - Bit `0`: emit an all-zero 32-byte 4bpp tile.
//!   - Bit `1`: decode 4 byte-columns (`col = 0..4`, each covering 8 rows at offsets
//!     `row * 4 + col`):
//!     - Read `mask_lo: u8`.
//!     - If `mask_lo == 0` and the next byte is `0`: consume the second `0` byte and fill all
//!       8 rows of `col` with `(cur_nib << 4) | cur_nib`.
//!     - Otherwise:
//!       - For `row = 0..8`: if `(mask_lo >> row) & 1 != 0`, pull `cur_nib = next_nib()`;
//!         set `lo[row] = cur_nib`.
//!       - Read `mask_hi: u8`.
//!       - For `row = 0..8`: if `(mask_hi >> row) & 1 != 0`, pull `cur_nib = next_nib()`;
//!         set `hi[row] = cur_nib`.
//!       - Write `tile[row * 4 + col] = lo[row] | (hi[row] << 4)`.
//!
//! For standalone CLI framing (`decode_eighting_4bpp_framed` / `encode_eighting_4bpp_framed`),
//! a 2-byte little-endian `tile_count: u16` prefix precedes the raw bitstream.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Bytes per GBA 8×8 4bpp tile.
pub const EIGHTING_TILE_BYTES: usize = 32;

/// Maximum tiles accepted in a single Eighting 4bpp stream (`4096` tiles = `128 KiB`).
pub const EIGHTING_4BPP_MAX_TILES: usize = 4096;

/// Maximum decoded output size (`128 KiB`).
pub const EIGHTING_4BPP_MAX_OUTPUT: usize = EIGHTING_4BPP_MAX_TILES * EIGHTING_TILE_BYTES;

/// Decode statistics for an Eighting 4bpp tile stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Eighting4bppStats {
    /// Number of 4bpp tiles decoded.
    pub tile_count: usize,
    /// Number of non-zero (encoded) tiles.
    pub nonzero_tiles: usize,
    /// Exact compressed bytes consumed.
    pub consumed: usize,
    /// Decoded byte length (`tile_count * 32`).
    pub decoded_len: usize,
}

/// Decompress `tile_count` 4bpp tiles from `input[0..]` using Eighting's column-nibble codec.
pub fn decode_eighting_4bpp_with_stats(
    input: &[u8],
    tile_count: usize,
) -> Result<(DecodeOutcome, Eighting4bppStats)> {
    if tile_count == 0 || tile_count > EIGHTING_4BPP_MAX_TILES {
        return Err(Error::InvalidField {
            what: "Eighting 4bpp tile_count",
            value: tile_count as u64,
        });
    }

    let decoded_len = tile_count * EIGHTING_TILE_BYTES;
    let mut out = vec![0u8; decoded_len];
    let mut pos = 0usize;
    let mut bit_pos = 8u8;
    let mut flag_byte = 0u8;
    let mut cur_nib = 0u8;
    let mut nib_buf = 0u8;
    let mut has_hi = false;
    let mut nonzero_tiles = 0usize;

    let next_nib = |pos: &mut usize, nib_buf: &mut u8, has_hi: &mut bool| -> Result<u8> {
        if *has_hi {
            *has_hi = false;
            Ok((*nib_buf >> 4) & 0x0F)
        } else {
            let b = *input.get(*pos).ok_or(Error::Truncated {
                offset: *pos,
                needed: 1,
                available: 0,
            })?;
            *pos += 1;
            *nib_buf = b;
            *has_hi = true;
            Ok(b & 0x0F)
        }
    };

    for tile in 0..tile_count {
        if bit_pos >= 8 {
            flag_byte = *input.get(pos).ok_or(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            })?;
            pos += 1;
            bit_pos = 0;
        }

        if (flag_byte & 1) != 0 {
            nonzero_tiles += 1;
            let base = tile * EIGHTING_TILE_BYTES;
            for col in 0..4usize {
                let m_lo = *input.get(pos).ok_or(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                })?;
                pos += 1;
                if m_lo == 0 {
                    let peek = *input.get(pos).ok_or(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    })?;
                    if peek == 0 {
                        pos += 1;
                        let fill = (cur_nib << 4) | cur_nib;
                        for row in 0..8usize {
                            out[base + row * 4 + col] = fill;
                        }
                        continue;
                    }
                }

                let mut lo = [0u8; 8];
                for (row, slot) in lo.iter_mut().enumerate() {
                    if (m_lo >> row) & 1 != 0 {
                        cur_nib = next_nib(&mut pos, &mut nib_buf, &mut has_hi)?;
                    }
                    *slot = cur_nib;
                }

                let m_hi = *input.get(pos).ok_or(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                })?;
                pos += 1;
                for (row, &lo_nib) in lo.iter().enumerate() {
                    if (m_hi >> row) & 1 != 0 {
                        cur_nib = next_nib(&mut pos, &mut nib_buf, &mut has_hi)?;
                    }
                    out[base + row * 4 + col] = lo_nib | (cur_nib << 4);
                }
            }
        }

        flag_byte >>= 1;
        bit_pos += 1;
    }

    let stats = Eighting4bppStats {
        tile_count,
        nonzero_tiles,
        consumed: pos,
        decoded_len,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: pos,
        },
        stats,
    ))
}

/// Decompress `tile_count` 4bpp tiles from `input[0..]`.
pub fn decode_eighting_4bpp(input: &[u8], tile_count: usize) -> Result<DecodeOutcome> {
    decode_eighting_4bpp_with_stats(input, tile_count).map(|(o, _)| o)
}

/// Decompress a standalone CLI-framed Eighting 4bpp stream (`[tile_count: u16 LE]` + bitstream).
pub fn decode_eighting_4bpp_framed(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2,
            available: input.len(),
        });
    }
    let tile_count = usize::from(u16::from_le_bytes([input[0], input[1]]));
    if tile_count == 0 || tile_count * EIGHTING_TILE_BYTES > max_output {
        return Err(Error::InvalidField {
            what: "Eighting 4bpp framed tile_count",
            value: tile_count as u64,
        });
    }
    let mut outcome = decode_eighting_4bpp(&input[2..], tile_count)?;
    outcome.consumed += 2;
    Ok(outcome)
}

/// Compress raw 4bpp GBA tile bytes (length must be a non-zero multiple of 32) using
/// Eighting's column-nibble codec.
pub fn encode_eighting_4bpp(tiles: &[u8]) -> Result<Vec<u8>> {
    if tiles.is_empty() || !tiles.len().is_multiple_of(EIGHTING_TILE_BYTES) {
        return Err(Error::InvalidField {
            what: "Eighting 4bpp input length (must be non-zero multiple of 32)",
            value: tiles.len() as u64,
        });
    }
    let tile_count = tiles.len() / EIGHTING_TILE_BYTES;
    if tile_count > EIGHTING_4BPP_MAX_TILES {
        return Err(Error::InvalidField {
            what: "Eighting 4bpp tile_count",
            value: tile_count as u64,
        });
    }

    let mut out = Vec::with_capacity(tiles.len() / 2 + 16);
    let mut cur_nib = 0u8;
    let mut pending_nib_idx: Option<usize> = None;

    let push_nib = |out: &mut Vec<u8>, pending: &mut Option<usize>, nib: u8| {
        if let Some(idx) = *pending {
            out[idx] |= (nib & 0x0F) << 4;
            *pending = None;
        } else {
            *pending = Some(out.len());
            out.push(nib & 0x0F);
        }
    };

    for chunk_start in (0..tile_count).step_by(8) {
        let chunk_end = (chunk_start + 8).min(tile_count);
        let flag_idx = out.len();
        out.push(0);
        let mut flag = 0u8;

        for (bit, tile) in (chunk_start..chunk_end).enumerate() {
            let slice = &tiles[tile * EIGHTING_TILE_BYTES..(tile + 1) * EIGHTING_TILE_BYTES];
            if slice.iter().all(|&b| b == 0) {
                continue;
            }
            flag |= 1u8 << bit;

            for col in 0..4usize {
                let mut m_lo = 0u8;
                let mut lo_nibs = Vec::with_capacity(8);
                let saved_cur = cur_nib;
                for row in 0..8usize {
                    let nib = slice[row * 4 + col] & 0x0F;
                    if nib != cur_nib {
                        m_lo |= 1u8 << row;
                        cur_nib = nib;
                        lo_nibs.push(nib);
                    }
                }

                let mut m_hi = 0u8;
                let mut hi_nibs = Vec::with_capacity(8);
                for row in 0..8usize {
                    let nib = (slice[row * 4 + col] >> 4) & 0x0F;
                    if nib != cur_nib {
                        m_hi |= 1u8 << row;
                        cur_nib = nib;
                        hi_nibs.push(nib);
                    }
                }

                if m_lo == 0 && m_hi == 0 {
                    debug_assert_eq!(cur_nib, saved_cur);
                    out.push(0);
                    out.push(0);
                } else {
                    out.push(m_lo);
                    for nib in lo_nibs {
                        push_nib(&mut out, &mut pending_nib_idx, nib);
                    }
                    out.push(m_hi);
                    for nib in hi_nibs {
                        push_nib(&mut out, &mut pending_nib_idx, nib);
                    }
                }
            }
        }

        out[flag_idx] = flag;
    }

    Ok(out)
}

/// Compress raw 4bpp GBA tile bytes with a 2-byte LE `tile_count` prefix for CLI framing.
pub fn encode_eighting_4bpp_framed(tiles: &[u8]) -> Result<Vec<u8>> {
    let payload = encode_eighting_4bpp(tiles)?;
    let tile_count = (tiles.len() / EIGHTING_TILE_BYTES) as u16;
    let mut out = Vec::with_capacity(2 + payload.len());
    out.extend_from_slice(&tile_count.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_patterned_tiles() {
        let mut tiles = vec![0u8; 4 * EIGHTING_TILE_BYTES];
        // Tile 0: all zero
        // Tile 1: solid nibble 0x3
        tiles[32..64].fill(0x33);
        // Tile 2: gradient nibbles
        for i in 0..32 {
            tiles[64 + i] = ((i as u8) & 0x0F) | ((((i + 5) as u8) & 0x0F) << 4);
        }
        // Tile 3: all zero

        let encoded = encode_eighting_4bpp(&tiles).unwrap();
        assert!(encoded.len() < tiles.len());
        let (decoded, stats) = decode_eighting_4bpp_with_stats(&encoded, 4).unwrap();
        assert_eq!(decoded.bytes, tiles);
        assert_eq!(decoded.consumed, encoded.len());
        assert_eq!(stats.nonzero_tiles, 2);

        let framed = encode_eighting_4bpp_framed(&tiles).unwrap();
        let dec_framed = decode_eighting_4bpp_framed(&framed, EIGHTING_4BPP_MAX_OUTPUT).unwrap();
        assert_eq!(dec_framed.bytes, tiles);
        assert_eq!(dec_framed.consumed, framed.len());
    }

    #[test]
    fn rejects_truncated_stream() {
        assert!(decode_eighting_4bpp(&[0x01], 1).is_err());
        assert!(decode_eighting_4bpp(&[], 1).is_err());
        assert!(decode_eighting_4bpp(&[0x00], 0).is_err());
    }
}
