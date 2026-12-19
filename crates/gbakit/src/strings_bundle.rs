//! Delimited string bundle extraction (`gbakit assets strings`) and bulk
//! re-insertion (`.strings.json` in `assets replace` / `assets replace-batch`).
//!
//! Schema: `gbakit.strings.v1`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use formatkit_layout::text::string_bank::{
    splice_terminated_records, split_terminated_records, StringRecordPad, StringRecordPatch,
    StringSpliceMode,
};
use formatkit_layout::{format_hex_bytes, parse_hex_bytes, LayoutError};
use gba_text::Charmap;
use serde::{Deserialize, Serialize};

/// Canonical schema identifier for `.strings.json` bulk string bundles.
pub const STRINGS_BUNDLE_SCHEMA: &str = "gbakit.strings.v1";

/// Re-insertion mode when patching a ROM entry from a `.strings.json` bundle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StringsPatchMode {
    /// Patch each record inside its original byte slot `[offset .. offset + capacity]`.
    /// Fails if any edited string exceeds its slot capacity; shorter strings are padded.
    #[default]
    InPlace,
    /// Pack all records back-to-back with single terminators (no per-slot capacity cap).
    /// When the packed stream grows beyond the original entry capacity, callers can pass
    /// `--allow-relocate` to relocate the extent into ROM free space.
    #[serde(alias = "sequential")]
    Packed,
}

/// Padding strategy for shorter strings in [`StringsPatchMode::InPlace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StringsPadKind {
    /// Pad trailing slot bytes with the bundle's terminator byte(s) (default).
    #[default]
    Terminator,
    /// Pad trailing slot bytes with `0x00`.
    Nul,
    /// Pad trailing slot bytes with ASCII space `0x20`.
    Space,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

/// One delimited string record inside a [`StringsBundle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringRecord {
    /// Zero-based sequential record index within the entry.
    pub index: usize,
    /// Byte offset relative to the start of the mapped entry.
    pub offset: usize,
    /// Absolute ROM byte offset (present when the entry is uncompressed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom_offset: Option<usize>,
    /// Total byte slot capacity in the original entry (payload + terminator + trailing pad).
    pub capacity: usize,
    /// Decoded UTF-8 text (excluding the terminator).
    pub text: String,
    /// Exact original slot bytes as uppercase hexadecimal.
    #[serde(default)]
    pub raw_hex: String,
    /// Whether this record was terminated by the delimiter in the original entry.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub terminated: bool,
}

/// Bulk delimited string bundle (`gbakit.strings.v1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringsBundle {
    /// Always `"gbakit.strings.v1"`.
    pub schema: String,
    /// Asset map entry ID this bundle was extracted from.
    pub entry_id: String,
    /// Charmap table name (built-in preset) or `.tbl` file path.
    pub table: String,
    /// Delimiter byte sequence in uppercase hex (e.g. `"00"`, `"FF"`, `"00FF"`).
    pub terminator: String,
    /// Re-insertion mode (`"in-place"` default, or `"packed"`).
    #[serde(default)]
    pub mode: StringsPatchMode,
    /// Padding fill for shorter in-place replacements (`"terminator"` default, `"nul"`, `"space"`).
    #[serde(default)]
    pub pad: StringsPadKind,
    /// Original ROM offset of the mapped entry (informational).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_offset: Option<usize>,
    /// Original byte size of the mapped entry (informational).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_size: Option<usize>,
    /// Indexed delimited string records.
    pub strings: Vec<StringRecord>,
}

fn format_hex_upper(bytes: &[u8]) -> String {
    format_hex_bytes(bytes).to_ascii_uppercase()
}

