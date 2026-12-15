//! CLI subcommands for `formatkit.schema/1` binary schema inspection,
//! verification, round-trip patching (`gbakit schema ...`), and exporting
//! embedded GBA save definitions (`gbakit save export-schema ...`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use formatkit_schema::{self, FieldEdit, SchemaDoc};
use gbakit::save::GbaSchemaHooks;
use gbakit::schema_csv::{
    doc_to_csv, parse_edit_value_for_schema, parse_edits_csv, value_to_csv_cell,
};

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
        /// Overwrite the output file if it already exists
        #[arg(long = "force")]
        force: bool,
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
            force,
        } => {
            if set.is_empty() && csv.is_none() {
                return Err(
                    "usage: `gbakit schema patch <input> --schema <schema.json> (--set <path=val>... | --csv <edits.csv>) -o <output> [--force]`".into(),
                );
            }
            crate::check_file_overwrite(&output, force)?;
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
