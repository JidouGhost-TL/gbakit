//! Camelot GBA custom compression codecs (`compress.camelot-lz`):
//! - **Format 0** (`0x00`): LSB-first adaptive-distance LZSS (`DECOMP1`).
//! - **Format 1** (`0x01`): MSB-first flag-byte LZSS (`DECOMP1`).
//! - **Raw Format 1** (no header byte): MSB-first flag-byte LZSS (`DECOMP3`, used inside sub-archives).
//! - **Format 2** (`0x02`): LSB-first adaptive-distance LZSS with 16-nibble Move-To-Front (MTF)
//!   literal encoding (`DECOMP2`, designed for 4bpp tile data).
//! - **Thumb `BL` BCJ Post-Filter**: In-place branch-relocation filter converting stored absolute
//!   offsets in Thumb `BL` instruction pairs (`0xF000..=0xF7FF`, `0xF800..=0xFFFF`) back to
//!   PC-relative targets.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed output size (2 MiB) for Camelot compressed streams.
pub const CAMELOT_LZ_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Maximum match length encodable by Format 0 / Format 2 (`127 + 10 = 137`).
const FMT02_MAX_MATCH_LEN: usize = 137;
/// Maximum back-reference distance for Format 0 / Format 2 (`4095 + 32 + 1 = 4128`).
const FMT02_MAX_DIST: usize = 4128;
/// Maximum match length encodable by Format 1 / Raw Format 1 (`255 + 17 = 272`).
const FMT1_MAX_MATCH_LEN: usize = 272;
/// Maximum back-reference distance for Format 1 / Raw Format 1 (`0xFFF = 4095`).
const FMT1_MAX_DIST: usize = 4095;

/// Identifies which Camelot IWRAM compression variant a stream uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CamelotLzFormat {
    /// Leading `0x00` byte: LSB-first adaptive-distance LZSS (`DECOMP1`).
    Format0,
    /// Leading `0x01` byte: MSB-first byte-oriented flag-byte LZSS (`DECOMP1`).
    Format1,
    /// No leading header byte: raw Format 1 MSB-first LZSS (`DECOMP3`).
    Format1Raw,
    /// Leading `0x02` byte: LSB-first adaptive-distance LZSS + 16-nibble MTF literals (`DECOMP2`).
    Format2,
}

impl CamelotLzFormat {
    /// Canonical short name for reporting and subkind labels.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Format0 => "camelot-lz0",
            Self::Format1 => "camelot-lz1",
            Self::Format1Raw => "camelot-lz1-raw",
            Self::Format2 => "camelot-lz2-mtf",
        }
    }

    /// Leading format tag byte, or `None` for headerless Raw Format 1 (`DECOMP3`).
    #[must_use]
    pub const fn header_byte(self) -> Option<u8> {
        match self {
            Self::Format0 => Some(0x00),
            Self::Format1 => Some(0x01),
            Self::Format1Raw => None,
            Self::Format2 => Some(0x02),
        }
    }
}

/// Decode-time statistics for a Camelot compressed stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CamelotLzStats {
    /// Codec variant decoded.
    pub format: CamelotLzFormat,
    /// Exact number of compressed bytes consumed (including the leading format byte, if any).
    pub consumed: usize,
    /// Exact number of decompressed output bytes produced.
    pub output_len: usize,
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of LZ back-reference matches decoded.
    pub matches: usize,
}

/// LSB-first bitstream reader matching Camelot Format 0 / Format 2.
struct LsbBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    nbits: u32,
}

impl<'a> LsbBitReader<'a> {
    fn new(data: &'a [u8], offset: usize) -> Self {
        Self {
            data,
            pos: offset,
            buf: 0,
            nbits: 0,
        }
    }

    #[inline]
    fn read_bit(&mut self) -> Result<u32> {
        if self.nbits == 0 {
            let Some(&b) = self.data.get(self.pos) else {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            };
            self.pos += 1;
            self.buf = u32::from(b);
            self.nbits = 8;
        }
        let bit = self.buf & 1;
        self.buf >>= 1;
        self.nbits -= 1;
        Ok(bit)
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        debug_assert!(n <= 12);
        while self.nbits < n {
            let Some(&b) = self.data.get(self.pos) else {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            };
            self.pos += 1;
            self.buf |= u32::from(b) << self.nbits;
            self.nbits += 8;
        }
        let val = self.buf & ((1u32 << n) - 1);
        self.buf >>= n;
        self.nbits -= n;
        Ok(val)
    }

