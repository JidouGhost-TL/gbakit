//! `"EZ00"` LZ77 + 3-tree canonical Huffman codec (`compress.ez00`).
//!
//! Wire format (16-byte little-endian header, 4-byte aligned in ROM):
//! - `0x00..0x04`: magic `b"EZ00"`
//! - `0x04..0x08`: `u32` LE `uncompressed_size` (`1..=4 MiB`)
//! - `0x08..0x0C`: `u32` LE `bitstream_size` (byte length of Stream 1)
//! - `0x0C..0x10`: `u32` LE `num_blocks` (`1..=255`, upper 3 bytes zero)
//! - `0x10..0x10+bitstream_size`: Stream 1 — LSB-first 16-bit LE halfword bitstream:
//!   - 2-bit stream header (`== 0`)
//!   - For each of `num_blocks` blocks:
//!     - 3 canonical Huffman tables (`T_lit`, `T_dist`, `T_mlen`):
//!       `n = read_bits(5)`, followed by `n` 4-bit code lengths (`0..=15`);
//!       canonical MSB-first codes are bit-reversed for LSB-first bit matching.
//!     - `token_count = read_bits(16)`
//!     - Iteration `0`: decode `lit_len` via `T_lit`, copy `lit_len` bytes from Stream 2.
//!     - Iterations `1..token_count`: decode `dist = decode_val(T_dist) + 1`,
//!       `mlen = decode_val(T_mlen) + 2`, copy `mlen` bytes from `out[out.len() - dist]`,
//!       then decode `lit_len = decode_val(T_lit)` and copy `lit_len` bytes from Stream 2.
//!   - Value decoding: `decode_val(sym) = sym` if `sym < 2`, else `(1 << (sym - 1)) | read_bits(sym - 1)`.
//! - `0x10+bitstream_size..`: Stream 2 — raw literal bytes consumed sequentially.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte magic tag for EZ00 streams.
pub const MAGIC_EZ00: [u8; 4] = *b"EZ00";

/// Byte length of the EZ00 header (`b"EZ00"` + 3 `u32` LE fields).
pub const EZ00_HEADER_LEN: usize = 16;

/// Default maximum decompressed output size (4 MiB).
pub const EZ00_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Maximum valid block count in an EZ00 header.
pub const EZ00_MAX_BLOCKS: u32 = 255;

/// Maximum symbol count representable by the 5-bit table-length prefix.
const MAX_SYMS: usize = 31;

/// Maximum Huffman code length representable by the 4-bit length field.
const MAX_CODE_LEN: usize = 15;

/// Maximum tokens per block (16-bit `token_count` field).
const MAX_TOKENS_PER_BLOCK: usize = 0xFFFF;

/// Parsed 16-byte EZ00 stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ez00Header {
    /// Expected decompressed output size in bytes.
    pub uncompressed_size: u32,
    /// Byte length of Stream 1 (the Huffman/control bitstream).
    pub bitstream_size: u32,
    /// Number of compressed blocks (`1..=255`).
    pub num_blocks: u32,
}

/// Decode-time statistics for an EZ00 stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ez00Stats {
    /// Parsed header fields.
    pub header: Ez00Header,
    /// Total tokens decoded across all blocks.
    pub total_tokens: usize,
    /// Total raw literal bytes copied from Stream 2.
    pub literal_bytes: usize,
    /// Total LZ77 back-reference matches executed.
    pub match_count: usize,
    /// Minimum whole bytes required by the bits actually read from Stream 1.
    pub bitstream_consumed: usize,
    /// Exact total consumed byte length (`16 + bitstream_size + literal_bytes`).
    pub consumed: usize,
}

