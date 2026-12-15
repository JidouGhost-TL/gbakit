//! Mobius Entertainment 12-bit LSB-first Self-Terminating LZSS Codec (`compress.mobius-lz12`).
//!
//! Clean-room reverse-engineered from *A Sound of Thunder* (`A3QE`, Thumb decompressor at
//! `FUN_0802963a`).
//!
//! ## Wire Format
//! Headerless byte-aligned LZSS stream with LSB-first flag bytes and an explicit `0x0000` EOF token:
//! - Read a `flags: u8` control byte before every 8 items, tested LSB-first (`bit 0` through `bit 7`):
//!   - `bit == 0`: read 1 literal byte and append to output.
//!   - `bit == 1`: read `tok: u16 LE`:
//!     - `tok == 0x0000`: end of stream (exact consumed extent).
//!     - Otherwise: `dist = (tok >> 4) as usize` (`1..=4095`), `len = ((tok & 0x0F) + 3) as usize`
//!       (`3..=18`). Copy `len` bytes byte-by-byte from `out[out.len() - dist]`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed output size (`4 MiB`).
pub const MOBIUS_LZ12_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Maximum back-reference distance (`12` bits: `1..=4095`).
pub const MOBIUS_LZ12_MAX_DIST: usize = 4095;

/// Maximum back-reference match length (`(0xF) + 3 = 18`).
pub const MOBIUS_LZ12_MAX_LEN: usize = 18;

/// Exact 20-byte Thumb inner-loop signature of `FUN_0802963a` in *A Sound of Thunder* (`A3QE`,
/// offset `0x02965E`): reads `u16 LE` token, checks `tok == 0`, computes `dist = tok >> 4`.
pub const MOBIUS_LZ12_THUMB_SIG: [u8; 20] = [
    0x02, 0x78, 0x01, 0x30, 0x03, 0x78, 0x1B, 0x02, 0x1A, 0x43, 0x01, 0x30, 0x00, 0x2A, 0x2A, 0xD0,
    0x13, 0x09, 0xE1, 0x1A,
];

/// Decode-time statistics for a Mobius-LZ12 stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusLz12Stats {
    /// Exact compressed byte length consumed (up to and including the `0x0000` EOF token).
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

/// Decode a Mobius-LZ12 stream starting at `input[0]`, returning both [`DecodeOutcome`] and
/// [`MobiusLz12Stats`].
pub fn decode_mobius_lz12_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, MobiusLz12Stats)> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    let mut mask = 0x80u16;
    let mut flags = 0u8;
    let mut literals = 0usize;
    let mut matches = 0usize;

    loop {
        mask <<= 1;
        if mask == 0x100 {
            if pos >= input.len() {
                return Err(trunc(pos, 1, input.len()));
            }
            flags = input[pos];
            pos += 1;
            mask = 1;
        }

        if (u16::from(flags) & mask) == 0 {
            if pos >= input.len() {
                return Err(trunc(pos, 1, input.len()));
            }
            if out.len() >= max_output {
                return Err(Error::InvalidField {
                    what: "mobius_lz12_max_output",
                    value: (out.len() + 1) as u64,
                });
            }
            out.push(input[pos]);
            pos += 1;
            literals += 1;
        } else {
            if pos + 2 > input.len() {
                return Err(trunc(pos, 2, input.len()));
            }
            let tok = u16::from_le_bytes([input[pos], input[pos + 1]]);
            pos += 2;
            if tok == 0 {
                let decompressed_len = out.len();
                return Ok((
                    DecodeOutcome {
                        bytes: out,
                        consumed: pos,
                    },
                    MobiusLz12Stats {
                        consumed: pos,
                        decompressed_len,
                        literals,
                        matches,
                    },
                ));
            }
            let dist = (tok >> 4) as usize;
            let len = ((tok & 0x0F) + 3) as usize;
            if dist == 0 || dist > out.len() {
                return Err(Error::InvalidField {
                    what: "mobius_lz12_dist",
                    value: dist as u64,
                });
            }
            if out.len().saturating_add(len) > max_output {
                return Err(Error::InvalidField {
                    what: "mobius_lz12_max_output",
                    value: (out.len().saturating_add(len)) as u64,
                });
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
            matches += 1;
        }
    }
}

