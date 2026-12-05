//! Webfoot Technologies custom 32-bit MSB-first bitstream LZ codec (`compress.webfoot-lz`).
//!
//! Used across Webfoot Technologies' 2003–2006 GBA engine for graphics, tilemaps,
//! animation frames, cutscenes, and level map layers. Input is consumed in 32-bit
//! little-endian words read MSB-first (bit 31 down to bit 0), supporting three
//! wrapper layouts:
//! - `hdr8`: `[u32 comp_type (1 or 2), u32 uncomp_size, u32 bitstream[]]`
//! - `hdr4`: `[u8 hdr[4], u32 bitstream[]]` (animation or sprite frame prefix)
//! - `raw`:  `[u32 bitstream[]]` (headerless bitstream, e.g., level map layers)
//!
//! All arithmetic is checked and output sizes are strictly bounded.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum permitted decompressed output size for a single Webfoot LZ block (256 KiB).
pub const WEBFOOT_LZ_MAX_OUTPUT: usize = 262_144;

/// Byte length of the `hdr8` wrapper header (`comp_type: u32`, `uncomp_size: u32`).
pub const WEBFOOT_LZ_HDR8_LEN: usize = 8;

/// Byte length of the `hdr4` wrapper header (4-byte frame metadata prefix).
pub const WEBFOOT_LZ_HDR4_LEN: usize = 4;

/// 16-byte ARM prologue of the Webfoot IWRAM LZ decompressor (4-byte aligned):
/// ```text
/// e92d4ff0  push {r4, r5, r6, r7, r8, sb, sl, fp, lr}
/// e3a05008  mov  r5, #8       ; initial off_bits = 8
/// e3a0a000  mov  sl, #0       ; bit buffer remaining count = 0
/// e3a0c001  mov  ip, #1       ; initial last_off = 1
/// ```
pub const WEBFOOT_LZ_ARM_SIG: [u8; 16] = [
    0xF0, 0x4F, 0x2D, 0xE9, 0x08, 0x50, 0xA0, 0xE3, 0x00, 0xA0, 0xA0, 0xE3, 0x01, 0xC0, 0xA0, 0xE3,
];

/// Upper bound on Elias-gamma decoded values (`> 0x100000` is rejected as overflow).
const WEBFOOT_LZ_MAX_GAMMA: usize = 0x10_0000;

/// Maximum permitted `off_bits` width.
const WEBFOOT_LZ_MAX_OFF_BITS: u32 = 24;

/// Wrapper layout surrounding a Webfoot LZ bitstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebfootLzWrapper {
    /// 8-byte typed asset header: `comp_type` (`1` or `2`) + `uncomp_size`.
    Hdr8 { comp_type: u32, uncomp_size: u32 },
    /// 4-byte prefixed asset (animation duration or sprite dimensions/mode).
    Hdr4 { header: [u8; 4] },
    /// Headerless raw bitstream.
    Raw,
}

/// Decoded metadata and byte-extent statistics for a Webfoot LZ block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebfootLzStats {
    /// Wrapper layout detected or requested.
    pub wrapper: WebfootLzWrapper,
    /// Total consumed bytes including wrapper header.
    pub consumed: usize,
    /// Bitstream byte length (multiple of 4).
    pub stream_size: usize,
    /// Exact decompressed payload byte length.
    pub uncomp_size: usize,
}

/// Parsed `hdr8` header (`[u32 comp_type, u32 uncomp_size]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebfootLzHdr8 {
    /// Compression type (`1` or `2`).
    pub comp_type: u32,
    /// Exact expected decompressed byte length (`1..=WEBFOOT_LZ_MAX_OUTPUT`).
    pub uncomp_size: u32,
}

