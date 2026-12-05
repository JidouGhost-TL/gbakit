//! Rob Northen Compression Method 2 (`RNC\x02`) codec with CRC-16 (`0xA001`) verification.
//!
//! ## Wire Format
//! - 18-byte big-endian header:
//!   - `+0x00..+0x04`: magic `"RNC\x02"` (`52 4E 43 02`)
//!   - `+0x04..+0x08`: `uncomp_size` (`u32 BE`)
//!   - `+0x08..+0x0C`: `comp_size` (`u32 BE`) — compressed bitstream length (`total = 18 + comp_size`)
//!   - `+0x0C..+0x0E`: `uncomp_crc` (`u16 BE`) — reflected CRC-16 (`0xA001`, init `0`) of decoded output
//!   - `+0x0E..+0x10`: `comp_crc` (`u16 BE`) — reflected CRC-16 (`0xA001`, init `0`) of compressed body
//!   - `+0x10`: `leeway` (`u8`) — in-place decompression leeway
//!   - `+0x11`: `chunks` (`u8`) — chunk count
//! - Compressed body (`src[18..18 + comp_size]`): interleaved MSB-first 8-bit control bitbuffer
//!   and raw literal / distance-low bytes, starting with 2 discarded dummy bits.

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte magic tag for Rob Northen Compression Method 2 streams.
pub const MAGIC_RNC2: [u8; 4] = *b"RNC\x02";

/// Fixed byte length of the big-endian `RNC\x02` header.
pub const RNC2_HEADER_LEN: usize = 18;

/// Maximum accepted uncompressed payload size (4 MiB).
pub const RNC2_MAX_OUTPUT: usize = 0x0040_0000;

/// Maximum accepted compressed bitstream size (4 MiB).
pub const RNC2_MAX_COMP: usize = 0x0040_0000;

/// Tight cap on initial output buffer pre-allocation before streaming growth.
const RNC2_INITIAL_CAP_LIMIT: usize = 64 * 1024;

/// Parsed 18-byte big-endian `RNC\x02` stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rnc2Header {
    /// Uncompressed payload size in bytes.
    pub uncomp_size: u32,
    /// Compressed bitstream size in bytes (excluding the 18-byte header).
    pub comp_size: u32,
    /// CRC-16 (`0xA001`, reflected, init `0`) of the uncompressed output.
    pub uncomp_crc: u16,
    /// CRC-16 (`0xA001`, reflected, init `0`) of the compressed body `src[18..18 + comp_size]`.
    pub comp_crc: u16,
    /// In-place decompression leeway byte.
    pub leeway: u8,
    /// Chunk count byte.
    pub chunks: u8,
}

impl Rnc2Header {
    /// Total stream byte length (`18 + comp_size`), checked against overflow.
    #[must_use]
    pub fn total_size(&self) -> Option<usize> {
        RNC2_HEADER_LEN.checked_add(self.comp_size as usize)
    }
}

/// Decode-time statistics and header metadata for an `RNC\x02` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rnc2Stats {
    /// Parsed 18-byte header.
    pub header: Rnc2Header,
    /// Exact consumed byte length (`18 + comp_size`).
    pub consumed: usize,
    /// Exact decoded output byte length (`uncomp_size`).
    pub decoded: usize,
}

const fn make_rnc_crc16_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u16;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const RNC_CRC16_TABLE: [u16; 256] = make_rnc_crc16_table();

/// Compute the standard RNC CRC-16 (polynomial `0xA001`, reflected, initial value `0`).
#[must_use]
pub fn rnc_crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc = (crc >> 8) ^ RNC_CRC16_TABLE[((crc ^ u16::from(b)) & 0xFF) as usize];
    }
    crc
}

