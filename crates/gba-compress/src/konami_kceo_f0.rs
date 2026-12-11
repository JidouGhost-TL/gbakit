//! Konami KCEO `0xF0` variable-length LZ/RLE compression codec.
//!
//! Header (4 bytes):
//! - `+0`: `0xF0` magic byte.
//! - `+1..+4`: `uncompressed_size` (`u24 LE`, `32..=0x100000`).
//!
//! Prefix-extended command stream (maintains accumulators `r5 = 0`, `r6 = 0`):
//! - `0xxxxxxx yyyyyyyy`: 2-byte big-endian LZ back-reference:
//!   - `w = (cmd << 8) | next_byte`
//!   - `length = ((r6 << 4) | (w & 0xF)) + 2`
//!   - `dist = (r5 << 11) | ((w >> 4) & 0x7FF)`
//!   - resets `r5 = 0; r6 = 0`, requires `1 <= dist <= history_len + out_cur`.
//! - `11xxxxxx`: distance prefix accumulator `r5 = (r5 << 6) + (cmd & 0x3F)` (`<= 0x10000`).
//! - `101xxxxx`: length prefix accumulator `r6 = (r6 << 5) | (cmd & 0x1F)` (`<= 0x10000`).
//! - `1000xxxx <val>`: RLE fill of `(cmd & 0xF) + 1` (`1..=16`) copies of `<val>`.
//! - `1001xxxx <bytes...>`: literal run of `(cmd & 0xF) + 1` (`1..=16`) bytes.
//!
//! Multi-strip frames (e.g., 3x12,800 B strips for 240x160 8bpp screens) share
//! sliding-window history across contiguous `0xF0` chunks.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Magic header tag byte for Konami KCEO `0xF0` streams.
pub const MAGIC_KONAMI_KCEO_F0: u8 = 0xF0;

/// Fixed 4-byte header length (`0xF0` + `u24 LE` uncompressed length).
pub const KONAMI_KCEO_F0_HEADER_LEN: usize = 4;

/// Minimum accepted uncompressed size per chunk (32 bytes).
pub const KONAMI_KCEO_F0_MIN_OUTPUT: usize = 32;

/// Maximum accepted uncompressed size per chunk (1 MiB).
pub const KONAMI_KCEO_F0_MAX_OUTPUT: usize = 0x10_0000;

/// Maximum allowed prefix accumulator value (`r5` / `r6`).
pub const KONAMI_KCEO_F0_MAX_PREFIX: usize = 0x1_0000;

/// Maximum combined history buffer size across chained strips (4 MiB).
pub const KONAMI_KCEO_F0_MAX_HISTORY: usize = 4 * 1024 * 1024;

/// Upper bound on initial output vector pre-allocation (64 KiB).
const PREALLOC_CAP: usize = 64 * 1024;

/// Compiled ARM IWRAM decompressor signature (`mov r7, #0x700; add r7, r7, #0xff`).
pub const KONAMI_KCEO_F0_ARM_SIG: [u8; 8] = [0x07, 0x7C, 0xA0, 0xE3, 0xFF, 0x70, 0x87, 0xE2];

/// Secondary ARM magic comparison signature (`cmp r3, #0xf0`) within 48 bytes of [`KONAMI_KCEO_F0_ARM_SIG`].
pub const KONAMI_KCEO_F0_CMP_SIG: [u8; 4] = [0xF0, 0x00, 0x53, 0xE3];

/// Decode statistics for a single Konami KCEO `0xF0` chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiKceoF0Stats {
    /// Declared uncompressed output length from the 4-byte header.
    pub out_len: usize,
    /// Exact consumed compressed byte length (including the 4-byte header).
    pub consumed: usize,
    /// Number of LZ back-reference commands executed in this chunk.
    pub lz_ops: usize,
}

/// Parse and validate the 4-byte Konami KCEO `0xF0` chunk header, returning `out_len`.
pub fn parse_konami_kceo_f0_header(input: &[u8]) -> Result<usize> {
    if input.len() < KONAMI_KCEO_F0_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: KONAMI_KCEO_F0_HEADER_LEN,
            available: input.len(),
        });
    }
    if input[0] != MAGIC_KONAMI_KCEO_F0 {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 magic",
            value: u64::from(input[0]),
        });
    }
    let out_len =
        usize::from(input[1]) | (usize::from(input[2]) << 8) | (usize::from(input[3]) << 16);
    if !(KONAMI_KCEO_F0_MIN_OUTPUT..=KONAMI_KCEO_F0_MAX_OUTPUT).contains(&out_len) {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 out_len",
            value: out_len as u64,
        });
    }
    Ok(out_len)
}

