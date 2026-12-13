//! Build-time minification and raw-DEFLATE compression of embedded GBA save definitions.
//!
//! Reads every `data/*.json` definition, extracts compact static summary metadata,
//! minifies the JSON, and compresses each entry with `formatkit-codec`'s raw RFC 1951
//! DEFLATE encoder into `$OUT_DIR/defs/{i}.deflate`.

#![forbid(unsafe_code)]

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=data");

    let mut paths: Vec<PathBuf> = fs::read_dir("data")
        .expect("read crates/gba-saves/data directory")
        .map(|entry| entry.expect("save definition dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    let defs_dir = out_dir.join("defs");
    fs::create_dir_all(&defs_dir).expect("create $OUT_DIR/defs directory");

    let mut summaries_code = String::from("const DEFINITION_SUMMARIES: &[SaveSummary] = &[\n");
    let mut blobs_code = String::from("const DEFINITION_BLOBS: &[(&[u8], usize)] = &[\n");

    for (index, path) in paths.iter().enumerate() {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("read save definition {}: {e}", path.display()));
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("parse save definition {}: {e}", path.display()));

        let id = parsed["id"]
            .as_str()
            .unwrap_or_else(|| panic!("missing string `id` in {}", path.display()));
        let game_code = parsed["game_code"]
            .as_str()
            .unwrap_or_else(|| panic!("missing string `game_code` in {}", path.display()));
        let title = parsed["title"]
            .as_str()
            .unwrap_or_else(|| panic!("missing string `title` in {}", path.display()));
        let media = parsed["media"]
            .as_str()
            .unwrap_or_else(|| panic!("missing string `media` in {}", path.display()));
        let size_bytes = parsed["size_bytes"]
            .as_u64()
            .unwrap_or_else(|| panic!("missing integer `size_bytes` in {}", path.display()))
            as usize;
        let has_checksums = parsed["checksums"]
            .as_array()
            .is_some_and(|arr| !arr.is_empty());
        let field_count = parsed["fields"].as_array().map_or(0, Vec::len);

        summaries_code.push_str(&format!(
            "    SaveSummary {{ id: {id:?}, game_code: {game_code:?}, title: {title:?}, media: {media:?}, size_bytes: {size_bytes}, has_checksums: {has_checksums}, field_count: {field_count} }},\n"
        ));

        let minified = serde_json::to_vec(&parsed)
            .unwrap_or_else(|e| panic!("minify save definition {}: {e}", path.display()));
        let uncompressed_len = minified.len();
        let compressed = formatkit_codec::deflate::deflate_compress(&minified);
        let blob_name = format!("{index}.deflate");
        fs::write(defs_dir.join(&blob_name), compressed)
            .unwrap_or_else(|e| panic!("write compressed blob {blob_name}: {e}"));

        blobs_code.push_str(&format!(
            "    (include_bytes!(concat!(env!(\"OUT_DIR\"), \"/defs/{blob_name}\")), {uncompressed_len}),\n"
        ));
    }

    summaries_code.push_str("];\n");
    blobs_code.push_str("];\n");

    let mut rust = format!("const DEFINITION_COUNT: usize = {};\n", paths.len());
    rust.push_str(&summaries_code);
    rust.push_str(&blobs_code);

    fs::write(out_dir.join("definitions.rs"), rust).expect("write generated definitions.rs");
}
