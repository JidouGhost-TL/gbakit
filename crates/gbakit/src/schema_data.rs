//! First-class `gba.data.schema` support backed by `formatkit-schema`
//! (`formatkit.schema/1`): strict schema validation, 4-step verification with
//! bit-exact no-op patch checks, structured JSON decoding, and byte-preserving
//! JSON/edit-list patching.

#![deny(unsafe_code)]

use formatkit_core::{Error, Result};
use formatkit_schema::{
    FieldEdit, SchemaDoc, SchemaHooks, Value as SchemaValue, VerificationReport,
};
use gbakit_save::GbaSchemaHooks;
use serde_json::Value as JsonValue;

/// Canonical `format_id` for declarative `formatkit.schema/1` ROM data entries
/// in `formatkit.asset-map.v1`.
pub const FORMAT_ID_DATA_SCHEMA: &str = "gba.data.schema";

fn malformed(msg: impl Into<String>) -> Error {
    Error::Malformed(msg.into())
}

/// Deserialize and validate a raw JSON value as a strict `formatkit.schema/1`
/// [`SchemaDoc`] (`deny_unknown_fields`).
pub fn parse_schema_value(schema_val: &JsonValue) -> Result<SchemaDoc> {
    serde_json::from_value::<SchemaDoc>(schema_val.clone())
        .map_err(|e| malformed(format!("invalid formatkit.schema/1 schema: {e}")))
}

/// Extract `params.schema` from a mapping `params` JSON value and deserialize
/// it as a strict `formatkit.schema/1` [`SchemaDoc`] (`deny_unknown_fields`).
pub fn parse_schema_from_params(params: &JsonValue) -> Result<SchemaDoc> {
    let raw = params
        .get("schema")
        .ok_or_else(|| malformed("gba.data.schema requires mapping.params.schema"))?;
    parse_schema_value(raw)
}

/// Verify `decoded_bytes` against `schema_val` using custom [`SchemaHooks`]:
/// 1. Strict `SchemaDoc` deserialization (`deny_unknown_fields`).
/// 2. `formatkit_schema::verify(&doc, decoded_bytes, hooks)` reports `ok == true`.
/// 3. `formatkit_schema::decode(&doc, decoded_bytes, hooks)` succeeds.
/// 4. Bit-exact no-op `formatkit_schema::patch(&doc, decoded_bytes, &[], hooks) == decoded_bytes`.
pub fn verify_schema_data_with_hooks(
    schema_val: &JsonValue,
    decoded_bytes: &[u8],
    hooks: &dyn SchemaHooks,
) -> Result<VerificationReport> {
    let doc = parse_schema_value(schema_val)?;
    let report = formatkit_schema::verify(&doc, decoded_bytes, hooks);
    if !report.ok {
        let summary = report
            .issues
            .iter()
            .take(5)
            .map(|i| match &i.path {
                Some(p) => format!("[{}] {}: {}", i.category, p, i.message),
                None => format!("[{}] {}", i.category, i.message),
            })
            .collect::<Vec<_>>()
            .join("; ");
        return Err(malformed(format!(
            "schema `{}` verification failed ({} issue(s)): {}",
            doc.id,
            report.issues.len(),
            summary
        )));
    }
    let _decoded_doc = formatkit_schema::decode(&doc, decoded_bytes, hooks)
        .map_err(|e| malformed(format!("schema `{}` decode failed: {e}", doc.id)))?;
    let noop = formatkit_schema::patch(&doc, decoded_bytes, &[], hooks)
        .map_err(|e| malformed(format!("schema `{}` no-op patch failed: {e}", doc.id)))?;
    if noop != decoded_bytes {
        return Err(malformed(format!(
            "schema `{}` no-op patch was not bit-exact ({} vs {} bytes)",
            doc.id,
            noop.len(),
            decoded_bytes.len()
        )));
    }
    Ok(report)
}

/// Verify `decoded_bytes` against `schema_val` using [`GbaSchemaHooks`]:
/// 1. Strict `SchemaDoc` deserialization (`deny_unknown_fields`).
/// 2. `formatkit_schema::verify(&doc, decoded_bytes, &GbaSchemaHooks)` reports `ok == true`.
/// 3. `formatkit_schema::decode(&doc, decoded_bytes, &GbaSchemaHooks)` succeeds.
/// 4. Bit-exact no-op `formatkit_schema::patch(&doc, decoded_bytes, &[], &GbaSchemaHooks) == decoded_bytes`.
pub fn verify_schema_data(
    schema_val: &JsonValue,
    decoded_bytes: &[u8],
) -> Result<VerificationReport> {
    let hooks = GbaSchemaHooks::new();
    verify_schema_data_with_hooks(schema_val, decoded_bytes, &hooks)
}

