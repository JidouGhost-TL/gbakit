//! Banpresto `0xFC` Pattern-RLE + Absolute-Offset LZ compression codec (`compress.banpresto-fc-lz`).
//!
//! Clean-room implementation verified against *Dragon Drive - World D Break* (`A5GJ`,
//! `FUN_08113afc` / `FUN_08113c44`).
//!
//! ## Wire Format
//! NUL-terminated token stream (no leading size header):
//! - `b0 == 0x00`: end of stream.
//! - `0x01..=0x7F`: literal run of `b0` bytes (`1..=127`).
//! - `0x80..=0xFF`: read `b1` and form 16-bit big-endian command `w = (b0 << 8) | b1`:
//!   - If `(w & 0xFC00) == 0xFC00` (`b0 >= 0xFC`): **absolute-offset back-reference**
//!     - Read `src_off: u16` (little-endian offset from start of output buffer).
//!     - `length = w & 0x03FF` (`1..=1023`).
//!     - Copy `length` bytes from `out[src_off..]`.
//!   - Otherwise (`0x80 <= b0 < 0xFC`): **pattern-repeat RLE**
//!     - `pat_len = ((b0 & 0x7C) >> 2) + 1` (`1..=31` bytes).
//!     - `repeat = w & 0x03FF` (`1..=1023` repetitions).
//!     - Read `pat_len` literal pattern bytes and emit them `repeat` times.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed output size (`256 KiB`).
pub const BANPRESTO_FC_LZ_MAX_OUTPUT: usize = 256 * 1024;

/// Statistics collected during `compress.banpresto-fc-lz` decompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BanprestoFcLzStats {
    /// Exact compressed byte length consumed from input (including trailing `0x00`).
    pub consumed: usize,
    /// Total decompressed output byte length.
    pub decompressed_len: usize,
    /// Number of `0xFCxx` absolute-offset back-reference tokens decoded.
    pub fc_backrefs: usize,
    /// Number of `0x80..=0xFB` pattern-repeat tokens decoded.
    pub pat_repeats: usize,
    /// Number of `0x01..=0x7F` literal-run tokens decoded.
    pub literals: usize,
}

/// Decode a `compress.banpresto-fc-lz` stream and return output bytes plus token statistics.
pub fn decode_banpresto_fc_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(Vec<u8>, BanprestoFcLzStats)> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }

    let mut out = Vec::with_capacity(input.len().min(64 * 1024));
    let mut pos = 0usize;
    let mut fc_backrefs = 0usize;
    let mut pat_repeats = 0usize;
    let mut literals = 0usize;

    loop {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let b0 = input[pos];
        pos += 1;
        if b0 == 0 {
            break;
        }

        if (b0 & 0x80) == 0 {
            let lit = b0 as usize;
            if pos + lit > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: lit,
                    available: input.len() - pos,
                });
            }
            if out.len() + lit > max_output {
                return Err(Error::InvalidField {
                    what: "banpresto_fc_lz output limit",
                    value: (out.len() + lit) as u64,
                });
            }
            out.extend_from_slice(&input[pos..pos + lit]);
            pos += lit;
            literals += 1;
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
            let w = ((b0 as u16) << 8) | (b1 as u16);

            if (w & 0xFC00) == 0xFC00 {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len() - pos,
                    });
                }
                let src_off = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
                pos += 2;
                let length = (w & 0x03FF) as usize;
                if length == 0 || src_off >= out.len() {
                    return Err(Error::InvalidField {
                        what: "banpresto_fc_lz backref",
                        value: ((src_off as u64) << 16) | (length as u64),
                    });
                }
                if out.len() + length > max_output {
                    return Err(Error::InvalidField {
                        what: "banpresto_fc_lz output limit",
                        value: (out.len() + length) as u64,
                    });
                }
                for k in 0..length {
                    let b = out[src_off + k];
                    out.push(b);
                }
                fc_backrefs += 1;
            } else {
                let pat_len = (((b0 & 0x7C) >> 2) as usize) + 1;
                let repeat = (w & 0x03FF) as usize;
                if repeat == 0 {
                    return Err(Error::InvalidField {
                        what: "banpresto_fc_lz repeat count",
                        value: 0,
                    });
                }
                if pos + pat_len > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: pat_len,
                        available: input.len() - pos,
                    });
                }
                let add = pat_len.saturating_mul(repeat);
                if out.len() + add > max_output {
                    return Err(Error::InvalidField {
                        what: "banpresto_fc_lz output limit",
                        value: (out.len() + add) as u64,
                    });
                }
                let pat = &input[pos..pos + pat_len];
                pos += pat_len;
                for _ in 0..repeat {
                    out.extend_from_slice(pat);
                }
                pat_repeats += 1;
            }
        }
    }

    let stats = BanprestoFcLzStats {
        consumed: pos,
        decompressed_len: out.len(),
        fc_backrefs,
        pat_repeats,
        literals,
    };
    Ok((out, stats))
}

