//! Razorback Developments Compact (Headerless 6-byte) PuCrunch codec (`compress.razorback-pucrunch`).
//!
//! Clean-room reverse-engineered from *LEGO Knights' Kingdom* (`BKNE`, ARM IWRAM decompressor at
//! `0x083ED778..0x083EDAA4`) and verified identically across *2-in-1: LEGO Knights' Kingdom +
//! Bionicle* (`BL5P`), *Bionicle: Maze of Shadows* (`BILE`), and *Atomic Betty* (`BAWE`).
//!
//! ## Wire Format
//! Unlike standard `"pu"`-tagged GBA PuCrunch (`16`-byte header), Razorback strips the load/end
//! addresses, `"pu"` magic, `0x0258` constant, and reserved words, keeping only the 6 core
//! decoder parameters immediately followed by the RLE lookup table and MSB-first bitstream:
//! - `+0x00`: `esc` (`u8`) — initial escape prefix (`< (1 << esc_bits)` when `esc_bits < 8`)
//! - `+0x01`: `esc_bits` (`u8`, `0..=8`) — escape prefix bit width
//! - `+0x02`: `max_gamma` (`u8`, `1..=8`) — maximum Elias-gamma bit count
//! - `+0x03`: `max1_gamma` (`u8`, `1 << (max_gamma - 1)`) — RLE long-length threshold
//! - `+0x04`: `extra_bits` (`u8`, `0..=7`) — extra LZ distance high bits
//! - `+0x05`: `rle_count` (`u8`, `0..=32`) — RLE dictionary table entry count
//! - `+0x06..+0x06 + rle_count`: 1-indexed RLE lookup table bytes
//! - `+0x06 + rle_count..`: MSB-first PuCrunch bitstream terminated by `g_dist == 2 * max1_gamma - 1`

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Fixed compact header byte length before the variable-length RLE lookup table.
pub const RAZORBACK_PUCRUNCH_HEADER_LEN: usize = 6;

/// Maximum number of entries in the 1-indexed RLE lookup table (`0..=32`).
pub const RAZORBACK_PUCRUNCH_MAX_RLE_TABLE: usize = 32;

/// Default maximum decompressed output size (`4 MiB`).
pub const RAZORBACK_PUCRUNCH_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Exact 32-byte ARM instruction body of the Razorback Compact PuCrunch header loader
/// (`ldrb r5, [r0], #1; strb r5, [sp]; ...`), verified at `BKNE 0x083ED79C`, `BL5P 0x08BED79C`,
/// `BILE 0x087E58E4`, and `BAWE 0x083D812C`.
pub const RAZORBACK_PUCRUNCH_ARM_SIG: [u8; 32] = [
    0x01, 0x50, 0xD0, 0xE4, 0x00, 0x50, 0xCD, 0xE5, 0x01, 0x50, 0xD0, 0xE4, 0x08, 0x50, 0xCD, 0xE5,
    0x08, 0x50, 0x65, 0xE2, 0x0C, 0x50, 0xCD, 0xE5, 0x01, 0x50, 0xD0, 0xE4, 0x10, 0x50, 0xCD, 0xE5,
];

/// Parsed Razorback Compact PuCrunch header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RazorbackPuCrunchHeader {
    /// Initial escape prefix (`+0x00`).
    pub esc: u8,
    /// Escape prefix bit width (`+0x01`, `0..=8`).
    pub esc_bits: u8,
    /// Maximum Elias-gamma bit count (`+0x02`, `1..=8`).
    pub max_gamma: u8,
    /// `1 << (max_gamma - 1)` (`+0x03`).
    pub max1_gamma: u8,
    /// Extra LZ distance high bits (`+0x04`, `0..=7`).
    pub extra_bits: u8,
    /// 1-indexed RLE lookup table (`+0x06..+0x06 + rle_count`, max 32 bytes).
    pub rle_table: Vec<u8>,
}

impl RazorbackPuCrunchHeader {
    /// Total byte length of this header including its RLE table.
    #[must_use]
    pub fn header_len(&self) -> usize {
        RAZORBACK_PUCRUNCH_HEADER_LEN + self.rle_table.len()
    }
}

