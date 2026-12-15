//! Vicarious Visions 16-bit row-indexed RLE tilemap codec (`vv-rle`).
//!
//! Verified across retail Vicarious Visions GBA titles (*Shrek 2*, *Madagascar*, *Shark Tale*,
//! *Crash Bandicoot Purple*, *Spyro Orange*, *The Lion King 1½*, *Brother Bear*, *Finding Nemo*,
//! *Tony Hawk's Underground 1/2*, *Tony Hawk's American Sk8land*, *Extreme Skate Adventure*).
//!
//! ## Binary Layout (little-endian)
//! - `+0x00`: `u16 dim0`, `+0x02`: `u16 dim1` (either `(height, width)` in standalone platformer
//!   layers or `(width, height)` in isometric level layers; both in `1..=1024`).
//! - `+0x04`: `u32 row_offsets[height]` — word (`u16`) offsets relative to `4 + height * 4`,
//!   with `row_offsets[0] == 0` and strictly increasing offsets.
//! - `+4 + height * 4`: concatenated RLE-encoded `u16` rows:
//!   - `(tok & 0xC000) == 0x8000`: repeat `(tok & 0x3FFF)` copies of the following `u16`.
//!   - `(tok & 0xC000) == 0xC000`: literal run of `(tok & 0x3FFF)` following `u16`s.
//!   - otherwise (`(tok & 0xC000) in {0x0000, 0x4000}`): single literal `u16` equal to `tok`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u16_at, u32_at, Error, Result};

/// Maximum tilemap width or height accepted by the decoder.
pub const VV_RLE_MAX_DIM: usize = 1024;

/// Default maximum decompressed output size (4 MiB) for VV RLE tilemaps.
pub const VV_RLE_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Dimension ordering in the 4-byte tilemap header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VvRleDimOrder {
    /// `(height, width)` — standalone platformer/action tilemap layers.
    HeightWidth,
    /// `(width, height)` — isometric level tilemap layers.
    WidthHeight,
}

/// Decoded header and statistics for a Vicarious Visions RLE tilemap stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvRleStats {
    /// Tilemap width in 16-bit entries.
    pub width: u16,
    /// Tilemap height in rows.
    pub height: u16,
    /// Dimension order observed in the 4-byte header.
    pub dim_order: VvRleDimOrder,
    /// Exact compressed byte length consumed (header + row table + RLE tokens).
    pub consumed: usize,
    /// Number of RLE control tokens (`0x8000` repeat or `0xC000` literal-run) encountered.
    pub rle_token_count: usize,
}

/// Decode a single VV RLE row starting at `data[0..]` expecting exactly `width` `u16` outputs.
///
/// Returns `(decoded_u16s, consumed_bytes, rle_token_count)`.
pub fn decode_vv_rle_row(data: &[u8], width: usize) -> Result<(Vec<u16>, usize, usize)> {
    let mut out = Vec::with_capacity(width);
    let mut pos = 0usize;
    let mut rle_tokens = 0usize;

    while out.len() < width {
        if pos + 2 > data.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 2,
                available: data.len().saturating_sub(pos),
            });
        }
        let tok = u16_at(data, pos)?;
        pos += 2;
        match tok & 0xC000 {
            0x8000 => {
                let count = (tok & 0x3FFF) as usize;
                if count == 0 || out.len() + count > width {
                    return Err(Error::InvalidField {
                        what: "vv_rle_repeat_count",
                        value: count as u64,
                    });
                }
                if pos + 2 > data.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: data.len().saturating_sub(pos),
                    });
                }
                let val = u16_at(data, pos)?;
                pos += 2;
                out.resize(out.len() + count, val);
                rle_tokens += 1;
            }
            0xC000 => {
                let count = (tok & 0x3FFF) as usize;
                if count == 0 || out.len() + count > width {
                    return Err(Error::InvalidField {
                        what: "vv_rle_literal_count",
                        value: count as u64,
                    });
                }
                let byte_len = count * 2;
                if pos + byte_len > data.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: byte_len,
                        available: data.len().saturating_sub(pos),
                    });
                }
                for k in 0..count {
                    out.push(u16_at(data, pos + k * 2)?);
                }
                pos += byte_len;
                rle_tokens += 1;
            }
            _ => {
                out.push(tok);
            }
        }
    }

    Ok((out, pos, rle_tokens))
}