/// Decode `decoded_bytes` via `schema_val`, returning `(schema_id, decoded_json, claimed_bytes)`.
pub fn decode_schema_json(
    schema_val: &JsonValue,
    decoded_bytes: &[u8],
) -> Result<(String, JsonValue, usize)> {
    let doc = parse_schema_value(schema_val)?;
    let hooks = GbaSchemaHooks::new();
    let decoded_doc = formatkit_schema::decode(&doc, decoded_bytes, &hooks)
        .map_err(|e| malformed(format!("schema `{}` decode failed: {e}", doc.id)))?;
    let claimed_bytes: usize = decoded_doc
        .claimed_ranges
        .iter()
        .map(|r| usize::try_from(r.length).unwrap_or(usize::MAX))
        .fold(0usize, usize::saturating_add);
    Ok((doc.id, decoded_doc.value.to_json(), claimed_bytes))
}

fn parse_edit_list(items: &[JsonValue]) -> Result<Vec<FieldEdit>> {
    let mut edits = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let obj = item.as_object().ok_or_else(|| {
            malformed(format!(
                "edit[{idx}] must be an object with `path` and `value`"
            ))
        })?;
        let path = obj
            .get("path")
            .and_then(JsonValue::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| malformed(format!("edit[{idx}].path must be a non-empty string")))?;
        let val = obj
            .get("value")
            .ok_or_else(|| malformed(format!("edit[{idx}] missing `value`")))?;
        let schema_val = SchemaValue::from_json(val);
        edits.push(FieldEdit::new(path, schema_val));
    }
    Ok(edits)
}

fn is_text_entry_object(v: &JsonValue) -> bool {
    v.as_object()
        .is_some_and(|m| m.len() == 2 && m.contains_key("raw") && m.contains_key("text"))
}

fn is_flags_object(v: &JsonValue) -> bool {
    v.as_object()
        .is_some_and(|m| m.len() == 2 && m.contains_key("raw") && m.contains_key("active"))
}

fn is_byte_array(items: &[JsonValue]) -> bool {
    items
        .iter()
        .all(|v| v.as_u64().is_some_and(|n| n <= u64::from(u8::MAX)))
}

fn json_to_bytes(items: &[JsonValue]) -> Vec<u8> {
    items
        .iter()
        .filter_map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
        .collect()
}

fn is_indexed_collection_key(prefix: &str) -> bool {
    let tail = prefix.rsplit('.').next().unwrap_or(prefix);
    matches!(tail, "rows" | "lut" | "entries" | "records")
}

/// Diff `edited` (a full or partial decoded value JSON) against `orig` (the
/// decoded `Value::to_json()` of the original bytes) to synthesize minimal
/// [`FieldEdit`]s while conserving all untouched bytes.
fn collect_value_edits(
    prefix: &str,
    orig: &JsonValue,
    edited: &JsonValue,
    out: &mut Vec<FieldEdit>,
) -> Result<()> {
    if orig == edited {
        return Ok(());
    }
    // Special composite value shapes produced by `Value::to_json()`.
    if is_text_entry_object(orig) {
        if let Some(s) = edited.as_str() {
            out.push(FieldEdit::new(prefix, SchemaValue::String(s.to_owned())));
            return Ok(());
        }
        if let Some(m) = edited.as_object() {
            if let Some(JsonValue::String(s)) = m.get("text") {
                if orig.get("text") != Some(&JsonValue::String(s.clone())) {
                    out.push(FieldEdit::new(prefix, SchemaValue::String(s.clone())));
                    return Ok(());
                }
            }
            if let Some(JsonValue::Array(arr)) = m.get("raw") {
                if is_byte_array(arr) && orig.get("raw") != Some(&JsonValue::Array(arr.clone())) {
                    out.push(FieldEdit::new(
                        prefix,
                        SchemaValue::Bytes(json_to_bytes(arr)),
                    ));
                    return Ok(());
                }
            }
        }
        return Err(malformed(format!(
            "unsupported replacement for text entry `{prefix}`"
        )));
    }
    if is_flags_object(orig) {
        if let Some(u) = edited.as_u64() {
            out.push(FieldEdit::new(prefix, SchemaValue::UInt(u)));
            return Ok(());
        }
        if let Some(m) = edited.as_object() {
            if let Some(raw_val) = m.get("raw") {
                if let Some(u) = raw_val.as_u64() {
                    out.push(FieldEdit::new(prefix, SchemaValue::UInt(u)));
                    return Ok(());
                }
            }
        }
        return Err(malformed(format!(
            "unsupported replacement for bitflags `{prefix}`"
        )));
    }

    match (orig, edited) {
        (JsonValue::Object(orig_map), JsonValue::Object(edit_map)) => {
            for (k, new_v) in edit_map {
                if k == "_variant" {
                    continue;
                }
                let Some(orig_v) = orig_map.get(k) else {
                    return Err(malformed(format!(
                        "unknown field `{}` in schema replacement JSON",
                        if prefix.is_empty() {
                            k.clone()
                        } else {
                            format!("{prefix}.{k}")
                        }
                    )));
                };
                let child = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                collect_value_edits(&child, orig_v, new_v, out)?;
            }
            Ok(())
        }
        (JsonValue::Array(orig_arr), JsonValue::Array(edit_arr)) => {
            if is_indexed_collection_key(prefix) {
                if edit_arr.len() != orig_arr.len() {
                    return Err(malformed(format!(
                        "`{prefix}` length mismatch ({} vs original {})",
                        edit_arr.len(),
                        orig_arr.len()
                    )));
                }
                for (i, (ov, nv)) in orig_arr.iter().zip(edit_arr.iter()).enumerate() {
                    if ov == nv {
                        continue;
                    }
                    let elem_path = format!("{prefix}[{i}]");
                    collect_value_edits(&elem_path, ov, nv, out)?;
                }
                Ok(())
            } else if is_byte_array(orig_arr) && is_byte_array(edit_arr) {
                out.push(FieldEdit::new(
                    prefix,
                    SchemaValue::Bytes(json_to_bytes(edit_arr)),
                ));
                Ok(())
            } else {
                out.push(FieldEdit::new(prefix, SchemaValue::from_json(edited)));
                Ok(())
            }
        }
        _ => {
            if prefix.is_empty() {
                return Err(malformed(
                    "replacement JSON root does not match decoded schema structure",
                ));
            }
            out.push(FieldEdit::new(prefix, SchemaValue::from_json(edited)));
            Ok(())
        }
    }
}

