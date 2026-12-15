//! `comm-010` Binary-Tree Huffman Indexed Text Bank parser, symmetric writer, and
//! decompression-verified ROM scanner (`studio.comm10-huff-text-bank`).
//!
//! Verified via clean-room disassembly of *Gensou Suikoden Card Stories* (`AGKJ`, `0x08078744`
//! header loader + `0x08078608` MSB-first Huffman string decoder) and *Play Novel: Silent Hill*
//! (`ASHJ`, 16-byte-node tree variant), confirmed across 7 Japanese `comm-010` titles
//! (`BPDJ`, `APJJ`, `BDLJ`, `ASHJ`, `AGKJ`, `A3HJ`, `APUJ`, `+1.09 MiB` net-new dark over
//! `asset-maps-v28`).
//!
//! ## Container Format
//! - `0..4`: `tree_offset: u32` (`== 0x10`)
//! - `4..8`: `offset_table_off: u32` (`0x20..=0x1_0000`, 8-byte aligned)
//! - `8..12`: `string_count: u32` (`16..=40_000`; `string_count + 1` offset entries)
//! - `12..16`: `width_flag: u32` (`0` => 24-bit LE offsets, `1` => 16-bit LE offsets)
//! - `0x10..offset_table_off`: Binary Huffman tree of 8-byte nodes (internal: `[0..4]==0xFFFFFFFF`,
//!   bit `0` -> `node + 8`, bit `1` -> `u16_at(node+6) >> 1`; leaf: `[4..8]==0xFFFFFFFF`, byte `[0]`)
//!   or 16-byte nodes (`ASHJ` variant: internal `[0..4]==0xFFFFFFFF, [4..8]==0x0000FFFF`,
//!   `left=u32_at(node+8)`, `right=u32_at(node+12)`; leaf: `[8..16]==0xFFFFFFFF_FFFFFFFF`, byte `[0]`).
//! - `offset_table_off ..`: `(string_count + 1)` byte offsets relative to `offset_table_off`,
//!   followed by MSB-first Huffman-coded NUL-terminated Shift-JIS strings.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_COMM10_HUFF_TEXT_BANK};
use crate::HEADER_SIZE;

const HEADER_LEN: usize = 0x10;
const MAX_TREE_END: usize = 0x1_0000;
const MIN_STRING_COUNT: usize = 16;
const MAX_STRING_COUNT: usize = 40_000;
const MAX_DECODED_STRING_LEN: usize = 4_096;
const MAX_TREE_DEPTH: usize = 64;
const SAMPLE_STRINGS_TO_VERIFY: usize = 16;

/// Tree node encoding width used by a [`Comm10HuffTextBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comm10HuffNodeKind {
    /// 8-byte Huffman tree nodes (`BDLJ`, `BPDJ`, `APJJ`, `AGKJ`, `A3HJ`, `APUJ`).
    Node8,
    /// 16-byte Huffman tree nodes (`ASHJ`).
    Node16,
}

/// Parsed `comm-010` Huffman-Compressed Indexed Text Bank (`studio.comm10-huff-text-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comm10HuffTextBank {
    /// Byte offset of the offset table relative to container start.
    pub offset_table_off: usize,
    /// Declared string count (`offset_table` has `string_count + 1` entries).
    pub string_count: usize,
    /// Offset table entry width in bytes (`2` or `3`).
    pub offset_width: usize,
    /// Detected Huffman tree node layout.
    pub node_kind: Comm10HuffNodeKind,
    /// Exact raw container bytes (`0..consumed_end`) for byte-identical serialization.
    pub raw: Vec<u8>,
}

