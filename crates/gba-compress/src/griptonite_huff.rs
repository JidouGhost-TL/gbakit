//! Griptonite / Amaze Entertainment Canonical Huffman (`0x20`) codec.
//!
//! Layout (little-endian, 4-byte aligned):
//! - `+0x00`: `u32 LE` outer header:
//!   - bits `0..8`: mode byte (`0x20`)
//!   - bits `8..32`: exact uncompressed byte length (`unpacked_size`)
//! - `+0x04`: `counts[M]` (`u8[M]`) — number of symbols of bit-length `i + 1`
//!   (`M` in `{18, 20}`)
//! - `+0x04 + M`: `offsets[M]` (`u8[M]`) — cumulative prefix sums of `counts` mod 256
//! - `+0x04 + 2*M`: `symbols[256]` (`u8[256]`) — fixed 256-byte symbol table sorted by
//!   code length (unused tail zero-padded)
//! - `+0x04 + 2*M + 256`: LSB-first bit-packed canonical Huffman bitstream (each code
//!   emitted MSB-first); unused trailing bits in the final byte are `0`, followed by
//!   `0..3` zero padding bytes to 4-byte alignment.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Outer header mode byte for Griptonite Canonical Huffman streams.
pub const GRIPTONITE_HUFF_MODE: u8 = 0x20;

/// Minimum uncompressed size required by the ROM scanner.
pub const GRIPTONITE_HUFF_MIN_SCAN_OUTPUT: usize = 32;

/// Maximum uncompressed output accepted (8 MiB).
pub const GRIPTONITE_HUFF_MAX_OUTPUT: usize = 0x0080_0000;

/// Allowed canonical Huffman maximum bit-lengths (`M`).
pub const GRIPTONITE_HUFF_ALLOWED_MAX_BITS: [u8; 2] = [18, 20];

/// Fixed symbol table size in bytes.
pub const GRIPTONITE_HUFF_SYMBOLS_LEN: usize = 256;

/// Minimum header length (`4 + 2 * 18 + 256 = 296`).
pub const GRIPTONITE_HUFF_MIN_HEADER_LEN: usize = 4 + 2 * 18 + GRIPTONITE_HUFF_SYMBOLS_LEN;

/// Parsed Griptonite Canonical Huffman header and tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteHuffHeader {
    /// Maximum Huffman code bit-length (`18` or `20`).
    pub max_bits: u8,
    /// Exact uncompressed byte length from the 24-bit outer header.
    pub unpacked_size: u32,
    /// Symbol counts per bit length `1..=max_bits`.
    pub counts: Vec<u8>,
    /// Prefix sums of `counts` modulo 256 (`offsets[0] == 0`).
    pub offsets: Vec<u8>,
    /// Fixed 256-byte symbol table sorted by canonical code length.
    pub symbols: [u8; GRIPTONITE_HUFF_SYMBOLS_LEN],
    /// Total active symbol count (`2..=256`).
    pub active_symbols: u16,
}

impl GriptoniteHuffHeader {
    /// Byte length of the header + tables preceding the bitstream (`4 + 2*M + 256`).
    #[must_use]
    pub fn header_len(&self) -> usize {
        4 + 2 * usize::from(self.max_bits) + GRIPTONITE_HUFF_SYMBOLS_LEN
    }
}

