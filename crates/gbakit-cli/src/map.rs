//! CLI subcommands for declarative ROM asset maps (`formatkit.asset-map.v1`)
//! and map-driven asset export (`gbakit map ...`, `gbakit assets export ...`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use gbakit::asset_map::{
    export_assets_with_map, generate_asset_map, render_asset_map_markdown, verify_asset_map,
    AssetMap, GenerateOptions,
};
use gbakit::rom::{replace_extent_in_rom, ExtentReplaceOptions};
use gbakit::schema_data::{
    decode_schema_json, patch_schema_json, verify_schema_data, FORMAT_ID_DATA_SCHEMA,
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
    },
    /// Replace a mapped asset in a ROM (supports byte-preserving gba.data.schema JSON patching)
    Replace {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Path to the formatkit.asset-map.v1 JSON file
        #[arg(long = "asset-map")]
        asset_map: PathBuf,
        /// Entry ID in the asset map to replace
        #[arg(long = "id")]
        id: String,
        /// Replacement input file (JSON edit list or decoded JSON tree for gba.data.schema, or raw binary)
        #[arg(long = "input")]
        input: PathBuf,
        /// Output path for the patched GBA ROM
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Allow relocating the replaced extent into ROM free space if resized
        #[arg(long = "allow-relocate")]
        allow_relocate: bool,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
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
        } => {
            let rom_bytes =
                fs::read(&rom).map_err(|e| format!("read {}: {e}", rom.display()))?;
            let map = match asset_map {
                Some(ref p) => read_asset_map(p)?,
                None => generate_asset_map(&rom_bytes, &GenerateOptions::default(), None),
            };
            let report = export_assets_with_map(&rom_bytes, &map, &output, force)?;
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

                if entry.format_id.as_deref() == Some(FORMAT_ID_DATA_SCHEMA) {
                    let params = entry
                        .mapping
                        .as_ref()
                        .and_then(|m| m.params.as_ref())
                        .ok_or_else(|| {
                            format!(
                                "entry {target_id:?} ({FORMAT_ID_DATA_SCHEMA}) requires mapping.params.schema"
                            )
                        })?;
                    let schema_val = params.get("schema").ok_or_else(|| {
                        format!(
                            "entry {target_id:?} ({FORMAT_ID_DATA_SCHEMA}) requires mapping.params.schema"
                        )
                    })?;
                    let header_bytes = params
                        .get("header_bytes")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize;
                    let trailer_bytes = params
                        .get("trailer_bytes")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize;
                    if header_bytes.saturating_add(trailer_bytes) > slice.len() {
                        return Err(format!(
                            "entry {target_id:?} framing exceeds slice length {}",
                            slice.len()
                        ));
                    }
                    let body = &slice[header_bytes..slice.len() - trailer_bytes];
                    let (schema_id, value, claimed_bytes) = decode_schema_json(schema_val, body)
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

            let new_bytes: Vec<u8> = if entry.format_id.as_deref() == Some(FORMAT_ID_DATA_SCHEMA) {
                let params = entry
                    .mapping
                    .as_ref()
                    .and_then(|m| m.params.as_ref())
                    .ok_or_else(|| {
                        format!(
                            "entry {id:?} ({FORMAT_ID_DATA_SCHEMA}) requires mapping.params.schema"
                        )
                    })?;
                let schema_val = params.get("schema").ok_or_else(|| {
                    format!(
                        "entry {id:?} ({FORMAT_ID_DATA_SCHEMA}) requires mapping.params.schema"
                    )
                })?;
                let header_bytes = params
                    .get("header_bytes")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
                let trailer_bytes = params
                    .get("trailer_bytes")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
                if header_bytes.saturating_add(trailer_bytes) > old_slice.len() {
                    return Err(format!(
                        "entry {id:?} framing exceeds slice length {}",
                        old_slice.len()
                    ));
                }
                let body = &old_slice[header_bytes..old_slice.len() - trailer_bytes];
                let input_text = fs::read_to_string(&input)
                    .map_err(|e| format!("read {}: {e}", input.display()))?;
                let input_json: serde_json::Value = serde_json::from_str(&input_text)
                    .map_err(|e| format!("parse {}: {e}", input.display()))?;
                let patched_body = patch_schema_json(schema_val, body, &input_json)
                    .map_err(|e| format!("{id}: {e}"))?;
                verify_schema_data(schema_val, &patched_body)
                    .map_err(|e| format!("{id}: post-patch verification failed: {e}"))?;
                let mut framed = Vec::with_capacity(
                    header_bytes + patched_body.len() + trailer_bytes,
                );
                framed.extend_from_slice(&old_slice[..header_bytes]);
                framed.extend_from_slice(&patched_body);
                framed.extend_from_slice(&old_slice[old_slice.len() - trailer_bytes..]);
                framed
            } else {
                fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?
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
    }
}
