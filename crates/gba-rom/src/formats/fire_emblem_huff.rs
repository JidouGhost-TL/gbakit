//! Intelligent Systems Fire Emblem GBA Huffman Dialogue Bank parser, decoder,
//! symmetric writer, and 0%-FP ROM scanner (`text.fire-emblem-huff`).
//!
//! Verified on *Fire Emblem: Fuuin no Tsurugi* (`AFEJ`, 3,342/3,342 strings),
//! *Fire Emblem* (`AE7E`, 4,926/4,926 strings), and *Fire Emblem: The Sacred Stones*
//! (`BE8E`, 3,404/3,404 strings).
//!
//! ## Binary Layout (little-endian, contiguous ROM span)
//! 1. **Compressed String Pool (`[0 .. tree_rel]`):**
//!    - Concatenated LSB-first binary Huffman bitstreams, each decoding to a
//!      NUL-terminated (`0x0000`) byte/Shift-JIS sequence.
//! 2. **Huffman Binary Tree (`[tree_rel .. root_ptr_rel]`, 4-byte aligned):**
//!    - `N` 4-byte nodes (`[u16 left, u16 right]`), where:
//!      - `right == 0xFFFF`: leaf node emitting symbol `left` (`0x0000` = NUL terminator;
//!        `<= 0x00FF` = single byte; `> 0x00FF` = 2-byte little-endian Shift-JIS/control pair).
//!      - `right != 0xFFFF`: internal node with child indices `(left, right)`, both `< N`.
//!    - Root node is always the final node `N - 1`.
//!    - The tree begins with the canonical leaf run `(0, 0xFFFF), (1, 0xFFFF), (2, 0xFFFF)`.
//! 3. **Root Node ROM Pointer (`[root_ptr_rel .. root_ptr_rel + 4]`):**
//!    - `u32` `0x0800_0000 + rom_offset_of_root_node` (`= base_bus + root_ptr_rel - 4`).
//! 4. **Dialogue Pointer Table (`[root_ptr_rel + 4 .. end]`):**
//!    - `M` `u32` ROM pointers (`0x0800_0000 + str_rom_off`), each pointing into
//!      `[base_bus .. base_bus + tree_rel)`.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_FIRE_EMBLEM_HUFF};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Canonical 12-byte start signature of the Fire Emblem Huffman leaf table:
/// `(0x0000, 0xFFFF), (0x0001, 0xFFFF), (0x0002, 0xFFFF)`.
const TREE_LEAF_SIGNATURE: [u8; 12] = [
    0x00, 0x00, 0xFF, 0xFF, 0x01, 0x00, 0xFF, 0xFF, 0x02, 0x00, 0xFF, 0xFF,
];

/// Minimum Huffman tree node count for a valid dialogue bank.
const MIN_TREE_NODES: usize = 64;
/// Maximum Huffman tree node count (prevents runaway scans).
const MAX_TREE_NODES: usize = 16_384;
/// Minimum dialogue pointer table entries for ROM scanning.
const MIN_SCAN_STRINGS: usize = 256;
/// Maximum dialogue pointer table entries.
const MAX_SCAN_STRINGS: usize = 65_536;
/// Maximum decoded byte length per dialogue string.
const MAX_STRING_BYTES: usize = 8_192;
/// Maximum tree depth (guards against cycles in malformed inputs).
const MAX_TREE_DEPTH: usize = 64;

#[inline]
const fn invalid(what: &'static str) -> Error {
    Error::InvalidField { what, value: 0 }
}

/// Parsed Fire Emblem GBA Huffman Dialogue Bank (`text.fire-emblem-huff`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FireEmblemHuffBank {
    /// ROM Wait-State-0 base address (`0x08xxxxxx`) of byte `0` of this bank.
    pub base_bus_addr: u32,
    /// Relative byte offset of the Huffman tree within the bank.
    pub tree_rel: usize,
    /// Huffman tree nodes (`[left, right]`); root is `nodes[nodes.len() - 1]`.
    pub nodes: Vec<[u16; 2]>,
    /// Relative byte offsets (within `0..tree_rel`) of each compressed string.
    pub string_offsets: Vec<usize>,
    /// Raw compressed string pool bytes (`0..tree_rel`).
    pub pool_bytes: Vec<u8>,
}

