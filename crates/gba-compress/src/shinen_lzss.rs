//! Shin'en Multimedia `u32_le`-length-prefixed Okumura 4096-byte ring-buffer LZSS codec
//! (`compress.shinen-lzss`).
//!
//! ## Ghidra Verification
//! Verified clean-room from retail Shin'en Multimedia GBA decompilations:
//! - *Maya the Bee: The Great Adventure* (`ABVP-r0-29ccfdb57d52e707`): `FUN_08002c14` (32-bit
//!   word writer) and `FUN_08002d7c` (16-bit halfword VRAM writer).
//!   - Literal pool constants: `DAT_08002c68 = 0x0000_0FEE` (`r` init / ring prefill length),
//!     `DAT_08002d78 = 0x0000_0FFF` (ring mask `4095`).
//! - Also verified across *Maya the Bee: Sweet Gold* (`BEEP`), *Iridion 3D* (`AI3E`), and
//!   *Iridion II* (`AI2E`).
//!
//! ## Binary Wire Format
//! - `+0x00`: `comp_len: u32` (little-endian) — exact compressed payload byte length following
//!   the 4-byte header (`total_bytes = 4 + comp_len`).
//! - `+0x04..+0x04+comp_len`: Classic Okumura `LZSS.C` stream:
//!   - 4096-byte sliding ring buffer, positions `0..0x0FEE` initialized to `0x20`, write cursor
//!     `r = 0x0FEE`.
//!   - 1-byte LSB-first flag blocks (`flags = byte | 0xFF00`, shifted right by 1 per token):
//!     - bit `1` → 1 literal byte written to output and `ring[r]`, `r = (r + 1) & 0x0FFF`.
//!     - bit `0` → 2-byte match `(b1, b2)`:
//!       `pos = b1 | ((b2 & 0xF0) << 4)`, `len = (b2 & 0x0F) + 3`.
//!       Copies `len` bytes from `ring[(pos + k) & 0x0FFF]` to output and `ring[r]`.
//!   - Terminates cleanly when the input cursor reaches `4 + comp_len`.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use crate::DecodeOutcome;

/// Length of the `u32_le` compressed-size header in bytes.
pub const SHINEN_LZSS_HEADER_LEN: usize = 4;

/// Okumura LZSS ring buffer size (`4096` bytes).
pub const SHINEN_LZSS_RING_SIZE: usize = 4096;

/// Ring buffer bitmask (`0x0FFF`).
pub const SHINEN_LZSS_RING_MASK: usize = SHINEN_LZSS_RING_SIZE - 1;

/// Initial ring buffer write position (`0x0FEE = 4078`).
pub const SHINEN_LZSS_INIT_POS: usize = 0x0FEE;

/// Initial ring buffer fill byte (`0x20`).
pub const SHINEN_LZSS_INIT_FILL: u8 = 0x20;

/// Maximum match length (`18` bytes: `(0x0F) + 3`).
pub const SHINEN_LZSS_MAX_MATCH: usize = 18;

/// Minimum match length (`3` bytes).
pub const SHINEN_LZSS_MIN_MATCH: usize = 3;

/// Default maximum decompressed output size (`256 KiB`).
pub const SHINEN_LZSS_MAX_OUTPUT: usize = 256 * 1024;

/// Detailed decode outcome including structural telemetry for 0%-FP ROM scanning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShinenLzssDecodeResult {
    /// Standard decompressed bytes and exact consumed byte count (`4 + comp_len`).
    pub outcome: DecodeOutcome,
    /// Number of LZ back-reference tokens decoded.
    pub match_count: usize,
    /// Number of literal bytes decoded.
    pub literal_count: usize,
    /// Number of match bytes read from unwritten (`0x20`-initialized) ring positions.
    pub uninit_ring_reads: usize,
}

/// Parse the 4-byte `u32_le` compressed payload length header.
pub fn parse_shinen_lzss_comp_len(input: &[u8]) -> Result<usize> {
    if input.len() < SHINEN_LZSS_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: SHINEN_LZSS_HEADER_LEN,
            available: input.len(),
        });
    }
    let comp_len = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if comp_len == 0 {
        return Err(Error::InvalidField {
            what: "shinen_lzss_comp_len",
            value: 0,
        });
    }
    let total = SHINEN_LZSS_HEADER_LEN
        .checked_add(comp_len)
        .ok_or(Error::InvalidField {
            what: "shinen_lzss_comp_len",
            value: comp_len as u64,
        })?;
    if total > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total,
            available: input.len(),
        });
    }
    Ok(comp_len)
}