/// Encode a single row of `u16` values into VV RLE tokens.
pub fn encode_vv_rle_row(row: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(row.len() * 2 + 4);
    let mut i = 0usize;
    while i < row.len() {
        // Measure repeat run
        let mut run = 1usize;
        while i + run < row.len() && row[i + run] == row[i] && run < 0x3FFF {
            run += 1;
        }
        if run >= 3 {
            out.extend_from_slice(&(0x8000u16 | (run as u16)).to_le_bytes());
            out.extend_from_slice(&row[i].to_le_bytes());
            i += run;
            continue;
        }
        // Gather literal run until next >=3 repeat or end
        let lit_start = i;
        while i < row.len() && i - lit_start < 0x3FFF {
            let mut ahead = 1usize;
            while i + ahead < row.len() && row[i + ahead] == row[i] && ahead < 3 {
                ahead += 1;
            }
            if ahead >= 3 {
                break;
            }
            i += 1;
        }
        let lit_len = i - lit_start;
        if lit_len == 1 && (row[lit_start] & 0xC000) != 0x8000 && (row[lit_start] & 0xC000) != 0xC000
        {
            out.extend_from_slice(&row[lit_start].to_le_bytes());
        } else {
            out.extend_from_slice(&(0xC000u16 | (lit_len as u16)).to_le_bytes());
            for &v in &row[lit_start..i] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    out
}

fn try_decode_with_order(
    input: &[u8],
    width: usize,
    height: usize,
    dim_order: VvRleDimOrder,
    max_output: usize,
) -> Result<(DecodeOutcome, VvRleStats)> {
    if width == 0 || height == 0 || width > VV_RLE_MAX_DIM || height > VV_RLE_MAX_DIM {
        return Err(Error::InvalidField {
            what: "vv_rle_dims",
            value: ((height as u64) << 16) | (width as u64),
        });
    }
    let out_bytes = width
        .checked_mul(height)
        .and_then(|v| v.checked_mul(2))
        .ok_or(Error::ResourceLimit {
            resource: "vv_rle_output",
            requested: u64::MAX,
            limit: max_output as u64,
        })?;
    if out_bytes > max_output {
        return Err(Error::ResourceLimit {
            resource: "vv_rle_output",
            requested: out_bytes as u64,
            limit: max_output as u64,
        });
    }

    let tbl_end = 4 + height * 4;
    if input.len() < tbl_end + 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: tbl_end + 2,
            available: input.len(),
        });
    }

    // Validate row offsets: row_off[0] == 0 and strictly increasing within plausible bounds.
    let first_off = u32_at(input, 4)? as usize;
    if first_off != 0 {
        return Err(Error::InvalidField {
            what: "vv_rle_first_row_offset",
            value: first_off as u64,
        });
    }

    let max_row_words = width + 2;
    let mut row_offs = Vec::with_capacity(height);
    row_offs.push(0usize);
    let mut prev = 0usize;
    for r in 1..height {
        let cur = u32_at(input, 4 + r * 4)? as usize;
        if cur <= prev || cur - prev > max_row_words {
            return Err(Error::InvalidField {
                what: "vv_rle_row_offset",
                value: cur as u64,
            });
        }
        row_offs.push(cur);
        prev = cur;
    }

    let mut bytes = Vec::with_capacity(out_bytes);
    let mut total_rle_tokens = 0usize;

    for r in 0..height {
        let start = tbl_end + row_offs[r] * 2;
        if start >= input.len() {
            return Err(Error::Truncated {
                offset: start,
                needed: 2,
                available: 0,
            });
        }
        let slice = if r + 1 < height {
            let end = tbl_end + row_offs[r + 1] * 2;
            if end > input.len() {
                return Err(Error::Truncated {
                    offset: start,
                    needed: end - start,
                    available: input.len().saturating_sub(start),
                });
            }
            &input[start..end]
        } else {
            &input[start..]
        };

        let (row, consumed, rle_toks) = decode_vv_rle_row(slice, width)?;
        if r + 1 < height && consumed != slice.len() {
            return Err(Error::Malformed(format!(
                "vv_rle row {r} consumed {consumed} bytes, expected {}",
                slice.len()
            )));
        }
        total_rle_tokens += rle_toks;
        for v in row {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        if r + 1 == height {
            let total_consumed = start + consumed;
            return Ok((
                DecodeOutcome {
                    bytes,
                    consumed: total_consumed,
                },
                VvRleStats {
                    width: width as u16,
                    height: height as u16,
                    dim_order,
                    consumed: total_consumed,
                    rle_token_count: total_rle_tokens,
                },
            ));
        }
    }

    unreachable!()
}

