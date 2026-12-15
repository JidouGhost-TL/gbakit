//! Raylight Studios Blue Roses Compact PuCrunch (`compress.raylight-pucrunch`) decompressor
//! and symmetric encoder.
//!
//! Verified directly from the retail *Street Racing Syndicate* (`BCZE`) IWRAM ARM decompressor
//! at `0x030033B0` (ROM `0x3DA944`, called via `FUN_08026ec0`), and also used in *Big Mutha
//! Truckers* (`B63E`).
//!
//! ## Format Specification
//! Strips the 16-byte C64/GBA `"pu"` header down to a compact 9-byte header + RLE table:
//! - `[0..3]`: 24-bit little-endian `uncompressed_size` (`u24`).
//! - `[3]`: `esc` — initial escape prefix (`0..(1 << esc_bits)`).
//! - `[4]`: `esc_bits` (`0..=8`).
//! - `[5]`: `max_gamma` (`1..=9`).
//! - `[6]`: `max1_gamma` (`1 << (max_gamma - 1)`).
//! - `[7]`: `extra_bits` (`0..=7`).
//! - `[8]`: `rle_count` (`0..=32`).
//! - `[9..9 + rle_count]`: 1-indexed RLE lookup table bytes.
//! - `[9 + rle_count..]`: standard MSB-first PuCrunch bitstream terminating on `dist_hi == 2 * max1_gamma - 1`,
//!   with exact decoded length equal to `uncompressed_size`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, MsbBitCursor, Result};

use crate::pucrunch::{
    encode_pucrunch_raw, parse_pucrunch_header, PUCRUNCH_MAX_RLE_TABLE,
};

/// Fixed compact header size before the variable-length RLE lookup table.
pub const RAYLIGHT_PUCRUNCH_HEADER_LEN: usize = 9;

/// Default maximum decompressed output size (4 MiB) for Raylight Compact PuCrunch streams.
pub const RAYLIGHT_PUCRUNCH_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Parsed Raylight Studios Compact PuCrunch header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaylightPuCrunchHeader {
    /// Declared 24-bit LE uncompressed output length.
    pub uncompressed_size: usize,
    /// Initial escape prefix (`+3`).
    pub esc: u8,
    /// Escape prefix bit width (`+4`, `0..=8`).
    pub esc_bits: u8,
    /// Maximum Elias-gamma bit count (`+5`, `1..=9`).
    pub max_gamma: u8,
    /// `1 << (max_gamma - 1)` (`+6`).
    pub max1_gamma: u8,
    /// Extra LZ distance high bits (`+7`, `0..=7`).
    pub extra_bits: u8,
    /// 1-indexed RLE dictionary table entries (`+9..+9 + rle_count`).
    pub rle_table: Vec<u8>,
}

impl RaylightPuCrunchHeader {
    /// Total byte length of this compact header including its RLE table.
    #[must_use]
    pub fn header_len(&self) -> usize {
        RAYLIGHT_PUCRUNCH_HEADER_LEN + self.rle_table.len()
    }
}

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse a Raylight Compact PuCrunch header starting at `input[0]`.
pub fn parse_raylight_pucrunch_header(input: &[u8]) -> Result<RaylightPuCrunchHeader> {
    if input.len() < RAYLIGHT_PUCRUNCH_HEADER_LEN {
        return Err(trunc(0, RAYLIGHT_PUCRUNCH_HEADER_LEN, input.len()));
    }
    let uncompressed_size =
        (input[0] as usize) | ((input[1] as usize) << 8) | ((input[2] as usize) << 16);
    let esc = input[3];
    let esc_bits = input[4];
    let max_gamma = input[5];
    let max1_gamma = input[6];
    let extra_bits = input[7];
    let rle_count = input[8] as usize;

    if esc_bits > 8 {
        return Err(Error::InvalidField {
            what: "raylight_pucrunch_esc_bits",
            value: esc_bits as u64,
        });
    }
    if (esc as u16) >= (1u16 << esc_bits) {
        return Err(Error::InvalidField {
            what: "raylight_pucrunch_esc",
            value: esc as u64,
        });
    }
    if !(1..=9).contains(&max_gamma) {
        return Err(Error::InvalidField {
            what: "raylight_pucrunch_max_gamma",
            value: max_gamma as u64,
        });
    }
    if max1_gamma as u16 != (1u16 << (max_gamma - 1)) {
        return Err(Error::InvalidField {
            what: "raylight_pucrunch_max1_gamma",
            value: max1_gamma as u64,
        });
    }
    if extra_bits > 7 {
        return Err(Error::InvalidField {
            what: "raylight_pucrunch_extra_bits",
            value: extra_bits as u64,
        });
    }
    if rle_count > PUCRUNCH_MAX_RLE_TABLE {
        return Err(Error::InvalidField {
            what: "raylight_pucrunch_rle_count",
            value: rle_count as u64,
        });
    }
    let header_len = RAYLIGHT_PUCRUNCH_HEADER_LEN + rle_count;
    if input.len() < header_len {
        return Err(trunc(0, header_len, input.len()));
    }

    Ok(RaylightPuCrunchHeader {
        uncompressed_size,
        esc,
        esc_bits,
        max_gamma,
        max1_gamma,
        extra_bits,
        rle_table: input[RAYLIGHT_PUCRUNCH_HEADER_LEN..header_len].to_vec(),
    })
}

