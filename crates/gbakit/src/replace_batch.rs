//! Atomic batch replacement (`gbakit assets replace-batch`) and GBA tilemap
//! usage auditing / shared-tile allocation (`gbakit assets tile-usage`, `--allocate`).
//!
//! Combines `code_mods` (raw hex hunks with expected-byte guards + IPS/BPS patches
//! with base-ROM diff-splicing) and declarative asset `replacements` (schema JSON,
//! tilemap PNG with optional `--allocate`, or raw binary) in one atomic pass with
//! byte-range collision detection and a single GBA header complement checksum
//! recompute (`0xBD`) at the end.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use formatkit_patch::bps::BpsSpliceOptions;
use formatkit_patch::ips::{ApplyOptions as IpsApplyOptions, Patch as IpsPatch};
use formatkit_pixel::{nearest_palette_index, PaletteDistanceMetric};
use gba_compress::{decode_huffman, decode_lz77, decode_rle, DEFAULT_MAX_OUTPUT};
use gba_gfx::replace::{compress_gfx, detect_stream_at, GfxCompression};
use gba_gfx::{
    decode_palette, decode_tile_4bpp, decode_tile_8bpp, encode_tile_4bpp,
    screen_block_entry_index, Image, ScrEntry,
};
use gba_patches::{detect_format, BpsPatch, PatchFormat, MAX_PATCH_OUTPUT_BYTES};
use gba_rom::{
    fix_header_checksum, replace_extent_in_rom, ExtentReplaceOptions, HEADER_SIZE,
};
use serde::{Deserialize, Serialize};

use crate::asset_map::{
    asset_value_as_str, asset_value_as_u64, decode_compressed_slice, encode_compressed_slice,
    is_schema_entry, schema_entry_params, sha256_hex, AssetEntry, AssetMap, AssetMapValue,
    MappingKind,
};
use crate::schema_data::{patch_schema_json, verify_schema_data};
use crate::strings_bundle::{patch_strings_bundle, StringsBundle};

/// GBA header complement checksum byte offset (`0xBD`).
const GBA_CHECKSUM_OFFSET: usize = 0xBD;

/// Deterministic execution order when a batch contains both `code_mods` and `replacements`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BatchOrder {
    /// Apply `code_mods` before asset `replacements` (default).
    #[default]
    CodeModsFirst,
    /// Apply asset `replacements` before `code_mods`.
    ReplacementsFirst,
}

/// JSON specification for `gbakit assets replace-batch` (array form or wrapped object form).
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "BatchSpecRaw")]
pub enum BatchSpec {
    List(Vec<BatchSpecEntry>),
    Wrapped {
        replacements: Vec<BatchSpecEntry>,
        code_mods: Vec<CodeModSpec>,
        order: BatchOrder,
        allow_overlap: bool,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum BatchSpecRaw {
    List(Vec<BatchSpecEntry>),
    Wrapped {
        #[serde(default)]
        replacements: Vec<BatchSpecEntry>,
        #[serde(default, alias = "patches", alias = "hunks")]
        code_mods: Vec<CodeModSpec>,
        #[serde(default)]
        order: BatchOrder,
        #[serde(default)]
        allow_overlap: bool,
    },
}

impl TryFrom<BatchSpecRaw> for BatchSpec {
    type Error = String;

    fn try_from(raw: BatchSpecRaw) -> Result<Self, Self::Error> {
        match raw {
            BatchSpecRaw::List(list) => Ok(Self::List(list)),
            BatchSpecRaw::Wrapped {
                replacements,
                code_mods,
                order,
                allow_overlap,
            } => {
                if replacements.is_empty() && code_mods.is_empty() {
                    return Err(
                        "wrapped batch spec specifies neither replacements nor code_mods \
                         (expected \"replacements\" and/or \"code_mods\" / \"patches\" / \"hunks\")"
                            .into(),
                    );
                }
                Ok(Self::Wrapped {
                    replacements,
                    code_mods,
                    order,
                    allow_overlap,
                })
            }
        }
    }
}

/// One asset replacement entry in a [`BatchSpec`].
#[derive(Debug, Clone, Deserialize)]
pub struct BatchSpecEntry {
    pub id: String,
    #[serde(alias = "from")]
    pub input: String,
}

/// Integer offset that accepts decimal JSON numbers or `"0x..."` hex strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetSpec(pub u64);

impl<'de> Deserialize<'de> for OffsetSpec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Int(u64),
            Str(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Int(v) => Ok(Self(v)),
            Raw::Str(s) => {
                let trimmed = s.trim();
                let parsed = if let Some(hex) = trimmed
                    .strip_prefix("0x")
                    .or_else(|| trimmed.strip_prefix("0X"))
                {
                    u64::from_str_radix(hex, 16)
                } else {
                    trimmed.parse::<u64>()
                };
                parsed.map(Self).map_err(serde::de::Error::custom)
            }
        }
    }
}

/// One code modification entry in a [`BatchSpec`].
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum CodeModSpec {
    /// Raw byte hunk at an explicit ROM offset, with an optional expected-bytes guard.
    Raw {
        #[serde(default, alias = "name")]
        label: Option<String>,
        offset: OffsetSpec,
        #[serde(deserialize_with = "deserialize_hex_or_bytes")]
        bytes: Vec<u8>,
        #[serde(default, deserialize_with = "deserialize_opt_hex_or_bytes")]
        expected: Option<Vec<u8>>,
    },
    /// External `.ips` or `.bps` patch file path.
    Patch {
        #[serde(default, alias = "name")]
        label: Option<String>,
        patch: String,
    },
}

/// Parse a hex string (with optional spaces, tabs, newlines, commas, underscores, or `0x`
/// prefixes) into bytes.
pub fn parse_hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    let mut digits = String::with_capacity(s.len());
    for token in s.split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '_') {
        if token.is_empty() {
            continue;
        }
        let body = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token);
        if !body.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid hex token {token:?}"));
        }
        digits.push_str(body);
    }
    if !digits.len().is_multiple_of(2) {
        return Err(format!(
            "hex byte string must have an even number of hex digits (got {})",
            digits.len()
        ));
    }
    let mut out = Vec::with_capacity(digits.len() / 2);
    for pair in digits.as_bytes().as_chunks::<2>().0 {
        let pair_str = std::str::from_utf8(pair).map_err(|_| "invalid hex utf8".to_string())?;
        let byte = u8::from_str_radix(pair_str, 16)
            .map_err(|e| format!("invalid hex byte {pair_str:?}: {e}"))?;
        out.push(byte);
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum HexOrBytes {
    Hex(String),
    Bytes(Vec<u8>),
}

fn deserialize_hex_or_bytes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<u8>, D::Error> {
    match HexOrBytes::deserialize(deserializer)? {
        HexOrBytes::Hex(s) => parse_hex_bytes(&s).map_err(serde::de::Error::custom),
        HexOrBytes::Bytes(b) => Ok(b),
    }
}

fn deserialize_opt_hex_or_bytes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<u8>>, D::Error> {
    match Option::<HexOrBytes>::deserialize(deserializer)? {
        None => Ok(None),
        Some(HexOrBytes::Hex(s)) => parse_hex_bytes(&s)
            .map(Some)
            .map_err(serde::de::Error::custom),
        Some(HexOrBytes::Bytes(b)) => Ok(Some(b)),
    }
}

/// A resolved code modification ready to apply to an in-memory ROM buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeMod {
    /// Raw byte hunk at an explicit ROM offset, with optional expected-byte guard.
    Raw {
        label: String,
        offset: usize,
        bytes: Vec<u8>,
        expected: Option<Vec<u8>>,
    },
    /// Binary `.ips` or `.bps` patch bytes (format auto-detected by magic header).
    Patch { label: String, patch_bytes: Vec<u8> },
}

/// Per-code-mod report recorded by [`replace_batch_with_code_mods`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeModReport {
    pub label: String,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    pub bytes_written: usize,
    pub spans: Vec<(usize, usize)>,
}

/// Replacement input for an asset in a batch.
#[derive(Debug, Clone)]
pub enum BatchReplaceInput {
    /// Decoded RGBA8 image (for tilemap PNG replacement).
    Image(Image),
    /// Structured JSON (for `gba.data.schema` entries).
    Json(serde_json::Value),
    /// Delimited string bundle (`gbakit.strings.v1`, `.strings.json`) with optional base dir
    /// for resolving relative `.tbl` charmap paths.
    Strings {
        bundle: StringsBundle,
        base_dir: Option<std::path::PathBuf>,
    },
    /// Raw binary payload bytes.
    Bytes(Vec<u8>),
}

/// One resolved asset replacement in a batch.
#[derive(Debug, Clone)]
pub struct BatchReplacement {
    pub id: String,
    pub input: BatchReplaceInput,
}

/// Options controlling [`replace_batch_with_code_mods`].
#[derive(Debug, Clone, Copy, Default)]
pub struct BatchReplaceOptions {
    /// Allocate free tile slots when edited tilemap cells diverge on a shared tile.
    pub allocate: bool,
    /// Permit byte-range overlaps between `code_mods`, `replacements`, and the GBA header (`0x00..0xC0`).
    pub allow_overlap: bool,
    /// Allow relocating replaced assets into ROM free space when resized.
    pub allow_relocate: bool,
}

/// Per-asset result recorded by [`replace_batch_with_code_mods`].
#[derive(Debug, Clone, Serialize)]
pub struct BatchReplaceEntry {
    pub id: String,
    pub old_bytes: usize,
    pub new_bytes: usize,
    pub delta_bytes: isize,
    pub written_offset: usize,
    pub relocated: bool,
    pub approximated_pixels: usize,
    pub actions: Vec<String>,
}

/// Aggregate result of [`replace_batch_with_code_mods`].
#[derive(Debug)]
pub struct BatchReplaceOutcome {
    pub rom: Vec<u8>,
    pub map: AssetMap,
    pub entries: Vec<BatchReplaceEntry>,
    pub code_mods_applied: Vec<CodeModReport>,
    pub checksum: u8,
    pub approximated_pixels: usize,
    pub actions: Vec<String>,
}

// -----------------------------------------------------------------------------
// Tile Usage Audit (`gbakit assets tile-usage`) & `--allocate`
// -----------------------------------------------------------------------------

/// Cell coordinate `(col, row)` in a GBA text BG tilemap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TileCellPos {
    pub col: usize,
    pub row: usize,
}

/// Usage summary for one 10-bit tile index referenced by a tilemap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TileUsageEntry {
    pub tile: u16,
    pub count: usize,
    pub cells: Vec<TileCellPos>,
}

/// Shared vs. unique tile audit for a GBA tilemap asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TileUsageReport {
    pub id: String,
    pub width: usize,
    pub height: usize,
    pub total_cells: usize,
    pub distinct_tiles: usize,
    pub shared_count: usize,
    pub unique_count: usize,
    pub shared_tiles: Vec<TileUsageEntry>,
    pub unique_tiles: Vec<TileUsageEntry>,
}