    /// Exact number of bytes from which at least 1 bit has been consumed.
    #[inline]
    fn bytes_consumed(&self) -> usize {
        self.pos.saturating_sub((self.nbits / 8) as usize)
    }
}

/// LSB-first bitstream writer for Format 0 / Format 2 encoding.
struct LsbBitWriter {
    out: Vec<u8>,
    buf: u32,
    nbits: u32,
}

impl LsbBitWriter {
    fn with_header(header: u8) -> Self {
        Self {
            out: vec![header],
            buf: 0,
            nbits: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, val: u32, n: u32) {
        if n == 0 {
            return;
        }
        self.buf |= (val & ((1u32 << n) - 1)) << self.nbits;
        self.nbits += n;
        while self.nbits >= 8 {
            self.out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.nbits -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.out.push((self.buf & 0xFF) as u8);
        }
        self.out
    }
}

/// Read Format 0 / Format 2 back-reference length. Returns `Ok(None)` on EOF marker.
#[inline]
fn read_fmt02_length(br: &mut LsbBitReader<'_>) -> Result<Option<usize>> {
    if br.read_bit()? == 0 {
        return Ok(Some(2));
    }
    if br.read_bit()? == 0 {
        return Ok(Some(3));
    }
    if br.read_bit()? == 0 {
        return Ok(Some(4));
    }
    if br.read_bit()? == 0 {
        return Ok(Some(5));
    }
    if br.read_bit()? == 0 {
        return Ok(Some(if br.read_bit()? == 0 { 6 } else { 7 }));
    }
    let v = br.read_bits(2)?;
    if v != 0 {
        return Ok(Some((v as usize) + 7));
    }
    let w = br.read_bits(7)?;
    if w == 0 {
        return Ok(None);
    }
    Ok(Some((w as usize) + 10))
}

/// Read Format 0 / Format 2 adaptive 1-based back-reference distance.
#[inline]
fn read_fmt02_dist(br: &mut LsbBitReader<'_>, out_len: usize) -> Result<usize> {
    if br.read_bit()? == 1 {
        return Ok((br.read_bits(5)? as usize) + 1);
    }
    let bits = match out_len.checked_sub(0x21) {
        None => 12,
        Some(avail) if avail >= 0x800 => 12,
        Some(avail) => usize::BITS - avail.leading_zeros(),
    };
    Ok((br.read_bits(bits)? as usize) + 0x21)
}

#[inline]
fn copy_overlap(out: &mut Vec<u8>, dist: usize, length: usize, max_output: usize) -> Result<()> {
    if dist == 0 || dist > out.len() {
        return Err(Error::InvalidField {
            what: "Camelot LZ back-reference distance",
            value: dist as u64,
        });
    }
    let new_len = out.len().checked_add(length).ok_or(Error::InvalidField {
        what: "Camelot LZ output length overflow",
        value: length as u64,
    })?;
    if new_len > max_output {
        return Err(Error::InvalidField {
            what: "Camelot LZ output exceeds max_output",
            value: new_len as u64,
        });
    }
    let start = out.len() - dist;
    for src in start..start + length {
        let b = out[src];
        out.push(b);
    }
    Ok(())
}

/// Decode a Camelot **Format 0** (`0x00`, LSB-first adaptive-distance LZSS) stream.
pub fn decode_camelot_format0_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CamelotLzStats)> {
    let Some(&first) = input.first() else {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    };
    if first != 0x00 {
        return Err(Error::InvalidField {
            what: "Camelot Format 0 header byte",
            value: u64::from(first),
        });
    }

    let cap = max_output.min(CAMELOT_LZ_MAX_OUTPUT);
    let mut br = LsbBitReader::new(input, 1);
    let mut out = Vec::with_capacity(input.len().min(cap).min(65536));
    let mut literals = 0usize;
    let mut matches = 0usize;

    loop {
        if br.read_bit()? == 1 {
            if out.len() >= cap {
                return Err(Error::InvalidField {
                    what: "Camelot Format 0 output exceeds max_output",
                    value: (out.len() + 1) as u64,
                });
            }
            out.push(br.read_bits(8)? as u8);
            literals += 1;
        } else {
            let Some(length) = read_fmt02_length(&mut br)? else {
                break;
            };
            let dist = read_fmt02_dist(&mut br, out.len())?;
            copy_overlap(&mut out, dist, length, cap)?;
            matches += 1;
        }
    }

    let consumed = br.bytes_consumed();
    let stats = CamelotLzStats {
        format: CamelotLzFormat::Format0,
        consumed,
        output_len: out.len(),
        literals,
        matches,
    };
    Ok((DecodeOutcome { bytes: out, consumed }, stats))
}