/// Parse and validate the 16-byte EZ00 header at `input[0..16]`.
pub fn parse_ez00_header(input: &[u8]) -> Result<Ez00Header> {
    if input.len() < EZ00_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: EZ00_HEADER_LEN,
            available: input.len(),
        });
    }
    if input[..4] != MAGIC_EZ00 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(MAGIC_EZ00),
            found: u32::from_le_bytes([input[0], input[1], input[2], input[3]]),
        });
    }
    let uncompressed_size = u32::from_le_bytes([input[4], input[5], input[6], input[7]]);
    let bitstream_size = u32::from_le_bytes([input[8], input[9], input[10], input[11]]);
    let num_blocks = u32::from_le_bytes([input[12], input[13], input[14], input[15]]);

    if uncompressed_size == 0 || (uncompressed_size as usize) > EZ00_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "EZ00 uncompressed_size",
            value: u64::from(uncompressed_size),
        });
    }
    if bitstream_size == 0 {
        return Err(Error::InvalidField {
            what: "EZ00 bitstream_size",
            value: 0,
        });
    }
    if num_blocks == 0 || num_blocks > EZ00_MAX_BLOCKS {
        return Err(Error::InvalidField {
            what: "EZ00 num_blocks",
            value: u64::from(num_blocks),
        });
    }
    Ok(Ez00Header {
        uncompressed_size,
        bitstream_size,
        num_blocks,
    })
}

/// Quick structural probe for an EZ00 header at `input[0..]`.
#[must_use]
pub fn detect_ez00(input: &[u8]) -> bool {
    let Ok(hdr) = parse_ez00_header(input) else {
        return false;
    };
    EZ00_HEADER_LEN
        .checked_add(hdr.bitstream_size as usize)
        .is_some_and(|end| end <= input.len())
}

/// LSB-first 16-bit LE halfword bit-reader for EZ00 Stream 1.
struct HalfwordBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    nbits: u32,
    total_bits: usize,
}

impl<'a> HalfwordBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            nbits: 0,
            total_bits: 0,
        }
    }

    fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        while self.nbits < n {
            if self.pos + 2 <= self.data.len() {
                let w = u64::from(u16::from_le_bytes([
                    self.data[self.pos],
                    self.data[self.pos + 1],
                ]));
                self.pos += 2;
                self.buf |= w << self.nbits;
                self.nbits += 16;
            } else if self.pos + 1 == self.data.len() {
                let b = u64::from(self.data[self.pos]);
                self.pos += 1;
                self.buf |= b << self.nbits;
                self.nbits += 8;
            } else {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            }
        }
        let mask = (1u64 << n) - 1;
        let val = (self.buf & mask) as u32;
        self.buf >>= n;
        self.nbits -= n;
        self.total_bits += n as usize;
        Ok(val)
    }

    fn consumed_bytes(&self) -> usize {
        self.total_bits.div_ceil(8)
    }
}

/// LSB-first bit-writer that pads to a 16-bit LE halfword boundary.
struct HalfwordBitWriter {
    out: Vec<u8>,
    buf: u64,
    nbits: u32,
}

impl HalfwordBitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            buf: 0,
            nbits: 0,
        }
    }

    fn write_bits(&mut self, val: u32, n: u32) {
        if n == 0 {
            return;
        }
        let mask = if n == 32 {
            u64::from(u32::MAX)
        } else {
            (1u64 << n) - 1
        };
        self.buf |= (u64::from(val) & mask) << self.nbits;
        self.nbits += n;
        while self.nbits >= 16 {
            let w = (self.buf & 0xFFFF) as u16;
            self.out.extend_from_slice(&w.to_le_bytes());
            self.buf >>= 16;
            self.nbits -= 16;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            let w = (self.buf & 0xFFFF) as u16;
            self.out.extend_from_slice(&w.to_le_bytes());
        }
        self.out
    }
}

fn bit_reverse(mut v: u32, len: u8) -> u16 {
    let mut r = 0u32;
    for _ in 0..len {
        r = (r << 1) | (v & 1);
        v >>= 1;
    }
    r as u16
}

/// Canonical Huffman table with LSB-first bit-reversed lookup.
struct CanonTable {
    max_len: u8,
    /// For each code length `1..=MAX_CODE_LEN`, list of `(reversed_code, symbol)`.
    buckets: [Vec<(u16, u8)>; MAX_CODE_LEN + 1],
}