/// Parse and validate an 8-byte `hdr8` header at `input[0..8]`.
pub fn parse_webfoot_lz_hdr8(input: &[u8]) -> Result<WebfootLzHdr8> {
    if input.len() < WEBFOOT_LZ_HDR8_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: WEBFOOT_LZ_HDR8_LEN,
            available: input.len(),
        });
    }
    let comp_type = u32::from_le_bytes([input[0], input[1], input[2], input[3]]);
    let uncomp_size = u32::from_le_bytes([input[4], input[5], input[6], input[7]]);
    if comp_type != 1 && comp_type != 2 {
        return Err(Error::InvalidField {
            what: "webfoot_lz_hdr8_comp_type",
            value: u64::from(comp_type),
        });
    }
    if uncomp_size == 0 || (uncomp_size as usize) > WEBFOOT_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "webfoot_lz_hdr8_uncomp_size",
            value: u64::from(uncomp_size),
        });
    }
    Ok(WebfootLzHdr8 {
        comp_type,
        uncomp_size,
    })
}

/// 32-bit LE word, MSB-first bitreader matching the Webfoot ARM IWRAM decompressor.
struct WebfootBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    nbits: u32,
}

impl<'a> WebfootBitReader<'a> {
    #[inline]
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            nbits: 0,
        }
    }

    #[inline]
    fn refill(&mut self) -> Result<()> {
        let end = self.pos.checked_add(4).ok_or(Error::Truncated {
            offset: self.pos,
            needed: 4,
            available: 0,
        })?;
        if end > self.data.len() {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 4,
                available: self.data.len().saturating_sub(self.pos),
            });
        }
        self.buf = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos = end;
        self.nbits = 32;
        Ok(())
    }

    #[inline]
    fn read_bit(&mut self) -> Result<u32> {
        if self.nbits == 0 {
            self.refill()?;
        }
        self.nbits -= 1;
        let b = (self.buf >> 31) & 1;
        self.buf <<= 1;
        Ok(b)
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if n > 32 {
            return Err(Error::InvalidField {
                what: "webfoot_lz_bit_count",
                value: u64::from(n),
            });
        }
        if self.nbits == 0 {
            self.refill()?;
        }
        let take = n.min(self.nbits);
        let mut val = self.buf >> (32 - take);
        self.buf = self.buf.checked_shl(take).unwrap_or(0);
        self.nbits -= take;

        let rem = n - take;
        if rem > 0 {
            self.refill()?;
            self.nbits = 32 - rem;
            val = (val << rem) | (self.buf >> self.nbits);
            self.buf = self.buf.checked_shl(rem).unwrap_or(0);
        }
        Ok(val)
    }

    #[inline]
    fn read_gamma(&mut self) -> Result<usize> {
        let mut v: usize = 1;
        loop {
            let bit = self.read_bit()? as usize;
            v = (v << 1) | bit;
            if v > WEBFOOT_LZ_MAX_GAMMA {
                return Err(Error::Malformed("Webfoot LZ Elias gamma overflow".into()));
            }
            if self.read_bit()? == 0 {
                return Ok(v);
            }
        }
    }

    #[inline]
    fn trailing_bits(&self) -> u32 {
        self.buf
    }
}

