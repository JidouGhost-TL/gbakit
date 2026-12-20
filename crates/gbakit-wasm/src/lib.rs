//! WebAssembly bindings for Gbakit Game Boy Advance ROM, asset-map, graphics,
//! save-data, ROM patching, table scanning, and `formatkit.schema/1` operations.
//!
//! All processing runs locally on caller-supplied byte buffers with zero network
//! or filesystem access.
#![forbid(unsafe_code)]

use formatkit_patch::ips;
use formatkit_schema::{self, FieldEdit, SchemaDoc};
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
use gbakit_save::{
    decode_save, fix_checksums, patch_save_via_schema, verify_save, GbaSchemaHooks, SaveDefinition,
    SaveGeometry,
};
use gba_sound::detect_sound_engines;
use gbakit::asset_map::{
    enrich_asset_map, generate_asset_map as generate_asset_map_doc, sha256_hex, GenerateOptions,
};
pub use gbakit::preview::{AudioPreviewOutput, PalettePreviewOutput, RgbaImageOutput};
use gbakit::preview::{
    discover_sound_tracks as core_discover_sound_tracks,
    extract_asset_bytes as core_extract_asset_bytes,
    inspect_studio_asset as core_inspect_studio_asset,
    normalize_jpeg_jfif as core_normalize_jpeg_jfif,
    preview_asset_rgba as core_preview_asset_rgba,
    preview_audio_asset_wav as core_preview_audio_asset_wav,
    preview_palette_rgba as core_preview_palette_rgba,
    render_sound_track_wav as core_render_sound_track_wav,
    render_tilemap_composite as core_render_tilemap_composite, sound_engine_to_json,
};
use gbakit::schema_csv::{doc_to_csv, json_value_to_schema_edit_value, parse_edits_csv};
use gbakit::schema_data::{decode_schema_json, patch_schema_json, verify_schema_data};
use js_sys::{Object, Reflect, Uint8Array};
use serde_json::{json, Value as JsonValue};
use wasm_bindgen::prelude::*;

// -----------------------------------------------------------------------------
// Structured Internal Output Types (for native testing + clean JS conversion)
// -----------------------------------------------------------------------------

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

/// Hardware PPU X-Ray layer split output with PNG-encoded RGBA layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PpuSplitOutput {
    pub width: u32,
    pub height: u32,
    pub mode: u8,
    pub mode_name: String,
    pub forced_blank: bool,
    pub obj_1d_mapping: bool,
    pub bg0_enabled: bool,
    pub bg1_enabled: bool,
    pub bg2_enabled: bool,
    pub bg3_enabled: bool,
    pub obj_enabled: bool,
    pub sprite_count: u32,
    pub composite_png: Vec<u8>,
    pub bg0_png: Vec<u8>,
    pub bg1_png: Vec<u8>,
    pub bg2_png: Vec<u8>,
    pub bg3_png: Vec<u8>,
    pub obj_png: Vec<u8>,
}

// -----------------------------------------------------------------------------
// Internal Helpers
// -----------------------------------------------------------------------------

fn set_js_prop(obj: &Object, key: &str, val: &JsValue) -> Result<(), JsValue> {
    Reflect::set(obj, &JsValue::from_str(key), val)?;
    Ok(())
}

fn find_save_definition(game_code: &str) -> Result<SaveDefinition, String> {
    gba_saves::find(game_code)
        .map_err(|e| format!("lookup save definition {game_code:?}: {e}"))?
        .ok_or_else(|| format!("unknown GBA save definition {game_code:?}"))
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
    core_extract_asset_bytes(rom, offset, length, format)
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
    core_preview_asset_rgba(
        rom,
        offset,
        length,
        format,
        palette_bytes,
        sub_palette,
        tiles_per_row,
    )
}

