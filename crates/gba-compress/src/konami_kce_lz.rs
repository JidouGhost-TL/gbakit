//! Konami KCE multi-stage LZSS codecs (`compress.konami-kce-lz` and `compress.konami-kce-lz4`).
//!
//! Verified from Thumb disassembly in *Monster Gate 2* (`A6GJ`), *Monster Gate* (`ANFJ`),
//! and *Jurassic Park III: Park Builder* (`AJ3E`):
//!
//! ## `compress.konami-kce-lz` (KCE Codec 3, `A6GJ 0x08017984`)
//! - 2048-byte (`0x800`) sliding-window ring buffer initialized to `0x20` across `[0..=0x7EE]`,
//!   initial write cursor `r = 0x7EF`.
//! - Pure MSB-first bitstream:
//!   - Flag bit `1`: read 8 MSB-first bits as a literal byte; write to output and `ring[r]`.
//!   - Flag bit `0`: read 11 MSB-first bits as `ring_pos` (`0..=2047`), then 4 MSB-first bits
//!     as `len_raw` (`length = len_raw + 2`, `2..=17`); copy `length` bytes from
//!     `ring[(ring_pos + k) & 0x7FF]`.
//! - Delimited by input length / target output length.
//!
//! ## `compress.konami-kce-lz4` (KCE Codec 4, `A6GJ 0x08017B20`)
//! - Interleaved LSB-first 1-byte bit buffer and byte-aligned literal/match parameters:
//!   - Bit `0`: read 1 literal byte from input.
//!   - Bits `1, 1`: short back-reference: read 2 LSB-first bits `c0, c1` (`length = ((c0 << 1) | c1) + 2`,
//!     `2..=5`), then 1 byte `dist` (`1..=255`).
//!   - Bits `1, 0`: long back-reference: read 2 big-endian bytes `pair = (hi << 8) | lo`:
//!     - `pair == 0`: end-of-stream terminator.
//!     - `len_nib = pair & 0x0F`: if `len_nib != 0`, `length = len_nib + 2` (`3..=17`);
//!       otherwise read 1 extra byte `length`.
//!     - `dist = pair >> 4` (`1..=4095`).
//!   - Copy `length` bytes from `out[out.len() - dist]` (overlapping RLE copy supported).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Ring buffer size for `compress.konami-kce-lz` (2048 bytes).
pub const KONAMI_KCE_LZ_RING_SIZE: usize = 2048;
/// Ring buffer mask (`0x07FF`).
const RING_MASK: usize = KONAMI_KCE_LZ_RING_SIZE - 1;
/// Initial ring buffer write position (`0x07EF`).
pub const KONAMI_KCE_LZ_INIT_POS: usize = 0x07EF;
/// Maximum uncompressed output length allowed (2 MiB).
pub const KONAMI_KCE_LZ_MAX_OUTPUT: usize = 2 * 1024 * 1024;
/// Maximum uncompressed output length allowed for `compress.konami-kce-lz4` (2 MiB).
pub const KONAMI_KCE_LZ4_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Decode-time statistics for `compress.konami-kce-lz` / `compress.konami-kce-lz4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiKceLzStats {
    /// Total uncompressed bytes produced.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed.
    pub consumed: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of back-reference tokens decoded.
    pub matches: usize,
}

/// Decompress a `compress.konami-kce-lz` (KCE Codec 3) stream up to `max_output` bytes,
/// returning decode stats.
pub fn decode_konami_kce_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, KonamiKceLzStats)> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let cap = max_output.min(KONAMI_KCE_LZ_MAX_OUTPUT);
    let mut ring = [0x20u8; KONAMI_KCE_LZ_RING_SIZE];
    let mut rpos = KONAMI_KCE_LZ_INIT_POS;
    let mut out = Vec::with_capacity(input.len().saturating_mul(2).min(cap));
    let mut pos = 0usize;
    let mut bit_buf = 0u8;
    let mut mask = 0u8;
    let mut literals = 0usize;
    let mut matches = 0usize;

    let read_bit = |pos: &mut usize, bit_buf: &mut u8, mask: &mut u8| -> Option<u8> {
        if *mask == 0 {
            if *pos >= input.len() {
                return None;
            }
            *bit_buf = input[*pos];
            *pos += 1;
            *mask = 0x80;
        }
        let b = u8::from((*bit_buf & *mask) != 0);
        *mask >>= 1;
        Some(b)
    };

    let read_bits = |n: u32, pos: &mut usize, bit_buf: &mut u8, mask: &mut u8| -> Option<usize> {
        let mut v = 0usize;
        for _ in 0..n {
            let b = read_bit(pos, bit_buf, mask)?;
            v = (v << 1) | usize::from(b);
        }
        Some(v)
    };

    while out.len() < cap {
        let Some(flag) = read_bit(&mut pos, &mut bit_buf, &mut mask) else {
            break;
        };
        if flag == 1 {
            let Some(byte) = read_bits(8, &mut pos, &mut bit_buf, &mut mask) else {
                break;
            };
            let b = byte as u8;
            out.push(b);
            ring[rpos] = b;
            rpos = (rpos + 1) & RING_MASK;
            literals += 1;
        } else {
            let Some(ring_pos) = read_bits(11, &mut pos, &mut bit_buf, &mut mask) else {
                break;
            };
            let Some(len_raw) = read_bits(4, &mut pos, &mut bit_buf, &mut mask) else {
                break;
            };
            let length = len_raw + 2;
            for k in 0..length {
                if out.len() >= cap {
                    break;
                }
                let b = ring[(ring_pos + k) & RING_MASK];
                out.push(b);
                ring[rpos] = b;
                rpos = (rpos + 1) & RING_MASK;
            }
            matches += 1;
        }
    }

    let stats = KonamiKceLzStats {
        decoded_len: out.len(),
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

/// Decompress a `compress.konami-kce-lz` (KCE Codec 3) stream.
pub fn decode_konami_kce_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_konami_kce_lz_with_stats(input, max_output).map(|(o, _)| o)
}

/// Compress `input` into a `compress.konami-kce-lz` (KCE Codec 3) stream.
pub fn encode_konami_kce_lz(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Err(Error::InvalidField {
            what: "konami_kce_lz_encode_len",
            value: 0,
        });
    }
    if input.len() > KONAMI_KCE_LZ_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "konami_kce_lz_max_output",
            limit: KONAMI_KCE_LZ_MAX_OUTPUT as u64,
            requested: input.len() as u64,
        });
    }
    let mut ring = [0x20u8; KONAMI_KCE_LZ_RING_SIZE];
    let mut rpos = KONAMI_KCE_LZ_INIT_POS;
    let mut out = Vec::with_capacity(input.len() + (input.len() / 8) + 4);
    let mut cur_byte = 0u8;
    let mut bit_count = 0u8;

    let mut push_bit = |bit: u8| {
        cur_byte = (cur_byte << 1) | (bit & 1);
        bit_count += 1;
        if bit_count == 8 {
            out.push(cur_byte);
            cur_byte = 0;
            bit_count = 0;
        }
    };

    let mut push_bits = |val: usize, n: u32| {
        for shift in (0..n).rev() {
            push_bit(((val >> shift) & 1) as u8);
        }
    };

    let mut i = 0usize;
    while i < input.len() {
        let max_len = (input.len() - i).min(17);
        let mut best_len = 0usize;
        let mut best_pos = 0usize;
        if max_len >= 2 {
            // Search the 2048-byte ring buffer for the longest match (2..=17).
            let first = input[i];
            let mut probe = 0usize;
            while probe < KONAMI_KCE_LZ_RING_SIZE {
                if ring[probe] == first {
                    let mut mlen = 1usize;
                    while mlen < max_len && ring[(probe + mlen) & RING_MASK] == input[i + mlen] {
                        mlen += 1;
                    }
                    if mlen > best_len {
                        best_len = mlen;
                        best_pos = probe;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
                probe += 1;
            }
        }

        if best_len >= 2 {
            push_bits(0, 1);
            push_bits(best_pos, 11);
            push_bits(best_len - 2, 4);
            for k in 0..best_len {
                let b = input[i + k];
                ring[rpos] = b;
                rpos = (rpos + 1) & RING_MASK;
            }
            i += best_len;
        } else {
            let b = input[i];
            push_bits(1, 1);
            push_bits(usize::from(b), 8);
            ring[rpos] = b;
            rpos = (rpos + 1) & RING_MASK;
            i += 1;
        }
    }

    if bit_count > 0 {
        out.push(cur_byte << (8 - bit_count));
    }
    Ok(out)
}

/// Decompress a self-terminating `compress.konami-kce-lz4` (KCE Codec 4) stream and return stats.
pub fn decode_konami_kce_lz4_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, KonamiKceLzStats)> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let cap = max_output.min(KONAMI_KCE_LZ4_MAX_OUTPUT);
    let mut out = Vec::with_capacity(input.len().saturating_mul(2).min(cap));
    let mut pos = 0usize;
    let mut bit_buf = input[pos];
    pos += 1;
    let mut bits_left = 8u8;
    let mut literals = 0usize;
    let mut matches = 0usize;

    let read_bit = |pos: &mut usize, bit_buf: &mut u8, bits_left: &mut u8| -> Result<u8> {
        if *bits_left == 0 {
            if *pos >= input.len() {
                return Err(Error::Truncated {
                    offset: *pos,
                    needed: 1,
                    available: 0,
                });
            }
            *bit_buf = input[*pos];
            *pos += 1;
            *bits_left = 8;
        }
        let b = *bit_buf & 1;
        *bit_buf >>= 1;
        *bits_left -= 1;
        Ok(b)
    };

    loop {
        let b0 = read_bit(&mut pos, &mut bit_buf, &mut bits_left)?;
        if b0 == 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            if out.len() >= cap {
                return Err(Error::ResourceLimit {
                    resource: "konami_kce_lz4_max_output",
                    limit: cap as u64,
                    requested: (out.len() + 1) as u64,
                });
            }
            out.push(input[pos]);
            pos += 1;
            literals += 1;
        } else {
            let b1 = read_bit(&mut pos, &mut bit_buf, &mut bits_left)?;
            let (dist, length) = if b1 == 1 {
                let c0 = usize::from(read_bit(&mut pos, &mut bit_buf, &mut bits_left)?);
                let c1 = usize::from(read_bit(&mut pos, &mut bit_buf, &mut bits_left)?);
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let dist = usize::from(input[pos]);
                pos += 1;
                (dist, ((c0 << 1) | c1) + 2)
            } else {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len().saturating_sub(pos),
                    });
                }
                let pair = (usize::from(input[pos]) << 8) | usize::from(input[pos + 1]);
                pos += 2;
                if pair == 0 {
                    break;
                }
                let len_nib = pair & 0x0F;
                let length = if len_nib != 0 {
                    len_nib + 2
                } else {
                    if pos >= input.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    let ext = usize::from(input[pos]);
                    pos += 1;
                    ext
                };
                let dist = pair >> 4;
                (dist, length)
            };

            if dist == 0 || dist > out.len() {
                return Err(Error::InvalidField {
                    what: "Konami KCE LZ4 back-reference distance",
                    value: dist as u64,
                });
            }
            if out.len().saturating_add(length) > cap {
                return Err(Error::ResourceLimit {
                    resource: "konami_kce_lz4_max_output",
                    limit: cap as u64,
                    requested: (out.len() + length) as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
            matches += 1;
        }
    }

    let stats = KonamiKceLzStats {
        decoded_len: out.len(),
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

/// Decompress a `compress.konami-kce-lz4` (KCE Codec 4) stream.
pub fn decode_konami_kce_lz4(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_konami_kce_lz4_with_stats(input, max_output).map(|(o, _)| o)
}

/// Compress `input` into a self-terminating `compress.konami-kce-lz4` (KCE Codec 4) stream.
pub fn encode_konami_kce_lz4(input: &[u8]) -> Result<Vec<u8>> {
    if input.len() > KONAMI_KCE_LZ4_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "konami_kce_lz4_max_output",
            limit: KONAMI_KCE_LZ4_MAX_OUTPUT as u64,
            requested: input.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(input.len() + (input.len() / 8) + 8);
    let mut flag_idx = 0usize;
    let mut bits_used = 8u8;

    let push_bit = |out: &mut Vec<u8>, flag_idx: &mut usize, bits_used: &mut u8, bit: u8| {
        if *bits_used == 8 {
            *flag_idx = out.len();
            out.push(0);
            *bits_used = 0;
        }
        if (bit & 1) != 0 {
            out[*flag_idx] |= 1u8 << *bits_used;
        }
        *bits_used += 1;
    };

    let mut i = 0usize;
    while i < input.len() {
        let win_start = i.saturating_sub(4095);
        let max_len = (input.len() - i).min(255);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if max_len >= 2 {
            let mut j = i;
            while j > win_start {
                j -= 1;
                if input[j] == input[i] {
                    let mut mlen = 1usize;
                    while mlen < max_len && input[j + mlen] == input[i + mlen] {
                        mlen += 1;
                    }
                    let dist = i - j;
                    if mlen > best_len && (mlen >= 3 || dist <= 255) {
                        best_len = mlen;
                        best_dist = dist;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }
        }

        if (2..=5).contains(&best_len) && best_dist <= 255 {
            push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
            push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
            let lcode = best_len - 2;
            push_bit(&mut out, &mut flag_idx, &mut bits_used, ((lcode >> 1) & 1) as u8);
            push_bit(&mut out, &mut flag_idx, &mut bits_used, (lcode & 1) as u8);
            out.push(best_dist as u8);
            i += best_len;
        } else if best_len >= 3 {
            push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
            push_bit(&mut out, &mut flag_idx, &mut bits_used, 0);
            if best_len <= 17 {
                let pair = ((best_dist << 4) | (best_len - 2)) as u16;
                out.push((pair >> 8) as u8);
                out.push((pair & 0xFF) as u8);
            } else {
                let pair = (best_dist << 4) as u16;
                out.push((pair >> 8) as u8);
                out.push((pair & 0xFF) as u8);
                out.push(best_len as u8);
            }
            i += best_len;
        } else {
            push_bit(&mut out, &mut flag_idx, &mut bits_used, 0);
            out.push(input[i]);
            i += 1;
        }
    }

    // End-of-stream marker: bits 1, 0 followed by 0x0000.
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 0);
    out.push(0x00);
    out.push(0x00);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_konami_kce_lz() {
        let mut src = Vec::new();
        src.extend_from_slice(&[0u8; 64]);
        for i in 0u8..128 {
            src.push(i.wrapping_mul(7).wrapping_add(3));
        }
        src.extend_from_slice(b"KONAMI_KCE_LZ_TEST_KONAMI_KCE_LZ_TEST_0123456789");
        let enc = encode_konami_kce_lz(&src).expect("encode kce-lz");
        assert!(enc.len() < src.len());
        let (dec, stats) = decode_konami_kce_lz_with_stats(&enc, src.len()).expect("decode kce-lz");
        assert_eq!(dec.bytes, src);
        assert_eq!(stats.decoded_len, src.len());
        assert_eq!(stats.consumed, enc.len());
    }

    #[test]
    fn roundtrip_konami_kce_lz4() {
        let mut src = Vec::new();
        src.extend_from_slice(&[0x5Au8; 96]);
        for i in 0u8..120 {
            src.push(i ^ 0xA5);
        }
        src.extend_from_slice(b"MONSTER_GATE_LZ4_TEST_MONSTER_GATE_LZ4_TEST_9999");
        let enc = encode_konami_kce_lz4(&src).expect("encode kce-lz4");
        assert!(enc.len() < src.len());
        let (dec, stats) =
            decode_konami_kce_lz4_with_stats(&enc, KONAMI_KCE_LZ4_MAX_OUTPUT).expect("decode kce-lz4");
        assert_eq!(dec.bytes, src);
        assert_eq!(stats.decoded_len, src.len());
        assert_eq!(stats.consumed, enc.len());
    }

    #[test]
    fn reject_empty_inputs() {
        assert!(decode_konami_kce_lz(&[], 1024).is_err());
        assert!(decode_konami_kce_lz4(&[], 1024).is_err());
    }
}
