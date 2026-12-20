//! LHA / LZH (`-lh5-`, `-lh4-`, `-lh0-`) archive compression codec (`compress.lha-lh5`).
//!
//! Implements clean-room Level-0 LHA header parsing (with 8-bit header checksum and CRC-16-IBM
//! payload verification) and Haruyasu Yoshizaki's canonical-Huffman LZSS decompression (`-lh5-`
//! 8 KiB window, `-lh4-` 4 KiB window, and `-lh0-` stored).
//!
//! Verified on retail GBA ROM *Hime Kishi Monogatari - Princess Blue* (`A3HJ`, 156 `-lh5-` BMP
//! archives totaling `2.32 MiB` compressed / `5.80 MiB` uncompressed, all 156 passing CRC-16).

#![forbid(unsafe_code)]

use formatkit_codec::flag_lzss::OvershootPolicy;
use formatkit_codec::lh5::{decode_lh5, Lh5Config, Lh5Prehistory};
use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Maximum uncompressed output accepted by [`decode_lha_lh5`] (2 MiB).
pub const LHA_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Maximum compressed payload accepted by [`decode_lha_lh5`] (2 MiB).
pub const LHA_MAX_COMP: usize = 2 * 1024 * 1024;

/// Minimum Level-0 LHA header total length (`2` prefix bytes + `21` header bytes).
pub const LHA_MIN_HEADER_LEN: usize = 23;

/// 5-byte method identifier for `-lh5-` (8 KiB canonical-Huffman LZSS).
pub const MAGIC_LH5: [u8; 5] = *b"-lh5-";

/// 5-byte method identifier for `-lh4-` (4 KiB canonical-Huffman LZSS).
pub const MAGIC_LH4: [u8; 5] = *b"-lh4-";

/// 5-byte method identifier for `-lh0-` (stored uncompressed).
pub const MAGIC_LH0: [u8; 5] = *b"-lh0-";

const NC: usize = 510; // 256 literals + 254 match lengths (3..=256)
const NT: usize = 19; // code-length tree alphabet size
const TBIT: usize = 5;
const CBIT: usize = 9;
const PBIT: usize = 4;
const THRESHOLD: usize = 3;

/// Supported LHA compression methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LhaMethod {
    /// `-lh0-`: Stored uncompressed.
    Lh0,
    /// `-lh4-`: Canonical-Huffman LZSS with 4 KiB window (`DICBIT = 12`).
    Lh4,
    /// `-lh5-`: Canonical-Huffman LZSS with 8 KiB window (`DICBIT = 13`).
    Lh5,
}

impl LhaMethod {
    /// 5-byte ASCII method tag.
    #[must_use]
    pub const fn magic(self) -> &'static [u8; 5] {
        match self {
            Self::Lh0 => &MAGIC_LH0,
            Self::Lh4 => &MAGIC_LH4,
            Self::Lh5 => &MAGIC_LH5,
        }
    }

    const fn np(self) -> usize {
        match self {
            Self::Lh0 => 0,
            Self::Lh4 => 13,
            Self::Lh5 => 14,
        }
    }
}

/// Parsed Level-0 LHA archive member header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LhaHeader {
    /// Compression method (`-lh0-`, `-lh4-`, or `-lh5-`).
    pub method: LhaMethod,
    /// Compressed payload length in bytes.
    pub comp_size: usize,
    /// Uncompressed output length in bytes.
    pub orig_size: usize,
    /// Expected CRC-16-IBM (poly `0xA001`) of the uncompressed payload.
    pub crc16: u16,
    /// Embedded member filename (ASCII/Shift-JIS bytes as stored).
    pub filename: Vec<u8>,
    /// Byte offset where the compressed payload starts (`2 + header_size`).
    pub data_offset: usize,
    /// Total consumed archive member size (`data_offset + comp_size`).
    pub total_size: usize,
}

/// Decode-time statistics for an LHA archive member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LhaStats {
    /// Parsed archive header.
    pub header: LhaHeader,
    /// Exact compressed bytes consumed (header + payload).
    pub consumed: usize,
    /// Exact uncompressed output bytes emitted.
    pub output_len: usize,
}