/// Decode one Konami KCEO `0xF0` chunk, appending decoded bytes into `history`.
///
/// Back-references may reach into bytes already present in `history` (used for
/// multi-strip frames). On failure, `history` is rolled back to its original length.
pub fn decode_konami_kceo_f0_chunk_into(
    input: &[u8],
    history: &mut Vec<u8>,
    max_output: usize,
) -> Result<KonamiKceoF0Stats> {
    let out_len = parse_konami_kceo_f0_header(input)?;
    let cap = max_output.min(KONAMI_KCEO_F0_MAX_OUTPUT);
    if out_len > cap {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 max_output limit",
            value: out_len as u64,
        });
    }
    let start_len = history.len();
    let target_total = start_len.checked_add(out_len).ok_or(Error::InvalidField {
        what: "Konami KCEO F0 history overflow",
        value: out_len as u64,
    })?;
    if target_total > KONAMI_KCEO_F0_MAX_HISTORY {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 history limit",
            value: target_total as u64,
        });
    }

    history.reserve(out_len.min(PREALLOC_CAP));
    let res = decode_chunk_body(input, out_len, history);
    if res.is_err() {
        history.truncate(start_len);
    }
    res
}

fn decode_chunk_body(
    input: &[u8],
    out_len: usize,
    history: &mut Vec<u8>,
) -> Result<KonamiKceoF0Stats> {
    let mut pos = KONAMI_KCEO_F0_HEADER_LEN;
    let mut out_cur = 0usize;
    let mut r5 = 0usize;
    let mut r6 = 0usize;
    let mut lz_ops = 0usize;

    while out_cur < out_len {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let cmd = input[pos];
        pos += 1;

        if (cmd & 0x80) == 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let w = (usize::from(cmd) << 8) | usize::from(input[pos]);
            pos += 1;
            let length = ((r6 << 4) | (w & 0xF)) + 2;
            let dist = (r5 << 11) | ((w >> 4) & 0x7FF);
            r5 = 0;
            r6 = 0;

            if dist == 0 || dist > history.len() {
                return Err(Error::InvalidField {
                    what: "Konami KCEO F0 backref distance",
                    value: dist as u64,
                });
            }
            let next_cur = out_cur.checked_add(length).ok_or(Error::InvalidField {
                what: "Konami KCEO F0 backref length overflow",
                value: length as u64,
            })?;
            if next_cur > out_len {
                return Err(Error::InvalidField {
                    what: "Konami KCEO F0 backref overrun",
                    value: next_cur as u64,
                });
            }
            for _ in 0..length {
                let b = history[history.len() - dist];
                history.push(b);
            }
            out_cur = next_cur;
            lz_ops += 1;
        } else if (cmd & 0x60) != 0 {
            if (cmd & 0x40) != 0 {
                r5 = (r5 << 6).saturating_add(usize::from(cmd & 0x3F));
                if r5 > KONAMI_KCEO_F0_MAX_PREFIX {
                    return Err(Error::InvalidField {
                        what: "Konami KCEO F0 distance prefix overflow",
                        value: r5 as u64,
                    });
                }
            } else {
                r6 = (r6 << 5) | usize::from(cmd & 0x1F);
                if r6 > KONAMI_KCEO_F0_MAX_PREFIX {
                    return Err(Error::InvalidField {
                        what: "Konami KCEO F0 length prefix overflow",
                        value: r6 as u64,
                    });
                }
            }
        } else {
            let cnt = usize::from(cmd & 0xF) + 1;
            let next_cur = out_cur.checked_add(cnt).ok_or(Error::InvalidField {
                what: "Konami KCEO F0 output overflow",
                value: cnt as u64,
            })?;
            if next_cur > out_len {
                return Err(Error::InvalidField {
                    what: "Konami KCEO F0 literal/RLE overrun",
                    value: next_cur as u64,
                });
            }
            if (cmd & 0x10) == 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let val = input[pos];
                pos += 1;
                history.resize(history.len() + cnt, val);
            } else {
                let end = pos.checked_add(cnt).ok_or(Error::InvalidField {
                    what: "Konami KCEO F0 literal offset overflow",
                    value: pos as u64,
                })?;
                if end > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: cnt,
                        available: input.len().saturating_sub(pos),
                    });
                }
                history.extend_from_slice(&input[pos..end]);
                pos = end;
            }
            out_cur = next_cur;
        }
    }

    if out_cur != out_len || r5 != 0 || r6 != 0 {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 trailing prefix or length mismatch",
            value: out_cur as u64,
        });
    }

    Ok(KonamiKceoF0Stats {
        out_len,
        consumed: pos,
        lz_ops,
    })
}

