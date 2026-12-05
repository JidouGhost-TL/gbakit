//! A2M parameterized non-linear LZSS compression codec (`compress.a2m-lzss`).
//!
//! Stream layout:
//! - `+0x00`: `param_byte` (`u8`):
//!   - `r3 = param_byte & 7`
//!   - `scale = (param_byte >> 3) & 3`
//!   - `max_idx = 0x7F >> r3`
//!   - `shift = 7 - r3`
//!   - `thresh = if max_idx >= 0x1F { 0x13 } else { max_idx >> 1 }`
//!   - `len_lut[i] = (if i >= thresh { thresh + ((i - thresh) << scale) } else { i }) + 3`
//! - `+0x01..+0x04`: `token_count` (`u24 BE`, total number of literal + back-reference tokens)
//! - `+0x04..`: LSB-first 8-bit flag bytes followed by up to 8 tokens:
//!   - flag bit `1`: 1-byte literal
//!   - flag bit `0`: 2-byte big-endian back-reference `pair = (b0 << 8) | b1`:
//!     - `dist = pair >> shift` (1-based backward distance in output buffer)
//!     - `len = len_lut[b1 & max_idx]`

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Fixed 4-byte stream header length (`param_byte` + `u24 BE` token count).
pub const A2M_LZSS_HEADER_LEN: usize = 4;

/// Default parameter byte (`r3 = 3`, `scale = 1`: 12-bit distance up to 4095, lengths 3..=26).
pub const A2M_LZSS_DEFAULT_PARAM: u8 = 0x0B;

/// Maximum decoded output size accepted (2 MiB).
pub const A2M_LZSS_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Parsed 4-byte A2M-LZSS header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct A2mLzssHeader {
    /// Raw parameter byte encoding distance/length split (`r3`) and non-linear length `scale`.
    pub param_byte: u8,
    /// Total number of tokens (literals + back-references) in the stream (`u24 BE`).
    pub token_count: u32,
}

impl A2mLzssHeader {
    /// Distance/length bit-split parameter (`param_byte & 7`).
    #[must_use]
    pub const fn r3(self) -> u8 {
        self.param_byte & 7
    }

    /// Non-linear length shift scale (`(param_byte >> 3) & 3`).
    #[must_use]
    pub const fn scale(self) -> u8 {
        (self.param_byte >> 3) & 3
    }

    /// Maximum length-table index (`0x7F >> r3`).
    #[must_use]
    pub const fn max_len_index(self) -> u8 {
        0x7F >> self.r3()
    }

    /// Right-shift applied to the 16-bit big-endian match pair to obtain distance (`7 - r3`).
    #[must_use]
    pub const fn dist_shift(self) -> u8 {
        7 - self.r3()
    }

    /// Threshold index above which match lengths scale by `1 << scale`.
    #[must_use]
    pub const fn threshold(self) -> u8 {
        let max_idx = self.max_len_index();
        if max_idx >= 0x1F {
            0x13
        } else {
            max_idx >> 1
        }
    }

    /// Maximum representable backward distance (`0xFFFF >> dist_shift()`).
    #[must_use]
    pub const fn max_distance(self) -> usize {
        (0xFFFFusize) >> self.dist_shift()
    }

    /// Build the non-linear match-length lookup table for `0..=max_len_index()`.
    #[must_use]
    pub fn build_len_lut(self) -> Vec<usize> {
        let max_idx = usize::from(self.max_len_index());
        let thresh = usize::from(self.threshold());
        let scale = self.scale();
        (0..=max_idx)
            .map(|i| {
                let base = if i >= thresh {
                    thresh + ((i - thresh) << scale)
                } else {
                    i
                };
                base + 3
            })
            .collect()
    }
}

/// Summary statistics returned alongside decoded bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct A2mLzssStats {
    /// Parsed 4-byte stream header.
    pub header: A2mLzssHeader,
    /// Number of 1-byte literal tokens decoded.
    pub literal_tokens: usize,
    /// Number of back-reference tokens decoded.
    pub backref_tokens: usize,
    /// Total consumed input bytes (including the 4-byte header).
    pub consumed: usize,
    /// Total decoded output bytes.
    pub decoded_len: usize,
}

/// Parse a 4-byte A2M-LZSS stream header starting at `input[0]`.
pub fn parse_a2m_lzss_header(input: &[u8]) -> Result<A2mLzssHeader> {
    if input.len() < A2M_LZSS_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: A2M_LZSS_HEADER_LEN,
            available: input.len(),
        });
    }
    let param_byte = input[0];
    let token_count =
        (u32::from(input[1]) << 16) | (u32::from(input[2]) << 8) | u32::from(input[3]);
    if token_count == 0 {
        return Err(Error::InvalidField {
            what: "A2M-LZSS token_count",
            value: 0,
        });
    }
    Ok(A2mLzssHeader {
        param_byte,
        token_count,
    })
}

