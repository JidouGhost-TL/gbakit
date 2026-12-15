//! Camelot GBA Master Asset Archive (`studio.camelot-archive`) and standalone
//! Camelot LZ stream (`compress.camelot-lz`) parser, symmetric writer, and ROM scanner.
//!
//! ## Master Asset Table Layout
//! Located at a 4-byte-aligned ROM offset `T`:
//! - `u32[0] == 0x0800_0000` (ROM base)
//! - `u32[1] == 0x0800_0000 + T` (self-pointer to table start)
//! - `u32[2] == 0x0800_0000 + T_end` (pointer to table end, `count = (T_end - T) / 4`)
//! - `T_end..T_end + 16`: 16-byte ASCII build timestamp `YYMMDDHHMMSS\n\x00\x00\x00`
//! - `u32[3..count]`: ROM pointers (`0x08xxxxxx`, or `0x[1-5]8xxxxxx` for localized entries
//!   where the top nibble encodes a 1-based language index, masked with `0x0FFF_FFFF`), or `0`
//!   for unused slots.
//!
//! After-table entries (`offset >= T_end + 16`) are packed sequentially and may be:
//! - Top-level Camelot Format 0 / Format 1 / Format 2 compressed streams (`compress.camelot-lz`),
//! - Nested `u32` or `u16` offset-table sub-archives containing Format 0/1/2 or Raw Format 1
//!   (`DECOMP3`) streams, or
//! - Uncompressed BGR555 palettes, tile/map/script tables, or structured sprite banks.

use std::collections::BTreeSet;

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{
    decode_camelot_format1_raw_with_stats, decode_camelot_lz_with_stats, CamelotLzFormat,
    CamelotLzStats, CAMELOT_LZ_MAX_OUTPUT,
};

use super::{
    align_up_4, DetectedFormatExtent, FORMAT_ID_CAMELOT_ARCHIVE, FORMAT_ID_CAMELOT_DATA_BANK,
    FORMAT_ID_CAMELOT_SPRITE_BANK,
};
use crate::ROM_BUS_BASE;

/// Mask applied to Camelot master-table entries to strip localization flags in bits 28..31.
pub const CAMELOT_PTR_MASK: u32 = 0x0FFF_FFFF;

/// Length of the ASCII build timestamp trailer (`YYMMDDHHMMSS\n\x00\x00\x00`) at `T_end`.
pub const CAMELOT_TIMESTAMP_LEN: usize = 16;

/// Maximum number of slots accepted in a master table (guards against pathological sizes).
const MAX_MASTER_SLOTS: usize = 16_384;

/// Maximum number of entries accepted in a nested `u32`/`u16` sub-archive offset table.
const MAX_SUBARCHIVE_ENTRIES: usize = 4_096;

/// Parsed standalone Camelot LZ stream (`compress.camelot-lz`, Formats 0/1/2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotLzAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics and codec variant.
    pub stats: CamelotLzStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl CamelotLzAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this Camelot LZ stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_camelot_lz_with_stats(&self.raw, CAMELOT_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a standalone Camelot LZ (Format 0/1/2) stream at `slice[0]`.
pub fn parse_camelot_lz(slice: &[u8]) -> Result<CamelotLzAsset> {
    let (outcome, stats) = decode_camelot_lz_with_stats(slice, CAMELOT_LZ_MAX_OUTPUT)?;
    Ok(CamelotLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// A single non-zero pointer slot from the Camelot Master Asset Table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CamelotTableSlot {
    /// Zero-based index inside the master pointer table.
    pub index: usize,
    /// ROM-relative byte offset (`(raw_entry & 0x0FFF_FFFF) - 0x0800_0000`).
    pub rom_offset: usize,
    /// Upper-nibble localization flag (`raw_entry >> 28`; `0` for common, `1..=5` for localized).
    pub language_flags: u8,
}

/// Detected Camelot Master Asset Table metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotMasterTable {
    /// ROM offset `T` where the master pointer table starts.
    pub table_offset: usize,
    /// ROM offset `T_end` where the master pointer table ends (and the 16-byte timestamp starts).
    pub table_end: usize,
    /// Total number of 32-bit slots `(T_end - T) / 4`.
    pub entry_count: usize,
    /// 12-character ASCII build timestamp (`YYMMDDHHMMSS`).
    pub build_timestamp: String,
    /// Valid non-zero ROM-pointer slots.
    pub entries: Vec<CamelotTableSlot>,
}

/// Coarse payload classification for decoded or uncompressed Camelot archive entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CamelotPayloadKind {
    /// Empty payload.
    Empty,
    /// 16-color or 256-color BGR555 GBA palette (`bit 15 == 0`).
    PaletteBgr555,
    /// Thumb code overlay (high density of `push {.., lr}` + `pop {.., pc}`).
    ThumbCode,
    /// 16-bit GBA screenblock tilemap.
    Tilemap16Bit,
    /// 4bpp GBA tile data (`len % 32 == 0`).
    Tiles4bpp,
    /// Format 0 tileset or metatile/collision map data (`len % 64 == 0`).
    TilesOrMapData,
    /// Printable ASCII / script / text data.
    TextOrScript,
    /// Uncompressed entry beginning with a 16-color BGR555 palette + sprite/bg payload.
    PalettePrefixedAsset,
    /// Structured binary data (map headers, battle/animation tables, sub-containers).
    StructuredData,
}

/// A decoded compressed sub-entry inside a nested `u32`/`u16` Camelot sub-archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotSubEntry {
    /// Offset relative to the start of the enclosing sub-archive.
    pub rel_offset: usize,
    /// Exact compressed byte length consumed.
    pub compressed_size: usize,
    /// Exact decompressed byte length.
    pub decompressed_size: usize,
    /// Codec variant (`Format0`, `Format1`, `Format1Raw`, or `Format2`).
    pub format: CamelotLzFormat,
    /// Classified payload kind of the decompressed bytes.
    pub payload_kind: CamelotPayloadKind,
}

