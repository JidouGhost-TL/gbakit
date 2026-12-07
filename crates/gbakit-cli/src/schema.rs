//! CLI subcommands for `formatkit.schema/1` binary schema inspection,
//! verification, round-trip patching (`gbakit schema ...`), and exporting
//! embedded GBA save definitions (`gbakit save export-schema ...`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use formatkit_schema::{
    self, csv_to_edits, lut_to_csv, records_to_csv, DecodedDoc, FieldEdit, SchemaDoc, Value,
};
use gbakit::save::GbaSchemaHooks;

#[derive(Subcommand, Debug)]
pub enum SchemaCommands {
    /// Decode a binary file using a formatkit.schema/1 JSON schema
    Decode {
        /// Path to the input binary file
        input: PathBuf,
        /// Path to the formatkit.schema/1 JSON schema
        #[arg(long = "schema")]
        schema: PathBuf,
        /// Optional path to export decoded values as RFC-4180 CSV
        #[arg(long = "csv")]
        csv: Option<PathBuf>,
    },
    /// Verify a binary file against a formatkit.schema/1 JSON schema
    Verify {
        /// Path to the input binary file
        input: PathBuf,
        /// Path to the formatkit.schema/1 JSON schema
        #[arg(long = "schema")]
        schema: PathBuf,
    },
    /// Patch a binary file using a formatkit.schema/1 JSON schema with conservation and checksum re-signing
    Patch {
        /// Path to the input binary file
        input: PathBuf,
        /// Path to the formatkit.schema/1 JSON schema
        #[arg(long = "schema")]
        schema: PathBuf,
        /// Field edit in `path=value` form (repeatable)
        #[arg(long = "set")]
        set: Vec<String>,
        /// Path to an RFC-4180 CSV file containing edits
        #[arg(long = "csv")]
        csv: Option<PathBuf>,
        /// Output path for the patched binary file
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
    },
}

fn load_schema(path: &Path) -> Result<SchemaDoc, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    SchemaDoc::from_json(&text).map_err(|e| format!("parse schema {}: {e}", path.display()))
}

fn write_file_with_parents(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

fn escape_csv_cell(cell: &str, out: &mut String) {
    let needs_quotes =
        cell.contains(',') || cell.contains('"') || cell.contains('\n') || cell.contains('\r');
    if !needs_quotes {
        out.push_str(cell);
        return;
    }
    out.push('"');
    for ch in cell.chars() {
        if ch == '"' {
            out.push_str("\"\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
}

fn value_to_csv_cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        Value::Int(v) => v.to_string(),
        Value::UInt(v) => v.to_string(),
        Value::Float(v) => v.to_string(),
        Value::String(s) => s.clone(),
        Value::TextEntry { text: Some(s), .. } => s.clone(),
        Value::TextEntry { raw, text: None } | Value::Bytes(raw) => {
            raw.iter().map(|b| format!("{b:02X}")).collect()
        }
        Value::Flags { raw, .. } => raw.to_string(),
        Value::Array(items) => items
            .iter()
            .map(value_to_csv_cell)
            .collect::<Vec<_>>()
            .join(";"),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| format!("{k}={}", value_to_csv_cell(v)))
            .collect::<Vec<_>>()
            .join(";"),
        _ => String::new(),
    }
}

fn doc_to_csv(doc: &DecodedDoc) -> Result<String, String> {
    if let Some(obj) = doc.value.as_object() {
        if obj.get("rows").and_then(Value::as_array).is_some() {
            return records_to_csv(doc).map_err(|e| format!("export records CSV: {e}"));
        }
        if obj.get("lut").and_then(Value::as_array).is_some() {
            return lut_to_csv(doc).map_err(|e| format!("export LUT CSV: {e}"));
        }
        let mut out = String::from("path,value\n");
        for (k, v) in obj {
            escape_csv_cell(k, &mut out);
            out.push(',');
            let cell = value_to_csv_cell(v);
            escape_csv_cell(&cell, &mut out);
            out.push('\n');
        }
        return Ok(out);
    }
    Err("decoded document root is not an object; cannot export CSV".into())
}

fn parse_edit_value(raw: &str) -> Value {
    let s = raw.trim();
    if s == "null" {
        return Value::Null;
    }
    if s == "true" {
        return Value::Bool(true);
    }
    if s == "false" {
        return Value::Bool(false);
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if let Ok(v) = u64::from_str_radix(hex, 16) {
            return Value::UInt(v);
        }
    }
    if let Ok(v) = s.parse::<u64>() {
        return Value::UInt(v);
    }
    if let Ok(v) = s.parse::<i64>() {
        return Value::Int(v);
    }
    if let Ok(v) = s.parse::<f64>() {
        if v.is_finite() {
            return Value::Float(v);
        }
    }
    if (s.starts_with('[') && s.ends_with(']')) || (s.starts_with('{') && s.ends_with('}')) {
        if let Ok(jv) = serde_json::from_str::<serde_json::Value>(s) {
            return Value::from_json(&jv);
        }
    }
    Value::String(raw.to_owned())
}

fn parse_csv_rows_simple(input: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut after_quote = false;
    let mut cell_started = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                    after_quote = true;
                }
            } else {
                cell.push(ch);
            }
        } else if after_quote {
            match ch {
                ',' => {
                    row.push(std::mem::take(&mut cell));
                    after_quote = false;
                    cell_started = false;
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                    after_quote = false;
                    cell_started = false;
                }
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                    after_quote = false;
                    cell_started = false;
                }
                other => {
                    return Err(format!(
                        "unexpected character `{other}` after closing CSV quote"
                    ));
                }
            }
        } else {
            match ch {
                '"' if !cell_started => {
                    in_quotes = true;
                    cell_started = true;
                }
                ',' => {
                    row.push(std::mem::take(&mut cell));
                    cell_started = false;
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                    cell_started = false;
                }
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                    cell_started = false;
                }
                other => {
                    cell.push(other);
                    cell_started = true;
                }
            }
        }
    }
    if in_quotes {
        return Err("unterminated quoted CSV field".into());
    }
    if cell_started || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