/// Decode a raw Webfoot LZ bitstream starting at `input[0]` with optional palette LUT
/// and strict trailing-zero-padding verification.
pub fn decode_webfoot_lz_raw_with_options(
    input: &[u8],
    max_output: usize,
    palette_lut: Option<&[u8; 256]>,
    strict_padding: bool,
) -> Result<DecodeOutcome> {
    let max_output = max_output.min(WEBFOOT_LZ_MAX_OUTPUT);
    let init_cap = max_output.min(input.len().saturating_mul(4)).min(65_536);
    let mut out = Vec::with_capacity(init_cap);
    let mut reader = WebfootBitReader::new(input);

    let mut lit_bits: u32 = 8;
    let mut lit_base: u8 = 0;
    let mut off_bits: u32 = 8;
    let mut last_off: usize = 1;

    loop {
        if out.len() > max_output {
            return Err(Error::ResourceLimit {
                resource: "webfoot_lz_decoded_bytes",
                requested: out.len() as u64,
                limit: max_output as u64,
            });
        }

        if reader.read_bit()? != 0 {
            // 1 <lit_bits>: Literal byte (+ lit_base mod 256)
            if out.len() >= max_output {
                return Err(Error::ResourceLimit {
                    resource: "webfoot_lz_decoded_bytes",
                    requested: (out.len() + 1) as u64,
                    limit: max_output as u64,
                });
            }
            let raw = reader.read_bits(lit_bits)? as u8;
            let mut b = raw.wrapping_add(lit_base);
            if let Some(lut) = palette_lut {
                b = lut[b as usize];
            }
            out.push(b);
        } else if reader.read_bit()? != 0 {
            // 01 <gamma>: Repeat match (g == 2) or Long match (g >= 3)
            let g = reader.read_gamma()?;
            let length = if g == 2 {
                reader.read_gamma()?
            } else {
                let hi = g - 3;
                let lo = reader.read_bits(off_bits)?;
                let off_u64 = (hi as u64)
                    .checked_shl(off_bits)
                    .and_then(|v| v.checked_add(u64::from(lo)))
                    .ok_or_else(|| Error::Malformed("Webfoot LZ match offset overflow".into()))?;
                last_off = usize::try_from(off_u64)
                    .map_err(|_| Error::Malformed("Webfoot LZ match offset overflow".into()))?;
                if last_off == 0 || last_off > out.len() {
                    return Err(Error::Malformed(format!(
                        "Webfoot LZ invalid match offset {last_off} at out={}",
                        out.len()
                    )));
                }
                let base_len = reader.read_gamma()?;
                let adj = if last_off >= 0x10000 {
                    3
                } else if last_off >= 0x37FF {
                    2
                } else if last_off >= 0x27F {
                    1
                } else if last_off <= 0x7F {
                    4
                } else {
                    0
                };
                base_len
                    .checked_add(adj)
                    .ok_or_else(|| Error::Malformed("Webfoot LZ match length overflow".into()))?
            };

            if last_off == 0 || last_off > out.len() {
                return Err(Error::Malformed(format!(
                    "Webfoot LZ invalid repeat offset {last_off} at out={}",
                    out.len()
                )));
            }
            let new_len = out.len().checked_add(length).ok_or_else(|| {
                Error::Malformed("Webfoot LZ output length overflow".into())
            })?;
            if new_len > max_output {
                return Err(Error::ResourceLimit {
                    resource: "webfoot_lz_decoded_bytes",
                    requested: new_len as u64,
                    limit: max_output as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - last_off];
                out.push(b);
            }
        } else if reader.read_bit()? != 0 {
            // 001 <4-bit n>: Zero literal / 1-byte backref / raw 256-byte chunk / set literal mode
            let n_raw = reader.read_bits(4)?;
            match n_raw {
                1 => {
                    // Emit 0x00 (bypasses palette LUT to preserve transparency index 0)
                    if out.len() >= max_output {
                        return Err(Error::ResourceLimit {
                            resource: "webfoot_lz_decoded_bytes",
                            requested: (out.len() + 1) as u64,
                            limit: max_output as u64,
                        });
                    }
                    out.push(0);
                }
                2..=15 => {
                    // Copy 1 byte from out[out.len() - (n_raw - 1)] without updating last_off
                    let dist = (n_raw - 1) as usize;
                    if dist > out.len() {
                        return Err(Error::Malformed(format!(
                            "Webfoot LZ invalid 1-byte backref {dist} at out={}",
                            out.len()
                        )));
                    }
                    if out.len() >= max_output {
                        return Err(Error::ResourceLimit {
                            resource: "webfoot_lz_decoded_bytes",
                            requested: (out.len() + 1) as u64,
                            limit: max_output as u64,
                        });
                    }
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                0 => {
                    if reader.read_bit()? != 0 {
                        // 001 0000 1: Raw uncompressed 256-byte chunk(s)
                        loop {
                            let new_len = out.len().checked_add(256).ok_or_else(|| {
                                Error::Malformed("Webfoot LZ raw chunk length overflow".into())
                            })?;
                            if new_len > max_output {
                                return Err(Error::ResourceLimit {
                                    resource: "webfoot_lz_decoded_bytes",
                                    requested: new_len as u64,
                                    limit: max_output as u64,
                                });
                            }
                            for _ in 0..256 {
                                let mut b = reader.read_bits(8)? as u8;
                                if let Some(lut) = palette_lut {
                                    b = lut[b as usize];
                                }
                                out.push(b);
                            }
                            if reader.read_bit()? == 0 {
                                break;
                            }
                        }
                    } else {
                        // 001 0000 0 <mode>: Set literal bit-width (7 + mode) and base
                        lit_base = 0;
                        lit_bits = 7 + reader.read_bit()?;
                        if lit_bits == 7 {
                            lit_base = reader.read_bits(8)? as u8;
                        }
                    }
                }
                _ => unreachable!("4-bit value is always in 0..=15"),
            }
        } else {
            // 000 <7-bit d>: Short match / EOS / set off_bits
            let d = reader.read_bits(7)? as usize;
            if d != 0 {
                if d > out.len() {
                    return Err(Error::Malformed(format!(
                        "Webfoot LZ invalid short match offset {d} at out={}",
                        out.len()
                    )));
                }
                last_off = d;
                let length = (reader.read_bits(2)? as usize) + 2;
                let new_len = out.len().checked_add(length).ok_or_else(|| {
                    Error::Malformed("Webfoot LZ short match length overflow".into())
                })?;
                if new_len > max_output {
                    return Err(Error::ResourceLimit {
                        resource: "webfoot_lz_decoded_bytes",
                        requested: new_len as u64,
                        limit: max_output as u64,
                    });
                }
                for _ in 0..length {
                    let b = out[out.len() - last_off];
                    out.push(b);
                }
            } else {
                let cmd = reader.read_bits(2)?;
                if cmd == 0 {
                    // 000 0000000 00: End of stream
                    break;
                }
                // 000 0000000 <cmd in 1..3> <cmd+3 bits>: Set offset low-bit width
                off_bits = reader.read_bits(cmd + 3)?;
                if off_bits > WEBFOOT_LZ_MAX_OFF_BITS {
                    return Err(Error::InvalidField {
                        what: "webfoot_lz_off_bits",
                        value: u64::from(off_bits),
                    });
                }
            }
        }
    }

    if strict_padding && reader.trailing_bits() != 0 {
        return Err(Error::Malformed(format!(
            "Webfoot LZ non-zero trailing padding bits: 0x{:08x}",
            reader.trailing_bits()
        )));
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: reader.pos,
    })
}

/// Decode a raw Webfoot LZ bitstream starting at `input[0]` with strict trailing-zero padding.
pub fn decode_webfoot_lz_raw(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_webfoot_lz_raw_with_options(input, max_output, None, true)
}

/// Decode a `hdr8`-wrapped Webfoot LZ block (`[u32 comp_type, u32 uncomp_size, u32 bitstream[]]`).
pub fn decode_webfoot_lz_hdr8(input: &[u8], max_output: usize) -> Result<(DecodeOutcome, WebfootLzStats)> {
    let hdr = parse_webfoot_lz_hdr8(input)?;
    let expected = hdr.uncomp_size as usize;
    let limit = max_output.min(WEBFOOT_LZ_MAX_OUTPUT);
    if expected > limit {
        return Err(Error::ResourceLimit {
            resource: "webfoot_lz_decoded_bytes",
            requested: expected as u64,
            limit: limit as u64,
        });
    }
    let outcome = decode_webfoot_lz_raw_with_options(&input[WEBFOOT_LZ_HDR8_LEN..], expected, None, true)?;
    if outcome.bytes.len() != expected {
        return Err(Error::Malformed(format!(
            "Webfoot LZ hdr8 size mismatch: expected {expected} bytes, decoded {}",
            outcome.bytes.len()
        )));
    }
    let total = WEBFOOT_LZ_HDR8_LEN
        .checked_add(outcome.consumed)
        .ok_or_else(|| Error::Malformed("Webfoot LZ hdr8 consumed overflow".into()))?;
    let stats = WebfootLzStats {
        wrapper: WebfootLzWrapper::Hdr8 {
            comp_type: hdr.comp_type,
            uncomp_size: hdr.uncomp_size,
        },
        consumed: total,
        stream_size: outcome.consumed,
        uncomp_size: outcome.bytes.len(),
    };
    Ok((
        DecodeOutcome {
            bytes: outcome.bytes,
            consumed: total,
        },
        stats,
    ))
}

/// Decode a `hdr4`-wrapped Webfoot LZ block (`[u8 hdr[4], u32 bitstream[]]`).
pub fn decode_webfoot_lz_hdr4(input: &[u8], max_output: usize) -> Result<(DecodeOutcome, WebfootLzStats)> {
    if input.len() < WEBFOOT_LZ_HDR4_LEN + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: WEBFOOT_LZ_HDR4_LEN + 4,
            available: input.len(),
        });
    }
    let header = [input[0], input[1], input[2], input[3]];
    let outcome =
        decode_webfoot_lz_raw_with_options(&input[WEBFOOT_LZ_HDR4_LEN..], max_output, None, true)?;
    let total = WEBFOOT_LZ_HDR4_LEN
        .checked_add(outcome.consumed)
        .ok_or_else(|| Error::Malformed("Webfoot LZ hdr4 consumed overflow".into()))?;
    let stats = WebfootLzStats {
        wrapper: WebfootLzWrapper::Hdr4 { header },
        consumed: total,
        stream_size: outcome.consumed,
        uncomp_size: outcome.bytes.len(),
    };
    Ok((
        DecodeOutcome {
            bytes: outcome.bytes,
            consumed: total,
        },
        stats,
    ))
}

