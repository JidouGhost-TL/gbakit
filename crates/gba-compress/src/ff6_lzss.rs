//! Final Fantasy VI Advance SNES-port LZSS compression codec (`compress.ff6-lzss`).
//!
//! Clean-room reverse-engineered from *Final Fantasy VI Advance* (`BZ6E`, Thumb decompressor at
//! `0x08137820`).
//!
//! ## Binary Format
//! - `input[0..2]`: 16-bit little-endian total compressed byte length (`comp_size`, including
//!   the 2-byte header itself; minimum `3`).
//! - Ring buffer of `2048` bytes (`0x800`) initialized to `0x00`, with initial write pointer
//!   `rpos = 0x7DE` (`2014`).
//! - Token loop while `pos < comp_size`:
//!   - Read 1 flag byte `flags` (consumed LSB-first, bits `0..8`).
//!   - If bit == `1`: read 1 literal byte `b`, emit `b`, write `ring[rpos] = b`,
//!     `rpos = (rpos + 1) & 0x7FF`.
//!   - If bit == `0`: read 2-byte backref `(lo, hi)`:
//!     - `src = lo | ((hi & 0x07) << 8)` (11-bit ring index)
//!     - `len = (hi >> 3) + 3` (`3..=34` bytes)
//!     - Copy `len` bytes from `ring[(src + i) & 0x7FF]` into output and `ring[rpos]`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by default (`256 KiB`).
pub const FF6_LZSS_MAX_OUTPUT: usize = 256 * 1024;

/// 2-byte little-endian compressed-size header length.
pub const FF6_LZSS_HEADER_LEN: usize = 2;

const RING_SIZE: usize = 0x800;
const RING_MASK: usize = RING_SIZE - 1;
const RING_INIT_POS: usize = 0x7DE;

/// Decode-time statistics for an FF6 LZSS compressed stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ff6LzssStats {
    /// Declared compressed byte length (including the 2-byte header).
    pub comp_size: usize,
    /// Uncompressed output byte length.
    pub output_len: usize,
    /// Number of backreference tokens decoded.
    pub backrefs: usize,
    /// Number of literal bytes decoded.
    pub literals: usize,
}

/// Decode an FF6 LZSS stream starting at `input[0]` and return decode statistics.
pub fn decode_ff6_lzss_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, Ff6LzssStats)> {
    if input.len() < FF6_LZSS_HEADER_LEN + 1 {
        return Err(Error::Truncated {
            offset: 0,
            needed: FF6_LZSS_HEADER_LEN + 1,
            available: input.len(),
        });
    }
    let comp_size = usize::from(u16::from_le_bytes([input[0], input[1]]));
    if comp_size < FF6_LZSS_HEADER_LEN + 1 {
        return Err(Error::InvalidField {
            what: "ff6_lzss_comp_size",
            value: comp_size as u64,
        });
    }
    if comp_size > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: comp_size,
            available: input.len(),
        });
    }

    let mut ring = [0u8; RING_SIZE];
    let mut rpos = RING_INIT_POS;
    let mut out = Vec::new();
    let mut pos = FF6_LZSS_HEADER_LEN;
    let mut backrefs = 0usize;
    let mut literals = 0usize;

    while pos < comp_size {
        let mut flags = input[pos];
        pos += 1;
        for _ in 0..8 {
            if pos >= comp_size {
                break;
            }
            if (flags & 1) != 0 {
                let b = input[pos];
                pos += 1;
                if out.len() >= max_output {
                    return Err(Error::ResourceLimit {
                        resource: "ff6_lzss_max_output",
                        requested: (out.len() + 1) as u64,
                        limit: max_output as u64,
                    });
                }
                out.push(b);
                ring[rpos] = b;
                rpos = (rpos + 1) & RING_MASK;
                literals += 1;
            } else {
                if pos + 2 > comp_size {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: comp_size - pos,
                    });
                }
                let lo = usize::from(input[pos]);
                let hi = usize::from(input[pos + 1]);
                pos += 2;
                let mut src = lo | ((hi & 0x07) << 8);
                let len = (hi >> 3) + 3;
                if out.len() + len > max_output {
                    return Err(Error::ResourceLimit {
                        resource: "ff6_lzss_max_output",
                        requested: (out.len() + len) as u64,
                        limit: max_output as u64,
                    });
                }
                for _ in 0..len {
                    let b = ring[src];
                    src = (src + 1) & RING_MASK;
                    out.push(b);
                    ring[rpos] = b;
                    rpos = (rpos + 1) & RING_MASK;
                }
                backrefs += 1;
            }
            flags >>= 1;
        }
    }

    let output_len = out.len();
    let stats = Ff6LzssStats {
        comp_size,
        output_len,
        backrefs,
        literals,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: comp_size,
        },
        stats,
    ))
}

