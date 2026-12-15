//! Jorudan `0xC0` 4:12 MSB-first LZSS compression codec (`compress.jorudan-lz`).
//!
//! Used across Jorudan GBA titles (e.g. *Petz: Hamsterz Life 2*, *Hamster Club 4*,
//! *Fancy Pocket*, *Inukko Club*, *Taiketsu! Ultra Hero*).
//!
//! ## Stream Layout
//! - `+0x00..+0x04`: `u32 LE` — `(0xC0 << 24) | (decomp_size & 0x00FF_FFFF)`
//! - `+0x04..+0x08`: `u32 LE` — `comp_size` (exact compressed payload byte length after the 8-byte header)
//! - `+0x08..+0x08 + comp_size`: MSB-first 8-bit flag byte LZSS stream:
//!   - Flag bit `0`: 1 literal byte
//!   - Flag bit `1`: 2-byte back-reference `(b0, b1)`:
//!     - `len = (b0 & 0x0F) + 3` (`3..=18`)
//!     - `disp = ((b0 >> 4) | (b1 << 4)) + 1` (`1..=4096`)

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Tag byte in bits 24..31 of the first little-endian `u32` header word.
pub const JORUDAN_LZ_TAG: u8 = 0xC0;

/// Fixed 8-byte Jorudan LZ stream header length.
pub const JORUDAN_LZ_HEADER_LEN: usize = 8;

/// Maximum decoded output size accepted (256 KiB).
pub const JORUDAN_LZ_MAX_OUTPUT: usize = 256 * 1024;

/// Maximum back-reference distance (`4096` bytes).
pub const JORUDAN_LZ_MAX_DISP: usize = 4096;

/// Maximum back-reference length (`18` bytes).
pub const JORUDAN_LZ_MAX_MATCH: usize = 18;

/// Parsed 8-byte Jorudan LZ stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JorudanLzHeader {
    /// Expected decompressed output length in bytes (`u24`).
    pub decomp_size: u32,
    /// Exact compressed payload length in bytes (excluding the 8-byte header).
    pub comp_size: u32,
}

/// Decode-time statistics for a Jorudan LZ stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JorudanLzStats {
    /// Parsed stream header.
    pub header: JorudanLzHeader,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of back-reference copy operations executed.
    pub matches: usize,
    /// Total consumed input bytes (`8 + comp_size`).
    pub consumed: usize,
    /// Total decoded output bytes (`decomp_size`).
    pub decoded_len: usize,
}

/// Parse an 8-byte Jorudan LZ header at `input[0]`.
pub fn parse_jorudan_lz_header(input: &[u8]) -> Result<JorudanLzHeader> {
    if input.len() < JORUDAN_LZ_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: JORUDAN_LZ_HEADER_LEN,
            available: input.len(),
        });
    }
    let w0 = u32::from_le_bytes([input[0], input[1], input[2], input[3]]);
    let tag = (w0 >> 24) as u8;
    if tag != JORUDAN_LZ_TAG {
        return Err(Error::BadMagic {
            offset: 3,
            expected: u32::from(JORUDAN_LZ_TAG),
            found: u32::from(tag),
        });
    }
    let decomp_size = w0 & 0x00FF_FFFF;
    if decomp_size == 0 || (decomp_size as usize) > JORUDAN_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Jorudan LZ decomp_size",
            value: u64::from(decomp_size),
        });
    }
    let comp_size = u32::from_le_bytes([input[4], input[5], input[6], input[7]]);
    if comp_size == 0 || (comp_size as usize) > JORUDAN_LZ_MAX_OUTPUT + (JORUDAN_LZ_MAX_OUTPUT / 4) {
        return Err(Error::InvalidField {
            what: "Jorudan LZ comp_size",
            value: u64::from(comp_size),
        });
    }
    Ok(JorudanLzHeader {
        decomp_size,
        comp_size,
    })
}

/// Fast prefix check for a plausible Jorudan LZ header.
#[must_use]
pub fn detect_jorudan_lz(input: &[u8]) -> bool {
    parse_jorudan_lz_header(input).is_ok()
}

