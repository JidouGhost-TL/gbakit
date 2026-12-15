//! Helixe Studios 64-bit / 32-bit Bitmask-RLE Tile Codec (`compress.helixe-bitmask-rle`).
//!
//! Clean-room reverse-engineered from *Tak 2: The Staff of Dreams* (`BT9E`, `FUN_08002768`,
//! `FUN_08005ba0`, `FUN_080059f8`) and verified across 13+ Helixe Studios GBA titles
//! (`BCAE`, `BIQE`, `BNLE`, `BT9E`, `BJNE`, `BJUE`, `BF2E`, `B44P`, `BICE`, `BINP`, `BNEE`,
//! `AF6E`, `BX6E`).
//!
//! ## Per-Tile Wire Format
//! - **8bpp tile (`64` decoded bytes)**:
//!   - `+0x00..+0x04`: `u32 LE mask0` (MSB-first control bits for bytes `0..32`)
//!   - `+0x04..+0x08`: `u32 LE mask1` (MSB-first control bits for bytes `32..64`)
//!   - `+0x08..`: literal byte stream of length `64 - mask0.count_ones() - mask1.count_ones()`
//!   - For each bit `0..32` (MSB-first, i.e. `(mask << i) & 0x8000_0000`):
//!     - bit == `0`: read next literal byte and update `prev = lit`
//!     - bit == `1`: repeat `prev` (initialized to `0` at tile start)
//!   - In Helixe tile banks, each tile record is padded to a 4-byte boundary:
//!     `aligned_len = (8 + lit_count + 3) & !3`.
//! - **4bpp tile (`32` decoded bytes)**:
//!   - `+0x00..+0x04`: `u32 LE mask0` (MSB-first control bits for bytes `0..32`)
//!   - `+0x04..`: literal byte stream of length `32 - mask0.count_ones()`
//!   - Aligned tile record length: `aligned_len = (4 + lit_count + 3) & !3`.
//!
//! ## Standalone Stream Wire Format (for `gbakit compress`)
//! - `+0x00..+0x04`: magic `b"HXBR"`
//! - `+0x04`: `bpp` (`4` or `8`)
//! - `+0x05`: reserved (`0`)
//! - `+0x06..+0x08`: `u16 LE tile_count` (`1..=65535`)
//! - `+0x08..`: `tile_count` consecutive 4-byte-aligned Bitmask-RLE tiles.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Standalone magic header for `gbakit compress` CLI framing of Helixe Bitmask-RLE streams.
pub const MAGIC_HELIXE_BITMASK_RLE: [u8; 4] = *b"HXBR";

/// Standalone stream header length (`8` bytes).
pub const HELIXE_BITMASK_RLE_HEADER_LEN: usize = 8;

/// Maximum accepted uncompressed payload size (`2 MiB`).
pub const HELIXE_BITMASK_RLE_MAX_OUTPUT: usize = 0x0020_0000;

/// Compute the exact 4-byte-aligned compressed byte length of one 8bpp Helixe Bitmask-RLE tile.
#[must_use]
pub fn helixe_tile_8bpp_aligned_len(tile_bytes: &[u8]) -> Option<usize> {
    if tile_bytes.len() < 8 {
        return None;
    }
    let m0 = u32::from_le_bytes([tile_bytes[0], tile_bytes[1], tile_bytes[2], tile_bytes[3]]);
    let m1 = u32::from_le_bytes([tile_bytes[4], tile_bytes[5], tile_bytes[6], tile_bytes[7]]);
    let lits = 64usize - (m0.count_ones() as usize) - (m1.count_ones() as usize);
    Some((8 + lits + 3) & !3)
}

/// Compute the exact 4-byte-aligned compressed byte length of one 4bpp Helixe Bitmask-RLE tile.
#[must_use]
pub fn helixe_tile_4bpp_aligned_len(tile_bytes: &[u8]) -> Option<usize> {
    if tile_bytes.len() < 4 {
        return None;
    }
    let m0 = u32::from_le_bytes([tile_bytes[0], tile_bytes[1], tile_bytes[2], tile_bytes[3]]);
    let lits = 32usize - (m0.count_ones() as usize);
    Some((4 + lits + 3) & !3)
}

/// Decode one 32-byte half-tile (or full 4bpp tile) from a 32-bit MSB-first bitmask and literal stream.
#[inline]
fn decode_half(mask: u32, lits: &[u8], lit_pos: &mut usize, prev: &mut u8, dst: &mut [u8]) -> Result<()> {
    for (i, slot) in dst.iter_mut().enumerate().take(32) {
        if ((mask << i) & 0x8000_0000) == 0 {
            if *lit_pos >= lits.len() {
                return Err(Error::Truncated {
                    offset: *lit_pos,
                    needed: 1,
                    available: 0,
                });
            }
            *prev = lits[*lit_pos];
            *lit_pos += 1;
        }
        *slot = *prev;
    }
    Ok(())
}

