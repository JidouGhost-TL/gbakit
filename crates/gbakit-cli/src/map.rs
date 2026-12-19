//! CLI subcommands for declarative ROM asset maps (`formatkit.asset-map.v1`)
//! and map-driven asset export (`gbakit map ...`, `gbakit assets export ...`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use formatkit_patch::ips;
use gbakit::asset_map::{
    asset_value_as_str, decode_compressed_slice, encode_compressed_slice, export_assets_with_map,
    generate_asset_map, is_schema_entry, render_asset_map_markdown, schema_entry_params,
    verify_asset_map, AssetMap, AssetStatus, GenerateOptions, MappingKind,
};
use gbakit::gfx::decode_image_rgba;
use gbakit::replace_batch::{
    is_tilemap_entry, replace_batch_with_code_mods, tile_usage, BatchOrder, BatchReplaceInput,
    BatchReplaceOptions, BatchReplacement, BatchSpec, CodeMod, CodeModSpec,
};
use gbakit::rom::{replace_extent_in_rom, ExtentReplaceOptions};
use gbakit::schema_data::{
    decode_schema_json, patch_schema_json, verify_schema_data, FORMAT_ID_DATA_SCHEMA,
};
use gbakit::strings_bundle::{
    detect_strings_bundle, extract_strings_bundle, load_charmap_spec, parse_terminator_hex,
};

#[derive(Subcommand, Debug)]
pub enum MapCommands {
    /// Auto-generate (or non-destructively --merge) a formatkit.asset-map.v1 JSON map
    Generate {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Write asset map JSON to this file instead of stdout
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
        /// Preserve curated mapped/opaque entries from an existing asset map JSON
        #[arg(long = "merge")]
        merge: Option<PathBuf>,
        /// Scan 4-byte-aligned ROM words for 0x08xxxxxx code/data references
        #[arg(long = "with-code-refs")]
        with_code_refs: bool,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
    },
    /// Verify an asset map against a ROM (fingerprint, bounds, hashes, and test-decodes)
    Verify {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to the formatkit.asset-map.v1 JSON file
        map: PathBuf,
    },
    /// Render a wiki-ready Markdown report from a formatkit.asset-map.v1 JSON file
    Markdown {
        /// Path to the formatkit.asset-map.v1 JSON file
        map: PathBuf,
        /// Optional ROM path to run verification and embed results in the Markdown
        #[arg(long = "rom")]
        rom: Option<PathBuf>,
        /// Write Markdown output to this file instead of stdout
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum AssetsCommands {
    /// Export identified and mapped assets from a ROM using a declarative asset map
    Export {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to a formatkit.asset-map.v1 JSON file (auto-generates if omitted)
        #[arg(long = "asset-map")]
        asset_map: Option<PathBuf>,
        /// Output directory for exported assets and export-manifest.json
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Allow writing into an existing non-empty output directory
        #[arg(long = "force")]
        force: bool,
        /// Fail (exit 1) if no entries were exported or any map entries were skipped/unexported
        #[arg(long = "strict")]
        strict: bool,
    },
    /// Extract identified and mapped assets (including gba.data.schema entries as structured JSON)
    Extract {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to a formatkit.asset-map.v1 JSON file (auto-generates if omitted)
        #[arg(long = "asset-map")]
        asset_map: Option<PathBuf>,
        /// Optional single entry ID to extract (extracts all identified/mapped entries if omitted)
        #[arg(long = "id")]
        id: Option<String>,
        /// Output directory (or output file when --id is given with a .json/.bin file path)
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Allow overwriting existing files or non-empty output directory
        #[arg(long = "force")]
        force: bool,
        /// Fail (exit 1) if no entries were extracted or any map entries were skipped/unexported
        #[arg(long = "strict")]
        strict: bool,
    },
    /// Replace a mapped asset in a ROM (supports .strings.json, schema JSON, tilemap PNG with --allocate, or raw binary)
    Replace {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to the formatkit.asset-map.v1 JSON file
        #[arg(long = "asset-map")]
        asset_map: PathBuf,
        /// Entry ID in the asset map to replace
        #[arg(long = "id")]
        id: String,
        /// Replacement input file (.strings.json, schema JSON, tilemap PNG/PPM, or raw binary)
        #[arg(long = "input", alias = "from")]
        input: PathBuf,
        /// Output path for the patched GBA ROM
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Allocate free tile slots when edited tilemap PNG cells diverge on a shared tile
        #[arg(long = "allocate")]
        allocate: bool,
        /// Allow relocating the replaced extent into ROM free space if resized
        #[arg(long = "allow-relocate")]
        allow_relocate: bool,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
    },
    /// Split a mapped ROM entry into delimited string records (.strings.json)
    Strings {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to the formatkit.asset-map.v1 JSON file
        map: PathBuf,
        /// Entry ID in the asset map to split into strings
        #[arg(long = "id")]
        id: String,
        /// Charmap preset name or path to a custom .tbl file (default: entry table or ascii)
        #[arg(long = "table")]
        table: Option<String>,
        /// Hex byte sequence terminator (e.g. 00, FF, 00FF; defaults to charmap terminator or 00)
        #[arg(long = "terminator")]
        terminator: Option<String>,
        /// Write .strings.json to this file instead of stdout
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
    },
    /// Apply code mods and asset replacements atomically with collision checks and a single 0xBD checksum recompute
    ReplaceBatch {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to the formatkit.asset-map.v1 JSON file
        map: PathBuf,
        /// Path to the batch specification JSON (array or wrapped { code_mods, replacements, order, allow_overlap })
        #[arg(long = "spec")]
        spec: PathBuf,
        /// Output path for the patched GBA ROM
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Optional output path to write an IPS patch from original ROM to patched ROM
        #[arg(long = "ips")]
        ips: Option<PathBuf>,
        /// Optional output path to write the updated formatkit.asset-map.v1 JSON
        #[arg(long = "map-out")]
        map_out: Option<PathBuf>,
        /// Allocate free tile slots when edited tilemap PNG cells diverge on a shared tile
        #[arg(long = "allocate")]
        allocate: bool,
        /// Permit byte-range overlaps between code_mods, replacements, and the GBA header (0x00..0xC0)
        #[arg(long = "allow-overlap")]
        allow_overlap: bool,
        /// Allow relocating replaced extents into ROM free space when resized
        #[arg(long = "allow-relocate")]
        allow_relocate: bool,
        /// Overwrite existing output files
        #[arg(long = "force")]
        force: bool,
    },
    /// Audit shared vs. unique 10-bit tile references in a GBA text BG tilemap entry
    TileUsage {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to the formatkit.asset-map.v1 JSON file
        map: PathBuf,
        /// Tilemap entry ID in the asset map
        #[arg(long = "id", alias = "tilemap")]
        id: String,
    },
}

fn read_asset_map(path: &Path) -> Result<AssetMap, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("parse asset map {}: {e}", path.display()))
}