/// Decode a Camelot **Format 0** (`0x00`) stream.
pub fn decode_camelot_format0(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_camelot_format0_with_stats(input, max_output).map(|(o, _)| o)
}

/// Decode a Camelot **Raw Format 1** (`DECOMP3`, headerless MSB-first flag-byte LZSS) stream.
pub fn decode_camelot_format1_raw_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CamelotLzStats)> {
    let cap = max_output.min(CAMELOT_LZ_MAX_OUTPUT);
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(input.len().min(cap).min(65536));
    let mut literals = 0usize;
    let mut matches = 0usize;

    loop {
        let Some(&flags) = input.get(pos) else {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        };
        pos += 1;

        for bit_idx in (0..8u8).rev() {
            if ((flags >> bit_idx) & 1) != 0 {
                let Some(pair) = input.get(pos..pos + 2) else {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: input.len().saturating_sub(pos),
                    });
                };
                let b0 = pair[0];
                let b1 = pair[1];
                pos += 2;

                let dist = (usize::from(b0 & 0xF0) << 4) | usize::from(b1);
                let len_nib = usize::from(b0 & 0x0F);
                let length = if len_nib == 0 {
                    if dist == 0 {
                        let stats = CamelotLzStats {
                            format: CamelotLzFormat::Format1Raw,
                            consumed: pos,
                            output_len: out.len(),
                            literals,
                            matches,
                        };
                        return Ok((
                            DecodeOutcome {
                                bytes: out,
                                consumed: pos,
                            },
                            stats,
                        ));
                    }
                    let Some(&ext) = input.get(pos) else {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    };
                    pos += 1;
                    usize::from(ext) + 17
                } else {
                    len_nib + 1
                };
                copy_overlap(&mut out, dist, length, cap)?;
                matches += 1;
            } else {
                let Some(&lit) = input.get(pos) else {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                };
                pos += 1;
                if out.len() >= cap {
                    return Err(Error::InvalidField {
                        what: "Camelot Format 1 output exceeds max_output",
                        value: (out.len() + 1) as u64,
                    });
                }
                out.push(lit);
                literals += 1;
            }
        }
    }
}

/// Decode a Camelot **Raw Format 1** (`DECOMP3`, no header byte) stream.
pub fn decode_camelot_format1_raw(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_camelot_format1_raw_with_stats(input, max_output).map(|(o, _)| o)
}

/// Decode a Camelot **Format 1** (`0x01`, MSB-first flag-byte LZSS) stream.
pub fn decode_camelot_format1_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CamelotLzStats)> {
    let Some(&first) = input.first() else {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    };
    if first != 0x01 {
        return Err(Error::InvalidField {
            what: "Camelot Format 1 header byte",
            value: u64::from(first),
        });
    }
    let (mut outcome, mut stats) = decode_camelot_format1_raw_with_stats(&input[1..], max_output)?;
    let consumed = outcome.consumed.checked_add(1).ok_or(Error::InvalidField {
        what: "Camelot Format 1 consumed overflow",
        value: outcome.consumed as u64,
    })?;
    outcome.consumed = consumed;
    stats.format = CamelotLzFormat::Format1;
    stats.consumed = consumed;
    Ok((outcome, stats))
}

/// Decode a Camelot **Format 1** (`0x01`) stream.
pub fn decode_camelot_format1(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_camelot_format1_with_stats(input, max_output).map(|(o, _)| o)
}

