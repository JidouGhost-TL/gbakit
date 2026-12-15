//! In2Games / Cosmigo 8-byte-headered Okumura LZSS tile compression codec (`in2games-lzss`).
//!
//! Verified against retail GBA ROMs:
//! - *Little Einsteins (USA)* (`BEIE`, 201 streams, `3.70 MiB`)
//! - *Ultimate Arcade Games (USA)* (`BUZE`, 604 streams, `0.89 MiB`)
//!
//! ## Stream Format
//! - Bytes `0..8` (little-endian header):
//!   - `bpp_mode: u8` (`0` = 4bpp, 32 bytes/tile; `1` = 8bpp, 64 bytes/tile)
//!   - `comp_flag: u8` (`1` = Okumura LZSS compressed)
//!   - `comp_len: u16` — exact byte length of the compressed payload following the header
//!   - `count1: u16` — tile count / width in tiles (`>= 1`)
//!   - `count2: u16` — tile count / height in tiles (`>= 1`)
//! - Expected decompressed length: `count1 * count2 * (64 if bpp_mode == 1 else 32)`.
//! - Bytes `8 .. 8 + comp_len`: standard Haruhiko Okumura 4096-byte ring-buffer LZSS
//!   (`r = 4078`, ring initialized to `0x00`, LSB-first flag byte where `1` = literal byte and
//!   `0` = 2-byte match `(pos = b0 | ((b1 & 0xF0) << 4), len = (b1 & 0x0F) + 3)`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Fixed header length in bytes (`bpp_mode`, `comp_flag`, `comp_len`, `count1`, `count2`).
pub const IN2GAMES_LZSS_HEADER_LEN: usize = 8;

/// Ring buffer size (4096 bytes).
pub const IN2GAMES_LZSS_RING_SIZE: usize = 4096;

/// Ring buffer index mask (`0x0FFF`).
pub const IN2GAMES_LZSS_RING_MASK: usize = IN2GAMES_LZSS_RING_SIZE - 1;

/// Initial ring buffer write position (`4096 - 18 = 4078`).
pub const IN2GAMES_LZSS_RING_INIT: usize = IN2GAMES_LZSS_RING_SIZE - 18;

/// Minimum match length (`3`).
pub const IN2GAMES_LZSS_MIN_MATCH: usize = 3;

/// Maximum match length (`18`).
pub const IN2GAMES_LZSS_MAX_MATCH: usize = 18;

/// Default maximum decompressed output size (`256 KiB`).
pub const IN2GAMES_LZSS_MAX_OUTPUT: usize = 256 * 1024;

/// Parsed 8-byte header of an In2Games / Cosmigo Okumura LZSS tile stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct In2GamesLzssHeader {
    /// Pixel format mode (`0` = 4bpp [32 B/tile], `1` = 8bpp [64 B/tile]).
    pub bpp_mode: u8,
    /// Compression flag (always `1` for Okumura LZSS).
    pub comp_flag: u8,
    /// Compressed payload length in bytes (immediately following the 8-byte header).
    pub comp_len: u16,
    /// First tile-grid dimension (`>= 1`).
    pub count1: u16,
    /// Second tile-grid dimension (`>= 1`).
    pub count2: u16,
    /// Expected uncompressed byte size (`count1 * count2 * tile_bytes`).
    pub expected_output: usize,
}

/// Parse and validate an 8-byte In2Games LZSS header.
pub fn parse_in2games_lzss_header(input: &[u8]) -> Result<In2GamesLzssHeader> {
    if input.len() < IN2GAMES_LZSS_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: IN2GAMES_LZSS_HEADER_LEN,
            available: input.len(),
        });
    }
    let bpp_mode = input[0];
    let comp_flag = input[1];
    if bpp_mode > 1 {
        return Err(Error::InvalidField {
            what: "in2games_lzss_bpp_mode",
            value: bpp_mode as u64,
        });
    }
    if comp_flag != 1 {
        return Err(Error::InvalidField {
            what: "in2games_lzss_comp_flag",
            value: comp_flag as u64,
        });
    }
    let comp_len = u16::from_le_bytes([input[2], input[3]]);
    let count1 = u16::from_le_bytes([input[4], input[5]]);
    let count2 = u16::from_le_bytes([input[6], input[7]]);
    if comp_len == 0 || count1 == 0 || count2 == 0 {
        return Err(Error::InvalidField {
            what: "in2games_lzss_dimensions",
            value: 0,
        });
    }
    let tile_bytes: usize = if bpp_mode == 1 { 64 } else { 32 };
    let expected_output = (count1 as usize)
        .checked_mul(count2 as usize)
        .and_then(|t| t.checked_mul(tile_bytes))
        .ok_or(Error::InvalidField {
            what: "in2games_lzss_expected_overflow",
            value: 0,
        })?;
    Ok(In2GamesLzssHeader {
        bpp_mode,
        comp_flag,
        comp_len,
        count1,
        count2,
        expected_output,
    })
}

