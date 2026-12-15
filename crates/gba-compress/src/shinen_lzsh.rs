//! Shin'en Multimedia `"LZSH"` Okumura LZSS compression codec (`compress.shinen-lzsh`).
//!
//! Verified on *Maya the Bee - The Great Adventure* (`ABVP`, Thumb decompressor at `0x08002c14`,
//! 299 streams) and *Maya the Bee - Sweet Gold* (`BEEP`, 141 streams).
//!
//! ## Wire Format
//! - `+0x00`: 4-byte ASCII magic `"LZSH"` (`[0x4C, 0x5A, 0x53, 0x48]`)
//! - `+0x04`: `u32` little-endian `compressed_size` (byte length of payload after the 8-byte header)
//! - `+0x08`: `[u8; compressed_size]` classic Haruhiko Okumura LZSS payload:
//!   - 4096-byte ring buffer (`0x1000`), prefilled with `0x20` (`' '`), initial write cursor
//!     `r = 0x0FEE` (`4078`).
//!   - 8-bit flag byte consumed LSB-first (`bit 0` through `bit 7`):
//!     - `1`: 1 literal byte `b` -> emit `b`, `ring[r] = b`, `r = (r + 1) & 0x0FFF`.
//!     - `0`: 2-byte match `(b0, b1)`:
//!       - `pos = usize::from(b0) | (usize::from(b1 & 0xF0) << 4)` (`0..4096`)
//!       - `len = usize::from(b1 & 0x0F) + 3` (`3..=18`)
//!       - For `k` in `0..len`: `b = ring[(pos + k) & 0x0FFF]`, emit `b`, `ring[r] = b`,
//!         `r = (r + 1) & 0x0FFF`.
//!   - Terminates cleanly when the payload cursor reaches `8 + compressed_size`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u32_at, Error, Result};

/// 4-byte ASCII magic for Shin'en LZSH streams.
pub const MAGIC_SHINEN_LZSH: [u8; 4] = *b"LZSH";
/// Byte length of the `"LZSH"` header (`magic` + `u32 LE compressed_size`).
pub const SHINEN_LZSH_HEADER_LEN: usize = 8;
/// Ring buffer size (`4096` bytes).
pub const SHINEN_LZSH_RING_SIZE: usize = 4096;
/// Ring buffer index mask (`0x0FFF`).
pub const SHINEN_LZSH_RING_MASK: usize = SHINEN_LZSH_RING_SIZE - 1;
/// Initial ring buffer write position (`4078 = 0x0FEE`).
pub const SHINEN_LZSH_RING_INIT: usize = 0x0FEE;
/// Ring buffer initial fill byte (`0x20`).
pub const SHINEN_LZSH_RING_FILL: u8 = 0x20;
/// Maximum decompressed output size (`4 MiB`).
pub const SHINEN_LZSH_MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// Maximum compressed payload size (`1 MiB`).
pub const SHINEN_LZSH_MAX_COMP: usize = 1024 * 1024;

/// Parsed 8-byte Shin'en `"LZSH"` stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShinenLzshHeader {
    /// Compressed payload length in bytes (excluding the 8-byte header).
    pub compressed_size: usize,
}

/// Decompression statistics for a Shin'en `"LZSH"` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShinenLzshStats {
    /// Total consumed bytes (`8 + compressed_size`).
    pub consumed: usize,
    /// Total decompressed bytes produced.
    pub output_len: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of back-reference matches decoded.
    pub backrefs: usize,
}

/// Parse the 8-byte `"LZSH"` header at the start of `data`.
pub fn parse_shinen_lzsh_header(data: &[u8]) -> Result<ShinenLzshHeader> {
    if data.len() < SHINEN_LZSH_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: SHINEN_LZSH_HEADER_LEN,
            available: data.len(),
        });
    }
    if data[..4] != MAGIC_SHINEN_LZSH {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(MAGIC_SHINEN_LZSH),
            found: u32_at(data, 0)?,
        });
    }
    let compressed_size = u32_at(data, 4)? as usize;
    if compressed_size == 0 || compressed_size > SHINEN_LZSH_MAX_COMP {
        return Err(Error::InvalidField {
            what: "shinen_lzsh compressed_size",
            value: compressed_size as u64,
        });
    }
    Ok(ShinenLzshHeader { compressed_size })
}

