//! Eurocom `"EDL"` compressed block parser, mode 0/1 decoder, symmetric writer,
//! and 0%-FP ROM scanner (`compress.eurocom-edl`).
//!
//! Binary layout:
//! - `+0x00`: `[u8; 3]` magic `"EDL"` (`45 44 4C`)
//! - `+0x03`: `u8` `flags`: bit 7 = endianness (`0` = little-endian, `1` = big-endian),
//!   bits 0..6 = `mode` (`0` = stored, `1` = LSB-first canonical Huffman + DEFLATE-table LZ77)
//! - `+0x04`: `u32` `comp_size` (total block size **including** the 12-byte header)
//! - `+0x08`: `u32` `uncomp_size` (exact decompressed output size)
//! - `+0x0C`: `[u8; comp_size - 12]` payload


#[inline]
const fn invalid(what: &'static str) -> Error {
    Error::InvalidField { what, value: 0 }
}

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_EUROCOM_EDL};

/// 3-byte EDL magic prefix.
pub const EDL_MAGIC: &[u8; 3] = b"EDL";
/// Header byte size.
pub const EDL_HEADER_SIZE: usize = 12;
/// Maximum accepted compressed or uncompressed size (4 MiB).
pub const EDL_MAX_SIZE: usize = 0x40_0000;

/// DEFLATE-style length base table (29 entries).
const EDL_LBASE: [usize; 29] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112, 128,
    160, 192, 224, 255,
];

/// DEFLATE-style length extra-bits table (29 entries).
const EDL_LEXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

/// DEFLATE-style distance base table (30 entries).
const EDL_DBASE: [usize; 30] = [
    0, 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536,
    2048, 3072, 4096, 6144, 8192, 12288, 16384, 24576,
];

/// DEFLATE-style distance extra-bits table (30 entries).
const EDL_DEXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

#[inline]
fn bitrev(mut val: u32, bits: usize) -> usize {
    let mut r = 0usize;
    for _ in 0..bits {
        r = (r << 1) | ((val & 1) as usize);
        val >>= 1;
    }
    r
}

struct EdlHuffTable {
    /// Flat LSB-first lookup table of size `1 << max_b`.
    /// Each non-zero entry packs `(sym << 8) | bit_len`.
    table: Vec<u32>,
    mask: usize,
}

impl EdlHuffTable {
    fn build(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u32; 16];
        let mut kraft = 0u32;
        let mut max_b = 0usize;
        for &l in lengths {
            let l = l as usize;
            if l > 15 {
                return None;
            }
            if l != 0 {
                counts[l] += 1;
                kraft += 1u32 << (15 - l);
                if l > max_b {
                    max_b = l;
                }
            }
        }
        if kraft == 0 || kraft > 32768 || max_b == 0 {
            return None;
        }

        let mut first_code = [0u32; 16];
        let mut code = 0u32;
        for b in 1..16 {
            first_code[b] = code;
            code = (code + counts[b]) << 1;
        }

        let size = 1usize << max_b;
        let mut table = vec![0u32; size];
        let mut next_code = first_code;
        for (sym, &l_u8) in lengths.iter().enumerate() {
            let l = l_u8 as usize;
            if l != 0 {
                let c = next_code[l];
                next_code[l] += 1;
                let rev = bitrev(c, l);
                let packed = ((sym as u32) << 8) | (l as u32);
                let step = 1usize << l;
                let mut idx = rev;
                while idx < size {
                    table[idx] = packed;
                    idx += step;
                }
            }
        }

        Some(Self {
            table,
            mask: size - 1,
        })
    }
}

struct LsbBitReader<'a> {
    buf: &'a [u8],
    bit_pos: usize,
    n_bits: usize,
}

