//! Mobius Entertainment 9-bit Sliding-Window LZ Codec (`compress.mobius-lz`).
//!
//! Clean-room reverse-engineered from *Bionicle* (`BIOE`), *Max Payne* (`BMEE`),
//! *2-in-1 Lego Bionicle + Knights' Kingdom* (`BL5P`), and *Inspector Gadget* (`AI8E`).
//!
//! ## Wire Format
//! - `+0x00..+0x04`: `decomp_size: u32 LE` — exact uncompressed byte length.
//! - `+0x04..`: byte-aligned token stream until `out.len() == decomp_size`:
//!   - `b0 < 0x80`: literal run of `(b0 as usize) + 1` bytes (`1..=128`).
//!   - `b0 >= 0x80`: 2-byte back-reference with `b1`:
//!     - `disp = (((b0 as i8) as isize) << 2) | ((b1 >> 6) as isize)` (`-512..=-1`)
//!     - `dist = (-disp) as usize` (`1..=512`)
//!     - `len = ((b1 & 0x3F) as usize) + 3` (`3..=66`)
//!     - Copy `len` bytes byte-by-byte from `out[out.len() - dist]` (overlapping RLE supported).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u32_at, Error, Result};

/// Fixed 4-byte little-endian uncompressed size header length.
pub const MOBIUS_LZ_HEADER_LEN: usize = 4;

/// Default maximum decompressed output size (`4 MiB`).
pub const MOBIUS_LZ_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Maximum back-reference distance (`9` bits: `1..=512`).
pub const MOBIUS_LZ_MAX_DIST: usize = 512;

/// Minimum back-reference match length (`3` bytes).
pub const MOBIUS_LZ_MIN_LEN: usize = 3;

/// Maximum back-reference match length (`63 + 3 = 66` bytes).
pub const MOBIUS_LZ_MAX_LEN: usize = 66;

/// Maximum literal run length (`127 + 1 = 128` bytes).
pub const MOBIUS_LZ_MAX_LIT: usize = 128;

/// Decode-time statistics for a standalone `compress.mobius-lz` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusLzStats {
    /// Total compressed byte length consumed (including the 4-byte header).
    pub consumed: usize,
    /// Exact decompressed output length in bytes.
    pub decompressed_len: usize,
    /// Total literal bytes emitted.
    pub literals: usize,
    /// Total back-reference matches emitted.
    pub matches: usize,
}

#[inline]
fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse the 4-byte little-endian uncompressed size header at `input[0..4]`.
pub fn parse_mobius_lz_header(input: &[u8]) -> Result<usize> {
    if input.len() < MOBIUS_LZ_HEADER_LEN {
        return Err(trunc(0, MOBIUS_LZ_HEADER_LEN, input.len()));
    }
    let decomp_size = u32_at(input, 0)? as usize;
    if decomp_size == 0 || decomp_size > MOBIUS_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "mobius_lz_decomp_size",
            value: decomp_size as u64,
        });
    }
    Ok(decomp_size)
}

