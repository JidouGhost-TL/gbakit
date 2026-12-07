//! Fixed-stride GBA ROM data table scanner and `formatkit.schema/1` exporter.
//!
//! Uses [`formatkit_layout::RuntimeFixedRecords`] for zero-panic runtime-stride
//! record slicing, detects structured record tables via finite-sample-debiased
//! column-entropy drop, infers per-column [`FieldSpec`] definitions (`u8`, `u16`,
//! `u32`, and `0x08xxxxxx` ROM pointer columns), and exports ready-to-edit
//! `formatkit.schema/1` [`BodySpec::RecordTable`] documents.

use std::collections::BTreeMap;

use formatkit_core::{Endian, Error, Result};
use formatkit_layout::RuntimeFixedRecords;
use formatkit_schema::{
    BodySpec, CountSpec, CoverageMode, FieldSpec, FieldType, FieldUiMeta, SchemaDoc,
    SchemaMetadata,
};
use serde::{Deserialize, Serialize};

use crate::{HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Default candidate record strides inspected by [`scan_record_tables`].
pub const DEFAULT_CANDIDATE_STRIDES: &[usize] = &[4, 6, 8, 10, 12, 16, 20, 24, 32];
/// Default minimum number of rows required for a detected record table.
pub const DEFAULT_MIN_RECORD_ROWS: usize = 16;
/// Default minimum total byte length required for a detected record table.
pub const DEFAULT_MIN_RECORD_BYTES: usize = 256;
/// Window size in bytes used during coarse block scanning.
const SCAN_WINDOW_BYTES: usize = 512;
/// Step size in bytes between adjacent scan windows.
const SCAN_STEP_BYTES: usize = 256;

/// Configuration options for [`scan_record_tables`].
#[derive(Debug, Clone, PartialEq)]
pub struct RecordTableScanOptions {
    /// Candidate record strides in bytes (default: `[4, 6, 8, 10, 12, 16, 20, 24, 32]`).
    pub candidate_strides: Vec<usize>,
    /// Minimum number of rows required (default: `16`).
    pub min_rows: usize,
    /// Minimum total byte size required (default: `256`).
    pub min_bytes: usize,
    /// Minimum overall Shannon entropy (bits/byte) required to reject padding/fills (default: `1.2`).
    pub min_overall_entropy: f64,
    /// Minimum column-entropy drop (bits/byte) relative to overall entropy (default: `0.75`).
    pub min_entropy_drop: f64,
    /// Minimum column-entropy drop (bits/byte) relative to the coprime `stride + 1` baseline (default: `0.45`).
    pub min_coprime_drop: f64,
    /// Starting ROM offset to scan from (default: `0xC0`, rounded up to 4-byte alignment).
    pub start_offset: usize,
}

impl Default for RecordTableScanOptions {
    fn default() -> Self {
        Self {
            candidate_strides: DEFAULT_CANDIDATE_STRIDES.to_vec(),
            min_rows: DEFAULT_MIN_RECORD_ROWS,
            min_bytes: DEFAULT_MIN_RECORD_BYTES,
            min_overall_entropy: 1.2,
            min_entropy_drop: 0.75,
            min_coprime_drop: 0.45,
            start_offset: HEADER_SIZE,
        }
    }
}

/// Summary of an inferred column inside a [`RecordTable`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InferredColumn {
    /// Logical column name (e.g. `u8_00`, `u16_02`, `u32_04`, `ptr_08`).
    pub name: String,
    /// Byte offset relative to the start of each row.
    pub offset: usize,
    /// Byte width (`1`, `2`, or `4`).
    pub width: usize,
    /// Kind label (`"u8"`, `"u16"`, `"u32"`, or `"rom_pointer"`).
    pub kind: String,
}

/// A discovered fixed-stride data record table in a GBA ROM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordTable {
    /// ROM file offset where the record table begins.
    pub offset: usize,
    /// Byte stride of each record row.
    pub stride: usize,
    /// Number of complete records in the table.
    pub count: usize,
    /// Total byte length (`stride * count`).
    pub byte_len: usize,
    /// Number of distinct rows observed.
    pub distinct_rows: usize,
    /// Overall Shannon entropy (bits/byte) across the table region.
    pub overall_entropy: f64,
    /// Mean per-column Shannon entropy (bits/byte) at `stride`.
    pub mean_column_entropy: f64,
    /// Entropy drop (`overall_entropy - mean_column_entropy`).
    pub entropy_drop: f64,
    /// Entropy drop relative to the coprime `stride + 1` baseline.
    pub coprime_drop: f64,
    /// Automatically inferred column descriptors covering `0..stride`.
    pub columns: Vec<InferredColumn>,
}

impl RecordTable {
    /// Export this discovered record table as a valid `formatkit.schema/1`
    /// [`SchemaDoc`] using [`BodySpec::RecordTable`].
    ///
    /// The emitted schema round-trips cleanly through `formatkit_schema::decode`,
    /// `formatkit_schema::records_to_csv`, `formatkit_schema::csv_to_edits`, and
    /// `formatkit_schema::patch` with full byte conservation.
    #[must_use]
    pub fn to_schema_doc(&self) -> SchemaDoc {
        let id = format!("gba.record_table.0x{:08x}_s{}", self.offset, self.stride);
        let fields: Vec<FieldSpec> = self.columns.iter().map(column_to_field_spec).collect();
        let mut doc = build_record_table_schema(self.offset, self.stride, self.count, id, fields);
        doc.metadata.description = Some(format!(
            "GBA fixed-stride record table at 0x{:08X} ({} rows x {} bytes, H_drop={:.2} bits)",
            self.offset, self.count, self.stride, self.entropy_drop
        ));
        doc.metadata.confidence = Some("inferred".into());
        doc
    }
}

