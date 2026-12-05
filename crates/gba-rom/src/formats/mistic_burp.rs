//! Mistic Software hierarchical `Burp` VFS archive parser, leaf decoder, symmetric writer,
//! and ROM scanner (`studio.mistic-burp`).
//!
//! ## Binary Layout (little-endian)
//! - Archive header (8 bytes):
//!   - `+0x00..+0x04`: magic `"Burp"` (`42 75 72 70`)
//!   - `+0x04..+0x08`: `count` (`u32 LE`, `1 <= count <= 4096`)
//! - TOC (`count` × 20-byte entries starting at `+0x08`):
//!   - `+0x00`: `uncomp_size` (`u32 LE`)
//!   - `+0x04`: `comp_size` (`u32 LE`)
//!   - `+0x08`: `reserved` (`u32 LE`, always `0`)
//!   - `+0x0C`: `rel_offset` (`u32 LE`, relative to this `Burp` header; `entry[0].rel_offset == 8 + count * 20`)
//!   - `+0x10`: `flags` (`u8`: `0`/`1`/`8` raw or nested `Burp`, `4` Raw DEFLATE, `5` `RNC\x02`, `6` raw/LZ77, `7` BIOS Huff+LZ77)
//!   - `+0x11..+0x14`: `pad` (`[u8; 3]`, always `[0, 0, 0]`)

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{decode_huffman, decode_lz77, decode_rnc2, MAGIC_RNC2, RNC2_HEADER_LEN};

use super::{DetectedFormatExtent, FORMAT_ID_MISTIC_BURP};
use crate::HEADER_SIZE;

/// 4-byte ASCII magic at the start of a Mistic Software `Burp` VFS archive.
pub const BURP_MAGIC: &[u8; 4] = b"Burp";

/// Byte length of the `Burp` archive header (`magic` + `count`).
pub const BURP_HEADER_LEN: usize = 8;

/// Byte length of each `Burp` TOC entry.
pub const BURP_TOC_ENTRY_LEN: usize = 20;

/// Maximum number of TOC entries allowed in a single `Burp` header.
pub const BURP_MAX_ENTRIES: usize = 4096;

/// Maximum recursion depth for nested `Burp` sub-archives.
pub const BURP_MAX_DEPTH: usize = 8;

/// Maximum uncompressed payload size allowed for a single leaf decode (4 MiB).
pub const BURP_MAX_UNCOMP_SIZE: usize = 0x0040_0000;

/// Flag `0`: uncompressed direct ROM payload (or nested `Burp` sub-archive).
pub const BURP_FLAG_RAW_ROM: u8 = 0;
/// Flag `1`: uncompressed DMA3-copied payload.
pub const BURP_FLAG_RAW_DMA: u8 = 1;
/// Flag `4`: RFC 1951 raw DEFLATE stream (no zlib/gzip wrapper).
pub const BURP_FLAG_DEFLATE: u8 = 4;
/// Flag `5`: Rob Northen Compression Method 2 (`RNC\x02`).
pub const BURP_FLAG_RNC2: u8 = 5;
/// Flag `6`: legacy direct ROM pointer or GBA BIOS LZ77 (`SWI 0x11`).
pub const BURP_FLAG_RAW_ALT6: u8 = 6;
/// Flag `7`: chained GBA BIOS Huffman (`SWI 0x13`) -> LZ77 (`SWI 0x11`).
pub const BURP_FLAG_HUFF_LZ77: u8 = 7;
/// Flag `8`: uncompressed direct ROM payload.
pub const BURP_FLAG_RAW_ALT8: u8 = 8;

/// One 20-byte TOC record inside a `Burp` archive header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BurpTocEntry {
    /// Uncompressed payload size in bytes.
    pub uncomp_size: u32,
    /// Stored (compressed) payload size in bytes.
    pub comp_size: u32,
    /// Reserved field (always `0`).
    pub reserved: u32,
    /// Payload byte offset relative to the containing `Burp` header.
    pub rel_offset: u32,
    /// Compression / load mode flag (`+0x10`).
    pub flags: u8,
}

/// One resolved leaf entry in a (potentially nested) `Burp` archive tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BurpLeafEntry {
    /// Index of this entry within its immediate parent `Burp` TOC.
    pub index: usize,
    /// Uncompressed payload size in bytes.
    pub uncomp_size: u32,
    /// Stored (compressed) payload size in bytes.
    pub comp_size: u32,
    /// Payload byte offset relative to its immediate parent `Burp` header.
    pub rel_offset: u32,
    /// Payload byte offset relative to the top-level `Burp` archive start.
    pub abs_offset: usize,
    /// Compression / load mode flag (`+0x10`).
    pub flags: u8,
    /// Nesting depth (`0` for top-level leaves).
    pub depth: usize,
}