/// Decompress an A2M-LZSS stream starting at `input[0]`, returning both decoded bytes and stats.
pub fn decode_a2m_lzss_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, A2mLzssStats)> {
    let header = parse_a2m_lzss_header(input)?;
    let cap = max_output.min(A2M_LZSS_MAX_OUTPUT);
    let ntok = header.token_count as usize;
    // Every token produces at least 1 byte of output.
    if ntok > cap {
        return Err(Error::InvalidField {
            what: "A2M-LZSS token_count exceeds max_output",
            value: u64::from(header.token_count),
        });
    }

    let max_idx = usize::from(header.max_len_index());
    let shift = header.dist_shift();
    let len_lut = header.build_len_lut();

    let mut out = Vec::with_capacity(ntok.min(65536));
    let mut pos = A2M_LZSS_HEADER_LEN;
    let mut toks = 0usize;
    let mut literal_tokens = 0usize;
    let mut backref_tokens = 0usize;

    while toks < ntok {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let flags = input[pos];
        pos += 1;

        for bit in 0..8u8 {
            if toks >= ntok {
                break;
            }
            if ((flags >> bit) & 1) != 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                if out.len() >= cap {
                    return Err(Error::InvalidField {
                        what: "A2M-LZSS max_output limit",
                        value: (out.len() + 1) as u64,
                    });
                }
                out.push(input[pos]);
                pos += 1;
                literal_tokens += 1;
            } else {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len().saturating_sub(pos),
                    });
                }
                let b0 = input[pos];
                let b1 = input[pos + 1];
                pos += 2;

                let pair = (usize::from(b0) << 8) | usize::from(b1);
                let dist = pair >> shift;
                let len = len_lut[usize::from(b1) & max_idx];

                if dist == 0 || dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "A2M-LZSS back-reference distance",
                        value: dist as u64,
                    });
                }
                if out.len() + len > cap {
                    return Err(Error::InvalidField {
                        what: "A2M-LZSS max_output limit",
                        value: (out.len() + len) as u64,
                    });
                }
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                backref_tokens += 1;
            }
            toks += 1;
        }
    }

    let decoded_len = out.len();
    let stats = A2mLzssStats {
        header,
        literal_tokens,
        backref_tokens,
        consumed: pos,
        decoded_len,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: pos,
        },
        stats,
    ))
}

