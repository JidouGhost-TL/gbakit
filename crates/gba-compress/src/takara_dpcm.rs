//! Takara / Winkysoft 4-Mode Bitstream DPCM/RLE Voice Codec (`compress.takara-dpcm`).
//!
//! Verified via clean-room disassembly of *Inuyasha: Naraku no Wana!* (`AIYJ`, `FUN_080110e6`
//! loader + `FUN_080113c0` decoder), where `124` compressed voice clips (`0x558EDC..0x6F8430`,
//! `~1.62 MiB` compressed -> `~2.24 MiB` 8-bit PCM) are indexed by a 6-byte entry table.
//!
//! ## Stream Format
//! - Header: 4-byte `u32_le` nominal PCM sample count (`uncomp_hint`).
//! - Bitstream: MSB-first (`mask` starts at `0x80`, shifts right `>> 1`, wraps `1 -> 0x80`; loads a
//!   new flag byte from `src++` whenever `mask == 0x80`). Raw literal bytes read directly from
//!   `src++` without resetting the current bit-buffer byte or mask.
//! - Divided into 128-sample blocks (`rem = 128`). Each block begins with a 2-bit `mode` (`0..=3`):
//!   - `b0 == 0`: raw 8-bit sample from `src++` (`last = b`), emits 1 sample.
//!   - `mode == 0` (`b0 == 1`):
//!     - `b1 == 0`: RLE repeat `last` for `read_bits(4) + 1` (`1..=16`) samples.
//!     - `b1 == 1`: `cnt = read_bits(5) + 4` (`4..=35`). If `cnt == 35` (`0x23`), **end-of-stream**;
//!       else emit `cnt` samples with 7-bit signed deltas (`read_bits(7)` sign-extended).
//!   - `mode in 1..=3` (`dbits = 7 - mode` -> 6, 5, 4; `rbias = 5 - mode` -> 4, 3, 2;
//!     `eos = 0x14 - mode` -> 19, 18, 17):
//!     - `b1 == 0`: emit 1 sample with `dbits`-bit signed delta.
//!     - `b1 == 1, b2 == 0`: emit `read_bits(3) + 7` (`7..=14`) raw bytes from `src++`.
//!     - `b1 == 1, b2 == 1`: `cnt = read_bits(4) + rbias`. If `cnt == eos`, **end-of-stream**;
//!       else emit `cnt` samples with `dbits`-bit signed deltas.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed PCM output accepted by [`decode_takara_dpcm`] (`256 KiB`).
pub const TAKARA_DPCM_MAX_OUTPUT: usize = 256 * 1024;

#[inline]
fn sign_extend(val: u32, bits: u8) -> i32 {
    let sign = 1u32 << (bits - 1);
    if (val & sign) != 0 {
        (val | !((1u32 << bits) - 1)) as i32
    } else {
        val as i32
    }
}

