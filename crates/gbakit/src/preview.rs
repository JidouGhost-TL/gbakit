//! Reusable GBA asset extraction, RGBA preview rendering, audio synthesis/WAV
//! preview, JPEG JFIF normalization, and studio container inspection.
//!
//! All processing operates purely on caller-supplied byte buffers with zero
//! filesystem or network access, shared by `gbakit-wasm` and native callers.

#![deny(unsafe_code)]

use crate::asset_map::decode_compressed_slice;
use gba_gfx::{
    decode_palette, decode_tile_4bpp, decode_tile_8bpp, render_palette_swatch_rgba,
    screen_block_entry_index,
};
use gba_sound::{
    decompile_track_to_midi_events, detect_sound_engines, encode_wav_pcm16_mono, extract_pcm_i8,
    parse_song_header, parse_song_table, parse_voicegroup, rom_ptr_to_offset,
    scan_m4a_wavedata_chains, DetectedSoundEngine, MidiEventKind,
};
use serde_json::{json, Value as JsonValue};

/// Maximum RGBA image buffer size allowed in preview rendering (16 MiB).
pub const MAX_PREVIEW_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum tiles per row override for tile sheet rendering.
pub const MAX_TILES_PER_ROW: u32 = 128;
/// Maximum number of PCM samples rendered in a single audio preview (~4 MiB WAV).
pub const MAX_AUDIO_PREVIEW_SAMPLES: usize = 2_000_000;
/// Maximum sub-entries returned per studio archive / table inspection.
pub const MAX_INSPECT_SUBENTRIES: usize = 512;

/// Rendered RGBA image output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImageOutput {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Rendered palette swatch output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PalettePreviewOutput {
    pub count: u32,
    pub sub_palettes: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decoded audio asset preview output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPreviewOutput {
    pub wav: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u32,
    pub sample_count: u32,
    pub duration_ms: u32,
    pub encoding: String,
}

/// Convert a [`DetectedSoundEngine`] into its compact JSON representation.
pub fn sound_engine_to_json(engine: &DetectedSoundEngine) -> JsonValue {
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
pub fn parse_asset_format(format: &str) -> (Option<&'static str>, u8) {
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
    } else if lower.contains("pucrunch") {
        Some("pucrunch")
    } else if lower.contains("bpe-marvelous") || lower.contains("bpe_marvelous") {
        Some("bpe-marvelous")
    } else if lower.contains("bpe-namco") || lower.contains("bpe_namco") {
        Some("bpe-namco")
    } else if lower.contains("bpe") {
        Some("bpe")
    } else if lower.contains("rnc2") {
        Some("rnc2")
    } else if lower.contains("alphadream-lz") || lower.contains("alphadream_lz") {
        Some("alphadream-lz")
    } else if lower.contains("visual-impact-lz87")
        || lower.contains("visual_impact_lz87")
        || lower.contains("lz87")
    {
        Some("visual-impact-lz87")
    } else if lower.contains("gzip") {
        Some("gzip")
    } else if lower.contains("zlib") {
        Some("zlib")
    } else if lower.contains("rfx-rar20")
        || lower.contains("rfx_rar20")
        || lower.contains("rar20")
    {
        Some("rfx-rar20")
    } else if lower.contains("eurocom-edl")
        || lower.contains("eurocom_edl")
        || lower == "edl"
        || lower.starts_with("edl-")
        || lower.starts_with("edl_")
        || lower.ends_with(".edl")
        || lower.contains(".edl-")
        || lower.contains(".edl_")
    {
        Some("eurocom-edl")
    } else {
        None
    };

    (codec, bpp)
}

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

/// Extract raw or decompressed asset bytes from `rom` at `offset..offset+length`.
pub fn extract_asset_bytes(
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
    let trimmed = format.trim();
    let (parsed_codec, _bpp) = parse_asset_format(trimmed);
    let codec_opt = parsed_codec.or_else(|| {
        trimmed
            .len()
            .ge(&9)
            .then(|| trimmed.get(..9))
            .flatten()
            .filter(|prefix| prefix.eq_ignore_ascii_case("compress."))
            .map(|_| trimmed)
    });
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
        decode_compressed_slice(codec, slice).map_err(|e| format!("decompress {codec}: {e}"))
    } else {
        Ok(slice.to_vec())
    }
}

