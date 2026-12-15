//! Griptonite Games `0x70`-headed LZ-RLE compression codec (`compress.griptonite-lzrle`).
//!
//! Clean-room reverse-engineered from retail Griptonite Games GBA ARM IWRAM decompressors
//! (*Harry Potter and the Prisoner of Azkaban* `BHTE` @ `0x08006108`, *The Lord of the Rings:
//! The Return of the King* `BRTE` @ `0x080063cc`).
//!
//! ## Binary Format
//! - **4-byte little-endian header**:
//!   - byte `0`: magic tag `0x70`
//!   - bytes `1..4`: 24-bit little-endian expected uncompressed byte length (`header >> 8`)
//! - **Self-terminating byte-oriented token stream**:
//!   - `0x00`: End of stream (total decoded length must equal the header's uncompressed length).
//!   - `0x01..=0x3F`: Literal run of `b0` raw bytes (`1..=63`).
//!   - `0x40..=0x7F`: Short RLE fill of `(b0 & 0x3F) + 3` copies (`3..=66`) of the next byte.
//!   - `0x80..=0xFF`: 2-byte token `(b0, b1)` with `lf = b1 & 0x1F` and
//!     `arg10 = ((b0 & 0x7F) << 3) | (b1 >> 5)`:
//!     - `lf == 0`: Long RLE fill of `arg10 + 0x42` copies (`66..=1089`) of the next byte.
//!     - `lf > 0`: LZ77 back-reference of `lf + 2` bytes (`3..=33`) copied from distance
//!       `arg10` (`1..=1023`, overlapping copies permitted).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use crate::DecodeOutcome;

/// Magic tag byte for `0x70`-headed Griptonite LZ-RLE streams.
pub const MAGIC_GRIPTONITE_LZRLE: u8 = 0x70;

/// Maximum uncompressed size supported by `decode_griptonite_lzrle` by default (512 KiB).
pub const GRIPTONITE_LZRLE_MAX_OUTPUT: usize = 512 * 1024;

/// Maximum 24-bit uncompressed size representable in the 4-byte header.
const MAX_HEADER_SIZE: usize = 0x00FF_FFFF;

/// Parsed 4-byte Griptonite `0x70` LZ-RLE header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GriptoniteLzRleHeader {
    /// Expected uncompressed byte length from the 24-bit header field.
    pub uncompressed_size: usize,
}

/// Parse the 4-byte `0x70` Griptonite LZ-RLE header at `input[0..4]`.
pub fn parse_griptonite_lzrle_header(input: &[u8]) -> Result<GriptoniteLzRleHeader> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    if input[0] != MAGIC_GRIPTONITE_LZRLE {
        return Err(Error::Malformed(format!(
            "griptonite-lzrle: expected tag 0x70, got 0x{:02X}",
            input[0]
        )));
    }
    let header = u32_at(input, 0)?;
    let uncompressed_size = (header >> 8) as usize;
    Ok(GriptoniteLzRleHeader { uncompressed_size })
}

/// Decode a `0x70`-headed Griptonite LZ-RLE stream into raw bytes, tracking exact consumed bytes.
pub fn decode_griptonite_lzrle(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_griptonite_lzrle_header(input)?;
    let expected = hdr.uncompressed_size;
    if expected > max_output {
        return Err(Error::Malformed(format!(
            "griptonite-lzrle: declared size {expected} exceeds max_output {max_output}"
        )));
    }

    let mut out = Vec::with_capacity(expected.min(64 * 1024));
    let mut pos = 4usize;

    while pos < input.len() {
        let b0 = input[pos];
        pos += 1;

        if b0 == 0 {
            if out.len() != expected {
                return Err(Error::Malformed(format!(
                    "griptonite-lzrle: terminated at {} bytes, expected {expected}",
                    out.len()
                )));
            }
            return Ok(DecodeOutcome {
                bytes: out,
                consumed: pos,
            });
        }

        if (b0 & 0x80) != 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b1 = input[pos];
            pos += 1;
            let lf = (b1 & 0x1F) as usize;
            let arg10 = (((b0 & 0x7F) as usize) << 3) | ((b1 >> 5) as usize);

            if lf == 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let val = input[pos];
                pos += 1;
                let count = arg10 + 0x42;
                if out.len().saturating_add(count) > expected {
                    return Err(Error::Malformed(
                        "griptonite-lzrle: long RLE overflows declared output size".into(),
                    ));
                }
                out.resize(out.len() + count, val);
            } else {
                let count = lf + 2;
                if arg10 == 0 || arg10 > out.len() {
                    return Err(Error::Malformed(format!(
                        "griptonite-lzrle: invalid back-reference distance {arg10} at output len {}",
                        out.len()
                    )));
                }
                if out.len().saturating_add(count) > expected {
                    return Err(Error::Malformed(
                        "griptonite-lzrle: LZ77 copy overflows declared output size".into(),
                    ));
                }
                for _ in 0..count {
                    let byte = out[out.len() - arg10];
                    out.push(byte);
                }
            }
        } else if (b0 & 0x40) != 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let val = input[pos];
            pos += 1;
            let count = ((b0 & 0x3F) as usize) + 3;
            if out.len().saturating_add(count) > expected {
                return Err(Error::Malformed(
                    "griptonite-lzrle: short RLE overflows declared output size".into(),
                ));
            }
            out.resize(out.len() + count, val);
        } else {
            let count = b0 as usize;
            if pos.saturating_add(count) > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: count,
                    available: input.len().saturating_sub(pos),
                });
            }
            if out.len().saturating_add(count) > expected {
                return Err(Error::Malformed(
                    "griptonite-lzrle: literal run overflows declared output size".into(),
                ));
            }
            out.extend_from_slice(&input[pos..pos + count]);
            pos += count;
        }
    }

    Err(Error::Truncated {
        offset: pos,
        needed: 1,
        available: 0,
    })
}