fn parse_edits_csv(csv_text: &str) -> Result<Vec<FieldEdit>, String> {
    let rows = parse_csv_rows_simple(csv_text)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let header = &rows[0];
    if header.len() == 2 && header[0] == "path" && header[1] == "value" {
        let mut edits = Vec::with_capacity(rows.len().saturating_sub(1));
        for (idx, row) in rows.iter().enumerate().skip(1) {
            if row.len() != 2 {
                return Err(format!(
                    "CSV row {} has {} columns, expected 2 (path,value)",
                    idx + 1,
                    row.len()
                ));
            }
            if row[0].is_empty() {
                continue;
            }
            edits.push(FieldEdit::new(row[0].clone(), parse_edit_value(&row[1])));
        }
        return Ok(edits);
    }
    csv_to_edits(csv_text).map_err(|e| format!("parse CSV edits: {e}"))
}

pub fn dispatch_schema(cmd: SchemaCommands, as_json: bool) -> Result<(), String> {
    let hooks = GbaSchemaHooks::new();

    match cmd {
        SchemaCommands::Decode { input, schema, csv } => {
            let doc_schema = load_schema(&schema)?;
            let bytes =
                fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?;
            let decoded = formatkit_schema::decode(&doc_schema, &bytes, &hooks)
                .map_err(|e| format!("schema decode failed: {e}"))?;

            if let Some(ref csv_path) = csv {
                let csv_text = doc_to_csv(&decoded)?;
                write_file_with_parents(csv_path, csv_text.as_bytes())?;
            }

            if as_json {
                let payload = serde_json::json!({
                    "ok": true,
                    "schema_id": decoded.schema_id,
                    "checksums": decoded.checksum_results,
                    "value": decoded.value.to_json(),
                    "total_bytes": bytes.len(),
                    "unclaimed_gaps": decoded.unclaimed_gaps.len(),
                    "csv": csv.as_ref().map(|p| p.display().to_string()),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Decoded `{}` ({} bytes, {} checksum(s))",
                    decoded.schema_id,
                    bytes.len(),
                    decoded.checksum_results.len()
                );
                if let Some(obj) = decoded.value.as_object() {
                    for (k, v) in obj {
                        println!("  {k}: {}", value_to_csv_cell(v));
                    }
                }
                if let Some(csv_path) = csv {
                    println!("Wrote CSV to {}", csv_path.display());
                }
            }
            Ok(())
        }
        SchemaCommands::Verify { input, schema } => {
            let doc_schema = load_schema(&schema)?;
            let bytes =
                fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?;
            let report = formatkit_schema::verify(&doc_schema, &bytes, &hooks);

            if as_json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("serialize verify report: {e}"))?;
                println!("{text}");
            } else {
                println!(
                    "Schema Verification (`{}`): {}",
                    report.schema_id,
                    if report.ok { "PASS" } else { "FAIL" }
                );
                println!(
                    "  Guards:    outer={}, inner={}",
                    if report.outer_guards_ok { "OK" } else { "FAIL" },
                    if report.inner_guards_ok { "OK" } else { "FAIL" }
                );
                println!(
                    "  Coverage:  {} ({}/{} bytes claimed)",
                    if report.coverage_ok { "OK" } else { "FAIL" },
                    report.claimed_bytes,
                    report.total_bytes
                );
                println!(
                    "  Checksums: {}/{} valid",
                    report.checksums.iter().filter(|c| c.ok).count(),
                    report.checksums.len()
                );
                if !report.issues.is_empty() {
                    println!("  Issues ({}):", report.issues.len());
                    for issue in &report.issues {
                        match &issue.path {
                            Some(p) => println!("    - [{}] {}: {}", issue.category, p, issue.message),
                            None => println!("    - [{}] {}", issue.category, issue.message),
                        }
                    }
                }
            }

            if report.ok {
                Ok(())
            } else {
                Err(format!(
                    "schema verification failed with {} issue(s)",
                    report.issues.len()
                ))
            }
        }
        SchemaCommands::Patch {
            input,
            schema,
            set,
            csv,
            output,
        } => {
            if set.is_empty() && csv.is_none() {
                return Err(
                    "usage: `gbakit schema patch <input> --schema <schema.json> (--set <path=val>... | --csv <edits.csv>) -o <output>`".into(),
                );
            }
            let doc_schema = load_schema(&schema)?;
            let bytes =
                fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?;

            let mut edits: Vec<FieldEdit> = Vec::new();
            if let Some(ref csv_path) = csv {
                let csv_text = fs::read_to_string(csv_path)
                    .map_err(|e| format!("read {}: {e}", csv_path.display()))?;
                edits.extend(parse_edits_csv(&csv_text)?);
            }
            for item in &set {
                let (path, val_str) = item.split_once('=').ok_or_else(|| {
                    format!("invalid --set argument `{item}`: expected `<path>=<value>`")
                })?;
                if path.trim().is_empty() {
                    return Err(format!("invalid --set argument `{item}`: empty path"));
                }
                edits.push(FieldEdit::new(path.trim().to_owned(), parse_edit_value(val_str)));
            }

            let patched = formatkit_schema::patch(&doc_schema, &bytes, &edits, &hooks)
                .map_err(|e| format!("schema patch failed: {e}"))?;
            write_file_with_parents(&output, &patched)?;

            if as_json {
                let payload = serde_json::json!({
                    "ok": true,
                    "schema_id": doc_schema.id,
                    "edits_applied": edits.len(),
                    "output": output.display().to_string(),
                    "bytes": patched.len(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Patched `{}` ({} edit(s)) -> {} ({} bytes)",
                    doc_schema.id,
                    edits.len(),
                    output.display(),
                    patched.len()
                );
            }
            Ok(())
        }
    }
}

/// Export an embedded GBA save definition (looked up by game code or ID) as a
/// `formatkit.schema/1` JSON document.
pub fn cmd_save_export_schema(
    game_code_or_id: &str,
    out_path: Option<&Path>,
    as_json: bool,
) -> Result<(), String> {
    let def = gbakit::saves::find(game_code_or_id)
        .map_err(|e| format!("lookup save definition `{game_code_or_id}`: {e}"))?
        .ok_or_else(|| format!("unknown GBA save definition `{game_code_or_id}`"))?;

    let schema = def
        .to_schema_doc()
        .map_err(|e| format!("convert save definition `{}` to schema: {e}", def.id))?;
    let schema_json = schema
        .to_json_pretty()
        .map_err(|e| format!("serialize schema `{}`: {e}", def.id))?;

    if let Some(out) = out_path {
        write_file_with_parents(out, schema_json.as_bytes())?;
        if as_json {
            let payload = serde_json::json!({
                "ok": true,
                "id": def.id,
                "game_code": def.game_code,
                "title": def.title,
                "schema_version": schema.schema_version,
                "output": out.display().to_string(),
                "fields": def.fields.len(),
                "checksums": def.checksums.len(),
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
            );
        } else {
            println!(
                "Exported {} schema for `{}` ({}) -> {} ({} fields, {} checksums)",
                schema.schema_version,
                def.id,
                def.game_code,
                out.display(),
                def.fields.len(),
                def.checksums.len()
            );
        }
    } else {
        println!("{schema_json}");
    }
    Ok(())
}
