//! Wait State 0 (`0x08000000`) GBA ROM pointer table scanner and `formatkit.schema/1` exporter.
//!
//! Scans 4-byte-aligned runs of little-endian `u32` Wait State 0 ROM bus pointers
//! (`0x080000C0 <= ptr < 0x08000000 + rom.len()`) with strict zero-false-positive guards
//! and exports ready-to-use `formatkit.schema/1` `BodySpec::PointerTable` documents.

use std::collections::BTreeSet;

use formatkit_core::Endian;
use formatkit_schema::{
    BodySpec, CountSpec, CoverageMode, PointerEncoding, PointerIndexSpec, RelayoutPolicy,
    ScalarWidth, SchemaDoc, SchemaMetadata, SegmentMapping, TargetPayloadSpec,
};
use serde::{Deserialize, Serialize};

use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Canonical format ID for verified Wait State 0 (`0x08000000`) ROM pointer tables (`rom.pointer-table`).
pub const FORMAT_ID_POINTER_TABLE: &str = "rom.pointer-table";

/// Default minimum number of entries required for a scanned pointer table (`>= 32` bytes).
pub const DEFAULT_MIN_POINTER_ENTRIES: usize = 8;
/// Default maximum percentage of sparse NULL (`0x00000000`) entries permitted inside a table.
pub const DEFAULT_MAX_NULL_PERCENT: u8 = 25;
/// Default maximum consecutive NULL entries permitted before terminating a candidate run.
pub const DEFAULT_MAX_CONSECUTIVE_NULLS: usize = 2;

/// A single 32-bit entry in a discovered GBA Wait State 0 ROM pointer table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerTableEntry {
    /// Zero-based index within the table.
    pub index: usize,
    /// Raw 32-bit little-endian value stored in ROM (`0x0000_0000` for sparse NULL).
    pub raw: u32,
    /// Resolved ROM file offset (`None` when `raw == 0x0000_0000`).
    pub target_offset: Option<usize>,
}

/// Configuration options for [`scan_pointer_tables`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerTableScanOptions {
    /// Minimum number of entries required (default: `8`, i.e. `>= 32` bytes).
    pub min_entries: usize,
    /// Allow sparse `0x0000_0000` NULL pointers inside the table (default: `true`).
    ///
    /// NULL entries are never allowed at the first or last entry of a table and
    /// may not exceed [`Self::max_null_percent`]% of entries.
    pub allow_sparse_nulls: bool,
    /// Maximum percentage (`0..=25`) of NULL entries allowed when `allow_sparse_nulls` is `true`.
    pub max_null_percent: u8,
    /// Maximum consecutive NULL entries allowed before breaking a candidate run (default: `2`).
    pub max_consecutive_nulls: usize,
    /// Starting ROM offset to scan from (default: `0xC0`, rounded up to 4-byte alignment).
    pub start_offset: usize,
}

impl Default for PointerTableScanOptions {
    fn default() -> Self {
        Self {
            min_entries: DEFAULT_MIN_POINTER_ENTRIES,
            allow_sparse_nulls: true,
            max_null_percent: DEFAULT_MAX_NULL_PERCENT,
            max_consecutive_nulls: DEFAULT_MAX_CONSECUTIVE_NULLS,
            start_offset: HEADER_SIZE,
        }
    }
}

/// A validated GBA Wait State 0 (`0x08000000`) ROM pointer table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerTable {
    /// 4-byte-aligned ROM file offset where the pointer table begins.
    pub offset: usize,
    /// Total byte length of the table (`entries.len() * 4`).
    pub byte_len: usize,
    /// Decoded pointer entries (including any sparse NULLs).
    pub entries: Vec<PointerTableEntry>,
    /// Number of non-NULL pointer entries.
    pub non_null_count: usize,
    /// Number of distinct non-NULL target ROM offsets.
    pub distinct_targets: usize,
    /// Minimum non-NULL target ROM offset.
    pub min_target_offset: usize,
    /// Maximum non-NULL target ROM offset.
    pub max_target_offset: usize,
    /// Percentage (`0..=100`) of non-NULL targets that are 2-byte aligned.
    pub aligned2_percent: u8,
    /// Percentage (`0..=100`) of non-NULL targets that are 4-byte aligned.
    pub aligned4_percent: u8,
    /// Whether non-NULL target offsets are monotonically non-decreasing.
    pub monotonic_ascending: bool,
    /// Effective ROM byte length observed during scanning.
    pub rom_len: usize,
}

