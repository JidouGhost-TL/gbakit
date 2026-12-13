//! Independent Arts IFF-style `DAUP` archive parser, entry extractor,
//! symmetric writer, and ROM scanner (`studio.independent-arts-daup`).
//!
//! ## Binary Layout (little-endian)
//! Located at a 4-byte-aligned ROM offset `base`:
//! - `magic[4]` = `"DAUP"` (`0x50554144` LE)
//! - `u32 body_size` — exact byte length after the 8-byte `(magic, body_size)` header
//!   (`total_size = 8 + body_size`)
//! - `u32 version` — must be `0`
//! - `u32 entry_count` — number of directory entries (`1..=10_000`)
//! - `DaupEntry[entry_count]` — 12-byte `(u32 id_hash, u32 byte_size, u32 rel_offset)` records
//!   sorted ascending by `id_hash`
//! - `DaupEntry sentinel` — 12-byte zero terminator `(0, 0, 0)` at `16 + entry_count * 12`
//! - Payloads begin at `dir_end = 16 + (entry_count + 1) * 12 == entries[0].rel_offset`,
//!   with `0x00`-padded inter-entry gaps and exact extent invariant
//!   `max_i(entries[i].rel_offset + entries[i].byte_size) == 8 + body_size`.

use formatkit_core::{u32_at, Error, Result};
use formatkit_layout::{
    pack_fixed_record_table, FixedRecordInput, FixedRecordTableSpec, IntFieldSpec, OffsetBase,
    PackPolicy, SizeMode, TableTermination,
};

use super::{DetectedFormatExtent, FORMAT_ID_INDEPENDENT_ARTS_DAUP};

const DAUP_TABLE_SPEC: FixedRecordTableSpec = FixedRecordTableSpec::new(
    12,
    16,
    MAX_ENTRY_COUNT,
    Some(IntFieldSpec::u32_le(8)),
    SizeMode::Stored(IntFieldSpec::u32_le(4)),
    TableTermination::ZeroRow,
)
.with_key_field(IntFieldSpec::u32_le(0));

/// 4-byte ASCII chunk magic for Independent Arts `DAUP` archives.
pub const MAGIC_DAUP: &[u8; 4] = b"DAUP";
/// Minimum header + sentinel size (`16` bytes header + `12` bytes sentinel).
pub const MIN_HEADER_SIZE: usize = 28;
/// Minimum directory entry count.
pub const MIN_ENTRY_COUNT: usize = 1;
/// Maximum directory entry count.
pub const MAX_ENTRY_COUNT: usize = 10_000;

/// Coarse payload classification for an entry inside a `DAUP` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaupPayloadKind {
    /// Zero-byte payload.
    Empty,
    /// `0x13 0x37` headered 16-color RGB555 palette record.
    Palette16Record,
    /// 512-byte 256-color GBA RGB555 palette starting with magenta (`0x1F 0x7C`).
    Palette256,
    /// `0x13000`-byte 16-bit RGB555 bitmap starting with `0x1F 0xFC`.
    BitmapRgb555,
    /// 64-byte-aligned uncompressed 4bpp/8bpp tileset or graphics bank (`>= 0x400` bytes).
    TilesOrGfx,
    /// General structured data (sprite descriptors, animation tables, localization tables).
    StructuredData,
}

/// Classify a `DAUP` entry payload by its structural signature.
#[must_use]
pub fn classify_daup_payload(payload: &[u8]) -> DaupPayloadKind {
    let n = payload.len();
    if n == 0 {
        return DaupPayloadKind::Empty;
    }
    if n >= 8 && payload[0] == 0x13 && payload[1] == 0x37 {
        if let Ok(pal_sz) = u32_at(payload, 4) {
            if (pal_sz as usize).checked_add(8) == Some(n) {
                return DaupPayloadKind::Palette16Record;
            }
        }
    }
    if n == 0x200 && payload[0] == 0x1F && payload[1] == 0x7C {
        return DaupPayloadKind::Palette256;
    }
    if n == 0x13000 && payload[0] == 0x1F && payload[1] == 0xFC {
        return DaupPayloadKind::BitmapRgb555;
    }
    if n >= 0x400 && (n & 0x3F) == 0 {
        return DaupPayloadKind::TilesOrGfx;
    }
    DaupPayloadKind::StructuredData
}

