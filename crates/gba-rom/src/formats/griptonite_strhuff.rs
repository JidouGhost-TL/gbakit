//! Griptonite Games / Amaze Entertainment Huffman String Table parser, symmetric writer, and
//! ROM scanner (`studio.griptonite-strhuff`).
//!
//! Verified from *The Sims: Bustin' Out* (`ASIE`) `FUN_080450a0` -> `FUN_0801f164`:
//! - `u32` `tree_bytes` at `+0`: byte offset from table base to the `u32` string-offset table.
//! - `[u16; (tree_bytes - 4) / 2]` at `+4`: binary Huffman tree stored as pairs of `u16` child
//!   entries. Values `< 0x100` are literal byte leaves (`0x00` terminates a string); values
//!   `>= 0x100` are internal nodes whose children live at `(node - 0x100) * 2` (bit 0) and
//!   `(node - 0x100) * 2 + 1` (bit 1). Decoding begins at root node `0x100`, consuming bits
//!   LSB-first from each byte.
//! - `[u32; count]` at `+tree_bytes`: strictly non-decreasing byte offsets relative to table base,
//!   where `count = (offsets[0] - tree_bytes) / 4`.
//! - Bit-packed Huffman-encoded NUL-terminated strings starting at `+offsets[0]`.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_GRIPTONITE_STRHUFF};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum tree byte size (`4` header + at least `8` u16 entries = `20` bytes).
const MIN_TREE_BYTES: usize = 20;

/// Maximum tree byte size (`2048` bytes = 1022 u16 nodes = 511 internal nodes).
const MAX_TREE_BYTES: usize = 2048;

/// Minimum number of strings required for ROM scanner acceptance (eliminates tiny false hits).
const MIN_SCAN_STRINGS: usize = 32;

/// Maximum number of strings in a single table.
const MAX_STRINGS: usize = 65_536;

/// Maximum decoded byte length of a single string.
const MAX_STRING_LEN: usize = 4096;

/// Parsed Griptonite Huffman String Table (`studio.griptonite-strhuff`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteStrHuffAsset {
    /// Raw table bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Byte offset from table base to the `u32` string offset table.
    pub tree_bytes: usize,
    /// Number of strings indexed by the table.
    pub string_count: usize,
    /// Exact consumed byte length (table header + tree + offset table + bit-packed string pool).
    pub consumed_end: usize,
}

impl GriptoniteStrHuffAsset {
    /// Exact consumed byte length of this table.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode the string at zero-based `index`.
    pub fn decode_string(&self, index: usize) -> Result<Vec<u8>> {
        if index >= self.string_count {
            return Err(Error::InvalidField {
                what: "griptonite_strhuff_index",
                value: index as u64,
            });
        }
        let num_u16 = (self.tree_bytes - 4) / 2;
        let mut nodes = Vec::with_capacity(num_u16);
        for i in 0..num_u16 {
            nodes.push(u16_at(&self.raw, 4 + i * 2)?);
        }
        let str_off = u32_at(&self.raw, self.tree_bytes + index * 4)? as usize;
        let (bytes, _) = decode_one_string(&self.raw, &nodes, str_off)?;
        Ok(bytes)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_tree_acyclic(nodes: &[u16]) -> Result<()> {
    let num_pairs = nodes.len() / 2;
    let max_node = 0x100usize + num_pairs;
    let mut leaves = 0usize;
    let mut internals = 0usize;
    let mut has_nul = false;

    for &n in nodes {
        if usize::from(n) >= max_node {
            return Err(Error::Malformed(
                "griptonite_strhuff: node index out of bounds".into(),
            ));
        }
        if n >= 0x100 {
            internals += 1;
        } else {
            leaves += 1;
            if n == 0 {
                has_nul = true;
            }
        }
    }
    if internals < 4 || leaves < 8 || !has_nul {
        return Err(Error::Malformed(
            "griptonite_strhuff: degenerate Huffman tree".into(),
        ));
    }

    Ok(())
}

fn decode_one_string(slice: &[u8], nodes: &[u16], start_off: usize) -> Result<(Vec<u8>, usize)> {
    if start_off >= slice.len() {
        return Err(Error::Truncated {
            offset: start_off,
            needed: 1,
            available: 0,
        });
    }
    let mut pos = start_off;
    let mut bit: u8 = 0;
    let mut byte = slice[pos];
    let mut out = Vec::new();

    for _ in 0..MAX_STRING_LEN {
        let mut node: u16 = 0x100;
        let mut steps = 0usize;
        while node >= 0x100 {
            let idx = usize::from(node - 0x100) * 2 + usize::from((byte >> bit) & 1);
            bit += 1;
            if bit == 8 {
                bit = 0;
                pos += 1;
                if pos < slice.len() {
                    byte = slice[pos];
                } else if idx >= nodes.len() || nodes[idx] >= 0x100 {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
            }
            if idx >= nodes.len() {
                return Err(Error::Malformed(
                    "griptonite_strhuff: tree index out of bounds".into(),
                ));
            }
            node = nodes[idx];
            steps += 1;
            if steps > 64 {
                return Err(Error::Malformed(
                    "griptonite_strhuff: code length exceeds 64 bits".into(),
                ));
            }
        }
        if node == 0 {
            let end_pos = pos + usize::from(bit > 0);
            return Ok((out, end_pos));
        }
        out.push(node as u8);
    }

    Err(Error::Malformed(
        "griptonite_strhuff: string exceeded max length without NUL".into(),
    ))
}

fn is_text_byte(b: u8) -> bool {
    matches!(b, 0x09 | 0x0A | 0x0D | 0x20..=0x7E | 0xA0..=0xFF)
}

/// Parse and strictly validate a Griptonite Huffman String Table starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<GriptoniteStrHuffAsset> {
    parse_with_min_strings(slice, 1)
}

fn parse_with_min_strings(slice: &[u8], min_strings: usize) -> Result<GriptoniteStrHuffAsset> {
    if slice.len() < MIN_TREE_BYTES + 16 {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_TREE_BYTES + 16,
            available: slice.len(),
        });
    }
    let tree_bytes = u32_at(slice, 0)? as usize;
    if !(MIN_TREE_BYTES..=MAX_TREE_BYTES).contains(&tree_bytes) || (tree_bytes & 3) != 0 {
        return Err(Error::InvalidField {
            what: "griptonite_strhuff_tree_bytes",
            value: tree_bytes as u64,
        });
    }
    if tree_bytes + 8 > slice.len() {
        return Err(Error::Truncated {
            offset: tree_bytes,
            needed: 8,
            available: slice.len().saturating_sub(tree_bytes),
        });
    }

