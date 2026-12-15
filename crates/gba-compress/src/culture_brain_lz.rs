//! Culture Brain MSB-flag hybrid 1-byte/2-byte LZ77 compression codec.
//!
//! ## Ghidra Verification
//! Verified from retail Culture Brain (`mk=BA`, `comm-012`) decompilations — identical
//! 256-byte Thumb routine across all 31 retail Culture Brain GBA ROMs (`BQBJ::FUN_08003724`,
//! `AHBJ::FUN_08002ca4`, `BZWJ::FUN_08003ac8`):
//! - `+0x00`: `u32_le uncompressed_size`
//! - `+0x04..`: MSB-first flag bytes (`mask = 0x80`, shifted right each token, reloading
//!   a fresh flag byte whenever `mask` reaches `0`):
//!   - `flag == 0`: literal byte (`*dst++ = *src++`)
//!   - `flag == 1`, `b0 < 0x80`: 1-byte short backreference, `length = 2`, `dist = b0 + 1` (`1..=128`)
//!   - `flag == 1`, `b0 >= 0x80`: 2-byte long backreference,
//!     `length = ((b0 & 0x7F) >> 4) + 1` (`1..=8`),
//!     `dist = (((b0 & 0x0F) << 8) | b1) + 1` (`1..=4096`)

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use crate::DecodeOutcome;

/// Fixed header size (`u32_le uncompressed_size`).
pub const CULTURE_BRAIN_LZ_HEADER_LEN: usize = 4;

/// Maximum decompressed output size (`512 KiB`).
pub const CULTURE_BRAIN_LZ_MAX_OUTPUT: usize = 512 * 1024;

/// Decode statistics returned by [`decode_culture_brain_lz_with_stats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CultureBrainLzStats {
    /// Declared uncompressed output length from the 4-byte LE header.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed from the input slice (including the 4-byte header).
    pub consumed: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of 1-byte short backreferences executed (`len = 2, dist = 1..=128`).
    pub short_matches: usize,
    /// Number of 2-byte long backreferences executed (`len = 1..=8, dist = 1..=4096`).
    pub long_matches: usize,
}

impl CultureBrainLzStats {
    /// Total number of backreference tokens (`short_matches + long_matches`).
    #[must_use]
    pub const fn matches(&self) -> usize {
        self.short_matches + self.long_matches
    }
}