/// Export a ready-to-edit `formatkit.schema/1` [`SchemaDoc`] for an explicit
/// fixed-stride record table at `offset` with `stride` bytes per row and `count` rows.
///
/// Emits one `u8` field per byte column (`u8_00`, `u8_01`, ...) so any stride
/// round-trips cleanly without assumptions about column layout. Use
/// [`export_record_table_schema_from_rom`] to automatically infer `u8`/`u16`/`u32`/pointer
/// columns from ROM bytes.
#[must_use]
pub fn export_record_table_schema(
    offset: usize,
    stride: usize,
    count: usize,
    id: impl Into<String>,
) -> SchemaDoc {
    let fields: Vec<FieldSpec> = (0..stride)
        .map(|col| FieldSpec::new(format!("u8_{col:02x}"), col, FieldType::U8))
        .collect();
    build_record_table_schema(offset, stride, count, id.into(), fields)
}

/// Export a ready-to-edit `formatkit.schema/1` [`SchemaDoc`] for an explicit
/// fixed-stride record table in `rom`, using [`RuntimeFixedRecords`] to slice the
/// table and infer `u8` / `u16` / `u32` / `0x08xxxxxx` pointer columns.
pub fn export_record_table_schema_from_rom(
    rom: &[u8],
    offset: usize,
    stride: usize,
    count: usize,
    id: impl Into<String>,
) -> Result<SchemaDoc> {
    if stride == 0 {
        return Err(Error::Malformed("record table stride must be nonzero".into()));
    }
    if count == 0 {
        return Err(Error::Malformed("record table count must be nonzero".into()));
    }
    let byte_len = stride
        .checked_mul(count)
        .ok_or_else(|| Error::Malformed("record table byte length overflow".into()))?;
    let end = offset
        .checked_add(byte_len)
        .ok_or_else(|| Error::Malformed("record table end offset overflow".into()))?;
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: byte_len,
            available: rom.len().saturating_sub(offset),
        });
    }
    let records = RuntimeFixedRecords::new(&rom[offset..end], stride)
        .map_err(|e| Error::Malformed(format!("invalid record table slice: {e}")))?;
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let columns = infer_columns(&records, effective_len);
    let fields: Vec<FieldSpec> = columns.iter().map(column_to_field_spec).collect();
    let mut doc = build_record_table_schema(offset, stride, count, id.into(), fields);
    doc.metadata.confidence = Some("inferred".into());
    Ok(doc)
}

fn column_to_field_spec(col: &InferredColumn) -> FieldSpec {
    match col.kind.as_str() {
        "rom_pointer" => {
            let mut spec = FieldSpec::new(col.name.clone(), col.offset, FieldType::U32);
            spec.ui = Some(FieldUiMeta {
                label: Some(format!("ROM Pointer +0x{:02X}", col.offset)),
                editable: true,
                confidence: Some("inferred".into()),
                evidence: Some("gba_rom_pointer_column".into()),
                display: Some("hex".into()),
            });
            spec
        }
        "u32" => FieldSpec::new(col.name.clone(), col.offset, FieldType::U32),
        "u16" => FieldSpec::new(col.name.clone(), col.offset, FieldType::U16),
        _ => FieldSpec::new(col.name.clone(), col.offset, FieldType::U8),
    }
}

fn build_record_table_schema(
    offset: usize,
    stride: usize,
    count: usize,
    id: String,
    fields: Vec<FieldSpec>,
) -> SchemaDoc {
    let body = BodySpec::RecordTable {
        header_bytes: offset,
        trailer_bytes: 0,
        stride,
        count: CountSpec::Fixed { count },
        terminator: None,
        fields,
        discriminator: None,
    };
    let mut doc = SchemaDoc::new(id, Endian::Little, body);
    doc.coverage = CoverageMode::Sparse;
    doc.metadata = SchemaMetadata {
        description: Some(format!(
            "GBA fixed-stride record table at 0x{offset:08X} ({count} rows x {stride} bytes)"
        )),
        provenance: Some("gbakit::rom::data_table".into()),
        confidence: Some("explicit".into()),
        tags: vec!["gba".into(), "rom".into(), "record_table".into()],
        validator_hook: None,
    };
    doc
}

/// Compute Shannon entropy (in bits/byte) of `bytes`.
fn shannon_entropy(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let n = bytes.len() as f64;
    let mut h = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = f64::from(c) / n;
            h -= p * p.log2();
        }
    }
    h
}

/// Compute per-column Shannon entropies for `records` using `RuntimeFixedRecords`.
fn column_entropies(records: &RuntimeFixedRecords<'_>) -> Vec<f64> {
    let stride = records.stride();
    let row_count = records.len();
    if row_count == 0 || stride == 0 {
        return vec![0.0; stride];
    }
    let n = row_count as f64;
    let mut entropies = Vec::with_capacity(stride);
    let mut counts = [0u32; 256];
    for col in 0..stride {
        counts.fill(0);
        for row in records.iter() {
            counts[row[col] as usize] += 1;
        }
        let mut h = 0.0f64;
        for &c in &counts {
            if c > 0 {
                let p = f64::from(c) / n;
                h -= p * p.log2();
            }
        }
        entropies.push(h);
    }
    entropies
}

fn mean_column_entropy(slice: &[u8], stride: usize) -> Option<f64> {
    if stride == 0 || slice.len() < stride.checked_mul(4)? {
        return None;
    }
    let aligned_len = (slice.len() / stride) * stride;
    let records = RuntimeFixedRecords::new(&slice[..aligned_len], stride).ok()?;
    let cols = column_entropies(&records);
    let sum: f64 = cols.iter().sum();
    Some(sum / (stride as f64))
}