impl Comm10HuffTextBank {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn detect_node_kind(tree: &[u8]) -> Option<Comm10HuffNodeKind> {
    if tree.len() < 16 {
        return None;
    }
    let w0 = u32::from_le_bytes([tree[0], tree[1], tree[2], tree[3]]);
    let w1 = u32::from_le_bytes([tree[4], tree[5], tree[6], tree[7]]);
    if w0 != 0xFFFF_FFFF {
        return None;
    }
    // Check 16-byte node format first: w1 == 0x0000_FFFF, left == 0x10, right 16-byte aligned.
    if tree.len().is_multiple_of(16) && tree.len() >= 32 && w1 == 0x0000_FFFF {
        let left = u32::from_le_bytes([tree[8], tree[9], tree[10], tree[11]]) as usize;
        let right = u32::from_le_bytes([tree[12], tree[13], tree[14], tree[15]]) as usize;
        if left == 16 && right >= 16 && right.is_multiple_of(16) && right + 16 <= tree.len() {
            return Some(Comm10HuffNodeKind::Node16);
        }
    }
    // Check 8-byte node format: w1 != 0xFFFF_FFFF, right = (u16 at +6) >> 1 is 8-byte aligned.
    if tree.len().is_multiple_of(8) && w1 != 0xFFFF_FFFF {
        let right = usize::from(u16::from_le_bytes([tree[6], tree[7]]) >> 1);
        if right >= 8 && right.is_multiple_of(8) && right + 8 <= tree.len() {
            return Some(Comm10HuffNodeKind::Node8);
        }
    }
    None
}

/// Decode one NUL-terminated string starting at `data[start_pos..]`, returning `(decoded_bytes, end_pos)`.
fn decode_huff_string(
    tree: &[u8],
    node_kind: Comm10HuffNodeKind,
    data: &[u8],
    start_pos: usize,
) -> Option<(Vec<u8>, usize)> {
    if start_pos >= data.len() {
        return None;
    }
    let mut pos = start_pos;
    let mut cur_byte = data[pos];
    let mut bit_cnt: u8 = 8;
    let mut out = Vec::new();

    for _ in 0..MAX_DECODED_STRING_LEN {
        let mut node = 0usize;
        let mut reached_leaf = false;
        for _step in 0..MAX_TREE_DEPTH {
            match node_kind {
                Comm10HuffNodeKind::Node8 => {
                    if node + 8 > tree.len() {
                        return None;
                    }
                    let tag = u32::from_le_bytes([
                        tree[node + 4],
                        tree[node + 5],
                        tree[node + 6],
                        tree[node + 7],
                    ]);
                    if tag == 0xFFFF_FFFF {
                        let b = tree[node];
                        if b == 0 {
                            let end_pos = pos + usize::from(bit_cnt < 8);
                            return Some((out, end_pos));
                        }
                        out.push(b);
                        reached_leaf = true;
                        break;
                    }
                    let bit = (cur_byte >> 7) & 1;
                    cur_byte <<= 1;
                    bit_cnt -= 1;
                    if bit_cnt == 0 {
                        pos += 1;
                        if pos >= data.len() {
                            return None;
                        }
                        cur_byte = data[pos];
                        bit_cnt = 8;
                    }
                    if bit == 0 {
                        node += 8;
                    } else {
                        let right = usize::from(u16::from_le_bytes([tree[node + 6], tree[node + 7]]) >> 1);
                        if !right.is_multiple_of(8) || right + 8 > tree.len() {
                            return None;
                        }
                        node = right;
                    }
                }
                Comm10HuffNodeKind::Node16 => {
                    if node + 16 > tree.len() {
                        return None;
                    }
                    let left = u32::from_le_bytes([
                        tree[node + 8],
                        tree[node + 9],
                        tree[node + 10],
                        tree[node + 11],
                    ]);
                    let right = u32::from_le_bytes([
                        tree[node + 12],
                        tree[node + 13],
                        tree[node + 14],
                        tree[node + 15],
                    ]);
                    if left == 0xFFFF_FFFF && right == 0xFFFF_FFFF {
                        let b = tree[node];
                        if b == 0 {
                            let end_pos = pos + usize::from(bit_cnt < 8);
                            return Some((out, end_pos));
                        }
                        out.push(b);
                        reached_leaf = true;
                        break;
                    }
                    let bit = (cur_byte >> 7) & 1;
                    cur_byte <<= 1;
                    bit_cnt -= 1;
                    if bit_cnt == 0 {
                        pos += 1;
                        if pos >= data.len() {
                            return None;
                        }
                        cur_byte = data[pos];
                        bit_cnt = 8;
                    }
                    let next = if bit == 0 { left } else { right } as usize;
                    if !next.is_multiple_of(16) || next + 16 > tree.len() {
                        return None;
                    }
                    node = next;
                }
            }
        }
        if !reached_leaf {
            return None;
        }
    }
    None
}

fn read_rel_offset(table: &[u8], idx: usize, width: usize) -> usize {
    let p = idx * width;
    if width == 2 {
        usize::from(u16::from_le_bytes([table[p], table[p + 1]]))
    } else {
        usize::from(table[p]) | (usize::from(table[p + 1]) << 8) | (usize::from(table[p + 2]) << 16)
    }
}

/// Parse and strictly validate a `comm-010` Huffman-Compressed Indexed Text Bank at `slice[0]`.
///
/// Decodes sample entries and the final entry through the embedded binary Huffman tree to verify
/// stream integrity and compute the exact `consumed_end`.
pub fn parse(slice: &[u8]) -> Result<Comm10HuffTextBank> {
    if slice.len() < HEADER_LEN + 16 {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN + 16,
            available: slice.len(),
        });
    }
    let tree_off = u32_at(slice, 0)? as usize;
    let offset_table_off = u32_at(slice, 4)? as usize;
    let string_count = u32_at(slice, 8)? as usize;
    let width_flag = u32_at(slice, 12)?;

    if tree_off != HEADER_LEN
        || !(0x20..=MAX_TREE_END).contains(&offset_table_off)
        || !offset_table_off.is_multiple_of(8)
        || !(MIN_STRING_COUNT..=MAX_STRING_COUNT).contains(&string_count)
        || width_flag > 1
    {
        return Err(Error::InvalidField {
            what: "comm10_huff_header",
            value: offset_table_off as u64,
        });
    }

    let offset_width = if width_flag == 1 { 2 } else { 3 };
    let table_bytes = (string_count + 1) * offset_width;
    if offset_table_off + table_bytes >= slice.len() {
        return Err(Error::Truncated {
            offset: offset_table_off,
            needed: table_bytes + 1,
            available: slice.len().saturating_sub(offset_table_off),
        });
    }

    let tree = &slice[HEADER_LEN..offset_table_off];
    let Some(node_kind) = detect_node_kind(tree) else {
        return Err(Error::Malformed(
            "comm10_huff: unrecognized Huffman tree node header".into(),
        ));
    };

    let t2_slice = &slice[offset_table_off..];
    let mut max_rel = 0usize;
    let mut distinct_sample = BTreeSet::new();
    for idx in 0..=string_count {
        let rel = read_rel_offset(t2_slice, idx, offset_width);
        if rel < table_bytes || rel >= t2_slice.len() {
            return Err(Error::InvalidField {
                what: "comm10_huff_rel_offset",
                value: rel as u64,
            });
        }
        if rel > max_rel {
            max_rel = rel;
        }
        if distinct_sample.len() < SAMPLE_STRINGS_TO_VERIFY {
            distinct_sample.insert(rel);
        }
    }
    distinct_sample.insert(max_rel);

    // Decode all sampled offsets + max_rel through the Huffman tree.
    let mut non_empty_count = 0usize;
    let mut max_end_rel = table_bytes;
    for rel in distinct_sample {
        let Some((decoded, end_rel)) = decode_huff_string(tree, node_kind, t2_slice, rel) else {
            return Err(Error::Malformed(
                "comm10_huff: Huffman string decode failed".into(),
            ));
        };
        if decoded.len() >= 2 {
            non_empty_count += 1;
        }
        if end_rel > max_end_rel {
            max_end_rel = end_rel;
        }
    }
    if non_empty_count == 0 {
        return Err(Error::Malformed(
            "comm10_huff: no non-empty decoded strings".into(),
        ));
    }

    let consumed_end = offset_table_off + max_end_rel;
    if consumed_end > slice.len() {
        return Err(Error::Truncated {
            offset: offset_table_off,
            needed: max_end_rel,
            available: slice.len().saturating_sub(offset_table_off),
        });
    }

    Ok(Comm10HuffTextBank {
        offset_table_off,
        string_count,
        offset_width,
        node_kind,
        raw: slice[..consumed_end].to_vec(),
    })
}

