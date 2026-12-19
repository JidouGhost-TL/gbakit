//! Crawfish Interactive / HotGen `LZNP` LZSS codec (`compress.crawfish-lznp`).
//!
//! Clean-room implementation verified against the ARM IWRAM decompressor at
//! `0x080005a8..0x08000674` in *Street Fighter Alpha 3* (`AZUE`) and shared verbatim
//! across *Star Wars - Jedi Power Battles* (`ASWE`), *Kelly Slater's Pro Surfer* (`AS3E`),
//! *2 in 1 Game Pack - THUG + Kelly Slater* (`BX4E`), *Medal of Honor - Infiltrator* (`BMHE`),
//! and *Egg Mania* (`AEME`).
//!
//! ## Framing
//! - Framed (`"LZNP"`):
//!   - `+0x00..+0x04`: ASCII magic `b"LZNP"`
//!   - `+0x04..+0x08`: `u32` big-endian uncompressed byte length
//!   - `+0x08..`: raw LZNP bitstream terminated by a `dist == 0` long token
//! - Headerless (raw): starts directly at the LZNP bitstream.
//!
//! ## Bitstream Format
//! Control bytes are read as needed and shifted LSB-first (8 tokens per flag byte):
//! - bit `0`: **literal byte** — copy next input byte to output.
//! - bit `1`: **back-reference** — read `b0`:
//!   - `b0 >= 0x60`: **1-byte short 2-byte match**: `dist = 0x100 - b0` (`1..=160`), `len = 2`.
//!   - `b0 < 0x60`: **long match** — read `b1`:
//!     - `dist = ((b0 & 0x0F) << 8) | b1`
//!     - `dist == 0`: **end-of-stream terminator**
//!     - `len = (b0 >> 4) + 3` (`3..=7` for `b0 < 0x50`)
//!     - if `b0 >= 0x50`: read `ext`, `len = 8 + ext` (`8..=263`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte ASCII magic for framed Crawfish/HotGen `LZNP` streams.
pub const MAGIC_CRAWFISH_LZNP: &[u8; 4] = b"LZNP";
/// Header size for framed `"LZNP"` streams (`magic[4] + uncomp_be[4]`).
pub const CRAWFISH_LZNP_HEADER_LEN: usize = 8;
/// Default maximum decompressed output size (2 MiB).
pub const CRAWFISH_LZNP_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Statistics returned alongside raw/framed Crawfish `LZNP` decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawfishLznpStats {
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of back-reference tokens executed (short + long).
    pub backrefs: usize,
}

/// Decode a raw (headerless) `dist == 0`-terminated Crawfish/HotGen `LZNP` stream.
pub fn decode_crawfish_lznp_raw_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CrawfishLznpStats)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut literals = 0usize;
    let mut backrefs = 0usize;

    while pos < input.len() {
        let flags = input[pos];
        pos += 1;

        for bit in 0..8u8 {
            if (flags >> bit) & 1 == 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                if out.len() >= max_output {
                    return Err(Error::ResourceLimit {
                        resource: "crawfish_lznp_output_bytes",
                        requested: (out.len() + 1) as u64,
                        limit: max_output as u64,
                    });
                }
                out.push(input[pos]);
                pos += 1;
                literals += 1;
            } else {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let b0 = input[pos];
                pos += 1;

                if b0 >= 0x60 {
                    let dist = 0x100usize - usize::from(b0);
                    if dist > out.len() {
                        return Err(Error::Malformed(
                            "crawfish LZNP short match distance exceeds output".into(),
                        ));
                    }
                    if out.len() + 2 > max_output {
                        return Err(Error::ResourceLimit {
                            resource: "crawfish_lznp_output_bytes",
                            requested: (out.len() + 2) as u64,
                            limit: max_output as u64,
                        });
                    }
                    for _ in 0..2 {
                        let byte = out[out.len() - dist];
                        out.push(byte);
                    }
                    backrefs += 1;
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
                    let dist = ((usize::from(b0 & 0x0F)) << 8) | usize::from(b1);
                    if dist == 0 {
                        return Ok((
                            DecodeOutcome {
                                bytes: out,
                                consumed: pos,
                            },
                            CrawfishLznpStats { literals, backrefs },
                        ));
                    }
                    if dist > out.len() {
                        return Err(Error::Malformed(
                            "crawfish LZNP long match distance exceeds output".into(),
                        ));
                    }
                    let mut count = usize::from(b0 >> 4) + 3;
                    if b0 >= 0x50 {
                        if pos >= input.len() {
                            return Err(Error::Truncated {
                                offset: pos,
                                needed: 1,
                                available: 0,
                            });
                        }
                        count += usize::from(input[pos]);
                        pos += 1;
                    }
                    if out.len() + count > max_output {
                        return Err(Error::ResourceLimit {
                            resource: "crawfish_lznp_output_bytes",
                            requested: (out.len() + count) as u64,
                            limit: max_output as u64,
                        });
                    }
                    for _ in 0..count {
                        let byte = out[out.len() - dist];
                        out.push(byte);
                    }
                    backrefs += 1;
                }
            }
        }
    }

    Err(Error::Truncated {
        offset: pos,
        needed: 2,
        available: 0,
    })
}

/// Decode a raw (headerless) Crawfish/HotGen `LZNP` stream.
pub fn decode_crawfish_lznp_raw(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_crawfish_lznp_raw_with_stats(input, max_output).map(|(out, _)| out)
}

