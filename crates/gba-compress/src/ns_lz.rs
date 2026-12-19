//! Epoch / Sunsoft `ns\xFF\xFF` 2-mode MSB-first bitstream LZSS codec (`compress.ns-lz`).
//!
//! Verified from Thumb disassembly in *Shanghai Advance* (`ASVJ`, `0x08006DBC..0x08006F2C`) and
//! *Kidou Tenshi Angelic Layer: Misaki to Yume no Tenshi-tachi* (`AALJ`).
//!
//! ## Bitstream Layout
//! Interleaved MSB-first 1-byte bit buffer and byte-aligned literal/match parameters:
//! - Flag bit `1`: read 1 literal byte from input and append to output.
//! - Flag bits `0, 1`: long back-reference — read `u16 LE w = src[0] | (src[1] << 8)`:
//!   - `length = (w & 0x0F) + 3` (`3..=18`)
//!   - `distance = (w >> 4) + 1` (`1..=4096`)
//! - Flag bits `0, 0`: short back-reference — read 2 MSB-first flag bits `b0, b1`, then 1 byte `d`:
//!   - `length = ((b0 << 1) | b1) + 2` (`2..=5`)
//!   - `distance = d + 1` (`1..=256`)
//! - Both back-references copy `length` bytes byte-by-byte from `out[out.len() - distance]`
//!   (overlapping RLE copy supported).
//! - Streams are delimited by their exact compressed byte length (and expected uncompressed length
//!   when known from the 32-byte `ns\xFF\xFF` container header).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output length allowed (2 MiB).
pub const NS_LZ_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Decode-time statistics for `compress.ns-lz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NsLzStats {
    /// Total uncompressed bytes produced.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed.
    pub consumed: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of `00` short back-references decoded.
    pub short_matches: usize,
    /// Number of `01` long back-references decoded.
    pub long_matches: usize,
}

/// Decompress a `compress.ns-lz` stream up to `max_output` bytes, returning decode statistics.
///
/// When `exact_output` is `Some(expected)`, stops as soon as `expected` bytes have been emitted
/// (or returns an error if the stream ends short or exceeds `expected`).
pub fn decode_ns_lz_with_stats(
    input: &[u8],
    max_output: usize,
    exact_output: Option<usize>,
) -> Result<(DecodeOutcome, NsLzStats)> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let cap = exact_output
        .unwrap_or(max_output)
        .min(max_output)
        .min(NS_LZ_MAX_OUTPUT);
    let mut out = Vec::with_capacity(
        exact_output
            .unwrap_or_else(|| input.len().saturating_mul(2))
            .min(cap),
    );
    let mut pos = 0usize;
    let mut bit_buf = 0u8;
    let mut bit_cnt = 0u8;
    let mut literals = 0usize;
    let mut short_matches = 0usize;
    let mut long_matches = 0usize;

    let read_bit = |pos: &mut usize, bit_buf: &mut u8, bit_cnt: &mut u8| -> Option<u8> {
        if *bit_cnt == 0 {
            if *pos >= input.len() {
                return None;
            }
            *bit_buf = input[*pos];
            *pos += 1;
            *bit_cnt = 8;
        }
        *bit_cnt -= 1;
        let b = (*bit_buf >> 7) & 1;
        *bit_buf <<= 1;
        Some(b)
    };

    while pos < input.len() {
        if let Some(target) = exact_output {
            if out.len() >= target {
                break;
            }
        }
        let Some(flag) = read_bit(&mut pos, &mut bit_buf, &mut bit_cnt) else {
            break;
        };
        if flag == 1 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            if out.len() >= cap {
                return Err(Error::InvalidField {
                    what: "ns-lz output exceeds limit",
                    value: out.len() as u64,
                });
            }
            out.push(input[pos]);
            pos += 1;
            literals += 1;
        } else {
            let Some(kind) = read_bit(&mut pos, &mut bit_buf, &mut bit_cnt) else {
                // Trailing zero padding bits in the final flag byte.
                break;
            };
            let (dist, len) = if kind == 1 {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len().saturating_sub(pos),
                    });
                }
                let w = u16::from_le_bytes([input[pos], input[pos + 1]]);
                pos += 2;
                long_matches += 1;
                (usize::from(w >> 4) + 1, usize::from(w & 0x0F) + 3)
            } else {
                let b0 = read_bit(&mut pos, &mut bit_buf, &mut bit_cnt).ok_or(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                })?;
                let b1 = read_bit(&mut pos, &mut bit_buf, &mut bit_cnt).ok_or(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                })?;
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let d = usize::from(input[pos]) + 1;
                pos += 1;
                short_matches += 1;
                (d, usize::from((b0 << 1) | b1) + 2)
            };

            if dist > out.len() {
                return Err(Error::InvalidField {
                    what: "ns-lz back-reference distance",
                    value: dist as u64,
                });
            }
            if out.len().saturating_add(len) > cap {
                return Err(Error::InvalidField {
                    what: "ns-lz output exceeds limit",
                    value: out.len().saturating_add(len) as u64,
                });
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }

    if let Some(target) = exact_output {
        if out.len() != target {
            return Err(Error::InvalidField {
                what: "ns-lz decoded size mismatch",
                value: out.len() as u64,
            });
        }
    }

    let stats = NsLzStats {
        decoded_len: out.len(),
        consumed: pos,
        literals,
        short_matches,
        long_matches,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: pos,
        },
        stats,
    ))
}

/// Decompress a `compress.ns-lz` stream up to `max_output` bytes.
pub fn decode_ns_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_ns_lz_with_stats(input, max_output, None).map(|(out, _)| out)
}

/// Compress `data` using the `compress.ns-lz` 2-mode MSB-first bitstream LZSS format.
pub fn encode_ns_lz(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > NS_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "ns-lz input size",
            value: data.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(data.len() + data.len() / 8 + 8);
    let mut flag_idx = 0usize;
    let mut flag_bits = 0u8;
    let mut flag_cnt = 0u8;

    let push_bit = |bit: u8,
                    out: &mut Vec<u8>,
                    flag_idx: &mut usize,
                    flag_bits: &mut u8,
                    flag_cnt: &mut u8| {
        if *flag_cnt == 0 {
            *flag_idx = out.len();
            out.push(0);
            *flag_bits = 0;
        }
        *flag_bits |= (bit & 1) << (7 - *flag_cnt);
        *flag_cnt += 1;
        out[*flag_idx] = *flag_bits;
        if *flag_cnt == 8 {
            *flag_cnt = 0;
        }
    };

    let mut pos = 0usize;
    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = pos.min(4096);
        let max_len = (data.len() - pos).min(18);
        if max_len >= 2 && max_dist >= 1 {
            for dist in 1..=max_dist {
                let mut l = 0usize;
                while l < max_len && data[pos - dist + l] == data[pos + l] {
                    l += 1;
                }
                let usable = (l >= 3) || (l == 2 && dist <= 256);
                if usable && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len == 18 {
                        break;
                    }
                }
            }
        }

        if (2..=5).contains(&best_len) && best_dist <= 256 {
            push_bit(0, &mut out, &mut flag_idx, &mut flag_bits, &mut flag_cnt);
            push_bit(0, &mut out, &mut flag_idx, &mut flag_bits, &mut flag_cnt);
            let enc = (best_len - 2) as u8;
            push_bit(
                (enc >> 1) & 1,
                &mut out,
                &mut flag_idx,
                &mut flag_bits,
                &mut flag_cnt,
            );
            push_bit(
                enc & 1,
                &mut out,
                &mut flag_idx,
                &mut flag_bits,
                &mut flag_cnt,
            );
            out.push((best_dist - 1) as u8);
            pos += best_len;
        } else if best_len >= 3 {
            push_bit(0, &mut out, &mut flag_idx, &mut flag_bits, &mut flag_cnt);
            push_bit(1, &mut out, &mut flag_idx, &mut flag_bits, &mut flag_cnt);
            let w = (((best_dist - 1) as u16) << 4) | ((best_len - 3) as u16);
            out.extend_from_slice(&w.to_le_bytes());
            pos += best_len;
        } else {
            push_bit(1, &mut out, &mut flag_idx, &mut flag_bits, &mut flag_cnt);
            out.push(data[pos]);
            pos += 1;
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_literals_and_matches() {
        let mut src = Vec::new();
        src.extend_from_slice(b"SHANGHAI_ADVANCE_ANGELIC_LAYER_");
        for _ in 0..16 {
            src.extend_from_slice(b"ABCD1234");
        }
        src.extend_from_slice(&[0xAA; 40]);
        src.extend_from_slice(&[0x01, 0x02, 0x03, 0x04, 0x01, 0x02]);
        let enc = encode_ns_lz(&src).expect("encode");
        assert!(enc.len() < src.len());
        let (dec, stats) = decode_ns_lz_with_stats(&enc, NS_LZ_MAX_OUTPUT, Some(src.len()))
            .expect("decode");
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, enc.len());
        assert!(stats.short_matches + stats.long_matches > 0);
    }

    #[test]
    fn decode_real_angel_palette_stream() {
        // Real 36-byte -> 32-byte `angel_00.acl` payload from AALJ @ 0x03B287F + 32
        let payload = [
            0xff, 0x08, 0x42, 0x63, 0x10, 0x07, 0x29, 0x0b, 0x00, 0xff, 0x31, 0x04, 0x37, 0x04,
            0x18, 0x29, 0x5e, 0xce, 0xff, 0x72, 0x25, 0x9c, 0xc2, 0x5f, 0xdb, 0x78, 0x82, 0xff,
            0x9f, 0x8f, 0xef, 0x3d, 0xf7, 0xde, 0xff, 0xff,
        ];
        let (dec, stats) =
            decode_ns_lz_with_stats(&payload, NS_LZ_MAX_OUTPUT, Some(32)).expect("decode");
        assert_eq!(dec.bytes.len(), 32);
        assert_eq!(dec.consumed, 36);
        assert_eq!(stats.literals, 32);
    }

    #[test]
    fn rejects_invalid_backref_distance() {
        // Flag 0b0000_0000 -> short match (len=2, dist=1) with empty output buffer.
        let bad = [0x00, 0x00];
        assert!(decode_ns_lz(&bad, NS_LZ_MAX_OUTPUT).is_err());
    }

    #[test]
    fn roundtrip_unframed_cli_decode_ns_lz() {
        let mut src = Vec::new();
        src.extend_from_slice(b"EPOCH_SUNSOFT_NS_LZ_UNFRAMED_CLI_ROUNDTRIP_");
        for _ in 0..8 {
            src.extend_from_slice(b"TILE0123456789AB");
        }
        src.extend_from_slice(&[0xCC; 32]);
        let enc = encode_ns_lz(&src).expect("encode_ns_lz");
        let dec = decode_ns_lz(&enc, NS_LZ_MAX_OUTPUT).expect("unframed decode_ns_lz");
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rejects_empty_and_truncated_inputs() {
        assert!(decode_ns_lz(&[], NS_LZ_MAX_OUTPUT).is_err());
        assert!(decode_ns_lz_with_stats(&[], NS_LZ_MAX_OUTPUT, Some(1)).is_err());
        // Flag bit 1 (literal) with no literal byte following.
        assert!(decode_ns_lz(&[0x80], NS_LZ_MAX_OUTPUT).is_err());
        // Flag bits 0,1 (long match) with only 1 of 2 parameter bytes.
        assert!(decode_ns_lz(&[0x40, 0x00], NS_LZ_MAX_OUTPUT).is_err());
        // Flag bits 0,0,0,0 (short match) with missing distance byte.
        assert!(decode_ns_lz(&[0x00], NS_LZ_MAX_OUTPUT).is_err());
    }
}