/// Decode a Mobius-LZ12 stream starting at `input[0]` into raw bytes.
pub fn decode_mobius_lz12(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_mobius_lz12_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Encode raw bytes into a valid Mobius-LZ12 stream using greedy matching over the 4095-byte
/// sliding window.
pub fn encode_mobius_lz12(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + (data.len() / 8) + 4);
    let mut pos = 0usize;

    let mut flag_idx = 0usize;
    let mut flag_byte = 0u8;
    let mut bit_pos = 0u8;

    let flush_flag = |out: &mut Vec<u8>, flag_idx: &mut usize, flag_byte: &mut u8, bit_pos: &mut u8| {
        if *bit_pos == 0 {
            *flag_idx = out.len();
            out.push(0);
        }
        let cur_bit = *bit_pos;
        *bit_pos += 1;
        if *bit_pos == 8 {
            out[*flag_idx] = *flag_byte;
            *flag_byte = 0;
            *bit_pos = 0;
        }
        cur_bit
    };

    while pos < data.len() {
        let max_len = (data.len() - pos).min(MOBIUS_LZ12_MAX_LEN);
        let max_dist = pos.min(MOBIUS_LZ12_MAX_DIST);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if max_len >= 3 && max_dist > 0 {
            let b0 = data[pos];
            let b1 = data[pos + 1];
            let b2 = data[pos + 2];
            for d in 1..=max_dist {
                if data[pos - d] == b0 && data[pos - d + 1] == b1 && data[pos - d + 2] == b2 {
                    let mut l = 3;
                    while l < max_len && data[pos - d + l] == data[pos + l] {
                        l += 1;
                    }
                    if l > best_len {
                        best_len = l;
                        best_dist = d;
                        if l == MOBIUS_LZ12_MAX_LEN {
                            break;
                        }
                    }
                }
            }
        }

        if bit_pos == 0 {
            flag_idx = out.len();
            out.push(0);
        }

        if best_len >= 3 {
            flag_byte |= 1u8 << bit_pos;
            let tok = ((best_dist as u16) << 4) | ((best_len - 3) as u16);
            out.extend_from_slice(&tok.to_le_bytes());
            pos += best_len;
        } else {
            out.push(data[pos]);
            pos += 1;
        }

        bit_pos += 1;
        if bit_pos == 8 {
            out[flag_idx] = flag_byte;
            flag_byte = 0;
            bit_pos = 0;
        }
    }

    // Emit EOF token (bit = 1, tok = 0x0000).
    let eof_bit = flush_flag(&mut out, &mut flag_idx, &mut flag_byte, &mut bit_pos);
    // Note: if bit_pos just wrapped to 0, flush_flag already wrote flag_byte without eof_bit!
    // Handle explicitly instead of relying on closure wrap:
    if bit_pos == 0 {
        out[flag_idx] |= 1u8 << eof_bit;
    } else {
        flag_byte |= 1u8 << eof_bit;
        out[flag_idx] = flag_byte;
    }
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_small() {
        for input in [
            b"".as_slice(),
            b"A",
            b"ABCDEFGH",
            b"AAAAAAAAAAAA",
            b"Mobius Entertainment LZ12 test payload! Mobius Entertainment LZ12 test payload!",
        ] {
            let enc = encode_mobius_lz12(input).expect("encode");
            let dec = decode_mobius_lz12(&enc, MOBIUS_LZ12_MAX_OUTPUT).expect("decode");
            assert_eq!(dec.bytes, input);
            assert_eq!(dec.consumed, enc.len());
        }
    }

    #[test]
    fn roundtrip_various_lengths_around_8_item_boundaries() {
        for len in 0..40usize {
            let data: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(13) ^ (i >> 2)) as u8).collect();
            let enc = encode_mobius_lz12(&data).expect("encode");
            let (dec, stats) =
                decode_mobius_lz12_with_stats(&enc, MOBIUS_LZ12_MAX_OUTPUT).expect("decode");
            assert_eq!(dec.bytes, data, "failed for len={len}");
            assert_eq!(stats.consumed, enc.len());
            assert_eq!(stats.decompressed_len, len);
        }
    }

    #[test]
    fn rejects_invalid_dist_and_truncation() {
        // Flag bit 0 = 1, tok = 0x0010 (dist=1, len=3) on empty output -> invalid dist
        assert!(decode_mobius_lz12(&[0x01, 0x10, 0x00], 1024).is_err());
        // Truncated before EOF
        assert!(decode_mobius_lz12(&[0x00, 0x41, 0x42], 1024).is_err());
    }
}