/// Decode a framed `"LZNP"` stream (`b"LZNP"` + `u32_be` uncompressed size + raw bitstream).
pub fn decode_crawfish_lznp(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < CRAWFISH_LZNP_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: CRAWFISH_LZNP_HEADER_LEN,
            available: input.len(),
        });
    }
    if &input[..4] != MAGIC_CRAWFISH_LZNP {
        return Err(Error::Malformed("missing LZNP magic".into()));
    }
    let declared_len = u32::from_be_bytes([input[4], input[5], input[6], input[7]]) as usize;
    if declared_len == 0 || declared_len > max_output {
        return Err(Error::Malformed(
            "LZNP declared uncompressed length out of range".into(),
        ));
    }
    let (mut outcome, _) = decode_crawfish_lznp_raw_with_stats(
        &input[CRAWFISH_LZNP_HEADER_LEN..],
        max_output,
    )?;
    outcome.consumed += CRAWFISH_LZNP_HEADER_LEN;
    Ok(outcome)
}

/// Encode `plain` into a raw (headerless) `dist == 0`-terminated Crawfish/HotGen `LZNP` stream.
pub fn encode_crawfish_lznp_raw(plain: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(plain.len() + (plain.len() / 8) + 8);
    let mut pos = 0usize;
    let mut flag_pos = 0usize;
    let mut bit_idx = 8u8;

    let push_flag_bit = |out: &mut Vec<u8>, flag_pos: &mut usize, bit_idx: &mut u8, is_match: bool| {
        if *bit_idx == 8 {
            *flag_pos = out.len();
            out.push(0);
            *bit_idx = 0;
        }
        if is_match {
            out[*flag_pos] |= 1u8 << *bit_idx;
        }
        *bit_idx += 1;
    };

    while pos < plain.len() {
        // Greedy search up to 4095 bytes back, up to 263 bytes long
        let max_dist = pos.min(0x0FFF);
        let max_len = (plain.len() - pos).min(263);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if max_len >= 2 && max_dist >= 1 {
            let win_start = pos - max_dist;
            for cand in (win_start..pos).rev() {
                let dist = pos - cand;
                if plain[cand] != plain[pos] || plain[cand + 1] != plain[pos + 1] {
                    continue;
                }
                let mut l = 2usize;
                while l < max_len && plain[cand + l] == plain[pos + l] {
                    l += 1;
                }
                // Short 2-byte match requires dist <= 160; long matches require len >= 3
                if l == 2 && dist > 160 {
                    continue;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len == 2 && best_dist <= 160 {
            push_flag_bit(&mut out, &mut flag_pos, &mut bit_idx, true);
            out.push((0x100usize - best_dist) as u8);
            pos += 2;
        } else if best_len >= 3 {
            push_flag_bit(&mut out, &mut flag_pos, &mut bit_idx, true);
            let hi_dist = ((best_dist >> 8) & 0x0F) as u8;
            let lo_dist = (best_dist & 0xFF) as u8;
            if best_len < 8 {
                let len_nib = ((best_len - 3) as u8) << 4;
                out.push(len_nib | hi_dist);
                out.push(lo_dist);
            } else {
                out.push(0x50 | hi_dist);
                out.push(lo_dist);
                out.push((best_len - 8) as u8);
            }
            pos += best_len;
        } else {
            push_flag_bit(&mut out, &mut flag_pos, &mut bit_idx, false);
            out.push(plain[pos]);
            pos += 1;
        }
    }

    // Emit end-of-stream terminator: flag bit 1, b0 = 0x00, b1 = 0x00 (dist == 0)
    push_flag_bit(&mut out, &mut flag_pos, &mut bit_idx, true);
    out.push(0x00);
    out.push(0x00);
    Ok(out)
}

/// Encode `plain` into a framed `"LZNP"` stream (`b"LZNP"` + `u32_be` length + raw bitstream).
pub fn encode_crawfish_lznp(plain: &[u8]) -> Result<Vec<u8>> {
    if plain.is_empty() {
        return Err(Error::InvalidField {
            what: "crawfish_lznp_encode_len",
            value: 0,
        });
    }
    let raw = encode_crawfish_lznp_raw(plain)?;
    let mut out = Vec::with_capacity(CRAWFISH_LZNP_HEADER_LEN + raw.len());
    out.extend_from_slice(MAGIC_CRAWFISH_LZNP);
    out.extend_from_slice(&(plain.len() as u32).to_be_bytes());
    out.extend_from_slice(&raw);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_framed_and_raw_crawfish_lznp() {
        let mut plain = Vec::new();
        for _ in 0..8 {
            plain.extend_from_slice(b"STREET_FIGHTER_ALPHA_3_LZNP_TEST_");
        }
        plain.extend_from_slice(&[0x44u8; 300]); // triggers extended length (>= 8)
        plain.extend_from_slice(&[0x12, 0x34, 0x12, 0x34]); // triggers short 2-byte match

        let framed = encode_crawfish_lznp(&plain).expect("encode framed");
        assert_eq!(&framed[..4], MAGIC_CRAWFISH_LZNP);
        let dec = decode_crawfish_lznp(&framed, CRAWFISH_LZNP_MAX_OUTPUT).expect("decode framed");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, framed.len());

        let raw = encode_crawfish_lznp_raw(&plain).expect("encode raw");
        let (dec_raw, stats) =
            decode_crawfish_lznp_raw_with_stats(&raw, CRAWFISH_LZNP_MAX_OUTPUT)
                .expect("decode raw");
        assert_eq!(dec_raw.bytes, plain);
        assert_eq!(dec_raw.consumed, raw.len());
        assert!(stats.backrefs >= 4);
    }

    #[test]
    fn rejects_invalid_magic_and_out_of_bounds_backref() {
        assert!(decode_crawfish_lznp(b"NOPE\x00\x00\x00\x10\x00", 1024).is_err());
        // Flag 0x01 (backref) on empty output with short match 0xFF (dist=1) -> error
        assert!(decode_crawfish_lznp_raw(&[0x01, 0xFF], 1024).is_err());
    }
}