/// Encode raw bytes into a `0x70`-headed Griptonite LZ-RLE stream.
pub fn encode_griptonite_lzrle(input: &[u8]) -> Result<Vec<u8>> {
    if input.len() > MAX_HEADER_SIZE {
        return Err(Error::Malformed(format!(
            "griptonite-lzrle: input length {} exceeds 24-bit header limit",
            input.len()
        )));
    }

    let mut out = Vec::with_capacity(input.len() + 8);
    let header = u32::from(MAGIC_GRIPTONITE_LZRLE) | ((input.len() as u32) << 8);
    out.extend_from_slice(&header.to_le_bytes());

    let mut pos = 0usize;
    let mut lit_start: Option<usize> = None;

    let flush_literals = |out: &mut Vec<u8>, input: &[u8], lit_start: &mut Option<usize>, end: usize| {
        if let Some(mut s) = lit_start.take() {
            while s < end {
                let chunk = (end - s).min(0x3F);
                out.push(chunk as u8);
                out.extend_from_slice(&input[s..s + chunk]);
                s += chunk;
            }
        }
    };

    while pos < input.len() {
        // 1. Measure RLE run at `pos` (up to 1089 bytes = 0x3FF + 0x42).
        let b = input[pos];
        let mut rle_len = 1usize;
        let max_rle = (input.len() - pos).min(0x3FF + 0x42);
        while rle_len < max_rle && input[pos + rle_len] == b {
            rle_len += 1;
        }

        // 2. Measure best LZ77 back-reference at `pos` (distance 1..=1023, length 3..=33).
        let mut best_lz_len = 0usize;
        let mut best_lz_dist = 0usize;
        if pos > 0 && input.len() - pos >= 3 {
            let max_dist = pos.min(1023);
            let max_len = (input.len() - pos).min(33);
            for dist in 1..=max_dist {
                if input[pos - dist] != b {
                    continue;
                }
                let mut mlen = 1usize;
                while mlen < max_len && input[pos - dist + mlen] == input[pos + mlen] {
                    mlen += 1;
                }
                if mlen > best_lz_len {
                    best_lz_len = mlen;
                    best_lz_dist = dist;
                    if best_lz_len == max_len {
                        break;
                    }
                }
            }
        }

        // Prefer RLE if >= 3 and at least as long as LZ (or saves more bytes).
        if rle_len >= 3 && rle_len >= best_lz_len {
            flush_literals(&mut out, input, &mut lit_start, pos);
            if rle_len <= 66 {
                out.push(0x40 | ((rle_len - 3) as u8));
                out.push(b);
            } else {
                let arg10 = rle_len - 0x42;
                let b0 = 0x80 | ((arg10 >> 3) as u8);
                let b1 = ((arg10 & 0x07) as u8) << 5;
                out.push(b0);
                out.push(b1);
                out.push(b);
            }
            pos += rle_len;
        } else if best_lz_len >= 3 {
            flush_literals(&mut out, input, &mut lit_start, pos);
            let lf = best_lz_len - 2;
            let b0 = 0x80 | ((best_lz_dist >> 3) as u8);
            let b1 = (((best_lz_dist & 0x07) as u8) << 5) | (lf as u8);
            out.push(b0);
            out.push(b1);
            pos += best_lz_len;
        } else {
            if lit_start.is_none() {
                lit_start = Some(pos);
            }
            pos += 1;
        }
    }

    flush_literals(&mut out, input, &mut lit_start, pos);
    out.push(0x00);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_small() {
        for data in [
            Vec::new(),
            vec![0x42],
            vec![0x00; 3],
            vec![0xAA; 66],
            vec![0xBB; 67],
            vec![0xCC; 1089],
            vec![0xDD; 1200],
        ] {
            let enc = encode_griptonite_lzrle(&data).expect("encode");
            let dec = decode_griptonite_lzrle(&enc, GRIPTONITE_LZRLE_MAX_OUTPUT).expect("decode");
            assert_eq!(dec.bytes, data);
            assert_eq!(dec.consumed, enc.len());
        }
    }

    #[test]
    fn roundtrip_mixed_lz_rle_and_literals() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&[0x00; 16]);
        payload.extend_from_slice(b"Griptonite GBA 4bpp sprite tile payload! ");
        payload.extend_from_slice(b"Griptonite GBA 4bpp sprite tile payload! ");
        payload.extend_from_slice(&[0x77; 120]);
        for i in 0u8..80 {
            payload.push(i.wrapping_mul(37).wrapping_add(11));
        }
        let enc = encode_griptonite_lzrle(&payload).expect("encode");
        assert!(enc.len() < payload.len());
        let dec = decode_griptonite_lzrle(&enc, GRIPTONITE_LZRLE_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, payload);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rejects_bad_tag_and_truncated() {
        assert!(decode_griptonite_lzrle(&[0x10, 0x10, 0x00, 0x00, 0x00], 1024).is_err());
        assert!(decode_griptonite_lzrle(&[0x70, 0x10, 0x00, 0x00, 0x00], 1024).is_err());
        assert!(decode_griptonite_lzrle(&[0x70, 0x10], 1024).is_err());
    }
}