/// Decode an 8-byte-headered In2Games / Cosmigo Okumura LZSS tile stream.
///
/// Verifies that the entire `comp_len`-byte payload decodes cleanly to **exact**
/// `header.expected_output` bytes.
pub fn decode_in2games_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_in2games_lzss_header(input)?;
    if hdr.expected_output > max_output {
        return Err(Error::ResourceLimit {
            resource: "in2games_lzss_output",
            requested: hdr.expected_output as u64,
            limit: max_output as u64,
        });
    }
    let total_needed = IN2GAMES_LZSS_HEADER_LEN + hdr.comp_len as usize;
    if input.len() < total_needed {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_needed,
            available: input.len(),
        });
    }

    let payload = &input[IN2GAMES_LZSS_HEADER_LEN..total_needed];
    let mut out = Vec::with_capacity(hdr.expected_output);
    let mut ring = [0u8; IN2GAMES_LZSS_RING_SIZE];
    let mut r = IN2GAMES_LZSS_RING_INIT;
    let mut pos = 0usize;

    while pos < payload.len() {
        let flags = payload[pos];
        pos += 1;
        for bit in 0..8u8 {
            if pos >= payload.len() {
                break;
            }
            if (flags & (1u8 << bit)) != 0 {
                let b = payload[pos];
                pos += 1;
                if out.len() >= hdr.expected_output {
                    return Err(Error::InvalidField {
                        what: "in2games_lzss_output_overflow",
                        value: (out.len() + 1) as u64,
                    });
                }
                out.push(b);
                ring[r] = b;
                r = (r + 1) & IN2GAMES_LZSS_RING_MASK;
            } else {
                if pos + 1 >= payload.len() {
                    return Err(Error::Truncated {
                        offset: IN2GAMES_LZSS_HEADER_LEN + pos,
                        needed: 2,
                        available: payload.len() - pos,
                    });
                }
                let b0 = payload[pos];
                let b1 = payload[pos + 1];
                pos += 2;
                let mut idx = (b0 as usize) | (((b1 & 0xF0) as usize) << 4);
                let length = ((b1 & 0x0F) as usize) + IN2GAMES_LZSS_MIN_MATCH;
                if out.len() + length > hdr.expected_output {
                    return Err(Error::InvalidField {
                        what: "in2games_lzss_output_overflow",
                        value: (out.len() + length) as u64,
                    });
                }
                for _ in 0..length {
                    let b = ring[idx];
                    idx = (idx + 1) & IN2GAMES_LZSS_RING_MASK;
                    out.push(b);
                    ring[r] = b;
                    r = (r + 1) & IN2GAMES_LZSS_RING_MASK;
                }
            }
        }
    }

    if out.len() != hdr.expected_output {
        return Err(Error::InvalidField {
            what: "in2games_lzss_output_len_mismatch",
            value: out.len() as u64,
        });
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: total_needed,
    })
}

