//! Konami Mugenborg LSB-BE16 LZSS Compression (`compress.konami-mugenborg-lz`).
//!
//! Used by Konami's *Mugenborg* (`AG6J`) graphics/palette engine (`FUN_080f0808`).
//!
//! ## Stream Format
//! - LSB-first bit buffer refilled 1 byte at a time from the input stream whenever exhausted.
//! - Token loop:
//!   - Bit `0`: emit 1 literal byte from the input stream.
//!   - Bit `1`, then bit `0` (**long match / EOF**):
//!     - Read 16-bit big-endian `word = (b0 << 8) | b1`.
//!     - If `word == 0`: end-of-stream sentinel; stop and return.
//!     - `distance = word >> 4` (`1..=4095`).
//!     - If `(word & 0x0F) == 0`: read extra byte `ext`; `length = ext + 1` (`1..=256`).
//!     - Else: `length = (word & 0x0F) + 2` (`3..=17`).
//!   - Bit `1`, then bit `1` (**short match**):
//!     - Read 2 bits `l0`, `l1`; `length = l0 * 2 + l1 + 2` (`2..=5`).
//!     - Read 1 byte `d`; `distance = if d == 0 { 256 } else { d }` (`1..=256`).
//!   - Copy `length` bytes from `out[out.len() - distance]` (RLE overlap allowed).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output size accepted for one chunk (`256 KiB`).
pub const KONAMI_MUGENBORG_LZ_MAX_OUTPUT: usize = 256 * 1024;

/// Decode-time statistics for a Konami Mugenborg LZSS stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiMugenborgLzStats {
    /// Decoded uncompressed length.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed (including `0x0000` EOF sentinel).
    pub consumed: usize,
    /// Number of literal bytes decoded.
    pub literals: usize,
    /// Number of back-reference matches decoded.
    pub matches: usize,
}

/// Decompress one Konami Mugenborg LZSS stream starting at `input[0]` and return stats.
pub fn decode_konami_mugenborg_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, KonamiMugenborgLzStats)> {
    let cap = max_output.min(KONAMI_MUGENBORG_LZ_MAX_OUTPUT);
    let mut pos = 0usize;
    let mut buf = 0u8;
    let mut left = 0u8;
    let mut out = Vec::with_capacity(4096.min(cap));
    let mut literals = 0usize;
    let mut matches = 0usize;

    let read_bit = |pos: &mut usize, buf: &mut u8, left: &mut u8| -> Result<u8> {
        if *left == 0 {
            *buf = *input.get(*pos).ok_or(Error::Truncated {
                offset: *pos,
                needed: 1,
                available: 0,
            })?;
            *pos += 1;
            *left = 8;
        }
        let b = *buf & 1;
        *buf >>= 1;
        *left -= 1;
        Ok(b)
    };

    loop {
        let b0 = read_bit(&mut pos, &mut buf, &mut left)?;
        if b0 == 0 {
            let lit = *input.get(pos).ok_or(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            })?;
            pos += 1;
            if out.len() >= cap {
                return Err(Error::InvalidField {
                    what: "Konami Mugenborg LZ output limit exceeded",
                    value: cap as u64,
                });
            }
            out.push(lit);
            literals += 1;
            continue;
        }

        let b1 = read_bit(&mut pos, &mut buf, &mut left)?;
        let (dist, length) = if b1 == 0 {
            if pos + 2 > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 2,
                    available: input.len().saturating_sub(pos),
                });
            }
            let word = u16::from_be_bytes([input[pos], input[pos + 1]]);
            pos += 2;
            if word == 0 {
                let stats = KonamiMugenborgLzStats {
                    decoded_len: out.len(),
                    consumed: pos,
                    literals,
                    matches,
                };
                return Ok((
                    DecodeOutcome {
                        bytes: out,
                        consumed: pos,
                    },
                    stats,
                ));
            }
            let d = usize::from(word >> 4);
            let len_nib = usize::from(word & 0x0F);
            let l = if len_nib == 0 {
                let ext = *input.get(pos).ok_or(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                })?;
                pos += 1;
                usize::from(ext) + 1
            } else {
                len_nib + 2
            };
            (d, l)
        } else {
            let l0 = usize::from(read_bit(&mut pos, &mut buf, &mut left)?);
            let l1 = usize::from(read_bit(&mut pos, &mut buf, &mut left)?);
            let d_byte = *input.get(pos).ok_or(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            })?;
            pos += 1;
            let d = if d_byte == 0 {
                256
            } else {
                usize::from(d_byte)
            };
            (d, l0 * 2 + l1 + 2)
        };

        if dist == 0 || dist > out.len() {
            return Err(Error::InvalidField {
                what: "Konami Mugenborg LZ back-reference distance",
                value: dist as u64,
            });
        }
        if out.len() + length > cap {
            return Err(Error::InvalidField {
                what: "Konami Mugenborg LZ output limit exceeded",
                value: (out.len() + length) as u64,
            });
        }
        for _ in 0..length {
            let b = out[out.len() - dist];
            out.push(b);
        }
        matches += 1;
    }
}

