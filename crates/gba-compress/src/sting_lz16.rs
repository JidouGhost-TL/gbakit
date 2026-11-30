//! Sting 16-bit split-stream LZ16 compression codec.
//!
//! Layout (little-endian, 2-byte halfword units):
//! - `+0x00..+0x02`: `token_count` (`u16 LE`, number of command halfwords)
//! - `+0x02..+0x02 + token_count * 2`: Stream 1 — `u16 LE` command tokens:
//!   - `(cmd & 0x8000) == 0`: literal run of `cmd & 0x7FFF` halfwords copied from Stream 2
//!   - `(cmd & 0x8000) != 0`: back-reference of `((cmd >> 10) & 0x1F) + 2` halfwords from
//!     `out_halfwords - (cmd & 0x03FF)`
//! - `+0x02 + token_count * 2..`: Stream 2 — raw `u16 LE` literal halfwords.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u16_at, Error, Result};

/// Maximum decoded output size accepted (256 KiB).
pub const STING_LZ16_MAX_OUTPUT: usize = 256 * 1024;

/// Summary statistics returned alongside decoded bytes for structural validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StingLz16Stats {
    /// Number of command tokens in Stream 1.
    pub token_count: u16,
    /// Number of literal-run tokens (`(cmd & 0x8000) == 0`).
    pub literal_tokens: usize,
    /// Number of back-reference tokens (`(cmd & 0x8000) != 0`).
    pub backref_tokens: usize,
    /// Total consumed input bytes (`2 + token_count * 2 + literal_halfwords * 2`).
    pub consumed: usize,
    /// Total decoded output bytes (always even).
    pub decoded_len: usize,
}

/// Decompress a Sting 16-bit split-stream LZ16 payload starting at `input[0]`, returning both
/// the decoded bytes and token-level statistics.
pub fn decode_sting_lz16_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, StingLz16Stats)> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    let token_count = u16_at(input, 0)?;
    if token_count == 0 {
        return Err(Error::InvalidField {
            what: "Sting LZ16 token_count",
            value: 0,
        });
    }
    let mut lit_off = 2 + usize::from(token_count) * 2;
    if lit_off > input.len() {
        return Err(Error::Truncated {
            offset: 2,
            needed: usize::from(token_count) * 2,
            available: input.len().saturating_sub(2),
        });
    }

    let max_halfwords = max_output.min(STING_LZ16_MAX_OUTPUT) / 2;
    let mut out_hw: Vec<u16> = Vec::new();
    let mut literal_tokens = 0usize;
    let mut backref_tokens = 0usize;

    for i in 0..usize::from(token_count) {
        let cmd = u16_at(input, 2 + i * 2)?;
        if (cmd & 0x8000) == 0 {
            let count = usize::from(cmd & 0x7FFF);
            if count == 0 {
                return Err(Error::InvalidField {
                    what: "Sting LZ16 zero-length literal run",
                    value: 0,
                });
            }
            let byte_len = count * 2;
            if lit_off + byte_len > input.len() {
                return Err(Error::Truncated {
                    offset: lit_off,
                    needed: byte_len,
                    available: input.len().saturating_sub(lit_off),
                });
            }
            if out_hw.len() + count > max_halfwords {
                return Err(Error::InvalidField {
                    what: "Sting LZ16 max_output limit",
                    value: ((out_hw.len() + count) * 2) as u64,
                });
            }
            for j in 0..count {
                out_hw.push(u16_at(input, lit_off + j * 2)?);
            }
            lit_off += byte_len;
            literal_tokens += 1;
        } else {
            let count = usize::from((cmd >> 10) & 0x1F) + 2;
            let disp = usize::from(cmd & 0x03FF);
            if disp == 0 || disp > out_hw.len() {
                return Err(Error::InvalidField {
                    what: "Sting LZ16 back-reference displacement",
                    value: disp as u64,
                });
            }
            if out_hw.len() + count > max_halfwords {
                return Err(Error::InvalidField {
                    what: "Sting LZ16 max_output limit",
                    value: ((out_hw.len() + count) * 2) as u64,
                });
            }
            for _ in 0..count {
                let hw = out_hw[out_hw.len() - disp];
                out_hw.push(hw);
            }
            backref_tokens += 1;
        }
    }

    let mut bytes = Vec::with_capacity(out_hw.len() * 2);
    for hw in &out_hw {
        bytes.extend_from_slice(&hw.to_le_bytes());
    }
    let decoded_len = bytes.len();
    let stats = StingLz16Stats {
        token_count,
        literal_tokens,
        backref_tokens,
        consumed: lit_off,
        decoded_len,
    };
    Ok((
        DecodeOutcome {
            bytes,
            consumed: lit_off,
        },
        stats,
    ))
}

