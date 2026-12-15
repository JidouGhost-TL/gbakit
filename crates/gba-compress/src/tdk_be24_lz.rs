//! TDK Core / Success BE24-LZSS compression codec (`compress.tdk-be24-lz`).
//!
//! Clean-room implementation verified against retail GBA ROMs including
//! *Cardcaptor Sakura - Sakura Card de Mini Game* (`BK3J`, `FUN_08002294` / `FUN_08002f68`)
//! and *Shimura Ken no Baka Tonosama* (`A64J`).
//!
//! ## Wire Format
//! - **Header (3 bytes):** 24-bit big-endian uncompressed byte length:
//!   `dst_len = (src[0] << 16) | (src[1] << 8) | src[2]`.
//! - **Token Stream** (repeats until `out.len() == dst_len`):
//!   - `ctrl < 0x80`: literal run of `(ctrl + 1)` bytes (`1..=128`).
//!   - `ctrl >= 0x80`: 2-byte back-reference `(ctrl, b2)`:
//!     - `distance = (((ctrl & 0x03) << 8) | b2) + 1` (`1..=1024`)
//!     - `length = ((ctrl & 0x7C) >> 2) + 3` (`3..=34`)
//!     - Copies `length` bytes byte-by-byte from `out[out.len() - distance]`
//!       (supporting RLE overlap when `distance < length`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed output size (`256 KiB`).
pub const TDK_BE24_LZ_MAX_OUTPUT: usize = 256 * 1024;

/// Maximum back-reference distance (`1024` bytes).
const MAX_DISTANCE: usize = 1024;

/// Minimum back-reference match length (`3` bytes).
const MIN_MATCH: usize = 3;

/// Maximum back-reference match length (`34` bytes).
const MAX_MATCH: usize = 34;

/// Maximum literal run length (`128` bytes).
const MAX_LITERAL: usize = 128;

/// Statistics collected during `compress.tdk-be24-lz` decompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TdkBe24LzStats {
    /// Exact compressed byte length consumed from the input slice (including 3-byte header).
    pub consumed: usize,
    /// Declared and produced decompressed byte length.
    pub decompressed_len: usize,
    /// Number of back-reference tokens decoded.
    pub backrefs: usize,
    /// Number of literal-run tokens decoded.
    pub literals: usize,
}

/// Decode a `compress.tdk-be24-lz` stream and return both output bytes and token statistics.
pub fn decode_tdk_be24_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(Vec<u8>, TdkBe24LzStats)> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }

    let dst_len = ((input[0] as usize) << 16) | ((input[1] as usize) << 8) | (input[2] as usize);
    if dst_len == 0 || dst_len > max_output {
        return Err(Error::InvalidField {
            what: "tdk_be24_lz decompressed length",
            value: dst_len as u64,
        });
    }

    let mut out = Vec::with_capacity(dst_len.min(64 * 1024));
    let mut pos = 3usize;
    let mut backrefs = 0usize;
    let mut literals = 0usize;

    while out.len() < dst_len {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let ctrl = input[pos];
        pos += 1;

        if (ctrl & 0x80) == 0 {
            let count = (ctrl as usize) + 1;
            if pos + count > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: count,
                    available: input.len() - pos,
                });
            }
            if out.len() + count > dst_len {
                return Err(Error::InvalidField {
                    what: "tdk_be24_lz literal overshoot",
                    value: (out.len() + count) as u64,
                });
            }
            out.extend_from_slice(&input[pos..pos + count]);
            pos += count;
            literals += 1;
        } else {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b2 = input[pos];
            pos += 1;

            let distance = ((((ctrl & 0x03) as usize) << 8) | (b2 as usize)) + 1;
            let length = (((ctrl & 0x7C) >> 2) as usize) + MIN_MATCH;

            if distance > out.len() {
                return Err(Error::InvalidField {
                    what: "tdk_be24_lz backref distance",
                    value: distance as u64,
                });
            }
            if out.len() + length > dst_len {
                return Err(Error::InvalidField {
                    what: "tdk_be24_lz backref overshoot",
                    value: (out.len() + length) as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - distance];
                out.push(b);
            }
            backrefs += 1;
        }
    }

    let stats = TdkBe24LzStats {
        consumed: pos,
        decompressed_len: dst_len,
        backrefs,
        literals,
    };
    Ok((out, stats))
}

