//! Clean-room raw (headerless) Yaz0-style LZSS codec.
//!
//! Used by Nintendo's GBA Classic NES / Famicom Mini (`F***`) two-stage boot loader
//! to compress the Stage 2 emulator payload (unpacked by Stage 1 into VRAM
//! `0x06000000..dst_end` with externally provided output length).
//!
//! Stream format (MSB-first 8-bit flag groups):
//! - Flag bit `1`: 1 literal byte.
//! - Flag bit `0`: back-reference with `disp = (((b0 & 0x0F) << 8) | b1) + 1` (`1..=4096`):
//!   - If `b0 >= 0x10`: 2-byte token, `length = (b0 >> 4) + 2` (`3..=17`).
//!   - If `b0 < 0x10`: 3-byte token, `length = b2 + 0x12` (`18..=273`).

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Hard upper bound on decoded output size (16 MiB) to guard against OOM on malformed inputs.
pub const YAZ0_MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// Maximum back-reference distance (12-bit displacement + 1).
pub const YAZ0_MAX_WINDOW: usize = 4096;

/// Minimum back-reference match length.
pub const YAZ0_MIN_MATCH: usize = 3;

/// Maximum back-reference match length (`0xFF + 0x12`).
pub const YAZ0_MAX_MATCH: usize = 273;