fn is_ascii_text_region(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let printable = bytes
        .iter()
        .filter(|&&b| (0x20..=0x7E).contains(&b) || matches!(b, 0x00 | 0x09 | 0x0A | 0x0D))
        .count();
    printable.saturating_mul(100) >= bytes.len().saturating_mul(88)
}

fn is_arm_code_region(slice: &[u8]) -> bool {
    let words = slice.as_chunks::<4>().0;
    let total_words = words.len();
    if total_words == 0 {
        return false;
    }
    // In ARM7TDMI 32-bit instructions, bits [31:28] hold the condition code,
    // which is 0xE (AL / Always) for the vast majority of instructions.
    let half_words = total_words / 2;
    let mut al_cond_words = 0usize;
    let mut first_half_al = 0usize;
    let mut second_half_al = 0usize;
    for (idx, word) in words.iter().enumerate() {
        if (word[3] & 0xF0) == 0xE0 {
            al_cond_words += 1;
            if idx < half_words {
                first_half_al += 1;
            } else {
                second_half_al += 1;
            }
        }
    }
    if al_cond_words.saturating_mul(100) >= total_words.saturating_mul(55) {
        return true;
    }
    let second_half_words = total_words - half_words;
    (half_words > 0 && first_half_al.saturating_mul(100) >= half_words.saturating_mul(70))
        || (second_half_words > 0
            && second_half_al.saturating_mul(100) >= second_half_words.saturating_mul(70))
}

fn is_thumb_code_region(records: &RuntimeFixedRecords<'_>) -> bool {
    let stride = records.stride();
    let row_count = records.len();
    if !stride.is_multiple_of(2) || row_count == 0 || stride < 4 {
        return false;
    }

    let mut veneer_rows = 0usize;
    let mut stub_rows = 0usize;

    for row in records.iter() {
        let hws = row.as_chunks::<2>().0;
        let mut has_veneer = false;
        let mut has_push_lr = false;
        let mut has_pop_pc = false;
        let mut has_bx = false;
        let mut has_bl = false;
        let mut has_pc_ldr = false;
        let mut has_branch = false;

        for i in 0..hws.len() {
            let hw = u16::from_le_bytes(hws[i]);
            if (hw & 0xFF00) == 0xB500 {
                has_push_lr = true;
            } else if (hw & 0xFF00) == 0xBD00 {
                has_pop_pc = true;
            } else if (hw & 0xFF87) == 0x4700 {
                has_bx = true;
            } else if (hw & 0xF800) == 0x4800 {
                has_pc_ldr = true;
            } else if (hw & 0xF800) == 0xE000 && hw != 0xE000 {
                has_branch = true;
            }

            if i + 1 < hws.len() {
                let next = u16::from_le_bytes(hws[i + 1]);
                // Thumb long-branch veneer: `LDR rN, [pc, #imm]` followed by `BX rN`.
                if (hw & 0xF800) == 0x4800 {
                    let reg = (hw >> 8) & 0x7;
                    if next == (0x4700 | (reg << 3)) {
                        has_veneer = true;
                    }
                }
                // 32-bit Thumb BL instruction pair (`0xF000..=0xF7FF`, `0xF800..=0xFFFF`).
                if (hw & 0xF800) == 0xF000 && (next & 0xF800) == 0xF800 {
                    has_bl = true;
                }
            }
        }

        if has_veneer {
            veneer_rows += 1;
        }
        // Require at least one strong ABI/call marker (PUSH {lr}, POP {pc}, BL, or BX)
        // corroborated by a second distinct Thumb control-flow/PC-relative marker.
        let strong_marker = has_push_lr || has_pop_pc || has_bl || has_bx;
        let marker_count = usize::from(has_push_lr)
            + usize::from(has_pop_pc)
            + usize::from(has_bx)
            + usize::from(has_bl)
            + usize::from(has_pc_ldr)
            + usize::from(has_branch);
        if strong_marker && marker_count >= 2 {
            stub_rows += 1;
        }
    }

    veneer_rows.saturating_mul(100) >= row_count.saturating_mul(35)
        || stub_rows.saturating_mul(100) >= row_count.saturating_mul(35)
}

fn is_pure_pointer_table(records: &RuntimeFixedRecords<'_>, effective_len: usize) -> bool {
    if records.stride() != 4 || records.is_empty() {
        return false;
    }
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);
    let mut ptr_like = 0usize;
    for row in records.iter() {
        let val = u32::from_le_bytes([row[0], row[1], row[2], row[3]]);
        let valid_ptr = val >= min_bus && ((val - ROM_BUS_BASE) as usize) < effective_len;
        if valid_ptr || val == 0 {
            ptr_like += 1;
        }
    }
    ptr_like.saturating_mul(100) >= records.len().saturating_mul(75)
}

fn is_padding_or_uniform(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let mut seen = [false; 256];
    let mut distinct = 0usize;
    let mut pad_count = 0usize;
    for &b in bytes {
        if !seen[b as usize] {
            seen[b as usize] = true;
            distinct += 1;
        }
        if b == 0x00 || b == 0xFF {
            pad_count += 1;
        }
    }
    distinct <= 2 || pad_count.saturating_mul(100) >= bytes.len().saturating_mul(92)
}