/// Decode a map entry's stored ROM slice into its uncompressed payload bytes,
/// along with the detected GBA BIOS compression codec.
fn decode_entry_payload(
    rom: &[u8],
    entry: &AssetEntry,
) -> Result<(Vec<u8>, GfxCompression, usize, usize), String> {
    let off = entry
        .offset
        .ok_or_else(|| format!("entry {:?} is missing offset", entry.id))? as usize;
    let size = entry.size as usize;
    let end = off
        .checked_add(size)
        .filter(|&e| e <= rom.len())
        .ok_or_else(|| format!("entry {:?} out of ROM bounds", entry.id))?;
    let slice = &rom[off..end];

    let is_bios_compressed = entry
        .format_id
        .as_deref()
        .is_some_and(|f| f.starts_with("compress.bios-"));

    if is_bios_compressed {
        let detected = detect_stream_at(rom, off, DEFAULT_MAX_OUTPUT)
            .map_err(|e| format!("{}: detect BIOS stream: {e}", entry.id))?;
        if let Some(stream) = detected {
            let decoded = match stream.compression {
                GfxCompression::Lz77Vram | GfxCompression::Lz77Wram => {
                    decode_lz77(&rom[off..], DEFAULT_MAX_OUTPUT)
                        .map_err(|e| format!("{}: decode LZ77: {e}", entry.id))?
                        .bytes
                }
                GfxCompression::Rle => decode_rle(&rom[off..], DEFAULT_MAX_OUTPUT)
                    .map_err(|e| format!("{}: decode RLE: {e}", entry.id))?
                    .bytes,
                GfxCompression::Huffman4 | GfxCompression::Huffman8 => {
                    decode_huffman(&rom[off..], DEFAULT_MAX_OUTPUT)
                        .map_err(|e| format!("{}: decode Huffman: {e}", entry.id))?
                        .bytes
                }
                GfxCompression::Raw => slice.to_vec(),
            };
            return Ok((decoded, stream.compression, off, size));
        }
    }
    Ok((slice.to_vec(), GfxCompression::Raw, off, size))
}

fn param_usize(entry: &AssetEntry, key: &str) -> Option<usize> {
    entry
        .mapping
        .as_ref()
        .and_then(|m| m.params.as_ref())
        .and_then(|p| p.get(key))
        .and_then(asset_value_as_u64)
        .map(|n| n as usize)
}

fn infer_tilemap_dims(entry: &AssetEntry, total_entries: usize) -> Result<(usize, usize), String> {
    let w = param_usize(entry, "width");
    let h = param_usize(entry, "height");
    match (w, h) {
        (Some(w), Some(h)) => {
            if w == 0 || h == 0 || w * h > total_entries {
                return Err(format!(
                    "{}: tilemap dimensions {w}x{h} exceed available {total_entries} entries",
                    entry.id
                ));
            }
            Ok((w, h))
        }
        (Some(w), None) if w > 0 && total_entries.is_multiple_of(w) => Ok((w, total_entries / w)),
        (None, Some(h)) if h > 0 && total_entries.is_multiple_of(h) => Ok((total_entries / h, h)),
        _ => match total_entries {
            1024 => Ok((32, 32)),
            2048 => Ok((64, 32)),
            4096 => Ok((64, 64)),
            n if n > 0 => Ok((n, 1)),
            _ => Err(format!("{}: tilemap has zero entries", entry.id)),
        },
    }
}

/// Audit how many tilemap cells reference each 10-bit tile index, separating
/// shared tiles (`count > 1`) from unique tiles (`count == 1`).
pub fn tile_usage(rom: &[u8], map: &AssetMap, id: &str) -> Result<TileUsageReport, String> {
    let entry = map
        .entries
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| format!("entry {id:?} not found in asset map"))?;
    let (decoded, _, _, _) = decode_entry_payload(rom, entry)?;
    if decoded.len() < 2 || !decoded.len().is_multiple_of(2) {
        return Err(format!(
            "{id}: tilemap payload must be a non-empty multiple of 2 bytes (got {})",
            decoded.len()
        ));
    }
    let total_entries = decoded.len() / 2;
    let (width, height) = infer_tilemap_dims(entry, total_entries)?;

    let mut cells_by_tile: BTreeMap<u16, Vec<TileCellPos>> = BTreeMap::new();
    for row in 0..height {
        for col in 0..width {
            let scr_idx = screen_block_entry_index(col, row, width, height);
            let raw = u16::from_le_bytes([decoded[scr_idx * 2], decoded[scr_idx * 2 + 1]]);
            let scr = ScrEntry::from_u16(raw);
            cells_by_tile
                .entry(scr.tile_index)
                .or_default()
                .push(TileCellPos { col, row });
        }
    }

    let total_cells = width * height;
    let distinct_tiles = cells_by_tile.len();
    let mut shared_tiles = Vec::new();
    let mut unique_tiles = Vec::new();
    for (tile, cells) in cells_by_tile {
        let count = cells.len();
        let entry = TileUsageEntry { tile, count, cells };
        if count > 1 {
            shared_tiles.push(entry);
        } else {
            unique_tiles.push(entry);
        }
    }
    shared_tiles.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tile.cmp(&b.tile)));

    Ok(TileUsageReport {
        id: entry.id.clone(),
        width,
        height,
        total_cells,
        distinct_tiles,
        shared_count: shared_tiles.len(),
        unique_count: unique_tiles.len(),
        shared_tiles,
        unique_tiles,
    })
}

/// Returns `true` if `entry` is declared as a GBA tilemap asset in the asset map.
pub fn is_tilemap_entry(entry: &AssetEntry) -> bool {
    let fmt_match = |s: &str| s.contains("tilemap") || s.contains("scr");
    if entry.format_id.as_deref().is_some_and(fmt_match) {
        return true;
    }
    if let Some(m) = &entry.mapping {
        if m.inner_format.as_deref().is_some_and(fmt_match) {
            return true;
        }
        if m.relations.contains_key("tiles") {
            return true;
        }
    }
    false
}

/// Parse declared `free_tiles` ranges from `entry.mapping.params["free_tiles"]`.
///
/// Accepts an array of `{ "first": N, "count": M }`, `[first, count]`, or single integers `N`.
fn parse_free_tiles(entry: &AssetEntry, tile_count: usize) -> Option<Vec<usize>> {
    let val = entry
        .mapping
        .as_ref()?
        .params
        .as_ref()?
        .get("free_tiles")?;
    let AssetMapValue::Array(arr) = val else {
        return None;
    };
    let mut slots = Vec::new();
    for item in arr {
        if let Some(n) = asset_value_as_u64(item) {
            let idx = n as usize;
            if idx < tile_count {
                slots.push(idx);
            }
        } else if let AssetMapValue::Object(obj) = item {
            let first = obj.get("first").and_then(asset_value_as_u64).unwrap_or(0) as usize;
            let count = obj.get("count").and_then(asset_value_as_u64).unwrap_or(0) as usize;
            for idx in first..first.saturating_add(count).min(tile_count) {
                slots.push(idx);
            }
        } else if let AssetMapValue::Array(pair) = item {
            if pair.len() == 2 {
                if let (Some(f), Some(c)) = (
                    asset_value_as_u64(&pair[0]),
                    asset_value_as_u64(&pair[1]),
                ) {
                    let first = f as usize;
                    let count = c as usize;
                    for idx in first..first.saturating_add(count).min(tile_count) {
                        slots.push(idx);
                    }
                }
            }
        }
    }
    Some(slots)
}

/// Remove consumed tile indices from `entry.mapping.params["free_tiles"]` if declared.
fn consume_free_tiles_in_map(map: &mut AssetMap, tileset_id: &str, consumed: &BTreeSet<usize>) {
    if consumed.is_empty() {
        return;
    }
    let Some(entry) = map.entries.iter_mut().find(|e| e.id == tileset_id) else {
        return;
    };
    let Some(params) = entry.mapping.as_mut().and_then(|m| m.params.as_mut()) else {
        return;
    };
    let Some(AssetMapValue::Array(existing)) = params.get("free_tiles") else {
        return;
    };
    let mut remaining: Vec<usize> = Vec::new();
    for item in existing {
        if let Some(n) = asset_value_as_u64(item) {
            let idx = n as usize;
            if !consumed.contains(&idx) {
                remaining.push(idx);
            }
        } else if let AssetMapValue::Object(obj) = item {
            let first = obj.get("first").and_then(asset_value_as_u64).unwrap_or(0) as usize;
            let count = obj.get("count").and_then(asset_value_as_u64).unwrap_or(0) as usize;
            for idx in first..first.saturating_add(count) {
                if !consumed.contains(&idx) {
                    remaining.push(idx);
                }
            }
        }
    }
    remaining.sort_unstable();
    remaining.dedup();
    if remaining.is_empty() {
        params.remove("free_tiles");
    } else {
        // Coalesce into contiguous { "first": ..., "count": ... } ranges.
        let mut ranges = Vec::new();
        let mut start = remaining[0];
        let mut prev = remaining[0];
        let make_range = |first: usize, count: usize| {
            let mut m = BTreeMap::new();
            m.insert("first".to_string(), AssetMapValue::UInt(first as u64));
            m.insert("count".to_string(), AssetMapValue::UInt(count as u64));
            AssetMapValue::Object(m)
        };
        for &idx in &remaining[1..] {
            if idx == prev + 1 {
                prev = idx;
            } else {
                ranges.push(make_range(start, prev - start + 1));
                start = idx;
                prev = idx;
            }
        }
        ranges.push(make_range(start, prev - start + 1));
        params.insert("free_tiles".to_string(), AssetMapValue::Array(ranges));
    }
}

fn is_8bpp_tileset(entry: &AssetEntry) -> bool {
    if param_usize(entry, "bpp") == Some(8) {
        return true;
    }
    if entry
        .format_id
        .as_deref()
        .is_some_and(|f| f.contains("8bpp"))
    {
        return true;
    }
    entry
        .mapping
        .as_ref()
        .and_then(|m| m.inner_format.as_deref())
        .is_some_and(|f| f.contains("8bpp"))
}

fn default_grayscale_palette(colors: usize) -> Vec<[u8; 4]> {
    (0..colors)
        .map(|i| {
            let v = if colors <= 1 {
                0
            } else {
                ((i * 255) / (colors - 1)) as u8
            };
            [v, v, v, 255]
        })
        .collect()
}

/// Result of unrendering an edited tilemap PNG back into updated SCR + tileset payloads.
pub struct TilemapPngEdits {
    pub updated_tilemap_bytes: Option<Vec<u8>>,
    pub tileset_id: String,
    pub updated_tileset_bytes: Option<Vec<u8>>,
    pub approximated_pixels: usize,
    pub allocated: Vec<(usize, Vec<usize>)>,
}

