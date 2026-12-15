//! Konami KCE LZ-FF Codec (`compress.konami-lzff`).
//!
//! Verified via clean-room disassembly of *Kinniku Banzuke - Kongou-kun no Daibouken!*
//! (`AK4J`, `FUN_08003fb4`), where 2,400+ graphics, tilemap, and sprite assets
//! (`~2.25 MiB` compressed) are encoded with this self-terminating LZSS stream format.
//!
//! ## Stream Format
//! No leading size header; the stream is self-terminating via command byte `0xFF`:
//! - LSB-first 8-bit flag byte loaded whenever all 8 bits are consumed (`flags = *src++ | 0xFF00`).
//! - Flag bit `0`: literal byte (`*dst++ = *src++`).
//! - Flag bit `1`: command byte `b = *src++`:
//!   - `b < 0x80`: 2-byte long back-reference (`b2 = *src++`,
//!     `dist = ((b & 0x03) << 8) | b2` (`1..=1023`), `len = (b >> 2) + 3` (`3..=34`)).
//!   - `0x80..=0xBF`: 1-byte short back-reference (`dist = (b & 0x0F) + 1` (`1..=16`),
//!     `len = (b >> 4) - 6` (`2..=5`)).
//!   - `0xC0..=0xFE`: literal run of `b - 0xB8` (`8..=70`) bytes copied directly from input.
//!   - `0xFF`: end-of-stream terminator.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_konami_lzff`] (256 KiB).
pub const KONAMI_LZFF_MAX_OUTPUT: usize = 256 * 1024;

/// Maximum 10-bit long back-reference displacement (`1023` bytes).
pub const KONAMI_LZFF_MAX_LONG_DISP: usize = 1023;

/// Maximum 2-byte long back-reference length (`(0x7F >> 2) + 3 = 34` bytes).
pub const KONAMI_LZFF_MAX_LONG_LEN: usize = 34;

/// Maximum 1-byte short back-reference displacement (`16` bytes).
pub const KONAMI_LZFF_MAX_SHORT_DISP: usize = 16;

/// Maximum 1-byte short back-reference length (`(0xBF >> 4) - 6 = 5` bytes).
pub const KONAMI_LZFF_MAX_SHORT_LEN: usize = 5;

/// Minimum literal run length encoded via `0xC0..=0xFE` (`8` bytes).
pub const KONAMI_LZFF_MIN_LIT_RUN: usize = 8;

/// Maximum literal run length encoded via `0xC0..=0xFE` (`70` bytes).
pub const KONAMI_LZFF_MAX_LIT_RUN: usize = 70;

/// Decode a Konami KCE LZ-FF stream starting at `input[0]` up to the `0xFF` terminator.
pub fn decode_konami_lzff(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (bytes, consumed, _) = decode_konami_lzff_with_stats(input, max_output)?;
    Ok(DecodeOutcome { bytes, consumed })
}

/// Decode statistics returned alongside decoded bytes for structural validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiLzffStats {
    /// Total number of back-reference commands executed (long + short).
    pub backref_count: usize,
    /// Total number of literal run commands (`0xC0..=0xFE`) executed.
    pub literal_run_count: usize,
}

