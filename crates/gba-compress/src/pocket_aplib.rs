//! Pocket Studios adaptive-literal aPLib-variant compression codec (`compress.pocket-aplib`).
//!
//! Clean-room reverse-engineered from retail Pocket Studios GBA ARM decompressor
//! (*The Haunted Mansion* `ALIE` @ `0x085BFA9C`, *Rocket Power: Zero Gravity Zone* `A8QE`
//! @ `0x08000290`, *Star Wars: Episode III* / Pocket Studios `BSWE` @ `0x084568D0`).
//!
//! ## Binary Format
//! - **8-byte little-endian header**:
//!   - `+0x00`: `u32 uncompressed_size`
//!   - `+0x04`: `u32 total_size` (4-byte-aligned total byte length including the 8-byte header)
//! - **32-bit LE word-fed MSB-first bitstream** (with sentinel bit `0x8000_0000` initial state;
//!   when the bit buffer shifts to `0`, a new `u32` LE word is loaded, its MSB is emitted as the
//!   bit, and `bitbuf = (word << 1) | 1`):
//!   - `1`: Literal byte: read `lit_bits` (`7` or `8`), add `lit_base` (mod 256), emit.
//!   - `0 1`: Elias-gamma match:
//!     - Read Elias-gamma `g`, let `g = g - 2`:
//!       - `g == 0`: repeat `last_off`, read Elias-gamma `len`.
//!       - `g > 0`: `dist = ((g - 1) << off_bits) | read_bits(off_bits)`, `last_off = dist`,
//!         read Elias-gamma `len`, then apply distance-tier length bonus:
//!         - `dist >= 0x10000`: `len += 3`
//!         - `dist >= 0x37FF`: `len += 2`
//!         - `dist >= 0x027F`: `len += 1`
//!         - `dist <= 0x007F`: `len += 4`
//!   - `0 0 1`: 4-bit short command `v = read_bits(4)`:
//!     - `v == 1`: emit `0x00`.
//!     - `v > 1`: copy 1 byte from distance `v - 1`.
//!     - `v == 0`: read 1 bit:
//!       - `1`: raw 256-byte literal block(s) while continuation bit == `1`.
//!       - `0`: configure adaptive literal width: `lit_bits = read_bits(1) + 7`;
//!         if `lit_bits == 8` then `lit_base = 0`, else `lit_base = read_bits(8)`.
//!   - `0 0 0`: Short match / `off_bits` config / EOF:
//!     - Read 7-bit `dist`, 2-bit `l`, `len = l + 2`:
//!       - `dist != 0`: `last_off = dist`, copy `len` bytes from `dist`.
//!       - `dist == 0 && len == 2`: **End of stream**.
//!       - `dist == 0 && len > 2`: `off_bits = read_bits(len + 1)`.

#![forbid(unsafe_code)]

use formatkit_codec::sliding_window::append_match;
use formatkit_core::{u32_at, Error, Result, WordBitReader, WordBitWriter};

use crate::DecodeOutcome;

/// Fixed 8-byte header size `(uncompressed_size: u32, total_size: u32)`.
pub const POCKET_APLIB_HEADER_LEN: usize = 8;

/// Maximum uncompressed size supported by `decode_pocket_aplib` by default (512 KiB).
pub const POCKET_APLIB_MAX_OUTPUT: usize = 512 * 1024;

/// Parsed 8-byte header for a `compress.pocket-aplib` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PocketAplibHeader {
    /// Expected uncompressed byte length.
    pub uncompressed_size: usize,
    /// Total 4-byte-aligned compressed stream byte length (including the 8-byte header).
    pub total_size: usize,
}

/// Parse the 8-byte Pocket Studios aPLib-variant header at `input[0..8]`.
pub fn parse_pocket_aplib_header(input: &[u8]) -> Result<PocketAplibHeader> {
    if input.len() < POCKET_APLIB_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: POCKET_APLIB_HEADER_LEN,
            available: input.len(),
        });
    }
    let uncompressed_size = u32_at(input, 0)? as usize;
    let total_size = u32_at(input, 4)? as usize;
    if uncompressed_size == 0 {
        return Err(Error::Malformed(
            "pocket-aplib: uncompressed_size is 0".into(),
        ));
    }
    if total_size < POCKET_APLIB_HEADER_LEN + 4 || !total_size.is_multiple_of(4) {
        return Err(Error::Malformed(format!(
            "pocket-aplib: invalid total_size {total_size}"
        )));
    }
    if total_size > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_size,
            available: input.len(),
        });
    }
    Ok(PocketAplibHeader {
        uncompressed_size,
        total_size,
    })
}