fn infer_columns(records: &RuntimeFixedRecords<'_>, effective_len: usize) -> Vec<InferredColumn> {
    let stride = records.stride();
    let row_count = records.len();
    let col_h = column_entropies(records);
    let min_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);

    let mut columns = Vec::new();
    let mut col = 0usize;
    while col < stride {
        if col.is_multiple_of(4) && col + 4 <= stride && row_count > 0 {
            // Check for 0x08xxxxxx Wait State 0 ROM pointer column.
            let mut valid_ptrs = 0usize;
            let mut nulls = 0usize;
            for row in records.iter() {
                let v = u32::from_le_bytes([row[col], row[col + 1], row[col + 2], row[col + 3]]);
                if v >= min_bus && ((v - ROM_BUS_BASE) as usize) < effective_len {
                    valid_ptrs += 1;
                } else if v == 0 {
                    nulls += 1;
                }
            }
            if valid_ptrs.saturating_mul(100) >= row_count.saturating_mul(60)
                && (valid_ptrs + nulls).saturating_mul(100) >= row_count.saturating_mul(90)
            {
                columns.push(InferredColumn {
                    name: format!("ptr_{col:02x}"),
                    offset: col,
                    width: 4,
                    kind: "rom_pointer".into(),
                });
                col += 4;
                continue;
            }

            // Check for little-endian u32 scalar column: upper bytes have low entropy
            // while lower bytes carry variation.
            if col_h[col + 3] < 0.35
                && col_h[col + 2] < 0.8
                && col_h[col] > col_h[col + 3] + 0.5
                && col_h[col + 1] > 0.15
                && col_h[col] >= col_h[col + 1]
            {
                let mut upper_zero_or_ff = 0usize;
                for row in records.iter() {
                    if (row[col + 2] == 0x00 && row[col + 3] == 0x00)
                        || (row[col + 2] == 0xFF && row[col + 3] == 0xFF)
                    {
                        upper_zero_or_ff += 1;
                    }
                }
                if upper_zero_or_ff.saturating_mul(100) >= row_count.saturating_mul(85) {
                    columns.push(InferredColumn {
                        name: format!("u32_{col:02x}"),
                        offset: col,
                        width: 4,
                        kind: "u32".into(),
                    });
                    col += 4;
                    continue;
                }
            }
        }

        if col.is_multiple_of(2) && col + 2 <= stride && row_count > 0 {
            // Check for little-endian u16 scalar column: high byte has notably lower
            // entropy than low byte and mostly small magnitudes.
            if col_h[col] > col_h[col + 1] + 0.35 && col_h[col + 1] < 2.2 {
                columns.push(InferredColumn {
                    name: format!("u16_{col:02x}"),
                    offset: col,
                    width: 2,
                    kind: "u16".into(),
                });
                col += 2;
                continue;
            }
        }

        columns.push(InferredColumn {
            name: format!("u8_{col:02x}"),
            offset: col,
            width: 1,
            kind: "u8".into(),
        });
        col += 1;
    }
    columns
}

/// Evaluate a candidate window and return the winning stride (if any).
fn detect_window_stride(window: &[u8], strides: &[usize], opts: &RecordTableScanOptions) -> Option<usize> {
    let (ts, te) = trim_padding_bounds(window, 0, window.len());
    let window_min_bytes = opts.min_bytes.min(SCAN_STEP_BYTES);
    if te.saturating_sub(ts) < window_min_bytes {
        return None;
    }
    let window = &window[ts..te];
    if is_padding_or_uniform(window) || is_ascii_text_region(window) {
        return None;
    }
    let h_overall = shannon_entropy(window);
    if h_overall < opts.min_overall_entropy || h_overall > 7.45 {
        return None;
    }

    let mut scores: Vec<(usize, f64, f64)> = Vec::new(); // (stride, overall_drop, coprime_drop)
    for &stride in strides {
        if stride == 0 || window.len() < stride.saturating_mul(8) {
            continue;
        }
        let Some(h_col) = mean_column_entropy(window, stride) else {
            continue;
        };
        if h_col < 0.2 {
            continue;
        }
        let overall_drop = h_overall - h_col;
        if overall_drop < opts.min_entropy_drop * 0.85 {
            continue;
        }
        let Some(h_coprime) = mean_column_entropy(window, stride + 1) else {
            continue;
        };
        let coprime_drop = h_coprime - h_col;
        if coprime_drop >= opts.min_coprime_drop * 0.85 {
            scores.push((stride, overall_drop, coprime_drop));
        }
    }

    if scores.is_empty() {
        return None;
    }

    // Pick highest coprime_drop, then prefer a smaller exact divisor only when
    // its coprime_drop is essentially tied with the larger multiple.
    let &(best_stride, _, best_coprime) = scores
        .iter()
        .max_by(|a, b| a.2.total_cmp(&b.2).then_with(|| b.0.cmp(&a.0)))?;

    let mut chosen = best_stride;
    for &(cand_stride, _, cand_coprime) in &scores {
        if cand_stride < chosen
            && chosen.is_multiple_of(cand_stride)
            && best_coprime - cand_coprime <= 0.12
            && cand_coprime >= best_coprime * 0.90
        {
            chosen = cand_stride;
        }
    }
    Some(chosen)
}

fn trim_padding_bounds(effective: &[u8], start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    let mut e = end.min(effective.len());
    // Trim leading runs of >= 8 uniform 0x00 or 0xFF bytes, preserving 4-byte alignment
    // so a leading 0x00/0xFF byte of the first aligned record is not sliced off.
    while s.checked_add(8).is_some_and(|next| next <= e) {
        let b = effective[s];
        if (b == 0x00 || b == 0xFF) && effective[s..s + 8].iter().all(|&x| x == b) {
            let mut run = s + 8;
            while run < e && effective[run] == b {
                run += 1;
            }
            s = (run & !3).max(start);
        } else {
            break;
        }
    }
    // Trim trailing runs of >= 8 uniform 0x00 or 0xFF bytes, preserving 4-byte alignment
    // so trailing zero/fill bytes of the last aligned record are not truncated.
    while e >= s.saturating_add(8) {
        let b = effective[e - 1];
        if (b == 0x00 || b == 0xFF) && effective[e - 8..e].iter().all(|&x| x == b) {
            let mut run = e - 8;
            while run > s && effective[run - 1] == b {
                run -= 1;
            }
            e = run.saturating_add(3).min(end) & !3;
            if e < run {
                e = run;
            }
        } else {
            break;
        }
    }
    (s, e)
}

