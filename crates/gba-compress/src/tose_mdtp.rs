//! TOSE / Nintendo `MDTP` self-framed escape-`0xFF` RLE map-plane codec (`compress.tose-mdtp`).
//!
//! Clean-room reverse-engineered from *Densetsu no Stafy 2* (`AVFJ`) and *Densetsu no Stafy 3*
//! (`B3DJ`), where 2D map collision/attribute/tile planes are stored as self-framed
//! `b"MDTP" .. b"MDTP"` escape-byte RLE streams.
//!
//! ## Binary Format
//! - `input[0..4]`: opening 4-byte ASCII magic `b"MDTP"`.
//! - Payload bytes until the closing 4-byte ASCII sentinel `b"MDTP"`:
//!   - `0xFF <val> <count>`: emit `<val>` repeated `<count>` times (`count >= 1`).
//!   - Any other byte `b != 0xFF`: emit literal byte `b`.
//! - Closing 4-byte ASCII sentinel `b"MDTP"` (included in `consumed`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte opening magic and closing sentinel (`"MDTP"`).
pub const MAGIC_TOSE_MDTP: [u8; 4] = *b"MDTP";

/// Minimum total byte length (`"MDTP"` + `"MDTP"` = 8 bytes).
pub const TOSE_MDTP_MIN_LEN: usize = 8;

/// Maximum uncompressed output accepted by default (`256 KiB`).
pub const TOSE_MDTP_MAX_OUTPUT: usize = 256 * 1024;

/// Decode-time statistics for a TOSE `MDTP` RLE stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToseMdtpStats {
    /// Total consumed byte length (including both 4-byte `"MDTP"` markers).
    pub consumed: usize,
    /// Uncompressed output byte length.
    pub output_len: usize,
    /// Number of `0xFF <val> <count>` RLE runs decoded.
    pub rle_ops: usize,
    /// Number of literal bytes decoded.
    pub literals: usize,
}

/// Decode a TOSE `MDTP`...`MDTP` RLE stream starting at `input[0]` and return statistics.
pub fn decode_tose_mdtp_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, ToseMdtpStats)> {
    if input.len() < TOSE_MDTP_MIN_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: TOSE_MDTP_MIN_LEN,
            available: input.len(),
        });
    }
    if input[..4] != MAGIC_TOSE_MDTP {
        return Err(Error::Malformed("tose_mdtp: missing MDTP magic".into()));
    }

    let mut pos = 4usize;
    let mut out = Vec::new();
    let mut rle_ops = 0usize;
    let mut literals = 0usize;

    loop {
        if pos + 4 <= input.len() && input[pos..pos + 4] == MAGIC_TOSE_MDTP {
            let consumed = pos + 4;
            let output_len = out.len();
            let stats = ToseMdtpStats {
                consumed,
                output_len,
                rle_ops,
                literals,
            };
            return Ok((
                DecodeOutcome {
                    bytes: out,
                    consumed,
                },
                stats,
            ));
        }
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 4,
                available: 0,
            });
        }
        let b = input[pos];
        pos += 1;
        if b == 0xFF {
            if pos + 2 > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 2,
                    available: input.len().saturating_sub(pos),
                });
            }
            let val = input[pos];
            let count = usize::from(input[pos + 1]);
            pos += 2;
            if count == 0 {
                return Err(Error::InvalidField {
                    what: "tose_mdtp_rle_count",
                    value: 0,
                });
            }
            if out.len() + count > max_output {
                return Err(Error::ResourceLimit {
                    resource: "tose_mdtp_max_output",
                    requested: (out.len() + count) as u64,
                    limit: max_output as u64,
                });
            }
            out.resize(out.len() + count, val);
            rle_ops += 1;
        } else {
            if out.len() >= max_output {
                return Err(Error::ResourceLimit {
                    resource: "tose_mdtp_max_output",
                    requested: (out.len() + 1) as u64,
                    limit: max_output as u64,
                });
            }
            out.push(b);
            literals += 1;
        }
    }
}

/// Decode a TOSE `MDTP`...`MDTP` RLE stream starting at `input[0]`.
pub fn decode_tose_mdtp(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_tose_mdtp_with_stats(input, max_output).map(|(o, _)| o)
}

/// Encode raw bytes into a TOSE `MDTP`...`MDTP` escape-`0xFF` RLE stream.
///
/// Any literal `0xFF` byte is encoded as `0xFF 0xFF <count>`, and any accidental `"MDTP"`
/// sequence inside literal data is split via `0xFF <byte> 0x01` so the closing `"MDTP"`
/// sentinel is always unambiguous.
pub fn encode_tose_mdtp(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + 8);
    out.extend_from_slice(&MAGIC_TOSE_MDTP);
    let mut i = 0usize;
    while i < data.len() {
        let b = data[i];
        let mut run = 1usize;
        while i + run < data.len() && data[i + run] == b && run < 255 {
            run += 1;
        }
        if b == 0xFF || run >= 4 {
            out.push(0xFF);
            out.push(b);
            out.push(run as u8);
            i += run;
        } else {
            // Avoid emitting an unintended closing "MDTP" inside literal payload bytes.
            if b == b'M' && data[i..].starts_with(&MAGIC_TOSE_MDTP) {
                out.push(0xFF);
                out.push(b'M');
                out.push(1);
                i += 1;
            } else {
                out.push(b);
                i += 1;
            }
        }
    }
    out.extend_from_slice(&MAGIC_TOSE_MDTP);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_runs_literals_0xff_and_embedded_magic() {
        let mut src = vec![0x00u8; 64];
        src.extend_from_slice(&[0x01, 0x02, 0xFF, 0xFF, 0x03]);
        src.extend_from_slice(b"MDTP");
        src.extend_from_slice(&[0x41u8; 300]);
        let enc = encode_tose_mdtp(&src).expect("encode");
        assert!(enc.starts_with(&MAGIC_TOSE_MDTP));
        assert!(enc.ends_with(&MAGIC_TOSE_MDTP));
        assert!(enc.len() < src.len());
        let (dec, stats) = decode_tose_mdtp_with_stats(&enc, TOSE_MDTP_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, enc.len());
        assert!(stats.rle_ops >= 3);
    }

    #[test]
    fn rejects_missing_sentinel_or_zero_count() {
        assert!(decode_tose_mdtp(b"MDTP\x01\x02\x03", 1024).is_err());
        assert!(decode_tose_mdtp(b"MDTP\xFF\x00\x00MDTP", 1024).is_err());
        assert!(decode_tose_mdtp(b"NOPE\x00\x00\x00\x00", 1024).is_err());
    }
}
