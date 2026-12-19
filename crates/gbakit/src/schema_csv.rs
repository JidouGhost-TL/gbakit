//! Shared RFC-4180 CSV export and edit-parsing helpers for `formatkit.schema/1`
//! documents, used by both `gbakit-cli` and `gbakit-wasm`.

#![deny(unsafe_code)]

use formatkit_schema::{
    csv_to_edits, lut_to_csv, records_to_csv, BodySpec, DecodedDoc, FieldEdit, FieldSpec,
    FieldType, SchemaDoc, Value,
};
use serde_json::Value as JsonValue;

/// Escape a single CSV cell per RFC-4180 and append it to `out`.
pub fn escape_csv_cell(cell: &str, out: &mut String) {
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

/// Format a decoded schema [`Value`] as a human-readable CSV cell string.
pub fn value_to_csv_cell(value: &Value) -> String {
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

/// Export a [`DecodedDoc`] as RFC-4180 CSV text (supporting record tables,
/// lookup tables, and sparse key/value documents).
pub fn doc_to_csv(doc: &DecodedDoc) -> Result<String, String> {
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

/// Decode a hex string (ignoring ASCII whitespace, `_`, `:`, and `-`) into raw bytes.
pub fn decode_hex_bytes(raw: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '_' && *c != ':' && *c != '-')
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if !cleaned.is_ascii() || !cleaned.len().is_multiple_of(2) {
        return Err(format!(
            "hex byte value {raw:?} must have an even number of hex digits"
        ));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for chunk in cleaned.as_bytes().chunks(32) {
        let chunk_str = std::str::from_utf8(chunk).map_err(|_| format!("invalid hex {raw:?}"))?;
        let bytes = formatkit_layout::parse_hex_bytes(chunk_str)
            .map_err(|e| format!("invalid hex byte in {raw:?}: {e}"))?;
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

/// Look up a top-level field specification in a `SparseFields` schema body.
pub fn lookup_top_level_field<'a>(schema: &'a SchemaDoc, path: &str) -> Option<&'a FieldSpec> {
    let fields = match &schema.body {
        BodySpec::SparseFields { fields } => fields,
        _ => return None,
    };
    fields.iter().find(|f| f.name == path)
}

/// Parse a raw edit string into a schema [`Value`] without schema type context.
pub fn parse_edit_value(raw: &str) -> Result<Value, String> {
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
        if let Ok(jv) = serde_json::from_str::<JsonValue>(s) {
            return Ok(Value::from_json(&jv));
        }
    }
    Ok(Value::String(raw.to_owned()))
}

/// Parse a raw edit string into a schema [`Value`], using `schema` field type
/// metadata when available for `path`.
pub fn parse_edit_value_for_schema(
    schema: &SchemaDoc,
    path: &str,
    raw: &str,
) -> Result<Value, String> {
    let s = raw.trim();
    match lookup_top_level_field(schema, path).map(|f| &f.field_type) {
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
                    .map_err(|_| format!("invalid bitfield array entry {part:?} for {path:?}"))?;
                items.push(Value::UInt(v));
            }
            Ok(Value::Array(items))
        }
        _ => parse_edit_value(raw),
    }
}

/// Parse an RFC-4180 CSV document into rows of cell strings.
pub fn parse_csv_rows_simple(input: &str) -> Result<Vec<Vec<String>>, String> {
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
                        "unexpected character {other:?} after closing CSV quote"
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

/// Parse RFC-4180 CSV edits (either `path,value` sparse format or tabular
/// record/LUT CSV format) into [`FieldEdit`] items for `schema`.
pub fn parse_edits_csv(schema: &SchemaDoc, csv_text: &str) -> Result<Vec<FieldEdit>, String> {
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

/// Convert a JSON edit value into a schema [`Value`], decoding hex strings when
/// `path` refers to a `Bytes` or `OpaqueBytes` field in `schema`.
pub fn json_value_to_schema_edit_value(
    schema: &SchemaDoc,
    path: &str,
    val: &JsonValue,
) -> Result<Value, String> {
    if let Some(s) = val.as_str() {
        if let Some(FieldType::Bytes { .. } | FieldType::OpaqueBytes { .. }) =
            lookup_top_level_field(schema, path).map(|f| &f.field_type)
        {
            let hex = s
                .strip_prefix("hex:")
                .or_else(|| s.strip_prefix("HEX:"))
                .or_else(|| s.strip_prefix("0x"))
                .or_else(|| s.strip_prefix("0X"))
                .unwrap_or(s);
            return Ok(Value::Bytes(decode_hex_bytes(hex)?));
        }
    }
    Ok(Value::from_json(val))
}