/// Compute CRC-16-IBM / ARC (reflected polynomial `0xA001`, init `0x0000`) used by LHA.
#[must_use]
pub fn lha_crc16(data: &[u8]) -> u16 {
    formatkit_core::checksum::Crc16Params::ARC.compute(data)
}

/// Parse and strictly validate a Level-0 LHA (`-lh5-` / `-lh4-` / `-lh0-`) header at `input[0]`.
pub fn parse_lha_header(input: &[u8]) -> Result<LhaHeader> {
    if input.len() < LHA_MIN_HEADER_LEN {
        return Err(Error::Truncated { offset: 0, needed: LHA_MIN_HEADER_LEN, available: input.len() });
    }
    let hdr_size = usize::from(input[0]);
    let hdr_sum = input[1];
    if hdr_size < 21 || 2 + hdr_size > input.len() {
        return Err(Error::Malformed("lha_hdr_size: invalid Level-0 LHA header size".into()));
    }
    let hdr = &input[2..2 + hdr_size];
    let calc_sum = hdr.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    if calc_sum != hdr_sum {
        return Err(Error::Malformed("lha_hdr_checksum: LHA header checksum mismatch".into()));
    }

    let method = match &hdr[0..5] {
        b"-lh5-" => LhaMethod::Lh5,
        b"-lh4-" => LhaMethod::Lh4,
        b"-lh0-" => LhaMethod::Lh0,
        _ => return Err(Error::Malformed("lha_method: unsupported LHA method".into())),
    };

    let comp_size_raw = u32::from_le_bytes([hdr[5], hdr[6], hdr[7], hdr[8]]) as usize;
    let orig_size = u32::from_le_bytes([hdr[9], hdr[10], hdr[11], hdr[12]]) as usize;
    let level = hdr[18];
    if level != 0 && level != 1 {
        return Err(Error::Malformed(
            "lha_level: only Level-0 and Level-1 LHA headers are supported".into(),
        ));
    }
    let name_len = usize::from(hdr[19]);
    let min_tail = if level == 1 { 5 } else { 2 };
    if 20 + name_len + min_tail > hdr_size {
        return Err(Error::Malformed("lha_name_len: filename exceeds LHA header size".into()));
    }
    let filename = hdr[20..20 + name_len].to_vec();
    let crc16 = u16::from_le_bytes([hdr[20 + name_len], hdr[20 + name_len + 1]]);

    let mut data_offset = 2 + hdr_size;
    let mut ext_total = 0usize;
    if level == 1 {
        let mut next_ext = u16::from_le_bytes([hdr[hdr_size - 2], hdr[hdr_size - 1]]) as usize;
        while next_ext > 0 {
            if next_ext < 2 || data_offset + next_ext > input.len() {
                return Err(Error::Malformed(
                    "lha_ext_hdr: truncated Level-1 extended header".into(),
                ));
            }
            let next_sz =
                u16::from_le_bytes([input[data_offset + next_ext - 2], input[data_offset + next_ext - 1]])
                    as usize;
            data_offset += next_ext;
            ext_total += next_ext;
            next_ext = next_sz;
        }
    }
    let comp_size = comp_size_raw
        .checked_sub(ext_total)
        .ok_or_else(|| Error::Malformed("lha_ext_size: extended headers exceed comp_size".into()))?;

    if orig_size == 0 || orig_size > LHA_MAX_OUTPUT {
        return Err(Error::Malformed("lha_orig_size: uncompressed size out of bounds".into()));
    }
    if comp_size == 0 || comp_size > LHA_MAX_COMP {
        return Err(Error::Malformed("lha_comp_size: compressed size out of bounds".into()));
    }
    if method == LhaMethod::Lh0 && comp_size != orig_size {
        return Err(Error::Malformed("lha_lh0_size: -lh0- comp_size != orig_size".into()));
    }
    let total_size = data_offset
        .checked_add(comp_size)
        .ok_or_else(|| Error::Malformed("lha_overflow: LHA total size overflow".into()))?;
    if total_size > input.len() {
        return Err(Error::Truncated { offset: 0, needed: total_size, available: input.len() });
    }

    Ok(LhaHeader {
        method,
        comp_size,
        orig_size,
        crc16,
        filename,
        data_offset,
        total_size,
    })
}