/// Auto-detect and decode a Webfoot LZ block (`hdr8`, `hdr4`, or `raw`) starting at `input[0]`.
///
/// Prefers an exact-length match when `input` is a tightly sliced asset extent.
pub fn decode_webfoot_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, WebfootLzStats)> {
    let limit = max_output.min(WEBFOOT_LZ_MAX_OUTPUT);

    // 1. Try hdr8 if header fields are plausible and bitstream starts with 0x20 MSB.
    if input.len() >= WEBFOOT_LZ_HDR8_LEN + 4 && input[11] == 0x20 {
        if let Ok((outcome, stats)) = decode_webfoot_lz_hdr8(input, limit) {
            return Ok((outcome, stats));
        }
    }

    // 2. Try hdr4 if stream at +4 starts with 0x20 MSB.
    if input.len() >= WEBFOOT_LZ_HDR4_LEN + 4 && input[7] == 0x20 {
        if let Ok((outcome, stats)) = decode_webfoot_lz_hdr4(input, limit) {
            if outcome.consumed == input.len() || input[3] != 0x20 {
                return Ok((outcome, stats));
            }
        }
    }

    // 3. Try raw bitstream at +0.
    let outcome = decode_webfoot_lz_raw_with_options(input, limit, None, true)?;
    let stats = WebfootLzStats {
        wrapper: WebfootLzWrapper::Raw,
        consumed: outcome.consumed,
        stream_size: outcome.consumed,
        uncomp_size: outcome.bytes.len(),
    };
    Ok((outcome, stats))
}