/// Encode raw tile bytes into an 8-byte-headered In2Games / Cosmigo Okumura LZSS stream
/// with explicit `(bpp_mode, count1, count2)`.
pub fn encode_in2games_lzss_with_header(
    raw: &[u8],
    bpp_mode: u8,
    count1: u16,
    count2: u16,
) -> Result<Vec<u8>> {
    if bpp_mode > 1 {
        return Err(Error::InvalidField {
            what: "in2games_lzss_bpp_mode",
            value: bpp_mode as u64,
        });
    }
    let tile_bytes: usize = if bpp_mode == 1 { 64 } else { 32 };
    let expected = (count1 as usize)
        .checked_mul(count2 as usize)
        .and_then(|t| t.checked_mul(tile_bytes))
        .ok_or(Error::InvalidField {
            what: "in2games_lzss_dimensions",
            value: 0,
        })?;
    if raw.len() != expected || raw.is_empty() {
        return Err(Error::InvalidField {
            what: "in2games_lzss_input_len",
            value: raw.len() as u64,
        });
    }

    let mut payload = Vec::with_capacity(raw.len());
    let mut ring = [0u8; IN2GAMES_LZSS_RING_SIZE];
    let mut r = IN2GAMES_LZSS_RING_INIT;
    let mut i = 0usize;

    while i < raw.len() {
        let flag_pos = payload.len();
        payload.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8u8 {
            if i >= raw.len() {
                break;
            }
            let max_len = (raw.len() - i).min(IN2GAMES_LZSS_MAX_MATCH);
            let mut best_len = 0usize;
            let mut best_idx = 0usize;

            if max_len >= IN2GAMES_LZSS_MIN_MATCH {
                // Search the 4096-byte ring buffer for the longest match (excluding overlap with r).
                for dist in 1..=IN2GAMES_LZSS_RING_SIZE - IN2GAMES_LZSS_MAX_MATCH {
                    let cand = (r + IN2GAMES_LZSS_RING_SIZE - dist) & IN2GAMES_LZSS_RING_MASK;
                    let mut mlen = 0usize;
                    while mlen < max_len
                        && ring[(cand + mlen) & IN2GAMES_LZSS_RING_MASK] == raw[i + mlen]
                    {
                        mlen += 1;
                    }
                    if mlen > best_len {
                        best_len = mlen;
                        best_idx = cand;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= IN2GAMES_LZSS_MIN_MATCH {
                let b0 = (best_idx & 0xFF) as u8;
                let b1 = (((best_idx >> 4) & 0xF0) as u8)
                    | ((best_len - IN2GAMES_LZSS_MIN_MATCH) as u8);
                payload.push(b0);
                payload.push(b1);
                for _ in 0..best_len {
                    let b = raw[i];
                    i += 1;
                    ring[r] = b;
                    r = (r + 1) & IN2GAMES_LZSS_RING_MASK;
                }
            } else {
                flags |= 1u8 << bit;
                let b = raw[i];
                i += 1;
                payload.push(b);
                ring[r] = b;
                r = (r + 1) & IN2GAMES_LZSS_RING_MASK;
            }
        }
        payload[flag_pos] = flags;
    }

    if payload.len() > u16::MAX as usize {
        return Err(Error::ResourceLimit {
            resource: "in2games_lzss_comp_len",
            requested: payload.len() as u64,
            limit: u16::MAX as u64,
        });
    }

    let mut out = Vec::with_capacity(IN2GAMES_LZSS_HEADER_LEN + payload.len());
    out.push(bpp_mode);
    out.push(1);
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(&count1.to_le_bytes());
    out.extend_from_slice(&count2.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Convenience encoder that infers `(bpp_mode, count1, count2)` from `raw.len()`.
///
/// Requires `raw.len()` to be a non-zero multiple of 32 bytes (4bpp tile size).
pub fn encode_in2games_lzss(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || !raw.len().is_multiple_of(32) {
        return Err(Error::InvalidField {
            what: "in2games_lzss_tile_alignment",
            value: raw.len() as u64,
        });
    }
    let (bpp_mode, tiles) = if raw.len().is_multiple_of(64) {
        (1u8, raw.len() / 64)
    } else {
        (0u8, raw.len() / 32)
    };
    if tiles <= u16::MAX as usize {
        encode_in2games_lzss_with_header(raw, bpp_mode, tiles as u16, 1)
    } else {
        Err(Error::ResourceLimit {
            resource: "in2games_lzss_tile_count",
            requested: tiles as u64,
            limit: u16::MAX as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_4bpp_and_8bpp_tiles() {
        let mut tiles_8bpp = vec![0u8; 64 * 16];
        for (i, b) in tiles_8bpp.iter_mut().enumerate() {
            *b = ((i / 8) as u8).wrapping_mul(17) ^ ((i % 4) as u8);
        }
        let enc = encode_in2games_lzss(&tiles_8bpp).expect("encode 8bpp");
        assert!(enc.len() < tiles_8bpp.len());
        let dec = decode_in2games_lzss(&enc, IN2GAMES_LZSS_MAX_OUTPUT).expect("decode 8bpp");
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(dec.bytes, tiles_8bpp);

        let mut tiles_4bpp = vec![0x22u8; 32 * 5];
        for (i, b) in tiles_4bpp.iter_mut().enumerate() {
            if i % 7 == 0 {
                *b = (i as u8) & 0x7F;
            }
        }
        let enc4 = encode_in2games_lzss(&tiles_4bpp).expect("encode 4bpp");
        let dec4 = decode_in2games_lzss(&enc4, IN2GAMES_LZSS_MAX_OUTPUT).expect("decode 4bpp");
        assert_eq!(dec4.consumed, enc4.len());
        assert_eq!(dec4.bytes, tiles_4bpp);
    }

    #[test]
    fn rejects_invalid_header_and_truncated_stream() {
        assert!(decode_in2games_lzss(&[2, 1, 10, 0, 1, 0, 1, 0], 4096).is_err());
        assert!(decode_in2games_lzss(&[1, 0, 10, 0, 1, 0, 1, 0], 4096).is_err());
        assert!(decode_in2games_lzss(&[1, 1, 10, 0, 1, 0, 1, 0, 0xFF, 1, 2], 4096).is_err());
    }
}