/// Parsed Mistic Software `Burp` VFS archive with verified recursive leaf table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurpArchive {
    /// Top-level 20-byte TOC entries.
    pub entries: Vec<BurpTocEntry>,
    /// All recursively resolved leaf entries across nested `Burp` sub-archives.
    pub leaves: Vec<BurpLeafEntry>,
    /// Exact raw archive bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length of this archive.
    pub consumed_end: usize,
}

impl BurpArchive {
    /// Exact consumed byte length of this `Burp` archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Return the raw (stored) payload slice for a resolved leaf entry.
    #[must_use]
    pub fn leaf_raw_bytes(&self, leaf: &BurpLeafEntry) -> Option<&[u8]> {
        let end = leaf.abs_offset.checked_add(leaf.comp_size as usize)?;
        self.raw.get(leaf.abs_offset..end)
    }

    /// Decode a single resolved leaf entry into its uncompressed bytes.
    pub fn decode_leaf(&self, leaf: &BurpLeafEntry) -> Result<Vec<u8>> {
        let blob = self.leaf_raw_bytes(leaf).ok_or(Error::InvalidField {
            what: "burp_leaf_extent_out_of_bounds",
            value: leaf.abs_offset as u64,
        })?;
        decode_burp_payload(blob, leaf.flags, leaf.uncomp_size as usize)
    }

    /// Serialize this archive back into its exact original binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

#[inline]
const fn is_valid_burp_flag(flag: u8) -> bool {
    matches!(
        flag,
        BURP_FLAG_RAW_ROM
            | BURP_FLAG_RAW_DMA
            | BURP_FLAG_DEFLATE
            | BURP_FLAG_RNC2
            | BURP_FLAG_RAW_ALT6
            | BURP_FLAG_HUFF_LZ77
            | BURP_FLAG_RAW_ALT8
    )
}

/// Strictly validate a `Burp` archive header and TOC starting at `data[0]`.
///
/// Returns `(entry_count, total_archive_size)` on success.
pub fn validate_burp_header(data: &[u8]) -> Result<(usize, usize)> {
    const MIN_LEN: usize = BURP_HEADER_LEN + BURP_TOC_ENTRY_LEN;
    if data.len() < MIN_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_LEN,
            available: data.len(),
        });
    }
    if &data[..4] != BURP_MAGIC {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*BURP_MAGIC),
            found: u32::from_be_bytes([data[0], data[1], data[2], data[3]]),
        });
    }

    let count = u32_at(data, 4)? as usize;
    if count == 0 || count > BURP_MAX_ENTRIES {
        return Err(Error::InvalidField {
            what: "burp_entry_count",
            value: count as u64,
        });
    }
    let toc_bytes = count
        .checked_mul(BURP_TOC_ENTRY_LEN)
        .ok_or(Error::InvalidField {
            what: "burp_toc_bytes_overflow",
            value: count as u64,
        })?;
    let toc_end = BURP_HEADER_LEN
        .checked_add(toc_bytes)
        .ok_or(Error::InvalidField {
            what: "burp_toc_end_overflow",
            value: toc_bytes as u64,
        })?;
    if toc_end > data.len() {
        return Err(Error::Truncated {
            offset: BURP_HEADER_LEN,
            needed: toc_bytes,
            available: data.len().saturating_sub(BURP_HEADER_LEN),
        });
    }

    // Entry 0 must start immediately after the TOC (`rel_offset == 8 + count * 20`).
    let e0_rel = u32_at(data, BURP_HEADER_LEN + 12)? as usize;
    if e0_rel != toc_end {
        return Err(Error::InvalidField {
            what: "burp_entry0_rel_offset",
            value: e0_rel as u64,
        });
    }

    let mut prev_off = toc_end;
    let mut max_end = toc_end;

    for i in 0..count {
        let rec = BURP_HEADER_LEN + i * BURP_TOC_ENTRY_LEN;
        let u_sz = u32_at(data, rec)?;
        let c_sz = u32_at(data, rec + 4)?;
        let reserved = u32_at(data, rec + 8)?;
        let rel_off = u32_at(data, rec + 12)? as usize;
        let flg_word = u32_at(data, rec + 16)?;

        if reserved != 0 {
            return Err(Error::InvalidField {
                what: "burp_entry_reserved",
                value: u64::from(reserved),
            });
        }
        // High 24 bits (pad[0..3]) must be zero, low byte must be a known flag.
        if (flg_word >> 8) != 0 || !is_valid_burp_flag(flg_word as u8) {
            return Err(Error::InvalidField {
                what: "burp_entry_flags",
                value: u64::from(flg_word),
            });
        }
        let flags = flg_word as u8;

        if rel_off < prev_off {
            return Err(Error::InvalidField {
                what: "burp_entry_rel_offset_order",
                value: rel_off as u64,
            });
        }
        let entry_end = rel_off
            .checked_add(c_sz as usize)
            .ok_or(Error::InvalidField {
                what: "burp_entry_end_overflow",
                value: rel_off as u64,
            })?;
        if entry_end > data.len() {
            return Err(Error::Truncated {
                offset: rel_off,
                needed: c_sz as usize,
                available: data.len().saturating_sub(rel_off),
            });
        }

        if matches!(
            flags,
            BURP_FLAG_RAW_ROM | BURP_FLAG_RAW_DMA | BURP_FLAG_RAW_ALT8
        ) && u_sz != c_sz
        {
            return Err(Error::InvalidField {
                what: "burp_raw_size_mismatch",
                value: u64::from(u_sz),
            });
        }

        if flags == BURP_FLAG_RNC2
            && ((c_sz as usize) < RNC2_HEADER_LEN || data[rel_off..rel_off + 4] != MAGIC_RNC2)
        {
            return Err(Error::InvalidField {
                what: "burp_rnc2_entry_magic",
                value: rel_off as u64,
            });
        }

        prev_off = rel_off;
        if entry_end > max_end {
            max_end = entry_end;
        }
    }

    Ok((count, max_end))
}

