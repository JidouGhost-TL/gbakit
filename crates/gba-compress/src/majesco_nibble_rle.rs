//! Majesco / Digital Factory 8-slice 4bpp Nibble-RLE codec (`compress.majesco-nibble-rle`).
//!
//! Used by *Boxing Fever* (`ABOE`, `1,004` sprite frames, `4.332 MiB`) to compress 8×8 4bpp
//! GBA sprite tiles. Each frame is split into 8 independent row-slices (slice `r` in `0..8`
//! encodes pixel row `r` across all tiles in the frame):
//!
//! - Each input byte `b` splits into `run = b >> 4` (`0..=15`) and `color = b & 0x0F` (`0..=15`).
//! - `run == 0` terminates the current row-slice.
//! - `run in 1..=15` appends `run` 4bpp pixels of palette index `color`.
//! - Every slice must emit the exact same non-zero multiple of 8 pixels (`tile_count * 8`).
//! - The 8 slices interleave into standard GBA 8×8 4bpp tile layout (`tile_count * 32` bytes),
//!   where each tile row is 4 bytes (8 pixels, low nibble = left pixel, high nibble = right pixel).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

/// Number of tile-row slices per frame (8 rows per 8×8 GBA tile).
pub const MAJESCO_NIBBLE_RLE_SLICES: usize = 8;

/// Maximum decompressed output size (`1 MiB`, `32,768` 4bpp tiles).
pub const MAJESCO_NIBBLE_RLE_MAX_OUTPUT: usize = 1024 * 1024;

/// Maximum tiles per single sprite frame (`32,768`).
pub const MAJESCO_NIBBLE_RLE_MAX_TILES: usize = MAJESCO_NIBBLE_RLE_MAX_OUTPUT / 32;

/// Decode a Majesco 8-slice 4bpp nibble-RLE stream into standard GBA 8×8 4bpp tiles.
///
/// Returns `(decoded_tiles, consumed_bytes)`.
pub fn decode_majesco_nibble_rle(input: &[u8]) -> Result<(Vec<u8>, usize)> {
    if input.len() < MAJESCO_NIBBLE_RLE_SLICES * 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: MAJESCO_NIBBLE_RLE_SLICES * 2,
            available: input.len(),
        });
    }

    let mut pos = 0usize;
    let mut slices: [Vec<u8>; MAJESCO_NIBBLE_RLE_SLICES] = Default::default();
    let mut expected_pixels: Option<usize> = None;

    for slice_buf in &mut slices {
        let mut pixels = 0usize;
        loop {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: input.len(),
                });
            }
            let b = input[pos];
            pos += 1;
            let run = (b >> 4) as usize;
            if run == 0 {
                break;
            }
            let color = b & 0x0F;
            let new_pixels = pixels + run;
            if new_pixels > MAJESCO_NIBBLE_RLE_MAX_TILES * 8 {
                return Err(Error::InvalidField {
                    what: "majesco_nibble_rle_output_limit",
                    value: new_pixels as u64,
                });
            }
            if let Some(exp) = expected_pixels {
                if new_pixels > exp {
                    return Err(Error::InvalidField {
                        what: "majesco_nibble_rle_slice_overflow",
                        value: new_pixels as u64,
                    });
                }
            }
            slice_buf.resize(new_pixels, color);
            pixels = new_pixels;
        }

        if pixels == 0 || !pixels.is_multiple_of(8) {
            return Err(Error::InvalidField {
                what: "majesco_nibble_rle_slice_pixels",
                value: pixels as u64,
            });
        }
        match expected_pixels {
            None => expected_pixels = Some(pixels),
            Some(exp) if exp != pixels => {
                return Err(Error::InvalidField {
                    what: "majesco_nibble_rle_slice_mismatch",
                    value: pixels as u64,
                });
            }
            Some(_) => {}
        }
    }

    let total_pixels = expected_pixels.unwrap_or(0);
    let tile_count = total_pixels / 8;
    let mut out = vec![0u8; tile_count * 32];

    for tile in 0..tile_count {
        for (row, slice_buf) in slices.iter().enumerate() {
            let px_base = tile * 8;
            let out_base = tile * 32 + row * 4;
            for pair in 0..4 {
                let lo = slice_buf[px_base + pair * 2] & 0x0F;
                let hi = slice_buf[px_base + pair * 2 + 1] & 0x0F;
                out[out_base + pair] = lo | (hi << 4);
            }
        }
    }

    Ok((out, pos))
}

/// Encode standard GBA 8×8 4bpp tiles into a Majesco 8-slice 4bpp nibble-RLE stream.
pub fn encode_majesco_nibble_rle(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() || !input.len().is_multiple_of(32) {
        return Err(Error::InvalidField {
            what: "majesco_nibble_rle_input_len",
            value: input.len() as u64,
        });
    }
    let tile_count = input.len() / 32;
    let mut out = Vec::with_capacity(input.len());

    for row in 0..MAJESCO_NIBBLE_RLE_SLICES {
        let mut cur_color: Option<u8> = None;
        let mut cur_run: u8 = 0;

        for tile in 0..tile_count {
            let row_base = tile * 32 + row * 4;
            for pair in 0..4 {
                let byte = input[row_base + pair];
                for px in [byte & 0x0F, byte >> 4] {
                    match cur_color {
                        Some(c) if c == px && cur_run < 15 => {
                            cur_run += 1;
                        }
                        Some(c) => {
                            out.push((cur_run << 4) | c);
                            cur_color = Some(px);
                            cur_run = 1;
                        }
                        None => {
                            cur_color = Some(px);
                            cur_run = 1;
                        }
                    }
                }
            }
        }

        if let Some(c) = cur_color {
            out.push((cur_run << 4) | c);
        }
        out.push(0x00);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_single_blank_tile() {
        // Matches ABOE entry [8] @ 0x085884: 8 slices of `80 00`.
        let encoded = [
            0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00,
            0x80, 0x00,
        ];
        let (decoded, consumed) = decode_majesco_nibble_rle(&encoded).expect("decode blank tile");
        assert_eq!(consumed, 16);
        assert_eq!(decoded, vec![0u8; 32]);
        let reencoded = encode_majesco_nibble_rle(&decoded).expect("encode blank tile");
        assert_eq!(reencoded, encoded);
    }

    #[test]
    fn roundtrip_patterned_tiles() {
        let mut tiles = Vec::with_capacity(32 * 5);
        for i in 0..(32 * 5) {
            tiles.push(((i * 7) & 0xFF) as u8);
        }
        let encoded = encode_majesco_nibble_rle(&tiles).expect("encode");
        let (decoded, consumed) = decode_majesco_nibble_rle(&encoded).expect("decode");
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded, tiles);
    }

    #[test]
    fn rejects_mismatched_slice_lengths() {
        let bad = [
            0x80, 0x00, 0x41, 0x42, 0x43, 0x00, // 12 pixels != 8
            0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00,
        ];
        assert!(decode_majesco_nibble_rle(&bad).is_err());
    }
}