/// Parse a hex byte sequence such as `"00"`, `"0xFF"`, `"00FF"`, or `"00 FF"`.
pub fn parse_terminator_hex(spec: &str) -> Result<Vec<u8>, String> {
    let mut digits = String::with_capacity(spec.len());
    for token in spec.split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '_') {
        if token.is_empty() {
            continue;
        }
        let body = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token);
        if !body.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid hex terminator token {token:?}"));
        }
        digits.push_str(body);
    }
    if digits.is_empty() {
        return Err("terminator hex string must not be empty".into());
    }
    if !digits.len().is_multiple_of(2) {
        return Err(format!(
            "terminator hex string must have an even number of hex digits (got {})",
            digits.len()
        ));
    }
    let mut out = Vec::with_capacity(digits.len() / 2);
    for chunk in digits.as_bytes().chunks(32) {
        let chunk_str = std::str::from_utf8(chunk).map_err(|_| "invalid hex utf8".to_string())?;
        let bytes = parse_hex_bytes(chunk_str).map_err(|e| format!("invalid hex: {e}"))?;
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

/// Load a charmap by built-in preset name or `.tbl` file path.
///
/// Returns `(Charmap, canonical_label)` where `canonical_label` is suitable for
/// storing in a `.strings.json` bundle's `"table"` field.
pub fn load_charmap_spec(
    spec: Option<&str>,
    base_dir: Option<&Path>,
) -> Result<(Charmap, String), String> {
    let Some(raw_spec) = spec else {
        return Ok((Charmap::ascii(), "ascii".to_string()));
    };
    let direct = Path::new(raw_spec);
    if direct.is_file() {
        let content = fs::read_to_string(direct)
            .map_err(|e| format!("read charmap {}: {e}", direct.display()))?;
        let name = direct
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| raw_spec.to_string());
        let cm = Charmap::parse_tbl(name, &content)
            .map_err(|e| format!("parse .tbl {}: {e}", direct.display()))?;
        return Ok((cm, raw_spec.to_string()));
    }
    if direct.is_relative() {
        if let Some(dir) = base_dir.filter(|d| !d.as_os_str().is_empty()) {
            let joined = dir.join(direct);
            if joined.is_file() {
                let content = fs::read_to_string(&joined)
                    .map_err(|e| format!("read charmap {}: {e}", joined.display()))?;
                let name = joined
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| raw_spec.to_string());
                let cm = Charmap::parse_tbl(name, &content)
                    .map_err(|e| format!("parse .tbl {}: {e}", joined.display()))?;
                return Ok((cm, raw_spec.to_string()));
            }
        }
    }
    let cm = Charmap::builtin(raw_spec).map_err(|e| format!("load charmap {raw_spec:?}: {e}"))?;
    Ok((cm, raw_spec.to_string()))
}

/// Split a raw byte slice into delimited string records using `charmap` and `terminator`.
pub fn extract_strings_bundle(
    entry_id: &str,
    slice: &[u8],
    entry_rom_offset: Option<usize>,
    charmap: &Charmap,
    table_label: &str,
    terminator_override: Option<&[u8]>,
) -> Result<StringsBundle, String> {
    let term: Vec<u8> = match terminator_override {
        Some(t) if !t.is_empty() => t.to_vec(),
        Some(_) => return Err("terminator must not be empty".into()),
        None => charmap
            .default_terminator()
            .filter(|t| !t.is_empty())
            .map(|t| t.to_vec())
            .unwrap_or_else(|| vec![0x00]),
    };

    let term_len = term.len();
    let aligned_multibyte = term_len > 1 && slice.len().is_multiple_of(term_len);

    let strings = if !aligned_multibyte {
        let records = split_terminated_records(slice, &term)
            .map_err(|e| format!("split strings: {e}"))?;
        records
            .into_iter()
            .map(|rec| {
                let end = rec.offset + rec.len;
                StringRecord {
                    index: rec.index,
                    offset: rec.offset,
                    rom_offset: entry_rom_offset.map(|base| base + rec.offset),
                    capacity: rec.len,
                    text: charmap.decode(rec.raw_bytes),
                    raw_hex: format_hex_upper(&slice[rec.offset..end]),
                    terminated: rec.terminator_count > 0,
                }
            })
            .collect()
    } else {
        // Multi-byte aligned terminators (e.g. UTF-16LE 0x0000 or 16-bit LE 0xFF00)
        // must step by `term_len` to avoid matching across code-unit boundaries.
        let mut out = Vec::new();
        let mut pos = 0usize;
        let mut index = 0usize;
        while pos < slice.len() {
            let start = pos;
            let mut scan = pos;
            let mut found_term = false;
            while scan + term_len <= slice.len() {
                if &slice[scan..scan + term_len] == term.as_slice() {
                    found_term = true;
                    break;
                }
                scan += term_len;
            }
            let (body, end, terminated) = if found_term {
                let body = &slice[start..scan];
                let mut end = scan + term_len;
                while end + term_len <= slice.len()
                    && &slice[end..end + term_len] == term.as_slice()
                {
                    end += term_len;
                }
                (body, end, true)
            } else {
                (&slice[start..], slice.len(), false)
            };
            out.push(StringRecord {
                index,
                offset: start,
                rom_offset: entry_rom_offset.map(|base| base + start),
                capacity: end - start,
                text: charmap.decode(body),
                raw_hex: format_hex_upper(&slice[start..end]),
                terminated,
            });
            index += 1;
            pos = end;
        }
        out
    };

    Ok(StringsBundle {
        schema: STRINGS_BUNDLE_SCHEMA.to_string(),
        entry_id: entry_id.to_string(),
        table: table_label.to_string(),
        terminator: format_hex_upper(&term),
        mode: StringsPatchMode::InPlace,
        pad: StringsPadKind::Terminator,
        entry_offset: entry_rom_offset,
        entry_size: Some(slice.len()),
        strings,
    })
}

