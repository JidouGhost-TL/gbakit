//! Griptonite Mode-3 bit-packed Elias-gamma LZ77 + dictionary RLE codec.
//!
//! Layout (little-endian, 4-byte aligned):
//! - `+0x00`: `u32 LE` control word:
//!   - bits `0..8`: `dict_len` (dictionary size in bytes, non-zero multiple of 4, `<= 32`)
//!   - bits `8..16`: `initial_escape` (initial escape prefix value)
//!   - bits `16..24`: `dist_extra_bits` (extra distance bits beyond the 8 low bits)
//!   - bits `24..32`: `prefix_bits` (`0..=8`; literal suffix width is `8 - prefix_bits`)
//! - `+0x04..+0x04+dict_len`: dictionary byte table (up to 32 bytes)
//! - `+0x04+dict_len..`: 32-bit little-endian word-buffered MSB-first bitstream terminated by
//!   an Elias-gamma distance high-part value of `0xFF`.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u32_at, Error, Result};

/// Maximum dictionary size in bytes.
pub const GRIPTONITE_M3_MAX_DICT: usize = 32;

/// Maximum uncompressed output accepted (512 KiB).
pub const GRIPTONITE_M3_MAX_OUTPUT: usize = 512 * 1024;

/// Parsed 4-byte Griptonite Mode-3 codec header plus dictionary bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteM3Header {
    /// Dictionary length in bytes (`4..=32`, multiple of 4).
    pub dict_len: u8,
    /// Initial escape prefix (`0..(1 << prefix_bits)`).
    pub initial_escape: u8,
    /// Extra distance bits for long back-references (`0..=16`).
    pub dist_extra_bits: u8,
    /// Literal prefix bit width (`0..=8`).
    pub prefix_bits: u8,
    /// Inline RLE dictionary bytes (`len == dict_len`).
    pub dict: Vec<u8>,
}

/// Parse and validate the Mode-3 codec header and dictionary table at `input[0..]`.
pub fn parse_griptonite_m3_header(input: &[u8]) -> Result<GriptoniteM3Header> {
    if input.len() < 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 8,
            available: input.len(),
        });
    }
    let word = u32_at(input, 0)?;
    let dict_len = (word & 0xFF) as u8;
    let initial_escape = ((word >> 8) & 0xFF) as u8;
    let dist_extra_bits = ((word >> 16) & 0xFF) as u8;
    let prefix_bits = ((word >> 24) & 0xFF) as u8;

    if dict_len == 0
        || (dict_len & 3) != 0
        || usize::from(dict_len) > GRIPTONITE_M3_MAX_DICT
        || prefix_bits > 8
        || dist_extra_bits > 16
        || u32::from(initial_escape) >= (1u32 << prefix_bits)
    {
        return Err(Error::InvalidField {
            what: "Griptonite Mode-3 header",
            value: u64::from(word),
        });
    }
    let dict_end = 4 + usize::from(dict_len);
    if input.len() < dict_end {
        return Err(Error::Truncated {
            offset: 4,
            needed: usize::from(dict_len),
            available: input.len().saturating_sub(4),
        });
    }

    Ok(GriptoniteM3Header {
        dict_len,
        initial_escape,
        dist_extra_bits,
        prefix_bits,
        dict: input[4..dict_end].to_vec(),
    })
}

struct WordBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits_left: u8,
}

impl<'a> WordBitReader<'a> {
    fn new(data: &'a [u8], start: usize) -> Self {
        Self {
            data,
            pos: start,
            buf: 0,
            bits_left: 0,
        }
    }

    #[inline]
    fn read_bit(&mut self) -> Result<u32> {
        if self.bits_left == 0 {
            if self.pos + 4 > self.data.len() {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 4,
                    available: self.data.len().saturating_sub(self.pos),
                });
            }
            self.buf = u32_at(self.data, self.pos)?;
            self.pos += 4;
            self.bits_left = 32;
        }
        let bit = self.buf >> 31;
        self.buf <<= 1;
        self.bits_left -= 1;
        Ok(bit)
    }

    #[inline]
    fn read_bits(&mut self, n: u8) -> Result<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.read_bit()?;
        }
        Ok(v)
    }

    #[inline]
    fn read_elias(&mut self) -> Result<u32> {
        let mut ones = 0u8;
        while ones < 7 {
            if self.read_bit()? == 0 {
                break;
            }
            ones += 1;
        }
        if ones == 0 {
            return Ok(1);
        }
        let lo = self.read_bits(ones)?;
        Ok((1u32 << ones) | lo)
    }
}