/// Decode an FF6 LZSS stream starting at `input[0]`.
pub fn decode_ff6_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_ff6_lzss_with_stats(input, max_output).map(|(o, _)| o)
}

/// Compress raw bytes into an FF6 LZSS stream (`<u16_le comp_size>` + flag/token stream).
pub fn encode_ff6_lzss(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() {
        return Err(Error::InvalidField {
            what: "ff6_lzss_empty_input",
            value: 0,
        });
    }

    let mut ring = [0u8; RING_SIZE];
    let mut rpos = RING_INIT_POS;
    let mut body = Vec::with_capacity(data.len() + data.len() / 8 + 8);
    let mut pos = 0usize;

    while pos < data.len() {
        let flag_idx = body.len();
        body.push(0);
        let mut flags = 0u8;

        for bit in 0..8 {
            if pos >= data.len() {
                break;
            }
            let max_len = (data.len() - pos).min(34);
            let mut best_len = 0usize;
            let mut best_src = 0usize;

            if max_len >= 3 {
                // Search the 2048-byte ring buffer for the longest match.
                for dist in 1..=RING_SIZE.min(pos + RING_INIT_POS) {
                    let cand_src = (rpos + RING_SIZE - dist) & RING_MASK;
                    if ring[cand_src] != data[pos] {
                        continue;
                    }
                    let mut l = 0usize;
                    let mut s = cand_src;
                    let mut w = rpos;
                    while l < max_len {
                        let rb = if l < dist {
                            ring[s]
                        } else {
                            // Self-overlapping match reads bytes just written to ring.
                            data[pos + l - dist]
                        };
                        if rb != data[pos + l] {
                            break;
                        }
                        s = (s + 1) & RING_MASK;
                        w = (w + 1) & RING_MASK;
                        let _ = w;
                        l += 1;
                    }
                    if l > best_len {
                        best_len = l;
                        best_src = cand_src;
                        if l == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                let lo = (best_src & 0xFF) as u8;
                let hi = (((best_len - 3) << 3) | ((best_src >> 8) & 0x07)) as u8;
                body.push(lo);
                body.push(hi);
                for _ in 0..best_len {
                    let b = data[pos];
                    ring[rpos] = b;
                    rpos = (rpos + 1) & RING_MASK;
                    pos += 1;
                }
            } else {
                flags |= 1 << bit;
                let b = data[pos];
                body.push(b);
                ring[rpos] = b;
                rpos = (rpos + 1) & RING_MASK;
                pos += 1;
            }
        }
        body[flag_idx] = flags;
    }

    let total_len = FF6_LZSS_HEADER_LEN + body.len();
    if total_len > usize::from(u16::MAX) {
        return Err(Error::ResourceLimit {
            resource: "ff6_lzss_comp_size",
            requested: total_len as u64,
            limit: u64::from(u16::MAX),
        });
    }
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&(total_len as u16).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_repetitive_and_zero_prefilled() {
        let mut src = vec![0u8; 64];
        for _ in 0..16 {
            src.extend_from_slice(b"FINAL FANTASY VI ADVANCE! ");
        }
        let enc = encode_ff6_lzss(&src).expect("encode");
        assert!(enc.len() < src.len());
        let (dec, stats) = decode_ff6_lzss_with_stats(&enc, FF6_LZSS_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.comp_size, enc.len());
        assert!(stats.backrefs >= 8);
    }

    #[test]
    fn rejects_invalid_and_truncated_streams() {
        assert!(decode_ff6_lzss(&[0x02, 0x00, 0xFF], 1024).is_err());
        assert!(decode_ff6_lzss(&[0x10, 0x00, 0xFF, 0x01], 1024).is_err());
        // Truncated 2-byte backref (flag bit 0 with only 1 byte left)
        assert!(decode_ff6_lzss(&[0x04, 0x00, 0x00, 0x12], 1024).is_err());
    }
}