/// Parse and validate an 18-byte big-endian `RNC\x02` header at `input[0..18]`.
pub fn parse_rnc2_header(input: &[u8]) -> Result<Rnc2Header> {
    if input.len() < RNC2_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: RNC2_HEADER_LEN,
            available: input.len(),
        });
    }
    if input[..4] != MAGIC_RNC2 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(MAGIC_RNC2),
            found: u32::from_be_bytes([input[0], input[1], input[2], input[3]]),
        });
    }

    let uncomp_size = u32::from_be_bytes([input[4], input[5], input[6], input[7]]);
    let comp_size = u32::from_be_bytes([input[8], input[9], input[10], input[11]]);
    let uncomp_crc = u16::from_be_bytes([input[12], input[13]]);
    let comp_crc = u16::from_be_bytes([input[14], input[15]]);
    let leeway = input[16];
    let chunks = input[17];

    if uncomp_size == 0 || (uncomp_size as usize) > RNC2_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "rnc2_uncomp_size",
            value: u64::from(uncomp_size),
        });
    }
    if comp_size == 0 || (comp_size as usize) > RNC2_MAX_COMP {
        return Err(Error::InvalidField {
            what: "rnc2_comp_size",
            value: u64::from(comp_size),
        });
    }

    Ok(Rnc2Header {
        uncomp_size,
        comp_size,
        uncomp_crc,
        comp_crc,
        leeway,
        chunks,
    })
}

/// Fast structural + compressed CRC-16 detector for an `RNC\x02` stream at `input[0..]`.
#[must_use]
pub fn detect_rnc2(input: &[u8]) -> bool {
    let Ok(header) = parse_rnc2_header(input) else {
        return false;
    };
    let Some(total) = header.total_size() else {
        return false;
    };
    if total > input.len() {
        return false;
    }
    rnc_crc16(&input[RNC2_HEADER_LEN..total]) == header.comp_crc
}

/// Interleaved MSB-first bit reader over `src[pos..end]`.
struct Rnc2BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    end: usize,
    bitbuf: u8,
    bits_left: u8,
}

impl<'a> Rnc2BitReader<'a> {
    fn new(src: &'a [u8], start: usize, end: usize) -> Self {
        Self {
            src,
            pos: start,
            end,
            bitbuf: 0,
            bits_left: 0,
        }
    }

    #[inline]
    fn get_bit(&mut self) -> Result<usize> {
        if self.bits_left == 0 {
            if self.pos >= self.end {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            }
            self.bitbuf = self.src[self.pos];
            self.pos += 1;
            self.bits_left = 8;
        }
        self.bits_left -= 1;
        Ok(usize::from((self.bitbuf >> self.bits_left) & 1))
    }

    #[inline]
    fn read_byte(&mut self) -> Result<u8> {
        if self.pos >= self.end {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 1,
                available: 0,
            });
        }
        let b = self.src[self.pos];
        self.pos += 1;
        Ok(b)
    }

    #[inline]
    fn read_slice(&mut self, len: usize) -> Result<&'a [u8]> {
        let next = self.pos.checked_add(len).ok_or(Error::InvalidField {
            what: "rnc2_literal_block_offset_overflow",
            value: len as u64,
        })?;
        if next > self.end {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: len,
                available: self.end.saturating_sub(self.pos),
            });
        }
        let slice = &self.src[self.pos..next];
        self.pos = next;
        Ok(slice)
    }
}