    let num_u16 = (tree_bytes - 4) / 2;
    if num_u16 < 8 || (num_u16 & 1) != 0 {
        return Err(Error::Malformed(
            "griptonite_strhuff: invalid tree node count".into(),
        ));
    }
    let mut nodes = Vec::with_capacity(num_u16);
    for i in 0..num_u16 {
        nodes.push(u16_at(slice, 4 + i * 2)?);
    }
    validate_tree_acyclic(&nodes)?;

    let first_off = u32_at(slice, tree_bytes)? as usize;
    if first_off <= tree_bytes || !(first_off - tree_bytes).is_multiple_of(4) {
        return Err(Error::InvalidField {
            what: "griptonite_strhuff_first_off",
            value: first_off as u64,
        });
    }
    let count = (first_off - tree_bytes) / 4;
    if count < min_strings || count > MAX_STRINGS {
        return Err(Error::InvalidField {
            what: "griptonite_strhuff_count",
            value: count as u64,
        });
    }
    if first_off >= slice.len() {
        return Err(Error::Truncated {
            offset: first_off,
            needed: 1,
            available: 0,
        });
    }

    let mut prev = first_off;
    for i in 1..count {
        let cur = u32_at(slice, tree_bytes + i * 4)? as usize;
        if cur < prev || cur >= slice.len() {
            return Err(Error::Malformed(
                "griptonite_strhuff: non-monotonic or out-of-bounds string offset".into(),
            ));
        }
        prev = cur;
    }

    // Sample strings across the table and verify exact end from the last string.
    let sample_indices = [
        0,
        1.min(count - 1),
        2.min(count - 1),
        count / 2,
        count - 1,
    ];
    let mut total_chars = 0usize;
    let mut printable_chars = 0usize;
    let mut end_pos = 0usize;
    for &idx in &sample_indices {
        let so = u32_at(slice, tree_bytes + idx * 4)? as usize;
        let (decoded, end) = decode_one_string(slice, &nodes, so)?;
        total_chars += decoded.len();
        printable_chars += decoded.iter().filter(|&&b| is_text_byte(b)).count();
        if idx == count - 1 {
            end_pos = end;
        }
    }

    if total_chars > 0 && printable_chars * 10 < total_chars * 6 {
        return Err(Error::Malformed(
            "griptonite_strhuff: decoded sample is not plausible text".into(),
        ));
    }
    if end_pos <= first_off || end_pos > slice.len() {
        return Err(Error::Malformed(
            "griptonite_strhuff: invalid consumed end".into(),
        ));
    }

    Ok(GriptoniteStrHuffAsset {
        raw: slice[..end_pos].to_vec(),
        tree_bytes,
        string_count: count,
        consumed_end: end_pos,
    })
}