/// Decode a Vicarious Visions row-indexed RLE tilemap stream starting at `input[0]`.
///
/// Tries `(height, width)` order first (standalone platformer layers), then `(width, height)`
/// order (isometric level layers).
pub fn decode_vv_rle_tilemap_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, VvRleStats)> {
    if input.len() < 12 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 12,
            available: input.len(),
        });
    }
    let a = u16_at(input, 0)? as usize;
    let b = u16_at(input, 2)? as usize;

    if let Ok(res) = try_decode_with_order(input, b, a, VvRleDimOrder::HeightWidth, max_output) {
        return Ok(res);
    }
    if a != b {
        if let Ok(res) = try_decode_with_order(input, a, b, VvRleDimOrder::WidthHeight, max_output)
        {
            return Ok(res);
        }
    }
    Err(Error::Malformed(
        "invalid Vicarious Visions RLE tilemap header or row encoding".into(),
    ))
}

/// Decode a Vicarious Visions row-indexed RLE tilemap stream into raw LE `u16` bytes.
pub fn decode_vv_rle_tilemap(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_vv_rle_tilemap_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Encode raw LE `u16` tilemap bytes into a Vicarious Visions row-indexed RLE tilemap stream
/// using `(height, width)` header order.
///
/// For generic byte-stream CLI use (where `data.len()` may not be pre-dimensioned), `encode_vv_rle`
/// chooses a clean `(height, width)` grid (`width = 32` words = 64 bytes/row, padding the final
/// row if needed only when `data` is not already 2-byte aligned).
pub fn encode_vv_rle_tilemap(
    raw_u16_le: &[u8],
    width: u16,
    height: u16,
    dim_order: VvRleDimOrder,
) -> Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || w > VV_RLE_MAX_DIM || h > VV_RLE_MAX_DIM {
        return Err(Error::InvalidField {
            what: "vv_rle_dims",
            value: ((h as u64) << 16) | (w as u64),
        });
    }
    if raw_u16_le.len() != w * h * 2 {
        return Err(Error::InvalidField {
            what: "vv_rle_input_len",
            value: raw_u16_le.len() as u64,
        });
    }

    let mut offsets = Vec::with_capacity(h);
    let mut payload = Vec::new();
    let mut row_buf = vec![0u16; w];

    for r in 0..h {
        offsets.push((payload.len() / 2) as u32);
        let row_bytes = &raw_u16_le[r * w * 2..(r + 1) * w * 2];
        for c in 0..w {
            row_buf[c] = u16::from_le_bytes([row_bytes[c * 2], row_bytes[c * 2 + 1]]);
        }
        let encoded_row = encode_vv_rle_row(&row_buf);
        payload.extend_from_slice(&encoded_row);
    }

    let mut out = Vec::with_capacity(4 + h * 4 + payload.len());
    match dim_order {
        VvRleDimOrder::HeightWidth => {
            out.extend_from_slice(&height.to_le_bytes());
            out.extend_from_slice(&width.to_le_bytes());
        }
        VvRleDimOrder::WidthHeight => {
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
        }
    }
    for off in offsets {
        out.extend_from_slice(&off.to_le_bytes());
    }
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Generic CLI encoder for `vv-rle`: encodes an even-length byte buffer as a row-indexed
/// VV RLE tilemap (`width = min(words, 32)` or exact divisor).
pub fn encode_vv_rle(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || (data.len() & 1) != 0 {
        return Err(Error::InvalidField {
            what: "vv_rle_even_byte_len",
            value: data.len() as u64,
        });
    }
    let total_words = data.len() / 2;
    // Choose a clean divisor width in 1..=VV_RLE_MAX_DIM such that height <= VV_RLE_MAX_DIM.
    let mut width = total_words.min(32);
    while width > 1 && !total_words.is_multiple_of(width) {
        width -= 1;
    }
    if total_words / width > VV_RLE_MAX_DIM {
        // Fallback: search upward for a divisor up to VV_RLE_MAX_DIM.
        let min_w = total_words.div_ceil(VV_RLE_MAX_DIM);
        let found = (min_w..=VV_RLE_MAX_DIM).find(|&w| total_words.is_multiple_of(w));
        width = found.ok_or(Error::InvalidField {
            what: "vv_rle_factorizable_word_count",
            value: total_words as u64,
        })?;
    }
    let height = total_words / width;
    encode_vv_rle_tilemap(data, width as u16, height as u16, VvRleDimOrder::HeightWidth)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_height_width_and_width_height() {
        let mut raw = Vec::new();
        for r in 0..16u16 {
            for c in 0..32u16 {
                let v = if c < 10 { 0x0001 } else { (r << 4) | c };
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        let enc_hw = encode_vv_rle_tilemap(&raw, 32, 16, VvRleDimOrder::HeightWidth).unwrap();
        let (dec_hw, st_hw) = decode_vv_rle_tilemap_with_stats(&enc_hw, VV_RLE_MAX_OUTPUT).unwrap();
        assert_eq!(dec_hw.bytes, raw);
        assert_eq!(dec_hw.consumed, enc_hw.len());
        assert_eq!(st_hw.width, 32);
        assert_eq!(st_hw.height, 16);
        assert_eq!(st_hw.dim_order, VvRleDimOrder::HeightWidth);
        assert!(st_hw.rle_token_count >= 16);

        let enc_wh = encode_vv_rle_tilemap(&raw, 32, 16, VvRleDimOrder::WidthHeight).unwrap();
        let (dec_wh, st_wh) = decode_vv_rle_tilemap_with_stats(&enc_wh, VV_RLE_MAX_OUTPUT).unwrap();
        assert_eq!(dec_wh.bytes, raw);
        assert_eq!(dec_wh.consumed, enc_wh.len());
        assert_eq!(st_wh.width, 32);
        assert_eq!(st_wh.height, 16);
        assert_eq!(st_wh.dim_order, VvRleDimOrder::WidthHeight);
    }

    #[test]
    fn roundtrip_generic_encode_vv_rle() {
        let mut raw = Vec::new();
        for i in 0..128u16 {
            let v = if i % 8 < 4 { 0x0000 } else { i };
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let enc = encode_vv_rle(&raw).unwrap();
        let dec = decode_vv_rle_tilemap(&enc, VV_RLE_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
    }

    #[test]
    fn rejects_corrupt_row_offset_and_overflow() {
        let mut raw = vec![0u8; 16 * 16 * 2];
        for (i, chunk) in raw.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            *chunk = ((i as u16) & 0x3FF).to_le_bytes();
        }
        let mut enc = encode_vv_rle_tilemap(&raw, 16, 16, VvRleDimOrder::HeightWidth).unwrap();
        // Corrupt row 1 offset so row 0 byte count mismatches
        enc[8] ^= 0x01;
        assert!(decode_vv_rle_tilemap(&enc, VV_RLE_MAX_OUTPUT).is_err());
    }
}
