//! `"NSP8"` reverse-order LZ + RLE codec (`compress.nsp8`).
//!
//! Wire format (12-byte little-endian header, 4-byte aligned in ROM):
//! - `0x00..0x04`: magic `b"NSP8"`
//! - `0x04..0x08`: `u32` LE `block_size` (total block span is `4 + block_size` bytes)
//! - `0x08..0x0C`: `u32` LE `mode`:
//!   - `0`: 16-bit unit stream (14-bit count, 2-byte units)
//!   - `1`: 8-bit unit stream (6-bit count, 1-byte units)
//!   - `4`: 16-bit inter-frame delta stream (same framing as mode `0`, may reference prior frame)
//! - `0x0C..4+block_size`: reverse-order token stream walked from `end - unit` down to `0x0C`:
//!   - `0x00` / `0x0000`: raw literal run of `count` units (stored in forward order immediately
//!     preceding the token)
//!   - `0x40` / `0x4000`: RLE fill of `count` copies of the preceding unit
//!   - `0x80` / `0x8000`: forward back-reference of `count` units from `u16` LE unit index `src`
//!     (written backwards into `[dst..dst+count]`, allowing overlapping tail copies when
//!     `src > dst && src + count <= total_units`)
//!   - `0xC0` / `0xC000`: reversed back-reference of `count` units from `u16` LE unit index `src`
//!     (`dst[i] = buf[src + count - 1 - i]`, requiring `src >= dst + count && src + count <= total_units`)

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte magic tag for NSP8 streams.
pub const MAGIC_NSP8: [u8; 4] = *b"NSP8";

/// Byte length of the NSP8 header (`b"NSP8"`, `u32 block_size`, `u32 mode`).
pub const NSP8_HEADER_LEN: usize = 12;

/// Default maximum decompressed output size (4 MiB).
pub const NSP8_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// NSP8 stream unit width / framing mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nsp8Mode {
    /// Mode `0`: self-contained 16-bit unit stream.
    Word16 = 0,
    /// Mode `1`: self-contained 8-bit unit stream.
    Byte8 = 1,
    /// Mode `4`: 16-bit inter-frame delta stream (span-validated; requires prior frame to decode).
    DeltaWord16 = 4,
}

impl Nsp8Mode {
    /// Unit size in bytes (`1` for mode `1`, `2` for modes `0` and `4`).
    #[must_use]
    pub const fn unit_bytes(self) -> usize {
        match self {
            Self::Byte8 => 1,
            Self::Word16 | Self::DeltaWord16 => 2,
        }
    }

    /// Parse raw `u32` header mode value.
    #[must_use]
    pub const fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Word16),
            1 => Some(Self::Byte8),
            4 => Some(Self::DeltaWord16),
            _ => None,
        }
    }
}

/// Parsed 12-byte NSP8 header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nsp8Header {
    /// Raw `block_size` field at `+4` (`total_size = 4 + block_size`).
    pub block_size: u32,
    /// Stream mode (`0`, `1`, or `4`).
    pub mode: Nsp8Mode,
    /// Total byte span of the NSP8 block (`4 + block_size`).
    pub total_size: usize,
}

/// Structural validation and decode statistics for an NSP8 block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nsp8Stats {
    /// Parsed header fields.
    pub header: Nsp8Header,
    /// Decompressed output size in bytes (`total_units * unit_bytes`).
    pub decoded_len: usize,
    /// Number of reverse-order tokens in the stream.
    pub op_count: usize,
    /// Exact consumed byte length (`header.total_size`).
    pub consumed: usize,
}

/// Parse and validate the 12-byte NSP8 header at `input[0..12]`.
pub fn parse_nsp8_header(input: &[u8]) -> Result<Nsp8Header> {
    if input.len() < NSP8_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: NSP8_HEADER_LEN,
            available: input.len(),
        });
    }
    if input[..4] != MAGIC_NSP8 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(MAGIC_NSP8),
            found: u32::from_le_bytes([input[0], input[1], input[2], input[3]]),
        });
    }
    let block_size = u32::from_le_bytes([input[4], input[5], input[6], input[7]]);
    let raw_mode = u32::from_le_bytes([input[8], input[9], input[10], input[11]]);
    let mode = Nsp8Mode::from_u32(raw_mode).ok_or(Error::InvalidField {
        what: "NSP8 mode",
        value: u64::from(raw_mode),
    })?;
    if block_size <= 8 {
        return Err(Error::InvalidField {
            what: "NSP8 block_size",
            value: u64::from(block_size),
        });
    }
    let total_size = 4usize
        .checked_add(block_size as usize)
        .ok_or(Error::InvalidField {
            what: "NSP8 total_size overflow",
            value: u64::from(block_size),
        })?;
    if total_size > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_size,
            available: input.len(),
        });
    }
    let payload_len = total_size - NSP8_HEADER_LEN;
    if !payload_len.is_multiple_of(mode.unit_bytes()) {
        return Err(Error::InvalidField {
            what: "NSP8 payload alignment",
            value: payload_len as u64,
        });
    }
    Ok(Nsp8Header {
        block_size,
        mode,
        total_size,
    })
}

