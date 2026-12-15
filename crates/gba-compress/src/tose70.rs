//! TOSE `0x70` hybrid LZSS + Canonical Huffman + Post-Filter compression codec (`compress.tose-70`).
//!
//! Used across GBA titles developed by TOSE, including:
//! - *Final Fantasy I & II: Dawn of Souls* (`BFFE`)
//! - *Final Fantasy IV Advance* (`BZ4E`), *Final Fantasy V Advance* (`BZ5E`)
//! - *Dragon Quest Monsters: Caravan Heart* (`A9HJ`)
//! - *Slime Morimori Dragon Quest* (`A9KJ`)
//! - *Harvest Moon: Friends of Mineral Town* (`A4NE`), *More Friends of Mineral Town* (`BFGE`)
//! - *Kawa no Nushi Tsuri 5* (`AN5J`, v2 counts-first Huffman + repeat-distance LZ2/LZ3)
//!
//! ## Container Format
//! - **4-byte LE header**:
//!   - Byte 0: `0x70` magic tag
//!   - Bytes 1..4: `u24` LE uncompressed output length
//! - **32-bit LE word, MSB-first bitstream** starting at byte 4:
//!   - First 8 bits: `flags`
//!     - `lz_mode = flags & 7` (`0..=4`):
//!       - `0`: 2-entry distance table, 2-bit command (`0..1`=match, `2`=literal run, `3`=RLE byte run)
//!       - `1`: 4-entry distance table, 1-bit flag (`0`=literal, `1`=match)
//!       - `2`: 7-entry distance table, 1-bit flag (`0`=literal, `1`=match or extended/repeat run)
//!       - `3`: 3-entry halfword distance table, 1-bit flag (`0`=2 literals, `1`=halfword match or extended/repeat)
//!       - `4`: literal-only (no LZ backreferences)
//!     - `lit_mode = (flags >> 3) & 3` (`0..=2`):
//!       - `0`: raw 8-bit literals
//!       - `1`: 4-bit canonical Huffman (2 nibbles per byte, high nibble first)
//!       - `2`: 8-bit canonical Huffman
//!     - `filt_mode = (flags >> 5) & 7` (`0..=4`):
//!       - `0`: no post-filter
//!       - `1`: 4-bit nibble cumulative delta (per halfword)
//!       - `2`: 8-bit byte cumulative delta
//!       - `3`: 16-bit LE halfword cumulative delta
//!       - `4`: split low/high 8-bit cumulative delta per halfword

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use crate::DecodeOutcome;

/// Header tag byte for TOSE `0x70` compressed streams.
pub const TOSE70_TAG: u8 = 0x70;
/// Header length in bytes (`1` tag + `3` u24 LE uncompressed length).
pub const TOSE70_HEADER_LEN: usize = 4;
/// Default safety ceiling for decompressed TOSE `0x70` output (`512 KiB`).
pub const TOSE70_MAX_OUTPUT: usize = 512 * 1024;

/// TOSE `0x70` format variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tose70Variant {
    /// Standard v1 (`BFFE`, `BZ4E`, `BZ5E`, `A9HJ`, `A9KJ`, `A4NE`, `BFGE`):
    /// interleaved `(count, symbols...)` canonical Huffman table and Elias-style extended runs in LZ2/LZ3.
    V1,
    /// Variant v2 (`AN5J`):
    /// all `2 * sym_bits` canonical Huffman length counts first, then all symbols;
    /// LZ2/LZ3 escape code (`7`/`3`) reads a 4-bit repeat count reusing the previous distance or literal mode.
    V2,
}

/// Decode-time statistics for structural validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tose70Stats {
    pub variant: Tose70Variant,
    pub flags: u8,
    pub decoded_len: usize,
    pub consumed: usize,
    pub literals: usize,
    pub matches: usize,
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: i32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            buf: 0,
            bits: 0,
        }
    }

    fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        debug_assert!(n <= 16);
        let shift = 32 - n;
        let top = self.buf >> shift;
        self.bits -= n as i32;
        if self.bits >= 0 {
            self.buf = self.buf.wrapping_shl(n);
            return Ok(top);
        }
        if self.pos + 4 > self.data.len() {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 4,
                available: self.data.len().saturating_sub(self.pos),
            });
        }
        let word = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        let need = (-self.bits) as u32;
        self.bits += 32;
        let extra = if self.bits >= 32 {
            0
        } else {
            word >> (self.bits as u32)
        };
        self.buf = if need >= 32 {
            0
        } else {
            word.wrapping_shl(need)
        };
        Ok(top | extra)
    }

    fn read_bit(&mut self) -> Result<u32> {
        self.bits -= 1;
        if self.bits < 0 {
            if self.pos + 4 > self.data.len() {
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
            self.pos += 4;
            self.bits += 32;
        }
        let bit = self.buf >> 31;
        self.buf = self.buf.wrapping_shl(1);
        Ok(bit)
    }
}