/// Scan a GBA ROM image for pointer-referenced Griptonite Huffman String Tables.
pub fn scan_griptonite_strhuff(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 256 {
        return found;
    }

    let rom_end_addr = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut ptrs = BTreeSet::new();
    let mut off = 0usize;
    while off + 4 <= rom.len() {
        let Ok(val) = u32_at(rom, off) else {
            break;
        };
        if val >= ROM_BUS_BASE + (HEADER_SIZE as u32) && val < rom_end_addr && (val & 3) == 0 {
            let target = (val - ROM_BUS_BASE) as usize;
            if target + 64 <= rom.len() {
                ptrs.insert(target);
            }
        }
        off += 4;
    }

    let mut last_end = 0usize;
    for target in ptrs {
        if target < last_end {
            continue;
        }
        if let Ok(asset) = parse_with_min_strings(&rom[target..], MIN_SCAN_STRINGS) {
            if asset.consumed_end >= 256 {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_GRIPTONITE_STRHUFF,
                    subkind: "griptonite-strhuff",
                    offset: target,
                    size: asset.consumed_end,
                });
                last_end = target.saturating_add(asset.consumed_end);
            }
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_strhuff(strings: &[&[u8]]) -> Vec<u8> {
        // Build a simple fixed 4-bit Huffman tree for 16 symbols:
        // NUL, ' ', 'A', 'B', 'C', 'D', 'E', 'H', 'I', 'L', 'O', 'R', 'S', 'T', '!', '\n'
        let alphabet: [u8; 16] = [
            0x00, b' ', b'A', b'B', b'C', b'D', b'E', b'H', b'I', b'L', b'O', b'R', b'S', b'T',
            b'!', b'\n',
        ];
        // Complete binary tree of 15 internal pairs (0..14) -> 16 leaves at depth 4.
        // Pair p (0..7): children 0x100 + 2*p + 1, 0x100 + 2*p + 2
        // Pair p (7..15): leaves alphabet[2*(p-7)], alphabet[2*(p-7)+1]
        let mut nodes = Vec::with_capacity(30);
        for p in 0..7u16 {
            nodes.push(0x100 + 2 * p + 1);
            nodes.push(0x100 + 2 * p + 2);
        }
        for p in 0..8usize {
            nodes.push(u16::from(alphabet[p * 2]));
            nodes.push(u16::from(alphabet[p * 2 + 1]));
        }
        let tree_bytes = 4 + nodes.len() * 2; // 64 bytes (4-byte aligned)
        let pool_start = tree_bytes + strings.len() * 4;

        let mut offsets = Vec::with_capacity(strings.len());
        let mut pool = Vec::new();
        for &s in strings {
            offsets.push((pool_start + pool.len()) as u32);
            let mut cur_byte = 0u8;
            let mut bit = 0u8;
            for &ch in s.iter().chain(std::iter::once(&0u8)) {
                let sym = alphabet.iter().position(|&a| a == ch).expect("in alphabet") as u8;
                // Emit 4 bits MSB-to-LSB of sym into LSB-first bitstream
                for shift in (0..4).rev() {
                    if ((sym >> shift) & 1) != 0 {
                        cur_byte |= 1 << bit;
                    }
                    bit += 1;
                    if bit == 8 {
                        pool.push(cur_byte);
                        cur_byte = 0;
                        bit = 0;
                    }
                }
            }
            if bit > 0 {
                pool.push(cur_byte);
            }
        }

        let mut out = Vec::new();
        out.extend_from_slice(&(tree_bytes as u32).to_le_bytes());
        for n in nodes {
            out.extend_from_slice(&n.to_le_bytes());
        }
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        out.extend_from_slice(&pool);
        out
    }

    #[test]
    fn roundtrip_decode_and_scan_griptonite_strhuff() {
        let mut strs: Vec<&[u8]> = Vec::new();
        for i in 0..40 {
            strs.push(if i % 2 == 0 {
                b"HELLO THERE!"
            } else {
                b"START BATTLE\n"
            });
        }
        let table = build_synthetic_strhuff(&strs);
        let parsed = parse(&table).expect("parse");
        assert_eq!(parsed.string_count, 40);
        assert_eq!(parsed.consumed_end(), table.len());
        assert_eq!(parsed.decode_string(0).unwrap(), b"HELLO THERE!");
        assert_eq!(parsed.decode_string(1).unwrap(), b"START BATTLE\n");
        assert_eq!(parsed.to_bytes().unwrap(), table);

        let mut rom = vec![0u8; 0x300];
        let tbl_off = rom.len();
        rom.extend_from_slice(&table);
        rom[0x200..0x204].copy_from_slice(&(ROM_BUS_BASE + tbl_off as u32).to_le_bytes());

        let hits = scan_griptonite_strhuff(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, tbl_off);
        assert_eq!(hits[0].size, table.len());
    }

    #[test]
    fn rejects_noise() {
        let noise: Vec<u8> = (0..4096usize)
            .map(|i| ((i.wrapping_mul(1103515245).wrapping_add(12345)) >> 16) as u8)
            .collect();
        assert!(scan_griptonite_strhuff(&noise).is_empty());
    }
}
