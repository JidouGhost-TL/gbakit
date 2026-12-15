//! EA RefPack / QFS (`compress.refpack`) byte-aligned LZ77 decompressor and symmetric encoder.
//!
//! Verified against retail Warthog / ELO Interactive GBA titles (*Pinky and the Brain: The Master
//! Plan* `APIP`, *Robot Wars: Extreme Destruction* `ARSP`, *Looney Tunes: Back in Action* `BLTE`).
//!
//! ## Format Specification
//! - **Header**:
//!   - Byte 0: `flags` (`0x10`, `0x11`, `0x90`, or `0x91`):
//!     - Bit 7 (`0x80`): 1 = 32-bit big-endian sizes, 0 = 24-bit big-endian sizes.
//!     - Bit 0 (`0x01`): 1 = compressed size precedes uncompressed size.
//!   - Byte 1: `0xFB` magic signature.
//!   - Optional `compressed_size` (3 or 4 bytes BE if `flags & 0x01 != 0`).
//!   - `uncompressed_size` (3 or 4 bytes BE).
//! - **Opcodes** (byte-aligned):
//!   - `0xxxxxxx` (`b0 < 0x80`, 2-byte command `b0, b1`):
//!     - `lit = b0 & 0x03`, `copy = ((b0 & 0x1C) >> 2) + 3`, `dist = ((b0 & 0x60) << 3) + b1 + 1`.
//!   - `10xxxxxx` (`0x80..=0xBF`, 3-byte command `b0, b1, b2`):
//!     - `lit = (b1 >> 6) & 0x03`, `copy = (b0 & 0x3F) + 4`, `dist = ((b1 & 0x3F) << 8) + b2 + 1`.
//!   - `110xxxxx` (`0xC0..=0xDF`, 4-byte command `b0, b1, b2, b3`):
//!     - `lit = b0 & 0x03`, `copy = ((b0 & 0x0C) << 6) + b3 + 5`,
//!       `dist = ((b0 & 0x10) << 12) + (b1 << 8) + b2 + 1`.
//!   - `111xxxxx` (`0xE0..=0xFB`, 1-byte literal-run command):
//!     - `lit = ((b0 & 0x1F) + 1) * 4` (`4..=112` literal bytes).
//!   - `111111xx` (`0xFC..=0xFF`, 1-byte stop command):
//!     - `lit = b0 & 0x03` (`0..=3` trailing literal bytes), then terminate stream.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Second header magic byte (`0xFB`) for EA RefPack / QFS streams.
pub const MAGIC_REFPACK_BYTE1: u8 = 0xFB;

/// Default maximum decompressed output size (4 MiB) for RefPack streams.
pub const REFPACK_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Parsed RefPack stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefPackHeader {
    /// Header flags byte (`0x10`, `0x11`, `0x90`, or `0x91`).
    pub flags: u8,
    /// Optional declared compressed size (present when `flags & 0x01 != 0`).
    pub compressed_size: Option<usize>,
    /// Declared uncompressed output size in bytes.
    pub uncompressed_size: usize,
    /// Byte length of the header before the opcode stream begins.
    pub header_len: usize,
}

#[inline]
fn is_valid_flags(flags: u8) -> bool {
    matches!(flags, 0x10 | 0x11 | 0x90 | 0x91)
}

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse a RefPack header at `input[0]`.
pub fn parse_refpack_header(input: &[u8]) -> Result<RefPackHeader> {
    if input.len() < 5 {
        return Err(trunc(0, 5, input.len()));
    }
    let flags = input[0];
    if !is_valid_flags(flags) || input[1] != MAGIC_REFPACK_BYTE1 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: 0x10FB,
            found: u16::from_be_bytes([input[0], input[1]]) as u32,
        });
    }
    let long_sz = (flags & 0x80) != 0;
    let has_comp = (flags & 0x01) != 0;
    let field_len = if long_sz { 4 } else { 3 };
    let header_len = 2 + field_len * if has_comp { 2 } else { 1 };
    if input.len() < header_len {
        return Err(trunc(0, header_len, input.len()));
    }

    let read_be = |off: usize| -> usize {
        if long_sz {
            u32::from_be_bytes([input[off], input[off + 1], input[off + 2], input[off + 3]])
                as usize
        } else {
            ((input[off] as usize) << 16)
                | ((input[off + 1] as usize) << 8)
                | (input[off + 2] as usize)
        }
    };

    let (compressed_size, uncompressed_size) = if has_comp {
        (Some(read_be(2)), read_be(2 + field_len))
    } else {
        (None, read_be(2))
    };

    Ok(RefPackHeader {
        flags,
        compressed_size,
        uncompressed_size,
        header_len,
    })
}

/// Fast header-only check for a candidate RefPack stream at `input[0]`.
#[must_use]
pub fn detect_refpack(input: &[u8]) -> bool {
    parse_refpack_header(input)
        .map(|h| h.uncompressed_size > 0 && h.uncompressed_size <= REFPACK_MAX_OUTPUT)
        .unwrap_or(false)
}

