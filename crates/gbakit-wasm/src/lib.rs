//! WebAssembly bindings for Gbakit Game Boy Advance ROM, asset-map, graphics,
//! save-data, ROM patching, table scanning, and `formatkit.schema/1` operations.
//!
//! All processing runs locally on caller-supplied byte buffers with zero network
//! or filesystem access.
#![forbid(unsafe_code)]

use formatkit_patch::ips;
use formatkit_schema::{
    self, csv_to_edits, lut_to_csv, records_to_csv, BodySpec, DecodedDoc, FieldEdit, FieldType,
    SchemaDoc, Value as SchemaValue,
};
use gba_compress::{
    decode_a2m_lzss, decode_at4p, decode_camelot_format0, decode_camelot_format1,
    decode_camelot_format1_raw, decode_camelot_format2, decode_camelot_lz, decode_diff_filter,
    decode_ez00, decode_griptonite_huff, decode_griptonite_m3, decode_hudson_lz, decode_huffman,
    decode_konami_dict, decode_lz11, decode_lz77, decode_natsume_le, decode_nsp8, decode_rle,
    decode_rle_excl, decode_sgga, decode_shinen_mode7, decode_sting_lz16, decode_webfoot_lz,
    CAMELOT_LZ_MAX_OUTPUT, DEFAULT_MAX_OUTPUT, RLE_EXCL_MAX_OUTPUT, SGGA_MAX_OUTPUT,
};
use gba_gfx::{
    decode_palette, decode_tile_4bpp, decode_tile_8bpp, render_palette_swatch_rgba,
    screen_block_entry_index,
};
use gba_patches::{
    apply_patch_unified, generate_classic_nes_unlock_ips, unlock_classic_nes_rom, BpsPatch,
    ClassicNesUnlockOptions, UpsPatch,
};
use gba_rom::{
    detect_peripherals, detect_rom_padding, expand_rom, export_pointer_table_schema,
    export_record_table_schema_from_rom, has_agb_nintendo_logo, next_power_of_two_rom_size,
    replace_extent_in_rom, scan_embedded_multiboot, scan_pointer_tables, scan_record_tables,
    scan_sdk_save_tags, AgbHeader, ExpandOptions, ExtentReplaceOptions, PointerTableScanOptions,
    RecordTableScanOptions,
};
use gba_save::{
    decode_save, fix_checksums, patch_save_via_schema, verify_save, GbaSchemaHooks, SaveDefinition,
    SaveGeometry,
};
use gba_sound::{
    decompile_track_to_midi_events, detect_sound_engines, extract_pcm_i8, parse_song_header,
    parse_song_table, parse_voicegroup, rom_ptr_to_offset, scan_m4a_wavedata_chains,
    DetectedSoundEngine, MidiEventKind,
};
use gbakit::asset_map::{
    enrich_asset_map, generate_asset_map as generate_asset_map_doc, sha256_hex, GenerateOptions,
};
use gbakit::schema_data::{decode_schema_json, patch_schema_json, verify_schema_data};
use js_sys::{Object, Reflect, Uint8Array};
use serde_json::{json, Value as JsonValue};
use wasm_bindgen::prelude::*;

/// Maximum RGBA image buffer size allowed in WASM preview rendering (16 MiB).
const MAX_WASM_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum tiles per row override for tile sheet rendering.
const MAX_TILES_PER_ROW: u32 = 128;

// -----------------------------------------------------------------------------
// Structured Internal Output Types (for native testing + clean JS conversion)
// -----------------------------------------------------------------------------

/// Rendered RGBA image output converted to `{ width, height, rgba: Uint8Array }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImageOutput {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Rendered palette swatch output converted to `{ count, sub_palettes, width, height, rgba }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PalettePreviewOutput {
    pub count: u32,
    pub sub_palettes: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Surgical ROM asset replacement output converted to `{ rom, relocated, new_offset, patched_pointers }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceAssetOutput {
    pub rom: Vec<u8>,
    pub relocated: bool,
    pub new_offset: u32,
    pub patched_pointers: u32,
}

/// Surgical ROM asset replacement + binary patch output converted to
/// `{ rom, patch, relocated, new_offset, patched_pointers }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceAssetAndDiffOutput {
    pub rom: Vec<u8>,
    pub patch: Vec<u8>,
    pub relocated: bool,
    pub new_offset: u32,
    pub patched_pointers: u32,
}

/// ROM expansion output converted to `{ rom, report_json }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandRomOutput {
    pub rom: Vec<u8>,
    pub report_json: String,
}

/// Classic NES / Famicom Mini unlock output converted to `{ bytes, report_json }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassicNesUnlockOutput {
    pub bytes: Vec<u8>,
    pub report_json: String,
}

/// Decoded audio asset preview output converted to
/// `{ wav: Uint8Array, sample_rate, channels, sample_count, duration_ms, encoding }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPreviewOutput {
    pub wav: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u32,
    pub sample_count: u32,
    pub duration_ms: u32,
    pub encoding: String,
}

// -----------------------------------------------------------------------------
// Internal Helpers
// -----------------------------------------------------------------------------

fn set_js_prop(obj: &Object, key: &str, val: &JsValue) -> Result<(), JsValue> {
    Reflect::set(obj, &JsValue::from_str(key), val)?;
    Ok(())
}