/// Decode-time statistics for a Razorback Compact PuCrunch stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RazorbackPuCrunchStats {
    /// Parsed 6-byte header + RLE lookup table.
    pub header: RazorbackPuCrunchHeader,
    /// Exact compressed byte length consumed.
    pub consumed: usize,
    /// Exact decompressed output length in bytes.
    pub decompressed_len: usize,
}

#[inline]
fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse and validate a Razorback Compact PuCrunch 6-byte header + RLE table at `input[0]`.
pub fn parse_razorback_pucrunch_header(input: &[u8]) -> Result<RazorbackPuCrunchHeader> {
    if input.len() < RAZORBACK_PUCRUNCH_HEADER_LEN {
        return Err(trunc(0, RAZORBACK_PUCRUNCH_HEADER_LEN, input.len()));
    }
    let esc = input[0];
    let esc_bits = input[1];
    let max_gamma = input[2];
    let max1_gamma = input[3];
    let extra_bits = input[4];
    let rle_count = input[5] as usize;

    if esc_bits > 8 {
        return Err(Error::InvalidField {
            what: "razorback_pucrunch_esc_bits",
            value: u64::from(esc_bits),
        });
    }
    if esc_bits < 8 && u16::from(esc) >= (1u16 << esc_bits) {
        return Err(Error::InvalidField {
            what: "razorback_pucrunch_esc",
            value: u64::from(esc),
        });
    }
    if !(1..=8).contains(&max_gamma) {
        return Err(Error::InvalidField {
            what: "razorback_pucrunch_max_gamma",
            value: u64::from(max_gamma),
        });
    }
    let expected_max1 = 1u8 << (max_gamma - 1);
    if max1_gamma != expected_max1 {
        return Err(Error::InvalidField {
            what: "razorback_pucrunch_max1_gamma",
            value: u64::from(max1_gamma),
        });
    }
    if extra_bits > 7 {
        return Err(Error::InvalidField {
            what: "razorback_pucrunch_extra_bits",
            value: u64::from(extra_bits),
        });
    }
    if rle_count > RAZORBACK_PUCRUNCH_MAX_RLE_TABLE {
        return Err(Error::InvalidField {
            what: "razorback_pucrunch_rle_count",
            value: rle_count as u64,
        });
    }
    let end = RAZORBACK_PUCRUNCH_HEADER_LEN + rle_count;
    if input.len() < end {
        return Err(trunc(RAZORBACK_PUCRUNCH_HEADER_LEN, rle_count, input.len()));
    }

    Ok(RazorbackPuCrunchHeader {
        esc,
        esc_bits,
        max_gamma,
        max1_gamma,
        extra_bits,
        rle_table: input[RAZORBACK_PUCRUNCH_HEADER_LEN..end].to_vec(),
    })
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    reg: u16,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            reg: 0x80,
        }
    }

    #[inline]
    fn next_bit(&mut self) -> Result<u32> {
        self.reg = (self.reg & 0xFF) << 1;
        if (self.reg & 0xFF) == 0 {
            if self.pos >= self.data.len() {
                return Err(trunc(self.pos, 1, self.data.len()));
            }
            self.reg = (u16::from(self.data[self.pos]) << 1) | 1;
            self.pos += 1;
        }
        Ok(u32::from((self.reg >> 8) & 1))
    }

    #[inline]
    fn get_bits(&mut self, count: u8, init: u32) -> Result<u32> {
        let mut val = init;
        for _ in 0..count {
            let b = self.next_bit()?;
            val = (val << 1) | b;
        }
        Ok(val)
    }

    #[inline]
    fn get_gamma(&mut self, max_gamma: u8) -> Result<u32> {
        let mut cnt = 1u8;
        loop {
            let b = self.next_bit()?;
            if b == 0 {
                break;
            }
            cnt += 1;
            if cnt == max_gamma {
                break;
            }
        }
        self.get_bits(cnt - 1, 1)
    }
}