/// Fast header-level detector for Level-0 LHA (`-lh5-` / `-lh4-` / `-lh0-`) archive members.
#[must_use]
pub fn detect_lha(input: &[u8]) -> bool {
    parse_lha_header(input).is_ok()
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bits_in: u8,
    bits_consumed: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bits_in: 0,
            bits_consumed: 0,
        }
    }

    fn ensure(&mut self, n: u8) {
        while self.bits_in < n {
            let b = if self.pos < self.data.len() {
                let v = self.data[self.pos];
                self.pos += 1;
                v
            } else {
                0
            };
            self.bit_buf = (self.bit_buf << 8) | u32::from(b);
            self.bits_in += 8;
        }
    }

    fn peek(&mut self, n: u8) -> u32 {
        if n == 0 {
            return 0;
        }
        self.ensure(n);
        (self.bit_buf >> (self.bits_in - n)) & ((1u32 << n) - 1)
    }

    fn drop_bits(&mut self, n: u8) {
        self.ensure(n);
        self.bits_in -= n;
        self.bits_consumed += usize::from(n);
    }

    fn get_bits(&mut self, n: u8) -> u32 {
        let v = self.peek(n);
        self.drop_bits(n);
        v
    }

    fn bytes_consumed(&self) -> usize {
        self.bits_consumed.div_ceil(8)
    }

    fn overread(&self) -> bool {
        self.bits_consumed > self.data.len().saturating_mul(8)
    }
}

/// Canonical Huffman table with O(1) lookup for codes up to `table_bits` and binary tree fallback.
struct HuffTable {
    table_bits: u8,
    table: Vec<u16>,
    left: Vec<u16>,
    right: Vec<u16>,
    bit_len: Vec<u8>,
}

impl HuffTable {
    fn build(nchar: usize, bit_len: &[u8], table_bits: u8) -> Result<Self> {
        let mut count = [0u32; 17];
        for &bl in &bit_len[..nchar] {
            if bl > 16 {
                return Err(Error::Malformed("lha_huff_len: code length > 16".into()));
            }
            count[usize::from(bl)] += 1;
        }

        let mut start = [0u32; 18];
        start[1] = 0;
        for i in 1..=16 {
            start[i + 1] = start[i] + (count[i] << (16 - i));
        }
        if start[17] != 0x1_0000 {
            return Err(Error::Malformed("lha_huff_kraft: incomplete canonical Huffman table".into()));
        }

        let jutbits = 16 - u32::from(table_bits);
        let mut weight = [0u32; 17];
        for i in 1..=usize::from(table_bits) {
            start[i] >>= jutbits;
            weight[i] = 1u32 << (usize::from(table_bits) - i);
        }
        for (i, slot) in weight
            .iter_mut()
            .enumerate()
            .skip(usize::from(table_bits) + 1)
        {
            *slot = 1u32 << (16 - i);
        }

        let table_size = 1usize << table_bits;
        let mut table = vec![0u16; table_size];
        let mut left = vec![0u16; 2 * nchar + 1];
        let mut right = vec![0u16; 2 * nchar + 1];
        let mut avail = nchar as u16;
        let mask = 1u32 << (15 - u32::from(table_bits));

        for (ch, &len_u8) in bit_len[..nchar].iter().enumerate() {
            let len = usize::from(len_u8);
            if len == 0 {
                continue;
            }
            let code = start[len];
            let next_code = code + weight[len];
            if len <= usize::from(table_bits) {
                if next_code as usize > table_size {
                    return Err(Error::Malformed("lha_huff_table: Huffman table overflow".into()));
                }
                for slot in &mut table[code as usize..next_code as usize] {
                    *slot = ch as u16;
                }
            } else {
                let mut k = code;
                let idx = (k >> jutbits) as usize;
                let mut cur_slot_is_table = true;
                let mut cur_node = 0usize;
                let mut cur_is_left = true;
                let mut i = len - usize::from(table_bits);
                while i != 0 {
                    let node_val = if cur_slot_is_table {
                        table[idx]
                    } else if cur_is_left {
                        left[cur_node]
                    } else {
                        right[cur_node]
                    };
                    let next_node = if node_val == 0 {
                        let a = avail;
                        if usize::from(a) >= left.len() {
                            return Err(Error::Malformed("lha_huff_tree: tree node overflow".into()));
                        }
                        avail += 1;
                        left[usize::from(a)] = 0;
                        right[usize::from(a)] = 0;
                        if cur_slot_is_table {
                            table[idx] = a;
                        } else if cur_is_left {
                            left[cur_node] = a;
                        } else {
                            right[cur_node] = a;
                        }
                        a
                    } else {
                        node_val
                    };
                    cur_slot_is_table = false;
                    cur_node = usize::from(next_node);
                    cur_is_left = (k & mask) == 0;
                    k <<= 1;
                    i -= 1;
                }
                if cur_is_left {
                    left[cur_node] = ch as u16;
                } else {
                    right[cur_node] = ch as u16;
                }
            }
            start[len] = next_code;
        }

        Ok(Self {
            table_bits,
            table,
            left,
            right,
            bit_len: bit_len[..nchar].to_vec(),
        })
    }