#[inline]
fn mtf_get(mtf: &mut [u8; 16], idx: usize) -> u8 {
    let val = mtf[idx];
    mtf.copy_within(0..idx, 1);
    mtf[0] = val;
    val
}

/// Decode a Camelot **Format 2** (`0x02`, LSB-first adaptive-distance LZSS + 16-nibble MTF literals) stream.
pub fn decode_camelot_format2_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CamelotLzStats)> {
    let Some(&first) = input.first() else {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    };
    if first != 0x02 {
        return Err(Error::InvalidField {
            what: "Camelot Format 2 header byte",
            value: u64::from(first),
        });
    }

    let cap = max_output.min(CAMELOT_LZ_MAX_OUTPUT);
    let mut br = LsbBitReader::new(input, 1);
    let mut mtf: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    let mut out = Vec::with_capacity(input.len().min(cap).min(65536));
    let mut literals = 0usize;
    let mut matches = 0usize;

    loop {
        if br.read_bit()? == 1 {
            if out.len() >= cap {
                return Err(Error::InvalidField {
                    what: "Camelot Format 2 output exceeds max_output",
                    value: (out.len() + 1) as u64,
                });
            }
            let bits = if br.read_bit()? == 1 {
                2
            } else if br.read_bit()? == 1 {
                3
            } else {
                4
            };
            let lo = mtf_get(&mut mtf, br.read_bits(bits)? as usize);
            let hi = mtf_get(&mut mtf, br.read_bits(bits)? as usize);
            out.push((hi << 4) | lo);
            literals += 1;
        } else {
            let Some(length) = read_fmt02_length(&mut br)? else {
                break;
            };
            let dist = read_fmt02_dist(&mut br, out.len())?;
            copy_overlap(&mut out, dist, length, cap)?;
            matches += 1;
        }
    }

    let consumed = br.bytes_consumed();
    let stats = CamelotLzStats {
        format: CamelotLzFormat::Format2,
        consumed,
        output_len: out.len(),
        literals,
        matches,
    };
    Ok((DecodeOutcome { bytes: out, consumed }, stats))
}

/// Decode a Camelot **Format 2** (`0x02`) stream.
pub fn decode_camelot_format2(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_camelot_format2_with_stats(input, max_output).map(|(o, _)| o)
}

/// Dispatch on leading format byte (`0x00`, `0x01`, or `0x02`) and decode a Camelot LZ stream.
pub fn decode_camelot_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, CamelotLzStats)> {
    let Some(&fmt) = input.first() else {
        return Err(Error::Truncated {
            offset: 0,
            needed: 1,
            available: 0,
        });
    };
    match fmt {
        0x00 => decode_camelot_format0_with_stats(input, max_output),
        0x01 => decode_camelot_format1_with_stats(input, max_output),
        0x02 => decode_camelot_format2_with_stats(input, max_output),
        other => Err(Error::InvalidField {
            what: "Camelot LZ format byte",
            value: u64::from(other),
        }),
    }
}

/// Dispatch on leading format byte (`0x00`, `0x01`, or `0x02`) and decode a Camelot LZ stream.
pub fn decode_camelot_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_camelot_lz_with_stats(input, max_output).map(|(o, _)| o)
}

/// Apply Camelot's in-place Thumb `BL` branch-relocation post-filter to a decompressed code overlay.
///
/// Scans 16-bit halfword pairs `(hw0, hw1)` where `(hw0 >> 11) == 0x1E` and `(hw1 >> 11) == 0x1F`
/// and converts the stored 23-bit absolute branch target back into a PC-relative Thumb `BL` offset.
pub fn apply_camelot_thumb_bl_bcj(buf: &mut [u8]) {
    let halfwords = buf.len() / 2;
    for idx in 1..halfwords {
        let off1 = idx * 2;
        let off0 = off1 - 2;
        let hw1 = u16::from_le_bytes([buf[off1], buf[off1 + 1]]);
        if (hw1 >> 11) != 0x1F {
            continue;
        }
        let hw0 = u16::from_le_bytes([buf[off0], buf[off0 + 1]]);
        if (hw0 >> 11) != 0x1E {
            continue;
        }
        let abs = ((u32::from(hw0 & 0x07FF) << 11) | u32::from(hw1 & 0x07FF)) << 1;
        let rel = abs.wrapping_sub(off1 as u32);
        let new_hw0 = (((rel >> 12) & 0x07FF) | 0xF000) as u16;
        let new_hw1 = (((rel >> 1) & 0x07FF) | 0xF800) as u16;
        buf[off0..off0 + 2].copy_from_slice(&new_hw0.to_le_bytes());
        buf[off1..off1 + 2].copy_from_slice(&new_hw1.to_le_bytes());
    }
}

