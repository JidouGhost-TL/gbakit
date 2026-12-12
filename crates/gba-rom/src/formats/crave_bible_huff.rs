//! Crave / 5000ft *Holy Bible* static binary-tree Huffman verse bank parser, decoder,
//! symmetric writer, and 0%-FP ROM scanner (`text.crave-bible-huff`).
//!
//! Binary layout (little-endian):
//! 1. **Static Huffman Tree (`0x154` = 340 bytes):**
//!    - 85 4-byte nodes (`[u16 left, u16 right]`), root at node index `84` (`+0x150`).
//!    - `(entry & 0x1000) != 0`: internal node, child index `entry & 0x0FFF` (`< 85`).
//!    - `(entry & 0x1000) == 0`: leaf node, output ASCII byte `entry & 0xFF`.
//! 2. **Contiguous Verse Bank:**
//!    - Sequence of verse records (with optional `0x00` alignment bytes between boundaries):
//!      - `+0x00`: `u8` `book` (`1..=66`)
//!      - `+0x01`: `u8` `testament` (`0x4F` `'O'` Old or `0x4E` `'N'` New)
//!      - `+0x02`: `u8` `chapter` (`1..=150`)
//!      - `+0x03`: `u8` `verse` (`1..=176`)
//!      - `+0x04`: `u16` `bit_count` (`1..=16384`)
//!      - `+0x06`: `[u8; (bit_count + 7) >> 3]` MSB-first Huffman bitstream


#[inline]
const fn invalid(what: &'static str) -> Error {
    Error::InvalidField { what, value: 0 }
}

use formatkit_core::{u16_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_CRAVE_BIBLE_HUFF};

/// Number of nodes in the static binary Huffman tree.
pub const TREE_NODE_COUNT: usize = 85;
/// Root node index (`+0x150` / 4).
pub const TREE_ROOT_INDEX: usize = 84;
/// Exact byte size of the static Huffman tree (`85 * 4 = 340 = 0x154`).
pub const TREE_BYTE_SIZE: usize = TREE_NODE_COUNT * 4;
/// Genesis 1:1 6-byte record header anchor (`book=1, 'O', chap=1, verse=1, bit_cnt=0x0450`).
const GENESIS_ANCHOR: &[u8; 6] = b"\x01\x4F\x01\x01\x50\x04";
/// Minimum consecutive valid verses required by the ROM scanner.
const MIN_SCAN_VERSES: usize = 1000;
/// Maximum Huffman bit count per verse.
const MAX_VERSE_BITS: u16 = 16384;
/// Maximum decoded ASCII characters per verse.
const MAX_VERSE_CHARS: usize = 4000;

/// Parsed 340-byte static binary Huffman tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraveBibleTree {
    /// 85 `(left, right)` node pairs; root is `nodes[84]`.
    pub nodes: [[u16; 2]; TREE_NODE_COUNT],
}

