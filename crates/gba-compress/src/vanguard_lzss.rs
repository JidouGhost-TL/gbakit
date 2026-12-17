//! Vanguard / Bandai Okumura-style 4096-byte ring-buffer LZSS codec (`compress.vanguard-lzss`).
//!
//! Verified from Thumb disassembly (`0x08001A84` in *SD Gundam G Generation Advance*, `BGAJ`):
//! - 4096-byte ring buffer (`0x1000`), zero-initialized across `[0..=0xFED]`, initial write cursor
//!   `r = 0xFEE`.
//! - LSB-first 8-bit flag bytes (`1` = 1-byte literal, `0` = 2-byte back-reference).
//! - Back-reference `(b0, b1)`:
//!   - `ring_pos = b0 | ((b1 & 0xF0) << 4)` (`0..=4095`)
//!   - `length = (b1 & 0x0F) + 3` (`3..=18`)
//! - Input-length delimited (consumes the entire provided slice; stops cleanly at EOF).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Size of the sliding-window ring buffer (4096 bytes).
pub const VANGUARD_LZSS_RING_SIZE: usize = 4096;
/// Ring buffer index mask (`0x0FFF`).
const RING_MASK: usize = VANGUARD_LZSS_RING_SIZE - 1;
/// Initial ring buffer write position (`0xFEE`).
pub const VANGUARD_LZSS_INIT_POS: usize = 0x0FEE;
/// Maximum uncompressed output length allowed (1 MiB).
pub const VANGUARD_LZSS_MAX_OUTPUT: usize = 1024 * 1024;
/// Minimum back-reference match length.
const MIN_MATCH_LEN: usize = 3;
/// Maximum back-reference match length (`0x0F + 3`).
const MAX_MATCH_LEN: usize = 18;

/// Decode-time statistics for a `compress.vanguard-lzss` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VanguardLzssStats {
    /// Total uncompressed bytes produced.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed (always `input.len()` on success).
    pub consumed: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of back-reference tokens decoded.
    pub matches: usize,
}

