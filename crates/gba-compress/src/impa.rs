//! `IMPA` bitstream LZSS codec (`compress.impa`).
//!
//! Clean-room implementation verified against `FUN_0800d8f0` in
//! *Nancy Drew - Message in a Haunted Mansion* (`ANDE`, `375 / 375` streams
//! decoded with `0` failures).
//!
//! ## Framing
//! - `+0x00..+0x04`: ASCII magic `b"IMPA"`
//! - `+0x04..+0x09`: 5-byte stream metadata header
//! - `+0x09..`: MSB-first sentinel-bit LZSS bitstream initialized with `bb = 0xC0`
//!   (first emitted bit is `1`, so the first payload byte is always a literal) and
//!   terminated by the `u15 == 4, bit == 1, ext == 0x00` end-of-stream marker.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte ASCII magic for `IMPA` compressed streams.
pub const MAGIC_IMPA: &[u8; 4] = b"IMPA";
/// Fixed header length before the `IMPA` bitstream (`magic[4] + meta[5]`).
pub const IMPA_HEADER_LEN: usize = 9;
/// Default maximum decompressed output size (2 MiB).
pub const IMPA_MAX_OUTPUT: usize = 2 * 1024 * 1024;

struct ImpaBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bb: u16,
}

impl<'a> ImpaBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bb: 0xC0,
        }
    }

    fn read_byte(&mut self) -> Result<u8> {
        let Some(&b) = self.data.get(self.pos) else {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 1,
                available: 0,
            });
        };
        self.pos += 1;
        Ok(b)
    }

    fn read_bit(&mut self) -> Result<u8> {
        let mut v = self.bb << 1;
        if (v & 0xFF) == 0 {
            let b = self.read_byte()?;
            v = (u16::from(b) << 1) | 1;
        }
        self.bb = v & 0xFF;
        Ok(((v >> 8) & 1) as u8)
    }
}

/// Decode a raw `IMPA` bitstream (starting at `+0x09` past the 9-byte header).
pub fn decode_impa_raw(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let mut br = ImpaBitReader::new(input);
    let mut out = Vec::new();
    let mut match_len: u16 = 0;
    let mut disp_u16: u16 = 0;

    loop {
        // Literal run: bit == 1 -> copy raw byte
        while br.read_bit()? == 1 {
            let lit = br.read_byte()?;
            if out.len() >= max_output {
                return Err(Error::ResourceLimit {
                    resource: "impa_output_bytes",
                    requested: (out.len() + 1) as u64,
                    limit: max_output as u64,
                });
            }
            out.push(lit);
        }

        // Prefix 2-bit length accumulator
        let mut u15: u8 = 1;
        let mut u9: u8;
        loop {
            let b1 = br.read_bit()?;
            let b2 = br.read_bit()?;
            u9 = (b1 << 1) | b2;
            u15 = u15.wrapping_add(u9);
            if !(u9 == 3 && u15 != 0x10) {
                break;
            }
        }

        let mut lr: u8 = u15;
        let mut u16_cnt: u8 = if u9 < 3 { u15.wrapping_sub(u9) } else { u15 };
        let mut state: u8 = 0;

        if u15 == 4 {
            let b = br.read_bit()?;
            lr = 0x10 | (u15 & 0x10);
            if b == 0 {
                state = 1;
            } else {
                let bv = br.read_byte()?;
                lr = bv;
                if bv < 0x10 {
                    if bv == 0 {
                        return Ok(DecodeOutcome {
                            bytes: out,
                            consumed: br.pos,
                        });
                    }
                    match_len = u16::from(bv) << 8;
                    state = 2;
                    lr = br.read_byte()?;
                }
            }
        } else if u15 > 3 {
            lr = lr.wrapping_sub(1);
        }

        let tag: u8 = if state == 0 {
            state = 2;
            if lr == 2 {
                2
            } else if lr < 2 {
                1
            } else {
                0
            }
        } else {
            0
        };

        if state == 2 {
            match_len = (match_len & 0xFF00) | u16::from(lr);
            disp_u16 |= 0xFF00;
            if tag == 1 {
                lr = (lr & 0x3F) | 0x3F;
                state = 1;
            } else {
                if tag != 2 && br.read_bit()? == 0 {
                    lr = (lr & 0x7F) | 0x7F;
                    state = 1;
                    u16_cnt = 2;
                }
                if state == 2 {
                    state = 3;
                }
            }
        }

        if state == 1 {
            let next_cnt = u16_cnt.wrapping_sub(1);
            let mut acc = u16::from(lr);
            loop {
                let b = u16::from(br.read_bit()?);
                acc = acc.wrapping_mul(2).wrapping_add(b);
                if (acc >> 8) != 0 {
                    break;
                }
            }
            lr = (acc & 0xFF) as u8;
            u16_cnt = next_cnt;
            state = if u16_cnt == 0 { 4 } else { 5 };
        }

        if state == 5 {
            if u16_cnt == 1 {
                let mut cnt_byte = lr;
                let mut lr_val = cnt_byte | 0xFF;
                while cnt_byte != 0 {
                    let b = br.read_bit()?;
                    cnt_byte = cnt_byte.wrapping_add(1);
                    lr_val = lr_val
                        .wrapping_mul(2)
                        .wrapping_add(b)
                        .wrapping_sub(1);
                }
                if lr_val == 0xE1 {
                    lr_val = br.read_byte()?;
                }
                disp_u16 = u16::from(lr_val) << 8;
                state = 3;
            } else {
                state = 6;
            }
        }

        if state == 3 {
            lr = br.read_byte()?;
            state = 4;
        }

        if state == 4 {
            disp_u16 = (disp_u16 & 0xFF00) | u16::from(lr);
            let disp_signed = disp_u16 as i16;
            if disp_signed >= 0 {
                return Err(Error::Malformed(
                    "IMPA back-reference displacement must be negative".into(),
                ));
            }
            let dist = usize::from(disp_signed.unsigned_abs());
            let cnt = usize::from(match_len);
            if dist > out.len() {
                return Err(Error::Malformed(
                    "IMPA back-reference distance exceeds output".into(),
                ));
            }
            if out.len() + cnt > max_output {
                return Err(Error::ResourceLimit {
                    resource: "impa_output_bytes",
                    requested: (out.len() + cnt) as u64,
                    limit: max_output as u64,
                });
            }
            for _ in 0..cnt {
                let byte = out[out.len() - dist];
                out.push(byte);
            }
            match_len = 0;
        }

        if state == 6 {
            let cnt = usize::from(lr.wrapping_add(6).wrapping_mul(2));
            if br.pos + cnt > input.len() {
                return Err(Error::Truncated {
                    offset: br.pos,
                    needed: cnt,
                    available: input.len().saturating_sub(br.pos),
                });
            }
            if out.len() + cnt > max_output {
                return Err(Error::ResourceLimit {
                    resource: "impa_output_bytes",
                    requested: (out.len() + cnt) as u64,
                    limit: max_output as u64,
                });
            }
            out.extend_from_slice(&input[br.pos..br.pos + cnt]);
            br.pos += cnt;
        }
    }
}