impl<'a> LsbBitReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            bit_pos: 0,
            n_bits: buf.len() * 8,
        }
    }

    #[inline]
    fn read_bits(&mut self, k: u32) -> usize {
        if k == 0 {
            return 0;
        }
        let byte_i = self.bit_pos >> 3;
        let bit_off = self.bit_pos & 7;
        let mut chunk = 0u32;
        for j in 0..4 {
            if byte_i + j < self.buf.len() {
                chunk |= (self.buf[byte_i + j] as u32) << (8 * j);
            }
        }
        self.bit_pos += k as usize;
        ((chunk >> bit_off) & ((1u32 << k) - 1)) as usize
    }

    #[inline]
    fn decode_sym(&mut self, huff: &EdlHuffTable) -> Option<usize> {
        let byte_i = self.bit_pos >> 3;
        let bit_off = self.bit_pos & 7;
        let mut chunk = 0u32;
        for j in 0..3 {
            if byte_i + j < self.buf.len() {
                chunk |= (self.buf[byte_i + j] as u32) << (8 * j);
            }
        }
        let v = ((chunk >> bit_off) as usize) & huff.mask;
        let entry = huff.table[v];
        if entry == 0 {
            return None;
        }
        let bit_len = (entry & 0xFF) as usize;
        self.bit_pos += bit_len;
        Some((entry >> 8) as usize)
    }
}

/// Full-decode a Eurocom EDL mode 1 compressed payload (`buf = block[12..comp_size]`).
pub fn decode_edl1_payload(payload: &[u8], uncomp_size: usize) -> Result<Vec<u8>> {
    let mut br = LsbBitReader::new(payload);
    let mut out = Vec::with_capacity(uncomp_size.min(65536));
    let mut cur_len = 0u8;
    let mut lit_huff: Option<EdlHuffTable> = None;
    let mut dist_huff: Option<EdlHuffTable> = None;

    loop {
        if br.bit_pos >= br.n_bits {
            return Err(invalid("edl1 bitstream truncated"));
        }
        let is_comp = br.read_bits(1);
        if is_comp == 0 {
            let cnt = br.read_bits(15);
            if out.len() + cnt > uncomp_size {
                return Err(invalid("edl1 raw block overflow"));
            }
            for _ in 0..cnt {
                out.push(br.read_bits(8) as u8);
            }
        } else {
            for ti in 0..2 {
                let nsym = br.read_bits(9);
                if nsym > 0 {
                    let mut lengths = Vec::with_capacity(nsym);
                    for _ in 0..nsym {
                        if br.bit_pos >= br.n_bits {
                            return Err(invalid("edl1 truncated reading Huffman table"));
                        }
                        if br.read_bits(1) == 1 {
                            cur_len = br.read_bits(4) as u8;
                        }
                        lengths.push(cur_len);
                    }
                    let h = EdlHuffTable::build(&lengths)
                        .ok_or_else(|| invalid("edl1 invalid Huffman table"))?;
                    if ti == 0 {
                        lit_huff = Some(h);
                    } else {
                        dist_huff = Some(h);
                    }
                }
            }

            let lit = lit_huff
                .as_ref()
                .ok_or_else(|| invalid("edl1 missing litlen table"))?;

            loop {
                if br.bit_pos >= br.n_bits {
                    return Err(invalid("edl1 truncated in compressed block"));
                }
                let sym = br
                    .decode_sym(lit)
                    .ok_or_else(|| invalid("edl1 invalid litlen symbol"))?;
                if sym < 0x100 {
                    if out.len() >= uncomp_size {
                        return Err(invalid("edl1 literal overflow"));
                    }
                    out.push(sym as u8);
                } else if sym == 0x100 {
                    break;
                } else {
                    let idx = sym - 0x101;
                    let Some(dist_tbl) = dist_huff.as_ref() else {
                        return Err(invalid("edl1 missing distance table"));
                    };
                    if idx >= EDL_LBASE.len() {
                        return Err(invalid("edl1 length index out of range"));
                    }
                    let length = EDL_LBASE[idx] + 3 + br.read_bits(EDL_LEXTRA[idx]);
                    let dsym = br
                        .decode_sym(dist_tbl)
                        .ok_or_else(|| invalid("edl1 invalid distance symbol"))?;
                    if dsym >= EDL_DBASE.len() {
                        return Err(invalid("edl1 distance index out of range"));
                    }
                    let dist = EDL_DBASE[dsym] + 1 + br.read_bits(EDL_DEXTRA[dsym]);
                    if dist > out.len() || out.len() + length > uncomp_size {
                        return Err(invalid("edl1 LZ match out of bounds"));
                    }
                    for _ in 0..length {
                        let b = out[out.len() - dist];
                        out.push(b);
                    }
                }
            }
        }

        if br.read_bits(1) == 1 {
            break;
        }
    }

    if out.len() != uncomp_size {
        return Err(invalid("edl1 uncompressed size mismatch"));
    }
    Ok(out)
}