/// Decompress one Konami Mugenborg LZSS stream starting at `input[0]`.
pub fn decode_konami_mugenborg_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_konami_mugenborg_lz_with_stats(input, max_output).map(|(o, _)| o)
}

/// Compress `input` into a Konami Mugenborg LZSS stream terminated by `0x0000`.
pub fn encode_konami_mugenborg_lz(input: &[u8]) -> Result<Vec<u8>> {
    if input.len() > KONAMI_MUGENBORG_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Konami Mugenborg LZ input length",
            value: input.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(input.len() + 16);
    let mut bit_idx: Option<usize> = None;
    let mut bits_used = 0u8;

    let push_bit = |out: &mut Vec<u8>, idx: &mut Option<usize>, used: &mut u8, bit: u8| {
        if idx.is_none() || *used == 8 {
            *idx = Some(out.len());
            out.push(0);
            *used = 0;
        }
        let pos = idx.unwrap();
        if bit != 0 {
            out[pos] |= 1u8 << *used;
        }
        *used += 1;
    };

    let mut i = 0usize;
    while i < input.len() {
        let max_dist = i.min(4095);
        let max_len = (input.len() - i).min(256);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        for d in 1..=max_dist {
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

        if (2..=5).contains(&best_len) && best_dist <= 256 {
            push_bit(&mut out, &mut bit_idx, &mut bits_used, 1);
            push_bit(&mut out, &mut bit_idx, &mut bits_used, 1);
            let lcode = best_len - 2;
            push_bit(&mut out, &mut bit_idx, &mut bits_used, ((lcode >> 1) & 1) as u8);
            push_bit(&mut out, &mut bit_idx, &mut bits_used, (lcode & 1) as u8);
            out.push(if best_dist == 256 { 0 } else { best_dist as u8 });
            i += best_len;
        } else if best_len >= 3 {
            push_bit(&mut out, &mut bit_idx, &mut bits_used, 1);
            push_bit(&mut out, &mut bit_idx, &mut bits_used, 0);
            if best_len <= 17 {
                let word = ((best_dist as u16) << 4) | ((best_len - 2) as u16);
                out.extend_from_slice(&word.to_be_bytes());
            } else {
                let word = (best_dist as u16) << 4;
                out.extend_from_slice(&word.to_be_bytes());
                out.push((best_len - 1) as u8);
            }
            i += best_len;
        } else {
            push_bit(&mut out, &mut bit_idx, &mut bits_used, 0);
            out.push(input[i]);
            i += 1;
        }
    }

    // Emit EOF sentinel: bits `1, 0` followed by `0x0000`.
    push_bit(&mut out, &mut bit_idx, &mut bits_used, 1);
    push_bit(&mut out, &mut bit_idx, &mut bits_used, 0);
    out.extend_from_slice(&[0u8, 0u8]);

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_konami_mugenborg_lz() {
        let mut data = Vec::new();
        for _ in 0..10 {
            data.extend_from_slice(b"KONAMI_MUGENBORG_LZSS_0123456789_ZZZZZZZZZZ");
        }
        let encoded = encode_konami_mugenborg_lz(&data).unwrap();
        assert!(encoded.len() < data.len());
        let (decoded, stats) =
            decode_konami_mugenborg_lz_with_stats(&encoded, KONAMI_MUGENBORG_LZ_MAX_OUTPUT)
                .unwrap();
        assert_eq!(decoded.bytes, data);
        assert_eq!(decoded.consumed, encoded.len());
        assert!(stats.matches >= 2);
    }

    #[test]
    fn decodes_retail_palette_sample() {
        // Real 16-color (32-byte) palette from AG6J @ 0x427cd0 + 0x10.
        let sample = [
            0x00, 0x00, 0x00, 0x42, 0x7e, 0x64, 0x7e, 0x86, 0x7e, 0x00, 0xa8, 0x7e, 0xca, 0x7e,
            0xec, 0x7e, 0x0e, 0x7f, 0x00, 0x30, 0x7f, 0x53, 0x7f, 0x75, 0x7f, 0x97, 0x7f, 0x00,
            0xb9, 0x7f, 0xbb, 0x7f, 0xdd, 0x7f, 0xff, 0x7f, 0x01, 0x00, 0x00,
        ];
        let (decoded, stats) =
            decode_konami_mugenborg_lz_with_stats(&sample, 4096).unwrap();
        assert_eq!(decoded.bytes.len(), 32);
        assert_eq!(stats.consumed, 39);
    }

    #[test]
    fn rejects_invalid_backref() {
        // Bit 1, 1 (short match) at offset 0 -> dist > out.len()
        assert!(decode_konami_mugenborg_lz(&[0x03, 0x01], 1024).is_err());
    }
}