/// Decode raw, compressed, or studio-format tiles/sprites into an RGBA image.
pub fn preview_asset_rgba(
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
    let tile_data = extract_asset_bytes(rom, offset, length, format)?;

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
    if rgba_len > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "tile sheet image ({width}x{height} = {rgba_len} bytes) exceeds {MAX_PREVIEW_IMAGE_BYTES}-byte limit"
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

/// Decode a raw or compressed GBA BGR555 palette and render a swatch sheet.
pub fn preview_palette_rgba(
    rom: &[u8],
    offset: u32,
    length: u32,
    format: &str,
) -> Result<PalettePreviewOutput, String> {
    let raw = extract_asset_bytes(rom, offset, length, format)?;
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

/// Composite a GBA screenblock tilemap with a 4bpp/8bpp tileset and BGR555 palette,
/// honoring H-flip, V-flip, and 4bpp palette bank bits.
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
) -> Result<RgbaImageOutput, String> {
    let tilemap_data =
        extract_asset_bytes(rom, tilemap_offset, tilemap_length, tilemap_format)?;
    let tile_data = extract_asset_bytes(rom, tiles_offset, tiles_length, tiles_format)?;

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
    if rgba_len > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "composite tilemap ({width_px}x{height_px} = {rgba_len} bytes) exceeds {MAX_PREVIEW_IMAGE_BYTES}-byte limit"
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

/// Detect GBA audio engines and enumerate playable sound tracks / samples as JSON.
pub fn discover_sound_tracks(rom: &[u8]) -> Result<String, String> {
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

/// Render a discovered GBA sound track to a 16-bit mono RIFF/PCM WAV buffer,
/// clamping duration to `1.0..=15.0` seconds and silencing channels set in `mute_mask`.
pub fn render_sound_track_wav(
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
            return encode_wav_pcm16_mono(SAMPLE_RATE, &vec![0i16; total_samples])
                .map_err(|e| format!("encode WAV: {e}"));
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
        return encode_wav_pcm16_mono(rate, &samples).map_err(|e| format!("encode WAV: {e}"));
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
        let mut active_notes: Vec<(u8, f32, u8, usize)> = Vec::new();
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

    encode_wav_pcm16_mono(SAMPLE_RATE, &pcm16).map_err(|e| format!("encode WAV: {e}"))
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
    if rgba_len > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "mobius tileset image ({width}x{height}) exceeds {MAX_PREVIEW_IMAGE_BYTES}-byte limit"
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
    if rgba_len == 0 || rgba_len > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "torus texture dimensions ({}x{}) invalid or exceed limit",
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
                    if w > 0 && h > 0 && !rgba.is_empty() && rgba.len() <= MAX_PREVIEW_IMAGE_BYTES {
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
                    if w > 0 && h > 0 && !rgba.is_empty() && rgba.len() <= MAX_PREVIEW_IMAGE_BYTES {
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
    if w == 0 || h == 0 || rgba.len() > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "studio.digitaleclipse-sprite-bank image ({w}x{h}) invalid or exceeds limit"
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
    if w == 0 || h == 0 || rgba.len() > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "studio.dimps-bg image ({w}x{h}) invalid or exceeds limit"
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
    if w == 0 || h == 0 || rgba.len() > MAX_PREVIEW_IMAGE_BYTES {
        return Err(format!(
            "studio.dimps-stage-map metatile ({w}x{h}) invalid or exceeds limit"
        ));
    }
    Ok(RgbaImageOutput {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

/// Parse an embedded `gfx.jpeg-jfif` image at `offset..offset+length` and return
/// standard JFIF JPEG bytes (normalizing Digital Eclipse's `0xFF1A` SOS marker to `0xFFDA`).
pub fn normalize_jpeg_jfif(rom: &[u8], offset: u32, length: u32) -> Result<Vec<u8>, String> {
    let slice = slice_checked(rom, offset, length)?;
    let jpg = gba_rom::formats::jpeg_jfif::parse(slice)
        .map_err(|e| format!("parse gfx.jpeg-jfif: {e}"))?;
    Ok(jpg.to_standard_jpeg())
}

/// Synthesize a lightweight 8 kHz mono PCM16 envelope preview from GSM 06.10 Full-Rate frames
/// (each 33-byte frame = 160 samples = 20 ms at 8000 Hz) using each subframe's 6-bit `xmaxc`
/// energy parameter and quantized RPE pulse signs.
pub fn synthesize_gsm0610_preview_pcm16(frames: &[[u8; 33]], max_samples: usize) -> Vec<i16> {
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

/// Decode a mapped audio asset into a playable 16-bit mono RIFF/PCM WAV buffer.
pub fn preview_audio_asset_wav(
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
                        .map(|s| {
                            (i32::from(s) * 128).clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                                as i16
                        })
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
        "audio.gba-pcm8"
        | "audio.pcm8-raw"
        | "audio.gax-sample"
        | "audio.musyx-sample"
        | "audio.ead-sma-sample"
        | "audio.sonix-sample"
        | "audio.rare-sample"
        | "audio.konami-sample"
        | "audio.logik-sample"
        | "audio.paragon5-sample"
        | "audio.rd1-sample"
        | "audio.southpaw-sample"
        | "audio.natsume-sample"
        | "audio.delaney-sample"
        | "audio.fullfat-sample"
        | "audio.hudson-jp-sample"
        | "audio.skyworks-pcm-sample"
        | "audio.skyworks-hybrid-sample"
        | "audio.webfoot-sample"
        | "audio.torus-gba-sample" => {
            let (payload, default_rate, enc) = match fmt.as_str() {
                "audio.ead-sma-sample" => {
                    if slice.len() <= 16 {
                        return Err(format!(
                            "{fmt} slice too short ({} bytes; need > 16)",
                            slice.len()
                        ));
                    }
                    let hdr_rate =
                        u32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]);
                    let rate = if (4_000..=48_000).contains(&hdr_rate) {
                        hdr_rate
                    } else {
                        13_379
                    };
                    (&slice[16..], rate, "pcm-s8-ead-sma")
                }
                "audio.musyx-sample" | "audio.natsume-sample" | "audio.fullfat-sample" => {
                    if slice.len() <= 16 {
                        return Err(format!(
                            "{fmt} slice too short ({} bytes; need > 16)",
                            slice.len()
                        ));
                    }
                    (&slice[16..], 13_379, "pcm-s8-headered")
                }
                "audio.hudson-jp-sample" => {
                    if slice.len() <= 6 {
                        return Err(format!(
                            "{fmt} slice too short ({} bytes; need > 6)",
                            slice.len()
                        ));
                    }
                    (&slice[6..], 13_379, "pcm-s8-hudson-jp")
                }
                _ => (slice, 13_379, "pcm-s8-sample"),
            };
            let rate = if sample_rate_override > 0 {
                sample_rate_override
            } else {
                default_rate
            };
            let pcm: Vec<i16> = payload
                .iter()
                .take(MAX_AUDIO_PREVIEW_SAMPLES)
                .map(|&b| i16::from(b as i8) << 8)
                .collect();
            (rate, pcm, enc)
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
    let wav = encode_wav_pcm16_mono(sample_rate, &pcm16).map_err(|e| format!("encode WAV: {e}"))?;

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

/// Inspect a studio archive, pointer table, text table, or embedded image entry
/// and return structured JSON describing its sub-entries, metadata, or decoded strings.
pub fn inspect_studio_asset(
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
        gba_rom::formats::FORMAT_ID_WILL_SPRITE_PACK => {
            let pack = gba_rom::formats::will_sprite_pack::parse_will_sprite_pack(slice)
                .map_err(|e| format!("parse studio.will-sprite-pack: {e}"))?;
            let hdr_len = gba_rom::formats::will_sprite_pack::WILL_FRAME_HEADER_LEN;
            let total = pack.frame_offsets.len();
            let entries: Vec<JsonValue> = pack
                .frame_offsets
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, &f_start)| {
                    let f_end = pack
                        .frame_offsets
                        .get(idx + 1)
                        .copied()
                        .unwrap_or(pack.sec2_off)
                        .min(slice.len());
                    let frame_size = f_end.saturating_sub(f_start);
                    let comp_size = frame_size.saturating_sub(hdr_len);
                    let abs_off = base.saturating_add(f_start);
                    json!({
                        "index": idx,
                        "name": format!("frame_{idx:04}"),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": frame_size,
                        "kind": "WillPackFrame",
                        "detail": format!("rel +0x{f_start:X}, {comp_size} B compressed"),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_WILL_SPRITE_PACK,
                "kind": "archive",
                "summary": format!(
                    "Will Sprite Pack: {total} frames, {} sec0 entries, method {} ({} B)",
                    pack.sec0_count, pack.frame0_method, pack.total_size
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "sec0_off": pack.sec0_off,
                    "sec1_off": pack.sec1_off,
                    "sec2_off": pack.sec2_off,
                    "total_size": pack.total_size,
                    "sec0_count": pack.sec0_count,
                    "frame_count": total,
                    "frame0_method": pack.frame0_method,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_NS_PACK => {
            let pack = gba_rom::formats::ns_pack::parse_ns_pack(slice)
                .map_err(|e| format!("parse studio.ns-pack: {e}"))?;
            let entries = vec![json!({
                "index": 0,
                "name": pack.name,
                "offset": base,
                "offset_hex": format!("0x{base:08X}"),
                "size": pack.decoded.len(),
                "kind": "NsLz",
                "detail": format!(
                    "flags=0x{:04X}, {} B comp -> {} B dec",
                    pack.flags,
                    pack.compressed.len(),
                    pack.decoded.len()
                ),
            })];
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_NS_PACK,
                "kind": "archive",
                "summary": format!(
                    "NS Pack `{}`: {} B compressed -> {} B decoded (flags 0x{:04X})",
                    pack.name,
                    pack.compressed.len(),
                    pack.decoded.len(),
                    pack.flags
                ),
                "entry_count": 1,
                "truncated": false,
                "has_visual_preview": false,
                "metadata": {
                    "name": pack.name,
                    "flags": pack.flags,
                    "compressed_bytes": pack.compressed.len(),
                    "decoded_bytes": pack.decoded.len(),
                    "consumed_len": pack.consumed_len,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_CAPCOM_RMF_BANK => {
            match gba_rom::formats::capcom_rmf_bank::validate_descriptor_table_slice(slice) {
                Ok(()) => {
                    let total = slice.len() / 8;
                    let entries: Vec<JsonValue> = (0..total)
                        .take(MAX_INSPECT_SUBENTRIES)
                        .map(|idx| {
                            let eoff = idx * 8;
                            let rel_offset = u32::from_le_bytes([
                                slice[eoff],
                                slice[eoff + 1],
                                slice[eoff + 2],
                                slice[eoff + 3],
                            ]);
                            let decomp_size =
                                u16::from_le_bytes([slice[eoff + 4], slice[eoff + 5]]);
                            let flags = u16::from_le_bytes([slice[eoff + 6], slice[eoff + 7]]);
                            let abs_off = base.saturating_add(eoff);
                            json!({
                                "index": idx,
                                "name": format!("entry_{idx:04}"),
                                "offset": abs_off,
                                "offset_hex": format!("0x{abs_off:08X}"),
                                "size": decomp_size,
                                "kind": "CapcomRmfLz",
                                "detail": format!("data +0x{rel_offset:X}, {decomp_size} B dec, flags=0x{flags:04X}"),
                            })
                        })
                        .collect();
                    json!({
                        "format_id": gba_rom::formats::FORMAT_ID_CAPCOM_RMF_BANK,
                        "kind": "archive",
                        "summary": format!(
                            "Capcom RMF LZ Bank descriptor table: {total} entries ({} B)",
                            slice.len()
                        ),
                        "entry_count": total,
                        "truncated": total > MAX_INSPECT_SUBENTRIES,
                        "has_visual_preview": false,
                        "metadata": {
                            "extent_kind": "descriptor_table",
                            "entry_count": total,
                            "table_size": slice.len(),
                        },
                        "entries": entries,
                    })
                }
                Err(table_err) => {
                    let matched = gba_rom::formats::capcom_rmf_bank::scan_capcom_rmf_bank(rom)
                        .into_iter()
                        .find(|ext| ext.offset == base && ext.size == slice.len());
                    if let Some(ext) = matched {
                        let entries = vec![json!({
                            "index": 0,
                            "name": "capcom_rmf_data_bank",
                            "offset": base,
                            "offset_hex": format!("0x{base:08X}"),
                            "size": slice.len(),
                            "kind": "CapcomRmfLzDataBank",
                            "detail": format!("subkind={}, {} B", ext.subkind, ext.size),
                        })];
                        json!({
                            "format_id": gba_rom::formats::FORMAT_ID_CAPCOM_RMF_BANK,
                            "kind": "archive",
                            "summary": format!(
                                "Capcom RMF LZ Bank data payload: {} B",
                                slice.len()
                            ),
                            "entry_count": 1,
                            "truncated": false,
                            "has_visual_preview": false,
                            "metadata": {
                                "extent_kind": "compressed_data_bank",
                                "byte_len": slice.len(),
                            },
                            "entries": entries,
                        })
                    } else {
                        return Err(format!("parse studio.capcom-rmf-bank: {table_err}"));
                    }
                }
            }
        }
        gba_rom::formats::FORMAT_ID_STRIDED_DIR_ARCHIVE => {
            let arch = gba_rom::formats::strided_dir_archive::parse(slice)
                .map_err(|e| format!("parse studio.strided-dir-archive: {e}"))?;
            let total = arch.entries.len();
            let payload_base = match arch.mode {
                gba_rom::formats::strided_dir_archive::StridedDirMode::RelativeToPayload => {
                    arch.table_offset + total * arch.stride_bytes
                }
                _ => 0usize,
            };
            let entries: Vec<JsonValue> = arch
                .entries
                .iter()
                .enumerate()
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|(idx, ent)| {
                    let abs_off = if ent.raw_offset >= gba_rom::ROM_BUS_BASE {
                        ent.raw_offset.saturating_sub(gba_rom::ROM_BUS_BASE) as usize
                    } else {
                        base.saturating_add(payload_base.saturating_add(ent.raw_offset as usize))
                    };
                    json!({
                        "index": idx,
                        "name": format!("entry_{idx:04}"),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": ent.size,
                        "kind": "StridedDirEntry",
                        "detail": format!("raw_offset=0x{:X}, {} B", ent.raw_offset, ent.size),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_STRIDED_DIR_ARCHIVE,
                "kind": "archive",
                "summary": format!(
                    "Strided Directory Archive ({:?}): {total} entries, stride {} B ({} B)",
                    arch.mode, arch.stride_bytes, arch.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "mode": format!("{:?}", arch.mode),
                    "stride_bytes": arch.stride_bytes,
                    "table_offset": arch.table_offset,
                    "entry_count": total,
                    "consumed_end": arch.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_VV_HEADERED_BANK => {
            let bank = gba_rom::formats::vv_headered_bank::parse(slice)
                .map_err(|e| format!("parse studio.vv-headered-bank: {e}"))?;
            let total = bank.offsets.len().saturating_sub(1);
            let entries: Vec<JsonValue> = (0..total)
                .take(MAX_INSPECT_SUBENTRIES)
                .map(|idx| {
                    let rel_off = bank.offsets[idx] as usize;
                    let abs_off = base.saturating_add(rel_off);
                    let sz = bank.entry_bytes(idx).map_or(0, |b| b.len());
                    json!({
                        "index": idx,
                        "name": format!("entry_{idx:04}"),
                        "offset": abs_off,
                        "offset_hex": format!("0x{abs_off:08X}"),
                        "size": sz,
                        "kind": "VvBankEntry",
                        "detail": format!("rel +0x{rel_off:X}, {sz} B"),
                    })
                })
                .collect();
            json!({
                "format_id": gba_rom::formats::FORMAT_ID_VV_HEADERED_BANK,
                "kind": "archive",
                "summary": format!(
                    "VV Headered Bank (v{}): {total} entries, table @ +0x{:X} ({} B)",
                    bank.version, bank.table_off, bank.consumed_end
                ),
                "entry_count": total,
                "truncated": total > MAX_INSPECT_SUBENTRIES,
                "has_visual_preview": false,
                "metadata": {
                    "table_off": bank.table_off,
                    "header_meta": bank.header_meta,
                    "version": bank.version,
                    "entry_count": total,
                    "consumed_end": bank.consumed_end,
                },
                "entries": entries,
            })
        }
        gba_rom::formats::FORMAT_ID_CHUNSOFT_SIRO => {
            let asset = gba_rom::formats::chunsoft_siro::parse(slice)
                .map_err(|e| format!("parse studio.chunsoft-siro-at4p: {e}"))?;
            match asset {
                gba_rom::formats::chunsoft_siro::ChunsoftSiroAsset::PksDir(arch) => {
                    let total = arch.entries.len();
                    let entries: Vec<JsonValue> = arch
                        .entries
                        .iter()
                        .enumerate()
                        .take(MAX_INSPECT_SUBENTRIES)
                        .map(|(idx, ent)| {
                            let abs_off = base.saturating_add(ent.data_offset);
                            json!({
                                "index": idx,
                                "name": ent.name,
                                "offset": abs_off,
                                "offset_hex": format!("0x{abs_off:08X}"),
                                "size": ent.data_len,
                                "kind": "PksDirEntry",
                                "detail": format!("rel +0x{:X}, {} B", ent.data_offset, ent.data_len),
                            })
                        })
                        .collect();
                    json!({
                        "format_id": gba_rom::formats::FORMAT_ID_CHUNSOFT_SIRO,
                        "kind": "archive",
                        "summary": format!(
                            "Chunsoft PKSDIR0 Archive: {total} entries, base 0x{:08X} ({} B)",
                            arch.base_addr, arch.consumed_end
                        ),
                        "entry_count": total,
                        "truncated": total > MAX_INSPECT_SUBENTRIES,
                        "has_visual_preview": false,
                        "metadata": {
                            "variant": "pksdir0",
                            "base_addr": format!("0x{:08X}", arch.base_addr),
                            "entry_count": total,
                            "consumed_end": arch.consumed_end,
                        },
                        "entries": entries,
                    })
                }
                gba_rom::formats::chunsoft_siro::ChunsoftSiroAsset::SiroAt4p(siro) => {
                    let decoded_bytes =
                        gba_compress::decode_at4p(&siro.at4p_raw, gba_compress::DEFAULT_MAX_OUTPUT)
                            .ok()
                            .map(|d| d.bytes.len());
                    let magic = String::from_utf8_lossy(&siro.magic).into_owned();
                    let entries = vec![json!({
                        "index": 0,
                        "name": "siro_at4p_payload",
                        "offset": base,
                        "offset_hex": format!("0x{base:08X}"),
                        "size": decoded_bytes.unwrap_or(siro.at4p_raw.len()),
                        "kind": "SiroAt4p",
                        "detail": format!(
                            "magic={magic}, {} B comp{}",
                            siro.at4p_raw.len(),
                            decoded_bytes.map_or(String::new(), |n| format!(" -> {n} B dec"))
                        ),
                    })];
                    json!({
                        "format_id": gba_rom::formats::FORMAT_ID_CHUNSOFT_SIRO,
                        "kind": "archive",
                        "summary": format!(
                            "Chunsoft {magic} AT4P container: {} B compressed{}",
                            siro.at4p_raw.len(),
                            decoded_bytes.map_or(String::new(), |n| format!(" -> {n} B decoded"))
                        ),
                        "entry_count": 1,
                        "truncated": false,
                        "has_visual_preview": false,
                        "metadata": {
                            "variant": "siro_at4p",
                            "magic": magic,
                            "data_ptr": format!("0x{:08X}", siro.data_ptr),
                            "reloc_ptr": format!("0x{:08X}", siro.reloc_ptr),
                            "reserved": siro.reserved,
                            "compressed_bytes": siro.at4p_raw.len(),
                            "decoded_bytes": decoded_bytes,
                        },
                        "entries": entries,
                    })
                }
                gba_rom::formats::chunsoft_siro::ChunsoftSiroAsset::At4p(standalone) => {
                    let decoded_bytes =
                        gba_compress::decode_at4p(&standalone.raw, gba_compress::DEFAULT_MAX_OUTPUT)
                            .ok()
                            .map(|d| d.bytes.len());
                    let entries = vec![json!({
                        "index": 0,
                        "name": "at4p_payload",
                        "offset": base,
                        "offset_hex": format!("0x{base:08X}"),
                        "size": decoded_bytes.unwrap_or(standalone.raw.len()),
                        "kind": "At4p",
                        "detail": format!(
                            "{} B comp{}",
                            standalone.raw.len(),
                            decoded_bytes.map_or(String::new(), |n| format!(" -> {n} B dec"))
                        ),
                    })];
                    json!({
                        "format_id": gba_rom::formats::FORMAT_ID_CHUNSOFT_SIRO,
                        "kind": "archive",
                        "summary": format!(
                            "Chunsoft standalone AT4P stream: {} B compressed{}",
                            standalone.raw.len(),
                            decoded_bytes.map_or(String::new(), |n| format!(" -> {n} B decoded"))
                        ),
                        "entry_count": 1,
                        "truncated": false,
                        "has_visual_preview": false,
                        "metadata": {
                            "variant": "standalone_at4p",
                            "compressed_bytes": standalone.raw.len(),
                            "decoded_bytes": decoded_bytes,
                        },
                        "entries": entries,
                    })
                }
            }
        }
        other => {
            return Err(format!(
                "unsupported studio/table inspection format '{other}'"
            ));
        }
    };

    serde_json::to_string(&payload).map_err(|e| format!("serialize studio inspection JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_rom::formats::deflate_streams::{GzipStream, ZlibStream};

    #[test]
    fn parse_asset_format_supports_all_extended_codec_short_names_and_suffixes() {
        let cases = [
            ("pucrunch", (Some("pucrunch"), 4)),
            ("pucrunch-8bpp", (Some("pucrunch"), 8)),
            ("compress.pucrunch-4bpp", (Some("pucrunch"), 4)),
            ("bpe", (Some("bpe"), 4)),
            ("bpe-4bpp", (Some("bpe"), 4)),
            ("bpe-marvelous", (Some("bpe-marvelous"), 4)),
            ("bpe_marvelous-8bpp", (Some("bpe-marvelous"), 8)),
            ("bpe-namco", (Some("bpe-namco"), 4)),
            ("bpe_namco-8bpp", (Some("bpe-namco"), 8)),
            ("rnc2", (Some("rnc2"), 4)),
            ("rnc2-8bpp", (Some("rnc2"), 8)),
            ("compress.rnc2-4bpp", (Some("rnc2"), 4)),
            ("alphadream-lz", (Some("alphadream-lz"), 4)),
            ("alphadream_lz-8bpp", (Some("alphadream-lz"), 8)),
            ("compress.alphadream-lz-4bpp", (Some("alphadream-lz"), 4)),
            ("visual-impact-lz87", (Some("visual-impact-lz87"), 4)),
            ("visual_impact_lz87-8bpp", (Some("visual-impact-lz87"), 8)),
            ("lz87", (Some("visual-impact-lz87"), 4)),
            ("lz87-8bpp", (Some("visual-impact-lz87"), 8)),
            ("gzip", (Some("gzip"), 4)),
            ("gzip-4bpp", (Some("gzip"), 4)),
            ("compress.gzip-8bpp", (Some("gzip"), 8)),
            ("zlib", (Some("zlib"), 4)),
            ("zlib-8bpp", (Some("zlib"), 8)),
            ("compress.zlib-4bpp", (Some("zlib"), 4)),
            ("rfx-rar20", (Some("rfx-rar20"), 4)),
            ("rfx_rar20-8bpp", (Some("rfx-rar20"), 8)),
            ("rar20", (Some("rfx-rar20"), 4)),
            ("rar20-4bpp", (Some("rfx-rar20"), 4)),
            ("eurocom-edl", (Some("eurocom-edl"), 4)),
            ("eurocom_edl-8bpp", (Some("eurocom-edl"), 8)),
            ("edl", (Some("eurocom-edl"), 4)),
            ("edl-4bpp", (Some("eurocom-edl"), 4)),
            ("compress.eurocom-edl-8bpp", (Some("eurocom-edl"), 8)),
        ];

        for (input, expected) in cases {
            assert_eq!(
                parse_asset_format(input),
                expected,
                "unexpected parse_asset_format result for {input:?}"
            );
        }
    }

    #[test]
    fn extract_asset_bytes_roundtrips_gzip_and_zlib_short_and_suffixed_formats() {
        let plain: Vec<u8> = (0u8..128).collect();

        let gzip_bytes = GzipStream::compress(&plain)
            .expect("gzip compress")
            .to_bytes()
            .expect("gzip serialize");
        let zlib_bytes = ZlibStream::compress(&plain)
            .expect("zlib compress")
            .to_bytes()
            .expect("zlib serialize");

        let mut rom = vec![0xFFu8; 0x400];
        let gzip_off = 0x40usize;
        let zlib_off = 0x200usize;
        rom[gzip_off..gzip_off + gzip_bytes.len()].copy_from_slice(&gzip_bytes);
        rom[zlib_off..zlib_off + zlib_bytes.len()].copy_from_slice(&zlib_bytes);

        for fmt in ["gzip", "gzip-4bpp", "compress.gzip", "compress.gzip-8bpp"] {
            let out = extract_asset_bytes(&rom, gzip_off as u32, gzip_bytes.len() as u32, fmt)
                .unwrap_or_else(|e| panic!("extract_asset_bytes({fmt:?}) failed: {e}"));
            assert_eq!(out, plain, "gzip mismatch for {fmt:?}");

            let out_auto = extract_asset_bytes(&rom, gzip_off as u32, 0, fmt)
                .unwrap_or_else(|e| panic!("extract_asset_bytes({fmt:?}, len=0) failed: {e}"));
            assert_eq!(out_auto, plain, "gzip auto-length mismatch for {fmt:?}");
        }

        for fmt in ["zlib", "zlib-4bpp", "compress.zlib", "compress.zlib-8bpp"] {
            let out = extract_asset_bytes(&rom, zlib_off as u32, zlib_bytes.len() as u32, fmt)
                .unwrap_or_else(|e| panic!("extract_asset_bytes({fmt:?}) failed: {e}"));
            assert_eq!(out, plain, "zlib mismatch for {fmt:?}");

            let out_auto = extract_asset_bytes(&rom, zlib_off as u32, 0, fmt)
                .unwrap_or_else(|e| panic!("extract_asset_bytes({fmt:?}, len=0) failed: {e}"));
            assert_eq!(out_auto, plain, "zlib auto-length mismatch for {fmt:?}");
        }
    }

    #[test]
    fn preview_audio_asset_wav_unsigned_pcm8_and_short_header_rejection() {
        let rom = [0x80u8, 0x00, 0xFF, 0x40];
        for fmt in ["pcm8-u8", "u8", "unsigned"] {
            let out = preview_audio_asset_wav(&rom, 0, 4, fmt, 13_379)
                .unwrap_or_else(|e| panic!("preview_audio_asset_wav({fmt:?}) failed: {e}"));
            assert_eq!(out.sample_count, 4);
            assert_eq!(i16::from_le_bytes([out.wav[44], out.wav[45]]), 0);
            assert_eq!(i16::from_le_bytes([out.wav[46], out.wav[47]]), i16::MIN);
            assert_eq!(i16::from_le_bytes([out.wav[48], out.wav[49]]), 127 << 8);
        }

        let short16 = [0u8; 16];
        for fmt in [
            "audio.ead-sma-sample",
            "audio.musyx-sample",
            "audio.natsume-sample",
            "audio.fullfat-sample",
        ] {
            assert!(
                preview_audio_asset_wav(&short16, 0, 16, fmt, 0).is_err(),
                "{fmt} should reject <= 16-byte slice"
            );
        }
        let short6 = [0u8; 6];
        assert!(
            preview_audio_asset_wav(&short6, 0, 6, "audio.hudson-jp-sample", 0).is_err(),
            "audio.hudson-jp-sample should reject <= 6-byte slice"
        );
    }
}