/// Decode a Razorback Compact PuCrunch stream, returning both [`DecodeOutcome`] and
/// [`RazorbackPuCrunchStats`].
pub fn decode_razorback_pucrunch_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, RazorbackPuCrunchStats)> {
    let header = parse_razorback_pucrunch_header(input)?;
    let mut br = BitReader::new(input, header.header_len());

    let mut esc = u32::from(header.esc);
    let esc_bits = header.esc_bits;
    let esc_shift = 8 - esc_bits;
    let max_gamma = header.max_gamma;
    let max1_gamma = u32::from(header.max1_gamma);
    let eof_marker = (max1_gamma * 2) - 1;
    let extra_bits = header.extra_bits;

    let mut out = Vec::new();

    loop {
        let v = br.get_bits(esc_bits, 0)?;
        if v != esc {
            let b = br.get_bits(esc_shift, v)? as u8;
            if out.len() >= max_output {
                return Err(Error::InvalidField {
                    what: "razorback_pucrunch_max_output",
                    value: (out.len() + 1) as u64,
                });
            }
            out.push(b);
            continue;
        }

        let g = br.get_gamma(max_gamma)?;
        if g == 1 {
            let b1 = br.get_bits(1, 0)?;
            if b1 == 0 {
                // 2-byte short LZ copy with dist_hi = 0.
                let dist_lo = br.get_bits(8, 0)? as usize;
                let dist = 256 - dist_lo;
                if dist == 0 || dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "razorback_pucrunch_short_lz_dist",
                        value: dist as u64,
                    });
                }
                if out.len() + 2 > max_output {
                    return Err(Error::InvalidField {
                        what: "razorback_pucrunch_max_output",
                        value: (out.len() + 2) as u64,
                    });
                }
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                continue;
            }

            let b2 = br.get_bits(1, 0)?;
            if b2 == 0 {
                // Update escape prefix and emit literal using the previous escape prefix.
                let old_esc = esc;
                esc = br.get_bits(esc_bits, 0)?;
                let b = br.get_bits(esc_shift, old_esc)? as u8;
                if out.len() >= max_output {
                    return Err(Error::InvalidField {
                        what: "razorback_pucrunch_max_output",
                        value: (out.len() + 1) as u64,
                    });
                }
                out.push(b);
                continue;
            }

            // RLE run.
            let mut rlen = br.get_gamma(max_gamma)?;
            let mut rlen_hi = 0u32;
            if rlen >= max1_gamma {
                rlen = br.get_bits(9 - max_gamma, rlen)? & 0xFF;
                let g2 = br.get_gamma(max_gamma)?;
                rlen_hi = g2 - 1;
            }
            let sym_idx = br.get_gamma(max_gamma)?;
            let sym = if sym_idx < 0x20 {
                let idx = sym_idx as usize;
                if idx == 0 || idx > header.rle_table.len() {
                    return Err(Error::InvalidField {
                        what: "razorback_pucrunch_rle_idx",
                        value: u64::from(sym_idx),
                    });
                }
                header.rle_table[idx - 1]
            } else {
                (br.get_bits(3, sym_idx)? & 0xFF) as u8
            };
            let count = ((rlen & 0xFF) + 1 + (rlen_hi << 8)) as usize;
            if out.len().saturating_add(count) > max_output {
                return Err(Error::InvalidField {
                    what: "razorback_pucrunch_max_output",
                    value: (out.len().saturating_add(count)) as u64,
                });
            }
            out.resize(out.len() + count, sym);
        } else {
            let g_dist = br.get_gamma(max_gamma)?;
            if g_dist == eof_marker {
                let consumed = br.pos;
                let decompressed_len = out.len();
                return Ok((
                    DecodeOutcome {
                        bytes: out,
                        consumed,
                    },
                    RazorbackPuCrunchStats {
                        header,
                        consumed,
                        decompressed_len,
                    },
                ));
            }
            let dist_hi = br.get_bits(extra_bits, g_dist - 1)? as usize;
            let dist_lo = br.get_bits(8, 0)? as usize;
            let dist = (dist_hi << 8) + (256 - dist_lo);
            if dist == 0 || dist > out.len() {
                return Err(Error::InvalidField {
                    what: "razorback_pucrunch_lz_dist",
                    value: dist as u64,
                });
            }
            let length = (g + 1) as usize;
            if out.len().saturating_add(length) > max_output {
                return Err(Error::InvalidField {
                    what: "razorback_pucrunch_max_output",
                    value: (out.len().saturating_add(length)) as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}

/// Decode a Razorback Compact PuCrunch stream into raw bytes.
pub fn decode_razorback_pucrunch(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_razorback_pucrunch_with_stats(input, max_output)?;
    Ok(outcome)
}

struct BitWriter {
    bytes: Vec<u8>,
    cur: u8,
    bits: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            cur: 0,
            bits: 0,
        }
    }

    fn write_bits(&mut self, val: u32, count: u8) {
        for i in (0..count).rev() {
            self.cur = (self.cur << 1) | (((val >> i) & 1) as u8);
            self.bits += 1;
            if self.bits == 8 {
                self.bytes.push(self.cur);
                self.cur = 0;
                self.bits = 0;
            }
        }
    }

    fn write_gamma(&mut self, val: u32, max_gamma: u8) {
        debug_assert!(val >= 1);
        let bit_len = (32 - val.leading_zeros()) as u8;
        debug_assert!(bit_len <= max_gamma);
        for _ in 1..bit_len {
            self.write_bits(1, 1);
        }
        if bit_len < max_gamma {
            self.write_bits(0, 1);
        }
        if bit_len > 1 {
            self.write_bits(val & ((1u32 << (bit_len - 1)) - 1), bit_len - 1);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.cur <<= 8 - self.bits;
            self.bytes.push(self.cur);
        }
        self.bytes
    }
}

/// Encode raw bytes into a valid Razorback Compact PuCrunch stream (`esc_bits = 2`,
/// `max_gamma = 8`, `extra_bits = 3`) using greedy RLE + LZ77 + literal encoding.
pub fn encode_razorback_pucrunch(data: &[u8]) -> Result<Vec<u8>> {
    let esc: u8 = 0;
    let esc_bits: u8 = 2;
    let esc_shift: u8 = 8 - esc_bits;
    let max_gamma: u8 = 8;
    let max1_gamma: u8 = 1 << (max_gamma - 1); // 0x80
    let eof_marker: u32 = (u32::from(max1_gamma) * 2) - 1; // 0xFF
    let extra_bits: u8 = 3;
    let max_lz_dist: usize = ((eof_marker as usize - 1) << extra_bits) + 256;
    let max_lz_len: usize = ((1usize << max_gamma) - 1) + 1; // 256

    // Build a small RLE table of up to 16 most frequent run bytes.
    let mut freq = [0usize; 256];
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut run = 1;
        while i + run < data.len() && data[i + run] == b {
            run += 1;
        }
        if run >= 3 {
            freq[b as usize] += run;
        }
        i += run;
    }
    let mut syms: Vec<(usize, u8)> = freq
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c > 0)
        .map(|(b, &c)| (c, b as u8))
        .collect();
    syms.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let rle_table: Vec<u8> = syms.into_iter().take(16).map(|(_, b)| b).collect();

    let mut out = Vec::with_capacity(RAZORBACK_PUCRUNCH_HEADER_LEN + rle_table.len() + data.len());
    out.push(esc);
    out.push(esc_bits);
    out.push(max_gamma);
    out.push(max1_gamma);
    out.push(extra_bits);
    out.push(rle_table.len() as u8);
    out.extend_from_slice(&rle_table);

    let mut bw = BitWriter::new();
    let mut pos = 0usize;
    while pos < data.len() {
        // 1. Check RLE run.
        let b = data[pos];
        let mut rle_len = 1usize;
        while pos + rle_len < data.len() && data[pos + rle_len] == b && rle_len < 127 {
            rle_len += 1;
        }
        if rle_len >= 4 {
            if let Some(idx) = rle_table.iter().position(|&x| x == b) {
                bw.write_bits(u32::from(esc), esc_bits);
                bw.write_gamma(1, max_gamma); // g == 1
                bw.write_bits(1, 1); // b1 == 1
                bw.write_bits(1, 1); // b2 == 1 -> RLE
                bw.write_gamma((rle_len - 1) as u32, max_gamma);
                bw.write_gamma((idx + 1) as u32, max_gamma);
                pos += rle_len;
                continue;
            }
        }

        // 2. Check greedy LZ match (bounded search window for fast encoding).
        let search_back = pos.min(max_lz_dist).min(4096);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_len = (data.len() - pos).min(max_lz_len);
        if max_len >= 3 && search_back > 0 {
            for d in 1..=search_back {
                if data[pos - d] != b || data[pos - d + 1] != data[pos + 1] {
                    continue;
                }
                let mut l = 2;
                while l < max_len && data[pos - d + l] == data[pos + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = d;
                    if l >= 32 {
                        break;
                    }
                }
            }
        }

        if best_len >= 3 {
            let g_len = (best_len - 1) as u32;
            let dist_hi = (best_dist - 1) >> 8;
            let dist_lo = (256 - (best_dist - (dist_hi << 8))) & 0xFF;
            let g_dist = (dist_hi >> extra_bits) + 1;
            let extra = dist_hi & ((1 << extra_bits) - 1);
            if g_dist < eof_marker as usize {
                bw.write_bits(u32::from(esc), esc_bits);
                bw.write_gamma(g_len, max_gamma);
                bw.write_gamma(g_dist as u32, max_gamma);
                bw.write_bits(extra as u32, extra_bits);
                bw.write_bits(dist_lo as u32, 8);
                pos += best_len;
                continue;
            }
        }

        // 3. Literal byte.
        let top = b >> esc_shift;
        let low = b & ((1u8 << esc_shift) - 1);
        if top == esc {
            // Emit via escape-change keeping the same escape value.
            bw.write_bits(u32::from(esc), esc_bits);
            bw.write_gamma(1, max_gamma);
            bw.write_bits(1, 1); // b1 == 1
            bw.write_bits(0, 1); // b2 == 0 -> change escape + output old escape literal
            bw.write_bits(u32::from(esc), esc_bits);
            bw.write_bits(u32::from(low), esc_shift);
        } else {
            bw.write_bits(u32::from(b), 8);
        }
        pos += 1;
    }

    // EOF marker: esc, g = 2, g_dist = eof_marker.
    bw.write_bits(u32::from(esc), esc_bits);
    bw.write_gamma(2, max_gamma);
    bw.write_gamma(eof_marker, max_gamma);

    out.extend_from_slice(&bw.finish());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_small() {
        for input in [
            b"".as_slice(),
            b"A",
            b"Hello, Razorback!",
            b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        ] {
            let enc = encode_razorback_pucrunch(input).expect("encode");
            let dec = decode_razorback_pucrunch(&enc, RAZORBACK_PUCRUNCH_MAX_OUTPUT).expect("decode");
            assert_eq!(dec.bytes, input);
            assert_eq!(dec.consumed, enc.len());
        }
    }

    #[test]
    fn roundtrip_structured_and_repetitive_data() {
        let mut src = Vec::new();
        for i in 0u8..64 {
            src.extend_from_slice(&[i, i, i, i, i, i]);
        }
        for i in 0..512 {
            src.push(((i * 37) ^ (i >> 3)) as u8);
        }
        let copy = src.clone();
        src.extend_from_slice(&copy);

        let enc = encode_razorback_pucrunch(&src).expect("encode");
        assert!(enc.len() < src.len());
        let (dec, stats) =
            decode_razorback_pucrunch_with_stats(&enc, RAZORBACK_PUCRUNCH_MAX_OUTPUT)
                .expect("decode");
        assert_eq!(dec.bytes, src);
        assert_eq!(stats.consumed, enc.len());
        assert_eq!(stats.decompressed_len, src.len());
    }

    #[test]
    fn rejects_invalid_headers() {
        // Bad max1_gamma (not 1 << (max_gamma - 1))
        assert!(parse_razorback_pucrunch_header(&[0, 1, 8, 0x40, 0, 0]).is_err());
        // Bad max_gamma (0 or 9)
        assert!(parse_razorback_pucrunch_header(&[0, 1, 0, 0x80, 0, 0]).is_err());
        assert!(parse_razorback_pucrunch_header(&[0, 1, 9, 0x80, 0, 0]).is_err());
        // Bad esc >= (1 << esc_bits)
        assert!(parse_razorback_pucrunch_header(&[4, 2, 8, 0x80, 0, 0]).is_err());
        // Bad rle_count > 32
        assert!(parse_razorback_pucrunch_header(&[0, 1, 8, 0x80, 0, 33]).is_err());
    }
}