#[inline]
fn get_gamma(reader: &mut WordBitReader<'_>, limit: usize) -> Result<usize> {
    let mut v = 1usize;
    loop {
        let bit = reader.read_checked(1)? as usize;
        v = v
            .checked_shl(1)
            .and_then(|x| x.checked_add(bit))
            .ok_or_else(|| Error::Malformed("pocket-aplib: gamma overflow".into()))?;
        if v > limit {
            return Err(Error::Malformed("pocket-aplib: gamma exceeds limit".into()));
        }
        if reader.read_checked(1)? == 0 {
            break;
        }
    }
    Ok(v)
}

/// Decode a `compress.pocket-aplib` stream, verifying exact uncompressed and compressed lengths.
pub fn decode_pocket_aplib(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_pocket_aplib_header(input)?;
    if hdr.uncompressed_size > max_output {
        return Err(Error::Malformed(format!(
            "pocket-aplib: uncompressed_size {} exceeds max_output {max_output}",
            hdr.uncompressed_size
        )));
    }

    let mut reader = WordBitReader::u32_le_msb(&input[POCKET_APLIB_HEADER_LEN..hdr.total_size]);
    let mut out = Vec::with_capacity(hdr.uncompressed_size.min(64 * 1024));
    let mut last_off = 1usize;
    let mut off_bits = 8usize;
    let mut lit_bits = 8u32;
    let mut lit_base = 0u8;
    let gamma_limit = hdr.uncompressed_size.saturating_add(16);

    loop {
        if reader.read_checked(1)? != 0 {
            if out.len() >= hdr.uncompressed_size {
                return Err(Error::Malformed("pocket-aplib: literal overflow".into()));
            }
            let raw_lit = reader.read_checked(lit_bits)? as u8;
            out.push(raw_lit.wrapping_add(lit_base));
        } else if reader.read_checked(1)? != 0 {
            let g_raw = get_gamma(&mut reader, gamma_limit)?;
            if g_raw < 2 {
                return Err(Error::Malformed("pocket-aplib: invalid gamma < 2".into()));
            }
            let g = g_raw - 2;
            let (dist, length) = if g == 0 {
                let len = get_gamma(&mut reader, gamma_limit)?;
                (last_off, len)
            } else {
                if off_bits > 24 {
                    return Err(Error::Malformed(format!(
                        "pocket-aplib: invalid off_bits {off_bits}"
                    )));
                }
                let low = reader.read_checked(off_bits as u32)? as usize;
                let dist = ((g - 1) << off_bits) | low;
                last_off = dist;
                let mut len = get_gamma(&mut reader, gamma_limit)?;
                if dist >= 0x1_0000 {
                    len += 3;
                } else if dist >= 0x37FF {
                    len += 2;
                } else if dist >= 0x027F {
                    len += 1;
                } else if dist <= 0x007F {
                    len += 4;
                }
                (dist, len)
            };
            if dist == 0 || dist > out.len() {
                return Err(Error::Malformed(format!(
                    "pocket-aplib: invalid match dist={dist} at out_len={}",
                    out.len()
                )));
            }
            append_match(&mut out, &[], dist, length, hdr.uncompressed_size)
                .map_err(|_| Error::Malformed("pocket-aplib: match overflow".into()))?;
        } else if reader.read_checked(1)? != 0 {
            let v = reader.read_checked(4)? as usize;
            if v == 1 {
                if out.len() >= hdr.uncompressed_size {
                    return Err(Error::Malformed("pocket-aplib: zero literal overflow".into()));
                }
                out.push(0);
            } else if v > 1 {
                let dist = v - 1;
                if dist > out.len() || out.len() >= hdr.uncompressed_size {
                    return Err(Error::Malformed("pocket-aplib: short copy out of bounds".into()));
                }
                let b = out[out.len() - dist];
                out.push(b);
            } else if reader.read_checked(1)? != 0 {
                loop {
                    if out.len().saturating_add(256) > hdr.uncompressed_size {
                        return Err(Error::Malformed("pocket-aplib: raw block overflow".into()));
                    }
                    for _ in 0..256 {
                        out.push(reader.read_checked(8)? as u8);
                    }
                    if reader.read_checked(1)? == 0 {
                        break;
                    }
                }
            } else {
                lit_bits = reader.read_checked(1)? + 7;
                lit_base = if lit_bits == 8 {
                    0
                } else {
                    reader.read_checked(8)? as u8
                };
            }
        } else {
            let dist = reader.read_checked(7)? as usize;
            let len = (reader.read_checked(2)? as usize) + 2;
            if dist != 0 {
                last_off = dist;
                append_match(&mut out, &[], dist, len, hdr.uncompressed_size)
                    .map_err(|_| Error::Malformed("pocket-aplib: short match out of bounds".into()))?;
            } else if len == 2 {
                break;
            } else {
                off_bits = reader.read_checked((len + 1) as u32)? as usize;
            }
        }
    }

    if out.len() != hdr.uncompressed_size {
        return Err(Error::Malformed(format!(
            "pocket-aplib: decoded {} bytes, expected {}",
            out.len(),
            hdr.uncompressed_size
        )));
    }
    let consumed_pos = POCKET_APLIB_HEADER_LEN + reader.byte_extent();
    if consumed_pos != hdr.total_size {
        return Err(Error::Malformed(format!(
            "pocket-aplib: consumed {} bytes, header total_size={}",
            consumed_pos, hdr.total_size
        )));
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: hdr.total_size,
    })
}