/// Decompress a length-delimited `compress.vanguard-lzss` stream and return stats.
pub fn decode_vanguard_lzss_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, VanguardLzssStats)> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let cap = max_output.min(VANGUARD_LZSS_MAX_OUTPUT);
    let mut ring = [0u8; VANGUARD_LZSS_RING_SIZE];
    let mut r = VANGUARD_LZSS_INIT_POS;
    let mut flags: u32 = 0;
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(input.len().saturating_mul(2).min(cap));
    let mut literals = 0usize;
    let mut matches = 0usize;

    while pos < input.len() {
        flags >>= 1;
        if (flags & 0x0100) == 0 {
            flags = u32::from(input[pos]) | 0xFF00;
            pos += 1;
            if pos >= input.len() {
                break;
            }
        }
        if (flags & 1) != 0 {
            let b = input[pos];
            pos += 1;
            if out.len() >= cap {
                return Err(Error::ResourceLimit {
                    resource: "vanguard_lzss_max_output",
                    limit: cap as u64,
                    requested: (out.len() + 1) as u64,
                });
            }
            out.push(b);
            ring[r] = b;
            r = (r + 1) & RING_MASK;
            literals += 1;
        } else {
            if pos + 2 > input.len() {
                // Match the retail Thumb loop (`0x08001B4A: cmp r4, #0; beq done`):
                // a trailing partial token at exact input exhaustion terminates cleanly.
                pos = input.len();
                break;
            }
            let b0 = usize::from(input[pos]);
            let b1 = usize::from(input[pos + 1]);
            pos += 2;
            let ring_off = b0 | ((b1 & 0xF0) << 4);
            let length = (b1 & 0x0F) + MIN_MATCH_LEN;
            if out.len().saturating_add(length) > cap {
                return Err(Error::ResourceLimit {
                    resource: "vanguard_lzss_max_output",
                    limit: cap as u64,
                    requested: out.len().saturating_add(length) as u64,
                });
            }
            for k in 0..length {
                let b = ring[(ring_off + k) & RING_MASK];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & RING_MASK;
            }
            matches += 1;
        }
    }

    let decoded_len = out.len();
    let stats = VanguardLzssStats {
        decoded_len,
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

/// Decompress a `compress.vanguard-lzss` stream.
pub fn decode_vanguard_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_vanguard_lzss_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Compress raw bytes using `compress.vanguard-lzss` (greedy 4096-byte ring-buffer LZSS).
pub fn encode_vanguard_lzss(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() {
        return Err(Error::InvalidField {
            what: "vanguard_lzss_empty_input",
            value: 0,
        });
    }
    if data.len() > VANGUARD_LZSS_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "vanguard_lzss_max_output",
            limit: VANGUARD_LZSS_MAX_OUTPUT as u64,
            requested: data.len() as u64,
        });
    }

    let mut ring = [0u8; VANGUARD_LZSS_RING_SIZE];
    let mut r = VANGUARD_LZSS_INIT_POS;
    let mut out = Vec::with_capacity(data.len());
    let mut pos = 0usize;

    while pos < data.len() {
        let flag_idx = out.len();
        out.push(0);
        let mut flags = 0u8;

        for bit in 0..8u8 {
            if pos >= data.len() {
                break;
            }
            let max_len = (data.len() - pos).min(MAX_MATCH_LEN);
            let mut best_len = 0usize;
            let mut best_off = 0usize;

            if max_len >= MIN_MATCH_LEN {
                let first = data[pos];
                // Search up to 4095 positions behind `r` (avoiding `cand == r` self-alias).
                let mut dist = 1usize;
                while dist < VANGUARD_LZSS_RING_SIZE {
                    let cand = (r + VANGUARD_LZSS_RING_SIZE - dist) & RING_MASK;
                    if ring[cand] == first {
                        // Simulate ring copy for exact match length (handles overlap).
                        let mut mlen = 1usize;
                        while mlen < max_len {
                            let src_idx = (cand + mlen) & RING_MASK;
                            let ring_byte = if mlen >= dist {
                                data[pos + mlen - dist]
                            } else {
                                ring[src_idx]
                            };
                            if ring_byte != data[pos + mlen] {
                                break;
                            }
                            mlen += 1;
                        }
                        if mlen > best_len {
                            best_len = mlen;
                            best_off = cand;
                            if best_len == max_len {
                                break;
                            }
                        }
                    }
                    dist += 1;
                }
            }

            if best_len >= MIN_MATCH_LEN {
                let b0 = (best_off & 0xFF) as u8;
                let b1 = (((best_off >> 4) & 0xF0) | (best_len - MIN_MATCH_LEN)) as u8;
                out.push(b0);
                out.push(b1);
                for _ in 0..best_len {
                    let b = data[pos];
                    ring[r] = b;
                    r = (r + 1) & RING_MASK;
                    pos += 1;
                }
            } else {
                flags |= 1 << bit;
                let b = data[pos];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & RING_MASK;
                pos += 1;
            }
        }
        out[flag_idx] = flags;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_synthetic_tiles_and_zero_runs() {
        let mut src = Vec::new();
        src.extend_from_slice(&[0u8; 64]);
        for i in 0u8..32 {
            src.extend_from_slice(&[i, i.wrapping_mul(3), 0xAA, 0x55]);
        }
        src.extend_from_slice(&[0x12, 0x34, 0x56, 0x78].repeat(40));

        let enc = encode_vanguard_lzss(&src).expect("encode vanguard-lzss");
        assert!(enc.len() < src.len());
        let (dec, stats) =
            decode_vanguard_lzss_with_stats(&enc, VANGUARD_LZSS_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.decoded_len, src.len());
        assert!(stats.matches > 0);
    }

    #[test]
    fn rejects_empty_and_output_limit() {
        assert!(decode_vanguard_lzss(&[], 1024).is_err());
        assert!(encode_vanguard_lzss(&[]).is_err());
        let enc = encode_vanguard_lzss(&[0x42u8; 64]).expect("encode");
        assert!(decode_vanguard_lzss(&enc, 16).is_err());
    }
}