impl CanonTable {
    fn read(br: &mut HalfwordBitReader<'_>) -> Result<Self> {
        let n = br.read_bits(5)? as usize;
        let mut lens = [0u8; MAX_SYMS];
        let mut bl_count = [0u32; MAX_CODE_LEN + 1];
        let mut max_len = 0u8;

        for len_slot in lens.iter_mut().take(n) {
            let l = br.read_bits(4)? as u8;
            *len_slot = l;
            if l > 0 {
                bl_count[l as usize] += 1;
                if l > max_len {
                    max_len = l;
                }
            }
        }

        let mut buckets: [Vec<(u16, u8)>; MAX_CODE_LEN + 1] =
            std::array::from_fn(|_| Vec::new());

        if max_len == 0 {
            return Ok(Self { max_len: 0, buckets });
        }

        // Verify Kraft inequality doesn't overflow (rejects corrupt random tables early).
        let mut kraft: u32 = 0;
        for (bits, &cnt) in bl_count.iter().enumerate().skip(1).take(max_len as usize) {
            kraft = kraft.saturating_add(cnt << (max_len as usize - bits));
        }
        if kraft > (1u32 << max_len) {
            return Err(Error::InvalidField {
                what: "EZ00 canonical Huffman Kraft sum",
                value: u64::from(kraft),
            });
        }

        let mut next_code = [0u32; MAX_CODE_LEN + 1];
        let mut code = 0u32;
        for bits in 1..=(max_len as usize) {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }

        for (sym, &l) in lens.iter().enumerate().take(n) {
            if l > 0 {
                let c = next_code[l as usize];
                next_code[l as usize] += 1;
                buckets[l as usize].push((bit_reverse(c, l), sym as u8));
            }
        }

        Ok(Self { max_len, buckets })
    }

    fn decode_sym(&self, br: &mut HalfwordBitReader<'_>) -> Result<u8> {
        if self.max_len == 0 {
            return Err(Error::InvalidField {
                what: "EZ00 empty Huffman table",
                value: 0,
            });
        }
        let mut code: u16 = 0;
        for len in 1..=self.max_len {
            let bit = br.read_bits(1)? as u16;
            code |= bit << (len - 1);
            for &(rc, sym) in &self.buckets[len as usize] {
                if rc == code {
                    return Ok(sym);
                }
            }
        }
        Err(Error::InvalidField {
            what: "EZ00 Huffman code",
            value: u64::from(code),
        })
    }
}

fn decode_val(br: &mut HalfwordBitReader<'_>, sym: u8) -> Result<usize> {
    if sym < 2 {
        Ok(usize::from(sym))
    } else {
        let extra_bits = u32::from(sym - 1);
        if extra_bits > 24 {
            return Err(Error::InvalidField {
                what: "EZ00 value symbol",
                value: u64::from(sym),
            });
        }
        let extra = br.read_bits(extra_bits)? as usize;
        Ok((1usize << extra_bits) | extra)
    }
}

