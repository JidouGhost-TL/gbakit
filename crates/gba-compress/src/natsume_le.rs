//! Natsume `"Le"` (`0x4C 0x65`) 2-bit-flag LZ77 compression codec (`compress.natsume-le`).
//!
//! Stream layout:
//! - `+0x00..+0x02`: magic `b"Le"` (`0x4C, 0x65`)
//! - `+0x02..+0x05`: `decomp_size` (`u24 LE`)
//! - `+0x05`: `flags` (`u8`, must be `0x00`)
//! - `+0x06..`: LSB-first 2-bit opcode groups (4 ops per flag byte):
//!   - `0b00`: long match — `u16 LE w`, `disp = (w & 0x0FFF) + 5`, `len = (w >> 12) + 3`
//!   - `0b01`: short match — `u8 b`, `disp = (b & 3) + 1`, `len = (b >> 2) + 2`
//!   - `0b10`: 1-byte literal
//!   - `0b11`: 3-byte literal

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 2-byte Natsume `"Le"` stream magic.
pub const MAGIC_NATSUME_LE: [u8; 2] = *b"Le";

/// Fixed 6-byte Natsume `"Le"` stream header length.
pub const NATSUME_LE_HEADER_LEN: usize = 6;

/// Maximum decoded output size accepted (256 KiB).
pub const NATSUME_LE_MAX_OUTPUT: usize = 256 * 1024;

/// Parsed 6-byte Natsume `"Le"` stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NatsumeLeHeader {
    /// Expected decompressed output size in bytes (`u24 LE`).
    pub decomp_size: u32,
    /// Header flags byte (always `0x00` for standard streams).
    pub flags: u8,
}

/// Summary statistics returned alongside decoded bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NatsumeLeStats {
    /// Parsed 6-byte stream header.
    pub header: NatsumeLeHeader,
    /// Number of `0b00` long-match operations.
    pub long_matches: usize,
    /// Number of `0b01` short-match operations.
    pub short_matches: usize,
    /// Number of `0b10` 1-byte literal operations.
    pub lit1_ops: usize,
    /// Number of `0b11` 3-byte literal operations.
    pub lit3_ops: usize,
    /// Total consumed input bytes (including the 6-byte header).
    pub consumed: usize,
    /// Total decoded output bytes.
    pub decoded_len: usize,
}

/// Parse a 6-byte Natsume `"Le"` header starting at `input[0]`.
pub fn parse_natsume_le_header(input: &[u8]) -> Result<NatsumeLeHeader> {
    if input.len() < NATSUME_LE_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: NATSUME_LE_HEADER_LEN,
            available: input.len(),
        });
    }
    if input[0..2] != MAGIC_NATSUME_LE {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from(u16::from_le_bytes(MAGIC_NATSUME_LE)),
            found: u32::from(u16::from_le_bytes([input[0], input[1]])),
        });
    }
    let flags = input[5];
    if flags != 0 {
        return Err(Error::InvalidField {
            what: "Natsume Le header flags",
            value: u64::from(flags),
        });
    }
    let decomp_size =
        u32::from(input[2]) | (u32::from(input[3]) << 8) | (u32::from(input[4]) << 16);
    if decomp_size == 0 || (decomp_size as usize) > NATSUME_LE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Natsume Le decomp_size",
            value: u64::from(decomp_size),
        });
    }
    Ok(NatsumeLeHeader { decomp_size, flags })
}

/// Fast prefix check for a plausible Natsume `"Le"` header.
#[must_use]
pub fn detect_natsume_le(input: &[u8]) -> bool {
    parse_natsume_le_header(input).is_ok()
}

/// Decompress a headerless Natsume `"Le"` bitstream starting at `payload[0]` for an externally
/// supplied `decomp_size` (used by Natsume's ARM IWRAM decompressor in sprite banks and
/// 2-byte/4-byte headered streams).
pub fn decode_natsume_le_raw_with_stats(
    payload: &[u8],
    decomp_size: usize,
) -> Result<(DecodeOutcome, NatsumeLeStats)> {
    decode_natsume_le_inner(
        payload,
        decomp_size,
        NatsumeLeHeader {
            decomp_size: decomp_size as u32,
            flags: 0,
        },
        false,
    )
}