fn sound_engine_to_json(engine: &DetectedSoundEngine) -> JsonValue {
    match engine {
        DetectedSoundEngine::M4a(scan) => json!({
            "engine": "m4a",
            "label": "Nintendo M4A / Sappy",
            "detail": format!(
                "song_table=0x{:08X} ({} songs)",
                scan.song_table_offset, scan.song_count
            ),
        }),
        DetectedSoundEngine::Gax(ver) => json!({
            "engine": "gax",
            "label": "Shin'en GAX",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Musyx(ver) => json!({
            "engine": "musyx",
            "label": "Factor 5 MusyX",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Krawall(ver) => json!({
            "engine": "krawall",
            "label": "Krawall",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Rare(ver) => json!({
            "engine": "rare",
            "label": "Rareware DirectSound",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Konami(variant, ver) => json!({
            "engine": "konami",
            "label": "Konami KCE",
            "detail": format!("{variant:?}{}", ver.map(|v| format!(" ({v:?})")).unwrap_or_default()),
        }),
        DetectedSoundEngine::LogikState(ver) => json!({
            "engine": "logik_state",
            "label": "Logik State GBAModPlay",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Paragon5(ver) => json!({
            "engine": "paragon5",
            "label": "Paragon 5 GBASS",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Rd1(ver) => json!({
            "engine": "rd1_kaede",
            "label": "Nintendo R&D1 Kaede",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::Southpaw(ver) => json!({
            "engine": "southpaw",
            "label": "Southpaw DirectSound",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::EadSma(ver) => json!({
            "engine": "ead_sma",
            "label": "Nintendo EAD/SRD",
            "detail": format!("{ver:?}"),
        }),
        DetectedSoundEngine::EngineSw(ver) => json!({
            "engine": "engine_sw",
            "label": "Engine Software EIRE",
            "detail": ver.map(|v| format!("{v:?}")),
        }),
        DetectedSoundEngine::CosmigoSonix(ver) => json!({
            "engine": "cosmigo_sonix",
            "label": "Cosmigo Sonix",
            "detail": format!("{ver:?}"),
        }),
        DetectedSoundEngine::Natsume(rev) => json!({
            "engine": "natsume",
            "label": "Natsume Hybrid",
            "detail": rev.map(|r| format!("{r:?}")),
        }),
        DetectedSoundEngine::Delaney => json!({
            "engine": "delaney",
            "label": "Delaney / Brimble",
            "detail": JsonValue::Null,
        }),
        DetectedSoundEngine::FullFat(rev) => json!({
            "engine": "fullfat",
            "label": "Full Fat DirectSound",
            "detail": format!("{rev:?}"),
        }),
        DetectedSoundEngine::HudsonJp => json!({
            "engine": "hudson_jp",
            "label": "Hudson JP DirectSound",
            "detail": JsonValue::Null,
        }),
        DetectedSoundEngine::SkyworksHybrid(rev) => json!({
            "engine": "skyworks_hybrid",
            "label": "Skyworks Hybrid",
            "detail": format!("{rev:?}"),
        }),
        DetectedSoundEngine::Webfoot(rev) => json!({
            "engine": "webfoot",
            "label": "Webfoot DirectSound",
            "detail": format!("{rev:?}"),
        }),
        DetectedSoundEngine::SkyworksPcm(rev) => json!({
            "engine": "skyworks_pcm",
            "label": "Skyworks PCM Stream",
            "detail": format!("{rev:?}"),
        }),
        DetectedSoundEngine::TorusGba(rev) => json!({
            "engine": "torus_gba",
            "label": "Torus Games MUSC",
            "detail": format!("{rev:?}"),
        }),
        DetectedSoundEngine::Custom => json!({
            "engine": "custom",
            "label": "Custom DirectSound",
            "detail": JsonValue::Null,
        }),
    }
}

/// Normalize a format string into `(optional_compression_codec, bpp)`.
fn parse_asset_format(format: &str) -> (Option<&'static str>, u8) {
    let lower = format.trim().to_ascii_lowercase();
    let bpp = if lower.contains("8bpp") { 8 } else { 4 };

    let codec = if lower.is_empty()
        || lower == "raw"
        || lower == "4bpp"
        || lower == "8bpp"
        || lower == "raw-4bpp"
        || lower == "raw-8bpp"
        || lower.starts_with("gfx.")
        || lower.starts_with("gba.")
    {
        None
    } else if lower.contains("lz77") {
        Some("lz77")
    } else if lower.contains("lz11") {
        Some("lz11")
    } else if lower.contains("rle-excl") || lower.contains("rle_excl") {
        Some("rle-excl")
    } else if lower.contains("rle") {
        Some("rle")
    } else if lower.contains("griptonite-huff") || lower.contains("griptonite_huff") {
        Some("griptonite-huff")
    } else if lower.contains("griptonite-m3") || lower.contains("griptonite_m3") {
        Some("griptonite-m3")
    } else if lower.contains("huffman") {
        Some("huffman")
    } else if lower.contains("diff") {
        Some("diff")
    } else if lower.contains("hudson") {
        Some("hudson-lz")
    } else if lower.contains("konami") {
        Some("konami-dict")
    } else if lower.contains("shinen") {
        Some("shinen-mode7")
    } else if lower.contains("sgga") {
        Some("sgga")
    } else if lower.contains("at4p") {
        Some("at4p")
    } else if lower.contains("sting") {
        Some("sting-lz16")
    } else if lower.contains("a2m") {
        Some("a2m-lzss")
    } else if lower.contains("natsume") {
        Some("natsume-le")
    } else if lower.contains("ez00") {
        Some("ez00")
    } else if lower.contains("nsp8") {
        Some("nsp8")
    } else if lower.contains("webfoot") {
        Some("webfoot-lz")
    } else if lower.contains("camelot-lz0") || lower.contains("camelot_lz0") {
        Some("camelot-lz0")
    } else if lower.contains("camelot-lz1-raw")
        || lower.contains("camelot_lz1_raw")
        || lower.contains("camelot-decomp3")
    {
        Some("camelot-lz1-raw")
    } else if lower.contains("camelot-lz1") || lower.contains("camelot_lz1") {
        Some("camelot-lz1")
    } else if lower.contains("camelot-lz2") || lower.contains("camelot_lz2") {
        Some("camelot-lz2")
    } else if lower.contains("camelot") {
        Some("camelot-lz")
    } else {
        None
    };

    (codec, bpp)
}

fn decode_compressed_bytes(codec: &str, slice: &[u8]) -> Result<Vec<u8>, String> {
    let outcome = match codec {
        "lz77" => decode_lz77(slice, DEFAULT_MAX_OUTPUT),
        "lz11" => decode_lz11(slice, DEFAULT_MAX_OUTPUT),
        "rle" => decode_rle(slice, DEFAULT_MAX_OUTPUT),
        "huffman" => decode_huffman(slice, DEFAULT_MAX_OUTPUT),
        "diff" => decode_diff_filter(slice, DEFAULT_MAX_OUTPUT),
        "hudson-lz" => decode_hudson_lz(slice, DEFAULT_MAX_OUTPUT),
        "konami-dict" => decode_konami_dict(slice, DEFAULT_MAX_OUTPUT),
        "shinen-mode7" => decode_shinen_mode7(slice, DEFAULT_MAX_OUTPUT),
        "rle-excl" => decode_rle_excl(slice, RLE_EXCL_MAX_OUTPUT),
        "sgga" => decode_sgga(slice, SGGA_MAX_OUTPUT),
        "at4p" => decode_at4p(slice, DEFAULT_MAX_OUTPUT),
        "griptonite-m3" => decode_griptonite_m3(slice, DEFAULT_MAX_OUTPUT),
        "griptonite-huff" => decode_griptonite_huff(slice, DEFAULT_MAX_OUTPUT),
        "sting-lz16" => decode_sting_lz16(slice, DEFAULT_MAX_OUTPUT),
        "a2m-lzss" => decode_a2m_lzss(slice, DEFAULT_MAX_OUTPUT),
        "natsume-le" => decode_natsume_le(slice, DEFAULT_MAX_OUTPUT),
        "ez00" => decode_ez00(slice, DEFAULT_MAX_OUTPUT),
        "nsp8" => decode_nsp8(slice, DEFAULT_MAX_OUTPUT),
        "webfoot-lz" => decode_webfoot_lz(slice, DEFAULT_MAX_OUTPUT),
        "camelot-lz" => decode_camelot_lz(slice, CAMELOT_LZ_MAX_OUTPUT),
        "camelot-lz0" => decode_camelot_format0(slice, CAMELOT_LZ_MAX_OUTPUT),
        "camelot-lz1" => decode_camelot_format1(slice, CAMELOT_LZ_MAX_OUTPUT),
        "camelot-lz1-raw" => decode_camelot_format1_raw(slice, CAMELOT_LZ_MAX_OUTPUT),
        "camelot-lz2" => decode_camelot_format2(slice, CAMELOT_LZ_MAX_OUTPUT),
        other => return Err(format!("unsupported compression codec {other:?}")),
    }
    .map_err(|e| format!("decompress {codec}: {e}"))?;
    Ok(outcome.bytes)
}

fn find_save_definition(game_code: &str) -> Result<SaveDefinition, String> {
    gba_saves::find(game_code)
        .map_err(|e| format!("lookup save definition {game_code:?}: {e}"))?
        .ok_or_else(|| format!("unknown GBA save definition {game_code:?}"))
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

fn schema_value_to_csv_cell(value: &SchemaValue) -> String {
    match value {
        SchemaValue::Null => String::new(),
        SchemaValue::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        SchemaValue::Int(v) => v.to_string(),
        SchemaValue::UInt(v) => v.to_string(),
        SchemaValue::Float(v) => v.to_string(),
        SchemaValue::String(s) => s.clone(),
        SchemaValue::TextEntry { text: Some(s), .. } => s.clone(),
        SchemaValue::TextEntry { raw, text: None } | SchemaValue::Bytes(raw) => {
            raw.iter().map(|b| format!("{b:02X}")).collect()
        }
        SchemaValue::Flags { raw, .. } => raw.to_string(),
        SchemaValue::Array(items) => items
            .iter()
            .map(schema_value_to_csv_cell)
            .collect::<Vec<_>>()
            .join(";"),
        SchemaValue::Object(map) => map
            .iter()
            .map(|(k, v)| format!("{k}={}", schema_value_to_csv_cell(v)))
            .collect::<Vec<_>>()
            .join(";"),
        _ => String::new(),
    }
}

fn doc_to_csv(doc: &DecodedDoc) -> Result<String, String> {
    if let Some(obj) = doc.value.as_object() {
        if obj.get("rows").and_then(SchemaValue::as_array).is_some() {
            return records_to_csv(doc).map_err(|e| format!("export records CSV: {e}"));
        }
        if obj.get("lut").and_then(SchemaValue::as_array).is_some() {
            return lut_to_csv(doc).map_err(|e| format!("export LUT CSV: {e}"));
        }
        let mut out = String::from("path,value\n");
        for (k, v) in obj {
            escape_csv_cell(k, &mut out);
            out.push(',');
            let cell = schema_value_to_csv_cell(v);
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
        .filter(|c| !c.is_ascii_whitespace() && *c != '_' && *c != ':' && *c != '-')
        .collect();
    if !cleaned.len().is_multiple_of(2) {
        return Err(format!(
            "hex byte value {raw:?} must have an even number of hex digits"
        ));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    let (pairs, _) = cleaned.as_bytes().as_chunks::<2>();
    for pair in pairs {
        let pair_str = std::str::from_utf8(pair).map_err(|_| format!("invalid hex {raw:?}"))?;
        let byte = u8::from_str_radix(pair_str, 16)
            .map_err(|_| format!("invalid hex byte {pair_str:?} in {raw:?}"))?;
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

fn parse_edit_value(raw: &str) -> Result<SchemaValue, String> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("hex:").or_else(|| s.strip_prefix("HEX:")) {
        return Ok(SchemaValue::Bytes(decode_hex_bytes(hex)?));
    }
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        if let Ok(unquoted) = serde_json::from_str::<String>(s) {
            return Ok(SchemaValue::String(unquoted));
        }
    }
    if s == "null" {
        return Ok(SchemaValue::Null);
    }
    if s == "true" {
        return Ok(SchemaValue::Bool(true));
    }
    if s == "false" {
        return Ok(SchemaValue::Bool(false));
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if let Ok(v) = u64::from_str_radix(hex, 16) {
            return Ok(SchemaValue::UInt(v));
        }
    }
    if let Ok(v) = s.parse::<u64>() {
        return Ok(SchemaValue::UInt(v));
    }
    if let Ok(v) = s.parse::<i64>() {
        return Ok(SchemaValue::Int(v));
    }
    if let Ok(v) = s.parse::<f64>() {
        if v.is_finite() {
            return Ok(SchemaValue::Float(v));
        }
    }
    if (s.starts_with('[') && s.ends_with(']')) || (s.starts_with('{') && s.ends_with('}')) {
        if let Ok(jv) = serde_json::from_str::<JsonValue>(s) {
            return Ok(SchemaValue::from_json(&jv));
        }
    }
    Ok(SchemaValue::String(raw.to_owned()))
}

fn parse_edit_value_for_schema(
    schema: &SchemaDoc,
    path: &str,
    raw: &str,
) -> Result<SchemaValue, String> {
    let s = raw.trim();
    match lookup_top_level_field(schema, path).map(|f| &f.field_type) {
        Some(FieldType::Bytes { .. } | FieldType::OpaqueBytes { .. }) => {
            let hex = s
                .strip_prefix("hex:")
                .or_else(|| s.strip_prefix("HEX:"))
                .or_else(|| s.strip_prefix("0x"))
                .or_else(|| s.strip_prefix("0X"))
                .unwrap_or(s);
            Ok(SchemaValue::Bytes(decode_hex_bytes(hex)?))
        }
        Some(FieldType::FixedString { .. } | FieldType::TerminatedString { .. }) => {
            if let Some(hex) = s.strip_prefix("hex:").or_else(|| s.strip_prefix("HEX:")) {
                return Ok(SchemaValue::Bytes(decode_hex_bytes(hex)?));
            }
            if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
                if let Ok(unquoted) = serde_json::from_str::<String>(s) {
                    return Ok(SchemaValue::String(unquoted));
                }
            }
            Ok(SchemaValue::String(raw.to_owned()))
        }
        Some(FieldType::BitfieldArray { .. }) => {
            if s.starts_with('[') && s.ends_with(']') {
                return parse_edit_value(raw);
            }
            if s.is_empty() {
                return Ok(SchemaValue::Array(Vec::new()));
            }
            let mut items = Vec::new();
            for part in s.split(';') {
                let v = part
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("invalid bitfield array entry {part:?} for {path:?}"))?;
                items.push(SchemaValue::UInt(v));
            }
            Ok(SchemaValue::Array(items))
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

fn json_value_to_schema_edit_value(
    schema: &SchemaDoc,
    path: &str,
    val: &JsonValue,
) -> Result<SchemaValue, String> {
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
            return Ok(SchemaValue::Bytes(decode_hex_bytes(hex)?));
        }
    }
    Ok(SchemaValue::from_json(val))
}

// -----------------------------------------------------------------------------
// Pure-Rust Core Implementations (tested natively via `cargo test`)
// -----------------------------------------------------------------------------

/// Pure-Rust core implementation of [`gbakit_version`].
pub fn gbakit_version_impl() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Pure-Rust core implementation of [`registered_format_count`].
pub fn registered_format_count_impl() -> u32 {
    option_env!("GBAKIT_REGISTERED_FORMAT_COUNT")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0)
}

/// Pure-Rust core implementation of [`inspect_rom`].
pub fn inspect_rom_impl(rom: &[u8]) -> Result<String, String> {
    let hdr = AgbHeader::parse(rom).map_err(|e| format!("parse GBA header: {e}"))?;
    let tags = scan_sdk_save_tags(rom);
    let pad_opt = detect_rom_padding(rom, 64);
    let peripherals = detect_peripherals(rom);
    let audio_engines: Vec<JsonValue> = detect_sound_engines(rom)
        .iter()
        .map(sound_engine_to_json)
        .collect();
    let multiboot = scan_embedded_multiboot(rom);

    let is_classic_nes_code = hdr.game_code.starts_with('F');
    let classic_nes = if is_classic_nes_code {
        match unlock_classic_nes_rom(rom, ClassicNesUnlockOptions::default()) {
            Ok((_, report)) => json!({
                "is_classic_nes_code": true,
                "protected": report.protected,
                "checks_detected": report.checks_patched,
                "stage2_rom_offset": report.stage2_rom_offset,
                "stage2_orig_comp_size": report.stage2_orig_comp_size,
            }),
            Err(_) => json!({
                "is_classic_nes_code": true,
                "protected": false,
                "checks_detected": [],
                "stage2_rom_offset": 0,
                "stage2_orig_comp_size": 0,
            }),
        }
    } else {
        json!({
            "is_classic_nes_code": false,
            "protected": false,
            "checks_detected": [],
            "stage2_rom_offset": 0,
            "stage2_orig_comp_size": 0,
        })
    };

    let free_space = match pad_opt {
        Some(p) => json!({
            "has_trailing_padding": p.padding_bytes > 0,
            "payload_bytes": p.payload_size,
            "padding_bytes": p.padding_bytes,
            "padding_offset": p.payload_size,
            "kind": format!("{:?}", p.kind),
        }),
        None => json!({
            "has_trailing_padding": false,
            "payload_bytes": rom.len(),
            "padding_bytes": 0,
            "padding_offset": rom.len(),
            "kind": JsonValue::Null,
        }),
    };

    let sdk_save_tags: Vec<JsonValue> = tags
        .iter()
        .map(|(t, off)| {
            json!({
                "tag": t.as_str(),
                "offset": *off,
                "offset_hex": format!("0x{off:X}"),
            })
        })
        .collect();

    let multiboot_payloads: Vec<JsonValue> = multiboot
        .iter()
        .map(|p| {
            json!({
                "offset": p.offset,
                "title": p.title,
                "game_code": p.game_code,
                "length": p.length,
                "confirmed_exact_length": p.confirmed_exact_length,
            })
        })
        .collect();

    let has_save_definition = gba_saves::find(&hdr.game_code)
        .ok()
        .flatten()
        .is_some();

    let payload = json!({
        "size": rom.len(),
        "sha256": sha256_hex(rom),
        "header": {
            "title": hdr.title,
            "game_code": hdr.game_code,
            "header_family": hdr.header_family(),
            "maker_code": hdr.maker_code,
            "fixed_value": hdr.fixed_value,
            "unit_code": hdr.unit_code,
            "device_type": hdr.device_type,
            "software_version": hdr.software_version,
            "entry_opcode": hdr.entry_opcode,
            "header_checksum": hdr.header_checksum,
            "computed_checksum": hdr.computed_checksum,
            "valid": hdr.is_valid(),
            "has_nintendo_logo": has_agb_nintendo_logo(rom),
        },
        "checksum_ok": hdr.is_valid(),
        "sdk_save_tags": sdk_save_tags,
        "audio_engines": audio_engines,
        "peripherals": peripherals,
        "classic_nes": classic_nes,
        "free_space": free_space,
        "multiboot_payloads": multiboot_payloads,
        "has_save_definition": has_save_definition,
    });

    serde_json::to_string(&payload).map_err(|e| e.to_string())
}

/// Pure-Rust core implementation of [`generate_asset_map`].
pub fn generate_asset_map_impl(rom: &[u8]) -> Result<String, String> {
    if rom.is_empty() {
        return Err("ROM buffer is empty".into());
    }
    let mut map = generate_asset_map_doc(rom, &GenerateOptions::default(), None);
    let _enrich_report = enrich_asset_map(rom, &mut map);
    serde_json::to_string(&map).map_err(|e| format!("serialize asset map: {e}"))
}

/// Pure-Rust core implementation of [`extract_asset_bytes`].
pub fn extract_asset_bytes_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<Vec<u8>, String> {
    let off = offset as usize;
    if off >= rom.len() {
        return Err(format!(
            "offset 0x{off:X} exceeds ROM length {} bytes",
            rom.len()
        ));
    }
    let (codec_opt, _bpp) = parse_asset_format(format);
    let slice = if length == 0 {
        if codec_opt.is_some() {
            &rom[off..]
        } else {
            return Err("raw asset extraction requires non-zero length".into());
        }
    } else {
        let len = length as usize;
        let end = off
            .checked_add(len)
            .filter(|&e| e <= rom.len())
            .ok_or_else(|| {
                format!(
                    "asset range 0x{off:X}..+0x{len:X} exceeds ROM length {} bytes",
                    rom.len()
                )
            })?;
        &rom[off..end]
    };

    if let Some(codec) = codec_opt {
        decode_compressed_bytes(codec, slice)
    } else {
        Ok(slice.to_vec())
    }
}

/// Pure-Rust core implementation of [`preview_asset_rgba`].
pub fn preview_asset_rgba_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
    palette_bytes: &[u8],
    sub_palette: u32,
    tiles_per_row: u32,
) -> Result<RgbaImageOutput, String> {
    let fmt_lower = format.trim().to_ascii_lowercase();
    if fmt_lower == gba_rom::formats::FORMAT_ID_MOBIUS_LZ_TILESET {
        return preview_mobius_lz_tileset_rgba(rom, offset, length, palette_bytes, tiles_per_row);
    }
    if fmt_lower == gba_rom::formats::FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK {
        return preview_torus_southpaw_rgba(rom, offset, length, palette_bytes, sub_palette);
    }
    if fmt_lower == gba_rom::formats::FORMAT_ID_VV_SPRITE_BANK {
        return preview_vv_sprite_bank_rgba(rom, offset, length, sub_palette);
    }
    if fmt_lower == gba_rom::formats::FORMAT_ID_CAPCOM_MMBN_SPRITE {
        return preview_capcom_mmbn_sprite_rgba(rom, offset, length, sub_palette);
    }
    if fmt_lower == gba_rom::formats::FORMAT_ID_DE_SPRITE_BANK {
        return preview_de_sprite_bank_rgba(rom, offset, length, sub_palette);
    }
    if fmt_lower == gba_rom::formats::FORMAT_ID_DIMPS_BG {
        return preview_dimps_bg_rgba(rom, offset, length);
    }
    if fmt_lower == gba_rom::formats::FORMAT_ID_DIMPS_STAGE_MAP {
        return preview_dimps_stage_map_rgba(rom, offset, length, sub_palette);
    }

    let (_codec_opt, bpp) = parse_asset_format(format);
    let tile_data = extract_asset_bytes_impl(rom, offset, length, format)?;

    let bytes_per_tile: usize = if bpp == 8 { 64 } else { 32 };
    let tile_count = tile_data.len() / bytes_per_tile;
    if tile_count == 0 {
        return Err(format!(
            "decoded asset ({} bytes) contains 0 complete {}bpp 8x8 tiles",
            tile_data.len(),
            bpp
        ));
    }

    let palette: Vec<[u8; 4]> = if palette_bytes.len() >= 2 {
        let even_len = palette_bytes.len() & !1;
        let all_colors =
            decode_palette(&palette_bytes[..even_len]).map_err(|e| format!("decode palette: {e}"))?;
        if bpp == 4 {
            let start = (sub_palette as usize).saturating_mul(16);
            if start < all_colors.len() {
                all_colors[start..(start + 16).min(all_colors.len())].to_vec()
            } else {
                all_colors[..all_colors.len().min(16)].to_vec()
            }
        } else {
            all_colors[..all_colors.len().min(256)].to_vec()
        }
    } else if bpp == 8 {
        (0u16..256)
            .map(|i| {
                let g = i as u8;
                [g, g, g, 255]
            })
            .collect()
    } else {
        (0u16..16)
            .map(|i| {
                let g = (i * 17) as u8;
                [g, g, g, 255]
            })
            .collect()
    };

    let cols = if tiles_per_row == 0 {
        16usize.min(tile_count).max(1)
    } else {
        (tiles_per_row.min(MAX_TILES_PER_ROW) as usize).max(1)
    };
    let rows = tile_count.div_ceil(cols);
    let width = cols
        .checked_mul(8)
        .ok_or_else(|| "tile sheet width overflow".to_string())?;
    let height = rows
        .checked_mul(8)
        .ok_or_else(|| "tile sheet height overflow".to_string())?;
    let rgba_len = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "tile sheet RGBA buffer size overflow".to_string())?;
    if rgba_len > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "tile sheet image ({width}x{height} = {rgba_len} bytes) exceeds {MAX_WASM_IMAGE_BYTES}-byte WASM limit"
        ));
    }

    let mut rgba = vec![0u8; rgba_len];
    for idx in 0..tile_count {
        let col = idx % cols;
        let row = idx / cols;
        let start = idx * bytes_per_tile;
        let pixels = if bpp == 8 {
            decode_tile_8bpp(&tile_data[start..start + 64])
                .map_err(|e| format!("decode 8bpp tile {idx}: {e}"))?
        } else {
            decode_tile_4bpp(&tile_data[start..start + 32])
                .map_err(|e| format!("decode 4bpp tile {idx}: {e}"))?
        };
        for ty in 0..8usize {
            for tx in 0..8usize {
                let px = col * 8 + tx;
                let py = row * 8 + ty;
                let out_off = (py * width + px) * 4;
                let color_idx = pixels[ty * 8 + tx] as usize;
                let color = palette.get(color_idx).copied().unwrap_or_else(|| {
                    let g = if bpp == 8 {
                        color_idx as u8
                    } else {
                        (color_idx * 17).min(255) as u8
                    };
                    [g, g, g, 255]
                });
                rgba[out_off..out_off + 4].copy_from_slice(&color);
            }
        }
    }

    Ok(RgbaImageOutput {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// Pure-Rust core implementation of [`preview_palette_rgba`].
pub fn preview_palette_rgba_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<PalettePreviewOutput, String> {
    let raw = extract_asset_bytes_impl(rom, offset, length, format)?;
    let even_len = raw.len() & !1;
    if even_len == 0 {
        return Err("palette contains 0 colors (fewer than 2 bytes)".into());
    }
    let colors =
        decode_palette(&raw[..even_len]).map_err(|e| format!("decode BGR555 palette: {e}"))?;
    let count = colors.len() as u32;
    let sub_palettes = colors.len().div_ceil(16) as u32;
    let (width, height, rgba) = render_palette_swatch_rgba(&colors);
    Ok(PalettePreviewOutput {
        count,
        sub_palettes,
        width,
        height,
        rgba,
    })
}

/// Pure-Rust core implementation of [`replace_asset_bytes`].
pub fn replace_asset_bytes_impl(
    rom: &[u8],
    offset: u32,
    capacity: u32,
    new_bytes: &[u8],
    allow_relocate: bool,
) -> Result<ReplaceAssetOutput, String> {
    let mut patched = rom.to_vec();
    let opts = ExtentReplaceOptions {
        allow_relocate,
        ..ExtentReplaceOptions::default()
    };
    let report = replace_extent_in_rom(
        &mut patched,
        offset as usize,
        capacity as usize,
        new_bytes,
        opts,
    )
    .map_err(|e| format!("replace asset bytes: {e}"))?;

    Ok(ReplaceAssetOutput {
        rom: patched,
        relocated: report.relocated,
        new_offset: report.written_offset as u32,
        patched_pointers: report.patched_pointers as u32,
    })
}

/// Pure-Rust core implementation of [`list_save_definitions`].
pub fn list_save_definitions_impl() -> String {
    let Ok(defs) = gba_saves::all() else {
        return "[]".to_owned();
    };
    let items: Vec<JsonValue> = defs
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "game_code": d.game_code,
                "title": d.title,
                "media": d.media.as_str(),
                "size_bytes": d.size_bytes,
                "has_checksums": !d.checksums.is_empty(),
                "field_count": d.fields.len(),
            })
        })
        .collect();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

/// Pure-Rust core implementation of [`inspect_save`].
pub fn inspect_save_impl(sav: &[u8], game_code: &str) -> Result<String, String> {
    let def = find_save_definition(game_code)?;
    let verification = verify_save(&def, sav).map_err(|e| format!("verify save: {e}"))?;
    let decoded = decode_save(&def, sav).map_err(|e| format!("decode save: {e}"))?;
    let geometry = SaveGeometry::for_definition(sav, &def);

    let fields: Vec<JsonValue> = def
        .fields
        .iter()
        .enumerate()
        .map(|(idx, spec)| {
            let decoded_val = decoded.fields.get(idx).map(|f| &f.value);
            let copy_group = def
                .copy_groups
                .iter()
                .find(|g| g.fields.iter().any(|name| name == &spec.name))
                .map(|g| g.name.as_str());
            json!({
                "index": idx,
                "name": spec.name,
                "offset": spec.offset,
                "size": spec.size,
                "field_type": spec.field_type,
                "confidence": spec.confidence,
                "constraint": spec.constraint,
                "copy_group": copy_group,
                "value": decoded_val,
            })
        })
        .collect();

    let out = json!({
        "id": def.id,
        "game_code": def.game_code,
        "title": def.title,
        "media": def.media.as_str(),
        "size_bytes": def.size_bytes,
        "actual_size": sav.len(),
        "geometry": geometry,
        "valid": verification.valid,
        "size_matches": verification.size_matches,
        "magics": verification.magics,
        "checksums": verification.checksums,
        "copy_groups": def.copy_groups,
        "fields": fields,
    });
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// Pure-Rust core implementation of [`patch_save`].
pub fn patch_save_impl(sav: &[u8], game_code: &str, edits_json: &str) -> Result<Vec<u8>, String> {
    let def = find_save_definition(game_code)?;
    let schema = def
        .to_schema_doc()
        .map_err(|e| format!("convert save definition to schema: {e}"))?;

    let parsed: JsonValue =
        serde_json::from_str(edits_json).map_err(|e| format!("parse edits_json: {e}"))?;

    let mut edits: Vec<FieldEdit> = Vec::new();
    match &parsed {
        JsonValue::Object(map) => {
            for (path, val) in map {
                let sv = json_value_to_schema_edit_value(&schema, path, val)?;
                edits.push(FieldEdit::new(path.clone(), sv));
            }
        }
        JsonValue::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                let obj = item
                    .as_object()
                    .ok_or_else(|| format!("edit item {i} must be a JSON object"))?;
                let path = obj
                    .get("path")
                    .or_else(|| obj.get("field"))
                    .or_else(|| obj.get("name"))
                    .and_then(JsonValue::as_str)
                    .ok_or_else(|| {
                        format!("edit item {i} missing string field \"path\"/\"field\"/\"name\"")
                    })?;
                let val = obj
                    .get("value")
                    .ok_or_else(|| format!("edit item {i} missing \"value\""))?;
                let sv = json_value_to_schema_edit_value(&schema, path, val)?;
                edits.push(FieldEdit::new(path.to_owned(), sv));
            }
        }
        _ => {
            return Err(
                "edits_json must be a JSON object {\"field\": value} or array [{\"path\": \"field\", \"value\": value}]"
                    .into(),
            );
        }
    }

    patch_save_via_schema(&def, sav, &edits).map_err(|e| format!("patch save: {e}"))
}

/// Pure-Rust core implementation of [`fix_save_checksums`].
pub fn fix_save_checksums_impl(sav: &[u8], game_code: &str) -> Result<Vec<u8>, String> {
    let def = find_save_definition(game_code)?;
    let mut buf = sav.to_vec();
    fix_checksums(&def, &mut buf).map_err(|e| format!("fix save checksums: {e}"))?;
    Ok(buf)
}

/// Pure-Rust core implementation of [`export_save_schema`].
pub fn export_save_schema_impl(game_code: &str) -> Result<String, String> {
    let def = find_save_definition(game_code)?;
    let schema = def
        .to_schema_doc()
        .map_err(|e| format!("convert save definition {} to schema: {e}", def.id))?;
    schema
        .to_json_pretty()
        .map_err(|e| format!("serialize schema {}: {e}", def.id))
}

/// Pure-Rust core implementation of [`expand_rom_bytes`].
pub fn expand_rom_bytes_impl(
    rom: &[u8],
    target_size: u32,
    fill_byte: u8,
    exact: bool,
) -> Result<ExpandRomOutput, String> {
    let resolved_target = if target_size == 0 {
        next_power_of_two_rom_size(rom.len()).map_err(|e| format!("next power of two size: {e}"))?
    } else {
        target_size as usize
    };
    let (expanded, report) = expand_rom(
        rom,
        ExpandOptions {
            target_size: resolved_target,
            fill_byte,
            allow_non_pow2: exact,
        },
    )
    .map_err(|e| format!("expand ROM: {e}"))?;

    let report_payload = json!({
        "original_size": report.original_size,
        "expanded_size": report.expanded_size,
        "added_bytes": report.added_bytes,
        "free_space_start": report.free_space_start,
        "free_space_end": report.free_space_end,
        "free_space_bus_start": report.free_space_bus_start,
        "free_space_bus_end": report.free_space_bus_end,
        "fill_byte": report.fill_byte,
        "game_code": report.game_code,
        "title": report.title,
        "warnings": report.warnings,
    });
    let report_json = serde_json::to_string(&report_payload).map_err(|e| e.to_string())?;
    Ok(ExpandRomOutput {
        rom: expanded,
        report_json,
    })
}

/// Pure-Rust core implementation of [`classic_nes_unlock`].
pub fn classic_nes_unlock_impl(
    rom: &[u8],
    mirror_only: bool,
    as_ips: bool,
) -> Result<ClassicNesUnlockOutput, String> {
    let opts = ClassicNesUnlockOptions { mirror_only };
    let (bytes, report) = if as_ips {
        generate_classic_nes_unlock_ips(rom, opts)
            .map_err(|e| format!("classic NES unlock IPS: {e}"))?
    } else {
        unlock_classic_nes_rom(rom, opts).map_err(|e| format!("classic NES unlock ROM: {e}"))?
    };
    let report_json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
    Ok(ClassicNesUnlockOutput { bytes, report_json })
}

/// Pure-Rust core implementation of [`create_patch`].
pub fn create_patch_impl(orig: &[u8], modified: &[u8], format: &str) -> Result<Vec<u8>, String> {
    match format.trim().to_ascii_lowercase().as_str() {
        "ips" => ips::create(orig, modified).map_err(|e| format!("create IPS patch: {e}")),
        "bps" => Ok(BpsPatch::create(orig, modified, None)),
        "ups" => Ok(UpsPatch::create(orig, modified)),
        other => Err(format!(
            "unsupported patch format {other:?}; expected \"ips\", \"bps\", or \"ups\""
        )),
    }
}

/// Pure-Rust core implementation of [`apply_patch`].
pub fn apply_patch_impl(orig: &[u8], patch: &[u8]) -> Result<Vec<u8>, String> {
    apply_patch_unified(patch, orig).map_err(|e| format!("apply patch: {e}"))
}

/// Pure-Rust core implementation of [`scan_tables`].
pub fn scan_tables_impl(
    rom: &[u8],
    kind: &str,
    min_entries: u32,
    limit: u32,
) -> Result<String, String> {
    let kind_norm = match kind.trim().to_ascii_lowercase().as_str() {
        "" | "all" => "all",
        "pointer" | "pointers" => "pointer",
        "record" | "records" => "record",
        other => {
            return Err(format!(
                "unsupported table scan kind {other:?}; expected \"pointer\", \"record\", or \"all\""
            ));
        }
    };

    let pointer_tables = if kind_norm == "pointer" || kind_norm == "all" {
        let mut opts = PointerTableScanOptions::default();
        if min_entries > 0 {
            opts.min_entries = min_entries as usize;
        }
        scan_pointer_tables(rom, opts)
    } else {
        Vec::new()
    };

    let record_tables = if kind_norm == "record" || kind_norm == "all" {
        let mut opts = RecordTableScanOptions::default();
        if min_entries > 0 {
            opts.min_rows = min_entries as usize;
        }
        scan_record_tables(rom, opts)
    } else {
        Vec::new()
    };

    let total_pointer_tables = pointer_tables.len();
    let total_record_tables = record_tables.len();

    let ptr_slice = if limit > 0 {
        &pointer_tables[..pointer_tables.len().min(limit as usize)]
    } else {
        &pointer_tables[..]
    };
    let rec_slice = if limit > 0 {
        &record_tables[..record_tables.len().min(limit as usize)]
    } else {
        &record_tables[..]
    };

    let ptr_items: Vec<JsonValue> = ptr_slice
        .iter()
        .map(|t| {
            json!({
                "offset": t.offset,
                "offset_hex": format!("0x{:08X}", t.offset),
                "byte_len": t.byte_len,
                "entries": t.entries.len(),
                "non_null_count": t.non_null_count,
                "distinct_targets": t.distinct_targets,
                "min_target_offset": t.min_target_offset,
                "max_target_offset": t.max_target_offset,
                "aligned2_percent": t.aligned2_percent,
                "aligned4_percent": t.aligned4_percent,
                "monotonic_ascending": t.monotonic_ascending,
            })
        })
        .collect();

    let rec_items: Vec<JsonValue> = rec_slice
        .iter()
        .map(|t| {
            json!({
                "offset": t.offset,
                "offset_hex": format!("0x{:08X}", t.offset),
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

    let payload = json!({
        "rom_bytes": rom.len(),
        "kind": kind_norm,
        "total_pointer_tables": total_pointer_tables,
        "total_record_tables": total_record_tables,
        "pointer_tables": ptr_items,
        "record_tables": rec_items,
    });
    serde_json::to_string(&payload).map_err(|e| e.to_string())
}

/// Pure-Rust core implementation of [`export_table_schema`].
pub fn export_table_schema_impl(
    rom: &[u8],
    offset: u32,
    count: u32,
    stride: u32,
    kind: &str,
) -> Result<String, String> {
    if count == 0 {
        return Err("count must be at least 1".into());
    }
    let off = offset as usize;
    let cnt = count as usize;
    let resolved_kind = match kind.trim().to_ascii_lowercase().as_str() {
        "" => {
            if stride > 0 {
                "record"
            } else {
                "pointer"
            }
        }
        "pointer" => "pointer",
        "record" => "record",
        other => {
            return Err(format!(
                "unsupported table export kind {other:?}; expected \"pointer\" or \"record\""
            ));
        }
    };

    let schema = match resolved_kind {
        "pointer" => {
            let byte_len = cnt
                .checked_mul(4)
                .ok_or_else(|| "pointer table byte length overflow".to_string())?;
            let end = off
                .checked_add(byte_len)
                .ok_or_else(|| "pointer table end offset overflow".to_string())?;
            if end > rom.len() {
                return Err(format!(
                    "pointer table at 0x{off:X} ({cnt} entries = {byte_len} B) exceeds ROM size {}",
                    rom.len()
                ));
            }
            export_pointer_table_schema(off, cnt, format!("gba.pointer_table.0x{off:08x}"))
        }
        "record" => {
            if stride == 0 {
                return Err("stride must be at least 1 for record table schema export".into());
            }
            let s = stride as usize;
            export_record_table_schema_from_rom(
                rom,
                off,
                s,
                cnt,
                format!("gba.record_table.0x{off:08x}_s{s}"),
            )
            .map_err(|e| format!("export record table schema: {e}"))?
        }
        _ => unreachable!(),
    };

    schema
        .to_json_pretty()
        .map_err(|e| format!("serialize table schema: {e}"))
}

/// Pure-Rust core implementation of [`schema_decode_csv`].
pub fn schema_decode_csv_impl(data: &[u8], schema_json: &str) -> Result<String, String> {
    let schema = SchemaDoc::from_json(schema_json).map_err(|e| format!("parse schema: {e}"))?;
    let hooks = GbaSchemaHooks::new();
    let decoded = formatkit_schema::decode(&schema, data, &hooks)
        .map_err(|e| format!("schema decode failed: {e}"))?;
    doc_to_csv(&decoded)
}

/// Pure-Rust core implementation of [`schema_patch_csv`].
pub fn schema_patch_csv_impl(
    data: &[u8],
    schema_json: &str,
    csv_text: &str,
) -> Result<Vec<u8>, String> {
    let schema = SchemaDoc::from_json(schema_json).map_err(|e| format!("parse schema: {e}"))?;
    let edits = parse_edits_csv(&schema, csv_text)?;
    let hooks = GbaSchemaHooks::new();
    formatkit_schema::patch(&schema, data, &edits, &hooks)
        .map_err(|e| format!("schema patch failed: {e}"))
}

/// Pure-Rust core implementation of [`preview_schema_asset`].
pub fn preview_schema_asset_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    schema_json: &str,
) -> Result<String, String> {
    let off = offset as usize;
    let len = length as usize;
    let end = off
        .checked_add(len)
        .ok_or_else(|| "schema asset offset + length overflow".to_string())?;
    if end > rom.len() {
        return Err(format!(
            "schema asset range 0x{off:X}..0x{end:X} exceeds ROM length {}",
            rom.len()
        ));
    }
    let slice = &rom[off..end];
    let schema_val: JsonValue =
        serde_json::from_str(schema_json).map_err(|e| format!("parse schema JSON: {e}"))?;
    let (schema_id, value, claimed_bytes) =
        decode_schema_json(&schema_val, slice).map_err(|e| e.to_string())?;
    let payload = json!({
        "schema_id": schema_id,
        "claimed_bytes": claimed_bytes,
        "value": value,
    });
    serde_json::to_string_pretty(&payload).map_err(|e| format!("serialize schema preview: {e}"))
}

/// Pure-Rust core implementation of [`replace_schema_asset`].
pub fn replace_schema_asset_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    schema_json: &str,
    edits_json: &str,
) -> Result<Vec<u8>, String> {
    let off = offset as usize;
    let len = length as usize;
    let end = off
        .checked_add(len)
        .ok_or_else(|| "schema asset offset + length overflow".to_string())?;
    if end > rom.len() {
        return Err(format!(
            "schema asset range 0x{off:X}..0x{end:X} exceeds ROM length {}",
            rom.len()
        ));
    }
    let slice = &rom[off..end];
    let schema_val: JsonValue =
        serde_json::from_str(schema_json).map_err(|e| format!("parse schema JSON: {e}"))?;
    let edits_val: JsonValue =
        serde_json::from_str(edits_json).map_err(|e| format!("parse edits JSON: {e}"))?;
    let patched =
        patch_schema_json(&schema_val, slice, &edits_val).map_err(|e| e.to_string())?;
    if patched.len() != slice.len() {
        return Err(format!(
            "patched schema slice length {} differs from original length {}",
            patched.len(),
            slice.len()
        ));
    }
    verify_schema_data(&schema_val, &patched)
        .map_err(|e| format!("post-patch schema verification failed: {e}"))?;
    let mut out = rom.to_vec();
    out[off..end].copy_from_slice(&patched);
    Ok(out)
}

/// Pure-Rust core implementation of [`render_tilemap_composite`].
#[allow(clippy::too_many_arguments)]
pub fn render_tilemap_composite_impl(
    rom: &[u8],
    tilemap_offset: u32,
    tilemap_length: u32,
    tilemap_format: &str,
    tiles_offset: u32,
    tiles_length: u32,
    tiles_format: &str,
    palette_bytes: &[u8],
    sub_palette: u32,
    map_width_tiles: u32,
    is_8bpp: bool,
) -> Result<RgbaImageOutput, String> {
    let tilemap_data =
        extract_asset_bytes_impl(rom, tilemap_offset, tilemap_length, tilemap_format)?;
    let tile_data = extract_asset_bytes_impl(rom, tiles_offset, tiles_length, tiles_format)?;

    let entry_count = tilemap_data.len() / 2;
    if entry_count == 0 {
        return Err(format!(
            "decoded tilemap ({} bytes) contains 0 screenblock entries",
            tilemap_data.len()
        ));
    }

    let bytes_per_tile: usize = if is_8bpp { 64 } else { 32 };
    let tile_count = tile_data.len() / bytes_per_tile;
    if tile_count == 0 {
        return Err(format!(
            "decoded tileset ({} bytes) contains 0 complete {}bpp 8x8 tiles",
            tile_data.len(),
            if is_8bpp { 8 } else { 4 }
        ));
    }

    let width_tiles = if map_width_tiles == 0 {
        entry_count.clamp(1, 32)
    } else {
        (map_width_tiles.min(MAX_TILES_PER_ROW) as usize).max(1)
    };
    let height_tiles = entry_count.div_ceil(width_tiles).max(1);

    let width_px = width_tiles
        .checked_mul(8)
        .ok_or_else(|| "composite tilemap width overflow".to_string())?;
    let height_px = height_tiles
        .checked_mul(8)
        .ok_or_else(|| "composite tilemap height overflow".to_string())?;
    let rgba_len = width_px
        .checked_mul(height_px)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "composite tilemap RGBA buffer overflow".to_string())?;
    if rgba_len > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "composite tilemap ({width_px}x{height_px} = {rgba_len} bytes) exceeds {MAX_WASM_IMAGE_BYTES}-byte WASM limit"
        ));
    }

    let all_colors: Vec<[u8; 4]> = if palette_bytes.len() >= 2 {
        let even_len = palette_bytes.len() & !1;
        decode_palette(&palette_bytes[..even_len]).map_err(|e| format!("decode palette: {e}"))?
    } else if is_8bpp {
        (0u16..256)
            .map(|i| {
                let g = i as u8;
                [g, g, g, 255]
            })
            .collect()
    } else {
        (0u16..16)
            .map(|i| {
                let g = (i * 17) as u8;
                [g, g, g, 255]
            })
            .collect()
    };

    let mut rgba = vec![0u8; rgba_len];

    for ty in 0..height_tiles {
        for tx in 0..width_tiles {
            let scb_idx = screen_block_entry_index(tx, ty, width_tiles, height_tiles);
            let entry_idx = if scb_idx < entry_count {
                scb_idx
            } else {
                let linear = ty * width_tiles + tx;
                if linear >= entry_count {
                    continue;
                }
                linear
            };
            let raw = u16::from_le_bytes([
                tilemap_data[entry_idx * 2],
                tilemap_data[entry_idx * 2 + 1],
            ]);
            let tile_idx = (raw & 0x03FF) as usize;
            let h_flip = (raw & 0x0400) != 0;
            let v_flip = (raw & 0x0800) != 0;
            let entry_bank = ((raw >> 12) & 0x0F) as usize;

            if tile_idx >= tile_count {
                continue;
            }
            let tile_start = tile_idx * bytes_per_tile;
            let pixels = if is_8bpp {
                decode_tile_8bpp(&tile_data[tile_start..tile_start + 64])
                    .map_err(|e| format!("decode 8bpp tile {tile_idx}: {e}"))?
            } else {
                decode_tile_4bpp(&tile_data[tile_start..tile_start + 32])
                    .map_err(|e| format!("decode 4bpp tile {tile_idx}: {e}"))?
            };

            let effective_bank = if is_8bpp {
                0
            } else if entry_bank == 0 {
                sub_palette as usize
            } else {
                entry_bank
            };

            for py in 0..8usize {
                let src_y = if v_flip { 7 - py } else { py };
                for px in 0..8usize {
                    let src_x = if h_flip { 7 - px } else { px };
                    let color_idx = pixels[src_y * 8 + src_x] as usize;
                    let color = if is_8bpp {
                        all_colors.get(color_idx).copied().unwrap_or_else(|| {
                            let g = color_idx as u8;
                            [g, g, g, 255]
                        })
                    } else {
                        let banked_idx = effective_bank.saturating_mul(16) + color_idx;
                        all_colors
                            .get(banked_idx)
                            .or_else(|| all_colors.get(color_idx))
                            .copied()
                            .unwrap_or_else(|| {
                                let g = (color_idx * 17).min(255) as u8;
                                [g, g, g, 255]
                            })
                    };
                    let out_off = ((ty * 8 + py) * width_px + (tx * 8 + px)) * 4;
                    rgba[out_off..out_off + 4].copy_from_slice(&color);
                }
            }
        }
    }

    Ok(RgbaImageOutput {
        width: width_px as u32,
        height: height_px as u32,
        rgba,
    })
}

#[derive(Debug, Clone)]
struct DiscoveredTrack {
    index: u32,
    name: String,
    engine: String,
    channels: u8,
    offset: usize,
}

fn discover_tracks_internal(rom: &[u8]) -> (Vec<DetectedSoundEngine>, Vec<DiscoveredTrack>) {
    let engines = detect_sound_engines(rom);
    let mut tracks: Vec<DiscoveredTrack> = Vec::new();

    for eng in &engines {
        if let DetectedSoundEngine::M4a(scan) = eng {
            if let Ok(entries) =
                parse_song_table(rom, scan.song_table_offset, scan.song_count.min(256))
            {
                for (song_id, entry) in entries.iter().enumerate() {
                    let Some(hdr_off) = rom_ptr_to_offset(entry.header_ptr, rom.len()) else {
                        continue;
                    };
                    let Ok(hdr) = parse_song_header(rom, hdr_off) else {
                        continue;
                    };
                    if hdr.track_count == 0 {
                        continue;
                    }
                    tracks.push(DiscoveredTrack {
                        index: tracks.len() as u32,
                        name: format!("M4A Song #{song_id:03} (0x{hdr_off:06X})"),
                        engine: "m4a".to_owned(),
                        channels: hdr.track_count,
                        offset: hdr_off,
                    });
                    if tracks.len() >= 256 {
                        break;
                    }
                }
            }
        }
    }

    if tracks.is_empty() {
        let wave_ptrs = scan_m4a_wavedata_chains(rom, 0x0800_0000);
        for (idx, ptr) in wave_ptrs.into_iter().take(32).enumerate() {
            if let Some(off) = rom_ptr_to_offset(ptr, rom.len()) {
                if extract_pcm_i8(&rom[off..], 512_000).is_ok() {
                    tracks.push(DiscoveredTrack {
                        index: tracks.len() as u32,
                        name: format!("DirectSound PCM #{idx:02} (0x{off:06X})"),
                        engine: "directsound".to_owned(),
                        channels: 1,
                        offset: off,
                    });
                }
            }
        }
    }

    (engines, tracks)
}

/// Pure-Rust core implementation of [`discover_sound_tracks`].
pub fn discover_sound_tracks_impl(rom: &[u8]) -> Result<String, String> {
    if rom.is_empty() {
        return Err("ROM buffer is empty".into());
    }
    let (engines, tracks) = discover_tracks_internal(rom);
    let engines_json: Vec<JsonValue> = engines.iter().map(sound_engine_to_json).collect();
    let tracks_json: Vec<JsonValue> = tracks
        .iter()
        .map(|t| {
            json!({
                "index": t.index,
                "name": t.name,
                "engine": t.engine,
                "channels": t.channels,
                "offset": t.offset,
            })
        })
        .collect();
    let payload = json!({
        "engines": engines_json,
        "tracks": tracks_json,
    });
    serde_json::to_string(&payload).map_err(|e| e.to_string())
}

fn encode_riff_wav_i16_mono(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let rate = sample_rate.max(1);
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = rate.saturating_mul(2);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // 1 channel (mono)
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Pure-Rust core implementation of [`render_sound_track_wav`].
pub fn render_sound_track_wav_impl(
    rom: &[u8],
    track_index: u32,
    max_seconds: f32,
    mute_mask: u32,
) -> Result<Vec<u8>, String> {
    if rom.is_empty() {
        return Err("ROM buffer is empty".into());
    }
    let clamped_sec = if max_seconds.is_finite() {
        max_seconds.clamp(1.0, 15.0)
    } else {
        3.0
    };
    let (_engines, tracks) = discover_tracks_internal(rom);
    let track = tracks.get(track_index as usize).ok_or_else(|| {
        format!(
            "track index {track_index} out of range (discovered {} track(s))",
            tracks.len()
        )
    })?;

    const SAMPLE_RATE: u32 = 22_050;
    let total_samples = ((SAMPLE_RATE as f32) * clamped_sec).round() as usize;

    if track.engine == "directsound" {
        if (mute_mask & 1) != 0 {
            return Ok(encode_riff_wav_i16_mono(SAMPLE_RATE, &vec![0i16; total_samples]));
        }
        let (hdr, pcm_i8) = extract_pcm_i8(&rom[track.offset..], 512_000)
            .map_err(|e| format!("extract DirectSound PCM: {e}"))?;
        let rate = hdr.base_sample_rate_hz().clamp(4_000, 48_000);
        let max_len = ((rate as f32) * clamped_sec).round() as usize;
        let samples: Vec<i16> = pcm_i8
            .iter()
            .take(max_len.max(1))
            .map(|&s| (s as i16) << 8)
            .collect();
        return Ok(encode_riff_wav_i16_mono(rate, &samples));
    }

    // M4A song synthesis
    let song_hdr = parse_song_header(rom, track.offset)
        .map_err(|e| format!("parse M4A song header at 0x{:X}: {e}", track.offset))?;

    // Optional DirectSound voicegroup PCM cache (indexed by program number)
    type VoiceSampleCache = (Vec<i8>, f32, bool, usize);
    let mut vg_pcm: Vec<Option<VoiceSampleCache>> = Vec::new();
    if let Some(vg_off) = rom_ptr_to_offset(song_hdr.voicegroup_ptr, rom.len()) {
        if let Ok(voices) = parse_voicegroup(rom, vg_off, 128) {
            vg_pcm.reserve(voices.len());
            for v in voices {
                let sample_opt = if v.kind.is_directsound() {
                    rom_ptr_to_offset(v.data_ptr, rom.len()).and_then(|s_off| {
                        extract_pcm_i8(&rom[s_off..], 131_072).ok().map(|(wh, pcm)| {
                            let base_rate = wh.base_sample_rate_hz().max(4_000) as f32;
                            let looped = wh.is_looped();
                            let loop_start = (wh.loop_start as usize).min(pcm.len().saturating_sub(1));
                            (pcm, base_rate, looped, loop_start)
                        })
                    })
                } else {
                    None
                };
                vg_pcm.push(sample_opt);
            }
        }
    }

    let mut mix = vec![0.0f32; total_samples];
    let mut rendered_notes = 0usize;
    let mut unmuted_channels = 0usize;

    for (ch_idx, &track_ptr) in song_hdr.track_ptrs.iter().enumerate() {
        let mask_bit = 1u32.checked_shl(ch_idx as u32).unwrap_or(0);
        if (mute_mask & mask_bit) != 0 {
            continue;
        }
        unmuted_channels += 1;

        let Ok(events) = decompile_track_to_midi_events(rom, track_ptr, ch_idx as u8, 2400) else {
            continue;
        };

        // Convert timed MIDI events into note spans (start_sec, end_sec, key, velocity, program)
        let mut bpm = 120.0f32;
        let mut last_tick: u64 = 0;
        let mut cur_sec = 0.0f32;
        let mut program: usize = 0;
        let mut active_notes: Vec<(u8, f32, u8, usize)> = Vec::new(); // (key, start_sec, vel, prog)
        let mut spans: Vec<(f32, f32, u8, u8, usize)> = Vec::new();

        for ev in &events {
            let dt = ev.tick.saturating_sub(last_tick);
            if dt > 0 {
                // M4A uses 24 ticks per quarter note
                cur_sec += (dt as f32) * (60.0 / (bpm.max(20.0) * 24.0));
                last_tick = ev.tick;
            }
            if cur_sec >= clamped_sec {
                break;
            }
            match ev.event {
                MidiEventKind::SetTempo { bpm: new_bpm } => {
                    if new_bpm > 0 {
                        bpm = new_bpm as f32;
                    }
                }
                MidiEventKind::ProgramChange { program: p, .. } => {
                    program = p as usize;
                }
                MidiEventKind::NoteOn { key, velocity, .. } => {
                    if velocity == 0 {
                        if let Some(pos) = active_notes.iter().position(|n| n.0 == key) {
                            let (k, start, vel, prog) = active_notes.remove(pos);
                            spans.push((start, cur_sec.max(start + 0.04), k, vel, prog));
                        }
                    } else {
                        active_notes.push((key, cur_sec, velocity, program));
                    }
                }
                MidiEventKind::NoteOff { key, .. } => {
                    if let Some(pos) = active_notes.iter().position(|n| n.0 == key) {
                        let (k, start, vel, prog) = active_notes.remove(pos);
                        spans.push((start, cur_sec.max(start + 0.04), k, vel, prog));
                    }
                }
                MidiEventKind::ControlChange { .. } | MidiEventKind::PitchBend { .. } => {}
            }
        }
        for (k, start, vel, prog) in active_notes {
            let end = (start + 0.35).min(clamped_sec);
            spans.push((start, end.max(start + 0.04), k, vel, prog));
        }

        for (start_sec, end_sec, key, velocity, prog) in spans {
            let s0 = ((start_sec * SAMPLE_RATE as f32).round() as usize).min(total_samples);
            let s1 = ((end_sec * SAMPLE_RATE as f32).round() as usize).min(total_samples);
            if s1 <= s0 {
                continue;
            }
            rendered_notes += 1;
            let amp = ((velocity as f32) / 127.0) * 0.28;
            let freq = 440.0 * 2.0f32.powf((key as f32 - 69.0) / 12.0);
            let note_len = (s1 - s0) as f32;
            let sample_entry = vg_pcm.get(prog).and_then(|opt| opt.as_ref());

            if let Some((pcm, base_rate, looped, loop_start)) = sample_entry {
                if !pcm.is_empty() {
                    let ratio = (base_rate / SAMPLE_RATE as f32)
                        * 2.0f32.powf((key as f32 - 60.0) / 12.0);
                    let mut phase = 0.0f32;
                    for (i, out) in mix[s0..s1].iter_mut().enumerate() {
                        let idx = phase as usize;
                        let sample_idx = if idx < pcm.len() {
                            idx
                        } else if *looped && pcm.len() > *loop_start {
                            *loop_start + ((idx - *loop_start) % (pcm.len() - *loop_start))
                        } else {
                            break;
                        };
                        let t = i as f32 / note_len;
                        let env = if t < 0.03 {
                            t / 0.03
                        } else if t > 0.85 {
                            (1.0 - t) / 0.15
                        } else {
                            1.0
                        };
                        *out += (pcm[sample_idx] as f32 / 128.0) * amp * env;
                        phase += ratio;
                    }
                    continue;
                }
            }

            // Clean GBA-style PSG fallback (pulse / triangle)
            let phase_inc = freq / SAMPLE_RATE as f32;
            let mut phase = 0.0f32;
            for (i, out) in mix[s0..s1].iter_mut().enumerate() {
                let wave = match ch_idx % 4 {
                    0 => {
                        if phase < 0.25 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    1 => {
                        if phase < 0.5 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    2 => 4.0 * (phase - 0.5).abs() - 1.0,
                    _ => {
                        if phase < 0.125 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                };
                let t = i as f32 / note_len;
                let env = if t < 0.02 {
                    t / 0.02
                } else if t > 0.85 {
                    (1.0 - t) / 0.15
                } else {
                    1.0
                };
                *out += wave * amp * env;
                phase = (phase + phase_inc) % 1.0;
            }
        }
    }

    // If the song had unmuted channels with no decodable note events, synthesize a short
    // deterministic reference tone per unmuted channel so minimal M4A tables still produce audio.
    if rendered_notes == 0 && unmuted_channels > 0 {
        let tone_samples = (SAMPLE_RATE as usize / 2).min(total_samples);
        for (ch_idx, _) in song_hdr.track_ptrs.iter().enumerate() {
            let mask_bit = 1u32.checked_shl(ch_idx as u32).unwrap_or(0);
            if (mute_mask & mask_bit) != 0 {
                continue;
            }
            let freq = 220.0 * 2.0f32.powf((ch_idx as f32) * 3.0 / 12.0);
            for (i, out) in mix[..tone_samples].iter_mut().enumerate() {
                let phase = ((i as f32) * freq / SAMPLE_RATE as f32) % 1.0;
                *out += if phase < 0.5 { 0.2 } else { -0.2 };
            }
        }
    }

    let peak = mix.iter().fold(0.0f32, |acc, &v| acc.max(v.abs()));
    let scale = if peak > 0.95 { 0.95 / peak } else { 1.0 };
    let pcm16: Vec<i16> = mix
        .iter()
        .map(|&v| ((v * scale).clamp(-1.0, 1.0) * 32_767.0) as i16)
        .collect();

    Ok(encode_riff_wav_i16_mono(SAMPLE_RATE, &pcm16))
}

/// Pure-Rust core implementation of [`replace_asset_and_diff`].
pub fn replace_asset_and_diff_impl(
    rom: &[u8],
    offset: u32,
    capacity: u32,
    new_bytes: &[u8],
    allow_relocate: bool,
    patch_format: &str,
) -> Result<ReplaceAssetAndDiffOutput, String> {
    let replaced = replace_asset_bytes_impl(rom, offset, capacity, new_bytes, allow_relocate)?;
    let patch = create_patch_impl(rom, &replaced.rom, patch_format)?;
    Ok(ReplaceAssetAndDiffOutput {
        rom: replaced.rom,
        patch,
        relocated: replaced.relocated,
        new_offset: replaced.new_offset,
        patched_pointers: replaced.patched_pointers,
    })
}

/// Maximum number of PCM samples rendered in a single browser audio preview (~4 MiB WAV).
const MAX_AUDIO_PREVIEW_SAMPLES: usize = 2_000_000;
/// Maximum sub-entries returned per studio archive / table inspection to keep browser UI responsive.
const MAX_INSPECT_SUBENTRIES: usize = 512;

fn slice_checked(rom: &[u8], offset: u32, length: u32) -> Result<&[u8], String> {
    let start = offset as usize;
    let len = length as usize;
    if len == 0 {
        return Err("asset length must be greater than 0".to_string());
    }
    let end = start
        .checked_add(len)
        .ok_or_else(|| "asset offset + length overflow".to_string())?;
    rom.get(start..end).ok_or_else(|| {
        format!(
            "asset extent 0x{start:X}..0x{end:X} exceeds ROM size ({} bytes)",
            rom.len()
        )
    })
}

fn preview_mobius_lz_tileset_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    palette_bytes: &[u8],
    tiles_per_row: u32,
) -> Result<RgbaImageOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let ts = gba_rom::formats::mobius::parse_lz_tileset(slice)
        .map_err(|e| format!("parse studio.mobius-lz-tileset: {e}"))?;
    let tiles = ts
        .decode_tiles()
        .map_err(|e| format!("decode studio.mobius-lz-tileset tiles: {e}"))?;
    if tiles.is_empty() {
        return Err("studio.mobius-lz-tileset contains 0 decodable tiles".to_string());
    }
    let pal_src: &[u8] = if palette_bytes.len() >= 2 {
        palette_bytes
    } else {
        &ts.palette
    };
    let even_len = pal_src.len() & !1;
    let palette = decode_palette(&pal_src[..even_len])
        .map_err(|e| format!("decode mobius tileset palette: {e}"))?;

    let tile_count = tiles.len();
    let cols = if tiles_per_row == 0 {
        16usize.min(tile_count).max(1)
    } else {
        (tiles_per_row.min(MAX_TILES_PER_ROW) as usize).max(1)
    };
    let rows = tile_count.div_ceil(cols);
    let width = cols * 8;
    let height = rows * 8;
    let rgba_len = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "mobius tileset RGBA buffer overflow".to_string())?;
    if rgba_len > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "mobius tileset image ({width}x{height}) exceeds {MAX_WASM_IMAGE_BYTES}-byte WASM limit"
        ));
    }

    let mut rgba = vec![0u8; rgba_len];
    for (idx, tile) in tiles.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        for ty in 0..8usize {
            for tx in 0..8usize {
                let px = col * 8 + tx;
                let py = row * 8 + ty;
                let out_off = (py * width + px) * 4;
                let cidx = tile[ty * 8 + tx] as usize;
                let color = palette
                    .get(cidx)
                    .copied()
                    .unwrap_or([cidx as u8, cidx as u8, cidx as u8, 255]);
                rgba[out_off..out_off + 4].copy_from_slice(&color);
            }
        }
    }
    Ok(RgbaImageOutput {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

fn preview_torus_southpaw_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    palette_bytes: &[u8],
    entry_hint: u32,
) -> Result<RgbaImageOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let bank = gba_rom::formats::torus_southpaw::parse(slice)
        .map_err(|e| format!("parse studio.torus-southpaw-tex-bank: {e}"))?;

    let mut decoded = None;
    let hint = entry_hint as usize;
    if hint < bank.entry_count() {
        if let Ok(Some(mip)) = bank.decode_entry(hint, 0) {
            decoded = Some(mip);
        }
    }
    if decoded.is_none() {
        for idx in 0..bank.entry_count() {
            if let Ok(Some(mip)) = bank.decode_entry(idx, 0) {
                decoded = Some(mip);
                break;
            }
        }
    }
    let mip = decoded
        .ok_or_else(|| "studio.torus-southpaw-tex-bank has no decodable mipmap entries".to_string())?;
    let rgba_len = mip
        .width
        .checked_mul(mip.height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "torus texture RGBA buffer overflow".to_string())?;
    if rgba_len == 0 || rgba_len > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "torus texture dimensions ({}x{}) invalid or exceed WASM limit",
            mip.width, mip.height
        ));
    }

    let palette: Vec<[u8; 4]> = if palette_bytes.len() >= 2 {
        let even_len = palette_bytes.len() & !1;
        decode_palette(&palette_bytes[..even_len])
            .map_err(|e| format!("decode palette: {e}"))?
    } else {
        (0u16..256).map(|i| [i as u8, i as u8, i as u8, 255]).collect()
    };

    let mut rgba = vec![0u8; rgba_len];
    for (i, &cidx) in mip.pixels_8bpp.iter().enumerate() {
        let out_off = i * 4;
        if out_off + 4 > rgba.len() {
            break;
        }
        let color = palette
            .get(cidx as usize)
            .copied()
            .unwrap_or([cidx, cidx, cidx, 255]);
        rgba[out_off..out_off + 4].copy_from_slice(&color);
    }
    Ok(RgbaImageOutput {
        width: mip.width as u32,
        height: mip.height as u32,
        rgba,
    })
}

fn preview_vv_sprite_bank_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    pal_idx: u32,
) -> Result<RgbaImageOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let (bank, buf): (gba_rom::formats::vv_sprite_bank::VvSpriteBank, &[u8]) =
        if let Ok(b) = gba_rom::formats::vv_sprite_bank::parse_at(rom, offset as usize) {
            (b, rom)
        } else {
            let b = gba_rom::formats::vv_sprite_bank::parse(slice)
                .map_err(|e| format!("parse studio.vv-sprite-bank: {e}"))?;
            (b, slice)
        };
    let pal = (pal_idx as usize).min(bank.header.n_palettes.saturating_sub(1) as usize);
    for frame_idx in 0..bank.frames.len() {
        if let Ok((w, h, rgba)) = bank.decode_frame_rgba(buf, frame_idx, pal) {
            if w > 0 && h > 0 && !rgba.is_empty() {
                return Ok(RgbaImageOutput {
                    width: w,
                    height: h,
                    rgba,
                });
            }
        }
    }
    Err("studio.vv-sprite-bank contains no non-empty decodable OAM frames".to_string())
}

fn parse_de_sprite_bank_from_rom(
    rom: &[u8],
    offset: u32,
    length: u32,
) -> Result<gba_rom::formats::digitaleclipse::DeSpriteBank, String> {
    let start = offset as usize;
    let len = length as usize;
    if len < gba_rom::formats::digitaleclipse::SPRITE_HEADER_SIZE {
        return Err(format!(
            "studio.digitaleclipse-sprite-bank length ({len}) smaller than 8-byte header"
        ));
    }
    let end = start
        .checked_add(len)
        .filter(|&e| e <= rom.len())
        .ok_or_else(|| {
            format!(
                "studio.digitaleclipse-sprite-bank extent 0x{start:X}..+0x{len:X} exceeds ROM size ({} bytes)",
                rom.len()
            )
        })?;
    let bank_base = if start >= gba_rom::formats::digitaleclipse::BANK_WINDOW {
        gba_rom::formats::digitaleclipse::BANK_WINDOW
    } else {
        0
    };
    let hdr_off = end - gba_rom::formats::digitaleclipse::SPRITE_HEADER_SIZE;
    gba_rom::formats::digitaleclipse::parse_sprite_bank_at_header(rom, bank_base, hdr_off)
        .map_err(|e| format!("parse studio.digitaleclipse-sprite-bank: {e}"))
}

fn preview_capcom_mmbn_sprite_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    anim_hint: u32,
) -> Result<RgbaImageOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let spr = gba_rom::formats::capcom_mmbn::parse(slice)
        .map_err(|e| format!("parse studio.capcom-mmbn-sprite: {e}"))?;
    let hint = anim_hint as usize;
    if hint < spr.num_anims() {
        if let Some(frames) = spr.anim_frames(hint) {
            for fidx in 0..frames.len() {
                if let Ok((rgba, w, h)) = spr.decode_frame_rgba(hint, fidx) {
                    if w > 0 && h > 0 && !rgba.is_empty() && rgba.len() <= MAX_WASM_IMAGE_BYTES {
                        return Ok(RgbaImageOutput {
                            width: w as u32,
                            height: h as u32,
                            rgba,
                        });
                    }
                }
            }
        }
    }
    for aidx in 0..spr.num_anims() {
        if let Some(frames) = spr.anim_frames(aidx) {
            for fidx in 0..frames.len() {
                if let Ok((rgba, w, h)) = spr.decode_frame_rgba(aidx, fidx) {
                    if w > 0 && h > 0 && !rgba.is_empty() && rgba.len() <= MAX_WASM_IMAGE_BYTES {
                        return Ok(RgbaImageOutput {
                            width: w as u32,
                            height: h as u32,
                            rgba,
                        });
                    }
                }
            }
        }
    }
    Err("studio.capcom-mmbn-sprite contains no non-empty decodable OAM frames".to_string())
}

fn preview_de_sprite_bank_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    image_hint: u32,
) -> Result<RgbaImageOutput, String> {
    let bank = parse_de_sprite_bank_from_rom(rom, offset, length)?;
    if bank.images.is_empty() {
        return Err("studio.digitaleclipse-sprite-bank contains 0 unique images".to_string());
    }
    let idx = (image_hint as usize).min(bank.images.len() - 1);
    let (rgba, w, h) = bank
        .decode_image_rgba(idx)
        .map_err(|e| format!("decode studio.digitaleclipse-sprite-bank image #{idx}: {e}"))?;
    if w == 0 || h == 0 || rgba.len() > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "studio.digitaleclipse-sprite-bank image ({w}x{h}) invalid or exceeds WASM limit"
        ));
    }
    Ok(RgbaImageOutput {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

fn preview_dimps_bg_rgba(rom: &[u8], offset: u32, length: u32) -> Result<RgbaImageOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let bg = gba_rom::formats::dimps_stage::parse_bg(slice)
        .map_err(|e| format!("parse studio.dimps-bg: {e}"))?;
    let (rgba, w, h) = bg
        .decode_rgba()
        .map_err(|e| format!("decode studio.dimps-bg RGBA: {e}"))?;
    if w == 0 || h == 0 || rgba.len() > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "studio.dimps-bg image ({w}x{h}) invalid or exceeds WASM limit"
        ));
    }
    Ok(RgbaImageOutput {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

fn preview_dimps_stage_map_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    metatile_hint: u32,
) -> Result<RgbaImageOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let stage = gba_rom::formats::dimps_stage::parse_stage_map(slice)
        .map_err(|e| format!("parse studio.dimps-stage-map: {e}"))?;
    if stage.num_metatiles == 0 {
        return Err("studio.dimps-stage-map contains 0 metatiles".to_string());
    }
    let idx = (metatile_hint as usize).min(stage.num_metatiles - 1);
    let (rgba, w, h) = stage
        .decode_metatile_rgba(idx)
        .map_err(|e| format!("decode studio.dimps-stage-map metatile #{idx}: {e}"))?;
    if w == 0 || h == 0 || rgba.len() > MAX_WASM_IMAGE_BYTES {
        return Err(format!(
            "studio.dimps-stage-map metatile ({w}x{h}) invalid or exceeds WASM limit"
        ));
    }
    Ok(RgbaImageOutput {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

/// Pure-Rust core implementation of [`normalize_jpeg_jfif`].
pub fn normalize_jpeg_jfif_impl(rom: &[u8], offset: u32, length: u32) -> Result<Vec<u8>, String> {
    let slice = slice_checked(rom, offset, length)?;
    let jpg = gba_rom::formats::jpeg_jfif::parse(slice)
        .map_err(|e| format!("parse gfx.jpeg-jfif: {e}"))?;
    Ok(jpg.to_standard_jpeg())
}

/// Synthesize a lightweight 8 kHz mono PCM16 envelope preview from GSM 06.10 Full-Rate frames
/// (each 33-byte frame = 160 samples = 20 ms at 8000 Hz) using each subframe's 6-bit `xmaxc`
/// energy parameter and quantized RPE pulse signs.
fn synthesize_gsm0610_preview_pcm16(frames: &[[u8; 33]], max_samples: usize) -> Vec<i16> {
    let total_samples = frames.len().saturating_mul(160).min(max_samples);
    let mut pcm = Vec::with_capacity(total_samples);
    let mut phase: f32 = 0.0;
    for frame in frames {
        if pcm.len() >= total_samples {
            break;
        }
        // GSM 06.10 Full-Rate frame layout: bytes 0..4 hold 0xD magic + LARc,
        // followed by 4 subframes of 56 bits (7 bytes) each starting at byte 5.
        for sf in 0..4usize {
            let base = 5 + sf * 7;
            // Extract pitch lag proxy (Nc, 7 bits) and block max energy proxy (xmaxc, 6 bits).
            let nc_raw = (frame[base] & 0x7F).clamp(40, 120) as f32;
            let xmaxc = (frame[base + 2] & 0x3F) as f32;
            let amp = (xmaxc / 63.0) * 16_000.0;
            let freq_hz = 8000.0 / nc_raw;
            let phase_inc = freq_hz / 8000.0;
            for k in 0..40usize {
                if pcm.len() >= total_samples {
                    break;
                }
                let pulse_byte = frame[base + 3 + (k / 10).min(3)];
                let pulse_sign = if ((pulse_byte >> (k % 8)) & 1) != 0 {
                    1.0f32
                } else {
                    -1.0f32
                };
                let carrier = (phase * std::f32::consts::TAU).sin();
                let sample = ((carrier * 0.75 + pulse_sign * 0.25) * amp).clamp(-32_767.0, 32_767.0);
                pcm.push(sample as i16);
                phase = (phase + phase_inc) % 1.0;
            }
        }
    }
    pcm
}

/// Pure-Rust core implementation of [`preview_audio_asset_wav`].
pub fn preview_audio_asset_wav_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
    sample_rate_override: u32,
) -> Result<AudioPreviewOutput, String> {
    let slice = slice_checked(rom, offset, length)?;
    let fmt = format.trim().to_ascii_lowercase();

    let (sample_rate, pcm16, encoding): (u32, Vec<i16>, &str) = match fmt.as_str() {
        gba_rom::formats::FORMAT_ID_MOBIUS_SFX_PCM => {
            let parsed = gba_rom::formats::mobius::parse_sfx_pcm(slice)
                .map_err(|e| format!("parse audio.mobius-sfx-pcm: {e}"))?;
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                parsed.sample_rate.max(1)
            };
            let pcm: Vec<i16> = parsed
                .pcm
                .iter()
                .take(MAX_AUDIO_PREVIEW_SAMPLES)
                .map(|&b| i16::from(b as i8) << 8)
                .collect();
            (rate, pcm, "pcm-s8-mobius-sfx")
        }
        gba_rom::formats::FORMAT_ID_MOBIUS_GSM_VOICE => {
            let parsed = gba_rom::formats::mobius::parse_gsm_voice(slice)
                .map_err(|e| format!("parse audio.mobius-gsm-voice: {e}"))?;
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                8000
            };
            let pcm = synthesize_gsm0610_preview_pcm16(&parsed.frames, MAX_AUDIO_PREVIEW_SAMPLES);
            (rate, pcm, "gsm-06.10-fr-envelope")
        }
        gba_rom::formats::FORMAT_ID_KRAWALL_VOICE => {
            // Recover native c2Freq from preceding 18-byte Krawall Sample header when present.
            let mut rate = 15_768u32;
            let off = offset as usize;
            if off >= 18 {
                let hdr_off = off - 18;
                if let Some(c2_bytes) = rom.get(hdr_off + 8..hdr_off + 12) {
                    let c2 = u32::from_le_bytes([c2_bytes[0], c2_bytes[1], c2_bytes[2], c2_bytes[3]]);
                    if (2000..=65_536).contains(&c2) {
                        rate = c2;
                    }
                }
            }
            if sample_rate_override > 0 {
                rate = sample_rate_override;
            }
            let pcm: Vec<i16> = slice
                .iter()
                .take(MAX_AUDIO_PREVIEW_SAMPLES)
                .map(|&b| (i16::from(b) - 128) << 8)
                .collect();
            (rate, pcm, "pcm-u8-krawall")
        }
        gba_rom::formats::FORMAT_ID_GAX_FX_SAMPLE => {
            let default_rate = if slice.len() >= 300_000 { 22_050 } else { 15_768 };
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                default_rate
            };
            let pcm: Vec<i16> = slice
                .iter()
                .take(MAX_AUDIO_PREVIEW_SAMPLES)
                .map(|&b| (i16::from(b) - 128) << 8)
                .collect();
            (rate, pcm, "pcm-u8-gax-fx")
        }
        gba_rom::formats::FORMAT_ID_ENGINE_SW_SFX => {
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                11_025
            };
            let pcm: Vec<i16> = slice
                .iter()
                .take(MAX_AUDIO_PREVIEW_SAMPLES)
                .map(|&b| i16::from(b as i8) << 8)
                .collect();
            (rate, pcm, "pcm-s8-engine-sw")
        }
        gba_rom::formats::FORMAT_ID_FULLFAT_SAMPLE_BANK => {
            let bank = gba_rom::formats::fullfat_audio::parse(slice)
                .map_err(|e| format!("parse audio.fullfat-sample-bank: {e}"))?;
            let sample = bank
                .samples
                .iter()
                .find(|s| !s.payload.is_empty())
                .ok_or_else(|| {
                    "audio.fullfat-sample-bank contains 0 non-empty samples".to_string()
                })?;
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                11_025
            };
            let decoded = sample.decode_pcm();
            let (pcm, enc): (Vec<i16>, &str) = match sample.codec {
                gba_rom::formats::fullfat_audio::FullFatCodec::OkiAdpcmXorEc => (
                    decoded
                        .into_iter()
                        .take(MAX_AUDIO_PREVIEW_SAMPLES)
                        .map(|s| (i32::from(s) * 128).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
                        .collect(),
                    "fullfat-oki-adpcm-xor-ec",
                ),
                gba_rom::formats::fullfat_audio::FullFatCodec::SignedPcm8 => (
                    decoded
                        .into_iter()
                        .take(MAX_AUDIO_PREVIEW_SAMPLES)
                        .map(|s| s << 8)
                        .collect(),
                    "fullfat-pcm-s8",
                ),
            };
            (rate, pcm, enc)
        }
        "audio.m4a-wavedata" | "audio.m4a.directsound" | "m4a-wavedata" => {
            let (hdr, raw_i8) = extract_pcm_i8(slice, MAX_AUDIO_PREVIEW_SAMPLES)
                .map_err(|e| format!("decode M4A wavedata: {e}"))?;
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                hdr.base_sample_rate_hz().max(1)
            };
            let pcm: Vec<i16> = raw_i8
                .iter()
                .take(MAX_AUDIO_PREVIEW_SAMPLES)
                .map(|&b| i16::from(b) << 8)
                .collect();
            (rate, pcm, "m4a-directsound-pcm-s8")
        }
        other => {
            let is_unsigned = other.contains("u8") || other.contains("unsigned");
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                13_379
            };
            let pcm: Vec<i16> = if is_unsigned {
                slice
                    .iter()
                    .take(MAX_AUDIO_PREVIEW_SAMPLES)
                    .map(|&b| (i16::from(b) - 128) << 8)
                    .collect()
            } else {
                slice
                    .iter()
                    .take(MAX_AUDIO_PREVIEW_SAMPLES)
                    .map(|&b| i16::from(b as i8) << 8)
                    .collect()
            };
            (
                rate,
                pcm,
                if is_unsigned {
                    "pcm-u8-raw"
                } else {
                    "pcm-s8-raw"
                },
            )
        }
    };

    if pcm16.is_empty() {
        return Err("audio asset produced 0 PCM samples".to_string());
    }
    let sample_rate = sample_rate.clamp(1000, 96_000);
    let sample_count = pcm16.len() as u32;
    let duration_ms = ((u64::from(sample_count) * 1000) / u64::from(sample_rate)) as u32;
    let wav = encode_riff_wav_i16_mono(sample_rate, &pcm16);

    Ok(AudioPreviewOutput {
        wav,
        sample_rate,
        channels: 1,
        sample_count,
        duration_ms,
        encoding: encoding.to_string(),
    })
}

