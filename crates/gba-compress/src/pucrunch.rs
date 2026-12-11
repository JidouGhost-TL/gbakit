//! GBA PuCrunch (`compress.pucrunch`) decompressor, encoder, and stream detector.
//!
//! Supports both raw PuCrunch streams (`u16 load_addr`, `"pu"`, 16-byte header + RLE table +
//! MSB-first bitstream) and Full Fat's 4-byte little-endian `uncomp_size` wrapper (`PUC`).

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Two-byte ASCII magic `"pu"` at offset `+2` of a raw PuCrunch stream (`+6` when wrapped).
pub const MAGIC_PUCRUNCH: &[u8; 2] = b"pu";

/// Constant 16-bit LE field at raw offset `+7` (`0x0258`) observed across GBA PuCrunch streams.
pub const PUCRUNCH_GBA_CONST: u16 = 0x0258;

/// Fixed raw PuCrunch header length before the variable-length RLE dictionary table.
pub const PUCRUNCH_RAW_HEADER_LEN: usize = 16;

/// Length of the optional Full Fat `u32 LE` uncompressed-size wrapper prefix.
pub const PUCRUNCH_WRAPPER_LEN: usize = 4;

/// Maximum number of entries in the 1-indexed RLE lookup table (`1..=31`).
pub const PUCRUNCH_MAX_RLE_TABLE: usize = 31;

/// Default maximum decompressed output size (4 MiB) for PuCrunch streams.
pub const PUCRUNCH_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Parsed raw PuCrunch stream header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuCrunchHeader {
    /// Target load address field (`+0x00`, skipped by GBA decoder).
    pub load_addr: u16,
    /// Target end address field (`+0x04`, skipped by GBA decoder).
    pub end_addr: u16,
    /// Initial escape prefix (`+0x06`).
    pub esc: u8,
    /// Fixed GBA constant (`+0x07`, `0x0258` in retail GBA streams).
    pub gba_const: u16,
    /// Escape prefix bit width (`+0x09`, `0..=8`).
    pub esc_bits: u8,
    /// Maximum Elias-gamma bit count (`+0x0A`, `1..=9`).
    pub max_gamma: u8,
    /// `1 << (max_gamma - 1)` (`+0x0B`).
    pub max1_gamma: u8,
    /// Extra LZ distance high bits (`+0x0C`, `0..=7`).
    pub extra_bits: u8,
    /// Reserved 16-bit LE field (`+0x0D`).
    pub reserved: u16,
    /// RLE dictionary table entries (`+0x10..+0x10 + rle_count`, max 31 bytes).
    pub rle_table: Vec<u8>,
}

impl PuCrunchHeader {
    /// Total byte length of this raw header including its RLE table.
    #[must_use]
    pub fn header_len(&self) -> usize {
        PUCRUNCH_RAW_HEADER_LEN + self.rle_table.len()
    }
}