/// Inverse of [`apply_camelot_thumb_bl_bcj`]: converts PC-relative Thumb `BL` instruction pairs
/// into absolute target offsets for better compression of Thumb code overlays.
pub fn reverse_camelot_thumb_bl_bcj(buf: &mut [u8]) {
    let halfwords = buf.len() / 2;
    for idx in 1..halfwords {
        let off1 = idx * 2;
        let off0 = off1 - 2;
        let hw1 = u16::from_le_bytes([buf[off1], buf[off1 + 1]]);
        if (hw1 >> 11) != 0x1F {
            continue;
        }
        let hw0 = u16::from_le_bytes([buf[off0], buf[off0 + 1]]);
        if (hw0 >> 11) != 0x1E {
            continue;
        }
        let rel = ((u32::from(hw0 & 0x07FF) << 11) | u32::from(hw1 & 0x07FF)) << 1;
        let abs = rel.wrapping_add(off1 as u32);
        let new_hw0 = (((abs >> 12) & 0x07FF) | 0xF000) as u16;
        let new_hw1 = (((abs >> 1) & 0x07FF) | 0xF800) as u16;
        buf[off0..off0 + 2].copy_from_slice(&new_hw0.to_le_bytes());
        buf[off1..off1 + 2].copy_from_slice(&new_hw1.to_le_bytes());
    }
}

// -----------------------------------------------------------------------------
// Encoders (symmetric compression for round-trip testing and repacking)
// -----------------------------------------------------------------------------

fn find_best_match(data: &[u8], pos: usize, max_dist: usize, max_len: usize) -> Option<(usize, usize)> {
    let remaining = data.len().saturating_sub(pos);
    if remaining < 2 || pos == 0 {
        return None;
    }
    let search_start = pos.saturating_sub(max_dist);
    let cap_len = remaining.min(max_len);
    let mut best_len = 1usize;
    let mut best_dist = 0usize;

    let first = data[pos];
    let second = data[pos + 1];
    let mut cand = pos;
    while cand > search_start {
        cand -= 1;
        if data[cand] == first && data[cand + 1] == second {
            let mut l = 2usize;
            while l < cap_len && data[cand + l] == data[pos + l] {
                l += 1;
            }
            if l > best_len {
                best_len = l;
                best_dist = pos - cand;
                if best_len == cap_len {
                    break;
                }
            }
        }
    }

    if best_len >= 2 {
        Some((best_dist, best_len))
    } else {
        None
    }
}

fn write_fmt02_length(bw: &mut LsbBitWriter, length: usize) {
    match length {
        2 => bw.write_bits(0, 1),
        3 => {
            bw.write_bits(1, 1);
            bw.write_bits(0, 1);
        }
        4 => {
            bw.write_bits(0b11, 2);
            bw.write_bits(0, 1);
        }
        5 => {
            bw.write_bits(0b111, 3);
            bw.write_bits(0, 1);
        }
        6 => {
            bw.write_bits(0b1111, 4);
            bw.write_bits(0, 1);
            bw.write_bits(0, 1);
        }
        7 => {
            bw.write_bits(0b1111, 4);
            bw.write_bits(0, 1);
            bw.write_bits(1, 1);
        }
        8..=10 => {
            bw.write_bits(0b11111, 5);
            bw.write_bits((length - 7) as u32, 2);
        }
        11..=FMT02_MAX_MATCH_LEN => {
            bw.write_bits(0b11111, 5);
            bw.write_bits(0, 2);
            bw.write_bits((length - 10) as u32, 7);
        }
        _ => unreachable!("length out of Format 0/2 range"),
    }
}