/// Decompress an A2M-LZSS stream starting at `input[0]`.
pub fn decode_a2m_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_a2m_lzss_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Encode `data` into an A2M-LZSS stream using a caller-selected `param_byte`.
pub fn encode_a2m_lzss_with_param(data: &[u8], param_byte: u8) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > A2M_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "A2M-LZSS encode input length",
            value: data.len() as u64,
        });
    }
    let header = A2mLzssHeader {
        param_byte,
        token_count: 1,
    };
    let shift = header.dist_shift();
    let max_dist = header.max_distance();
    let len_lut = header.build_len_lut();
    let max_len = *len_lut.last().unwrap_or(&3);

    // 3-byte hash chains for fast greedy match search.
    const HASH_BITS: usize = 14;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    const MAX_CHAIN: usize = 64;
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; data.len()];

    let hash3 = |pos: usize| -> usize {
        let v = (usize::from(data[pos]) << 16)
            | (usize::from(data[pos + 1]) << 8)
            | usize::from(data[pos + 2]);
        ((v.wrapping_mul(0x1E35_A7BD)) >> (32 - HASH_BITS)) & (HASH_SIZE - 1)
    };

    let mut body = Vec::with_capacity(data.len());
    let mut token_count = 0u32;
    let mut i = 0usize;

    let mut flag_pos = 0usize;
    let mut flag_byte = 0u8;
    let mut bit = 0u8;

    let insert_pos = |p: usize, head: &mut [u32], prev: &mut [u32]| {
        if p + 3 <= data.len() {
            let h = hash3(p);
            prev[p] = head[h];
            head[h] = p as u32;
        }
    };

    while i < data.len() {
        if bit == 0 {
            flag_pos = body.len();
            body.push(0);
            flag_byte = 0;
        }

        let mut best_dist = 0usize;
        let mut best_idx = 0usize;
        let mut best_len = 0usize;

        if i + 3 <= data.len() && max_dist > 0 {
            let h = hash3(i);
            let mut cand = head[h];
            let mut steps = 0usize;
            let limit = max_len.min(data.len() - i);

            while cand != u32::MAX && steps < MAX_CHAIN {
                let c = cand as usize;
                let dist = i - c;
                if dist > max_dist {
                    break;
                }
                let mut mlen = 0usize;
                while mlen < limit && data[c + mlen] == data[i + mlen] {
                    mlen += 1;
                }
                if mlen >= 3 {
                    // Find largest LUT index whose length <= mlen.
                    let idx = match len_lut.binary_search(&mlen) {
                        Ok(k) => k,
                        Err(k) => k.saturating_sub(1),
                    };
                    let enc_len = len_lut[idx];
                    if enc_len <= mlen && enc_len > best_len {
                        best_len = enc_len;
                        best_dist = dist;
                        best_idx = idx;
                        if best_len == limit {
                            break;
                        }
                    }
                }
                cand = prev[c];
                steps += 1;
            }
        }

        if best_len >= 3 {
            let pair = ((best_dist << shift) | best_idx) as u16;
            body.push((pair >> 8) as u8);
            body.push((pair & 0xFF) as u8);
            for k in 0..best_len {
                insert_pos(i + k, &mut head, &mut prev);
            }
            i += best_len;
        } else {
            flag_byte |= 1u8 << bit;
            body.push(data[i]);
            insert_pos(i, &mut head, &mut prev);
            i += 1;
        }

        token_count = token_count.checked_add(1).ok_or(Error::InvalidField {
            what: "A2M-LZSS token_count overflow",
            value: u64::from(token_count),
        })?;
        if token_count > 0x00FF_FFFF {
            return Err(Error::InvalidField {
                what: "A2M-LZSS token_count u24 overflow",
                value: u64::from(token_count),
            });
        }

        bit += 1;
        if bit == 8 {
            body[flag_pos] = flag_byte;
            bit = 0;
        }
    }

    if bit != 0 {
        body[flag_pos] = flag_byte;
    }

    let mut out = Vec::with_capacity(A2M_LZSS_HEADER_LEN + body.len());
    out.push(param_byte);
    out.push(((token_count >> 16) & 0xFF) as u8);
    out.push(((token_count >> 8) & 0xFF) as u8);
    out.push((token_count & 0xFF) as u8);
    out.extend_from_slice(&body);
    Ok(out)
}

/// Encode `data` into an A2M-LZSS stream using [`A2M_LZSS_DEFAULT_PARAM`] (`0x0B`).
pub fn encode_a2m_lzss(data: &[u8]) -> Result<Vec<u8>> {
    encode_a2m_lzss_with_param(data, A2M_LZSS_DEFAULT_PARAM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_default_and_alternate_params() {
        let mut data = Vec::new();
        for i in 0..64u8 {
            data.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, i, i.wrapping_mul(3), 0xAA, 0xBB]);
        }
        data.extend(std::iter::repeat_n(0x7Eu8, 120));
        for param in [0x00u8, 0x03, 0x0B, 0x13, 0x1B, 0x1C] {
            let enc = encode_a2m_lzss_with_param(&data, param).unwrap();
            assert!(enc.len() < data.len(), "param=0x{param:02x} should compress");
            let (dec, stats) = decode_a2m_lzss_with_stats(&enc, A2M_LZSS_MAX_OUTPUT).unwrap();
            assert_eq!(dec.bytes, data);
            assert_eq!(dec.consumed, enc.len());
            assert_eq!(stats.header.param_byte, param);
            assert!(stats.backref_tokens > 0);
        }
    }

    #[test]
    fn rejects_malformed_and_truncated_inputs() {
        assert!(decode_a2m_lzss(&[], 1024).is_err());
        assert!(decode_a2m_lzss(&[0x0B, 0, 0, 0], 1024).is_err());
        // Back-reference with distance > out.len()
        assert!(decode_a2m_lzss(&[0x0B, 0, 0, 1, 0x00, 0x00, 0x10], 1024).is_err());
        // Back-reference with distance == 0
        assert!(decode_a2m_lzss(&[0x0B, 0, 0, 2, 0x01, 0x41, 0x00, 0x00], 1024).is_err());
        // Truncated literal
        assert!(decode_a2m_lzss(&[0x0B, 0, 0, 2, 0x03, 0x41], 1024).is_err());
        // Exceeds max_output
        assert!(decode_a2m_lzss(&[0x0B, 0x01, 0x00, 0x00, 0xFF], 64).is_err());
        // Empty encode rejected
        assert!(encode_a2m_lzss(&[]).is_err());
    }
}