/// Decode-time statistics for a PuCrunch stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuCrunchStats {
    /// Parsed raw PuCrunch header.
    pub header: PuCrunchHeader,
    /// Whether the stream had a verified 4-byte Full Fat `u32 LE` uncompressed-size wrapper.
    pub wrapped: bool,
    /// Exact compressed byte length consumed (including wrapper if present).
    pub consumed: usize,
    /// Exact decompressed output length in bytes.
    pub decompressed_len: usize,
}

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse a raw PuCrunch header starting at `input[0]` (`&input[2..4] == b"pu"`).
pub fn parse_pucrunch_header(input: &[u8]) -> Result<PuCrunchHeader> {
    if input.len() < PUCRUNCH_RAW_HEADER_LEN {
        return Err(trunc(0, PUCRUNCH_RAW_HEADER_LEN, input.len()));
    }
    if &input[2..4] != MAGIC_PUCRUNCH {
        return Err(Error::BadMagic {
            offset: 2,
            expected: u16::from_le_bytes(*MAGIC_PUCRUNCH) as u32,
            found: u16::from_le_bytes([input[2], input[3]]) as u32,
        });
    }

    let load_addr = u16::from_le_bytes([input[0], input[1]]);
    let end_addr = u16::from_le_bytes([input[4], input[5]]);
    let esc = input[6];
    let gba_const = u16::from_le_bytes([input[7], input[8]]);
    let esc_bits = input[9];
    let max_gamma = input[10];
    let max1_gamma = input[11];
    let extra_bits = input[12];
    let reserved = u16::from_le_bytes([input[13], input[14]]);
    let rle_count = input[15] as usize;

    if esc_bits > 8 {
        return Err(Error::InvalidField {
            what: "pucrunch_esc_bits",
            value: esc_bits as u64,
        });
    }
    if !(1..=9).contains(&max_gamma) {
        return Err(Error::InvalidField {
            what: "pucrunch_max_gamma",
            value: max_gamma as u64,
        });
    }
    let expected_max1 = 1u16 << (max_gamma - 1);
    if max1_gamma as u16 != expected_max1 {
        return Err(Error::InvalidField {
            what: "pucrunch_max1_gamma",
            value: max1_gamma as u64,
        });
    }
    if extra_bits > 7 {
        return Err(Error::InvalidField {
            what: "pucrunch_extra_bits",
            value: extra_bits as u64,
        });
    }
    if rle_count > PUCRUNCH_MAX_RLE_TABLE {
        return Err(Error::InvalidField {
            what: "pucrunch_rle_count",
            value: rle_count as u64,
        });
    }
    let header_end = PUCRUNCH_RAW_HEADER_LEN + rle_count;
    if input.len() < header_end {
        return Err(trunc(PUCRUNCH_RAW_HEADER_LEN, rle_count, input.len()));
    }

    Ok(PuCrunchHeader {
        load_addr,
        end_addr,
        esc,
        gba_const,
        esc_bits,
        max_gamma,
        max1_gamma,
        extra_bits,
        reserved,
        rle_table: input[PUCRUNCH_RAW_HEADER_LEN..header_end].to_vec(),
    })
}

/// Fast header-only pre-filter for GBA PuCrunch streams starting at `input[0]` (raw stream).
#[must_use]
pub fn detect_pucrunch_raw(input: &[u8]) -> bool {
    if input.len() < PUCRUNCH_RAW_HEADER_LEN {
        return false;
    }
    if &input[2..4] != MAGIC_PUCRUNCH {
        return false;
    }
    if u16::from_le_bytes([input[7], input[8]]) != PUCRUNCH_GBA_CONST {
        return false;
    }
    let esc_bits = input[9];
    let max_gamma = input[10];
    let max1_gamma = input[11];
    let extra_bits = input[12];
    let rle_count = input[15] as usize;
    esc_bits <= 8
        && (7..=9).contains(&max_gamma)
        && (max1_gamma as u16) == (1u16 << (max_gamma - 1))
        && extra_bits <= 7
        && rle_count <= PUCRUNCH_MAX_RLE_TABLE
        && PUCRUNCH_RAW_HEADER_LEN + rle_count <= input.len()
}

struct PuCrunchBitReader<'a> {
    input: &'a [u8],
    pos: usize,
    bitbuf: u16,
}

impl<'a> PuCrunchBitReader<'a> {
    fn new(input: &'a [u8], start: usize) -> Self {
        Self {
            input,
            pos: start,
            bitbuf: 0x80,
        }
    }

    #[inline]
    fn get_bit(&mut self) -> Result<u32> {
        self.bitbuf <<= 1;
        if (self.bitbuf & 0xFF) == 0 {
            if self.pos >= self.input.len() {
                return Err(trunc(self.pos, 1, self.input.len()));
            }
            self.bitbuf = ((self.input[self.pos] as u16) << 1) | 1;
            self.pos += 1;
        }
        let bit = ((self.bitbuf >> 8) & 1) as u32;
        self.bitbuf &= 0xFF;
        Ok(bit)
    }

    #[inline]
    fn get_bits(&mut self, count: u8, init: u32) -> Result<u32> {
        let mut v = init;
        for _ in 0..count {
            let b = self.get_bit()?;
            v = (v << 1) | b;
        }
        Ok(v)
    }