impl CraveBibleTree {
    /// Exact byte size (`340`).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        TREE_BYTE_SIZE
    }

    /// Parse a 340-byte static Huffman tree from `data`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < TREE_BYTE_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: TREE_BYTE_SIZE,
                available: data.len(),
            });
        }
        let mut nodes = [[0u16; 2]; TREE_NODE_COUNT];
        for (i, pair) in nodes.iter_mut().enumerate() {
            pair[0] = u16_at(data, i * 4)?;
            pair[1] = u16_at(data, i * 4 + 2)?;
        }
        let [c0, c1] = nodes[TREE_ROOT_INDEX];
        if (c0 & 0xF000) != 0x1000
            || (c1 & 0xF000) != 0x1000
            || ((c0 & 0x0FFF) as usize) >= TREE_NODE_COUNT
            || ((c1 & 0x0FFF) as usize) >= TREE_NODE_COUNT
        {
            return Err(invalid("crave-bible-huff invalid root node"));
        }
        Ok(Self { nodes })
    }

    /// Serialize back to exact 340-byte little-endian node table.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(TREE_BYTE_SIZE);
        for [l, r] in &self.nodes {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        Ok(out)
    }

    /// Decode a single verse bitstream (`bit_count` MSB-first bits) into printable ASCII.
    pub fn decode_bits(&self, bits: &[u8], bit_count: u16) -> Option<String> {
        let bit_cnt = bit_count as usize;
        if bit_cnt == 0 || bit_count > MAX_VERSE_BITS {
            return None;
        }
        let byte_len = (bit_cnt + 7) >> 3;
        if bits.len() < byte_len {
            return None;
        }

        let mut out = Vec::with_capacity(bit_cnt / 4);
        let mut bpos = 0usize;
        let mut cur_byte = bits[bpos];
        bpos += 1;
        let mut bits_read = 0usize;

        while bits_read < bit_cnt && out.len() <= MAX_VERSE_CHARS {
            let mut node_idx = TREE_ROOT_INDEX;
            let mut steps = 0usize;
            loop {
                if bits_read >= bit_cnt {
                    return None;
                }
                let bit = ((cur_byte >> 7) & 1) as usize;
                let val = self.nodes[node_idx][bit];
                bits_read += 1;
                if (bits_read & 7) == 0 {
                    if bits_read < bit_cnt {
                        cur_byte = bits[bpos];
                        bpos += 1;
                    }
                } else {
                    cur_byte = (cur_byte & 0x7F) << 1;
                }
                if (val & 0x1000) == 0 {
                    let ch = (val & 0xFF) as u8;
                    if !((32..=126).contains(&ch) || matches!(ch, 9 | 10 | 13)) {
                        return None;
                    }
                    out.push(ch);
                    break;
                }
                let next_idx = (val & 0x0FFF) as usize;
                if next_idx >= TREE_NODE_COUNT {
                    return None;
                }
                node_idx = next_idx;
                steps += 1;
                if steps > 32 {
                    return None;
                }
            }
        }

        if bits_read != bit_cnt || out.is_empty() {
            return None;
        }
        String::from_utf8(out).ok()
    }
}

/// A single verse record inside a Crave Bible Huffman verse bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraveBibleVerse {
    /// Number of `0x00` alignment pad bytes immediately preceding this record.
    pub leading_zeros: usize,
    /// Book index (`1..=66`, Genesis..Revelation).
    pub book: u8,
    /// Testament ASCII marker (`b'O'` or `b'N'`).
    pub testament: u8,
    /// Chapter number (`1..=150`).
    pub chapter: u8,
    /// Verse number (`1..=176`).
    pub verse: u8,
    /// Exact Huffman bit count (`1..=16384`).
    pub bit_count: u16,
    /// Raw MSB-first Huffman bitstream (`(bit_count + 7) >> 3` bytes).
    pub bits: Vec<u8>,
}

impl CraveBibleVerse {
    /// Decode this verse's text using `tree`.
    #[must_use]
    pub fn decode_text(&self, tree: &CraveBibleTree) -> Option<String> {
        tree.decode_bits(&self.bits, self.bit_count)
    }

    /// Serialized byte length including `leading_zeros` and 6-byte header.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.leading_zeros + 6 + self.bits.len()
    }
}

/// Parsed contiguous Crave Bible Huffman verse bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraveBibleVerseBank {
    /// Ordered verse records.
    pub verses: Vec<CraveBibleVerse>,
    /// Exact consumed byte length.
    consumed_end: usize,
}

impl CraveBibleVerseBank {
    /// Exact consumed byte length of the verse bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Parse and Huffman-decode all consecutive verses in `data` using `tree`.
    pub fn parse_with_tree(data: &[u8], tree: &CraveBibleTree) -> Result<Self> {
        let mut verses = Vec::new();
        let mut pos = 0usize;
        let mut last_end = 0usize;
        let mut pending_zeros = 0usize;

        while pos + 6 <= data.len() {
            if let Some((v, rec_len)) = parse_one_verse(data, pos, pending_zeros, Some(tree)) {
                verses.push(v);
                pos += rec_len;
                last_end = pos;
                pending_zeros = 0;
            } else if data[pos] == 0 {
                pending_zeros += 1;
                pos += 1;
            } else {
                break;
            }
        }

        if verses.is_empty() {
            return Err(invalid("crave-bible-huff no valid verses decoded"));
        }

        Ok(Self {
            verses,
            consumed_end: last_end,
        })
    }

