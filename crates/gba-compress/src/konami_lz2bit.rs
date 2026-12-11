//! Konami KCE 2-bit-tag LZ compression codec.
//!
//! Each compressed stream decodes to an exact target length `out_len` (in retail
//! archives always a multiple of `0x800` or `0x1000`), optionally preceded by a
//! 1-byte per-chunk header flag (`v2_hdr` ARM IWRAM variant).
//!
//! Command byte layout (`tag = cmd >> 6`):
//! - `0b00` (`00xxxxxx`): literal run of `(cmd & 0x3F) + 1` (`1..=64`) bytes.
//! - `0b01` (`01xxxxxx DDDDDDDD`): 2-byte back-reference of `(cmd & 0x3F) + 2`
//!   (`2..=65`) bytes from distance `(*src++) + 1` (`1..=256`).
//! - `0b10` (`10xxxxxx`): 1-byte short 2-byte back-reference from distance
//!   `(cmd & 0x3F) + 1` (`1..=64`).
//! - `0b11` (`11xxxxxx`): 1-byte short 1-byte back-reference from distance
//!   `(cmd & 0x3F) + 1` (`1..=64`).
//!
//! Valid streams terminate with `remaining == 0` and never issue a
//! back-reference with `distance > decoded_so_far`.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum decoded output size accepted for a single Konami 2-bit-tag LZ stream (256 KiB).
pub const KONAMI_LZ2BIT_MAX_OUTPUT: usize = 256 * 1024;

/// Upper bound on initial output vector pre-allocation (64 KiB).
const PREALLOC_CAP: usize = 64 * 1024;

/// Compiled Thumb decompressor core signature in the first 2 MiB of ROM
/// (`movs r0, #0x3f; mov ip, r0; ldrb r0, [r5]; adds r5, #1; asrs r1, r0, #6`).
pub const KONAMI_LZ2BIT_THUMB_SIG: [u8; 10] = [
    0x3F, 0x20, 0x84, 0x46, 0x28, 0x78, 0x01, 0x35, 0x81, 0x11,
];

/// Compiled ARM IWRAM decompressor core signature in the first 2 MiB of ROM
/// (`and r4, r0, #0x3f; add r4, r4, #1`).
pub const KONAMI_LZ2BIT_ARM_SIG: [u8; 8] = [0x3F, 0x40, 0x00, 0xE2, 0x01, 0x40, 0x84, 0xE2];