/// Map an edited tilemap PNG back onto its companion tileset (and, with `allocate`,
/// allocate free tile slots and rewrite SCR entries when edited cells diverge on a shared tile).
pub fn unrender_tilemap_png(
    rom: &[u8],
    map: &AssetMap,
    tilemap_id: &str,
    image: &Image,
    allocate: bool,
) -> Result<TilemapPngEdits, String> {
    let tm_entry = map
        .entries
        .iter()
        .find(|e| e.id == tilemap_id)
        .ok_or_else(|| format!("entry {tilemap_id:?} not found in asset map"))?;
    let (mut tm_bytes, _, _, _) = decode_entry_payload(rom, tm_entry)?;
    if tm_bytes.len() < 2 || !tm_bytes.len().is_multiple_of(2) {
        return Err(format!("{tilemap_id}: invalid tilemap byte length"));
    }
    let (width, height) = infer_tilemap_dims(tm_entry, tm_bytes.len() / 2)?;
    if image.width as usize != width * 8 || image.height as usize != height * 8 {
        return Err(format!(
            "{tilemap_id}: image must be {}x{} like the tilemap (got {}x{})",
            width * 8,
            height * 8,
            image.width,
            image.height
        ));
    }

    let tileset_id = tm_entry
        .mapping
        .as_ref()
        .and_then(|m| {
            m.relations
                .get("tiles")
                .and_then(|r| r.first())
                .or_else(|| m.paired_with.as_ref().and_then(|p| p.first()))
        })
        .ok_or_else(|| {
            format!("{tilemap_id}: tilemap entry must declare mapping.relations.tiles")
        })?
        .to_string();

    let ts_entry = map
        .entries
        .iter()
        .find(|e| e.id == tileset_id)
        .ok_or_else(|| format!("{tilemap_id}: companion tileset {tileset_id:?} not found"))?;
    let (mut ts_bytes, _, _, _) = decode_entry_payload(rom, ts_entry)?;
    let is_8bpp = is_8bpp_tileset(ts_entry);
    let bpt = if is_8bpp { 64 } else { 32 };
    if ts_bytes.is_empty() || !ts_bytes.len().is_multiple_of(bpt) {
        return Err(format!(
            "{tileset_id}: tileset length {} is not a multiple of {bpt} bytes",
            ts_bytes.len()
        ));
    }
    let tile_count = ts_bytes.len() / bpt;

    // Resolve palette from tilemap or tileset relations, or fall back to grayscale.
    let pal_id = tm_entry
        .mapping
        .as_ref()
        .and_then(|m| m.relations.get("palette").and_then(|r| r.first()))
        .or_else(|| {
            ts_entry
                .mapping
                .as_ref()
                .and_then(|m| m.relations.get("palette").and_then(|r| r.first()))
        });
    let palette: Vec<[u8; 4]> = if let Some(pid) = pal_id {
        let pal_entry = map
            .entries
            .iter()
            .find(|e| e.id == pid)
            .ok_or_else(|| format!("{tilemap_id}: companion palette {pid:?} not found"))?;
        let (pal_bytes, _, _, _) = decode_entry_payload(rom, pal_entry)?;
        decode_palette(&pal_bytes).map_err(|e| format!("{pid}: decode palette: {e}"))?
    } else {
        default_grayscale_palette(if is_8bpp { 256 } else { 16 })
    };

    // Decode all original tiles.
    let mut orig_tiles: Vec<[u8; 64]> = Vec::with_capacity(tile_count);
    for i in 0..tile_count {
        let tile = if is_8bpp {
            decode_tile_8bpp(&ts_bytes[i * 64..(i + 1) * 64])
        } else {
            decode_tile_4bpp(&ts_bytes[i * 32..(i + 1) * 32])
        }
        .map_err(|e| format!("{tileset_id}: decode tile {i}: {e}"))?;
        orig_tiles.push(tile);
    }

    // Group each cell's quantized 8x8 tile by its referenced tile_index.
    type TileVersion = ([u8; 64], Vec<(usize, usize)>);
    let mut versions: BTreeMap<usize, Vec<TileVersion>> = BTreeMap::new();
    let mut approximated = 0usize;

    for row in 0..height {
        for col in 0..width {
            let scr_idx = screen_block_entry_index(col, row, width, height);
            let raw = u16::from_le_bytes([tm_bytes[scr_idx * 2], tm_bytes[scr_idx * 2 + 1]]);
            let scr = ScrEntry::from_u16(raw);
            let slot = usize::from(scr.tile_index);
            let Some(original) = orig_tiles.get(slot) else {
                continue;
            };

            let pal_slice: &[[u8; 4]] = if is_8bpp {
                &palette
            } else {
                let bank_start = usize::from(scr.palette_bank) * 16;
                if bank_start + 16 <= palette.len() {
                    &palette[bank_start..bank_start + 16]
                } else {
                    &palette[..palette.len().min(16)]
                }
            };

            let mut tile = *original;
            for py in 0..8 {
                for px in 0..8 {
                    let sx = if scr.h_flip { 7 - px } else { px };
                    let sy = if scr.v_flip { 7 - py } else { py };
                    let img_x = col * 8 + px;
                    let img_y = row * 8 + py;
                    let at = (img_y * image.width as usize + img_x) * 4;
                    let rgba = [
                        image.rgba[at],
                        image.rgba[at + 1],
                        image.rgba[at + 2],
                        image.rgba[at + 3],
                    ];
                    let orig_idx = usize::from(original[sy * 8 + sx]);
                    let (chosen, exact) = if let Some(&orig_color) = pal_slice.get(orig_idx) {
                        if orig_color[0] == rgba[0]
                            && orig_color[1] == rgba[1]
                            && orig_color[2] == rgba[2]
                        {
                            (orig_idx as u8, true)
                        } else {
                            let best = nearest_palette_index(
                                rgba,
                                pal_slice,
                                PaletteDistanceMetric::Rgb,
                            )
                            .unwrap_or(0);
                            let is_exact = pal_slice[best][0] == rgba[0]
                                && pal_slice[best][1] == rgba[1]
                                && pal_slice[best][2] == rgba[2];
                            (best as u8, is_exact)
                        }
                    } else {
                        let best = nearest_palette_index(
                            rgba,
                            pal_slice,
                            PaletteDistanceMetric::Rgb,
                        )
                        .unwrap_or(0);
                        (best as u8, false)
                    };
                    if !exact {
                        approximated += 1;
                    }
                    tile[sy * 8 + sx] = chosen;
                }
            }

            let list = versions.entry(slot).or_default();
            match list.iter_mut().find(|(t, _)| *t == tile) {
                Some((_, cells)) => cells.push((col, row)),
                None => list.push((tile, vec![(col, row)])),
            }
        }
    }

    // Build free tile pool: declared `free_tiles` first, else unused slots in `0..tile_count`.
    let used_slots: BTreeSet<usize> = versions.keys().copied().collect();
    let mut free_pool: Vec<usize> = if let Some(declared) = parse_free_tiles(ts_entry, tile_count) {
        declared
            .into_iter()
            .filter(|s| !used_slots.contains(s) && *s < 1024)
            .collect()
    } else {
        (0..tile_count.min(1024))
            .filter(|s| !used_slots.contains(s))
            .collect()
    };
    free_pool.dedup();
    let mut next_free = free_pool.into_iter();

    let mut edited_tiles: BTreeMap<usize, [u8; 64]> = BTreeMap::new();
    let mut tm_changed = false;
    let mut allocated: Vec<(usize, Vec<usize>)> = Vec::new();

    for (slot, mut list) in versions {
        if list.len() > 1 && !allocate {
            let c0 = list[0].1[0];
            let c1 = list[1].1[0];
            return Err(format!(
                "{tilemap_id}: tile {slot} is shared by cells ({},{}) and ({},{}) with different edits; \
                 pass --allocate to allocate free tile slots",
                c0.0, c0.1, c1.0, c1.1
            ));
        }

        let original = orig_tiles.get(slot).copied();
        let keep = list
            .iter()
            .position(|(t, _)| Some(*t) == original)
            .unwrap_or_else(|| {
                (0..list.len())
                    .max_by_key(|&k| (list[k].1.len(), std::cmp::Reverse(k)))
                    .unwrap_or(0)
            });
        let (kept_tile, _) = list.swap_remove(keep);
        edited_tiles.insert(slot, kept_tile);

        for (new_tile, cells) in list {
            let new_slot = next_free.next().ok_or_else(|| {
                format!(
                    "{tilemap_id}: no free tile slot left to allocate for diverging edits on tile {slot} \
                     (cells {cells:?})"
                )
            })?;
            let mut cell_indices = Vec::with_capacity(cells.len());
            for (col, row) in cells {
                let scr_idx = screen_block_entry_index(col, row, width, height);
                let raw = u16::from_le_bytes([tm_bytes[scr_idx * 2], tm_bytes[scr_idx * 2 + 1]]);
                let mut scr = ScrEntry::from_u16(raw);
                scr.tile_index = new_slot as u16;
                tm_bytes[scr_idx * 2..scr_idx * 2 + 2].copy_from_slice(&scr.to_u16().to_le_bytes());
                tm_changed = true;
                cell_indices.push(row * width + col);
            }
            edited_tiles.insert(new_slot, new_tile);
            allocated.push((new_slot, cell_indices));
        }
    }

    let mut ts_changed = false;
    for (slot, tile) in edited_tiles {
        let start = slot * bpt;
        if start + bpt > ts_bytes.len() {
            continue;
        }
        if is_8bpp {
            if ts_bytes[start..start + 64] != tile[..] {
                ts_bytes[start..start + 64].copy_from_slice(&tile);
                ts_changed = true;
            }
        } else {
            let encoded = encode_tile_4bpp(&tile)
                .map_err(|e| format!("{tileset_id}: encode tile {slot}: {e}"))?;
            if ts_bytes[start..start + 32] != encoded[..] {
                ts_bytes[start..start + 32].copy_from_slice(&encoded);
                ts_changed = true;
            }
        }
    }

    Ok(TilemapPngEdits {
        updated_tilemap_bytes: tm_changed.then_some(tm_bytes),
        tileset_id,
        updated_tileset_bytes: ts_changed.then_some(ts_bytes),
        approximated_pixels: approximated,
        allocated,
    })
}

// -----------------------------------------------------------------------------
// Code Mods, Collision Detection, BPS Base-ROM Splice & Atomic Batch Replace
// -----------------------------------------------------------------------------

fn fmt_hex_preview(bytes: &[u8]) -> String {
    const MAX_PREVIEW: usize = 16;
    let shown = bytes.len().min(MAX_PREVIEW);
    let mut s = bytes[..shown]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    if bytes.len() > MAX_PREVIEW {
        s.push_str(&format!(" ... ({} bytes total)", bytes.len()));
    }
    s
}