/// One parsed entry in an Independent Arts `DAUP` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaupEntry {
    /// 32-bit asset hash/identifier (sorted non-decreasing across the directory).
    pub id_hash: u32,
    /// Exact unpadded payload length in bytes.
    pub byte_size: u32,
    /// Byte offset relative to the start of `"DAUP"`.
    pub rel_offset: u32,
    /// Coarse payload classification.
    pub kind: DaupPayloadKind,
    /// Exact raw payload bytes (`len() == byte_size`).
    pub payload: Vec<u8>,
}

/// Parsed Independent Arts `DAUP` archive (`studio.independent-arts-daup`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaupArchive {
    /// Exact byte length after the 8-byte `(magic, body_size)` header (`consumed_end - 8`).
    pub body_size: u32,
    /// Format version (always `0`).
    pub version: u32,
    /// Directory entries sorted ascending by `id_hash`.
    pub entries: Vec<DaupEntry>,
    /// Exact consumed byte length (`8 + body_size`).
    pub consumed_end: usize,
}

impl DaupArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Look up an entry by its 32-bit `id_hash` (binary search over sorted directory).
    #[must_use]
    pub fn find_by_hash(&self, id_hash: u32) -> Option<&DaupEntry> {
        self.entries
            .binary_search_by_key(&id_hash, |e| e.id_hash)
            .ok()
            .map(|idx| &self.entries[idx])
    }

    /// Serialize this archive back to its exact byte-identical representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let entry_count = self.entries.len();
        if !(MIN_ENTRY_COUNT..=MAX_ENTRY_COUNT).contains(&entry_count) {
            return Err(Error::InvalidField {
                what: "daup_entry_count",
                value: entry_count as u64,
            });
        }
        let dir_end = 16usize
            .checked_add(
                entry_count
                    .checked_add(1)
                    .and_then(|n| n.checked_mul(12))
                    .ok_or(Error::InvalidField {
                        what: "daup_dir_overflow",
                        value: entry_count as u64,
                    })?,
            )
            .ok_or(Error::InvalidField {
                what: "daup_dir_overflow",
                value: entry_count as u64,
            })?;

        let mut max_end = dir_end;
        for ent in &self.entries {
            if ent.payload.len() != ent.byte_size as usize {
                return Err(Error::InvalidField {
                    what: "daup_payload_len_mismatch",
                    value: ent.payload.len() as u64,
                });
            }
            let off = ent.rel_offset as usize;
            let end = off
                .checked_add(ent.payload.len())
                .ok_or(Error::InvalidField {
                    what: "daup_entry_end_overflow",
                    value: off as u64,
                })?;
            if off < dir_end {
                return Err(Error::InvalidField {
                    what: "daup_entry_rel_offset_inside_dir",
                    value: off as u64,
                });
            }
            if end > max_end {
                max_end = end;
            }
        }

        let total_size = max_end;
        let body_size = u32::try_from(total_size - 8).map_err(|_| Error::InvalidField {
            what: "daup_body_size_overflow",
            value: total_size as u64,
        })?;

        let mut header = [0u8; 16];
        header[0..4].copy_from_slice(MAGIC_DAUP);
        header[4..8].copy_from_slice(&body_size.to_le_bytes());
        header[8..12].copy_from_slice(&self.version.to_le_bytes());
        header[12..16].copy_from_slice(&(entry_count as u32).to_le_bytes());

        let dir_spec = FixedRecordTableSpec::new(
            12,
            16,
            MAX_ENTRY_COUNT,
            None,
            SizeMode::FixedSlot(0),
            TableTermination::ZeroRow,
        )
        .with_offset_base(OffsetBase::TableEnd);
        let mut templates: Vec<[u8; 12]> = Vec::with_capacity(entry_count);
        for ent in &self.entries {
            let mut row = [0u8; 12];
            row[0..4].copy_from_slice(&ent.id_hash.to_le_bytes());
            row[4..8].copy_from_slice(&ent.byte_size.to_le_bytes());
            row[8..12].copy_from_slice(&ent.rel_offset.to_le_bytes());
            templates.push(row);
        }
        let inputs: Vec<FixedRecordInput<'_>> = templates
            .iter()
            .map(|row| FixedRecordInput {
                name: None,
                key: None,
                payload: &[],
                record_template: Some(row.as_slice()),
            })
            .collect();
        let mut out = pack_fixed_record_table(&dir_spec, &PackPolicy::TIGHT, &header, &inputs)
            .map_err(|_| Error::InvalidField {
                what: "daup_pack_fixed_record_table",
                value: entry_count as u64,
            })?;
        // Sentinel at `16 + entry_count * 12 .. dir_end` is emitted by `TableTermination::ZeroRow`;
        // inter-entry gaps remain 0x00.
        out.resize(total_size, 0);
        for ent in &self.entries {
            let start = ent.rel_offset as usize;
            let end = start + ent.payload.len();
            out[start..end].copy_from_slice(&ent.payload);
        }

        Ok(out)
    }
}