fn validate_merged_region(
    effective: &[u8],
    raw_start: usize,
    raw_end: usize,
    stride: usize,
    opts: &RecordTableScanOptions,
) -> Option<RecordTable> {
    if stride == 0 || raw_end <= raw_start {
        return None;
    }
    let (start, trimmed_end) = trim_padding_bounds(effective, raw_start, raw_end);
    if trimmed_end <= start {
        return None;
    }
    let span = trimmed_end - start;
    let count = span / stride;
    let byte_len = count.checked_mul(stride)?;
    if count < opts.min_rows || byte_len < opts.min_bytes {
        return None;
    }
    let end = start.checked_add(byte_len)?;
    let slice = effective.get(start..end)?;
    if is_padding_or_uniform(slice) || is_ascii_text_region(slice) {
        return None;
    }

    let records = RuntimeFixedRecords::new(slice, stride).ok()?;
    if is_arm_code_region(slice)
        || is_thumb_code_region(&records)
        || is_pure_pointer_table(&records, effective.len())
    {
        return None;
    }

    let h_overall = shannon_entropy(slice);
    if h_overall < opts.min_overall_entropy || h_overall > 7.45 {
        return None;
    }

    let col_h = column_entropies(&records);
    let mean_col = col_h.iter().sum::<f64>() / (stride as f64);
    let min_col = col_h.iter().copied().fold(f64::INFINITY, f64::min);
    let max_col = col_h.iter().copied().fold(0.0f64, f64::max);

    // Reject uniform repeating rows and flat regions.
    if mean_col < 0.20 || min_col >= 2.2 || max_col < 0.50 {
        return None;
    }

    let entropy_drop = h_overall - mean_col;
    if entropy_drop < opts.min_entropy_drop || mean_col > h_overall * 0.80 {
        return None;
    }

    let h_coprime = mean_column_entropy(slice, stride.checked_add(1)?)?;
    let coprime_drop = h_coprime - mean_col;
    if coprime_drop < opts.min_coprime_drop {
        return None;
    }

    // Reject repeating tile/pattern runs with too few distinct rows or a single
    // dominant repeating row (>= 40% of all rows).
    let mut row_counts: BTreeMap<&[u8], usize> = BTreeMap::new();
    let mut max_row_freq = 0usize;
    for row in records.iter() {
        let entry = row_counts.entry(row).or_insert(0);
        *entry += 1;
        if *entry > max_row_freq {
            max_row_freq = *entry;
        }
    }
    let distinct_rows = row_counts.len();
    let min_distinct = (count / 4).max(4);
    if distinct_rows < min_distinct || max_row_freq.saturating_mul(100) >= count.saturating_mul(40)
    {
        return None;
    }

    let columns = infer_columns(&records, effective.len());

    Some(RecordTable {
        offset: start,
        stride,
        count,
        byte_len,
        distinct_rows,
        overall_entropy: h_overall,
        mean_column_entropy: mean_col,
        entropy_drop,
        coprime_drop,
        columns,
    })
}

/// Scan `rom` for fixed-stride record tables using [`RuntimeFixedRecords`] and
/// finite-sample-debiased column-entropy drop detection.
#[must_use]
pub fn scan_record_tables(rom: &[u8], opts: RecordTableScanOptions) -> Vec<RecordTable> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    let min_required = opts.min_bytes.max(SCAN_STEP_BYTES);
    if opts.candidate_strides.is_empty()
        || opts.min_rows == 0
        || effective_len < HEADER_SIZE.saturating_add(min_required)
    {
        return Vec::new();
    }

    let effective = &rom[..effective_len];
    let mut strides: Vec<usize> = opts
        .candidate_strides
        .iter()
        .copied()
        .filter(|&s| s > 0)
        .collect();
    strides.sort_unstable();
    strides.dedup();
    if strides.is_empty() {
        return Vec::new();
    }

    let raw_start = opts.start_offset.max(HEADER_SIZE);
    let start_aligned = match raw_start.checked_add(3) {
        Some(v) => v & !3,
        None => return Vec::new(),
    };

    // Coarse pass: classify overlapping 512-byte windows at 256-byte steps.
    let window_min_bytes = opts.min_bytes.min(SCAN_STEP_BYTES);
    let mut hits: Vec<(usize, usize, usize)> = Vec::new(); // (win_start, win_end, stride)
    let mut pos = start_aligned;
    while pos < effective_len {
        let win_end = pos.saturating_add(SCAN_WINDOW_BYTES).min(effective_len);
        let win_len = win_end - pos;
        if win_len < window_min_bytes {
            break;
        }
        if let Some(stride) = detect_window_stride(&effective[pos..win_end], &strides, &opts) {
            hits.push((pos, win_end, stride));
        }
        pos = match pos.checked_add(SCAN_STEP_BYTES) {
            Some(next) => next,
            None => break,
        };
    }

    if hits.is_empty() {
        return Vec::new();
    }

    // Merge adjacent/overlapping windows sharing the same winning stride.
    let mut merged: Vec<(usize, usize, usize)> = Vec::new();
    for (w_start, w_end, stride) in hits {
        if let Some(last) = merged.last_mut() {
            if last.2 == stride && w_start <= last.1 {
                if w_end > last.1 {
                    last.1 = w_end;
                }
                continue;
            }
        }
        merged.push((w_start, w_end, stride));
    }

    let mut candidates = Vec::new();
    for (m_start, m_end, stride) in merged {
        if let Some(tbl) = validate_merged_region(effective, m_start, m_end, stride, &opts) {
            candidates.push(tbl);
        }
    }

    // Resolve any overlapping candidates by keeping the stronger signal
    // (higher coprime_drop, breaking ties by larger byte_len then smaller stride).
    candidates.sort_by(|a, b| {
        b.coprime_drop
            .total_cmp(&a.coprime_drop)
            .then_with(|| b.byte_len.cmp(&a.byte_len))
            .then_with(|| a.stride.cmp(&b.stride))
    });
    let mut tables: Vec<RecordTable> = Vec::new();
    for cand in candidates {
        let cand_end = cand.offset.saturating_add(cand.byte_len);
        let overlaps = tables.iter().any(|kept| {
            let kept_end = kept.offset.saturating_add(kept.byte_len);
            cand.offset < kept_end && kept.offset < cand_end
        });
        if !overlaps {
            tables.push(cand);
        }
    }
    tables.sort_by_key(|t| t.offset);

    tables
}