/// Decompress a Sting 16-bit split-stream LZ16 payload starting at `input[0]`.
pub fn decode_sting_lz16(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_sting_lz16_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Encode an even-length byte slice into a Sting 16-bit split-stream LZ16 payload.
pub fn encode_sting_lz16(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || (data.len() & 1) != 0 || data.len() > STING_LZ16_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Sting LZ16 encode input length",
            value: data.len() as u64,
        });
    }
    let hw: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();

    let mut tokens: Vec<u16> = Vec::new();
    let mut literals: Vec<u16> = Vec::new();
    let mut pending_lit_start: Option<usize> = None;

    let flush_lits = |tokens: &mut Vec<u16>,
                      literals: &mut Vec<u16>,
                      hw: &[u16],
                      start: &mut Option<usize>,
                      end: usize| {
        if let Some(mut s) = start.take() {
            while s < end {
                let chunk = (end - s).min(0x7FFF);
                tokens.push(chunk as u16);
                literals.extend_from_slice(&hw[s..s + chunk]);
                s += chunk;
            }
        }
    };

    let mut i = 0usize;
    while i < hw.len() {
        let max_disp = i.min(0x03FF);
        let max_len = (hw.len() - i).min(33);
        let mut best_len = 0usize;
        let mut best_disp = 0usize;
        if max_len >= 2 {
            for disp in 1..=max_disp {
                let mut m = 0usize;
                while m < max_len && hw[i - disp + m] == hw[i + m] {
                    m += 1;
                }
                if m > best_len {
                    best_len = m;
                    best_disp = disp;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }
        if best_len >= 2 {
            flush_lits(&mut tokens, &mut literals, &hw, &mut pending_lit_start, i);
            let cmd = 0x8000u16 | (((best_len - 2) as u16) << 10) | (best_disp as u16);
            tokens.push(cmd);
            i += best_len;
        } else {
            if pending_lit_start.is_none() {
                pending_lit_start = Some(i);
            }
            i += 1;
        }
    }
    flush_lits(
        &mut tokens,
        &mut literals,
        &hw,
        &mut pending_lit_start,
        hw.len(),
    );

    if tokens.len() > usize::from(u16::MAX) {
        return Err(Error::InvalidField {
            what: "Sting LZ16 token_count overflow",
            value: tokens.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(2 + tokens.len() * 2 + literals.len() * 2);
    out.extend_from_slice(&(tokens.len() as u16).to_le_bytes());
    for t in &tokens {
        out.extend_from_slice(&t.to_le_bytes());
    }
    for l in &literals {
        out.extend_from_slice(&l.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_sting_lz16() {
        let mut data = Vec::new();
        for i in 0..64u16 {
            data.extend_from_slice(&i.to_le_bytes());
        }
        for _ in 0..16 {
            data.extend_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        }
        data.extend_from_slice(&[0xAA, 0xBB].repeat(40));

        let enc = encode_sting_lz16(&data).unwrap();
        let (dec, stats) = decode_sting_lz16_with_stats(&enc, STING_LZ16_MAX_OUTPUT).unwrap();
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(dec.bytes, data);
        assert!(stats.backref_tokens > 0);
        assert!(enc.len() < data.len());
    }

    #[test]
    fn rejects_invalid_streams() {
        assert!(decode_sting_lz16(&[0, 0, 0, 0], 1024).is_err());
        // Backref on first token (disp > out_len)
        assert!(decode_sting_lz16(&[1, 0, 0x01, 0x80], 1024).is_err());
        // Odd length encode rejected
        assert!(encode_sting_lz16(&[1, 2, 3]).is_err());
    }
}
