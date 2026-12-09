//! CLI subcommands for `formatkit.schema/1` binary schema inspection,
//! verification, round-trip patching (`gbakit schema ...`), and exporting
//! embedded GBA save definitions (`gbakit save export-schema ...`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use formatkit_schema::{
    self, csv_to_edits, lut_to_csv, records_to_csv, BodySpec, DecodedDoc, FieldEdit, FieldType,
    SchemaDoc, Value,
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

fn decode_hex_bytes(raw: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '_')
        .collect();
    if !cleaned.len().is_multiple_of(2) {
        return Err(format!(
            "hex byte value `{raw}` must have an even number of hex digits"
        ));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    let (pairs, _) = cleaned.as_bytes().as_chunks::<2>();
    for pair in pairs {
        let pair_str = std::str::from_utf8(pair).map_err(|_| format!("invalid hex `{raw}`"))?;
        let byte = u8::from_str_radix(pair_str, 16)
            .map_err(|_| format!("invalid hex byte `{pair_str}` in `{raw}`"))?;
        out.push(byte);
    }
    Ok(out)
}

fn lookup_top_level_field<'a>(
    schema: &'a SchemaDoc,
    path: &str,
) -> Option<&'a formatkit_schema::FieldSpec> {
    let fields = match &schema.body {
        BodySpec::SparseFields { fields } => fields,
        _ => return None,
    };
    fields.iter().find(|f| f.name == path)
}

fn lookup_top_level_field_type<'a>(schema: &'a SchemaDoc, path: &str) -> Option<&'a FieldType> {
    lookup_top_level_field(schema, path).map(|f| &f.field_type)
}

fn parse_edit_value(raw: &str) -> Result<Value, String> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("hex:").or_else(|| s.strip_prefix("HEX:")) {
        return Ok(Value::Bytes(decode_hex_bytes(hex)?));
    }
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        if let Ok(unquoted) = serde_json::from_str::<String>(s) {
            return Ok(Value::String(unquoted));
        }
    }
    if s == "null" {
        return Ok(Value::Null);
    }
    if s == "true" {
        return Ok(Value::Bool(true));
    }
    if s == "false" {
        return Ok(Value::Bool(false));
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if let Ok(v) = u64::from_str_radix(hex, 16) {
            return Ok(Value::UInt(v));
        }
    }
    if let Ok(v) = s.parse::<u64>() {
        return Ok(Value::UInt(v));
    }
    if let Ok(v) = s.parse::<i64>() {
        return Ok(Value::Int(v));
    }
    if let Ok(v) = s.parse::<f64>() {
        if v.is_finite() {
            return Ok(Value::Float(v));
        }
    }
    if (s.starts_with('[') && s.ends_with(']')) || (s.starts_with('{') && s.ends_with('}')) {
        if let Ok(jv) = serde_json::from_str::<serde_json::Value>(s) {
            return Ok(Value::from_json(&jv));
        }
    }
    Ok(Value::String(raw.to_owned()))
}

fn parse_edit_value_for_schema(
    schema: &SchemaDoc,
    path: &str,
    raw: &str,
) -> Result<Value, String> {
    let s = raw.trim();
    match lookup_top_level_field_type(schema, path) {
        Some(FieldType::Bytes { .. } | FieldType::OpaqueBytes { .. }) => {
            let hex = s
                .strip_prefix("hex:")
                .or_else(|| s.strip_prefix("HEX:"))
                .or_else(|| s.strip_prefix("0x"))
                .or_else(|| s.strip_prefix("0X"))
                .unwrap_or(s);
            Ok(Value::Bytes(decode_hex_bytes(hex)?))
        }
        Some(FieldType::FixedString { .. } | FieldType::TerminatedString { .. }) => {
            if let Some(hex) = s.strip_prefix("hex:").or_else(|| s.strip_prefix("HEX:")) {
                return Ok(Value::Bytes(decode_hex_bytes(hex)?));
            }
            if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
                if let Ok(unquoted) = serde_json::from_str::<String>(s) {
                    return Ok(Value::String(unquoted));
                }
            }
            Ok(Value::String(raw.to_owned()))
        }
        Some(FieldType::BitfieldArray { .. }) => {
            if s.starts_with('[') && s.ends_with(']') {
                return parse_edit_value(raw);
            }
            if s.is_empty() {
                return Ok(Value::Array(Vec::new()));
            }
            let mut items = Vec::new();
            for part in s.split(';') {
                let v = part
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("invalid bitfield array entry `{part}` for `{path}`"))?;
                items.push(Value::UInt(v));
            }
            Ok(Value::Array(items))
        }
        _ => parse_edit_value(raw),
    }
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

fn parse_edits_csv(schema: &SchemaDoc, csv_text: &str) -> Result<Vec<FieldEdit>, String> {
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
            if row[1].is_empty() {
                if let Some(field) = lookup_top_level_field(schema, &row[0]) {
                    if field.condition.is_some()
                        || !matches!(
                            field.field_type,
                            FieldType::FixedString { .. } | FieldType::TerminatedString { .. }
                        )
                    {
                        continue;
                    }
                }
            }
            let val = parse_edit_value_for_schema(schema, &row[0], &row[1])?;
            edits.push(FieldEdit::new(row[0].clone(), val));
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
                edits.extend(parse_edits_csv(&doc_schema, &csv_text)?);
            }
            for item in &set {
                let (path, val_str) = item.split_once('=').ok_or_else(|| {
                    format!("invalid --set argument `{item}`: expected `<path>=<value>`")
                })?;
                let trimmed_path = path.trim();
                if trimmed_path.is_empty() {
                    return Err(format!("invalid --set argument `{item}`: empty path"));
                }
                let val = parse_edit_value_for_schema(&doc_schema, trimmed_path, val_str)?;
                edits.push(FieldEdit::new(trimmed_path.to_owned(), val));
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
    let def_path = Path::new(game_code_or_id);
    let def = if def_path.is_file() {
        let text = fs::read_to_string(def_path)
            .map_err(|e| format!("read {}: {e}", def_path.display()))?;
        gbakit::save::SaveDefinition::from_json(&text)
            .map_err(|e| format!("parse save definition {}: {e}", def_path.display()))?
    } else {
        gbakit::saves::find(game_code_or_id)
            .map_err(|e| format!("lookup save definition `{game_code_or_id}`: {e}"))?
            .ok_or_else(|| format!("unknown GBA save definition `{game_code_or_id}`"))?
    };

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