#[cfg(test)]
mod tests {
    use super::*;
    use formatkit_schema::{csv_to_edits, records_to_csv, NoopHooks};

    fn build_synthetic_record_table_rom() -> Vec<u8> {
        let mut rom = vec![0xFFu8; 0x2000];
        // Embed a realistic 32-row x 16-byte item/monster stat table at 0x400:
        //   +0x00: u16 id/hp (varying low byte, small high byte 0..3)
        //   +0x02: u8  atk (varying 20..120)
        //   +0x03: u8  def (varying 10..90)
        //   +0x04: u32 rom pointer (0x08001000 + row * 32)
        //   +0x08: u8  element (0..3)
        //   +0x09: u8  flags (0x01 or 0x03)
        //   +0x0A: u16 price (low byte varying, high byte 0..4)
        //   +0x0C: u32 flags/zero-padded scalar (varying low byte, upper 3 bytes 0)
        let base = 0x400;
        for i in 0..32usize {
            let row = base + i * 16;
            let hp = (100 + i * 17) as u16;
            let atk = (20 + (i * 7) % 100) as u8;
            let def = (10 + (i * 11) % 80) as u8;
            let ptr = 0x0800_1000u32 + (i as u32) * 32;
            let elem = (i % 4) as u8;
            let flags = if i % 2 == 0 { 0x01 } else { 0x03 };
            let price = (50 + i * 25) as u16;
            let extra = (i as u32) * 3;

            rom[row..row + 2].copy_from_slice(&hp.to_le_bytes());
            rom[row + 2] = atk;
            rom[row + 3] = def;
            rom[row + 4..row + 8].copy_from_slice(&ptr.to_le_bytes());
            rom[row + 8] = elem;
            rom[row + 9] = flags;
            rom[row + 10..row + 12].copy_from_slice(&price.to_le_bytes());
            rom[row + 12..row + 16].copy_from_slice(&extra.to_le_bytes());
        }
        rom
    }

    #[test]
    fn scans_record_table_infers_columns_and_roundtrips_csv_patch_with_byte_conservation() {
        let rom = build_synthetic_record_table_rom();
        let tables = scan_record_tables(&rom, RecordTableScanOptions::default());
        assert_eq!(tables.len(), 1, "expected 1 table, got {tables:?}");
        let tbl = &tables[0];
        assert_eq!(tbl.offset, 0x400);
        assert_eq!(tbl.stride, 16);
        assert_eq!(tbl.count, 32);
        assert_eq!(tbl.byte_len, 512);
        assert!(tbl.entropy_drop >= 0.75);
        assert!(tbl.coprime_drop >= 0.45);
        assert!(
            tbl.columns.iter().any(|c| c.offset == 4 && c.kind == "rom_pointer"),
            "expected inferred rom_pointer at +0x04, got {:?}",
            tbl.columns
        );

        // Export SchemaDoc -> JSON -> SchemaDoc
        let schema = tbl.to_schema_doc();
        let json = schema.to_json_pretty().expect("serialize schema");
        let parsed = SchemaDoc::from_json(&json).expect("deserialize schema");
        assert_eq!(parsed, schema);

        // Decode & verify
        let decoded = formatkit_schema::decode(&schema, &rom, &NoopHooks).expect("decode table");
        let report = formatkit_schema::verify(&schema, &rom, &NoopHooks);
        assert!(report.ok, "verify issues: {:?}", report.issues);

        // Export CSV, modify row 0's first field, patch back, and verify byte conservation!
        let csv = records_to_csv(&decoded).expect("records_to_csv");
        let mut lines: Vec<String> = csv.lines().map(String::from).collect();
        assert_eq!(lines.len(), 33); // header + 32 rows

        // Edit row 0's `u8_02` (atk, originally 20) -> 99
        let headers: Vec<&str> = lines[0].split(',').collect();
        let atk_col = headers
            .iter()
            .position(|&h| h == "u8_02")
            .expect("u8_02 column in CSV");
        let mut row0_cells: Vec<String> = lines[1].split(',').map(String::from).collect();
        assert_eq!(row0_cells[atk_col], "20");
        row0_cells[atk_col] = "99".into();
        lines[1] = row0_cells.join(",");
        let edited_csv = format!("{}\n", lines.join("\n"));

        let edits = csv_to_edits(&edited_csv).expect("csv_to_edits");
        let patched = formatkit_schema::patch(&schema, &rom, &edits, &NoopHooks)
            .expect("patch ROM from edited CSV");

        // Strict byte conservation: ONLY byte 0x402 changed (20 -> 99)!
        assert_eq!(patched.len(), rom.len());
        let diff_offsets: Vec<usize> = rom
            .iter()
            .zip(patched.iter())
            .enumerate()
            .filter_map(|(idx, (a, b))| (a != b).then_some(idx))
            .collect();
        assert_eq!(diff_offsets, vec![0x402]);
        assert_eq!(patched[0x402], 99);
    }

