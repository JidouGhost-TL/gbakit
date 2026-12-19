//! Hudson Soft `0x80` / `0x90` / `0xE0` BPE + 16-bit Ring-Buffer LZSS codec (`compress.hudson-80`).
//!
//! Used in Hudson Soft GBA titles (e.g., *Momotarou Matsuri*, `AMMJ`).
//!
//! ## Container Format
//! - **4-byte header**:
//!   - Byte 0 (`tag & 0xF0`):
//!     - `0x80`: 2-stage pipeline — Byte-Pair Encoding (`BPE`) decompressing into an inner
//!       `0xE0`-tagged 16-bit ring-buffer LZSS stream, which then decompresses to the final output.
//!     - `0x90`: Standalone Byte-Pair Encoding (`BPE`) stream.
//!     - `0xE0`: Standalone 16-bit ring-buffer LZSS stream (`1024`-halfword ring initialized to `0`,
//!       initial write cursor `0x3BE`, 8-bit LSB-first flag byte: `0` = literal `u16` LE,
//!       `1` = `(ring_pos = word >> 6, count = (word & 0x3F) + 3)` halfwords).
//!   - Bytes 1..4: `u24` LE uncompressed size of the top-level stage.
//! - **BPE stage** (after the 4-byte tag/size header):
//!   - 4-byte **big-endian** `u32` expected BPE output byte length
//!   - Repeated blocks until `output.len() == expected_bpe_out`:
//!     - `pair_count: u8`, followed by `pair_count` triples `(sym, left, right)`
//!     - `block_len: u16` **big-endian**, followed by `block_len` encoded bytes expanded via
//!       an iterative stack (`sym -> (left, right)`).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use crate::DecodeOutcome;

/// Header length in bytes (`1` tag + `3` u24 LE size).
pub const HUDSON80_HEADER_LEN: usize = 4;
/// Default safety ceiling for decompressed Hudson `0x80` output (`512 KiB`).
pub const HUDSON80_MAX_OUTPUT: usize = 512 * 1024;
/// 16-bit LZSS ring buffer size in halfwords (`1024`).
pub const HUDSON_LZ16_RING_SIZE: usize = 1024;
/// 16-bit LZSS ring buffer mask (`0x3FF`).
pub const HUDSON_LZ16_RING_MASK: usize = 0x3FF;
/// 16-bit LZSS initial ring write position (`0x3BE`).
pub const HUDSON_LZ16_RING_INIT: usize = 0x3BE;

/// Hudson Soft `0x80` / `0x90` / `0xE0` compression mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hudson80Mode {
    /// `0x80`: BPE -> inner `0xE0` 16-bit ring-buffer LZSS.
    BpeLz16,
    /// `0x90`: BPE only.
    BpeOnly,
    /// `0xE0`: 16-bit ring-buffer LZSS only.
    Lz16Only,
}

/// Decode-time statistics for Hudson `0x80`/`0x90`/`0xE0` streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hudson80Stats {
    pub mode: Hudson80Mode,
    pub decoded_len: usize,
    pub consumed: usize,
    pub bpe_pairs: usize,
    pub lz_matches: usize,
}

/// Decode a Hudson Soft BPE payload (starting at the 4-byte BE uncompressed length).
pub fn decode_hudson_bpe(input: &[u8], max_output: usize) -> Result<(Vec<u8>, usize, usize)> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    let expected = u32::from_be_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if expected == 0 || expected > max_output {
        return Err(Error::InvalidField {
            what: "hudson_bpe_len",
            value: expected as u64,
        });
    }
    let mut pos = 4usize;
    let mut out = Vec::with_capacity(expected);
    let mut total_pairs = 0usize;
    let mut stack = Vec::with_capacity(256);

    while out.len() < expected {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: input.len().saturating_sub(pos),
            });
        }
        let pair_count = input[pos] as usize;
        pos += 1;
        total_pairs += pair_count;

        let mut is_pair = [false; 256];
        let mut left = [0u8; 256];
        let mut right = [0u8; 256];
        if pos + pair_count * 3 + 2 > input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: pair_count * 3 + 2,
                available: input.len().saturating_sub(pos),
            });
        }
        for _ in 0..pair_count {
            let sym = input[pos] as usize;
            let l = input[pos + 1];
            let r = input[pos + 2];
            pos += 3;
            is_pair[sym] = true;
            left[sym] = l;
            right[sym] = r;
        }

        let block_len = u16::from_be_bytes([input[pos], input[pos + 1]]) as usize;
        pos += 2;
        if block_len == 0 || pos + block_len > input.len() {
            return Err(Error::InvalidField {
                what: "hudson_bpe_block_len",
                value: block_len as u64,
            });
        }

        for _ in 0..block_len {
            let b = input[pos];
            pos += 1;
            stack.clear();
            stack.push(b);
            let mut steps = 0usize;
            while let Some(sym) = stack.pop() {
                if is_pair[sym as usize] {
                    steps += 1;
                    if steps > 4096 || stack.len() > 2048 {
                        return Err(Error::InvalidField {
                            what: "hudson_bpe_cycle",
                            value: steps as u64,
                        });
                    }
                    stack.push(right[sym as usize]);
                    stack.push(left[sym as usize]);
                } else {
                    out.push(sym);
                    if out.len() > expected {
                        return Err(Error::InvalidField {
                            what: "hudson_bpe_overflow",
                            value: out.len() as u64,
                        });
                    }
                }
            }
        }
    }

    if out.len() != expected {
        return Err(Error::InvalidField {
            what: "hudson_bpe_size_mismatch",
            value: out.len() as u64,
        });
    }
    Ok((out, pos, total_pairs))
}

