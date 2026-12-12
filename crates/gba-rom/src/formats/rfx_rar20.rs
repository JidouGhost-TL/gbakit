//! RFX Interactive embedded RAR 2.0 (`Unpack20`) compressed block parser, decoder,
//! symmetric writer, and 0%-FP ROM scanner (`compress.rfx-rar20`).
//!
//! Binary layout (little-endian):
//! - `+0x00`: `u32` `uncompressed_size` (`16 ..= 0x100000`)
//! - `+0x04`: `u32` `compressed_size` (`12 ..= 2 * uncompressed_size`)
//! - `+0x08`: `[u8; compressed_size]` RAR 2.0 MSB-first canonical Huffman + LZ77 bitstream
//!   (non-audio mode; first payload byte satisfies `(payload[0] & 0xC0) == 0`).

use std::collections::{BTreeSet, HashSet};


#[inline]
const fn invalid(what: &'static str) -> Error {
    Error::InvalidField { what, value: 0 }
}

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_RFX_RAR20};

/// Minimum uncompressed block size accepted.
pub const MIN_UNCOMP_SIZE: usize = 16;
/// Maximum uncompressed block size accepted (1 MiB).
pub const MAX_UNCOMP_SIZE: usize = 0x10_0000;
/// Minimum compressed payload size accepted.
pub const MIN_COMP_SIZE: usize = 12;

/// RAR 2.0 length decode base table (`LDecode[28]`).
pub const RAR20_LDECODE: [u8; 28] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112, 128,
    160, 192, 224,
];

/// RAR 2.0 length extra-bits table (`LBits[28]`).
pub const RAR20_LBITS: [u8; 28] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5,
];

/// RAR 2.0 distance decode base table (`DDecode[48]`).
const RAR20_DDECODE: [usize; 48] = [
    0, 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536,
    2048, 3072, 4096, 6144, 8192, 12288, 16384, 24576, 32768, 49152, 65536, 98304, 131072, 196608,
    262144, 327680, 393216, 458752, 524288, 589824, 655360, 720896, 786432, 851968, 917504, 983040,
];

/// RAR 2.0 distance extra-bits table (`DBits[48]`).
const RAR20_DBITS: [u32; 48] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13, 14, 14, 15, 15, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
];

/// RAR 2.0 short-distance decode base table (`SDDecode[8]`).
const RAR20_SDDECODE: [usize; 8] = [0, 4, 8, 16, 32, 64, 128, 192];

/// RAR 2.0 short-distance extra-bits table (`SDBits[8]`).
const RAR20_SDBITS: [u32; 8] = [2, 2, 3, 4, 5, 6, 6, 6];

/// 56-byte constant table gate (`LDecode[28] || LBits[28]`) embedded in RFX ROMs.
const RAR20_SIGNATURE: [u8; 56] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112, 128,
    160, 192, 224, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5,
    5,
];

/// First 8 bytes of the AGB Nintendo logo for 64 KiB multicart sub-ROM detection.
const AGB_LOGO_PREFIX: [u8; 8] = [0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21];

/// GBA Wait State 0 ROM bus base address.
const ROM_BUS_BASE: u32 = 0x0800_0000;

struct RarBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u8,
    end: usize,
}

impl<'a> RarBitReader<'a> {
    fn new(data: &'a [u8], pos: usize, end: usize) -> Self {
        Self {
            data,
            pos,
            bit: 0,
            end: end.min(data.len()),
        }
    }

    #[inline]
    fn getbits(&self) -> u16 {
        let p = self.pos;
        let b0 = if p < self.end {
            self.data[p] as u32
        } else {
            0
        };
        let b1 = if p + 1 < self.end {
            self.data[p + 1] as u32
        } else {
            0
        };
        let b2 = if p + 2 < self.end {
            self.data[p + 2] as u32
        } else {
            0
        };
        (((b0 << 16) | (b1 << 8) | b2) >> (8 - self.bit)) as u16
    }

    #[inline]
    fn addbits(&mut self, k: u32) {
        let t = self.bit as usize + k as usize;
        self.pos += t >> 3;
        self.bit = (t & 7) as u8;
    }

    #[inline]
    fn read_bits(&mut self, k: u32) -> usize {
        if k == 0 {
            return 0;
        }
        let v = (self.getbits() as usize) >> (16 - k);
        self.addbits(k);
        v
    }
}

