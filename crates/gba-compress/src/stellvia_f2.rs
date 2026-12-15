//! *Uchuu no Stellvia* `"F2"` Zero-Byte Bitmask 4bpp Tile Codec (`compress.stellvia-f2`).
//!
//! Verified on *Uchuu no Stellvia* (`BUVJ`, 4,193 blocks, `~3.90 MiB` raw, `~3.61 MiB` net-new
//! dark, `4,170/4,170` pointer-referenced blocks with `0` zero-bytes in payload and `0` non-zero
//! alignment pad bytes).
//!
//! ## Format
//! - Header (4 bytes):
//!   - `[0..2]`: ASCII magic `b"F2"` (`0x46, 0x32`).
//!   - `[2..4]`: little-endian `u16` `tile_count` (`1..=4096`; output is `tile_count * 32` bytes).
//! - Body (`tile_count` interleaved 32-byte 4bpp tiles):
//!   - 4-byte little-endian `u32` `mask`: bit `i` (`(mask >> i) & 1`, `0..32`) is `1` when
//!     output byte `i` is `0x00`, and `0` when output byte `i` is read from the following
//!     non-zero payload bytes.
//!   - `mask.count_zeros()` non-zero payload bytes (every payload byte MUST be `!= 0x00`).
//! - In ROM banks, each block is followed by `0..=3` `0x00` bytes to 4-byte alignment.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u16_at, u32_at, Error, Result};

/// 2-byte magic prefix (`"F2"`).
pub const MAGIC_STELLVIA_F2: &[u8; 2] = b"F2";

/// Header length in bytes (`"F2"` + `u16` tile_count).
pub const STELLVIA_F2_HEADER_LEN: usize = 4;

/// Bytes per GBA 4bpp tile.
pub const STELLVIA_F2_TILE_BYTES: usize = 32;

/// Maximum tile count accepted (`4096` tiles = `128 KiB`).
pub const STELLVIA_F2_MAX_TILES: u16 = 4096;

/// Maximum uncompressed output (`128 KiB`).
pub const STELLVIA_F2_MAX_OUTPUT: usize = (STELLVIA_F2_MAX_TILES as usize) * STELLVIA_F2_TILE_BYTES;

/// Parsed `"F2"` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StellviaF2Header {
    /// Number of 32-byte 4bpp tiles.
    pub tile_count: u16,
    /// Expected uncompressed byte count (`tile_count * 32`).
    pub expected_output: usize,
}

/// Parse and validate a 4-byte `"F2"` header.
pub fn parse_stellvia_f2_header(input: &[u8]) -> Result<StellviaF2Header> {
    if input.len() < STELLVIA_F2_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: STELLVIA_F2_HEADER_LEN,
            available: input.len(),
        });
    }
    if &input[0..2] != MAGIC_STELLVIA_F2 {
        return Err(Error::InvalidField {
            what: "stellvia_f2_magic",
            value: u16::from_le_bytes([input[0], input[1]]) as u64,
        });
    }
    let tile_count = u16_at(input, 2)?;
    if tile_count == 0 || tile_count > STELLVIA_F2_MAX_TILES {
        return Err(Error::InvalidField {
            what: "stellvia_f2_tile_count",
            value: tile_count as u64,
        });
    }
    Ok(StellviaF2Header {
        tile_count,
        expected_output: (tile_count as usize) * STELLVIA_F2_TILE_BYTES,
    })
}

