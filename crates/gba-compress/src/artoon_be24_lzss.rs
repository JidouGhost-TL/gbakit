//! Artoon headerless 24-bit BE Kosinski-variant LZSS compression (`compress.artoon-be24-lzss`).
//!
//! Used by Artoon / Nintendo *Yoshi Topsy-Turvy* (`KYGE`, IWRAM decompressor copied from
//! ROM `0x080002A4` -> `0x030000AC` and `0x080003AC` -> `0x030001B4`).
//!
//! ## Stream Format
//! - Header: 3-byte big-endian `u24` `uncompressed_size`.
//! - Control flags: 8-bit bytes pulled LSB-first on demand (`flags >>= 1`).
//! - Per token:
//!   - Bit `1`: copy 1 literal byte from the input stream.
//!   - Bit `0`, then bit `0` (short match):
//!     - Read 2 flag bits MSB-first into `n` (`0..=3`); `length = n + 2` (`2..=5`).
//!     - Read 1 byte `off_byte`; `distance = 256 - off_byte` (`1..=256`).
//!   - Bit `0`, then bit `1` (long match / EOF):
//!     - Read 16-bit little-endian `w`.
//!     - If `w == 0`: **EOF sentinel**; decompression terminates.
//!     - Else: `distance = 8192 - (w >> 3)` (`1..=8192`), `len_bits = w & 7`.
//!     - If `len_bits != 0`: `length = len_bits + 2` (`3..=9`).
//!     - If `len_bits == 0`: read 1 extra byte `ext`; `length = ext + 1` (`1..=256`).
//! - After the `0x0000` EOF sentinel, total decoded bytes must equal `uncompressed_size`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Fixed 3-byte header length (`u24` big-endian uncompressed size).
pub const ARTOON_BE24_LZSS_HEADER_LEN: usize = 3;

/// Maximum uncompressed output size accepted (512 KiB).
pub const ARTOON_BE24_LZSS_MAX_OUTPUT: usize = 512 * 1024;

/// Parsed 3-byte Artoon BE24 LZSS header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtoonBe24LzssHeader {
    /// Declared uncompressed size in bytes (`u24` big-endian).
    pub uncomp_size: usize,
}

/// Decode-time statistics for an Artoon BE24 LZSS stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtoonBe24LzssStats {
    /// Parsed header metadata.
    pub header: ArtoonBe24LzssHeader,
    /// Exact compressed bytes consumed (including the 3-byte header).
    pub consumed: usize,
    /// Exact decompressed output length in bytes.
    pub output_len: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of short matches (`00` prefix).
    pub short_matches: usize,
    /// Number of long matches (`01` prefix, non-zero word).
    pub long_matches: usize,
}

/// Parse the 3-byte big-endian `u24` uncompressed size header.
pub fn parse_artoon_be24_lzss_header(input: &[u8]) -> Result<ArtoonBe24LzssHeader> {
    if input.len() < ARTOON_BE24_LZSS_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: ARTOON_BE24_LZSS_HEADER_LEN,
            available: input.len(),
        });
    }
    let uncomp_size =
        ((input[0] as usize) << 16) | ((input[1] as usize) << 8) | (input[2] as usize);
    if uncomp_size == 0 || uncomp_size > ARTOON_BE24_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "artoon_be24_lzss_uncomp_size",
            value: uncomp_size as u64,
        });
    }
    Ok(ArtoonBe24LzssHeader { uncomp_size })
}