    #[inline]
    fn get_gamma(&mut self, max_gamma: u8) -> Result<u32> {
        let mut bits = 1u8;
        while bits < max_gamma {
            if self.get_bit()? == 0 {
                break;
            }
            bits += 1;
        }
        self.get_bits(bits - 1, 1)
    }
}

/// Decode a raw PuCrunch stream starting at `input[0]`, returning both the decoded bytes
/// and stream statistics.
pub fn decode_pucrunch_raw_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, PuCrunchStats)> {
    let header = parse_pucrunch_header(input)?;
    let max_output = max_output.min(PUCRUNCH_MAX_OUTPUT);

    let mut esc = header.esc as u32;
    let esc_bits = header.esc_bits;
    let esc_bits_comp = 8 - esc_bits;
    let max_gamma = header.max_gamma;
    let max1_gamma = header.max1_gamma as u32;
    let eof_code = max1_gamma * 2 - 1;
    let extra_bits = header.extra_bits;

    let mut br = PuCrunchBitReader::new(input, header.header_len());
    let initial_cap = input.len().saturating_mul(2).min(max_output).min(64 * 1024);
    let mut out = Vec::with_capacity(initial_cap);

    loop {
        if out.len() > max_output {
            return Err(Error::ResourceLimit {
                resource: "pucrunch_decoded_bytes",
                requested: out.len() as u64,
                limit: max_output as u64,
            });
        }

        let sel = br.get_bits(esc_bits, 0)?;
        if sel != esc {
            let rest = br.get_bits(esc_bits_comp, sel)?;
            if out.len() >= max_output {
                return Err(Error::ResourceLimit {
                    resource: "pucrunch_decoded_bytes",
                    requested: (out.len() + 1) as u64,
                    limit: max_output as u64,
                });
            }
            out.push((rest & 0xFF) as u8);
            continue;
        }

        let val = br.get_gamma(max_gamma)?;
        if val == 1 {
            let b1 = br.get_bit()?;
            if b1 == 0 {
                // Short LZ match: length = 2, dist_hi = 0.
                let d_lo = br.get_bits(8, 0)? as usize;
                let dist = if d_lo != 0 { 256 - d_lo } else { 256 };
                if dist > out.len() {
                    return Err(Error::Malformed(format!(
                        "pucrunch short LZ backreference out of bounds: dist={dist} > out_len={}",
                        out.len()
                    )));
                }
                let new_len = out.len().checked_add(2).ok_or(Error::ResourceLimit {
                    resource: "pucrunch_decoded_bytes",
                    requested: u64::MAX,
                    limit: max_output as u64,
                })?;
                if new_len > max_output {
                    return Err(Error::ResourceLimit {
                        resource: "pucrunch_decoded_bytes",
                        requested: new_len as u64,
                        limit: max_output as u64,
                    });
                }
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            } else {
                let b2 = br.get_bit()?;
                if b2 == 0 {
                    // Escaped literal + new escape prefix.
                    let old_esc = esc;
                    esc = br.get_bits(esc_bits, 0)?;
                    let rest = br.get_bits(esc_bits_comp, old_esc)?;
                    if out.len() >= max_output {
                        return Err(Error::ResourceLimit {
                            resource: "pucrunch_decoded_bytes",
                            requested: (out.len() + 1) as u64,
                            limit: max_output as u64,
                        });
                    }
                    out.push((rest & 0xFF) as u8);
                } else {
                    // RLE run.
                    let mut rle_len = br.get_gamma(max_gamma)?;
                    let mut rle_hi = 0u32;
                    if rle_len >= max1_gamma {
                        rle_len = br.get_bits(9 - max_gamma, rle_len)? & 0xFF;
                        let hi = br.get_gamma(max_gamma)?;
                        rle_hi = hi.checked_sub(1).ok_or_else(|| {
                            Error::Malformed("pucrunch RLE high length underflow".into())
                        })?;
                    }
                    let code = br.get_gamma(max_gamma)?;
                    let byte = if code < 0x20 {
                        let idx = (code as usize).checked_sub(1).ok_or_else(|| {
                            Error::Malformed("pucrunch RLE code 0 out of bounds".into())
                        })?;
                        *header.rle_table.get(idx).ok_or_else(|| {
                            Error::Malformed(format!(
                                "pucrunch RLE table index {idx} >= len {}",
                                header.rle_table.len()
                            ))
                        })?
                    } else {
                        (br.get_bits(3, code)? & 0xFF) as u8
                    };
                    let count = ((rle_hi as usize) << 8)
                        .checked_add(rle_len as usize)
                        .and_then(|v| v.checked_add(1))
                        .ok_or(Error::ResourceLimit {
                            resource: "pucrunch_decoded_bytes",
                            requested: u64::MAX,
                            limit: max_output as u64,
                        })?;
                    let new_len = out.len().checked_add(count).ok_or(Error::ResourceLimit {
                        resource: "pucrunch_decoded_bytes",
                        requested: u64::MAX,
                        limit: max_output as u64,
                    })?;
                    if new_len > max_output {
                        return Err(Error::ResourceLimit {
                            resource: "pucrunch_decoded_bytes",
                            requested: new_len as u64,
                            limit: max_output as u64,
                        });
                    }
                    out.resize(new_len, byte);
                }
            }
        } else {
            let d_hi = br.get_gamma(max_gamma)?;
            if d_hi == eof_code {
                let consumed = br.pos;
                let decompressed_len = out.len();
                let stats = PuCrunchStats {
                    header,
                    wrapped: false,
                    consumed,
                    decompressed_len,
                };
                return Ok((
                    DecodeOutcome {
                        bytes: out,
                        consumed,
                    },
                    stats,
                ));
            }
            let d_hi_m1 = d_hi.checked_sub(1).ok_or_else(|| {
                Error::Malformed("pucrunch LZ distance high underflow".into())
            })?;
            let dist_hi = br.get_bits(extra_bits, d_hi_m1)? as usize;
            let d_lo = br.get_bits(8, 0)? as usize;
            let dist = (dist_hi << 8)
                .checked_add(256 - d_lo)
                .ok_or_else(|| Error::Malformed("pucrunch LZ distance overflow".into()))?;
            if dist == 0 || dist > out.len() {
                return Err(Error::Malformed(format!(
                    "pucrunch LZ backreference out of bounds: dist={dist} > out_len={}",
                    out.len()
                )));
            }
            let lz_len = (val as usize)
                .checked_add(1)
                .ok_or_else(|| Error::Malformed("pucrunch LZ length overflow".into()))?;
            let new_len = out
                .len()
                .checked_add(lz_len)
                .ok_or(Error::ResourceLimit {
                    resource: "pucrunch_decoded_bytes",
                    requested: u64::MAX,
                    limit: max_output as u64,
                })?;
            if new_len > max_output {
                return Err(Error::ResourceLimit {
                    resource: "pucrunch_decoded_bytes",
                    requested: new_len as u64,
                    limit: max_output as u64,
                });
            }
            for _ in 0..lz_len {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}

/// Decode a Full Fat 4-byte-wrapped PuCrunch stream (`u32 LE uncomp_size` + raw stream).
pub fn decode_pucrunch_wrapped_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, PuCrunchStats)> {
    if input.len() < PUCRUNCH_WRAPPER_LEN + PUCRUNCH_RAW_HEADER_LEN {
        return Err(trunc(
            0,
            PUCRUNCH_WRAPPER_LEN + PUCRUNCH_RAW_HEADER_LEN,
            input.len(),
        ));
    }
    let expected_uncomp = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let cap = max_output.min(PUCRUNCH_MAX_OUTPUT);
    if expected_uncomp == 0 || expected_uncomp > cap {
        return Err(Error::ResourceLimit {
            resource: "pucrunch_wrapped_decoded_bytes",
            requested: expected_uncomp as u64,
            limit: cap as u64,
        });
    }
    let (mut outcome, mut stats) =
        decode_pucrunch_raw_with_stats(&input[PUCRUNCH_WRAPPER_LEN..], expected_uncomp)?;
    if outcome.bytes.len() != expected_uncomp {
        return Err(Error::Malformed(format!(
            "pucrunch wrapper size mismatch: header={expected_uncomp}, decoded={}",
            outcome.bytes.len()
        )));
    }
    outcome.consumed += PUCRUNCH_WRAPPER_LEN;
    stats.wrapped = true;
    stats.consumed = outcome.consumed;
    Ok((outcome, stats))
}

/// Decode either a Full Fat 4-byte-wrapped PuCrunch stream or a raw PuCrunch stream.
pub fn decode_pucrunch_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, PuCrunchStats)> {
    if input.len() >= PUCRUNCH_WRAPPER_LEN + PUCRUNCH_RAW_HEADER_LEN
        && &input[PUCRUNCH_WRAPPER_LEN + 2..PUCRUNCH_WRAPPER_LEN + 4] == MAGIC_PUCRUNCH
    {
        if let Ok(res) = decode_pucrunch_wrapped_with_stats(input, max_output) {
            return Ok(res);
        }
    }
    decode_pucrunch_raw_with_stats(input, max_output)
}

/// Decode a PuCrunch stream (auto-detecting raw vs Full Fat 4-byte wrapper).
pub fn decode_pucrunch(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_pucrunch_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Decode a raw PuCrunch stream starting at `input[0]`.
pub fn decode_pucrunch_raw(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_pucrunch_raw_with_stats(input, max_output)?;
    Ok(outcome)
}

struct PuCrunchBitWriter {
    bytes: Vec<u8>,
    cur: u8,
    bits_used: u8,
}

impl PuCrunchBitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            cur: 0,
            bits_used: 0,
        }
    }

    fn write_bit(&mut self, bit: u32) {
        self.cur = (self.cur << 1) | ((bit & 1) as u8);
        self.bits_used += 1;
        if self.bits_used == 8 {
            self.bytes.push(self.cur);
            self.cur = 0;
            self.bits_used = 0;
        }
    }

    fn write_bits(&mut self, val: u32, count: u8) {
        for shift in (0..count).rev() {
            self.write_bit((val >> shift) & 1);
        }
    }

    fn write_gamma(&mut self, val: u32, max_gamma: u8) {
        debug_assert!(val >= 1);
        let bits = (32 - val.leading_zeros()) as u8;
        debug_assert!(bits <= max_gamma);
        for _ in 1..bits {
            self.write_bit(1);
        }
        if bits < max_gamma {
            self.write_bit(0);
        }
        self.write_bits(val, bits - 1);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits_used > 0 {
            self.cur <<= 8 - self.bits_used;
            self.bytes.push(self.cur);
        }
        self.bytes
    }
}