/// Parse and validate a Griptonite Canonical Huffman (`0x20`) header at `input[0..]`.
pub fn parse_griptonite_huff_header(input: &[u8]) -> Result<GriptoniteHuffHeader> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    if input[0] != GRIPTONITE_HUFF_MODE {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from(GRIPTONITE_HUFF_MODE),
            found: u32::from(input[0]),
        });
    }
    let unpacked_size =
        u32::from(input[1]) | (u32::from(input[2]) << 8) | (u32::from(input[3]) << 16);
    if unpacked_size == 0 || (unpacked_size as usize) > GRIPTONITE_HUFF_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Griptonite Huffman unpacked_size",
            value: u64::from(unpacked_size),
        });
    }
    if input.len() < GRIPTONITE_HUFF_MIN_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: GRIPTONITE_HUFF_MIN_HEADER_LEN,
            available: input.len(),
        });
    }
    // Fast mathematical Kraft prefilter: at most 2 codes of length 1 and 4 of length 2.
    if input[4] > 2 || input[5] > 4 {
        return Err(Error::InvalidField {
            what: "Griptonite Huffman counts[0..2]",
            value: u64::from(input[4]) | (u64::from(input[5]) << 8),
        });
    }

    for mb in GRIPTONITE_HUFF_ALLOWED_MAX_BITS {
        let m = usize::from(mb);
        let Some(c_end) = 4usize.checked_add(m) else {
            continue;
        };
        let Some(o_end) = c_end.checked_add(m) else {
            continue;
        };
        let Some(s_end) = o_end.checked_add(GRIPTONITE_HUFF_SYMBOLS_LEN) else {
            continue;
        };
        if s_end > input.len() {
            continue;
        }
        // Quick offset prefix check before full Kraft loop.
        if input[c_end] != 0 || input[c_end + 1] != input[4] {
            continue;
        }

        let counts = &input[4..c_end];
        let offsets = &input[c_end..o_end];
        let target_kraft = 1u32 << mb;

        let mut acc = 0usize;
        let mut kraft = 0u32;
        let mut ok = true;
        for i in 0..m {
            let ci = counts[i];
            if offsets[i] != (acc & 0xFF) as u8 {
                ok = false;
                break;
            }
            acc += usize::from(ci);
            if acc > 256 {
                ok = false;
                break;
            }
            match kraft.checked_shl(1).and_then(|v| v.checked_add(u32::from(ci))) {
                Some(next) if next <= target_kraft => kraft = next,
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || !(2..=256).contains(&acc) || kraft != target_kraft {
            continue;
        }

        let mut symbols = [0u8; GRIPTONITE_HUFF_SYMBOLS_LEN];
        symbols.copy_from_slice(&input[o_end..s_end]);

        return Ok(GriptoniteHuffHeader {
            max_bits: mb,
            unpacked_size,
            counts: counts.to_vec(),
            offsets: offsets.to_vec(),
            symbols,
            active_symbols: acc as u16,
        });
    }

    Err(Error::InvalidField {
        what: "Griptonite Huffman canonical table",
        value: u64::from(unpacked_size),
    })
}

/// Decompress a Griptonite Canonical Huffman (`0x20`) stream starting at `input[0]`.
///
/// `DecodeOutcome.consumed` is the exact byte end of the bitstream (before any `0..3`
/// trailing 4-byte alignment padding bytes).
pub fn decode_griptonite_huff(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_griptonite_huff_header(input)?;
    let unpacked = hdr.unpacked_size as usize;
    let limit = max_output.min(GRIPTONITE_HUFF_MAX_OUTPUT);
    if unpacked > limit {
        return Err(Error::ResourceLimit {
            resource: "griptonite_huff_decoded_bytes",
            requested: unpacked as u64,
            limit: limit as u64,
        });
    }

    let m = usize::from(hdr.max_bits);
    let data_start = hdr.header_len();
    if data_start >= input.len() {
        return Err(Error::Truncated {
            offset: data_start,
            needed: 1,
            available: 0,
        });
    }

    // Build canonical first_code[1..=M].
    let mut first_code = [0u32; 21];
    let mut code = 0u32;
    for (idx, slot) in first_code.iter_mut().skip(1).take(m).enumerate() {
        *slot = code;
        code = (code + u32::from(hdr.counts[idx])) << 1;
    }

    // Build 8-bit LSB-first fast lookup table.
    let mut lut_bits = [0u8; 256];
    let mut lut_sym = [0u8; 256];
    let lut_max_l = m.min(8);
    for bv in 0..256usize {
        let mut c = 0u32;
        let mut v = bv as u32;
        for (idx, &fc) in first_code.iter().skip(1).take(lut_max_l).enumerate() {
            c = (c << 1) | (v & 1);
            v >>= 1;
            if let Some(diff) = c.checked_sub(fc) {
                if diff < u32::from(hdr.counts[idx]) {
                    let sym_idx = (usize::from(hdr.offsets[idx]) + diff as usize) & 0xFF;
                    lut_bits[bv] = (idx + 1) as u8;
                    lut_sym[bv] = hdr.symbols[sym_idx];
                    break;
                }
            }
        }
    }

    // Cap initial allocation tightly against malformed headers claiming huge outputs.
    let initial_cap = unpacked
        .min(input.len().saturating_mul(16))
        .min(64 * 1024);
    let mut out = Vec::with_capacity(initial_cap);

    let mut pos = data_start;
    let mut bitbuf = 0u32;
    let mut nbits = 0u32;

    for _ in 0..unpacked {
        if nbits < 8 && pos < input.len() {
            bitbuf |= u32::from(input[pos]) << nbits;
            pos += 1;
            nbits += 8;
        }
        if nbits == 0 {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let b8 = (bitbuf & 0xFF) as usize;
        let lb = lut_bits[b8];
        if lb != 0 && u32::from(lb) <= nbits {
            out.push(lut_sym[b8]);
            bitbuf >>= lb;
            nbits -= u32::from(lb);
        } else if nbits < 8 {
            // Remaining bits in `bitbuf` did not form a complete code and no more bytes remain.
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        } else {
            bitbuf >>= 8;
            nbits -= 8;
            let mut c = u32::from((b8 as u8).reverse_bits());
            let mut found = false;
            for (idx, &fc) in first_code
                .iter()
                .enumerate()
                .take(m + 1)
                .skip(9)
                .map(|(l, fc)| (l - 1, fc))
            {
                if nbits == 0 {
                    if pos >= input.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    bitbuf = u32::from(input[pos]);
                    pos += 1;
                    nbits = 8;
                }
                c = (c << 1) | (bitbuf & 1);
                bitbuf >>= 1;
                nbits -= 1;
                if let Some(diff) = c.checked_sub(fc) {
                    if diff < u32::from(hdr.counts[idx]) {
                        let sym_idx = (usize::from(hdr.offsets[idx]) + diff as usize) & 0xFF;
                        out.push(hdr.symbols[sym_idx]);
                        found = true;
                        break;
                    }
                }
            }
            if !found {
                return Err(Error::InvalidField {
                    what: "Griptonite Huffman code",
                    value: u64::from(c),
                });
            }
        }
    }

    // Rewind any completely unread bytes buffered in `bitbuf`.
    while nbits >= 8 {
        pos -= 1;
        nbits -= 8;
    }

    // Verify all remaining unused trailing bits in the final consumed byte are zero.
    let rem_mask = if nbits == 0 { 0 } else { (1u32 << nbits) - 1 };
    if (bitbuf & rem_mask) != 0 {
        return Err(Error::InvalidField {
            what: "Griptonite Huffman trailing bits",
            value: u64::from(bitbuf & rem_mask),
        });
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: pos,
    })
}

/// Returns `true` if `input` decodes cleanly as a Griptonite Canonical Huffman (`0x20`) stream.
pub fn detect_griptonite_huff(input: &[u8]) -> bool {
    decode_griptonite_huff(input, GRIPTONITE_HUFF_MAX_OUTPUT).is_ok()
}

/// Build length-limited canonical Huffman code lengths (`<= max_bits`) with exact Kraft sum.
fn build_huffman_lengths(freq: &[u64; 256], max_bits: u8) -> Vec<(u8, u8)> {
    let mut active: Vec<(u64, u8)> = freq
        .iter()
        .enumerate()
        .filter_map(|(b, &c)| if c > 0 { Some((c, b as u8)) } else { None })
        .collect();

    // Canonical Huffman requires at least 2 symbols for a valid non-degenerate Kraft tree.
    if active.is_empty() {
        active.push((1, 0));
        active.push((1, 1));
    } else if active.len() == 1 {
        let dummy = active[0].1 ^ 1;
        active.push((1, dummy));
    }

    // Build standard Huffman tree via min-heap over node indices.
    let n = active.len();
    let mut parent = vec![usize::MAX; 2 * n - 1];
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::with_capacity(n);
    for (idx, &(w, _)) in active.iter().enumerate() {
        heap.push(Reverse((w, idx)));
    }
    let mut next_node = n;
    while heap.len() > 1 {
        let Reverse((w1, n1)) = heap.pop().unwrap();
        let Reverse((w2, n2)) = heap.pop().unwrap();
        parent[n1] = next_node;
        parent[n2] = next_node;
        heap.push(Reverse((w1.saturating_add(w2), next_node)));
        next_node += 1;
    }

    // Compute leaf depths.
    let mut lengths: Vec<(u8, u8)> = Vec::with_capacity(n);
    let mut needs_clamp = false;
    for (idx, &(_, sym)) in active.iter().enumerate() {
        let mut depth = 0u8;
        let mut cur = idx;
        while parent[cur] != usize::MAX {
            depth = depth.saturating_add(1);
            cur = parent[cur];
        }
        if depth > max_bits {
            needs_clamp = true;
            depth = max_bits;
        }
        lengths.push((depth, sym));
    }

    // If any code exceeded `max_bits`, restore exact Kraft sum == 1 << max_bits.
    if needs_clamp {
        let target = 1u64 << max_bits;
        let kraft_of = |ls: &[(u8, u8)]| -> u64 {
            ls.iter()
                .map(|&(l, _)| 1u64 << (max_bits - l))
                .sum()
        };
        // Clamping depths downward increases Kraft sum above `target`.
        // Increment the depth of the deepest code with depth < max_bits until kraft <= target.
        while kraft_of(&lengths) > target {
            if let Some(pos) = lengths
                .iter()
                .enumerate()
                .filter(|(_, &(l, _))| l < max_bits)
                .max_by_key(|(_, &(l, _))| l)
                .map(|(i, _)| i)
            {
                lengths[pos].0 += 1;
            } else {
                break;
            }
        }
        // If kraft dropped below target, decrement the shallowest eligible code that fits.
        while kraft_of(&lengths) < target {
            let deficit = target - kraft_of(&lengths);
            if let Some(pos) = lengths
                .iter()
                .enumerate()
                .filter(|(_, &(l, _))| l > 1 && (1u64 << (max_bits - l)) <= deficit)
                .min_by_key(|(_, &(l, _))| l)
                .map(|(i, _)| i)
            {
                lengths[pos].0 -= 1;
            } else {
                break;
            }
        }
    }

    lengths.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    lengths
}

/// Encode bytes into a valid 4-byte-aligned Griptonite Canonical Huffman (`0x20`) stream.
///
/// `max_bits` must be `18` or `20`.
pub fn encode_griptonite_huff(data: &[u8], max_bits: u8) -> Result<Vec<u8>> {
    if !GRIPTONITE_HUFF_ALLOWED_MAX_BITS.contains(&max_bits) {
        return Err(Error::InvalidField {
            what: "Griptonite Huffman max_bits",
            value: u64::from(max_bits),
        });
    }
    if data.is_empty() || data.len() > GRIPTONITE_HUFF_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "Griptonite Huffman encode input length",
            value: data.len() as u64,
        });
    }

    let mut freq = [0u64; 256];
    for &b in data {
        freq[usize::from(b)] += 1;
    }

    let sym_lens = build_huffman_lengths(&freq, max_bits);
    let m = usize::from(max_bits);

    let mut counts = vec![0u8; m];
    let mut symbols = [0u8; GRIPTONITE_HUFF_SYMBOLS_LEN];
    for (idx, &(len, sym)) in sym_lens.iter().enumerate() {
        counts[usize::from(len) - 1] += 1;
        symbols[idx] = sym;
    }

    let mut offsets = vec![0u8; m];
    let mut acc = 0usize;
    for i in 0..m {
        offsets[i] = (acc & 0xFF) as u8;
        acc += usize::from(counts[i]);
    }

    // Assign canonical codes (MSB-first bit patterns) to each symbol.
    let mut sym_code = [0u32; 256];
    let mut sym_bits = [0u8; 256];
    let mut code = 0u32;
    let mut s_pos = 0usize;
    for l in 1..=m {
        let cnt = usize::from(counts[l - 1]);
        for _ in 0..cnt {
            let sym = usize::from(symbols[s_pos]);
            sym_code[sym] = code;
            sym_bits[sym] = l as u8;
            code += 1;
            s_pos += 1;
        }
        code <<= 1;
    }

    let header_len = 4 + 2 * m + GRIPTONITE_HUFF_SYMBOLS_LEN;
    let mut out = Vec::with_capacity(header_len + data.len());
    let hdr_word = u32::from(GRIPTONITE_HUFF_MODE) | ((data.len() as u32) << 8);
    out.extend_from_slice(&hdr_word.to_le_bytes());
    out.extend_from_slice(&counts);
    out.extend_from_slice(&offsets);
    out.extend_from_slice(&symbols);

    // Emit each canonical code MSB-first into an LSB-first byte stream.
    let mut bitbuf = 0u32;
    let mut nbits = 0u32;
    for &b in data {
        let c = sym_code[usize::from(b)];
        let l = sym_bits[usize::from(b)];
        for shift in (0..l).rev() {
            let bit = (c >> shift) & 1;
            bitbuf |= bit << nbits;
            nbits += 1;
            if nbits == 8 {
                out.push((bitbuf & 0xFF) as u8);
                bitbuf = 0;
                nbits = 0;
            }
        }
    }
    if nbits > 0 {
        out.push((bitbuf & 0xFF) as u8);
    }

    // Pad with zeros to 4-byte alignment.
    while (out.len() & 3) != 0 {
        out.push(0);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_m18_and_m20() {
        let mut data = Vec::new();
        for i in 0..256u16 {
            data.push((i & 0xFF) as u8);
        }
        data.extend_from_slice(&[0x00; 128]);
        data.extend_from_slice(&[0xAA, 0x55, 0xAA, 0x55].repeat(32));
        data.extend_from_slice(b"GRIPTONITE_CANONICAL_HUFFMAN_TEST_PAYLOAD");

        for &mb in &GRIPTONITE_HUFF_ALLOWED_MAX_BITS {
            let enc = encode_griptonite_huff(&data, mb).unwrap();
            assert_eq!(enc.len() & 3, 0);
            assert!(detect_griptonite_huff(&enc));

            let hdr = parse_griptonite_huff_header(&enc).unwrap();
            assert_eq!(hdr.max_bits, mb);
            assert_eq!(hdr.unpacked_size as usize, data.len());

            let dec = decode_griptonite_huff(&enc, GRIPTONITE_HUFF_MAX_OUTPUT).unwrap();
            assert_eq!(dec.bytes, data);
            assert!(dec.consumed <= enc.len());
            assert_eq!((dec.consumed + 3) & !3, enc.len());
        }
    }

    #[test]
    fn roundtrip_single_symbol_and_small_inputs() {
        for &mb in &GRIPTONITE_HUFF_ALLOWED_MAX_BITS {
            let uniform = vec![0x42u8; 64];
            let enc = encode_griptonite_huff(&uniform, mb).unwrap();
            let dec = decode_griptonite_huff(&enc, GRIPTONITE_HUFF_MAX_OUTPUT).unwrap();
            assert_eq!(dec.bytes, uniform);

            let tiny = b"AB";
            let enc_tiny = encode_griptonite_huff(tiny, mb).unwrap();
            let dec_tiny = decode_griptonite_huff(&enc_tiny, GRIPTONITE_HUFF_MAX_OUTPUT).unwrap();
            assert_eq!(dec_tiny.bytes, tiny);
        }
    }

    #[test]
    fn rejects_nonzero_trailing_bits() {
        let data = vec![0x11u8, 0x22, 0x11, 0x22, 0x11]; // 5 bits -> 3 trailing bits in final byte
        let mut enc = encode_griptonite_huff(&data, 18).unwrap();
        let dec = decode_griptonite_huff(&enc, GRIPTONITE_HUFF_MAX_OUTPUT).unwrap();
        // Flip the MSB of the final consumed bitstream byte (guaranteed to be a trailing bit).
        enc[dec.consumed - 1] |= 0x80;
        assert!(decode_griptonite_huff(&enc, GRIPTONITE_HUFF_MAX_OUTPUT).is_err());
    }

    #[test]
    fn rejects_malformed_and_truncated_inputs() {
        // Empty and too short
        assert!(decode_griptonite_huff(&[], 1024).is_err());
        assert!(decode_griptonite_huff(&[0x20, 0x20, 0x00, 0x00], 1024).is_err());
        // Bad mode byte
        let mut bad_mode = encode_griptonite_huff(&[1, 2, 3, 4], 18).unwrap();
        bad_mode[0] = 0x21;
        assert!(decode_griptonite_huff(&bad_mode, 1024).is_err());
        // Truncated bitstream
        let valid = encode_griptonite_huff(&[1, 2, 3, 4, 5, 6, 7, 8], 18).unwrap();
        assert!(decode_griptonite_huff(&valid[..GRIPTONITE_HUFF_MIN_HEADER_LEN], 1024).is_err());
        // Corrupted Kraft sum
        let mut bad_kraft = valid.clone();
        bad_kraft[4] = bad_kraft[4].wrapping_add(1);
        assert!(decode_griptonite_huff(&bad_kraft, 1024).is_err());
        // Claims 8 MiB in tiny slice — must fail cleanly without over-allocating
        let mut huge = valid;
        huge[1] = 0x00;
        huge[2] = 0x00;
        huge[3] = 0x80;
        assert!(decode_griptonite_huff(&huge, GRIPTONITE_HUFF_MAX_OUTPUT).is_err());
        // Exceeds caller max_output
        let valid2 = encode_griptonite_huff(&[0x55; 64], 20).unwrap();
        assert!(decode_griptonite_huff(&valid2, 32).is_err());
    }
}