struct RarHuffTable {
    nc: usize,
    decode_len: [u32; 16],
    decode_pos: [usize; 16],
    decode_num: Vec<u16>,
    empty: bool,
}

impl RarHuffTable {
    fn empty(nc: usize) -> Self {
        Self {
            nc,
            decode_len: [0; 16],
            decode_pos: [0; 16],
            decode_num: vec![0; nc],
            empty: true,
        }
    }

    fn build(lengths: &[u8]) -> Option<Self> {
        let nc = lengths.len();
        let mut len_count = [0usize; 16];
        let mut kraft = 0u32;
        for &l in lengths {
            let ll = (l & 0xF) as usize;
            if ll != 0 {
                len_count[ll] += 1;
                kraft += 1u32 << (15 - ll);
            }
        }
        if kraft == 0 || kraft > 32768 {
            return None;
        }

        let mut decode_len = [0u32; 16];
        let mut decode_pos = [0usize; 16];
        let mut tmp_pos = [0usize; 16];
        let mut tmp = 0u32;
        for i in 1..16 {
            tmp = 2 * (tmp + len_count[i] as u32);
            decode_len[i] = (tmp << (15 - i)).min(0xFFFF);
            decode_pos[i] = decode_pos[i - 1] + len_count[i - 1];
            tmp_pos[i] = decode_pos[i];
        }

        let mut decode_num = vec![0u16; nc];
        for (i, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let ll = (l & 0xF) as usize;
                let idx = tmp_pos[ll];
                decode_num[idx] = i as u16;
                tmp_pos[ll] = idx + 1;
            }
        }

        Some(Self {
            nc,
            decode_len,
            decode_pos,
            decode_num,
            empty: false,
        })
    }

    #[inline]
    fn decode(&self, br: &mut RarBitReader<'_>) -> Option<usize> {
        if self.empty {
            return None;
        }
        let bf = (br.getbits() & 0xFFFE) as u32;
        let mut bits = 15usize;
        for i in 1..16 {
            if bf < self.decode_len[i] {
                bits = i;
                break;
            }
        }
        br.addbits(bits as u32);
        let diff = bf.checked_sub(self.decode_len[bits - 1])?;
        let dist = self.decode_pos[bits] + ((diff >> (16 - bits)) as usize);
        if dist >= self.nc {
            return None;
        }
        Some(self.decode_num[dist] as usize)
    }
}

fn read_rar20_tables(
    br: &mut RarBitReader<'_>,
    old_table: &mut [u8; 374],
    limit_pos: usize,
) -> Option<(RarHuffTable, RarHuffTable, RarHuffTable)> {
    let bf = br.getbits();
    if (bf & 0x8000) != 0 {
        return None;
    }
    if (bf & 0x4000) == 0 {
        old_table.fill(0);
    }
    br.addbits(2);

    let mut bit_len = [0u8; 19];
    for slot in &mut bit_len {
        *slot = br.read_bits(4) as u8;
    }
    let bd = RarHuffTable::build(&bit_len)?;

    let mut table = [0u8; 374];
    let mut i = 0usize;
    while i < 374 {
        if br.pos >= limit_pos {
            return None;
        }
        let num = bd.decode(br)?;
        if num < 16 {
            table[i] = ((num as u8).wrapping_add(old_table[i])) & 0xF;
            i += 1;
        } else if num == 16 {
            if i == 0 {
                return None;
            }
            let n = br.read_bits(2) + 3;
            let prev = table[i - 1];
            for _ in 0..n {
                if i >= 374 {
                    break;
                }
                table[i] = prev;
                i += 1;
            }
        } else {
            let n = if num == 17 {
                br.read_bits(3) + 3
            } else {
                br.read_bits(7) + 11
            };
            for _ in 0..n {
                if i >= 374 {
                    break;
                }
                table[i] = 0;
                i += 1;
            }
        }
    }

    *old_table = table;
    let ld = RarHuffTable::build(&table[..298])?;
    let dd = match RarHuffTable::build(&table[298..346]) {
        Some(t) => t,
        None => {
            if table[298..346].iter().any(|&b| b != 0) {
                return None;
            }
            RarHuffTable::empty(48)
        }
    };
    let rd = match RarHuffTable::build(&table[346..374]) {
        Some(t) => t,
        None => {
            if table[346..374].iter().any(|&b| b != 0) {
                return None;
            }
            RarHuffTable::empty(28)
        }
    };
    Some((ld, dd, rd))
}