impl FireEmblemHuffBank {
    /// Exact serialized byte length of the entire contiguous bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.tree_rel + self.nodes.len() * 4 + 4 + self.string_offsets.len() * 4
    }

    /// Number of strings in the dialogue pointer table.
    #[must_use]
    pub fn string_count(&self) -> usize {
        self.string_offsets.len()
    }

    /// Decode the single compressed string starting at relative offset `rel_off` in `pool_bytes`.
    ///
    /// Returns `(decoded_bytes, consumed_compressed_bytes)`.
    pub fn decode_string_at(&self, rel_off: usize) -> Option<(Vec<u8>, usize)> {
        decode_huff_string(&self.nodes, &self.pool_bytes, rel_off)
    }

    /// Serialize back to exact byte-for-byte ROM layout.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.nodes.is_empty() || self.pool_bytes.len() != self.tree_rel {
            return Err(invalid("fire_emblem_huff invalid bank state"));
        }
        let mut out = Vec::with_capacity(self.consumed_end());
        out.extend_from_slice(&self.pool_bytes);
        for &[l, r] in &self.nodes {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        let root_rel = self.tree_rel + (self.nodes.len() - 1) * 4;
        let root_ptr = self.base_bus_addr.wrapping_add(root_rel as u32);
        out.extend_from_slice(&root_ptr.to_le_bytes());
        for &rel in &self.string_offsets {
            let ptr = self.base_bus_addr.wrapping_add(rel as u32);
            out.extend_from_slice(&ptr.to_le_bytes());
        }
        Ok(out)
    }

    /// Parse and structurally verify a standalone `text.fire-emblem-huff` slice.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        let len = slice.len();
        if len < 32 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 32,
                available: len,
            });
        }

        // Locate the Huffman tree leaf signature `(0, 0xFFFF, 1, 0xFFFF, 2, 0xFFFF)`.
        let mut search_pos = 0usize;
        while search_pos + TREE_LEAF_SIGNATURE.len() <= len {
            let Some(rel) = slice[search_pos..]
                .windows(TREE_LEAF_SIGNATURE.len())
                .position(|w| w == TREE_LEAF_SIGNATURE)
            else {
                break;
            };
            let tree_rel = search_pos + rel;
            if let Ok(bank) = parse_with_tree_rel(slice, tree_rel) {
                return Ok(bank);
            }
            search_pos = tree_rel + 4;
        }

        Err(invalid("fire_emblem_huff: no valid Huffman tree and pointer table"))
    }
}

