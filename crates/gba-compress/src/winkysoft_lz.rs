//! Winkysoft / Konami 13-bit Dual-Mode LZSS compression codec (`compress.winkysoft-lz`).
//!
//! Verified from `BGIJ` (*Get Ride! Amdriver*) `FUN_08000e18`, which is byte-for-byte identical
//! across all 5 `comm-039` titles (`AIYJ` `0x08000d90`, `BGIJ` `0x08000e18`, `BGJJ` `0x08001cd4`,
//! `AZEE` `0x08000bc8`, `AM7J` `0x08000e24`).
//!
//! ## Wire Format
//! - MSB-first 1-bit flag bytes (each flag byte supplies 8 control bits; `0xFF` fast-path copies
//!   8 literal bytes directly).
//! - Flag bit `1`: emit 1 literal byte from the input stream.
//! - Flag bit `0`, followed by mode bit `0` (**short back-reference**):
//!   - Read 2 MSB-first flag bits `len_code` (`0..=3`) -> `length = len_code + 2` (`2..=5`).
//!   - Read 1 byte `b` -> `distance = 256 - b` (`1..=256`).
//! - Flag bit `0`, followed by mode bit `1` (**long back-reference / EOF**):
//!   - Read big-endian `u16` `word = (b0 << 8) | b1`:
//!     - `distance = 8192 - (word >> 3)` (`1..=8192`).
//!     - `low3 = word & 7`:
//!       - If `low3 != 0`: `length = low3 + 2` (`3..=9`).
//!       - If `low3 == 0`: read 1 extra byte `b2`; if `b2 == 0`, terminate stream (EOF);
//!         otherwise `length = b2 + 1` (`2..=256`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_winkysoft_lz`] (1 MiB).
pub const WINKYSOFT_LZ_MAX_OUTPUT: usize = 1024 * 1024;

/// 20-byte Thumb code signature of `BGIJ FUN_08000e18` (shared verbatim by `AIYJ`, `BGIJ`,
/// `BGJJ`, `AZEE`, `AM7J`).
pub const WINKYSOFT_LZ_THUMB_SIG: [u8; 20] = [
    0xF0, 0xB5, 0x04, 0x1C, 0x0B, 0x1C, 0x00, 0x25, 0x80, 0x26, 0x80, 0x20, 0x40, 0x00, 0x84, 0x46,
    0x2F, 0xE0, 0x71, 0x00,
];

/// Decode-time statistics for a Winkysoft / Konami 13-bit Dual-Mode LZSS stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinkysoftLzStats {
    /// Number of literal bytes emitted.
    pub literals: usize,
    /// Number of short (8-bit distance) matches emitted.
    pub short_matches: usize,
    /// Number of long (13-bit distance) matches emitted.
    pub long_matches: usize,
    /// Exact compressed bytes consumed (including the 3-byte EOF sentinel).
    pub consumed: usize,
    /// Exact uncompressed bytes emitted.
    pub output_len: usize,
}

/// Decode a Winkysoft / Konami 13-bit Dual-Mode LZSS stream, returning bytes and statistics.
pub fn decode_winkysoft_lz_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, WinkysoftLzStats)> {
    if input.len() < 4 {
        return Err(Error::Truncated { offset: 0, needed: 4, available: input.len() });
    }
    let cap = max_output.min(WINKYSOFT_LZ_MAX_OUTPUT);
    let mut pos = 0usize;
    let mut flag: u8 = 0;
    let mut bits_left: u8 = 0;

    let read_bit = |pos: &mut usize, flag: &mut u8, bits_left: &mut u8| -> Result<u8> {
        if *bits_left == 0 {
            if *pos >= input.len() {
                return Err(Error::Truncated { offset: 0, needed: *pos + 1, available: input.len() });
            }
            *flag = input[*pos];
            *pos += 1;
            *bits_left = 8;
        }
        let bit = (*flag >> 7) & 1;
        *flag <<= 1;
        *bits_left -= 1;
        Ok(bit)
    };

    let mut out = Vec::new();
    let mut literals = 0usize;
    let mut short_matches = 0usize;
    let mut long_matches = 0usize;

    loop {
        let bit = read_bit(&mut pos, &mut flag, &mut bits_left)?;
        if bit == 1 {
            if pos >= input.len() {
                return Err(Error::Truncated { offset: 0, needed: pos + 1, available: input.len() });
            }
            if out.len() >= cap {
                return Err(Error::ResourceLimit { resource: "winkysoft_lz_max_output", requested: (out.len() + 1) as u64, limit: (cap) as u64 });
            }
            out.push(input[pos]);
            pos += 1;
            literals += 1;
        } else {
            let mode = read_bit(&mut pos, &mut flag, &mut bits_left)?;
            if mode == 0 {
                let b_hi = read_bit(&mut pos, &mut flag, &mut bits_left)?;
                let b_lo = read_bit(&mut pos, &mut flag, &mut bits_left)?;
                let length = usize::from((b_hi << 1) | b_lo) + 2;
                if pos >= input.len() {
                    return Err(Error::Truncated { offset: 0, needed: pos + 1, available: input.len() });
                }
                let distance = 256usize - usize::from(input[pos]);
                pos += 1;
                if distance > out.len() {
                    return Err(Error::Malformed("winkysoft_lz_short_dist: short back-reference exceeds decoded output".into()));
                }
                if out.len() + length > cap {
                    return Err(Error::ResourceLimit { resource: "winkysoft_lz_max_output", requested: (out.len() + length) as u64, limit: (cap) as u64 });
                }
                for _ in 0..length {
                    let b = out[out.len() - distance];
                    out.push(b);
                }
                short_matches += 1;
            } else {
                if pos + 2 > input.len() {
                    return Err(Error::Truncated { offset: 0, needed: pos + 2, available: input.len() });
                }
                let word = u16::from_be_bytes([input[pos], input[pos + 1]]);
                pos += 2;
                let distance = 8192usize - usize::from(word >> 3);
                let low3 = usize::from(word & 7);
                let length = if low3 != 0 {
                    low3 + 2
                } else {
                    if pos >= input.len() {
                        return Err(Error::Truncated { offset: 0, needed: pos + 1, available: input.len() });
                    }
                    let b2 = input[pos];
                    pos += 1;
                    if b2 == 0 {
                        break;
                    }
                    usize::from(b2) + 1
                };
                if distance > out.len() {
                    return Err(Error::Malformed("winkysoft_lz_long_dist: long back-reference exceeds decoded output".into()));
                }
                if out.len() + length > cap {
                    return Err(Error::ResourceLimit { resource: "winkysoft_lz_max_output", requested: (out.len() + length) as u64, limit: (cap) as u64 });
                }
                for _ in 0..length {
                    let b = out[out.len() - distance];
                    out.push(b);
                }
                long_matches += 1;
            }
        }
    }

    let stats = WinkysoftLzStats {
        literals,
        short_matches,
        long_matches,
        consumed: pos,
        output_len: out.len(),
    };
    Ok((DecodeOutcome { bytes: out, consumed: pos }, stats))
}