fn write_fmt02_eof(bw: &mut LsbBitWriter) {
    bw.write_bits(0, 1); // match flag
    bw.write_bits(0b11111, 5);
    bw.write_bits(0, 2);
    bw.write_bits(0, 7);
}

fn write_fmt02_dist(bw: &mut LsbBitWriter, dist: usize, out_len: usize) {
    if dist <= 32 {
        bw.write_bits(1, 1);
        bw.write_bits((dist - 1) as u32, 5);
    } else {
        bw.write_bits(0, 1);
        let bits = match out_len.checked_sub(0x21) {
            None => 12,
            Some(avail) if avail >= 0x800 => 12,
            Some(avail) => usize::BITS - avail.leading_zeros(),
        };
        bw.write_bits((dist - 0x21) as u32, bits);
    }
}

/// Encode bytes into a valid Camelot **Format 0** (`0x00`) compressed stream.
pub fn encode_camelot_format0(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > CAMELOT_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Camelot Format 0 input exceeds max_output",
            value: data.len() as u64,
        });
    }
    let mut bw = LsbBitWriter::with_header(0x00);
    let mut pos = 0usize;
    while pos < data.len() {
        if let Some((dist, len)) = find_best_match(data, pos, FMT02_MAX_DIST, FMT02_MAX_MATCH_LEN) {
            // Check that adaptive distance bit-width can represent `dist`.
            let max_long_dist = match pos.checked_sub(0x21) {
                None => 0x21 + 0xFFF,
                Some(avail) if avail >= 0x800 => 0x21 + 0xFFF,
                Some(avail) => {
                    let bits = usize::BITS - avail.leading_zeros();
                    0x21 + ((1usize << bits) - 1)
                }
            };
            if dist <= 32 || dist <= max_long_dist {
                bw.write_bits(0, 1);
                write_fmt02_length(&mut bw, len);
                write_fmt02_dist(&mut bw, dist, pos);
                pos += len;
                continue;
            }
        }
        bw.write_bits(1, 1);
        bw.write_bits(u32::from(data[pos]), 8);
        pos += 1;
    }
    write_fmt02_eof(&mut bw);
    Ok(bw.finish())
}

/// Encode bytes into a valid Camelot **Raw Format 1** (`DECOMP3`, no header byte) compressed stream.
pub fn encode_camelot_format1_raw(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > CAMELOT_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Camelot Format 1 input exceeds max_output",
            value: data.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    let mut pos = 0usize;

    loop {
        let flag_idx = out.len();
        out.push(0);
        let mut flags = 0u8;
        let mut done = false;

        for bit_idx in (0..8u8).rev() {
            if pos >= data.len() {
                flags |= 1 << bit_idx;
                out.push(0x00);
                out.push(0x00);
                done = true;
                break;
            }
            if let Some((dist, len)) =
                find_best_match(data, pos, FMT1_MAX_DIST, FMT1_MAX_MATCH_LEN)
            {
                flags |= 1 << bit_idx;
                let hi_dist = ((dist >> 4) & 0xF0) as u8;
                let lo_dist = (dist & 0xFF) as u8;
                if len <= 16 {
                    out.push(hi_dist | ((len - 1) as u8));
                    out.push(lo_dist);
                } else {
                    out.push(hi_dist);
                    out.push(lo_dist);
                    out.push((len - 17) as u8);
                }
                pos += len;
            } else {
                out.push(data[pos]);
                pos += 1;
            }
        }

        out[flag_idx] = flags;
        if done {
            break;
        }
    }

    Ok(out)
}

/// Encode bytes into a valid Camelot **Format 1** (`0x01`) compressed stream.
pub fn encode_camelot_format1(data: &[u8]) -> Result<Vec<u8>> {
    let raw = encode_camelot_format1_raw(data)?;
    let mut out = Vec::with_capacity(raw.len() + 1);
    out.push(0x01);
    out.extend_from_slice(&raw);
    Ok(out)
}