/// Decode a Konami KCE LZ-FF stream and return `(bytes, consumed, stats)`.
pub fn decode_konami_lzff_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(Vec<u8>, usize, KonamiLzffStats)> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let limit = max_output.min(KONAMI_LZFF_MAX_OUTPUT);
    let mut out = Vec::with_capacity(input.len().saturating_mul(2).min(limit));
    let mut pos = 0usize;
    let mut flags: u32 = 0;
    let mut backref_count = 0usize;
    let mut literal_run_count = 0usize;

    loop {
        flags >>= 1;
        if (flags & 0x100) == 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            flags = u32::from(input[pos]) | 0xFF00;
            pos += 1;
        }
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let b = input[pos];
        if (flags & 1) == 0 {
            if out.len() >= limit {
                return Err(Error::ResourceLimit {
                    resource: "konami_lzff_output",
                    limit: limit as u64,
                    requested: (out.len() + 1) as u64,
                });
            }
            out.push(b);
            pos += 1;
            continue;
        }
        if (b & 0x80) == 0 {
            if pos + 1 >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 2,
                    available: input.len() - pos,
                });
            }
            let b2 = input[pos + 1];
            pos += 2;
            let dist = ((usize::from(b) & 0x03) << 8) | usize::from(b2);
            let count = (usize::from(b) >> 2) + 3;
            if dist == 0 || dist > out.len() {
                return Err(Error::InvalidField {
                    what: "konami_lzff_long_disp",
                    value: dist as u64,
                });
            }
            if out.len() + count > limit {
                return Err(Error::ResourceLimit {
                    resource: "konami_lzff_output",
                    limit: limit as u64,
                    requested: (out.len() + count) as u64,
                });
            }
            for _ in 0..count {
                let byte = out[out.len() - dist];
                out.push(byte);
            }
            backref_count += 1;
            continue;
        }
        pos += 1;
        if (b & 0x40) == 0 {
            let dist = (usize::from(b) & 0x0F) + 1;
            let count = (usize::from(b) >> 4) - 6;
            if dist > out.len() {
                return Err(Error::InvalidField {
                    what: "konami_lzff_short_disp",
                    value: dist as u64,
                });
            }
            if out.len() + count > limit {
                return Err(Error::ResourceLimit {
                    resource: "konami_lzff_output",
                    limit: limit as u64,
                    requested: (out.len() + count) as u64,
                });
            }
            for _ in 0..count {
                let byte = out[out.len() - dist];
                out.push(byte);
            }
            backref_count += 1;
            continue;
        }
        if b == 0xFF {
            return Ok((
                out,
                pos,
                KonamiLzffStats {
                    backref_count,
                    literal_run_count,
                },
            ));
        }
        let count = usize::from(b) - 0xB8;
        if pos + count > input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: count,
                available: input.len() - pos,
            });
        }
        if out.len() + count > limit {
            return Err(Error::ResourceLimit {
                resource: "konami_lzff_output",
                limit: limit as u64,
                requested: (out.len() + count) as u64,
            });
        }
        out.extend_from_slice(&input[pos..pos + count]);
        pos += count;
        literal_run_count += 1;
    }
}

