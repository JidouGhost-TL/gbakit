//! Treasure GBA byte-token LZSS codec (`compress.treasure-lz`).
//!
//! Ghidra-verified on *Astro Boy - Omega Factor* (`BTAE`: `FUN_080c5644` -> `FUN_080c5620` ->
//! `FUN_080c53d0`) and *Advance Guardian Heroes* (`BAGJ`).
//!
//! ## Token Format
//! Each command byte `b` selects one of four token classes:
//! - `b & 0x80 != 0`: **1-byte short back-reference**:
//!   - `len = (b & 0x03) + 1` (`1..=4`)
//!   - `dist = ((b >> 2) & 0x1F) + 1` (`1..=32`)
//! - `b & 0x40 != 0`: **2-byte far back-reference** (`w = (b << 8) | next`):
//!   - `len = (w & 0x0F) + 2` (`2..=17`)
//!   - `dist = ((w & 0x3FFF) >> 4) + 1` (`1..=1024`)
//! - `b & 0x20 != 0`: **2-byte long near back-reference** (`w = (b << 8) | next`):
//!   - `len = (w & 0x01FF) + 2` (`2..=513`)
//!   - `dist = ((w >> 9) & 0x0F) + 1` (`1..=16`)
//! - `b == 0x00`: **chunk EOF sentinel** (stops the inner `FUN_080c53d0` chunk loop).
//! - `0x01..=0x1F`: **literal run** — copy `b` raw bytes directly to output.
//!
//! In Treasure BG / CHR containers (`studio.treasure-gfx`), multi-chunk streams are bounded by an
//! explicit `comp_size` (looping `FUN_080c53d0` while `src < src_end`, matching `FUN_080c5620`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed output size (2 MiB).
pub const TREASURE_LZ_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Decode a single `0x00`-terminated Treasure LZSS chunk (`FUN_080c53d0`).
pub fn decode_treasure_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let mut out = Vec::new();
    let mut p = 0usize;
    loop {
        if p >= input.len() {
            return Err(Error::Truncated {
                offset: p,
                needed: 1,
                available: 0,
            });
        }
        let b = input[p];
        p += 1;
        if b == 0 {
            break;
        }
        decode_token(input, b, &mut p, &mut out, max_output)?;
    }
    Ok(DecodeOutcome {
        bytes: out,
        consumed: p,
    })
}

/// Decode a multi-chunk Treasure LZSS stream of exact compressed length `comp_size`
/// (`FUN_080c5620` loop over `FUN_080c53d0` chunks), verifying that the decoded length matches
/// `expected_uncomp`.
pub fn decode_treasure_lz_sized(
    input: &[u8],
    comp_size: usize,
    expected_uncomp: usize,
    max_output: usize,
) -> Result<Vec<u8>> {
    if comp_size > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: comp_size,
            available: input.len(),
        });
    }
    if expected_uncomp > max_output {
        return Err(Error::ResourceLimit {
            resource: "treasure_lz_max_output",
            requested: expected_uncomp as u64,
            limit: max_output as u64,
        });
    }
    let slice = &input[..comp_size];
    let mut out = Vec::with_capacity(expected_uncomp);
    let mut p = 0usize;
    while p < comp_size {
        let b = slice[p];
        p += 1;
        if b == 0 {
            continue;
        }
        decode_token(slice, b, &mut p, &mut out, expected_uncomp)?;
    }
    if out.len() != expected_uncomp {
        return Err(Error::Malformed(format!(
            "treasure_lz_len_mismatch: decoded {} bytes, expected {expected_uncomp}",
            out.len()
        )));
    }
    Ok(out)
}

fn decode_token(
    input: &[u8],
    b: u8,
    p: &mut usize,
    out: &mut Vec<u8>,
    max_output: usize,
) -> Result<()> {
    if (b & 0x80) != 0 {
        let len = usize::from(b & 0x03) + 1;
        let dist = usize::from((b >> 2) & 0x1F) + 1;
        copy_match(out, dist, len, max_output)
    } else if (b & 0x40) != 0 {
        if *p >= input.len() {
            return Err(Error::Truncated {
                offset: *p,
                needed: 1,
                available: 0,
            });
        }
        let w = (usize::from(b) << 8) | usize::from(input[*p]);
        *p += 1;
        let len = (w & 0x0F) + 2;
        let dist = ((w & 0x3FFF) >> 4) + 1;
        copy_match(out, dist, len, max_output)
    } else if (b & 0x20) != 0 {
        if *p >= input.len() {
            return Err(Error::Truncated {
                offset: *p,
                needed: 1,
                available: 0,
            });
        }
        let w = (usize::from(b) << 8) | usize::from(input[*p]);
        *p += 1;
        let len = (w & 0x01FF) + 2;
        let dist = ((w >> 9) & 0x0F) + 1;
        copy_match(out, dist, len, max_output)
    } else {
        let lit_len = usize::from(b & 0x1F);
        if *p + lit_len > input.len() {
            return Err(Error::Truncated {
                offset: *p,
                needed: lit_len,
                available: input.len().saturating_sub(*p),
            });
        }
        if out.len() + lit_len > max_output {
            return Err(Error::ResourceLimit {
                resource: "treasure_lz_max_output",
                requested: (out.len() + lit_len) as u64,
                limit: max_output as u64,
            });
        }
        out.extend_from_slice(&input[*p..*p + lit_len]);
        *p += lit_len;
        Ok(())
    }
}

fn copy_match(out: &mut Vec<u8>, dist: usize, len: usize, max_output: usize) -> Result<()> {
    if dist == 0 || dist > out.len() {
        return Err(Error::Malformed(
            "treasure_lz_dist: back-reference distance exceeds output".into(),
        ));
    }
    if out.len() + len > max_output {
        return Err(Error::ResourceLimit {
            resource: "treasure_lz_max_output",
            requested: (out.len() + len) as u64,
            limit: max_output as u64,
        });
    }
    for _ in 0..len {
        let b = out[out.len() - dist];
        out.push(b);
    }
    Ok(())
}