struct HuffTree {
    nodes: Vec<[i32; 2]>,
}

impl HuffTree {
    fn build(br: &mut BitReader<'_>, sym_bits: u32, variant: Tose70Variant) -> Result<Self> {
        let max_nodes = 1usize << (sym_bits + 2);
        let max_syms = 1usize << sym_bits;
        let num_lens = (sym_bits * 2) as usize;
        let mut nodes = vec![[-1i32, -1i32]; max_nodes];
        let mut next_node = 1usize;

        match variant {
            Tose70Variant::V1 => {
                let mut code = 0u32;
                let mut total_syms = 0usize;
                for length in 1..=num_lens {
                    code = code.wrapping_shl(1);
                    let count = br.read_bits(sym_bits)? as usize;
                    total_syms += count;
                    if total_syms > max_syms {
                        return Err(Error::InvalidField {
                            what: "tose70_huff_v1_count",
                            value: total_syms as u64,
                        });
                    }
                    for _ in 0..count {
                        let mut cur = 0usize;
                        for bpos in (1..length).rev() {
                            let bit = ((code >> bpos) & 1) as usize;
                            let nxt = nodes[cur][bit];
                            if nxt < 0 {
                                if next_node >= max_nodes {
                                    return Err(Error::InvalidField {
                                        what: "tose70_huff_v1_overflow",
                                        value: next_node as u64,
                                    });
                                }
                                nodes[cur][bit] = next_node as i32;
                                cur = next_node;
                                next_node += 1;
                            } else {
                                cur = nxt as usize;
                            }
                        }
                        let sym = br.read_bits(sym_bits)? as i32;
                        nodes[cur][(code & 1) as usize] = !sym;
                        code = code.wrapping_add(1);
                    }
                }
                if total_syms == 0 {
                    return Err(Error::InvalidField {
                        what: "tose70_huff_v1_empty",
                        value: 0,
                    });
                }
            }
            Tose70Variant::V2 => {
                let mut counts = Vec::with_capacity(num_lens);
                let mut total_syms = 0usize;
                for _ in 0..num_lens {
                    let c = br.read_bits(sym_bits)? as usize;
                    total_syms += c;
                    counts.push(c);
                }
                if total_syms == 0 || total_syms > max_syms {
                    return Err(Error::InvalidField {
                        what: "tose70_huff_v2_count",
                        value: total_syms as u64,
                    });
                }
                let mut code = 0u32;
                for (len_idx, &count) in counts.iter().enumerate() {
                    let length = len_idx + 1;
                    code = code.wrapping_shl(1);
                    for _ in 0..count {
                        let mut cur = 0usize;
                        for bpos in (1..length).rev() {
                            let bit = ((code >> bpos) & 1) as usize;
                            let nxt = nodes[cur][bit];
                            if nxt < 0 {
                                if next_node >= max_nodes {
                                    return Err(Error::InvalidField {
                                        what: "tose70_huff_v2_overflow",
                                        value: next_node as u64,
                                    });
                                }
                                nodes[cur][bit] = next_node as i32;
                                cur = next_node;
                                next_node += 1;
                            } else {
                                cur = nxt as usize;
                            }
                        }
                        let sym = br.read_bits(sym_bits)? as i32;
                        nodes[cur][(code & 1) as usize] = !sym;
                        code = code.wrapping_add(1);
                    }
                }
            }
        }
        Ok(Self { nodes })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Result<u8> {
        let mut cur = 0usize;
        for _ in 0..32 {
            let bit = br.read_bit()? as usize;
            let nxt = self.nodes[cur][bit];
            if nxt < 0 {
                return Ok((!nxt) as u8);
            }
            let idx = nxt as usize;
            if idx >= self.nodes.len() {
                return Err(Error::InvalidField {
                    what: "tose70_huff_node_oob",
                    value: idx as u64,
                });
            }
            cur = idx;
        }
        Err(Error::InvalidField {
            what: "tose70_huff_depth",
            value: 32,
        })
    }
}

enum LitDecoder {
    Raw,
    Huff4(HuffTree),
    Huff8(HuffTree),
}

impl LitDecoder {
    fn read(&self, br: &mut BitReader<'_>) -> Result<u8> {
        match self {
            Self::Raw => Ok(br.read_bits(8)? as u8),
            Self::Huff4(t) => {
                let hi = t.decode(br)?;
                let lo = t.decode(br)?;
                Ok((hi << 4) | (lo & 0x0F))
            }
            Self::Huff8(t) => t.decode(br),
        }
    }
}

fn read_dist_table(br: &mut BitReader<'_>, count: usize) -> Result<Vec<(usize, u32)>> {
    let mut tbl = Vec::with_capacity(count);
    let mut base = 1usize;
    for _ in 0..count {
        let eb = br.read_bits(4)? + 1;
        tbl.push((base, eb));
        base = base.saturating_add(1usize << eb);
    }
    Ok(tbl)
}

fn copy_back(out: &mut Vec<u8>, out_len: usize, dist: usize, count: usize) -> Result<()> {
    if dist == 0 || dist > out.len() {
        return Err(Error::InvalidField {
            what: "tose70_backref_dist",
            value: dist as u64,
        });
    }
    for _ in 0..count {
        if out.len() >= out_len {
            break;
        }
        let b = out[out.len() - dist];
        out.push(b);
    }
    Ok(())
}

fn apply_post_filter(out: &mut [u8], filt_mode: u8) {
    match filt_mode {
        1 => {
            // 4-bit nibble cumulative delta per LE halfword (matches BFFE 0x08011798)
            let mut acc = 0u16;
            for chunk in out.as_chunks_mut::<2>().0 {
                let raw = u16::from_le_bytes([chunk[0], chunk[1]]);
                let n1 = ((raw >> 4) + acc) & 0x0F;
                let n0 = (raw + n1) & 0x0F;
                let n3 = ((raw >> 12) + n0) & 0x0F;
                acc = ((raw >> 8) + n3) & 0x0F;
                let val = (n1 << 4) | n0 | (n3 << 12) | (acc << 8);
                chunk.copy_from_slice(&val.to_le_bytes());
            }
        }
        2 => {
            // 8-bit byte cumulative delta (matches BFFE 0x080117c8)
            let mut acc = 0u8;
            for b in out.iter_mut() {
                acc = acc.wrapping_add(*b);
                *b = acc;
            }
        }
        3 => {
            // 16-bit LE halfword cumulative delta (matches BFFE 0x080117e4)
            let mut acc = 0u16;
            for chunk in out.as_chunks_mut::<2>().0 {
                let raw = u16::from_le_bytes([chunk[0], chunk[1]]);
                acc = acc.wrapping_add(raw);
                chunk.copy_from_slice(&acc.to_le_bytes());
            }
        }
        4 => {
            // Split lo/hi 8-bit cumulative delta per LE halfword (matches BFFE 0x080117f4)
            let mut acc_lo = 0u8;
            let mut acc_hi = 0u8;
            for chunk in out.as_chunks_mut::<2>().0 {
                acc_lo = acc_lo.wrapping_add(chunk[0]);
                acc_hi = acc_hi.wrapping_add(chunk[1]);
                chunk[0] = acc_lo;
                chunk[1] = acc_hi;
            }
        }
        _ => {}
    }
}

/// Decompress a TOSE `0x70` stream with explicit variant and decode statistics.
pub fn decode_tose70_variant_with_stats(
    input: &[u8],
    variant: Tose70Variant,
    max_output: usize,
) -> Result<(DecodeOutcome, Tose70Stats)> {
    if input.len() < TOSE70_HEADER_LEN + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: TOSE70_HEADER_LEN + 4,
            available: input.len(),
        });
    }
    let hdr = u32::from_le_bytes([input[0], input[1], input[2], input[3]]);
    if (hdr & 0xFF) as u8 != TOSE70_TAG {
        return Err(Error::InvalidField {
            what: "tose70_tag",
            value: u64::from(hdr & 0xFF),
        });
    }
    let out_len = (hdr >> 8) as usize;
    if out_len == 0 || out_len > max_output {
        return Err(Error::InvalidField {
            what: "tose70_out_len",
            value: out_len as u64,
        });
    }

    let mut br = BitReader::new(input, TOSE70_HEADER_LEN);
    let flags = br.read_bits(8)? as u8;
    let lz_mode = flags & 7;
    let lit_mode = (flags >> 3) & 3;
    let filt_mode = (flags >> 5) & 7;
    if lz_mode > 4 || lit_mode > 2 || filt_mode > 4 {
        return Err(Error::InvalidField {
            what: "tose70_flags",
            value: u64::from(flags),
        });
    }

    let lit_dec = match lit_mode {
        0 => LitDecoder::Raw,
        1 => LitDecoder::Huff4(HuffTree::build(&mut br, 4, variant)?),
        2 => LitDecoder::Huff8(HuffTree::build(&mut br, 8, variant)?),
        _ => unreachable!(),
    };

    let mut out = Vec::with_capacity(out_len);
    let mut literals = 0usize;
    let mut matches = 0usize;

    match lz_mode {
        4 => {
            while out.len() < out_len {
                out.push(lit_dec.read(&mut br)?);
                literals += 1;
            }
        }
        0 => {
            let dt = read_dist_table(&mut br, 2)?;
            while out.len() < out_len {
                let cmd = br.read_bits(2)? as usize;
                if cmd < 2 {
                    let (base, eb) = dt[cmd];
                    let dist = base + br.read_bits(eb)? as usize;
                    let cnt = br.read_bits(6)? as usize + 3;
                    copy_back(&mut out, out_len, dist, cnt)?;
                    matches += 1;
                } else if cmd == 2 {
                    let cnt = br.read_bits(6)? as usize + 1;
                    for _ in 0..cnt {
                        if out.len() >= out_len {
                            break;
                        }
                        out.push(lit_dec.read(&mut br)?);
                        literals += 1;
                    }
                } else {
                    let cnt = br.read_bits(6)? as usize + 1;
                    let b = br.read_bits(8)? as u8;
                    out.push(b);
                    literals += 1;
                    for _ in 0..cnt {
                        if out.len() >= out_len {
                            break;
                        }
                        out.push(b);
                    }
                    matches += 1;
                }
            }
        }
        1 => {
            let dt = read_dist_table(&mut br, 4)?;
            while out.len() < out_len {
                if br.read_bit()? != 0 {
                    let idx = br.read_bits(2)? as usize;
                    let (base, eb) = dt[idx];
                    let dist = base + br.read_bits(eb)? as usize;
                    let cnt = br.read_bits(4)? as usize + 3;
                    copy_back(&mut out, out_len, dist, cnt)?;
                    matches += 1;
                } else {
                    out.push(lit_dec.read(&mut br)?);
                    literals += 1;
                }
            }
        }
        2 => {
            let dt = read_dist_table(&mut br, 7)?;
            let mut last_was_lit = true;
            let mut last_dist = 0usize;
            while out.len() < out_len {
                if br.read_bit()? != 0 {
                    let idx = br.read_bits(3)? as usize;
                    if idx < 7 {
                        let (base, eb) = dt[idx];
                        let dist = base + br.read_bits(eb)? as usize;
                        let cnt = br.read_bits(4)? as usize + 3;
                        copy_back(&mut out, out_len, dist, cnt)?;
                        last_was_lit = false;
                        last_dist = dist;
                        matches += 1;
                    } else if variant == Tose70Variant::V1 {
                        let mut val = 0usize;
                        for _ in 0..8 {
                            let nib = br.read_bits(4)? as usize;
                            val = (val << 4) | nib;
                            let cont = val & 1;
                            val >>= 1;
                            if cont == 0 {
                                break;
                            }
                        }
                        if br.read_bit()? != 0 {
                            let idx2 = br.read_bits(3)? as usize;
                            if idx2 >= 7 {
                                return Err(Error::InvalidField {
                                    what: "tose70_lz2_ext_idx",
                                    value: idx2 as u64,
                                });
                            }
                            let (base, eb) = dt[idx2];
                            let dist = base + br.read_bits(eb)? as usize;
                            let cnt = (val << 4) + br.read_bits(4)? as usize + 3;
                            copy_back(&mut out, out_len, dist, cnt)?;
                            matches += 1;
                        } else {
                            let cnt = val + 1;
                            for _ in 0..cnt {
                                if out.len() >= out_len {
                                    break;
                                }
                                out.push(lit_dec.read(&mut br)?);
                                literals += 1;
                            }
                        }
                    } else {
                        let cnt = br.read_bits(4)? as usize + 1;
                        if last_was_lit {
                            for _ in 0..cnt {
                                if out.len() >= out_len {
                                    break;
                                }
                                out.push(lit_dec.read(&mut br)?);
                                literals += 1;
                            }
                        } else {
                            copy_back(&mut out, out_len, last_dist, cnt)?;
                            matches += 1;
                        }
                    }
                } else {
                    out.push(lit_dec.read(&mut br)?);
                    last_was_lit = true;
                    literals += 1;
                }
            }
        }
        3 => {
            let dt = read_dist_table(&mut br, 3)?;
            let mut last_was_lit = true;
            let mut last_dist = 0usize;
            while out.len() < out_len {
                if br.read_bit()? != 0 {
                    let idx = br.read_bits(2)? as usize;
                    if idx < 3 {
                        let (base, eb) = dt[idx];
                        let dist = (base + br.read_bits(eb)? as usize) * 2;
                        let cnt = (br.read_bits(3)? as usize + 2) * 2;
                        copy_back(&mut out, out_len, dist, cnt)?;
                        last_was_lit = false;
                        last_dist = dist;
                        matches += 1;
                    } else if variant == Tose70Variant::V1 {
                        let mut val = 0usize;
                        for _ in 0..10 {
                            let t3 = br.read_bits(3)? as usize;
                            val = (val << 3) | t3;
                            let cont = val & 1;
                            val >>= 1;
                            if cont == 0 {
                                break;
                            }
                        }
                        if br.read_bit()? != 0 {
                            let idx2 = br.read_bits(2)? as usize;
                            if idx2 >= 3 {
                                return Err(Error::InvalidField {
                                    what: "tose70_lz3_ext_idx",
                                    value: idx2 as u64,
                                });
                            }
                            let (base, eb) = dt[idx2];
                            let dist = (base + br.read_bits(eb)? as usize) * 2;
                            let cnt = ((val << 3) + br.read_bits(3)? as usize + 2) * 2;
                            copy_back(&mut out, out_len, dist, cnt)?;
                            matches += 1;
                        } else {
                            let cnt = val + 1;
                            for _ in 0..cnt {
                                if out.len() >= out_len {
                                    break;
                                }
                                out.push(lit_dec.read(&mut br)?);
                                literals += 1;
                                if out.len() < out_len {
                                    out.push(lit_dec.read(&mut br)?);
                                    literals += 1;
                                }
                            }
                        }
                    } else {
                        let cnt = br.read_bits(4)? as usize + 1;
                        if last_was_lit {
                            for _ in 0..cnt {
                                if out.len() >= out_len {
                                    break;
                                }
                                out.push(lit_dec.read(&mut br)?);
                                literals += 1;
                                if out.len() < out_len {
                                    out.push(lit_dec.read(&mut br)?);
                                    literals += 1;
                                }
                            }
                        } else {
                            copy_back(&mut out, out_len, last_dist, cnt * 2)?;
                            matches += 1;
                        }
                    }
                } else {
                    out.push(lit_dec.read(&mut br)?);
                    literals += 1;
                    if out.len() < out_len {
                        out.push(lit_dec.read(&mut br)?);
                        literals += 1;
                    }
                    last_was_lit = true;
                }
            }
        }
        _ => unreachable!(),
    }

    if filt_mode != 0 {
        apply_post_filter(&mut out, filt_mode);
    }

    let consumed = br.pos;
    let stats = Tose70Stats {
        variant,
        flags,
        decoded_len: out.len(),
        consumed,
        literals,
        matches,
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed,
        },
        stats,
    ))
}