/// Decode a Shin'en `"LZSH"` stream and return both output bytes and decode statistics.
pub fn decode_shinen_lzsh_with_stats(
    data: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, ShinenLzshStats)> {
    let hdr = parse_shinen_lzsh_header(data)?;
    let total_len = SHINEN_LZSH_HEADER_LEN
        .checked_add(hdr.compressed_size)
        .ok_or(Error::InvalidField {
            what: "shinen_lzsh total_len overflow",
            value: hdr.compressed_size as u64,
        })?;
    if data.len() < total_len {
        return Err(Error::Truncated {
            offset: SHINEN_LZSH_HEADER_LEN,
            needed: total_len,
            available: data.len(),
        });
    }

    let limit = max_output.min(SHINEN_LZSH_MAX_OUTPUT);
    let mut ring = [SHINEN_LZSH_RING_FILL; SHINEN_LZSH_RING_SIZE];
    let mut r = SHINEN_LZSH_RING_INIT;
    let mut out = Vec::with_capacity(hdr.compressed_size.min(limit));

    let mut pos = SHINEN_LZSH_HEADER_LEN;
    let mut flags: u32 = 0;
    let mut literals = 0usize;
    let mut backrefs = 0usize;

    while pos < total_len {
        flags >>= 1;
        if (flags & 0x100) == 0 {
            flags = u32::from(data[pos]) | 0xFF00;
            pos += 1;
            if pos >= total_len {
                break;
            }
        }
        if (flags & 1) != 0 {
            let b = data[pos];
            pos += 1;
            if out.len() >= limit {
                return Err(Error::ResourceLimit {
                    resource: "shinen_lzsh_output_bytes",
                    requested: (out.len() + 1) as u64,
                    limit: limit as u64,
                });
            }
            out.push(b);
            ring[r] = b;
            r = (r + 1) & SHINEN_LZSH_RING_MASK;
            literals += 1;
        } else {
            if pos + 2 > total_len {
                // Clean mid-token EOF matches `cmp r8, sl; beq done` in ABVP 0x08002cb4.
                break;
            }
            let b0 = data[pos];
            let b1 = data[pos + 1];
            pos += 2;
            let src_pos = usize::from(b0) | (usize::from(b1 & 0xF0) << 4);
            let match_len = usize::from(b1 & 0x0F) + 3;
            if out.len().saturating_add(match_len) > limit {
                return Err(Error::ResourceLimit {
                    resource: "shinen_lzsh_output_bytes",
                    requested: (out.len() + match_len) as u64,
                    limit: limit as u64,
                });
            }
            for k in 0..match_len {
                let b = ring[(src_pos + k) & SHINEN_LZSH_RING_MASK];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & SHINEN_LZSH_RING_MASK;
            }
            backrefs += 1;
        }
    }

    if out.is_empty() {
        return Err(Error::InvalidField {
            what: "shinen_lzsh empty output",
            value: 0,
        });
    }

    let stats = ShinenLzshStats {
        consumed: total_len,
        output_len: out.len(),
        literals,
        backrefs,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: total_len,
        },
        stats,
    ))
}

/// Decode a Shin'en `"LZSH"` stream bounded by `max_output`.
pub fn decode_shinen_lzsh(data: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_shinen_lzsh_with_stats(data, max_output)?;
    Ok(outcome)
}