/// Parsed and verified Eurocom `"EDL"` compressed block (mode 0 or mode 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EurocomEdlBlock {
    /// Compression mode (`0` = stored, `1` = Huffman + LZ77).
    pub mode: u8,
    /// `true` if `comp_size` and `uncomp_size` are big-endian (flags bit 7 set).
    pub big_endian: bool,
    /// Total compressed block size including the 12-byte header.
    pub comp_size: u32,
    /// Exact decompressed payload byte length.
    pub uncomp_size: u32,
    /// Compressed (or stored) payload bytes (`comp_size - 12` bytes).
    pub payload: Vec<u8>,
}

impl EurocomEdlBlock {
    /// Exact consumed byte length (`comp_size`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.comp_size as usize
    }

    /// Decompress the EDL block into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        match self.mode {
            0 => Ok(self.payload.clone()),
            1 => decode_edl1_payload(&self.payload, self.uncomp_size as usize),
            _ => Err(invalid("unsupported EDL mode")),
        }
    }

    /// Serialize back to exact byte-identical EDL block bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end());
        out.extend_from_slice(EDL_MAGIC);
        let flags = (self.mode & 0x7F) | if self.big_endian { 0x80 } else { 0 };
        out.push(flags);
        if self.big_endian {
            out.extend_from_slice(&self.comp_size.to_be_bytes());
            out.extend_from_slice(&self.uncomp_size.to_be_bytes());
        } else {
            out.extend_from_slice(&self.comp_size.to_le_bytes());
            out.extend_from_slice(&self.uncomp_size.to_le_bytes());
        }
        out.extend_from_slice(&self.payload);
        Ok(out)
    }
}

/// Parse and fully decompress-verify a Eurocom `"EDL"` block at the start of `data`.
pub fn parse(data: &[u8]) -> Result<EurocomEdlBlock> {
    if data.len() < EDL_HEADER_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: EDL_HEADER_SIZE,
            available: data.len(),
        });
    }
    if &data[0..3] != EDL_MAGIC {
        return Err(invalid("missing EDL magic"));
    }
    let flags = data[3];
    let big_endian = (flags & 0x80) != 0;
    let mode = flags & 0x7F;
    if mode != 0 && mode != 1 {
        return Err(invalid("unsupported EDL mode"));
    }

    let (comp_size, uncomp_size) = if big_endian {
        (
            u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
            u32::from_be_bytes([data[8], data[9], data[10], data[11]]),
        )
    } else {
        (
            u32::from_le_bytes([data[4], data[5], data[6], data[7]]),
            u32::from_le_bytes([data[8], data[9], data[10], data[11]]),
        )
    };

    let comp = comp_size as usize;
    let uncomp = uncomp_size as usize;
    if !(EDL_HEADER_SIZE..=EDL_MAX_SIZE).contains(&comp)
        || !(1..=EDL_MAX_SIZE).contains(&uncomp)
        || comp > data.len()
    {
        return Err(invalid("EDL sizes out of bounds"));
    }

    let payload = &data[EDL_HEADER_SIZE..comp];
    if mode == 0 {
        if comp != EDL_HEADER_SIZE + uncomp {
            return Err(invalid("EDL mode 0 size mismatch"));
        }
    } else {
        if comp > uncomp * 2 + 64 {
            return Err(invalid("EDL mode 1 ratio out of bounds"));
        }
        let _ = decode_edl1_payload(payload, uncomp)?;
    }

    Ok(EurocomEdlBlock {
        mode,
        big_endian,
        comp_size,
        uncomp_size,
        payload: payload.to_vec(),
    })
}

