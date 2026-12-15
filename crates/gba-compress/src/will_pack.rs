//! Will / comm-010 / Battle B-Daman 4-method compression codec (`compress.will-pack`).
//!
//! Clean-room reverse-engineered from *Battle B-Daman - Fire Spirits!* (`BBME`, dispatcher
//! `0x08003740`, Method 1 `0x080C2B28`, Method 2 `0x080C1930`, Method 3 `0x080C2A24`) and
//! *Legend of Dynamic - Goushouden* (`AVDJ`, 32-bit dispatcher `0x08000F58`, 16-bit dispatcher
//! `0x08000E94`, Method 1 `0x08002E64`, Method 2 `0x08006538`, Method 3 `0x08001D70`).
//!
//! ## Framing
//! - **32-bit header (`Header32`):**
//!   - `input[0..3]`: 24-bit little-endian uncompressed byte size (`orig_size`).
//!   - `input[3]`: compression method (`0` = Raw, `1` = 16-bit LZSS, `2` = Raw LHA `-lh5-`,
//!     `3` = MSB-first bit-packed LZ77).
//! - **16-bit header (`Header16`):**
//!   - `u16_le = input[0] | (input[1] << 8)`:
//!   - `orig_size = u16_le & 0x3FFF`, `method = u16_le >> 14`.
//!
//! ## Compression Methods
//! - **Method 0 (`Raw`):** `orig_size` verbatim uncompressed bytes.
//! - **Method 1 (`Lzss16`):** Preceded by `param` (`u32_le` in `Header32`, `u16_le` in `Header16`)
//!   with `param <= 4`. Ring buffer of `win = 0x1000 >> param` 16-bit halfwords initialized to
//!   `0`, initial write position `win - ((8 << param) + 2)`. Each command byte `b0`:
//!   - `b0 < 0x80`: copy `b0` literal 16-bit LE halfwords.
//!   - `b0 >= 0x80`: read `b1`; `len_mask = (8 << param) - 1`, `pos_mask = !len_mask`;
//!     `src = (b0 & 0x7F) | ((b1 & pos_mask) << (4 - param))`, `len = (b1 & len_mask) + 3`
//!     halfwords copied from `ring[(src + i) & (win - 1)]`.
//! - **Method 2 (`Lh5`):** Headerless LHA `-lh5-` (8 KiB canonical-Huffman LZSS) payload.
//! - **Method 3 (`BitLz77`):** MSB-first bitstream:
//!   - `1`: 8-bit literal byte.
//!   - `00`: 1-byte backreference at `dist = read_bits(5) + 1`.
//!   - `01`: tiered backreference length & distance:
//!     - `v = read_bits(2)`: if `v < 3`, `len = v + 2`, `dist = read_bits(8) + 1`;
//!     - else `v = read_bits(4)`: if `v < 15`, `len = v + 5`, `dist = read_bits(9) + 1`;
//!     - else `v = read_bits(8)`: if `v < 255`, `len = v + 20`, `dist = read_bits(10) + 1`;
//!     - else `len = read_bits(12) + 0x113`, `dist = read_bits(11) + 1`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

use crate::lha_lh5::decode_lh5_raw_with_consumed;

/// Maximum uncompressed output accepted by default (`1 MiB`).
pub const WILL_PACK_MAX_OUTPUT: usize = 1024 * 1024;

/// 32-bit header length in bytes.
pub const WILL_PACK_HEADER32_LEN: usize = 4;

/// 16-bit header length in bytes.
pub const WILL_PACK_HEADER16_LEN: usize = 2;

/// Header framing variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WillPackHeaderKind {
    /// 32-bit header (`<u24_le size><u8 method>`).
    Header32,
    /// 16-bit header (`<u16_le: size14 | (method << 14)>`).
    Header16,
}

/// Supported Will-Pack compression methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WillPackMethod {
    /// Method 0: stored uncompressed.
    Raw,
    /// Method 1: parameterized 16-bit halfword LZSS (`param` in `0..=4`).
    Lzss16,
    /// Method 2: headerless LHA `-lh5-` (8 KiB canonical-Huffman LZSS).
    Lh5,
    /// Method 3: MSB-first tiered bit-packed LZ77.
    BitLz77,
}

impl WillPackMethod {
    /// Convert raw method tag byte (`0..=3`) to [`WillPackMethod`].
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Raw),
            1 => Some(Self::Lzss16),
            2 => Some(Self::Lh5),
            3 => Some(Self::BitLz77),
            _ => None,
        }
    }

    /// Raw method tag byte (`0..=3`).
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Raw => 0,
            Self::Lzss16 => 1,
            Self::Lh5 => 2,
            Self::BitLz77 => 3,
        }
    }
}