/// Decompress a raw Griptonite Mode-3 stream starting at `input[0]` (without the 4-byte outer wrapper).
pub fn decode_griptonite_m3(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_griptonite_m3_header(input)?;
    let limit = max_output.min(GRIPTONITE_M3_MAX_OUTPUT);
    let prefix_bits = hdr.prefix_bits;
    let suffix_bits = 8 - prefix_bits;
    let dist_extra = hdr.dist_extra_bits;
    let mut esc = u32::from(hdr.initial_escape);

    let mut reader = WordBitReader::new(input, 4 + usize::from(hdr.dict_len));
    let mut out = Vec::new();

    loop {
        let prefix = if prefix_bits > 0 {
            reader.read_bits(prefix_bits)?
        } else {
            0
        };
        if prefix != esc {
            let suffix = if suffix_bits > 0 {
                reader.read_bits(suffix_bits)?
            } else {
                0
            };
            if out.len() >= limit {
                return Err(Error::InvalidField {
                    what: "Griptonite Mode-3 max_output limit",
                    value: out.len() as u64,
                });
            }
            out.push(((prefix << suffix_bits) | suffix) as u8);
            continue;
        }

        let r6 = reader.read_elias()?;
        if r6 == 1 {
            if reader.read_bit()? == 0 {
                // Short 2-byte back-reference with 8-bit distance.
                let d = reader.read_bits(8)? as usize;
                let dist = d + 1;
                if dist > out.len() || out.len() + 2 > limit {
                    return Err(Error::InvalidField {
                        what: "Griptonite Mode-3 short backref",
                        value: dist as u64,
                    });
                }
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            } else if reader.read_bit()? == 0 {
                // Swap escape prefix and emit literal byte with old escape prefix.
                let new_esc = if prefix_bits > 0 {
                    reader.read_bits(prefix_bits)?
                } else {
                    0
                };
                let old_esc = esc;
                esc = new_esc;
                let suffix = if suffix_bits > 0 {
                    reader.read_bits(suffix_bits)?
                } else {
                    0
                };
                if out.len() >= limit {
                    return Err(Error::InvalidField {
                        what: "Griptonite Mode-3 literal overflow",
                        value: out.len() as u64,
                    });
                }
                out.push(((old_esc << suffix_bits) | suffix) as u8);
            } else {
                // RLE fill (dictionary or inline raw byte).
                let mut run_lo = reader.read_elias()?;
                let mut run_hi = 0u32;
                if run_lo >= 0x80 {
                    let eb = reader.read_bit()?;
                    run_lo = ((run_lo << 1) | eb) & 0xFF;
                    run_hi = reader.read_elias()? - 1;
                }
                let idx = reader.read_elias()? as usize;
                let val = if idx < 0x20 {
                    *hdr.dict.get(idx - 1).ok_or(Error::InvalidField {
                        what: "Griptonite Mode-3 dict index",
                        value: idx as u64,
                    })?
                } else {
                    let lo3 = reader.read_bits(3)?;
                    (((idx as u32) << 3) | lo3) as u8
                };
                let run = (run_lo as usize) + 1 + ((run_hi as usize) << 8);
                if out.len() + run > limit {
                    return Err(Error::InvalidField {
                        what: "Griptonite Mode-3 RLE overflow",
                        value: (out.len() + run) as u64,
                    });
                }
                out.resize(out.len() + run, val);
            }
        } else {
            let r5 = reader.read_elias()?;
            if r5 == 0xFF {
                return Ok(DecodeOutcome {
                    bytes: out,
                    consumed: reader.pos,
                });
            }
            let mut fp = r5 - 1;
            if dist_extra > 0 {
                fp = (fp << dist_extra) | reader.read_bits(dist_extra)?;
            }
            let d_lo = reader.read_bits(8)?;
            let dist = ((fp as usize) << 8) + (d_lo as usize) + 1;
            let count = (r6 as usize) + 1;
            if dist > out.len() || out.len() + count > limit {
                return Err(Error::InvalidField {
                    what: "Griptonite Mode-3 LZ backref",
                    value: dist as u64,
                });
            }
            for _ in 0..count {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}

/// Returns `true` if `input` decodes cleanly as a Griptonite Mode-3 stream.
pub fn detect_griptonite_m3(input: &[u8]) -> bool {
    decode_griptonite_m3(input, GRIPTONITE_M3_MAX_OUTPUT).is_ok()
}

struct WordBitWriter {
    words: Vec<u8>,
    buf: u32,
    bits_used: u8,
}

impl WordBitWriter {
    fn new() -> Self {
        Self {
            words: Vec::new(),
            buf: 0,
            bits_used: 0,
        }
    }

    #[inline]
    fn write_bit(&mut self, bit: u32) {
        self.buf = (self.buf << 1) | (bit & 1);
        self.bits_used += 1;
        if self.bits_used == 32 {
            self.words.extend_from_slice(&self.buf.to_le_bytes());
            self.buf = 0;
            self.bits_used = 0;
        }
    }

    #[inline]
    fn write_bits(&mut self, val: u32, n: u8) {
        for shift in (0..n).rev() {
            self.write_bit((val >> shift) & 1);
        }
    }

    #[inline]
    fn write_elias(&mut self, val: u32) {
        debug_assert!((1..=255).contains(&val));
        let ones = (31 - val.leading_zeros()) as u8;
        for _ in 0..ones {
            self.write_bit(1);
        }
        if ones < 7 {
            self.write_bit(0);
        }
        if ones > 0 {
            self.write_bits(val & ((1u32 << ones) - 1), ones);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits_used > 0 {
            self.buf <<= 32 - self.bits_used;
            self.words.extend_from_slice(&self.buf.to_le_bytes());
        }
        self.words
    }
}

/// Encode bytes into a valid Griptonite Mode-3 stream (without the 4-byte outer graphics wrapper).
pub fn encode_griptonite_m3(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > GRIPTONITE_M3_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Griptonite Mode-3 encode input length",
            value: data.len() as u64,
        });
    }

    // Choose the least-frequent 2-bit prefix as the initial escape prefix.
    let mut prefix_counts = [0usize; 4];
    for &b in data {
        prefix_counts[usize::from(b >> 6)] += 1;
    }
    let esc = prefix_counts
        .iter()
        .enumerate()
        .min_by_key(|&(_, &c)| c)
        .map(|(i, _)| i as u8)
        .unwrap_or(0);

    // Build a 4-byte RLE dictionary from the 4 most-frequent bytes.
    let mut freq = [0usize; 256];
    for &b in data {
        freq[usize::from(b)] += 1;
    }
    let mut by_freq: Vec<(usize, u8)> = freq
        .iter()
        .enumerate()
        .map(|(b, &c)| (c, b as u8))
        .collect();
    by_freq.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let dict = [by_freq[0].1, by_freq[1].1, by_freq[2].1, by_freq[3].1];

    let prefix_bits = 2u8;
    let suffix_bits = 6u8;
    let dist_extra = 0u8;

    let mut bw = WordBitWriter::new();
    let mut i = 0usize;
    while i < data.len() {
        // Check for RLE run >= 4 of a dictionary byte.
        let b = data[i];
        let mut run = 1usize;
        while i + run < data.len() && data[i + run] == b && run < 127 {
            run += 1;
        }
        if run >= 4 {
            if let Some(d_idx) = dict.iter().position(|&x| x == b) {
                bw.write_bits(u32::from(esc), prefix_bits);
                bw.write_elias(1);
                bw.write_bit(1);
                bw.write_bit(1);
                bw.write_elias((run - 1) as u32);
                bw.write_elias((d_idx + 1) as u32);
                i += run;
                continue;
            }
        }

        // Emit literal byte (if its prefix matches `esc`, emit escape-preserving literal).
        let p = b >> suffix_bits;
        let s = b & ((1u8 << suffix_bits) - 1);
        if p == esc {
            bw.write_bits(u32::from(esc), prefix_bits);
            bw.write_elias(1);
            bw.write_bit(1);
            bw.write_bit(0);
            bw.write_bits(u32::from(esc), prefix_bits);
            bw.write_bits(u32::from(s), suffix_bits);
        } else {
            bw.write_bits(u32::from(p), prefix_bits);
            bw.write_bits(u32::from(s), suffix_bits);
        }
        i += 1;
    }

    // EOF sentinel: escape prefix, r6 = 2, r5 = 0xFF.
    bw.write_bits(u32::from(esc), prefix_bits);
    bw.write_elias(2);
    bw.write_elias(0xFF);

    let bitstream = bw.finish();
    let hdr_word = u32::from(4u8)
        | (u32::from(esc) << 8)
        | (u32::from(dist_extra) << 16)
        | (u32::from(prefix_bits) << 24);
    let mut out = Vec::with_capacity(8 + bitstream.len());
    out.extend_from_slice(&hdr_word.to_le_bytes());
    out.extend_from_slice(&dict);
    out.extend_from_slice(&bitstream);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_griptonite_m3() {
        let mut data = Vec::new();
        for i in 0..256u16 {
            data.push((i & 0xFF) as u8);
        }
        data.extend_from_slice(&[0x00; 96]);
        data.extend_from_slice(&[0xFF; 48]);
        data.extend_from_slice(&[0x12, 0x34, 0x56, 0x78].repeat(16));

        let enc = encode_griptonite_m3(&data).unwrap();
        assert!(detect_griptonite_m3(&enc));
        let dec = decode_griptonite_m3(&enc, GRIPTONITE_M3_MAX_OUTPUT).unwrap();
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(dec.bytes, data);
    }

    #[test]
    fn rejects_invalid_headers() {
        assert!(!detect_griptonite_m3(&[0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(decode_griptonite_m3(&[3, 0, 0, 2, 0, 0, 0, 0], 1024).is_err());
        assert!(decode_griptonite_m3(&[4, 0, 0, 9, 0, 0, 0, 0], 1024).is_err());
        // initial_escape >= (1 << prefix_bits) must be rejected:
        // prefix_bits = 2 => valid escape is 0..=3; initial_escape = 4 is out of range.
        assert!(parse_griptonite_m3_header(&[4, 4, 0, 2, 0, 0, 0, 0]).is_err());
        // prefix_bits = 0 => valid escape is 0; initial_escape = 1 is out of range.
        assert!(parse_griptonite_m3_header(&[4, 1, 0, 0, 0, 0, 0, 0]).is_err());
        // Boundary valid case: prefix_bits = 2, initial_escape = 3.
        assert!(parse_griptonite_m3_header(&[4, 3, 0, 2, 0, 0, 0, 0]).is_ok());
    }
}