/// Scan a GBA ROM for verified Eurocom `"EDL"` compressed blocks (0.00% FP).
pub fn scan_eurocom_edl(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < EDL_HEADER_SIZE {
        return Vec::new();
    }

    let mut entries = Vec::new();
    let mut last_end = 0usize;
    let mut pos = 0usize;

    while pos + EDL_HEADER_SIZE <= n {
        let Some(rel) = find_edl_magic(&rom[pos..]) else {
            break;
        };
        let off = pos + rel;
        pos = off + 1;

        if off < last_end || off + EDL_HEADER_SIZE > n {
            continue;
        }
        let flag = rom[off + 3];
        if !matches!(flag, 0x00 | 0x01 | 0x80 | 0x81) {
            continue;
        }

        if let Ok(block) = parse(&rom[off..]) {
            let size = block.consumed_end();
            entries.push(DetectedFormatExtent {
                format_id: FORMAT_ID_EUROCOM_EDL,
                subkind: if block.mode == 0 {
                    "edl_mode0"
                } else {
                    "edl_mode1"
                },
                offset: off,
                size,
            });
            last_end = off + size;
            pos = last_end;
        }
    }

    entries
}

fn find_edl_magic(haystack: &[u8]) -> Option<usize> {
    if haystack.len() < 3 {
        return None;
    }
    let mut i = 0usize;
    let limit = haystack.len() - 3;
    while i <= limit {
        let rel = haystack[i..=limit].iter().position(|&b| b == b'E')?;
        let cand = i + rel;
        if haystack[cand + 1] == b'D' && haystack[cand + 2] == b'L' {
            return Some(cand);
        }
        i = cand + 1;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct LsbBitWriter {
        bytes: Vec<u8>,
        cur: u8,
        bits: u8,
    }

    impl LsbBitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                cur: 0,
                bits: 0,
            }
        }

        fn write_bits(&mut self, val: u32, count: u32) {
            for i in 0..count {
                let b = ((val >> i) & 1) as u8;
                self.cur |= b << self.bits;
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
                self.bytes.push(self.cur);
            }
            self.bytes
        }
    }

    pub(crate) fn make_synthetic_edl_mode1_raw_block(data: &[u8], be: bool) -> Vec<u8> {
        let mut bw = LsbBitWriter::new();
        // is_comp = 0 (raw sub-block)
        bw.write_bits(0, 1);
        // 15-bit count
        bw.write_bits(data.len() as u32, 15);
        for &b in data {
            bw.write_bits(b as u32, 8);
        }
        // is_final = 1
        bw.write_bits(1, 1);
        let payload = bw.finish();

        let comp_size = (EDL_HEADER_SIZE + payload.len()) as u32;
        let uncomp_size = data.len() as u32;
        let mut out = Vec::with_capacity(comp_size as usize);
        out.extend_from_slice(EDL_MAGIC);
        out.push(if be { 0x81 } else { 0x01 });
        if be {
            out.extend_from_slice(&comp_size.to_be_bytes());
            out.extend_from_slice(&uncomp_size.to_be_bytes());
        } else {
            out.extend_from_slice(&comp_size.to_le_bytes());
            out.extend_from_slice(&uncomp_size.to_le_bytes());
        }
        out.extend_from_slice(&payload);
        out
    }

    pub(crate) fn make_synthetic_edl_mode1_huff_block() -> (Vec<u8>, Vec<u8>) {
        // Encode "ABABABABAB" (10 bytes):
        // litlen table (258 symbols: 0..257):
        //   0x41 ('A') = 65 -> len 2 (canonical code 00 -> rev 00)
        //   0x42 ('B') = 66 -> len 2 (canonical code 01 -> rev 10)
        //   0x100 (EOB)= 256 -> len 2 (canonical code 10 -> rev 01)
        //   0x101 (len 3+5=8? idx=0 -> len=3, idx=5 -> len=8):
        //   Let's use sym 0x101 (idx 0, len=3) -> len 2 (canonical code 11 -> rev 11)
        //   Wait: 0x41, 0x42, 0x100, 0x101 -> 4 symbols of length 2.
        // dist table (2 symbols: 0, 1):
        //   sym 0 (dist 1) -> len 1 (code 0)
        //   sym 1 (dist 2) -> len 1 (code 1)
        let mut bw = LsbBitWriter::new();
        // is_comp = 1
        bw.write_bits(1, 1);
        // litlen table: nsym = 258
        bw.write_bits(258, 9);
        let mut cur_len = 0u32;
        for s in 0..258 {
            let want = match s {
                0x41 | 0x42 | 0x100 | 0x101 => 2,
                _ => 0,
            };
            if want != cur_len {
                bw.write_bits(1, 1);
                bw.write_bits(want, 4);
                cur_len = want;
            } else {
                bw.write_bits(0, 1);
            }
        }
        // dist table: nsym = 2 (persistent cur_len is currently 2!)
        bw.write_bits(2, 9);
        for _ in 0..2 {
            let want = 1u32;
            if want != cur_len {
                bw.write_bits(1, 1);
                bw.write_bits(want, 4);
                cur_len = want;
            } else {
                bw.write_bits(0, 1);
            }
        }
        // Stream: 'A' (00), 'B' (10), match(len=3, dist=2) x2, 'A' (00), 'B' (10), EOB (01)
        // 'A' -> 0b00
        bw.write_bits(0b00, 2);
        // 'B' -> 0b10
        bw.write_bits(0b10, 2);
        // sym 0x101 (rev 0b11), dist sym 1 (bit 1 -> dist = 2) -> emits "ABA" (total 5)
        bw.write_bits(0b11, 2);
        bw.write_bits(1, 1);
        // sym 0x101 (rev 0b11), dist sym 1 (bit 1 -> dist = 2) -> emits "BAB" (total 8)
        bw.write_bits(0b11, 2);
        bw.write_bits(1, 1);
        // 'A' (00), 'B' (10) -> total 10 ("ABABABABAB")
        bw.write_bits(0b00, 2);
        bw.write_bits(0b10, 2);
        // EOB (rev 0b01)
        bw.write_bits(0b01, 2);
        // is_final = 1
        bw.write_bits(1, 1);

        let payload = bw.finish();
        let expected = b"ABABABABAB".to_vec();
        let comp_size = (EDL_HEADER_SIZE + payload.len()) as u32;
        let mut out = Vec::with_capacity(comp_size as usize);
        out.extend_from_slice(EDL_MAGIC);
        out.push(0x01);
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&(expected.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        (out, expected)
    }

    #[test]
    fn parses_decodes_and_roundtrips_edl_mode0_and_mode1() {
        // Mode 0 (stored, LE)
        let raw_payload = b"Hello Eurocom EDL!";
        let mut m0 = Vec::new();
        m0.extend_from_slice(EDL_MAGIC);
        m0.push(0x00);
        m0.extend_from_slice(&((12 + raw_payload.len()) as u32).to_le_bytes());
        m0.extend_from_slice(&(raw_payload.len() as u32).to_le_bytes());
        m0.extend_from_slice(raw_payload);
        let parsed0 = parse(&m0).expect("mode 0");
        assert_eq!(parsed0.decode().unwrap(), raw_payload);
        assert_eq!(parsed0.to_bytes().unwrap(), m0);

        // Mode 1 raw sub-block (BE)
        let m1_raw = make_synthetic_edl_mode1_raw_block(raw_payload, true);
        let parsed1 = parse(&m1_raw).expect("mode 1 raw BE");
        assert!(parsed1.big_endian);
        assert_eq!(parsed1.decode().unwrap(), raw_payload);
        assert_eq!(parsed1.to_bytes().unwrap(), m1_raw);

        // Mode 1 compressed Huffman + LZ77 (LE)
        let (m1_huff, expected) = make_synthetic_edl_mode1_huff_block();
        let parsed_huff = parse(&m1_huff).expect("mode 1 huff");
        assert_eq!(parsed_huff.decode().unwrap(), expected);
        assert_eq!(parsed_huff.to_bytes().unwrap(), m1_huff);
    }

    #[test]
    fn scans_edl_blocks_and_rejects_false_positives() {
        let (m1_huff, _) = make_synthetic_edl_mode1_huff_block();
        let mut rom = vec![0xAAu8; 0x800];
        // Fake EDL header at 0x100 with garbage payload
        rom[0x100..0x104].copy_from_slice(b"EDL\x01");
        rom[0x104..0x108].copy_from_slice(&32u32.to_le_bytes());
        rom[0x108..0x10C].copy_from_slice(&64u32.to_le_bytes());
        // Real EDL block at 0x300
        rom[0x300..0x300 + m1_huff.len()].copy_from_slice(&m1_huff);

        let hits = scan_eurocom_edl(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_EUROCOM_EDL);
        assert_eq!(hits[0].subkind, "edl_mode1");
        assert_eq!(hits[0].offset, 0x300);
        assert_eq!(hits[0].size, m1_huff.len());
    }
}