/// Encode bytes into a valid GBA-compatible raw PuCrunch stream (`esc_bits = 2`, `max_gamma = 8`).
pub fn encode_pucrunch_raw(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > PUCRUNCH_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "pucrunch_encode_bytes",
            requested: data.len() as u64,
            limit: PUCRUNCH_MAX_OUTPUT as u64,
        });
    }

    const ESC_BITS: u8 = 2;
    const ESC_INIT: u8 = 0;
    const MAX_GAMMA: u8 = 8;
    const MAX1_GAMMA: u8 = 1 << (MAX_GAMMA - 1);
    const EXTRA_BITS: u8 = 0;
    const EOF_CODE: u32 = (MAX1_GAMMA as u32) * 2 - 1;

    let mut out = Vec::with_capacity(PUCRUNCH_RAW_HEADER_LEN + data.len());
    out.extend_from_slice(&0u16.to_le_bytes()); // load_addr
    out.extend_from_slice(MAGIC_PUCRUNCH);
    out.extend_from_slice(&0u16.to_le_bytes()); // end_addr
    out.push(ESC_INIT);
    out.extend_from_slice(&PUCRUNCH_GBA_CONST.to_le_bytes());
    out.push(ESC_BITS);
    out.push(MAX_GAMMA);
    out.push(MAX1_GAMMA);
    out.push(EXTRA_BITS);
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // reserved
    out.push(0); // rle_count = 0

    let mut bw = PuCrunchBitWriter::new();
    let esc = ESC_INIT as u32;
    let mut i = 0usize;
    while i < data.len() {
        // Check for an RLE run of at least 4 identical bytes.
        let b = data[i];
        let mut run = 1usize;
        while i + run < data.len() && data[i + run] == b && run < 128 {
            run += 1;
        }
        if run >= 4 {
            bw.write_bits(esc, ESC_BITS);
            bw.write_gamma(1, MAX_GAMMA);
            bw.write_bit(1); // b1 = 1
            bw.write_bit(1); // b2 = 1 -> RLE
            bw.write_gamma((run - 1) as u32, MAX_GAMMA);
            let code = 0x20u32 | ((b >> 3) as u32);
            bw.write_gamma(code, MAX_GAMMA);
            bw.write_bits((b & 0x07) as u32, 3);
            i += run;
            continue;
        }

        let top = (b >> (8 - ESC_BITS)) as u32;
        if top != esc {
            bw.write_bits(b as u32, 8);
        } else {
            // Escaped literal keeping the same escape prefix.
            bw.write_bits(esc, ESC_BITS);
            bw.write_gamma(1, MAX_GAMMA);
            bw.write_bit(1); // b1 = 1
            bw.write_bit(0); // b2 = 0 -> escaped literal
            bw.write_bits(esc, ESC_BITS);
            bw.write_bits((b & 0x3F) as u32, 8 - ESC_BITS);
        }
        i += 1;
    }

    // Emit EOF token: esc, val = 2, d_hi = eof_code.
    bw.write_bits(esc, ESC_BITS);
    bw.write_gamma(2, MAX_GAMMA);
    bw.write_gamma(EOF_CODE, MAX_GAMMA);

    out.extend_from_slice(&bw.finish());
    Ok(out)
}