    /// Parse verse record framing without a Huffman tree (structural check only).
    pub fn parse_raw(data: &[u8]) -> Result<Self> {
        let mut verses = Vec::new();
        let mut pos = 0usize;
        let mut last_end = 0usize;
        let mut pending_zeros = 0usize;

        while pos + 6 <= data.len() {
            if let Some((v, rec_len)) = parse_one_verse(data, pos, pending_zeros, None) {
                verses.push(v);
                pos += rec_len;
                last_end = pos;
                pending_zeros = 0;
            } else if data[pos] == 0 {
                pending_zeros += 1;
                pos += 1;
            } else {
                break;
            }
        }

        if verses.is_empty() || last_end != data.len() {
            return Err(invalid("crave-bible-huff raw framing mismatch"));
        }

        Ok(Self {
            verses,
            consumed_end: last_end,
        })
    }

    /// Serialize back to exact byte-identical verse bank bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        for v in &self.verses {
            out.extend(std::iter::repeat_n(0u8, v.leading_zeros));
            out.push(v.book);
            out.push(v.testament);
            out.push(v.chapter);
            out.push(v.verse);
            out.extend_from_slice(&v.bit_count.to_le_bytes());
            out.extend_from_slice(&v.bits);
        }
        Ok(out)
    }
}

fn parse_one_verse(
    data: &[u8],
    off: usize,
    leading_zeros: usize,
    tree: Option<&CraveBibleTree>,
) -> Option<(CraveBibleVerse, usize)> {
    if off + 6 > data.len() {
        return None;
    }
    let book = data[off];
    let testament = data[off + 1];
    let chapter = data[off + 2];
    let verse = data[off + 3];
    let bit_count = u16::from_le_bytes([data[off + 4], data[off + 5]]);

    if !matches!(testament, b'O' | b'N')
        || bit_count == 0
        || bit_count > MAX_VERSE_BITS
        || !(1..=66).contains(&book)
        || !(1..=150).contains(&chapter)
        || !(1..=176).contains(&verse)
    {
        return None;
    }
    let byte_len = ((bit_count as usize) + 7) >> 3;
    if off + 6 + byte_len > data.len() {
        return None;
    }
    let bits = &data[off + 6..off + 6 + byte_len];
    if let Some(t) = tree {
        let _ = t.decode_bits(bits, bit_count)?;
    }

    Some((
        CraveBibleVerse {
            leading_zeros,
            book,
            testament,
            chapter,
            verse,
            bit_count,
            bits: bits.to_vec(),
        },
        6 + byte_len,
    ))
}

/// Find the 340-byte static Huffman tree preceding `verse_off` in `rom`.
fn find_tree_before(rom: &[u8], verse_off: usize, require_genesis: bool) -> Option<(usize, CraveBibleTree)> {
    if verse_off < TREE_BYTE_SIZE {
        return None;
    }
    let lo = verse_off.saturating_sub(0x4000) & !3;
    let hi = verse_off - TREE_BYTE_SIZE;
    let mut cand = lo;
    while cand < hi {
        let c0 = u16::from_le_bytes([rom[cand + 0x150], rom[cand + 0x151]]);
        let c1 = u16::from_le_bytes([rom[cand + 0x152], rom[cand + 0x153]]);
        if (c0 & 0xF000) == 0x1000
            && (c1 & 0xF000) == 0x1000
            && ((c0 & 0x0FFF) as usize) < TREE_NODE_COUNT
            && ((c1 & 0x0FFF) as usize) < TREE_NODE_COUNT
        {
            if let Ok(tree) = CraveBibleTree::parse(&rom[cand..cand + TREE_BYTE_SIZE]) {
                if let Some((v, _)) = parse_one_verse(rom, verse_off, 0, Some(&tree)) {
                    if let Some(text) = v.decode_text(&tree) {
                        if !require_genesis || text.contains("In the beginning") {
                            return Some((cand, tree));
                        }
                    }
                }
            }
        }
        cand += 4;
    }
    None
}