fn diff_spans(before: &[u8], after: &[u8]) -> Vec<(usize, usize)> {
    let common = before.len().min(after.len());
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for i in 0..common {
        if before[i] != after[i] {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            spans.push((s, i));
        }
    }
    if let Some(s) = start.take() {
        spans.push((s, common));
    }
    if after.len() > common {
        if let Some(last) = spans.last_mut().filter(|(_, e)| *e == common) {
            last.1 = after.len();
        } else {
            spans.push((common, after.len()));
        }
    }
    spans
}

/// Compute changed byte spans between `before` and `after`, excluding the GBA
/// header complement checksum byte at `0xBD`.
fn diff_spans_excluding_header_checksum(before: &[u8], after: &[u8]) -> Vec<(usize, usize)> {
    let raw = diff_spans(before, after);
    let mut out = Vec::with_capacity(raw.len());
    for (s, e) in raw {
        if s <= GBA_CHECKSUM_OFFSET && GBA_CHECKSUM_OFFSET < e {
            if s < GBA_CHECKSUM_OFFSET {
                out.push((s, GBA_CHECKSUM_OFFSET));
            }
            if GBA_CHECKSUM_OFFSET + 1 < e {
                out.push((GBA_CHECKSUM_OFFSET + 1, e));
            }
        } else {
            out.push((s, e));
        }
    }
    out
}