/// Encode bytes into a Full Fat 4-byte-wrapped PuCrunch stream (`u32 LE uncomp_size` + raw stream).
pub fn encode_pucrunch_wrapped(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() {
        return Err(Error::InvalidField {
            what: "pucrunch_wrapped_input_size",
            value: 0,
        });
    }
    let raw = encode_pucrunch_raw(data)?;
    let mut out = Vec::with_capacity(PUCRUNCH_WRAPPER_LEN + raw.len());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&raw);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_raw_and_wrapped_pucrunch() {
        let mut src = Vec::new();
        src.extend_from_slice(&[0x00, 0x01, 0x02, 0x3F, 0x40, 0x80, 0xFF]);
        src.extend(std::iter::repeat_n(0xAA, 64));
        src.extend_from_slice(b"GBA_PUCRUNCH_TEST_PAYLOAD_0123456789");
        src.extend(std::iter::repeat_n(0x00, 32));

        let mut raw = encode_pucrunch_raw(&src).unwrap();
        assert!(detect_pucrunch_raw(&raw));
        let exact_raw_len = raw.len();
        raw.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let (dec_raw, stats_raw) = decode_pucrunch_with_stats(&raw, PUCRUNCH_MAX_OUTPUT).unwrap();
        assert_eq!(dec_raw.bytes, src);
        assert_eq!(dec_raw.consumed, exact_raw_len);
        assert!(!stats_raw.wrapped);

        let mut wrapped = encode_pucrunch_wrapped(&src).unwrap();
        let exact_wrapped_len = wrapped.len();
        wrapped.extend_from_slice(&[0xCA, 0xFE]);

        let (dec_wrap, stats_wrap) =
            decode_pucrunch_with_stats(&wrapped, PUCRUNCH_MAX_OUTPUT).unwrap();
        assert_eq!(dec_wrap.bytes, src);
        assert_eq!(dec_wrap.consumed, exact_wrapped_len);
        assert!(stats_wrap.wrapped);
    }

    #[test]
    fn decodes_lz_short_long_and_rle_table_paths() {
        // Construct a raw PuCrunch stream exercising:
        // - 2 literals: 'A' (0x41), 'B' (0x42)
        // - Short LZ2 match (dist=2 -> "AB")
        // - Long LZ match (val=3 -> len=4, dist=4 -> "ABAB")
        // - RLE table lookup (code=1 -> rle_table[0] = 'Z', rle_len=3 -> 4x 'Z')
        // - Clean EOF
        let mut raw = Vec::new();
        raw.extend_from_slice(&0u16.to_le_bytes());
        raw.extend_from_slice(MAGIC_PUCRUNCH);
        raw.extend_from_slice(&0u16.to_le_bytes());
        raw.push(0); // esc = 0
        raw.extend_from_slice(&PUCRUNCH_GBA_CONST.to_le_bytes());
        raw.push(2); // esc_bits = 2
        raw.push(8); // max_gamma = 8
        raw.push(0x80); // max1_gamma
        raw.push(0); // extra_bits = 0
        raw.extend_from_slice(&0xFFFFu16.to_le_bytes());
        raw.push(1); // rle_count = 1
        raw.push(b'Z'); // rle_table[0] = 'Z'

        let mut bw = PuCrunchBitWriter::new();
        // Literals 'A' (0x41 -> top2=1 != 0), 'B' (0x42 -> top2=1 != 0)
        bw.write_bits(b'A' as u32, 8);
        bw.write_bits(b'B' as u32, 8);
        // Short LZ2: esc(0), gamma(1), b1=0, d_lo = 256 - 2 = 254
        bw.write_bits(0, 2);
        bw.write_gamma(1, 8);
        bw.write_bit(0);
        bw.write_bits(254, 8);
        // Long LZ: esc(0), gamma(3 -> len=4), d_hi=gamma(1 -> dist_hi=0), d_lo = 256 - 4 = 252
        bw.write_bits(0, 2);
        bw.write_gamma(3, 8);
        bw.write_gamma(1, 8);
        bw.write_bits(252, 8);
        // RLE table: esc(0), gamma(1), b1=1, b2=1, rle_len=gamma(3 -> count=4), code=gamma(1 -> 'Z')
        bw.write_bits(0, 2);
        bw.write_gamma(1, 8);
        bw.write_bit(1);
        bw.write_bit(1);
        bw.write_gamma(3, 8);
        bw.write_gamma(1, 8);
        // EOF
        bw.write_bits(0, 2);
        bw.write_gamma(2, 8);
        bw.write_gamma(0xFF, 8);
        raw.extend_from_slice(&bw.finish());

        let dec = decode_pucrunch_raw(&raw, PUCRUNCH_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, b"ABABABABZZZZ");
        assert_eq!(dec.consumed, raw.len());
    }

    #[test]
    fn rejects_malformed_and_truncated_pucrunch() {
        // Truncated header
        assert!(decode_pucrunch(&[0u8; 10], PUCRUNCH_MAX_OUTPUT).is_err());

        // Bad magic
        let mut bad = encode_pucrunch_raw(b"HELLO WORLD 12345678").unwrap();
        bad[2] = b'x';
        assert!(decode_pucrunch(&bad, PUCRUNCH_MAX_OUTPUT).is_err());

        // Bad max1_gamma
        let mut bad_m1 = encode_pucrunch_raw(b"HELLO WORLD 12345678").unwrap();
        bad_m1[11] = 0x40;
        assert!(decode_pucrunch(&bad_m1, PUCRUNCH_MAX_OUTPUT).is_err());

        // Truncated bitstream (missing EOF)
        let good = encode_pucrunch_raw(b"HELLO WORLD 12345678").unwrap();
        assert!(decode_pucrunch(&good[..good.len() - 2], PUCRUNCH_MAX_OUTPUT).is_err());

        // Wrapped size mismatch
        let mut bad_wrap = encode_pucrunch_wrapped(b"HELLO WORLD 12345678").unwrap();
        bad_wrap[0] ^= 0x01;
        assert!(decode_pucrunch_wrapped_with_stats(&bad_wrap, PUCRUNCH_MAX_OUTPUT).is_err());
    }
}