/// Encode raw bytes into a valid `compress.pocket-aplib` stream.
pub fn encode_pocket_aplib(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() {
        return Err(Error::Malformed(
            "pocket-aplib: cannot encode empty input".into(),
        ));
    }
    let mut bw = WordBitWriter::u32_le_msb();
    // Emit standard `001 0000 0 1` header setting lit_bits = 8, lit_base = 0
    bw.write(0b0_0100_0001, 9)?;

    let mut i = 0usize;
    while i < raw.len() {
        // Short 1..=127 back-reference of length 2..=5
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = i.min(127);
        let max_len = (raw.len() - i).min(5);
        if max_len >= 2 {
            for dist in 1..=max_dist {
                if raw[i - dist] != raw[i] {
                    continue;
                }
                let mut mlen = 1usize;
                while mlen < max_len && raw[i - dist + mlen] == raw[i + mlen] {
                    mlen += 1;
                }
                if mlen > best_len {
                    best_len = mlen;
                    best_dist = dist;
                    if best_len == 5 {
                        break;
                    }
                }
            }
        }

        if best_len >= 2 {
            bw.write(0b000, 3)?;
            bw.write(best_dist as u32, 7)?;
            bw.write((best_len - 2) as u32, 2)?;
            i += best_len;
        } else if raw[i] == 0 {
            bw.write(0b0001_0001, 7)?;
            i += 1;
        } else {
            bw.write_bit(true);
            bw.write(u32::from(raw[i]), 8)?;
            i += 1;
        }
    }

    // EOF: `000` + dist=0 (7 bits) + l=0 (2 bits)
    bw.write(0, 12)?;

    let payload = bw.finish();
    let total_size = POCKET_APLIB_HEADER_LEN + payload.len();
    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&(total_size as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_varied_inputs() {
        for sample in [
            vec![0x00; 256],
            (0..=255u8).collect::<Vec<u8>>(),
            b"Haunted Mansion Pocket Studios aPLib test 0000000011111111!".to_vec(),
        ] {
            let enc = encode_pocket_aplib(&sample).expect("encode");
            let dec = decode_pocket_aplib(&enc, POCKET_APLIB_MAX_OUTPUT).expect("decode");
            assert_eq!(dec.bytes, sample);
            assert_eq!(dec.consumed, enc.len());
        }
    }

    #[test]
    fn rejects_corrupt_header_and_size_mismatch() {
        let mut enc = encode_pocket_aplib(b"hello world hello world!").expect("encode");
        // Corrupt uncompressed_size
        enc[0] ^= 1;
        assert!(decode_pocket_aplib(&enc, POCKET_APLIB_MAX_OUTPUT).is_err());
    }
}
