//! CLI subcommands for scanning GBA ROM pointer tables & fixed-stride record tables
//! and exporting `formatkit.schema/1` JSON schemas (`gbakit table scan | export-schema`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Subcommand, ValueEnum};
use gbakit::rom::{
    export_pointer_table_schema, export_record_table_schema_from_rom, scan_pointer_tables,
    scan_record_tables, PointerTableScanOptions, RecordTableScanOptions,
};

/// Table kind filter for `gbakit table scan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TableScanKind {
    /// Scan Wait State 0 (`0x08000000`) ROM pointer tables only.
    Pointer,
    /// Scan fixed-stride structured data record tables only.
    Record,
    /// Scan both pointer tables and fixed-stride record tables.
    All,
}

/// Table kind selector for `gbakit table export-schema`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TableExportKind {
    /// Wait State 0 (`0x08000000`) ROM pointer table (`BodySpec::PointerTable`).
    Pointer,
    /// Fixed-stride structured data record table (`BodySpec::RecordTable`).
    Record,
}

#[derive(Subcommand, Debug)]
pub enum TableCommands {
    /// Discover Wait State 0 pointer tables and/or fixed-stride record tables in a GBA ROM
    Scan {
        /// Path to the input GBA ROM file
        rom: PathBuf,
        /// Which table kinds to scan (`pointer`, `record`, or `all`)
        #[arg(long = "kind", value_enum, default_value_t = TableScanKind::All)]
        kind: TableScanKind,
        /// Minimum number of entries/rows required (overrides default 8 for pointer, 16 for record)
        #[arg(long = "min-entries")]
        min_entries: Option<usize>,
        /// Maximum number of tables to display per kind
        #[arg(long = "limit")]
        limit: Option<usize>,
    },
    /// Export a ready-to-edit formatkit.schema/1 JSON schema for a ROM pointer or record table
    ExportSchema {
        /// Path to the input GBA ROM file
        rom: PathBuf,
        /// Starting ROM byte offset (hex with 0x prefix or decimal)
        #[arg(long = "offset")]
        offset: String,
        /// Number of entries (pointer table) or rows (record table)
        #[arg(long = "count")]
        count: usize,
        /// Byte stride per row (required for `--kind record`, infers `--kind record` if omitted)
        #[arg(long = "stride")]
        stride: Option<usize>,
        /// Table kind (`pointer` or `record`; defaults to `record` when `--stride` is set, else `pointer`)
        #[arg(long = "kind", value_enum)]
        kind: Option<TableExportKind>,
        /// Optional custom schema ID
        #[arg(long = "id")]
        id: Option<String>,
        /// Output path for the formatkit.schema/1 JSON document (prints to stdout if omitted)
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
    },
}

fn parse_offset(s: &str) -> Result<usize, String> {
    let trimmed = s.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16).map_err(|e| format!("invalid --offset `{s}`: {e}"))
    } else if trimmed
        .bytes()
        .any(|b| matches!(b, b'a'..=b'f' | b'A'..=b'F'))
    {
        usize::from_str_radix(trimmed, 16).map_err(|e| format!("invalid --offset `{s}`: {e}"))
    } else {
        trimmed
            .parse::<usize>()
            .map_err(|e| format!("invalid --offset `{s}`: {e}"))
    }
}