/// Encode `input` into a valid Shin'en `"LZSH"` Okumura LZSS stream.
pub fn encode_shinen_lzsh(input: &[u8]) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Err(Error::InvalidField {
            what: "shinen_lzsh empty input",
            value: 0,
        });
    }
    if input.len() > SHINEN_LZSH_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "shinen_lzsh_input_bytes",
            requested: input.len() as u64,
            limit: SHINEN_LZSH_MAX_OUTPUT as u64,
        });
    }

    let mut ring = [SHINEN_LZSH_RING_FILL; SHINEN_LZSH_RING_SIZE];
    let mut r = SHINEN_LZSH_RING_INIT;
    let mut payload = Vec::with_capacity(input.len() + input.len() / 8 + 16);

    let mut i = 0usize;
    while i < input.len() {
        let flag_idx = payload.len();
        payload.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8u8 {
            if i >= input.len() {
                break;
            }
            let max_len = (input.len() - i).min(18);
            let mut best_len = 0usize;
            let mut best_pos = 0usize;

            if max_len >= 3 {
                // Search up to 256 recent ring positions for a fast, high-ratio match.
                let search_window = 256usize;
                for dist in 1..=search_window {
                    let cand_pos = (r + SHINEN_LZSH_RING_SIZE - dist) & SHINEN_LZSH_RING_MASK;
                    if ring[cand_pos] != input[i] {
                        continue;
                    }
                    let mut mlen = 1usize;
                    while mlen < max_len
                        && ring[(cand_pos + mlen) & SHINEN_LZSH_RING_MASK] == input[i + mlen]
                        && ((cand_pos + mlen) & SHINEN_LZSH_RING_MASK) != r
                    {
                        mlen += 1;
                    }
                    if mlen >= 3 && mlen > best_len {
                        best_len = mlen;
                        best_pos = cand_pos;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                let b0 = (best_pos & 0xFF) as u8;
                let b1 = (((best_pos >> 4) & 0xF0) | ((best_len - 3) & 0x0F)) as u8;
                payload.push(b0);
                payload.push(b1);
                for k in 0..best_len {
                    let b = input[i + k];
                    ring[r] = b;
                    r = (r + 1) & SHINEN_LZSH_RING_MASK;
                }
                i += best_len;
            } else {
                flags |= 1u8 << bit;
                let b = input[i];
                payload.push(b);
                ring[r] = b;
                r = (r + 1) & SHINEN_LZSH_RING_MASK;
                i += 1;
            }
        }
        payload[flag_idx] = flags;
    }

    let mut out = Vec::with_capacity(SHINEN_LZSH_HEADER_LEN + payload.len());
    out.extend_from_slice(&MAGIC_SHINEN_LZSH);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_shinen_lzsh_repetitive_and_text() {
        let samples: &[&[u8]] = &[
            b"1 2 3 4 5 6 7 8 1 2 3 4 5 6 7 8 1 2 3 4 5 6 7 8 ",
            b"AAAAAAAAAAAAAAAAABBBBBBBBBBBBBBBBBCCCCCCCCCCCCCCCCC",
            b"Maya the Bee - The Great Adventure / Sweet Gold LZSH test payload!",
        ];
        for &plain in samples {
            let enc = encode_shinen_lzsh(plain).expect("encode");
            assert_eq!(&enc[..4], b"LZSH");
            let dec = decode_shinen_lzsh(&enc, SHINEN_LZSH_MAX_OUTPUT).expect("decode");
            assert_eq!(dec.consumed, enc.len());
            assert_eq!(dec.bytes.as_slice(), plain);
        }
    }

    #[test]
    fn decode_real_beep_sample() {
        // From BEEP 0x031c670: "LZSH" + comp_size=7 + payload 05 00 ee f0 20 f1 f0
        // flags=0x05 (bits 0 and 2 are literals, bit 1 is backref):
        //   bit 0 (1): lit 0x00 -> ring[0xFEE]=0x00, r=0xFEF
        //   bit 1 (0): backref (b0=0xEE, b1=0xF0) -> pos=0xFEE, len=3 -> emits 0x00, 0x20, 0x20
        //   bit 2 (1): lit 0x20
        //   bit 3 (0): backref (b0=0xF1, b1=0xF0) -> pos=0xFF1, len=3 -> emits 0x20, 0x20, 0x20
        let sample = [
            0x4C, 0x5A, 0x53, 0x48, 0x07, 0x00, 0x00, 0x00, 0x05, 0x00, 0xEE, 0xF0, 0x20, 0xF1,
            0xF0,
        ];
        let (dec, stats) = decode_shinen_lzsh_with_stats(&sample, 1024).expect("decode BEEP");
        assert_eq!(dec.consumed, 15);
        assert_eq!(stats.literals, 2);
        assert_eq!(stats.backrefs, 2);
        assert_eq!(dec.bytes.len(), 8);
    }

    #[test]
    fn rejects_bad_magic_and_truncated() {
        assert!(decode_shinen_lzsh(b"LZ77\x04\x00\x00\x00\xffabc", 1024).is_err());
        assert!(decode_shinen_lzsh(b"LZSH\x10\x00\x00\x00\xffab", 1024).is_err());
        assert!(decode_shinen_lzsh(b"LZSH FAILED\0", 1024).is_err());
    }
}