/// Auto-detect and decode a Webfoot LZ block (`hdr8`, `hdr4`, or `raw`) starting at `input[0]`.
pub fn decode_webfoot_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_webfoot_lz_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

/// 32-bit LE word, MSB-first bitwriter for encoding Webfoot LZ bitstreams.
struct WebfootBitWriter {
    out: Vec<u8>,
    buf: u32,
    used: u32,
}

impl WebfootBitWriter {
    fn new(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            buf: 0,
            used: 0,
        }
    }

    fn write_bits(&mut self, val: u32, n: u32) {
        if n == 0 {
            return;
        }
        let mut remaining = n;
        let mut v = val & if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        while remaining > 0 {
            let space = 32 - self.used;
            let take = remaining.min(space);
            let shift_src = remaining - take;
            let chunk = (v >> shift_src) & if take == 32 { u32::MAX } else { (1u32 << take) - 1 };
            let shift_dst = space - take;
            self.buf |= chunk << shift_dst;
            self.used += take;
            remaining -= take;
            if remaining > 0 {
                v &= (1u32 << remaining) - 1;
            }
            if self.used == 32 {
                self.out.extend_from_slice(&self.buf.to_le_bytes());
                self.buf = 0;
                self.used = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.used > 0 {
            self.out.extend_from_slice(&self.buf.to_le_bytes());
        }
        self.out
    }
}

/// Encode uncompressed bytes into a valid raw Webfoot LZ bitstream.
///
/// Emits the canonical initial `Set Literal Mode` (`lit_bits = 8`, `lit_base = 0`,
/// giving `byte[3] == 0x20`), compact zero-literal and short-match tokens where
/// applicable, and a zero-padded `EOS` marker on a 32-bit word boundary.
pub fn encode_webfoot_lz_raw(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > WEBFOOT_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "webfoot_lz_encode_input_size",
            value: data.len() as u64,
        });
    }
    let mut w = WebfootBitWriter::new(data.len() + 16);
    // Set literal mode: 001 0000 0 1 (9 bits -> lit_bits = 8, lit_base = 0; MSB byte = 0x20)
    w.write_bits(0b0_0100_0001, 9);

    let mut idx = 0usize;
    while idx < data.len() {
        // Check for a short match (dist 1..=127, len 2..=5)
        let mut best_dist = 0usize;
        let mut best_len = 0usize;
        let max_dist = idx.min(127);
        let max_len = (data.len() - idx).min(5);
        if max_len >= 2 && max_dist >= 1 {
            for dist in 1..=max_dist {
                let mut l = 0usize;
                while l < max_len && data[idx - dist + l] == data[idx + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len == 5 {
                        break;
                    }
                }
            }
        }

        if best_len >= 2 {
            // 000 <7-bit d> <2-bit (len - 2)>
            w.write_bits(0b000, 3);
            w.write_bits(best_dist as u32, 7);
            w.write_bits((best_len - 2) as u32, 2);
            idx += best_len;
        } else if data[idx] == 0 {
            // 001 0001: Zero literal
            w.write_bits(0b001_0001, 7);
            idx += 1;
        } else {
            // 1 <8-bit literal>
            w.write_bits(1, 1);
            w.write_bits(u32::from(data[idx]), 8);
            idx += 1;
        }
    }

    // EOS: 000 0000000 00 (12 bits)
    w.write_bits(0, 12);
    Ok(w.finish())
}