/// Decode one RFX RAR 2.0 (`Unpack20`, non-audio mode) payload.
///
/// Returns `Ok((decompressed_bytes, bytes_consumed))` only when both `out.len() == uncomp_size`
/// and `bytes_consumed == comp_size` match exactly.
pub fn decode_rar20_payload(
    payload: &[u8],
    uncomp_size: usize,
    comp_size: usize,
) -> Result<(Vec<u8>, usize)> {
    if !(MIN_UNCOMP_SIZE..=MAX_UNCOMP_SIZE).contains(&uncomp_size)
        || comp_size < MIN_COMP_SIZE
        || comp_size > uncomp_size * 2
        || payload.len() < comp_size
    {
        return Err(invalid("rfx-rar20 invalid block sizes"));
    }
    if (payload[0] & 0xC0) != 0 {
        return Err(invalid("rfx-rar20 unexpected audio or keep-table flag"));
    }

    let mut br = RarBitReader::new(payload, 0, comp_size);
    let mut old_table = [0u8; 374];
    let mut out = Vec::with_capacity(uncomp_size.min(65536));
    let mut old_dist = [0usize; 4];
    let mut old_dist_ptr = 0usize;
    let mut last_dist = 0usize;
    let mut last_len = 0usize;

    let (mut ld, mut dd, mut rd) = read_rar20_tables(&mut br, &mut old_table, comp_size + 2)
        .ok_or_else(|| invalid("rfx-rar20 failed reading initial tables"))?;

    while out.len() < uncomp_size {
        if br.pos > comp_size {
            return Err(invalid("rfx-rar20 bitstream overrun"));
        }
        let num = ld
            .decode(&mut br)
            .ok_or_else(|| invalid("rfx-rar20 invalid LD symbol"))?;
        if num < 256 {
            out.push(num as u8);
        } else if num > 269 {
            let idx = num - 270;
            let mut length =
                RAR20_LDECODE[idx] as usize + 3 + br.read_bits(RAR20_LBITS[idx] as u32);
            let dnum = dd
                .decode(&mut br)
                .ok_or_else(|| invalid("rfx-rar20 invalid DD symbol"))?;
            let dist = RAR20_DDECODE[dnum] + 1 + br.read_bits(RAR20_DBITS[dnum]);
            if dist >= 0x2000 {
                length += 1;
                if dist >= 0x4_0000 {
                    length += 1;
                }
            }
            old_dist[old_dist_ptr & 3] = dist;
            old_dist_ptr = old_dist_ptr.wrapping_add(1);
            last_dist = dist;
            last_len = length;
            copy_lz(&mut out, dist, length, uncomp_size)?;
        } else if num == 269 {
            let tables = read_rar20_tables(&mut br, &mut old_table, comp_size + 2)
                .ok_or_else(|| invalid("rfx-rar20 failed reloading tables"))?;
            ld = tables.0;
            dd = tables.1;
            rd = tables.2;
        } else if num == 256 {
            let dist = last_dist;
            let length = last_len;
            old_dist[old_dist_ptr & 3] = dist;
            old_dist_ptr = old_dist_ptr.wrapping_add(1);
            copy_lz(&mut out, dist, length, uncomp_size)?;
        } else if num < 261 {
            let dist = old_dist[old_dist_ptr.wrapping_sub(num - 256) & 3];
            let rnum = rd
                .decode(&mut br)
                .ok_or_else(|| invalid("rfx-rar20 invalid RD symbol"))?;
            let mut length =
                RAR20_LDECODE[rnum] as usize + 2 + br.read_bits(RAR20_LBITS[rnum] as u32);
            if dist >= 0x101 {
                length += 1;
                if dist >= 0x2000 {
                    length += 1;
                    if dist >= 0x4_0000 {
                        length += 1;
                    }
                }
            }
            old_dist[old_dist_ptr & 3] = dist;
            old_dist_ptr = old_dist_ptr.wrapping_add(1);
            last_dist = dist;
            last_len = length;
            copy_lz(&mut out, dist, length, uncomp_size)?;
        } else {
            let idx = num - 261;
            let dist = RAR20_SDDECODE[idx] + 1 + br.read_bits(RAR20_SDBITS[idx]);
            old_dist[old_dist_ptr & 3] = dist;
            old_dist_ptr = old_dist_ptr.wrapping_add(1);
            last_dist = dist;
            last_len = 2;
            copy_lz(&mut out, dist, 2, uncomp_size)?;
        }
    }

    if out.len() != uncomp_size {
        return Err(invalid("rfx-rar20 uncompressed size mismatch"));
    }
    let consumed = br.pos + usize::from(br.bit > 0);
    if consumed != comp_size {
        return Err(invalid("rfx-rar20 compressed byte consumption mismatch"));
    }
    Ok((out, consumed))
}