/// Decode-time statistics for a Will-Pack compressed stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WillPackStats {
    /// Header framing variant (`Header32` or `Header16`).
    pub header_kind: WillPackHeaderKind,
    /// Compression method (`Raw`, `Lzss16`, `Lh5`, or `BitLz77`).
    pub method: WillPackMethod,
    /// Declared uncompressed output length in bytes.
    pub orig_size: usize,
    /// Exact compressed byte length consumed (header + payload).
    pub consumed: usize,
    /// Number of backreference / match tokens (for `Lzss16` and `BitLz77`; `0` for `Raw`/`Lh5`).
    pub match_ops: usize,
}

/// MSB-first bit reader matching `BBME` `0x080C28F0..0x080C2A23` / `AVDJ` `0x08001C3C..0x08001D6F`.
struct MsbBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_rem: u8,
}

impl<'a> MsbBitReader<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_rem: 8,
        }
    }

    fn read_bit(&mut self) -> Result<u32> {
        if self.pos >= self.data.len() {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 1,
                available: 0,
            });
        }
        self.bit_rem -= 1;
        let b = self.data[self.pos];
        if self.bit_rem == 0 {
            self.pos += 1;
            self.bit_rem = 8;
            Ok(u32::from(b & 1))
        } else {
            Ok(u32::from((b >> self.bit_rem) & 1))
        }
    }

    fn read_byte(&mut self) -> Result<u8> {
        if self.bit_rem == 8 {
            if self.pos >= self.data.len() {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b = self.data[self.pos];
            self.pos += 1;
            return Ok(b);
        }
        if self.pos + 1 >= self.data.len() {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 2,
                available: self.data.len().saturating_sub(self.pos),
            });
        }
        let hi = u16::from(self.data[self.pos]);
        let lo = u16::from(self.data[self.pos + 1]);
        let val = (((hi << 8) | lo) >> self.bit_rem) as u8;
        self.pos += 1;
        Ok(val)
    }

    fn read_bits(&mut self, n: u8) -> Result<u32> {
        debug_assert!(n > 0 && n <= 16);
        if n > 8 {
            let hi_n = self.bit_rem;
            let hi = self.read_bits(hi_n)?;
            let lo = self.read_bits(n - hi_n)?;
            return Ok((hi << (n - hi_n)) | lo);
        }
        if self.bit_rem < n {
            if self.pos + 1 >= self.data.len() {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 2,
                    available: self.data.len().saturating_sub(self.pos),
                });
            }
            let need_lo = n - self.bit_rem;
            let rem_after = 8 - need_lo;
            let hi_mask = 0xFFu8 >> (8 - self.bit_rem);
            let hi = u32::from(self.data[self.pos] & hi_mask) << need_lo;
            let lo = u32::from(self.data[self.pos + 1] >> rem_after);
            self.pos += 1;
            self.bit_rem = rem_after;
            Ok(hi | lo)
        } else {
            if self.pos >= self.data.len() {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            }
            let rem_after = self.bit_rem - n;
            let mask = 0xFFu8 >> (8 - n);
            let val = u32::from((self.data[self.pos] >> rem_after) & mask);
            self.bit_rem = rem_after;
            if self.bit_rem == 0 {
                self.pos += 1;
                self.bit_rem = 8;
            }
            Ok(val)
        }
    }

    const fn bytes_consumed(&self) -> usize {
        if self.bit_rem == 8 {
            self.pos
        } else {
            self.pos + 1
        }
    }
}

