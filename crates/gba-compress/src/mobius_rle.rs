//! Mobius Entertainment Row-Based Scanline RLE sprite codec (`compress.mobius-rle`).
//!
//! Used by *A Sound of Thunder* (`A3QE`, `2,000+` sprite frames) to compress 4bpp GBA sprites
//! with fixed row width `row_width` (typically `4`, `8`, `16`, `32`, or `64` bytes per scanline):
//!
//! - Each scanline begins at `col = 0` and repeats until `col == row_width`:
//!   - Read `skip: u8`.
//!   - If `skip == 0xFF` at `col == 0`: end of sprite (`EOF`).
//!   - Emit `skip` transparent (`0x00`) bytes (`col += skip`, must not exceed `row_width`).
//!   - If `col == row_width`: scanline ends cleanly.
//!   - Otherwise read `lit: u8` (`lit >= 1`, `col + lit <= row_width`) and copy `lit` literal bytes.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

/// Maximum decompressed output size (`128 KiB`).
pub const MOBIUS_RLE_MAX_OUTPUT: usize = 128 * 1024;

/// Default row width in bytes for standalone CLI encoding/decoding (`32` bytes = 64px 4bpp).
pub const MOBIUS_RLE_DEFAULT_ROW_WIDTH: usize = 32;

/// Decode a Mobius row-based scanline RLE sprite stream for the given `row_width` (in bytes).
///
/// Returns `(decoded_bytes, consumed_bytes, row_count)`.
pub fn decode_mobius_rle(
    input: &[u8],
    row_width: usize,
) -> Result<(Vec<u8>, usize, usize)> {
    if row_width == 0 || row_width >= 0xFF {
        return Err(Error::InvalidField {
            what: "mobius_rle_row_width",
            value: row_width as u64,
        });
    }
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }

    let mut pos = 0usize;
    let mut rows = 0usize;
    let mut out = Vec::new();

    while pos < input.len() {
        let mut col = 0usize;
        while col < row_width {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: input.len(),
                });
            }
            let skip = input[pos] as usize;
            pos += 1;
            if skip == 0xFF {
                if col == 0 {
                    return Ok((out, pos, rows));
                }
                return Err(Error::InvalidField {
                    what: "mobius_rle_mid_row_eof",
                    value: col as u64,
                });
            }
            if col + skip > row_width {
                return Err(Error::InvalidField {
                    what: "mobius_rle_skip_overflow",
                    value: (col + skip) as u64,
                });
            }
            if out.len() + skip > MOBIUS_RLE_MAX_OUTPUT {
                return Err(Error::InvalidField {
                    what: "mobius_rle_output_limit",
                    value: (out.len() + skip) as u64,
                });
            }
            out.resize(out.len() + skip, 0);
            col += skip;
            if col == row_width {
                break;
            }
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: input.len(),
                });
            }
            let lit = input[pos] as usize;
            pos += 1;
            if lit == 0 || col + lit > row_width {
                return Err(Error::InvalidField {
                    what: "mobius_rle_invalid_lit",
                    value: lit as u64,
                });
            }
            if pos + lit > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + lit,
                    available: input.len(),
                });
            }
            if out.len() + lit > MOBIUS_RLE_MAX_OUTPUT {
                return Err(Error::InvalidField {
                    what: "mobius_rle_output_limit",
                    value: (out.len() + lit) as u64,
                });
            }
            out.extend_from_slice(&input[pos..pos + lit]);
            pos += lit;
            col += lit;
        }
        rows += 1;
    }

    Err(Error::InvalidField {
        what: "mobius_rle_missing_eof",
        value: pos as u64,
    })
}

/// Encode raw scanline bytes (length must be a multiple of `row_width`) into Mobius scanline RLE.
pub fn encode_mobius_rle(input: &[u8], row_width: usize) -> Result<Vec<u8>> {
    if row_width == 0 || row_width >= 0xFF || !input.len().is_multiple_of(row_width) {
        return Err(Error::InvalidField {
            what: "mobius_rle_input_len",
            value: input.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(input.len() + 1);
    for row in input.chunks_exact(row_width) {
        let mut col = 0usize;
        while col < row_width {
            let mut skip = 0usize;
            while col + skip < row_width && row[col + skip] == 0 {
                skip += 1;
            }
            out.push(skip as u8);
            col += skip;
            if col == row_width {
                break;
            }
            let mut lit = 0usize;
            while col + lit < row_width && row[col + lit] != 0 {
                lit += 1;
            }
            out.push(lit as u8);
            out.extend_from_slice(&row[col..col + lit]);
            col += lit;
        }
    }
    out.push(0xFF);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mobius_rle_rows() {
        let mut img = vec![0u8; 32 * 4];
        img[4] = 0x7D;
        img[32 + 3] = 0xD0;
        img[32 + 4] = 0xDD;
        img[32 + 5] = 0x07;
        // row 2 all zeros
        img[32 * 3 + 31] = 0xAA;

        let enc = encode_mobius_rle(&img, 32).expect("encode");
        let (dec, consumed, rows) = decode_mobius_rle(&enc, 32).expect("decode");
        assert_eq!(consumed, enc.len());
        assert_eq!(rows, 4);
        assert_eq!(dec, img);
    }
}