/// Decode an EA RefPack / QFS stream starting at `input[0]`.
pub fn decode_refpack(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_refpack_header(input)?;
    let limit = max_output.min(REFPACK_MAX_OUTPUT);
    if hdr.uncompressed_size > limit {
        return Err(Error::ResourceLimit {
            resource: "refpack_decoded_bytes",
            requested: hdr.uncompressed_size as u64,
            limit: limit as u64,
        });
    }

    let target_len = hdr.uncompressed_size;
    let mut pos = hdr.header_len;
    let mut out = Vec::with_capacity(target_len.min(64 * 1024));

    while pos < input.len() {
        let b0 = input[pos];
        pos += 1;

        if (b0 & 0x80) == 0 {
            if pos >= input.len() {
                return Err(trunc(pos, 1, input.len()));
            }
            let b1 = input[pos];
            pos += 1;
            let lit = (b0 & 0x03) as usize;
            let clen = (((b0 & 0x1C) >> 2) as usize) + 3;
            let dist = (((b0 & 0x60) as usize) << 3) + (b1 as usize) + 1;
            copy_lit_and_match(input, &mut pos, &mut out, lit, clen, dist, target_len)?;
        } else if (b0 & 0x40) == 0 {
            if pos + 2 > input.len() {
                return Err(trunc(pos, 2, input.len()));
            }
            let b1 = input[pos];
            let b2 = input[pos + 1];
            pos += 2;
            let lit = ((b1 >> 6) & 0x03) as usize;
            let clen = ((b0 & 0x3F) as usize) + 4;
            let dist = (((b1 & 0x3F) as usize) << 8) + (b2 as usize) + 1;
            copy_lit_and_match(input, &mut pos, &mut out, lit, clen, dist, target_len)?;
        } else if (b0 & 0x20) == 0 {
            if pos + 3 > input.len() {
                return Err(trunc(pos, 3, input.len()));
            }
            let b1 = input[pos];
            let b2 = input[pos + 1];
            let b3 = input[pos + 2];
            pos += 3;
            let lit = (b0 & 0x03) as usize;
            let clen = (((b0 & 0x0C) as usize) << 6) + (b3 as usize) + 5;
            let dist = (((b0 & 0x10) as usize) << 12)
                + ((b1 as usize) << 8)
                + (b2 as usize)
                + 1;
            copy_lit_and_match(input, &mut pos, &mut out, lit, clen, dist, target_len)?;
        } else if b0 >= 0xFC {
            let lit = (b0 & 0x03) as usize;
            if pos + lit > input.len() {
                return Err(trunc(pos, lit, input.len()));
            }
            if out.len() + lit != target_len {
                return Err(Error::Malformed(format!(
                    "refpack stop length mismatch: decoded {} != header {}",
                    out.len() + lit,
                    target_len
                )));
            }
            out.extend_from_slice(&input[pos..pos + lit]);
            pos += lit;
            if let Some(decl_comp) = hdr.compressed_size {
                if decl_comp != pos && decl_comp != pos - hdr.header_len {
                    return Err(Error::Malformed(format!(
                        "refpack compressed size mismatch: consumed {pos} != declared {decl_comp}"
                    )));
                }
            }
            return Ok(DecodeOutcome {
                bytes: out,
                consumed: pos,
            });
        } else {
            let lit = (((b0 & 0x1F) as usize) + 1) * 4;
            if pos + lit > input.len() {
                return Err(trunc(pos, lit, input.len()));
            }
            if out.len() + lit > target_len {
                return Err(Error::Malformed("refpack literal run overflows target".into()));
            }
            out.extend_from_slice(&input[pos..pos + lit]);
            pos += lit;
        }
    }

    Err(Error::Malformed(
        "refpack stream ended without 0xFC..=0xFF stop opcode".into(),
    ))
}

#[inline]
fn copy_lit_and_match(
    input: &[u8],
    pos: &mut usize,
    out: &mut Vec<u8>,
    lit: usize,
    clen: usize,
    dist: usize,
    target_len: usize,
) -> Result<()> {
    if *pos + lit > input.len() {
        return Err(trunc(*pos, lit, input.len()));
    }
    if out.len() + lit + clen > target_len {
        return Err(Error::Malformed("refpack match overflows target size".into()));
    }
    out.extend_from_slice(&input[*pos..*pos + lit]);
    *pos += lit;
    if dist == 0 || dist > out.len() {
        return Err(Error::Malformed(format!(
            "refpack backreference out of bounds: dist={dist} > out_len={}",
            out.len()
        )));
    }
    for _ in 0..clen {
        let b = out[out.len() - dist];
        out.push(b);
    }
    Ok(())
}