/// Parse and strictly validate an Independent Arts `DAUP` archive starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<DaupArchive> {
    if slice.len() < MIN_HEADER_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_HEADER_SIZE,
            available: slice.len(),
        });
    }
    if &slice[0..4] != MAGIC_DAUP {
        return Err(Error::InvalidField {
            what: "daup_magic",
            value: u32_at(slice, 0)? as u64,
        });
    }

    let body_size = u32_at(slice, 4)?;
    let version = u32_at(slice, 8)?;
    let entry_count = u32_at(slice, 12)? as usize;

    if version != 0 {
        return Err(Error::InvalidField {
            what: "daup_version",
            value: version as u64,
        });
    }
    if !(MIN_ENTRY_COUNT..=MAX_ENTRY_COUNT).contains(&entry_count) {
        return Err(Error::InvalidField {
            what: "daup_entry_count",
            value: entry_count as u64,
        });
    }

    let total_size = 8usize
        .checked_add(body_size as usize)
        .ok_or(Error::InvalidField {
            what: "daup_total_size_overflow",
            value: body_size as u64,
        })?;
    if total_size > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_size,
            available: slice.len(),
        });
    }

    let dir_end = 16usize
        .checked_add((entry_count + 1).checked_mul(12).ok_or(Error::InvalidField {
            what: "daup_dir_overflow",
            value: entry_count as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "daup_dir_overflow",
            value: entry_count as u64,
        })?;
    if dir_end > total_size {
        return Err(Error::InvalidField {
            what: "daup_dir_exceeds_total_size",
            value: dir_end as u64,
        });
    }

    let views = DAUP_TABLE_SPEC
        .parse(&slice[..total_size])
        .map_err(|_| Error::InvalidField {
            what: "daup_directory_table",
            value: entry_count as u64,
        })?;
    if views.len() != entry_count {
        return Err(Error::InvalidField {
            what: "daup_missing_zero_sentinel",
            value: views.len() as u64,
        });
    }

    // First entry must begin immediately after the zero sentinel.
    if views[0].offset as usize != dir_end {
        return Err(Error::InvalidField {
            what: "daup_first_entry_offset",
            value: views[0].offset,
        });
    }

    let mut entries = Vec::with_capacity(entry_count);
    let mut prev_hash: Option<u32> = None;
    let mut max_end = dir_end;

    for view in views {
        let id_hash = view.key.unwrap_or(0) as u32;
        let byte_size = view.size as u32;
        let rel_offset = view.offset as u32;

        if let Some(prev) = prev_hash {
            if id_hash < prev {
                return Err(Error::InvalidField {
                    what: "daup_unsorted_id_hash",
                    value: id_hash as u64,
                });
            }
        }
        prev_hash = Some(id_hash);

        let start = view.offset as usize;
        let end = start + view.size as usize;
        if start < dir_end || end > total_size {
            return Err(Error::InvalidField {
                what: "daup_entry_bounds",
                value: start as u64,
            });
        }
        if end > max_end {
            max_end = end;
        }

        let pay = &slice[start..end];
        entries.push(DaupEntry {
            id_hash,
            byte_size,
            rel_offset,
            kind: classify_daup_payload(pay),
            payload: pay.to_vec(),
        });
    }

    // 0.00%-FP gate: exact extent match.
    if max_end != total_size {
        return Err(Error::InvalidField {
            what: "daup_extent_mismatch",
            value: max_end as u64,
        });
    }

    let archive = DaupArchive {
        body_size,
        version,
        entries,
        consumed_end: total_size,
    };

    // Enforce deterministic 0x00-padded byte-identical round-trip.
    let repacked = archive.to_bytes()?;
    if repacked.as_slice() != &slice[..total_size] {
        return Err(Error::InvalidField {
            what: "daup_roundtrip_mismatch",
            value: total_size as u64,
        });
    }

    Ok(archive)
}