/// Quick structural probe for an NSP8 header at `input[0..]`.
#[must_use]
pub fn detect_nsp8(input: &[u8]) -> bool {
    parse_nsp8_header(input).is_ok()
}

#[derive(Clone, Copy)]
enum Nsp8Op {
    /// Raw literal run: `(payload_slice_start, count_units)`.
    Lit(usize, usize),
    /// RLE fill: `(value_slice_start, count_units)`.
    Rle(usize, usize),
    /// Forward backref: `(src_unit_index, count_units)`.
    Fwd(usize, usize),
    /// Reversed backref: `(src_unit_index, count_units)`.
    Rev(usize, usize),
}

fn parse_ops(
    input: &[u8],
    header: Nsp8Header,
    max_output: usize,
) -> Result<(Vec<Nsp8Op>, usize)> {
    let unit = header.mode.unit_bytes();
    let payload_start = NSP8_HEADER_LEN;
    let payload_end = header.total_size;
    let mut pos = payload_end; // exclusive cursor walking down to payload_start
    let mut ops = Vec::new();
    let mut total_units = 0usize;

    while pos > payload_start {
        if pos - payload_start < unit {
            return Err(Error::InvalidField {
                what: "NSP8 token underflow",
                value: (pos - payload_start) as u64,
            });
        }
        pos -= unit;

        let (op_code, cnt) = if unit == 1 {
            let tok = input[pos];
            (tok >> 6, usize::from(tok & 0x3F))
        } else {
            let tok = u16::from_le_bytes([input[pos], input[pos + 1]]);
            ((tok >> 14) as u8, usize::from(tok & 0x3FFF))
        };

        if cnt == 0 {
            return Err(Error::InvalidField {
                what: "NSP8 zero token count",
                value: 0,
            });
        }

        match op_code {
            0 => {
                let bytes_needed = cnt.checked_mul(unit).ok_or(Error::InvalidField {
                    what: "NSP8 literal length overflow",
                    value: cnt as u64,
                })?;
                if pos - payload_start < bytes_needed {
                    return Err(Error::InvalidField {
                        what: "NSP8 literal underflow",
                        value: bytes_needed as u64,
                    });
                }
                pos -= bytes_needed;
                ops.push(Nsp8Op::Lit(pos, cnt));
            }
            1 => {
                if pos - payload_start < unit {
                    return Err(Error::InvalidField {
                        what: "NSP8 RLE underflow",
                        value: unit as u64,
                    });
                }
                pos -= unit;
                ops.push(Nsp8Op::Rle(pos, cnt));
            }
            2 | 3 => {
                if pos - payload_start < 2 {
                    return Err(Error::InvalidField {
                        what: "NSP8 backref offset underflow",
                        value: 2,
                    });
                }
                pos -= 2;
                let src = usize::from(u16::from_le_bytes([input[pos], input[pos + 1]]));
                if op_code == 2 {
                    ops.push(Nsp8Op::Fwd(src, cnt));
                } else {
                    ops.push(Nsp8Op::Rev(src, cnt));
                }
            }
            _ => unreachable!(),
        }

        total_units = total_units.checked_add(cnt).ok_or(Error::InvalidField {
            what: "NSP8 decoded unit count overflow",
            value: cnt as u64,
        })?;
        let decoded_bytes = total_units.saturating_mul(unit);
        if decoded_bytes > max_output {
            return Err(Error::InvalidField {
                what: "NSP8 decoded size exceeds limit",
                value: decoded_bytes as u64,
            });
        }
    }

    if pos != payload_start || total_units == 0 {
        return Err(Error::InvalidField {
            what: "NSP8 landing offset",
            value: pos as u64,
        });
    }

    // Validate backref bounds across all ops.
    let mut write_pos = total_units;
    for &op in &ops {
        match op {
            Nsp8Op::Lit(_, cnt) | Nsp8Op::Rle(_, cnt) => {
                write_pos -= cnt;
            }
            Nsp8Op::Fwd(src, cnt) => {
                write_pos -= cnt;
                let end_ok = src.checked_add(cnt).is_some_and(|e| e <= total_units);
                let causal_ok = match header.mode {
                    Nsp8Mode::DeltaWord16 => true,
                    Nsp8Mode::Word16 | Nsp8Mode::Byte8 => src > write_pos,
                };
                if !end_ok || !causal_ok {
                    return Err(Error::InvalidField {
                        what: "NSP8 forward backref",
                        value: src as u64,
                    });
                }
            }
            Nsp8Op::Rev(src, cnt) => {
                write_pos -= cnt;
                let end_ok = src.checked_add(cnt).is_some_and(|e| e <= total_units);
                let causal_ok = match header.mode {
                    Nsp8Mode::DeltaWord16 => true,
                    Nsp8Mode::Word16 | Nsp8Mode::Byte8 => src >= write_pos + cnt,
                };
                if !end_ok || !causal_ok {
                    return Err(Error::InvalidField {
                        what: "NSP8 reversed backref",
                        value: src as u64,
                    });
                }
            }
        }
    }

    Ok((ops, total_units))
}