fn decode_burp_payload(blob: &[u8], flags: u8, uncomp_size: usize) -> Result<Vec<u8>> {
    match flags {
        BURP_FLAG_RAW_ROM | BURP_FLAG_RAW_DMA | BURP_FLAG_RAW_ALT8 => {
            if blob.len() != uncomp_size {
                return Err(Error::Malformed(format!(
                    "Burp raw entry size mismatch: expected {uncomp_size}, got {}",
                    blob.len()
                )));
            }
            Ok(blob.to_vec())
        }
        BURP_FLAG_DEFLATE => {
            if uncomp_size > BURP_MAX_UNCOMP_SIZE {
                return Err(Error::ResourceLimit {
                    resource: "burp_deflate_decoded_bytes",
                    requested: uncomp_size as u64,
                    limit: BURP_MAX_UNCOMP_SIZE as u64,
                });
            }
            let out = miniz_oxide::inflate::decompress_to_vec_with_limit(blob, uncomp_size)
                .map_err(|err| Error::Malformed(format!("Burp raw DEFLATE error: {err:?}")))?;
            if out.len() != uncomp_size {
                return Err(Error::Malformed(format!(
                    "Burp raw DEFLATE size mismatch: expected {uncomp_size}, got {}",
                    out.len()
                )));
            }
            Ok(out)
        }
        BURP_FLAG_RNC2 => {
            if uncomp_size > BURP_MAX_UNCOMP_SIZE {
                return Err(Error::ResourceLimit {
                    resource: "burp_rnc2_decoded_bytes",
                    requested: uncomp_size as u64,
                    limit: BURP_MAX_UNCOMP_SIZE as u64,
                });
            }
            let outcome = decode_rnc2(blob, BURP_MAX_UNCOMP_SIZE)?;
            if outcome.bytes.len() != uncomp_size {
                return Err(Error::Malformed(format!(
                    "Burp RNC2 size mismatch: expected {uncomp_size}, got {}",
                    outcome.bytes.len()
                )));
            }
            Ok(outcome.bytes)
        }
        BURP_FLAG_RAW_ALT6 => {
            if blob.len() == uncomp_size {
                Ok(blob.to_vec())
            } else if blob.first() == Some(&0x10) {
                let outcome = decode_lz77(blob, BURP_MAX_UNCOMP_SIZE)?;
                if outcome.bytes.len() != uncomp_size {
                    return Err(Error::Malformed(format!(
                        "Burp alt6 LZ77 size mismatch: expected {uncomp_size}, got {}",
                        outcome.bytes.len()
                    )));
                }
                Ok(outcome.bytes)
            } else {
                Err(Error::InvalidField {
                    what: "burp_alt6_payload",
                    value: uncomp_size as u64,
                })
            }
        }
        BURP_FLAG_HUFF_LZ77 => {
            if uncomp_size > BURP_MAX_UNCOMP_SIZE {
                return Err(Error::ResourceLimit {
                    resource: "burp_huff_lz77_decoded_bytes",
                    requested: uncomp_size as u64,
                    limit: BURP_MAX_UNCOMP_SIZE as u64,
                });
            }
            let huff = decode_huffman(blob, BURP_MAX_UNCOMP_SIZE)?;
            let lz = decode_lz77(&huff.bytes, BURP_MAX_UNCOMP_SIZE)?;
            if lz.bytes.len() != uncomp_size {
                return Err(Error::Malformed(format!(
                    "Burp Huff+LZ77 size mismatch: expected {uncomp_size}, got {}",
                    lz.bytes.len()
                )));
            }
            Ok(lz.bytes)
        }
        other => Err(Error::InvalidField {
            what: "burp_unsupported_flag",
            value: u64::from(other),
        }),
    }
}