/// Decode a Takara / Winkysoft 4-mode bitstream DPCM/RLE voice stream from `input`.
///
/// Requires the decoded sample count `out.len()` to match the 4-byte `u32_le` header within
/// `0..=3` trailing 4-byte block-alignment samples (`hdr <= out.len() <= hdr + 3`).
pub fn decode_takara_dpcm(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 7 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 7,
            available: input.len(),
        });
    }
    let uncomp_hdr = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let limit = max_output.min(TAKARA_DPCM_MAX_OUTPUT);
    if uncomp_hdr == 0 || uncomp_hdr > limit {
        return Err(Error::InvalidField {
            what: "takara_dpcm_header",
            value: uncomp_hdr as u64,
        });
    }

    let mut pos = 4usize;
    let mut mask: u8 = 0x80;
    let mut cur_byte: u8 = 0;

    let read_bit = |pos: &mut usize, mask: &mut u8, cur_byte: &mut u8| -> Result<u32> {
        if *mask == 0x80 {
            if *pos >= input.len() {
                return Err(Error::Truncated {
                    offset: *pos,
                    needed: 1,
                    available: 0,
                });
            }
            *cur_byte = input[*pos];
            *pos += 1;
        }
        let bit = if (*cur_byte & *mask) != 0 { 1u32 } else { 0u32 };
        *mask = if *mask == 1 { 0x80 } else { *mask >> 1 };
        Ok(bit)
    };

    let read_bits = |n: u8, pos: &mut usize, mask: &mut u8, cur_byte: &mut u8| -> Result<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | read_bit(pos, mask, cur_byte)?;
        }
        Ok(v)
    };

    let mut last: u8 = 0;
    let mut out = Vec::with_capacity(uncomp_hdr.saturating_add(4));
    let mut running = true;

    while running {
        let mode = read_bits(2, &mut pos, &mut mask, &mut cur_byte)? as u8;
        let mut rem: i32 = 0x80;
        while rem > 0 && running {
            let b0 = read_bit(&mut pos, &mut mask, &mut cur_byte)?;
            if b0 == 0 {
                if pos >= input.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                last = input[pos];
                pos += 1;
                out.push(last);
                rem -= 1;
            } else if mode == 0 {
                let b1 = read_bit(&mut pos, &mut mask, &mut cur_byte)?;
                if b1 == 0 {
                    let cnt = (read_bits(4, &mut pos, &mut mask, &mut cur_byte)? + 1) as usize;
                    if out.len() + cnt > limit {
                        return Err(Error::ResourceLimit {
                            resource: "takara_dpcm_output",
                            limit: limit as u64,
                            requested: (out.len() + cnt) as u64,
                        });
                    }
                    out.resize(out.len() + cnt, last);
                    rem -= cnt as i32;
                } else {
                    let cnt = (read_bits(5, &mut pos, &mut mask, &mut cur_byte)? + 4) as usize;
                    if cnt == 0x23 {
                        running = false;
                    } else {
                        if out.len() + cnt > limit {
                            return Err(Error::ResourceLimit {
                                resource: "takara_dpcm_output",
                                limit: limit as u64,
                                requested: (out.len() + cnt) as u64,
                            });
                        }
                        for _ in 0..cnt {
                            let dv = read_bits(7, &mut pos, &mut mask, &mut cur_byte)?;
                            last = (last as i8).wrapping_add(sign_extend(dv, 7) as i8) as u8;
                            out.push(last);
                            rem -= 1;
                        }
                    }
                }
            } else {
                let dbits = 7 - mode;
                let rbias = (5 - mode) as usize;
                let eos = (0x14 - mode) as usize;
                let b1 = read_bit(&mut pos, &mut mask, &mut cur_byte)?;
                if b1 == 0 {
                    let dv = read_bits(dbits, &mut pos, &mut mask, &mut cur_byte)?;
                    last = (last as i8).wrapping_add(sign_extend(dv, dbits) as i8) as u8;
                    out.push(last);
                    rem -= 1;
                } else {
                    let b2 = read_bit(&mut pos, &mut mask, &mut cur_byte)?;
                    if b2 == 0 {
                        let cnt = (read_bits(3, &mut pos, &mut mask, &mut cur_byte)? + 7) as usize;
                        if pos + cnt > input.len() {
                            return Err(Error::Truncated {
                                offset: pos,
                                needed: cnt,
                                available: input.len() - pos,
                            });
                        }
                        if out.len() + cnt > limit {
                            return Err(Error::ResourceLimit {
                                resource: "takara_dpcm_output",
                                limit: limit as u64,
                                requested: (out.len() + cnt) as u64,
                            });
                        }
                        for _ in 0..cnt {
                            last = input[pos];
                            pos += 1;
                            out.push(last);
                        }
                        rem -= cnt as i32;
                    } else {
                        let cnt =
                            (read_bits(4, &mut pos, &mut mask, &mut cur_byte)? as usize) + rbias;
                        if cnt == eos {
                            running = false;
                        } else {
                            if out.len() + cnt > limit {
                                return Err(Error::ResourceLimit {
                                    resource: "takara_dpcm_output",
                                    limit: limit as u64,
                                    requested: (out.len() + cnt) as u64,
                                });
                            }
                            for _ in 0..cnt {
                                let dv = read_bits(dbits, &mut pos, &mut mask, &mut cur_byte)?;
                                last = (last as i8).wrapping_add(sign_extend(dv, dbits) as i8) as u8;
                                out.push(last);
                                rem -= 1;
                            }
                        }
                    }
                }
            }
            if out.len() > limit {
                return Err(Error::ResourceLimit {
                    resource: "takara_dpcm_output",
                    limit: limit as u64,
                    requested: out.len() as u64,
                });
            }
        }
    }

    if out.len() < uncomp_hdr || out.len() > uncomp_hdr + 3 {
        return Err(Error::InvalidField {
            what: "takara_dpcm_len_mismatch",
            value: out.len() as u64,
        });
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Encode raw 8-bit PCM audio into a Takara / Winkysoft 4-mode bitstream DPCM/RLE stream.
///
/// Uses mode 0 (raw bytes + RLE runs) with an explicit `0x23` end-of-stream sentinel.
pub fn encode_takara_dpcm(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || raw.len() > TAKARA_DPCM_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "takara_dpcm_encode_len",
            value: raw.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(raw.len() + (raw.len() / 4) + 16);
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());

    let mut flag_slot: Option<usize> = None;
    let mut mask: u8 = 0x80;

    let push_bit = |bit: u8, out: &mut Vec<u8>, flag_slot: &mut Option<usize>, mask: &mut u8| {
        if *mask == 0x80 {
            *flag_slot = Some(out.len());
            out.push(0);
        }
        if bit != 0 {
            if let Some(idx) = *flag_slot {
                out[idx] |= *mask;
            }
        }
        *mask = if *mask == 1 { 0x80 } else { *mask >> 1 };
    };

    let push_bits = |val: u32,
                     n: u8,
                     out: &mut Vec<u8>,
                     flag_slot: &mut Option<usize>,
                     mask: &mut u8| {
        for shift in (0..n).rev() {
            push_bit(((val >> shift) & 1) as u8, out, flag_slot, mask);
        }
    };

    let mut i = 0usize;
    let mut last: u8 = 0;

    while i < raw.len() {
        // Start a new 128-sample block in mode 0.
        push_bits(0, 2, &mut out, &mut flag_slot, &mut mask);
        let mut rem: usize = 0x80;
        while rem > 0 && i < raw.len() {
            // Check if RLE repeat of `last` is profitable (>= 2 matching bytes).
            let mut rep = 0usize;
            while i + rep < raw.len() && rep < 16 && rep < rem && raw[i + rep] == last {
                rep += 1;
            }
            if rep >= 2 {
                push_bits(0b10, 2, &mut out, &mut flag_slot, &mut mask);
                push_bits((rep - 1) as u32, 4, &mut out, &mut flag_slot, &mut mask);
                i += rep;
                rem -= rep;
            } else {
                push_bit(0, &mut out, &mut flag_slot, &mut mask);
                last = raw[i];
                out.push(last);
                i += 1;
                rem -= 1;
            }
        }
        if i == raw.len() {
            if rem == 0 {
                // Start a fresh mode 0 block solely for the EOS token.
                push_bits(0, 2, &mut out, &mut flag_slot, &mut mask);
            }
            // Mode 0 EOS: b0=1, b1=1, read_bits(5)=31 (31 + 4 = 35 = 0x23).
            push_bits(0b11, 2, &mut out, &mut flag_slot, &mut mask);
            push_bits(31, 5, &mut out, &mut flag_slot, &mut mask);
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_takara_dpcm() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&[0x80u8; 40]);
        for i in 0..300usize {
            raw.push(((i * 3) & 0xFF) as u8);
        }
        raw.extend_from_slice(&[0x00u8; 25]);
        let enc = encode_takara_dpcm(&raw).unwrap();
        let dec = decode_takara_dpcm(&enc, TAKARA_DPCM_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn roundtrip_takara_dpcm_single_byte() {
        let raw = [0x42u8];
        let enc = encode_takara_dpcm(&raw).expect("encode 1 byte");
        let dec = decode_takara_dpcm(&enc, TAKARA_DPCM_MAX_OUTPUT).expect("decode 1 byte");
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
    }
}
