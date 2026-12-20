//! Clean-room registry of verified Game Boy Advance save-format definitions.
//!
//! All definitions are minified and raw-DEFLATE compressed at build time via
//! `build.rs` and inflated on demand with per-entry `OnceLock` caching.

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use formatkit_core::{Error, Result};
use gbakit_save::SaveDefinition;

/// Compact static metadata summary for an embedded save definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveSummary {
    /// Unique save-definition identifier (lowercase game code or slug).
    pub id: &'static str,
    /// 4-character GBA game code (e.g. `"AHRE"`).
    pub game_code: &'static str,
    /// Human-readable game title.
    pub title: &'static str,
    /// Save media string (e.g. `"eeprom512"`, `"sram32k"`, `"flash64k"`).
    pub media: &'static str,
    /// Save image size in bytes.
    pub size_bytes: usize,
    /// Whether this definition declares one or more checksums.
    pub has_checksums: bool,
    /// Number of declared fields.
    pub field_count: usize,
}

include!(concat!(env!("OUT_DIR"), "/definitions.rs"));

/// Return the total count of embedded save format definitions.
pub const fn count() -> usize {
    DEFINITION_COUNT
}

/// Return compact static metadata summaries for all embedded save definitions
/// without inflating or parsing any JSON payloads.
pub const fn summaries() -> &'static [SaveSummary] {
    DEFINITION_SUMMARIES
}

/// Return all embedded save-definition IDs.
pub fn list_ids() -> Vec<&'static str> {
    DEFINITION_SUMMARIES.iter().map(|s| s.id).collect()
}

/// Return all embedded 4-character GBA game codes.
pub fn list_game_codes() -> Vec<&'static str> {
    DEFINITION_SUMMARIES.iter().map(|s| s.game_code).collect()
}

fn definition_cache() -> &'static [OnceLock<SaveDefinition>] {
    static CACHE: OnceLock<Box<[OnceLock<SaveDefinition>]>> = OnceLock::new();
    CACHE.get_or_init(|| {
        (0..DEFINITION_COUNT)
            .map(|_| OnceLock::new())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    })
}

fn inflate_and_parse(index: usize) -> Result<SaveDefinition> {
    let (compressed, uncompressed_len) = DEFINITION_BLOBS[index];
    let raw = formatkit_codec::inflate::inflate_with_limit(compressed, uncompressed_len)?;
    let json = std::str::from_utf8(&raw).map_err(|e| {
        Error::Malformed(format!(
            "embedded save definition #{index} is not valid UTF-8: {e}"
        ))
    })?;
    SaveDefinition::from_json(json)
}

fn load_by_index(index: usize) -> Result<SaveDefinition> {
    let slot = &definition_cache()[index];
    if let Some(def) = slot.get() {
        return Ok(def.clone());
    }
    let parsed = inflate_and_parse(index)?;
    Ok(slot.get_or_init(|| parsed).clone())
}

/// Parse and return every embedded [`SaveDefinition`].
pub fn all() -> Result<Vec<SaveDefinition>> {
    (0..DEFINITION_COUNT).map(load_by_index).collect()
}

/// Look up an embedded [`SaveDefinition`] by `id` or 4-character `game_code`
/// (case-insensitive). If no exact match is found, falls back to a 3-character
/// family prefix match.
pub fn find(id_or_game_code: &str) -> Result<Option<SaveDefinition>> {
    let needle = id_or_game_code.trim();
    for (i, summary) in DEFINITION_SUMMARIES.iter().enumerate() {
        if summary.id.eq_ignore_ascii_case(needle)
            || summary.game_code.eq_ignore_ascii_case(needle)
        {
            return Ok(Some(load_by_index(i)?));
        }
    }
    if needle.is_ascii() && needle.len() >= 3 {
        let prefix = &needle[..3];
        for (i, summary) in DEFINITION_SUMMARIES.iter().enumerate() {
            if summary
                .game_code
                .get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            {
                return Ok(Some(load_by_index(i)?));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gbakit_save::{decode_save, fix_checksums, verify_save};

    #[test]
    fn all_embedded_definitions_parse_and_validate() {
        let defs = all().expect("all embedded JSON definitions must parse and validate");
        assert_eq!(defs.len(), count());
        assert_eq!(defs.len(), 1451);
        assert_eq!(summaries().len(), 1451);
    }

    #[test]
    fn lookup_by_game_code_and_id_case_insensitive() {
        let by_upper = find("AHRE").unwrap().expect("found AHRE");
        let by_lower = find("ahre").unwrap().expect("found ahre");
        assert_eq!(by_upper, by_lower);
        let by_family = find("AHR").unwrap().expect("found by family prefix AHR");
        assert_eq!(by_upper, by_family);
        assert!(find("ZZZZ").unwrap().is_none());
        // Non-ASCII UTF-8 input must never panic on byte-index slicing
        assert!(find("日本語").unwrap().is_none());
        assert!(find("éé").unwrap().is_none());
    }

    #[test]
    fn synthetic_round_trip_for_every_embedded_definition() {
        for def in all().unwrap() {
            let mut buf = vec![0x33u8; def.size_bytes];
            for sig in &def.magic_signatures {
                buf[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
            }
            def.encode_from_logical(&mut buf);
            fix_checksums(&def, &mut buf)
                .unwrap_or_else(|e| panic!("fix_checksums failed for {}: {e}", def.id));
            let report = verify_save(&def, &buf)
                .unwrap_or_else(|e| panic!("verify_save failed for {}: {e}", def.id));
            assert!(
                report.valid,
                "synthetic save for {} failed verification: {:?}",
                def.id, report
            );
            let decoded = decode_save(&def, &buf)
                .unwrap_or_else(|e| panic!("decode_save failed for {}: {e}", def.id));
            assert_eq!(decoded.fields.len(), def.fields.len());
        }
    }
}