#[inline]
fn copy_lz(out: &mut Vec<u8>, dist: usize, length: usize, uncomp_size: usize) -> Result<()> {
    if dist == 0 || dist > out.len() || out.len() + length > uncomp_size {
        return Err(invalid("rfx-rar20 invalid LZ copy"));
    }
    for _ in 0..length {
        let b = out[out.len() - dist];
        out.push(b);
    }
    Ok(())
}

/// Parsed and verified RFX RAR 2.0 compressed block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RfxRar20Block {
    /// Declared uncompressed byte length.
    pub uncompressed_size: u32,
    /// Exact compressed payload byte length.
    pub compressed_size: u32,
    /// Raw RAR 2.0 bitstream payload.
    pub payload: Vec<u8>,
}

impl RfxRar20Block {
    /// Exact consumed byte length (`8 + compressed_size`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        8 + self.compressed_size as usize
    }

    /// Decompress the payload into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (out, _) = decode_rar20_payload(
            &self.payload,
            self.uncompressed_size as usize,
            self.compressed_size as usize,
        )?;
        Ok(out)
    }

    /// Serialize back to exact byte-identical block bytes (`uncomp_size || comp_size || payload`).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end());
        out.extend_from_slice(&self.uncompressed_size.to_le_bytes());
        out.extend_from_slice(&self.compressed_size.to_le_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }
}

/// Parse and fully decompress-verify an RFX RAR 2.0 block at the start of `data`.
pub fn parse(data: &[u8]) -> Result<RfxRar20Block> {
    if data.len() < 8 + MIN_COMP_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: 8 + MIN_COMP_SIZE,
            available: data.len(),
        });
    }
    let uncompressed_size = u32_at(data, 0)?;
    let compressed_size = u32_at(data, 4)?;
    let u = uncompressed_size as usize;
    let c = compressed_size as usize;
    if !(MIN_UNCOMP_SIZE..=MAX_UNCOMP_SIZE).contains(&u)
        || c < MIN_COMP_SIZE
        || c > u * 2
        || 8 + c > data.len()
    {
        return Err(invalid("rfx-rar20 header out of bounds"));
    }
    let payload = &data[8..8 + c];
    let _ = decode_rar20_payload(payload, u, c)?;
    Ok(RfxRar20Block {
        uncompressed_size,
        compressed_size,
        payload: payload.to_vec(),
    })
}

