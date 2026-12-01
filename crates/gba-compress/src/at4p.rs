//! Chunsoft `AT4P` (`AT4PX` / `AT4PN`) and `AT3P` LZ77 + 4bpp nibble-pattern codec.
//!
//! Header layout (little-endian):
//! - `+0x00..+0x04`: magic (`b"AT4P"` or `b"AT3P"`)
//! - `+0x04`: mode byte (`b'X'` = compressed, `b'N'` = uncompressed raw copy)
//! - `+0x05..+0x07`: `comp_len` (`u16 LE`: total container length for `b'X'`, or payload length for `b'N'`)
//! - `+0x07..+0x10`: 9-byte nibble-pattern control-code remap table (`ctrl[0..9]`, compressed mode)
//! - `+0x10..+0x12`: `unpacked_len` (`u16 LE`, present for `AT4P`)
//! - `+0x12..comp_len`: MSB-first flag-byte bitstream (or `+0x10..comp_len` for `AT3P`,
//!   or `+0x07..+0x07+comp_len` raw payload for `b'N'`).

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u16_at, Error, Result};

/// Four-byte `AT4P` magic.
pub const MAGIC_AT4P: &[u8; 4] = b"AT4P";

/// Four-byte `AT3P` magic.
pub const MAGIC_AT3P: &[u8; 4] = b"AT3P";

/// Minimum header size for `AT4PX` compressed streams.
pub const AT4P_HEADER_LEN: usize = 18;

/// Minimum header size for `AT3PX` compressed streams.
pub const AT3P_HEADER_LEN: usize = 16;

/// Minimum header size for uncompressed `AT4PN` / `AT3PN` streams.
pub const AT4P_RAW_HEADER_LEN: usize = 7;

/// Maximum decoded output size accepted (64 KiB, bounded by `u16` length).
pub const AT4P_MAX_OUTPUT: usize = 65_535;

/// Variant magic (`AT4P` or `AT3P`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At4pKind {
    /// `AT4P` (18-byte header with explicit `u16 LE` unpacked length at `+0x10`).
    At4p,
    /// `AT3P` (16-byte header without explicit unpacked length).
    At3p,
}

/// Parsed `AT4P` / `AT3P` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At4pHeader {
    /// Magic variant (`At4p` or `At3p`).
    pub kind: At4pKind,
    /// Mode byte (`b'X'` compressed or `b'N'` raw).
    pub mode: u8,
    /// `u16 LE` length field at `+0x05`.
    pub comp_len: u16,
    /// 9-byte pattern-code remap table at `+0x07..+0x10` (zeroed for `b'N'`).
    pub ctrl: [u8; 9],
    /// Expected uncompressed length (`Some` for `AT4PX`, `None` for `AT3P` or `b'N'`).
    pub unpacked_len: Option<u16>,
}

/// Parse and validate an `AT4P` / `AT3P` header at `input[0..]`.
pub fn parse_at4p_header(input: &[u8]) -> Result<At4pHeader> {
    if input.len() < AT4P_RAW_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: AT4P_RAW_HEADER_LEN,
            available: input.len(),
        });
    }
    let kind = if &input[..4] == MAGIC_AT4P {
        At4pKind::At4p
    } else if &input[..4] == MAGIC_AT3P {
        At4pKind::At3p
    } else {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_AT4P),
            found: u32::from_be_bytes([input[0], input[1], input[2], input[3]]),
        });
    };

    let mode = input[4];
    if mode != b'X' && mode != b'N' {
        return Err(Error::InvalidField {
            what: "AT4P mode",
            value: u64::from(mode),
        });
    }

    let comp_len = u16_at(input, 5)?;
    if mode == b'N' {
        let total = AT4P_RAW_HEADER_LEN + usize::from(comp_len);
        if total > input.len() {
            return Err(Error::Truncated {
                offset: AT4P_RAW_HEADER_LEN,
                needed: usize::from(comp_len),
                available: input.len().saturating_sub(AT4P_RAW_HEADER_LEN),
            });
        }
        return Ok(At4pHeader {
            kind,
            mode,
            comp_len,
            ctrl: [0u8; 9],
            unpacked_len: Some(comp_len),
        });
    }

    let hdr_len = match kind {
        At4pKind::At4p => AT4P_HEADER_LEN,
        At4pKind::At3p => AT3P_HEADER_LEN,
    };
    if input.len() < hdr_len {
        return Err(Error::Truncated {
            offset: 0,
            needed: hdr_len,
            available: input.len(),
        });
    }
    if usize::from(comp_len) < hdr_len || usize::from(comp_len) > input.len() {
        return Err(Error::InvalidField {
            what: "AT4P comp_len",
            value: u64::from(comp_len),
        });
    }
    let mut ctrl = [0u8; 9];
    ctrl.copy_from_slice(&input[7..16]);
    let unpacked_len = match kind {
        At4pKind::At4p => Some(u16_at(input, 16)?),
        At4pKind::At3p => None,
    };

    Ok(At4pHeader {
        kind,
        mode,
        comp_len,
        ctrl,
        unpacked_len,
    })
}