/// Decode a single 8bpp (64-byte) Helixe Bitmask-RLE tile.
/// Returns `(decoded_64_bytes, aligned_consumed_bytes)`.
pub fn decode_helixe_tile_8bpp(src: &[u8]) -> Result<([u8; 64], usize)> {
    let aligned_len = helixe_tile_8bpp_aligned_len(src).ok_or(Error::Truncated {
        offset: 0,
        needed: 8,
        available: src.len(),
    })?;
    if src.len() < aligned_len {
        return Err(Error::Truncated {
            offset: 0,
            needed: aligned_len,
            available: src.len(),
        });
    }
    let m0 = u32::from_le_bytes([src[0], src[1], src[2], src[3]]);
    let m1 = u32::from_le_bytes([src[4], src[5], src[6], src[7]]);
    let mut out = [0u8; 64];
    let mut lit_pos = 8usize;
    let mut prev = 0u8;
    decode_half(m0, src, &mut lit_pos, &mut prev, &mut out[..32])?;
    decode_half(m1, src, &mut lit_pos, &mut prev, &mut out[32..64])?;
    Ok((out, aligned_len))
}

/// Decode a single 4bpp (32-byte) Helixe Bitmask-RLE tile.
/// Returns `(decoded_32_bytes, aligned_consumed_bytes)`.
pub fn decode_helixe_tile_4bpp(src: &[u8]) -> Result<([u8; 32], usize)> {
    let aligned_len = helixe_tile_4bpp_aligned_len(src).ok_or(Error::Truncated {
        offset: 0,
        needed: 4,
        available: src.len(),
    })?;
    if src.len() < aligned_len {
        return Err(Error::Truncated {
            offset: 0,
            needed: aligned_len,
            available: src.len(),
        });
    }
    let m0 = u32::from_le_bytes([src[0], src[1], src[2], src[3]]);
    let mut out = [0u8; 32];
    let mut lit_pos = 4usize;
    let mut prev = 0u8;
    decode_half(m0, src, &mut lit_pos, &mut prev, &mut out)?;
    Ok((out, aligned_len))
}

/// Encode a single 8bpp (64-byte) tile into 4-byte-aligned Helixe Bitmask-RLE form.
#[must_use]
pub fn encode_helixe_tile_8bpp(tile: &[u8; 64]) -> Vec<u8> {
    let mut m0 = 0u32;
    let mut m1 = 0u32;
    let mut lits = Vec::with_capacity(64);
    let mut prev = 0u8;
    for (i, &b) in tile[..32].iter().enumerate() {
        if b == prev {
            m0 |= 0x8000_0000 >> i;
        } else {
            lits.push(b);
            prev = b;
        }
    }
    for (i, &b) in tile[32..64].iter().enumerate() {
        if b == prev {
            m1 |= 0x8000_0000 >> i;
        } else {
            lits.push(b);
            prev = b;
        }
    }
    let aligned = (8 + lits.len() + 3) & !3;
    let mut out = Vec::with_capacity(aligned);
    out.extend_from_slice(&m0.to_le_bytes());
    out.extend_from_slice(&m1.to_le_bytes());
    out.extend_from_slice(&lits);
    out.resize(aligned, 0);
    out
}

/// Encode a single 4bpp (32-byte) tile into 4-byte-aligned Helixe Bitmask-RLE form.
#[must_use]
pub fn encode_helixe_tile_4bpp(tile: &[u8; 32]) -> Vec<u8> {
    let mut m0 = 0u32;
    let mut lits = Vec::with_capacity(32);
    let mut prev = 0u8;
    for (i, &b) in tile.iter().enumerate() {
        if b == prev {
            m0 |= 0x8000_0000 >> i;
        } else {
            lits.push(b);
            prev = b;
        }
    }
    let aligned = (4 + lits.len() + 3) & !3;
    let mut out = Vec::with_capacity(aligned);
    out.extend_from_slice(&m0.to_le_bytes());
    out.extend_from_slice(&lits);
    out.resize(aligned, 0);
    out
}