/// Validate a standalone `text.crave-bible-huff` slice (340-byte tree or framed verse bank)
/// with exact byte-identical `to_bytes()` round-trip.
pub fn validate_slice(slice: &[u8]) -> Result<()> {
    if slice.len() == TREE_BYTE_SIZE {
        let tree = CraveBibleTree::parse(slice)?;
        let repacked = tree.to_bytes()?;
        if repacked != slice {
            return Err(invalid("crave-bible-huff tree roundtrip mismatch"));
        }
        Ok(())
    } else {
        let bank = CraveBibleVerseBank::parse_raw(slice)?;
        let repacked = bank.to_bytes()?;
        if repacked != slice {
            return Err(invalid("crave-bible-huff verse bank roundtrip mismatch"));
        }
        Ok(())
    }
}

/// Validate a `text.crave-bible-huff` extent inside `rom` at `off..off + size`,
/// performing full Huffman decoding of every verse for verse banks and exact `to_bytes()` round-trip.
pub fn validate_in_rom(rom: &[u8], off: usize, size: usize) -> Result<()> {
    let slice = rom.get(off..off + size).ok_or(Error::Truncated {
        offset: off,
        needed: size,
        available: rom.len().saturating_sub(off),
    })?;
    if size == TREE_BYTE_SIZE {
        return validate_slice(slice);
    }
    if off < TREE_BYTE_SIZE {
        return Err(invalid(
            "crave-bible-huff Huffman tree not found before verse bank",
        ));
    }
    let lo = off.saturating_sub(0x4000) & !3;
    let hi = off - TREE_BYTE_SIZE;
    let mut cand = lo;
    while cand < hi {
        let c0 = u16::from_le_bytes([rom[cand + 0x150], rom[cand + 0x151]]);
        let c1 = u16::from_le_bytes([rom[cand + 0x152], rom[cand + 0x153]]);
        if (c0 & 0xF000) == 0x1000
            && (c1 & 0xF000) == 0x1000
            && ((c0 & 0x0FFF) as usize) < TREE_NODE_COUNT
            && ((c1 & 0x0FFF) as usize) < TREE_NODE_COUNT
        {
            if let Ok(tree) = CraveBibleTree::parse(&rom[cand..cand + TREE_BYTE_SIZE]) {
                if let Ok(bank) = CraveBibleVerseBank::parse_with_tree(slice, &tree) {
                    if bank.consumed_end() == size {
                        let repacked = bank.to_bytes()?;
                        if repacked == slice {
                            return Ok(());
                        }
                    }
                }
            }
        }
        cand += 4;
    }
    Err(invalid("crave-bible-huff verse bank validation failed"))
}