fn collect_leaves_recursive(
    archive: &[u8],
    base_offset: usize,
    count: usize,
    depth: usize,
    leaves: &mut Vec<BurpLeafEntry>,
) -> Result<()> {
    if depth > BURP_MAX_DEPTH {
        return Err(Error::ResourceLimit {
            resource: "burp_nesting_depth",
            requested: depth as u64,
            limit: BURP_MAX_DEPTH as u64,
        });
    }

    for i in 0..count {
        let rec = base_offset
            .checked_add(BURP_HEADER_LEN)
            .and_then(|v| v.checked_add(i * BURP_TOC_ENTRY_LEN))
            .ok_or(Error::InvalidField {
                what: "burp_toc_record_overflow",
                value: i as u64,
            })?;
        let u_sz = u32_at(archive, rec)?;
        let c_sz = u32_at(archive, rec + 4)?;
        let rel_off = u32_at(archive, rec + 12)?;
        let flags = archive[rec + 16];

        let abs_off = base_offset
            .checked_add(rel_off as usize)
            .ok_or(Error::InvalidField {
                what: "burp_abs_offset_overflow",
                value: u64::from(rel_off),
            })?;
        let abs_end = abs_off
            .checked_add(c_sz as usize)
            .ok_or(Error::InvalidField {
                what: "burp_abs_end_overflow",
                value: abs_off as u64,
            })?;
        if abs_end > archive.len() {
            return Err(Error::Truncated {
                offset: abs_off,
                needed: c_sz as usize,
                available: archive.len().saturating_sub(abs_off),
            });
        }

        if flags == BURP_FLAG_RAW_ROM
            && (c_sz as usize) >= BURP_HEADER_LEN + BURP_TOC_ENTRY_LEN
            && &archive[abs_off..abs_off + 4] == BURP_MAGIC
        {
            if let Ok((sub_count, sub_size)) = validate_burp_header(&archive[abs_off..abs_end]) {
                if sub_size <= c_sz as usize {
                    collect_leaves_recursive(archive, abs_off, sub_count, depth + 1, leaves)?;
                    continue;
                }
            }
        }

        // Verify every compressed leaf decodes cleanly so corrupt/FP trees are rejected.
        if !matches!(
            flags,
            BURP_FLAG_RAW_ROM | BURP_FLAG_RAW_DMA | BURP_FLAG_RAW_ALT8
        ) {
            let _ = decode_burp_payload(&archive[abs_off..abs_end], flags, u_sz as usize)?;
        }

        leaves.push(BurpLeafEntry {
            index: i,
            uncomp_size: u_sz,
            comp_size: c_sz,
            rel_offset: rel_off,
            abs_offset: abs_off,
            flags,
            depth,
        });
    }

    Ok(())
}

/// Fast structural detector for a Mistic Software `Burp` VFS archive at `data[0..]`.
#[must_use]
pub fn detect(data: &[u8]) -> bool {
    validate_burp_header(data).is_ok()
}

