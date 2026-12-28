#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;

/// Fallback count used when `../../capabilities.json` is absent (e.g., inside a crates.io tarball).
const FALLBACK_REGISTERED_FORMAT_COUNT: usize = 305;

/// Count registered formats in the workspace-root `capabilities.json` manifest
/// (`"formats": [ { "id": ... }, ... ]`) without requiring extra build dependencies.
fn count_registered_formats() -> usize {
    let manifest_path = Path::new("../../capabilities.json");
    let Ok(contents) = fs::read_to_string(manifest_path) else {
        return FALLBACK_REGISTERED_FORMAT_COUNT;
    };
    let Some(formats_idx) = contents.find("\"formats\"") else {
        return FALLBACK_REGISTERED_FORMAT_COUNT;
    };
    let rest = &contents[formats_idx..];
    let Some(arr_start) = rest.find('[') else {
        return FALLBACK_REGISTERED_FORMAT_COUNT;
    };
    // Find matching closing bracket of the "formats" array (tracking nesting & strings).
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut arr_end = None;
    for (i, &b) in bytes.iter().enumerate().skip(arr_start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    arr_end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(end_idx) = arr_end else {
        return FALLBACK_REGISTERED_FORMAT_COUNT;
    };
    let array_slice = &rest[arr_start..=end_idx];
    // Each format entry object has one top-level `"id":` field.
    let count = array_slice.matches("\"id\":").count();
    if count == 0 {
        FALLBACK_REGISTERED_FORMAT_COUNT
    } else {
        count
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../../capabilities.json");
    let count = count_registered_formats();
    println!("cargo:rustc-env=GBAKIT_REGISTERED_FORMAT_COUNT={count}");
}