/// Scan a GBA ROM for verified RFX Interactive RAR 2.0 compressed blocks (0.00% FP).
pub fn scan_rfx_rar20(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < RAR20_SIGNATURE.len() || !contains_bytes(rom, &RAR20_SIGNATURE) {
        return Vec::new();
    }

    // Detect 64 KiB aligned multicart sub-ROM bases.
    let mut bases = vec![0usize];
    let mut pos = 4usize;
    while pos + AGB_LOGO_PREFIX.len() <= n {
        let Some(rel) = find_bytes(&rom[pos..], &AGB_LOGO_PREFIX) else {
            break;
        };
        let i = pos + rel;
        if i >= 4 && i - 4 > 0 && ((i - 4) & 0xFFFF) == 0 {
            bases.push(i - 4);
        }
        pos = i + 4;
    }

    // Collect unique 32-bit ROM pointers.
    let mut ptrs = BTreeSet::new();
    let max_ptr = ROM_BUS_BASE.saturating_add(n.saturating_sub(20) as u32);
    let word_limit = n.saturating_sub(4);
    let mut off = 0usize;
    while off < word_limit {
        let v = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if v >= ROM_BUS_BASE && v < max_ptr {
            let rel = (v - ROM_BUS_BASE) as usize;
            ptrs.insert(rel);
            for &b in &bases {
                if b > 0 && b + rel < n.saturating_sub(20) {
                    ptrs.insert(b + rel);
                }
            }
        }
        off += 4;
    }

    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut covered_end = 0usize;

    for p in ptrs {
        if p < covered_end || seen.contains(&p) || p + 20 > n {
            continue;
        }
        let Ok(uncomp) = u32_at(rom, p) else {
            continue;
        };
        let Ok(comp) = u32_at(rom, p + 4) else {
            continue;
        };
        let u = uncomp as usize;
        let c = comp as usize;
        if !(MIN_UNCOMP_SIZE..=MAX_UNCOMP_SIZE).contains(&u)
            || c < MIN_COMP_SIZE
            || c > u * 2
            || p + 8 + c > n
        {
            continue;
        }
        if (rom[p + 8] & 0xC0) != 0 {
            continue;
        }
        if decode_rar20_payload(&rom[p + 8..p + 8 + c], u, c).is_err() {
            continue;
        }

        // Follow contiguous chained blocks starting at `p`.
        let mut cur = p;
        let mut first = true;
        while cur + 20 <= n && !seen.contains(&cur) {
            let Ok(u2_u32) = u32_at(rom, cur) else {
                break;
            };
            let Ok(c2_u32) = u32_at(rom, cur + 4) else {
                break;
            };
            let u2 = u2_u32 as usize;
            let c2 = c2_u32 as usize;
            if !(MIN_UNCOMP_SIZE..=MAX_UNCOMP_SIZE).contains(&u2)
                || c2 < MIN_COMP_SIZE
                || c2 > u2 * 2
                || cur + 8 + c2 > n
            {
                break;
            }
            if (rom[cur + 8] & 0xC0) != 0 {
                break;
            }
            if !first && decode_rar20_payload(&rom[cur + 8..cur + 8 + c2], u2, c2).is_err() {
                break;
            }
            first = false;
            seen.insert(cur);
            entries.push(DetectedFormatExtent {
                format_id: FORMAT_ID_RFX_RAR20,
                subkind: "rar20_block",
                offset: cur,
                size: 8 + c2,
            });
            cur += 8 + c2;
            if cur > covered_end {
                covered_end = cur;
            }
        }
    }

    entries
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    find_bytes(haystack, needle).is_some()
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let first = needle[0];
    let mut i = 0usize;
    let limit = haystack.len() - needle.len();
    while i <= limit {
        let rel = haystack[i..=limit].iter().position(|&b| b == first)?;
        let cand = i + rel;
        if &haystack[cand..cand + needle.len()] == needle {
            return Some(cand);
        }
        i = cand + 1;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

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

        fn write_bits(&mut self, val: u32, count: u32) {
            for i in (0..count).rev() {
                let b = ((val >> i) & 1) as u8;
                self.cur = (self.cur << 1) | b;
                self.bits += 1;
                if self.bits == 8 {
                    self.bytes.push(self.cur);
                    self.cur = 0;
                    self.bits = 0;
                }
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

    /// Construct a valid synthetic RAR 2.0 block encoding 20 bytes:
    /// literal 'A' (0x41), literal 'B' (0x42), then short-match (sym 261, dist=2) + repeat (sym 256)
    /// to emit "ABABABABABABABABABAB" (20 bytes).
    pub(crate) fn make_synthetic_rar20_block() -> (Vec<u8>, Vec<u8>) {
        let mut bw = BitWriter::new();
        // Header flags: audio=0, keep_old=0
        bw.write_bits(0, 2);

        // BD table (19 entries, 4 bits each):
        // We need BD symbols:
        //   0  -> code length 2 (code 00)
        //   2  -> code length 2 (code 01)
        //   17 -> code length 2 (code 10)
        //   18 -> code length 2 (code 11)
        // Kraft = 4 * 2^-2 = 1.0
        for sym in 0..19 {
            let len = match sym {
                0 | 2 | 17 | 18 => 2,
                _ => 0,
            };
            bw.write_bits(len, 4);
        }

        // Encode 374 lengths for LD(298) + DD(48) + RD(28):
        // We want 4 symbols in LD to have length 2:
        //   sym 0x41 ('A') = 65 -> len 2 (code 00)
        //   sym 0x42 ('B') = 66 -> len 2 (code 01)
        //   sym 256 (repeat)    -> len 2 (code 10)
        //   sym 261 (short dist)-> len 2 (code 11)
        // All other 370 entries = 0.
        // 0..65: 65 zeros -> sym 18 (11) + (65 - 11 = 54) in 7 bits
        bw.write_bits(0b11, 2);
        bw.write_bits(54, 7);
        // 65 ('A'): len 2 -> BD sym 2 (01)
        bw.write_bits(0b01, 2);
        // 66 ('B'): len 2 -> BD sym 2 (01)
        bw.write_bits(0b01, 2);
        // 67..256: 189 zeros -> 138 zeros (sym 18 + 127) + 51 zeros (sym 18 + 40)
        bw.write_bits(0b11, 2);
        bw.write_bits(127, 7);
        bw.write_bits(0b11, 2);
        bw.write_bits(40, 7);
        // 256: len 2 -> BD sym 2 (01)
        bw.write_bits(0b01, 2);
        // 257..261: 4 zeros -> sym 17 (10) + (4 - 3 = 1) in 3 bits
        bw.write_bits(0b10, 2);
        bw.write_bits(1, 3);
        // 261: len 2 -> BD sym 2 (01)
        bw.write_bits(0b01, 2);
        // 262..374: 112 zeros -> sym 18 (11) + (112 - 11 = 101) in 7 bits
        bw.write_bits(0b11, 2);
        bw.write_bits(101, 7);

        // Emit payload symbols for "AB" * 10 = 20 bytes:
        // 'A' (00), 'B' (01) -> 2 bytes
        bw.write_bits(0b00, 2);
        bw.write_bits(0b01, 2);
        // sym 261 (11) + 2-bit extra = 1 => dist = SDDecode[0] + 1 + 1 = 2, len = 2 -> 4 bytes
        bw.write_bits(0b11, 2);
        bw.write_bits(1, 2);
        // 8x sym 256 (10) => repeat (dist=2, len=2) -> +16 bytes = 20 bytes total
        for _ in 0..8 {
            bw.write_bits(0b10, 2);
        }

        let payload = bw.finish();
        assert!(payload.len() >= MIN_COMP_SIZE);
        let expected = b"ABABABABABABABABABAB".to_vec();
        let mut block = Vec::with_capacity(8 + payload.len());
        block.extend_from_slice(&(expected.len() as u32).to_le_bytes());
        block.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        block.extend_from_slice(&payload);
        (block, expected)
    }

    #[test]
    fn parses_decodes_and_roundtrips_synthetic_rar20_block() {
        let (block_bytes, expected) = make_synthetic_rar20_block();
        let parsed = parse(&block_bytes).expect("valid synthetic rar20 block");
        assert_eq!(parsed.uncompressed_size as usize, expected.len());
        assert_eq!(parsed.consumed_end(), block_bytes.len());
        assert_eq!(parsed.decode().unwrap(), expected);
        assert_eq!(parsed.to_bytes().unwrap(), block_bytes);
    }

    #[test]
    fn scans_chained_rar20_blocks_with_table_gate() {
        let (block_bytes, _) = make_synthetic_rar20_block();
        let mut rom = vec![0xFFu8; 0x1000];
        // Place two back-to-back blocks at 0x400
        let b0_off = 0x400;
        let b1_off = b0_off + block_bytes.len();
        rom[b0_off..b0_off + block_bytes.len()].copy_from_slice(&block_bytes);
        rom[b1_off..b1_off + block_bytes.len()].copy_from_slice(&block_bytes);
        // Pointer to first block at 0x100
        let ptr = ROM_BUS_BASE + b0_off as u32;
        rom[0x100..0x104].copy_from_slice(&ptr.to_le_bytes());

        // Without the 56-byte RAR20 signature table, scanner gates out with 0 hits.
        assert!(scan_rfx_rar20(&rom).is_empty());

        // Embed the 56-byte LDecode+LBits signature at 0x200.
        rom[0x200..0x200 + RAR20_SIGNATURE.len()].copy_from_slice(&RAR20_SIGNATURE);
        let hits = scan_rfx_rar20(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, b0_off);
        assert_eq!(hits[0].size, block_bytes.len());
        assert_eq!(hits[1].offset, b1_off);
        assert_eq!(hits[1].size, block_bytes.len());
    }

    #[test]
    fn rejects_corrupted_rar20_payload() {
        let (mut bad, _) = make_synthetic_rar20_block();
        // Flip a bit in the payload
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        // Also test wrong uncompressed_size
        bad[0..4].copy_from_slice(&21u32.to_le_bytes());
        assert!(parse(&bad).is_err());
    }
}