impl PointerTable {
    /// Export this discovered pointer table as a valid `formatkit.schema/1`
    /// [`SchemaDoc`] using [`BodySpec::PointerTable`] and a Wait State 0
    /// `0x08000000` [`SegmentMapping`].
    #[must_use]
    pub fn to_schema_doc(&self) -> SchemaDoc {
        let id = format!("gba.pointer_table.0x{:08x}", self.offset);
        let preview_len = if self
            .max_target_offset
            .checked_add(4)
            .is_some_and(|end| end <= self.rom_len)
        {
            4
        } else {
            1
        };
        let mut doc = build_pointer_table_schema(self.offset, self.entries.len(), id, preview_len);
        doc.metadata.description = Some(format!(
            "GBA Wait State 0 pointer table at 0x{:08X} ({} entries, {} distinct targets)",
            self.offset,
            self.entries.len(),
            self.distinct_targets
        ));
        doc.metadata.confidence = Some("inferred".into());
        doc
    }
}

/// Export a ready-to-edit `formatkit.schema/1` [`SchemaDoc`] for an explicit
/// GBA Wait State 0 (`0x08000000`) ROM pointer table at `offset` with `count`
/// 4-byte little-endian entries.
#[must_use]
pub fn export_pointer_table_schema(
    offset: usize,
    count: usize,
    id: impl Into<String>,
) -> SchemaDoc {
    build_pointer_table_schema(offset, count, id.into(), 1)
}

fn build_pointer_table_schema(
    offset: usize,
    count: usize,
    id: String,
    target_preview_len: usize,
) -> SchemaDoc {
    let body = BodySpec::PointerTable {
        index: PointerIndexSpec {
            table_offset: offset,
            entry_stride: 4,
            pointer_offset: 0,
            pointer_width: ScalarWidth::U32,
            endian: Some(Endian::Little),
            count: CountSpec::Fixed { count },
            encoding: PointerEncoding::SegmentMap {
                segments: vec![SegmentMapping {
                    vaddr: u64::from(ROM_BUS_BASE),
                    file_offset: 0,
                    size: MAX_ROM_SIZE,
                }],
            },
            null_value: Some(0),
            alignment: 1,
        },
        target: TargetPayloadSpec::RawBytes {
            len: Some(target_preview_len.max(1)),
        },
        write_policy: RelayoutPolicy::InPlace,
    };

    let mut doc = SchemaDoc::new(id, Endian::Little, body);
    doc.coverage = CoverageMode::Sparse;
    doc.metadata = SchemaMetadata {
        description: Some(format!(
            "GBA Wait State 0 (0x08000000) pointer table at 0x{offset:08X} ({count} entries)"
        )),
        provenance: Some("gbakit::rom::pointer_table".into()),
        confidence: Some("explicit".into()),
        tags: vec!["gba".into(), "rom".into(), "pointer_table".into()],
        validator_hook: None,
    };
    doc
}

#[inline]
fn decode_valid_rom_ptr(raw: u32, effective_len: usize) -> Option<usize> {
    let min_bus = ROM_BUS_BASE.checked_add(HEADER_SIZE as u32)?;
    if raw < min_bus {
        return None;
    }
    let off = (raw - ROM_BUS_BASE) as usize;
    if off < effective_len {
        Some(off)
    } else {
        None
    }
}