/// Decode an `RNC\x02` stream starting at `input[0]`, verifying both compressed and uncompressed
/// CRC-16 checksums and exact output length.
pub fn decode_rnc2(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_rnc2_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Decode an `RNC\x02` stream starting at `input[0]`, returning both the [`DecodeOutcome`] and
/// [`Rnc2Stats`].
pub fn decode_rnc2_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, Rnc2Stats)> {
    let header = parse_rnc2_header(input)?;
    let uncomp_size = header.uncomp_size as usize;
    let comp_size = header.comp_size as usize;

    if uncomp_size > max_output {
        return Err(Error::ResourceLimit {
            resource: "rnc2_decoded_bytes",
            requested: uncomp_size as u64,
            limit: max_output as u64,
        });
    }

    let end = header.total_size().ok_or(Error::InvalidField {
        what: "rnc2_total_size_overflow",
        value: u64::from(header.comp_size),
    })?;
    if end > input.len() {
        return Err(Error::Truncated {
            offset: RNC2_HEADER_LEN,
            needed: comp_size,
            available: input.len().saturating_sub(RNC2_HEADER_LEN),
        });
    }

    let actual_comp_crc = rnc_crc16(&input[RNC2_HEADER_LEN..end]);
    if actual_comp_crc != header.comp_crc {
        return Err(Error::Malformed(format!(
            "RNC2 compressed CRC-16 mismatch: expected 0x{:04X}, got 0x{:04X}",
            header.comp_crc, actual_comp_crc
        )));
    }

    let initial_cap = uncomp_size
        .min(comp_size.saturating_mul(16))
        .min(RNC2_INITIAL_CAP_LIMIT);
    let mut out = Vec::with_capacity(initial_cap);
    let mut reader = Rnc2BitReader::new(input, RNC2_HEADER_LEN, end);

    // Discard initial 2 dummy bits.
    let _ = reader.get_bit()?;
    let _ = reader.get_bit()?;

    loop {
        while reader.get_bit()? == 0 {
            if out.len() >= uncomp_size {
                return Err(Error::Malformed(format!(
                    "RNC2 literal overflow past declared uncomp_size {uncomp_size}"
                )));
            }
            out.push(reader.read_byte()?);
        }

        let mut length: usize = 2;
        let mut dist_hi: usize = 0;
        let decode_dist_hi: bool;

        if reader.get_bit()? == 0 {
            length = (length << 1) | reader.get_bit()?; // 4 or 5
            if reader.get_bit()? == 1 {
                length -= 1;
                length = (length << 1) | reader.get_bit()?; // 6..=9
                if length == 9 {
                    let mut n4 = 0usize;
                    for _ in 0..4 {
                        n4 = (n4 << 1) | reader.get_bit()?;
                    }
                    let lit_len = (n4 + 3) * 4; // 12..=72
                    let next_out = out.len().checked_add(lit_len).ok_or(Error::InvalidField {
                        what: "rnc2_output_overflow",
                        value: lit_len as u64,
                    })?;
                    if next_out > uncomp_size {
                        return Err(Error::Malformed(format!(
                            "RNC2 raw literal block ({lit_len} B) overflows uncomp_size {uncomp_size}"
                        )));
                    }
                    out.extend_from_slice(reader.read_slice(lit_len)?);
                    continue;
                }
            }
            decode_dist_hi = true;
        } else if reader.get_bit()? == 0 {
            // Short length-2 match with 8-bit distance (dist_hi = 0).
            decode_dist_hi = false;
        } else {
            length += 1; // 3
            if reader.get_bit()? == 0 {
                decode_dist_hi = true;
            } else {
                let b = usize::from(reader.read_byte()?);
                if b == 0 {
                    // Chunk or stream boundary.
                    if reader.get_bit()? == 1 {
                        continue;
                    }
                    break;
                }
                length = b + 8;
                decode_dist_hi = true;
            }
        }

        if decode_dist_hi && reader.get_bit()? == 1 {
            dist_hi = (dist_hi << 1) | reader.get_bit()?;
            if reader.get_bit()? == 1 {
                dist_hi = ((dist_hi << 1) | reader.get_bit()?) | 4;
                if reader.get_bit()? == 0 {
                    dist_hi = (dist_hi << 1) | reader.get_bit()?;
                }
            } else if dist_hi == 0 {
                dist_hi = 2 | reader.get_bit()?;
            }
        }

        let dist = (dist_hi << 8) + usize::from(reader.read_byte()?) + 1;
        if dist > out.len() {
            return Err(Error::Malformed(format!(
                "RNC2 invalid back-reference dist={dist} > produced={}",
                out.len()
            )));
        }
        let next_out = out.len().checked_add(length).ok_or(Error::InvalidField {
            what: "rnc2_match_output_overflow",
            value: length as u64,
        })?;
        if next_out > uncomp_size {
            return Err(Error::Malformed(format!(
                "RNC2 match ({length} B) overflows uncomp_size {uncomp_size}"
            )));
        }

        if dist == 1 {
            let fill = out[out.len() - 1];
            out.resize(next_out, fill);
        } else {
            let start = out.len() - dist;
            for copy_pos in (start..).take(length) {
                let b = out[copy_pos];
                out.push(b);
            }
        }
    }

    if out.len() != uncomp_size {
        return Err(Error::Malformed(format!(
            "RNC2 decoded size mismatch: expected {uncomp_size}, got {}",
            out.len()
        )));
    }

    let actual_uncomp_crc = rnc_crc16(&out);
    if actual_uncomp_crc != header.uncomp_crc {
        return Err(Error::Malformed(format!(
            "RNC2 uncompressed CRC-16 mismatch: expected 0x{:04X}, got 0x{:04X}",
            header.uncomp_crc, actual_uncomp_crc
        )));
    }

    let stats = Rnc2Stats {
        header,
        consumed: end,
        decoded: uncomp_size,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: end,
        },
        stats,
    ))
}