/// Decompress a standalone Konami KCEO `0xF0` chunk starting at `input[0]`,
/// returning both the decoded bytes and chunk statistics.
pub fn decode_konami_kceo_f0_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, KonamiKceoF0Stats)> {
    let mut history = Vec::new();
    let stats = decode_konami_kceo_f0_chunk_into(input, &mut history, max_output)?;
    Ok((
        DecodeOutcome {
            bytes: history,
            consumed: stats.consumed,
        },
        stats,
    ))
}

/// Decompress a standalone Konami KCEO `0xF0` chunk starting at `input[0]`.
pub fn decode_konami_kceo_f0(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_konami_kceo_f0_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Fast zero-allocation validation of a Konami KCEO `0xF0` chunk given `history_len`
/// prior decoded bytes in the sliding window.
pub fn validate_konami_kceo_f0_chunk(
    input: &[u8],
    history_len: usize,
    max_output: usize,
) -> Result<KonamiKceoF0Stats> {
    let out_len = parse_konami_kceo_f0_header(input)?;
    let cap = max_output.min(KONAMI_KCEO_F0_MAX_OUTPUT);
    if out_len > cap {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 max_output limit",
            value: out_len as u64,
        });
    }
    if history_len
        .checked_add(out_len)
        .is_none_or(|t| t > KONAMI_KCEO_F0_MAX_HISTORY)
    {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 history limit",
            value: out_len as u64,
        });
    }

    let mut pos = KONAMI_KCEO_F0_HEADER_LEN;
    let mut out_cur = 0usize;
    let mut r5 = 0usize;
    let mut r6 = 0usize;
    let mut lz_ops = 0usize;

    while out_cur < out_len {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let cmd = input[pos];
        pos += 1;

        if (cmd & 0x80) == 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let w = (usize::from(cmd) << 8) | usize::from(input[pos]);
            pos += 1;
            let length = ((r6 << 4) | (w & 0xF)) + 2;
            let dist = (r5 << 11) | ((w >> 4) & 0x7FF);
            r5 = 0;
            r6 = 0;

            let avail_hist = history_len.saturating_add(out_cur);
            if dist == 0 || dist > avail_hist {
                return Err(Error::InvalidField {
                    what: "Konami KCEO F0 backref distance",
                    value: dist as u64,
                });
            }
            let next_cur = out_cur.checked_add(length).ok_or(Error::InvalidField {
                what: "Konami KCEO F0 backref length overflow",
                value: length as u64,
            })?;
            if next_cur > out_len {
                return Err(Error::InvalidField {
                    what: "Konami KCEO F0 backref overrun",
                    value: next_cur as u64,
                });
            }
            out_cur = next_cur;
            lz_ops += 1;
        } else if (cmd & 0x60) != 0 {
            if (cmd & 0x40) != 0 {
                r5 = (r5 << 6).saturating_add(usize::from(cmd & 0x3F));
                if r5 > KONAMI_KCEO_F0_MAX_PREFIX {
                    return Err(Error::InvalidField {
                        what: "Konami KCEO F0 distance prefix overflow",
                        value: r5 as u64,
                    });
                }
            } else {
                r6 = (r6 << 5) | usize::from(cmd & 0x1F);
                if r6 > KONAMI_KCEO_F0_MAX_PREFIX {
                    return Err(Error::InvalidField {
                        what: "Konami KCEO F0 length prefix overflow",
                        value: r6 as u64,
                    });
                }
            }
        } else {
            let cnt = usize::from(cmd & 0xF) + 1;
            let next_cur = out_cur.checked_add(cnt).ok_or(Error::InvalidField {
                what: "Konami KCEO F0 output overflow",
                value: cnt as u64,
            })?;
            if next_cur > out_len {
                return Err(Error::InvalidField {
                    what: "Konami KCEO F0 literal/RLE overrun",
                    value: next_cur as u64,
                });
            }
            if (cmd & 0x10) == 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                pos += 1;
            } else {
                let end = pos.checked_add(cnt).ok_or(Error::InvalidField {
                    what: "Konami KCEO F0 literal offset overflow",
                    value: pos as u64,
                })?;
                if end > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: cnt,
                        available: input.len().saturating_sub(pos),
                    });
                }
                pos = end;
            }
            out_cur = next_cur;
        }
    }

    if out_cur != out_len || r5 != 0 || r6 != 0 {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 trailing prefix or length mismatch",
            value: out_cur as u64,
        });
    }

    Ok(KonamiKceoF0Stats {
        out_len,
        consumed: pos,
        lz_ops,
    })
}

