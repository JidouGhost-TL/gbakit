//! Human Soft Prefix-Code LZ77 compression codec (`compress.humansoft-lz`).
//!
//! Verified from the ARM IWRAM decompressor in *Lara Croft Tomb Raider - Legend* (`BL8E`,
//! `0x080004d4` size query and `0x08000510` decompressor, copied to IWRAM by `FUN_08001348`),
//! and shared across Human Soft's GBA catalog (`BL8E`, `BI6E`, `BBJP`, `AJNE`, `AWLE`, `ACXE`,
//! `BAEE`, `AJXE`, `BP8E`, `BELE`).
//!
//! ## Wire Format
//! - Byte 0: `flags` — low nibble `flags & 0x0F` selects the little-endian uncompressed size
//!   field width (`1` = `u8`, `2` = `u16`, `4` = `u32`; high nibble is `0` in retail streams).
//! - Next `size_bytes` bytes: little-endian `uncompressed_size`.
//! - Next byte: `(len_count << 4) | dist_count` (`1..=15` entries in each prefix table).
//! - `len_count` little-endian `u16` entries, then `dist_count` little-endian `u16` entries.
//!   Each entry packs `(extra_bits << 12) | sentinel_code`:
//!   - `extra_bits = entry >> 12` (`0..=15`).
//!   - `code = entry & 0x0FFF`: the highest set bit position `bit_len` (`1..=11`) is a sentinel;
//!     the lower `bit_len` bits form the MSB-first prefix code.
//! - MSB-first 32-bit big-endian bitstream:
//!   - Match a prefix in `len_table` and consume `bit_len` bits.
//!   - If `extra_bits == 0`: read 8 bits and emit a literal byte.
//!   - Otherwise: `length = (1 << extra_bits) + read_bits(extra_bits)`, then match a prefix in
//!     `dist_table`, consume `dist_bit_len` bits, and compute
//!     `distance = (1 << dist_extra) + read_bits(dist_extra) - 1`. Copy `length` bytes from
//!     `dst[out.len() - distance]` (supporting overlapping copies).
//!   - Repeat until `uncompressed_size` bytes have been emitted.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_humansoft_lz`] (2 MiB).
pub const HUMANSOFT_LZ_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Minimum valid header length (`flags` + 1-byte size + `counts` + 2 entries + 4-byte priming).
pub const HUMANSOFT_LZ_MIN_LEN: usize = 12;

/// 16-byte ARM code signature of the Human Soft `0x08000514` IWRAM decompressor header reader.
pub const HUMANSOFT_LZ_ARM_SIG: [u8; 16] = [
    0x01, 0x30, 0xD0, 0xE4, 0x0F, 0x30, 0x03, 0xE2, 0x01, 0x20, 0xD0, 0xE4, 0x01, 0x30, 0x53, 0xE2,
];

/// A single decoded prefix-table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HumanSoftPrefixEntry {
    /// Extra bits to read after the prefix (`0` in the length table denotes a literal byte).
    pub extra_bits: u8,
    /// Prefix bit length (`1..=11`).
    pub bit_len: u8,
    /// Prefix bits aligned to the MSB of a `u32`.
    pub prefix: u32,
    /// Bitmask of the `bit_len` most-significant bits of a `u32`.
    pub mask: u32,
}

/// Parsed Human Soft Prefix-Code LZ77 stream header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanSoftLzHeader {
    /// Raw flags byte (low nibble = size field width `1`, `2`, or `4`).
    pub flags: u8,
    /// Declared uncompressed payload length in bytes.
    pub uncompressed_size: usize,
    /// Length/literal prefix table (`1..=15` entries).
    pub len_table: Vec<HumanSoftPrefixEntry>,
    /// Distance prefix table (`1..=15` entries).
    pub dist_table: Vec<HumanSoftPrefixEntry>,
    /// Byte offset where the compressed bitstream begins.
    pub data_offset: usize,
}

/// Decode-time statistics for a Human Soft Prefix-Code LZ77 stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HumanSoftLzStats {
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of LZ back-reference matches emitted.
    pub matches: usize,
    /// Exact compressed byte span consumed (header + bitstream).
    pub consumed: usize,
    /// Exact uncompressed byte count emitted.
    pub output_len: usize,
}