/// Interleaved MSB-first bit writer matching [`Rnc2BitReader`]'s refill order.
struct Rnc2BitWriter {
    body: Vec<u8>,
    bitbuf_idx: usize,
    bits_used: u8,
}

impl Rnc2BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            body: Vec::with_capacity(cap),
            bitbuf_idx: 0,
            bits_used: 0,
        }
    }

    fn put_bit(&mut self, bit: u8) {
        if self.bits_used == 0 {
            self.bitbuf_idx = self.body.len();
            self.body.push(0);
        }
        let shift = 7 - self.bits_used;
        if (bit & 1) != 0 {
            self.body[self.bitbuf_idx] |= 1 << shift;
        }
        self.bits_used += 1;
        if self.bits_used == 8 {
            self.bits_used = 0;
        }
    }

    fn put_byte(&mut self, b: u8) {
        self.body.push(b);
    }

    #[cfg(test)]
    fn put_slice(&mut self, bytes: &[u8]) {
        self.body.extend_from_slice(bytes);
    }

    fn put_dist_hi(&mut self, dist_hi: usize) {
        match dist_hi {
            0 => self.put_bit(0),
            1 => {
                self.put_bit(1);
                self.put_bit(1);
                self.put_bit(0);
            }
            2..=3 => {
                self.put_bit(1);
                self.put_bit(0);
                self.put_bit(0);
                self.put_bit((dist_hi & 1) as u8);
            }
            4..=7 => {
                self.put_bit(1);
                self.put_bit(((dist_hi >> 1) & 1) as u8);
                self.put_bit(1);
                self.put_bit((dist_hi & 1) as u8);
                self.put_bit(1);
            }
            8..=15 => {
                let top = dist_hi >> 1; // 4..=7
                self.put_bit(1);
                self.put_bit(((top >> 1) & 1) as u8);
                self.put_bit(1);
                self.put_bit((top & 1) as u8);
                self.put_bit(0);
                self.put_bit((dist_hi & 1) as u8);
            }
            _ => unreachable!("dist_hi out of 0..=15"),
        }
    }

    fn finish(self) -> Vec<u8> {
        self.body
    }
}