fn decode_natsume_le_inner(
    payload: &[u8],
    decomp_size: usize,
    header: NatsumeLeHeader,
    strict_trailing_flags: bool,
) -> Result<(DecodeOutcome, NatsumeLeStats)> {
    if decomp_size == 0 || decomp_size > NATSUME_LE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Natsume Le decomp_size",
            value: decomp_size as u64,
        });
    }

    let mut out = Vec::with_capacity(decomp_size.min(65536));
    let mut pos = 0usize;
    let mut long_matches = 0usize;
    let mut short_matches = 0usize;
    let mut lit1_ops = 0usize;
    let mut lit3_ops = 0usize;

    while out.len() < decomp_size {
        if pos >= payload.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let flags = payload[pos];
        pos += 1;

        for slot in 0..4u8 {
            if out.len() == decomp_size {
                if strict_trailing_flags && (flags >> (slot * 2)) != 0 {
                    return Err(Error::InvalidField {
                        what: "Natsume Le trailing flag bits",
                        value: u64::from(flags >> (slot * 2)),
                    });
                }
                break;
            }
            let op = (flags >> (slot * 2)) & 0b11;
            match op {
                0b00 => {
                    if pos + 2 > payload.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 2,
                            available: payload.len().saturating_sub(pos),
                        });
                    }
                    let w = u16::from_le_bytes([payload[pos], payload[pos + 1]]);
                    pos += 2;
                    let disp = usize::from(w & 0x0FFF) + 5;
                    let len = usize::from(w >> 12) + 3;
                    if disp > out.len() {
                        return Err(Error::InvalidField {
                            what: "Natsume Le long-match displacement",
                            value: disp as u64,
                        });
                    }
                    if out.len() + len > decomp_size {
                        return Err(Error::InvalidField {
                            what: "Natsume Le long-match overshoot",
                            value: (out.len() + len) as u64,
                        });
                    }
                    for _ in 0..len {
                        let b = out[out.len() - disp];
                        out.push(b);
                    }
                    long_matches += 1;
                }
                0b01 => {
                    if pos >= payload.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    let b = payload[pos];
                    pos += 1;
                    let disp = usize::from(b & 3) + 1;
                    let len = usize::from(b >> 2) + 2;
                    if disp > out.len() {
                        return Err(Error::InvalidField {
                            what: "Natsume Le short-match displacement",
                            value: disp as u64,
                        });
                    }
                    if out.len() + len > decomp_size {
                        return Err(Error::InvalidField {
                            what: "Natsume Le short-match overshoot",
                            value: (out.len() + len) as u64,
                        });
                    }
                    for _ in 0..len {
                        let byte = out[out.len() - disp];
                        out.push(byte);
                    }
                    short_matches += 1;
                }
                0b10 => {
                    if pos >= payload.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    out.push(payload[pos]);
                    pos += 1;
                    lit1_ops += 1;
                }
                0b11 => {
                    if pos + 3 > payload.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 3,
                            available: payload.len().saturating_sub(pos),
                        });
                    }
                    if out.len() + 3 > decomp_size {
                        return Err(Error::InvalidField {
                            what: "Natsume Le 3-byte literal overshoot",
                            value: (out.len() + 3) as u64,
                        });
                    }
                    out.extend_from_slice(&payload[pos..pos + 3]);
                    pos += 3;
                    lit3_ops += 1;
                }
                _ => unreachable!(),
            }
        }
    }

    let decoded_len = out.len();
    let stats = NatsumeLeStats {
        header,
        long_matches,
        short_matches,
        lit1_ops,
        lit3_ops,
        consumed: pos,
        decoded_len,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: pos,
        },
        stats,
    ))
}