/// Decode a Winkysoft / Konami 13-bit Dual-Mode LZSS stream.
pub fn decode_winkysoft_lz(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_winkysoft_lz_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Encode raw bytes into a Winkysoft / Konami 13-bit Dual-Mode LZSS stream.
pub fn encode_winkysoft_lz(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > WINKYSOFT_LZ_MAX_OUTPUT {
        return Err(Error::ResourceLimit { resource: "winkysoft_lz_encode_max", requested: (data.len()) as u64, limit: (WINKYSOFT_LZ_MAX_OUTPUT) as u64 });
    }

    let mut out = Vec::with_capacity(data.len() + 16);
    let mut flag_idx: Option<usize> = None;
    let mut flag_bits: u8 = 0;

    let mut push_bit = |bit: u8, out: &mut Vec<u8>| {
        if flag_bits == 0 {
            flag_idx = Some(out.len());
            out.push(0);
        }
        let idx = flag_idx.expect("flag byte allocated");
        out[idx] |= (bit & 1) << (7 - flag_bits);
        flag_bits += 1;
        if flag_bits == 8 {
            flag_bits = 0;
        }
    };

    let mut i = 0usize;
    while i < data.len() {
        let max_dist = i.min(8192);
        let max_len = (data.len() - i).min(256);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if max_len >= 2 && max_dist >= 1 {
            // Search window (bounded scan for fast encoding)
            let search_dist = max_dist.min(4096);
            for d in 1..=search_dist {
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

        if (2..=5).contains(&best_len) && best_dist <= 256 {
            // Short match: bits 0, 0, len_hi, len_lo + 1 byte (256 - dist)
            push_bit(0, &mut out);
            push_bit(0, &mut out);
            let lc = (best_len - 2) as u8;
            push_bit((lc >> 1) & 1, &mut out);
            push_bit(lc & 1, &mut out);
            out.push((256 - best_dist) as u8);
            i += best_len;
        } else if best_len >= 3 {
            // Long match: bits 0, 1 + big-endian u16
            push_bit(0, &mut out);
            push_bit(1, &mut out);
            let dist_code = (8192 - best_dist) as u16;
            if best_len <= 9 {
                let word = (dist_code << 3) | ((best_len - 2) as u16);
                out.extend_from_slice(&word.to_be_bytes());
            } else {
                let word = dist_code << 3;
                out.extend_from_slice(&word.to_be_bytes());
                out.push((best_len - 1) as u8);
            }
            i += best_len;
        } else {
            // Literal
            push_bit(1, &mut out);
            out.push(data[i]);
            i += 1;
        }
    }

    // EOF sentinel: flag bits 0, 1 + 0x00, 0x00, 0x00
    push_bit(0, &mut out);
    push_bit(1, &mut out);
    out.extend_from_slice(&[0x00, 0x00, 0x00]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_winkysoft_lz_short_and_long_matches() {
        let mut sample = Vec::new();
        for i in 0..48u8 {
            sample.extend_from_slice(&[i, 0x11, 0x22, 0x33, 0x11, 0x22, 0x33, i]);
        }
        // Add a long run to exercise extended-length (>9) long matches
        sample.extend_from_slice(&[0x5Au8; 64]);
        let encoded = encode_winkysoft_lz(&sample).expect("encode");
        let (decoded, stats) =
            decode_winkysoft_lz_with_stats(&encoded, WINKYSOFT_LZ_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.bytes, sample);
        assert_eq!(decoded.consumed, encoded.len());
        assert!(stats.short_matches + stats.long_matches > 0);
    }

    #[test]
    fn rejects_invalid_backref_and_truncated() {
        // Flag 0b00_00_0000 -> short match at empty output -> invalid backref
        let bad = [0x00u8, 0xFF, 0x00, 0x00];
        assert!(decode_winkysoft_lz(&bad, 1024).is_err());
        assert!(decode_winkysoft_lz(&[0xFF, 0x01], 1024).is_err());
    }
}