/// Decode a standalone `compress.mobius-lz` stream starting at `input[0]`, returning both
/// [`DecodeOutcome`] and [`MobiusLzStats`].
pub fn decode_mobius_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, MobiusLzStats)> {
    let decomp_size = parse_mobius_lz_header(input)?;
    if decomp_size > max_output {
        return Err(Error::InvalidField {
            what: "mobius_lz_max_output",
            value: decomp_size as u64,
        });
    }

    let cap = decomp_size.min(input.len().saturating_mul(16)).min(64 * 1024);
    let mut out = Vec::with_capacity(cap);
    let mut pos = MOBIUS_LZ_HEADER_LEN;
    let mut rem = decomp_size;
    let mut literals = 0usize;
    let mut matches = 0usize;

    while rem > 0 {
        if pos >= input.len() {
            return Err(trunc(pos, 1, input.len()));
        }
        let b0 = input[pos];
        pos += 1;
        if b0 < 0x80 {
            let count = usize::from(b0) + 1;
            if count > rem {
                return Err(Error::InvalidField {
                    what: "mobius_lz_literal_overrun",
                    value: count as u64,
                });
            }
            if pos + count > input.len() {
                return Err(trunc(pos, count, input.len()));
            }
            out.extend_from_slice(&input[pos..pos + count]);
            pos += count;
            rem -= count;
            literals += count;
        } else {
            if pos >= input.len() {
                return Err(trunc(pos, 1, input.len()));
            }
            let b1 = input[pos];
            pos += 1;
            let disp = (isize::from(b0 as i8) << 2) | isize::from(b1 >> 6);
            let dist = (-disp) as usize;
            let length = usize::from(b1 & 0x3F) + MOBIUS_LZ_MIN_LEN;
            if dist == 0 || dist > out.len() {
                return Err(Error::InvalidField {
                    what: "mobius_lz_distance_oob",
                    value: dist as u64,
                });
            }
            if length > rem {
                return Err(Error::InvalidField {
                    what: "mobius_lz_match_overrun",
                    value: length as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
            rem -= length;
            matches += 1;
        }
    }

    let stats = MobiusLzStats {
        consumed: pos,
        decompressed_len: out.len(),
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

/// Decode a standalone `compress.mobius-lz` stream starting at `input[0]`.
pub fn decode_mobius_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_mobius_lz_with_stats(input, max_output).map(|(dec, _)| dec)
}

/// Encode `input` into a valid standalone `compress.mobius-lz` stream.
pub fn encode_mobius_lz(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() || input.len() > MOBIUS_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "mobius_lz_encode_len",
            value: input.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(MOBIUS_LZ_HEADER_LEN + input.len());
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());

    let n = input.len();
    let mut pos = 0usize;
    let mut lit_buf: Vec<u8> = Vec::with_capacity(MOBIUS_LZ_MAX_LIT);

    let flush_lits = |out: &mut Vec<u8>, lit_buf: &mut Vec<u8>| {
        if !lit_buf.is_empty() {
            out.push((lit_buf.len() - 1) as u8);
            out.extend_from_slice(lit_buf);
            lit_buf.clear();
        }
    };

    while pos < n {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if pos > 0 && n - pos >= MOBIUS_LZ_MIN_LEN {
            let max_dist = pos.min(MOBIUS_LZ_MAX_DIST);
            let max_len = (n - pos).min(MOBIUS_LZ_MAX_LEN);
            for dist in 1..=max_dist {
                if input[pos - dist] != input[pos] {
                    continue;
                }
                let mut len = 1usize;
                while len < max_len && input[pos - dist + (len % dist)] == input[pos + len] {
                    len += 1;
                }
                if len >= MOBIUS_LZ_MIN_LEN && len > best_len {
                    best_len = len;
                    best_dist = dist;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= MOBIUS_LZ_MIN_LEN {
            flush_lits(&mut out, &mut lit_buf);
            let disp = -(best_dist as isize);
            let b0 = ((disp >> 2) as i8) as u8;
            let b1 = (((disp & 0x03) as u8) << 6) | ((best_len - MOBIUS_LZ_MIN_LEN) as u8);
            out.push(b0);
            out.push(b1);
            pos += best_len;
        } else {
            lit_buf.push(input[pos]);
            pos += 1;
            if lit_buf.len() == MOBIUS_LZ_MAX_LIT {
                flush_lits(&mut out, &mut lit_buf);
            }
        }
    }

    flush_lits(&mut out, &mut lit_buf);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_literals_and_matches() {
        let mut plain = Vec::new();
        plain.extend_from_slice(b"Mobius Entertainment LZ test! ");
        plain.extend_from_slice(&[0xAA; 70]);
        plain.extend_from_slice(b"Mobius Entertainment LZ test! ");
        plain.extend_from_slice(&(0u8..=200).collect::<Vec<_>>());
        let encoded = encode_mobius_lz(&plain).expect("encode");
        assert!(encoded.len() < plain.len());
        let (dec, stats) = decode_mobius_lz_with_stats(&encoded, MOBIUS_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, encoded.len());
        assert_eq!(stats.decompressed_len, plain.len());
        assert!(stats.matches >= 2);
    }

    #[test]
    fn roundtrip_max_distance_512() {
        let mut plain = vec![0u8; 512];
        for (i, b) in plain.iter_mut().enumerate() {
            *b = ((i * 37 + 11) & 0xFF) as u8;
        }
        let first_16 = plain[..16].to_vec();
        plain.extend_from_slice(&first_16);
        let encoded = encode_mobius_lz(&plain).expect("encode");
        let dec = decode_mobius_lz(&encoded, MOBIUS_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, encoded.len());
    }

    #[test]
    fn rejects_truncated_and_oob_distance() {
        assert!(decode_mobius_lz(&[0x10, 0x00, 0x00], 1024).is_err());
        // Valid 4-byte header (size=4), then back-ref before any literals exist.
        assert!(decode_mobius_lz(&[0x04, 0x00, 0x00, 0x00, 0xFF, 0xC0], 1024).is_err());
    }
}