/// Decompress one Artoon BE24 LZSS stream starting at `input[0]` and return decode stats.
pub fn decode_artoon_be24_lzss_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, ArtoonBe24LzssStats)> {
    let header = parse_artoon_be24_lzss_header(input)?;
    let cap = max_output.min(ARTOON_BE24_LZSS_MAX_OUTPUT);
    if header.uncomp_size > cap {
        return Err(Error::ResourceLimit {
            resource: "artoon_be24_lzss_output",
            requested: header.uncomp_size as u64,
            limit: cap as u64,
        });
    }

    let mut pos = ARTOON_BE24_LZSS_HEADER_LEN;
    let mut flags = 0u8;
    let mut bits_left = 0u8;
    let mut out = Vec::with_capacity(header.uncomp_size.min(64 * 1024));
    let mut literals = 0usize;
    let mut short_matches = 0usize;
    let mut long_matches = 0usize;

    let read_bit = |pos: &mut usize, flags: &mut u8, bits_left: &mut u8| -> Result<u8> {
        if *bits_left == 0 {
            *flags = *input.get(*pos).ok_or(Error::Truncated {
                offset: *pos,
                needed: 1,
                available: 0,
            })?;
            *pos += 1;
            *bits_left = 8;
        }
        let bit = *flags & 1;
        *flags >>= 1;
        *bits_left -= 1;
        Ok(bit)
    };

    loop {
        if read_bit(&mut pos, &mut flags, &mut bits_left)? == 1 {
            let b = *input.get(pos).ok_or(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            })?;
            pos += 1;
            if out.len() >= header.uncomp_size {
                return Err(Error::InvalidField {
                    what: "artoon_be24_lzss_output_overflow",
                    value: (out.len() + 1) as u64,
                });
            }
            out.push(b);
            literals += 1;
        } else {
            let (dist, len) = if read_bit(&mut pos, &mut flags, &mut bits_left)? == 0 {
                let hi = read_bit(&mut pos, &mut flags, &mut bits_left)? as usize;
                let lo = read_bit(&mut pos, &mut flags, &mut bits_left)? as usize;
                let off_byte = *input.get(pos).ok_or(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                })? as usize;
                pos += 1;
                short_matches += 1;
                (256 - off_byte, ((hi << 1) | lo) + 2)
            } else {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len().saturating_sub(pos),
                    });
                }
                let word = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
                pos += 2;
                if word == 0 {
                    break;
                }
                let dist = 8192 - (word >> 3);
                let len_bits = word & 7;
                let len = if len_bits != 0 {
                    len_bits + 2
                } else {
                    let ext = *input.get(pos).ok_or(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    })? as usize;
                    pos += 1;
                    ext + 1
                };
                long_matches += 1;
                (dist, len)
            };

            if dist == 0 || dist > out.len() {
                return Err(Error::InvalidField {
                    what: "artoon_be24_lzss_backref_distance",
                    value: dist as u64,
                });
            }
            if out.len().saturating_add(len) > header.uncomp_size {
                return Err(Error::InvalidField {
                    what: "artoon_be24_lzss_output_overflow",
                    value: (out.len().saturating_add(len)) as u64,
                });
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }

    if out.len() != header.uncomp_size {
        return Err(Error::InvalidField {
            what: "artoon_be24_lzss_output_len_mismatch",
            value: out.len() as u64,
        });
    }

    let stats = ArtoonBe24LzssStats {
        header,
        consumed: pos,
        output_len: out.len(),
        literals,
        short_matches,
        long_matches,
    };
    Ok((DecodeOutcome { bytes: out, consumed: pos }, stats))
}