/// Decode a `"F2"` zero-byte bitmask 4bpp tile stream.
///
/// Enforces the canonical zero-masking invariant: every masked-in payload byte MUST be non-zero
/// (`!= 0x00`). Returns `consumed` equal to the exact unpadded compressed byte length.
pub fn decode_stellvia_f2(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_stellvia_f2_header(input)?;
    let limit = max_output.min(STELLVIA_F2_MAX_OUTPUT);
    if hdr.expected_output > limit {
        return Err(Error::ResourceLimit {
            resource: "stellvia_f2_output",
            limit: limit as u64,
            requested: hdr.expected_output as u64,
        });
    }

    let mut out = vec![0u8; hdr.expected_output];
    let mut pos = STELLVIA_F2_HEADER_LEN;

    for t in 0..(hdr.tile_count as usize) {
        if pos + 4 > input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 4,
                available: input.len() - pos,
            });
        }
        let mask = u32_at(input, pos)?;
        pos += 4;
        let nz = mask.count_zeros() as usize;
        if pos + nz > input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: nz,
                available: input.len() - pos,
            });
        }

        let tile_out = &mut out[t * STELLVIA_F2_TILE_BYTES..(t + 1) * STELLVIA_F2_TILE_BYTES];
        let mut p = pos;
        for (i, slot) in tile_out.iter_mut().enumerate() {
            if ((mask >> i) & 1) == 0 {
                let b = input[p];
                if b == 0 {
                    return Err(Error::InvalidField {
                        what: "stellvia_f2_zero_payload_byte",
                        value: p as u64,
                    });
                }
                *slot = b;
                p += 1;
            }
        }
        pos = p;
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Encode 4bpp tile data (a non-zero multiple of 32 bytes, up to `128 KiB`) into `"F2"` format.
pub fn encode_stellvia_f2(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty()
        || !data.len().is_multiple_of(STELLVIA_F2_TILE_BYTES)
        || data.len() > STELLVIA_F2_MAX_OUTPUT
    {
        return Err(Error::InvalidField {
            what: "stellvia_f2_encode_len",
            value: data.len() as u64,
        });
    }
    let tile_count = (data.len() / STELLVIA_F2_TILE_BYTES) as u16;
    let mut out = Vec::with_capacity(STELLVIA_F2_HEADER_LEN + data.len());
    out.extend_from_slice(MAGIC_STELLVIA_F2);
    out.extend_from_slice(&tile_count.to_le_bytes());

    for tile in data.as_chunks::<STELLVIA_F2_TILE_BYTES>().0 {
        let mut mask = 0u32;
        for (i, &b) in tile.iter().enumerate() {
            if b == 0 {
                mask |= 1u32 << i;
            }
        }
        out.extend_from_slice(&mask.to_le_bytes());
        for &b in tile {
            if b != 0 {
                out.push(b);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_retail_tile_pattern() {
        let retail: &[u8] = &[
            0x46, 0x32, 0x01, 0x00, 0xff, 0x13, 0x31, 0xfb, 0x03, 0x03, 0x30, 0xb8, 0x38, 0x30,
            0x08, 0x38, 0x83, 0x03, 0x30,
        ];
        let dec = decode_stellvia_f2(retail, STELLVIA_F2_MAX_OUTPUT).expect("decode retail");
        assert_eq!(dec.consumed, retail.len());
        assert_eq!(dec.bytes.len(), 32);

        let re = encode_stellvia_f2(&dec.bytes).expect("re-encode");
        assert_eq!(re, retail);
    }

    #[test]
    fn rejects_zero_in_payload_and_bad_headers() {
        let bad = [0x46, 0x32, 0x01, 0x00, 0xfe, 0xff, 0xff, 0xff, 0x00];
        assert!(decode_stellvia_f2(&bad, STELLVIA_F2_MAX_OUTPUT).is_err());

        let wrong_mag = [0x46, 0x33, 0x01, 0x00, 0xff, 0xff, 0xff, 0xff];
        assert!(decode_stellvia_f2(&wrong_mag, STELLVIA_F2_MAX_OUTPUT).is_err());

        let zero_tiles = [0x46, 0x32, 0x00, 0x00];
        assert!(decode_stellvia_f2(&zero_tiles, STELLVIA_F2_MAX_OUTPUT).is_err());

        assert!(encode_stellvia_f2(&[1u8; 31]).is_err());
    }
}