fn decode_lzss16(
    payload: &[u8],
    orig_size: usize,
    param_u16: bool,
) -> Result<(Vec<u8>, usize, usize)> {
    let (param, mut pos) = if param_u16 {
        if payload.len() < 2 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 2,
                available: payload.len(),
            });
        }
        (u32::from(u16::from_le_bytes([payload[0], payload[1]])), 2usize)
    } else {
        if payload.len() < 4 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 4,
                available: payload.len(),
            });
        }
        (
            u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
            4usize,
        )
    };

    if param > 4 || !orig_size.is_multiple_of(2) {
        return Err(Error::InvalidField {
            what: "will_pack_lzss16_param",
            value: u64::from(param),
        });
    }

    let win = 0x1000usize >> param;
    let max_match = (8usize << param) + 2;
    let win_mask = win - 1;
    let len_mask = (8u8 << param) - 1;
    let pos_mask = !len_mask;
    let pos_shift = 4 - param;

    let mut ring = vec![0u16; win];
    let mut rpos = win - max_match;
    let mut out = Vec::with_capacity(orig_size);
    let mut match_ops = 0usize;

    while out.len() < orig_size {
        if pos >= payload.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let b0 = payload[pos];
        pos += 1;
        if (b0 & 0x80) == 0 {
            let count = usize::from(b0);
            if count == 0 {
                return Err(Error::Malformed(
                    "will_pack_lzss16: zero-length literal command".into(),
                ));
            }
            let byte_count = count * 2;
            if pos + byte_count > payload.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: byte_count,
                    available: payload.len().saturating_sub(pos),
                });
            }
            if out.len() + byte_count > orig_size {
                return Err(Error::Malformed(
                    "will_pack_lzss16: literal run exceeds orig_size".into(),
                ));
            }
            for _ in 0..count {
                let hw = u16::from_le_bytes([payload[pos], payload[pos + 1]]);
                pos += 2;
                out.extend_from_slice(&hw.to_le_bytes());
                ring[rpos] = hw;
                rpos = (rpos + 1) & win_mask;
            }
        } else {
            if pos >= payload.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b1 = payload[pos];
            pos += 1;
            let src = usize::from(b0 & 0x7F) | (usize::from(b1 & pos_mask) << pos_shift);
            let len = usize::from(b1 & len_mask) + 3;
            if out.len() + len * 2 > orig_size {
                return Err(Error::Malformed(
                    "will_pack_lzss16: match run exceeds orig_size".into(),
                ));
            }
            for i in 0..len {
                let hw = ring[(src + i) & win_mask];
                out.extend_from_slice(&hw.to_le_bytes());
                ring[rpos] = hw;
                rpos = (rpos + 1) & win_mask;
            }
            match_ops += 1;
        }
    }

    Ok((out, pos, match_ops))
}

fn decode_bit_lz77(payload: &[u8], orig_size: usize) -> Result<(Vec<u8>, usize, usize)> {
    let mut br = MsbBitReader::new(payload);
    let mut out = Vec::with_capacity(orig_size);
    let mut match_ops = 0usize;

    while out.len() < orig_size {
        if br.read_bit()? == 1 {
            out.push(br.read_byte()?);
        } else if br.read_bit()? == 0 {
            let d = br.read_bits(5)? as usize;
            let dist = d + 1;
            if dist > out.len() {
                return Err(Error::Malformed(
                    "will_pack_bit_lz77: short backref distance out of range".into(),
                ));
            }
            let b = out[out.len() - dist];
            out.push(b);
            match_ops += 1;
        } else {
            let (len, d) = {
                let v = br.read_bits(2)?;
                if v < 3 {
                    (v as usize + 2, usize::from(br.read_byte()?))
                } else {
                    let v = br.read_bits(4)?;
                    if v < 15 {
                        (v as usize + 5, br.read_bits(9)? as usize)
                    } else {
                        let v = br.read_bits(8)?;
                        if v < 255 {
                            (v as usize + 20, br.read_bits(10)? as usize)
                        } else {
                            let v = br.read_bits(12)?;
                            (v as usize + 0x113, br.read_bits(11)? as usize)
                        }
                    }
                }
            };
            let dist = d + 1;
            if dist > out.len() {
                return Err(Error::Malformed(
                    "will_pack_bit_lz77: backref distance out of range".into(),
                ));
            }
            if out.len() + len > orig_size {
                return Err(Error::Malformed(
                    "will_pack_bit_lz77: match exceeds orig_size".into(),
                ));
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
            match_ops += 1;
        }
    }

    Ok((out, br.bytes_consumed(), match_ops))
}

fn decode_with_header(
    input: &[u8],
    header_kind: WillPackHeaderKind,
    max_output: usize,
) -> Result<(DecodeOutcome, WillPackStats)> {
    let (hdr_len, orig_size, method_raw) = match header_kind {
        WillPackHeaderKind::Header32 => {
            if input.len() < WILL_PACK_HEADER32_LEN {
                return Err(Error::Truncated {
                    offset: 0,
                    needed: WILL_PACK_HEADER32_LEN,
                    available: input.len(),
                });
            }
            let sz = usize::from(input[0])
                | (usize::from(input[1]) << 8)
                | (usize::from(input[2]) << 16);
            (WILL_PACK_HEADER32_LEN, sz, input[3])
        }
        WillPackHeaderKind::Header16 => {
            if input.len() < WILL_PACK_HEADER16_LEN {
                return Err(Error::Truncated {
                    offset: 0,
                    needed: WILL_PACK_HEADER16_LEN,
                    available: input.len(),
                });
            }
            let h = u16::from_le_bytes([input[0], input[1]]);
            (
                WILL_PACK_HEADER16_LEN,
                usize::from(h & 0x3FFF),
                (h >> 14) as u8,
            )
        }
    };

    let Some(method) = WillPackMethod::from_u8(method_raw) else {
        return Err(Error::InvalidField {
            what: "will_pack_method",
            value: u64::from(method_raw),
        });
    };
    if orig_size == 0 || orig_size > max_output {
        return Err(Error::ResourceLimit {
            resource: "will_pack_max_output",
            requested: orig_size as u64,
            limit: max_output as u64,
        });
    }

    let payload = &input[hdr_len..];
    let (bytes, payload_consumed, match_ops) = match method {
        WillPackMethod::Raw => {
            if payload.len() < orig_size {
                return Err(Error::Truncated {
                    offset: hdr_len,
                    needed: orig_size,
                    available: payload.len(),
                });
            }
            (payload[..orig_size].to_vec(), orig_size, 0)
        }
        WillPackMethod::Lzss16 => {
            decode_lzss16(payload, orig_size, header_kind == WillPackHeaderKind::Header16)?
        }
        WillPackMethod::Lh5 => {
            let outcome = decode_lh5_raw_with_consumed(payload, orig_size, max_output)?;
            (outcome.bytes, outcome.consumed, 0)
        }
        WillPackMethod::BitLz77 => decode_bit_lz77(payload, orig_size)?,
    };

    let consumed = hdr_len + payload_consumed;
    let stats = WillPackStats {
        header_kind,
        method,
        orig_size,
        consumed,
        match_ops,
    };
    Ok((DecodeOutcome { bytes, consumed }, stats))
}

/// Decode a 32-bit-header Will-Pack stream (`<u24_le size><u8 method>`) and return stats.
pub fn decode_will_pack_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, WillPackStats)> {
    decode_with_header(input, WillPackHeaderKind::Header32, max_output)
}