/// Parse and fully verify a Mistic Software `Burp` VFS archive starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<BurpArchive> {
    let (count, total_size) = validate_burp_header(data)?;
    let archive_slice = &data[..total_size];

    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let rec = BURP_HEADER_LEN + i * BURP_TOC_ENTRY_LEN;
        entries.push(BurpTocEntry {
            uncomp_size: u32_at(archive_slice, rec)?,
            comp_size: u32_at(archive_slice, rec + 4)?,
            reserved: u32_at(archive_slice, rec + 8)?,
            rel_offset: u32_at(archive_slice, rec + 12)?,
            flags: archive_slice[rec + 16],
        });
    }

    let mut leaves = Vec::with_capacity(count);
    collect_leaves_recursive(archive_slice, 0, count, 0, &mut leaves)?;

    Ok(BurpArchive {
        entries,
        leaves,
        raw: archive_slice.to_vec(),
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for all non-overlapping top-level Mistic Software `Burp` VFS archives.
pub fn scan_mistic_burp(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = BURP_HEADER_LEN + BURP_TOC_ENTRY_LEN;
    if rom.len() < HEADER_SIZE + min_len {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + min_len <= rom.len() {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == BURP_MAGIC) else {
            break;
        };
        let idx = pos + rel;
        if idx + min_len > rom.len() {
            break;
        }
        if let Ok((_, total_size)) = validate_burp_header(&rom[idx..]) {
            if let Ok(archive) = parse(&rom[idx..idx + total_size]) {
                let size = archive.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_MISTIC_BURP,
                    subkind: "mistic_burp",
                    offset: idx,
                    size,
                });
                pos = idx.saturating_add(size.max(4));
                continue;
            }
        }
        pos = idx.saturating_add(4);
    }

    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gba_compress::{encode_huffman_8bit, encode_lz77, encode_rnc2};

    /// Build a synthetic `Burp` archive from `(uncomp_size, flags, payload_bytes)` tuples.
    fn build_burp(items: &[(u32, u8, Vec<u8>)]) -> Vec<u8> {
        let count = items.len();
        let toc_end = BURP_HEADER_LEN + count * BURP_TOC_ENTRY_LEN;
        let mut out = Vec::new();
        out.extend_from_slice(BURP_MAGIC);
        out.extend_from_slice(&(count as u32).to_le_bytes());

        let mut rel = toc_end;
        let mut offsets = Vec::with_capacity(count);
        for (_, _, payload) in items {
            offsets.push(rel);
            rel += payload.len();
            while (rel & 3) != 0 {
                rel += 1;
            }
        }

        for ((u_sz, flags, payload), off) in items.iter().zip(&offsets) {
            out.extend_from_slice(&u_sz.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // reserved
            out.extend_from_slice(&(*off as u32).to_le_bytes());
            out.push(*flags);
            out.extend_from_slice(&[0u8; 3]);
        }

        for ((_, _, payload), &off) in items.iter().zip(&offsets) {
            while out.len() < off {
                out.push(0);
            }
            out.extend_from_slice(payload);
        }

        out
    }

    pub(crate) fn make_valid_mistic_burp() -> Vec<u8> {
        let raw_leaf = b"MISTIC_RAW_LEAF_PAYLOAD_01234567".to_vec();
        let deflate_plain = b"DEFLATE_REPEATED_BLOCK_DEFLATE_REPEATED_BLOCK_1234567890";
        let deflate_comp = miniz_oxide::deflate::compress_to_vec(deflate_plain, 6);
        let rnc_plain = b"RNC2_REPEATED_PATTERN_RNC2_REPEATED_PATTERN_ABCDEFGH";
        let rnc_comp = encode_rnc2(rnc_plain).unwrap();

        let huff_lz_plain = b"HUFF_LZ77_CHAIN_TEST_HUFF_LZ77_CHAIN_TEST_0123456789";
        let lz_stage = encode_lz77(huff_lz_plain).unwrap();
        let huff_lz_comp = encode_huffman_8bit(&lz_stage).unwrap();

        let inner = build_burp(&[
            (deflate_plain.len() as u32, BURP_FLAG_DEFLATE, deflate_comp),
            (rnc_plain.len() as u32, BURP_FLAG_RNC2, rnc_comp),
            (huff_lz_plain.len() as u32, BURP_FLAG_HUFF_LZ77, huff_lz_comp),
        ]);

        build_burp(&[
            (raw_leaf.len() as u32, BURP_FLAG_RAW_ROM, raw_leaf),
            (inner.len() as u32, BURP_FLAG_RAW_ROM, inner),
        ])
    }

    #[test]
    fn parses_nested_burp_and_decodes_all_compression_modes() {
        let raw = make_valid_mistic_burp();
        assert!(detect(&raw));
        let archive = parse(&raw).unwrap();
        assert_eq!(archive.entries.len(), 2);
        assert_eq!(archive.leaves.len(), 4);
        assert_eq!(archive.consumed_end(), raw.len());
        assert_eq!(archive.to_bytes().unwrap(), raw);

        // Leaf 0: depth 0 raw
        assert_eq!(archive.leaves[0].depth, 0);
        assert_eq!(archive.leaves[0].flags, BURP_FLAG_RAW_ROM);
        assert_eq!(
            archive.decode_leaf(&archive.leaves[0]).unwrap(),
            b"MISTIC_RAW_LEAF_PAYLOAD_01234567"
        );

        // Leaf 1: depth 1 raw DEFLATE
        assert_eq!(archive.leaves[1].depth, 1);
        assert_eq!(archive.leaves[1].flags, BURP_FLAG_DEFLATE);
        assert_eq!(
            archive.decode_leaf(&archive.leaves[1]).unwrap(),
            b"DEFLATE_REPEATED_BLOCK_DEFLATE_REPEATED_BLOCK_1234567890"
        );

        // Leaf 2: depth 1 RNC2
        assert_eq!(archive.leaves[2].depth, 1);
        assert_eq!(archive.leaves[2].flags, BURP_FLAG_RNC2);
        assert_eq!(
            archive.decode_leaf(&archive.leaves[2]).unwrap(),
            b"RNC2_REPEATED_PATTERN_RNC2_REPEATED_PATTERN_ABCDEFGH"
        );

        // Leaf 3: depth 1 BIOS Huff+LZ77
        assert_eq!(archive.leaves[3].depth, 1);
        assert_eq!(archive.leaves[3].flags, BURP_FLAG_HUFF_LZ77);
        assert_eq!(
            archive.decode_leaf(&archive.leaves[3]).unwrap(),
            b"HUFF_LZ77_CHAIN_TEST_HUFF_LZ77_CHAIN_TEST_0123456789"
        );
    }

    #[test]
    fn scanner_rejects_wylie_burp_false_positive_and_skips_nested_subarchives() {
        let mut rom = vec![0xEEu8; 0x1000];
        // Embed literal "Wylie Burp" text string (must be rejected with 0 FP)
        let fp = b"Hello Wylie Burp! How are you doing today, Wylie Burp?";
        rom[0x120..0x120 + fp.len()].copy_from_slice(fp);

        // Embed valid nested Burp archive at 0x300
        let archive = make_valid_mistic_burp();
        rom[0x300..0x300 + archive.len()].copy_from_slice(&archive);

        let hits = scan_mistic_burp(&rom);
        // Only the top-level archive at 0x300 should be reported (inner Burp is not double-counted)
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_MISTIC_BURP);
        assert_eq!(hits[0].offset, 0x300);
        assert_eq!(hits[0].size, archive.len());
    }

    #[test]
    fn rejects_malformed_truncated_and_excessive_nesting() {
        assert!(parse(&[]).is_err());
        assert!(parse(b"Burp").is_err());
        assert!(parse(b"Wylie Burp is not an archive at all!").is_err());

        // Zero count
        let mut zero_cnt = build_burp(&[(4, BURP_FLAG_RAW_ROM, vec![1, 2, 3, 4])]);
        zero_cnt[4..8].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse(&zero_cnt).is_err());

        // Non-zero reserved field
        let mut bad_res = build_burp(&[(4, BURP_FLAG_RAW_ROM, vec![1, 2, 3, 4])]);
        bad_res[16..20].copy_from_slice(&1u32.to_le_bytes());
        assert!(parse(&bad_res).is_err());

        // Bad entry 0 rel_offset
        let mut bad_rel = build_burp(&[(4, BURP_FLAG_RAW_ROM, vec![1, 2, 3, 4])]);
        bad_rel[20..24].copy_from_slice(&32u32.to_le_bytes());
        assert!(parse(&bad_rel).is_err());

        // Truncated payload
        let valid = make_valid_mistic_burp();
        assert!(parse(&valid[..valid.len() - 4]).is_err());

        // Excessive nesting depth (> BURP_MAX_DEPTH = 8)
        let mut nested = build_burp(&[(4, BURP_FLAG_RAW_ROM, vec![1, 2, 3, 4])]);
        for _ in 0..=BURP_MAX_DEPTH {
            nested = build_burp(&[(nested.len() as u32, BURP_FLAG_RAW_ROM, nested)]);
        }
        assert!(parse(&nested).is_err());
    }
}