/// Decode a standalone `HXBR`-framed Helixe Bitmask-RLE tile stream.
pub fn decode_helixe_bitmask_rle(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < HELIXE_BITMASK_RLE_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HELIXE_BITMASK_RLE_HEADER_LEN,
            available: input.len(),
        });
    }
    if input[..4] != MAGIC_HELIXE_BITMASK_RLE {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(MAGIC_HELIXE_BITMASK_RLE),
            found: u32::from_le_bytes([input[0], input[1], input[2], input[3]]),
        });
    }
    let bpp = input[4];
    if bpp != 4 && bpp != 8 {
        return Err(Error::InvalidField {
            what: "helixe_bitmask_rle_bpp",
            value: u64::from(bpp),
        });
    }
    let tile_count = usize::from(u16::from_le_bytes([input[6], input[7]]));
    if tile_count == 0 {
        return Err(Error::InvalidField {
            what: "helixe_bitmask_rle_tile_count",
            value: 0,
        });
    }
    let tile_bytes = if bpp == 8 { 64 } else { 32 };
    let total_out = tile_count.saturating_mul(tile_bytes);
    let limit = max_output.min(HELIXE_BITMASK_RLE_MAX_OUTPUT);
    if total_out > limit {
        return Err(Error::Malformed(format!(
            "helixe_bitmask_rle output {total_out} exceeds limit {limit}"
        )));
    }
    let mut out = Vec::with_capacity(total_out);
    let mut pos = HELIXE_BITMASK_RLE_HEADER_LEN;
    for _ in 0..tile_count {
        if bpp == 8 {
            let (tile, used) = decode_helixe_tile_8bpp(&input[pos..])?;
            out.extend_from_slice(&tile);
            pos += used;
        } else {
            let (tile, used) = decode_helixe_tile_4bpp(&input[pos..])?;
            out.extend_from_slice(&tile);
            pos += used;
        }
    }
    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Encode raw tile data (must be a non-empty multiple of 64 bytes for 8bpp, or 32 bytes for 4bpp)
/// into a standalone `HXBR`-framed Helixe Bitmask-RLE stream (defaults to 8bpp if multiple of 64,
/// otherwise 4bpp if multiple of 32).
pub fn encode_helixe_bitmask_rle(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > HELIXE_BITMASK_RLE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "helixe_bitmask_rle_input_size",
            value: data.len() as u64,
        });
    }
    let bpp: u8 = if data.len().is_multiple_of(64) {
        8
    } else if data.len().is_multiple_of(32) {
        4
    } else {
        return Err(Error::InvalidField {
            what: "helixe_bitmask_rle_alignment",
            value: data.len() as u64,
        });
    };
    let tile_size = if bpp == 8 { 64 } else { 32 };
    let tile_count = data.len() / tile_size;
    if tile_count > usize::from(u16::MAX) {
        return Err(Error::InvalidField {
            what: "helixe_bitmask_rle_tile_count",
            value: tile_count as u64,
        });
    }
    let mut out = Vec::with_capacity(HELIXE_BITMASK_RLE_HEADER_LEN + data.len());
    out.extend_from_slice(&MAGIC_HELIXE_BITMASK_RLE);
    out.push(bpp);
    out.push(0);
    out.extend_from_slice(&(tile_count as u16).to_le_bytes());
    for chunk in data.chunks_exact(tile_size) {
        if bpp == 8 {
            let mut arr = [0u8; 64];
            arr.copy_from_slice(chunk);
            out.extend_from_slice(&encode_helixe_tile_8bpp(&arr));
        } else {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(chunk);
            out.extend_from_slice(&encode_helixe_tile_4bpp(&arr));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_8bpp_and_4bpp_tiles() {
        let mut tile8 = [0u8; 64];
        for (i, b) in tile8.iter_mut().enumerate() {
            *b = if i < 16 { 0 } else if i < 40 { 7 } else { (i as u8) ^ 0x5A };
        }
        let enc8 = encode_helixe_tile_8bpp(&tile8);
        assert_eq!(enc8.len() % 4, 0);
        let (dec8, used8) = decode_helixe_tile_8bpp(&enc8).expect("decode 8bpp");
        assert_eq!(dec8, tile8);
        assert_eq!(used8, enc8.len());

        let mut tile4 = [0u8; 32];
        for (i, b) in tile4.iter_mut().enumerate() {
            *b = if i < 10 { 0x11 } else { (i as u8).wrapping_mul(3) };
        }
        let enc4 = encode_helixe_tile_4bpp(&tile4);
        assert_eq!(enc4.len() % 4, 0);
        let (dec4, used4) = decode_helixe_tile_4bpp(&enc4).expect("decode 4bpp");
        assert_eq!(dec4, tile4);
        assert_eq!(used4, enc4.len());
    }

    #[test]
    fn roundtrip_standalone_stream() {
        let mut data = vec![0u8; 192]; // 3 x 8bpp tiles
        for (i, b) in data.iter_mut().enumerate() {
            *b = ((i / 6) as u8).wrapping_mul(11);
        }
        let enc = encode_helixe_bitmask_rle(&data).expect("encode");
        let dec = decode_helixe_bitmask_rle(&enc, HELIXE_BITMASK_RLE_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, data);
        assert_eq!(dec.consumed, enc.len());
    }
}