/// Encode uncompressed bytes into a `hdr8`-wrapped Webfoot LZ block (`comp_type = 1`).
pub fn encode_webfoot_lz_hdr8(data: &[u8]) -> Result<Vec<u8>> {
    let stream = encode_webfoot_lz_raw(data)?;
    let mut out = Vec::with_capacity(WEBFOOT_LZ_HDR8_LEN + stream.len());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&stream);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_gamma(w: &mut WebfootBitWriter, v: usize) {
        assert!(v >= 2);
        let bits = usize::BITS - v.leading_zeros() - 1;
        for i in (0..bits).rev() {
            w.write_bits(((v >> i) & 1) as u32, 1);
            w.write_bits(if i == 0 { 0 } else { 1 }, 1);
        }
    }

    #[test]
    fn roundtrip_raw_and_hdr8_and_hdr4() {
        let mut payload = Vec::new();
        for i in 0..32u8 {
            payload.extend_from_slice(&[0x00, i, i, 0xAA, 0xBB, 0xAA, 0xBB, 0x00]);
        }
        let raw = encode_webfoot_lz_raw(&payload).unwrap();
        assert_eq!(raw[3], 0x20);
        let dec_raw = decode_webfoot_lz_raw(&raw, WEBFOOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(dec_raw.bytes, payload);
        assert_eq!(dec_raw.consumed, raw.len());

        let hdr8 = encode_webfoot_lz_hdr8(&payload).unwrap();
        assert_eq!(hdr8[11], 0x20);
        let (dec_hdr8, stats8) = decode_webfoot_lz_hdr8(&hdr8, WEBFOOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(dec_hdr8.bytes, payload);
        assert_eq!(dec_hdr8.consumed, hdr8.len());
        assert_eq!(
            stats8.wrapper,
            WebfootLzWrapper::Hdr8 {
                comp_type: 1,
                uncomp_size: payload.len() as u32,
            }
        );

        let mut hdr4 = vec![0x08, 0x08, 0x04, 0x00];
        hdr4.extend_from_slice(&raw);
        let (dec_hdr4, stats4) = decode_webfoot_lz_hdr4(&hdr4, WEBFOOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(dec_hdr4.bytes, payload);
        assert_eq!(dec_hdr4.consumed, hdr4.len());
        assert_eq!(
            stats4.wrapper,
            WebfootLzWrapper::Hdr4 {
                header: [0x08, 0x08, 0x04, 0x00]
            }
        );

        // Auto-detect dispatcher
        assert_eq!(decode_webfoot_lz(&hdr8, WEBFOOT_LZ_MAX_OUTPUT).unwrap().bytes, payload);
        assert_eq!(decode_webfoot_lz(&hdr4, WEBFOOT_LZ_MAX_OUTPUT).unwrap().bytes, payload);
        assert_eq!(decode_webfoot_lz(&raw, WEBFOOT_LZ_MAX_OUTPUT).unwrap().bytes, payload);
    }

    #[test]
    fn decodes_all_opcodes_synthetic_stream() {
        let mut w = WebfootBitWriter::new(512);

        // 1. Set 7-bit literal mode with base = 0x40 ('@')
        w.write_bits(0b0_0100_0000, 9);
        w.write_bits(0x40, 8);
        // Emit 7-bit literals: 1 ('A'), 2 ('B'), 3 ('C')
        w.write_bits(1, 1);
        w.write_bits(1, 7);
        w.write_bits(1, 1);
        w.write_bits(2, 7);
        w.write_bits(1, 1);
        w.write_bits(3, 7);

        // 2. Zero literal: 001 0001 -> 0x00
        w.write_bits(0b001_0001, 7);

        // 3. 1-byte backref: 001 <n=4> -> dist = 3 -> 'B'
        w.write_bits(0b001, 3);
        w.write_bits(4, 4);

        // 4. Short match: 000 <d=4> <l=2 -> len 4> -> copies "BC\x00B", sets last_off = 4
        w.write_bits(0b000, 3);
        w.write_bits(4, 7);
        w.write_bits(2, 2);

        // 5. Repeat match: 01 <g=2> <len=gamma(3)> -> copies 3 bytes at last_off=4 ("C\x00B")
        w.write_bits(0b01, 2);
        write_gamma(&mut w, 2);
        write_gamma(&mut w, 3);

        // 6. Set off_bits: 000 0000000 <cmd=1> <4-bit val=4> -> off_bits = 4
        w.write_bits(0b0000_0000_0001, 12);
        w.write_bits(4, 4);

        // 7. Long match: 01 <g=3 (hi=0)> <lo=4-bit 5> <len=gamma(2)>
        //    last_off = (0 << 4) + 5 = 5 (<= 0x7F -> adj +4), so total len = 2 + 4 = 6
        w.write_bits(0b01, 2);
        write_gamma(&mut w, 3);
        w.write_bits(5, 4);
        write_gamma(&mut w, 2);

        // 8. Raw 256-byte chunk: 001 0000 1 + 256 bytes + cont=0
        w.write_bits(0b0010_0001, 8);
        for i in 0..256u32 {
            w.write_bits(i & 0xFF, 8);
        }
        w.write_bits(0, 1);

        // 9. EOS: 000 0000000 00
        w.write_bits(0, 12);

        let stream = w.finish();
        assert_eq!(stream[3], 0x20);

        let dec = decode_webfoot_lz_raw(&stream, WEBFOOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(dec.consumed, stream.len());

        let mut expected = vec![b'A', b'B', b'C', 0x00, b'B'];
        // short match d=4, len=4
        for _ in 0..4 {
            let b = expected[expected.len() - 4];
            expected.push(b);
        }
        // repeat match last_off=4, len=3
        for _ in 0..3 {
            let b = expected[expected.len() - 4];
            expected.push(b);
        }
        // long match last_off=5, len=6
        for _ in 0..6 {
            let b = expected[expected.len() - 5];
            expected.push(b);
        }
        // raw 256-byte chunk
        for i in 0..=255u8 {
            expected.push(i);
        }
        assert_eq!(dec.bytes, expected);
    }

    #[test]
    fn palette_lut_remaps_literals_and_raw_chunks_but_bypasses_zero_opcode() {
        let mut lut = [0u8; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            *slot = (i as u8).wrapping_add(10);
        }
        let mut w = WebfootBitWriter::new(32);
        w.write_bits(0b0_0100_0001, 9); // lit_bits = 8
        w.write_bits(1, 1);
        w.write_bits(5, 8); // literal 5 -> lut[5] = 15
        w.write_bits(0b001_0001, 7); // zero literal -> bypasses LUT -> 0
        w.write_bits(0, 12); // EOS
        let stream = w.finish();

        let dec =
            decode_webfoot_lz_raw_with_options(&stream, WEBFOOT_LZ_MAX_OUTPUT, Some(&lut), true)
                .unwrap();
        assert_eq!(dec.bytes, [15, 0]);
    }

    #[test]
    fn rejects_malformed_truncated_and_nonzero_padding() {
        // Empty / truncated
        assert!(decode_webfoot_lz_raw(&[], WEBFOOT_LZ_MAX_OUTPUT).is_err());
        assert!(decode_webfoot_lz_raw(&[0x00, 0x00, 0x20], WEBFOOT_LZ_MAX_OUTPUT).is_err());

        // Non-zero trailing padding bit after EOS
        let mut w = WebfootBitWriter::new(16);
        w.write_bits(0b0_0100_0001, 9);
        w.write_bits(0b001_0001, 7); // emit 0x00
        w.write_bits(0, 12); // EOS (28 bits total)
        w.write_bits(1, 1); // non-zero trailing bit
        let bad_pad = w.finish();
        assert!(decode_webfoot_lz_raw(&bad_pad, WEBFOOT_LZ_MAX_OUTPUT).is_err());
        // Allowed when strict_padding = false
        let ok_non_strict =
            decode_webfoot_lz_raw_with_options(&bad_pad, WEBFOOT_LZ_MAX_OUTPUT, None, false)
                .unwrap();
        assert_eq!(ok_non_strict.bytes, [0x00]);

        // Invalid hdr8 comp_type / uncomp_size
        let mut bad_hdr8 = encode_webfoot_lz_hdr8(b"hello world").unwrap();
        bad_hdr8[0] = 3; // invalid comp_type
        assert!(decode_webfoot_lz_hdr8(&bad_hdr8, WEBFOOT_LZ_MAX_OUTPUT).is_err());

        // Output limit exceeded
        let valid = encode_webfoot_lz_raw(&[0x42; 32]).unwrap();
        assert!(decode_webfoot_lz_raw(&valid, 16).is_err());

        // Invalid backreference before any output
        let mut w_bad = WebfootBitWriter::new(16);
        w_bad.write_bits(0b000, 3);
        w_bad.write_bits(1, 7); // short match d=1 with empty output
        w_bad.write_bits(0, 2);
        let bad_ref = w_bad.finish();
        assert!(decode_webfoot_lz_raw(&bad_ref, WEBFOOT_LZ_MAX_OUTPUT).is_err());
    }
}
