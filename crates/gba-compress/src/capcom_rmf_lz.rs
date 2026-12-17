//! Capcom *Rockman & Forte* / *Mega Man & Bass* MSB-first flag-byte LZ77 codec
//! (`compress.capcom-rmf-lz`).
//!
//! Verified from Thumb disassembly in *Rockman & Forte* (`AFCJ`, `0x08002880..0x08002A0C`) and
//! *Mega Man & Bass* (`A6ME`, `0x08002880..0x08002A0C`).
//!
//! ## Stream Layout
//! - **Raw (bank-framed) bitstream**:
//!   - Each group begins with 1 MSB-first flag byte governing up to 8 tokens:
//!     - Flag bit `0`: 1 literal byte copied verbatim from input.
//!     - Flag bit `1`: 2-byte back-reference `(b0, b1)`:
//!       - `length = b0 >> 2` (`1..=63`)
//!       - `distance = ((b0 & 0x03) << 8) | b1` (`1..=1023`)
//!       - Copies `length` bytes from `out[out.len() - distance]` (overlapping copy supported).
//!   - Terminates as soon as `expected_output` bytes have been emitted.
//! - **Standalone framed CLI format** (`decode_capcom_rmf_lz` / `encode_capcom_rmf_lz`):
//!   - 4-byte `u32 LE` uncompressed byte length followed by the raw bitstream.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output length allowed (256 KiB; retail streams are `u16` up to 64 KiB).
pub const CAPCOM_RMF_LZ_MAX_OUTPUT: usize = 256 * 1024;

/// Decode-time statistics for `compress.capcom-rmf-lz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapcomRmfLzStats {
    /// Total uncompressed bytes produced.
    pub decoded_len: usize,
    /// Exact compressed bytes consumed (excluding any external 4-byte framing header for raw decode,
    /// or including it for framed decode).
    pub consumed: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of back-reference tokens decoded.
    pub matches: usize,
}

/// Decompress a headerless `compress.capcom-rmf-lz` bitstream for an externally supplied
/// `expected_output` byte count (as stored in the 8-byte Capcom RMF bank descriptor table).
pub fn decode_capcom_rmf_lz_raw_with_stats(
    input: &[u8],
    expected_output: usize,
) -> Result<(DecodeOutcome, CapcomRmfLzStats)> {
    if expected_output == 0 || expected_output > CAPCOM_RMF_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "capcom-rmf-lz expected_output",
            value: expected_output as u64,
        });
    }
    let mut out = Vec::with_capacity(expected_output);
    let mut pos = 0usize;
    let mut literals = 0usize;
    let mut matches = 0usize;

    while out.len() < expected_output {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let mut flags = input[pos];
        pos += 1;
        for _ in 0..8 {
            if out.len() >= expected_output {
                break;
            }
            if (flags & 0x80) != 0 {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len().saturating_sub(pos),
                    });
                }
                let b0 = input[pos];
                let b1 = input[pos + 1];
                pos += 2;
                let len = usize::from(b0 >> 2);
                let dist = (usize::from(b0 & 0x03) << 8) | usize::from(b1);
                if len == 0 || dist == 0 || dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "capcom-rmf-lz backref",
                        value: ((u64::from(b0) << 8) | u64::from(b1)),
                    });
                }
                if out.len().saturating_add(len) > expected_output {
                    return Err(Error::InvalidField {
                        what: "capcom-rmf-lz output overflow",
                        value: out.len().saturating_add(len) as u64,
                    });
                }
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                matches += 1;
            } else {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                out.push(input[pos]);
                pos += 1;
                literals += 1;
            }
            flags <<= 1;
        }
    }

    let stats = CapcomRmfLzStats {
        decoded_len: out.len(),
        consumed: pos,
        literals,
        matches,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: pos,
        },
        stats,
    ))
}

/// Decompress a headerless `compress.capcom-rmf-lz` bitstream for `expected_output` bytes.
pub fn decode_capcom_rmf_lz_raw(input: &[u8], expected_output: usize) -> Result<DecodeOutcome> {
    decode_capcom_rmf_lz_raw_with_stats(input, expected_output).map(|(out, _)| out)
}

/// Decompress a standalone 4-byte-LE-length-framed `compress.capcom-rmf-lz` stream.
pub fn decode_capcom_rmf_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    let expected = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if expected == 0 || expected > max_output.min(CAPCOM_RMF_LZ_MAX_OUTPUT) {
        return Err(Error::InvalidField {
            what: "capcom-rmf-lz framed length",
            value: expected as u64,
        });
    }
    let mut out = decode_capcom_rmf_lz_raw(&input[4..], expected)?;
    out.consumed += 4;
    Ok(out)
}