const PREALLOC_CAP: usize = 64 * 1024;
const HASH_BITS: usize = 12;
const HASH_SIZE: usize = 1 << HASH_BITS;
const HASH_MASK: usize = HASH_SIZE - 1;
const MAX_CHAIN_STEPS: usize = 4096;

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Decode a raw (headerless) Yaz0-style LZSS stream of known `expected_len` bytes.
pub fn decode_yaz0_raw(
    input: &[u8],
    expected_len: usize,
    max_output: usize,
) -> Result<DecodeOutcome> {
    let effective_limit = max_output.min(YAZ0_MAX_OUTPUT);
    if expected_len > effective_limit {
        return Err(Error::ResourceLimit {
            resource: "yaz0_decoded_bytes",
            requested: expected_len as u64,
            limit: effective_limit as u64,
        });
    }

    let mut out = Vec::with_capacity(expected_len.min(PREALLOC_CAP));
    let mut pos: usize = 0;

    while out.len() < expected_len {
        let flags = *input.get(pos).ok_or_else(|| trunc(pos, 1, input.len()))?;
        pos = pos
            .checked_add(1)
            .ok_or_else(|| Error::Malformed("yaz0 input cursor overflow".into()))?;

        for bit in 0..8u8 {
            if out.len() >= expected_len {
                break;
            }
            if (flags & (0x80 >> bit)) != 0 {
                let lit = *input.get(pos).ok_or_else(|| trunc(pos, 1, input.len()))?;
                pos = pos
                    .checked_add(1)
                    .ok_or_else(|| Error::Malformed("yaz0 input cursor overflow".into()))?;
                out.push(lit);
            } else {
                let b0 = *input.get(pos).ok_or_else(|| trunc(pos, 2, input.len()))?;
                let b1 = *input
                    .get(pos + 1)
                    .ok_or_else(|| trunc(pos, 2, input.len()))?;
                pos = pos
                    .checked_add(2)
                    .ok_or_else(|| Error::Malformed("yaz0 input cursor overflow".into()))?;

                let length = if b0 >= 0x10 {
                    ((b0 >> 4) as usize) + 2
                } else {
                    let b2 = *input.get(pos).ok_or_else(|| trunc(pos, 1, input.len()))?;
                    pos = pos
                        .checked_add(1)
                        .ok_or_else(|| Error::Malformed("yaz0 input cursor overflow".into()))?;
                    (b2 as usize) + 0x12
                };

                let disp = ((((b0 & 0x0F) as usize) << 8) | (b1 as usize)) + 1;
                if disp > out.len() {
                    return Err(Error::Malformed(format!(
                        "yaz0 back-reference disp {disp} exceeds output length {} at offset {pos}",
                        out.len()
                    )));
                }

                let copy_len = length.min(expected_len - out.len());
                for _ in 0..copy_len {
                    let src_idx = out.len() - disp;
                    let byte = out[src_idx];
                    out.push(byte);
                }
            }
        }
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

#[inline]
fn hash3(data: &[u8], pos: usize) -> usize {
    let a = data[pos] as usize;
    let b = data[pos + 1] as usize;
    let c = data[pos + 2] as usize;
    ((a << 8) ^ (b << 4) ^ c) & HASH_MASK
}

/// Find the longest match in `[pos.saturating_sub(YAZ0_MAX_WINDOW) .. pos]`.
fn find_best_match(
    data: &[u8],
    pos: usize,
    head: &[u32; HASH_SIZE],
    prev: &[u32],
) -> Option<(usize, usize)> {
    let remaining = data.len() - pos;
    if remaining < YAZ0_MIN_MATCH {
        return None;
    }
    let max_len = remaining.min(YAZ0_MAX_MATCH);
    let min_pos = pos.saturating_sub(YAZ0_MAX_WINDOW);

    let mut best_len = YAZ0_MIN_MATCH - 1;
    let mut best_disp = 0usize;

    let h = hash3(data, pos);
    let mut cand = head[h];
    let mut steps = 0usize;

    while cand != u32::MAX && steps < MAX_CHAIN_STEPS {
        let c = cand as usize;
        if c < min_pos {
            break;
        }
        // Quick rejection on best_len byte and first byte.
        if data[c + best_len] == data[pos + best_len] && data[c] == data[pos] {
            let mut len = 1usize;
            while len < max_len && data[c + len] == data[pos + len] {
                len += 1;
            }
            if len > best_len {
                best_len = len;
                best_disp = pos - c;
                if best_len == max_len {
                    break;
                }
            }
        }
        cand = prev[c];
        steps += 1;
    }

    if best_len >= YAZ0_MIN_MATCH {
        Some((best_disp, best_len))
    } else {
        None
    }
}

#[inline]
fn insert_hash(data: &[u8], pos: usize, head: &mut [u32; HASH_SIZE], prev: &mut [u32]) {
    if pos + 2 < data.len() {
        let h = hash3(data, pos);
        prev[pos] = head[h];
        head[h] = pos as u32;
    }
}

/// Encode `data` into a compact raw (headerless) Yaz0-style LZSS stream using
/// a hash-chain matcher with lazy matching.
pub fn encode_yaz0_raw(data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }

    let mut head = [u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; data.len()];

    let mut out = Vec::with_capacity(data.len().min(PREALLOC_CAP));
    let mut pos = 0usize;

    while pos < data.len() {
        let flag_idx = out.len();
        out.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8u8 {
            if pos >= data.len() {
                break;
            }

            let best = find_best_match(data, pos, &head, &prev);
            insert_hash(data, pos, &mut head, &mut prev);

            if let Some((disp, len)) = best {
                // Lazy matching: if pos + 1 yields a strictly better match, emit a literal now.
                let use_lazy = if len < YAZ0_MAX_MATCH && pos + 1 + YAZ0_MIN_MATCH <= data.len() {
                    if let Some((_, next_len)) = find_best_match(data, pos + 1, &head, &prev) {
                        next_len > len + 1
                    } else {
                        false
                    }
                } else {
                    false
                };

                if use_lazy {
                    flags |= 0x80 >> bit;
                    out.push(data[pos]);
                    pos += 1;
                } else {
                    // Emit back-reference token (flag bit = 0).
                    let d = disp - 1;
                    if len <= 17 {
                        let b0 = (((len - 2) as u8) << 4) | (((d >> 8) as u8) & 0x0F);
                        let b1 = (d & 0xFF) as u8;
                        out.push(b0);
                        out.push(b1);
                    } else {
                        let b0 = ((d >> 8) as u8) & 0x0F;
                        let b1 = (d & 0xFF) as u8;
                        let b2 = (len - 0x12) as u8;
                        out.push(b0);
                        out.push(b1);
                        out.push(b2);
                    }
                    // Insert skipped positions into the hash chain.
                    for p in (pos + 1)..(pos + len) {
                        insert_hash(data, p, &mut head, &mut prev);
                    }
                    pos += len;
                }
            } else {
                flags |= 0x80 >> bit;
                out.push(data[pos]);
                pos += 1;
            }
        }

        out[flag_idx] = flags;
    }

    out
}

/// Encode `data` as a 100%-literal raw Yaz0 stream (`0xFF` flag byte per 8 bytes).
pub fn encode_yaz0_raw_literal(data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }
    let groups = data.len().div_ceil(8);
    let mut out = Vec::with_capacity(data.len() + groups);
    for chunk in data.chunks(8) {
        out.push(0xFF);
        out.extend_from_slice(chunk);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_small() {
        assert!(encode_yaz0_raw(&[]).is_empty());
        let dec = decode_yaz0_raw(&[], 0, YAZ0_MAX_OUTPUT).unwrap();
        assert!(dec.bytes.is_empty());
        assert_eq!(dec.consumed, 0);

        let small = b"hello world";
        let enc = encode_yaz0_raw(small);
        let dec = decode_yaz0_raw(&enc, small.len(), YAZ0_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, small);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn roundtrip_rle_and_long_matches() {
        let mut data = Vec::new();
        data.extend_from_slice(&[0xAA; 500]);
        for i in 0..64u8 {
            data.push(i);
        }
        // Repeat the 64-byte block several times to exercise 2-byte and 3-byte tokens.
        let block: Vec<u8> = (0..64u8).collect();
        for _ in 0..5 {
            data.extend_from_slice(&block);
        }
        let enc = encode_yaz0_raw(&data);
        assert!(enc.len() < data.len() / 4);
        let dec = decode_yaz0_raw(&enc, data.len(), YAZ0_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, data);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn roundtrip_literal_encoder() {
        let data: Vec<u8> = (0..100u8).map(|x| x.wrapping_mul(37)).collect();
        let enc = encode_yaz0_raw_literal(&data);
        let dec = decode_yaz0_raw(&enc, data.len(), YAZ0_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, data);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rejects_invalid_disp_and_truncation_and_limit() {
        // Back-reference at start of output (disp=1 > out.len()=0)
        let bad = [0x00, 0x10, 0x00];
        assert!(decode_yaz0_raw(&bad, 4, YAZ0_MAX_OUTPUT).is_err());

        // Truncated stream
        let trunc = [0xFF, 0x01, 0x02];
        assert!(decode_yaz0_raw(&trunc, 5, YAZ0_MAX_OUTPUT).is_err());

        // Limit exceeded
        assert!(decode_yaz0_raw(&[], 1024, 512).is_err());
    }
}