/// Decode a 16-bit-header Will-Pack stream (`<u16_le: size14 | method<<14>`) and return stats.
pub fn decode_will_pack16_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, WillPackStats)> {
    decode_with_header(input, WillPackHeaderKind::Header16, max_output)
}

/// Decode a 32-bit-header Will-Pack stream (`<u24_le size><u8 method>`).
pub fn decode_will_pack(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_will_pack_with_stats(input, max_output).map(|(o, _)| o)
}

struct MsbBitWriter {
    out: Vec<u8>,
    cur: u8,
    bits_used: u8,
}

impl MsbBitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            cur: 0,
            bits_used: 0,
        }
    }

    fn write_bits(&mut self, val: u32, n: u8) {
        for i in (0..n).rev() {
            let bit = ((val >> i) & 1) as u8;
            self.cur = (self.cur << 1) | bit;
            self.bits_used += 1;
            if self.bits_used == 8 {
                self.out.push(self.cur);
                self.cur = 0;
                self.bits_used = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits_used > 0 {
            self.cur <<= 8 - self.bits_used;
            self.out.push(self.cur);
        }
        self.out
    }
}

/// Encode uncompressed data into a valid 32-bit-header Will-Pack stream.
///
/// Uses Method 3 (`BitLz77`) when it achieves compression, falling back to Method 0 (`Raw`)
/// for incompressible payloads.
pub fn encode_will_pack(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > 0x00FF_FFFF {
        return Err(Error::ResourceLimit {
            resource: "will_pack_encode_size",
            requested: data.len() as u64,
            limit: 0x00FF_FFFF,
        });
    }

    let mut bw = MsbBitWriter::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_back = pos.min(2048);
        let max_len = (data.len() - pos).min(274);
        if max_len >= 2 {
            for dist in 1..=max_back {
                let mut l = 0usize;
                while l < max_len && data[pos - dist + l] == data[pos + l] {
                    l += 1;
                }
                let allowed_dist = if l <= 4 {
                    256
                } else if l <= 19 {
                    512
                } else {
                    1024
                };
                if dist <= allowed_dist && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if l == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= 2 {
            bw.write_bits(0b01, 2);
            if best_len <= 4 {
                bw.write_bits((best_len - 2) as u32, 2);
                bw.write_bits((best_dist - 1) as u32, 8);
            } else if best_len <= 19 {
                bw.write_bits(3, 2);
                bw.write_bits((best_len - 5) as u32, 4);
                bw.write_bits((best_dist - 1) as u32, 9);
            } else {
                bw.write_bits(3, 2);
                bw.write_bits(15, 4);
                bw.write_bits((best_len - 20) as u32, 8);
                bw.write_bits((best_dist - 1) as u32, 10);
            }
            pos += best_len;
        } else {
            bw.write_bits(1, 1);
            bw.write_bits(u32::from(data[pos]), 8);
            pos += 1;
        }
    }

    let compressed = bw.finish();
    let sz = data.len() as u32;
    let mut out = Vec::with_capacity(4 + compressed.len().min(data.len()));
    out.push((sz & 0xFF) as u8);
    out.push(((sz >> 8) & 0xFF) as u8);
    out.push(((sz >> 16) & 0xFF) as u8);
    if compressed.len() < data.len() {
        out.push(WillPackMethod::BitLz77.as_u8());
        out.extend_from_slice(&compressed);
    } else {
        out.push(WillPackMethod::Raw.as_u8());
        out.extend_from_slice(data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_bit_lz77_and_raw() {
        let mut src = Vec::new();
        for _ in 0..8 {
            src.extend_from_slice(b"BATTLE B-DAMAN FIRE SPIRITS! ");
        }
        let enc = encode_will_pack(&src).expect("encode");
        assert_eq!(enc[3], WillPackMethod::BitLz77.as_u8());
        assert!(enc.len() < src.len());
        let (dec, stats) = decode_will_pack_with_stats(&enc, WILL_PACK_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.method, WillPackMethod::BitLz77);
        assert!(stats.match_ops >= 4);

        // Incompressible payload falls back to Method 0 (Raw)
        let raw_src: Vec<u8> = (0u8..32).collect();
        let enc_raw = encode_will_pack(&raw_src).expect("encode raw");
        assert_eq!(enc_raw[3], WillPackMethod::Raw.as_u8());
        let dec_raw = decode_will_pack(&enc_raw, WILL_PACK_MAX_OUTPUT).expect("decode raw");
        assert_eq!(dec_raw.bytes, raw_src);
        assert_eq!(dec_raw.consumed, 4 + raw_src.len());
    }

    #[test]
    fn decode_lzss16_header32_and_header16() {
        // param = 0 (win=4096, max_match=10, init_rpos=4086)
        // 3 literal halfwords (0x1111, 0x2222, 0x3333) + 1 backref of 3 halfwords from 4086
        // src = 4086 = 0xFF6 -> b0 = 0x80 | (0xFF6 & 0x7F) = 0xF6, b1 = ((0xFF6 >> 4) & 0xF8) | 0 = 0xF8
        let mut stream32 = vec![12, 0, 0, 1]; // orig_size=12, method=1
        stream32.extend_from_slice(&0u32.to_le_bytes()); // param=0
        stream32.extend_from_slice(&[3, 0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0xF6, 0xF8]);
        let (dec, stats) = decode_will_pack_with_stats(&stream32, 1024).expect("decode lzss16");
        assert_eq!(stats.method, WillPackMethod::Lzss16);
        assert_eq!(stats.match_ops, 1);
        assert_eq!(dec.consumed, stream32.len());
        assert_eq!(
            dec.bytes,
            vec![0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0x11, 0x11, 0x22, 0x22, 0x33, 0x33]
        );

        // Same payload with 16-bit header (method=1 << 14 | 12 = 0x400C) and u16 param=0
        let mut stream16 = vec![0x0C, 0x40, 0x00, 0x00];
        stream16.extend_from_slice(&[3, 0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0xF6, 0xF8]);
        let (dec16, stats16) = decode_will_pack16_with_stats(&stream16, 1024).expect("decode16");
        assert_eq!(stats16.header_kind, WillPackHeaderKind::Header16);
        assert_eq!(dec16.bytes, dec.bytes);
        assert_eq!(dec16.consumed, stream16.len());
    }

    #[test]
    fn rejects_invalid_method_and_truncated() {
        assert!(decode_will_pack(&[0x10, 0x00, 0x00, 0x05], 1024).is_err());
        assert!(decode_will_pack(&[0x10, 0x00, 0x00, 0x00, 1, 2], 1024).is_err());
        assert!(decode_will_pack(&[0x00, 0x00, 0x00, 0x00], 1024).is_err());
    }
}