/// Encode raw bytes into a valid Konami KCE LZ-FF compressed stream.
#[must_use]
pub fn encode_konami_lzff(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() + input.len() / 8 + 4);
    let mut flag_byte = 0u8;
    let mut bit_idx = 0u8;
    let mut payload = Vec::with_capacity(64);

    let flush = |out: &mut Vec<u8>, flag_byte: &mut u8, bit_idx: &mut u8, payload: &mut Vec<u8>| {
        if *bit_idx > 0 {
            out.push(*flag_byte);
            out.extend_from_slice(payload);
            *flag_byte = 0;
            *bit_idx = 0;
            payload.clear();
        }
    };

    let emit = |is_cmd: bool,
                    bytes: &[u8],
                    out: &mut Vec<u8>,
                    flag_byte: &mut u8,
                    bit_idx: &mut u8,
                    payload: &mut Vec<u8>| {
        if is_cmd {
            *flag_byte |= 1u8 << *bit_idx;
        }
        payload.extend_from_slice(bytes);
        *bit_idx += 1;
        if *bit_idx == 8 {
            flush(out, flag_byte, bit_idx, payload);
        }
    };

    let mut i = 0usize;
    while i < input.len() {
        // Search for best back-reference in the last 1023 bytes.
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = i.min(KONAMI_LZFF_MAX_LONG_DISP);
        let max_len = (input.len() - i).min(KONAMI_LZFF_MAX_LONG_LEN);
        if max_len >= 2 {
            for dist in 1..=max_dist {
                let mut len = 0usize;
                while len < max_len && input[i - dist + len] == input[i + len] {
                    len += 1;
                }
                // Prefer short 1-byte match (len 2..=5, dist 1..=16) or long 2-byte match (len 3..=34)
                let valid = if dist <= KONAMI_LZFF_MAX_SHORT_DISP {
                    len >= 2
                } else {
                    len >= 3
                };
                if valid && len > best_len {
                    best_len = len;
                    best_dist = dist;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if (2..=KONAMI_LZFF_MAX_SHORT_LEN).contains(&best_len)
            && best_dist <= KONAMI_LZFF_MAX_SHORT_DISP
        {
            let cmd = (((best_len + 6) as u8) << 4) | ((best_dist - 1) as u8);
            emit(true, &[cmd], &mut out, &mut flag_byte, &mut bit_idx, &mut payload);
            i += best_len;
        } else if best_len >= 3 {
            let b0 = (((best_len - 3) as u8) << 2) | (((best_dist >> 8) as u8) & 0x03);
            let b1 = (best_dist & 0xFF) as u8;
            emit(true, &[b0, b1], &mut out, &mut flag_byte, &mut bit_idx, &mut payload);
            i += best_len;
        } else {
            emit(false, &[input[i]], &mut out, &mut flag_byte, &mut bit_idx, &mut payload);
            i += 1;
        }
    }

    // Emit 0xFF end-of-stream command.
    emit(true, &[0xFF], &mut out, &mut flag_byte, &mut bit_idx, &mut payload);
    flush(&mut out, &mut flag_byte, &mut bit_idx, &mut payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_literals() {
        let enc0 = encode_konami_lzff(b"");
        let dec0 = decode_konami_lzff(&enc0, 1024).unwrap();
        assert_eq!(dec0.bytes, b"");
        assert_eq!(dec0.consumed, enc0.len());

        let msg = b"KONAMI_KCE_LZFF_TEST_1234567890";
        let enc = encode_konami_lzff(msg);
        let dec = decode_konami_lzff(&enc, 1024).unwrap();
        assert_eq!(dec.bytes, msg);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn roundtrip_repetitive_and_long_backrefs() {
        let mut data = Vec::new();
        for i in 0..64u8 {
            data.extend_from_slice(&[i, i.wrapping_mul(3), 0xAA, 0x55]);
        }
        // Repeat the entire 256-byte block to trigger long backrefs (dist = 256)
        let copy = data.clone();
        data.extend_from_slice(&copy);
        data.extend_from_slice(&[0x77; 120]); // RLE-style overlapping short backref

        let enc = encode_konami_lzff(&data);
        assert!(enc.len() < data.len());
        let dec = decode_konami_lzff(&enc, 4096).unwrap();
        assert_eq!(dec.bytes, data);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn decode_literal_run_command() {
        // Flag byte: bit0=1 (cmd 0xC0 -> 8 literals), bit1=1 (cmd 0xFF -> end) => 0x03
        let stream = [0x03, 0xC0, 1, 2, 3, 4, 5, 6, 7, 8, 0xFF];
        let (bytes, consumed, stats) = decode_konami_lzff_with_stats(&stream, 64).unwrap();
        assert_eq!(bytes, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(consumed, stream.len());
        assert_eq!(stats.literal_run_count, 1);
    }

    #[test]
    fn rejects_invalid_displacement_and_truncation() {
        // Long backref at empty output (dist=1 > 0)
        let bad_long = [0x01, 0x00, 0x01];
        assert!(decode_konami_lzff(&bad_long, 64).is_err());

        // Short backref at empty output
        let bad_short = [0x01, 0x80];
        assert!(decode_konami_lzff(&bad_short, 64).is_err());

        // Missing 0xFF terminator
        let trunc = [0x00, 0x41, 0x42];
        assert!(decode_konami_lzff(&trunc, 64).is_err());
    }
}