/// Decode a Hudson Soft 16-bit ring-buffer LZSS payload (`expected_bytes` must be even).
pub fn decode_hudson_lz16(
    input: &[u8],
    expected_bytes: usize,
) -> Result<(Vec<u8>, usize, usize)> {
    if expected_bytes == 0 || (expected_bytes & 1) != 0 {
        return Err(Error::InvalidField {
            what: "hudson_lz16_len",
            value: expected_bytes as u64,
        });
    }
    let mut ring = [0u16; HUDSON_LZ16_RING_SIZE];
    let mut rpos = HUDSON_LZ16_RING_INIT;
    let mut out = Vec::with_capacity(expected_bytes);
    let mut pos = 0usize;
    let mut matches = 0usize;

    while out.len() < expected_bytes {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: input.len().saturating_sub(pos),
            });
        }
        let mut flags = input[pos];
        pos += 1;
        for _ in 0..8 {
            if out.len() >= expected_bytes {
                break;
            }
            if pos + 2 > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 2,
                    available: input.len().saturating_sub(pos),
                });
            }
            let word = u16::from_le_bytes([input[pos], input[pos + 1]]);
            pos += 2;
            if (flags & 1) == 0 {
                out.extend_from_slice(&word.to_le_bytes());
                ring[rpos] = word;
                rpos = (rpos + 1) & HUDSON_LZ16_RING_MASK;
            } else {
                let mut src = ((word >> 6) as usize) & HUDSON_LZ16_RING_MASK;
                let count = ((word & 0x3F) as usize) + 3;
                matches += 1;
                for _ in 0..count {
                    if out.len() >= expected_bytes {
                        break;
                    }
                    let val = ring[src];
                    out.extend_from_slice(&val.to_le_bytes());
                    ring[rpos] = val;
                    rpos = (rpos + 1) & HUDSON_LZ16_RING_MASK;
                    src = (src + 1) & HUDSON_LZ16_RING_MASK;
                }
            }
            flags >>= 1;
        }
    }

    Ok((out, pos, matches))
}

/// Decompress a Hudson Soft `0x80` / `0x90` / `0xE0` stream with decode statistics.
pub fn decode_hudson80_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, Hudson80Stats)> {
    if input.len() < HUDSON80_HEADER_LEN + 3 {
        return Err(Error::Truncated {
            offset: 0,
            needed: HUDSON80_HEADER_LEN + 3,
            available: input.len(),
        });
    }
    let tag = input[0] & 0xF0;
    let out_len = (input[1] as usize) | ((input[2] as usize) << 8) | ((input[3] as usize) << 16);
    if out_len == 0 || out_len > max_output {
        return Err(Error::InvalidField {
            what: "hudson80_out_len",
            value: out_len as u64,
        });
    }

    match tag {
        0x80 => {
            let (stage1, consumed_bpe, bpe_pairs) =
                decode_hudson_bpe(&input[HUDSON80_HEADER_LEN..], max_output)?;
            if stage1.len() < HUDSON80_HEADER_LEN + 3 {
                return Err(Error::InvalidField {
                    what: "hudson80_stage1_short",
                    value: stage1.len() as u64,
                });
            }
            let inner_len =
                (stage1[1] as usize) | ((stage1[2] as usize) << 8) | ((stage1[3] as usize) << 16);
            if inner_len == 0 || inner_len > max_output || (inner_len & 1) != 0 {
                return Err(Error::InvalidField {
                    what: "hudson80_inner_len",
                    value: inner_len as u64,
                });
            }
            let (final_bytes, _, lz_matches) =
                decode_hudson_lz16(&stage1[HUDSON80_HEADER_LEN..], inner_len)?;
            let consumed = HUDSON80_HEADER_LEN + consumed_bpe;
            let stats = Hudson80Stats {
                mode: Hudson80Mode::BpeLz16,
                decoded_len: final_bytes.len(),
                consumed,
                bpe_pairs,
                lz_matches,
            };
            Ok((
                DecodeOutcome {
                    bytes: final_bytes,
                    consumed,
                },
                stats,
            ))
        }
        0x90 => {
            let (bytes, consumed_bpe, bpe_pairs) =
                decode_hudson_bpe(&input[HUDSON80_HEADER_LEN..], max_output)?;
            if bytes.len() != out_len {
                return Err(Error::InvalidField {
                    what: "hudson90_len_mismatch",
                    value: bytes.len() as u64,
                });
            }
            let consumed = HUDSON80_HEADER_LEN + consumed_bpe;
            let stats = Hudson80Stats {
                mode: Hudson80Mode::BpeOnly,
                decoded_len: bytes.len(),
                consumed,
                bpe_pairs,
                lz_matches: 0,
            };
            Ok((DecodeOutcome { bytes, consumed }, stats))
        }
        0xE0 => {
            let (bytes, consumed_lz, lz_matches) =
                decode_hudson_lz16(&input[HUDSON80_HEADER_LEN..], out_len)?;
            let consumed = HUDSON80_HEADER_LEN + consumed_lz;
            let stats = Hudson80Stats {
                mode: Hudson80Mode::Lz16Only,
                decoded_len: bytes.len(),
                consumed,
                bpe_pairs: 0,
                lz_matches,
            };
            Ok((DecodeOutcome { bytes, consumed }, stats))
        }
        _ => Err(Error::InvalidField {
            what: "hudson80_tag",
            value: u64::from(input[0]),
        }),
    }
}