/// Parsed kind of a single after-table entry in a Camelot Master Asset Archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CamelotEntryKind {
    /// Top-level Format 0 / 1 / 2 compressed stream.
    Compressed {
        /// Codec variant.
        format: CamelotLzFormat,
        /// Exact compressed bytes consumed.
        compressed_size: usize,
        /// Exact decompressed byte length.
        decompressed_size: usize,
        /// Classified payload kind of the decompressed bytes.
        payload_kind: CamelotPayloadKind,
    },
    /// Nested `u32` or `u16` offset-table sub-archive containing compressed sub-entries.
    SubArchive {
        /// Offset-table entry width (`2` for `u16`, `4` for `u32`).
        offset_width: u8,
        /// Decoded compressed sub-entries inside this sub-archive.
        sub_entries: Vec<CamelotSubEntry>,
    },
    /// Uncompressed asset span (palette-prefixed sprite bank, tiles, maps, scripts, etc.).
    Uncompressed {
        /// Classified payload kind.
        payload_kind: CamelotPayloadKind,
    },
}

/// A single after-table archive entry within [`CamelotArchive`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotArchiveEntry {
    /// ROM-relative byte offset where this entry starts.
    pub rom_offset: usize,
    /// Archive-relative byte offset (`rom_offset - table_offset`).
    pub archive_offset: usize,
    /// Byte span in the archive (`next_offset - rom_offset`).
    pub span_size: usize,
    /// Parsed entry classification and codec metadata.
    pub kind: CamelotEntryKind,
}

/// Parsed Camelot Master Asset Archive (`studio.camelot-archive`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamelotArchive {
    /// Master pointer table metadata.
    pub master_table: CamelotMasterTable,
    /// Parsed after-table archive entries in ascending offset order.
    pub entries: Vec<CamelotArchiveEntry>,
    /// Exact consumed byte length (`archive_end - table_offset`).
    pub consumed_end: usize,
    /// Raw archive bytes (`table_offset..archive_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
}

impl CamelotArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Decompress a top-level compressed entry by its index in [`Self::entries`].
    pub fn decode_entry(&self, entry_index: usize) -> Result<Vec<u8>> {
        let entry = self.entries.get(entry_index).ok_or(Error::InvalidField {
            what: "Camelot archive entry index",
            value: entry_index as u64,
        })?;
        let end = entry
            .archive_offset
            .checked_add(entry.span_size)
            .filter(|&e| e <= self.raw.len())
            .ok_or(Error::Truncated {
                offset: entry.archive_offset,
                needed: entry.span_size,
                available: self.raw.len().saturating_sub(entry.archive_offset),
            })?;
        let span = &self.raw[entry.archive_offset..end];
        match &entry.kind {
            CamelotEntryKind::Compressed { .. } => {
                let (outcome, _) = decode_camelot_lz_with_stats(span, CAMELOT_LZ_MAX_OUTPUT)?;
                Ok(outcome.bytes)
            }
            CamelotEntryKind::Uncompressed { .. } | CamelotEntryKind::SubArchive { .. } => {
                Ok(span.to_vec())
            }
        }
    }

    /// Decompress a specific sub-entry inside a nested [`CamelotEntryKind::SubArchive`].
    pub fn decode_sub_entry(&self, entry_index: usize, sub_index: usize) -> Result<Vec<u8>> {
        let entry = self.entries.get(entry_index).ok_or(Error::InvalidField {
            what: "Camelot archive entry index",
            value: entry_index as u64,
        })?;
        let CamelotEntryKind::SubArchive { sub_entries, .. } = &entry.kind else {
            return Err(Error::InvalidField {
                what: "Camelot archive entry is not a sub-archive",
                value: entry_index as u64,
            });
        };
        let sub = sub_entries.get(sub_index).ok_or(Error::InvalidField {
            what: "Camelot sub-archive entry index",
            value: sub_index as u64,
        })?;
        let start = entry
            .archive_offset
            .checked_add(sub.rel_offset)
            .ok_or(Error::InvalidField {
                what: "Camelot sub-entry offset overflow",
                value: sub.rel_offset as u64,
            })?;
        let end = start
            .checked_add(sub.compressed_size)
            .filter(|&e| e <= self.raw.len())
            .ok_or(Error::Truncated {
                offset: start,
                needed: sub.compressed_size,
                available: self.raw.len().saturating_sub(start),
            })?;
        let slice = &self.raw[start..end];
        let outcome = match sub.format {
            CamelotLzFormat::Format1Raw => {
                decode_camelot_format1_raw_with_stats(slice, CAMELOT_LZ_MAX_OUTPUT)?.0
            }
            _ => decode_camelot_lz_with_stats(slice, CAMELOT_LZ_MAX_OUTPUT)?.0,
        };
        Ok(outcome.bytes)
    }
}

fn is_valid_timestamp(ts: &[u8]) -> bool {
    ts.len() == CAMELOT_TIMESTAMP_LEN
        && ts[..12].iter().all(|&b| b.is_ascii_digit())
        && ts[12..16] == *b"\n\x00\x00\x00"
}