/// Decode an EZ00 stream starting at `input[0]`, returning both the [`DecodeOutcome`]
/// and detailed [`Ez00Stats`].
pub fn decode_ez00_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, Ez00Stats)> {
    let header = parse_ez00_header(input)?;
    let uncomp = header.uncompressed_size as usize;
    let bs_size = header.bitstream_size as usize;

    if uncomp > max_output {
        return Err(Error::InvalidField {
            what: "EZ00 uncompressed_size exceeds limit",
            value: uncomp as u64,
        });
    }

    let lit_start = EZ00_HEADER_LEN
        .checked_add(bs_size)
        .filter(|&e| e <= input.len())
        .ok_or(Error::Truncated {
            offset: EZ00_HEADER_LEN,
            needed: bs_size,
            available: input.len().saturating_sub(EZ00_HEADER_LEN),
        })?;

    let mut br = HalfwordBitReader::new(&input[EZ00_HEADER_LEN..lit_start]);
    let hdr2 = br.read_bits(2)?;
    if hdr2 != 0 {
        return Err(Error::InvalidField {
            what: "EZ00 bitstream header",
            value: u64::from(hdr2),
        });
    }

    let mut out = Vec::with_capacity(uncomp.min(64 * 1024));
    let mut lit_ptr = lit_start;
    let mut total_tokens = 0usize;
    let mut literal_bytes = 0usize;
    let mut match_count = 0usize;

    for _ in 0..header.num_blocks {
        let t_lit = CanonTable::read(&mut br)?;
        let t_dist = CanonTable::read(&mut br)?;
        let t_mlen = CanonTable::read(&mut br)?;
        let token_count = br.read_bits(16)? as usize;
        total_tokens = total_tokens.saturating_add(token_count);

        for iter_idx in 0..token_count {
            if iter_idx > 0 {
                let ds = t_dist.decode_sym(&mut br)?;
                let dist = decode_val(&mut br, ds)? + 1;
                let ms = t_mlen.decode_sym(&mut br)?;
                let mlen = decode_val(&mut br, ms)? + 2;

                if dist == 0 || dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "EZ00 backref distance",
                        value: dist as u64,
                    });
                }
                if out.len().saturating_add(mlen) > uncomp {
                    return Err(Error::InvalidField {
                        what: "EZ00 match overshoot",
                        value: (out.len().saturating_add(mlen)) as u64,
                    });
                }
                for _ in 0..mlen {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                match_count += 1;
            }

            let ls = t_lit.decode_sym(&mut br)?;
            let lit_len = decode_val(&mut br, ls)?;
            if lit_len > 0 {
                if out.len().saturating_add(lit_len) > uncomp {
                    return Err(Error::InvalidField {
                        what: "EZ00 literal overshoot",
                        value: (out.len().saturating_add(lit_len)) as u64,
                    });
                }
                let lit_end = lit_ptr
                    .checked_add(lit_len)
                    .filter(|&e| e <= input.len())
                    .ok_or(Error::Truncated {
                        offset: lit_ptr,
                        needed: lit_len,
                        available: input.len().saturating_sub(lit_ptr),
                    })?;
                out.extend_from_slice(&input[lit_ptr..lit_end]);
                lit_ptr = lit_end;
                literal_bytes += lit_len;
            }
        }
    }

    if out.len() != uncomp {
        return Err(Error::InvalidField {
            what: "EZ00 decoded length mismatch",
            value: out.len() as u64,
        });
    }

    // Strict bitstream consumption check: all halfwords in Stream 1 must be consumed
    // (at most 1 byte of trailing halfword padding).
    let bs_consumed = br.consumed_bytes();
    if bs_consumed > bs_size || bs_size - bs_consumed > 1 || br.pos != bs_size {
        return Err(Error::InvalidField {
            what: "EZ00 bitstream length mismatch",
            value: bs_consumed as u64,
        });
    }

    let stats = Ez00Stats {
        header,
        total_tokens,
        literal_bytes,
        match_count,
        bitstream_consumed: bs_consumed,
        consumed: lit_ptr,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: lit_ptr,
        },
        stats,
    ))
}

/// Decode an EZ00 stream starting at `input[0]`.
pub fn decode_ez00(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_ez00_with_stats(input, max_output).map(|(outcome, _)| outcome)
}

fn encode_val(v: usize) -> (u8, u32, u32) {
    if v < 2 {
        (v as u8, 0, 0)
    } else {
        let extra_bits = usize::BITS - 1 - v.leading_zeros();
        let sym = (extra_bits + 1) as u8;
        let extra = (v - (1usize << extra_bits)) as u32;
        (sym, extra_bits, extra)
    }
}