fn check_file_overwrite(path: &Path, force: bool) -> Result<(), String> {
    if path.is_dir() {
        return Err(format!(
            "refusing to write file output to existing directory {}",
            path.display()
        ));
    }
    if path.exists() && !force {
        return Err(format!(
            "refusing to overwrite existing file {} without --force",
            path.display()
        ));
    }
    Ok(())
}

pub fn dispatch_map(cmd: MapCommands, as_json: bool) -> Result<(), String> {
    match cmd {
        MapCommands::Generate {
            rom,
            output,
            merge,
            with_code_refs,
            force,
        } => {
            if let Some(out_path) = &output {
                check_file_overwrite(out_path, force)?;
            }
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let merge_map = match merge {
                Some(ref p) => Some(read_asset_map(p)?),
                None => None,
            };
            let map = generate_asset_map(
                &rom_bytes,
                &GenerateOptions { with_code_refs },
                merge_map.as_ref(),
            );
            let json_text = serde_json::to_string_pretty(&map)
                .map_err(|e| format!("serialize asset map: {e}"))?;

            if let Some(out_path) = output {
                if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(&out_path, &json_text)
                    .map_err(|e| format!("write {}: {e}", out_path.display()))?;
                if as_json {
                    let summary = serde_json::json!({
                        "schema": map.schema,
                        "entries": map.entries.len(),
                        "total_bytes": map.media.total_bytes,
                        "rom_sha256": map.media.fingerprint.rom_sha256,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "Wrote {} ({} entries, {} bytes)",
                        out_path.display(),
                        map.entries.len(),
                        rom_bytes.len()
                    );
                }
            } else {
                println!("{json_text}");
            }
            Ok(())
        }
        MapCommands::Verify { rom, map } => {
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let asset_map = read_asset_map(&map)?;
            let report = verify_asset_map(&rom_bytes, &asset_map);

            if as_json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("serialize verify report: {e}"))?;
                println!("{text}");
            } else {
                println!(
                    "Asset Map Verification: {}",
                    if report.valid { "PASS" } else { "FAIL" }
                );
                println!("  Total Bytes:    {}", report.total_bytes);
                println!(
                    "  Identified:     {} bytes ({:.2}%, {} entries)",
                    report.identified_bytes, report.identified_pct, report.identified_count
                );
                println!(
                    "  Mapped:         {} bytes ({:.2}%, {} entries)",
                    report.mapped_bytes, report.mapped_pct, report.mapped_count
                );
                println!(
                    "  Opaque:         {} bytes ({:.2}%, {} entries)",
                    report.opaque_bytes, report.opaque_pct, report.opaque_count
                );
                println!(
                    "  Unknown:        {} bytes ({:.2}%, {} entries)",
                    report.unknown_bytes, report.unknown_pct, report.unknown_count
                );
                println!("  Coverage:       {:.2}%", report.coverage_pct);
                println!(
                    "  Decoded:        {}/{} entries",
                    report.entries_decoded, report.entries_checked
                );
                if !report.errors.is_empty() {
                    println!("  Errors ({}):", report.errors.len());
                    for err in &report.errors {
                        println!("    - {err}");
                    }
                }
            }

            if report.valid {
                Ok(())
            } else {
                Err(format!(
                    "asset map verification failed with {} error(s)",
                    report.errors.len()
                ))
            }
        }
        MapCommands::Markdown {
            map,
            rom,
            output,
            force,
        } => {
            if let Some(out_path) = &output {
                check_file_overwrite(out_path, force)?;
            }
            let asset_map = read_asset_map(&map)?;
            let verify_report = match rom {
                Some(ref rom_path) => {
                    let rom_bytes = fs::read(rom_path)
                        .map_err(|e| format!("read {}: {e}", rom_path.display()))?;
                    Some(verify_asset_map(&rom_bytes, &asset_map))
                }
                None => None,
            };
            let md = render_asset_map_markdown(&asset_map, verify_report.as_ref());

            if let Some(out_path) = output {
                if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(&out_path, &md)
                    .map_err(|e| format!("write {}: {e}", out_path.display()))?;
                if as_json {
                    let summary = serde_json::json!({
                        "entries": asset_map.entries.len(),
                        "markdown_bytes": md.len(),
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                    );
                } else {
                    println!("Wrote {} ({} bytes)", out_path.display(), md.len());
                }
            } else if as_json {
                let payload = serde_json::json!({
                    "markdown": md,
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                print!("{md}");
            }
            Ok(())
        }
    }
}

pub fn dispatch_assets(cmd: AssetsCommands, as_json: bool) -> Result<(), String> {
    match cmd {
        AssetsCommands::Export {
            rom,
            asset_map,
            output,
            force,
            strict,
        } => {
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let map = match asset_map {
                Some(ref p) => read_asset_map(p)?,
                None => generate_asset_map(&rom_bytes, &GenerateOptions::default(), None),
            };
            let report = export_assets_with_map(&rom_bytes, &map, &output, force)?;
            if strict {
                let total = map
                    .entries
                    .iter()
                    .filter(|e| matches!(e.status, AssetStatus::Identified | AssetStatus::Mapped))
                    .count();
                let skipped = total.saturating_sub(report.exported_entries);
                if report.exported_entries == 0 || skipped > 0 {
                    return Err(format!(
                        "strict assets export failed: exported {}/{total} entries ({skipped} skipped/unexported)",
                        report.exported_entries
                    ));
                }
            }
            if as_json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("serialize export report: {e}"))?;
                println!("{text}");
            } else {
                println!(
                    "Exported {} asset entries ({} files) to {}",
                    report.exported_entries,
                    report.files_written,
                    output.display()
                );
            }
            Ok(())
        }
        AssetsCommands::Extract {
            rom,
            asset_map,
            id,
            output,
            force,
            strict,
        } => {
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let map = match asset_map {
                Some(ref p) => read_asset_map(p)?,
                None => generate_asset_map(&rom_bytes, &GenerateOptions::default(), None),
            };

            if let Some(target_id) = id {
                let entry = map
                    .entries
                    .iter()
                    .find(|e| e.id == target_id)
                    .ok_or_else(|| format!("entry {target_id:?} not found in asset map"))?;
                let off = entry
                    .offset
                    .ok_or_else(|| format!("entry {target_id:?} is missing offset"))?
                    as usize;
                let size = entry.size as usize;
                let end = off
                    .checked_add(size)
                    .filter(|&e| e <= rom_bytes.len())
                    .ok_or_else(|| format!("entry {target_id:?} out of ROM bounds"))?;
                let slice = &rom_bytes[off..end];

                if is_schema_entry(entry) {
                    let (schema_val, header_bytes, trailer_bytes) =
                        schema_entry_params(entry, map.shared.as_ref())?;
                    let decoded_buf;
                    let raw_bytes: &[u8] = if let Some(mapping) = entry
                        .mapping
                        .as_ref()
                        .filter(|m| m.kind == MappingKind::Compressed)
                    {
                        let codec = mapping
                            .params
                            .as_ref()
                            .and_then(|p| p.get("codec"))
                            .and_then(asset_value_as_str)
                            .unwrap_or("lz77");
                        decoded_buf = decode_compressed_slice(codec, slice).map_err(|e| {
                            format!("{target_id}: decode compressed schema ({codec}): {e}")
                        })?;
                        &decoded_buf
                    } else {
                        slice
                    };
                    if header_bytes.saturating_add(trailer_bytes) > raw_bytes.len() {
                        return Err(format!(
                            "entry {target_id:?} framing exceeds slice length {}",
                            raw_bytes.len()
                        ));
                    }
                    let body = &raw_bytes[header_bytes..raw_bytes.len() - trailer_bytes];
                    let (schema_id, value, claimed_bytes) = decode_schema_json(&schema_val, body)
                        .map_err(|e| format!("{target_id}: {e}"))?;
                    let payload = serde_json::json!({
                        "schema_id": schema_id,
                        "claimed_bytes": claimed_bytes,
                        "value": value,
                    });
                    let json_text = serde_json::to_string_pretty(&payload)
                        .map_err(|e| format!("serialize schema json: {e}"))?;

                    let dst = if output.extension().is_some() {
                        check_file_overwrite(&output, force)?;
                        if let Some(parent) =
                            output.parent().filter(|p| !p.as_os_str().is_empty())
                        {
                            fs::create_dir_all(parent)
                                .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                        }
                        output.clone()
                    } else {
                        fs::create_dir_all(&output)
                            .map_err(|e| format!("create dir {}: {e}", output.display()))?;
                        let p = output.join(format!("{target_id}.json"));
                        check_file_overwrite(&p, force)?;
                        p
                    };
                    fs::write(&dst, &json_text)
                        .map_err(|e| format!("write {}: {e}", dst.display()))?;

                    if as_json {
                        let summary = serde_json::json!({
                            "id": target_id,
                            "format_id": FORMAT_ID_DATA_SCHEMA,
                            "schema_id": payload["schema_id"],
                            "claimed_bytes": claimed_bytes,
                            "output": dst.display().to_string(),
                        });
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                        );
                    } else {
                        println!(
                            "Extracted {target_id} ({FORMAT_ID_DATA_SCHEMA}, {claimed_bytes} claimed bytes) to {}",
                            dst.display()
                        );
                    }
                    return Ok(());
                }

                let mut filtered = map.clone();
                filtered.entries.retain(|e| e.id == target_id);
                let report = export_assets_with_map(&rom_bytes, &filtered, &output, force)?;
                if strict && report.exported_entries == 0 {
                    return Err(format!(
                        "strict assets extract failed: entry {target_id:?} was skipped/unexported"
                    ));
                }
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "Extracted {} ({} files) to {}",
                        target_id,
                        report.files_written,
                        output.display()
                    );
                }
                return Ok(());
            }

            let report = export_assets_with_map(&rom_bytes, &map, &output, force)?;
            if strict {
                let total = map
                    .entries
                    .iter()
                    .filter(|e| matches!(e.status, AssetStatus::Identified | AssetStatus::Mapped))
                    .count();
                let skipped = total.saturating_sub(report.exported_entries);
                if report.exported_entries == 0 || skipped > 0 {
                    return Err(format!(
                        "strict assets extract failed: extracted {}/{total} entries ({skipped} skipped/unexported)",
                        report.exported_entries
                    ));
                }
            }
            if as_json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("serialize extract report: {e}"))?;
                println!("{text}");
            } else {
                println!(
                    "Extracted {} asset entries ({} files) to {}",
                    report.exported_entries,
                    report.files_written,
                    output.display()
                );
            }
            Ok(())
        }
        AssetsCommands::Replace {
            rom,
            asset_map,
            id,
            input,
            output,
            allocate,
            allow_relocate,
            force,
        } => {
            check_file_overwrite(&output, force)?;
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let map = read_asset_map(&asset_map)?;
            let entry = map
                .entries
                .iter()
                .find(|e| e.id == id)
                .ok_or_else(|| format!("entry {id:?} not found in asset map"))?;

            let raw_input =
                fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?;
            let looks_like_image = raw_input.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10])
                || (raw_input.len() >= 2 && &raw_input[..2] == b"P6");

            if looks_like_image && is_tilemap_entry(entry) {
                let img = decode_image_rgba(&raw_input)
                    .map_err(|e| format!("decode image {}: {e}", input.display()))?;
                let outcome = replace_batch_with_code_mods(
                    &rom_bytes,
                    &map,
                    &[BatchReplacement {
                        id: id.clone(),
                        input: BatchReplaceInput::Image(img),
                    }],
                    &[],
                    BatchOrder::CodeModsFirst,
                    &BatchReplaceOptions {
                        allocate,
                        allow_overlap: false,
                        allow_relocate,
                    },
                )?;
                if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(&output, &outcome.rom)
                    .map_err(|e| format!("write {}: {e}", output.display()))?;
                let rep = &outcome.entries[0];
                if as_json {
                    let summary = serde_json::json!({
                        "id": id,
                        "format_id": entry.format_id,
                        "written_offset": rep.written_offset,
                        "written_bytes": rep.new_bytes,
                        "relocated": rep.relocated,
                        "allocate": allocate,
                        "approximated_pixels": rep.approximated_pixels,
                        "checksum": outcome.checksum,
                        "checksum_hex": format!("0x{:02X}", outcome.checksum),
                        "actions": rep.actions,
                        "output": output.display().to_string(),
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "Replaced {} ({} bytes at 0x{:08X}, allocate={}, checksum=0x{:02X}) -> {}",
                        id,
                        rep.new_bytes,
                        rep.written_offset,
                        allocate,
                        outcome.checksum,
                        output.display()
                    );
                }
                return Ok(());
            }

            if let Some(bundle) = detect_strings_bundle(&input, &raw_input)? {
                let base_dir = input.parent().map(|p| p.to_path_buf());
                let outcome = replace_batch_with_code_mods(
                    &rom_bytes,
                    &map,
                    &[BatchReplacement {
                        id: id.clone(),
                        input: BatchReplaceInput::Strings { bundle, base_dir },
                    }],
                    &[],
                    BatchOrder::CodeModsFirst,
                    &BatchReplaceOptions {
                        allocate,
                        allow_overlap: false,
                        allow_relocate,
                    },
                )?;
                if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(&output, &outcome.rom)
                    .map_err(|e| format!("write {}: {e}", output.display()))?;
                let rep = &outcome.entries[0];
                if as_json {
                    let summary = serde_json::json!({
                        "id": id,
                        "format_id": entry.format_id,
                        "written_offset": rep.written_offset,
                        "written_bytes": rep.new_bytes,
                        "relocated": rep.relocated,
                        "checksum": outcome.checksum,
                        "checksum_hex": format!("0x{:02X}", outcome.checksum),
                        "actions": rep.actions,
                        "output": output.display().to_string(),
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "Replaced {} ({} bytes at 0x{:08X}, relocated={}, checksum=0x{:02X}) -> {}",
                        id,
                        rep.new_bytes,
                        rep.written_offset,
                        rep.relocated,
                        outcome.checksum,
                        output.display()
                    );
                }
                return Ok(());
            }

            let off = entry
                .offset
                .ok_or_else(|| format!("entry {id:?} is missing offset"))?
                as usize;
            let size = entry.size as usize;
            let end = off
                .checked_add(size)
                .filter(|&e| e <= rom_bytes.len())
                .ok_or_else(|| format!("entry {id:?} out of ROM bounds"))?;
            let old_slice = &rom_bytes[off..end];

            let new_bytes: Vec<u8> = if is_schema_entry(entry) {
                let (schema_val, header_bytes, trailer_bytes) =
                    schema_entry_params(entry, map.shared.as_ref())?;
                let compressed_codec: Option<&str> = entry
                    .mapping
                    .as_ref()
                    .filter(|m| m.kind == MappingKind::Compressed)
                    .map(|m| {
                        m.params
                            .as_ref()
                            .and_then(|p| p.get("codec"))
                            .and_then(asset_value_as_str)
                            .unwrap_or("lz77")
                    });
                let decoded_buf;
                let uncomp_slice: &[u8] = if let Some(codec) = compressed_codec {
                    decoded_buf = decode_compressed_slice(codec, old_slice)
                        .map_err(|e| format!("{id}: decode compressed schema ({codec}): {e}"))?;
                    &decoded_buf
                } else {
                    old_slice
                };
                if header_bytes.saturating_add(trailer_bytes) > uncomp_slice.len() {
                    return Err(format!(
                        "entry {id:?} framing exceeds slice length {}",
                        uncomp_slice.len()
                    ));
                }
                let body = &uncomp_slice[header_bytes..uncomp_slice.len() - trailer_bytes];
                let input_text = std::str::from_utf8(&raw_input)
                    .map_err(|e| format!("read {}: {e}", input.display()))?;
                let input_json: serde_json::Value = serde_json::from_str(input_text)
                    .map_err(|e| format!("parse {}: {e}", input.display()))?;
                let patched_body = patch_schema_json(&schema_val, body, &input_json)
                    .map_err(|e| format!("{id}: {e}"))?;
                verify_schema_data(&schema_val, &patched_body)
                    .map_err(|e| format!("{id}: post-patch verification failed: {e}"))?;
                let mut framed = Vec::with_capacity(
                    header_bytes + patched_body.len() + trailer_bytes,
                );
                framed.extend_from_slice(&uncomp_slice[..header_bytes]);
                framed.extend_from_slice(&patched_body);
                framed.extend_from_slice(&uncomp_slice[uncomp_slice.len() - trailer_bytes..]);
                if let Some(codec) = compressed_codec {
                    encode_compressed_slice(codec, &framed)
                        .map_err(|e| format!("{id}: recompress schema ({codec}): {e}"))?
                } else {
                    framed
                }
            } else {
                raw_input
            };

            let capacity = entry
                .reserved_capacity
                .map(|c| c as usize)
                .unwrap_or(size)
                .max(size);
            let explicit_pointer_offsets = if !entry.references.is_empty()
                && entry.references.iter().all(|r| r.width == 4)
            {
                Some(entry.references.iter().map(|r| r.at as usize).collect())
            } else {
                None
            };
            let opts = ExtentReplaceOptions {
                allow_relocate,
                explicit_pointer_offsets,
                ..ExtentReplaceOptions::default()
            };

            let mut rom_out = rom_bytes.clone();
            let rep = replace_extent_in_rom(&mut rom_out, off, capacity, &new_bytes, opts)
                .map_err(|e| format!("replace extent {id:?}: {e}"))?;

            if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
            }
            fs::write(&output, &rom_out)
                .map_err(|e| format!("write {}: {e}", output.display()))?;

            if as_json {
                let summary = serde_json::json!({
                    "id": id,
                    "format_id": entry.format_id,
                    "original_offset": rep.original_offset,
                    "written_offset": rep.written_offset,
                    "written_bytes": rep.written_bytes,
                    "relocated": rep.relocated,
                    "patched_pointers": rep.patched_pointers,
                    "output": output.display().to_string(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Replaced {} ({} bytes at 0x{:08X}, relocated={}, patched_pointers={}) -> {}",
                    id,
                    rep.written_bytes,
                    rep.written_offset,
                    rep.relocated,
                    rep.patched_pointers,
                    output.display()
                );
            }
            Ok(())
        }
        AssetsCommands::ReplaceBatch {
            rom,
            map,
            spec,
            output,
            ips: ips_out,
            map_out,
            allocate,
            allow_overlap,
            allow_relocate,
            force,
        } => {
            check_file_overwrite(&output, force)?;
            if let Some(ref p) = ips_out {
                check_file_overwrite(p, force)?;
            }
            if let Some(ref p) = map_out {
                check_file_overwrite(p, force)?;
            }

            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let asset_map = read_asset_map(&map)?;
            let spec_text =
                fs::read_to_string(&spec).map_err(|e| format!("read {}: {e}", spec.display()))?;
            let parsed_spec: BatchSpec = serde_json::from_str(&spec_text)
                .map_err(|e| format!("parse batch spec {}: {e}", spec.display()))?;
            let spec_dir = spec.parent().unwrap_or_else(|| Path::new(""));

            let resolve_rel = |raw: &str| -> PathBuf {
                let p = PathBuf::from(raw);
                if p.is_relative() && !spec_dir.as_os_str().is_empty() {
                    spec_dir.join(p)
                } else {
                    p
                }
            };

            let (spec_reps, spec_mods, order, spec_allow_overlap) = match parsed_spec {
                BatchSpec::List(list) => (list, Vec::new(), BatchOrder::CodeModsFirst, false),
                BatchSpec::Wrapped {
                    replacements,
                    code_mods,
                    order,
                    allow_overlap,
                } => (replacements, code_mods, order, allow_overlap),
            };
            let effective_allow_overlap = allow_overlap || spec_allow_overlap;

            let mut resolved_mods = Vec::with_capacity(spec_mods.len());
            for (idx, cm) in spec_mods.into_iter().enumerate() {
                match cm {
                    CodeModSpec::Raw {
                        label,
                        offset,
                        bytes,
                        expected,
                    } => {
                        let off = usize::try_from(offset.0)
                            .map_err(|_| format!("code_mod[{idx}]: offset overflow"))?;
                        resolved_mods.push(CodeMod::Raw {
                            label: label.unwrap_or_else(|| format!("code_mod[{idx}]")),
                            offset: off,
                            bytes,
                            expected,
                        });
                    }
                    CodeModSpec::Patch { label, patch } => {
                        let patch_path = resolve_rel(&patch);
                        let patch_bytes = fs::read(&patch_path)
                            .map_err(|e| format!("read patch {}: {e}", patch_path.display()))?;
                        resolved_mods.push(CodeMod::Patch {
                            label: label.unwrap_or_else(|| patch.clone()),
                            patch_bytes,
                        });
                    }
                }
            }

            let mut resolved_reps = Vec::with_capacity(spec_reps.len());
            for item in spec_reps {
                let entry = asset_map
                    .entries
                    .iter()
                    .find(|e| e.id == item.id)
                    .ok_or_else(|| format!("entry {:?} not found in asset map", item.id))?;
                let in_path = resolve_rel(&item.input);
                let raw = fs::read(&in_path)
                    .map_err(|e| format!("read {}: {e}", in_path.display()))?;
                let looks_like_image = raw.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10])
                    || (raw.len() >= 2 && &raw[..2] == b"P6");
                let input = if looks_like_image && is_tilemap_entry(entry) {
                    let img = decode_image_rgba(&raw)
                        .map_err(|e| format!("decode image {}: {e}", in_path.display()))?;
                    BatchReplaceInput::Image(img)
                } else if let Some(bundle) = detect_strings_bundle(&in_path, &raw)? {
                    let base_dir = in_path.parent().map(|p| p.to_path_buf());
                    BatchReplaceInput::Strings { bundle, base_dir }
                } else if is_schema_entry(entry) {
                    let text = std::str::from_utf8(&raw)
                        .map_err(|e| format!("read {}: {e}", in_path.display()))?;
                    let val: serde_json::Value = serde_json::from_str(text)
                        .map_err(|e| format!("parse {}: {e}", in_path.display()))?;
                    BatchReplaceInput::Json(val)
                } else {
                    BatchReplaceInput::Bytes(raw)
                };
                resolved_reps.push(BatchReplacement { id: item.id, input });
            }

            let outcome = replace_batch_with_code_mods(
                &rom_bytes,
                &asset_map,
                &resolved_reps,
                &resolved_mods,
                order,
                &BatchReplaceOptions {
                    allocate,
                    allow_overlap: effective_allow_overlap,
                    allow_relocate,
                },
            )?;

            if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
            }
            fs::write(&output, &outcome.rom)
                .map_err(|e| format!("write {}: {e}", output.display()))?;

            if let Some(ref ips_path) = ips_out {
                let ips_bytes = ips::create(&rom_bytes, &outcome.rom)
                    .map_err(|e| format!("create IPS patch: {e}"))?;
                if let Some(parent) = ips_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(ips_path, &ips_bytes)
                    .map_err(|e| format!("write {}: {e}", ips_path.display()))?;
            }

            if let Some(ref map_out_path) = map_out {
                let map_json = serde_json::to_string_pretty(&outcome.map)
                    .map_err(|e| format!("serialize updated map: {e}"))?;
                if let Some(parent) = map_out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(map_out_path, &map_json)
                    .map_err(|e| format!("write {}: {e}", map_out_path.display()))?;
            }

            if as_json {
                let receipt = serde_json::json!({
                    "rom": rom.display().to_string(),
                    "output": output.display().to_string(),
                    "bytes": outcome.rom.len(),
                    "checksum": outcome.checksum,
                    "checksum_hex": format!("0x{:02X}", outcome.checksum),
                    "order": order,
                    "allow_overlap": effective_allow_overlap,
                    "allocate": allocate,
                    "approximated_pixels": outcome.approximated_pixels,
                    "entries": outcome.entries,
                    "code_mods_applied": outcome.code_mods_applied,
                    "actions": outcome.actions,
                    "ips_output": ips_out.as_ref().map(|p| p.display().to_string()),
                    "map_output": map_out.as_ref().map(|p| p.display().to_string()),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&receipt).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Batch replaced {} asset(s) and {} code mod(s) (checksum 0x{:02X}) -> {}",
                    outcome.entries.len(),
                    outcome.code_mods_applied.len(),
                    outcome.checksum,
                    output.display()
                );
                for action in &outcome.actions {
                    println!("  - {action}");
                }
            }
            Ok(())
        }
        AssetsCommands::Strings {
            rom,
            map,
            id,
            table,
            terminator,
            output,
            force,
        } => {
            if let Some(ref out_path) = output {
                check_file_overwrite(out_path, force)?;
            }
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let asset_map = read_asset_map(&map)?;
            let entry = asset_map
                .entries
                .iter()
                .find(|e| e.id == id)
                .ok_or_else(|| format!("entry {id:?} not found in asset map"))?;
            let off = entry
                .offset
                .ok_or_else(|| format!("entry {id:?} is missing offset"))?
                as usize;
            let size = entry.size as usize;
            let end = off
                .checked_add(size)
                .filter(|&e| e <= rom_bytes.len())
                .ok_or_else(|| format!("entry {id:?} out of ROM bounds"))?;
            let raw_slice = &rom_bytes[off..end];

            let (payload, entry_rom_offset) = match entry.format_id.as_deref() {
                Some(fmt) if fmt.starts_with("compress.") => {
                    let decoded = decode_compressed_slice(fmt, raw_slice)
                        .map_err(|e| format!("{id}: decompress {fmt}: {e}"))?;
                    (decoded, None)
                }
                _ => (raw_slice.to_vec(), Some(off)),
            };

            let table_from_map = entry
                .mapping
                .as_ref()
                .and_then(|m| m.params.as_ref())
                .and_then(|p| {
                    p.get("table")
                        .or_else(|| p.get("charmap"))
                        .and_then(asset_value_as_str)
                });
            let effective_table = table.as_deref().or(table_from_map);
            let map_dir = map.parent();
            let (charmap, table_label) = load_charmap_spec(effective_table, map_dir)?;

            let term_override = match terminator.as_deref() {
                Some(spec) => Some(parse_terminator_hex(spec)?),
                None => None,
            };

            let bundle = extract_strings_bundle(
                &id,
                &payload,
                entry_rom_offset,
                &charmap,
                &table_label,
                term_override.as_deref(),
            )?;

            let json_text = serde_json::to_string_pretty(&bundle)
                .map_err(|e| format!("serialize strings bundle: {e}"))?;

            if let Some(out_path) = output {
                if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                fs::write(&out_path, &json_text)
                    .map_err(|e| format!("write {}: {e}", out_path.display()))?;
                if as_json {
                    let receipt = serde_json::json!({
                        "schema": bundle.schema,
                        "entry_id": bundle.entry_id,
                        "table": bundle.table,
                        "terminator": bundle.terminator,
                        "entry_offset": bundle.entry_offset,
                        "entry_size": bundle.entry_size,
                        "string_count": bundle.strings.len(),
                        "output": out_path.display().to_string(),
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&receipt).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "Extracted {} string(s) from {} (table={}, terminator=0x{}) -> {}",
                        bundle.strings.len(),
                        bundle.entry_id,
                        bundle.table,
                        bundle.terminator,
                        out_path.display()
                    );
                }
            } else {
                println!("{json_text}");
            }
            Ok(())
        }
        AssetsCommands::TileUsage { rom, map, id } => {
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let asset_map = read_asset_map(&map)?;
            let report = tile_usage(&rom_bytes, &asset_map, &id)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Tile usage for {} ({}x{}, {} cells):",
                    report.id, report.width, report.height, report.total_cells
                );
                println!(
                    "  Distinct tiles: {} ({} shared, {} unique)",
                    report.distinct_tiles, report.shared_count, report.unique_count
                );
                for s in &report.shared_tiles {
                    println!("  Shared tile {}: {} cells", s.tile, s.count);
                }
            }
            Ok(())
        }
    }
}