/// Decompress one Konami KCE 2-bit-tag LZ stream of exact `out_len` bytes starting at `input[0]`.
///
/// When `has_hdr` is `true`, consumes 1 leading chunk header flag byte before the command stream.
pub fn decode_konami_lz2bit(
    input: &[u8],
    out_len: usize,
    has_hdr: bool,
) -> Result<DecodeOutcome> {
    if out_len == 0 || out_len > KONAMI_LZ2BIT_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Konami LZ2bit out_len",
            value: out_len as u64,
        });
    }

    let mut pos = 0usize;
    if has_hdr {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        pos += 1;
    }

    let mut out = Vec::with_capacity(out_len.min(PREALLOC_CAP));
    let mut rem = out_len;

    while rem > 0 {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let cmd = input[pos];
        pos += 1;
        let tag = cmd >> 6;
        match tag {
            0 => {
                let cnt = usize::from(cmd & 0x3F) + 1;
                if cnt > rem {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit literal overrun",
                        value: cnt as u64,
                    });
                }
                let end = pos.checked_add(cnt).ok_or(Error::InvalidField {
                    what: "Konami LZ2bit literal offset overflow",
                    value: pos as u64,
                })?;
                if end > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: cnt,
                        available: input.len().saturating_sub(pos),
                    });
                }
                out.extend_from_slice(&input[pos..end]);
                pos = end;
                rem -= cnt;
            }
            1 => {
                let cnt = usize::from(cmd & 0x3F) + 2;
                if cnt > rem {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit backref overrun",
                        value: cnt as u64,
                    });
                }
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let dist = usize::from(input[pos]) + 1;
                pos += 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit backref distance",
                        value: dist as u64,
                    });
                }
                for _ in 0..cnt {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                rem -= cnt;
            }
            2 => {
                if rem < 2 {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit short2 backref overrun",
                        value: 2,
                    });
                }
                let dist = usize::from(cmd & 0x3F) + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit short2 backref distance",
                        value: dist as u64,
                    });
                }
                let b0 = out[out.len() - dist];
                out.push(b0);
                let b1 = out[out.len() - dist];
                out.push(b1);
                rem -= 2;
            }
            _ => {
                let dist = usize::from(cmd & 0x3F) + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit short1 backref distance",
                        value: dist as u64,
                    });
                }
                let b = out[out.len() - dist];
                out.push(b);
                rem -= 1;
            }
        }
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Fast zero-allocation validation of a Konami KCE 2-bit-tag LZ stream.
///
/// Performs the exact same bounds, distance, and termination checks as
/// [`decode_konami_lz2bit`] and returns the exact consumed byte count.
pub fn validate_konami_lz2bit(input: &[u8], out_len: usize, has_hdr: bool) -> Result<usize> {
    if out_len == 0 || out_len > KONAMI_LZ2BIT_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Konami LZ2bit out_len",
            value: out_len as u64,
        });
    }

    let mut pos = 0usize;
    if has_hdr {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        pos += 1;
    }

    let mut out_cur = 0usize;
    let mut rem = out_len;

    while rem > 0 {
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let cmd = input[pos];
        pos += 1;
        let tag = cmd >> 6;
        match tag {
            0 => {
                let cnt = usize::from(cmd & 0x3F) + 1;
                if cnt > rem {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit literal overrun",
                        value: cnt as u64,
                    });
                }
                let end = pos.checked_add(cnt).ok_or(Error::InvalidField {
                    what: "Konami LZ2bit literal offset overflow",
                    value: pos as u64,
                })?;
                if end > input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: cnt,
                        available: input.len().saturating_sub(pos),
                    });
                }
                pos = end;
                out_cur += cnt;
                rem -= cnt;
            }
            1 => {
                let cnt = usize::from(cmd & 0x3F) + 2;
                if cnt > rem {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit backref overrun",
                        value: cnt as u64,
                    });
                }
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let dist = usize::from(input[pos]) + 1;
                pos += 1;
                if dist > out_cur {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit backref distance",
                        value: dist as u64,
                    });
                }
                out_cur += cnt;
                rem -= cnt;
            }
            2 => {
                if rem < 2 {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit short2 backref overrun",
                        value: 2,
                    });
                }
                let dist = usize::from(cmd & 0x3F) + 1;
                if dist > out_cur {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit short2 backref distance",
                        value: dist as u64,
                    });
                }
                out_cur += 2;
                rem -= 2;
            }
            _ => {
                let dist = usize::from(cmd & 0x3F) + 1;
                if dist > out_cur {
                    return Err(Error::InvalidField {
                        what: "Konami LZ2bit short1 backref distance",
                        value: dist as u64,
                    });
                }
                out_cur += 1;
                rem -= 1;
            }
        }
    }

    Ok(pos)
}