fn fill_pad_bytes(dst: &mut [u8], pad: StringsPadKind, term: &[u8]) {
    match pad {
        StringsPadKind::Nul => dst.fill(0x00),
        StringsPadKind::Space => dst.fill(0x20),
        StringsPadKind::Terminator => {
            if term.len() == 1 {
                dst.fill(term[0]);
            } else {
                for (i, b) in dst.iter_mut().enumerate() {
                    *b = term[i % term.len()];
                }
            }
        }
    }
}

/// Apply a `.strings.json` [`StringsBundle`] onto `original_slice`, returning the
/// re-encoded entry payload bytes.
pub fn patch_strings_bundle(
    original_slice: &[u8],
    bundle: &StringsBundle,
    base_dir: Option<&Path>,
) -> Result<Vec<u8>, String> {
    if bundle.schema != STRINGS_BUNDLE_SCHEMA {
        return Err(format!(
            "unsupported strings bundle schema {:?} (expected {STRINGS_BUNDLE_SCHEMA:?})",
            bundle.schema
        ));
    }

    let (charmap, _) = load_charmap_spec(Some(&bundle.table), base_dir)?;
    let term = parse_terminator_hex(&bundle.terminator)?;
    let orig_bundle = extract_strings_bundle(
        &bundle.entry_id,
        original_slice,
        bundle.entry_offset,
        &charmap,
        &bundle.table,
        Some(&term),
    )?;

    let aligned_multibyte = term.len() > 1 && original_slice.len().is_multiple_of(term.len());
    let can_delegate_splice = !aligned_multibyte
        && match bundle.mode {
            StringsPatchMode::InPlace => bundle.pad == StringsPadKind::Terminator,
            StringsPatchMode::Packed => true,
        }
        && bundle.strings.iter().all(|rec| {
            orig_bundle
                .strings
                .get(rec.index)
                .is_some_and(|o| rec.terminated == o.terminated)
                && !rec.text.ends_with("{END}")
        });

    if can_delegate_splice {
        let mut encoded_patches: Vec<(usize, Vec<u8>)> = Vec::new();
        for rec in &bundle.strings {
            let o = &orig_bundle.strings[rec.index];
            if rec.text == o.text && rec.terminated == o.terminated {
                continue;
            }
            let encoded = charmap
                .encode(&rec.text)
                .map_err(|e| format!("string[{}] encode failed: {e}", rec.index))?;
            encoded_patches.push((rec.index, encoded));
        }

        let patches: Vec<StringRecordPatch<'_>> = encoded_patches
            .iter()
            .map(|(idx, bytes)| StringRecordPatch {
                index: *idx,
                bytes: bytes.as_slice(),
                pad: None,
            })
            .collect();
        let splice_mode = match bundle.mode {
            StringsPatchMode::InPlace => StringSpliceMode::InPlace,
            StringsPatchMode::Packed => StringSpliceMode::Repack,
        };
        let default_pad = match bundle.pad {
            StringsPadKind::Terminator => StringRecordPad::Terminator,
            StringsPadKind::Nul => StringRecordPad::Byte(0x00),
            StringsPadKind::Space => StringRecordPad::Byte(0x20),
        };
        match splice_terminated_records(original_slice, &term, splice_mode, default_pad, &patches) {
            Ok(spliced) => return Ok(spliced.bytes),
            Err(LayoutError::SizeMismatch {
                index,
                expected,
                actual,
            }) => {
                let slot_off = orig_bundle.strings.get(index).map_or(0, |o| o.offset);
                let slot_cap = orig_bundle
                    .strings
                    .get(index)
                    .map_or(expected as usize + term.len(), |o| o.capacity);
                return Err(format!(
                    "string[{index}] overflows slot capacity: encoded {} bytes > capacity {} bytes \
                     (at entry offset 0x{:X}); shorten text or set \"mode\": \"packed\" with --allow-relocate",
                    actual as usize + term.len(),
                    slot_cap,
                    slot_off
                ));
            }
            Err(LayoutError::InvalidInput { index, reason })
                if reason.contains("duplicate") =>
            {
                return Err(format!("duplicate string index {index} in strings bundle"));
            }
            Err(_) => {
                // Fall through to legacy path for payloads containing embedded terminators
                // or non-multiple terminator padding lengths.
            }
        }
    }

    match bundle.mode {
        StringsPatchMode::InPlace => {
            let mut out = original_slice.to_vec();
            for rec in &bundle.strings {
                let orig = orig_bundle.strings.get(rec.index);
                let (slot_off, slot_cap) = match orig {
                    Some(o) => (o.offset, o.capacity),
                    None => (rec.offset, rec.capacity),
                };
                let slot_end = slot_off.checked_add(slot_cap).ok_or_else(|| {
                    format!("string[{}]: offset + capacity overflow", rec.index)
                })?;
                if slot_end > out.len() {
                    return Err(format!(
                        "string[{}]: slot 0x{:X}..0x{:X} exceeds entry length {}",
                        rec.index,
                        slot_off,
                        slot_end,
                        out.len()
                    ));
                }

                // Leave untouched records bit-for-bit identical.
                if let Some(o) = orig {
                    if rec.text == o.text && rec.terminated == o.terminated {
                        continue;
                    }
                }

                let mut encoded = charmap
                    .encode(&rec.text)
                    .map_err(|e| format!("string[{}] encode failed: {e}", rec.index))?;
                if rec.terminated && !rec.text.ends_with("{END}") {
                    encoded.extend_from_slice(&term);
                }
                if encoded.len() > slot_cap {
                    return Err(format!(
                        "string[{}] overflows slot capacity: encoded {} bytes > capacity {} bytes \
                         (at entry offset 0x{:X}); shorten text or set \"mode\": \"packed\" with --allow-relocate",
                        rec.index,
                        encoded.len(),
                        slot_cap,
                        slot_off
                    ));
                }
                out[slot_off..slot_off + encoded.len()].copy_from_slice(&encoded);
                fill_pad_bytes(
                    &mut out[slot_off + encoded.len()..slot_end],
                    bundle.pad,
                    &term,
                );
            }
            Ok(out)
        }
        StringsPatchMode::Packed => {
            let mut by_index: BTreeMap<usize, &StringRecord> = BTreeMap::new();
            let mut max_idx = orig_bundle.strings.len();
            for rec in &bundle.strings {
                if by_index.insert(rec.index, rec).is_some() {
                    return Err(format!(
                        "duplicate string index {} in strings bundle",
                        rec.index
                    ));
                }
                if rec.index + 1 > max_idx {
                    max_idx = rec.index + 1;
                }
            }

            let mut out = Vec::with_capacity(original_slice.len());
            for i in 0..max_idx {
                let orig = orig_bundle.strings.get(i);
                if let Some(rec) = by_index.get(&i) {
                    if let Some(o) = orig {
                        if rec.text == o.text && rec.terminated == o.terminated {
                            out.extend_from_slice(&original_slice[o.offset..o.offset + o.capacity]);
                            continue;
                        }
                    }
                    let mut encoded = charmap
                        .encode(&rec.text)
                        .map_err(|e| format!("string[{i}] encode failed: {e}"))?;
                    if rec.terminated && !rec.text.ends_with("{END}") {
                        encoded.extend_from_slice(&term);
                    }
                    out.extend_from_slice(&encoded);
                } else if let Some(o) = orig {
                    out.extend_from_slice(&original_slice[o.offset..o.offset + o.capacity]);
                }
            }
            Ok(out)
        }
    }
}