/// Build canonical Huffman code lengths (`<= MAX_CODE_LEN`) from symbol frequencies.
fn build_huffman_lengths(freqs: &[u32; MAX_SYMS]) -> (usize, [u8; MAX_SYMS]) {
    let mut active: Vec<(u32, usize)> = freqs
        .iter()
        .enumerate()
        .filter_map(|(s, &f)| (f > 0).then_some((f, s)))
        .collect();

    let mut lens = [0u8; MAX_SYMS];
    if active.is_empty() {
        return (0, lens);
    }
    let max_sym = active.iter().map(|&(_, s)| s).max().unwrap_or(0);
    let n = max_sym + 1;

    if active.len() == 1 {
        lens[active[0].1] = 1;
        return (n, lens);
    }

    // Build standard binary Huffman tree with a min-heap.
    let mut parents: Vec<Option<usize>> = vec![None; MAX_SYMS];
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::new();
    for &(f, s) in &active {
        heap.push(Reverse((u64::from(f), s)));
    }
    while heap.len() > 1 {
        let Reverse((f1, n1)) = heap.pop().unwrap();
        let Reverse((f2, n2)) = heap.pop().unwrap();
        let parent_id = parents.len();
        parents.push(None);
        parents[n1] = Some(parent_id);
        parents[n2] = Some(parent_id);
        heap.push(Reverse((f1 + f2, parent_id)));
    }

    let mut overflow = false;
    for &(_, s) in &active {
        let mut depth = 0u8;
        let mut cur = s;
        while let Some(p) = parents[cur] {
            depth = depth.saturating_add(1);
            cur = p;
        }
        if usize::from(depth) > MAX_CODE_LEN {
            overflow = true;
            break;
        }
        lens[s] = depth;
    }

    if overflow {
        // Fallback: flat equal-length codes (active.len() <= 31, so depth <= 5 <= 15).
        active.sort_unstable_by_key(|&(_, s)| s);
        let mut flat_len = 1u8;
        while (1usize << flat_len) < active.len() {
            flat_len += 1;
        }
        lens = [0u8; MAX_SYMS];
        for &(_, s) in &active {
            lens[s] = flat_len;
        }
    }

    (n, lens)
}