/// Strictly validate any NSP8 stream (modes `0`, `1`, and `4`) without requiring a prior frame.
pub fn validate_nsp8_stream(input: &[u8], max_output: usize) -> Result<Nsp8Stats> {
    let max_output = max_output.min(NSP8_MAX_OUTPUT);
    let header = parse_nsp8_header(input)?;
    let (ops, total_units) = parse_ops(input, header, max_output)?;
    Ok(Nsp8Stats {
        header,
        decoded_len: total_units * header.mode.unit_bytes(),
        op_count: ops.len(),
        consumed: header.total_size,
    })
}

/// Decode a self-contained NSP8 stream (mode `0` or `1`) starting at `input[0]`.
///
/// Mode `4` (inter-frame delta) requires a prior frame buffer and returns an error here;
/// use [`validate_nsp8_stream`] to validate and measure mode-`4` spans.
pub fn decode_nsp8_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, Nsp8Stats)> {
    let max_output = max_output.min(NSP8_MAX_OUTPUT);
    let header = parse_nsp8_header(input)?;
    if header.mode == Nsp8Mode::DeltaWord16 {
        return Err(Error::InvalidField {
            what: "NSP8 mode 4 requires prior frame",
            value: 4,
        });
    }
    let (ops, total_units) = parse_ops(input, header, max_output)?;
    let unit = header.mode.unit_bytes();
    let decoded_len = total_units * unit;
    let mut out = vec![0u8; decoded_len];

    let mut write_pos = total_units;
    for &op in &ops {
        match op {
            Nsp8Op::Lit(start, cnt) => {
                write_pos -= cnt;
                let dst_b = write_pos * unit;
                let len_b = cnt * unit;
                out[dst_b..dst_b + len_b].copy_from_slice(&input[start..start + len_b]);
            }
            Nsp8Op::Rle(start, cnt) => {
                write_pos -= cnt;
                if unit == 1 {
                    let val = input[start];
                    out[write_pos..write_pos + cnt].fill(val);
                } else {
                    let lo = input[start];
                    let hi = input[start + 1];
                    for i in 0..cnt {
                        let dst_b = (write_pos + i) * 2;
                        out[dst_b] = lo;
                        out[dst_b + 1] = hi;
                    }
                }
            }
            Nsp8Op::Fwd(src, cnt) => {
                write_pos -= cnt;
                if unit == 1 {
                    for i in (0..cnt).rev() {
                        out[write_pos + i] = out[src + i];
                    }
                } else {
                    for i in (0..cnt).rev() {
                        let s = (src + i) * 2;
                        let d = (write_pos + i) * 2;
                        out[d] = out[s];
                        out[d + 1] = out[s + 1];
                    }
                }
            }
            Nsp8Op::Rev(src, cnt) => {
                write_pos -= cnt;
                if unit == 1 {
                    for i in 0..cnt {
                        out[write_pos + i] = out[src + cnt - 1 - i];
                    }
                } else {
                    for i in 0..cnt {
                        let s = (src + cnt - 1 - i) * 2;
                        let d = (write_pos + i) * 2;
                        out[d] = out[s];
                        out[d + 1] = out[s + 1];
                    }
                }
            }
        }
    }

    let stats = Nsp8Stats {
        header,
        decoded_len,
        op_count: ops.len(),
        consumed: header.total_size,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: header.total_size,
        },
        stats,
    ))
}