    fn single(sym: u16, table_bits: u8) -> Self {
        Self {
            table_bits,
            table: vec![sym; 1usize << table_bits],
            left: Vec::new(),
            right: Vec::new(),
            bit_len: vec![0; usize::from(sym) + 1],
        }
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Result<usize> {
        let mut sym = usize::from(self.table[br.peek(self.table_bits) as usize]);
        let nchar = self.bit_len.len();
        if sym < nchar {
            let bl = self.bit_len[sym];
            br.drop_bits(bl);
            return Ok(sym);
        }
        let mut mask = 1u32 << (15 - u32::from(self.table_bits));
        let peek16 = br.peek(16);
        while sym >= nchar {
            if sym >= self.left.len() {
                return Err(Error::Malformed("lha_huff_walk: Huffman tree walk out of bounds".into()));
            }
            sym = if (peek16 & mask) != 0 {
                usize::from(self.right[sym])
            } else {
                usize::from(self.left[sym])
            };
            mask >>= 1;
            if mask == 0 && sym >= nchar {
                return Err(Error::Malformed("lha_huff_depth: Huffman code exceeds 16 bits".into()));
            }
        }
        br.drop_bits(self.bit_len[sym]);
        Ok(sym)
    }
}

fn read_pt_len(br: &mut BitReader<'_>, nn: usize, nbit: u8, i_special: isize) -> Result<HuffTable> {
    let n = br.get_bits(nbit) as usize;
    if n == 0 {
        let c = br.get_bits(nbit) as u16;
        if usize::from(c) >= nn {
            return Err(Error::Malformed("lha_pt_single: single symbol out of range".into()));
        }
        return Ok(HuffTable::single(c, 8));
    }
    if n > nn {
        return Err(Error::Malformed("lha_pt_count: pt_len count exceeds alphabet".into()));
    }
    let mut pt_len = vec![0u8; nn];
    let mut i = 0usize;
    while i < n {
        let mut c = br.peek(3) as u8;
        if c == 7 {
            let mut mask = 1u32 << 12;
            let p16 = br.peek(16);
            while (p16 & mask) != 0 {
                mask >>= 1;
                c = c.saturating_add(1);
                if c > 16 {
                    return Err(Error::Malformed("lha_pt_unary: unary code length > 16".into()));
                }
            }
            br.drop_bits(c - 3);
        } else {
            br.drop_bits(3);
        }
        pt_len[i] = c;
        i += 1;
        if i as isize == i_special {
            let skip = br.get_bits(2) as usize;
            for _ in 0..skip {
                if i >= nn {
                    return Err(Error::Malformed("lha_pt_special: special zero run overflow".into()));
                }
                pt_len[i] = 0;
                i += 1;
            }
        }
    }
    HuffTable::build(nn, &pt_len, 8)
}

fn read_c_len(br: &mut BitReader<'_>, pt_table: &HuffTable) -> Result<HuffTable> {
    let n = br.get_bits(CBIT as u8) as usize;
    if n == 0 {
        let c = br.get_bits(CBIT as u8) as u16;
        if usize::from(c) >= NC {
            return Err(Error::Malformed("lha_c_single: single char symbol out of range".into()));
        }
        return Ok(HuffTable::single(c, 12));
    }
    if n > NC {
        return Err(Error::Malformed("lha_c_count: c_len count exceeds NC".into()));
    }
    let mut c_len = vec![0u8; NC];
    let mut i = 0usize;
    while i < n {
        let sym = pt_table.decode(br)?;
        if sym <= 2 {
            let count = match sym {
                0 => 1,
                1 => br.get_bits(4) as usize + 3,
                _ => br.get_bits(CBIT as u8) as usize + 20,
            };
            for _ in 0..count {
                if i >= n {
                    break;
                }
                c_len[i] = 0;
                i += 1;
            }
        } else {
            c_len[i] = (sym - 2) as u8;
            i += 1;
        }
    }
    HuffTable::build(NC, &c_len, 12)
}

fn decode_lh_payload_with_consumed(
    payload: &[u8],
    orig_size: usize,
    np: usize,
) -> Result<DecodeOutcome> {
    let mut br = BitReader::new(payload);
    let mut out = Vec::with_capacity(orig_size);
    let mut blocksize: usize = 0;
    let mut c_table = HuffTable::single(0, 12);
    let mut p_table = HuffTable::single(0, 8);

    while out.len() < orig_size {
        if blocksize == 0 {
            blocksize = br.get_bits(16) as usize;
            if blocksize == 0 {
                return Err(Error::Malformed("lha_blocksize: zero blocksize in LHA stream".into()));
            }
            let t_table = read_pt_len(&mut br, NT, TBIT as u8, 3)?;
            c_table = read_c_len(&mut br, &t_table)?;
            p_table = read_pt_len(&mut br, np, PBIT as u8, -1)?;
        }
        blocksize -= 1;

        let sym = c_table.decode(&mut br)?;
        if sym < 256 {
            out.push(sym as u8);
        } else {
            let length = sym - 256 + THRESHOLD;
            let p_sym = p_table.decode(&mut br)?;
            let offset_minus_1 = if p_sym <= 1 {
                p_sym
            } else {
                let extra_bits = (p_sym - 1) as u8;
                (1usize << extra_bits) + (br.get_bits(extra_bits) as usize)
            };
            let distance = offset_minus_1 + 1;
            if out.len() + length > orig_size {
                return Err(Error::Malformed("lha_match_overflow: match exceeds orig_size".into()));
            }
            for _ in 0..length {
                let b = if distance <= out.len() {
                    out[out.len() - distance]
                } else {
                    // LHA dictionary is pre-initialized with spaces (0x20)
                    0x20
                };
                out.push(b);
            }
        }
        if br.overread() {
            return Err(Error::Truncated {
                offset: payload.len(),
                needed: br.bytes_consumed(),
                available: payload.len(),
            });
        }
    }

    let consumed = br.bytes_consumed().min(payload.len());
    Ok(DecodeOutcome { bytes: out, consumed })
}

fn decode_lh_payload(payload: &[u8], orig_size: usize, np: usize) -> Result<Vec<u8>> {
    decode_lh_payload_with_consumed(payload, orig_size, np).map(|o| o.bytes)
}

/// Decode a raw `-lh5-` (8 KiB canonical-Huffman LZSS) payload without a Level-0 LHA header,
/// returning both the uncompressed bytes and the exact compressed byte count consumed.
pub fn decode_lh5_raw_with_consumed(
    payload: &[u8],
    orig_size: usize,
    max_output: usize,
) -> Result<DecodeOutcome> {
    if orig_size == 0 || orig_size > max_output {
        return Err(Error::ResourceLimit {
            resource: "lha_max_output",
            requested: orig_size as u64,
            limit: max_output as u64,
        });
    }
    let config = Lh5Config::new(max_output)
        .with_prehistory(Lh5Prehistory::SpaceFill)
        .with_overshoot(OvershootPolicy::Reject);
    let decoded = decode_lh5(payload, orig_size, &config)?;
    Ok(DecodeOutcome {
        bytes: decoded.bytes,
        consumed: decoded.consumed,
    })
}

/// Decode a raw `-lh5-` (8 KiB canonical-Huffman LZSS) payload without a Level-0 LHA header.
///
/// Used by studio containers (such as MIT / Rocket Company `P3`/`P4` graphics blocks and
/// `comm-010` indexed text archives) that frame raw `-lh5-` streams with their own
/// uncompressed-size header.
pub fn decode_lh5_raw(payload: &[u8], orig_size: usize, max_output: usize) -> Result<Vec<u8>> {
    decode_lh5_raw_with_consumed(payload, orig_size, max_output).map(|o| o.bytes)
}

/// Decode a `u32` little-endian size-prefixed raw `-lh5-` stream (used by `gbakit compress`).
pub fn decode_lh5_raw_framed(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    let orig_size = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let outcome = decode_lh5_raw_with_consumed(&input[4..], orig_size, max_output)?;
    Ok(DecodeOutcome {
        bytes: outcome.bytes,
        consumed: 4 + outcome.consumed,
    })
}

/// Decode a Level-0 LHA (`-lh5-` / `-lh4-` / `-lh0-`) archive member, verifying header checksum
/// and CRC-16-IBM.
pub fn decode_lha_with_stats(input: &[u8], max_output: usize) -> Result<(DecodeOutcome, LhaStats)> {
    let hdr = parse_lha_header(input)?;
    if hdr.orig_size > max_output {
        return Err(Error::ResourceLimit { resource: "lha_max_output", requested: (hdr.orig_size) as u64, limit: (max_output) as u64 });
    }
    let payload = &input[hdr.data_offset..hdr.total_size];
    let bytes = match hdr.method {
        LhaMethod::Lh0 => payload.to_vec(),
        LhaMethod::Lh4 => decode_lh_payload(payload, hdr.orig_size, hdr.method.np())?,
        LhaMethod::Lh5 => decode_lh5_raw(payload, hdr.orig_size, max_output)?,
    };
    let actual_crc = lha_crc16(&bytes);
    if actual_crc != hdr.crc16 {
        return Err(Error::Malformed("lha_crc16: LHA payload CRC-16 mismatch".into()));
    }
    let consumed = hdr.total_size;
    let output_len = bytes.len();
    let stats = LhaStats {
        header: hdr,
        consumed,
        output_len,
    };
    Ok((DecodeOutcome { bytes, consumed }, stats))
}

/// Decode a Level-0 LHA (`-lh5-` / `-lh4-` / `-lh0-`) archive member.
pub fn decode_lha(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_lha_with_stats(input, max_output)?;
    Ok(outcome)
}

fn build_lha_member(method: LhaMethod, filename: &[u8], orig_size: usize, crc16: u16, payload: &[u8]) -> Result<Vec<u8>> {
    if filename.len() > 200 {
        return Err(Error::Malformed("lha_filename_len: filename too long for Level-0 header".into()));
    }
    let mut hdr = Vec::with_capacity(22 + filename.len());
    hdr.extend_from_slice(method.magic());
    hdr.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    hdr.extend_from_slice(&(orig_size as u32).to_le_bytes());
    hdr.extend_from_slice(&0u32.to_le_bytes()); // DOS timestamp
    hdr.push(0x20); // MS-DOS attribute
    hdr.push(0x00); // Level 0
    hdr.push(filename.len() as u8);
    hdr.extend_from_slice(filename);
    hdr.extend_from_slice(&crc16.to_le_bytes());

    let hdr_sum = hdr.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    let mut out = Vec::with_capacity(2 + hdr.len() + payload.len());
    out.push(hdr.len() as u8);
    out.push(hdr_sum);
    out.extend_from_slice(&hdr);
    out.extend_from_slice(payload);
    Ok(out)
}

/// Encode raw bytes into a headerless `-lh5-` payload (fixed 8-bit literal Huffman blocks).
pub fn encode_lh5_raw(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > LHA_MAX_OUTPUT {
        return Err(Error::Malformed("lha_encode_len: input must be 1..=LHA_MAX_OUTPUT".into()));
    }

    let mut payload = Vec::with_capacity(data.len() + 32);
    let mut cur_byte: u8 = 0;
    let mut bits: u8 = 0;
    let mut push_bits = |val: u32, n: u8, buf: &mut Vec<u8>| {
        for i in (0..n).rev() {
            cur_byte = (cur_byte << 1) | (((val >> i) & 1) as u8);
            bits += 1;
            if bits == 8 {
                buf.push(cur_byte);
                cur_byte = 0;
                bits = 0;
            }
        }
    };

    for chunk in data.chunks(32_768) {
        push_bits(chunk.len() as u32, 16, &mut payload);
        push_bits(0, TBIT as u8, &mut payload);
        push_bits(10, TBIT as u8, &mut payload);
        push_bits(256, CBIT as u8, &mut payload);
        push_bits(0, PBIT as u8, &mut payload);
        push_bits(0, PBIT as u8, &mut payload);
        for &b in chunk {
            push_bits(u32::from(b), 8, &mut payload);
        }
    }
    if bits > 0 {
        payload.push(cur_byte << (8 - bits));
    }
    Ok(payload)
}

/// Encode raw bytes into a `u32` little-endian size-prefixed raw `-lh5-` stream (used by `gbakit compress`).
pub fn encode_lh5_raw_framed(data: &[u8]) -> Result<Vec<u8>> {
    let payload = encode_lh5_raw(data)?;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Encode raw bytes into a valid Level-0 `-lh5-` LHA archive member (fixed 8-bit literal Huffman
/// block with CRC-16-IBM and valid header checksum).
pub fn encode_lha_lh5(data: &[u8]) -> Result<Vec<u8>> {
    let payload = encode_lh5_raw(data)?;
    let crc = lha_crc16(data);
    build_lha_member(LhaMethod::Lh5, b"data.bin", data.len(), crc, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_lha_lh5() {
        let mut sample = Vec::new();
        for i in 0..64u8 {
            sample.extend_from_slice(&[i, i ^ 0x55, 0xAA, 0x00, 0xFF, i.wrapping_mul(7)]);
        }
        let encoded = encode_lha_lh5(&sample).expect("encode_lha_lh5");
        assert!(detect_lha(&encoded));
        let (decoded, stats) = decode_lha_with_stats(&encoded, LHA_MAX_OUTPUT).expect("decode_lha");
        assert_eq!(decoded.bytes, sample);
        assert_eq!(decoded.consumed, encoded.len());
        assert_eq!(stats.header.method, LhaMethod::Lh5);
        assert_eq!(stats.header.filename, b"data.bin");
    }

    #[test]
    fn rejects_corrupted_checksum_and_crc() {
        let sample = b"LHA_CRC_TEST_PAYLOAD_1234567890".to_vec();
        let mut encoded = encode_lha_lh5(&sample).expect("encode");

        // Corrupt header checksum
        let mut bad_hdr = encoded.clone();
        bad_hdr[1] ^= 0x01;
        assert!(!detect_lha(&bad_hdr));
        assert!(decode_lha(&bad_hdr, 1024).is_err());

        // Corrupt payload byte -> CRC-16 mismatch
        let last = encoded.len() - 1;
        encoded[last] ^= 0xFF;
        assert!(decode_lha(&encoded, 1024).is_err());
    }
}
