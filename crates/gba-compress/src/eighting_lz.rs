//! Eighting Byte-Run / 8-bit-Displacement LZ Codec (`compress.eighting-lz`).
//!
//! Verified via clean-room disassembly of *Eyeshield 21 - DevilBats DevilDays* (`BE4J`,
//! `FUN_0802bfa8`), where 832+ `IS-ACG03` full-screen graphics assets (`~6.78 MiB` raw,
//! `~4.57 MiB` net-new dark) are compressed with this stream format.
//!
//! ## Stream Format
//! A raw sequence of control-byte tokens with no leading size header:
//! - `ctrl < 0x80` (signed `>= 0`): literal run of `(ctrl as usize) + 1` bytes (`1..=128`).
//! - `ctrl >= 0x80` (signed `< 0`): back-reference of `len = (ctrl & 0x7F) as usize + 3`
//!   bytes (`3..=130`) at backward distance `disp = next_byte as usize` (`1..=255`).
//!   Overlapping copies (`disp < len`) repeat byte-by-byte like standard LZ77/RLE.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_eighting_lz`] (512 KiB).
pub const EIGHTING_LZ_MAX_OUTPUT: usize = 512 * 1024;

/// Maximum back-reference distance (8-bit unsigned displacement `1..=255`).
pub const EIGHTING_LZ_MAX_DISP: usize = 255;

/// Minimum back-reference length (`3` bytes).
pub const EIGHTING_LZ_MIN_MATCH: usize = 3;

/// Maximum back-reference length (`0x7F + 3 = 130` bytes).
pub const EIGHTING_LZ_MAX_MATCH: usize = 130;

/// Maximum literal run length (`0x7F + 1 = 128` bytes).
pub const EIGHTING_LZ_MAX_LITERAL: usize = 128;

/// Decode an entire Eighting Byte-Run / Backref LZ stream (`input` must be exact compressed length).
pub fn decode_eighting_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let limit = max_output.min(EIGHTING_LZ_MAX_OUTPUT);
    let mut out = Vec::with_capacity(input.len().saturating_mul(2).min(limit));
    let mut i = 0usize;

    while i < input.len() {
        let ctrl = input[i];
        i += 1;
        if (ctrl & 0x80) != 0 {
            if i >= input.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: 1,
                    available: 0,
                });
            }
            let disp = input[i] as usize;
            i += 1;
            let len = (ctrl & 0x7F) as usize + EIGHTING_LZ_MIN_MATCH;
            if disp == 0 || disp > out.len() {
                return Err(Error::InvalidField {
                    what: "eighting_lz_disp",
                    value: disp as u64,
                });
            }
            if out.len() + len > limit {
                return Err(Error::ResourceLimit {
                    resource: "eighting_lz_output",
                    limit: limit as u64,
                    requested: (out.len() + len) as u64,
                });
            }
            for _ in 0..len {
                let b = out[out.len() - disp];
                out.push(b);
            }
        } else {
            let len = ctrl as usize + 1;
            if i + len > input.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: len,
                    available: input.len() - i,
                });
            }
            if out.len() + len > limit {
                return Err(Error::ResourceLimit {
                    resource: "eighting_lz_output",
                    limit: limit as u64,
                    requested: (out.len() + len) as u64,
                });
            }
            out.extend_from_slice(&input[i..i + len]);
            i += len;
        }
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: i,
    })
}