/// Detect the Camelot GBA Master Asset Table in a ROM image with zero false positives.
///
/// Table header invariants at a 4-byte-aligned offset `T`:
/// - `u32[0] == 0x0800_0000`
/// - `u32[1] == 0x0800_0000 + T`
/// - `u32[2] == 0x0800_0000 + T_end`, with `T_end > T + 16`, `(T_end - T) % 4 == 0`,
///   and `T_end + 16 <= rom.len()`
/// - `rom[T_end..T_end + 16]` matches `YYMMDDHHMMSS\n\x00\x00\x00`
#[must_use]
pub fn find_camelot_master_table(rom: &[u8]) -> Option<CamelotMasterTable> {
    let rom_len = rom.len();
    if rom_len < 32 {
        return None;
    }

    let mut pos = 0usize;
    while pos + 16 <= rom_len {
        let p0 = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        if p0 == ROM_BUS_BASE {
            let p1 = u32::from_le_bytes([rom[pos + 4], rom[pos + 5], rom[pos + 6], rom[pos + 7]]);
            let expected_p1 = ROM_BUS_BASE.checked_add(u32::try_from(pos).ok()?);
            if Some(p1) == expected_p1 {
                let p2 = u32::from_le_bytes([
                    rom[pos + 8],
                    rom[pos + 9],
                    rom[pos + 10],
                    rom[pos + 11],
                ]);
                if p2 > p1.saturating_add(16) && ((p2 - p1) & 3) == 0 {
                    let t_end = (p2 - ROM_BUS_BASE) as usize;
                    let count = ((p2 - p1) / 4) as usize;
                    if count <= MAX_MASTER_SLOTS
                        && t_end
                            .checked_add(CAMELOT_TIMESTAMP_LEN)
                            .is_some_and(|e| e <= rom_len)
                    {
                        let ts = &rom[t_end..t_end + CAMELOT_TIMESTAMP_LEN];
                        if is_valid_timestamp(ts) {
                            let mut entries = Vec::new();
                            let rom_end_bus = ROM_BUS_BASE.saturating_add(rom_len as u32);
                            for idx in 0..count {
                                let word_off = pos + idx * 4;
                                let val = u32::from_le_bytes([
                                    rom[word_off],
                                    rom[word_off + 1],
                                    rom[word_off + 2],
                                    rom[word_off + 3],
                                ]);
                                if val == 0 {
                                    continue;
                                }
                                let language_flags = (val >> 28) as u8;
                                let addr = val & CAMELOT_PTR_MASK;
                                if addr >= ROM_BUS_BASE && addr < rom_end_bus {
                                    entries.push(CamelotTableSlot {
                                        index: idx,
                                        rom_offset: (addr - ROM_BUS_BASE) as usize,
                                        language_flags,
                                    });
                                }
                            }
                            let build_timestamp =
                                std::str::from_utf8(&ts[..12]).ok()?.to_string();
                            return Some(CamelotMasterTable {
                                table_offset: pos,
                                table_end: t_end,
                                entry_count: count,
                                build_timestamp,
                                entries,
                            });
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    None
}

fn classify_decompressed_payload(buf: &[u8], fmt: CamelotLzFormat) -> CamelotPayloadKind {
    let n = buf.len();
    if n == 0 {
        return CamelotPayloadKind::Empty;
    }

    // 1. BGR555 palette (32..=512 bytes, multiple of 32, bit 15 clear on all colors)
    if (32..=512).contains(&n) && n.is_multiple_of(32) {
        let mut all_valid = true;
        let mut nonzero = 0usize;
        for &chunk in buf.as_chunks::<2>().0 {
            let w = u16::from_le_bytes(chunk);
            if (w & 0x8000) != 0 {
                all_valid = false;
                break;
            }
            if w != 0 {
                nonzero += 1;
            }
        }
        if all_valid && nonzero >= n / 8 {
            return CamelotPayloadKind::PaletteBgr555;
        }
    }

    // 2. Thumb code overlay (push {.., lr} = 0xB5xx, pop {.., pc} = 0xBDxx)
    if n >= 256 && n.is_multiple_of(2) {
        let limit = n.min(4096);
        let mut push_lr = 0usize;
        let mut pop_pc = 0usize;
        for &chunk in buf[..limit].as_chunks::<2>().0 {
            let w = u16::from_le_bytes(chunk);
            if (w & 0xFF00) == 0xB500 {
                push_lr += 1;
            } else if (w & 0xFF00) == 0xBD00 {
                pop_pc += 1;
            }
        }
        if push_lr >= 3 && pop_pc >= 2 {
            return CamelotPayloadKind::ThumbCode;
        }
    }

    // 3. GBA 16-bit tilemap (2048 / 4096 / 8192 bytes, structured 10-bit tile runs)
    if matches!(n, 2048 | 4096 | 8192) && fmt != CamelotLzFormat::Format2 {
        let hw_count = n / 2;
        let mut pal_counts = [0usize; 16];
        let mut inc1 = 0usize;
        let mut prev = 0u16;
        for (i, &chunk) in buf.as_chunks::<2>().0.iter().enumerate() {
            let w = u16::from_le_bytes(chunk);
            pal_counts[usize::from(w >> 12)] += 1;
            if i > 0 && prev != 0 && w == prev.wrapping_add(1) {
                inc1 += 1;
            }
            prev = w;
        }
        let distinct_pals = pal_counts.iter().filter(|&&c| c > 0).count();
        pal_counts.sort_unstable_by(|a, b| b.cmp(a));
        let top4: usize = pal_counts.iter().take(4).sum();
        if distinct_pals <= 8 && top4 * 100 > hw_count * 92 && inc1 * 100 > hw_count * 15 {
            return CamelotPayloadKind::Tilemap16Bit;
        }
    }

    // 4. Format 2 (16-nibble MTF) -> 4bpp GBA tiles
    if fmt == CamelotLzFormat::Format2 && n.is_multiple_of(32) {
        return CamelotPayloadKind::Tiles4bpp;
    }

    // 5. Printable ASCII / script text
    if n >= 64 {
        let sample = &buf[..n.min(4096)];
        let printable = sample
            .iter()
            .filter(|&&b| (0x20..=0x7E).contains(&b) || matches!(b, 0 | 9 | 10 | 13))
            .count();
        if printable * 100 > sample.len() * 85 {
            return CamelotPayloadKind::TextOrScript;
        }
    }

    // 6. 4bpp tiles or Format 0 tiles/map data
    if n >= 256 && n.is_multiple_of(32) {
        if n.is_multiple_of(64) && fmt == CamelotLzFormat::Format0 {
            return CamelotPayloadKind::TilesOrMapData;
        }
        return CamelotPayloadKind::Tiles4bpp;
    }

    CamelotPayloadKind::StructuredData
}

fn classify_uncompressed_payload(buf: &[u8]) -> CamelotPayloadKind {
    if buf.is_empty() {
        return CamelotPayloadKind::Empty;
    }
    // Check leading 16-color BGR555 palette (32 bytes, all bit 15 clear, >= 4 non-zero entries)
    if buf.len() >= 32 {
        let mut all_valid = true;
        let mut nonzero = 0usize;
        for &chunk in buf[..32].as_chunks::<2>().0 {
            let w = u16::from_le_bytes(chunk);
            if (w & 0x8000) != 0 {
                all_valid = false;
                break;
            }
            if w != 0 {
                nonzero += 1;
            }
        }
        if all_valid && nonzero >= 4 {
            if buf.len() == 32 {
                return CamelotPayloadKind::PaletteBgr555;
            }
            return CamelotPayloadKind::PalettePrefixedAsset;
        }
    }
    if buf.len() >= 64 {
        let sample = &buf[..buf.len().min(4096)];
        let printable = sample
            .iter()
            .filter(|&&b| (0x20..=0x7E).contains(&b) || matches!(b, 0 | 9 | 10 | 13))
            .count();
        if printable * 100 > sample.len() * 85 {
            return CamelotPayloadKind::TextOrScript;
        }
    }
    CamelotPayloadKind::StructuredData
}

/// Detect a nested `u32` or `u16` offset-table sub-archive of Format 0/1/2 or Raw Format 1 (`DECOMP3`) streams.
fn try_parse_subarchive(chunk: &[u8]) -> Option<(u8, Vec<CamelotSubEntry>)> {
    let n = chunk.len();
    if n < 16 {
        return None;
    }

    for width in [4usize, 2usize] {
        let first = if width == 4 {
            u32_at(chunk, 0).ok()? as usize
        } else {
            usize::from(u16_at(chunk, 0).ok()?)
        };
        if first < width * 2 || !first.is_multiple_of(width) || first >= n {
            continue;
        }
        let cnt = first / width;
        if !(2..=MAX_SUBARCHIVE_ENTRIES).contains(&cnt) {
            continue;
        }

        let mut offs = Vec::with_capacity(cnt);
        let mut valid_set = BTreeSet::new();
        let mut prev_valid: Option<usize> = None;
        let mut monotonic = true;

        for i in 0..cnt {
            let o = if width == 4 {
                u32_at(chunk, i * 4).ok()? as usize
            } else {
                usize::from(u16_at(chunk, i * 2).ok()?)
            };
            offs.push(o);
            if o >= first && o < n {
                if let Some(prev) = prev_valid {
                    if o < prev {
                        monotonic = false;
                        break;
                    }
                }
                prev_valid = Some(o);
                valid_set.insert(o);
            }
        }
        if !monotonic || valid_set.len() < 2 {
            continue;
        }
        let valid_count = offs.iter().filter(|&&o| o >= first && o < n).count();
        if valid_count < (cnt / 2).max(2) {
            continue;
        }

        let uniq: Vec<usize> = valid_set.into_iter().collect();
        let mut decoded = Vec::new();
        for (i, &o) in uniq.iter().enumerate() {
            let nxt = uniq.get(i + 1).copied().unwrap_or(n);
            let span = nxt.saturating_sub(o);
            if span < 3 {
                continue;
            }
            let is_last = i + 1 == uniq.len();
            let sub_slice = &chunk[o..nxt];
            let mut ok = false;
            if sub_slice[0] <= 2 {
                if let Ok((out, stats)) =
                    decode_camelot_lz_with_stats(sub_slice, CAMELOT_LZ_MAX_OUTPUT)
                {
                    if out.bytes.len() >= 4 && (is_last || span.saturating_sub(out.consumed) <= 4) {
                        let payload_kind = classify_decompressed_payload(&out.bytes, stats.format);
                        decoded.push(CamelotSubEntry {
                            rel_offset: o,
                            compressed_size: out.consumed,
                            decompressed_size: out.bytes.len(),
                            format: stats.format,
                            payload_kind,
                        });
                        ok = true;
                    }
                }
            }
            if !ok {
                if let Ok((out, stats)) =
                    decode_camelot_format1_raw_with_stats(sub_slice, CAMELOT_LZ_MAX_OUTPUT)
                {
                    if out.bytes.len() >= 4 && (is_last || span.saturating_sub(out.consumed) <= 4) {
                        let payload_kind = classify_decompressed_payload(&out.bytes, stats.format);
                        decoded.push(CamelotSubEntry {
                            rel_offset: o,
                            compressed_size: out.consumed,
                            decompressed_size: out.bytes.len(),
                            format: stats.format,
                            payload_kind,
                        });
                    }
                }
            }
        }

        // Accept if >= 70% of unique sub-entries (and at least 2) decoded cleanly.
        if decoded.len() >= 2 && decoded.len() * 10 >= uniq.len() * 7 {
            return Some((width as u8, decoded));
        }
    }

    None
}

/// Compute the exact end offset (relative to `slice`) of the last after-table entry.
fn determine_last_entry_end(slice: &[u8], last_rel_off: usize) -> usize {
    let tail = &slice[last_rel_off..];
    if tail.is_empty() {
        return last_rel_off;
    }

    // 1. If the last entry is a valid top-level Format 0/1/2 compressed stream, use its exact
    //    4-byte-aligned end (if alignment padding bytes are 0x00/0xFF).
    if tail[0] <= 2 {
        if let Ok((out, _)) = decode_camelot_lz_with_stats(tail, CAMELOT_LZ_MAX_OUTPUT) {
            let raw_end = last_rel_off + out.consumed;
            let aligned = align_up_4(raw_end).min(slice.len());
            if slice[raw_end..aligned]
                .iter()
                .all(|&b| b == 0x00 || b == 0xFF)
            {
                return aligned;
            }
            return raw_end;
        }
    }

    // 2. If the last entry is a sub-archive, use the aligned end of its final decoded sub-entry.
    if let Some((_, subs)) = try_parse_subarchive(tail) {
        if let Some(max_sub_end) = subs
            .iter()
            .map(|s| s.rel_offset.saturating_add(s.compressed_size))
            .max()
        {
            let raw_end = (last_rel_off + max_sub_end).min(slice.len());
            let aligned = align_up_4(raw_end).min(slice.len());
            if slice[raw_end..aligned]
                .iter()
                .all(|&b| b == 0x00 || b == 0xFF)
            {
                return aligned;
            }
            return raw_end;
        }
    }

    // 3. Uncompressed final entry: strip trailing 0x00 or 0xFF padding runs (>= 16 bytes).
    let pad_byte = *slice.last().unwrap_or(&0);
    if pad_byte == 0x00 || pad_byte == 0xFF {
        let mut pad_start = slice.len();
        while pad_start > last_rel_off && slice[pad_start - 1] == pad_byte {
            pad_start -= 1;
        }
        if slice.len() - pad_start >= 16 {
            return align_up_4(pad_start.max(last_rel_off + 1)).min(slice.len());
        }
    }
    slice.len()
}

/// Parse a Camelot Master Asset Archive from a slice starting at the master table (`T`).
///
/// Because `u32[1]` stores the self-pointer `0x0800_0000 + T`, this parser is self-contained
/// and does not require access to the preceding ROM bytes.
pub fn parse(slice: &[u8]) -> Result<CamelotArchive> {
    if slice.len() < 32 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 32,
            available: slice.len(),
        });
    }

    let p0 = u32_at(slice, 0)?;
    if p0 != ROM_BUS_BASE {
        return Err(Error::InvalidField {
            what: "Camelot master table u32[0] ROM base",
            value: u64::from(p0),
        });
    }
    let p1 = u32_at(slice, 4)?;
    let p2 = u32_at(slice, 8)?;
    if p1 < ROM_BUS_BASE || ((p1 - ROM_BUS_BASE) & 3) != 0 {
        return Err(Error::InvalidField {
            what: "Camelot master table u32[1] self-pointer",
            value: u64::from(p1),
        });
    }
    if p2 <= p1.saturating_add(16) || ((p2 - p1) & 3) != 0 {
        return Err(Error::InvalidField {
            what: "Camelot master table u32[2] table_end",
            value: u64::from(p2),
        });
    }

    let table_offset = (p1 - ROM_BUS_BASE) as usize;
    let table_end = (p2 - ROM_BUS_BASE) as usize;
    let table_len = table_end - table_offset;
    let entry_count = table_len / 4;
    if entry_count > MAX_MASTER_SLOTS {
        return Err(Error::InvalidField {
            what: "Camelot master table entry count",
            value: entry_count as u64,
        });
    }

    let header_end = table_len
        .checked_add(CAMELOT_TIMESTAMP_LEN)
        .filter(|&e| e <= slice.len())
        .ok_or(Error::Truncated {
            offset: table_len,
            needed: CAMELOT_TIMESTAMP_LEN,
            available: slice.len().saturating_sub(table_len),
        })?;

    let ts = &slice[table_len..header_end];
    if !is_valid_timestamp(ts) {
        return Err(Error::InvalidField {
            what: "Camelot master table build timestamp",
            value: u64::from(u32_at(slice, table_len).unwrap_or(0)),
        });
    }
    let build_timestamp = std::str::from_utf8(&ts[..12])
        .map_err(|_| Error::InvalidField {
            what: "Camelot master table timestamp UTF-8",
            value: 0,
        })?
        .to_string();

    let max_rom_off = table_offset
        .checked_add(slice.len())
        .ok_or(Error::InvalidField {
            what: "Camelot archive end overflow",
            value: table_offset as u64,
        })?;
    let after_table_min = table_end
        .checked_add(CAMELOT_TIMESTAMP_LEN)
        .ok_or(Error::InvalidField {
            what: "Camelot after-table offset overflow",
            value: table_end as u64,
        })?;

    let mut table_entries = Vec::new();
    let mut after_offs_set = BTreeSet::new();
    for idx in 0..entry_count {
        let val = u32_at(slice, idx * 4)?;
        if val == 0 {
            continue;
        }
        let language_flags = (val >> 28) as u8;
        let addr = val & CAMELOT_PTR_MASK;
        if addr >= ROM_BUS_BASE {
            let rom_off = (addr - ROM_BUS_BASE) as usize;
            if rom_off < max_rom_off {
                table_entries.push(CamelotTableSlot {
                    index: idx,
                    rom_offset: rom_off,
                    language_flags,
                });
                if rom_off >= after_table_min {
                    after_offs_set.insert(rom_off);
                }
            }
        }
    }

    let after_offs: Vec<usize> = after_offs_set.into_iter().collect();
    if after_offs.is_empty() {
        return Err(Error::InvalidField {
            what: "Camelot master table has no after-table entries",
            value: 0,
        });
    }

    let last_rel = after_offs[after_offs.len() - 1] - table_offset;
    let consumed_end = determine_last_entry_end(slice, last_rel);
    if consumed_end <= header_end || consumed_end > slice.len() {
        return Err(Error::InvalidField {
            what: "Camelot archive consumed_end",
            value: consumed_end as u64,
        });
    }

    let mut parsed_entries = Vec::with_capacity(after_offs.len());
    for (i, &rom_off) in after_offs.iter().enumerate() {
        let arch_off = rom_off - table_offset;
        let next_arch_off = after_offs
            .get(i + 1)
            .map(|&nxt| nxt - table_offset)
            .unwrap_or(consumed_end);
        if next_arch_off <= arch_off || next_arch_off > consumed_end {
            continue;
        }
        let span_size = next_arch_off - arch_off;
        let span = &slice[arch_off..next_arch_off];
        let is_last = i + 1 == after_offs.len();

        let mut kind = None;
        if span[0] <= 2 {
            if let Ok((out, stats)) = decode_camelot_lz_with_stats(span, CAMELOT_LZ_MAX_OUTPUT) {
                if is_last || span_size.saturating_sub(out.consumed) <= 4 {
                    let payload_kind = classify_decompressed_payload(&out.bytes, stats.format);
                    kind = Some(CamelotEntryKind::Compressed {
                        format: stats.format,
                        compressed_size: out.consumed,
                        decompressed_size: out.bytes.len(),
                        payload_kind,
                    });
                }
            }
        }
        if kind.is_none() {
            if let Some((offset_width, sub_entries)) = try_parse_subarchive(span) {
                kind = Some(CamelotEntryKind::SubArchive {
                    offset_width,
                    sub_entries,
                });
            }
        }
        let kind = kind.unwrap_or_else(|| CamelotEntryKind::Uncompressed {
            payload_kind: classify_uncompressed_payload(span),
        });

        parsed_entries.push(CamelotArchiveEntry {
            rom_offset: rom_off,
            archive_offset: arch_off,
            span_size,
            kind,
        });
    }

    Ok(CamelotArchive {
        master_table: CamelotMasterTable {
            table_offset,
            table_end,
            entry_count,
            build_timestamp,
            entries: table_entries,
        },
        entries: parsed_entries,
        consumed_end,
        raw: slice[..consumed_end].to_vec(),
    })
}

/// Validate a Camelot Master Asset Archive at `offset` in `rom`, verifying self-pointer alignment,
/// exact `consumed_end == expected_size`, and byte-identical `to_bytes()` round-trip.
pub fn validate_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    let end = offset
        .checked_add(expected_size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: expected_size,
            available: rom.len().saturating_sub(offset),
        })?;
    let archive = parse(&rom[offset..end])?;
    if archive.master_table.table_offset != offset {
        return Err(Error::InvalidField {
            what: "Camelot archive table_offset mismatch",
            value: archive.master_table.table_offset as u64,
        });
    }
    if archive.consumed_end() != expected_size {
        return Err(Error::InvalidField {
            what: "Camelot archive consumed_end mismatch",
            value: archive.consumed_end() as u64,
        });
    }
    if archive.to_bytes()? != rom[offset..end] {
        return Err(Error::InvalidField {
            what: "Camelot archive byte-identical round-trip mismatch",
            value: offset as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM image for a Camelot Master Asset Archive (`studio.camelot-archive`).
#[must_use]
pub fn scan_camelot_archive(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let Some(tbl) = find_camelot_master_table(rom) else {
        return Vec::new();
    };
    let Ok(archive) = parse(&rom[tbl.table_offset..]) else {
        return Vec::new();
    };
    vec![DetectedFormatExtent {
        format_id: FORMAT_ID_CAMELOT_ARCHIVE,
        subkind: "camelot_archive",
        offset: tbl.table_offset,
        size: archive.consumed_end(),
    }]
}

fn is_valid_camelot_sprite_dim(d: u8) -> bool {
    matches!(d, 8 | 16 | 24 | 32 | 48 | 64)
}

/// Validate a Camelot 20-byte Sprite Bank slice (`studio.camelot-sprite-bank`).
///
/// The slice begins at the first 20-byte sprite descriptor (`width, height, ... , p1, p2`).
pub fn validate_camelot_sprite_bank(slice: &[u8]) -> Result<()> {
    if slice.len() < 20 * 16 + 64 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 20 * 16 + 64,
            available: slice.len(),
        });
    }
    if !is_valid_camelot_sprite_dim(slice[0]) || !is_valid_camelot_sprite_dim(slice[1]) {
        return Err(Error::InvalidField {
            what: "Camelot sprite bank dimensions",
            value: u64::from(u16::from_le_bytes([slice[0], slice[1]])),
        });
    }
    let p1 = u32_at(slice, 12)?;
    let p2 = u32_at(slice, 16)?;
    if p2 < ROM_BUS_BASE || p1 <= p2 || (p1 - p2) as usize >= slice.len() {
        return Err(Error::InvalidField {
            what: "Camelot sprite bank pointers",
            value: u64::from(p1),
        });
    }
    Ok(())
}

/// Validate a Camelot `before_T` `u32` relative-offset data bank (`studio.camelot-data-bank`).
pub fn validate_camelot_data_bank(slice: &[u8]) -> Result<()> {
    if slice.len() < 64 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 64,
            available: slice.len(),
        });
    }
    let first = u32_at(slice, 0)? as usize;
    if first < 16 || (first & 3) != 0 || first >= slice.len() {
        return Err(Error::InvalidField {
            what: "Camelot data bank first offset",
            value: first as u64,
        });
    }
    let count = first / 4;
    if !(4..=4096).contains(&count) {
        return Err(Error::InvalidField {
            what: "Camelot data bank entry count",
            value: count as u64,
        });
    }
    let mut prev = first;
    for i in 1..count {
        let cur = u32_at(slice, i * 4)? as usize;
        if cur <= prev || cur >= slice.len() {
            return Err(Error::InvalidField {
                what: "Camelot data bank non-monotonic offset",
                value: cur as u64,
            });
        }
        prev = cur;
    }
    Ok(())
}