/// Compress a byte slice into a Konami KCEO `0xF0` stream, optionally using `history`
/// as prior sliding-window bytes (for multi-strip frames).
pub fn encode_konami_kceo_f0_with_history(data: &[u8], history: &[u8]) -> Result<Vec<u8>> {
    if !(KONAMI_KCEO_F0_MIN_OUTPUT..=KONAMI_KCEO_F0_MAX_OUTPUT).contains(&data.len()) {
        return Err(Error::InvalidField {
            what: "Konami KCEO F0 encode input length",
            value: data.len() as u64,
        });
    }

    let mut combined = Vec::with_capacity(history.len() + data.len());
    combined.extend_from_slice(history);
    combined.extend_from_slice(data);
    let base = history.len();

    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    out.push(MAGIC_KONAMI_KCEO_F0);
    out.push((data.len() & 0xFF) as u8);
    out.push(((data.len() >> 8) & 0xFF) as u8);
    out.push(((data.len() >> 16) & 0xFF) as u8);

    let mut pos = 0usize;
    let mut lit_buf: Vec<u8> = Vec::with_capacity(16);

    let flush_literals = |lit_buf: &mut Vec<u8>, out: &mut Vec<u8>| {
        if !lit_buf.is_empty() {
            debug_assert!(lit_buf.len() <= 16);
            out.push(0x90 | ((lit_buf.len() - 1) as u8));
            out.extend_from_slice(lit_buf);
            lit_buf.clear();
        }
    };

    while pos < data.len() {
        let abs_pos = base + pos;
        let rem = data.len() - pos;

        // Check RLE run length.
        let cur_b = data[pos];
        let mut rle_len = 1usize;
        while rle_len < rem.min(16) && data[pos + rle_len] == cur_b {
            rle_len += 1;
        }

        // Search window up to 4096 bytes (exercises distance prefix when dist >= 2048).
        let max_dist = abs_pos.min(4096);
        let max_match = rem.min(256);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        for dist in 1..=max_dist {
            let mut mlen = 0usize;
            while mlen < max_match && combined[abs_pos - dist + mlen] == combined[abs_pos + mlen] {
                mlen += 1;
            }
            if mlen > best_len {
                best_len = mlen;
                best_dist = dist;
                if best_len == max_match {
                    break;
                }
            }
        }

        if best_len >= 3 && best_len >= rle_len {
            flush_literals(&mut lit_buf, &mut out);
            let len_enc = best_len - 2;
            let dist_hi = best_dist >> 11;
            let dist_lo = best_dist & 0x7FF;
            let len_hi = len_enc >> 4;
            let len_lo = len_enc & 0xF;

            if dist_hi > 0 {
                // Emit 6-bit distance prefix chunks (most-significant first).
                if dist_hi > 0x3F {
                    out.push(0xC0 | (((dist_hi >> 6) & 0x3F) as u8));
                }
                out.push(0xC0 | ((dist_hi & 0x3F) as u8));
            }
            if len_hi > 0 {
                if len_hi > 0x1F {
                    out.push(0xA0 | (((len_hi >> 5) & 0x1F) as u8));
                }
                out.push(0xA0 | ((len_hi & 0x1F) as u8));
            }
            let w = (dist_lo << 4) | len_lo;
            out.push(((w >> 8) & 0x7F) as u8);
            out.push((w & 0xFF) as u8);
            pos += best_len;
        } else if rle_len >= 3 {
            flush_literals(&mut lit_buf, &mut out);
            out.push(0x80 | ((rle_len - 1) as u8));
            out.push(cur_b);
            pos += rle_len;
        } else {
            lit_buf.push(cur_b);
            pos += 1;
            if lit_buf.len() == 16 {
                flush_literals(&mut lit_buf, &mut out);
            }
        }
    }

    flush_literals(&mut lit_buf, &mut out);
    Ok(out)
}