fn hex_encode_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn decode_ascii_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x20..=0x7E => b as char,
            b'\n' => '↵',
            b'\r' => '↵',
            b'\t' => ' ',
            _ => '.',
        })
        .collect()
}

fn split_nul_terminated_strings(slice: &[u8], base_offset: usize, is_sjis: bool) -> Vec<JsonValue> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut idx = 0usize;
    while pos < slice.len() && out.len() < MAX_INSPECT_SUBENTRIES {
        while pos < slice.len() && slice[pos] == 0 {
            pos += 1;
        }
        if pos >= slice.len() {
            break;
        }
        let start = pos;
        while pos < slice.len() && slice[pos] != 0 {
            pos += 1;
        }
        let raw = &slice[start..pos];
        if !raw.is_empty() {
            let abs_off = base_offset + start;
            let mut item = json!({
                "index": idx,
                "offset": abs_off,
                "offset_hex": format!("0x{abs_off:08X}"),
                "byte_len": raw.len(),
                "text": decode_ascii_preview(raw),
            });
            if is_sjis {
                item["bytes_hex"] = json!(hex_encode_lower(raw));
            }
            out.push(item);
            idx += 1;
        }
        if pos < slice.len() && slice[pos] == 0 {
            pos += 1;
        }
    }
    out
}

