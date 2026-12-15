//! Tonkin House Variable-Width MSB-Bitstream LZ77 Codec (`compress.tonkinhouse-lz`).
//!
//! Verified via clean-room disassembly of *Hime Kishi Monogatari: Princess Blue* (`A3HJ`,
//! `FUN_080081b0` decoder, `FUN_080078b4` u32-header loader, `FUN_08007828` u16-header loader),
//! where `635` compressed graphics/data streams (`~911 KiB` compressed) are decoded by this codec.
//!
//! ## Stream Format
//! - Header: `u32_le` uncompressed size (or `u16_le` `< 0x8000` in the compact variant).
//! - Bitstream: **MSB-first** (`bit 7` down to `bit 0` of each byte):
//!   - `1`: read 8 bits (MSB-first) -> emit 1 literal byte.
//!   - `00`: read 5 bits `d5` -> copy 1 byte from `out[len - (d5 + 1)]`.
//!   - `01`: read 2-bit `tag`:
//!     - `tag < 3`: `len = tag + 2` (`2..=4`), `dist = read(8) + 1` (`1..=256`).
//!     - `tag == 3`: read 4-bit `l4`:
//!       - `l4 != 15`: `len = l4 + 5` (`5..=19`), `dist = read(9) + 1` (`1..=512`).
//!       - `l4 == 15`: read 8-bit `l8`:
//!         - `l8 != 255`: `len = l8 + 20` (`20..=274`), `dist = read(10) + 1` (`1..=1024`).
//!         - `l8 == 255`: `len = read(12) + 275`, `dist = read(11) + 1` (`1..=2048`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_tonkinhouse_lz`] (`256 KiB`).
pub const TONKINHOUSE_LZ_MAX_OUTPUT: usize = 256 * 1024;

/// Decode a raw Tonkin House MSB-bitstream LZ77 payload given an explicit `uncomp_size`.
pub fn decode_tonkinhouse_lz_raw(
    input: &[u8],
    uncomp_size: usize,
    max_output: usize,
) -> Result<DecodeOutcome> {
    let limit = max_output.min(TONKINHOUSE_LZ_MAX_OUTPUT);
    if uncomp_size == 0 || uncomp_size > limit {
        return Err(Error::InvalidField {
            what: "tonkinhouse_lz_uncomp_size",
            value: uncomp_size as u64,
        });
    }

    let mut pos = 0usize;
    let mut bit_rem: u8 = 8;

    let read_bits = |n: u8, pos: &mut usize, bit_rem: &mut u8| -> Result<usize> {
        let mut val = 0usize;
        for _ in 0..n {
            if *pos >= input.len() {
                return Err(Error::Truncated {
                    offset: *pos,
                    needed: 1,
                    available: 0,
                });
            }
            *bit_rem -= 1;
            let b = ((input[*pos] >> *bit_rem) & 1) as usize;
            if *bit_rem == 0 {
                *pos += 1;
                *bit_rem = 8;
            }
            val = (val << 1) | b;
        }
        Ok(val)
    };

    let mut out = Vec::with_capacity(uncomp_size);
    let mut rem = uncomp_size;

    while rem > 0 {
        let b0 = read_bits(1, &mut pos, &mut bit_rem)?;
        if b0 == 1 {
            let lit = read_bits(8, &mut pos, &mut bit_rem)? as u8;
            out.push(lit);
            rem -= 1;
        } else {
            let b1 = read_bits(1, &mut pos, &mut bit_rem)?;
            if b1 == 0 {
                let dist = read_bits(5, &mut pos, &mut bit_rem)? + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "tonkinhouse_lz_d5",
                        value: dist as u64,
                    });
                }
                let b = out[out.len() - dist];
                out.push(b);
                rem -= 1;
            } else {
                let tag = read_bits(2, &mut pos, &mut bit_rem)?;
                let (ln, dist) = if tag < 3 {
                    let d = read_bits(8, &mut pos, &mut bit_rem)? + 1;
                    (tag + 2, d)
                } else {
                    let l4 = read_bits(4, &mut pos, &mut bit_rem)?;
                    if l4 != 15 {
                        let d = read_bits(9, &mut pos, &mut bit_rem)? + 1;
                        (l4 + 5, d)
                    } else {
                        let l8 = read_bits(8, &mut pos, &mut bit_rem)?;
                        if l8 != 255 {
                            let d = read_bits(10, &mut pos, &mut bit_rem)? + 1;
                            (l8 + 20, d)
                        } else {
                            let l12 = read_bits(12, &mut pos, &mut bit_rem)?;
                            let d = read_bits(11, &mut pos, &mut bit_rem)? + 1;
                            (l12 + 275, d)
                        }
                    }
                };
                if dist > out.len() || ln > rem {
                    return Err(Error::InvalidField {
                        what: "tonkinhouse_lz_match",
                        value: ((ln as u64) << 16) | (dist as u64),
                    });
                }
                for _ in 0..ln {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                rem -= ln;
            }
        }
    }

    let consumed = pos + usize::from(bit_rem != 8);
    Ok(DecodeOutcome {
        bytes: out,
        consumed,
    })
}