/// Detect whether `path` / `raw` represents a `gbakit.strings.v1` `.strings.json` bundle.
///
/// Detection triggers if the filename ends with `.strings.json` (case-insensitive) OR
/// if `raw` parses as a JSON object containing `"schema": "gbakit.strings.v1"`.
pub fn detect_strings_bundle(path: &Path, raw: &[u8]) -> Result<Option<StringsBundle>, String> {
    let has_strings_ext = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".strings.json"));

    if has_strings_ext {
        let text = std::str::from_utf8(raw)
            .map_err(|e| format!("read {}: invalid UTF-8: {e}", path.display()))?;
        let bundle: StringsBundle = serde_json::from_str(text)
            .map_err(|e| format!("parse {}: {e}", path.display()))?;
        if bundle.schema != STRINGS_BUNDLE_SCHEMA {
            return Err(format!(
                "{}: unsupported schema {:?} (expected {STRINGS_BUNDLE_SCHEMA:?})",
                path.display(),
                bundle.schema
            ));
        }
        return Ok(Some(bundle));
    }

    let Ok(text) = std::str::from_utf8(raw) else {
        return Ok(None);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
        return Ok(None);
    };
    if val.get("schema").and_then(|s| s.as_str()) == Some(STRINGS_BUNDLE_SCHEMA) {
        let bundle: StringsBundle = serde_json::from_value(val)
            .map_err(|e| format!("parse strings bundle {}: {e}", path.display()))?;
        return Ok(Some(bundle));
    }
    Ok(None)
}