/// Scan a Camelot GBA ROM for its `before_T` 20-byte Sprite Bank (`studio.camelot-sprite-bank`),
/// strictly gated on the presence of a verified Camelot Master Asset Table.
#[must_use]
pub fn scan_camelot_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let Some(tbl) = find_camelot_master_table(rom) else {
        return Vec::new();
    };

    // Collect sorted unique before-T slot offsets plus table_offset as upper bound.
    let mut before_slots: Vec<usize> = tbl
        .entries
        .iter()
        .map(|s| s.rom_offset)
        .filter(|&off| off > 0 && off < tbl.table_offset)
        .collect();
    before_slots.sort_unstable();
    before_slots.dedup();
    if before_slots.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (idx, &slot_off) in before_slots.iter().enumerate() {
        let limit = before_slots
            .get(idx + 1)
            .copied()
            .unwrap_or(tbl.table_offset)
            .min(rom.len());
        if limit <= slot_off + 20 * 16 + 64 {
            continue;
        }

        // Case A: slot starts directly at the 20-byte sprite struct table (BTME/BMGE/AGFE).
        // Case B: slot starts with a 36-byte Thumb lookup trampoline whose literal pool at +0x20
        //         points to the 20-byte sprite struct table at slot_off + 0x24 (AGSE).
        let base = if rom[slot_off..].starts_with(&[0x00, 0x4C, 0x20, 0x47]) {
            if slot_off + 0x24 + 20 > limit {
                continue;
            }
            let lit = u32_at(rom, slot_off + 0x20).unwrap_or(0);
            if lit == ROM_BUS_BASE + (slot_off as u32) + 0x24 {
                slot_off + 0x24
            } else {
                continue;
            }
        } else {
            slot_off
        };

        if !is_valid_camelot_sprite_dim(rom[base]) || !is_valid_camelot_sprite_dim(rom[base + 1]) {
            continue;
        }
        let p1_0 = u32_at(rom, base + 12).unwrap_or(0);
        let p2_0 = u32_at(rom, base + 16).unwrap_or(0);
        let base_bus = ROM_BUS_BASE + base as u32;
        let limit_bus = ROM_BUS_BASE + limit as u32;
        if p2_0 <= base_bus || p1_0 <= p2_0 || p1_0 >= limit_bus {
            continue;
        }

        let p2_off = (p2_0 - ROM_BUS_BASE) as usize;
        let struct_bytes = p2_off - base;
        let rem = struct_bytes % 20;
        if struct_bytes < 20 * 16 || (rem != 0 && rem != 8) {
            continue;
        }
        let n_structs = struct_bytes / 20;

        // Validate struct table pointers and collect sorted unique frame pointer tables (p1).
        let mut valid_ptrs = 0usize;
        let mut p1_tables: Vec<usize> = Vec::new();
        for i in 0..n_structs {
            let o = base + i * 20;
            let sp1 = u32_at(rom, o + 12).unwrap_or(0);
            let sp2 = u32_at(rom, o + 16).unwrap_or(0);
            let ok1 = sp1 == 0 || (sp1 >= base_bus && sp1 < limit_bus);
            let ok2 = sp2 == 0 || (sp2 >= base_bus && sp2 < limit_bus);
            if ok1 && ok2 {
                valid_ptrs += 1;
                if sp1 >= p2_0 && sp1 < limit_bus {
                    p1_tables.push((sp1 - ROM_BUS_BASE) as usize);
                }
            }
        }
        p1_tables.sort_unstable();
        p1_tables.dedup();
        if valid_ptrs * 10 < n_structs * 8 || p1_tables.is_empty() {
            continue;
        }

        // Read frame pointers from each p1 table (bounded by the next p1 table, or until
        // a non-pointer word is encountered, capped at 256 frames per sprite) and verify
        // NUL-terminated sprite frames.
        let mut frame_offs: Vec<usize> = Vec::new();
        for (ti, &t_start) in p1_tables.iter().enumerate() {
            let t_end = p1_tables
                .get(ti + 1)
                .copied()
                .unwrap_or(limit)
                .min(t_start + 256 * 4)
                .min(limit);
            let mut cur = t_start;
            while cur + 4 <= t_end {
                let fp = u32_at(rom, cur).unwrap_or(0);
                if fp >= p2_0 && fp < limit_bus {
                    let foff = (fp - ROM_BUS_BASE) as usize;
                    if foff != t_start {
                        frame_offs.push(foff);
                    }
                    cur += 4;
                } else {
                    break;
                }
            }
        }
        frame_offs.sort_unstable();
        frame_offs.dedup();
        if frame_offs.len() < 50 {
            continue;
        }
        let nul_terminated = frame_offs
            .windows(2)
            .filter(|w| w[1] > w[0] && rom[w[1] - 1] == 0)
            .count();
        if nul_terminated * 10 < (frame_offs.len() - 1) * 8 {
            continue;
        }

        // Trim any trailing 0xFF/0x00 padding at the end of the slot.
        let min_end = (*frame_offs.last().unwrap()).max(*p1_tables.last().unwrap()) + 16;
        let mut end = limit;
        while end > min_end && (rom[end - 1] == 0xFF || rom[end - 1] == 0) {
            end -= 1;
        }
        end = align_up_4(end).min(limit);
        if end > base && validate_camelot_sprite_bank(&rom[base..end]).is_ok() {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_CAMELOT_SPRITE_BANK,
                subkind: "camelot_sprite_bank",
                offset: base,
                size: end - base,
            });
        }
    }

    out
}