/// Decode a `u32_le`-prefixed Tonkin House LZ77 stream from `input`.
pub fn decode_tonkinhouse_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 5 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 5,
            available: input.len(),
        });
    }
    let uncomp_size = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let mut dec = decode_tonkinhouse_lz_raw(&input[4..], uncomp_size, max_output)?;
    dec.consumed += 4;
    Ok(dec)
}

/// Decode a `u16_le`-prefixed (`< 0x8000`) Tonkin House LZ77 stream from `input`.
pub fn decode_tonkinhouse_lz_u16(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 3 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 3,
            available: input.len(),
        });
    }
    let uncomp_size = u16::from_le_bytes([input[0], input[1]]) as usize;
    if uncomp_size == 0 || uncomp_size >= 0x8000 {
        return Err(Error::InvalidField {
            what: "tonkinhouse_lz_u16_size",
            value: uncomp_size as u64,
        });
    }
    let mut dec = decode_tonkinhouse_lz_raw(&input[2..], uncomp_size, max_output)?;
    dec.consumed += 2;
    Ok(dec)
}

/// Encode `raw` into a `u32_le`-prefixed Tonkin House MSB-bitstream LZ77 stream.
pub fn encode_tonkinhouse_lz(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || raw.len() > TONKINHOUSE_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "tonkinhouse_lz_encode_len",
            value: raw.len() as u64,
        });
    }

    let mut out = Vec::with_capacity(raw.len() + 16);
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());

    let mut bit_buf: u8 = 0;
    let mut bit_cnt: u8 = 0;
    let mut push_bits = |val: usize, n: u8, out: &mut Vec<u8>| {
        for shift in (0..n).rev() {
            bit_buf = (bit_buf << 1) | (((val >> shift) & 1) as u8);
            bit_cnt += 1;
            if bit_cnt == 8 {
                out.push(bit_buf);
                bit_buf = 0;
                bit_cnt = 0;
            }
        }
    };

    let mut i = 0usize;
    while i < raw.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = i.min(1024);
        let max_len = (raw.len() - i).min(274);

        if max_len >= 2 && max_dist >= 1 {
            for dist in 1..=max_dist {
                let mut l = 0usize;
                while l < max_len && raw[i - dist + l] == raw[i + l] {
                    l += 1;
                }
                // Enforce distance window per length tier.
                let valid = (l >= 20 && dist <= 1024)
                    || ((5..=19).contains(&l) && dist <= 512)
                    || ((2..=4).contains(&l) && dist <= 256);
                if valid && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= 2 {
            push_bits(0b01, 2, &mut out);
            if best_len <= 4 {
                push_bits(best_len - 2, 2, &mut out);
                push_bits(best_dist - 1, 8, &mut out);
            } else if best_len <= 19 {
                push_bits(3, 2, &mut out);
                push_bits(best_len - 5, 4, &mut out);
                push_bits(best_dist - 1, 9, &mut out);
            } else {
                push_bits(3, 2, &mut out);
                push_bits(15, 4, &mut out);
                push_bits(best_len - 20, 8, &mut out);
                push_bits(best_dist - 1, 10, &mut out);
            }
            i += best_len;
        } else {
            // Check 1-byte short repeat (dist 1..=32) -> 7 bits vs 9 bits literal.
            let mut short_dist = None;
            for dist in 1..=i.min(32) {
                if raw[i - dist] == raw[i] {
                    short_dist = Some(dist);
                    break;
                }
            }
            if let Some(d) = short_dist {
                push_bits(0b00, 2, &mut out);
                push_bits(d - 1, 5, &mut out);
            } else {
                push_bits(1, 1, &mut out);
                push_bits(raw[i] as usize, 8, &mut out);
            }
            i += 1;
        }
    }

    if bit_cnt > 0 {
        out.push(bit_buf << (8 - bit_cnt));
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_tonkinhouse_lz() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"PRINCESS_BLUE_TONKIN_HOUSE_LZ77_TEST_DATA");
        raw.extend_from_slice(&[0x55u8; 80]);
        for i in 0..400usize {
            raw.push(((i * 11) ^ (i >> 3)) as u8);
        }
        raw.extend_from_slice(b"PRINCESS_BLUE_TONKIN_HOUSE_LZ77_TEST_DATA");

        let enc = encode_tonkinhouse_lz(&raw).unwrap();
        let dec = decode_tonkinhouse_lz(&enc, TONKINHOUSE_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
    }
}