fn parse_prefix_table(input: &[u8], pos: &mut usize, count: usize) -> Result<Vec<HumanSoftPrefixEntry>> {
    if *pos + count * 2 > input.len() {
        return Err(Error::Truncated { offset: 0, needed: *pos + count * 2, available: input.len() });
    }
    let mut table: Vec<HumanSoftPrefixEntry> = Vec::with_capacity(count);
    let mut kraft_sum: u32 = 0;
    for _ in 0..count {
        let raw = u16::from_le_bytes([input[*pos], input[*pos + 1]]);
        *pos += 2;
        let extra_bits = (raw >> 12) as u8;
        let code = raw & 0x0FFF;
        if code < 2 {
            return Err(Error::Malformed("humansoft_lz_prefix_code: sentinel code < 2".into()));
        }
        let bit_len = (15 - code.leading_zeros()) as u8;
        if bit_len == 0 || bit_len > 11 {
            return Err(Error::Malformed("humansoft_lz_prefix_len: prefix bit length out of 1..=11".into()));
        }
        let shift = 32 - u32::from(bit_len);
        let prefix = u32::from(code) << shift;
        let mask = u32::MAX << shift;
        // Reject duplicate / overlapping prefixes.
        for prev in &table {
            let common_mask = prev.mask & mask;
            if (prev.prefix & common_mask) == (prefix & common_mask) {
                return Err(Error::Malformed("humansoft_lz_prefix_overlap: overlapping prefix codes".into()));
            }
        }
        kraft_sum += 1u32 << (11 - u32::from(bit_len));
        table.push(HumanSoftPrefixEntry {
            extra_bits,
            bit_len,
            prefix,
            mask,
        });
    }
    if kraft_sum != (1u32 << 11) {
        return Err(Error::Malformed("humansoft_lz_kraft_incomplete: prefix table does not satisfy Kraft completeness".into()));
    }
    Ok(table)
}

/// Parse and strictly validate a Human Soft Prefix-Code LZ77 header at `input[0]`.
pub fn parse_humansoft_lz_header(input: &[u8]) -> Result<HumanSoftLzHeader> {
    if input.len() < HUMANSOFT_LZ_MIN_LEN {
        return Err(Error::Truncated { offset: 0, needed: HUMANSOFT_LZ_MIN_LEN, available: input.len() });
    }
    let flags = input[0];
    if flags != 1 && flags != 2 && flags != 4 {
        return Err(Error::Malformed("humansoft_lz_flags: expected flags byte 1, 2, or 4".into()));
    }
    let sz_bytes = usize::from(flags);
    let mut pos = 1;
    let uncompressed_size = match sz_bytes {
        1 => usize::from(input[pos]),
        2 => usize::from(u16::from_le_bytes([input[pos], input[pos + 1]])),
        4 => u32::from_le_bytes([input[pos], input[pos + 1], input[pos + 2], input[pos + 3]])
            as usize,
        _ => unreachable!(),
    };
    pos += sz_bytes;
    if uncompressed_size == 0 || uncompressed_size > HUMANSOFT_LZ_MAX_OUTPUT {
        return Err(Error::Malformed("humansoft_lz_size: uncompressed size out of bounds".into()));
    }
    if pos >= input.len() {
        return Err(Error::Truncated { offset: 0, needed: pos + 1, available: input.len() });
    }
    let counts = input[pos];
    pos += 1;
    let len_count = usize::from(counts >> 4);
    let dist_count = usize::from(counts & 0x0F);
    if len_count < 2 || dist_count < 2 {
        return Err(Error::Malformed("humansoft_lz_counts: prefix table counts must be in 2..=15".into()));
    }
    let len_table = parse_prefix_table(input, &mut pos, len_count)?;
    if !len_table.iter().any(|e| e.extra_bits == 0) {
        return Err(Error::Malformed("humansoft_lz_no_literal: length table has no literal (extra_bits == 0) entry".into()));
    }
    let dist_table = parse_prefix_table(input, &mut pos, dist_count)?;
    if pos + 4 > input.len() {
        return Err(Error::Truncated { offset: 0, needed: pos + 4, available: input.len() });
    }
    Ok(HumanSoftLzHeader {
        flags,
        uncompressed_size,
        len_table,
        dist_table,
        data_offset: pos,
    })
}