/// Returns `true` if `input` starts with a structurally valid `AT4P` or `AT3P` stream.
pub fn detect_at4p(input: &[u8]) -> bool {
    parse_at4p_header(input).is_ok() && decode_at4p(input, AT4P_MAX_OUTPUT).is_ok()
}

/// Emit the 2-byte 4bpp nibble-pattern pair for special control codes `0x17..=0x1F`.
#[inline]
fn pattern_bytes(code: u8, low_nibble: u8) -> (u8, u8) {
    let n = low_nibble & 0x0F;
    let np1 = n.wrapping_add(1) & 0x0F;
    let nm1 = n.wrapping_sub(1) & 0x0F;
    match code {
        0x1F => ((n << 4) | n, (n << 4) | n),
        0x1E => ((n << 4) | np1, (np1 << 4) | np1),
        0x1D => ((n << 4) | nm1, (n << 4) | n),
        0x1C => ((n << 4) | n, (nm1 << 4) | n),
        0x1B => ((n << 4) | n, (n << 4) | nm1),
        0x1A => ((n << 4) | nm1, (nm1 << 4) | nm1),
        0x19 => ((n << 4) | np1, (n << 4) | n),
        0x18 => ((n << 4) | n, (np1 << 4) | n),
        0x17 => ((n << 4) | n, (n << 4) | np1),
        _ => unreachable!(),
    }
}

/// Decompress an `AT4P` or `AT3P` stream starting at `input[0]`.
pub fn decode_at4p(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_at4p_header(input)?;
    let limit = max_output.min(AT4P_MAX_OUTPUT);

    if hdr.mode == b'N' {
        let len = usize::from(hdr.comp_len);
        if len > limit {
            return Err(Error::InvalidField {
                what: "AT4PN output length",
                value: len as u64,
            });
        }
        let end = AT4P_RAW_HEADER_LEN + len;
        return Ok(DecodeOutcome {
            bytes: input[AT4P_RAW_HEADER_LEN..end].to_vec(),
            consumed: end,
        });
    }

    let comp_end = usize::from(hdr.comp_len);
    let expected_out = hdr.unpacked_len.map(usize::from);
    if let Some(exp) = expected_out {
        if exp > limit {
            return Err(Error::InvalidField {
                what: "AT4P unpacked_len",
                value: exp as u64,
            });
        }
    }

    let mut pos = match hdr.kind {
        At4pKind::At4p => AT4P_HEADER_LEN,
        At4pKind::At3p => AT3P_HEADER_LEN,
    };
    let mut out = Vec::with_capacity(expected_out.unwrap_or(0).min(65_535));
    let mut flags: u8 = 0;
    let mut bit_idx: u8 = 8;

    while pos < comp_end {
        if expected_out.is_some_and(|exp| out.len() >= exp) {
            return Err(Error::InvalidField {
                what: "AT4P output overflow",
                value: out.len() as u64,
            });
        }
        if bit_idx == 8 {
            flags = input[pos];
            pos += 1;
            bit_idx = 0;
            if pos >= comp_end {
                // Trailing flag byte with no payload tokens left is invalid unless stream ended cleanly.
                break;
            }
        }
        if (flags & 0x80) != 0 {
            if out.len() >= limit {
                return Err(Error::InvalidField {
                    what: "AT4P max_output limit",
                    value: out.len() as u64,
                });
            }
            out.push(input[pos]);
            pos += 1;
        } else {
            let b0 = input[pos];
            let mut code = (b0 >> 4) + 3;
            for (idx, &c) in hdr.ctrl.iter().enumerate() {
                if code == c.wrapping_add(3) {
                    code = 0x1F - (idx as u8);
                    break;
                }
            }
            if (0x17..=0x1F).contains(&code) {
                pos += 1;
                if out.len() + 2 > limit {
                    return Err(Error::InvalidField {
                        what: "AT4P pattern output overflow",
                        value: (out.len() + 2) as u64,
                    });
                }
                let (p0, p1) = pattern_bytes(code, b0 & 0x0F);
                out.push(p0);
                out.push(p1);
            } else {
                if pos + 1 >= comp_end {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: comp_end.saturating_sub(pos),
                    });
                }
                let b1 = input[pos + 1];
                pos += 2;
                let disp_raw = ((usize::from(b0 & 0x0F)) << 8) | usize::from(b1);
                let dist = 0x1000usize - disp_raw;
                if dist == 0 || dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "AT4P back-reference distance",
                        value: dist as u64,
                    });
                }
                let count = usize::from(code);
                if out.len() + count > limit {
                    return Err(Error::InvalidField {
                        what: "AT4P back-reference output overflow",
                        value: (out.len() + count) as u64,
                    });
                }
                for _ in 0..count {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            }
        }
        bit_idx += 1;
        flags <<= 1;
    }

    if expected_out.is_some_and(|exp| out.len() != exp) {
        return Err(Error::InvalidField {
            what: "AT4P decoded length mismatch",
            value: out.len() as u64,
        });
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: comp_end,
    })
}