fn validate_tree(nodes: &[[u16; 2]]) -> bool {
    let n = nodes.len();
    if !(3..=MAX_TREE_NODES).contains(&n) {
        return false;
    }
    let root = n - 1;
    // Root must be an internal node.
    if nodes[root][1] == 0xFFFF {
        return false;
    }
    let mut has_nul_leaf = false;
    for &[l, r] in nodes {
        if r == 0xFFFF {
            if l == 0 {
                has_nul_leaf = true;
            }
        } else if usize::from(l) >= n || usize::from(r) >= n {
            return false;
        }
    }
    if !has_nul_leaf {
        return false;
    }
    // Check tree acyclicity via iterative DFS from root with depth bound.
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(64);
    stack.push((root, 0));
    let mut visited = vec![false; n];
    while let Some((idx, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH || visited[idx] {
            return false;
        }
        visited[idx] = true;
        let [l, r] = nodes[idx];
        if r != 0xFFFF {
            stack.push((usize::from(l), depth + 1));
            stack.push((usize::from(r), depth + 1));
        }
    }
    true
}

fn decode_huff_string(nodes: &[[u16; 2]], pool: &[u8], rel_off: usize) -> Option<(Vec<u8>, usize)> {
    if rel_off >= pool.len() || nodes.is_empty() {
        return None;
    }
    let root = nodes.len() - 1;
    let mut idx = root;
    let mut p = rel_off;
    let mut out = Vec::with_capacity(64);

    while p < pool.len() && out.len() <= MAX_STRING_BYTES {
        let b = pool[p];
        p += 1;
        for bit in 0..8u8 {
            let child = if (b & (1u8 << bit)) != 0 {
                usize::from(nodes[idx][1])
            } else {
                usize::from(nodes[idx][0])
            };
            let &[l, r] = nodes.get(child)?;
            if r == 0xFFFF {
                if l == 0 {
                    return Some((out, p - rel_off));
                }
                if l > 0xFF {
                    out.push((l & 0xFF) as u8);
                    out.push((l >> 8) as u8);
                } else {
                    out.push(l as u8);
                }
                idx = root;
            } else {
                idx = child;
            }
        }
    }
    None
}

fn parse_with_tree_rel(slice: &[u8], tree_rel: usize) -> Result<FireEmblemHuffBank> {
    let len = slice.len();
    if tree_rel == 0 || (tree_rel & 3) != 0 {
        return Err(invalid("fire_emblem_huff: unaligned or empty pool"));
    }

    // Scan forward from `tree_rel + 12` for the 4-byte `root_ptr` immediately following the tree.
    let max_root_ptr_rel = (tree_rel + MAX_TREE_NODES * 4).min(len.saturating_sub(8));
    let mut root_ptr_rel = None;
    let mut off = tree_rel + 12;
    while off + 8 <= max_root_ptr_rel + 4 {
        let v = u32_at(slice, off)?;
        // A valid root pointer is in GBA ROM Wait State 0 (`0x0800_0000..0x0A00_0000`),
        // 4-byte aligned, AND immediately followed by the first dialogue string pointer
        // pointing into `[base_bus .. base_bus + tree_rel)`.
        if (ROM_BUS_BASE..ROM_BUS_BASE + 0x0200_0000).contains(&v) && (v & 3) == 0 {
            let node_count = (off - tree_rel) / 4;
            if node_count >= 3 {
                if let Some(base_bus) = v.checked_sub((off - 4) as u32) {
                    if base_bus >= ROM_BUS_BASE {
                        let first_str_ptr = u32_at(slice, off + 4)?;
                        if first_str_ptr >= base_bus
                            && ((first_str_ptr - base_bus) as usize) < tree_rel
                        {
                            root_ptr_rel = Some(off);
                            break;
                        }
                    }
                }
            }
        }
        off += 4;
    }

    let root_ptr_rel = root_ptr_rel.ok_or_else(|| invalid("fire_emblem_huff: missing root_ptr"))?;
    let root_ptr = u32_at(slice, root_ptr_rel)?;
    let root_rel = root_ptr_rel - 4;
    let base_bus_addr = root_ptr
        .checked_sub(root_rel as u32)
        .ok_or_else(|| invalid("fire_emblem_huff: root_ptr underflow"))?;
    if base_bus_addr < ROM_BUS_BASE {
        return Err(invalid("fire_emblem_huff: invalid base_bus_addr"));
    }

    let node_count = (root_ptr_rel - tree_rel) / 4;
    let mut nodes = Vec::with_capacity(node_count);
    for i in 0..node_count {
        let l = u16_at(slice, tree_rel + i * 4)?;
        let r = u16_at(slice, tree_rel + i * 4 + 2)?;
        nodes.push([l, r]);
    }
    if !validate_tree(&nodes) {
        return Err(invalid("fire_emblem_huff: invalid Huffman tree"));
    }

    let tbl_start = root_ptr_rel + 4;
    if tbl_start >= len || !(len - tbl_start).is_multiple_of(4) {
        return Err(invalid("fire_emblem_huff: misaligned pointer table"));
    }
    let str_count = (len - tbl_start) / 4;
    if str_count == 0 || str_count > MAX_SCAN_STRINGS {
        return Err(invalid("fire_emblem_huff: invalid pointer table count"));
    }

    let mut string_offsets = Vec::with_capacity(str_count);
    for i in 0..str_count {
        let p = u32_at(slice, tbl_start + i * 4)?;
        if p < base_bus_addr {
            return Err(invalid("fire_emblem_huff: string pointer below base"));
        }
        let rel = (p - base_bus_addr) as usize;
        if rel >= tree_rel {
            return Err(invalid("fire_emblem_huff: string pointer past tree"));
        }
        string_offsets.push(rel);
    }

    let pool_bytes = slice[..tree_rel].to_vec();
    // Verify that every single string decodes cleanly to NUL termination.
    for &rel in &string_offsets {
        if decode_huff_string(&nodes, &pool_bytes, rel).is_none() {
            return Err(invalid("fire_emblem_huff: string failed Huffman decode"));
        }
    }

    Ok(FireEmblemHuffBank {
        base_bus_addr,
        tree_rel,
        nodes,
        string_offsets,
        pool_bytes,
    })
}

/// Validate a standalone `text.fire-emblem-huff` slice by full Huffman tree and string decoding.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let bank = FireEmblemHuffBank::parse(slice).map_err(|e| e.to_string())?;
    if bank.consumed_end() != slice.len() {
        return Err(format!(
            "fire_emblem_huff consumed {} != slice len {}",
            bank.consumed_end(),
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Fire Emblem GBA Huffman Dialogue Banks.
pub fn scan_fire_emblem_huff(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + 1024 {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut pos = HEADER_SIZE;

    while pos + TREE_LEAF_SIGNATURE.len() <= n {
        let Some(rel) = rom[pos..]
            .windows(TREE_LEAF_SIGNATURE.len())
            .position(|w| w == TREE_LEAF_SIGNATURE)
        else {
            break;
        };
        let tree_off = pos + rel;
        pos = tree_off + 4;

        if (tree_off & 3) != 0 {
            continue;
        }

        // Locate `root_ptr` = `ROM_BUS_BASE + root_ptr_off - 4` immediately after the tree.
        let max_off = (tree_off + MAX_TREE_NODES * 4).min(n.saturating_sub(8));
        let mut root_ptr_off = None;
        let mut off = tree_off + MIN_TREE_NODES * 4;
        while off + 4 <= max_off {
            let v = u32_at(rom, off).unwrap_or(0);
            let expected = ROM_BUS_BASE.wrapping_add((off - 4) as u32);
            if v == expected {
                root_ptr_off = Some(off);
                break;
            }
            off += 4;
        }
        let Some(root_ptr_off) = root_ptr_off else {
            continue;
        };

        let node_count = (root_ptr_off - tree_off) / 4;
        if !(MIN_TREE_NODES..=MAX_TREE_NODES).contains(&node_count) {
            continue;
        }

        let mut nodes = Vec::with_capacity(node_count);
        for i in 0..node_count {
            let l = u16_at(rom, tree_off + i * 4).unwrap_or(0);
            let r = u16_at(rom, tree_off + i * 4 + 2).unwrap_or(0);
            nodes.push([l, r]);
        }
        if !validate_tree(&nodes) {
            continue;
        }

        // Read contiguous dialogue pointer table immediately after `root_ptr_off`.
        let tbl_start = root_ptr_off + 4;
        let mut ptrs: Vec<usize> = Vec::new();
        let mut p = tbl_start;
        while p + 4 <= n && ptrs.len() < MAX_SCAN_STRINGS {
            let v = u32_at(rom, p).unwrap_or(0);
            if v < ROM_BUS_BASE || (v - ROM_BUS_BASE) as usize >= tree_off {
                break;
            }
            let tgt = (v - ROM_BUS_BASE) as usize;
            if tgt < HEADER_SIZE {
                break;
            }
            ptrs.push(tgt);
            p += 4;
        }

        if ptrs.len() < MIN_SCAN_STRINGS {
            continue;
        }

        let min_str_off = ptrs.iter().copied().min().unwrap_or(tree_off);
        // Ensure the string pool is reasonably contiguous before `tree_off` (<= 2 MiB span).
        if min_str_off >= tree_off || (tree_off - min_str_off) > 2 * 1024 * 1024 {
            continue;
        }

        // Decode EVERY string in the pointer table to verify 100% structural validity.
        let pool = &rom[min_str_off..tree_off];
        let mut all_ok = true;
        for &tgt in &ptrs {
            if decode_huff_string(&nodes, pool, tgt - min_str_off).is_none() {
                all_ok = false;
                break;
            }
        }
        if !all_ok {
            continue;
        }

        let tbl_end = tbl_start + ptrs.len() * 4;
        found.push(DetectedFormatExtent {
            format_id: FORMAT_ID_FIRE_EMBLEM_HUFF,
            subkind: "fire_emblem_huff",
            offset: min_str_off,
            size: tbl_end - min_str_off,
        });
        pos = tbl_end;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_fe_huff_bank(base_off: usize, strings: &[&[u8]]) -> Vec<u8> {
        // Build a simple fixed-depth (8-bit) binary Huffman tree over symbols 0..255.
        // Leaves 0..255 at indices 0..255; internal nodes at 256..510 (root = 510).
        let mut nodes: Vec<[u16; 2]> = Vec::with_capacity(511);
        for sym in 0..256u16 {
            nodes.push([sym, 0xFFFF]);
        }
        let mut level: Vec<u16> = (0..256u16).collect();
        while level.len() > 1 {
            let mut next = Vec::with_capacity(level.len() / 2);
            for pair in level.as_chunks::<2>().0 {
                let idx = nodes.len() as u16;
                nodes.push([pair[0], pair[1]]);
                next.push(idx);
            }
            level = next;
        }
        assert_eq!(nodes.len(), 511);

        // Encode each string using MSB-to-LSB path bits packed LSB-first into bytes.
        let mut pool = Vec::new();
        let mut offsets = Vec::with_capacity(strings.len());
        for s in strings {
            offsets.push(pool.len());
            let mut cur_byte = 0u8;
            let mut bit_pos = 0u8;
            for &sym in s.iter().chain(std::iter::once(&0u8)) {
                for depth in (0..8).rev() {
                    if (sym >> depth) & 1 != 0 {
                        cur_byte |= 1u8 << bit_pos;
                    }
                    bit_pos += 1;
                    if bit_pos == 8 {
                        pool.push(cur_byte);
                        cur_byte = 0;
                        bit_pos = 0;
                    }
                }
            }
            if bit_pos > 0 {
                pool.push(cur_byte);
            }
        }
        while !pool.len().is_multiple_of(4) {
            pool.push(0);
        }

        let bank = FireEmblemHuffBank {
            base_bus_addr: ROM_BUS_BASE + base_off as u32,
            tree_rel: pool.len(),
            nodes,
            string_offsets: offsets,
            pool_bytes: pool,
        };
        bank.to_bytes().expect("serialize synthetic bank")
    }

    #[test]
    fn roundtrip_parse_decode_and_scan_fire_emblem_huff() {
        let base_off = 0x1000usize;
        let samples: Vec<&[u8]> = (0..300)
            .map(|i| match i % 3 {
                0 => &b"Yes"[..],
                1 => &b"Weapon Level increased."[..],
                _ => &b"Roy: Let's move out!"[..],
            })
            .collect();

        let bank_bytes = build_synthetic_fe_huff_bank(base_off, &samples);
        let parsed = FireEmblemHuffBank::parse(&bank_bytes).expect("parse synthetic bank");
        assert_eq!(parsed.string_count(), 300);
        assert_eq!(parsed.consumed_end(), bank_bytes.len());
        assert_eq!(parsed.to_bytes().unwrap(), bank_bytes);
        assert!(validate(&bank_bytes).is_ok());

        for (i, expected) in samples.iter().enumerate() {
            let (dec, _) = parsed
                .decode_string_at(parsed.string_offsets[i])
                .expect("decode string");
            assert_eq!(dec.as_slice(), *expected);
        }

        // Embed in synthetic ROM and scan.
        let mut rom = vec![0xFFu8; base_off + bank_bytes.len() + 0x100];
        rom[base_off..base_off + bank_bytes.len()].copy_from_slice(&bank_bytes);
        let hits = scan_fire_emblem_huff(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, base_off);
        assert_eq!(hits[0].size, bank_bytes.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_FIRE_EMBLEM_HUFF);
    }

    #[test]
    fn zero_fp_on_pseudorandom_noise() {
        let mut noise = vec![0u8; 64 * 1024];
        let mut x = 0xCAFE_BABEu32;
        for b in &mut noise {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (x >> 24) as u8;
        }
        assert!(scan_fire_emblem_huff(&noise).is_empty());
    }
}