/// Decompress a Culture Brain MSB-flag LZ77 stream, returning both [`DecodeOutcome`]
/// and [`CultureBrainLzStats`].
pub fn decode_culture_brain_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CultureBrainLzStats)> {
    if input.len() < CULTURE_BRAIN_LZ_HEADER_LEN + 1 {
        return Err(Error::Truncated {
            offset: 0,
            needed: CULTURE_BRAIN_LZ_HEADER_LEN + 1,
            available: input.len(),
        });
    }

    let uncomp = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let cap = max_output.min(CULTURE_BRAIN_LZ_MAX_OUTPUT);
    if uncomp == 0 || uncomp > cap {
        return Err(Error::InvalidField {
            what: "culture_brain_lz_uncompressed_size",
            value: uncomp as u64,
        });
    }

    let mut pos = CULTURE_BRAIN_LZ_HEADER_LEN;
    let mut mask = 0x80u8;
    let mut flags = input[pos];
    pos += 1;

    let mut out = Vec::with_capacity(uncomp.min(65_536));
    let mut literals = 0usize;
    let mut short_matches = 0usize;
    let mut long_matches = 0usize;

    while out.len() < uncomp {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        if (flags & mask) == 0 {
            out.push(input[pos]);
            pos += 1;
            literals += 1;
            if out.len() >= uncomp {
                break;
            }
        } else {
            let b0 = input[pos];
            pos += 1;
            if (b0 & 0x80) == 0 {
                let dist = usize::from(b0) + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "culture_brain_lz_short_backref_dist",
                        value: dist as u64,
                    });
                }
                short_matches += 1;
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                    if out.len() >= uncomp {
                        break;
                    }
                }
                if out.len() >= uncomp {
                    break;
                }
            } else {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let b1 = input[pos];
                pos += 1;
                let length = usize::from((b0 & 0x7F) >> 4) + 1;
                let dist = ((usize::from(b0 & 0x0F) << 8) | usize::from(b1)) + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "culture_brain_lz_long_backref_dist",
                        value: dist as u64,
                    });
                }
                long_matches += 1;
                for _ in 0..length {
                    let b = out[out.len() - dist];
                    out.push(b);
                    if out.len() >= uncomp {
                        break;
                    }
                }
                if out.len() >= uncomp {
                    break;
                }
            }
        }

        mask >>= 1;
        if mask == 0 {
            mask = 0x80;
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            flags = input[pos];
            pos += 1;
        }
    }

    let stats = CultureBrainLzStats {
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

/// Decompress a Culture Brain MSB-flag LZ77 stream with a bounded output limit.
pub fn decode_culture_brain_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_culture_brain_lz_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Compress raw bytes into a Culture Brain MSB-flag LZ77 stream.
pub fn encode_culture_brain_lz(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.len() > CULTURE_BRAIN_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "culture_brain_lz_encode_input_too_large",
            value: raw.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(CULTURE_BRAIN_LZ_HEADER_LEN + raw.len());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    if raw.is_empty() {
        return Ok(out);
    }

    let mut pos = 0usize;
    while pos < raw.len() {
        let flag_pos = out.len();
        out.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8 {
            if pos >= raw.len() {
                break;
            }
            let mask = 0x80u8 >> bit;
            let win_start = pos.saturating_sub(4096);
            let max_len = (raw.len() - pos).min(8);

            let mut best_len = 0usize;
            let mut best_dist = 0usize;

            if max_len >= 2 {
                let mut cand = pos;
                while cand > win_start {
                    cand -= 1;
                    let dist = pos - cand;
                    let mut mlen = 0usize;
                    while mlen < max_len && raw[cand + mlen] == raw[pos + mlen] {
                        mlen += 1;
                    }
                    let profitable = (mlen == 2 && dist <= 128) || mlen >= 3;
                    if profitable && mlen > best_len {
                        best_len = mlen;
                        best_dist = dist;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len == 2 && best_dist <= 128 {
                flags |= mask;
                out.push((best_dist - 1) as u8);
                pos += 2;
            } else if best_len >= 3 {
                flags |= mask;
                let d = best_dist - 1;
                let b0 = 0x80 | (((best_len - 1) as u8) << 4) | ((d >> 8) as u8 & 0x0F);
                let b1 = (d & 0xFF) as u8;
                out.push(b0);
                out.push(b1);
                pos += best_len;
            } else {
                out.push(raw[pos]);
                pos += 1;
            }
        }
        out[flag_pos] = flags;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_repetitive_and_rle_overlap() {
        let mut raw = Vec::new();
        for i in 0..64u8 {
            raw.extend_from_slice(&[i, 0x00, 0x00, 0x00, 0x11, 0x22, 0x11, 0x22]);
        }
        raw.extend_from_slice(&[0x5Au8; 128]);
        let enc = encode_culture_brain_lz(&raw).expect("encode");
        assert!(enc.len() < raw.len());
        let (dec, stats) =
            decode_culture_brain_lz_with_stats(&enc, CULTURE_BRAIN_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.decoded_len, raw.len());
        assert!(stats.matches() > 10);
    }

    #[test]
    fn rejects_invalid_header_and_backref_before_start() {
        assert!(decode_culture_brain_lz(&[0, 0, 0, 0, 0], 1024).is_err());
        // Flag 0x80 -> immediate short backref with empty output buffer -> invalid
        assert!(decode_culture_brain_lz(&[16, 0, 0, 0, 0x80, 0x00], 1024).is_err());
        // Truncated input
        assert!(decode_culture_brain_lz(&[16, 0, 0, 0, 0x00, 0x41], 1024).is_err());
    }
}