/// Encode raw bytes as a single `0x00`-terminated Treasure byte-token LZSS stream.
pub fn encode_treasure_lz(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > TREASURE_LZ_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "treasure_lz_encode_size",
            requested: data.len() as u64,
            limit: TREASURE_LZ_MAX_OUTPUT as u64,
        });
    }

    let mut out = Vec::with_capacity(data.len() + 8);
    let mut lit_buf: Vec<u8> = Vec::with_capacity(31);
    let flush_lits = |lit_buf: &mut Vec<u8>, out: &mut Vec<u8>| {
        if !lit_buf.is_empty() {
            out.push(lit_buf.len() as u8);
            out.extend_from_slice(lit_buf);
            lit_buf.clear();
        }
    };

    let mut pos = 0usize;
    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let mut best_kind = 0u8; // 1 = 0x80 (1B), 2 = 0x20 (2B near), 3 = 0x40 (2B far)

        // Check 0x20 long near back-ref (dist 1..=16, len 2..=513)
        let max_near_dist = pos.min(16);
        let max_near_len = (data.len() - pos).min(513);
        if max_near_len >= 2 {
            for dist in 1..=max_near_dist {
                if data[pos - dist] != data[pos] {
                    continue;
                }
                let mut l = 1usize;
                while l < max_near_len && data[pos - dist + l] == data[pos + l] {
                    l += 1;
                }
                if l >= 3 && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    best_kind = 2;
                    if l == max_near_len {
                        break;
                    }
                }
            }
        }

        // Check 0x40 far back-ref (dist 1..=1024, len 2..=17)
        if best_len < 17 {
            let max_far_dist = pos.min(1024);
            let max_far_len = (data.len() - pos).min(17);
            if max_far_len >= 3 {
                for dist in 1..=max_far_dist {
                    if data[pos - dist] != data[pos] {
                        continue;
                    }
                    let mut l = 1usize;
                    while l < max_far_len && data[pos - dist + l] == data[pos + l] {
                        l += 1;
                    }
                    if l >= 3 && l > best_len {
                        best_len = l;
                        best_dist = dist;
                        best_kind = 3;
                        if l == max_far_len {
                            break;
                        }
                    }
                }
            }
        }

        // Check 0x80 1-byte short back-ref (dist 1..=32, len 2..=4) — saves bytes over 2-byte match
        if best_len <= 4 {
            let max_short_dist = pos.min(32);
            let max_short_len = (data.len() - pos).min(4);
            if max_short_len >= 2 {
                for dist in 1..=max_short_dist {
                    if data[pos - dist] != data[pos] {
                        continue;
                    }
                    let mut l = 1usize;
                    while l < max_short_len && data[pos - dist + l] == data[pos + l] {
                        l += 1;
                    }
                    if l >= 2 && l >= best_len {
                        best_len = l;
                        best_dist = dist;
                        best_kind = 1;
                        if l == max_short_len {
                            break;
                        }
                    }
                }
            }
        }

        if best_kind != 0 {
            flush_lits(&mut lit_buf, &mut out);
            match best_kind {
                1 => {
                    let b = 0x80u8 | (((best_dist - 1) as u8) << 2) | ((best_len - 1) as u8);
                    out.push(b);
                }
                2 => {
                    let w = 0x2000u16 | (((best_dist - 1) as u16) << 9) | ((best_len - 2) as u16);
                    out.push((w >> 8) as u8);
                    out.push((w & 0xFF) as u8);
                }
                _ => {
                    let w = 0x4000u16 | (((best_dist - 1) as u16) << 4) | ((best_len - 2) as u16);
                    out.push((w >> 8) as u8);
                    out.push((w & 0xFF) as u8);
                }
            }
            pos += best_len;
        } else {
            lit_buf.push(data[pos]);
            pos += 1;
            if lit_buf.len() == 31 {
                flush_lits(&mut lit_buf, &mut out);
            }
        }
    }

    flush_lits(&mut lit_buf, &mut out);
    out.push(0x00); // EOF sentinel
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_treasure_lz_all_token_classes() {
        let mut src = Vec::new();
        src.extend(std::iter::repeat_n(0x00u8, 64)); // exercises 0x20 long near match
        src.extend(std::iter::repeat_n(0x01u8, 64));
        for i in 0..200u8 {
            src.push(i.wrapping_mul(13).wrapping_add(7));
        }
        // Repeat an earlier slice far back (> 32 bytes) to exercise 0x40 far match
        let slice = src[140..155].to_vec();
        src.extend_from_slice(&slice);
        // Short repeat to exercise 0x80 1-byte match
        src.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xAA, 0xBB, 0xCC]);

        let encoded = encode_treasure_lz(&src).expect("encode");
        let outcome = decode_treasure_lz(&encoded, TREASURE_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(outcome.bytes, src);
        assert_eq!(outcome.consumed, encoded.len());

        let sized = decode_treasure_lz_sized(
            &encoded,
            encoded.len(),
            src.len(),
            TREASURE_LZ_MAX_OUTPUT,
        )
        .expect("decode sized");
        assert_eq!(sized, src);
    }

    #[test]
    fn rejects_invalid_backref_and_truncation() {
        // Back-reference on empty output
        assert!(decode_treasure_lz(&[0x80, 0x00], TREASURE_LZ_MAX_OUTPUT).is_err());
        // Missing EOF sentinel
        assert!(decode_treasure_lz(&[0x01, 0x42], TREASURE_LZ_MAX_OUTPUT).is_err());
    }
}
