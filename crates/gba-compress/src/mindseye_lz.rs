//! Mind's Eye Dynamic-Window Bitstream LZ Compression (`compress.mindseye-lz`).
//!
//! Used by Capcom / Mind's Eye Productions GBA titles (*Sheep* `AEPP` / `AHIJ`).
//!
//! ## Stream Format
//! - Header: `u32` little-endian `uncompressed_size`.
//! - Interleaved MSB-first control bitstream and byte-aligned literal stream:
//!   - Control/length/distance bits are pulled MSB-first from a 1-byte bit buffer that
//!     refills from the current input position only when its 8 bits are exhausted.
//!   - Literal bytes are read directly from the current input position (leaving remaining
//!     bits in the bit buffer intact).
//! - Dynamic distance width `dist_bits` starts at `0` (`dist_limit = 1`), and before each
//!   token grows while `dist_bits < 12 && dist_limit < out.len()` (`dist_bits += 1;
//!   dist_limit *= 2`).
//! - Per token:
//!   - Flag bit `0`: copy one literal byte from the input stream.
//!   - Flag bit `1`: back-reference:
//!     - Read interleaved `(data_bit, stop_bit)` pairs into `val = (val << 1) | data_bit`
//!       until `stop_bit == 1`. `length = val + 1`.
//!     - `db = if length == 1 && dist_bits > 5 { 5 } else { dist_bits }`.
//!     - Read `db` MSB-first bits into `dist_raw`; `distance = dist_raw + 1`.
//!     - Copy `length` bytes from `out[out.len() - distance]` (RLE overlap allowed).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Header length in bytes (`u32` LE uncompressed size).
pub const MINDSEYE_LZ_HEADER_LEN: usize = 4;

/// Maximum uncompressed output size accepted (512 KiB).
pub const MINDSEYE_LZ_MAX_OUTPUT: usize = 512 * 1024;

/// Maximum sliding-window distance bits (`2^12 = 4096`).
const MAX_DIST_BITS: u8 = 12;

/// Decode-time statistics for a Mind's Eye LZ stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MindseyeLzStats {
    /// Declared & decoded uncompressed length.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed (including 4-byte header).
    pub consumed: usize,
    /// Number of literal tokens decoded.
    pub literals: usize,
    /// Number of back-reference tokens decoded.
    pub matches: usize,
}

/// Decompress one headerless Mind's Eye LZ stream of known `out_len` starting at `input[0]`
/// and return decode stats.
///
/// Used by Mind's Eye Productions sprite banks (`studio.mindseye-sprite-bank`), where each
/// OAM sprite tile blob omits the 4-byte length prefix and derives `out_len` from the GBA
/// OAM shape/size table.
pub fn decode_mindseye_lz_raw_with_stats(
    input: &[u8],
    out_len: usize,
) -> Result<(DecodeOutcome, MindseyeLzStats)> {
    if out_len == 0 || out_len > MINDSEYE_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Mind's Eye LZ out_len",
            value: out_len as u64,
        });
    }
    decode_mindseye_lz_body(input, 0, out_len)
}

/// Decompress one headerless Mind's Eye LZ stream of known `out_len` starting at `input[0]`.
pub fn decode_mindseye_lz_raw(input: &[u8], out_len: usize) -> Result<DecodeOutcome> {
    decode_mindseye_lz_raw_with_stats(input, out_len).map(|(o, _)| o)
}

/// Decompress one Mind's Eye LZ stream starting at `input[0]` and return decode stats.
pub fn decode_mindseye_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, MindseyeLzStats)> {
    if input.len() < MINDSEYE_LZ_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MINDSEYE_LZ_HEADER_LEN,
            available: input.len(),
        });
    }
    let out_len = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if out_len == 0 || out_len > max_output.min(MINDSEYE_LZ_MAX_OUTPUT) {
        return Err(Error::InvalidField {
            what: "Mind's Eye LZ out_len",
            value: out_len as u64,
        });
    }
    decode_mindseye_lz_body(input, MINDSEYE_LZ_HEADER_LEN, out_len)
}