/// Scan `rom` for validated, non-overlapping 4-byte-aligned Wait State 0 (`0x08000000`)
/// ROM pointer tables.
///
/// Enforces strict zero-false-positive guards:
/// - Targets must lie within `[0xC0, rom.len())` (and within the 32 MiB Wait State 0 bus window).
/// - At least `opts.min_entries` entries (default `8`, `>= 32` bytes).
/// - Optional sparse `0x0000_0000` NULL pointers allowed only inside the table (never at start
///   or end) and at most `opts.max_null_percent`% (clamped to `<= 25%`) of total entries.
/// - Rejects constant-repeated pointers (`distinct_targets >= max(3, count / 4)`).
/// - Requires majority of non-NULL targets to be 2- or 4-byte aligned, monotonically ascending,
///   or spatially clustered.
#[must_use]
pub fn scan_pointer_tables(rom: &[u8], opts: PointerTableScanOptions) -> Vec<PointerTable> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if opts.min_entries == 0 || effective_len < HEADER_SIZE.saturating_add(4) {
        return Vec::new();
    }
    let effective = &rom[..effective_len];
    let max_null_pct = opts.max_null_percent.min(DEFAULT_MAX_NULL_PERCENT) as usize;
    let max_consec_nulls = if opts.allow_sparse_nulls {
        opts.max_consecutive_nulls
    } else {
        0
    };

    // Start on a 4-byte aligned boundary at or after HEADER_SIZE.
    let raw_start = opts.start_offset.max(HEADER_SIZE);
    let mut pos = match raw_start.checked_add(3) {
        Some(v) => v & !3,
        None => return Vec::new(),
    };
    let word_end = effective_len & !3;
    let mut tables = Vec::new();

    while pos < word_end {
        let first_raw = u32::from_le_bytes([
            effective[pos],
            effective[pos + 1],
            effective[pos + 2],
            effective[pos + 3],
        ]);
        let Some(first_target) = decode_valid_rom_ptr(first_raw, effective_len) else {
            pos = match pos.checked_add(4) {
                Some(next) => next,
                None => break,
            };
            continue;
        };

        let run_start = pos;
        let mut raw_entries: Vec<(u32, Option<usize>)> = Vec::new();
        raw_entries.push((first_raw, Some(first_target)));
        let mut cursor = match pos.checked_add(4) {
            Some(next) => next,
            None => break,
        };
        let mut consec_nulls = 0usize;

        while cursor < word_end {
            let raw = u32::from_le_bytes([
                effective[cursor],
                effective[cursor + 1],
                effective[cursor + 2],
                effective[cursor + 3],
            ]);
            if let Some(target) = decode_valid_rom_ptr(raw, effective_len) {
                consec_nulls = 0;
                raw_entries.push((raw, Some(target)));
                cursor = match cursor.checked_add(4) {
                    Some(next) => next,
                    None => break,
                };
            } else if raw == 0 && consec_nulls < max_consec_nulls {
                consec_nulls += 1;
                raw_entries.push((0, None));
                cursor = match cursor.checked_add(4) {
                    Some(next) => next,
                    None => break,
                };
            } else {
                break;
            }
        }

        // Trim any trailing NULL entries so tables never end with NULL.
        while raw_entries
            .last()
            .is_some_and(|(_, target)| target.is_none())
        {
            raw_entries.pop();
        }

        let count = raw_entries.len();
        let next_pos = match count.checked_mul(4).and_then(|len| run_start.checked_add(len)) {
            Some(end) if end > run_start => end,
            _ => match run_start.checked_add(4) {
                Some(next) => next,
                None => break,
            },
        };

        if count >= opts.min_entries {
            if let Some(table) = validate_candidate(
                run_start,
                &raw_entries,
                effective_len,
                opts.allow_sparse_nulls,
                max_null_pct,
            ) {
                tables.push(table);
            }
        }

        pos = next_pos;
    }

    tables
}