/// Decompress a Hudson Soft `0x80` / `0x90` / `0xE0` stream.
pub fn decode_hudson80(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (out, _) = decode_hudson80_with_stats(input, max_output)?;
    Ok(out)
}

/// Encode uncompressed bytes (even length) into a Hudson Soft `0xE0` 16-bit ring-buffer LZSS stream.
pub fn encode_hudson80(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > 0x00FF_FFFF || (data.len() & 1) != 0 {
        return Err(Error::InvalidField {
            what: "hudson80_encode_len",
            value: data.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(HUDSON80_HEADER_LEN + data.len() + data.len() / 8 + 8);
    out.push(0xE0);
    out.push((data.len() & 0xFF) as u8);
    out.push(((data.len() >> 8) & 0xFF) as u8);
    out.push(((data.len() >> 16) & 0xFF) as u8);

    let words: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let mut ring = [0u16; HUDSON_LZ16_RING_SIZE];
    let mut rpos = HUDSON_LZ16_RING_INIT;
    let mut i = 0usize;

    while i < words.len() {
        let flag_idx = out.len();
        out.push(0);
        let mut flags = 0u8;
        for bit in 0..8 {
            if i >= words.len() {
                break;
            }
            let max_len = (words.len() - i).min(66);
            let mut best_len = 0usize;
            let mut best_pos = 0usize;
            if max_len >= 3 {
                for cand in 0..HUDSON_LZ16_RING_SIZE {
                    if ring[cand] != words[i] {
                        continue;
                    }
                    let mut l = 1usize;
                    while l < max_len && ring[(cand + l) & HUDSON_LZ16_RING_MASK] == words[i + l] {
                        // Avoid overwriting unread match bytes in-place if overlapping awkwardly
                        if ((rpos + l) & HUDSON_LZ16_RING_MASK) == ((cand + l) & HUDSON_LZ16_RING_MASK)
                        {
                            break;
                        }
                        l += 1;
                    }
                    if l > best_len {
                        best_len = l;
                        best_pos = cand;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }
            if best_len >= 3 {
                flags |= 1 << bit;
                let token = ((best_pos as u16) << 6) | ((best_len - 3) as u16);
                out.extend_from_slice(&token.to_le_bytes());
                for k in 0..best_len {
                    let v = ring[(best_pos + k) & HUDSON_LZ16_RING_MASK];
                    ring[rpos] = v;
                    rpos = (rpos + 1) & HUDSON_LZ16_RING_MASK;
                }
                i += best_len;
            } else {
                let w = words[i];
                out.extend_from_slice(&w.to_le_bytes());
                ring[rpos] = w;
                rpos = (rpos + 1) & HUDSON_LZ16_RING_MASK;
                i += 1;
            }
        }
        out[flag_idx] = flags;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_hudson80_lz16() {
        let mut plain = Vec::new();
        for i in 0..128u16 {
            plain.extend_from_slice(&(i & 0x1F).to_le_bytes());
        }
        for _ in 0..48 {
            plain.extend_from_slice(&0x1234u16.to_le_bytes());
        }
        let enc = encode_hudson80(&plain).expect("encode");
        assert_eq!(enc[0], 0xE0);
        let (dec, stats) = decode_hudson80_with_stats(&enc, HUDSON80_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.mode, Hudson80Mode::Lz16Only);
        assert!(stats.lz_matches > 0);
    }

    #[test]
    fn roundtrip_hudson80_all_zero_64_bytes() {
        let zeros = [0u8; 64];
        let enc = encode_hudson80(&zeros).expect("encode 64 zeros");
        let dec = decode_hudson80(&enc, HUDSON80_MAX_OUTPUT).expect("decode 64 zeros");
        assert_eq!(dec.bytes, zeros);
        assert_eq!(dec.consumed, enc.len());
    }
}