#[inline]
fn read_bits_with_init(br: &mut MsbBitCursor<'_>, count: u8, init: u32) -> Result<u32> {
    if count == 0 {
        return Ok(init);
    }
    let low = br.read_checked(u32::from(count))?;
    Ok((init << u32::from(count)) | low)
}

#[inline]
fn read_capped_gamma(br: &mut MsbBitCursor<'_>, max_gamma: u8) -> Result<u32> {
    let mut bits = 1u8;
    while bits < max_gamma {
        if br.read_checked(1)? == 0 {
            break;
        }
        bits += 1;
    }
    read_bits_with_init(br, bits - 1, 1)
}

/// Decode a Raylight Studios Compact PuCrunch stream starting at `input[0]`.
pub fn decode_raylight_pucrunch(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let header = parse_raylight_pucrunch_header(input)?;
    let limit = max_output.min(RAYLIGHT_PUCRUNCH_MAX_OUTPUT);
    if header.uncompressed_size > limit {
        return Err(Error::ResourceLimit {
            resource: "raylight_pucrunch_decoded_bytes",
            requested: header.uncompressed_size as u64,
            limit: limit as u64,
        });
    }

    let target_len = header.uncompressed_size;
    let mut esc = header.esc as u32;
    let esc_bits = header.esc_bits;
    let esc_bits_comp = 8 - esc_bits;
    let max_gamma = header.max_gamma;
    let max1_gamma = header.max1_gamma as u32;
    let eof_code = max1_gamma * 2 - 1;
    let extra_bits = header.extra_bits;

    let header_len = header.header_len();
    let mut br = MsbBitCursor::new(&input[header_len..]);
    let mut out = Vec::with_capacity(target_len.min(64 * 1024));

    loop {
        if out.len() > target_len {
            return Err(Error::Malformed(
                "raylight_pucrunch decoded output exceeds declared u24 size".into(),
            ));
        }

        let sel = read_bits_with_init(&mut br, esc_bits, 0)?;
        if sel != esc {
            let rest = read_bits_with_init(&mut br, esc_bits_comp, sel)?;
            if out.len() >= target_len {
                return Err(Error::Malformed(
                    "raylight_pucrunch literal overflows declared u24 size".into(),
                ));
            }
            out.push((rest & 0xFF) as u8);
            continue;
        }

        let val = read_capped_gamma(&mut br, max_gamma)?;
        if val == 1 {
            let b1 = br.read_checked(1)?;
            if b1 == 0 {
                let d_lo = br.read_checked(8)? as usize;
                let dist = if d_lo != 0 { 256 - d_lo } else { 256 };
                if dist > out.len() || out.len() + 2 > target_len {
                    return Err(Error::Malformed(
                        "raylight_pucrunch short LZ out of bounds".into(),
                    ));
                }
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            } else {
                let b2 = br.read_checked(1)?;
                if b2 == 0 {
                    let old_esc = esc;
                    esc = read_bits_with_init(&mut br, esc_bits, 0)?;
                    let rest = read_bits_with_init(&mut br, esc_bits_comp, old_esc)?;
                    if out.len() >= target_len {
                        return Err(Error::Malformed(
                            "raylight_pucrunch escaped literal overflows target".into(),
                        ));
                    }
                    out.push((rest & 0xFF) as u8);
                } else {
                    let mut rle_len = read_capped_gamma(&mut br, max_gamma)?;
                    let mut rle_hi = 0u32;
                    if rle_len >= max1_gamma {
                        rle_len = read_bits_with_init(&mut br, 9 - max_gamma, rle_len)? & 0xFF;
                        let hi = read_capped_gamma(&mut br, max_gamma)?;
                        rle_hi = hi.checked_sub(1).ok_or_else(|| {
                            Error::Malformed("raylight_pucrunch RLE hi underflow".into())
                        })?;
                    }
                    let code = read_capped_gamma(&mut br, max_gamma)?;
                    let byte = if code < 0x20 {
                        let idx = (code as usize).checked_sub(1).ok_or_else(|| {
                            Error::Malformed("raylight_pucrunch RLE code 0".into())
                        })?;
                        *header.rle_table.get(idx).ok_or_else(|| {
                            Error::Malformed("raylight_pucrunch RLE index out of bounds".into())
                        })?
                    } else {
                        let v = read_bits_with_init(&mut br, 3, code - 0x20)?;
                        (v & 0xFF) as u8
                    };
                    let total = (((rle_hi as usize) << 8) | (rle_len as usize)) + 1;
                    if out.len() + total > target_len {
                        return Err(Error::Malformed(
                            "raylight_pucrunch RLE run overflows target".into(),
                        ));
                    }
                    out.resize(out.len() + total, byte);
                }
            }
        } else {
            let dist_hi_raw = read_capped_gamma(&mut br, max_gamma)?;
            if dist_hi_raw == eof_code {
                if out.len() != target_len {
                    return Err(Error::Malformed(format!(
                        "raylight_pucrunch size mismatch: decoded {} != header {target_len}",
                        out.len()
                    )));
                }
                let consumed = header_len + br.byte_extent();
                return Ok(DecodeOutcome {
                    bytes: out,
                    consumed,
                });
            }
            let dist_hi_base = dist_hi_raw.checked_sub(1).ok_or_else(|| {
                Error::Malformed("raylight_pucrunch dist_hi underflow".into())
            })?;
            let dist_hi = read_bits_with_init(&mut br, extra_bits, dist_hi_base)? as usize;
            let d_lo = br.read_checked(8)? as usize;
            let dist = (dist_hi << 8) + if d_lo != 0 { 256 - d_lo } else { 256 };
            let length = (val as usize) + 1;
            if dist > out.len() || out.len() + length > target_len {
                return Err(Error::Malformed(
                    "raylight_pucrunch LZ match out of bounds".into(),
                ));
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}

/// Encode raw bytes into a Raylight Studios 9-byte Compact PuCrunch stream.
pub fn encode_raylight_pucrunch(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > 0x00FF_FFFF || data.len() > RAYLIGHT_PUCRUNCH_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "raylight_pucrunch_encode_bytes",
            requested: data.len() as u64,
            limit: RAYLIGHT_PUCRUNCH_MAX_OUTPUT as u64,
        });
    }
    let raw_pu = encode_pucrunch_raw(data)?;
    let hdr = parse_pucrunch_header(&raw_pu)?;
    let payload = &raw_pu[hdr.header_len()..];

    let mut out = Vec::with_capacity(RAYLIGHT_PUCRUNCH_HEADER_LEN + hdr.rle_table.len() + payload.len());
    out.push((data.len() & 0xFF) as u8);
    out.push(((data.len() >> 8) & 0xFF) as u8);
    out.push(((data.len() >> 16) & 0xFF) as u8);
    out.push(hdr.esc);
    out.push(hdr.esc_bits);
    out.push(hdr.max_gamma);
    out.push(hdr.max1_gamma);
    out.push(hdr.extra_bits);
    out.push(hdr.rle_table.len() as u8);
    out.extend_from_slice(&hdr.rle_table);
    out.extend_from_slice(payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raylight_pucrunch_roundtrip() {
        let sample = b"Raylight Blue Roses Compact PuCrunch test payload! ".repeat(16);
        let encoded = encode_raylight_pucrunch(&sample).expect("encode");
        let decoded = decode_raylight_pucrunch(&encoded, RAYLIGHT_PUCRUNCH_MAX_OUTPUT)
            .expect("decode");
        assert_eq!(decoded.consumed, encoded.len());
        assert_eq!(decoded.bytes, sample);
    }

    #[test]
    fn raylight_pucrunch_rejects_bad_header() {
        assert!(decode_raylight_pucrunch(&[0x10, 0x00, 0x00, 0x05, 0x01, 0x08, 0x80, 0x00, 0x00], 1024).is_err());
        assert!(decode_raylight_pucrunch(&[0x10, 0x00, 0x00, 0x00, 0x01, 0x08, 0x40, 0x00, 0x00], 1024).is_err());
    }
}