/// Decompress a Jorudan LZ stream starting at `input[0]`, returning decoded bytes and stats.
pub fn decode_jorudan_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, JorudanLzStats)> {
    let header = parse_jorudan_lz_header(input)?;
    let decomp_size = header.decomp_size as usize;
    let comp_size = header.comp_size as usize;
    let cap = max_output.min(JORUDAN_LZ_MAX_OUTPUT);
    if decomp_size > cap {
        return Err(Error::InvalidField {
            what: "Jorudan LZ decomp_size exceeds max_output",
            value: decomp_size as u64,
        });
    }
    let total_needed = JORUDAN_LZ_HEADER_LEN
        .checked_add(comp_size)
        .ok_or(Error::InvalidField {
            what: "Jorudan LZ total stream length",
            value: comp_size as u64,
        })?;
    if input.len() < total_needed {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_needed,
            available: input.len(),
        });
    }

    let payload = &input[JORUDAN_LZ_HEADER_LEN..total_needed];
    let mut out = Vec::with_capacity(decomp_size);
    let mut si = 0usize;
    let mut literals = 0usize;
    let mut matches = 0usize;

    while si < payload.len() && out.len() < decomp_size {
        let flags = payload[si];
        si += 1;
        for bit in 0..8u8 {
            if out.len() >= decomp_size {
                // Remaining flag bits in the final group must be zero.
                let rem_mask = (1u8 << (8 - bit)).wrapping_sub(1);
                if (flags & rem_mask) != 0 {
                    return Err(Error::InvalidField {
                        what: "Jorudan LZ trailing flag bits",
                        value: u64::from(flags & rem_mask),
                    });
                }
                break;
            }
            if si >= payload.len() {
                return Err(Error::Truncated {
                    offset: JORUDAN_LZ_HEADER_LEN + si,
                    needed: 1,
                    available: 0,
                });
            }
            if ((flags >> (7 - bit)) & 1) == 0 {
                out.push(payload[si]);
                si += 1;
                literals += 1;
            } else {
                if si + 2 > payload.len() {
                    return Err(Error::Truncated {
                        offset: JORUDAN_LZ_HEADER_LEN + si,
                        needed: 2,
                        available: payload.len() - si,
                    });
                }
                let b0 = payload[si];
                let b1 = payload[si + 1];
                si += 2;
                let len = usize::from(b0 & 0x0F) + 3;
                let disp = (usize::from(b0 >> 4) | (usize::from(b1) << 4)) + 1;
                if disp > out.len() {
                    return Err(Error::InvalidField {
                        what: "Jorudan LZ match disp",
                        value: disp as u64,
                    });
                }
                if out.len() + len > decomp_size {
                    return Err(Error::InvalidField {
                        what: "Jorudan LZ match overshoot",
                        value: (out.len() + len) as u64,
                    });
                }
                for _ in 0..len {
                    let b = out[out.len() - disp];
                    out.push(b);
                }
                matches += 1;
            }
        }
    }

    if out.len() != decomp_size || si != payload.len() {
        return Err(Error::InvalidField {
            what: "Jorudan LZ stream length mismatch",
            value: si as u64,
        });
    }

    let stats = JorudanLzStats {
        header,
        literals,
        matches,
        consumed: total_needed,
        decoded_len: out.len(),
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: total_needed,
        },
        stats,
    ))
}

/// Decompress a Jorudan LZ stream starting at `input[0]`.
pub fn decode_jorudan_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_jorudan_lz_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Compress `data` into a valid Jorudan `0xC0` LZSS stream.
pub fn encode_jorudan_lz(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > JORUDAN_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Jorudan LZ encode input length",
            value: data.len() as u64,
        });
    }

    let mut payload = Vec::with_capacity(data.len() + data.len() / 8 + 8);
    let mut pos = 0usize;

    while pos < data.len() {
        let flag_idx = payload.len();
        payload.push(0);
        let mut flags = 0u8;

        for bit in 0..8u8 {
            if pos >= data.len() {
                break;
            }
            let max_len = JORUDAN_LZ_MAX_MATCH.min(data.len() - pos);
            let mut best_len = 0usize;
            let mut best_disp = 0usize;

            if max_len >= 3 && pos > 0 {
                let win_start = pos.saturating_sub(JORUDAN_LZ_MAX_DISP);
                for cand in (win_start..pos).rev() {
                    if data[cand] != data[pos] {
                        continue;
                    }
                    let mut mlen = 1usize;
                    while mlen < max_len && data[cand + mlen] == data[pos + mlen] {
                        mlen += 1;
                    }
                    if mlen > best_len {
                        best_len = mlen;
                        best_disp = pos - cand;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                flags |= 1u8 << (7 - bit);
                let d = best_disp - 1;
                let b0 = ((best_len - 3) as u8 & 0x0F) | (((d & 0x0F) as u8) << 4);
                let b1 = (d >> 4) as u8;
                payload.push(b0);
                payload.push(b1);
                pos += best_len;
            } else {
                payload.push(data[pos]);
                pos += 1;
            }
        }
        payload[flag_idx] = flags;
    }

    let w0 = (u32::from(JORUDAN_LZ_TAG) << 24) | (data.len() as u32 & 0x00FF_FFFF);
    let comp_len = payload.len() as u32;
    let mut out = Vec::with_capacity(JORUDAN_LZ_HEADER_LEN + payload.len());
    out.extend_from_slice(&w0.to_le_bytes());
    out.extend_from_slice(&comp_len.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_repetitive_and_rle_overlap() {
        let mut src = Vec::new();
        for i in 0..64u8 {
            src.extend_from_slice(&[0xAA, 0xAA, 0xAA, 0xAA, i, 0x11, 0x22, 0x33]);
        }
        let encoded = encode_jorudan_lz(&src).unwrap();
        assert!(encoded.len() < src.len());
        assert!(detect_jorudan_lz(&encoded));

        let (dec, stats) = decode_jorudan_lz_with_stats(&encoded, JORUDAN_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, encoded.len());
        assert_eq!(stats.decoded_len, src.len());
        assert!(stats.matches >= 10);
    }

    #[test]
    fn rejects_bad_magic_and_truncation() {
        let mut bad = encode_jorudan_lz(&[1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4]).unwrap();
        bad[3] = 0x80;
        assert!(decode_jorudan_lz(&bad, JORUDAN_LZ_MAX_OUTPUT).is_err());

        let good = encode_jorudan_lz(&[0x55; 64]).unwrap();
        assert!(decode_jorudan_lz(&good[..good.len() - 1], JORUDAN_LZ_MAX_OUTPUT).is_err());
    }
}