/// Encode raw bytes into a valid CRC-16-verified `RNC\x02` stream.
pub fn encode_rnc2(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > RNC2_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "rnc2_input_size",
            value: data.len() as u64,
        });
    }

    let mut w = Rnc2BitWriter::new(data.len() + 16);
    // 2 dummy bits
    w.put_bit(0);
    w.put_bit(0);

    let mut idx = 0usize;
    while idx < data.len() {
        // Greedy LZ77 search in 4096-byte window, max length 263 (255 + 8).
        let best = formatkit_codec::find_longest_match(data, idx, 1, 4096, 2, 263);
        if let Some((dist, len)) = best {
            if len == 2 && dist <= 256 {
                // Token: 1, 1, 0 -> length 2, short 8-bit distance
                w.put_bit(1);
                w.put_bit(1);
                w.put_bit(0);
                w.put_byte((dist - 1) as u8);
                idx += 2;
                continue;
            }
            if len >= 3 {
                let dist_m1 = dist - 1;
                let dist_hi = dist_m1 >> 8;
                let dist_lo = (dist_m1 & 0xFF) as u8;
                match len {
                    3 => {
                        w.put_bit(1);
                        w.put_bit(1);
                        w.put_bit(1);
                        w.put_bit(0);
                    }
                    4..=5 => {
                        w.put_bit(1);
                        w.put_bit(0);
                        w.put_bit((len - 4) as u8);
                        w.put_bit(0);
                    }
                    6..=8 => {
                        let base = (len >> 1) + 1; // 4 for 6..7, 5 for 8
                        w.put_bit(1);
                        w.put_bit(0);
                        w.put_bit((base - 4) as u8);
                        w.put_bit(1);
                        w.put_bit((len & 1) as u8);
                    }
                    9..=263 => {
                        w.put_bit(1);
                        w.put_bit(1);
                        w.put_bit(1);
                        w.put_bit(1);
                        w.put_byte((len - 8) as u8);
                    }
                    _ => unreachable!(),
                }
                w.put_dist_hi(dist_hi);
                w.put_byte(dist_lo);
                idx += len;
                continue;
            }
        }

        // Single literal byte: bit 0 + byte
        w.put_bit(0);
        w.put_byte(data[idx]);
        idx += 1;
    }

    // End of stream: 1, 1, 1, 1, byte 0x00, bit 0
    w.put_bit(1);
    w.put_bit(1);
    w.put_bit(1);
    w.put_bit(1);
    w.put_byte(0);
    w.put_bit(0);

    let body = w.finish();
    if body.len() > RNC2_MAX_COMP {
        return Err(Error::ResourceLimit {
            resource: "rnc2_compressed_bytes",
            requested: body.len() as u64,
            limit: RNC2_MAX_COMP as u64,
        });
    }

    let uncomp_crc = rnc_crc16(data);
    let comp_crc = rnc_crc16(&body);

    let mut out = Vec::with_capacity(RNC2_HEADER_LEN + body.len());
    out.extend_from_slice(&MAGIC_RNC2);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&uncomp_crc.to_be_bytes());
    out.extend_from_slice(&comp_crc.to_be_bytes());
    out.push(0); // leeway
    out.push(1); // chunks
    out.extend_from_slice(&body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rnc_crc16_bitwise(data: &[u8]) -> u16 {
        let mut crc = 0u16;
        for &b in data {
            crc ^= u16::from(b);
            for _ in 0..8 {
                if (crc & 1) != 0 {
                    crc = (crc >> 1) ^ 0xA001;
                } else {
                    crc >>= 1;
                }
            }
        }
        crc
    }

    #[test]
    fn crc16_table_matches_bitwise_reference() {
        let samples: &[&[u8]] = &[
            b"",
            b"123456789",
            b"RNC\x02",
            b"Burp",
            &[0x00, 0xFF, 0xA5, 0x5A, 0x01, 0x80, 0x7F, 0xFE],
        ];
        for sample in samples {
            assert_eq!(rnc_crc16(sample), rnc_crc16_bitwise(sample));
        }
        // Standard reflected CRC-16/ARC ("123456789" -> 0xBB3D)
        assert_eq!(rnc_crc16(b"123456789"), 0xBB3D);
    }

    #[test]
    fn roundtrip_literals_matches_rle_and_long_distances() {
        let mut src = Vec::new();
        // Varied patterns to exercise literal, len=2, len=3, len=4..5, len=6..8, len>=9,
        // dist==1 RLE, and dist_hi in 0..=15.
        src.extend_from_slice(b"HEADER_PATTERN_0123456789ABCDEF!");
        src.extend(std::iter::repeat_n(0xAAu8, 40)); // dist == 1 RLE
        for i in 0u16..3600 {
            src.push(((i.wrapping_mul(73) ^ (i >> 3)) & 0xFF) as u8);
        }
        // Repeat the opening pattern at distance > 3500 (exercises dist_hi >= 13)
        src.extend_from_slice(b"HEADER_PATTERN_0123456789ABCDEF!");
        // Short matches at various distances
        src.extend_from_within(100..106);
        src.extend_from_within(2500..2504);
        let tail = src.len();
        src.extend_from_within(tail - 10..tail - 8);

        let mut encoded = encode_rnc2(&src).unwrap();
        let exact_len = encoded.len();
        encoded.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        assert!(detect_rnc2(&encoded));
        let (dec, stats) = decode_rnc2_with_stats(&encoded, RNC2_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, exact_len);
        assert_eq!(stats.decoded, src.len());
        assert_eq!(stats.consumed, exact_len);
    }

    #[test]
    fn decodes_raw_literal_block_and_multi_chunk_boundary() {
        // Hand-craft a stream exercising:
        // 1) Raw literal block (token 1, 0, 1, 1, 1 + 4-bit n4=0 -> (0+3)*4 = 12 bytes)
        // 2) Chunk boundary (1, 1, 1, 1, byte 0x00, bit 1 -> continue)
        // 3) Single literal byte (0 + '!')
        // 4) End of stream (1, 1, 1, 1, byte 0x00, bit 0 -> break)
        let mut w = Rnc2BitWriter::new(32);
        w.put_bit(0);
        w.put_bit(0);
        // Raw literal block: 1, 0, 1 (len=5), 1 (len=4 -> 8|1=9), n4=0000 -> 12 bytes
        w.put_bit(1);
        w.put_bit(0);
        w.put_bit(1);
        w.put_bit(1);
        w.put_bit(1);
        for _ in 0..4 {
            w.put_bit(0);
        }
        w.put_slice(b"ABCDEFGHIJKL");
        // Chunk boundary: 1, 1, 1, 1, 0x00, 1
        w.put_bit(1);
        w.put_bit(1);
        w.put_bit(1);
        w.put_bit(1);
        w.put_byte(0);
        w.put_bit(1);
        // Literal '!'
        w.put_bit(0);
        w.put_byte(b'!');
        // End of stream: 1, 1, 1, 1, 0x00, 0
        w.put_bit(1);
        w.put_bit(1);
        w.put_bit(1);
        w.put_bit(1);
        w.put_byte(0);
        w.put_bit(0);

        let body = w.finish();
        let expected = b"ABCDEFGHIJKL!";
        let mut stream = Vec::new();
        stream.extend_from_slice(&MAGIC_RNC2);
        stream.extend_from_slice(&(expected.len() as u32).to_be_bytes());
        stream.extend_from_slice(&(body.len() as u32).to_be_bytes());
        stream.extend_from_slice(&rnc_crc16(expected).to_be_bytes());
        stream.extend_from_slice(&rnc_crc16(&body).to_be_bytes());
        stream.push(0);
        stream.push(2);
        stream.extend_from_slice(&body);

        let dec = decode_rnc2(&stream, RNC2_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, expected);
        assert_eq!(dec.consumed, stream.len());
    }

    #[test]
    fn rejects_corrupt_crc_truncated_and_malformed_streams() {
        let valid = encode_rnc2(b"Hello RNC2 world! Hello RNC2 world!").unwrap();

        // Corrupt compressed CRC
        let mut bad_comp_crc = valid.clone();
        bad_comp_crc[15] ^= 0x01;
        assert!(!detect_rnc2(&bad_comp_crc));
        assert!(decode_rnc2(&bad_comp_crc, RNC2_MAX_OUTPUT).is_err());

        // Corrupt uncompressed CRC
        let mut bad_uncomp_crc = valid.clone();
        bad_uncomp_crc[13] ^= 0x01;
        assert!(decode_rnc2(&bad_uncomp_crc, RNC2_MAX_OUTPUT).is_err());

        // Truncated header & body
        assert!(decode_rnc2(&valid[..10], RNC2_MAX_OUTPUT).is_err());
        assert!(decode_rnc2(&valid[..valid.len() - 1], RNC2_MAX_OUTPUT).is_err());

        // Output limit exceeded
        assert!(decode_rnc2(&valid, 8).is_err());

        // Huge uncomp_size claim in tiny buffer must fail cleanly without OOM
        let mut huge = valid.clone();
        huge[4..8].copy_from_slice(&0x0040_0000u32.to_be_bytes());
        assert!(decode_rnc2(&huge, RNC2_MAX_OUTPUT).is_err());

        // Zero uncomp_size / comp_size
        let mut zero_u = valid;
        zero_u[4..8].copy_from_slice(&0u32.to_be_bytes());
        assert!(parse_rnc2_header(&zero_u).is_err());
    }
}