/// Decode a framed `"IMPA"` stream (`b"IMPA"` + 5-byte metadata + bitstream).
pub fn decode_impa(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < IMPA_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: IMPA_HEADER_LEN,
            available: input.len(),
        });
    }
    if &input[..4] != MAGIC_IMPA {
        return Err(Error::Malformed("missing IMPA magic".into()));
    }
    let mut outcome = decode_impa_raw(&input[IMPA_HEADER_LEN..], max_output)?;
    outcome.consumed += IMPA_HEADER_LEN;
    Ok(outcome)
}

/// Encode `plain` into a valid `"IMPA"` stream (literal-stream encoding with exact EOF marker).
pub fn encode_impa(plain: &[u8]) -> Result<Vec<u8>> {
    if plain.is_empty() {
        return Err(Error::Malformed(
            "IMPA requires at least 1 input byte".into(),
        ));
    }
    let mut out = Vec::with_capacity(IMPA_HEADER_LEN + plain.len() + (plain.len() / 8) + 8);
    out.extend_from_slice(MAGIC_IMPA);
    out.extend_from_slice(&[0u8; 5]);

    // First byte is always consumed by the initial `bb = 0xC0` literal bit `1`.
    out.push(plain[0]);

    // Queue of control bits (MSB-first, packed 8 per flag byte interleaved with payload bytes).
    // Each literal byte after plain[0] needs a `1` bit, followed by the EOF sequence:
    // bit `0` (enter match), 2-bit `11` (u15 = 4), bit `1` (extended), then literal byte `0x00`.
    let mut flag_idx = 0usize;
    let mut bits_used = 8u8;
    let push_bit = |out: &mut Vec<u8>, flag_idx: &mut usize, bits_used: &mut u8, bit: u8| {
        if *bits_used == 8 {
            *flag_idx = out.len();
            out.push(0);
            *bits_used = 0;
        }
        if bit != 0 {
            out[*flag_idx] |= 1u8 << (7 - *bits_used);
        }
        *bits_used += 1;
    };

    for &b in &plain[1..] {
        push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
        out.push(b);
    }

    // Emit EOF: bit 0 (enter match), 2-bit 3 (1, 1 -> u15 = 4), 2-bit 0 (0, 0 -> break with u15 = 4),
    // bit 1 (extended), byte 0x00 (EOF).
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 0);
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 0);
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 0);
    push_bit(&mut out, &mut flag_idx, &mut bits_used, 1);
    out.push(0x00);

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_impa_stream() {
        let plain = b"NANCY_DREW_IMPA_CODEC_ROUNDTRIP_TEST_0123456789ABCDEF";
        let enc = encode_impa(plain).expect("encode IMPA");
        assert_eq!(&enc[..4], MAGIC_IMPA);
        let dec = decode_impa(&enc, IMPA_MAX_OUTPUT).expect("decode IMPA");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rejects_invalid_magic_and_truncated_impa() {
        assert!(decode_impa(b"NOPE123456789", 1024).is_err());
        assert!(decode_impa(b"IMPA\x00\x00\x00\x00\x00", 1024).is_err());
    }
}