fn validate_candidate(
    offset: usize,
    raw_entries: &[(u32, Option<usize>)],
    effective_len: usize,
    allow_sparse_nulls: bool,
    max_null_pct: usize,
) -> Option<PointerTable> {
    let count = raw_entries.len();
    let byte_len = count.checked_mul(4)?;
    if offset.checked_add(byte_len)? > effective_len {
        return None;
    }
    // Never start or end with NULL.
    if raw_entries.first()?.1.is_none() || raw_entries.last()?.1.is_none() {
        return None;
    }

    let mut null_count = 0usize;
    let mut non_null_count = 0usize;
    let mut distinct = BTreeSet::new();
    let mut min_target = usize::MAX;
    let mut max_target = 0usize;
    let mut aligned2 = 0usize;
    let mut aligned4 = 0usize;
    let mut monotonic = true;
    let mut prev_target: Option<usize> = None;

    for &(_, target_opt) in raw_entries {
        if let Some(t) = target_opt {
            non_null_count += 1;
            distinct.insert(t);
            if t < min_target {
                min_target = t;
            }
            if t > max_target {
                max_target = t;
            }
            if t.is_multiple_of(2) {
                aligned2 += 1;
            }
            if t.is_multiple_of(4) {
                aligned4 += 1;
            }
            if let Some(prev) = prev_target {
                if t < prev {
                    monotonic = false;
                }
            }
            prev_target = Some(t);
        } else {
            null_count += 1;
        }
    }

    if non_null_count == 0 {
        return None;
    }
    if !allow_sparse_nulls && null_count > 0 {
        return None;
    }
    // Check null ratio <= max_null_pct% using checked arithmetic.
    if null_count.checked_mul(100)? > count.checked_mul(max_null_pct)? {
        return None;
    }

    // Reject constant-repeated pointers: distinct_targets >= max(3, count / 4).
    let min_distinct = (count / 4).max(3);
    if distinct.len() < min_distinct {
        return None;
    }

    // Require majority of non-NULL targets to be 2- or 4-byte aligned,
    // OR monotonically ascending, OR spatially clustered.
    let majority_aligned = aligned2.checked_mul(2)? >= non_null_count;
    let target_span = max_target.saturating_sub(min_target);
    let max_clustered_span = non_null_count.saturating_mul(65_536);
    let is_clustered = target_span <= max_clustered_span && target_span <= effective_len / 2;
    if !(majority_aligned || monotonic || is_clustered) {
        return None;
    }

    let aligned2_percent = ((aligned2.saturating_mul(100)) / non_null_count) as u8;
    let aligned4_percent = ((aligned4.saturating_mul(100)) / non_null_count) as u8;

    let entries = raw_entries
        .iter()
        .enumerate()
        .map(|(index, &(raw, target_offset))| PointerTableEntry {
            index,
            raw,
            target_offset,
        })
        .collect();

    Some(PointerTable {
        offset,
        byte_len,
        entries,
        non_null_count,
        distinct_targets: distinct.len(),
        min_target_offset: min_target,
        max_target_offset: max_target,
        aligned2_percent,
        aligned4_percent,
        monotonic_ascending: monotonic,
        rom_len: effective_len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use formatkit_schema::NoopHooks;

    #[test]
    fn scans_valid_pointer_table_with_sparse_nulls_and_verifies_schema() {
        let mut rom = vec![0xAAu8; 0x2000];
        // Write a 10-entry pointer table at 0x200 with 2 sparse NULLs (20% <= 25%)
        let ptrs: [u32; 10] = [
            0x0800_0400,
            0x0800_0420,
            0x0000_0000,
            0x0800_0440,
            0x0800_0460,
            0x0800_0480,
            0x0000_0000,
            0x0800_04A0,
            0x0800_04C0,
            0x0800_04E0,
        ];
        for (i, ptr) in ptrs.iter().enumerate() {
            let off = 0x200 + i * 4;
            rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
        }
        // Place recognizable target bytes at 0x400
        rom[0x400..0x404].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);

        let tables = scan_pointer_tables(&rom, PointerTableScanOptions::default());
        assert_eq!(tables.len(), 1);
        let tbl = &tables[0];
        assert_eq!(tbl.offset, 0x200);
        assert_eq!(tbl.byte_len, 40);
        assert_eq!(tbl.entries.len(), 10);
        assert_eq!(tbl.non_null_count, 8);
        assert_eq!(tbl.distinct_targets, 8);
        assert_eq!(tbl.aligned4_percent, 100);
        assert!(tbl.monotonic_ascending);

        // Emit SchemaDoc and verify decode + verify succeed
        let schema = tbl.to_schema_doc();
        let json = schema.to_json_pretty().expect("serialize schema");
        let parsed = SchemaDoc::from_json(&json).expect("deserialize schema");
        assert_eq!(parsed, schema);

        let decoded = formatkit_schema::decode(&schema, &rom, &NoopHooks)
            .expect("decode pointer table schema");
        let entries = decoded
            .value
            .as_object()
            .and_then(|m| m.get("entries"))
            .and_then(formatkit_schema::Value::as_array)
            .expect("entries array");
        assert_eq!(entries.len(), 10);
        assert_eq!(
            entries[0],
            formatkit_schema::Value::Bytes(vec![0x11, 0x22, 0x33, 0x44])
        );
        assert_eq!(entries[2], formatkit_schema::Value::Null);
        assert_eq!(entries[6], formatkit_schema::Value::Null);

        let report = formatkit_schema::verify(&schema, &rom, &NoopHooks);
        assert!(report.ok, "verify issues: {:?}", report.issues);
    }

    #[test]
    fn rejects_constant_repeated_pointers_and_header_targets() {
        let mut rom = vec![0x55u8; 0x1000];
        // Constant repeated pointer (12 copies of same target) -> rejected
        for i in 0..12 {
            let off = 0x200 + i * 4;
            rom[off..off + 4].copy_from_slice(&0x0800_0500u32.to_le_bytes());
        }
        // Pointers targeting inside header (< 0xC0) -> rejected
        for i in 0..10 {
            let off = 0x300 + i * 4;
            let ptr = 0x0800_0010u32 + (i as u32) * 8;
            rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
        }
        // Excessive NULLs (4 out of 10 = 40% > 25%) -> rejected
        let too_many_nulls: [u32; 10] = [
            0x0800_0600,
            0,
            0x0800_0610,
            0,
            0x0800_0620,
            0,
            0x0800_0630,
            0,
            0x0800_0640,
            0x0800_0650,
        ];
        for (i, ptr) in too_many_nulls.iter().enumerate() {
            let off = 0x400 + i * 4;
            rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
        }

        let tables = scan_pointer_tables(&rom, PointerTableScanOptions::default());
        assert!(
            tables.is_empty(),
            "expected zero false positives, got {tables:?}"
        );
    }

    #[test]
    fn export_pointer_table_schema_works_at_eof_boundary() {
        let mut rom = vec![0x77u8; 0x400];
        let ptrs: [u32; 4] = [0x0800_0300, 0x0800_0350, 0x0800_03FE, 0x0800_03FF];
        for (i, ptr) in ptrs.iter().enumerate() {
            let off = 0x100 + i * 4;
            rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
        }
        let schema = export_pointer_table_schema(0x100, 4, "test.ptr_table");
        let report = formatkit_schema::verify(&schema, &rom, &NoopHooks);
        assert!(report.ok, "verify issues: {:?}", report.issues);
    }

    #[test]
    fn handles_boundary_rom_sizes_overflow_and_leading_trailing_nulls() {
        // Short ROM (<= HEADER_SIZE) -> empty, no panic
        assert!(scan_pointer_tables(&[0u8; HEADER_SIZE], PointerTableScanOptions::default()).is_empty());
        assert!(scan_pointer_tables(&[], PointerTableScanOptions::default()).is_empty());

        // min_entries == 0 or overflowing start_offset -> empty, no panic
        let rom = vec![0xAAu8; 0x1000];
        assert!(scan_pointer_tables(
            &rom,
            PointerTableScanOptions {
                min_entries: 0,
                ..PointerTableScanOptions::default()
            }
        )
        .is_empty());
        assert!(scan_pointer_tables(
            &rom,
            PointerTableScanOptions {
                start_offset: usize::MAX,
                ..PointerTableScanOptions::default()
            }
        )
        .is_empty());

        // Leading and trailing NULLs must be excluded from the discovered table bounds
        let mut null_rom = vec![0xAAu8; 0x2000];
        let words: [u32; 12] = [
            0x0000_0000, // leading NULL (must be skipped)
            0x0800_0600,
            0x0800_0620,
            0x0800_0640,
            0x0800_0660,
            0x0000_0000, // interior NULL (1/8 = 12.5% <= 25%)
            0x0800_0680,
            0x0800_06A0,
            0x0800_06C0,
            0x0000_0000, // trailing NULL (must be trimmed)
            0x0000_0000,
            0xDEAD_BEEF,
        ];
        for (i, w) in words.iter().enumerate() {
            let off = 0x200 + i * 4;
            null_rom[off..off + 4].copy_from_slice(&w.to_le_bytes());
        }
        let tables = scan_pointer_tables(&null_rom, PointerTableScanOptions::default());
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].offset, 0x204);
        assert_eq!(tables[0].entries.len(), 8);
        assert!(tables[0].entries.first().unwrap().target_offset.is_some());
        assert!(tables[0].entries.last().unwrap().target_offset.is_some());

        // OOB explicit export fails verify cleanly without panicking
        let oob_schema = export_pointer_table_schema(0x3000, 4, "oob.ptr_table");
        let oob_report = formatkit_schema::verify(&oob_schema, &null_rom, &NoopHooks);
        assert!(!oob_report.ok);
    }
}