    #[test]
    fn rejects_padding_ascii_arm_code_and_repeating_patterns() {
        let mut rom = vec![0x00u8; 0x3000];
        // 0x400..0x800: 0xFF padding
        rom[0x400..0x800].fill(0xFF);
        // 0x800..0xC00: ASCII text
        let text = b"THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG 0123456789!         ";
        for chunk in rom[0x800..0xC00].chunks_exact_mut(text.len()) {
            chunk.copy_from_slice(text);
        }
        // 0xC00..0x1000: Uniform repeating 8-byte pattern
        let pat = [0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0];
        for chunk in rom[0xC00..0x1000].as_chunks_mut::<8>().0 {
            chunk.copy_from_slice(&pat);
        }
        // 0x1000..0x1400: Simulated ARM code (byte 3 is 0xE* condition AL)
        for (i, word) in rom[0x1000..0x1400].as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let inst = 0xE3A0_0000u32 | ((i as u32 * 37) & 0x0FFF_FFFF);
            *word = inst.to_le_bytes();
        }
        // 0x1400..0x1C00: High-entropy pseudo-random noise (LCG)
        let mut state = 0x1234_5678u32;
        for b in &mut rom[0x1400..0x1C00] {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (state >> 24) as u8;
        }

        let tables = scan_record_tables(&rom, RecordTableScanOptions::default());
        assert!(
            tables.is_empty(),
            "expected zero false positives, got {tables:?}"
        );
    }

    #[test]
    fn explicit_export_record_table_schema_decodes_cleanly() {
        let rom = build_synthetic_record_table_rom();
        let schema = export_record_table_schema(0x400, 16, 32, "explicit.items");
        let report = formatkit_schema::verify(&schema, &rom, &NoopHooks);
        assert!(report.ok, "verify issues: {:?}", report.issues);

        let inferred = export_record_table_schema_from_rom(&rom, 0x400, 16, 32, "inferred.items")
            .expect("export from rom");
        let report2 = formatkit_schema::verify(&inferred, &rom, &NoopHooks);
        assert!(report2.ok, "verify issues: {:?}", report2.issues);

        // Edge-case rejections: stride == 0, count == 0, overflow, OOB
        assert!(export_record_table_schema_from_rom(&rom, 0x400, 0, 32, "bad").is_err());
        assert!(export_record_table_schema_from_rom(&rom, 0x400, 16, 0, "bad").is_err());
        assert!(export_record_table_schema_from_rom(&rom, 0x400, usize::MAX, 2, "bad").is_err());
        assert!(export_record_table_schema_from_rom(&rom, usize::MAX, 16, 1, "bad").is_err());
        assert!(export_record_table_schema_from_rom(&rom, 0x1FF0, 16, 4, "bad").is_err());
    }

    #[test]
    fn rejects_thumb_veneers_and_thumb_function_stubs() {
        let mut rom = vec![0x00u8; 0x3000];

        // 0x0C0..0x4C0: 128 x 8-byte Thumb long-branch veneers (`LDR r4, [pc, #0]; BX r4; .word 0x08xxxxxx`)
        for i in 0..128usize {
            let off = 0xC0 + i * 8;
            let target = 0x0800_1001u32 + (i as u32) * 0x24;
            rom[off..off + 2].copy_from_slice(&0x4C00u16.to_le_bytes()); // LDR r4, [pc, #0]
            rom[off + 2..off + 4].copy_from_slice(&0x4720u16.to_le_bytes()); // BX r4
            rom[off + 4..off + 8].copy_from_slice(&target.to_le_bytes());
        }

        // 0x800..0xC80: 36 x 32-byte repeated Thumb function stubs (`LDR [pc]`, `BL`, `B`)
        for i in 0..36usize {
            let off = 0x800 + i * 32;
            let stub: [u16; 16] = [
                0xB500,                   // PUSH {lr}
                0x4904,                   // LDR r1, [pc, #16]
                0x1840,                   // ADDS r0, r0, r1
                0x780A,                   // LDRB r2, [r1, #0]
                0x0252,                   // LSLS r2, r2, #9
                0x19D2,                   // ADDS r2, r2, r7
                0x2100 | (i as u16),      // MOVS r1, #i
                0xF00F,                   // BL hi
                0xFF00 | (i as u16 * 3),  // BL lo
                0xE16E,                   // B +0x2DC
                0xBC02,                   // POP {r1}
                0x4708,                   // BX r1
                0x4064,
                0x0202,
                0x44EC,
                0x0202,
            ];
            for (j, hw) in stub.iter().enumerate() {
                rom[off + j * 2..off + j * 2 + 2].copy_from_slice(&hw.to_le_bytes());
            }
        }

        let tables = scan_record_tables(&rom, RecordTableScanOptions::default());
        assert!(
            tables.is_empty(),
            "expected Thumb veneers and stubs to be rejected, got {tables:?}"
        );
    }

    #[test]
    fn inferred_columns_tile_stride_and_csv_patch_roundtrips_pointer_u16_u32_columns() {
        let rom = build_synthetic_record_table_rom();
        let tables = scan_record_tables(&rom, RecordTableScanOptions::default());
        assert_eq!(tables.len(), 1);
        let tbl = &tables[0];

        // Verify InferredColumn tiles 0..stride with zero overlap and zero gap
        let mut cursor = 0usize;
        for col in &tbl.columns {
            assert_eq!(
                col.offset, cursor,
                "gap or overlap before column {col:?} in {:?}",
                tbl.columns
            );
            assert!(matches!(col.width, 1 | 2 | 4));
            cursor += col.width;
        }
        assert_eq!(cursor, tbl.stride);

        // Round-trip CSV edit across u16_00, u8_02, and ptr_04 (0x08xxxxxx pointer column)
        let schema = tbl.to_schema_doc();
        let decoded = formatkit_schema::decode(&schema, &rom, &NoopHooks).expect("decode");
        let csv = records_to_csv(&decoded).expect("records_to_csv");
        let mut lines: Vec<String> = csv.lines().map(String::from).collect();
        let headers: Vec<&str> = lines[0].split(',').collect();

        let hp_col = headers.iter().position(|&h| h == "u16_00").expect("u16_00");
        let ptr_col = headers.iter().position(|&h| h == "ptr_04").expect("ptr_04");

        let mut row0: Vec<String> = lines[1].split(',').map(String::from).collect();
        assert_eq!(row0[hp_col], "100");
        assert_eq!(row0[ptr_col], format!("{}", 0x0800_1000u32));

        let new_hp: u16 = 0x1234;
        let new_ptr: u32 = 0x0801_2ABC;
        row0[hp_col] = new_hp.to_string();
        row0[ptr_col] = new_ptr.to_string();
        lines[1] = row0.join(",");
        let edited_csv = format!("{}\n", lines.join("\n"));

        let edits = csv_to_edits(&edited_csv).expect("csv_to_edits");
        let patched = formatkit_schema::patch(&schema, &rom, &edits, &NoopHooks)
            .expect("patch pointer + u16 columns from CSV");

        assert_eq!(patched.len(), rom.len());
        assert_eq!(&patched[0x400..0x402], &new_hp.to_le_bytes());
        assert_eq!(&patched[0x404..0x408], &new_ptr.to_le_bytes());

        // Strict byte conservation: ONLY bytes 0x400..0x402 and 0x404..0x407 changed
        // (0x407 remains 0x08 Wait State 0 bus prefix)!
        let diff_offsets: Vec<usize> = rom
            .iter()
            .zip(patched.iter())
            .enumerate()
            .filter_map(|(idx, (a, b))| (a != b).then_some(idx))
            .collect();
        assert_eq!(diff_offsets, vec![0x400, 0x401, 0x404, 0x405, 0x406]);
    }

    #[test]
    fn trim_padding_preserves_four_byte_alignment_when_first_record_byte_is_zero() {
        let mut rom = vec![0x00u8; 0x2000];
        // Table starts at 0x400 (4-byte aligned), and row 0's byte 0 is 0x00!
        for i in 0..32usize {
            let row = 0x400 + i * 16;
            let hp = (i * 0x100) as u16; // row 0 has 0x00, 0x00 at +0..+2!
            let atk = (20 + (i * 7) % 100) as u8;
            let def = (10 + (i * 11) % 80) as u8;
            let ptr = 0x0800_1000u32 + (i as u32) * 32;
            let price = (50 + i * 25) as u16;
            rom[row..row + 2].copy_from_slice(&hp.to_le_bytes());
            rom[row + 2] = atk;
            rom[row + 3] = def;
            rom[row + 4..row + 8].copy_from_slice(&ptr.to_le_bytes());
            rom[row + 8] = (i % 4) as u8;
            rom[row + 9] = if i % 2 == 0 { 0x01 } else { 0x03 };
            rom[row + 10..row + 12].copy_from_slice(&price.to_le_bytes());
            rom[row + 12..row + 16].copy_from_slice(&((i as u32) * 3).to_le_bytes());
        }
        let tables = scan_record_tables(&rom, RecordTableScanOptions::default());
        assert_eq!(tables.len(), 1);
        assert_eq!(
            tables[0].offset, 0x400,
            "expected 4-byte-aligned offset 0x400, got 0x{:X}",
            tables[0].offset
        );
    }

    #[test]
    fn scan_record_tables_supports_min_bytes_above_scan_window() {
        // Place a 2 KiB (128 x 16-byte) record table at 0x400 and a smaller 512 B (32 x 16-byte)
        // table at 0x1400; with opts.min_bytes = 1024 only the 2 KiB table should be returned.
        let mut rom = vec![0xFFu8; 0x2000];
        let write_rows = |buf: &mut [u8], base: usize, count: usize| {
            for i in 0..count {
                let row = base + i * 16;
                let hp = (100 + i * 5) as u16;
                let atk = (20 + (i * 7) % 100) as u8;
                let def = (10 + (i * 11) % 80) as u8;
                let ptr = 0x0800_1000u32 + (i as u32) * 32;
                let price = (50 + i * 25) as u16;
                buf[row..row + 2].copy_from_slice(&hp.to_le_bytes());
                buf[row + 2] = atk;
                buf[row + 3] = def;
                buf[row + 4..row + 8].copy_from_slice(&ptr.to_le_bytes());
                buf[row + 8] = (i % 4) as u8;
                buf[row + 9] = if i % 2 == 0 { 0x01 } else { 0x03 };
                buf[row + 10..row + 12].copy_from_slice(&price.to_le_bytes());
                buf[row + 12..row + 16].copy_from_slice(&((i as u32) * 3).to_le_bytes());
            }
        };
        write_rows(&mut rom, 0x400, 128);
        write_rows(&mut rom, 0x1400, 32);

        let opts = RecordTableScanOptions {
            min_bytes: 1024,
            ..RecordTableScanOptions::default()
        };
        let tables = scan_record_tables(&rom, opts);
        assert_eq!(tables.len(), 1, "expected only the >= 1024-byte table");
        assert_eq!(tables[0].offset, 0x400);
        assert_eq!(tables[0].stride, 16);
        assert!(tables[0].byte_len >= 1024);
    }
}