/// Fast header-level detector for Human Soft Prefix-Code LZ77 streams.
#[must_use]
pub fn detect_humansoft_lz(input: &[u8]) -> bool {
    parse_humansoft_lz_header(input).is_ok()
}

/// Decode a Human Soft Prefix-Code LZ77 stream, returning both decoded bytes and statistics.
pub fn decode_humansoft_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, HumanSoftLzStats)> {
    let hdr = parse_humansoft_lz_header(input)?;
    if hdr.uncompressed_size > max_output {
        return Err(Error::ResourceLimit { resource: "humansoft_lz_max_output", requested: (hdr.uncompressed_size) as u64, limit: (max_output) as u64 });
    }

    let mut pos = hdr.data_offset;
    let mut bit_buf: u32 = (u32::from(input[pos]) << 24)
        | (u32::from(input[pos + 1]) << 16)
        | (u32::from(input[pos + 2]) << 8)
        | u32::from(input[pos + 3]);
    pos += 4;
    // Matches ARM r7 = -8: valid bits in `bit_buf` = 24 - r7 (initially 32).
    let mut r7: i32 = -8;
    let mut total_bits_consumed: usize = 0;

    let consume = |n: u8,
                   bit_buf: &mut u32,
                   r7: &mut i32,
                   pos: &mut usize,
                   total_bits: &mut usize|
     -> Result<()> {
        let shift = u32::from(n);
        *total_bits += usize::from(n);
        if shift == 32 {
            *bit_buf = 0;
        } else {
            *bit_buf <<= shift;
        }
        *r7 += i32::from(n);
        while *r7 >= 0 {
            if *pos < input.len() {
                *bit_buf |= u32::from(input[*pos]) << (*r7 as u32);
                *pos += 1;
            } else if *r7 > 24 {
                return Err(Error::Truncated { offset: 0, needed: *pos + 1, available: input.len() });
            }
            *r7 -= 8;
        }
        Ok(())
    };

    let mut out = Vec::with_capacity(hdr.uncompressed_size);
    let mut rem = hdr.uncompressed_size;
    let mut literals = 0usize;
    let mut matches = 0usize;

    while rem > 0 {
        let entry = hdr
            .len_table
            .iter()
            .find(|e| (bit_buf & e.mask) == e.prefix)
            .ok_or_else(|| Error::Malformed("humansoft_lz_len_code: unmatched length prefix".into()))?;
        consume(entry.bit_len, &mut bit_buf, &mut r7, &mut pos, &mut total_bits_consumed)?;

        if entry.extra_bits == 0 {
            let lit = (bit_buf >> 24) as u8;
            consume(8, &mut bit_buf, &mut r7, &mut pos, &mut total_bits_consumed)?;
            out.push(lit);
            literals += 1;
            rem -= 1;
        } else {
            let eb = entry.extra_bits;
            let extra_val = (bit_buf >> (32 - u32::from(eb))) as usize;
            let length = (1usize << eb) + extra_val;
            consume(eb, &mut bit_buf, &mut r7, &mut pos, &mut total_bits_consumed)?;

            let dentry = hdr
                .dist_table
                .iter()
                .find(|e| (bit_buf & e.mask) == e.prefix)
                .ok_or_else(|| {
                    Error::Malformed("humansoft_lz_dist_code: unmatched distance prefix".into())
                })?;
            consume(dentry.bit_len, &mut bit_buf, &mut r7, &mut pos, &mut total_bits_consumed)?;

            let deb = dentry.extra_bits;
            let dextra_val = if deb == 0 {
                0
            } else {
                (bit_buf >> (32 - u32::from(deb))) as usize
            };
            let distance = ((1usize << deb) + dextra_val).saturating_sub(1);
            if deb > 0 {
                consume(deb, &mut bit_buf, &mut r7, &mut pos, &mut total_bits_consumed)?;
            }

            if distance == 0 || distance > out.len() {
                return Err(Error::Malformed("humansoft_lz_distance: back-reference distance out of bounds".into()));
            }
            if length > rem {
                return Err(Error::Malformed("humansoft_lz_length: match length exceeds remaining output".into()));
            }
            for _ in 0..length {
                let b = out[out.len() - distance];
                out.push(b);
            }
            matches += 1;
            rem -= length;
        }
    }

    let consumed_bitstream_bytes = total_bits_consumed.div_ceil(8);
    let consumed = hdr.data_offset + consumed_bitstream_bytes;
    if consumed > input.len() {
        return Err(Error::Truncated { offset: 0, needed: consumed, available: input.len() });
    }

    let stats = HumanSoftLzStats {
        literals,
        matches,
        consumed,
        output_len: out.len(),
    };
    Ok((DecodeOutcome { bytes: out, consumed }, stats))
}