/// Encode bytes into a valid `AT4PX` compressed stream (using greedy LZ77 back-references
/// and standard control table `[15, 14, 13, 12, 11, 10, 9, 8, 7]`).
///
/// Falls back to `AT4PN` raw framing if compressed output would exceed `u16::MAX`.
pub fn encode_at4p(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > AT4P_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "AT4P encode input length",
            value: data.len() as u64,
        });
    }

    // Reserve high nibbles 7..=15 for the 9 pattern codes; nibbles 0..=6 give LZ lengths 3..=9.
    const CTRL: [u8; 9] = [15, 14, 13, 12, 11, 10, 9, 8, 7];

    let mut payload = Vec::with_capacity(data.len() + data.len() / 8 + 16);
    let mut i = 0usize;
    while i < data.len() {
        let flag_pos = payload.len();
        payload.push(0u8);
        let mut flags = 0u8;
        for bit in 0..8 {
            if i >= data.len() {
                break;
            }
            // Search for best LZ77 match of length 3..=9 within distance 1..=4096.
            let max_dist = i.min(0x1000);
            let max_len = (data.len() - i).min(9);
            let mut best_len = 0usize;
            let mut best_dist = 0usize;
            if max_len >= 3 {
                for dist in 1..=max_dist {
                    let mut m = 0usize;
                    while m < max_len && data[i - dist + m] == data[i + m] {
                        m += 1;
                    }
                    if m > best_len {
                        best_len = m;
                        best_dist = dist;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }
            if best_len >= 3 {
                let hi = (best_len - 3) as u8; // 0..=6, none in CTRL
                let disp_raw = 0x1000usize - best_dist;
                let b0 = (hi << 4) | (((disp_raw >> 8) & 0x0F) as u8);
                let b1 = (disp_raw & 0xFF) as u8;
                payload.push(b0);
                payload.push(b1);
                i += best_len;
            } else {
                flags |= 0x80 >> bit;
                payload.push(data[i]);
                i += 1;
            }
        }
        payload[flag_pos] = flags;
    }

    let comp_len = AT4P_HEADER_LEN + payload.len();
    if comp_len <= usize::from(u16::MAX) {
        let mut out = Vec::with_capacity(comp_len);
        out.extend_from_slice(MAGIC_AT4P);
        out.push(b'X');
        out.extend_from_slice(&(comp_len as u16).to_le_bytes());
        out.extend_from_slice(&CTRL);
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    } else {
        encode_at4p_raw(data)
    }
}

/// Encode bytes into an uncompressed `AT4PN` stream.
pub fn encode_at4p_raw(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > AT4P_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "AT4PN encode input length",
            value: data.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(AT4P_RAW_HEADER_LEN + data.len());
    out.extend_from_slice(MAGIC_AT4P);
    out.push(b'N');
    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    out.extend_from_slice(data);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_at4p_compressed_and_raw() {
        let mut sample = Vec::new();
        for i in 0..256u16 {
            sample.push((i & 0xFF) as u8);
        }
        sample.extend_from_slice(&[0x11, 0x22, 0x33, 0x44].repeat(32));
        sample.extend_from_slice(&[0xAA; 64]);

        let enc = encode_at4p(&sample).unwrap();
        assert!(detect_at4p(&enc));
        let dec = decode_at4p(&enc, AT4P_MAX_OUTPUT).unwrap();
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(dec.bytes, sample);

        let raw = encode_at4p_raw(&sample).unwrap();
        assert!(detect_at4p(&raw));
        let dec_raw = decode_at4p(&raw, AT4P_MAX_OUTPUT).unwrap();
        assert_eq!(dec_raw.consumed, raw.len());
        assert_eq!(dec_raw.bytes, sample);
    }

    #[test]
    fn decode_all_nine_pattern_opcodes() {
        // Construct a synthetic AT4PX stream exercising all 9 special nibble-pattern opcodes.
        let ctrl: [u8; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
        let mut stream = Vec::new();
        stream.extend_from_slice(MAGIC_AT4P);
        stream.push(b'X');
        let comp_len = (AT4P_HEADER_LEN + 11) as u16; // 1 flag + 8 tokens + 1 flag + 1 token
        stream.extend_from_slice(&comp_len.to_le_bytes());
        stream.extend_from_slice(&ctrl);
        stream.extend_from_slice(&18u16.to_le_bytes());
        // Flag byte 0: all 8 tokens are control codes (bit=0)
        stream.push(0x00);
        for hi in 0..8u8 {
            stream.push((hi << 4) | 0x05);
        }
        // Flag byte 1: 9th token (ctrl[8] = 8)
        stream.push(0x00);
        stream.push((8u8 << 4) | 0x05);

        let dec = decode_at4p(&stream, AT4P_MAX_OUTPUT).unwrap();
        assert_eq!(dec.consumed, usize::from(comp_len));
        assert_eq!(
            dec.bytes,
            vec![
                0x55, 0x55, // ctrl[0] -> 0x1F: 5,5,5,5
                0x56, 0x66, // ctrl[1] -> 0x1E: 5,6,6,6
                0x54, 0x55, // ctrl[2] -> 0x1D: 5,4,5,5
                0x55, 0x45, // ctrl[3] -> 0x1C: 5,5,4,5
                0x55, 0x54, // ctrl[4] -> 0x1B: 5,5,5,4
                0x54, 0x44, // ctrl[5] -> 0x1A: 5,4,4,4
                0x56, 0x55, // ctrl[6] -> 0x19: 5,6,5,5
                0x55, 0x65, // ctrl[7] -> 0x18: 5,5,6,5
                0x55, 0x56, // ctrl[8] -> 0x17: 5,5,5,6
            ]
        );
    }

    #[test]
    fn rejects_corrupt_and_truncated() {
        assert!(!detect_at4p(b"NOPE1234567890123456"));
        assert!(decode_at4p(b"AT4PX", AT4P_MAX_OUTPUT).is_err());
        let bad_mode = b"AT4PZ\x12\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";
        assert!(decode_at4p(bad_mode, AT4P_MAX_OUTPUT).is_err());
    }

    #[test]
    fn no_double_remap_on_untrusted_ctrl_values() {
        // ctrl[0] = 0 remaps code 3 -> 0x1F; ctrl[1] = 0x1C has 0x1C + 3 = 0x1F.
        // Without `break`, code 0x1F would be double-remapped to 0x1E.
        let ctrl: [u8; 9] = [0, 0x1C, 0x1B, 0x1A, 0x19, 0x18, 0x17, 0x16, 0x15];
        let mut stream = Vec::new();
        stream.extend_from_slice(MAGIC_AT4P);
        stream.push(b'X');
        let comp_len = (AT4P_HEADER_LEN + 2) as u16;
        stream.extend_from_slice(&comp_len.to_le_bytes());
        stream.extend_from_slice(&ctrl);
        stream.extend_from_slice(&2u16.to_le_bytes());
        stream.push(0x00); // flag: control token
        stream.push(0x05); // hi=0 -> code=3 -> remaps once to 0x1F (low nibble 5 => 0x55, 0x55)

        let dec = decode_at4p(&stream, AT4P_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, vec![0x55, 0x55]);
    }

    #[test]
    fn enforces_zero_unpacked_len_on_at4px() {
        // Valid empty AT4PX stream: comp_len == 18, unpacked_len == 0.
        let ctrl: [u8; 9] = [15, 14, 13, 12, 11, 10, 9, 8, 7];
        let mut empty = Vec::new();
        empty.extend_from_slice(MAGIC_AT4P);
        empty.push(b'X');
        empty.extend_from_slice(&(AT4P_HEADER_LEN as u16).to_le_bytes());
        empty.extend_from_slice(&ctrl);
        empty.extend_from_slice(&0u16.to_le_bytes());
        let dec = decode_at4p(&empty, AT4P_MAX_OUTPUT).unwrap();
        assert!(dec.bytes.is_empty());
        assert_eq!(dec.consumed, AT4P_HEADER_LEN);

        // Invalid AT4PX stream claiming unpacked_len == 0 but emitting a literal byte.
        let mut bad = Vec::new();
        bad.extend_from_slice(MAGIC_AT4P);
        bad.push(b'X');
        bad.extend_from_slice(&((AT4P_HEADER_LEN + 2) as u16).to_le_bytes());
        bad.extend_from_slice(&ctrl);
        bad.extend_from_slice(&0u16.to_le_bytes());
        bad.push(0x80); // literal flag
        bad.push(0x42);
        assert!(decode_at4p(&bad, AT4P_MAX_OUTPUT).is_err());
    }
}