/// Compress a byte slice using the Konami KCE 2-bit-tag LZ codec.
///
/// When `hdr_flag` is `Some(flag)`, prepends the 1-byte chunk header flag (`v2_hdr` variant).
pub fn encode_konami_lz2bit(data: &[u8], hdr_flag: Option<u8>) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > KONAMI_LZ2BIT_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Konami LZ2bit encode input length",
            value: data.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    if let Some(flag) = hdr_flag {
        out.push(flag);
    }

    let mut pos = 0usize;
    let mut lit_buf: Vec<u8> = Vec::with_capacity(64);

    let flush_literals = |lit_buf: &mut Vec<u8>, out: &mut Vec<u8>| {
        if !lit_buf.is_empty() {
            debug_assert!(lit_buf.len() <= 64);
            out.push((lit_buf.len() - 1) as u8);
            out.extend_from_slice(lit_buf);
            lit_buf.clear();
        }
    };

    while pos < data.len() {
        let max_dist = pos.min(256);
        let max_len = (data.len() - pos).min(65);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        for dist in 1..=max_dist {
            let mut mlen = 0usize;
            while mlen < max_len && data[pos - dist + mlen] == data[pos + mlen] {
                mlen += 1;
            }
            if mlen > best_len || (mlen == best_len && mlen > 0 && dist < best_dist) {
                best_len = mlen;
                best_dist = dist;
                if best_len == max_len {
                    break;
                }
            }
        }

        if best_len >= 3 {
            flush_literals(&mut lit_buf, &mut out);
            out.push(0x40 | ((best_len - 2) as u8));
            out.push((best_dist - 1) as u8);
            pos += best_len;
        } else if best_len == 2 && best_dist <= 64 {
            flush_literals(&mut lit_buf, &mut out);
            out.push(0x80 | ((best_dist - 1) as u8));
            pos += 2;
        } else if best_len == 1 && best_dist <= 64 && lit_buf.is_empty() {
            out.push(0xC0 | ((best_dist - 1) as u8));
            pos += 1;
        } else {
            lit_buf.push(data[pos]);
            pos += 1;
            if lit_buf.len() == 64 {
                flush_literals(&mut lit_buf, &mut out);
            }
        }
    }

    flush_literals(&mut lit_buf, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_four_opcodes_and_overlap_copies() {
        // Construct a stream exercising all 4 tags:
        // 1. Tag 0 (literal run of 4 bytes: A, B, C, D) -> cmd = 0x03
        // 2. Tag 3 (short1 backref dist=4 -> 'A') -> cmd = 0xC3
        // 3. Tag 2 (short2 backref dist=1 -> 'A', 'A' overlap!) -> cmd = 0x80
        // 4. Tag 1 (long backref len=5, dist=3 -> copies 'A','A','A','A','A') -> cmd = 0x43, dist = 0x02
        let stream = [0x03, b'A', b'B', b'C', b'D', 0xC3, 0x80, 0x43, 0x02];
        let expected = b"ABCDAAAAAAAA";

        let dec = decode_konami_lz2bit(&stream, expected.len(), false).unwrap();
        assert_eq!(dec.bytes, expected);
        assert_eq!(dec.consumed, stream.len());

        let consumed = validate_konami_lz2bit(&stream, expected.len(), false).unwrap();
        assert_eq!(consumed, stream.len());
    }

    #[test]
    fn roundtrips_with_and_without_chunk_header() {
        let mut payload = Vec::with_capacity(0x800);
        for i in 0..0x800 {
            payload.push(if i % 19 < 12 {
                (i % 4) as u8
            } else {
                ((i * 37) & 0xFF) as u8
            });
        }

        let enc_nohdr = encode_konami_lz2bit(&payload, None).unwrap();
        assert!(enc_nohdr.len() < payload.len());
        let dec_nohdr = decode_konami_lz2bit(&enc_nohdr, payload.len(), false).unwrap();
        assert_eq!(dec_nohdr.bytes, payload);
        assert_eq!(dec_nohdr.consumed, enc_nohdr.len());

        let enc_hdr = encode_konami_lz2bit(&payload, Some(0x01)).unwrap();
        assert_eq!(enc_hdr[0], 0x01);
        let dec_hdr = decode_konami_lz2bit(&enc_hdr, payload.len(), true).unwrap();
        assert_eq!(dec_hdr.bytes, payload);
        assert_eq!(dec_hdr.consumed, enc_hdr.len());
    }

    #[test]
    fn rejects_malformed_and_truncated_streams() {
        // Empty / zero out_len
        assert!(decode_konami_lz2bit(&[0x00, 0xAA], 0, false).is_err());
        assert!(decode_konami_lz2bit(&[], 1, false).is_err());
        assert!(decode_konami_lz2bit(&[], 1, true).is_err());

        // Literal overrun past out_len
        assert!(decode_konami_lz2bit(&[0x03, 1, 2, 3, 4], 3, false).is_err());
        assert!(validate_konami_lz2bit(&[0x03, 1, 2, 3, 4], 3, false).is_err());

        // Truncated literal payload
        assert!(decode_konami_lz2bit(&[0x03, 1, 2], 4, false).is_err());

        // Backref distance exceeds decoded length
        assert!(decode_konami_lz2bit(&[0xC0], 1, false).is_err());
        assert!(decode_konami_lz2bit(&[0x00, 0xAA, 0x81], 3, false).is_err());
        assert!(decode_konami_lz2bit(&[0x00, 0xAA, 0x40, 0x01], 3, false).is_err());

        // Truncated tag 1 distance byte
        assert!(decode_konami_lz2bit(&[0x00, 0xAA, 0x40], 3, false).is_err());

        // Short2 overrun when only 1 byte remaining
        assert!(decode_konami_lz2bit(&[0x00, 0xAA, 0x80], 2, false).is_err());
        assert!(validate_konami_lz2bit(&[0x00, 0xAA, 0x80], 2, false).is_err());
    }
}