/// Decode a `compress.tdk-be24-lz` stream.
pub fn decode_tdk_be24_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (bytes, stats) = decode_tdk_be24_lz_with_stats(input, max_output)?;
    Ok(DecodeOutcome {
        bytes,
        consumed: stats.consumed,
    })
}

/// Encode raw bytes into a valid `compress.tdk-be24-lz` stream.
pub fn encode_tdk_be24_lz(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || raw.len() > 0x00FF_FFFF {
        return Err(Error::InvalidField {
            what: "tdk_be24_lz input length",
            value: raw.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(raw.len() + 16);
    out.push(((raw.len() >> 16) & 0xFF) as u8);
    out.push(((raw.len() >> 8) & 0xFF) as u8);
    out.push((raw.len() & 0xFF) as u8);

    let mut i = 0usize;
    let mut lit_buf: Vec<u8> = Vec::with_capacity(MAX_LITERAL);

    let flush_literals = |out: &mut Vec<u8>, lit_buf: &mut Vec<u8>| {
        if !lit_buf.is_empty() {
            out.push((lit_buf.len() - 1) as u8);
            out.extend_from_slice(lit_buf);
            lit_buf.clear();
        }
    };

    while i < raw.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_len = MAX_MATCH.min(raw.len() - i);

        if max_len >= MIN_MATCH && i > 0 {
            let win_start = i.saturating_sub(MAX_DISTANCE);
            for cand in win_start..i {
                let mut mlen = 0usize;
                while mlen < max_len && raw[cand + mlen] == raw[i + mlen] {
                    mlen += 1;
                }
                if mlen >= MIN_MATCH && mlen > best_len {
                    best_len = mlen;
                    best_dist = i - cand;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= MIN_MATCH {
            flush_literals(&mut out, &mut lit_buf);
            let dist_enc = best_dist - 1;
            let len_enc = best_len - MIN_MATCH;
            let b0 = 0x80 | ((len_enc as u8) << 2) | (((dist_enc >> 8) & 0x03) as u8);
            let b1 = (dist_enc & 0xFF) as u8;
            out.push(b0);
            out.push(b1);
            i += best_len;
        } else {
            lit_buf.push(raw[i]);
            i += 1;
            if lit_buf.len() == MAX_LITERAL {
                flush_literals(&mut out, &mut lit_buf);
            }
        }
    }

    flush_literals(&mut out, &mut lit_buf);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_literals_and_rle_backrefs() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"CARDCAPTOR SAKURA ");
        raw.extend(std::iter::repeat_n(0x5A, 64));
        raw.extend_from_slice(b"CARDCAPTOR SAKURA ");
        for i in 0..256u16 {
            raw.push((i & 0xFF) as u8);
        }
        raw.extend(std::iter::repeat_n(0x00, 128));

        let enc = encode_tdk_be24_lz(&raw).expect("encode");
        assert!(enc.len() < raw.len());
        let (dec, stats) =
            decode_tdk_be24_lz_with_stats(&enc, TDK_BE24_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec, raw);
        assert_eq!(stats.consumed, enc.len());
        assert_eq!(stats.decompressed_len, raw.len());
        assert!(stats.backrefs >= 4);
    }

    #[test]
    fn rejects_invalid_and_overshoot_streams() {
        assert!(decode_tdk_be24_lz(&[], TDK_BE24_LZ_MAX_OUTPUT).is_err());
        assert!(decode_tdk_be24_lz(&[0, 0, 0, 0], TDK_BE24_LZ_MAX_OUTPUT).is_err());
        // Declared length 2, but literal token requests 3 bytes.
        assert!(decode_tdk_be24_lz(&[0, 0, 2, 0x02, 1, 2, 3], TDK_BE24_LZ_MAX_OUTPUT).is_err());
        // Backref before any output.
        assert!(decode_tdk_be24_lz(&[0, 0, 4, 0x80, 0x00], TDK_BE24_LZ_MAX_OUTPUT).is_err());
    }
}