/// Decompress a `compress.shinen-lzss` stream with full telemetry and an optional early-abort
/// bound on unwritten (`0x20`) ring buffer reads (`max_uninit`).
pub fn decode_shinen_lzss_with_limits(
    input: &[u8],
    max_output: usize,
    max_uninit: usize,
) -> Result<ShinenLzssDecodeResult> {
    let comp_len = parse_shinen_lzss_comp_len(input)?;
    let end = SHINEN_LZSS_HEADER_LEN + comp_len;

    let mut ring = [SHINEN_LZSS_INIT_FILL; SHINEN_LZSS_RING_SIZE];
    let mut r = SHINEN_LZSS_INIT_POS;
    let mut pos = SHINEN_LZSS_HEADER_LEN;
    let mut flags: u32 = 0;

    let mut out = Vec::with_capacity(comp_len.min(4096).min(max_output));
    let mut match_count = 0usize;
    let mut literal_count = 0usize;
    let mut uninit_ring_reads = 0usize;

    while pos < end {
        flags >>= 1;
        if (flags & 0x100) == 0 {
            flags = u32::from(input[pos]) | 0xFF00;
            pos += 1;
            if pos >= end {
                return Err(Error::InvalidField {
                    what: "shinen_lzss_trailing_flag",
                    value: pos as u64,
                });
            }
        }

        if (flags & 1) != 0 {
            if pos >= end {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b = input[pos];
            pos += 1;
            if out.len() >= max_output {
                return Err(Error::ResourceLimit {
                    resource: "shinen_lzss_output",
                    requested: (out.len() + 1) as u64,
                    limit: max_output as u64,
                });
            }
            out.push(b);
            ring[r] = b;
            r = (r + 1) & SHINEN_LZSS_RING_MASK;
            literal_count += 1;
        } else {
            if pos + 2 > end {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 2,
                    available: end - pos,
                });
            }
            let b1 = input[pos] as usize;
            let b2 = input[pos + 1] as usize;
            pos += 2;

            let mpos = b1 | ((b2 & 0xF0) << 4);
            let mlen = (b2 & 0x0F) + SHINEN_LZSS_MIN_MATCH;
            if out.len() + mlen > max_output {
                return Err(Error::ResourceLimit {
                    resource: "shinen_lzss_output",
                    requested: (out.len() + mlen) as u64,
                    limit: max_output as u64,
                });
            }
            match_count += 1;
            for k in 0..mlen {
                let src_idx = (mpos + k) & SHINEN_LZSS_RING_MASK;
                let dist = r.wrapping_sub(src_idx) & SHINEN_LZSS_RING_MASK;
                if dist == 0 || dist > out.len() {
                    uninit_ring_reads += 1;
                    if uninit_ring_reads > max_uninit {
                        return Err(Error::InvalidField {
                            what: "shinen_lzss_uninit_ring_reads",
                            value: uninit_ring_reads as u64,
                        });
                    }
                }
                let b = ring[src_idx];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & SHINEN_LZSS_RING_MASK;
            }
        }
    }

    Ok(ShinenLzssDecodeResult {
        outcome: DecodeOutcome {
            bytes: out,
            consumed: end,
        },
        match_count,
        literal_count,
        uninit_ring_reads,
    })
}

/// Decompress a `compress.shinen-lzss` stream with full telemetry.
pub fn decode_shinen_lzss_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<ShinenLzssDecodeResult> {
    decode_shinen_lzss_with_limits(input, max_output, usize::MAX)
}

/// Decompress a `compress.shinen-lzss` stream.
pub fn decode_shinen_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    Ok(decode_shinen_lzss_with_stats(input, max_output)?.outcome)
}