/// Decompress a TOSE `0x70` stream (tries V1 first, then V2).
pub fn decode_tose70(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if let Ok((out, _)) = decode_tose70_variant_with_stats(input, Tose70Variant::V1, max_output) {
        return Ok(out);
    }
    let (out, _) = decode_tose70_variant_with_stats(input, Tose70Variant::V2, max_output)?;
    Ok(out)
}

/// Encode uncompressed bytes into a valid TOSE `0x70` stream (LZ mode 1, raw 8-bit literals).
pub fn encode_tose70(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > 0x00FF_FFFF {
        return Err(Error::InvalidField {
            what: "tose70_encode_len",
            value: data.len() as u64,
        });
    }
    let mut out = Vec::with_capacity(TOSE70_HEADER_LEN + data.len() + 16);
    let hdr = (TOSE70_TAG as u32) | ((data.len() as u32) << 8);
    out.extend_from_slice(&hdr.to_le_bytes());

    let mut bit_buf = 0u32;
    let mut bit_cnt = 0u32;
    let push_bits = |out: &mut Vec<u8>, bit_buf: &mut u32, bit_cnt: &mut u32, val: u32, n: u32| {
        for i in (0..n).rev() {
            let b = (val >> i) & 1;
            *bit_buf = (*bit_buf << 1) | b;
            *bit_cnt += 1;
            if *bit_cnt == 32 {
                out.extend_from_slice(&bit_buf.to_le_bytes());
                *bit_buf = 0;
                *bit_cnt = 0;
            }
        }
    };

    // flags = 0x01: lz_mode = 1 (4 distance slots), lit_mode = 0 (raw 8-bit), filt_mode = 0
    push_bits(&mut out, &mut bit_buf, &mut bit_cnt, 0x01, 8);
    // 4 distance slots: eb = 4, 6, 8, 10 (stored as eb - 1 = 3, 5, 7, 9)
    // Bases: 1..16, 17..80, 81..336, 337..1360
    let slots: [(usize, u32); 4] = [(1, 4), (17, 6), (81, 8), (337, 10)];
    for &(_, eb) in &slots {
        push_bits(&mut out, &mut bit_buf, &mut bit_cnt, eb - 1, 4);
    }

    let mut i = 0usize;
    while i < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = i.min(1360);
        let max_len = (data.len() - i).min(18);
        if max_len >= 3 {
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
        if best_len >= 3 {
            let (slot_idx, base, eb) = slots
                .iter()
                .enumerate()
                .rev()
                .find(|&(_, &(b, _))| best_dist >= b)
                .map(|(idx, &(b, e))| (idx as u32, b, e))
                .unwrap();
            push_bits(&mut out, &mut bit_buf, &mut bit_cnt, 1, 1);
            push_bits(&mut out, &mut bit_buf, &mut bit_cnt, slot_idx, 2);
            push_bits(
                &mut out,
                &mut bit_buf,
                &mut bit_cnt,
                (best_dist - base) as u32,
                eb,
            );
            push_bits(
                &mut out,
                &mut bit_buf,
                &mut bit_cnt,
                (best_len - 3) as u32,
                4,
            );
            i += best_len;
        } else {
            push_bits(&mut out, &mut bit_buf, &mut bit_cnt, 0, 1);
            push_bits(&mut out, &mut bit_buf, &mut bit_cnt, u32::from(data[i]), 8);
            i += 1;
        }
    }

    if bit_cnt > 0 {
        bit_buf <<= 32 - bit_cnt;
        out.extend_from_slice(&bit_buf.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_tose70_v1() {
        let mut plain = Vec::new();
        for i in 0..512u32 {
            plain.push(((i * 7) ^ (i >> 3)) as u8);
        }
        plain.extend_from_slice(&[0x42; 128]);
        plain.extend_from_slice(b"TOSE 0x70 hybrid LZSS + Canonical Huffman test payload!");
        let enc = encode_tose70(&plain).expect("encode");
        assert_eq!(enc[0], TOSE70_TAG);
        let (dec, stats) =
            decode_tose70_variant_with_stats(&enc, Tose70Variant::V1, TOSE70_MAX_OUTPUT)
                .expect("decode");
        assert_eq!(dec.bytes, plain);
        assert_eq!(dec.consumed, enc.len());
        assert!(stats.matches > 0);
    }
}