fn ranges_overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn check_code_mod_asset_collisions(
    code_reports: &[CodeModReport],
    asset_spans: &[(String, usize, usize)],
) -> Result<(), String> {
    for report in code_reports {
        for &(cs, ce) in &report.spans {
            if cs >= ce {
                continue;
            }
            for (asset_id, as_, ae) in asset_spans {
                if as_ >= ae {
                    continue;
                }
                if ranges_overlap((cs, ce), (*as_, *ae)) {
                    return Err(format!(
                        "byte-range collision between code mod {:?} ({cs:#x}..{ce:#x}) and asset {:?} ({as_:#x}..{ae:#x}); \
                         pass --allow-overlap to permit overlapping writes",
                        report.label, asset_id
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Apply one or more [`CodeMod`] entries directly onto `rom` in order.
fn apply_code_mods_with_base(
    rom: &mut Vec<u8>,
    base_rom: &[u8],
    code_mods: &[CodeMod],
    prior_asset_spans: &[(String, usize, usize)],
    allow_overlap: bool,
) -> Result<Vec<CodeModReport>, String> {
    let mut reports = Vec::with_capacity(code_mods.len());

    for (idx, cm) in code_mods.iter().enumerate() {
        match cm {
            CodeMod::Raw {
                label,
                offset,
                bytes,
                expected,
            } => {
                let tag = if label.is_empty() {
                    format!("code_mod[{idx}]")
                } else {
                    label.clone()
                };
                let end = offset
                    .checked_add(bytes.len())
                    .ok_or_else(|| format!("{tag}: offset + length overflow"))?;
                if end > rom.len() {
                    return Err(format!(
                        "{tag}: write range {offset:#x}..{end:#x} exceeds ROM size {:#x}",
                        rom.len()
                    ));
                }
                if !bytes.is_empty() && !allow_overlap && *offset < HEADER_SIZE {
                    return Err(format!(
                        "{tag}: write range {offset:#x}..{end:#x} overlaps GBA cartridge header (0x0..{HEADER_SIZE:#x}); \
                         pass --allow-overlap to permit header writes"
                    ));
                }
                if let Some(exp) = expected {
                    let exp_end = offset
                        .checked_add(exp.len())
                        .ok_or_else(|| format!("{tag}: expected length overflow"))?;
                    if exp_end > rom.len() {
                        return Err(format!(
                            "{tag}: expected range {offset:#x}..{exp_end:#x} exceeds ROM size {:#x}",
                            rom.len()
                        ));
                    }
                    let actual = &rom[*offset..exp_end];
                    if actual != exp.as_slice() {
                        return Err(format!(
                            "{tag}: expected bytes mismatch at {offset:#x}: expected [{}], found [{}]",
                            fmt_hex_preview(exp),
                            fmt_hex_preview(actual)
                        ));
                    }
                }
                rom[*offset..end].copy_from_slice(bytes);
                let spans = if bytes.is_empty() {
                    Vec::new()
                } else {
                    vec![(*offset, end)]
                };
                reports.push(CodeModReport {
                    label: tag,
                    kind: "raw",
                    offset: Some(*offset),
                    bytes_written: bytes.len(),
                    spans,
                });
            }
            CodeMod::Patch { label, patch_bytes } => {
                let tag = if label.is_empty() {
                    format!("code_mod[{idx}]")
                } else {
                    label.clone()
                };
                let before = rom.clone();
                let max_out = before.len().max(base_rom.len()).max(MAX_PATCH_OUTPUT_BYTES);
                match detect_format(patch_bytes) {
                    Some(PatchFormat::Ips) => {
                        let patch = IpsPatch::parse(patch_bytes)
                            .map_err(|e| format!("{tag}: invalid IPS patch: {e}"))?;
                        let after = patch
                            .apply(&before, IpsApplyOptions::default(), max_out)
                            .map_err(|e| format!("{tag}: IPS apply failed: {e}"))?;
                        if after.len() < HEADER_SIZE {
                            return Err(format!(
                                "{tag}: patched ROM size {} is smaller than GBA header ({HEADER_SIZE})",
                                after.len()
                            ));
                        }
                        let spans = diff_spans_excluding_header_checksum(&before, &after);
                        let bytes_written: usize = spans.iter().map(|(s, e)| e - s).sum();
                        *rom = after;
                        reports.push(CodeModReport {
                            label: tag,
                            kind: "ips",
                            offset: spans.first().map(|(s, _)| *s),
                            bytes_written,
                            spans,
                        });
                    }
                    Some(PatchFormat::Bps) => {
                        let patch = BpsPatch::parse(patch_bytes)
                            .map_err(|e| format!("{tag}: invalid BPS patch: {e}"))?;
                        match patch.apply(&before, max_out) {
                            Ok(after) => {
                                if after.len() < HEADER_SIZE {
                                    return Err(format!(
                                        "{tag}: patched ROM size {} is smaller than GBA header ({HEADER_SIZE})",
                                        after.len()
                                    ));
                                }
                                let spans = diff_spans_excluding_header_checksum(&before, &after);
                                let bytes_written: usize = spans.iter().map(|(s, e)| e - s).sum();
                                *rom = after;
                                reports.push(CodeModReport {
                                    label: tag,
                                    kind: "bps",
                                    offset: spans.first().map(|(s, _)| *s),
                                    bytes_written,
                                    spans,
                                });
                            }
                            Err(direct_err) if before.as_slice() != base_rom => {
                                // BPS source CRC failed after earlier edits: apply against `base_rom`
                                // and splice changed spans onto the working ROM via FormatKit.
                                if patch.target_size < HEADER_SIZE {
                                    return Err(format!(
                                        "{tag}: patched ROM size {} is smaller than GBA header ({HEADER_SIZE})",
                                        patch.target_size
                                    ));
                                }
                                if patch.target_size < before.len() {
                                    return Err(format!(
                                        "{tag}: BPS base-ROM splice cannot shrink ROM from {} to {} bytes",
                                        before.len(),
                                        patch.target_size
                                    ));
                                }
                                let ignored_checksum = GBA_CHECKSUM_OFFSET..GBA_CHECKSUM_OFFSET + 1;
                                let excluded: Vec<std::ops::Range<usize>> = if allow_overlap {
                                    Vec::new()
                                } else {
                                    prior_asset_spans
                                        .iter()
                                        .map(|(_, s, e)| *s..*e)
                                        .chain(
                                            reports.iter().flat_map(|prev| {
                                                prev.spans.iter().map(|&(s, e)| s..e)
                                            }),
                                        )
                                        .collect()
                                };
                                let report = patch
                                    .splice_against_base_with(
                                        base_rom,
                                        &before,
                                        BpsSpliceOptions {
                                            excluded: &excluded,
                                            ignored: std::slice::from_ref(&ignored_checksum),
                                            reject_target_conflicts: !allow_overlap,
                                        },
                                        max_out,
                                    )
                                    .map_err(|e| {
                                        let msg = e.to_string();
                                        if msg.contains("overlaps excluded range")
                                            || msg.contains("conflict")
                                        {
                                            format!(
                                                "{tag}: byte-range collision during BPS splice: {msg}; \
                                                 pass --allow-overlap to permit overlapping writes"
                                            )
                                        } else {
                                            format!("{tag}: BPS apply failed: {direct_err} ({msg})")
                                        }
                                    })?;
                                let spans: Vec<(usize, usize)> =
                                    report.spans.iter().map(|s| (s.start, s.end)).collect();
                                let bytes_written: usize =
                                    spans.iter().map(|(s, e)| e - s).sum();
                                *rom = report.bytes;
                                reports.push(CodeModReport {
                                    label: tag,
                                    kind: "bps",
                                    offset: spans.first().map(|(s, _)| *s),
                                    bytes_written,
                                    spans,
                                });
                            }
                            Err(e) => {
                                return Err(format!("{tag}: BPS apply failed: {e}"));
                            }
                        }
                    }
                    _ => {
                        return Err(format!(
                            "{tag}: unrecognized patch format (expected IPS or BPS)"
                        ));
                    }
                }
            }
        }
    }

    Ok(reports)
}

fn write_entry_bytes(
    rom: &mut [u8],
    map: &mut AssetMap,
    id: &str,
    new_bytes: &[u8],
    allow_relocate: bool,
    written_spans: &mut Vec<(String, usize, usize)>,
) -> Result<(usize, usize, usize, bool), String> {
    let entry_idx = map
        .entries
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| format!("entry {id:?} not found in asset map"))?;
    let entry = &map.entries[entry_idx];
    let off = entry
        .offset
        .ok_or_else(|| format!("entry {id:?} is missing offset"))? as usize;
    let old_size = entry.size as usize;
    let capacity = entry
        .reserved_capacity
        .map(|c| c as usize)
        .unwrap_or(old_size)
        .max(old_size);
    let explicit_pointer_offsets =
        if !entry.references.is_empty() && entry.references.iter().all(|r| r.width == 4) {
            Some(entry.references.iter().map(|r| r.at as usize).collect())
        } else {
            None
        };
    let opts = ExtentReplaceOptions {
        allow_relocate,
        explicit_pointer_offsets,
        ..ExtentReplaceOptions::default()
    };
    let rep = replace_extent_in_rom(rom, off, capacity, new_bytes, opts)
        .map_err(|e| format!("replace extent {id:?}: {e}"))?;
    let written_end = rep.written_offset.saturating_add(rep.written_bytes);
    let recorded_end = if rep.relocated {
        written_end
    } else {
        rep.written_offset
            .saturating_add(capacity.max(rep.written_bytes))
    };
    written_spans.push((id.to_string(), rep.written_offset, recorded_end));
    for &ptr_off in &rep.patched_pointer_offsets {
        written_spans.push((
            format!("{id}:ptr@{ptr_off:#x}"),
            ptr_off,
            ptr_off.saturating_add(4),
        ));
    }

    // Update map entry metadata.
    let updated = &mut map.entries[entry_idx];
    updated.offset = Some(rep.written_offset as u64);
    updated.size = rep.written_bytes as u64;
    updated.sha256 = Some(sha256_hex(&rom[rep.written_offset..written_end]));
    if rep.relocated {
        updated.reserved_capacity = None;
    }

    Ok((old_size, rep.written_bytes, rep.written_offset, rep.relocated))
}

fn apply_one_asset_replacement(
    rom: &mut [u8],
    map: &mut AssetMap,
    rep: &BatchReplacement,
    options: &BatchReplaceOptions,
    written_spans: &mut Vec<(String, usize, usize)>,
) -> Result<BatchReplaceEntry, String> {
    let entry = map
        .entries
        .iter()
        .find(|e| e.id == rep.id)
        .ok_or_else(|| format!("entry {:?} not found in asset map", rep.id))?
        .clone();

    match &rep.input {
        BatchReplaceInput::Image(img) if is_tilemap_entry(&entry) => {
            let edits = unrender_tilemap_png(rom, map, &rep.id, img, options.allocate)?;
            let mut actions = Vec::new();
            let mut old_total = 0usize;
            let mut new_total = 0usize;
            let mut final_offset = entry.offset.unwrap_or(0) as usize;
            let mut any_relocated = false;

            if !edits.allocated.is_empty() {
                let mut consumed = BTreeSet::new();
                for (slot, cells) in &edits.allocated {
                    consumed.insert(*slot);
                    actions.push(format!(
                        "{}: allocated tile slot {slot} for {} cells {cells:?}",
                        edits.tileset_id, rep.id
                    ));
                }
                consume_free_tiles_in_map(map, &edits.tileset_id, &consumed);
            }

            if let Some(ts_payload) = edits.updated_tileset_bytes {
                let ts_entry = map
                    .entries
                    .iter()
                    .find(|e| e.id == edits.tileset_id)
                    .ok_or_else(|| format!("tileset {:?} not found", edits.tileset_id))?
                    .clone();
                let (_, codec, _, _) = decode_entry_payload(rom, &ts_entry)?;
                let stored = compress_gfx(&ts_payload, codec)
                    .map_err(|e| format!("{}: compress tileset: {e}", edits.tileset_id))?;
                let (old_b, new_b, w_off, reloc) = write_entry_bytes(
                    rom,
                    map,
                    &edits.tileset_id,
                    &stored,
                    options.allow_relocate,
                    written_spans,
                )?;
                old_total += old_b;
                new_total += new_b;
                any_relocated |= reloc;
                actions.push(format!(
                    "{}: wrote {new_b} bytes at {w_off:#x}",
                    edits.tileset_id
                ));
            }

            if let Some(tm_payload) = edits.updated_tilemap_bytes {
                let (_, codec, _, _) = decode_entry_payload(rom, &entry)?;
                let stored = compress_gfx(&tm_payload, codec)
                    .map_err(|e| format!("{}: compress tilemap: {e}", rep.id))?;
                let (old_b, new_b, w_off, reloc) = write_entry_bytes(
                    rom,
                    map,
                    &rep.id,
                    &stored,
                    options.allow_relocate,
                    written_spans,
                )?;
                old_total += old_b;
                new_total += new_b;
                final_offset = w_off;
                any_relocated |= reloc;
                actions.push(format!("{}: wrote {new_b} bytes at {w_off:#x}", rep.id));
            } else if actions.is_empty() {
                old_total = entry.size as usize;
                new_total = entry.size as usize;
                actions.push(format!("{}: unchanged", rep.id));
            }

            Ok(BatchReplaceEntry {
                id: rep.id.clone(),
                old_bytes: old_total,
                new_bytes: new_total,
                delta_bytes: new_total as isize - old_total as isize,
                written_offset: final_offset,
                relocated: any_relocated,
                approximated_pixels: edits.approximated_pixels,
                actions,
            })
        }
        BatchReplaceInput::Json(val) if is_schema_entry(&entry) => {
            let off = entry
                .offset
                .ok_or_else(|| format!("entry {:?} is missing offset", rep.id))?
                as usize;
            let size = entry.size as usize;
            let end = off
                .checked_add(size)
                .filter(|&e| e <= rom.len())
                .ok_or_else(|| format!("entry {:?} out of ROM bounds", rep.id))?;
            let raw_rom_slice = &rom[off..end];
            let (schema_val, header_bytes, trailer_bytes) =
                schema_entry_params(&entry, map.shared.as_ref())?;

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
            let old_slice: &[u8] = if let Some(codec) = compressed_codec {
                decoded_buf = decode_compressed_slice(codec, raw_rom_slice)
                    .map_err(|e| format!("{}: decode compressed schema ({codec}): {e}", rep.id))?;
                &decoded_buf
            } else {
                raw_rom_slice
            };

            if header_bytes.saturating_add(trailer_bytes) > old_slice.len() {
                return Err(format!(
                    "entry {:?} framing exceeds slice length {}",
                    rep.id,
                    old_slice.len()
                ));
            }
            let body = &old_slice[header_bytes..old_slice.len() - trailer_bytes];
            let patched_body = patch_schema_json(&schema_val, body, val)
                .map_err(|e| format!("{}: {e}", rep.id))?;
            verify_schema_data(&schema_val, &patched_body)
                .map_err(|e| format!("{}: post-patch verification failed: {e}", rep.id))?;
            let mut framed =
                Vec::with_capacity(header_bytes + patched_body.len() + trailer_bytes);
            framed.extend_from_slice(&old_slice[..header_bytes]);
            framed.extend_from_slice(&patched_body);
            framed.extend_from_slice(&old_slice[old_slice.len() - trailer_bytes..]);

            let stored = if let Some(codec) = compressed_codec {
                encode_compressed_slice(codec, &framed)
                    .map_err(|e| format!("{}: recompress schema ({codec}): {e}", rep.id))?
            } else {
                framed
            };

            let (old_b, new_b, w_off, reloc) = write_entry_bytes(
                rom,
                map,
                &rep.id,
                &stored,
                options.allow_relocate,
                written_spans,
            )?;
            Ok(BatchReplaceEntry {
                id: rep.id.clone(),
                old_bytes: old_b,
                new_bytes: new_b,
                delta_bytes: new_b as isize - old_b as isize,
                written_offset: w_off,
                relocated: reloc,
                approximated_pixels: 0,
                actions: vec![format!("{}: schema patched {new_b} bytes at {w_off:#x}", rep.id)],
            })
        }
        BatchReplaceInput::Strings { bundle, base_dir } => {
            let compressed_codec: Option<&str> = if let Some(mapping) = entry
                .mapping
                .as_ref()
                .filter(|m| m.kind == MappingKind::Compressed)
            {
                Some(
                    mapping
                        .params
                        .as_ref()
                        .and_then(|p| p.get("codec"))
                        .and_then(asset_value_as_str)
                        .or_else(|| {
                            entry
                                .format_id
                                .as_deref()
                                .filter(|f| f.starts_with("compress."))
                        })
                        .unwrap_or("lz77"),
                )
            } else if entry
                .format_id
                .as_deref()
                .is_some_and(|f| f.starts_with("compress."))
            {
                entry.format_id.as_deref()
            } else {
                None
            };

            let stored = if let Some(codec) = compressed_codec {
                let off = entry
                    .offset
                    .ok_or_else(|| format!("entry {:?} is missing offset", rep.id))?
                    as usize;
                let end = off
                    .checked_add(entry.size as usize)
                    .filter(|&e| e <= rom.len())
                    .ok_or_else(|| format!("entry {:?} out of ROM bounds", rep.id))?;
                let orig_payload = decode_compressed_slice(codec, &rom[off..end])
                    .map_err(|e| format!("{}: decode strings ({codec}): {e}", rep.id))?;
                let patched_payload =
                    patch_strings_bundle(&orig_payload, bundle, base_dir.as_deref())
                        .map_err(|e| format!("{}: {e}", rep.id))?;
                encode_compressed_slice(codec, &patched_payload)
                    .map_err(|e| format!("{}: recompress strings ({codec}): {e}", rep.id))?
            } else {
                let (orig_payload, codec, _, _) = decode_entry_payload(rom, &entry)?;
                let patched_payload =
                    patch_strings_bundle(&orig_payload, bundle, base_dir.as_deref())
                        .map_err(|e| format!("{}: {e}", rep.id))?;
                match codec {
                    GfxCompression::Raw => patched_payload,
                    other => compress_gfx(&patched_payload, other)
                        .map_err(|e| format!("{}: recompress strings payload: {e}", rep.id))?,
                }
            };
            let (old_b, new_b, w_off, reloc) = write_entry_bytes(
                rom,
                map,
                &rep.id,
                &stored,
                options.allow_relocate,
                written_spans,
            )?;
            Ok(BatchReplaceEntry {
                id: rep.id.clone(),
                old_bytes: old_b,
                new_bytes: new_b,
                delta_bytes: new_b as isize - old_b as isize,
                written_offset: w_off,
                relocated: reloc,
                approximated_pixels: 0,
                actions: vec![format!(
                    "{}: patched {} string record(s) ({new_b} bytes at {w_off:#x})",
                    rep.id,
                    bundle.strings.len()
                )],
            })
        }
        BatchReplaceInput::Bytes(bytes) => {
            let (old_b, new_b, w_off, reloc) = write_entry_bytes(
                rom,
                map,
                &rep.id,
                bytes,
                options.allow_relocate,
                written_spans,
            )?;
            Ok(BatchReplaceEntry {
                id: rep.id.clone(),
                old_bytes: old_b,
                new_bytes: new_b,
                delta_bytes: new_b as isize - old_b as isize,
                written_offset: w_off,
                relocated: reloc,
                approximated_pixels: 0,
                actions: vec![format!("{}: wrote {new_b} bytes at {w_off:#x}", rep.id)],
            })
        }
        BatchReplaceInput::Image(_) => Err(format!(
            "{}: image input is only supported for tilemap entries",
            rep.id
        )),
        BatchReplaceInput::Json(_) => Err(format!(
            "{}: JSON input is only supported for gba.data.schema entries",
            rep.id
        )),
    }
}

/// Apply a batch of `code_mods` and asset `replacements` in deterministic `order`,
/// guarding against byte-range collisions (and GBA header overwrites) unless
/// `options.allow_overlap` is `true`, and recomputing the GBA 8-bit header
/// complement checksum (`0xBD`) **once** at the end.
pub fn replace_batch_with_code_mods(
    rom: &[u8],
    map: &AssetMap,
    replacements: &[BatchReplacement],
    code_mods: &[CodeMod],
    order: BatchOrder,
    options: &BatchReplaceOptions,
) -> Result<BatchReplaceOutcome, String> {
    if rom.len() < HEADER_SIZE {
        return Err(format!(
            "ROM is too small ({} bytes; minimum GBA header is {HEADER_SIZE} bytes)",
            rom.len()
        ));
    }

    // Pre-collect queued asset replacement spans (plus companion tileset spans for tilemaps)
    // so raw code-mod collisions are rejected before any bytes are mutated.
    let mut queued_asset_spans: Vec<(String, usize, usize)> = Vec::new();
    for item in replacements {
        let entry = map
            .entries
            .iter()
            .find(|e| e.id == item.id)
            .ok_or_else(|| format!("entry {:?} not found in asset map", item.id))?;
        let off = entry
            .offset
            .ok_or_else(|| format!("entry {:?} is missing offset", item.id))?
            as usize;
        let end = off.saturating_add(entry.size as usize);
        queued_asset_spans.push((item.id.clone(), off, end));
        if matches!(item.input, BatchReplaceInput::Image(_)) && is_tilemap_entry(entry) {
            if let Some(ts_id) = entry
                .mapping
                .as_ref()
                .and_then(|m| m.relations.get("tiles").and_then(|r| r.first()))
            {
                if let Some(ts) = map.entries.iter().find(|e| e.id == ts_id) {
                    if let Some(ts_off) = ts.offset {
                        let ts_end = ts_off
                            .checked_add(ts.size)
                            .and_then(|v| usize::try_from(v).ok())
                            .ok_or_else(|| format!("tileset {:?} span overflow", ts.id))?;
                        queued_asset_spans.push((ts.id.clone(), ts_off as usize, ts_end));
                    }
                }
            }
        }
    }

    if !options.allow_overlap {
        for (idx, cm) in code_mods.iter().enumerate() {
            if let CodeMod::Raw {
                label,
                offset,
                bytes,
                ..
            } = cm
            {
                if bytes.is_empty() {
                    continue;
                }
                let end = offset.saturating_add(bytes.len());
                let tag = if label.is_empty() {
                    format!("code_mod[{idx}]")
                } else {
                    label.clone()
                };
                for (asset_id, as_, ae) in &queued_asset_spans {
                    if ranges_overlap((*offset, end), (*as_, *ae)) {
                        return Err(format!(
                            "byte-range collision between code mod {tag:?} ({offset:#x}..{end:#x}) and asset {asset_id:?} ({as_:#x}..{ae:#x}); \
                             pass --allow-overlap to permit overlapping writes"
                        ));
                    }
                }
            }
        }
    }

    let mut out = rom.to_vec();
    let mut new_map = map.clone();
    let mut entries = Vec::with_capacity(replacements.len());
    let mut actions = Vec::new();
    let mut approximated_pixels = 0usize;
    let mut written_asset_spans: Vec<(String, usize, usize)> = Vec::new();

    let run_replacements = |out: &mut [u8],
                            new_map: &mut AssetMap,
                            entries: &mut Vec<BatchReplaceEntry>,
                            actions: &mut Vec<String>,
                            approximated_pixels: &mut usize,
                            written_asset_spans: &mut Vec<(String, usize, usize)>|
     -> Result<(), String> {
        for item in replacements {
            let entry =
                apply_one_asset_replacement(out, new_map, item, options, written_asset_spans)?;
            *approximated_pixels += entry.approximated_pixels;
            actions.extend(entry.actions.iter().cloned());
            entries.push(entry);
        }
        Ok(())
    };

    let code_mods_applied = match order {
        BatchOrder::CodeModsFirst => {
            let reports = apply_code_mods_with_base(
                &mut out,
                rom,
                code_mods,
                &[],
                options.allow_overlap,
            )?;
            for r in &reports {
                actions.push(format!(
                    "code_mod {} ({}): {} bytes",
                    r.label, r.kind, r.bytes_written
                ));
            }
            run_replacements(
                &mut out,
                &mut new_map,
                &mut entries,
                &mut actions,
                &mut approximated_pixels,
                &mut written_asset_spans,
            )?;
            reports
        }
        BatchOrder::ReplacementsFirst => {
            run_replacements(
                &mut out,
                &mut new_map,
                &mut entries,
                &mut actions,
                &mut approximated_pixels,
                &mut written_asset_spans,
            )?;
            let reports = apply_code_mods_with_base(
                &mut out,
                rom,
                code_mods,
                &written_asset_spans,
                options.allow_overlap,
            )?;
            for r in &reports {
                actions.push(format!(
                    "code_mod {} ({}): {} bytes",
                    r.label, r.kind, r.bytes_written
                ));
            }
            reports
        }
    };

    if !options.allow_overlap {
        check_code_mod_asset_collisions(&code_mods_applied, &written_asset_spans)?;
    }

    // Recompute GBA 8-bit header complement checksum (0xBD) once at the end.
    let checksum = fix_header_checksum(&mut out)
        .map_err(|e| format!("recompute GBA header checksum: {e}"))?;
    actions.push(format!("header checksum 0x{checksum:02X}"));

    new_map.media.fingerprint.rom_sha256 = Some(sha256_hex(&out));
    new_map.media.total_bytes = Some(out.len() as u64);

    Ok(BatchReplaceOutcome {
        rom: out,
        map: new_map,
        entries,
        code_mods_applied,
        checksum,
        approximated_pixels,
        actions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_map::{
        AssetMapping, AssetStatus, MappingKind, MediaDescriptor, MediaFingerprint, MediaKind,
        StringOrVec, ASSET_MAP_KIT, ASSET_MAP_SCHEMA, ASSET_MAP_SCHEMA_VERSION,
    };
    use gba_gfx::{encode_tile_4bpp, render_bg_text_4bpp_rgba, rgb8_to_bgr555};
    use gba_rom::compute_header_complement;

    fn make_test_rom(size: usize) -> Vec<u8> {
        let mut rom = vec![0u8; size];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"BATCHTEST   ");
        rom[0xAC..0xB0].copy_from_slice(b"BTCE");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
        rom
    }

    fn make_tilemap_fixture() -> (Vec<u8>, AssetMap) {
        let mut rom = make_test_rom(0x2000);

        // Palette at 0x200 (32 bytes = 16 BGR555 colors): 0=black, 1=red, 2=green, 3=blue.
        let pal_off = 0x200usize;
        let colors = [
            rgb8_to_bgr555(0, 0, 0),
            rgb8_to_bgr555(255, 0, 0),
            rgb8_to_bgr555(0, 255, 0),
            rgb8_to_bgr555(0, 0, 255),
        ];
        for (i, c) in colors.iter().enumerate() {
            rom[pal_off + i * 2..pal_off + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }

        // Tileset at 0x300 (4 x 4bpp tiles = 128 bytes):
        // tile 0 = all 0, tile 1 = all 1 (red), tile 2 = unused, tile 3 = unused.
        let ts_off = 0x300usize;
        let t0 = encode_tile_4bpp(&[0u8; 64]).unwrap();
        let t1 = encode_tile_4bpp(&[1u8; 64]).unwrap();
        rom[ts_off..ts_off + 32].copy_from_slice(&t0);
        rom[ts_off + 32..ts_off + 64].copy_from_slice(&t1);

        // Tilemap 2x2 at 0x400 (8 bytes):
        // (0,0)=tile 1, (1,0)=tile 1 (shared!), (0,1)=tile 0 (unique), (1,1)=tile 1 (shared!).
        let tm_off = 0x400usize;
        let entries = [
            ScrEntry { tile_index: 1, h_flip: false, v_flip: false, palette_bank: 0 },
            ScrEntry { tile_index: 1, h_flip: false, v_flip: false, palette_bank: 0 },
            ScrEntry { tile_index: 0, h_flip: false, v_flip: false, palette_bank: 0 },
            ScrEntry { tile_index: 1, h_flip: false, v_flip: false, palette_bank: 0 },
        ];
        for (i, e) in entries.iter().enumerate() {
            rom[tm_off + i * 2..tm_off + i * 2 + 2].copy_from_slice(&e.to_u16().to_le_bytes());
        }

        let mut tm_params = BTreeMap::new();
        tm_params.insert("width".into(), AssetMapValue::UInt(2));
        tm_params.insert("height".into(), AssetMapValue::UInt(2));
        let mut tm_rels = BTreeMap::new();
        tm_rels.insert("tiles".into(), StringOrVec::One("tiles_0".into()));
        tm_rels.insert("palette".into(), StringOrVec::One("pal_0".into()));

        let mut ts_params = BTreeMap::new();
        ts_params.insert("bpp".into(), AssetMapValue::UInt(4));
        ts_params.insert(
            "free_tiles".into(),
            AssetMapValue::from_json(&serde_json::json!([{ "first": 2, "count": 2 }])),
        );

        let map = AssetMap {
            schema: ASSET_MAP_SCHEMA.into(),
            schema_version: ASSET_MAP_SCHEMA_VERSION,
            kit: ASSET_MAP_KIT.into(),
            media: MediaDescriptor {
                kind: MediaKind::FlatRom,
                fingerprint: MediaFingerprint {
                    rom_sha256: Some(sha256_hex(&rom)),
                    ..Default::default()
                },
                total_bytes: Some(rom.len() as u64),
                file_count: None,
            },
            free_space: Vec::new(),
            shared: None,
            entries: vec![
                AssetEntry {
                    id: "pal_0".into(),
                    path: None,
                    offset: Some(pal_off as u64),
                    lba: None,
                    size: 32,
                    reserved_capacity: None,
                    sha256: None,
                    status: AssetStatus::Mapped,
                    format_id: Some("gfx.gba-palette".into()),
                    entropy: None,
                    code_refs: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: None,
                },
                AssetEntry {
                    id: "tiles_0".into(),
                    path: None,
                    offset: Some(ts_off as u64),
                    lba: None,
                    size: 128,
                    reserved_capacity: None,
                    sha256: None,
                    status: AssetStatus::Mapped,
                    format_id: Some("gfx.gba-tiles-4bpp".into()),
                    entropy: None,
                    code_refs: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::RawImage,
                        schema_ref: None,
                        params: Some(ts_params),
                        paired_with: None,
                        relations: BTreeMap::new(),
                        inner_format: None,
                        codec: None,
                        opaque_class: None,
                        evidence: None,
                        notes: None,
                    }),
                    verified: None,
                },
                AssetEntry {
                    id: "map_0".into(),
                    path: None,
                    offset: Some(tm_off as u64),
                    lba: None,
                    size: 8,
                    reserved_capacity: None,
                    sha256: None,
                    status: AssetStatus::Mapped,
                    format_id: Some("gfx.gba-tilemap".into()),
                    entropy: None,
                    code_refs: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::RawImage,
                        schema_ref: None,
                        params: Some(tm_params),
                        paired_with: None,
                        relations: tm_rels,
                        inner_format: None,
                        codec: None,
                        opaque_class: None,
                        evidence: None,
                        notes: None,
                    }),
                    verified: None,
                },
            ],
        };
        (rom, map)
    }

    #[test]
    fn tile_usage_reports_shared_and_unique_tiles() {
        let (rom, map) = make_tilemap_fixture();
        let report = tile_usage(&rom, &map, "map_0").unwrap();
        assert_eq!(report.width, 2);
        assert_eq!(report.height, 2);
        assert_eq!(report.total_cells, 4);
        assert_eq!(report.distinct_tiles, 2);
        assert_eq!(report.shared_count, 1);
        assert_eq!(report.unique_count, 1);
        assert_eq!(report.shared_tiles[0].tile, 1);
        assert_eq!(report.shared_tiles[0].count, 3);
        assert_eq!(report.unique_tiles[0].tile, 0);
        assert_eq!(report.unique_tiles[0].count, 1);
    }

    #[test]
    fn tilemap_png_allocate_splits_shared_tile() {
        let (rom, map) = make_tilemap_fixture();
        let pal = decode_palette(&rom[0x200..0x220]).unwrap();
        let mut rgba = render_bg_text_4bpp_rgba(
            &rom[0x300..0x380],
            &rom[0x400..0x408],
            &pal,
            2,
            2,
            false,
        )
        .unwrap();

        // Repaint cell (1, 0) from red (index 1) to green (index 2).
        for y in 0..8 {
            for x in 8..16 {
                let at = (y * 16 + x) * 4;
                rgba[at..at + 4].copy_from_slice(&[0, 255, 0, 255]);
            }
        }
        let img = Image::try_new(16, 16, rgba).unwrap();

        // Without --allocate, diverging edits on shared tile 1 must fail.
        let err = unrender_tilemap_png(&rom, &map, "map_0", &img, false);
        assert!(err.is_err());

        // With --allocate, cell (1, 0) gets allocated tile slot 2!
        let outcome = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "map_0".into(),
                input: BatchReplaceInput::Image(img),
            }],
            &[],
            BatchOrder::CodeModsFirst,
            &BatchReplaceOptions {
                allocate: true,
                allow_overlap: false,
                allow_relocate: false,
            },
        )
        .unwrap();

        // Cell (1, 0) is SCR entry index 1 (bytes 0x402..0x404) -> should now point to tile 2!
        let scr1 = ScrEntry::from_u16(u16::from_le_bytes([
            outcome.rom[0x402],
            outcome.rom[0x403],
        ]));
        assert_eq!(scr1.tile_index, 2);
        // Tile 2 at 0x340..0x360 should decode to all-2s (green).
        let decoded_t2 = decode_tile_4bpp(&outcome.rom[0x340..0x360]).unwrap();
        assert_eq!(decoded_t2, [2u8; 64]);
        // Free tile 2 should have been consumed from updated map, leaving { first: 3, count: 1 }.
        let ts = outcome.map.entries.iter().find(|e| e.id == "tiles_0").unwrap();
        let ft = ts
            .mapping
            .as_ref()
            .unwrap()
            .params
            .as_ref()
            .unwrap()
            .get("free_tiles")
            .unwrap();
        assert_eq!(ft.to_json(), serde_json::json!([{ "first": 3, "count": 1 }]));
    }

    #[test]
    fn code_mod_expected_guard_header_protection_and_collision_rejection() {
        let (mut rom, map) = make_tilemap_fixture();
        rom[0x500..0x504].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);

        // 1. Expected-bytes mismatch rejected.
        let err = replace_batch_with_code_mods(
            &rom,
            &map,
            &[],
            &[CodeMod::Raw {
                label: "bad_guard".into(),
                offset: 0x500,
                bytes: vec![0xAA, 0xBB],
                expected: Some(vec![0xFF, 0xFF]),
            }],
            BatchOrder::CodeModsFirst,
            &BatchReplaceOptions::default(),
        );
        assert!(err.unwrap_err().contains("expected bytes mismatch"));

        // 2. GBA header write (0x00..0xC0) rejected unless --allow-overlap.
        let err = replace_batch_with_code_mods(
            &rom,
            &map,
            &[],
            &[CodeMod::Raw {
                label: "hdr_edit".into(),
                offset: 0xA0,
                bytes: b"NEW".to_vec(),
                expected: None,
            }],
            BatchOrder::CodeModsFirst,
            &BatchReplaceOptions::default(),
        );
        assert!(err.unwrap_err().contains("GBA cartridge header"));

        // 3. Collision with asset replacement rejected unless --allow-overlap.
        let err = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "pal_0".into(),
                input: BatchReplaceInput::Bytes(vec![0u8; 32]),
            }],
            &[CodeMod::Raw {
                label: "clash".into(),
                offset: 0x204,
                bytes: vec![0xDE, 0xAD],
                expected: None,
            }],
            BatchOrder::CodeModsFirst,
            &BatchReplaceOptions::default(),
        );
        assert!(err.unwrap_err().contains("byte-range collision"));

        // 4. Valid raw code mod + BPS base-ROM splice after earlier edits!
        let mut target_for_bps = rom.clone();
        target_for_bps[0x600..0x604].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
        let bps_bytes = BpsPatch::create(&rom, &target_for_bps, None);

        let outcome = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "pal_0".into(),
                input: BatchReplaceInput::Bytes(vec![0x7F; 32]),
            }],
            &[
                CodeMod::Raw {
                    label: "hook".into(),
                    offset: 0x500,
                    bytes: vec![0xAA, 0xBB, 0xCC, 0xDD],
                    expected: Some(vec![0x11, 0x22, 0x33, 0x44]),
                },
                CodeMod::Patch {
                    label: "bps_mod".into(),
                    patch_bytes: bps_bytes,
                },
            ],
            BatchOrder::ReplacementsFirst,
            &BatchReplaceOptions::default(),
        )
        .unwrap();

        assert_eq!(&outcome.rom[0x200..0x220], &[0x7F; 32]);
        assert_eq!(&outcome.rom[0x500..0x504], &[0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(&outcome.rom[0x600..0x604], &[0xCA, 0xFE, 0xBA, 0xBE]);
        assert_eq!(
            outcome.rom[0xBD],
            compute_header_complement(&outcome.rom[0xA0..0xBD])
        );
    }

    #[test]
    fn batch_spec_deserializes_list_and_wrapped() {
        let list: BatchSpec =
            serde_json::from_str(r#"[{"id":"a","from":"a.bin"}]"#).unwrap();
        assert!(matches!(list, BatchSpec::List(v) if v.len() == 1 && v[0].input == "a.bin"));

        let wrapped: BatchSpec = serde_json::from_str(
            r#"{
                "order": "replacements-first",
                "allow_overlap": true,
                "code_mods": [
                    { "label": "h1", "offset": "0x500", "bytes": "DE AD BE EF", "expected": "00 00 00 00" },
                    { "patch": "fix.bps" }
                ],
                "replacements": [{ "id": "map_0", "input": "map.png" }]
            }"#,
        )
        .unwrap();
        match wrapped {
            BatchSpec::Wrapped {
                replacements,
                code_mods,
                order,
                allow_overlap,
            } => {
                assert_eq!(order, BatchOrder::ReplacementsFirst);
                assert!(allow_overlap);
                assert_eq!(replacements.len(), 1);
                assert_eq!(code_mods.len(), 2);
            }
            _ => panic!("expected Wrapped"),
        }
    }

    #[test]
    fn replace_batch_compressed_schema_and_framing_roundtrip() {
        use crate::asset_map::{AssetMapping, AssetStatus, MappingKind};
        use crate::schema_data::FORMAT_ID_DATA_SCHEMA;

        let mut rom = vec![0xFFu8; 0x1000];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"FRAMINGTEST ");
        rom[0xAC..0xB0].copy_from_slice(b"FRMT");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        // Framed body: 4-byte header [0xDE, 0xAD, 0xBE, 0xEF] + 2 records of {hp: u16, atk: u8, pad: u8} + 2-byte trailer [0xCA, 0xFE]
        let mut framed_plain = vec![0xDE, 0xAD, 0xBE, 0xEF];
        framed_plain.extend_from_slice(&100u16.to_le_bytes());
        framed_plain.extend_from_slice(&[25u8, 0u8]);
        framed_plain.extend_from_slice(&200u16.to_le_bytes());
        framed_plain.extend_from_slice(&[50u8, 0u8]);
        framed_plain.extend_from_slice(&[0xCA, 0xFE]);

        let comp = encode_compressed_slice("compress.at4p", &framed_plain).expect("encode at4p");
        let off = 0x200usize;
        rom[off..off + comp.len()].copy_from_slice(&comp);

        let schema_json = serde_json::json!({
            "schema_version": "formatkit.schema/1",
            "id": "test.units",
            "endian": "little",
            "coverage": "sparse",
            "body": {
                "kind": "record_table",
                "stride": 4,
                "count": { "kind": "fixed", "count": 2 },
                "fields": [
                    { "name": "hp", "offset": 0, "field_type": { "kind": "u16" } },
                    { "name": "atk", "offset": 2, "field_type": { "kind": "u8" } }
                ]
            }
        });

        let mut params = BTreeMap::new();
        params.insert("codec".to_string(), AssetMapValue::String("at4p".to_string()));
        params.insert("header_bytes".to_string(), AssetMapValue::UInt(4));
        params.insert("trailer_bytes".to_string(), AssetMapValue::UInt(2));
        params.insert("schema".to_string(), AssetMapValue::from_json(&schema_json));

        let map = AssetMap {
            schema: crate::asset_map::ASSET_MAP_SCHEMA.to_string(),
            schema_version: 1,
            kit: crate::asset_map::ASSET_MAP_KIT.to_string(),
            media: crate::asset_map::MediaDescriptor {
                kind: crate::asset_map::MediaKind::FlatRom,
                total_bytes: Some(rom.len() as u64),
                file_count: None,
                fingerprint: crate::asset_map::MediaFingerprint {
                    rom_sha256: Some(sha256_hex(&rom)),
                    ..crate::asset_map::MediaFingerprint::default()
                },
            },
            shared: None,
            free_space: Vec::new(),
            entries: vec![AssetEntry {
                id: "units_table".to_string(),
                path: None,
                offset: Some(off as u64),
                lba: None,
                size: comp.len() as u64,
                reserved_capacity: Some(128),
                sha256: Some(sha256_hex(&comp)),
                status: AssetStatus::Mapped,
                format_id: Some(FORMAT_ID_DATA_SCHEMA.to_string()),
                entropy: None,
                code_refs: None,
                references: Vec::new(),
                mapping: Some(AssetMapping {
                    kind: MappingKind::Compressed,
                    inner_format: Some(FORMAT_ID_DATA_SCHEMA.to_string()),
                    paired_with: None,
                    relations: std::collections::BTreeMap::new(),
                    params: Some(params),
                    codec: None,
                    opaque_class: None,
                    schema_ref: None,
                    evidence: None,
                    notes: None,
                }),
                verified: Some(true),
            }],
        };

        let patch_val = serde_json::json!({
            "rows": [
                { "hp": 999, "atk": 99 },
                { "hp": 200, "atk": 50 }
            ]
        });
        let outcome = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "units_table".to_string(),
                input: BatchReplaceInput::Json(patch_val),
            }],
            &[],
            BatchOrder::CodeModsFirst,
            &BatchReplaceOptions::default(),
        )
        .expect("replace compressed framed schema");

        let new_entry = &outcome.map.entries[0];
        let new_off = new_entry.offset.unwrap() as usize;
        let new_slice = &outcome.rom[new_off..new_off + new_entry.size as usize];
        let decoded = decode_compressed_slice("compress.at4p", new_slice).expect("decode at4p");
        assert_eq!(&decoded[..4], &[0xDE, 0xAD, 0xBE, 0xEF], "header framing preserved");
        assert_eq!(&decoded[decoded.len() - 2..], &[0xCA, 0xFE], "trailer framing preserved");
        assert_eq!(u16::from_le_bytes([decoded[4], decoded[5]]), 999);
        assert_eq!(decoded[6], 99);
        assert_eq!(u16::from_le_bytes([decoded[8], decoded[9]]), 200);
        assert_eq!(
            outcome.rom[0xBD],
            compute_header_complement(&outcome.rom[0xA0..0xBD])
        );
    }

    #[test]
    fn batch_replace_strings_compressed_mapping_lz77_and_diff_without_format_id() {
        for codec in ["lz77", "diff"] {
            let mut rom = vec![0xFFu8; 0x2000];
            rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
            rom[0xA0..0xAC].copy_from_slice(b"STRCOMP_TEST");
            rom[0xAC..0xB0].copy_from_slice(b"STRC");
            rom[0xB0..0xB2].copy_from_slice(b"01");
            rom[0xB2] = 0x96;
            rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

            let plain = b"HELLO!\0WORLD!\0".to_vec();
            let comp = encode_compressed_slice(codec, &plain).expect("encode strings payload");
            let off = 0x400usize;
            rom[off..off + comp.len()].copy_from_slice(&comp);

            let mut params = BTreeMap::new();
            params.insert("codec".to_string(), AssetMapValue::String(codec.to_string()));

            let map = AssetMap {
                schema: crate::asset_map::ASSET_MAP_SCHEMA.to_string(),
                schema_version: 1,
                kit: crate::asset_map::ASSET_MAP_KIT.to_string(),
                media: crate::asset_map::MediaDescriptor {
                    kind: crate::asset_map::MediaKind::FlatRom,
                    total_bytes: Some(rom.len() as u64),
                    file_count: None,
                    fingerprint: crate::asset_map::MediaFingerprint {
                        rom_sha256: Some(sha256_hex(&rom)),
                        ..crate::asset_map::MediaFingerprint::default()
                    },
                },
                shared: None,
                free_space: Vec::new(),
                entries: vec![AssetEntry {
                    id: "dialogue_pool".to_string(),
                    path: None,
                    offset: Some(off as u64),
                    lba: None,
                    size: comp.len() as u64,
                    reserved_capacity: Some(256),
                    sha256: Some(sha256_hex(&comp)),
                    status: AssetStatus::Mapped,
                    format_id: None,
                    entropy: None,
                    code_refs: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::Compressed,
                        inner_format: Some("text.string-pool".to_string()),
                        paired_with: None,
                        relations: std::collections::BTreeMap::new(),
                        params: Some(params),
                        codec: None,
                        opaque_class: None,
                        schema_ref: None,
                        evidence: None,
                        notes: None,
                    }),
                    verified: Some(true),
                }],
            };

            let bundle: crate::strings_bundle::StringsBundle = serde_json::from_value(
                serde_json::json!({
                    "schema": crate::strings_bundle::STRINGS_BUNDLE_SCHEMA,
                    "entry_id": "dialogue_pool",
                    "table": "ascii",
                    "terminator": "00",
                    "strings": [
                        { "index": 0, "offset": 0, "capacity": 7, "text": "HIYA!!" },
                        { "index": 1, "offset": 7, "capacity": 7, "text": "EARTH!" }
                    ]
                }),
            )
            .expect("parse bundle");

            let outcome = replace_batch_with_code_mods(
                &rom,
                &map,
                &[BatchReplacement {
                    id: "dialogue_pool".to_string(),
                    input: BatchReplaceInput::Strings {
                        bundle,
                        base_dir: None,
                    },
                }],
                &[],
                BatchOrder::CodeModsFirst,
                &BatchReplaceOptions::default(),
            )
            .unwrap_or_else(|e| panic!("replace compressed strings ({codec}) failed: {e}"));

            let new_entry = &outcome.map.entries[0];
            let new_off = new_entry.offset.unwrap() as usize;
            let new_slice = &outcome.rom[new_off..new_off + new_entry.size as usize];
            let decoded = decode_compressed_slice(codec, new_slice)
                .unwrap_or_else(|e| panic!("decode patched strings ({codec}) failed: {e}"));
            assert_eq!(
                decoded, b"HIYA!!\0EARTH!\0",
                "compressed strings round-trip failed for codec {codec}"
            );
        }
    }

    #[test]
    fn batch_replace_compressed_schema_defaults_to_lz77_and_detects_shrunk_and_ptr_collisions() {
        let mut rom = vec![0xFFu8; 0x2000];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"SCHEMADFLT  ");
        rom[0xAC..0xB0].copy_from_slice(b"SDFL");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        let mut framed = Vec::new();
        framed.extend_from_slice(&[0x11, 0x22]); // 2-byte header
        framed.extend_from_slice(&100u16.to_le_bytes());
        framed.push(10);
        framed.push(0);
        framed.extend_from_slice(&[0x33]); // 1-byte trailer
        let comp = encode_compressed_slice("lz77", &framed).expect("lz77 encode");
        let off = 0x400usize;
        rom[off..off + comp.len()].copy_from_slice(&comp);

        // Pointer at 0x300 pointing to `off` (for relocation pointer-patch collision test).
        let ptr_off = 0x300usize;
        rom[ptr_off..ptr_off + 4].copy_from_slice(&(0x0800_0000u32 + off as u32).to_le_bytes());

        let schema = serde_json::json!({
            "schema_version": "formatkit.schema/1",
            "id": "demo.default_lz77",
            "endian": "little",
            "coverage": "sparse",
            "body": {
                "kind": "record_table",
                "stride": 4,
                "count": { "kind": "fixed", "count": 1 },
                "fields": [
                    { "name": "hp", "offset": 0, "field_type": { "kind": "u16" } },
                    { "name": "atk", "offset": 2, "field_type": { "kind": "u8" } }
                ]
            }
        });
        let mut params = BTreeMap::new();
        params.insert("schema".to_string(), AssetMapValue::from_json(&schema));
        params.insert("header_bytes".to_string(), AssetMapValue::UInt(2));
        params.insert("trailer_bytes".to_string(), AssetMapValue::UInt(1));
        // Deliberately omit `codec` to verify default `"lz77"` instead of `"gba.data.schema"`.

        let map = AssetMap {
            schema: crate::asset_map::ASSET_MAP_SCHEMA.to_string(),
            schema_version: 1,
            kit: crate::asset_map::ASSET_MAP_KIT.to_string(),
            media: crate::asset_map::MediaDescriptor {
                kind: crate::asset_map::MediaKind::FlatRom,
                total_bytes: Some(rom.len() as u64),
                file_count: None,
                fingerprint: crate::asset_map::MediaFingerprint {
                    rom_sha256: Some(sha256_hex(&rom)),
                    ..crate::asset_map::MediaFingerprint::default()
                },
            },
            shared: None,
            free_space: Vec::new(),
            entries: vec![AssetEntry {
                id: "hero_stats".to_string(),
                path: None,
                offset: Some(off as u64),
                lba: None,
                size: comp.len() as u64,
                reserved_capacity: Some(64),
                sha256: Some(sha256_hex(&comp)),
                status: AssetStatus::Mapped,
                format_id: Some(crate::schema_data::FORMAT_ID_DATA_SCHEMA.to_string()),
                entropy: None,
                code_refs: None,
                references: vec![crate::asset_map::PointerReference {
                    at: ptr_off as u64,
                    width: 4,
                    endian: crate::asset_map::Endian::Le,
                    form: "rom_bus_u32".to_string(),
                    shift: None,
                    add: None,
                    bank: None,
                    note: None,
                }],
                mapping: Some(AssetMapping {
                    kind: MappingKind::Compressed,
                    inner_format: Some(crate::schema_data::FORMAT_ID_DATA_SCHEMA.to_string()),
                    paired_with: None,
                    relations: std::collections::BTreeMap::new(),
                    params: Some(params),
                    codec: None,
                    opaque_class: None,
                    schema_ref: None,
                    evidence: None,
                    notes: None,
                }),
                verified: Some(true),
            }],
        };

        // 1. Default codec ("lz77") works without specifying `codec` param.
        let outcome = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "hero_stats".to_string(),
                input: BatchReplaceInput::Json(serde_json::json!({
                    "rows": [{ "hp": 555, "atk": 77 }]
                })),
            }],
            &[],
            BatchOrder::CodeModsFirst,
            &BatchReplaceOptions::default(),
        )
        .expect("default lz77 schema replace");
        let new_slice = &outcome.rom[off..off + outcome.map.entries[0].size as usize];
        let dec = decode_compressed_slice("lz77", new_slice).expect("decode lz77");
        assert_eq!(&dec[..2], &[0x11, 0x22]);
        assert_eq!(u16::from_le_bytes([dec[2], dec[3]]), 555);
        assert_eq!(dec[4], 77);
        assert_eq!(dec[6], 0x33);

        // 2. Collision detection catches a code mod inside the zero-padded shrunk capacity tail.
        let tail_err = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "hero_stats".to_string(),
                input: BatchReplaceInput::Bytes(vec![0xAA; 4]),
            }],
            &[CodeMod::Raw {
                label: "tail_hit".to_string(),
                offset: off + 40,
                bytes: vec![0x00, 0x00],
                expected: None,
            }],
            BatchOrder::ReplacementsFirst,
            &BatchReplaceOptions::default(),
        )
        .expect_err("must detect collision in shrunk capacity tail");
        assert!(tail_err.contains("collision"), "unexpected err: {tail_err}");

        // 3. Collision detection catches a code mod overlapping a relocated pointer patch site.
        let ptr_err = replace_batch_with_code_mods(
            &rom,
            &map,
            &[BatchReplacement {
                id: "hero_stats".to_string(),
                input: BatchReplaceInput::Bytes(vec![0xBB; 80]),
            }],
            &[CodeMod::Raw {
                label: "ptr_hit".to_string(),
                offset: ptr_off,
                bytes: vec![0x00, 0x00, 0x00, 0x00],
                expected: None,
            }],
            BatchOrder::ReplacementsFirst,
            &BatchReplaceOptions {
                allow_relocate: true,
                ..BatchReplaceOptions::default()
            },
        )
        .expect_err("must detect collision at relocated pointer patch site");
        assert!(ptr_err.contains("collision"), "unexpected err: {ptr_err}");
    }
}