/// Detect whether `obj` is an extract envelope `{ schema_id, claimed_bytes?, value }`
/// rather than a raw decoded value object.
fn unwrap_extract_envelope<'a>(
    obj: &'a serde_json::Map<String, JsonValue>,
    orig_json: &JsonValue,
) -> Option<&'a JsonValue> {
    if !obj.contains_key("schema_id") || !obj.contains_key("value") {
        return None;
    }
    let only_envelope_keys = obj
        .keys()
        .all(|k| matches!(k.as_str(), "schema_id" | "claimed_bytes" | "value"));
    if !only_envelope_keys {
        return None;
    }
    if orig_json
        .as_object()
        .is_some_and(|m| m.contains_key("schema_id") && m.contains_key("value"))
    {
        return None;
    }
    obj.get("value")
}

/// Patch `decoded_bytes` via `formatkit_schema::patch` using JSON input.
///
/// Accepts:
/// - An explicit edit list: `[{"path": "rows[0].atk", "value": 99}, ...]`
/// - An edit-list wrapper: `{"edits": [{"path": "...", "value": ...}, ...]}`
/// - An extract envelope: `{"schema_id": "...", "claimed_bytes": ..., "value": {...}}`
/// - A full or partial decoded value JSON (matching `Value::to_json()`), which
///   is recursively diffed against the decoded `decoded_bytes` to emit minimal
///   [`FieldEdit`]s and preserve byte conservation on all untouched bytes.
pub fn patch_schema_json(
    schema_val: &JsonValue,
    decoded_bytes: &[u8],
    input_json: &JsonValue,
) -> Result<Vec<u8>> {
    let doc = parse_schema_value(schema_val)?;
    let hooks = GbaSchemaHooks::new();
    let edits = if let Some(arr) = input_json.as_array() {
        parse_edit_list(arr)?
    } else if let Some(obj) = input_json.as_object() {
        if obj.len() == 1 && obj.get("edits").is_some_and(JsonValue::is_array) {
            parse_edit_list(obj.get("edits").and_then(JsonValue::as_array).unwrap())?
        } else {
            let decoded_doc = formatkit_schema::decode(&doc, decoded_bytes, &hooks).map_err(|e| {
                malformed(format!(
                    "schema `{}` decode failed before patch: {e}",
                    doc.id
                ))
            })?;
            let orig_json = decoded_doc.value.to_json();
            let target_json = unwrap_extract_envelope(obj, &orig_json).unwrap_or(input_json);
            let mut diff_edits = Vec::new();
            collect_value_edits("", &orig_json, target_json, &mut diff_edits)?;
            diff_edits
        }
    } else {
        return Err(malformed(
            "schema replacement JSON must be an edit array or JSON object",
        ));
    };

    formatkit_schema::patch(&doc, decoded_bytes, &edits, &hooks)
        .map_err(|e| malformed(format!("schema `{}` patch failed: {e}", doc.id)))
}