/// Decode a self-contained NSP8 stream (mode `0` or `1`) starting at `input[0]`.
pub fn decode_nsp8(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_nsp8_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// Encode uncompressed bytes into a valid NSP8 stream (mode `0` or `1`).
pub fn encode_nsp8(data: &[u8], mode: Nsp8Mode) -> Result<Vec<u8>> {
    if mode == Nsp8Mode::DeltaWord16 {
        return Err(Error::InvalidField {
            what: "NSP8 encode mode",
            value: 4,
        });
    }
    let unit = mode.unit_bytes();
    if data.is_empty() || data.len() > NSP8_MAX_OUTPUT || !data.len().is_multiple_of(unit) {
        return Err(Error::InvalidField {
            what: "NSP8 encode input length",
            value: data.len() as u64,
        });
    }

    let total_units = data.len() / unit;
    let max_cnt = if unit == 1 { 63usize } else { 16383usize };
    let unit_eq = |a: usize, b: usize| -> bool {
        if unit == 1 {
            data[a] == data[b]
        } else {
            data[a * 2] == data[b * 2] && data[a * 2 + 1] == data[b * 2 + 1]
        }
    };

    // Emit chunks in decode order (walking backwards from total_units down to 0).
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut lit_buf: Vec<usize> = Vec::new(); // unit indices stored in reverse collection order

    let flush_lits = |lit_buf: &mut Vec<usize>, chunks: &mut Vec<Vec<u8>>| {
        if lit_buf.is_empty() {
            return;
        }
        // lit_buf collected indices from high to low; reversing gives forward order.
        let cnt = lit_buf.len();
        let mut chunk = Vec::with_capacity(cnt * unit + unit);
        for &u_idx in lit_buf.iter().rev() {
            let b = u_idx * unit;
            chunk.extend_from_slice(&data[b..b + unit]);
        }
        if unit == 1 {
            chunk.push(cnt as u8);
        } else {
            chunk.extend_from_slice(&(cnt as u16).to_le_bytes());
        }
        chunks.push(chunk);
        lit_buf.clear();
    };

    let mut write_pos = total_units;
    while write_pos > 0 {
        // 1. Check RLE run ending at write_pos - 1
        let mut rle_len = 1usize;
        let max_rle = write_pos.min(max_cnt);
        while rle_len < max_rle && unit_eq(write_pos - 1 - rle_len, write_pos - 1) {
            rle_len += 1;
        }

        // 2. Check non-overlapping forward backref in already-written tail [write_pos..total_units]
        let mut best_match_len = 0usize;
        let mut best_match_src = 0usize;
        let min_match = if unit == 1 { 4usize } else { 3usize };
        let search_limit = total_units.min(65536);
        if write_pos < search_limit && write_pos >= min_match {
            let max_m = write_pos.min(max_cnt);
            // Bounded scan over already-written tail
            let scan_end = (write_pos + 2048).min(search_limit);
            for cand_end in (write_pos + min_match)..=scan_end {
                let mut l = 0usize;
                let cap = max_m.min(cand_end - write_pos);
                while l < cap && unit_eq(write_pos - 1 - l, cand_end - 1 - l) {
                    l += 1;
                }
                if l >= min_match && l > best_match_len {
                    let src = cand_end - l;
                    if src <= 0xFFFF && src + l <= total_units && src > write_pos - l {
                        best_match_len = l;
                        best_match_src = src;
                        if l == max_m {
                            break;
                        }
                    }
                }
            }
        }

        if rle_len >= 3 && rle_len >= best_match_len {
            flush_lits(&mut lit_buf, &mut chunks);
            let mut chunk = Vec::with_capacity(unit * 2);
            let b = (write_pos - 1) * unit;
            chunk.extend_from_slice(&data[b..b + unit]);
            if unit == 1 {
                chunk.push(0x40 | (rle_len as u8));
            } else {
                chunk.extend_from_slice(&(0x4000u16 | (rle_len as u16)).to_le_bytes());
            }
            chunks.push(chunk);
            write_pos -= rle_len;
        } else if best_match_len >= min_match {
            flush_lits(&mut lit_buf, &mut chunks);
            let mut chunk = Vec::with_capacity(2 + unit);
            chunk.extend_from_slice(&(best_match_src as u16).to_le_bytes());
            if unit == 1 {
                chunk.push(0x80 | (best_match_len as u8));
            } else {
                chunk.extend_from_slice(&(0x8000u16 | (best_match_len as u16)).to_le_bytes());
            }
            chunks.push(chunk);
            write_pos -= best_match_len;
        } else {
            write_pos -= 1;
            lit_buf.push(write_pos);
            if lit_buf.len() == max_cnt {
                flush_lits(&mut lit_buf, &mut chunks);
            }
        }
    }
    flush_lits(&mut lit_buf, &mut chunks);

    let payload_len: usize = chunks.iter().map(Vec::len).sum();
    let block_size = (8 + payload_len) as u32;
    let mut out = Vec::with_capacity(NSP8_HEADER_LEN + payload_len);
    out.extend_from_slice(&MAGIC_NSP8);
    out.extend_from_slice(&block_size.to_le_bytes());
    out.extend_from_slice(&(mode as u32).to_le_bytes());
    for chunk in chunks.into_iter().rev() {
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mode0_and_mode1() {
        let mut data = Vec::new();
        for i in 0..40u8 {
            data.extend_from_slice(&[0x10, 0x20, 0x30, 0x40, i, 0x00, 0x00, 0x00, 0x00, 0x55]);
        }
        // Mode 1 (8-bit)
        let enc1 = encode_nsp8(&data, Nsp8Mode::Byte8).unwrap();
        assert!(detect_nsp8(&enc1));
        assert!(enc1.len() < data.len());
        let (dec1, stats1) = decode_nsp8_with_stats(&enc1, NSP8_MAX_OUTPUT).unwrap();
        assert_eq!(dec1.bytes, data);
        assert_eq!(dec1.consumed, enc1.len());
        assert_eq!(stats1.decoded_len, data.len());

        // Mode 0 (16-bit)
        let enc0 = encode_nsp8(&data, Nsp8Mode::Word16).unwrap();
        assert!(detect_nsp8(&enc0));
        let (dec0, stats0) = decode_nsp8_with_stats(&enc0, NSP8_MAX_OUTPUT).unwrap();
        assert_eq!(dec0.bytes, data);
        assert_eq!(dec0.consumed, enc0.len());
        assert_eq!(stats0.decoded_len, data.len());
    }

    #[test]
    fn decodes_reversed_and_overlapping_backrefs() {
        // Hand-crafted mode 1 stream with LIT + REV + overlapping FWD:
        // Output 8 bytes: [0x11, 0x22, 0x11, 0x22, 0xDD, 0xCC, 0xCC, 0xDD]
        // Walk backwards from 8:
        //   Op 0: LIT 2 at [6..8] = [0xCC, 0xDD] -> bytes [0xCC, 0xDD, 0x02]
        //   Op 1: REV 2 at [4..6] from src=6 ([0xCC, 0xDD] reversed -> [0xDD, 0xCC]) -> [0x06, 0x00, 0xC2]
        //   Op 2: LIT 2 at [2..4] = [0x11, 0x22] -> [0x11, 0x22, 0x02]
        //   Op 3: FWD 2 at [0..2] from src=2 -> [0x02, 0x00, 0x82]
        let payload: Vec<u8> = vec![
            0x02, 0x00, 0x82, // Op 3
            0x11, 0x22, 0x02, // Op 2
            0x06, 0x00, 0xC2, // Op 1
            0xCC, 0xDD, 0x02, // Op 0
        ];
        let mut stream = Vec::new();
        stream.extend_from_slice(&MAGIC_NSP8);
        stream.extend_from_slice(&((8 + payload.len()) as u32).to_le_bytes());
        stream.extend_from_slice(&1u32.to_le_bytes());
        stream.extend_from_slice(&payload);

        let dec = decode_nsp8(&stream, NSP8_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, vec![0x11, 0x22, 0x11, 0x22, 0xDD, 0xCC, 0xCC, 0xDD]);
    }

    #[test]
    fn validates_mode4_span_and_rejects_invalid() {
        // Minimal mode 4 stream: single FWD 4 units from src=0
        let payload = [0x00u8, 0x00, 0x04, 0x80];
        let mut stream = Vec::new();
        stream.extend_from_slice(&MAGIC_NSP8);
        stream.extend_from_slice(&((8 + payload.len()) as u32).to_le_bytes());
        stream.extend_from_slice(&4u32.to_le_bytes());
        stream.extend_from_slice(&payload);

        let stats = validate_nsp8_stream(&stream, NSP8_MAX_OUTPUT).unwrap();
        assert_eq!(stats.header.mode, Nsp8Mode::DeltaWord16);
        assert_eq!(stats.decoded_len, 8);
        assert_eq!(stats.consumed, stream.len());
        assert!(decode_nsp8(&stream, NSP8_MAX_OUTPUT).is_err());
        assert!(validate_nsp8_stream(b"NSP8\x00\x00\x00\x00\x00\x00\x00\x00", NSP8_MAX_OUTPUT).is_err());
    }
}