/// Pure-Rust core implementation of [`inspect_studio_asset`].
pub fn inspect_studio_asset_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<String, String> {
    let slice = slice_checked(rom, offset, length)?;
    let base = offset as usize;
    let fmt = format.trim().to_ascii_lowercase();

    let payload = match fmt.as_str() {
        gba_rom::formats::FORMAT_ID_MAGICPOCKETS_VFS => {
            let arc = gba_rom::formats::magicpockets_vfs::parse(slice)
                .map_err(|e| format!("parse studio.magicpockets-vfs: {e}"))?;
            let total = arc.entries.len();
            let entries: Vec<JsonValue> = arc
                .entries
                .iter()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|e| {
                    let abs_off = base + e.rel_offset as usize;
                    let kind = match e.kind {
                        gba_rom::formats::magicpockets_vfs::MagicPocketsEntryKind::Raw => "Raw",
                        gba_rom::formats::magicpockets_vfs::MagicPocketsEntryKind::Ez00 => "EZ00",
                        gba_rom::formats::magicpockets_vfs::MagicPocketsEntryKind::Ez01 => "EZ01",
                        gba_rom::formats::magicpockets_vfs::MagicPocketsEntryKind::Pack => "PACK",
                    };
                    json!({
                        "index": e.file_id,
                        "name": format!("file_{:04}", e.file_id),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": e.size,
                        "kind": kind,
                        "detail": format!("rel +0x{:X}", e.rel_offset),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_MAGICPOCKETS_VFS,
                "kind": "archive",
                "summary": format!(
                    "Magic Pockets VFS: {} files ({} EZ00/01, {} PACK), dir {} B",
                    total, arc.ez0_count, arc.pack_count, arc.table_size
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "num_entries": arc.num_entries,
                    "table_size": arc.table_size,
                    "ez0_count": arc.ez0_count,
                    "pack_count": arc.pack_count,
                    "consumed_end": arc.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_BROWNIE_OFFSET_BANK => {
            let bank = gba_rom::formats::brownie_bank::parse(slice)
                .map_err(|e| format!("parse studio.brownie-offset-bank: {e}"))?;
            let extracted = bank.extract_entries();
            let total = extracted.len();
            let entries: Vec<JsonValue> = extracted
                .iter()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|e| {
                    let abs_off = base + e.rel_offset;
                    json!({
                        "index": e.index,
                        "name": format!("slot_{:04}", e.index),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": e.data.len(),
                        "kind": "blob",
                        "detail": format!("rel +0x{:X}", e.rel_offset),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_BROWNIE_OFFSET_BANK,
                "kind": "archive",
                "summary": format!(
                    "Brownie Offset Bank: {}/{} non-empty slots, sentinel 0x{:X}",
                    bank.non_empty_count(), bank.count(), bank.end_offset
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "total_slots": bank.count(),
                    "non_empty_slots": bank.non_empty_count(),
                    "end_offset": bank.end_offset,
                    "consumed_end": bank.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK => {
            let bank = gba_rom::formats::torus_southpaw::parse(slice)
                .map_err(|e| format!("parse studio.torus-southpaw-tex-bank: {e}"))?;
            let pixel_base = bank.records.len() * gba_rom::formats::torus_southpaw::TORUS_REC_SIZE;
            let total = bank.entry_count();
            let mut non_empty = 0usize;
            let mut entries = Vec::new();
            for idx in 0..total {
                let rec = &bank.records[idx];
                let subtype = bank.entry_subtype(idx);
                if subtype != gba_rom::formats::torus_southpaw::TorusSubtype::Empty {
                    non_empty += 1;
                }
                if entries.len() < MAX_INSPECT_SUBENTRIES {
                    let kind = match subtype {
                        gba_rom::formats::torus_southpaw::TorusSubtype::Sprite => "Sprite",
                        gba_rom::formats::torus_southpaw::TorusSubtype::Wall => "Wall",
                        gba_rom::formats::torus_southpaw::TorusSubtype::Flat => "Flat",
                        gba_rom::formats::torus_southpaw::TorusSubtype::Empty => "Empty",
                    };
                    let abs_off = if rec.mip_offs[0] != u32::MAX {
                        base + pixel_base + rec.mip_offs[0] as usize
                    } else {
                        base + idx * gba_rom::formats::torus_southpaw::TORUS_REC_SIZE
                    };
                    entries.push(json!({
                        "index": idx,
                        "name": bank.entry_name(idx),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": rec.width.saturating_mul(rec.height),
                        "kind": kind,
                        "detail": format!("{}x{} ({} mips)", rec.width, rec.height, rec.num_mips),
                    }));
                }
            }
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK,
                "kind": "archive",
                "summary": format!(
                    "Torus Southpaw Tex Bank: {non_empty}/{total} active textures/sprites"
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": non_empty > 0,
                "metadata": {
                    "total_records": total,
                    "non_empty_records": non_empty,
                    "pixel_pool_bytes": bank.pixel_pool.len(),
                    "consumed_end": bank.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_VV_SPRITE_BANK => {
            let bank = gba_rom::formats::vv_sprite_bank::parse_at(rom, base)
                .or_else(|_| gba_rom::formats::vv_sprite_bank::parse(slice))
                .map_err(|e| format!("parse studio.vv-sprite-bank: {e}"))?;
            let total = bank.anims.len();
            let entries: Vec<JsonValue> = bank
                .anims
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, a)| {
                    let pal_off = a.palette_ptr.saturating_sub(gba_rom::ROM_BUS_BASE) as usize;
                    json!({
                        "index": idx,
                        "name": format!("anim_{idx:03}"),
                        "offset": pal_off,
                        "offset_hex": format!("0x{pal_off:08X}"),
                        "size": a.frame_count,
                        "kind": "Animation",
                        "detail": format!(
                            "{} frames, speed {}, bbox {}x{}",
                            a.frame_count, a.speed, a.bbox_w, a.bbox_h
                        ),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_VV_SPRITE_BANK,
                "kind": "sprite_bank",
                "summary": format!(
                    "VV Sprite Bank: {} anims, {} frames, {} palettes ({})",
                    bank.header.n_anims,
                    bank.header.n_frames,
                    bank.header.n_palettes,
                    if bank.is_self_contained() { "self-contained" } else { "shared pool" }
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": !bank.frames.is_empty(),
                "metadata": {
                    "n_anims": bank.header.n_anims,
                    "n_frames": bank.header.n_frames,
                    "n_palettes": bank.header.n_palettes,
                    "self_contained": bank.is_self_contained(),
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_MOBIUS_LZ_TILESET => {
            let ts = gba_rom::formats::mobius::parse_lz_tileset(slice)
                .map_err(|e| format!("parse studio.mobius-lz-tileset: {e}"))?;
            let total = ts.entries.len();
            let entries: Vec<JsonValue> = ts
                .entries
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(i, &raw_entry)| {
                    let is_raw = (raw_entry & 0x80_0000) != 0;
                    let rel = (raw_entry & 0x7F_FFFF) as usize;
                    let abs_off = base + 0x200 + rel;
                    json!({
                        "index": i + 1,
                        "name": format!("tile_{:04}", i + 1),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": 64,
                        "kind": if is_raw { "Raw 8bpp" } else { "Mobius-LZ" },
                        "detail": format!("rel +0x{rel:X}"),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_MOBIUS_LZ_TILESET,
                "kind": "tileset",
                "summary": format!(
                    "Mobius LZ Tileset: {} tiles ({} LZ, {} raw) + 256-color RGB555 palette",
                    total, ts.compressed_tiles, ts.raw_tiles
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": total > 0,
                "metadata": {
                    "num_tiles": ts.num_tiles,
                    "compressed_tiles": ts.compressed_tiles,
                    "raw_tiles": ts.raw_tiles,
                    "consumed_end": ts.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::FORMAT_ID_POINTER_TABLE => {
            if slice.len() < 4 || !slice.len().is_multiple_of(4) {
                return Err(format!(
                    "rom.pointer-table slice ({} bytes) is not a non-empty 4-byte multiple",
                    slice.len()
                ));
            }
            let effective_len = rom.len().min(gba_rom::MAX_ROM_SIZE);
            let min_bus = gba_rom::ROM_BUS_BASE + gba_rom::HEADER_SIZE as u32;
            let max_bus = gba_rom::ROM_BUS_BASE + effective_len as u32;
            let total = slice.len() / 4;
            let mut non_null = 0usize;
            let mut distinct = std::collections::BTreeSet::new();
            let mut entries = Vec::new();
            for (idx, &chunk) in slice.as_chunks::<4>().0.iter().enumerate() {
                let raw = u32::from_le_bytes(chunk);
                let (kind, target_off) = if raw == 0 {
                    ("null", 0usize)
                } else if raw >= min_bus && raw < max_bus {
                    non_null += 1;
                    let toff = (raw - gba_rom::ROM_BUS_BASE) as usize;
                    distinct.insert(toff);
                    ("rom_ptr", toff)
                } else {
                    ("out_of_range", 0usize)
                };
                if entries.len() < MAX_INSPECT_SUBENTRIES {
                    entries.push(json!({
                        "index": idx,
                        "name": format!("0x{raw:08X}"),
                        "offset": target_off,
                        "offset_hex": format!("0x{target_off:08X}"),
                        "size": 4,
                        "kind": kind,
                        "detail": format!("slot @ 0x{:08X}", base + idx * 4),
                    }));
                }
            }
            json!({
                "format_id": gba_rom::FORMAT_ID_POINTER_TABLE,
                "kind": "pointer_table",
                "summary": format!(
                    "ROM Pointer Table: {total} entries ({non_null} non-null, {} distinct targets)",
                    distinct.len()
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "total_entries": total,
                    "non_null_count": non_null,
                    "distinct_targets": distinct.len(),
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_TEXT_ASCII_TABLE => {
            gba_rom::formats::ptr_text::validate_ascii_table_slice(slice)
                .map_err(|e| format!("validate text.ascii-table: {e}"))?;
            let strings = split_nul_terminated_strings(slice, base, false);
            let total = strings.len();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_TEXT_ASCII_TABLE,
                "kind": "text_table",
                "summary": format!("ASCII String Table: {total} strings ({} bytes)", slice.len()),
                "entry_count": total,
                "truncated": total >= MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "encoding": "ascii",
                    "byte_len": slice.len(),
                },
                "strings": strings,
            })
        }
        gba_rom::formats::FORMAT_ID_TEXT_SJIS_TABLE => {
            gba_rom::formats::ptr_text::validate_sjis_table_slice(slice)
                .map_err(|e| format!("validate text.sjis-table: {e}"))?;
            let strings = split_nul_terminated_strings(slice, base, true);
            let total = strings.len();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_TEXT_SJIS_TABLE,
                "kind": "text_table",
                "summary": format!("Shift-JIS String Table: {total} strings ({} bytes)", slice.len()),
                "entry_count": total,
                "truncated": total >= MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "encoding": "shift-jis",
                    "byte_len": slice.len(),
                },
                "strings": strings,
            })
        }
        gba_rom::formats::FORMAT_ID_TORUS_DPAK => {
            let arc = gba_rom::formats::torus_dpak::parse(slice)
                .map_err(|e| format!("parse studio.torus-dpak: {e}"))?;
            let total = arc.entries.len();
            let tag_str = decode_ascii_preview(&arc.tag).trim_end_matches('.').to_string();
            let entries: Vec<JsonValue> = arc
                .entries
                .iter()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|e| {
                    let abs_off = base + e.rel_offset as usize;
                    let (kind, detail) = match e.kind {
                        gba_rom::formats::torus_dpak::TorusSectionKind::MuscAudio => (
                            "MUSC Audio".to_string(),
                            format!("type=0x{:X}, rel +0x{:X}", e.section_type, e.rel_offset),
                        ),
                        gba_rom::formats::torus_dpak::TorusSectionKind::PathNavmesh => (
                            "PATH Navmesh".to_string(),
                            format!("type=0x{:X}, rel +0x{:X}", e.section_type, e.rel_offset),
                        ),
                        gba_rom::formats::torus_dpak::TorusSectionKind::StringTable {
                            num_strings,
                        } => (
                            "StringTable".to_string(),
                            format!("{num_strings} strings, rel +0x{:X}", e.rel_offset),
                        ),
                        gba_rom::formats::torus_dpak::TorusSectionKind::Typed(t) => (
                            format!("Type 0x{t:X}"),
                            format!("rel +0x{:X}", e.rel_offset),
                        ),
                    };
                    json!({
                        "index": e.index,
                        "name": format!("section_{:03}", e.index),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": e.payload.len(),
                        "kind": kind,
                        "detail": detail,
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_TORUS_DPAK,
                "kind": "archive",
                "summary": format!(
                    "Torus DPAK Archive: {total} sections ({} B, tag {tag_str:?})",
                    arc.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "section_count": total,
                    "tag": tag_str,
                    "consumed_end": arc.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_HALFBRICK_HBPAK => {
            let arc = gba_rom::formats::halfbrick_hbpak::parse(slice)
                .map_err(|e| format!("parse studio.halfbrick-hbpak: {e}"))?;
            let total = arc.entries.len();
            let entries: Vec<JsonValue> = arc
                .entries
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, e)| {
                    let abs_off = base + e.rel_offset as usize;
                    let detail = match e.hash {
                        Some(h) => format!("hash=0x{h:08X}, rel +0x{:X}", e.rel_offset),
                        None => format!("rel +0x{:X}", e.rel_offset),
                    };
                    json!({
                        "index": idx,
                        "name": e.name,
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": e.size,
                        "kind": if e.hash.is_some() { "Hashed" } else { "File" },
                        "detail": detail,
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_HALFBRICK_HBPAK,
                "kind": "archive",
                "summary": format!(
                    "Halfbrick HBPak: {total} files ({}, {} B)",
                    arc.stride.subkind(),
                    arc.archive_size
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "file_count": total,
                    "stride": arc.stride.subkind(),
                    "build_path": arc.build_path,
                    "dir_offset": arc.dir_offset,
                    "archive_size": arc.archive_size,
                    "consumed_end": arc.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_VISUAL_IMPACT_VFS => {
            let arc = gba_rom::formats::visual_impact::parse_vfs(slice)
                .map_err(|e| format!("parse studio.visual-impact-vfs: {e}"))?;
            let total = arc.entries.len();
            let entries: Vec<JsonValue> = arc
                .entries
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, e)| {
                    let abs_off = base + e.rel_offset as usize;
                    json!({
                        "index": idx,
                        "name": format!("asset_{idx:04}"),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": e.raw_size,
                        "kind": format!("{:?}", e.kind),
                        "detail": format!(
                            "flags={}, aligned={} B, rel +0x{:X}",
                            e.flags, e.aligned_size, e.rel_offset
                        ),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_VISUAL_IMPACT_VFS,
                "kind": "archive",
                "summary": format!(
                    "Visual Impact VFS: {total} sub-assets ({} VI-magic hits, {} B)",
                    arc.vi_magic_hits, arc.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "entry_count": total,
                    "vi_magic_hits": arc.vi_magic_hits,
                    "consumed_end": arc.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_INDEPENDENT_ARTS_DAUP => {
            let arc = gba_rom::formats::independent_arts::parse(slice)
                .map_err(|e| format!("parse studio.independent-arts-daup: {e}"))?;
            let total = arc.entries.len();
            let entries: Vec<JsonValue> = arc
                .entries
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, e)| {
                    let abs_off = base + e.rel_offset as usize;
                    json!({
                        "index": idx,
                        "name": format!("0x{:08X}", e.id_hash),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": e.byte_size,
                        "kind": format!("{:?}", e.kind),
                        "detail": format!("hash=0x{:08X}, rel +0x{:X}", e.id_hash, e.rel_offset),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_INDEPENDENT_ARTS_DAUP,
                "kind": "archive",
                "summary": format!(
                    "Independent Arts DAUP: {total} entries (v{}, {} B)",
                    arc.version, arc.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "entry_count": total,
                    "version": arc.version,
                    "body_size": arc.body_size,
                    "consumed_end": arc.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_CAPCOM_MMBN_SPRITE => {
            let spr = gba_rom::formats::capcom_mmbn::parse(slice)
                .map_err(|e| format!("parse studio.capcom-mmbn-sprite: {e}"))?;
            let total = spr.num_anims();
            let entries: Vec<JsonValue> = (0..total)
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|idx| {
                    let rel = spr.anim_offsets[idx];
                    let abs_off = base + 4 + rel as usize;
                    let fcnt = spr.anim_frame_range(idx).map_or(0, |r| r.len());
                    json!({
                        "index": idx,
                        "name": format!("anim_{idx:03}"),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": fcnt,
                        "kind": "Animation",
                        "detail": format!("{fcnt} frames, rel +0x{rel:X}"),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_CAPCOM_MMBN_SPRITE,
                "kind": "sprite_bank",
                "summary": format!(
                    "Capcom MMBN Sprite: {} anims, {} frames (max {} VRAM tiles, {} B)",
                    spr.num_anims(),
                    spr.num_frames(),
                    spr.max_vram_tiles,
                    spr.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": spr.num_frames() > 0,
                "metadata": {
                    "num_anims": spr.num_anims(),
                    "num_frames": spr.num_frames(),
                    "max_vram_tiles": spr.max_vram_tiles,
                    "flags": spr.flags,
                    "consumed_end": spr.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_DE_SPRITE_BANK => {
            let bank = parse_de_sprite_bank_from_rom(rom, offset, length)?;
            let total = bank.images.len();
            let entries: Vec<JsonValue> = bank
                .images
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, img)| {
                    json!({
                        "index": idx,
                        "name": format!("image_{idx:03}"),
                        "offset": img.offset,
                        "offset_hex": format!("0x{:08X}", img.offset),
                        "size": img.oam_parts.len(),
                        "kind": "SpriteImage",
                        "detail": format!(
                            "{}x{}px, {} OAM parts, pal @ 0x{:X}",
                            img.width, img.height, img.oam_parts.len(), img.palette_offset
                        ),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_DE_SPRITE_BANK,
                "kind": "sprite_bank",
                "summary": format!(
                    "Digital Eclipse Sprite Bank: {} anims, {} frames, {} unique images ({} B)",
                    bank.anims.len(),
                    bank.total_frames,
                    total,
                    bank.consumed_end()
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": total > 0,
                "metadata": {
                    "num_anims": bank.anims.len(),
                    "total_frames": bank.total_frames,
                    "num_images": total,
                    "bank_base": bank.bank_base,
                    "consumed_end": bank.consumed_end(),
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_DIMPS_STAGE_MAP => {
            let stage = gba_rom::formats::dimps_stage::parse_stage_map(slice)
                .map_err(|e| format!("parse studio.dimps-stage-map: {e}"))?;
            let l0 = &stage.triad.layer0;
            let l1 = &stage.triad.layer1;
            let col = &stage.triad.collision;
            let to_off = |ptr: u32| ptr.saturating_sub(gba_rom::ROM_BUS_BASE) as usize;
            let sections: Vec<(&str, usize, usize, &str)> = vec![
                ("palette_rgb555", to_off(l0.pal_ptr), stage.palette_rgb555.len(), "Palette"),
                ("tiles_4bpp", to_off(l0.tiles_ptr), stage.tiles_4bpp.len(), "Tiles 4bpp"),
                ("heightmaps", to_off(col.heightmaps_ptr), stage.heightmaps.len(), "Collision"),
                ("angles", to_off(col.angles_ptr), stage.angles.len(), "Collision"),
                ("flags", to_off(col.flags_ptr), stage.flags.len(), "Collision"),
                ("metatiles", to_off(l0.metatiles_ptr), stage.metatiles.len(), "Metatiles"),
                ("fg_layout", to_off(l0.layout_ptr), stage.fg_layout.len(), "Layout FG"),
                ("bg_layout", to_off(l1.layout_ptr), stage.bg_layout.len(), "Layout BG"),
                ("triad_desc", base + stage.consumed_end.saturating_sub(gba_rom::formats::dimps_stage::STAGE_TRIAD_SIZE), gba_rom::formats::dimps_stage::STAGE_TRIAD_SIZE, "Descriptor"),
            ];
            let entries: Vec<JsonValue> = sections
                .into_iter()
                .enumerate()
                .map(|(idx, (name, off, sz, kind))| {
                    json!({
                        "index": idx,
                        "name": name,
                        "offset": off,
                        "offset_hex": format!("0x{off:08X}"),
                        "size": sz,
                        "kind": kind,
                        "detail": format!("{sz} B"),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_DIMPS_STAGE_MAP,
                "kind": "archive",
                "summary": format!(
                    "Dimps Stage Map: {}x{} metatiles ({}x{} tiles/mt), {} metatiles, {} col tiles ({}-bit)",
                    l0.map_w, l0.map_h, l0.mt_w, l0.mt_h, stage.num_metatiles, stage.num_col_tiles, stage.layout_bpp
                ),
                "entry_count": entries.len(),
                "truncated": false,
                "has_visual_preview": stage.num_metatiles > 0,
                "metadata": {
                    "map_w": l0.map_w,
                    "map_h": l0.map_h,
                    "mt_w": l0.mt_w,
                    "mt_h": l0.mt_h,
                    "num_metatiles": stage.num_metatiles,
                    "num_col_tiles": stage.num_col_tiles,
                    "layout_bpp": stage.layout_bpp,
                    "pal_cnt": l0.pal_cnt,
                    "consumed_end": stage.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_DIMPS_BG => {
            let bg = gba_rom::formats::dimps_stage::parse_bg(slice)
                .map_err(|e| format!("parse studio.dimps-bg: {e}"))?;
            let to_off = |ptr: u32| ptr.saturating_sub(gba_rom::ROM_BUS_BASE) as usize;
            let entries = vec![
                json!({
                    "index": 0,
                    "name": "palette_rgb555",
                    "offset": to_off(bg.desc.pal_ptr),
                    "offset_hex": format!("0x{:08X}", to_off(bg.desc.pal_ptr)),
                    "size": bg.palette_rgb555.len(),
                    "kind": "Palette",
                    "detail": format!("{} colors", bg.desc.pal_cnt),
                }),
                json!({
                    "index": 1,
                    "name": "tiles",
                    "offset": to_off(bg.desc.tiles_ptr),
                    "offset_hex": format!("0x{:08X}", to_off(bg.desc.tiles_ptr)),
                    "size": bg.tiles.len(),
                    "kind": "Tiles",
                    "detail": format!("{} B", bg.tiles.len()),
                }),
                json!({
                    "index": 2,
                    "name": "tilemap",
                    "offset": to_off(bg.desc.map_ptr),
                    "offset_hex": format!("0x{:08X}", to_off(bg.desc.map_ptr)),
                    "size": bg.tilemap.len(),
                    "kind": "Tilemap",
                    "detail": format!("{}x{} ({}-bit)", bg.desc.w_tiles, bg.desc.h_tiles, bg.map_bpp),
                }),
                json!({
                    "index": 3,
                    "name": "bg_desc",
                    "offset": base + bg.consumed_end.saturating_sub(gba_rom::formats::dimps_stage::BG_DESC_SIZE),
                    "offset_hex": format!("0x{:08X}", base + bg.consumed_end.saturating_sub(gba_rom::formats::dimps_stage::BG_DESC_SIZE)),
                    "size": gba_rom::formats::dimps_stage::BG_DESC_SIZE,
                    "kind": "Descriptor",
                    "detail": "28 B trailing struct",
                }),
            ];
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_DIMPS_BG,
                "kind": "tileset",
                "summary": format!(
                    "Dimps BG: {}x{} tiles ({}x{}px), {} colors, {}-bit map ({} B)",
                    bg.desc.w_tiles,
                    bg.desc.h_tiles,
                    usize::from(bg.desc.w_tiles) * 8,
                    usize::from(bg.desc.h_tiles) * 8,
                    bg.desc.pal_cnt,
                    bg.map_bpp,
                    bg.consumed_end
                ),
                "entry_count": entries.len(),
                "truncated": false,
                "has_visual_preview": true,
                "metadata": {
                    "w_tiles": bg.desc.w_tiles,
                    "h_tiles": bg.desc.h_tiles,
                    "width_px": usize::from(bg.desc.w_tiles) * 8,
                    "height_px": usize::from(bg.desc.h_tiles) * 8,
                    "pal_cnt": bg.desc.pal_cnt,
                    "map_bpp": bg.map_bpp,
                    "tiles_sz": bg.desc.tiles_sz,
                    "consumed_end": bg.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_FULLFAT_SAMPLE_BANK => {
            let bank = gba_rom::formats::fullfat_audio::parse(slice)
                .map_err(|e| format!("parse audio.fullfat-sample-bank: {e}"))?;
            let total = bank.samples.len();
            let entries: Vec<JsonValue> = bank
                .samples
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, s)| {
                    let abs_off = base + s.rel_offset;
                    let codec_str = match s.codec {
                        gba_rom::formats::fullfat_audio::FullFatCodec::OkiAdpcmXorEc => {
                            "OKI-ADPCM-XOR-EC"
                        }
                        gba_rom::formats::fullfat_audio::FullFatCodec::SignedPcm8 => "PCM-S8",
                    };
                    json!({
                        "index": idx,
                        "name": format!("sample_{idx:03}"),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": s.payload_size,
                        "kind": codec_str,
                        "detail": format!("loop={}, rel +0x{:X}", s.loop_offset, s.rel_offset),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_FULLFAT_SAMPLE_BANK,
                "kind": "archive",
                "summary": format!(
                    "Full Fat Sample Bank: {total} samples ({} B)",
                    bank.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "sample_count": total,
                    "consumed_end": bank.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_JPEG_JFIF => {
            let jpg = gba_rom::formats::jpeg_jfif::parse(slice)
                .map_err(|e| format!("parse gfx.jpeg-jfif: {e}"))?;
            let variant_note = if jpg.is_de_ff1a_variant() {
                " [DE 0xFF1A -> 0xFFDA normalized]"
            } else {
                ""
            };
            let entries = vec![json!({
                "index": 0,
                "name": "jfif_image",
                "offset": base,
                "offset_hex": format!("0x{base:08X}"),
                "size": jpg.consumed_end,
                "kind": if jpg.is_de_ff1a_variant() { "JPEG (DE 0xFF1A)" } else { "JPEG (Standard)" },
                "detail": format!(
                    "{}x{}px, {} comp, SOS=0xFF{:02X} @ +0x{:X}",
                    jpg.width, jpg.height, jpg.components, jpg.sos_marker, jpg.sos_marker_offset
                ),
            })];
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_JPEG_JFIF,
                "kind": "image",
                "summary": format!(
                    "JFIF JPEG: {}x{}px, {} comp, SOS=0xFF{:02X}{} ({} B)",
                    jpg.width, jpg.height, jpg.components, jpg.sos_marker, variant_note, jpg.consumed_end
                ),
                "entry_count": 1,
                "truncated": false,
                "has_visual_preview": true,
                "metadata": {
                    "width": jpg.width,
                    "height": jpg.height,
                    "components": jpg.components,
                    "sos_marker": jpg.sos_marker,
                    "sos_marker_offset": jpg.sos_marker_offset,
                    "is_de_ff1a_variant": jpg.is_de_ff1a_variant(),
                    "byte_len": jpg.consumed_end,
                },
                "entries": entries,
            })
        }
        other => {
            return Err(format!(
                "unsupported studio/table inspection format '{other}'"
            ));
        }
    };

    serde_json::to_string(&payload).map_err(|e| format!("serialize studio inspection JSON: {e}"))
}

// -----------------------------------------------------------------------------
// Bundled Flagship `gba.data.schema` Catalog (25 Retail-Verified Packs)
// -----------------------------------------------------------------------------

struct BundledDataSchemaEntry {
    id: &'static str,
    game_code: &'static str,
    revision: u8,
    game_title: &'static str,
    table_name: &'static str,
    rom_offset: u32,
    stride: u32,
    rows: u32,
    fields: u32,
    filename: &'static str,
    json: &'static str,
}

const BUNDLED_DATA_SCHEMAS: &[BundledDataSchemaEntry] = &[
    BundledDataSchemaEntry {
        id: "gba.bpee.battle_moves",
        game_code: "BPEE",
        revision: 0,
        game_title: "Pokemon Emerald",
        table_name: "Battle Moves",
        rom_offset: 0x31C898,
        stride: 12,
        rows: 355,
        fields: 9,
        filename: "bpee_battle_moves.schema.json",
        json: include_str!("../../../schemas/data/bpee_battle_moves.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpee.species_info",
        game_code: "BPEE",
        revision: 0,
        game_title: "Pokemon Emerald",
        table_name: "Species Info",
        rom_offset: 0x3203CC,
        stride: 28,
        rows: 412,
        fields: 23,
        filename: "bpee_species_info.schema.json",
        json: include_str!("../../../schemas/data/bpee_species_info.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpee.items",
        game_code: "BPEE",
        revision: 0,
        game_title: "Pokemon Emerald",
        table_name: "Items",
        rom_offset: 0x5839A0,
        stride: 44,
        rows: 377,
        fields: 13,
        filename: "bpee_items.schema.json",
        json: include_str!("../../../schemas/data/bpee_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpre.battle_moves",
        game_code: "BPRE",
        revision: 1,
        game_title: "Pokemon FireRed",
        table_name: "Battle Moves",
        rom_offset: 0x250C74,
        stride: 12,
        rows: 355,
        fields: 9,
        filename: "bpre_battle_moves.schema.json",
        json: include_str!("../../../schemas/data/bpre_battle_moves.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpre.species_info",
        game_code: "BPRE",
        revision: 1,
        game_title: "Pokemon FireRed",
        table_name: "Species Info",
        rom_offset: 0x2547F4,
        stride: 28,
        rows: 412,
        fields: 23,
        filename: "bpre_species_info.schema.json",
        json: include_str!("../../../schemas/data/bpre_species_info.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpre.items",
        game_code: "BPRE",
        revision: 1,
        game_title: "Pokemon FireRed",
        table_name: "Items",
        rom_offset: 0x3DB098,
        stride: 44,
        rows: 375,
        fields: 13,
        filename: "bpre_items.schema.json",
        json: include_str!("../../../schemas/data/bpre_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.ae7e.items",
        game_code: "AE7E",
        revision: 0,
        game_title: "Fire Emblem",
        table_name: "Items",
        rom_offset: 0xBE222C,
        stride: 36,
        rows: 159,
        fields: 20,
        filename: "ae7e_items.schema.json",
        json: include_str!("../../../schemas/data/ae7e_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.ae7e.classes",
        game_code: "AE7E",
        revision: 0,
        game_title: "Fire Emblem",
        table_name: "Classes",
        rom_offset: 0xBE015C,
        stride: 84,
        rows: 100,
        fields: 40,
        filename: "ae7e_classes.schema.json",
        json: include_str!("../../../schemas/data/ae7e_classes.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.agse.items",
        game_code: "AGSE",
        revision: 0,
        game_title: "Golden Sun",
        table_name: "Items",
        rom_offset: 0x07B6A8,
        stride: 44,
        rows: 269,
        fields: 10,
        filename: "agse_items.schema.json",
        json: include_str!("../../../schemas/data/agse_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.agse.abilities",
        game_code: "AGSE",
        revision: 0,
        game_title: "Golden Sun",
        table_name: "Abilities",
        rom_offset: 0x07EE58,
        stride: 16,
        rows: 519,
        fields: 9,
        filename: "agse_abilities.schema.json",
        json: include_str!("../../../schemas/data/agse_abilities.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.afxe.items",
        game_code: "AFXE",
        revision: 0,
        game_title: "Final Fantasy Tactics Advance",
        table_name: "Items",
        rom_offset: 0x51D180,
        stride: 32,
        rows: 376,
        fields: 16,
        filename: "afxe_items.schema.json",
        json: include_str!("../../../schemas/data/afxe_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.afxe.abilities",
        game_code: "AFXE",
        revision: 0,
        game_title: "Final Fantasy Tactics Advance",
        table_name: "Abilities",
        rom_offset: 0x55187C,
        stride: 28,
        rows: 347,
        fields: 10,
        filename: "afxe_abilities.schema.json",
        json: include_str!("../../../schemas/data/afxe_abilities.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpge.battle_moves",
        game_code: "BPGE",
        revision: 1,
        game_title: "Pokemon LeafGreen",
        table_name: "Battle Moves",
        rom_offset: 0x250C50,
        stride: 12,
        rows: 355,
        fields: 9,
        filename: "bpge_battle_moves.schema.json",
        json: include_str!("../../../schemas/data/bpge_battle_moves.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpge.species_info",
        game_code: "BPGE",
        revision: 1,
        game_title: "Pokemon LeafGreen",
        table_name: "Species Info",
        rom_offset: 0x2547D0,
        stride: 28,
        rows: 412,
        fields: 23,
        filename: "bpge_species_info.schema.json",
        json: include_str!("../../../schemas/data/bpge_species_info.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bpge.items",
        game_code: "BPGE",
        revision: 1,
        game_title: "Pokemon LeafGreen",
        table_name: "Items",
        rom_offset: 0x3DAED4,
        stride: 44,
        rows: 375,
        fields: 13,
        filename: "bpge_items.schema.json",
        json: include_str!("../../../schemas/data/bpge_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.axve.battle_moves",
        game_code: "AXVE",
        revision: 2,
        game_title: "Pokemon Ruby",
        table_name: "Battle Moves",
        rom_offset: 0x1FB144,
        stride: 12,
        rows: 355,
        fields: 9,
        filename: "axve_battle_moves.schema.json",
        json: include_str!("../../../schemas/data/axve_battle_moves.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.axve.species_info",
        game_code: "AXVE",
        revision: 2,
        game_title: "Pokemon Ruby",
        table_name: "Species Info",
        rom_offset: 0x1FEC30,
        stride: 28,
        rows: 412,
        fields: 23,
        filename: "axve_species_info.schema.json",
        json: include_str!("../../../schemas/data/axve_species_info.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.axve.items",
        game_code: "AXVE",
        revision: 2,
        game_title: "Pokemon Ruby",
        table_name: "Items",
        rom_offset: 0x3C5580,
        stride: 44,
        rows: 349,
        fields: 13,
        filename: "axve_items.schema.json",
        json: include_str!("../../../schemas/data/axve_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.axpe.battle_moves",
        game_code: "AXPE",
        revision: 2,
        game_title: "Pokemon Sapphire",
        table_name: "Battle Moves",
        rom_offset: 0x1FB0D4,
        stride: 12,
        rows: 355,
        fields: 9,
        filename: "axpe_battle_moves.schema.json",
        json: include_str!("../../../schemas/data/axpe_battle_moves.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.axpe.species_info",
        game_code: "AXPE",
        revision: 2,
        game_title: "Pokemon Sapphire",
        table_name: "Species Info",
        rom_offset: 0x1FEBC0,
        stride: 28,
        rows: 412,
        fields: 23,
        filename: "axpe_species_info.schema.json",
        json: include_str!("../../../schemas/data/axpe_species_info.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.axpe.items",
        game_code: "AXPE",
        revision: 2,
        game_title: "Pokemon Sapphire",
        table_name: "Items",
        rom_offset: 0x3C55DC,
        stride: 44,
        rows: 349,
        fields: 13,
        filename: "axpe_items.schema.json",
        json: include_str!("../../../schemas/data/axpe_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.be8e.items",
        game_code: "BE8E",
        revision: 0,
        game_title: "Fire Emblem: The Sacred Stones",
        table_name: "Items",
        rom_offset: 0x809B10,
        stride: 36,
        rows: 206,
        fields: 20,
        filename: "be8e_items.schema.json",
        json: include_str!("../../../schemas/data/be8e_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.be8e.classes",
        game_code: "BE8E",
        revision: 0,
        game_title: "Fire Emblem: The Sacred Stones",
        table_name: "Classes",
        rom_offset: 0x807110,
        stride: 84,
        rows: 128,
        fields: 40,
        filename: "be8e_classes.schema.json",
        json: include_str!("../../../schemas/data/be8e_classes.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.agfe.items",
        game_code: "AGFE",
        revision: 0,
        game_title: "Golden Sun: The Lost Age",
        table_name: "Items",
        rom_offset: 0x0B2364,
        stride: 44,
        rows: 461,
        fields: 10,
        filename: "agfe_items.schema.json",
        json: include_str!("../../../schemas/data/agfe_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.agfe.abilities",
        game_code: "AGFE",
        revision: 0,
        game_title: "Golden Sun: The Lost Age",
        table_name: "Abilities",
        rom_offset: 0x0B7C14,
        stride: 12,
        rows: 734,
        fields: 9,
        filename: "agfe_abilities.schema.json",
        json: include_str!("../../../schemas/data/agfe_abilities.schema.json"),
    },
];

/// Pure-Rust core implementation of [`list_bundled_data_schemas`].
pub fn list_bundled_data_schemas_impl() -> String {
    let items: Vec<JsonValue> = BUNDLED_DATA_SCHEMAS
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "game_code": s.game_code,
                "revision": s.revision,
                "game_title": s.game_title,
                "table_name": s.table_name,
                "rom_offset": s.rom_offset,
                "rom_offset_hex": format!("0x{:06X}", s.rom_offset),
                "stride": s.stride,
                "rows": s.rows,
                "fields": s.fields,
                "filename": s.filename,
                "byte_len": s.json.len(),
            })
        })
        .collect();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

/// Pure-Rust core implementation of [`get_bundled_data_schema`].
pub fn get_bundled_data_schema_impl(id: &str) -> Result<String, String> {
    let needle = id.trim();
    BUNDLED_DATA_SCHEMAS
        .iter()
        .find(|s| s.id.eq_ignore_ascii_case(needle) || s.filename.eq_ignore_ascii_case(needle))
        .map(|s| s.json.to_owned())
        .ok_or_else(|| format!("unknown bundled data schema {id:?}"))
}

// -----------------------------------------------------------------------------
// WebAssembly (`#[wasm_bindgen]`) Exports
// -----------------------------------------------------------------------------

/// Return the `gbakit-wasm` crate version string.
#[wasm_bindgen]
pub fn gbakit_version() -> String {
    gbakit_version_impl()
}

/// Inspect a GBA ROM image: header, size, checksum, audio engines, peripherals,
/// Classic NES protection status, SDK save tags, and trailing free space.
#[wasm_bindgen]
pub fn inspect_rom(rom: &[u8]) -> Result<String, JsValue> {
    inspect_rom_impl(rom).map_err(|e| JsValue::from_str(&e))
}

/// Generate a full enriched `formatkit.asset-map.v1` JSON document for `rom`
/// including `relations.palette` pairings and inferred tile-grid `width` values.
#[wasm_bindgen]
pub fn generate_asset_map(rom: &[u8]) -> Result<String, JsValue> {
    generate_asset_map_impl(rom).map_err(|e| JsValue::from_str(&e))
}

/// Decode raw or compressed 4bpp/8bpp tiles with an optional BGR555 palette,
/// 32-byte sub-palette bank slicer, and live tiles-per-row override.
/// Returns a JS object `{ width, height, rgba: Uint8Array }`.
#[wasm_bindgen]
pub fn preview_asset_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
    palette_bytes: &[u8],
    sub_palette: u32,
    tiles_per_row: u32,
) -> Result<JsValue, JsValue> {
    let out = preview_asset_rgba_impl(
        rom,
        offset,
        length,
        format,
        palette_bytes,
        sub_palette,
        tiles_per_row,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "width", &JsValue::from(out.width))?;
    set_js_prop(&obj, "height", &JsValue::from(out.height))?;
    set_js_prop(&obj, "rgba", &Uint8Array::from(out.rgba.as_slice()).into())?;
    Ok(obj.into())
}

/// Decode a raw or compressed GBA BGR555 palette and render a swatch sheet.
/// Returns a JS object `{ count, sub_palettes, width, height, rgba: Uint8Array }`.
#[wasm_bindgen]
pub fn preview_palette_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<JsValue, JsValue> {
    let out = preview_palette_rgba_impl(rom, offset, length, format)
        .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "count", &JsValue::from(out.count))?;
    set_js_prop(&obj, "sub_palettes", &JsValue::from(out.sub_palettes))?;
    set_js_prop(&obj, "width", &JsValue::from(out.width))?;
    set_js_prop(&obj, "height", &JsValue::from(out.height))?;
    set_js_prop(&obj, "rgba", &Uint8Array::from(out.rgba.as_slice()).into())?;
    Ok(obj.into())
}

/// Extract raw or decompressed asset bytes from `rom` at `offset..offset+length`.
#[wasm_bindgen]
pub fn extract_asset_bytes(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<Vec<u8>, JsValue> {
    extract_asset_bytes_impl(rom, offset, length, format).map_err(|e| JsValue::from_str(&e))
}

/// Surgically replace an asset extent in `rom` in-place or via free-space
/// relocation + 4-byte-aligned ROM pointer patching.
/// Returns `{ rom: Uint8Array, relocated: bool, new_offset: u32, patched_pointers: u32 }`.
#[wasm_bindgen]
pub fn replace_asset_bytes(
    rom: &[u8],
    offset: u32,
    capacity: u32,
    new_bytes: &[u8],
    allow_relocate: bool,
) -> Result<JsValue, JsValue> {
    let out = replace_asset_bytes_impl(rom, offset, capacity, new_bytes, allow_relocate)
        .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "rom", &Uint8Array::from(out.rom.as_slice()).into())?;
    set_js_prop(&obj, "relocated", &JsValue::from(out.relocated))?;
    set_js_prop(&obj, "new_offset", &JsValue::from(out.new_offset))?;
    set_js_prop(
        &obj,
        "patched_pointers",
        &JsValue::from(out.patched_pointers),
    )?;
    Ok(obj.into())
}

/// Return a compact JSON array of all embedded GBA save definitions.
#[wasm_bindgen]
pub fn list_save_definitions() -> String {
    list_save_definitions_impl()
}

/// Verify and decode a GBA save image against an embedded save definition.
#[wasm_bindgen]
pub fn inspect_save(sav: &[u8], game_code: &str) -> Result<String, JsValue> {
    inspect_save_impl(sav, game_code).map_err(|e| JsValue::from_str(&e))
}

/// Patch fields in a GBA save image via `formatkit-schema` with `CopyGroup`
/// mirror synchronization and checksum re-signing.
#[wasm_bindgen]
pub fn patch_save(sav: &[u8], game_code: &str, edits_json: &str) -> Result<Vec<u8>, JsValue> {
    patch_save_impl(sav, game_code, edits_json).map_err(|e| JsValue::from_str(&e))
}

/// Recompute and repair all checksums in a GBA save image.
#[wasm_bindgen]
pub fn fix_save_checksums(sav: &[u8], game_code: &str) -> Result<Vec<u8>, JsValue> {
    fix_save_checksums_impl(sav, game_code).map_err(|e| JsValue::from_str(&e))
}

/// Export an embedded GBA save definition as a `formatkit.schema/1` JSON document.
#[wasm_bindgen]
pub fn export_save_schema(game_code: &str) -> Result<String, JsValue> {
    export_save_schema_impl(game_code).map_err(|e| JsValue::from_str(&e))
}

/// Expand a GBA ROM to `target_size` bytes (or next power of two if `target_size == 0`)
/// filled with `fill_byte`. Returns `{ rom: Uint8Array, report_json: String }`.
#[wasm_bindgen]
pub fn expand_rom_bytes(
    rom: &[u8],
    target_size: u32,
    fill_byte: u8,
    exact: bool,
) -> Result<JsValue, JsValue> {
    let out = expand_rom_bytes_impl(rom, target_size, fill_byte, exact)
        .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "rom", &Uint8Array::from(out.rom.as_slice()).into())?;
    set_js_prop(&obj, "report_json", &JsValue::from_str(&out.report_json))?;
    Ok(obj.into())
}

/// Unlock anti-piracy checks in a Classic NES / Famicom Mini (`F***`) ROM,
/// returning either the patched ROM or an IPS patch as `{ bytes: Uint8Array, report_json: String }`.
#[wasm_bindgen]
pub fn classic_nes_unlock(
    rom: &[u8],
    mirror_only: bool,
    as_ips: bool,
) -> Result<JsValue, JsValue> {
    let out = classic_nes_unlock_impl(rom, mirror_only, as_ips)
        .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "bytes", &Uint8Array::from(out.bytes.as_slice()).into())?;
    set_js_prop(&obj, "report_json", &JsValue::from_str(&out.report_json))?;
    Ok(obj.into())
}

/// Create an `"ips"`, `"bps"`, or `"ups"` binary patch transforming `orig` into `modified`.
#[wasm_bindgen]
pub fn create_patch(orig: &[u8], modified: &[u8], format: &str) -> Result<Vec<u8>, JsValue> {
    create_patch_impl(orig, modified, format).map_err(|e| JsValue::from_str(&e))
}

/// Apply an IPS, BPS, or UPS patch to `orig` with automatic format detection.
#[wasm_bindgen]
pub fn apply_patch(orig: &[u8], patch: &[u8]) -> Result<Vec<u8>, JsValue> {
    apply_patch_impl(orig, patch).map_err(|e| JsValue::from_str(&e))
}

/// Scan a GBA ROM for Wait State 0 pointer tables and/or fixed-stride record tables.
#[wasm_bindgen]
pub fn scan_tables(
    rom: &[u8],
    kind: &str,
    min_entries: u32,
    limit: u32,
) -> Result<String, JsValue> {
    scan_tables_impl(rom, kind, min_entries, limit).map_err(|e| JsValue::from_str(&e))
}

/// Export a `formatkit.schema/1` JSON schema for a ROM pointer or record table.
#[wasm_bindgen]
pub fn export_table_schema(
    rom: &[u8],
    offset: u32,
    count: u32,
    stride: u32,
    kind: &str,
) -> Result<String, JsValue> {
    export_table_schema_impl(rom, offset, count, stride, kind).map_err(|e| JsValue::from_str(&e))
}

/// Decode binary data using a `formatkit.schema/1` JSON schema into RFC-4180 CSV text.
#[wasm_bindgen]
pub fn schema_decode_csv(data: &[u8], schema_json: &str) -> Result<String, JsValue> {
    schema_decode_csv_impl(data, schema_json).map_err(|e| JsValue::from_str(&e))
}

/// Patch binary data from RFC-4180 CSV edits using a `formatkit.schema/1` JSON schema.
#[wasm_bindgen]
pub fn schema_patch_csv(
    data: &[u8],
    schema_json: &str,
    csv_text: &str,
) -> Result<Vec<u8>, JsValue> {
    schema_patch_csv_impl(data, schema_json, csv_text).map_err(|e| JsValue::from_str(&e))
}

/// Decode a `gba.data.schema` ROM slice at `offset..offset+length` into structured JSON
/// `{ schema_id, claimed_bytes, value }`.
#[wasm_bindgen]
pub fn preview_schema_asset(
    rom: &[u8],
    offset: u32,
    length: u32,
    schema_json: &str,
) -> Result<String, JsValue> {
    preview_schema_asset_impl(rom, offset, length, schema_json).map_err(|e| JsValue::from_str(&e))
}

/// Patch a `gba.data.schema` ROM slice at `offset..offset+length` via an explicit edit list
/// or full/partial decoded JSON tree, returning the patched ROM bytes with exact byte conservation.
#[wasm_bindgen]
pub fn replace_schema_asset(
    rom: &[u8],
    offset: u32,
    length: u32,
    schema_json: &str,
    edits_json: &str,
) -> Result<Vec<u8>, JsValue> {
    replace_schema_asset_impl(rom, offset, length, schema_json, edits_json)
        .map_err(|e| JsValue::from_str(&e))
}

/// Composite a GBA screenblock tilemap with a 4bpp/8bpp tileset and BGR555 palette into
/// `{ width, height, rgba: Uint8Array }`, honoring H-flip, V-flip, and 4bpp palette bank bits.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn render_tilemap_composite(
    rom: &[u8],
    tilemap_offset: u32,
    tilemap_length: u32,
    tilemap_format: &str,
    tiles_offset: u32,
    tiles_length: u32,
    tiles_format: &str,
    palette_bytes: &[u8],
    sub_palette: u32,
    map_width_tiles: u32,
    is_8bpp: bool,
) -> Result<JsValue, JsValue> {
    let out = render_tilemap_composite_impl(
        rom,
        tilemap_offset,
        tilemap_length,
        tilemap_format,
        tiles_offset,
        tiles_length,
        tiles_format,
        palette_bytes,
        sub_palette,
        map_width_tiles,
        is_8bpp,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "width", &JsValue::from(out.width))?;
    set_js_prop(&obj, "height", &JsValue::from(out.height))?;
    set_js_prop(&obj, "rgba", &Uint8Array::from(out.rgba.as_slice()).into())?;
    Ok(obj.into())
}

/// Detect GBA audio engines and enumerate playable sound tracks / samples as JSON:
/// `{ engines: [...], tracks: [{ index, name, engine, channels, offset }] }`.
#[wasm_bindgen]
pub fn discover_sound_tracks(rom: &[u8]) -> Result<String, JsValue> {
    discover_sound_tracks_impl(rom).map_err(|e| JsValue::from_str(&e))
}

/// Render a discovered GBA sound track to a 16-bit mono RIFF/PCM WAV buffer,
/// clamping duration to `1.0..=15.0` seconds and silencing channels set in `mute_mask`.
#[wasm_bindgen]
pub fn render_sound_track_wav(
    rom: &[u8],
    track_index: u32,
    max_seconds: f32,
    mute_mask: u32,
) -> Result<Vec<u8>, JsValue> {
    render_sound_track_wav_impl(rom, track_index, max_seconds, mute_mask)
        .map_err(|e| JsValue::from_str(&e))
}

/// Surgically replace an asset extent in `rom` AND generate an `"ips"`, `"bps"`, or `"ups"`
/// binary diff in a single call, returning
/// `{ rom: Uint8Array, patch: Uint8Array, relocated: bool, new_offset: u32, patched_pointers: u32 }`.
#[wasm_bindgen]
pub fn replace_asset_and_diff(
    rom: &[u8],
    offset: u32,
    capacity: u32,
    new_bytes: &[u8],
    allow_relocate: bool,
    patch_format: &str,
) -> Result<JsValue, JsValue> {
    let out = replace_asset_and_diff_impl(
        rom,
        offset,
        capacity,
        new_bytes,
        allow_relocate,
        patch_format,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "rom", &Uint8Array::from(out.rom.as_slice()).into())?;
    set_js_prop(&obj, "patch", &Uint8Array::from(out.patch.as_slice()).into())?;
    set_js_prop(&obj, "relocated", &JsValue::from(out.relocated))?;
    set_js_prop(&obj, "new_offset", &JsValue::from(out.new_offset))?;
    set_js_prop(
        &obj,
        "patched_pointers",
        &JsValue::from(out.patched_pointers),
    )?;
    Ok(obj.into())
}

/// Return the number of registered formats from `capabilities.json`.
#[wasm_bindgen]
pub fn registered_format_count() -> u32 {
    registered_format_count_impl()
}

/// Decode a mapped audio asset into a playable 16-bit mono RIFF/PCM WAV buffer, returning
/// `{ wav: Uint8Array, sample_rate: u32, channels: u32, sample_count: u32, duration_ms: u32, encoding: string }`.
#[wasm_bindgen]
pub fn preview_audio_asset_wav(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
    sample_rate_override: u32,
) -> Result<JsValue, JsValue> {
    let out = preview_audio_asset_wav_impl(rom, offset, length, format, sample_rate_override)
        .map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "wav", &Uint8Array::from(out.wav.as_slice()).into())?;
    set_js_prop(&obj, "sample_rate", &JsValue::from(out.sample_rate))?;
    set_js_prop(&obj, "channels", &JsValue::from(out.channels))?;
    set_js_prop(&obj, "sample_count", &JsValue::from(out.sample_count))?;
    set_js_prop(&obj, "duration_ms", &JsValue::from(out.duration_ms))?;
    set_js_prop(&obj, "encoding", &JsValue::from_str(&out.encoding))?;
    Ok(obj.into())
}

/// Inspect a Wave-8/9/10/11 studio archive, pointer table, text table, or embedded image entry
/// and return structured JSON describing its sub-entries, metadata, or decoded strings.
#[wasm_bindgen]
pub fn inspect_studio_asset(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<String, JsValue> {
    inspect_studio_asset_impl(rom, offset, length, format).map_err(|e| JsValue::from_str(&e))
}

/// Parse an embedded `gfx.jpeg-jfif` image at `offset..offset+length` and return standard
/// JFIF JPEG bytes (normalizing Digital Eclipse's `0xFF1A` SOS marker to `0xFFDA` when present).
#[wasm_bindgen]
pub fn normalize_jpeg_jfif(rom: &[u8], offset: u32, length: u32) -> Result<Vec<u8>, JsValue> {
    normalize_jpeg_jfif_impl(rom, offset, length).map_err(|e| JsValue::from_str(&e))
}

/// Return a compact JSON array listing all 25 bundled retail-verified flagship `gba.data.schema` packs.
#[wasm_bindgen]
pub fn list_bundled_data_schemas() -> String {
    list_bundled_data_schemas_impl()
}

/// Return the full `formatkit.schema/1` JSON text for a bundled flagship schema by `id` or `filename`.
#[wasm_bindgen]
pub fn get_bundled_data_schema(id: &str) -> Result<String, JsValue> {
    get_bundled_data_schema_impl(id).map_err(|e| JsValue::from_str(&e))
}

// -----------------------------------------------------------------------------
// Native Unit Tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::{encode_lz77, encode_yaz0_raw};
    use gba_gfx::{encode_tile_4bpp, rgb8_to_bgr555};
    use gba_rom::{compute_header_complement, AGB_LOGO_OFFSET, AGB_NINTENDO_LOGO, FIXED_VALUE};

    fn synthetic_gba_rom(size: usize) -> Vec<u8> {
        let mut rom = vec![0xFFu8; size.max(0x1000)];
        // Entry branch to 0xC0
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[AGB_LOGO_OFFSET..AGB_LOGO_OFFSET + AGB_NINTENDO_LOGO.len()]
            .copy_from_slice(&AGB_NINTENDO_LOGO);
        rom[0xA0..0xAC].copy_from_slice(b"GBAKIT TEST ");
        rom[0xAC..0xB0].copy_from_slice(b"BTSE");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = FIXED_VALUE;
        rom[0xBC] = 1;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
        rom[0x100..0x10B].copy_from_slice(b"SRAM_V113\0\0");
        rom
    }

    #[test]
    fn version_and_inspect_rom_work() {
        assert!(!gbakit_version_impl().is_empty());
        let rom = synthetic_gba_rom(0x4000);
        let json_str = inspect_rom_impl(&rom).expect("inspect_rom");
        let v: JsonValue = serde_json::from_str(&json_str).expect("valid json");
        assert_eq!(v["size"], 0x4000);
        assert_eq!(v["header"]["title"], "GBAKIT TEST");
        assert_eq!(v["header"]["game_code"], "BTSE");
        assert_eq!(v["checksum_ok"], true);
        assert_eq!(v["header"]["has_nintendo_logo"], true);
        assert_eq!(v["sdk_save_tags"][0]["tag"], "SRAM_V");
        assert_eq!(v["free_space"]["has_trailing_padding"], true);
        assert_eq!(v["classic_nes"]["is_classic_nes_code"], false);
    }

    #[test]
    fn generate_asset_map_accounts_full_rom() {
        let rom = synthetic_gba_rom(0x2000);
        let map_json = generate_asset_map_impl(&rom).expect("generate_asset_map");
        let v: JsonValue = serde_json::from_str(&map_json).expect("valid map json");
        assert_eq!(v["schema"], "formatkit.asset-map.v1");
        assert_eq!(v["kit"], "gbakit");
        let entries = v["entries"].as_array().expect("entries array");
        assert!(!entries.is_empty());
        let total: u64 = entries.iter().filter_map(|e| e["size"].as_u64()).sum();
        assert_eq!(total, rom.len() as u64);
    }

    #[test]
    fn preview_tiles_palette_and_extract_roundtrip() {
        let mut rom = synthetic_gba_rom(0x2000);

        // Two 4bpp tiles (64 bytes): tile 0 has index 1, tile 1 has index 2
        let tile0 = encode_tile_4bpp(&[1u8; 64]).unwrap();
        let tile1 = encode_tile_4bpp(&[2u8; 64]).unwrap();
        let mut raw_tiles = Vec::new();
        raw_tiles.extend_from_slice(&tile0);
        raw_tiles.extend_from_slice(&tile1);

        // Store raw tiles at 0x400 and LZ77-compressed tiles at 0x500
        rom[0x400..0x400 + raw_tiles.len()].copy_from_slice(&raw_tiles);
        let comp_tiles = encode_lz77(&raw_tiles).unwrap();
        rom[0x500..0x500 + comp_tiles.len()].copy_from_slice(&comp_tiles);

        // 32-color (2 sub-palettes) BGR555 palette at 0x600
        // Bank 0: idx 1 = red, idx 2 = green
        // Bank 1: idx 1 = blue, idx 2 = white
        let mut pal_bytes = vec![0u8; 64];
        let set_c = |buf: &mut [u8], idx: usize, r: u8, g: u8, b: u8| {
            let c = rgb8_to_bgr555(r, g, b).to_le_bytes();
            buf[idx * 2..idx * 2 + 2].copy_from_slice(&c);
        };
        set_c(&mut pal_bytes, 1, 255, 0, 0);
        set_c(&mut pal_bytes, 2, 0, 255, 0);
        set_c(&mut pal_bytes, 17, 0, 0, 255);
        set_c(&mut pal_bytes, 18, 255, 255, 255);
        rom[0x600..0x640].copy_from_slice(&pal_bytes);

        // Extract raw and compressed bytes
        let ext_raw = extract_asset_bytes_impl(&rom, 0x400, 64, "raw-4bpp").unwrap();
        assert_eq!(ext_raw, raw_tiles);
        let ext_lz =
            extract_asset_bytes_impl(&rom, 0x500, comp_tiles.len() as u32, "compress.bios-lz77")
                .unwrap();
        assert_eq!(ext_lz, raw_tiles);

        // Preview with sub_palette = 0 and tiles_per_row = 2 -> 16x8
        let img0 = preview_asset_rgba_impl(
            &rom,
            0x500,
            comp_tiles.len() as u32,
            "compress.bios-lz77",
            &pal_bytes,
            0,
            2,
        )
        .unwrap();
        assert_eq!(img0.width, 16);
        assert_eq!(img0.height, 8);
        assert_eq!(&img0.rgba[0..4], &[255, 0, 0, 255]); // tile 0 (red)
        assert_eq!(&img0.rgba[8 * 4..8 * 4 + 4], &[0, 255, 0, 255]); // tile 1 (green)

        // Preview with sub_palette = 1 and tiles_per_row = 1 -> 8x16
        let img1 =
            preview_asset_rgba_impl(&rom, 0x400, 64, "raw-4bpp", &pal_bytes, 1, 1).unwrap();
        assert_eq!(img1.width, 8);
        assert_eq!(img1.height, 16);
        assert_eq!(&img1.rgba[0..4], &[0, 0, 255, 255]); // tile 0 (blue)
        assert_eq!(
            &img1.rgba[(8 * 8) * 4..(8 * 8) * 4 + 4],
            &[255, 255, 255, 255]
        ); // tile 1 (white)

        // Palette preview
        let pal_prev = preview_palette_rgba_impl(&rom, 0x600, 64, "gfx.gba-palette").unwrap();
        assert_eq!(pal_prev.count, 32);
        assert_eq!(pal_prev.sub_palettes, 2);
        assert_eq!(pal_prev.width, 256);
        assert_eq!(pal_prev.height, 256);
    }

    #[test]
    fn replace_asset_bytes_in_place_and_relocate() {
        let mut rom = synthetic_gba_rom(0x2000);
        // Put pointer to 0x300 at 0x200
        rom[0x200..0x204].copy_from_slice(&0x0800_0300u32.to_le_bytes());
        rom[0x300..0x310].fill(0xAA);

        // In-place replacement
        let res1 = replace_asset_bytes_impl(&rom, 0x300, 16, &[0x42; 8], false).unwrap();
        assert!(!res1.relocated);
        assert_eq!(res1.new_offset, 0x300);
        assert_eq!(res1.patched_pointers, 0);
        assert_eq!(&res1.rom[0x300..0x308], &[0x42; 8]);

        // Overflowing replacement with relocation enabled
        let res2 = replace_asset_bytes_impl(&rom, 0x300, 16, &[0x55; 32], true).unwrap();
        assert!(res2.relocated);
        assert_ne!(res2.new_offset, 0x300);
        assert_eq!(res2.patched_pointers, 1);
        let new_ptr = u32::from_le_bytes(res2.rom[0x200..0x204].try_into().unwrap());
        assert_eq!(new_ptr, 0x0800_0000 + res2.new_offset);
        assert_eq!(
            &res2.rom[res2.new_offset as usize..res2.new_offset as usize + 32],
            &[0x55; 32]
        );
    }

    #[test]
    fn save_definitions_inspect_fix_patch_and_schema_csv() {
        let defs_json = list_save_definitions_impl();
        let defs: Vec<JsonValue> = serde_json::from_str(&defs_json).expect("valid defs json");
        assert_eq!(defs.len(), 1451);

        // Build a synthetic valid save for AHRE (set counter_u16_at_0e = 1 to satisfy 1..=256 bound)
        let def = gba_saves::find("AHRE").unwrap().expect("AHRE def");
        let mut sav = vec![0x00u8; def.size_bytes];
        sav[0x0e] = 1;
        for sig in &def.magic_signatures {
            sav[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
        }
        def.encode_from_logical(&mut sav);
        let fixed = fix_save_checksums_impl(&sav, "AHRE").expect("fix_save_checksums");

        let inspected_str = inspect_save_impl(&fixed, "AHRE").expect("inspect_save");
        let inspected: JsonValue = serde_json::from_str(&inspected_str).unwrap();
        assert_eq!(inspected["game_code"], "AHRE");
        assert_eq!(inspected["valid"], true);

        // Export schema + decode CSV + patch CSV roundtrip
        let schema_json = export_save_schema_impl("AHRE").expect("export_save_schema");
        let csv = schema_decode_csv_impl(&fixed, &schema_json).expect("schema_decode_csv");
        assert!(csv.starts_with("path,value\n"));
        let repatched = schema_patch_csv_impl(&fixed, &schema_json, &csv)
            .expect("schema_patch_csv roundtrip");
        assert_eq!(repatched.len(), fixed.len());
        let re_inspected: JsonValue =
            serde_json::from_str(&inspect_save_impl(&repatched, "AHRE").unwrap()).unwrap();
        assert_eq!(re_inspected["valid"], true);

        // Test patch_save_impl with both object-form and array-form edits (including CopyGroup if present)
        let defs_all = gba_saves::all().unwrap();
        let (target_def, field_name) = defs_all
            .iter()
            .find_map(|d| {
                d.copy_groups.iter().find_map(|g| {
                    let fname = g.fields.first()?;
                    let f = d.fields.iter().find(|f| &f.name == fname)?;
                    if matches!(f.field_type, gba_save::FieldType::U8 | gba_save::FieldType::U16Le)
                        && f.condition.is_none()
                        && f.constraint.is_none()
                    {
                        Some((d, fname.clone()))
                    } else {
                        None
                    }
                })
            })
            .or_else(|| {
                defs_all.iter().find_map(|d| {
                    d.fields.iter().find_map(|f| {
                        if matches!(f.field_type, gba_save::FieldType::U8 | gba_save::FieldType::U16Le)
                            && f.condition.is_none()
                            && f.constraint.is_none()
                        {
                            Some((d, f.name.clone()))
                        } else {
                            None
                        }
                    })
                })
            })
            .expect("at least one scalar save field in registry");

        let mut s = vec![0x00u8; target_def.size_bytes];
        for sig in &target_def.magic_signatures {
            s[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
        }
        target_def.encode_from_logical(&mut s);
        let s = fix_save_checksums_impl(&s, &target_def.game_code).unwrap();

        // Object form
        let edits_obj = json!({ field_name.clone(): 7 }).to_string();
        let patched =
            patch_save_impl(&s, &target_def.game_code, &edits_obj).expect("patch_save object");
        let post: JsonValue = serde_json::from_str(
            &inspect_save_impl(&patched, &target_def.game_code).unwrap(),
        )
        .unwrap();
        assert_eq!(post["valid"], true);

        // Array form
        let edits_arr = json!([{ "path": field_name, "value": 9 }]).to_string();
        let patched2 =
            patch_save_impl(&patched, &target_def.game_code, &edits_arr).expect("patch_save array");
        let post2: JsonValue = serde_json::from_str(
            &inspect_save_impl(&patched2, &target_def.game_code).unwrap(),
        )
        .unwrap();
        assert_eq!(post2["valid"], true);
    }

    #[test]
    fn expand_rom_and_patch_formats_roundtrip() {
        let rom = synthetic_gba_rom(0x4000);
        let exp = expand_rom_bytes_impl(&rom, 0x8000, 0xFF, true).expect("expand_rom");
        assert_eq!(exp.rom.len(), 0x8000);
        let rep: JsonValue = serde_json::from_str(&exp.report_json).unwrap();
        assert_eq!(rep["original_size"], 0x4000);
        assert_eq!(rep["expanded_size"], 0x8000);

        let mut modified = rom.clone();
        modified[0x200] ^= 0x5A;
        modified[0x201] = 0x99;

        for fmt in ["ips", "bps", "ups"] {
            let patch = create_patch_impl(&rom, &modified, fmt).expect("create_patch");
            let applied = apply_patch_impl(&rom, &patch).expect("apply_patch");
            assert_eq!(applied, modified, "roundtrip failed for {fmt}");
        }
    }

    #[test]
    fn classic_nes_unlock_rom_and_ips() {
        // Minimal synthetic Classic NES ROM with Stage 1 LZ77 + Stage 2 Yaz0
        let mut rom = vec![0xFFu8; 0x10000];
        rom[0..4].copy_from_slice(&0xEA00_0031u32.to_le_bytes());
        rom[0x04] = 0x24;
        rom[0xA0..0xAC].copy_from_slice(b"CLASSIC NES ");
        rom[0xAC..0xB0].copy_from_slice(b"FP7E");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
        rom[0xCC..0xD0].copy_from_slice(&0xE28F_503Cu32.to_le_bytes());
        rom[0xF4..0xF8].copy_from_slice(&0xE8BD_8001u32.to_le_bytes());

        let s2 = vec![0u8; 0x400];
        let s2_comp = encode_yaz0_raw(&s2);
        let mut s1 = vec![0u8; 276];
        s1[0x4C..0x50].copy_from_slice(&0x0600_0000u32.to_le_bytes());
        s1[0x50..0x54].copy_from_slice(&(0x0600_0000u32 + s2.len() as u32).to_le_bytes());
        let s1_comp = encode_lz77(&s1).unwrap();
        rom[0x200..0x200 + s1_comp.len()].copy_from_slice(&s1_comp);
        rom[0x400..0x400 + s2_comp.len()].copy_from_slice(&s2_comp);
        rom[0x110..0x114].copy_from_slice(&0x0800_0200u32.to_le_bytes());
        rom[0x11C..0x120].copy_from_slice(&0x0800_0400u32.to_le_bytes());

        let out_rom = classic_nes_unlock_impl(&rom, false, false).expect("unlock rom");
        assert_eq!(out_rom.bytes, rom);
        let rep: JsonValue = serde_json::from_str(&out_rom.report_json).unwrap();
        assert_eq!(rep["game_code"], "FP7E");
        assert_eq!(rep["protected"], false);

        let out_ips = classic_nes_unlock_impl(&rom, true, true).expect("unlock ips");
        let applied = apply_patch_impl(&rom, &out_ips.bytes).expect("apply unlock ips");
        assert_eq!(applied, rom);
    }

    #[test]
    fn scan_tables_and_export_schema_csv() {
        let mut rom = synthetic_gba_rom(0x4000);
        // Write a 12-entry pointer table at 0x400
        for i in 0u32..12 {
            let off = 0x400 + (i as usize) * 4;
            let target = 0x0800_1000u32 + i * 0x40;
            rom[off..off + 4].copy_from_slice(&target.to_le_bytes());
        }
        let scan_json = scan_tables_impl(&rom, "pointer", 8, 10).expect("scan_tables");
        let scan: JsonValue = serde_json::from_str(&scan_json).unwrap();
        assert!(scan["total_pointer_tables"].as_u64().unwrap() >= 1);

        let ptr_schema = export_table_schema_impl(&rom, 0x400, 12, 0, "pointer")
            .expect("export pointer schema");
        let csv = schema_decode_csv_impl(&rom, &ptr_schema).expect("decode pointer table csv");
        assert!(!csv.is_empty());

        // Write a 4-row x 4-byte record table at 0x800
        for row in 0u8..4 {
            let off = 0x800 + (row as usize) * 4;
            rom[off..off + 4].copy_from_slice(&[row + 1, 10, 20, 0]);
        }
        let rec_schema = export_table_schema_impl(&rom, 0x800, 4, 4, "record")
            .expect("export record schema");
        let rec_csv = schema_decode_csv_impl(&rom, &rec_schema).expect("decode record csv");
        assert!(rec_csv.lines().count() >= 5);
        let patched_rom =
            schema_patch_csv_impl(&rom, &rec_schema, &rec_csv).expect("patch record csv");
        assert_eq!(patched_rom, rom);
    }

    #[test]
    fn preview_and_replace_schema_asset_conserves_untouched_bytes() {
        let mut rom = synthetic_gba_rom(0x4000);
        let off = 0x0600usize;
        // 3 records x 6 bytes: id(u8), pad(unclaimed 0xAA/0xBB/0xCC), atk(u16), cost(u16)
        let raw_table: [u8; 18] = [
            1, 0xAA, 10, 0, 100, 0,
            2, 0xBB, 25, 0, 250, 0,
            3, 0xCC, 40, 0, 244, 1,
        ];
        rom[off..off + raw_table.len()].copy_from_slice(&raw_table);

        let schema = json!({
            "schema_version": "formatkit.schema/1",
            "id": "gba.wasm_test.items",
            "endian": "little",
            "coverage": "sparse",
            "body": {
                "kind": "record_table",
                "stride": 6,
                "count": { "kind": "fixed", "count": 3 },
                "fields": [
                    { "name": "id", "offset": 0, "field_type": { "kind": "u8" }, "bounds": { "min": 1, "max": 100 } },
                    { "name": "atk", "offset": 2, "field_type": { "kind": "u16" }, "bounds": { "min": 0, "max": 999 } },
                    { "name": "cost", "offset": 4, "field_type": { "kind": "u16" } }
                ]
            }
        })
        .to_string();

        // 1. Preview returns { schema_id, claimed_bytes, value }
        let preview_str =
            preview_schema_asset_impl(&rom, off as u32, raw_table.len() as u32, &schema)
                .expect("preview_schema_asset");
        let preview: JsonValue = serde_json::from_str(&preview_str).unwrap();
        assert_eq!(preview["schema_id"], "gba.wasm_test.items");
        assert_eq!(preview["claimed_bytes"], 15);
        assert_eq!(preview["value"]["rows"][0]["atk"], 10);
        assert_eq!(preview["value"]["rows"][2]["cost"], 500);

        // 2. Replace via explicit edit list conserves unclaimed padding bytes + rest of ROM
        let edits = json!([
            { "path": "rows[0].atk", "value": 99 },
            { "path": "rows[2].cost", "value": 777 }
        ])
        .to_string();
        let patched_rom =
            replace_schema_asset_impl(&rom, off as u32, raw_table.len() as u32, &schema, &edits)
                .expect("replace_schema_asset edit list");
        assert_eq!(patched_rom.len(), rom.len());
        assert_eq!(&patched_rom[..off], &rom[..off]);
        assert_eq!(&patched_rom[off + raw_table.len()..], &rom[off + raw_table.len()..]);
        assert_eq!(patched_rom[off + 1], 0xAA);
        assert_eq!(patched_rom[off + 7], 0xBB);
        assert_eq!(patched_rom[off + 13], 0xCC);

        // 3. Replace via edited full preview envelope (diff mode)
        let mut edited_envelope: JsonValue = serde_json::from_str(
            &preview_schema_asset_impl(&patched_rom, off as u32, raw_table.len() as u32, &schema)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(edited_envelope["value"]["rows"][0]["atk"], 99);
        assert_eq!(edited_envelope["value"]["rows"][2]["cost"], 777);
        edited_envelope["value"]["rows"][1]["atk"] = json!(88);
        let patched_rom2 = replace_schema_asset_impl(
            &patched_rom,
            off as u32,
            raw_table.len() as u32,
            &schema,
            &edited_envelope.to_string(),
        )
        .expect("replace_schema_asset tree diff");
        assert_eq!(patched_rom2[off + 1], 0xAA);
        assert_eq!(patched_rom2[off + 7], 0xBB);
        assert_eq!(patched_rom2[off + 13], 0xCC);
        let preview2: JsonValue = serde_json::from_str(
            &preview_schema_asset_impl(&patched_rom2, off as u32, raw_table.len() as u32, &schema)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(preview2["value"]["rows"][1]["atk"], 88);

        // 4. Out-of-bounds edit rejected
        let bad_edits = json!([{ "path": "rows[0].atk", "value": 5000 }]).to_string();
        assert!(replace_schema_asset_impl(
            &rom,
            off as u32,
            raw_table.len() as u32,
            &schema,
            &bad_edits
        )
        .is_err());
    }

    #[test]
    fn render_tilemap_composite_honors_flips_and_palette_banks() {
        let mut rom = synthetic_gba_rom(0x4000);

        // Tile 0: top-left pixel (0,0) = color index 1, rest 0
        let mut tile0_px = [0u8; 64];
        tile0_px[0] = 1;
        let tile0 = encode_tile_4bpp(&tile0_px).expect("encode tile0");
        // Tile 1: bottom-right pixel (7,7) = color index 2, rest 0
        let mut tile1_px = [0u8; 64];
        tile1_px[63] = 2;
        let tile1 = encode_tile_4bpp(&tile1_px).expect("encode tile1");

        let tiles_off = 0x1000usize;
        rom[tiles_off..tiles_off + 32].copy_from_slice(&tile0);
        rom[tiles_off + 32..tiles_off + 64].copy_from_slice(&tile1);

        // 2x1 screenblock:
        // Entry 0: tile 0, H-flip (bit 10) -> pixel (0,0) moves to (7,0), bank 0 (falls back to sub_palette=0)
        // Entry 1: tile 1, V-flip (bit 11) + palette bank 1 (bits 12..15 = 1) -> pixel (7,7) moves to (7,0) of tile col 1 = (15, 0)
        let map_off = 0x1200usize;
        let e0: u16 = 1 << 10;
        let e1: u16 = 1 | (1 << 11) | (1 << 12);
        rom[map_off..map_off + 2].copy_from_slice(&e0.to_le_bytes());
        rom[map_off + 2..map_off + 4].copy_from_slice(&e1.to_le_bytes());

        // 2 sub-palettes (32 colors = 64 bytes):
        // Bank 0 color 1 = bright red, Bank 1 color 2 = bright green
        let mut pal = vec![0u8; 64];
        let red = rgb8_to_bgr555(255, 0, 0).to_le_bytes();
        let green = rgb8_to_bgr555(0, 255, 0).to_le_bytes();
        pal[2..4].copy_from_slice(&red);
        pal[(16 + 2) * 2..(16 + 2) * 2 + 2].copy_from_slice(&green);

        let out = render_tilemap_composite_impl(
            &rom,
            map_off as u32,
            4,
            "raw",
            tiles_off as u32,
            64,
            "raw",
            &pal,
            0,
            2,
            false,
        )
        .expect("render_tilemap_composite");

        assert_eq!(out.width, 16);
        assert_eq!(out.height, 8);
        assert_eq!(out.rgba.len(), 16 * 8 * 4);
        // Entry 0 H-flipped pixel at (7, 0) should be red
        let p0 = 7 * 4;
        assert!(out.rgba[p0] > 200 && out.rgba[p0 + 1] < 20 && out.rgba[p0 + 3] == 255);
        // Entry 1 V-flipped pixel at (15, 0) using bank 1 should be green
        let p1 = 15 * 4;
        assert!(out.rgba[p1] < 20 && out.rgba[p1 + 1] > 200 && out.rgba[p1 + 3] == 255);
    }

    #[test]
    fn discover_and_render_sound_track_wav_with_mute_mask() {
        let mut rom = synthetic_gba_rom(0x10000);

        // Setup DirectSound WaveData at 0x1000
        let wav_off = 0x1000;
        rom[wav_off..wav_off + 16].copy_from_slice(&[
            0x00, 0x00, // type 0
            0x00, 0x40, // looped
            0x00, 0x40, 0x00, 0x00, // freq
            0x00, 0x00, 0x00, 0x00, // loop_start
            0x20, 0x00, 0x00, 0x00, // size 32
        ]);
        for b in 0..32usize {
            rom[wav_off + 16 + b] = if b < 16 { 64 } else { (-64i8) as u8 };
        }

        // Setup Voicegroup at 0x2000 (1 DirectSound voice pointing to 0x0800_1000)
        let vg_off = 0x2000;
        rom[vg_off] = 0x00; // DirectSound
        rom[vg_off + 1] = 60;
        rom[vg_off + 4..vg_off + 8].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        rom[vg_off + 8..vg_off + 12].copy_from_slice(&[255, 0, 255, 0]);

        // Setup 2 songs in song table at 0x5000
        let song_table_off = 0x5000;
        let song_table_ptr: u32 = 0x0800_5000;
        for s in 0..2usize {
            let tr_off = 0x4000 + s * 32;
            let tr_ptr = 0x0800_4000 + (s as u32) * 32;
            // Tempo 120 (0xBB 60), NoteOn key 60 vel 100 dur 24 (0xE7 60 100), Fine (0xB1)
            rom[tr_off..tr_off + 6].copy_from_slice(&[0xBB, 60, 0xE7, 60, 100, 0xB1]);

            let hdr_off = 0x3000 + s * 16;
            let hdr_ptr = 0x0800_3000 + (s as u32) * 16;
            rom[hdr_off..hdr_off + 8].copy_from_slice(&[
                1, 0, 10, 0, // 1 track
                0x00, 0x20, 0x00, 0x08, // vg_ptr
            ]);
            rom[hdr_off + 8..hdr_off + 12].copy_from_slice(&tr_ptr.to_le_bytes());

            let entry_off = song_table_off + s * 8;
            rom[entry_off..entry_off + 4].copy_from_slice(&hdr_ptr.to_le_bytes());
            rom[entry_off + 4..entry_off + 6].copy_from_slice(&(s as u16).to_le_bytes());
            rom[entry_off + 6..entry_off + 8].copy_from_slice(&(s as u16).to_le_bytes());
        }

        // Embed Thumb m4aSongNumStart signature at 0x800
        let sig_off = 0x800;
        rom[sig_off..sig_off + 12].copy_from_slice(&[
            0x00, 0x04, // LSL r0, r0, #16
            0x07, 0x4a, // LDR r2, [pc, #28]
            0x08, 0x49, // LDR r1, [pc, #32]
            0x40, 0x0b, // LSR r0, r0, #13
            0x40, 0x18, // ADD r0, r0, r1
            0x83, 0x88, // LDRH r3, [r0, #4]
        ]);
        rom[0x828..0x82C].copy_from_slice(&song_table_ptr.to_le_bytes());

        let disc_json = discover_sound_tracks_impl(&rom).expect("discover_sound_tracks");
        let disc: JsonValue = serde_json::from_str(&disc_json).expect("valid json");
        assert!(disc["engines"].as_array().unwrap().iter().any(|e| e["engine"] == "m4a"));
        assert_eq!(disc["tracks"].as_array().unwrap().len(), 2);

        // Render unmuted track 0 -> valid RIFF/WAVE PCM with non-silent samples
        let wav = render_sound_track_wav_impl(&rom, 0, 1.5, 0).expect("render wav");
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert!(wav.len() > 44);
        let non_zero_samples = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|c| i16::from_le_bytes(**c) != 0)
            .count();
        assert!(non_zero_samples > 0, "unmuted WAV should contain non-silent audio");

        // Render with channel 0 muted -> valid RIFF/WAVE PCM with all-zero silence
        let muted_wav = render_sound_track_wav_impl(&rom, 0, 1.5, 1).expect("render muted wav");
        assert_eq!(&muted_wav[0..4], b"RIFF");
        assert_eq!(&muted_wav[8..12], b"WAVE");
        let muted_non_zero = muted_wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|c| i16::from_le_bytes(**c) != 0)
            .count();
        assert_eq!(muted_non_zero, 0, "muting all channels should produce silence");
    }

    #[test]
    fn replace_asset_and_diff_roundtrips_ips_and_bps() {
        let mut rom = synthetic_gba_rom(0x4000);
        let off = 0x1000u32;
        rom[off as usize..off as usize + 16].fill(0x22);
        let new_bytes = [0xAAu8; 16];

        for fmt in ["ips", "bps", "ups"] {
            let out = replace_asset_and_diff_impl(&rom, off, 16, &new_bytes, false, fmt)
                .expect("replace_asset_and_diff");
            assert!(!out.relocated);
            assert_eq!(out.new_offset, off);
            assert_eq!(&out.rom[off as usize..off as usize + 16], &new_bytes);
            assert!(!out.patch.is_empty());

            let applied = apply_patch_impl(&rom, &out.patch).expect("apply generated patch");
            assert_eq!(applied, out.rom, "patch format {fmt} roundtrip mismatch");
        }
    }

    #[test]
    fn registered_format_count_matches_manifest() {
        assert!(
            registered_format_count_impl() >= 102,
            "expected >= 102 registered formats, got {}",
            registered_format_count_impl()
        );
    }

    #[test]
    fn preview_audio_asset_wav_supports_wave8_9_and_raw_formats() {
        let mut rom = synthetic_gba_rom(0x4000);

        // 1. audio.mobius-sfx-pcm at 0x1000 (12B header + 256 signed PCM samples @ 11025 Hz)
        let sfx_off = 0x1000usize;
        rom[sfx_off..sfx_off + 4].copy_from_slice(&12u32.to_le_bytes());
        rom[sfx_off + 4..sfx_off + 8].copy_from_slice(&256u32.to_le_bytes());
        rom[sfx_off + 8..sfx_off + 12].copy_from_slice(&11_025u32.to_le_bytes());
        for i in 0..256usize {
            rom[sfx_off + 12 + i] = ((i as f32 * 0.25).sin() * 100.0) as i8 as u8;
        }
        let sfx_out = preview_audio_asset_wav_impl(
            &rom,
            sfx_off as u32,
            268,
            "audio.mobius-sfx-pcm",
            0,
        )
        .expect("mobius-sfx-pcm preview");
        assert_eq!(&sfx_out.wav[0..4], b"RIFF");
        assert_eq!(&sfx_out.wav[8..12], b"WAVE");
        assert_eq!(sfx_out.sample_rate, 11_025);
        assert_eq!(sfx_out.sample_count, 256);
        assert_eq!(sfx_out.encoding, "pcm-s8-mobius-sfx");

        // 2. audio.mobius-gsm-voice at 0x1400 (4B payload_size + 16 GSM 06.10 33-byte frames)
        let gsm_off = 0x1400usize;
        let gsm_frames = 16usize;
        let gsm_payload = gsm_frames * 33usize;
        rom[gsm_off..gsm_off + 4].copy_from_slice(&(gsm_payload as u32).to_le_bytes());
        for f in 0..gsm_frames {
            let base = gsm_off + 4 + f * 33;
            rom[base] = 0xD4;
            rom[base + 5] = 60;
            rom[base + 7] = 48; // xmaxc
        }
        let gsm_out = preview_audio_asset_wav_impl(
            &rom,
            gsm_off as u32,
            (4 + gsm_payload) as u32,
            "audio.mobius-gsm-voice",
            0,
        )
        .expect("mobius-gsm-voice preview");
        assert_eq!(&gsm_out.wav[0..4], b"RIFF");
        assert_eq!(gsm_out.sample_rate, 8000);
        assert_eq!(gsm_out.sample_count, (gsm_frames * 160) as u32);

        // 3. audio.gax-fx-sample & audio.krawall-voice & audio.engine-sw-sfx
        let pcm_off = 0x1800usize;
        for i in 0..128usize {
            rom[pcm_off + i] = ((i * 5) % 256) as u8;
        }
        let gax_out = preview_audio_asset_wav_impl(&rom, pcm_off as u32, 128, "audio.gax-fx-sample", 0)
            .expect("gax-fx-sample preview");
        assert_eq!(gax_out.sample_rate, 15_768);
        assert_eq!(gax_out.sample_count, 128);

        let eng_out =
            preview_audio_asset_wav_impl(&rom, pcm_off as u32, 128, "audio.engine-sw-sfx", 16_000)
                .expect("engine-sw-sfx preview");
        assert_eq!(eng_out.sample_rate, 16_000);
        assert_eq!(eng_out.sample_count, 128);

        // Error edge cases: empty length & out of bounds
        assert!(preview_audio_asset_wav_impl(&rom, 0x1000, 0, "audio.gax-fx-sample", 0).is_err());
        assert!(
            preview_audio_asset_wav_impl(&rom, 0x3FF0, 64, "audio.gax-fx-sample", 0).is_err()
        );
    }

    #[test]
    fn inspect_studio_asset_handles_archives_tables_text_and_tileset() {
        let mut rom = synthetic_gba_rom(0x6000);

        // 1. studio.brownie-offset-bank at 0x1000 (4 slots, 3 non-empty)
        let b_off = 0x1000usize;
        let hdr_sz = 4 * (4 + 2); // 24 bytes
        let bank_end = hdr_sz + 32 + 16 + 24;
        rom[b_off..b_off + 4].copy_from_slice(&4u32.to_le_bytes());
        rom[b_off + 4..b_off + 8].copy_from_slice(&(hdr_sz as u32).to_le_bytes());
        rom[b_off + 8..b_off + 12].copy_from_slice(&0u32.to_le_bytes()); // empty slot
        rom[b_off + 12..b_off + 16].copy_from_slice(&((hdr_sz + 32) as u32).to_le_bytes());
        rom[b_off + 16..b_off + 20].copy_from_slice(&((hdr_sz + 48) as u32).to_le_bytes());
        rom[b_off + 20..b_off + 24].copy_from_slice(&(bank_end as u32).to_le_bytes());
        rom[b_off + hdr_sz..b_off + bank_end].fill(0x42);

        let b_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&rom, b_off as u32, bank_end as u32, "studio.brownie-offset-bank")
                .expect("brownie-offset-bank inspect"),
        )
        .unwrap();
        assert_eq!(b_json["kind"], "archive");
        assert_eq!(b_json["entry_count"], 3);
        assert_eq!(b_json["entries"][0]["size"], 32);

        // 2. rom.pointer-table at 0x1200 (4 pointers)
        let pt_off = 0x1200usize;
        for i in 0..4usize {
            let ptr = 0x0800_1000u32 + (i as u32) * 16;
            rom[pt_off + i * 4..pt_off + i * 4 + 4].copy_from_slice(&ptr.to_le_bytes());
        }
        let pt_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&rom, pt_off as u32, 16, "rom.pointer-table")
                .expect("pointer-table inspect"),
        )
        .unwrap();
        assert_eq!(pt_json["kind"], "pointer_table");
        assert_eq!(pt_json["entry_count"], 4);
        assert_eq!(pt_json["metadata"]["distinct_targets"], 4);

        // 3. text.ascii-table at 0x1400
        let asc_off = 0x1400usize;
        let asc_bytes = b"START GAME\0CONTINUE\0OPTIONS MENU\0SOUND TEST\0CREDITS\0";
        rom[asc_off..asc_off + asc_bytes.len()].copy_from_slice(asc_bytes);
        let asc_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                asc_off as u32,
                asc_bytes.len() as u32,
                "text.ascii-table",
            )
            .expect("ascii-table inspect"),
        )
        .unwrap();
        assert_eq!(asc_json["kind"], "text_table");
        assert_eq!(asc_json["entry_count"], 5);
        assert_eq!(asc_json["strings"][0]["text"], "START GAME");

        // 4. text.sjis-table at 0x1600 (valid Shift-JIS strings: テスト, ゲーム, スタート)
        let sjis_off = 0x1600usize;
        let sjis_bytes: &[u8] = &[
            0x83, 0x65, 0x83, 0x58, 0x83, 0x67, 0x00, // テスト
            0x83, 0x51, 0x81, 0x5B, 0x83, 0x80, 0x00, // ゲーム
            0x83, 0x58, 0x83, 0x5E, 0x81, 0x5B, 0x83, 0x67, 0x00, // スタート
        ];
        rom[sjis_off..sjis_off + sjis_bytes.len()].copy_from_slice(sjis_bytes);
        let sjis_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                sjis_off as u32,
                sjis_bytes.len() as u32,
                "text.sjis-table",
            )
            .expect("sjis-table inspect"),
        )
        .unwrap();
        assert_eq!(sjis_json["kind"], "text_table");
        assert_eq!(sjis_json["entry_count"], 3);
        assert_eq!(sjis_json["strings"][0]["bytes_hex"], "836583588367");

        // 5. studio.mobius-lz-tileset at 0x2000 (512B palette + num_tiles=65 + LZ & raw tiles)
        let ts_off = 0x2000usize;
        for c in 0..256usize {
            let bgr555 = ((c & 0x1F) as u16) | (((c >> 3) as u16 & 0x1F) << 5);
            rom[ts_off + c * 2..ts_off + c * 2 + 2].copy_from_slice(&bgr555.to_le_bytes());
        }
        let num_tiles: u16 = 65; // tile 0 implicit + 64 tiles (>= TILESET_MIN_TILES)
        let tbl_off = ts_off + 0x200;
        rom[tbl_off..tbl_off + 2].copy_from_slice(&num_tiles.to_le_bytes());
        rom[tbl_off + 2] = 0x00;
        let tbl_bytes = usize::from(num_tiles) * 3;
        let mut pool = Vec::new();
        for t in 1..usize::from(num_tiles) {
            let rel = (tbl_bytes + pool.len()) as u32;
            let entry = if t % 4 == 0 {
                pool.extend_from_slice(&[t as u8; 64]);
                rel | 0x80_0000
            } else {
                // Valid 4-byte Mobius-LZ compressed 64-byte tile
                pool.extend_from_slice(&[0x00, t as u8, 0xFF, 0xFC]);
                rel
            };
            let eoff = tbl_off + t * 3;
            rom[eoff] = (entry & 0xFF) as u8;
            rom[eoff + 1] = ((entry >> 8) & 0xFF) as u8;
            rom[eoff + 2] = ((entry >> 16) & 0xFF) as u8;
        }
        rom[tbl_off + tbl_bytes..tbl_off + tbl_bytes + pool.len()].copy_from_slice(&pool);
        let ts_len = ((0x200 + tbl_bytes + pool.len() + 3) & !3) as u32;
        let ts_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&rom, ts_off as u32, ts_len, "studio.mobius-lz-tileset")
                .expect("mobius-lz-tileset inspect"),
        )
        .unwrap();
        assert_eq!(ts_json["kind"], "tileset");
        assert_eq!(ts_json["entry_count"], 64);
        assert_eq!(ts_json["has_visual_preview"], true);

        let rgba = preview_asset_rgba_impl(
            &rom,
            ts_off as u32,
            ts_len,
            "studio.mobius-lz-tileset",
            &[],
            0,
            8,
        )
        .expect("mobius-lz-tileset rgba preview");
        assert_eq!(rgba.width, 64);
        assert_eq!(rgba.height, 64);
        assert_eq!(rgba.rgba.len(), 64 * 64 * 4);

        // Error edge cases
        assert!(inspect_studio_asset_impl(&rom, 0x1000, 0, "studio.brownie-offset-bank").is_err());
        assert!(inspect_studio_asset_impl(&rom, 0x1000, 16, "studio.unknown-format").is_err());
    }

    #[test]
    fn bundled_data_schemas_catalog_and_retrieval() {
        let list_json = list_bundled_data_schemas_impl();
        let items: Vec<JsonValue> = serde_json::from_str(&list_json).expect("valid schema list JSON");
        assert_eq!(items.len(), 25);

        for item in &items {
            let id = item["id"].as_str().expect("id string");
            let filename = item["filename"].as_str().expect("filename string");
            let by_id = get_bundled_data_schema_impl(id).expect("get by id");
            let by_file = get_bundled_data_schema_impl(filename).expect("get by filename");
            assert_eq!(by_id, by_file);
            let parsed: JsonValue = serde_json::from_str(&by_id).expect("valid schema JSON");
            assert_eq!(parsed["schema_version"], "formatkit.schema/1");
            assert_eq!(parsed["id"], id);
        }

        assert!(get_bundled_data_schema_impl("gba.nonexistent.table").is_err());
    }

    #[test]
    fn preview_fullfat_sample_bank_audio_and_inspection() {
        let mut rom = synthetic_gba_rom(0x4000);
        let bank_off = 0x1000usize;
        // Build 2-sample bank: sample 0 = OKI ADPCM XOR 0xEC (32 B -> 64 samples), sample 1 = S8 PCM (24 B)
        let mut bank = Vec::new();
        // Sample 0 header: codec=0, payload_size=32, loop_offset=0, reserved=0
        bank.extend_from_slice(&0u32.to_le_bytes());
        bank.extend_from_slice(&32u32.to_le_bytes());
        bank.extend_from_slice(&0u32.to_le_bytes());
        bank.extend_from_slice(&0u32.to_le_bytes());
        for i in 0..32u8 {
            bank.push((0x37u8.wrapping_add(i.wrapping_mul(7))) ^ 0xEC);
        }
        // Sample 1 header: codec=1, payload_size=24, loop_offset=4, reserved=0
        bank.extend_from_slice(&1u32.to_le_bytes());
        bank.extend_from_slice(&24u32.to_le_bytes());
        bank.extend_from_slice(&4u32.to_le_bytes());
        bank.extend_from_slice(&0u32.to_le_bytes());
        for i in 0..24u8 {
            bank.push((i as i8).wrapping_mul(4) as u8);
        }
        rom[bank_off..bank_off + bank.len()].copy_from_slice(&bank);

        let wav_out = preview_audio_asset_wav_impl(
            &rom,
            bank_off as u32,
            bank.len() as u32,
            "audio.fullfat-sample-bank",
            0,
        )
        .expect("fullfat wav preview");
        assert_eq!(&wav_out.wav[0..4], b"RIFF");
        assert_eq!(wav_out.sample_rate, 11_025);
        assert_eq!(wav_out.sample_count, 64);
        assert_eq!(wav_out.encoding, "fullfat-oki-adpcm-xor-ec");

        let insp: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                bank_off as u32,
                bank.len() as u32,
                "audio.fullfat-sample-bank",
            )
            .expect("fullfat inspect"),
        )
        .unwrap();
        assert_eq!(insp["entry_count"], 2);
        assert_eq!(insp["entries"][0]["kind"], "OKI-ADPCM-XOR-EC");
        assert_eq!(insp["entries"][1]["kind"], "PCM-S8");
    }

    #[test]
    fn inspect_wave10_11_archives_and_jpeg_jfif() {
        let mut rom = synthetic_gba_rom(0x8000);

        // 1. studio.torus-dpak at 0x1000 (2 sections: MUSC + typed)
        let dpak_off = 0x1000usize;
        let sec0_off = 16u32 + 2 * 16; // 48
        let sec0_payload = b"MUSC\x01\x00\x00\x00\x10\x00\x00\x00\xAA\xBB\xCC\xDD";
        let sec1_off = sec0_off + sec0_payload.len() as u32;
        let sec1_payload = b"TEST_SECTION_DATA_01";
        let mut dpak = Vec::new();
        dpak.extend_from_slice(b"DPAK");
        dpak.extend_from_slice(&2u16.to_le_bytes());
        dpak.extend_from_slice(b"Torus\0");
        dpak.extend_from_slice(&0u32.to_le_bytes());
        // Dir entry 0
        dpak.extend_from_slice(&1u32.to_le_bytes());
        dpak.extend_from_slice(&sec0_off.to_le_bytes());
        dpak.extend_from_slice(&(sec0_payload.len() as u32).to_le_bytes());
        dpak.extend_from_slice(&0u32.to_le_bytes());
        // Dir entry 1
        dpak.extend_from_slice(&0x42u32.to_le_bytes());
        dpak.extend_from_slice(&sec1_off.to_le_bytes());
        dpak.extend_from_slice(&(sec1_payload.len() as u32).to_le_bytes());
        dpak.extend_from_slice(&0u32.to_le_bytes());
        dpak.extend_from_slice(sec0_payload);
        dpak.extend_from_slice(sec1_payload);
        rom[dpak_off..dpak_off + dpak.len()].copy_from_slice(&dpak);

        let dpak_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&rom, dpak_off as u32, dpak.len() as u32, "studio.torus-dpak")
                .expect("torus-dpak inspect"),
        )
        .unwrap();
        assert_eq!(dpak_json["entry_count"], 2);
        assert_eq!(dpak_json["entries"][0]["kind"], "MUSC Audio");
        assert_eq!(dpak_json["entries"][1]["kind"], "Type 0x42");

        // 2. studio.halfbrick-hbpak at 0x2000
        let hbpak_off = 0x2000usize;
        let hbpak = gba_rom::formats::halfbrick_hbpak::HalfbrickHbpak::pack(
            "c:\\build\\test.pak",
            gba_rom::formats::halfbrick_hbpak::HbpakStride::Unhashed,
            &[
                ("actors\\hero.set", None, b"HERO_DATA_1234"),
                ("levels\\stage1.map", None, b"STAGE1_MAP_5678"),
            ],
        )
        .expect("pack hbpak")
        .to_bytes()
        .expect("serialize hbpak");
        rom[hbpak_off..hbpak_off + hbpak.len()].copy_from_slice(&hbpak);
        let hb_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                hbpak_off as u32,
                hbpak.len() as u32,
                "studio.halfbrick-hbpak",
            )
            .expect("hbpak inspect"),
        )
        .unwrap();
        assert_eq!(hb_json["entry_count"], 2);
        assert_eq!(hb_json["entries"][0]["name"], "actors\\hero.set");
        assert_eq!(hb_json["entries"][1]["name"], "levels\\stage1.map");

        // 3. studio.visual-impact-vfs at 0x3000 (4 entries, 1 with VIMGV2.0)
        let vi_off = 0x3000usize;
        let vi_dir_end = 4 + 4 * 16; // 68
        let p0 = b"VIMGV2.0\x00\x00\x00\x00"; // 12 B
        let p1 = b"VANMV1.1\x01\x02\x03\x04"; // 12 B
        let p2 = b".LOCV1.0\x05\x06\x07\x08"; // 12 B
        let p3 = b"RAW_DATA_END"; // 12 B
        let mut vi = Vec::new();
        vi.extend_from_slice(&4u32.to_le_bytes());
        let mut cur_rel = vi_dir_end as u32;
        for p in [p0.as_slice(), p1.as_slice(), p2.as_slice(), p3.as_slice()] {
            vi.extend_from_slice(&0u32.to_le_bytes()); // flags
            vi.extend_from_slice(&(p.len() as u32).to_le_bytes()); // aligned_size
            vi.extend_from_slice(&cur_rel.to_le_bytes()); // rel_offset
            vi.extend_from_slice(&(p.len() as u32).to_le_bytes()); // raw_size
            cur_rel += p.len() as u32;
        }
        vi.extend_from_slice(p0);
        vi.extend_from_slice(p1);
        vi.extend_from_slice(p2);
        vi.extend_from_slice(p3);
        rom[vi_off..vi_off + vi.len()].copy_from_slice(&vi);
        let vi_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                vi_off as u32,
                vi.len() as u32,
                "studio.visual-impact-vfs",
            )
            .expect("vi-vfs inspect"),
        )
        .unwrap();
        assert_eq!(vi_json["entry_count"], 4);
        assert_eq!(vi_json["entries"][0]["kind"], "VimgRaw");
        assert_eq!(vi_json["entries"][1]["kind"], "Vanm");

        // 4. studio.independent-arts-daup at 0x4000 (2 entries + zero sentinel)
        let daup_off = 0x4000usize;
        let daup_dir_end = 16 + (2 + 1) * 12; // 52
        let d0 = vec![0xAAu8; 16];
        let d1 = vec![0xBBu8; 20];
        let total_daup = daup_dir_end + d0.len() + d1.len();
        let mut daup = vec![0u8; total_daup];
        daup[0..4].copy_from_slice(b"DAUP");
        daup[4..8].copy_from_slice(&((total_daup - 8) as u32).to_le_bytes());
        daup[8..12].copy_from_slice(&0u32.to_le_bytes()); // version
        daup[12..16].copy_from_slice(&2u32.to_le_bytes()); // entry_count
        // Entry 0
        daup[16..20].copy_from_slice(&0x0000_1111u32.to_le_bytes());
        daup[20..24].copy_from_slice(&(d0.len() as u32).to_le_bytes());
        daup[24..28].copy_from_slice(&(daup_dir_end as u32).to_le_bytes());
        // Entry 1
        daup[28..32].copy_from_slice(&0x0000_2222u32.to_le_bytes());
        daup[32..36].copy_from_slice(&(d1.len() as u32).to_le_bytes());
        daup[36..40].copy_from_slice(&((daup_dir_end + d0.len()) as u32).to_le_bytes());
        // Sentinel (40..52) stays 0
        daup[daup_dir_end..daup_dir_end + d0.len()].copy_from_slice(&d0);
        daup[daup_dir_end + d0.len()..total_daup].copy_from_slice(&d1);
        rom[daup_off..daup_off + daup.len()].copy_from_slice(&daup);
        let daup_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                daup_off as u32,
                daup.len() as u32,
                "studio.independent-arts-daup",
            )
            .expect("daup inspect"),
        )
        .unwrap();
        assert_eq!(daup_json["entry_count"], 2);
        assert_eq!(daup_json["entries"][0]["name"], "0x00001111");
        assert_eq!(daup_json["entries"][1]["name"], "0x00002222");

        // 5. gfx.jpeg-jfif with Digital Eclipse 0xFF1A SOS marker at 0x5000
        let jpg_off = 0x5000usize;
        let mut jpg: Vec<u8> = Vec::new();
        jpg.extend_from_slice(b"\xFF\xD8"); // SOI
        // APP0 JFIF (len=16)
        jpg.extend_from_slice(b"\xFF\xE0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00");
        // DQT (len=4)
        jpg.extend_from_slice(b"\xFF\xDB\x00\x04\x00\x10");
        // SOF0: prec=8, h=16, w=24, comps=1 (len=11)
        jpg.extend_from_slice(b"\xFF\xC0\x00\x0B\x08\x00\x10\x00\x18\x01\x01\x11\x00");
        // DHT (len=4)
        jpg.extend_from_slice(b"\xFF\xC4\x00\x04\x00\x00");
        // SOS (Digital Eclipse 0xFF1A variant, ns=1, len=8)
        let sos_idx = jpg.len() + 1;
        jpg.extend_from_slice(b"\xFF\x1A\x00\x08\x01\x01\x00\x00\x3F\x00");
        // Entropy bytes + EOI
        jpg.extend_from_slice(b"\x12\x34\xFF\x00\x56\xFF\xD9");
        rom[jpg_off..jpg_off + jpg.len()].copy_from_slice(&jpg);

        let jpg_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&rom, jpg_off as u32, jpg.len() as u32, "gfx.jpeg-jfif")
                .expect("jpeg-jfif inspect"),
        )
        .unwrap();
        assert_eq!(jpg_json["kind"], "image");
        assert_eq!(jpg_json["metadata"]["width"], 24);
        assert_eq!(jpg_json["metadata"]["height"], 16);
        assert_eq!(jpg_json["metadata"]["is_de_ff1a_variant"], true);
        assert_eq!(jpg_json["has_visual_preview"], true);

        let norm = normalize_jpeg_jfif_impl(&rom, jpg_off as u32, jpg.len() as u32)
            .expect("normalize jpeg");
        assert_eq!(norm.len(), jpg.len());
        assert_eq!(norm[sos_idx], 0xDA);
    }

    #[test]
    fn inspect_and_preview_wave10_11_dimps_bg_and_mmbn_sprite() {
        let mut rom = synthetic_gba_rom(0x6000);

        // 1. studio.dimps-bg at 0x1000 (2x2 tiles = 16x16px, 16 colors, 16-bit map)
        let bg_off = 0x1000usize;
        let pal_ptr = gba_rom::ROM_BUS_BASE + bg_off as u32;
        let pal_cnt = 16u16;
        let tiles_off = bg_off + 32;
        let tiles_ptr = gba_rom::ROM_BUS_BASE + tiles_off as u32;
        let tiles_sz = 32u32; // 1 4bpp tile
        let map_off = tiles_off + tiles_sz as usize;
        let map_ptr = gba_rom::ROM_BUS_BASE + map_off as u32;
        let map_sz = 2 * 2 * 2; // 8 bytes
        let desc_off = map_off + map_sz;
        let bg_len = (desc_off + 28) - bg_off;

        // Write 16-color BGR555 palette (color 1 = red)
        let red = rgb8_to_bgr555(255, 0, 0).to_le_bytes();
        rom[bg_off + 2..bg_off + 4].copy_from_slice(&red);
        // Write 1 4bpp tile filled with color index 1
        let tile = encode_tile_4bpp(&[1u8; 64]).unwrap();
        rom[tiles_off..tiles_off + 32].copy_from_slice(&tile);
        // Write 2x2 tilemap all pointing to tile 0
        rom[map_off..map_off + 8].fill(0);
        // Write 28-byte DimpsBgDesc
        let desc = gba_rom::formats::dimps_stage::DimpsBgDesc {
            w_tiles: 2,
            h_tiles: 2,
            flags: 0,
            tiles_ptr,
            tiles_sz,
            pal_ptr,
            pal_off: 0,
            pal_cnt,
            map_ptr,
        };
        rom[desc_off..desc_off + 28].copy_from_slice(&desc.to_bytes());

        let bg_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&rom, bg_off as u32, bg_len as u32, "studio.dimps-bg")
                .expect("dimps-bg inspect"),
        )
        .unwrap();
        assert_eq!(bg_json["metadata"]["width_px"], 16);
        assert_eq!(bg_json["metadata"]["height_px"], 16);
        assert_eq!(bg_json["has_visual_preview"], true);

        let bg_rgba =
            preview_asset_rgba_impl(&rom, bg_off as u32, bg_len as u32, "studio.dimps-bg", &[], 0, 0)
                .expect("dimps-bg rgba");
        assert_eq!(bg_rgba.width, 16);
        assert_eq!(bg_rgba.height, 16);
        assert_eq!(bg_rgba.rgba[0], 255); // Red pixel

        // 2. studio.capcom-mmbn-sprite at 0x2000 (1 anim, 1 frame, 1 8x8 OAM piece)
        let spr_off = 0x2000usize;
        // Relative to base = spr_off + 4:
        // anim_offsets[0] = 4 (size 4)
        // frame_desc[0] at rel 4..24 (size 20)
        // tiles chunk at rel 24: u32 size(32) + 32B tile = 36B -> ends at 60
        // pal chunk at rel 60: u32 size(32) + 32B pal = 36B -> ends at 96
        // sub_off at rel 96: 4B zero -> ends at 100
        // oam_off at rel 100: u32 sublist_off(4) + 5B piece + 5B FF terminator + 2B align4 = 16B -> ends at 116
        let mut spr = Vec::new();
        spr.extend_from_slice(&1u16.to_le_bytes()); // max_vram_tiles
        spr.push(0); // flags
        spr.push(1); // num_anims
        spr.extend_from_slice(&4u32.to_le_bytes()); // anim_offsets[0]
        // frame_desc[0]
        spr.extend_from_slice(&24u32.to_le_bytes()); // tiles_off
        spr.extend_from_slice(&60u32.to_le_bytes()); // pal_off
        spr.extend_from_slice(&96u32.to_le_bytes()); // sub_off
        spr.extend_from_slice(&100u32.to_le_bytes()); // oam_off
        spr.extend_from_slice(&4u16.to_le_bytes()); // delay
        spr.extend_from_slice(&0x0080u16.to_le_bytes()); // flags (end)
        // tiles chunk (rel 24)
        spr.extend_from_slice(&32u32.to_le_bytes());
        spr.extend_from_slice(&tile);
        // pal chunk (rel 60)
        spr.extend_from_slice(&32u32.to_le_bytes());
        let mut pal32 = [0u8; 32];
        pal32[2..4].copy_from_slice(&red);
        spr.extend_from_slice(&pal32);
        // sub_off (rel 96)
        spr.extend_from_slice(&0u32.to_le_bytes());
        // oam_off (rel 100): 1 sublist at +4
        spr.extend_from_slice(&4u32.to_le_bytes());
        // 5-byte OAM piece: tile_idx=0, x=0, y=0, flags_size=0 (8x8), obj_shape=0 (square)
        spr.extend_from_slice(&[0, 0, 0, 0, 0]);
        // 5-byte terminator + 2-byte align4 pad
        spr.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0]);
        rom[spr_off..spr_off + spr.len()].copy_from_slice(&spr);

        let spr_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rom,
                spr_off as u32,
                spr.len() as u32,
                "studio.capcom-mmbn-sprite",
            )
            .expect("mmbn-sprite inspect"),
        )
        .unwrap();
        assert_eq!(spr_json["kind"], "sprite_bank");
        assert_eq!(spr_json["metadata"]["num_anims"], 1);
        assert_eq!(spr_json["metadata"]["num_frames"], 1);
        assert_eq!(spr_json["has_visual_preview"], true);

        let spr_rgba = preview_asset_rgba_impl(
            &rom,
            spr_off as u32,
            spr.len() as u32,
            "studio.capcom-mmbn-sprite",
            &[],
            0,
            0,
        )
        .expect("mmbn-sprite rgba");
        assert_eq!(spr_rgba.width, 8);
        assert_eq!(spr_rgba.height, 8);
        assert_eq!(spr_rgba.rgba[0], 255); // Red pixel
    }
}