/// Scan a Camelot GBA ROM for `before_T` `u32` relative-offset data banks
/// (`studio.camelot-data-bank`, e.g., `BTME` slot 29 @ `0x828000`), strictly gated on a verified
/// Camelot Master Asset Table.
#[must_use]
pub fn scan_camelot_data_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let Some(tbl) = find_camelot_master_table(rom) else {
        return Vec::new();
    };

    let mut before_slots: Vec<usize> = tbl
        .entries
        .iter()
        .map(|s| s.rom_offset)
        .filter(|&off| off > 0 && off < tbl.table_offset)
        .collect();
    before_slots.sort_unstable();
    before_slots.dedup();
    if before_slots.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (idx, &slot_off) in before_slots.iter().enumerate() {
        let limit = before_slots
            .get(idx + 1)
            .copied()
            .unwrap_or(tbl.table_offset)
            .min(rom.len());
        if limit <= slot_off + 256 {
            continue;
        }
        // Skip Thumb code/trampoline slots and sprite banks.
        if rom[slot_off..].starts_with(&[0x00, 0x4C, 0x20, 0x47]) {
            continue;
        }
        let mut end = limit;
        while end > slot_off + 256 && (rom[end - 1] == 0xFF || rom[end - 1] == 0) {
            end -= 1;
        }
        end = align_up_4(end).min(limit);
        if validate_camelot_data_bank(&rom[slot_off..end]).is_ok() {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_CAMELOT_DATA_BANK,
                subkind: "camelot_data_bank",
                offset: slot_off,
                size: end - slot_off,
            });
        }
    }

    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gba_compress::{
        encode_camelot_format0, encode_camelot_format1, encode_camelot_format1_raw,
        encode_camelot_format2,
    };

    /// Build a synthetic ROM containing a Camelot Master Asset Archive at `table_off` with:
    /// - Format 0, Format 1, Format 2 compressed entries
    /// - A nested `u32` sub-archive of Raw Format 1 (`DECOMP3`) streams
    /// - A localized (`BTME`-style `0x18xxxxxx`..`0x58xxxxxx` upper-nibble) entry
    /// - An uncompressed 16-color BGR555 palette-prefixed entry
    pub(crate) fn make_valid_camelot_rom(table_off: usize) -> Vec<u8> {
        let slot_count = 12usize;
        let table_len = slot_count * 4;
        let table_end = table_off + table_len;
        let data_start = table_end + CAMELOT_TIMESTAMP_LEN;

        let mut rom = vec![0u8; data_start];
        // Timestamp at table_end
        rom[table_end..data_start].copy_from_slice(b"050921131628\n\x00\x00\x00");

        let align4 = |v: &mut Vec<u8>| {
            while (v.len() & 3) != 0 {
                v.push(0);
            }
        };

        // Entry 3: Format 0 compressed payload
        let raw0 = b"CAMELOT_FMT0_PAYLOAD_CAMELOT_FMT0_PAYLOAD_0123456789".repeat(3);
        let enc0 = encode_camelot_format0(&raw0).unwrap();
        let off3 = rom.len();
        rom.extend_from_slice(&enc0);
        align4(&mut rom);

        // Entry 4: Format 1 compressed payload (with BTME language nibble = 2)
        let raw1 = b"CAMELOT_FMT1_LOCALIZED_EN_FR_DE_ES_IT_".repeat(4);
        let enc1 = encode_camelot_format1(&raw1).unwrap();
        let off4 = rom.len();
        rom.extend_from_slice(&enc1);
        align4(&mut rom);

        // Entry 5: Format 2 (16-nibble MTF) 4bpp tile payload (640 bytes, > 512 palette cap)
        let raw2: Vec<u8> = (0..640usize)
            .map(|i| (((i & 15) as u8) << 4) | (((i + 1) & 15) as u8))
            .collect();
        let enc2 = encode_camelot_format2(&raw2).unwrap();
        let off5 = rom.len();
        rom.extend_from_slice(&enc2);
        align4(&mut rom);

        // Entry 6: Nested u32 sub-archive with 2 Raw Format 1 (DECOMP3) streams
        let sub_a = encode_camelot_format1_raw(&b"SUB_ENTRY_ALPHA_ALPHA_".repeat(3)).unwrap();
        let sub_b = encode_camelot_format1_raw(&b"SUB_ENTRY_BETA_BETA_".repeat(3)).unwrap();
        let off6 = rom.len();
        let sub_off_a = 8u32;
        let sub_off_b = align_up_4(8 + sub_a.len()) as u32;
        rom.extend_from_slice(&sub_off_a.to_le_bytes());
        rom.extend_from_slice(&sub_off_b.to_le_bytes());
        rom.extend_from_slice(&sub_a);
        while rom.len() - off6 < sub_off_b as usize {
            rom.push(0);
        }
        rom.extend_from_slice(&sub_b);
        align4(&mut rom);

        // Entry 7: Uncompressed BGR555 palette-prefixed sprite bank
        let off7 = rom.len();
        for c in 0..16u16 {
            let bgr555 = (c << 10) | (c << 5) | c;
            rom.extend_from_slice(&bgr555.to_le_bytes());
        }
        rom.extend_from_slice(&[0x12u8; 64]);
        align4(&mut rom);

        // Entry 8: Final Format 0 compressed entry
        let raw8 = b"FINAL_ENTRY_DATA_FINAL_ENTRY_DATA_".repeat(3);
        let enc8 = encode_camelot_format0(&raw8).unwrap();
        let off8 = rom.len();
        rom.extend_from_slice(&enc8);
        align4(&mut rom);

        // Trailing ROM zero padding (should NOT be swallowed into archive)
        rom.extend_from_slice(&[0u8; 64]);

        // Populate master table
        let mut slots = vec![0u32; slot_count];
        slots[0] = ROM_BUS_BASE;
        slots[1] = ROM_BUS_BASE + table_off as u32;
        slots[2] = ROM_BUS_BASE + table_end as u32;
        slots[3] = ROM_BUS_BASE + off3 as u32;
        // Localized BTME pointer with upper nibble = 2 (0x28xxxxxx)
        slots[4] = (2u32 << 28) | (ROM_BUS_BASE + off4 as u32);
        slots[5] = ROM_BUS_BASE + off5 as u32;
        slots[6] = ROM_BUS_BASE + off6 as u32;
        slots[7] = ROM_BUS_BASE + off7 as u32;
        slots[8] = ROM_BUS_BASE + off8 as u32;
        // slots[9..12] left as 0 (unused)

        for (i, &w) in slots.iter().enumerate() {
            let p = table_off + i * 4;
            rom[p..p + 4].copy_from_slice(&w.to_le_bytes());
        }

        rom
    }

    #[test]
    fn detect_parse_decode_and_roundtrip_camelot_archive() {
        let table_off = 0x200;
        let rom = make_valid_camelot_rom(table_off);

        let tbl = find_camelot_master_table(&rom).expect("master table must be detected");
        assert_eq!(tbl.table_offset, table_off);
        assert_eq!(tbl.entry_count, 12);
        assert_eq!(tbl.build_timestamp, "050921131628");
        // Verify BTME language nibble masking on slot 4
        let slot4 = tbl.entries.iter().find(|s| s.index == 4).unwrap();
        assert_eq!(slot4.language_flags, 2);
        assert!(slot4.rom_offset >= tbl.table_end + CAMELOT_TIMESTAMP_LEN);

        let hits = scan_camelot_archive(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_CAMELOT_ARCHIVE);
        assert_eq!(hits[0].offset, table_off);
        // Trailing 64 bytes of zero padding must remain outside the archive
        assert_eq!(hits[0].offset + hits[0].size, rom.len() - 64);

        validate_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();

        let archive = parse(&rom[hits[0].offset..hits[0].offset + hits[0].size]).unwrap();
        assert_eq!(archive.entries.len(), 6);
        assert!(matches!(
            archive.entries[0].kind,
            CamelotEntryKind::Compressed {
                format: CamelotLzFormat::Format0,
                ..
            }
        ));
        assert!(matches!(
            archive.entries[1].kind,
            CamelotEntryKind::Compressed {
                format: CamelotLzFormat::Format1,
                ..
            }
        ));
        assert!(matches!(
            archive.entries[2].kind,
            CamelotEntryKind::Compressed {
                format: CamelotLzFormat::Format2,
                payload_kind: CamelotPayloadKind::Tiles4bpp,
                ..
            }
        ));
        assert!(matches!(
            archive.entries[3].kind,
            CamelotEntryKind::SubArchive {
                offset_width: 4,
                ref sub_entries,
            } if sub_entries.len() == 2 && sub_entries[0].format == CamelotLzFormat::Format1Raw
        ));
        assert!(matches!(
            archive.entries[4].kind,
            CamelotEntryKind::Uncompressed {
                payload_kind: CamelotPayloadKind::PalettePrefixedAsset
            }
        ));
        assert!(matches!(
            archive.entries[5].kind,
            CamelotEntryKind::Compressed {
                format: CamelotLzFormat::Format0,
                ..
            }
        ));

        // Decode entries & sub-entries
        let d0 = archive.decode_entry(0).unwrap();
        assert!(d0.starts_with(b"CAMELOT_FMT0_PAYLOAD_"));
        let sub0 = archive.decode_sub_entry(3, 0).unwrap();
        assert!(sub0.starts_with(b"SUB_ENTRY_ALPHA_ALPHA_"));
        let sub1 = archive.decode_sub_entry(3, 1).unwrap();
        assert!(sub1.starts_with(b"SUB_ENTRY_BETA_BETA_"));
    }

    #[test]
    fn rejects_invalid_timestamp_and_truncated_tables() {
        let mut rom = make_valid_camelot_rom(0x200);
        // Corrupt timestamp trailer byte
        let tbl = find_camelot_master_table(&rom).unwrap();
        rom[tbl.table_end + 12] = b'X';
        assert!(find_camelot_master_table(&rom).is_none());
        assert!(scan_camelot_archive(&rom).is_empty());
        assert!(parse(&rom[0x200..]).is_err());
        assert!(parse(&rom[0x200..0x210]).is_err());
    }
}