/// Decompress a Natsume `"Le"` stream starting at `input[0]`, returning decoded bytes and stats.
pub fn decode_natsume_le_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, NatsumeLeStats)> {
    let header = parse_natsume_le_header(input)?;
    let cap = max_output.min(NATSUME_LE_MAX_OUTPUT);
    let decomp_size = header.decomp_size as usize;
    if decomp_size > cap {
        return Err(Error::InvalidField {
            what: "Natsume Le decomp_size exceeds max_output",
            value: u64::from(header.decomp_size),
        });
    }
    let (mut outcome, mut stats) =
        decode_natsume_le_inner(&input[NATSUME_LE_HEADER_LEN..], decomp_size, header, true)?;
    outcome.consumed += NATSUME_LE_HEADER_LEN;
    stats.consumed += NATSUME_LE_HEADER_LEN;
    Ok((outcome, stats))
}

/// Decompress a Natsume `"Le"` stream starting at `input[0]`.
pub fn decode_natsume_le(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_natsume_le_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Encode `data` into a Natsume `"Le"` 2-bit-flag LZ77 stream.
pub fn encode_natsume_le(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > NATSUME_LE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Natsume Le encode input length",
            value: data.len() as u64,
        });
    }

    const HASH_BITS: usize = 13;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    const MAX_CHAIN: usize = 48;
    const LONG_MIN_DISP: usize = 5;
    const LONG_MAX_DISP: usize = 4095 + 5;
    const LONG_MAX_LEN: usize = 15 + 3;
    const SHORT_MAX_LEN: usize = 63 + 2;

    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; data.len()];

    let hash3 = |pos: usize| -> usize {
        let v = (usize::from(data[pos]) << 16)
            | (usize::from(data[pos + 1]) << 8)
            | usize::from(data[pos + 2]);
        ((v.wrapping_mul(0x1E35_A7BD)) >> (32 - HASH_BITS)) & (HASH_SIZE - 1)
    };

    let insert_pos = |p: usize, head: &mut [u32], prev: &mut [u32]| {
        if p + 3 <= data.len() {
            let h = hash3(p);
            prev[p] = head[h];
            head[h] = p as u32;
        }
    };

    let find_best_short = |pos: usize| -> (usize, usize) {
        let mut best_len = 0usize;
        let mut best_disp = 0usize;
        let max_d = pos.min(4);
        let limit = SHORT_MAX_LEN.min(data.len() - pos);
        for d in 1..=max_d {
            let mut m = 0usize;
            while m < limit && data[pos - d + m] == data[pos + m] {
                m += 1;
            }
            if m >= 2 && m > best_len {
                best_len = m;
                best_disp = d;
                if best_len == limit {
                    break;
                }
            }
        }
        (best_disp, best_len)
    };

    let find_best_long = |pos: usize, head: &[u32], prev: &[u32]| -> (usize, usize) {
        if pos + 3 > data.len() || pos < LONG_MIN_DISP {
            return (0, 0);
        }
        let mut best_len = 0usize;
        let mut best_disp = 0usize;
        let limit = LONG_MAX_LEN.min(data.len() - pos);
        let mut cand = head[hash3(pos)];
        let mut steps = 0usize;
        while cand != u32::MAX && steps < MAX_CHAIN {
            let c = cand as usize;
            let disp = pos - c;
            if disp > LONG_MAX_DISP {
                break;
            }
            if disp >= LONG_MIN_DISP {
                let mut m = 0usize;
                while m < limit && data[c + m] == data[pos + m] {
                    m += 1;
                }
                if m >= 3 && m > best_len {
                    best_len = m;
                    best_disp = disp;
                    if best_len == limit {
                        break;
                    }
                }
            }
            cand = prev[c];
            steps += 1;
        }
        (best_disp, best_len)
    };

    let mut out = Vec::with_capacity(NATSUME_LE_HEADER_LEN + data.len());
    out.extend_from_slice(&MAGIC_NATSUME_LE);
    let len_u32 = data.len() as u32;
    out.push((len_u32 & 0xFF) as u8);
    out.push(((len_u32 >> 8) & 0xFF) as u8);
    out.push(((len_u32 >> 16) & 0xFF) as u8);
    out.push(0);

    let mut flag_pos = 0usize;
    let mut flag_byte = 0u8;
    let mut slot = 0u8;
    let mut i = 0usize;

    while i < data.len() {
        if slot == 0 {
            flag_pos = out.len();
            out.push(0);
            flag_byte = 0;
        }

        let (s_disp, s_len) = find_best_short(i);
        let (l_disp, l_len) = find_best_long(i, &head, &prev);

        // Compare bytes saved per payload byte:
        // short match costs 1 payload byte (saves s_len - 1), long match costs 2 payload bytes (saves l_len - 2).
        let use_short = s_len >= 2 && (l_len < 3 || s_len + 1 >= l_len);
        let use_long = !use_short && l_len >= 3;

        if use_short {
            flag_byte |= 0b01u8 << (slot * 2);
            let b = (((s_len - 2) as u8) << 2) | ((s_disp - 1) as u8);
            out.push(b);
            for k in 0..s_len {
                insert_pos(i + k, &mut head, &mut prev);
            }
            i += s_len;
        } else if use_long {
            // op 0b00
            let w = (((l_len - 3) as u16) << 12) | ((l_disp - 5) as u16);
            out.extend_from_slice(&w.to_le_bytes());
            for k in 0..l_len {
                insert_pos(i + k, &mut head, &mut prev);
            }
            i += l_len;
        } else {
            // Emit 3-byte literal if >= 3 bytes remain and neither i+1 nor i+2 has a worthwhile match.
            let can_lit3 = i + 3 <= data.len() && {
                let (_, s1) = find_best_short(i + 1);
                let (_, s2) = find_best_short(i + 2);
                s1 < 3 && s2 < 3
            };
            if can_lit3 {
                flag_byte |= 0b11u8 << (slot * 2);
                out.extend_from_slice(&data[i..i + 3]);
                for k in 0..3 {
                    insert_pos(i + k, &mut head, &mut prev);
                }
                i += 3;
            } else {
                flag_byte |= 0b10u8 << (slot * 2);
                out.push(data[i]);
                insert_pos(i, &mut head, &mut prev);
                i += 1;
            }
        }

        slot += 1;
        if slot == 4 {
            out[flag_pos] = flag_byte;
            slot = 0;
        }
    }

    if slot != 0 {
        out[flag_pos] = flag_byte;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_natsume_le() {
        let mut data = Vec::new();
        for i in 0..40u8 {
            data.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, i, i, i, i, 0x10, 0x20, 0x30]);
        }
        data.extend(std::iter::repeat_n(0x55u8, 80));
        data.extend_from_slice(&[1, 2, 3, 4, 5]); // non-multiple-of-3 tail

        let enc = encode_natsume_le(&data).unwrap();
        assert!(enc.len() < data.len());
        let (dec, stats) = decode_natsume_le_with_stats(&enc, NATSUME_LE_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, data);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.decoded_len, data.len());
        assert!(stats.long_matches + stats.short_matches > 0);
    }

    #[test]
    fn rejects_malformed_and_overshoot_inputs() {
        assert!(decode_natsume_le(&[], 1024).is_err());
        assert!(decode_natsume_le(b"LX\x10\x00\x00\x00", 1024).is_err());
        assert!(decode_natsume_le(b"Le\x10\x00\x00\x01", 1024).is_err());
        assert!(decode_natsume_le(b"Le\x00\x00\x00\x00", 1024).is_err());
        // 3-byte literal overshooting 2-byte output
        assert!(decode_natsume_le(b"Le\x02\x00\x00\x00\x03ABC", 1024).is_err());
        // Non-zero trailing unused flag bits after 1-byte literal completes 1-byte output
        assert!(decode_natsume_le(b"Le\x01\x00\x00\x00\x0A\x41", 1024).is_err());
        // Short match before any output
        assert!(decode_natsume_le(b"Le\x04\x00\x00\x00\x01\x00", 1024).is_err());
        assert!(encode_natsume_le(&[]).is_err());
    }
}