/// Compress raw bytes into a `compress.shinen-lzss` stream (`u32_le comp_len` + Okumura LZSS).
pub fn encode_shinen_lzss(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Err(Error::InvalidField {
            what: "shinen_lzss_encode_empty",
            value: 0,
        });
    }

    let mut ring = [SHINEN_LZSS_INIT_FILL; SHINEN_LZSS_RING_SIZE];
    let mut r = SHINEN_LZSS_INIT_POS;
    let mut payload: Vec<u8> = Vec::with_capacity(input.len());

    // Hash-chain head/prev for fast O(N) greedy match finding over the 4096-byte ring.
    const HASH_BITS: usize = 12;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    let mut head = [u16::MAX; HASH_SIZE];
    let mut prev = [u16::MAX; SHINEN_LZSS_RING_SIZE];

    let hash3 = |a: u8, b: u8, c: u8| -> usize {
        (((a as usize) << 4) ^ ((b as usize) << 2) ^ (c as usize)) & (HASH_SIZE - 1)
    };

    let mut src = 0usize;
    let mut written = 0usize;

    while src < input.len() {
        let flag_idx = payload.len();
        payload.push(0);
        let mut flag_byte = 0u8;

        for bit in 0..8 {
            if src >= input.len() {
                break;
            }

            let mut best_len = 0usize;
            let mut best_pos = 0usize;

            if src + SHINEN_LZSS_MIN_MATCH <= input.len() && written > 0 {
                let max_len = (input.len() - src).min(SHINEN_LZSS_MAX_MATCH);
                let h = hash3(input[src], input[src + 1], input[src + 2]);
                let mut cand = head[h];
                let mut steps = 0usize;

                while cand != u16::MAX && steps < 64 {
                    let cpos = cand as usize;
                    let dist = r.wrapping_sub(cpos) & SHINEN_LZSS_RING_MASK;
                    if dist == 0 || dist > written || dist > SHINEN_LZSS_RING_SIZE - SHINEN_LZSS_MAX_MATCH {
                        break;
                    }
                    // Verify match bytes against the current ring state (non-overlapping with r..r+len
                    // is handled identically by simulating ring write).
                    let mut mlen = 0usize;
                    while mlen < max_len {
                        let ring_byte = if (cpos + mlen) & SHINEN_LZSS_RING_MASK == r {
                            break;
                        } else {
                            ring[(cpos + mlen) & SHINEN_LZSS_RING_MASK]
                        };
                        if ring_byte != input[src + mlen] {
                            break;
                        }
                        mlen += 1;
                    }
                    if mlen > best_len {
                        best_len = mlen;
                        best_pos = cpos;
                        if best_len == max_len {
                            break;
                        }
                    }
                    let next = prev[cpos];
                    if next == cand {
                        break;
                    }
                    cand = next;
                    steps += 1;
                }
            }

            if best_len >= SHINEN_LZSS_MIN_MATCH {
                let b1 = (best_pos & 0xFF) as u8;
                let b2 = (((best_pos >> 4) & 0xF0) | ((best_len - SHINEN_LZSS_MIN_MATCH) & 0x0F)) as u8;
                payload.push(b1);
                payload.push(b2);

                for _ in 0..best_len {
                    if src + 2 < input.len() {
                        let h = hash3(input[src], input[src + 1], input[src + 2]);
                        prev[r] = head[h];
                        head[h] = r as u16;
                    }
                    ring[r] = input[src];
                    r = (r + 1) & SHINEN_LZSS_RING_MASK;
                    src += 1;
                    written += 1;
                }
            } else {
                flag_byte |= 1 << bit;
                if src + 2 < input.len() {
                    let h = hash3(input[src], input[src + 1], input[src + 2]);
                    prev[r] = head[h];
                    head[h] = r as u16;
                }
                let b = input[src];
                payload.push(b);
                ring[r] = b;
                r = (r + 1) & SHINEN_LZSS_RING_MASK;
                src += 1;
                written += 1;
            }
        }

        payload[flag_idx] = flag_byte;
    }

    let comp_len = u32::try_from(payload.len()).map_err(|_| Error::ResourceLimit {
        resource: "shinen_lzss_comp_len",
        requested: payload.len() as u64,
        limit: u64::from(u32::MAX),
    })?;
    let mut out = Vec::with_capacity(SHINEN_LZSS_HEADER_LEN + payload.len());
    out.extend_from_slice(&comp_len.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_repetitive_tiles() {
        let mut plain = vec![0u8; 4096];
        for (i, b) in plain.iter_mut().enumerate() {
            *b = ((i / 8) as u8).wrapping_mul(17) ^ ((i % 4) as u8);
        }
        let enc = encode_shinen_lzss(&plain).expect("encode");
        assert!(enc.len() < plain.len());
        let dec = decode_shinen_lzss_with_stats(&enc, SHINEN_LZSS_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.outcome.bytes, plain);
        assert_eq!(dec.outcome.consumed, enc.len());
        assert!(dec.match_count > 50);
        assert_eq!(dec.uninit_ring_reads, 0);
    }

    #[test]
    fn roundtrip_short_and_uncompressible() {
        let plain: Vec<u8> = (0..64u8).map(|i| i.wrapping_mul(37).wrapping_add(13)).collect();
        let enc = encode_shinen_lzss(&plain).expect("encode");
        let dec = decode_shinen_lzss(&enc, SHINEN_LZSS_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rejects_truncated_and_zero_length() {
        assert!(decode_shinen_lzss(&[0, 0, 0, 0], 1024).is_err());
        assert!(decode_shinen_lzss(&[10, 0, 0, 0, 0xFF, 1, 2], 1024).is_err());
        // Trailing flag byte with no payload
        assert!(decode_shinen_lzss(&[1, 0, 0, 0, 0xFF], 1024).is_err());
    }
}