/// Decode a `compress.banpresto-fc-lz` stream.
pub fn decode_banpresto_fc_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (bytes, stats) = decode_banpresto_fc_lz_with_stats(input, max_output)?;
    Ok(DecodeOutcome {
        bytes,
        consumed: stats.consumed,
    })
}

/// Encode raw bytes into a valid `compress.banpresto-fc-lz` stream.
pub fn encode_banpresto_fc_lz(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() {
        return Err(Error::InvalidField {
            what: "banpresto_fc_lz empty input",
            value: 0,
        });
    }

    let mut out = Vec::with_capacity(raw.len() + 8);
    let mut i = 0usize;
    let mut lit_buf: Vec<u8> = Vec::with_capacity(127);

    let flush_literals = |out: &mut Vec<u8>, lit_buf: &mut Vec<u8>| {
        if !lit_buf.is_empty() {
            out.push(lit_buf.len() as u8);
            out.extend_from_slice(lit_buf);
            lit_buf.clear();
        }
    };

    while i < raw.len() {
        // 1. Check 1-byte or 2-byte pattern repeat (saves bytes when run >= 4 bytes).
        let mut rle_len = 1usize;
        while i + rle_len < raw.len() && rle_len < 1023 && raw[i + rle_len] == raw[i] {
            rle_len += 1;
        }
        if rle_len >= 4 {
            flush_literals(&mut out, &mut lit_buf);
            let w = 0x8000u16 | (rle_len as u16);
            out.push((w >> 8) as u8);
            out.push((w & 0xFF) as u8);
            out.push(raw[i]);
            i += rle_len;
            continue;
        }

        // 2. Check absolute-offset back-reference (`0xFCxx`, 4-byte token; saves when match >= 5).
        let mut best_len = 0usize;
        let mut best_off = 0usize;
        let max_len = 1023usize.min(raw.len() - i);
        if max_len >= 5 && i > 0 {
            let search_end = i.min(0x1_0000);
            let search_start = search_end.saturating_sub(4096);
            for cand in search_start..search_end {
                if raw[cand] != raw[i] {
                    continue;
                }
                let mut mlen = 1usize;
                while mlen < max_len && raw[cand + mlen] == raw[i + mlen] {
                    mlen += 1;
                }
                if mlen >= 5 && mlen > best_len {
                    best_len = mlen;
                    best_off = cand;
                    if best_len >= 64 {
                        break;
                    }
                }
            }
        }

        if best_len >= 5 {
            flush_literals(&mut out, &mut lit_buf);
            let w = 0xFC00u16 | (best_len as u16);
            out.push((w >> 8) as u8);
            out.push((w & 0xFF) as u8);
            out.extend_from_slice(&(best_off as u16).to_le_bytes());
            i += best_len;
        } else {
            lit_buf.push(raw[i]);
            i += 1;
            if lit_buf.len() == 127 {
                flush_literals(&mut out, &mut lit_buf);
            }
        }
    }

    flush_literals(&mut out, &mut lit_buf);
    out.push(0x00);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_rle_backref_and_literals() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"DRAGON DRIVE WORLD D BREAK ");
        raw.extend(std::iter::repeat_n(0x00, 96));
        raw.extend_from_slice(b"DRAGON DRIVE WORLD D BREAK ");
        raw.extend(std::iter::repeat_n(0xAA, 40));
        raw.extend_from_slice(b"END_MARKER_12345");

        let enc = encode_banpresto_fc_lz(&raw).expect("encode");
        assert!(enc.len() < raw.len());
        let (dec, stats) =
            decode_banpresto_fc_lz_with_stats(&enc, BANPRESTO_FC_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec, raw);
        assert_eq!(stats.consumed, enc.len());
        assert!(stats.pat_repeats >= 2);
        assert!(stats.fc_backrefs >= 1);
    }

    #[test]
    fn decodes_multi_byte_pattern_repeat() {
        // pat_len = ((0x84 & 0x7C) >> 2) + 1 = 2, repeat = 4, pattern = [0x12, 0x34], then 0x00
        let stream = [0x84, 0x04, 0x12, 0x34, 0x00];
        let dec = decode_banpresto_fc_lz(&stream, BANPRESTO_FC_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.consumed, stream.len());
        assert_eq!(dec.bytes, [0x12, 0x34, 0x12, 0x34, 0x12, 0x34, 0x12, 0x34]);
    }

    #[test]
    fn rejects_invalid_streams() {
        assert!(decode_banpresto_fc_lz(&[], BANPRESTO_FC_LZ_MAX_OUTPUT).is_err());
        // Missing terminator
        assert!(decode_banpresto_fc_lz(&[0x01, 0xFF], BANPRESTO_FC_LZ_MAX_OUTPUT).is_err());
        // Out-of-bounds FC backref
        assert!(
            decode_banpresto_fc_lz(&[0xFC, 0x04, 0x00, 0x00, 0x00], BANPRESTO_FC_LZ_MAX_OUTPUT)
                .is_err()
        );
    }
}