/// Compress `data` into a headerless `compress.capcom-rmf-lz` bitstream.
pub fn encode_capcom_rmf_lz_raw(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > CAPCOM_RMF_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "capcom-rmf-lz input size",
            value: data.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(data.len() + data.len() / 8 + 8);
    let mut pos = 0usize;
    while pos < data.len() {
        let flag_idx = out.len();
        out.push(0);
        let mut flags = 0u8;
        for bit in 0..8 {
            if pos >= data.len() {
                break;
            }
            let max_dist = pos.min(1023);
            let max_len = (data.len() - pos).min(63);
            let mut best_len = 0usize;
            let mut best_dist = 0usize;
            if max_len >= 3 && max_dist >= 1 {
                for dist in 1..=max_dist {
                    let mut l = 0usize;
                    while l < max_len && data[pos - dist + l] == data[pos + l] {
                        l += 1;
                    }
                    if l >= 3 && l > best_len {
                        best_len = l;
                        best_dist = dist;
                        if best_len == 63 {
                            break;
                        }
                    }
                }
            }
            if best_len >= 3 {
                flags |= 1 << (7 - bit);
                let b0 = ((best_len as u8) << 2) | (((best_dist >> 8) as u8) & 0x03);
                let b1 = (best_dist & 0xFF) as u8;
                out.push(b0);
                out.push(b1);
                pos += best_len;
            } else {
                out.push(data[pos]);
                pos += 1;
            }
        }
        out[flag_idx] = flags;
    }
    Ok(out)
}

/// Compress `data` into a standalone 4-byte-LE-length-framed `compress.capcom-rmf-lz` stream.
pub fn encode_capcom_rmf_lz(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > CAPCOM_RMF_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "capcom-rmf-lz framed input size",
            value: data.len() as u64,
        });
    }
    let raw = encode_capcom_rmf_lz_raw(data)?;
    let mut out = Vec::with_capacity(4 + raw.len());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&raw);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_raw_and_framed() {
        let mut src = Vec::new();
        src.extend_from_slice(b"ROCKMAN_AND_FORTE_MEGAMAN_AND_BASS_");
        for _ in 0..20 {
            src.extend_from_slice(b"CAPCOM_TILE_DATA");
        }
        src.extend_from_slice(&[0x55; 96]);
        let enc_raw = encode_capcom_rmf_lz_raw(&src).expect("encode raw");
        assert!(enc_raw.len() < src.len());
        let (dec_raw, stats) =
            decode_capcom_rmf_lz_raw_with_stats(&enc_raw, src.len()).expect("decode raw");
        assert_eq!(dec_raw.bytes, src);
        assert_eq!(dec_raw.consumed, enc_raw.len());
        assert!(stats.matches > 0);

        let enc_framed = encode_capcom_rmf_lz(&src).expect("encode framed");
        let dec_framed =
            decode_capcom_rmf_lz(&enc_framed, CAPCOM_RMF_LZ_MAX_OUTPUT).expect("decode framed");
        assert_eq!(dec_framed.bytes, src);
        assert_eq!(dec_framed.consumed, enc_framed.len());
    }

    #[test]
    fn rejects_zero_len_or_bad_dist() {
        // Flag 0x80 -> backref with b0=0x00, b1=0x01 (len=0)
        assert!(decode_capcom_rmf_lz_raw(&[0x80, 0x00, 0x01], 4).is_err());
        // Flag 0x80 -> backref with len=3, dist=1 on empty output
        assert!(decode_capcom_rmf_lz_raw(&[0x80, 0x0C, 0x01], 4).is_err());
    }

    #[test]
    fn rejects_empty_and_truncated_inputs() {
        assert!(decode_capcom_rmf_lz(&[], CAPCOM_RMF_LZ_MAX_OUTPUT).is_err());
        assert!(decode_capcom_rmf_lz(&[0x04, 0x00, 0x00], CAPCOM_RMF_LZ_MAX_OUTPUT).is_err());
        // Framed header claims 4 bytes, but payload is empty.
        assert!(decode_capcom_rmf_lz(&[0x04, 0x00, 0x00, 0x00], CAPCOM_RMF_LZ_MAX_OUTPUT).is_err());
        // Raw decode with empty input or truncated literal/backref payload.
        assert!(decode_capcom_rmf_lz_raw(&[], 4).is_err());
        assert!(decode_capcom_rmf_lz_raw(&[0x00, b'A', b'B'], 4).is_err());
        assert!(decode_capcom_rmf_lz_raw(&[0x40, b'A', 0x0C], 4).is_err());
    }
}