/// Decompress one Artoon BE24 LZSS stream starting at `input[0]`.
pub fn decode_artoon_be24_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_artoon_be24_lzss_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Compress raw bytes into an Artoon BE24 LZSS stream (`u24` BE header + LSB-first flags + `0x0000` EOF).
pub fn encode_artoon_be24_lzss(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > ARTOON_BE24_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "artoon_be24_lzss_encode_len",
            value: data.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(data.len() + 16);
    out.push(((data.len() >> 16) & 0xFF) as u8);
    out.push(((data.len() >> 8) & 0xFF) as u8);
    out.push((data.len() & 0xFF) as u8);

    let mut flag_idx = 0usize;
    let mut bit_pos = 8u8; // forces allocation of first flag byte on first push_bit

    let push_bit = |out: &mut Vec<u8>, flag_idx: &mut usize, bit_pos: &mut u8, bit: u8| {
        if *bit_pos == 8 {
            *flag_idx = out.len();
            out.push(0);
            *bit_pos = 0;
        }
        if bit != 0 {
            out[*flag_idx] |= 1u8 << *bit_pos;
        }
        *bit_pos += 1;
    };

    let mut i = 0usize;
    while i < data.len() {
        let win_start = i.saturating_sub(8192);
        let max_len = (data.len() - i).min(256);
        let mut best_dist = 0usize;
        let mut best_len = 0usize;

        if max_len >= 2 {
            let mut cand = i;
            while cand > win_start {
                cand -= 1;
                if data[cand] != data[i] {
                    continue;
                }
                let mut l = 1usize;
                while l < max_len && data[cand + l] == data[i + l] {
                    l += 1;
                }
                let dist = i - cand;
                // Short match needs len >= 2 and dist <= 256; long match needs len >= 3.
                let usable = l >= 3 || (l == 2 && dist <= 256);
                if usable && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if (2..=5).contains(&best_len) && best_dist <= 256 {
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, 0);
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, 0);
            let n = best_len - 2;
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, ((n >> 1) & 1) as u8);
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, (n & 1) as u8);
            out.push((256 - best_dist) as u8);
            i += best_len;
        } else if best_len >= 3 {
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, 0);
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, 1);
            let dist_code = 8192 - best_dist;
            if best_len <= 9 {
                let word = ((dist_code << 3) | (best_len - 2)) as u16;
                out.extend_from_slice(&word.to_le_bytes());
            } else {
                let word = (dist_code << 3) as u16;
                out.extend_from_slice(&word.to_le_bytes());
                out.push((best_len - 1) as u8);
            }
            i += best_len;
        } else {
            push_bit(&mut out, &mut flag_idx, &mut bit_pos, 1);
            out.push(data[i]);
            i += 1;
        }
    }

    // EOF sentinel: flag bits `0`, `1`, followed by `0x0000`.
    push_bit(&mut out, &mut flag_idx, &mut bit_pos, 0);
    push_bit(&mut out, &mut flag_idx, &mut bit_pos, 1);
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mixed_and_rle_overlap() {
        let mut plain = Vec::new();
        plain.extend_from_slice(b"YOSHI TOPSY-TURVY ARTOON KOSINSKI LZSS! ");
        plain.extend(std::iter::repeat_n(0x5Au8, 300));
        plain.extend_from_slice(b"YOSHI TOPSY-TURVY ARTOON KOSINSKI LZSS! ");
        for i in 0..128u8 {
            plain.push(i.wrapping_mul(7));
        }
        let encoded = encode_artoon_be24_lzss(&plain).expect("encode");
        assert!(encoded.len() < plain.len());
        let (decoded, stats) =
            decode_artoon_be24_lzss_with_stats(&encoded, ARTOON_BE24_LZSS_MAX_OUTPUT)
                .expect("decode");
        assert_eq!(decoded.bytes, plain);
        assert_eq!(decoded.consumed, encoded.len());
        assert_eq!(stats.output_len, plain.len());
        assert!(stats.long_matches > 0);
    }

    #[test]
    fn rejects_invalid_distance_and_length_mismatch() {
        // Declared size = 4, flag bit 0, 0, len=2, off=0 -> dist=256 > out.len()=0
        let bad_dist = [0x00, 0x00, 0x04, 0x00, 0x00];
        assert!(decode_artoon_be24_lzss(&bad_dist, 1024).is_err());

        // Declared size = 4, immediate EOF (bits 0, 1 + 0x0000) -> 0 != 4
        let bad_len = [0x00, 0x00, 0x04, 0x02, 0x00, 0x00];
        assert!(decode_artoon_be24_lzss(&bad_len, 1024).is_err());
    }
}