fn decode_mindseye_lz_body(
    input: &[u8],
    start_pos: usize,
    out_len: usize,
) -> Result<(DecodeOutcome, MindseyeLzStats)> {
    let mut pos = start_pos;
    let mut bit_buf = 0u8;
    let mut bits_left = 0u8;
    let mut out = Vec::with_capacity(out_len.min(64 * 1024));
    let mut dist_bits = 0u8;
    let mut dist_limit = 1usize;
    let mut literals = 0usize;
    let mut matches = 0usize;

    let read_bit = |pos: &mut usize, bit_buf: &mut u8, bits_left: &mut u8| -> Result<u8> {
        if *bits_left == 0 {
            *bit_buf = *input.get(*pos).ok_or(Error::Truncated {
                offset: *pos,
                needed: 1,
                available: 0,
            })?;
            *pos += 1;
            *bits_left = 8;
        }
        *bits_left -= 1;
        Ok((*bit_buf >> *bits_left) & 1)
    };

    while out.len() < out_len {
        while dist_bits < MAX_DIST_BITS && dist_limit < out.len() {
            dist_bits += 1;
            dist_limit <<= 1;
        }

        let flag = read_bit(&mut pos, &mut bit_buf, &mut bits_left)?;
        if flag == 0 {
            let lit = *input.get(pos).ok_or(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            })?;
            pos += 1;
            out.push(lit);
            literals += 1;
        } else {
            let mut val = 0usize;
            for _ in 0..20 {
                let dbit = usize::from(read_bit(&mut pos, &mut bit_buf, &mut bits_left)?);
                let sbit = read_bit(&mut pos, &mut bit_buf, &mut bits_left)?;
                val = (val << 1) | dbit;
                if sbit == 1 {
                    break;
                }
            }
            let length = val + 1;
            if length > out_len - out.len() {
                return Err(Error::InvalidField {
                    what: "Mind's Eye LZ match overrun",
                    value: length as u64,
                });
            }
            let db = if length == 1 && dist_bits > 5 {
                5
            } else {
                dist_bits
            };
            let mut dist_raw = 0usize;
            for _ in 0..db {
                let b = usize::from(read_bit(&mut pos, &mut bit_buf, &mut bits_left)?);
                dist_raw = (dist_raw << 1) | b;
            }
            let dist = dist_raw + 1;
            if dist > out.len() {
                return Err(Error::InvalidField {
                    what: "Mind's Eye LZ back-reference distance",
                    value: dist as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
            matches += 1;
        }
    }

    let stats = MindseyeLzStats {
        decoded_len: out_len,
        consumed: pos,
        literals,
        matches,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: pos,
        },
        stats,
    ))
}

/// Decompress one Mind's Eye LZ stream starting at `input[0]`.
pub fn decode_mindseye_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_mindseye_lz_with_stats(input, max_output).map(|(o, _)| o)
}

/// Compress `input` into a Mind's Eye LZ stream.
pub fn encode_mindseye_lz(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() || input.len() > MINDSEYE_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Mind's Eye LZ input length",
            value: input.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(input.len() + 16);
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());

    let mut bit_byte_idx: Option<usize> = None;
    let mut bits_used = 0u8;

    let push_bit = |out: &mut Vec<u8>, idx: &mut Option<usize>, used: &mut u8, bit: u8| {
        if idx.is_none() || *used == 8 {
            *idx = Some(out.len());
            out.push(0);
            *used = 0;
        }
        let pos = idx.unwrap();
        *used += 1;
        if bit != 0 {
            out[pos] |= 1u8 << (8 - *used);
        }
    };

    let mut i = 0usize;
    let mut dist_bits = 0u8;
    let mut dist_limit = 1usize;

    while i < input.len() {
        while dist_bits < MAX_DIST_BITS && dist_limit < i {
            dist_bits += 1;
            dist_limit <<= 1;
        }

        let max_dist = if i == 0 {
            0
        } else {
            (1usize << dist_bits).min(i)
        };
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if max_dist > 0 {
            let max_len = (input.len() - i).min(256);
            let search_dist = max_dist.min(4096);
            for d in 1..=search_dist {
                let mut l = 0usize;
                while l < max_len && input[i - d + l] == input[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = d;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        // Emit back-reference if it saves bits (>= 2 bytes, or 1 byte within 5-bit short window).
        let use_match = best_len >= 2 || (best_len == 1 && best_dist <= (1usize << dist_bits.min(5)));
        if use_match {
            push_bit(&mut out, &mut bit_byte_idx, &mut bits_used, 1);
            let val = best_len - 1;
            let nbits = if val == 0 {
                1
            } else {
                (usize::BITS - val.leading_zeros()) as usize
            };
            for shift in (0..nbits).rev() {
                let dbit = ((val >> shift) & 1) as u8;
                let sbit = u8::from(shift == 0);
                push_bit(&mut out, &mut bit_byte_idx, &mut bits_used, dbit);
                push_bit(&mut out, &mut bit_byte_idx, &mut bits_used, sbit);
            }
            let db = if best_len == 1 && dist_bits > 5 {
                5
            } else {
                dist_bits
            };
            let dist_raw = best_dist - 1;
            for shift in (0..db).rev() {
                push_bit(
                    &mut out,
                    &mut bit_byte_idx,
                    &mut bits_used,
                    ((dist_raw >> shift) & 1) as u8,
                );
            }
            i += best_len;
        } else {
            push_bit(&mut out, &mut bit_byte_idx, &mut bits_used, 0);
            out.push(input[i]);
            i += 1;
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mindseye_lz() {
        let mut data = Vec::new();
        for _ in 0..8 {
            data.extend_from_slice(b"SHEEP_MINDSEYE_LZ_TEST_0123456789_AAAAABBBBB");
        }
        let encoded = encode_mindseye_lz(&data).unwrap();
        assert!(encoded.len() < data.len());
        let (decoded, stats) = decode_mindseye_lz_with_stats(&encoded, MINDSEYE_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(decoded.bytes, data);
        assert_eq!(decoded.consumed, encoded.len());
        assert!(stats.matches >= 4);
    }

    #[test]
    fn rejects_invalid_inputs() {
        assert!(decode_mindseye_lz(&[], MINDSEYE_LZ_MAX_OUTPUT).is_err());
        assert!(decode_mindseye_lz(&[0, 0, 0, 0], MINDSEYE_LZ_MAX_OUTPUT).is_err());
        assert!(decode_mindseye_lz(&[0x10, 0, 0, 0, 0x00], MINDSEYE_LZ_MAX_OUTPUT).is_err());
    }
}