fn write_file_with_parents(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.is_dir() {
        return Err(format!(
            "refusing to write file output to existing directory {}",
            path.display()
        ));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn dispatch_table(cmd: TableCommands, as_json: bool) -> Result<(), String> {
    match cmd {
        TableCommands::Scan {
            rom,
            kind,
            min_entries,
            limit,
        } => cmd_table_scan(&rom, kind, min_entries, limit, as_json),
        TableCommands::ExportSchema {
            rom,
            offset,
            count,
            stride,
            kind,
            id,
            output,
        } => cmd_table_export_schema(&rom, &offset, count, stride, kind, id.as_deref(), output.as_deref(), as_json),
    }
}

fn cmd_table_scan(
    rom_path: &Path,
    kind: TableScanKind,
    min_entries: Option<usize>,
    limit: Option<usize>,
    as_json: bool,
) -> Result<(), String> {
    if min_entries == Some(0) {
        return Err("usage: `--min-entries` must be at least 1".into());
    }
    let bytes = fs::read(rom_path).map_err(|e| format!("read {}: {e}", rom_path.display()))?;

    let pointer_tables = if matches!(kind, TableScanKind::Pointer | TableScanKind::All) {
        let mut opts = PointerTableScanOptions::default();
        if let Some(min) = min_entries {
            opts.min_entries = min;
        }
        scan_pointer_tables(&bytes, opts)
    } else {
        Vec::new()
    };

    let record_tables = if matches!(kind, TableScanKind::Record | TableScanKind::All) {
        let mut opts = RecordTableScanOptions::default();
        if let Some(min) = min_entries {
            opts.min_rows = min;
        }
        scan_record_tables(&bytes, opts)
    } else {
        Vec::new()
    };

    let total_pointer_tables = pointer_tables.len();
    let total_record_tables = record_tables.len();

    let ptr_slice = match limit {
        Some(lim) => &pointer_tables[..pointer_tables.len().min(lim)],
        None => &pointer_tables[..],
    };
    let rec_slice = match limit {
        Some(lim) => &record_tables[..record_tables.len().min(lim)],
        None => &record_tables[..],
    };

    if as_json {
        let ptr_items: Vec<serde_json::Value> = ptr_slice
            .iter()
            .map(|t| {
                serde_json::json!({
                    "offset": format!("0x{:08X}", t.offset),
                    "byte_len": t.byte_len,
                    "entries": t.entries.len(),
                    "non_null_count": t.non_null_count,
                    "distinct_targets": t.distinct_targets,
                    "min_target_offset": format!("0x{:08X}", t.min_target_offset),
                    "max_target_offset": format!("0x{:08X}", t.max_target_offset),
                    "aligned2_percent": t.aligned2_percent,
                    "aligned4_percent": t.aligned4_percent,
                    "monotonic_ascending": t.monotonic_ascending,
                })
            })
            .collect();

        let rec_items: Vec<serde_json::Value> = rec_slice
            .iter()
            .map(|t| {
                serde_json::json!({
                    "offset": format!("0x{:08X}", t.offset),
                    "stride": t.stride,
                    "count": t.count,
                    "byte_len": t.byte_len,
                    "distinct_rows": t.distinct_rows,
                    "overall_entropy": (t.overall_entropy * 1000.0).round() / 1000.0,
                    "mean_column_entropy": (t.mean_column_entropy * 1000.0).round() / 1000.0,
                    "entropy_drop": (t.entropy_drop * 1000.0).round() / 1000.0,
                    "coprime_drop": (t.coprime_drop * 1000.0).round() / 1000.0,
                    "columns": t.columns,
                })
            })
            .collect();

        let kind_str = match kind {
            TableScanKind::Pointer => "pointer",
            TableScanKind::Record => "record",
            TableScanKind::All => "all",
        };
        let payload = serde_json::json!({
            "ok": true,
            "rom_path": rom_path.display().to_string(),
            "rom_bytes": bytes.len(),
            "kind": kind_str,
            "total_pointer_tables": total_pointer_tables,
            "total_record_tables": total_record_tables,
            "pointer_tables": ptr_items,
            "record_tables": rec_items,
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{text}");
    } else {
        println!(
            "Table Scan: {} ({} bytes)",
            rom_path.display(),
            bytes.len()
        );
        if matches!(kind, TableScanKind::Pointer | TableScanKind::All) {
            println!(
                "Pointer Tables: {} discovered (showing {})",
                total_pointer_tables,
                ptr_slice.len()
            );
            for t in ptr_slice {
                println!(
                    "  0x{:08X}  {:4} entries ({:5} B)  distinct={:<4}  targets=0x{:06X}..0x{:06X}  align4={}%{}",
                    t.offset,
                    t.entries.len(),
                    t.byte_len,
                    t.distinct_targets,
                    t.min_target_offset,
                    t.max_target_offset,
                    t.aligned4_percent,
                    if t.monotonic_ascending { " [asc]" } else { "" },
                );
            }
        }
        if matches!(kind, TableScanKind::Record | TableScanKind::All) {
            println!(
                "Record Tables:  {} discovered (showing {})",
                total_record_tables,
                rec_slice.len()
            );
            for t in rec_slice {
                println!(
                    "  0x{:08X}  {:4} rows x {:2} B ({:6} B)  distinct={:<4}  H={:.2} -> {:.2} (drop={:.2}, coprime={:.2})",
                    t.offset,
                    t.count,
                    t.stride,
                    t.byte_len,
                    t.distinct_rows,
                    t.overall_entropy,
                    t.mean_column_entropy,
                    t.entropy_drop,
                    t.coprime_drop,
                );
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_table_export_schema(
    rom_path: &Path,
    offset_str: &str,
    count: usize,
    stride: Option<usize>,
    kind: Option<TableExportKind>,
    custom_id: Option<&str>,
    out_path: Option<&Path>,
    as_json: bool,
) -> Result<(), String> {
    if count == 0 {
        return Err("usage: `--count` must be at least 1".into());
    }
    let offset = parse_offset(offset_str)?;
    let bytes = fs::read(rom_path).map_err(|e| format!("read {}: {e}", rom_path.display()))?;

    let resolved_kind = match kind {
        Some(k) => k,
        None => {
            if stride.is_some() {
                TableExportKind::Record
            } else {
                TableExportKind::Pointer
            }
        }
    };

    let (schema, kind_label, resolved_stride) = match resolved_kind {
        TableExportKind::Pointer => {
            if stride.is_some() {
                return Err(
                    "usage: `--stride` cannot be used with `--kind pointer` (pointer entries are always 4 bytes)"
                        .into(),
                );
            }
            let byte_len = count
                .checked_mul(4)
                .ok_or_else(|| "pointer table byte length overflow".to_string())?;
            let end = offset
                .checked_add(byte_len)
                .ok_or_else(|| "pointer table end offset overflow".to_string())?;
            if end > bytes.len() {
                return Err(format!(
                    "pointer table at 0x{offset:X} ({count} entries = {byte_len} B) exceeds ROM size {}",
                    bytes.len()
                ));
            }
            let id = custom_id
                .map(String::from)
                .unwrap_or_else(|| format!("gba.pointer_table.0x{offset:08x}"));
            let doc = export_pointer_table_schema(offset, count, id);
            (doc, "pointer", 4usize)
        }
        TableExportKind::Record => {
            let s = stride.ok_or_else(|| {
                "usage: `--stride <n>` is required when exporting a `--kind record` table schema"
                    .to_string()
            })?;
            if s == 0 {
                return Err("usage: `--stride` must be at least 1".into());
            }
            let id = custom_id
                .map(String::from)
                .unwrap_or_else(|| format!("gba.record_table.0x{offset:08x}_s{s}"));
            let doc = export_record_table_schema_from_rom(&bytes, offset, s, count, id)
                .map_err(|e| format!("export record table schema: {e}"))?;
            (doc, "record", s)
        }
    };

    let schema_json = schema
        .to_json_pretty()
        .map_err(|e| format!("serialize schema: {e}"))?;

    if let Some(out) = out_path {
        write_file_with_parents(out, schema_json.as_bytes())?;
        if as_json {
            let payload = serde_json::json!({
                "ok": true,
                "schema_id": schema.id,
                "schema_version": schema.schema_version,
                "kind": kind_label,
                "offset": format!("0x{:08X}", offset),
                "count": count,
                "stride": resolved_stride,
                "output": out.display().to_string(),
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
            );
        } else {
            println!(
                "Exported {} {} table schema `{}` (0x{:08X}, {} x {} B) -> {}",
                schema.schema_version,
                kind_label,
                schema.id,
                offset,
                count,
                resolved_stride,
                out.display()
            );
        }
    } else {
        println!("{schema_json}");
    }

    Ok(())
}