/// Compress a standalone byte slice into a Konami KCEO `0xF0` stream.
pub fn encode_konami_kceo_f0(data: &[u8]) -> Result<Vec<u8>> {
    encode_konami_kceo_f0_with_history(data, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_opcodes_including_prefixes_and_rle() {
        // Build a synthetic stream of 2100 bytes exercising:
        // - Literal run (`1001xxxx`)
        // - RLE fill (`1000xxxx`)
        // - Distance prefix (`11xxxxxx`, dist = 2060 > 0x7FF)
        // - Length prefix (`101xxxxx`, len = 24 > 17)
        let mut expected = Vec::with_capacity(2100);
        expected.extend_from_slice(&[0x12, 0x34, 0x56, 0x78]); // 4 literals
        expected.extend(std::iter::repeat_n(0xABu8, 2056)); // RLE + LZ fill
        // Backref from dist=2060 (start of buffer) of length 40
        for i in 0..40 {
            let b = expected[i];
            expected.push(b);
        }
        assert_eq!(expected.len(), 2100);

        let enc = encode_konami_kceo_f0(&expected).unwrap();
        assert!(enc.len() < expected.len());
        let (dec, stats) = decode_konami_kceo_f0_with_stats(&enc, KONAMI_KCEO_F0_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, expected);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.out_len, 2100);
        assert!(stats.lz_ops >= 1);

        let vstats = validate_konami_kceo_f0_chunk(&enc, 0, KONAMI_KCEO_F0_MAX_OUTPUT).unwrap();
        assert_eq!(vstats, stats);
    }

    #[test]
    fn decodes_strip_chained_history() {
        let strip0: Vec<u8> = (0..128u8).cycle().take(512).collect();
        // Strip 1 references bytes from strip 0 via sliding-window history.
        let mut strip1 = Vec::with_capacity(512);
        strip1.extend_from_slice(&strip0[0..256]);
        strip1.extend_from_slice(&strip0[64..320]);

        let enc0 = encode_konami_kceo_f0(&strip0).unwrap();
        let enc1 = encode_konami_kceo_f0_with_history(&strip1, &strip0).unwrap();

        // Strip 1 should fail standalone (references into strip 0) or decode cleanly with history.
        let mut hist = Vec::new();
        let st0 = decode_konami_kceo_f0_chunk_into(&enc0, &mut hist, KONAMI_KCEO_F0_MAX_OUTPUT).unwrap();
        assert_eq!(st0.out_len, 512);
        let st1 = decode_konami_kceo_f0_chunk_into(&enc1, &mut hist, KONAMI_KCEO_F0_MAX_OUTPUT).unwrap();
        assert_eq!(st1.out_len, 512);
        assert_eq!(&hist[..512], strip0.as_slice());
        assert_eq!(&hist[512..], strip1.as_slice());

        // Validate path with history_len = 512
        let vst1 = validate_konami_kceo_f0_chunk(&enc1, 512, KONAMI_KCEO_F0_MAX_OUTPUT).unwrap();
        assert_eq!(vst1, st1);
    }

    #[test]
    fn rejects_malformed_and_truncated_kceo_f0() {
        // Bad magic
        assert!(decode_konami_kceo_f0(&[0x10, 0x40, 0x00, 0x00], 1024).is_err());
        // Too short header
        assert!(decode_konami_kceo_f0(&[0xF0, 0x40, 0x00], 1024).is_err());
        // out_len < 32
        assert!(decode_konami_kceo_f0(&[0xF0, 0x10, 0x00, 0x00], 1024).is_err());
        // Dist == 0 backref
        let bad_dist0 = [0xF0, 32, 0, 0, 0x00, 0x00];
        assert!(decode_konami_kceo_f0(&bad_dist0, 1024).is_err());
        // Trailing unconsumed prefix at end of stream (r5 != 0)
        let mut bad_prefix = vec![0xF0, 32, 0, 0];
        bad_prefix.push(0x8F); // RLE 16
        bad_prefix.push(0x11);
        bad_prefix.push(0xC1); // r5 = 1
        bad_prefix.push(0x8F); // RLE 16 -> reaches out_len=32 with r5 != 0!
        bad_prefix.push(0x22);
        assert!(decode_konami_kceo_f0(&bad_prefix, 1024).is_err());
        assert!(validate_konami_kceo_f0_chunk(&bad_prefix, 0, 1024).is_err());

        // History rollback on failed decode_into
        let mut hist = vec![0xAA, 0xBB];
        assert!(decode_konami_kceo_f0_chunk_into(&bad_prefix, &mut hist, 1024).is_err());
        assert_eq!(hist, vec![0xAA, 0xBB]);
    }
}