/// Scan a GBA ROM for the Crave / 5000ft *Holy Bible* static Huffman tree + verse bank (0.00% FP).
pub fn scan_crave_bible_huff(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let Some(pos0) = find_bytes(rom, GENESIS_ANCHOR) else {
        return Vec::new();
    };
    let Some((tree_off, tree)) = find_tree_before(rom, pos0, true) else {
        return Vec::new();
    };
    let Ok(bank) = CraveBibleVerseBank::parse_with_tree(&rom[pos0..], &tree) else {
        return Vec::new();
    };
    if bank.verses.len() < MIN_SCAN_VERSES {
        return Vec::new();
    }

    vec![
        DetectedFormatExtent {
            format_id: FORMAT_ID_CRAVE_BIBLE_HUFF,
            subkind: "huffman_tree",
            offset: tree_off,
            size: TREE_BYTE_SIZE,
        },
        DetectedFormatExtent {
            format_id: FORMAT_ID_CRAVE_BIBLE_HUFF,
            subkind: "verse_bank",
            offset: pos0,
            size: bank.consumed_end(),
        },
    ]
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

    /// Build a minimal valid 85-node binary Huffman tree with 4 leaf characters:
    /// 'A' (00), 'B' (01), 'C' (10), ' ' (11).
    pub(crate) fn make_synthetic_tree() -> CraveBibleTree {
        let mut nodes = [[0u16; 2]; TREE_NODE_COUNT];
        // Root at 84 -> left=82, right=83
        nodes[84] = [0x1000 | 82, 0x1000 | 83];
        // Node 82 -> left='A', right='B'
        nodes[82] = [b'A' as u16, b'B' as u16];
        // Node 83 -> left='C', right=' '
        nodes[83] = [b'C' as u16, b' ' as u16];
        CraveBibleTree { nodes }
    }

    fn encode_synthetic_verse(
        book: u8,
        testament: u8,
        chapter: u8,
        verse: u8,
        text: &[u8],
    ) -> Vec<u8> {
        let mut bits = Vec::new();
        let mut cur = 0u8;
        let mut nb = 0u8;
        let mut total_bits = 0u16;
        for &ch in text {
            let code = match ch {
                b'A' => 0b00,
                b'B' => 0b01,
                b'C' => 0b10,
                b' ' => 0b11,
                _ => panic!("unsupported synthetic char"),
            };
            for shift in [1u8, 0u8] {
                let b = (code >> shift) & 1;
                cur = (cur << 1) | b;
                nb += 1;
                total_bits += 1;
                if nb == 8 {
                    bits.push(cur);
                    cur = 0;
                    nb = 0;
                }
            }
        }
        if nb > 0 {
            bits.push(cur << (8 - nb));
        }
        let mut out = Vec::with_capacity(6 + bits.len());
        out.push(book);
        out.push(testament);
        out.push(chapter);
        out.push(verse);
        out.extend_from_slice(&total_bits.to_le_bytes());
        out.extend_from_slice(&bits);
        out
    }

    #[test]
    fn parses_decodes_and_roundtrips_tree_and_verse_bank() {
        let tree = make_synthetic_tree();
        let tree_bytes = tree.to_bytes().unwrap();
        assert_eq!(tree_bytes.len(), TREE_BYTE_SIZE);
        let parsed_tree = CraveBibleTree::parse(&tree_bytes).unwrap();
        assert_eq!(parsed_tree, tree);

        let mut bank_bytes = Vec::new();
        bank_bytes.extend_from_slice(&encode_synthetic_verse(1, b'O', 1, 1, b"ABC "));
        bank_bytes.push(0x00); // alignment pad byte between verses
        bank_bytes.extend_from_slice(&encode_synthetic_verse(1, b'O', 1, 2, b"CAB A"));

        let bank = CraveBibleVerseBank::parse_with_tree(&bank_bytes, &parsed_tree).unwrap();
        assert_eq!(bank.verses.len(), 2);
        assert_eq!(bank.consumed_end(), bank_bytes.len());
        assert_eq!(
            bank.verses[0].decode_text(&parsed_tree).as_deref(),
            Some("ABC ")
        );
        assert_eq!(
            bank.verses[1].decode_text(&parsed_tree).as_deref(),
            Some("CAB A")
        );
        assert_eq!(bank.verses[1].leading_zeros, 1);
        assert_eq!(bank.to_bytes().unwrap(), bank_bytes);

        // validate_in_rom on both tree and verse bank
        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x100..0x100 + TREE_BYTE_SIZE].copy_from_slice(&tree_bytes);
        rom[0x400..0x400 + bank_bytes.len()].copy_from_slice(&bank_bytes);
        assert!(validate_in_rom(&rom, 0x100, TREE_BYTE_SIZE).is_ok());
        assert!(validate_in_rom(&rom, 0x400, bank_bytes.len()).is_ok());
    }

    #[test]
    fn rejects_invalid_tree_and_non_ascii_leaf() {
        let bad_tree = vec![0u8; TREE_BYTE_SIZE];
        assert!(CraveBibleTree::parse(&bad_tree).is_err());

        let mut tree = make_synthetic_tree();
        tree.nodes[82][0] = 0x0001; // non-printable control char
        let verse_bytes = encode_synthetic_verse(1, b'O', 1, 1, b"A");
        assert!(CraveBibleVerseBank::parse_with_tree(&verse_bytes, &tree).is_err());
    }
}