/// Decode a Human Soft Prefix-Code LZ77 stream.
pub fn decode_humansoft_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_humansoft_lz_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Encode raw bytes into a valid Human Soft Prefix-Code LZ77 stream.
pub fn encode_humansoft_lz(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > HUMANSOFT_LZ_MAX_OUTPUT {
        return Err(Error::Malformed("humansoft_lz_encode_len: input must be 1..=HUMANSOFT_LZ_MAX_OUTPUT bytes".into()));
    }

    // Fixed Kraft-complete prefix tables:
    // len_table (6 entries):
    //   extra=0 (lit):  code 0b1_0    (bit_len=1, prefix=0)       -> 1/2
    //   extra=1 (2..3): code 0b1_10   (bit_len=2, prefix=10)      -> 1/4
    //   extra=2 (4..7): code 0b1_110  (bit_len=3, prefix=110)     -> 1/8
    //   extra=3 (8..15):code 0b1_1110 (bit_len=4, prefix=1110)    -> 1/16
    //   extra=4 (16..31):code 0b1_11110 (bit_len=5, prefix=11110) -> 1/32
    //   extra=5 (32..63):code 0b1_11111 (bit_len=5, prefix=11111) -> 1/32
    // Sum = 1/2 + 1/4 + 1/8 + 1/16 + 1/32 + 1/32 = 1.
    let len_entries: [(u8, u16, u8); 6] = [
        (0, 0b1_0, 1),
        (1, 0b1_10, 2),
        (2, 0b1_110, 3),
        (3, 0b1_1110, 4),
        (4, 0b1_11110, 5),
        (5, 0b1_11111, 5),
    ];

    // dist_table (8 entries, 3-bit uniform codes 0b1_000..0b1_111 -> sum = 8 * 1/8 = 1):
    //   extra=1 (dist 1..2), extra=2 (3..6), extra=3 (7..14), extra=4 (15..30),
    //   extra=5 (31..62), extra=6 (63..126), extra=7 (127..254), extra=8 (255..510).
    let dist_entries: [(u8, u16, u8); 8] = [
        (1, 0b1_000, 3),
        (2, 0b1_001, 3),
        (3, 0b1_010, 3),
        (4, 0b1_011, 3),
        (5, 0b1_100, 3),
        (6, 0b1_101, 3),
        (7, 0b1_110, 3),
        (8, 0b1_111, 3),
    ];

    let mut out = Vec::with_capacity(data.len() + 64);
    if data.len() <= 0xFF {
        out.push(1);
        out.push(data.len() as u8);
    } else if data.len() <= 0xFFFF {
        out.push(2);
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    } else {
        out.push(4);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    }
    out.push(((len_entries.len() as u8) << 4) | (dist_entries.len() as u8));
    for &(eb, code, _) in &len_entries {
        let word = (u16::from(eb) << 12) | code;
        out.extend_from_slice(&word.to_le_bytes());
    }
    for &(eb, code, _) in &dist_entries {
        let word = (u16::from(eb) << 12) | code;
        out.extend_from_slice(&word.to_le_bytes());
    }

    let mut cur_byte: u8 = 0;
    let mut bit_count: u8 = 0;
    let mut push_bits = |val: u32, n: u8, out: &mut Vec<u8>| {
        for i in (0..n).rev() {
            cur_byte = (cur_byte << 1) | (((val >> i) & 1) as u8);
            bit_count += 1;
            if bit_count == 8 {
                out.push(cur_byte);
                cur_byte = 0;
                bit_count = 0;
            }
        }
    };

    let mut i = 0usize;
    while i < data.len() {
        let max_dist = i.min(510);
        let max_len = (data.len() - i).min(63);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if max_len >= 2 && max_dist >= 1 {
            for d in 1..=max_dist {
                let mut l = 0usize;
                while l < max_len && data[i - d + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = d;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= 2 {
            // Pick length entry: 1 << eb <= best_len < 2 << eb.
            let eb = (usize::BITS - 1 - best_len.leading_zeros()) as u8;
            let &(_, lcode, lbl) = &len_entries[usize::from(eb)];
            push_bits(u32::from(lcode & ((1u16 << lbl) - 1)), lbl, &mut out);
            push_bits((best_len - (1usize << eb)) as u32, eb, &mut out);

            // Pick distance entry: (1 << deb) - 1 <= best_dist <= (2 << deb) - 2
            // i.e., best_dist + 1 in [1 << deb .. (2 << deb) - 1].
            let dp1 = best_dist + 1;
            let deb = (usize::BITS - 1 - dp1.leading_zeros()) as u8;
            let &(_, dcode, dbl) = &dist_entries[usize::from(deb - 1)];
            push_bits(u32::from(dcode & ((1u16 << dbl) - 1)), dbl, &mut out);
            push_bits((dp1 - (1usize << deb)) as u32, deb, &mut out);
            i += best_len;
        } else {
            // Literal
            push_bits(0, 1, &mut out);
            push_bits(u32::from(data[i]), 8, &mut out);
            i += 1;
        }
    }

    if bit_count > 0 {
        out.push(cur_byte << (8 - bit_count));
    }
    // Ensure at least 4 bytes of bitstream exist for the 32-bit priming load.
    let hdr_len = out.len().saturating_sub(
        (if data.len() <= 0xFF { 2 } else if data.len() <= 0xFFFF { 3 } else { 5 })
            + 1
            + 2 * (len_entries.len() + dist_entries.len()),
    );
    if hdr_len < 4 {
        out.resize(out.len() + (4 - hdr_len), 0);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_humansoft_lz_various_sizes() {
        let mut sample = Vec::new();
        for i in 0..64u8 {
            sample.extend_from_slice(&[i, 0xAA, 0xBB, 0xCC, 0xAA, 0xBB, 0xCC, i.wrapping_mul(5)]);
        }
        let encoded = encode_humansoft_lz(&sample).expect("encode");
        assert!(detect_humansoft_lz(&encoded));
        let (decoded, stats) =
            decode_humansoft_lz_with_stats(&encoded, HUMANSOFT_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.bytes, sample);
        assert_eq!(stats.output_len, sample.len());
        assert!(stats.matches > 0);
        assert!(decoded.consumed <= encoded.len());
    }

    #[test]
    fn roundtrip_small_u8_size_header() {
        let sample = b"HumanSoftLZ_HumanSoftLZ_HumanSoftLZ!".to_vec();
        let encoded = encode_humansoft_lz(&sample).expect("encode");
        assert_eq!(encoded[0], 1);
        let decoded = decode_humansoft_lz(&encoded, HUMANSOFT_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.bytes, sample);
    }

    #[test]
    fn rejects_invalid_flags_and_incomplete_kraft_table() {
        let bad_flags = [0x03u8; 32];
        assert!(!detect_humansoft_lz(&bad_flags));
        assert!(decode_humansoft_lz(&bad_flags, 1024).is_err());

        // Valid flags=1, size=16, counts=0x22, but Kraft sum != 2048
        let bad_kraft = [
            1, 16, 0x22, 0x04, 0x00, 0x05, 0x10, 0x02, 0x10, 0x03, 0x20, 0, 0, 0, 0,
        ];
        assert!(!detect_humansoft_lz(&bad_kraft));
    }
}