/// Encode bytes into a valid Camelot **Format 2** (`0x02`, LZSS + 16-nibble MTF) compressed stream.
pub fn encode_camelot_format2(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > CAMELOT_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Camelot Format 2 input exceeds max_output",
            value: data.len() as u64,
        });
    }
    let mut bw = LsbBitWriter::with_header(0x02);
    let mut mtf: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    let mut pos = 0usize;

    while pos < data.len() {
        if let Some((dist, len)) = find_best_match(data, pos, FMT02_MAX_DIST, FMT02_MAX_MATCH_LEN) {
            let max_long_dist = match pos.checked_sub(0x21) {
                None => 0x21 + 0xFFF,
                Some(avail) if avail >= 0x800 => 0x21 + 0xFFF,
                Some(avail) => {
                    let bits = usize::BITS - avail.leading_zeros();
                    0x21 + ((1usize << bits) - 1)
                }
            };
            if dist <= 32 || dist <= max_long_dist {
                bw.write_bits(0, 1);
                write_fmt02_length(&mut bw, len);
                write_fmt02_dist(&mut bw, dist, pos);
                pos += len;
                continue;
            }
        }
        let b = data[pos];
        let lo_val = b & 0x0F;
        let hi_val = b >> 4;
        let lo_idx = mtf.iter().position(|&x| x == lo_val).unwrap();
        let _ = mtf_get(&mut mtf, lo_idx);
        let hi_idx = mtf.iter().position(|&x| x == hi_val).unwrap();
        let _ = mtf_get(&mut mtf, hi_idx);

        let max_idx = lo_idx.max(hi_idx);
        bw.write_bits(1, 1); // literal flag
        let bits = if max_idx < 4 {
            bw.write_bits(1, 1);
            2
        } else if max_idx < 8 {
            bw.write_bits(0, 1);
            bw.write_bits(1, 1);
            3
        } else {
            bw.write_bits(0, 1);
            bw.write_bits(0, 1);
            4
        };
        bw.write_bits(lo_idx as u32, bits);
        bw.write_bits(hi_idx as u32, bits);
        pos += 1;
    }

    write_fmt02_eof(&mut bw);
    Ok(bw.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload() -> Vec<u8> {
        let mut v = Vec::new();
        // Mix of repeated runs (overlapping copies), 4bpp-like nibble locality, and unique bytes
        for block in 0..8u8 {
            for i in 0..32u8 {
                v.push((block << 4) | (i & 0x0F));
            }
            v.extend(std::iter::repeat_n(block ^ 0x5A, 48));
            v.extend_from_slice(b"CAMELOT_TEST_PATTERN_0123456789_");
        }
        v
    }

    #[test]
    fn format0_roundtrip_and_stats() {
        let raw = sample_payload();
        let enc = encode_camelot_format0(&raw).unwrap();
        assert_eq!(enc[0], 0x00);
        let (out, stats) = decode_camelot_format0_with_stats(&enc, CAMELOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(out.bytes, raw);
        assert_eq!(out.consumed, enc.len());
        assert_eq!(stats.format, CamelotLzFormat::Format0);
        assert_eq!(stats.output_len, raw.len());
        assert!(stats.matches > 0);
        // Dispatch via decode_camelot_lz
        let disp = decode_camelot_lz(&enc, CAMELOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(disp.bytes, raw);
    }

    #[test]
    fn format1_and_raw_decomp3_roundtrip() {
        let raw = sample_payload();
        let enc = encode_camelot_format1(&raw).unwrap();
        assert_eq!(enc[0], 0x01);
        let (out, stats) = decode_camelot_format1_with_stats(&enc, CAMELOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(out.bytes, raw);
        assert_eq!(out.consumed, enc.len());
        assert_eq!(stats.format, CamelotLzFormat::Format1);

        let enc_raw = encode_camelot_format1_raw(&raw).unwrap();
        let (out_raw, stats_raw) =
            decode_camelot_format1_raw_with_stats(&enc_raw, CAMELOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(out_raw.bytes, raw);
        assert_eq!(out_raw.consumed, enc_raw.len());
        assert_eq!(stats_raw.format, CamelotLzFormat::Format1Raw);
    }

    #[test]
    fn format2_mtf_roundtrip() {
        let raw = sample_payload();
        let enc = encode_camelot_format2(&raw).unwrap();
        assert_eq!(enc[0], 0x02);
        let (out, stats) = decode_camelot_format2_with_stats(&enc, CAMELOT_LZ_MAX_OUTPUT).unwrap();
        assert_eq!(out.bytes, raw);
        assert_eq!(out.consumed, enc.len());
        assert_eq!(stats.format, CamelotLzFormat::Format2);
        assert!(stats.literals > 0);
        assert!(stats.matches > 0);
    }

    #[test]
    fn empty_payload_roundtrips_all_formats() {
        for enc in [
            encode_camelot_format0(&[]).unwrap(),
            encode_camelot_format1(&[]).unwrap(),
            encode_camelot_format2(&[]).unwrap(),
        ] {
            let out = decode_camelot_lz(&enc, CAMELOT_LZ_MAX_OUTPUT).unwrap();
            assert!(out.bytes.is_empty());
            assert_eq!(out.consumed, enc.len());
        }
        let enc_raw = encode_camelot_format1_raw(&[]).unwrap();
        let out_raw = decode_camelot_format1_raw(&enc_raw, CAMELOT_LZ_MAX_OUTPUT).unwrap();
        assert!(out_raw.bytes.is_empty());
    }

    #[test]
    fn thumb_bl_bcj_roundtrip_and_non_bl_untouched() {
        // Construct a Thumb code buffer with non-BL instructions and 2 BL pairs:
        // offset 0x00: push {r4, lr} = 0xB510
        // offset 0x02: BL +0x100 (rel = 0x100 -> hi11=0, lo11=0x80 -> hw0=0xF000, hw1=0xF880)
        // offset 0x06: mov r0, #1 = 0x2001
        // offset 0x08: BL -0x20 (rel = 0xFFFF_FFE0 -> hi11=0x7FF, lo11=0x7F0 -> hw0=0xF7FF, hw1=0xFFF0)
        // offset 0x0C: pop {r4, pc} = 0xBD10
        let original_hws: [u16; 7] = [0xB510, 0xF000, 0xF880, 0x2001, 0xF7FF, 0xFFF0, 0xBD10];
        let mut buf: Vec<u8> = original_hws.iter().flat_map(|w| w.to_le_bytes()).collect();
        let expected = buf.clone();

        reverse_camelot_thumb_bl_bcj(&mut buf);
        // Non-BL instructions must be untouched
        assert_eq!(&buf[0..2], &0xB510u16.to_le_bytes());
        assert_eq!(&buf[6..8], &0x2001u16.to_le_bytes());
        assert_eq!(&buf[12..14], &0xBD10u16.to_le_bytes());
        // BL pairs must have changed
        assert_ne!(&buf[2..6], &expected[2..6]);
        assert_ne!(&buf[8..12], &expected[8..12]);

        apply_camelot_thumb_bl_bcj(&mut buf);
        assert_eq!(buf, expected);
    }

    #[test]
    fn rejects_malformed_and_truncated_inputs() {
        assert!(decode_camelot_lz(&[], CAMELOT_LZ_MAX_OUTPUT).is_err());
        assert!(decode_camelot_lz(&[0x03, 0x00, 0x00], CAMELOT_LZ_MAX_OUTPUT).is_err());
        assert!(decode_camelot_format0(&[0x00], CAMELOT_LZ_MAX_OUTPUT).is_err());
        assert!(decode_camelot_format1(&[0x01], CAMELOT_LZ_MAX_OUTPUT).is_err());
        assert!(decode_camelot_format1_raw(&[], CAMELOT_LZ_MAX_OUTPUT).is_err());
        assert!(decode_camelot_format2(&[0x02], CAMELOT_LZ_MAX_OUTPUT).is_err());

        // Format 1 invalid back-reference (dist > out.len())
        assert!(decode_camelot_format1_raw(&[0x80, 0x01, 0x05], CAMELOT_LZ_MAX_OUTPUT).is_err());

        // Output cap enforcement
        let raw = vec![0xAAu8; 256];
        let enc0 = encode_camelot_format0(&raw).unwrap();
        assert!(decode_camelot_format0(&enc0, 64).is_err());
        let enc1 = encode_camelot_format1(&raw).unwrap();
        assert!(decode_camelot_format1(&enc1, 64).is_err());
        let enc2 = encode_camelot_format2(&raw).unwrap();
        assert!(decode_camelot_format2(&enc2, 64).is_err());
    }
}