/// Scan a GBA ROM image for verified `studio.independent-arts-daup` archives.
pub fn scan_independent_arts_daup(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < MIN_HEADER_SIZE {
        return found;
    }

    let mut pos = 0usize;
    while pos + 4 <= n {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == MAGIC_DAUP) else {
            break;
        };
        let idx = pos + rel;
        if (idx & 3) == 0 && idx + MIN_HEADER_SIZE <= n {
            if let Ok(archive) = parse(&rom[idx..]) {
                let total_size = archive.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_INDEPENDENT_ARTS_DAUP,
                    subkind: "independent_arts_daup",
                    offset: idx,
                    size: total_size,
                });
                pos = idx.saturating_add(total_size);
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

    pub(crate) fn make_valid_daup() -> Vec<u8> {
        let mut pal256 = vec![0x00u8; 0x200];
        pal256[0] = 0x1F;
        pal256[1] = 0x7C;

        let mut pal16 = vec![0x13u8, 0x37, 0x01, 0x00];
        pal16.extend_from_slice(&0x20u32.to_le_bytes());
        pal16.extend_from_slice(&[0x55u8; 0x20]);

        let raw_misc = vec![0xAAu8, 0xBB, 0xCC, 0xDD, 0xEE]; // 5 bytes -> 3 bytes 0x00 pad

        // 3 entries -> dir_end = 16 + (3 + 1) * 12 = 64
        let off0 = 64u32;
        let off1 = off0 + raw_misc.len() as u32 + 3; // 4-byte aligned
        let off2 = off1 + pal16.len() as u32;
        let total = off2 as usize + pal256.len();

        let archive = DaupArchive {
            body_size: (total - 8) as u32,
            version: 0,
            entries: vec![
                DaupEntry {
                    id_hash: 0x0010_0001,
                    byte_size: raw_misc.len() as u32,
                    rel_offset: off0,
                    kind: DaupPayloadKind::StructuredData,
                    payload: raw_misc,
                },
                DaupEntry {
                    id_hash: 0x0020_0002,
                    byte_size: pal16.len() as u32,
                    rel_offset: off1,
                    kind: DaupPayloadKind::Palette16Record,
                    payload: pal16,
                },
                DaupEntry {
                    id_hash: 0x0030_0003,
                    byte_size: pal256.len() as u32,
                    rel_offset: off2,
                    kind: DaupPayloadKind::Palette256,
                    payload: pal256,
                },
            ],
            consumed_end: total,
        };
        archive.to_bytes().expect("pack valid DAUP")
    }

    #[test]
    fn parses_classifies_and_roundtrips_daup() {
        let bytes = make_valid_daup();
        let parsed = parse(&bytes).expect("parse valid DAUP");
        assert_eq!(parsed.version, 0);
        assert_eq!(parsed.entries.len(), 3);
        assert_eq!(parsed.consumed_end(), bytes.len());
        assert_eq!(parsed.entries[0].kind, DaupPayloadKind::StructuredData);
        assert_eq!(parsed.entries[1].kind, DaupPayloadKind::Palette16Record);
        assert_eq!(parsed.entries[2].kind, DaupPayloadKind::Palette256);
        assert_eq!(
            parsed.find_by_hash(0x0020_0002).map(|e| e.byte_size),
            Some(0x28)
        );
        assert!(parsed.find_by_hash(0xDEAD_BEEF).is_none());
        assert_eq!(parsed.to_bytes().expect("repack"), bytes);
    }

    #[test]
    fn scanner_finds_aligned_daup_and_skips_unaligned_or_corrupt() {
        let daup = make_valid_daup();
        let mut rom = vec![0xFFu8; 0x1000];
        // Valid at 0x200
        rom[0x200..0x200 + daup.len()].copy_from_slice(&daup);
        // Unaligned copy at 0x601 must be ignored
        rom[0x601..0x601 + daup.len()].copy_from_slice(&daup);
        // Corrupt sentinel copy at 0xA00 must be rejected
        rom[0xA00..0xA00 + daup.len()].copy_from_slice(&daup);
        rom[0xA00 + 16 + 3 * 12] = 0x01;

        let hits = scan_independent_arts_daup(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_INDEPENDENT_ARTS_DAUP);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, daup.len());
    }

    #[test]
    fn rejects_unsorted_hashes_and_nonzero_gap_padding() {
        let mut bad_order = make_valid_daup();
        // Swap hash of entry 0 and entry 1 so hashes are descending
        let h0 = bad_order[16..20].to_vec();
        let h1 = bad_order[28..32].to_vec();
        bad_order[16..20].copy_from_slice(&h1);
        bad_order[28..32].copy_from_slice(&h0);
        assert!(parse(&bad_order).is_err());

        let mut bad_gap = make_valid_daup();
        // Entry 0 ends at 64 + 5 = 69, gap is 69..72
        bad_gap[70] = 0x99;
        assert!(parse(&bad_gap).is_err());
    }
}