/// Pure-Rust core implementation of [`preview_palette_rgba`].
pub fn preview_palette_rgba_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<PalettePreviewOutput, String> {
    core_preview_palette_rgba(rom, offset, length, format)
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
    let items: Vec<JsonValue> = gba_saves::summaries()
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "game_code": s.game_code,
                "title": s.title,
                "media": s.media,
                "size_bytes": s.size_bytes,
                "has_checksums": s.has_checksums,
                "field_count": s.field_count,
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
    core_render_tilemap_composite(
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
}

/// Pure-Rust core implementation of [`discover_sound_tracks`].
pub fn discover_sound_tracks_impl(rom: &[u8]) -> Result<String, String> {
    core_discover_sound_tracks(rom)
}

/// Pure-Rust core implementation of [`render_sound_track_wav`].
pub fn render_sound_track_wav_impl(
    rom: &[u8],
    track_index: u32,
    max_seconds: f32,
    mute_mask: u32,
) -> Result<Vec<u8>, String> {
    core_render_sound_track_wav(rom, track_index, max_seconds, mute_mask)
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

/// Pure-Rust core implementation of [`normalize_jpeg_jfif`].
pub fn normalize_jpeg_jfif_impl(rom: &[u8], offset: u32, length: u32) -> Result<Vec<u8>, String> {
    core_normalize_jpeg_jfif(rom, offset, length)
}

/// Pure-Rust core implementation of [`preview_audio_asset_wav`].
pub fn preview_audio_asset_wav_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
    sample_rate_override: u32,
) -> Result<AudioPreviewOutput, String> {
    core_preview_audio_asset_wav(rom, offset, length, format, sample_rate_override)
}

/// Pure-Rust core implementation of [`inspect_studio_asset`].
pub fn inspect_studio_asset_impl(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<String, String> {
    core_inspect_studio_asset(rom, offset, length, format)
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
    BundledDataSchemaEntry {
        id: "gba.a3uj.enemies",
        game_code: "A3UJ",
        revision: 0,
        game_title: "Mother 3",
        table_name: "Enemies",
        rom_offset: 0x0D0D28,
        stride: 144,
        rows: 256,
        fields: 10,
        filename: "a3uj_enemies.schema.json",
        json: include_str!("../../../schemas/data/a3uj_enemies.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a3uj.psi",
        game_code: "A3UJ",
        revision: 0,
        game_title: "Mother 3",
        table_name: "PSI",
        rom_offset: 0x0E1908,
        stride: 56,
        rows: 100,
        fields: 7,
        filename: "a3uj_psi.schema.json",
        json: include_str!("../../../schemas/data/a3uj_psi.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a3uj.items",
        game_code: "A3UJ",
        revision: 0,
        game_title: "Mother 3",
        table_name: "Items",
        rom_offset: 0x0E5108,
        stride: 108,
        rows: 256,
        fields: 8,
        filename: "a3uj_items.schema.json",
        json: include_str!("../../../schemas/data/a3uj_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.amte.sprite_stats",
        game_code: "AMTE",
        revision: 0,
        game_title: "Metroid Fusion",
        table_name: "Primary Sprite Stats",
        rom_offset: 0x2E4D4C,
        stride: 14,
        rows: 207,
        fields: 7,
        filename: "amte_sprite_stats.schema.json",
        json: include_str!("../../../schemas/data/amte_sprite_stats.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.amte.secondary_sprite_stats",
        game_code: "AMTE",
        revision: 0,
        game_title: "Metroid Fusion",
        table_name: "Secondary Sprite Stats",
        rom_offset: 0x2E589E,
        stride: 8,
        rows: 131,
        fields: 4,
        filename: "amte_secondary_sprite_stats.schema.json",
        json: include_str!("../../../schemas/data/amte_secondary_sprite_stats.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bmxe.sprite_stats",
        game_code: "BMXE",
        revision: 0,
        game_title: "Metroid: Zero Mission",
        table_name: "Primary Sprite Stats",
        rom_offset: 0x2B0D68,
        stride: 18,
        rows: 206,
        fields: 9,
        filename: "bmxe_sprite_stats.schema.json",
        json: include_str!("../../../schemas/data/bmxe_sprite_stats.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bmxe.secondary_sprite_stats",
        game_code: "BMXE",
        revision: 0,
        game_title: "Metroid: Zero Mission",
        table_name: "Secondary Sprite Stats",
        rom_offset: 0x2B1BE4,
        stride: 18,
        rows: 77,
        fields: 9,
        filename: "bmxe_secondary_sprite_stats.schema.json",
        json: include_str!("../../../schemas/data/bmxe_secondary_sprite_stats.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a2ce.enemies",
        game_code: "A2CE",
        revision: 0,
        game_title: "Castlevania: Aria of Sorrow",
        table_name: "Enemies",
        rom_offset: 0x0E9644,
        stride: 36,
        rows: 113,
        fields: 13,
        filename: "a2ce_enemies.schema.json",
        json: include_str!("../../../schemas/data/a2ce_enemies.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a2ce.items",
        game_code: "A2CE",
        revision: 0,
        game_title: "Castlevania: Aria of Sorrow",
        table_name: "Consumable Items",
        rom_offset: 0x505B3C,
        stride: 16,
        rows: 32,
        fields: 6,
        filename: "a2ce_items.schema.json",
        json: include_str!("../../../schemas/data/a2ce_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a2ce.weapons",
        game_code: "A2CE",
        revision: 0,
        game_title: "Castlevania: Aria of Sorrow",
        table_name: "Weapons",
        rom_offset: 0x505D3C,
        stride: 28,
        rows: 59,
        fields: 10,
        filename: "a2ce_weapons.schema.json",
        json: include_str!("../../../schemas/data/a2ce_weapons.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a2ce.armor",
        game_code: "A2CE",
        revision: 0,
        game_title: "Castlevania: Aria of Sorrow",
        table_name: "Armor & Accessories",
        rom_offset: 0x5063B0,
        stride: 20,
        rows: 45,
        fields: 10,
        filename: "a2ce_armor.schema.json",
        json: include_str!("../../../schemas/data/a2ce_armor.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.ache.items",
        game_code: "ACHE",
        revision: 0,
        game_title: "Castlevania: Harmony of Dissonance",
        table_name: "Consumable Items",
        rom_offset: 0x4B24A4,
        stride: 12,
        rows: 37,
        fields: 4,
        filename: "ache_items.schema.json",
        json: include_str!("../../../schemas/data/ache_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.ache.equipment",
        game_code: "ACHE",
        revision: 0,
        game_title: "Castlevania: Harmony of Dissonance",
        table_name: "Equipment",
        rom_offset: 0x4B2660,
        stride: 12,
        rows: 128,
        fields: 9,
        filename: "ache_equipment.schema.json",
        json: include_str!("../../../schemas/data/ache_equipment.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.aame.enemies",
        game_code: "AAME",
        revision: 0,
        game_title: "Castlevania: Circle of the Moon",
        table_name: "Enemies",
        rom_offset: 0x0CB2B8,
        stride: 20,
        rows: 142,
        fields: 10,
        filename: "aame_enemies.schema.json",
        json: include_str!("../../../schemas/data/aame_enemies.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bzme.items",
        game_code: "BZME",
        revision: 0,
        game_title: "The Legend of Zelda: The Minish Cap",
        table_name: "Item Metadata",
        rom_offset: 0x0FD5B4,
        stride: 8,
        rows: 118,
        fields: 6,
        filename: "bzme_items.schema.json",
        json: include_str!("../../../schemas/data/bzme_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bzme.kinstone_fusions",
        game_code: "BZME",
        revision: 0,
        game_title: "The Legend of Zelda: The Minish Cap",
        table_name: "Kinstone Fusions",
        rom_offset: 0x0FE320,
        stride: 20,
        rows: 102,
        fields: 11,
        filename: "bzme_kinstone_fusions.schema.json",
        json: include_str!("../../../schemas/data/bzme_kinstone_fusions.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.bzme.shop_items",
        game_code: "BZME",
        revision: 0,
        game_title: "The Legend of Zelda: The Minish Cap",
        table_name: "Shop Items",
        rom_offset: 0x0CC954,
        stride: 12,
        rows: 9,
        fields: 6,
        filename: "bzme_shop_items.schema.json",
        json: include_str!("../../../schemas/data/bzme_shop_items.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.awre.units",
        game_code: "AWRE",
        revision: 1,
        game_title: "Advance Wars",
        table_name: "Units",
        rom_offset: 0x283058,
        stride: 112,
        rows: 25,
        fields: 10,
        filename: "awre_units.schema.json",
        json: include_str!("../../../schemas/data/awre_units.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.aw2e.units",
        game_code: "AW2E",
        revision: 0,
        game_title: "Advance Wars 2: Black Hole Rising",
        table_name: "Units",
        rom_offset: 0x5D5ABC,
        stride: 92,
        rows: 25,
        fields: 12,
        filename: "aw2e_units.schema.json",
        json: include_str!("../../../schemas/data/aw2e_units.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a88e.enemies",
        game_code: "A88E",
        revision: 0,
        game_title: "Mario & Luigi: Superstar Saga",
        table_name: "Enemies",
        rom_offset: 0x500A98,
        stride: 44,
        rows: 189,
        fields: 11,
        filename: "a88e_enemies.schema.json",
        json: include_str!("../../../schemas/data/a88e_enemies.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a88e.badges",
        game_code: "A88E",
        revision: 0,
        game_title: "Mario & Luigi: Superstar Saga",
        table_name: "Badges",
        rom_offset: 0x3BD844,
        stride: 20,
        rows: 44,
        fields: 6,
        filename: "a88e_badges.schema.json",
        json: include_str!("../../../schemas/data/a88e_badges.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a88e.gear",
        game_code: "A88E",
        revision: 0,
        game_title: "Mario & Luigi: Superstar Saga",
        table_name: "Clothing & Gear",
        rom_offset: 0x3BE67C,
        stride: 20,
        rows: 46,
        fields: 7,
        filename: "a88e_gear.schema.json",
        json: include_str!("../../../schemas/data/a88e_gear.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.a6be.battle_chips",
        game_code: "A6BE",
        revision: 0,
        game_title: "Mega Man Battle Network 3 White",
        table_name: "Battle Chips",
        rom_offset: 0x011510,
        stride: 32,
        rows: 385,
        fields: 12,
        filename: "a6be_battle_chips.schema.json",
        json: include_str!("../../../schemas/data/a6be_battle_chips.schema.json"),
    },
    BundledDataSchemaEntry {
        id: "gba.br5e.battle_chips",
        game_code: "BR5E",
        revision: 0,
        game_title: "Mega Man Battle Network 6: Cybeast Gregar",
        table_name: "Battle Chips",
        rom_offset: 0x021DA8,
        stride: 44,
        rows: 411,
        fields: 10,
        filename: "br5e_battle_chips.schema.json",
        json: include_str!("../../../schemas/data/br5e_battle_chips.schema.json"),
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

/// Pure-Rust core implementation of [`split_ppu_layers`].
///
/// Splits GBA 96 KiB VRAM, 1 KiB PRAM, 1 KiB OAM, and optional LCD I/O register dump
/// (pass an empty slice to use Mode 0 defaults) into PNG-encoded RGBA layer buffers.
pub fn split_ppu_layers_impl(
    vram: &[u8],
    pram: &[u8],
    oam: &[u8],
    io: &[u8],
) -> Result<PpuSplitOutput, String> {
    let io_opt = if io.is_empty() { None } else { Some(io) };
    let layers = gba_gfx::ppu_split::split_ppu_layers(vram, pram, oam, io_opt)
        .map_err(|e| format!("ppu split: {e}"))?;

    let encode = |label: &str, rgba: &[u8]| -> Result<Vec<u8>, String> {
        gba_gfx::RawPngEncoder::encode_rgba8(layers.width, layers.height, rgba)
            .map_err(|e| format!("encode {label} PNG: {e}"))
    };

    Ok(PpuSplitOutput {
        width: layers.width,
        height: layers.height,
        mode: layers.mode.as_u8(),
        mode_name: layers.mode.as_str().to_owned(),
        forced_blank: layers.forced_blank,
        obj_1d_mapping: layers.obj_1d_mapping,
        bg0_enabled: layers.bg0_enabled,
        bg1_enabled: layers.bg1_enabled,
        bg2_enabled: layers.bg2_enabled,
        bg3_enabled: layers.bg3_enabled,
        obj_enabled: layers.obj_enabled,
        sprite_count: layers.sprite_count as u32,
        composite_png: encode("composite", &layers.composite)?,
        bg0_png: encode("bg0", &layers.bg0)?,
        bg1_png: encode("bg1", &layers.bg1)?,
        bg2_png: encode("bg2", &layers.bg2)?,
        bg3_png: encode("bg3", &layers.bg3)?,
        obj_png: encode("obj", &layers.obj)?,
    })
}

/// Split GBA hardware VRAM (96 KiB), PRAM (1 KiB), OAM (1 KiB), and optional I/O register dump
/// (pass an empty `Uint8Array` for Mode 0 defaults) into PNG-encoded RGBA layers, returning
/// `{ width, height, mode, mode_name, forced_blank, obj_1d_mapping, bg0_enabled, bg1_enabled, bg2_enabled, bg3_enabled, obj_enabled, sprite_count, composite_png, bg0_png, bg1_png, bg2_png, bg3_png, obj_png }`.
#[wasm_bindgen]
pub fn split_ppu_layers(
    vram: &[u8],
    pram: &[u8],
    oam: &[u8],
    io: &[u8],
) -> Result<JsValue, JsValue> {
    let out = split_ppu_layers_impl(vram, pram, oam, io).map_err(|e| JsValue::from_str(&e))?;
    let obj = Object::new();
    set_js_prop(&obj, "width", &JsValue::from(out.width))?;
    set_js_prop(&obj, "height", &JsValue::from(out.height))?;
    set_js_prop(&obj, "mode", &JsValue::from(out.mode))?;
    set_js_prop(&obj, "mode_name", &JsValue::from_str(&out.mode_name))?;
    set_js_prop(&obj, "forced_blank", &JsValue::from(out.forced_blank))?;
    set_js_prop(&obj, "obj_1d_mapping", &JsValue::from(out.obj_1d_mapping))?;
    set_js_prop(&obj, "bg0_enabled", &JsValue::from(out.bg0_enabled))?;
    set_js_prop(&obj, "bg1_enabled", &JsValue::from(out.bg1_enabled))?;
    set_js_prop(&obj, "bg2_enabled", &JsValue::from(out.bg2_enabled))?;
    set_js_prop(&obj, "bg3_enabled", &JsValue::from(out.bg3_enabled))?;
    set_js_prop(&obj, "obj_enabled", &JsValue::from(out.obj_enabled))?;
    set_js_prop(&obj, "sprite_count", &JsValue::from(out.sprite_count))?;
    set_js_prop(
        &obj,
        "composite_png",
        &Uint8Array::from(out.composite_png.as_slice()).into(),
    )?;
    set_js_prop(
        &obj,
        "bg0_png",
        &Uint8Array::from(out.bg0_png.as_slice()).into(),
    )?;
    set_js_prop(
        &obj,
        "bg1_png",
        &Uint8Array::from(out.bg1_png.as_slice()).into(),
    )?;
    set_js_prop(
        &obj,
        "bg2_png",
        &Uint8Array::from(out.bg2_png.as_slice()).into(),
    )?;
    set_js_prop(
        &obj,
        "bg3_png",
        &Uint8Array::from(out.bg3_png.as_slice()).into(),
    )?;
    set_js_prop(
        &obj,
        "obj_png",
        &Uint8Array::from(out.obj_png.as_slice()).into(),
    )?;
    Ok(obj.into())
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
                    if matches!(f.field_type, gbakit_save::FieldType::U8 | gbakit_save::FieldType::U16Le)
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
                        if matches!(f.field_type, gbakit_save::FieldType::U8 | gbakit_save::FieldType::U16Le)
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
        assert_eq!(items.len(), 49);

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

    #[test]
    fn split_ppu_layers_encodes_all_layers_as_valid_pngs() {
        let mut vram = vec![0u8; gba_gfx::GBA_VRAM_SIZE];
        let mut pram = vec![0u8; gba_gfx::GBA_PRAM_SIZE];
        let mut oam = vec![0u8; gba_gfx::GBA_OAM_SIZE];
        let mut io = vec![0u8; gba_gfx::GBA_IO_SIZE];

        // Hide all 128 OAM entries by default (attr0 bit 9 = OBJ disable)
        for i in 0..128 {
            oam[i * 8..i * 8 + 2].copy_from_slice(&0x0200u16.to_le_bytes());
        }

        // BG palette: color 0 = dark blue backdrop, color 1 = bright red
        pram[0..2].copy_from_slice(&rgb8_to_bgr555(0, 0, 128).to_le_bytes());
        pram[2..4].copy_from_slice(&rgb8_to_bgr555(255, 0, 0).to_le_bytes());
        // OBJ palette: color 1 = bright green
        pram[514..516].copy_from_slice(&rgb8_to_bgr555(0, 255, 0).to_le_bytes());

        // Tile 1 in charblock 0 (4bpp, all pixels color 1)
        let tile = encode_tile_4bpp(&[1u8; 64]).unwrap();
        vram[32..64].copy_from_slice(&tile);
        // Tile 1 in OBJ VRAM (0x10000 + 32)
        vram[0x10020..0x10040].copy_from_slice(&tile);

        // Screenblock 28 (0xE000) tile (0,0) = tile 1
        vram[28 * 0x800..28 * 0x800 + 2].copy_from_slice(&1u16.to_le_bytes());

        // OAM entry 0: 8x8 sprite at (8, 8), tile 1
        oam[0..2].copy_from_slice(&8u16.to_le_bytes()); // attr0: y=8, 4bpp, square
        oam[2..4].copy_from_slice(&8u16.to_le_bytes()); // attr1: x=8, size=8x8
        oam[4..6].copy_from_slice(&1u16.to_le_bytes()); // attr2: tile=1

        // DISPCNT: Mode 0, 1D OBJ (0x40), BG0 (0x100) + OBJ (0x1000) enabled
        io[0..2].copy_from_slice(&0x1140u16.to_le_bytes());
        // BG0CNT: charblock 0, screenblock 28 (28 << 8 = 0x1C00)
        io[8..10].copy_from_slice(&0x1C00u16.to_le_bytes());

        let out = split_ppu_layers_impl(&vram, &pram, &oam, &io).expect("split_ppu_layers");
        assert_eq!(out.width, 240);
        assert_eq!(out.height, 160);
        assert_eq!(out.mode, 0);
        assert_eq!(out.mode_name, "mode0-text");
        assert!(!out.forced_blank);
        assert!(out.obj_1d_mapping);
        assert!(out.bg0_enabled);
        assert!(!out.bg1_enabled);
        assert!(out.obj_enabled);
        assert_eq!(out.sprite_count, 1);

        let png_sig = b"\x89PNG\r\n\x1a\n";
        for (name, png) in [
            ("composite", &out.composite_png),
            ("bg0", &out.bg0_png),
            ("bg1", &out.bg1_png),
            ("bg2", &out.bg2_png),
            ("bg3", &out.bg3_png),
            ("obj", &out.obj_png),
        ] {
            assert!(
                png.starts_with(png_sig),
                "{name}_png missing PNG signature"
            );
            assert!(png.len() > 64, "{name}_png unexpectedly small");
        }

        // Empty io slice should fall back to Mode 0 defaults without error
        let default_out =
            split_ppu_layers_impl(&vram, &pram, &oam, &[]).expect("default io split_ppu_layers");
        assert_eq!(default_out.mode, 0);
        assert!(default_out.composite_png.starts_with(png_sig));

        // Truncated VRAM should error cleanly
        assert!(split_ppu_layers_impl(&vram[..1024], &pram, &oam, &io).is_err());
    }

    #[test]
    fn inspect_studio_asset_supports_wave_x_y_z_containers() {
        // 1. studio.will-sprite-pack
        let raw0 = b"WILL_SPRITE_FRAME_0_DATA_WILL_SPRITE_FRAME_0_DATA!";
        let wp0 = gba_compress::encode_will_pack(raw0).expect("encode will-pack 0");
        let m0 = u32::from(wp0[3]);
        let raw1 = b"WILL_SPRITE_FRAME_1_DATA_REPEAT_REPEAT_REPEAT!";
        let wp1 = gba_compress::encode_will_pack(raw1).expect("encode will-pack 1");
        let m1 = u32::from(wp1[3]);
        let mut will_pack = vec![0u8; 16];
        will_pack.extend_from_slice(&[0xCCu8; 16]);
        let sec0_off = will_pack.len();
        will_pack.extend_from_slice(&0x10u32.to_le_bytes());
        let sec1_off = will_pack.len();
        let mut f0_hdr = [0u8; 32];
        f0_hdr[0x14..0x18].copy_from_slice(&m0.to_le_bytes());
        will_pack.extend_from_slice(&f0_hdr);
        will_pack.extend_from_slice(&wp0);
        while (will_pack.len() & 3) != 0 {
            will_pack.push(0);
        }
        let f1_off = will_pack.len();
        let mut f1_hdr = [0u8; 32];
        f1_hdr[0x14..0x18].copy_from_slice(&m1.to_le_bytes());
        will_pack.extend_from_slice(&f1_hdr);
        will_pack.extend_from_slice(&wp1);
        while (will_pack.len() & 3) != 0 {
            will_pack.push(0);
        }
        let sec2_off = will_pack.len();
        will_pack.extend_from_slice(&(sec1_off as u32).to_le_bytes());
        will_pack.extend_from_slice(&(f1_off as u32).to_le_bytes());
        let will_total = will_pack.len();
        will_pack[0..4].copy_from_slice(&(sec0_off as u32).to_le_bytes());
        will_pack[4..8].copy_from_slice(&(sec1_off as u32).to_le_bytes());
        will_pack[8..12].copy_from_slice(&(sec2_off as u32).to_le_bytes());
        will_pack[12..16].copy_from_slice(&(will_total as u32).to_le_bytes());

        let will_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &will_pack,
                0,
                will_pack.len() as u32,
                "studio.will-sprite-pack",
            )
            .expect("inspect studio.will-sprite-pack"),
        )
        .unwrap();
        assert_eq!(will_json["format_id"], "studio.will-sprite-pack");
        assert_eq!(will_json["entry_count"], 2);
        assert_eq!(will_json["metadata"]["frame_count"], 2);

        // 2. studio.ns-pack
        let ns_plain = b"HELLO_NS_PACK_TEST_HELLO_NS_PACK_TEST!";
        let ns_comp = gba_compress::encode_ns_lz(ns_plain).expect("encode ns_lz");
        let mut raw_name = [0u8; 16];
        raw_name[..8].copy_from_slice(b"hero.imb");
        let ns_rec = gba_rom::formats::ns_pack::NsPack {
            name: "hero.imb".to_string(),
            raw_name,
            flags: 0x0002,
            compressed: ns_comp,
            decoded: ns_plain.to_vec(),
            consumed_len: 0,
        };
        let ns_bytes = ns_rec.to_bytes();
        let ns_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(&ns_bytes, 0, ns_bytes.len() as u32, "studio.ns-pack")
                .expect("inspect studio.ns-pack"),
        )
        .unwrap();
        assert_eq!(ns_json["format_id"], "studio.ns-pack");
        assert_eq!(ns_json["entry_count"], 1);
        assert_eq!(ns_json["metadata"]["name"], "hero.imb");
        assert_eq!(ns_json["metadata"]["decoded_bytes"], ns_plain.len());

        // 3. studio.capcom-rmf-bank (descriptor table slice)
        let mut rmf_tbl = Vec::new();
        for idx in 0u32..20 {
            rmf_tbl.extend_from_slice(&(idx * 64).to_le_bytes()); // rel_offset (4B aligned)
            rmf_tbl.extend_from_slice(&128u16.to_le_bytes()); // decomp_size >= 32
            rmf_tbl.extend_from_slice(&0u16.to_le_bytes()); // flags == 0
        }
        let rmf_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &rmf_tbl,
                0,
                rmf_tbl.len() as u32,
                "studio.capcom-rmf-bank",
            )
            .expect("inspect studio.capcom-rmf-bank"),
        )
        .unwrap();
        assert_eq!(rmf_json["format_id"], "studio.capcom-rmf-bank");
        assert_eq!(rmf_json["entry_count"], 20);
        assert_eq!(rmf_json["metadata"]["extent_kind"], "descriptor_table");

        // 4. studio.strided-dir-archive
        let stride = 16usize;
        let sizes: [u32; 8] = [512, 768, 640, 1024, 520, 800, 600, 900];
        let tbl_len = sizes.len() * stride;
        let mut sdir = Vec::new();
        let mut cur_off = tbl_len as u32;
        for (idx, &sz) in sizes.iter().enumerate() {
            sdir.extend_from_slice(&cur_off.to_le_bytes());
            sdir.extend_from_slice(&sz.to_le_bytes());
            sdir.extend_from_slice(&(idx as u32).to_le_bytes());
            sdir.extend_from_slice(&0x000F_0010u32.to_le_bytes());
            cur_off += sz;
        }
        let payload_len: usize = sizes.iter().map(|&s| s as usize).sum();
        for i in 0..payload_len {
            sdir.push(((i * 37) ^ 0x5A) as u8);
        }
        let sdir_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &sdir,
                0,
                sdir.len() as u32,
                "studio.strided-dir-archive",
            )
            .expect("inspect studio.strided-dir-archive"),
        )
        .unwrap();
        assert_eq!(sdir_json["format_id"], "studio.strided-dir-archive");
        assert_eq!(sdir_json["entry_count"], 8);
        assert_eq!(sdir_json["metadata"]["stride_bytes"], 16);

        // 5. studio.vv-headered-bank
        let vv_sizes = [512usize, 768, 384, 1024, 640, 256, 896, 512, 448];
        let vv_table_off = 0x80usize;
        let vv_count = vv_sizes.len() + 1;
        let vv_first_off = vv_table_off + vv_count * 4;
        let vv_total: usize = vv_first_off + vv_sizes.iter().sum::<usize>();
        let mut vv_buf = vec![0u8; vv_total];
        vv_buf[0..4].copy_from_slice(&(vv_table_off as u32).to_le_bytes());
        vv_buf[4..8].copy_from_slice(&0x06EC_0026u32.to_le_bytes());
        vv_buf[8..12].copy_from_slice(&1u32.to_le_bytes());
        let mut vv_cur = vv_first_off;
        for (i, &sz) in vv_sizes.iter().enumerate() {
            let p = vv_table_off + i * 4;
            vv_buf[p..p + 4].copy_from_slice(&(vv_cur as u32).to_le_bytes());
            for b in &mut vv_buf[vv_cur..vv_cur + sz] {
                *b = ((i * 37 + 13) & 0xFF) as u8;
            }
            vv_cur += sz;
        }
        let vv_last_p = vv_table_off + (vv_count - 1) * 4;
        vv_buf[vv_last_p..vv_last_p + 4].copy_from_slice(&(vv_cur as u32).to_le_bytes());
        let vv_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &vv_buf,
                0,
                vv_buf.len() as u32,
                "studio.vv-headered-bank",
            )
            .expect("inspect studio.vv-headered-bank"),
        )
        .unwrap();
        assert_eq!(vv_json["format_id"], "studio.vv-headered-bank");
        assert_eq!(vv_json["entry_count"], vv_sizes.len());
        assert_eq!(vv_json["metadata"]["version"], 1);

        // 6. studio.chunsoft-siro-at4p (standalone AT4P stream)
        let at4p_plain = [0x11u8, 0x22, 0x33, 0x44].repeat(16);
        let at4p_bytes = gba_compress::encode_at4p(&at4p_plain).expect("encode at4p");
        let siro_json: JsonValue = serde_json::from_str(
            &inspect_studio_asset_impl(
                &at4p_bytes,
                0,
                at4p_bytes.len() as u32,
                "studio.chunsoft-siro-at4p",
            )
            .expect("inspect studio.chunsoft-siro-at4p"),
        )
        .unwrap();
        assert_eq!(siro_json["format_id"], "studio.chunsoft-siro-at4p");
        assert_eq!(siro_json["entry_count"], 1);
        assert_eq!(siro_json["metadata"]["variant"], "standalone_at4p");
        assert_eq!(siro_json["metadata"]["decoded_bytes"], at4p_plain.len());
    }

    #[test]
    fn preview_audio_asset_wav_supports_all_20_track_a_pcm8_formats() {
        let mut rom = vec![0u8; 0x400];
        let off = 0x80usize;
        let len = 80usize;
        // Put a valid 22050 Hz rate at header bytes 4..8 for audio.ead-sma-sample
        rom[off + 4..off + 8].copy_from_slice(&22_050u32.to_le_bytes());
        for i in 16..len {
            rom[off + i] = ((i as i8).wrapping_mul(5)) as u8;
        }

        let formats = [
            "audio.gba-pcm8",
            "audio.pcm8-raw",
            "audio.gax-sample",
            "audio.musyx-sample",
            "audio.ead-sma-sample",
            "audio.sonix-sample",
            "audio.rare-sample",
            "audio.konami-sample",
            "audio.logik-sample",
            "audio.paragon5-sample",
            "audio.rd1-sample",
            "audio.southpaw-sample",
            "audio.natsume-sample",
            "audio.delaney-sample",
            "audio.fullfat-sample",
            "audio.hudson-jp-sample",
            "audio.skyworks-pcm-sample",
            "audio.skyworks-hybrid-sample",
            "audio.webfoot-sample",
            "audio.torus-gba-sample",
        ];
        assert_eq!(formats.len(), 20);

        for fmt in formats {
            let out = preview_audio_asset_wav_impl(&rom, off as u32, len as u32, fmt, 0)
                .unwrap_or_else(|e| panic!("preview_audio_asset_wav_impl({fmt}) failed: {e}"));
            assert!(out.wav.starts_with(b"RIFF"), "{fmt} missing RIFF header");
            assert_eq!(&out.wav[8..12], b"WAVE", "{fmt} missing WAVE header");
            assert_eq!(out.channels, 1);
            match fmt {
                "audio.ead-sma-sample" => {
                    assert_eq!(out.sample_rate, 22_050);
                    assert_eq!(out.sample_count, (len - 16) as u32);
                    assert_eq!(out.encoding, "pcm-s8-ead-sma");
                }
                "audio.musyx-sample" | "audio.natsume-sample" | "audio.fullfat-sample" => {
                    assert_eq!(out.sample_rate, 13_379);
                    assert_eq!(out.sample_count, (len - 16) as u32);
                    assert_eq!(out.encoding, "pcm-s8-headered");
                }
                "audio.hudson-jp-sample" => {
                    assert_eq!(out.sample_rate, 13_379);
                    assert_eq!(out.sample_count, (len - 6) as u32);
                    assert_eq!(out.encoding, "pcm-s8-hudson-jp");
                }
                _ => {
                    assert_eq!(out.sample_rate, 13_379);
                    assert_eq!(out.sample_count, len as u32);
                    assert_eq!(out.encoding, "pcm-s8-sample");
                }
            }

            // Override sample rate works for every format
            let overridden =
                preview_audio_asset_wav_impl(&rom, off as u32, len as u32, fmt, 16_000)
                    .expect("override rate");
            assert_eq!(overridden.sample_rate, 16_000);
        }
    }
}