/// Scan a GBA ROM image for decompression-verified `comm-010` Huffman Indexed Text Banks.
pub fn scan_comm10_huff_text_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 64 {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + HEADER_LEN + 16 <= rom.len() {
        // Fast check for `tree_off == 0x10` (10 00 00 00) and root internal marker `FF FF FF FF`.
        if rom[pos] == 0x10
            && rom[pos + 1] == 0
            && rom[pos + 2] == 0
            && rom[pos + 3] == 0
            && rom[pos + 16] == 0xFF
            && rom[pos + 17] == 0xFF
            && rom[pos + 18] == 0xFF
            && rom[pos + 19] == 0xFF
        {
            if let Ok(bank) = parse(&rom[pos..]) {
                let size = bank.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_COMM10_HUFF_TEXT_BANK,
                    subkind: match bank.node_kind {
                        Comm10HuffNodeKind::Node8 => "comm10_huff8_text_bank",
                        Comm10HuffNodeKind::Node16 => "comm10_huff16_text_bank",
                    },
                    offset: pos,
                    size,
                });
                pos = (pos + size + 3) & !3;
                continue;
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_comm10_huff_text_bank() {
        // Build a synthetic 8-byte-node Huffman tree with 3 symbols:
        //   bit 0     -> 'A' (0x41)
        //   bit 1, 0  -> 'B' (0x42)
        //   bit 1, 1  -> NUL (0x00)
        // Node 0 (+0x00): internal, bit0->+0x08, bit1->+0x10 (stored as 0x10<<1 = 0x20)
        // Node 1 (+0x08): leaf 'A'
        // Node 2 (+0x10): internal, bit0->+0x18, bit1->+0x20 (stored as 0x20<<1 = 0x40)
        // Node 3 (+0x18): leaf 'B'
        // Node 4 (+0x20): leaf 0x00
        let mut container = Vec::new();
        let tree_size = 5 * 8;
        let t2_off = HEADER_LEN + tree_size;
        let string_count = 16usize;

        // Header
        container.extend_from_slice(&(HEADER_LEN as u32).to_le_bytes());
        container.extend_from_slice(&(t2_off as u32).to_le_bytes());
        container.extend_from_slice(&(string_count as u32).to_le_bytes());
        container.extend_from_slice(&0u32.to_le_bytes()); // 24-bit offsets

        // Node 0: internal, right = 0x10 (encoded as 0x20)
        container.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        container.extend_from_slice(&0x0008u16.to_le_bytes());
        container.extend_from_slice(&0x0020u16.to_le_bytes());
        // Node 1: leaf 'A'
        container.extend_from_slice(&[b'A', 0, 0, 0]);
        container.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        // Node 2: internal, right = 0x20 (encoded as 0x40)
        container.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        container.extend_from_slice(&0x0018u16.to_le_bytes());
        container.extend_from_slice(&0x0040u16.to_le_bytes());
        // Node 3: leaf 'B'
        container.extend_from_slice(&[b'B', 0, 0, 0]);
        container.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        // Node 4: leaf NUL
        container.extend_from_slice(&[0, 0, 0, 0]);
        container.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());

        // Encode "AB\0" = 0, 10, 11 -> 0101_1000 = 0x58
        // Encode "BA\0" = 10, 0, 11 -> 1001_1000 = 0x98
        let tbl_bytes = (string_count + 1) * 3;
        let off_a = tbl_bytes;
        let off_b = tbl_bytes + 1;
        for i in 0..=string_count {
            let rel = if i % 2 == 0 { off_a } else { off_b };
            container.push((rel & 0xFF) as u8);
            container.push(((rel >> 8) & 0xFF) as u8);
            container.push(((rel >> 16) & 0xFF) as u8);
        }
        container.push(0x58);
        container.push(0x98);

        let parsed = parse(&container).expect("parse synthetic comm10 huff bank");
        assert_eq!(parsed.node_kind, Comm10HuffNodeKind::Node8);
        assert_eq!(parsed.string_count, string_count);
        assert_eq!(parsed.consumed_end(), container.len());
        assert_eq!(parsed.to_bytes().expect("to_bytes"), container);

        let mut rom = vec![0u8; 0x200];
        let off = rom.len();
        rom.extend_from_slice(&container);
        rom.extend_from_slice(&[0xFF; 16]);
        let hits = scan_comm10_huff_text_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, off);
        assert_eq!(hits[0].size, container.len());
    }
}