fn build_canonical_rev_codes(n: usize, lens: &[u8; MAX_SYMS]) -> [u16; MAX_SYMS] {
    let mut bl_count = [0u32; MAX_CODE_LEN + 1];
    let mut max_len = 0usize;
    for &l in lens.iter().take(n) {
        if l > 0 {
            bl_count[l as usize] += 1;
            max_len = max_len.max(l as usize);
        }
    }
    let mut next_code = [0u32; MAX_CODE_LEN + 1];
    let mut code = 0u32;
    for bits in 1..=max_len {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut rev_codes = [0u16; MAX_SYMS];
    for sym in 0..n {
        let l = lens[sym];
        if l > 0 {
            let c = next_code[l as usize];
            next_code[l as usize] += 1;
            rev_codes[sym] = bit_reverse(c, l);
        }
    }
    rev_codes
}

struct EzToken {
    /// `None` for iteration 0 of a block; `Some((dist_minus_1, mlen_minus_2))` for `1..`.
    backref: Option<(usize, usize)>,
    lit_len: usize,
}

const EZ00_HASH_BITS: usize = 12;

#[inline]
fn ez00_hash2(a: u8, b: u8) -> usize {
    (((u32::from(a) << 5) ^ u32::from(b)).wrapping_mul(2_654_435_761u32)
        >> (32 - EZ00_HASH_BITS)) as usize
}

/// Encode uncompressed bytes into a valid EZ00 stream.
pub fn encode_ez00(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > EZ00_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "EZ00 input length",
            value: data.len() as u64,
        });
    }

    // Tokenize with a bounded hash-chain LZ77 matcher.
    const HASH_SIZE: usize = 1 << EZ00_HASH_BITS;
    const MAX_CHAIN: usize = 16;
    const MAX_DIST: usize = 0x8000;
    const MAX_MATCH: usize = 258;

    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; data.len()];
    let hash2 = ez00_hash2;

    let mut blocks: Vec<Vec<EzToken>> = Vec::new();
    let mut cur_tokens: Vec<EzToken> = Vec::new();
    let mut literals: Vec<u8> = Vec::new();

    let mut pos = 0usize;
    let mut pending_lits_start = 0usize;

    // Emit initial token 0 (literals before first match).
    let mut have_first_token = false;

    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if pos + 2 <= data.len() {
            let h = hash2(data[pos], data[pos + 1]);
            let mut cand = head[h];
            let mut steps = 0usize;
            while cand != u32::MAX && steps < MAX_CHAIN {
                let cpos = cand as usize;
                let dist = pos - cpos;
                if dist > MAX_DIST {
                    break;
                }
                let max_l = (data.len() - pos).min(MAX_MATCH);
                if max_l >= 3 && data[cpos] == data[pos] && data[cpos + 1] == data[pos + 1] {
                    let mut l = 2;
                    while l < max_l && data[cpos + l] == data[pos + l] {
                        l += 1;
                    }
                    if l > best_len && l >= 3 {
                        best_len = l;
                        best_dist = dist;
                        if l == max_l {
                            break;
                        }
                    }
                }
                cand = prev[cpos];
                steps += 1;
            }
            prev[pos] = head[h];
            head[h] = pos as u32;
        }

        if best_len >= 3 {
            let lit_len = pos - pending_lits_start;
            if !have_first_token {
                literals.extend_from_slice(&data[pending_lits_start..pos]);
                cur_tokens.push(EzToken {
                    backref: None,
                    lit_len,
                });
                have_first_token = true;
            } else if let Some(last) = cur_tokens.last_mut() {
                literals.extend_from_slice(&data[pending_lits_start..pos]);
                last.lit_len += lit_len;
            }

            if cur_tokens.len() >= MAX_TOKENS_PER_BLOCK {
                blocks.push(std::mem::take(&mut cur_tokens));
                // Start a new block with a 0-literal initial token before this backref.
                cur_tokens.push(EzToken {
                    backref: None,
                    lit_len: 0,
                });
            }

            cur_tokens.push(EzToken {
                backref: Some((best_dist - 1, best_len - 2)),
                lit_len: 0,
            });

            // Insert intermediate positions into hash chain.
            for k in 1..best_len {
                let p = pos + k;
                if p + 2 <= data.len() {
                    let h = hash2(data[p], data[p + 1]);
                    prev[p] = head[h];
                    head[h] = p as u32;
                }
            }
            pos += best_len;
            pending_lits_start = pos;
        } else {
            pos += 1;
        }
    }

    // Flush trailing literals.
    let tail_lits = pos - pending_lits_start;
    if !have_first_token {
        literals.extend_from_slice(&data[pending_lits_start..pos]);
        cur_tokens.push(EzToken {
            backref: None,
            lit_len: tail_lits,
        });
    } else if tail_lits > 0 {
        literals.extend_from_slice(&data[pending_lits_start..pos]);
        if let Some(last) = cur_tokens.last_mut() {
            last.lit_len += tail_lits;
        }
    }
    if !cur_tokens.is_empty() {
        blocks.push(cur_tokens);
    }

    if blocks.len() > EZ00_MAX_BLOCKS as usize {
        return Err(Error::InvalidField {
            what: "EZ00 block count overflow",
            value: blocks.len() as u64,
        });
    }

    let mut bw = HalfwordBitWriter::new();
    bw.write_bits(0, 2); // 2-bit stream header == 0

    for block in &blocks {
        let mut f_lit = [0u32; MAX_SYMS];
        let mut f_dist = [0u32; MAX_SYMS];
        let mut f_mlen = [0u32; MAX_SYMS];

        for tok in block {
            let (ls, _, _) = encode_val(tok.lit_len);
            f_lit[ls as usize] += 1;
            if let Some((d, m)) = tok.backref {
                let (ds, _, _) = encode_val(d);
                let (ms, _, _) = encode_val(m);
                f_dist[ds as usize] += 1;
                f_mlen[ms as usize] += 1;
            }
        }

        let (n_lit, l_lit) = build_huffman_lengths(&f_lit);
        let (n_dist, l_dist) = build_huffman_lengths(&f_dist);
        let (n_mlen, l_mlen) = build_huffman_lengths(&f_mlen);

        let c_lit = build_canonical_rev_codes(n_lit, &l_lit);
        let c_dist = build_canonical_rev_codes(n_dist, &l_dist);
        let c_mlen = build_canonical_rev_codes(n_mlen, &l_mlen);

        let write_table = |bw: &mut HalfwordBitWriter, n: usize, lens: &[u8; MAX_SYMS]| {
            bw.write_bits(n as u32, 5);
            for &l in lens.iter().take(n) {
                bw.write_bits(u32::from(l), 4);
            }
        };
        write_table(&mut bw, n_lit, &l_lit);
        write_table(&mut bw, n_dist, &l_dist);
        write_table(&mut bw, n_mlen, &l_mlen);

        bw.write_bits(block.len() as u32, 16);

        for tok in block {
            if let Some((d, m)) = tok.backref {
                let (ds, db, dv) = encode_val(d);
                bw.write_bits(u32::from(c_dist[ds as usize]), u32::from(l_dist[ds as usize]));
                bw.write_bits(dv, db);

                let (ms, mb, mv) = encode_val(m);
                bw.write_bits(u32::from(c_mlen[ms as usize]), u32::from(l_mlen[ms as usize]));
                bw.write_bits(mv, mb);
            }
            let (ls, lb, lv) = encode_val(tok.lit_len);
            bw.write_bits(u32::from(c_lit[ls as usize]), u32::from(l_lit[ls as usize]));
            bw.write_bits(lv, lb);
        }
    }

    let bitstream = bw.finish();
    let mut out = Vec::with_capacity(EZ00_HEADER_LEN + bitstream.len() + literals.len());
    out.extend_from_slice(&MAGIC_EZ00);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(bitstream.len() as u32).to_le_bytes());
    out.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
    out.extend_from_slice(&bitstream);
    out.extend_from_slice(&literals);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_repetitive_and_incompressible() {
        let mut repetitive = Vec::new();
        for i in 0..64u8 {
            repetitive.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, i, 0xAA, 0xAA, 0xAA, 0xAA]);
        }
        let enc = encode_ez00(&repetitive).unwrap();
        assert!(detect_ez00(&enc));
        assert!(enc.len() < repetitive.len());
        let (dec, stats) = decode_ez00_with_stats(&enc, EZ00_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, repetitive);
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(stats.consumed, enc.len());
        assert!(stats.match_count > 0);

        // Single-byte and small literal-only inputs
        for sample in [vec![0x42u8], vec![1, 2, 3, 4, 5, 6, 7]] {
            let enc = encode_ez00(&sample).unwrap();
            let dec = decode_ez00(&enc, EZ00_MAX_OUTPUT).unwrap();
            assert_eq!(dec.bytes, sample);
            assert_eq!(dec.consumed, enc.len());
        }
    }

    #[test]
    fn rejects_corrupt_and_truncated() {
        assert!(decode_ez00(&[], EZ00_MAX_OUTPUT).is_err());
        assert!(decode_ez00(b"NOPE000000000000", EZ00_MAX_OUTPUT).is_err());
        let data = vec![0x5Au8; 256];
        let mut enc = encode_ez00(&data).unwrap();
        // Corrupt 2-bit stream header
        enc[16] |= 0x03;
        assert!(decode_ez00(&enc, EZ00_MAX_OUTPUT).is_err());
        // Truncate literal stream
        let enc2 = encode_ez00(&data).unwrap();
        assert!(decode_ez00(&enc2[..enc2.len() - 1], EZ00_MAX_OUTPUT).is_err());
    }

    #[test]
    fn hash2_spreads_buckets_and_roundtrips() {
        let mut buckets = std::collections::HashSet::new();
        for a in (0u8..=255).step_by(7) {
            for b in (0u8..=255).step_by(11) {
                let h = ez00_hash2(a, b);
                assert!(h < (1 << EZ00_HASH_BITS));
                buckets.insert(h);
            }
        }
        assert!(
            buckets.len() > 256,
            "expected broad hash2 bucket spread, got {} distinct buckets",
            buckets.len()
        );
        assert!(buckets.iter().any(|&h| h != 0));

        // Round-trip a varied buffer with distant repeated phrases that benefit from hashing.
        let mut payload = Vec::with_capacity(2048);
        for i in 0..128u16 {
            let tag = (i % 8) as u8;
            payload.extend_from_slice(&[
                tag,
                tag.wrapping_mul(13) ^ 0x5A,
                0xC3,
                0x3C,
                0x11,
                0x22,
                0x33,
                0x44,
                0x55,
                0x66,
                0x77,
                0x88,
                (i & 0xFF) as u8,
                0xAA,
                0xBB,
                0xCC,
            ]);
        }
        let enc = encode_ez00(&payload).unwrap();
        assert!(enc.len() < payload.len());
        let dec = decode_ez00(&enc, EZ00_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, payload);
        assert_eq!(dec.consumed, enc.len());
    }
}