/// Encode `data` into a canonical `0x10 0xFB` (or `0x90 0xFB` if `>= 16 MiB`) RefPack stream.
pub fn encode_refpack(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > REFPACK_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "refpack_encode_bytes",
            requested: data.len() as u64,
            limit: REFPACK_MAX_OUTPUT as u64,
        });
    }
    let mut out = Vec::with_capacity(data.len() + 16);
    if data.len() <= 0x00FF_FFFF {
        out.push(0x10);
        out.push(MAGIC_REFPACK_BYTE1);
        out.push(((data.len() >> 16) & 0xFF) as u8);
        out.push(((data.len() >> 8) & 0xFF) as u8);
        out.push((data.len() & 0xFF) as u8);
    } else {
        out.push(0x90);
        out.push(MAGIC_REFPACK_BYTE1);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }

    let mut pos = 0usize;
    let mut lit_start = 0usize;

    let flush_literals = |out: &mut Vec<u8>, lits: &[u8]| {
        let mut p = 0usize;
        while lits.len() - p >= 4 {
            let blocks = ((lits.len() - p) / 4).min(28); // 0xE0..=0xFB -> 1..=28 blocks of 4
            out.push(0xE0 | ((blocks - 1) as u8));
            out.extend_from_slice(&lits[p..p + blocks * 4]);
            p += blocks * 4;
        }
        p
    };

    while pos < data.len() {
        // Greedy search for best LZ77 match within 16 KiB window (2-byte or 3-byte opcode).
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if pos + 3 <= data.len() {
            let win_start = pos.saturating_sub(16384);
            let max_len = (data.len() - pos).min(67);
            let mut cand = pos;
            let mut steps = 0usize;
            while cand > win_start && steps < 256 {
                cand -= 1;
                if data[cand] == data[pos]
                    && data[cand + 1] == data[pos + 1]
                    && data[cand + 2] == data[pos + 2]
                {
                    let mut mlen = 3usize;
                    while mlen < max_len && data[cand + mlen] == data[pos + mlen] {
                        mlen += 1;
                    }
                    let dist = pos - cand;
                    let valid = (dist <= 1024 && mlen >= 3) || (dist <= 16384 && mlen >= 4);
                    if valid && mlen > best_len {
                        best_len = mlen;
                        best_dist = dist;
                        if mlen == max_len {
                            break;
                        }
                    }
                }
                steps += 1;
            }
        }

        if best_len >= 3 {
            let pending = &data[lit_start..pos];
            let consumed_lits = flush_literals(&mut out, pending);
            let rem_lits = &pending[consumed_lits..];
            debug_assert!(rem_lits.len() <= 3);

            if best_dist <= 1024 && best_len <= 10 {
                let d = best_dist - 1;
                let b0 = (((d >> 8) as u8 & 0x03) << 5)
                    | ((((best_len - 3) as u8) & 0x07) << 2)
                    | (rem_lits.len() as u8);
                let b1 = (d & 0xFF) as u8;
                out.push(b0);
                out.push(b1);
                out.extend_from_slice(rem_lits);
            } else {
                let d = best_dist - 1;
                let clen = best_len.min(67);
                let b0 = 0x80 | (((clen - 4) as u8) & 0x3F);
                let b1 = ((rem_lits.len() as u8) << 6) | (((d >> 8) as u8) & 0x3F);
                let b2 = (d & 0xFF) as u8;
                out.push(b0);
                out.push(b1);
                out.push(b2);
                out.extend_from_slice(rem_lits);
                best_len = clen;
            }
            pos += best_len;
            lit_start = pos;
        } else {
            pos += 1;
        }
    }

    let pending = &data[lit_start..];
    let consumed_lits = flush_literals(&mut out, pending);
    let tail = &pending[consumed_lits..];
    debug_assert!(tail.len() <= 3);
    out.push(0xFC | (tail.len() as u8));
    out.extend_from_slice(tail);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refpack_roundtrip_mixed_data() {
        let mut sample = Vec::new();
        for i in 0..32u8 {
            sample.extend_from_slice(b"REFPACK_TEST_BLOCK_0123456789_");
            sample.push(i);
            sample.push(i.wrapping_mul(7));
        }
        let encoded = encode_refpack(&sample).expect("encode");
        assert!(detect_refpack(&encoded));
        let decoded = decode_refpack(&encoded, REFPACK_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.consumed, encoded.len());
        assert_eq!(decoded.bytes, sample);
    }

    #[test]
    fn refpack_roundtrip_empty_and_small() {
        for len in [0usize, 1, 2, 3, 4, 5, 17, 113] {
            let sample: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let encoded = encode_refpack(&sample).expect("encode");
            let decoded = decode_refpack(&encoded, REFPACK_MAX_OUTPUT).expect("decode");
            assert_eq!(decoded.consumed, encoded.len());
            assert_eq!(decoded.bytes, sample);
        }
    }

    #[test]
    fn refpack_rejects_bad_magic_and_truncated() {
        assert!(decode_refpack(&[0x10, 0xFA, 0x00, 0x00, 0x10], 1024).is_err());
        assert!(decode_refpack(&[0x10, 0xFB, 0x00, 0x00, 0x10, 0xFC], 1024).is_err());
    }
}