/// Decode an Eighting LZ stream from the start of `input` until the decoded output ends with
/// an Intelligent Systems `VER \x08\0\0\0IS-A..03END \0\0\0\0` trailer.
///
/// Returns `DecodeOutcome` with `consumed` equal to the exact compressed byte count up to the
/// end of the `END \0\0\0\0` chunk.
pub fn decode_eighting_lz_until_is_end(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.is_empty() {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    }
    let limit = max_output.min(EIGHTING_LZ_MAX_OUTPUT);
    let mut out = Vec::with_capacity(4096.min(limit));
    let mut i = 0usize;

    while i < input.len() {
        let ctrl = input[i];
        i += 1;
        if (ctrl & 0x80) != 0 {
            if i >= input.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: 1,
                    available: 0,
                });
            }
            let disp = input[i] as usize;
            i += 1;
            let len = (ctrl & 0x7F) as usize + EIGHTING_LZ_MIN_MATCH;
            if disp == 0 || disp > out.len() {
                return Err(Error::InvalidField {
                    what: "eighting_lz_disp",
                    value: disp as u64,
                });
            }
            if out.len() + len > limit {
                return Err(Error::ResourceLimit {
                    resource: "eighting_lz_output",
                    limit: limit as u64,
                    requested: (out.len() + len) as u64,
                });
            }
            for _ in 0..len {
                let b = out[out.len() - disp];
                out.push(b);
            }
        } else {
            let len = ctrl as usize + 1;
            if i + len > input.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: len,
                    available: input.len() - i,
                });
            }
            if out.len() + len > limit {
                return Err(Error::ResourceLimit {
                    resource: "eighting_lz_output",
                    limit: limit as u64,
                    requested: (out.len() + len) as u64,
                });
            }
            out.extend_from_slice(&input[i..i + len]);
            i += len;
        }

        if out.len() >= 24
            && &out[out.len() - 8..] == b"END \x00\x00\x00\x00"
            && &out[out.len() - 24..out.len() - 16] == b"VER \x08\x00\x00\x00"
            && &out[out.len() - 16..out.len() - 12] == b"IS-A"
        {
            return Ok(DecodeOutcome {
                bytes: out,
                consumed: i,
            });
        }
    }

    Err(Error::InvalidField {
        what: "eighting_lz_is_end_trailer",
        value: i as u64,
    })
}

/// Compress `data` using the Eighting Byte-Run / 8-bit-Displacement LZ format.
#[must_use]
pub fn encode_eighting_lz(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut pos = 0usize;
    let mut lit_start = 0usize;

    let flush_literals = |out: &mut Vec<u8>, data: &[u8], start: usize, end: usize| {
        let mut p = start;
        while p < end {
            let chunk = (end - p).min(EIGHTING_LZ_MAX_LITERAL);
            out.push((chunk - 1) as u8);
            out.extend_from_slice(&data[p..p + chunk]);
            p += chunk;
        }
    };

    while pos < data.len() {
        let win_start = pos.saturating_sub(EIGHTING_LZ_MAX_DISP);
        let max_len = (data.len() - pos).min(EIGHTING_LZ_MAX_MATCH);
        let mut best_len = 0usize;
        let mut best_disp = 0usize;

        if max_len >= EIGHTING_LZ_MIN_MATCH {
            for cand in win_start..pos {
                let disp = pos - cand;
                let mut len = 0usize;
                while len < max_len && data[cand + (len % disp)] == data[pos + len] {
                    len += 1;
                }
                if len > best_len {
                    best_len = len;
                    best_disp = disp;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= EIGHTING_LZ_MIN_MATCH {
            flush_literals(&mut out, data, lit_start, pos);
            out.push(0x80 | ((best_len - EIGHTING_LZ_MIN_MATCH) as u8));
            out.push(best_disp as u8);
            pos += best_len;
            lit_start = pos;
        } else {
            pos += 1;
        }
    }

    flush_literals(&mut out, data, lit_start, data.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_literals_and_overlapping_rle() {
        let mut data = Vec::new();
        data.extend_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        for i in 0..200u8 {
            data.push(i.wrapping_mul(17) ^ 0x5A);
        }
        data.extend_from_slice(&[0xAB, 0xCD, 0xAB, 0xCD, 0xAB, 0xCD, 0xAB, 0xCD]);
        data.extend_from_slice(b"VER \x08\x00\x00\x00IS-ACG03END \x00\x00\x00\x00");

        let enc = encode_eighting_lz(&data);
        assert!(enc.len() < data.len());
        let dec = decode_eighting_lz(&enc, EIGHTING_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, data);
        assert_eq!(dec.consumed, enc.len());

        let mut with_tail = enc.clone();
        with_tail.extend_from_slice(&[0x00, 0x00, 0xDE, 0xAD]);
        let dec_is =
            decode_eighting_lz_until_is_end(&with_tail, EIGHTING_LZ_MAX_OUTPUT).expect("is_end");
        assert_eq!(dec_is.bytes, data);
        assert_eq!(dec_is.consumed, enc.len());
    }

    #[test]
    fn rejects_invalid_displacement_and_truncated_input() {
        assert!(decode_eighting_lz(&[], EIGHTING_LZ_MAX_OUTPUT).is_err());
        assert!(decode_eighting_lz(&[0x80, 0x01], EIGHTING_LZ_MAX_OUTPUT).is_err());
        assert!(decode_eighting_lz(&[0x00, 0x42, 0x80, 0x00], EIGHTING_LZ_MAX_OUTPUT).is_err());
        assert!(decode_eighting_lz(&[0x05, 0x01, 0x02], EIGHTING_LZ_MAX_OUTPUT).is_err());
    }
}
