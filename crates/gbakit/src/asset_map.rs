//! Declarative ROM asset maps (`formatkit.asset-map.v1`) for Game Boy Advance ROMs.
//!
//! Provides schema-exact types, fast multi-scanner auto-generation, non-destructive
//! `--merge` upgrades, verification (bounds, SHA-256, and test-decoding), Markdown
//! reporting, and map-driven asset export.

#![deny(unsafe_code)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::schema_data::{decode_schema_json, verify_schema_data, FORMAT_ID_DATA_SCHEMA};
use gba_compress::{
    decode_a2m_lzss, decode_artoon_pack, decode_at4p, decode_av_chas, decode_banpresto_fc_lz,
    decode_bpe_marvelous, decode_bpe_namco, decode_camelot_format0, decode_camelot_format1,
    decode_camelot_format1_raw, decode_camelot_format2, decode_camelot_lz, decode_capcom_rmf_lz,
    decode_crawfish_lznp, decode_crawfish_lznp_raw,
    decode_culture_brain_lz, decode_diff_filter, decode_ecd_lzss, decode_eighting_4bpp_framed,
    decode_eighting_lz,
    decode_exient_dpcm4, decode_ez00, decode_griptonite_huff, decode_griptonite_m3,
    decode_hudson80, decode_hudson_lz, decode_huffman, decode_humansoft_lz, decode_impa,
    decode_in2games_lzss, decode_jorudan_lz, decode_konami_dict, decode_konami_lzff,
    decode_konami_mugenborg_lz,
    decode_lha, decode_lh5_raw_framed, decode_lz11, decode_lz77, decode_majesco_nibble_rle, decode_metro3d_rle,
    decode_mindseye_lz, decode_mobius_lz, decode_mobius_lz12, decode_mobius_rle,
    decode_konami_kce_lz, decode_konami_kce_lz4, decode_namco_dict13, decode_natsume_le,
    decode_ns_lz, decode_nsp8, decode_pocket_aplib, decode_srw_affine, decode_tdk_be24_lz,
    decode_vanguard_lzss,
    decode_ff6_lzss, decode_shinen_lzsh, decode_shinen_lzss, decode_tose_mdtp, decode_will_pack,
    decode_artoon_be24_lzss, decode_zlib_notrailer,
    decode_helixe_bitmask_rle, decode_griptonite_lzrle, decode_griptonite_lzrle_v1, decode_raylight_pucrunch, decode_refpack,
    decode_visual_impact_rnc2,
    decode_pucrunch, decode_razorback_pucrunch, decode_tose70,
    decode_rare_ahuff, decode_rare_huff50, decode_rle, decode_rle_excl, decode_rnc2, decode_sgga,
    decode_shinen_mode7, decode_silicon_dreams_rle, decode_spd1_rle, decode_stellvia_f2,
    decode_sting_lz16, decode_takara_dpcm, decode_tonkinhouse_lz, decode_treasure_lz,
    decode_vv_rle_tilemap,
    decode_webfoot_lz,
    decode_winkysoft_lz, decode_youkaidou_lzss, ARTOON_PACK_MAX_OUTPUT, AV_CHAS_MAX_OUTPUT,
    BANPRESTO_FC_LZ_MAX_OUTPUT, BPE_MAX_OUTPUT, CAMELOT_LZ_MAX_OUTPUT, CAPCOM_RMF_LZ_MAX_OUTPUT,
    CRAWFISH_LZNP_MAX_OUTPUT, CULTURE_BRAIN_LZ_MAX_OUTPUT, DEFAULT_MAX_OUTPUT, ECD_LZSS_MAX_OUTPUT,
    EIGHTING_4BPP_MAX_OUTPUT, EIGHTING_LZ_MAX_OUTPUT, EXIENT_DPCM4_MAX_OUTPUT, HUDSON80_MAX_OUTPUT,
    HUMANSOFT_LZ_MAX_OUTPUT, IMPA_MAX_OUTPUT, IN2GAMES_LZSS_MAX_OUTPUT, JORUDAN_LZ_MAX_OUTPUT,
    HELIXE_BITMASK_RLE_MAX_OUTPUT, KONAMI_LZFF_MAX_OUTPUT, KONAMI_MUGENBORG_LZ_MAX_OUTPUT,
    LHA_MAX_OUTPUT, MAGIC_CRAWFISH_LZNP, MAGIC_RLE_EXCL, NS_LZ_MAX_OUTPUT, SHINEN_LZSS_MAX_OUTPUT,
    SPD1_RLE_MAX_OUTPUT, TAKARA_DPCM_MAX_OUTPUT, TDK_BE24_LZ_MAX_OUTPUT,
    TONKINHOUSE_LZ_MAX_OUTPUT,
    VISUAL_IMPACT_RNC2_MAX_OUTPUT, YOUKAIDOU_LZSS_MAX_OUTPUT,
    MINDSEYE_LZ_MAX_OUTPUT, MOBIUS_LZ12_MAX_OUTPUT, MOBIUS_LZ_MAX_OUTPUT, NAMCO_DICT13_MAX_OUTPUT,
    PUCRUNCH_MAX_OUTPUT, POCKET_APLIB_MAX_OUTPUT, SRW_AFFINE_MAX_OUTPUT, VANGUARD_LZSS_MAX_OUTPUT,
    KONAMI_KCE_LZ_MAX_OUTPUT, KONAMI_KCE_LZ4_MAX_OUTPUT,
    GRIPTONITE_LZRLE_MAX_OUTPUT, GRIPTONITE_LZRLE_V1_MAX_OUTPUT, RAYLIGHT_PUCRUNCH_MAX_OUTPUT, RAZORBACK_PUCRUNCH_MAX_OUTPUT, REFPACK_MAX_OUTPUT,
    TOSE70_MAX_OUTPUT,
    RARE_HUFF_MAX_OUTPUT, RLE_EXCL_MAX_OUTPUT,
    RNC2_MAX_OUTPUT, SGGA_MAX_OUTPUT, SHINEN_LZSH_MAX_OUTPUT, SILICON_DREAMS_RLE_MAX_OUTPUT, STELLVIA_F2_MAX_OUTPUT,
    FF6_LZSS_MAX_OUTPUT, TOSE_MDTP_MAX_OUTPUT, WILL_PACK_MAX_OUTPUT,
    ARTOON_BE24_LZSS_MAX_OUTPUT, ZLIB_NOTRAILER_MAX_OUTPUT,
    TREASURE_LZ_MAX_OUTPUT,
    VV_RLE_MAX_OUTPUT,
    WINKYSOFT_LZ_MAX_OUTPUT,
};
use gba_gfx::{
    decode_palette, decode_tile_4bpp, decode_tile_8bpp, render_palette_swatch_rgba, RawPngEncoder,
};
use gba_rom::formats::{
    FORMAT_ID_ART_SPRITE_FRAME_BANK, FORMAT_ID_MOBIUS_LZ12, FORMAT_ID_RAZORBACK_PUCRUNCH,
};
use gba_rom::{
    detect_rom_padding, extract_archive_entries, has_agb_nintendo_logo, parse_archive_at,
    scan_all_studio_formats, scan_archives, scan_embedded_multiboot, scan_multicart_subroms,
    scan_offset_table_archives, scan_pointer_tables, scan_ppu_transfers,
    validate_studio_format_slice, AgbHeader,
    ArchiveFormat, PointerTableScanOptions, PpuTargetKind,
    FORMAT_ID_A2M_ARCHIVE, FORMAT_ID_ALPHADREAM_LZ,
    FORMAT_ID_ANIM_FRAM, FORMAT_ID_ANP_ENGINE, FORMAT_ID_AUDIO_PCM8_POOL, FORMAT_ID_BANDAI_MMM,
    FORMAT_ID_BANPRESTO_SRW_BANK, FORMAT_ID_BARKING_LIZARDS_VFS,
    FORMAT_ID_BROCCOLI_DMS,
    FORMAT_ID_BROCCOLI_DSC, FORMAT_ID_BROCCOLI_MCM_PIPELINE, FORMAT_ID_BROCCOLI_MMM,
    FORMAT_ID_BROW,
    FORMAT_ID_BROWNIE_OFFSET_BANK,
    FORMAT_ID_CAMELOT_ARCHIVE, FORMAT_ID_CAMELOT_DATA_BANK, FORMAT_ID_CAMELOT_LZ,
    FORMAT_ID_CAMELOT_M4A_DPCM, FORMAT_ID_CAMELOT_SPRITE_BANK, FORMAT_ID_CAMELOT_TEXT_BANK,
    FORMAT_ID_CAPCOM_MMBN_SPRITE, FORMAT_ID_EIGHTING_SPRITE_FRAME, FORMAT_ID_KONAMI_MUGENBORG_GFX,
    FORMAT_ID_MINDSEYE_LZ,
    FORMAT_ID_CRAWFISH_SFA3_BANK, FORMAT_ID_VV_S3D,
    FORMAT_ID_CHUNSOFT_AT3P_STANDALONE, FORMAT_ID_CHUNSOFT_SIRO, FORMAT_ID_CLIMAX_AGB,
    FORMAT_ID_CLIMAX_GFX_BUNDLE, FORMAT_ID_COUNTED_OFFSET_BANK, FORMAT_ID_COUNTED_OFFSET_BANK_U16,
    FORMAT_ID_ALPHADREAM_UFB2, FORMAT_ID_MTO_GTA_BANK, FORMAT_ID_REL_OFFSET_BANK_U16,
    FORMAT_ID_CRAVE_BIBLE_HUFF,
    FORMAT_ID_CULTURE_BRAIN_LZ_PACK,
    FORMAT_ID_CULTURE_BRAIN_TILE_BANK,
    FORMAT_ID_NST_SOUNDBANK,
    FORMAT_ID_DE_ASSET_TABLE, FORMAT_ID_DE_CRS, FORMAT_ID_DE_LEVEL_TABLE, FORMAT_ID_DE_SPRITE_BANK,
    FORMAT_ID_AUDIO_PCM8, FORMAT_ID_DIMPS_BG, FORMAT_ID_DIMPS_SPRITE_BANK,
    FORMAT_ID_DIMPS_STAGE_MAP,
    FORMAT_ID_ENGINE_SW_SFX, FORMAT_ID_EUROCOM_EDL, FORMAT_ID_EZ00, FORMAT_ID_FLIGHTPLAN, FORMAT_ID_FULLFAT_SAMPLE_BANK,
    FORMAT_ID_GAX_FX_SAMPLE, FORMAT_ID_GFX_BITMAP_RGB555, FORMAT_ID_GFX_FONT_1BPP,
    FORMAT_ID_GFX_TILEMAP, FORMAT_ID_GFX_TILES_4BPP,
    FORMAT_ID_GFX_TILES_8BPP, FORMAT_ID_GIF, FORMAT_ID_GRIPTONITE_BG_M3,
    FORMAT_ID_GRIPTONITE_GFX, FORMAT_ID_GRIPTONITE_HUFF, FORMAT_ID_GRIPTONITE_RAW_BG,
    FORMAT_ID_GRIPTONITE_SPRITE_LZRLE, FORMAT_ID_GZIP, FORMAT_ID_HALFBRICK_HBPAK,
    FORMAT_ID_INDEPENDENT_ARTS_DAUP, FORMAT_ID_INTI_CREATES_GFX_BANK, FORMAT_ID_IS_ASC03,
    FORMAT_ID_JCG_ENGINE,
    FORMAT_ID_JPEG_JFIF, FORMAT_ID_JUPITER_AOB, FORMAT_ID_KCEJ_BG_BUNDLE,
    FORMAT_ID_KCEJ_SPRITE_BUNDLE,
    FORMAT_ID_KONAMI_KCE_CARDART, FORMAT_ID_KONAMI_KCE_CARDBANK, FORMAT_ID_KONAMI_KCE_LZ2BIT,
    FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE, FORMAT_ID_MASS_MEDIA_ADPCM, FORMAT_ID_MASS_MEDIA_BOLT,
    FORMAT_ID_KONAMI_KCEO_F0, FORMAT_ID_KONAMI_PAWAPOKE_RLE, FORMAT_ID_KRAWALL_VOICE, FORMAT_ID_LV_DIR,
    FORMAT_ID_MAGICPOCKETS_VFS, FORMAT_ID_MAP0,
    FORMAT_ID_MARKER_BUNDLES, FORMAT_ID_MARVELOUS_BPE_DATA, FORMAT_ID_MBM_MCM,
    FORMAT_ID_MISTIC_BURP, FORMAT_ID_MOBIUS_CCSF, FORMAT_ID_MOBIUS_GSM_VOICE,
    FORMAT_ID_MOBIUS_LZ_TILESET, FORMAT_ID_MOBIUS_SFX_PCM, FORMAT_ID_MORGEN_VFS, FORMAT_ID_MTO0,
    FORMAT_ID_MTO_LZPACK,
    FORMAT_ID_MULTICART_SUBROM, FORMAT_ID_NAMCO_KW_BPE,
    FORMAT_ID_NAMCO_PF_BPE, FORMAT_ID_NATSUME_LE, FORMAT_ID_NFP, FORMAT_ID_NITRO_GBA,
    FORMAT_ID_NSP8, FORMAT_ID_NSQ0, FORMAT_ID_OFFSET_SIZE_PAIR_TABLE, FORMAT_ID_ORBITAL_TILES,
    FORMAT_ID_PAC3, FORMAT_ID_PAYLOAD_REL_OFFSET_BANK, FORMAT_ID_PIFF_RBHF,
    FORMAT_ID_PLT_ENGINE, FORMAT_ID_POINTER_TABLE, FORMAT_ID_PUCRUNCH, FORMAT_ID_RARE_AHUFF,
    FORMAT_ID_RARE_HUFF50, FORMAT_ID_ECD_LZSS, FORMAT_ID_JORUDAN_LZ, FORMAT_ID_NATSUME_SPRITE_BANK,
    FORMAT_ID_CULTURE_BRAIN_LZ, FORMAT_ID_AUTODESK_FLIC, FORMAT_ID_TANTALUS_SPRITE_BANK,
    FORMAT_ID_REL_OFFSET_BANK,
    FORMAT_ID_RFX_RAR20, FORMAT_ID_RIFF_SCR,
    FORMAT_ID_RNC2, FORMAT_ID_ROCKET_2N, FORMAT_ID_ROM_DATA_TABLE, FORMAT_ID_HUMANSOFT_LZ, FORMAT_ID_GRIPTONITE_STRHUFF,
    FORMAT_ID_WINKYSOFT_LZ, FORMAT_ID_LHA_LH5, FORMAT_ID_MIT_P34, FORMAT_ID_ARTOON_PACK,
    FORMAT_ID_TREASURE_GFX, FORMAT_ID_JONFS, FORMAT_ID_CRAWFISH_LZNP, FORMAT_ID_IMPA,
    FORMAT_ID_SABARASA_VFS, FORMAT_ID_SCRP, FORMAT_ID_SONIC_BATTLE_SPRITE_BANK,
    FORMAT_ID_STING_LZ16, FORMAT_ID_STREAM53_AUDIO,
    FORMAT_ID_TEXT_ASCII_TABLE, FORMAT_ID_TEXT_SJIS_TABLE, FORMAT_ID_TEXT_STRING_BANK,
    FORMAT_ID_TEXT_STRING_POOL,
    FORMAT_ID_TORUS_DPAK,
    FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK, FORMAT_ID_UBISOFT_MILAN_SOUNDBANK,
    FORMAT_ID_UBISOFT_MONTREAL_TILEBANK, FORMAT_ID_VANGUARD_SPRITE_PACK, FORMAT_ID_VD_DEV_VC,
    FORMAT_ID_VIDEO_FVGB,
    FORMAT_ID_VIDEO_SVQ1_GBA, FORMAT_ID_VIDEO_VV_VPX2, FORMAT_ID_VISUAL_IMPACT_LZ87,
    FORMAT_ID_VISUAL_IMPACT_VFS,
    FORMAT_ID_VISUAL_IMPACT_VFS_V1,
    FORMAT_ID_VV_ANIM_BANK, FORMAT_ID_VV_ISO_LEVEL, FORMAT_ID_VV_RLE_TILEMAP,
    FORMAT_ID_VV_SPRITE_BANK, FORMAT_ID_VV_TILES, FORMAT_ID_EXIENT_DPCM4, FORMAT_ID_RAZORBACK_FMV,
    FORMAT_ID_IN2GAMES_LZSS, FORMAT_ID_SILICON_DREAMS_RLE,
    FORMAT_ID_BACKBONE_INDEXED_TILEBANK, FORMAT_ID_FLUID_TILEMAP_BANK,
    FORMAT_ID_SHINEN_LZSS, FORMAT_ID_VV_3D_ANIM_BANK, FORMAT_ID_SCRABBLE_DICT,
    FORMAT_ID_VISUAL_IMPACT_RNC2, FORMAT_ID_HELIXE_3D_ANIM_BANK, FORMAT_ID_HELIXE_BITMASK_TILEBANK,
    FORMAT_ID_TOSE_70, FORMAT_ID_HUDSON_80, FORMAT_ID_COMM10_SPRITE_PACK, FORMAT_ID_SRW_E0_TEXT,
    FORMAT_ID_VIRTUCRAFT_SPRITE_BANK, FORMAT_ID_MAJESCO_BOXING_BANK,
    FORMAT_ID_METRO3D_ANIM_BANK, FORMAT_ID_MOBIUS_RLE_SPRITE_BANK,
    FORMAT_ID_EIGHTING_LZ, FORMAT_ID_STELLVIA_F2, FORMAT_ID_AV_SPRITE_BANK,
    FORMAT_ID_SPD1_RLE, FORMAT_ID_YOUKAIDOU_LZSS, FORMAT_ID_TAKARA_DPCM, FORMAT_ID_TONKINHOUSE_LZ,
    FORMAT_ID_KONAMI_LZFF, FORMAT_ID_MARVELOUS_LZ_BANK, FORMAT_ID_BROWNIE_U16_BANK,
    FORMAT_ID_TDK_BE24_LZ, FORMAT_ID_BANPRESTO_FC_LZ, FORMAT_ID_M4A_ELF_ADPCM4,
    FORMAT_ID_SHINEN_LZSH, FORMAT_ID_FIRE_EMBLEM_HUFF, FORMAT_ID_NINTENDO_BMG1,
    FORMAT_ID_WILL_PACK, FORMAT_ID_FF6_LZSS, FORMAT_ID_TOSE_MDTP,
    FORMAT_ID_MOBIUS_LZ, FORMAT_ID_FULLFAT_3D_MODEL, FORMAT_ID_MOBIUS_SKEL_ANIM,
    FORMAT_ID_ARTOON_BE24_LZSS, FORMAT_ID_BPE, FORMAT_ID_ZLIB_NOTRAILER,
    FORMAT_ID_CRAWFISH_FPS_SPRITE, FORMAT_ID_GRAPHICSTATE_COL_SPRITE, FORMAT_ID_NAMCO_DICT13,
    FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV, FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE,
    FORMAT_ID_VANGUARD_BG_PACK,
    FORMAT_ID_MINDSEYE_SPRITE_BANK, FORMAT_ID_KONAMI_KCE_PACK, FORMAT_ID_AMUSEMENT_VISION_CHUNK,
    FORMAT_ID_NS_PACK, FORMAT_ID_CAPCOM_RMF_BANK, FORMAT_ID_WILL_SPRITE_PACK,
    FORMAT_ID_STRIDED_DIR_ARCHIVE, FORMAT_ID_ABS_PTR_BANK, FORMAT_ID_REL_OFFSET_BANK_ALIGN2,
    FORMAT_ID_VV_HEADERED_BANK, FORMAT_ID_DETACHED_PTR_BANK,
    FORMAT_ID_BANPRESTO_SRW_ANIM, FORMAT_ID_ASMIK_MAJIN_PORTRAIT, FORMAT_ID_ALPHADREAM_DIALOGUE,
    FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST, FORMAT_ID_POCKET_APLIB, FORMAT_ID_CRAWFISH_ROW4_TILEBANK,
    FORMAT_ID_BROWNIE_SJIS_SCRIPT,
    FORMAT_ID_SKYWORKS_VOXEL_TERRAIN, FORMAT_ID_REFPACK, FORMAT_ID_RAYLIGHT_PUCRUNCH,
    FORMAT_ID_JPEG_DQT_RAW, FORMAT_ID_GRIPTONITE_LZRLE, FORMAT_ID_VIDEO_VV_AF12_LZ77,
    FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG, FORMAT_ID_COMM10_LH5_TEXT_BANK,
    FORMAT_ID_COMM10_HUFF_TEXT_BANK, FORMAT_ID_EIGHTING_KURURIN_LZ, FORMAT_ID_COMM10_KANJI_FONT,
    FORMAT_ID_WEBFOOT, FORMAT_ID_WEBFOOT_LZ, FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK, FORMAT_ID_ZLIB,
    HEADER_SIZE, ROM_BUS_BASE,
};
use gba_sound::m4a::{
    collect_m4a_song_extents, collect_m4a_wavedata_anchored_extents, dpcm_encoded_len,
    dpcm_exact_encoded_len, rom_ptr_to_offset_at, scan_m4a_engine_with_base,
    scan_m4a_sequence_len, scan_m4a_wavedata_chains, validate_m4a_keysplit_table_slice,
    validate_m4a_sequence_slice, validate_m4a_song_header_slice, validate_m4a_voicegroup_slice,
    M4aEngineScan, M4aSampleView,
};
use gba_sound::{
    detect_sound_engines, encode_wav_i16_mono, extract_pcm_i8, scan_delaney_graph_extents,
    scan_delaney_soundpool, scan_ead_sma_soundpool, scan_engine_sw_graph_extents,
    scan_engine_sw_soundpool, scan_fullfat_graph_extents, scan_fullfat_soundpool,
    scan_gax_song_extents, scan_gax_soundpool, scan_hudson_jp_soundpool, scan_kceh_bank_extents,
    scan_konami_soundpool, scan_krawall_song_extents, scan_krawall_soundpool,
    scan_logik_song_extents, scan_logik_soundpool, scan_musyx_soundpool,
    scan_natsume_graph_extents, scan_natsume_soundpool, scan_paragon5_soundpool, scan_rare_songs,
    scan_rare_soundpool, scan_rd1_midi_spans, scan_rd1_song_table_spans, scan_rd1_soundpool,
    scan_skyworks_hybrid_soundpool, scan_skyworks_pcm_soundpool, scan_sonix_soundpool,
    scan_southpaw_soundpool, scan_torus_soundpool, scan_webfoot_soundpool,
    validate_delaney_pattern_table_slice, validate_delaney_sample_table_slice,
    validate_delaney_song_table_slice, validate_engine_sw_sfx_table_slice,
    validate_engine_sw_song_slice, validate_engine_sw_song_table_slice,
    validate_fullfat_bank_header_slice, validate_fullfat_freq_table_slice,
    validate_fullfat_sequence_slice, validate_gax_sample_table_slice,
    validate_gax_song_header_slice, validate_kceh_sample_table_slice,
    validate_kceh_soundbank_slice, validate_krawall_module_slice, validate_krawall_pattern_slice,
    validate_krawall_sample_table_slice, validate_logik_module_slice,
    validate_logik_sample_table_slice, validate_natsume_ptr_table_slice,
    validate_natsume_sequence_slice, validate_natsume_song_header_slice, DetectedSoundEngine,
    KrawallSampleFormat,
};
use mobiclip::{scan_mobiclip_streams, scan_vxgb_streams, MobiclipStreamView, VxgbStreamView};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Canonical schema identifier for declarative asset maps.
pub const ASSET_MAP_SCHEMA: &str = "formatkit.asset-map.v1";

/// Canonical schema version for declarative asset maps.
pub const ASSET_MAP_SCHEMA_VERSION: u32 = 1;

/// Kit name written into generated asset maps.
pub const ASSET_MAP_KIT: &str = "gbakit";

/// Maximum number of code references attached to a single entry.
const MAX_CODE_REFS_PER_ENTRY: usize = 8;

/// Maximum decompressed size accepted when auto-probing isolated BIOS compressed streams.
const AUTO_SCAN_MAX_DECOMPRESSED: usize = 256 * 1024;

/// Maximum number of isolated pointer-probed BIOS compressed entries emitted during auto-generation.
const MAX_AUTO_PROBED_BIOS: usize = 16_384;

/// Maximum number of isolated pointer-probed palettes emitted during auto-generation
/// (kept bounded so heuristic 32-byte palette probes do not fragment large raw tile banks).
const MAX_AUTO_PROBED_PALETTES: usize = 4096;

/// Minimum contiguous valid ROM pointers required to form a candidate BIOS compression table.
const PTR_TABLE_MIN_ENTRIES: usize = 4;

/// Minimum distinct targets in a candidate pointer table to avoid single-target repetition noise.
const PTR_TABLE_MIN_DISTINCT: usize = 2;

/// Plausible decompressed size range for pointer-table-guided BIOS compression streams (16 B ..= 512 KiB).
const PTR_TABLE_MIN_DECOMPRESSED: usize = 16;
const PTR_TABLE_MAX_DECOMPRESSED: usize = 512 * 1024;

/// Hard caps guarding against quadratic/adversarial pointer-table scans.
const PTR_TABLE_MAX_TARGETS_PER_TABLE: usize = 4096;
const PTR_TABLE_MAX_TOTAL_PROBES: usize = 24_000;
const PTR_TABLE_MAX_EMITTED: usize = 32_768;

/// Maximum byte gap between a tile asset and its nearest compatible palette for proximity linking.
const PALETTE_PROXIMITY_WINDOW: u64 = 64 * 1024;

/// Maximum byte distance between ROM pointer sites for co-referenced `(tiles, palette)` pairing.
const PALETTE_PTR_CO_REF_WINDOW: usize = 32;

/// Maximum number of tiles sampled during vertical seam-continuity width scoring.
const MAX_ENRICH_SEAM_TILES: usize = 512;

/// Minimum padding entry size treated as a structural barrier during palette proximity search.
const PADDING_BARRIER_MIN_SIZE: u64 = 4096;

/// Minimum contiguous byte length for deterministic LCG PRNG ROM padding runs (64 KiB).
const PRNG_PADDING_MIN_BYTES: usize = 64 * 1024;

/// Minimum contiguous byte length for deterministic Classic NES / Famicom Mini
/// quadratic-polynomial anti-piracy ROM padding runs (4 KiB = 2,048 LE halfwords).
const CLASSIC_NES_PADDING_MIN_BYTES: usize = 4 * 1024;

/// Initial 16 bytes of the standard 32-bit LCG (`state = state * 214013 + 2531011`,
/// output byte `(state >> 16) & 0xFF`, seed `1`) used by ROM filler tools.
const PRNG_PADDING_PREFIX: [u8; 16] = [
    0x29, 0x23, 0xbe, 0x84, 0xe1, 0x6c, 0xd6, 0xae, 0x52, 0x90, 0x49, 0xf1, 0xf1, 0xbb, 0xe9, 0xeb,
];

/// Minimum contiguous byte length for deterministic periodic trailing ROM padding (64 KiB).
const PERIODIC_PADDING_MIN_BYTES: usize = 64 * 1024;

/// Maximum repeating pattern period (bytes) for deterministic periodic ROM padding.
const PERIODIC_PADDING_MAX_PERIOD: usize = 256;

/// Page size (4 KiB) for alternating `0xFF`/`0x00` noisy mask-ROM padding detection.
const ALT_NOISY_PAD_PAGE_SIZE: usize = 4096;

/// Minimum contiguous strictly-alternating 4 KiB pages required (16 KiB).
const ALT_NOISY_PAD_MIN_PAGES: usize = 4;

/// Strict byte-count thresholds per 4 KiB page: dominant > 75% (`> 3072`), opposite < 2% (`< 82`).
const ALT_NOISY_PAD_DOMINANT_MIN: usize = (ALT_NOISY_PAD_PAGE_SIZE * 3) / 4;
const ALT_NOISY_PAD_OPPOSITE_MAX_EXCL: usize = 82;

/// Root document conforming to `formatkit.asset-map.v1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetMap {
    pub schema: String,
    pub schema_version: u32,
    pub kit: String,
    pub media: MediaDescriptor,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_space: Vec<FreeSpaceRegion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<serde_json::Map<String, serde_json::Value>>,
    pub entries: Vec<AssetEntry>,
}

/// Declared safe relocation region when a re-encoded asset grows beyond its original allocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreeSpaceRegion {
    pub offset: u64,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Single companion entry ID or list of companion entry IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StringOrVec {
    One(String),
    Many(Vec<String>),
}

impl StringOrVec {
    /// Return the first entry ID, if any.
    pub fn first(&self) -> Option<&str> {
        match self {
            Self::One(s) => Some(s.as_str()),
            Self::Many(v) => v.first().map(String::as_str),
        }
    }

    /// Iterate over all referenced entry IDs.
    pub fn as_slice_iter(&self) -> std::slice::Iter<'_, String> {
        match self {
            Self::One(s) => std::slice::from_ref(s).iter(),
            Self::Many(v) => v.iter(),
        }
    }
}

/// Byte order for structured pointer/offset references.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Endian {
    Le,
    Be,
}

/// Structured pointer/offset reference descriptor for automated relocation patching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerReference {
    pub at: u64,
    pub width: u32,
    pub endian: Endian,
    pub form: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Media classification for `formatkit.asset-map.v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MediaKind {
    FlatRom,
    FilesystemDisc,
    FilesystemRom,
}

/// Media descriptor block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaDescriptor {
    pub kind: MediaKind,
    pub fingerprint: MediaFingerprint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_count: Option<u64>,
}

/// Neutral cryptographic fingerprint identifying the target media.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaFingerprint {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rom_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pvd_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_exe_sha256: Option<String>,
}

/// Classification status of an asset map entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssetStatus {
    Identified,
    Mapped,
    Opaque,
    Unknown,
}

/// Single extent or file entry in `formatkit.asset-map.v1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetEntry {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lba: Option<u64>,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_capacity: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub status: AssetStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entropy: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<PointerReference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapping: Option<AssetMapping>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
}

/// Mapping kind for `mapped` or `opaque` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MappingKind {
    RawImage,
    RawAudio,
    Compressed,
    ExeIndexed,
    Companion,
    Opaque,
    #[serde(rename = "schema")]
    Schema,
}

/// Sub-classification for `opaque` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpaqueClass {
    Script,
    Collision,
    Table,
    Padding,
    Bytecode,
    Other,
}

/// Declarative mapping definition attached to `mapped` or `opaque` entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetMapping {
    pub kind: MappingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paired_with: Option<StringOrVec>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub relations: BTreeMap<String, StringOrVec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opaque_class: Option<OpaqueClass>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Options controlling [`generate_asset_map`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GenerateOptions {
    /// Scan 4-byte-aligned ROM words for `0x08xxxxxx` references and attach up to 8 per entry.
    pub with_code_refs: bool,
}

/// Summary returned by [`enrich_asset_map`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EnrichReport {
    pub tile_entries_total: usize,
    pub compressed_palettes_classified: usize,
    pub palette_relations_added: usize,
    pub widths_added: usize,
}

/// Verification summary returned by [`verify_asset_map`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub valid: bool,
    pub total_bytes: u64,
    pub accounted_bytes: u64,
    pub identified_bytes: u64,
    pub mapped_bytes: u64,
    pub opaque_bytes: u64,
    pub unknown_bytes: u64,
    pub identified_count: usize,
    pub mapped_count: usize,
    pub opaque_count: usize,
    pub unknown_count: usize,
    pub identified_pct: f64,
    pub mapped_pct: f64,
    pub opaque_pct: f64,
    pub unknown_pct: f64,
    pub coverage_pct: f64,
    pub entries_checked: usize,
    pub entries_decoded: usize,
    pub errors: Vec<String>,
}

/// Single exported artifact record written into `export-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedAsset {
    pub id: String,
    pub status: AssetStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_id: Option<String>,
    pub offset: u64,
    pub size: u64,
    pub output_files: Vec<String>,
}

/// Summary returned by [`export_assets_with_map`] and persisted to `export-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportReport {
    pub schema: String,
    pub rom_sha256: String,
    pub exported_entries: usize,
    pub files_written: usize,
    pub assets: Vec<ExportedAsset>,
}

// -----------------------------------------------------------------------------
// Hashing & Entropy Helpers
// -----------------------------------------------------------------------------

/// Compute lowercase hexadecimal SHA-256 digest of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Compute Shannon entropy of `data` in bits per byte (`0.0..=8.0`), rounded to 3 decimal places.
pub fn shannon_entropy(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0u64; 256];
    for &b in data {
        counts[b as usize] += 1;
    }
    let len = data.len() as f64;
    let mut h = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = (c as f64) / len;
            h -= p * p.log2();
        }
    }
    let rounded = (h * 1000.0).round() / 1000.0;
    rounded.clamp(0.0, 8.0)
}

// -----------------------------------------------------------------------------
// Auto-Generation & Non-Destructive Merge
// -----------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CandidateExtent {
    priority: u8,
    offset: usize,
    size: usize,
    id: String,
    status: AssetStatus,
    format_id: Option<String>,
    reserved_capacity: Option<u64>,
    references: Vec<PointerReference>,
    mapping: Option<AssetMapping>,
    verified: Option<bool>,
}

/// Generate a complete, 100% byte-accounted `formatkit.asset-map.v1` map for `rom`.
///
/// When `merge_from` is supplied, curated `mapped` and `opaque` entries,
/// `free_space`, `shared`, `reserved_capacity`, and `references` from the
/// existing map are preserved. Uncovered gaps are emitted as `unknown` entries
/// so `sum(entry.size) == rom.len()`.
pub fn generate_asset_map(
    rom: &[u8],
    opts: &GenerateOptions,
    merge_from: Option<&AssetMap>,
) -> AssetMap {
    generate_asset_map_inner(rom, opts, merge_from, 0, ROM_BUS_BASE)
}

/// Auto-detect whether a multi-cart sub-ROM at `sub_offset` uses `0x08000000`-relative
/// addressing or statically re-linked `0x08000000 + sub_offset` addressing by comparing
/// pointer density in the first 256 KiB across two disjoint equal-width windows.
fn detect_subrom_base_bus_addr(sub_slice: &[u8], sub_offset: usize) -> u32 {
    let Ok(sub_off_u32) = u32::try_from(sub_offset) else {
        return ROM_BUS_BASE;
    };
    let Some(abs_base) = ROM_BUS_BASE.checked_add(sub_off_u32) else {
        return ROM_BUS_BASE;
    };
    if sub_offset == 0 || abs_base >= ROM_BUS_BASE + gba_rom::MAX_ROM_SIZE as u32 {
        return ROM_BUS_BASE;
    }

    let window_w = sub_offset.min(sub_slice.len()).min(4 * 1024 * 1024);
    if window_w <= HEADER_SIZE {
        return ROM_BUS_BASE;
    }
    let window_w_u32 = window_w as u32;
    let rel_lo = ROM_BUS_BASE + HEADER_SIZE as u32;
    let rel_hi = ROM_BUS_BASE.saturating_add(window_w_u32);
    let abs_lo = abs_base.saturating_add(HEADER_SIZE as u32);
    let abs_hi = abs_base.saturating_add(window_w_u32);

    // Sample the boot/engine code & literal pool region (first 64 KiB after header) first:
    // random compressed/tile data deeper in a 1 MiB window can otherwise bias `rel` vs `abs`
    // (e.g. BL5P LEGO_KNIGHTS, BI4E, BW8P, BW9P, B44P).
    let code_end = sub_slice.len().min(64 * 1024);
    if code_end > HEADER_SIZE {
        let mut rel_64k = 0usize;
        let mut abs_64k = 0usize;
        for chunk in sub_slice[HEADER_SIZE..code_end].as_chunks::<4>().0 {
            let word = u32::from_le_bytes(*chunk);
            if (rel_lo..rel_hi).contains(&word) {
                rel_64k += 1;
            } else if (abs_lo..abs_hi).contains(&word) {
                abs_64k += 1;
            }
        }
        if rel_64k >= 16 || abs_64k >= 16 {
            return if abs_64k > rel_64k && (abs_64k >= rel_64k.saturating_mul(2) || rel_64k < 8) {
                abs_base
            } else {
                ROM_BUS_BASE
            };
        }
    }

    let sample_len = sub_slice.len().min(1024 * 1024);
    let mut rel_count = 0usize;
    let mut abs_count = 0usize;
    for chunk in sub_slice[..sample_len].as_chunks::<4>().0 {
        let word = u32::from_le_bytes(*chunk);
        if (rel_lo..rel_hi).contains(&word) {
            rel_count += 1;
        } else if (abs_lo..abs_hi).contains(&word) {
            abs_count += 1;
        }
    }

    if abs_count > rel_count && (abs_count >= 16 || (rel_count == 0 && abs_count >= 4)) {
        abs_base
    } else {
        ROM_BUS_BASE
    }
}

/// Unified priority table for studio formats shared across both depth-0
/// `scan_all_studio_formats` emission and depth-1 `subrom_entry_priority`.
///
/// Returns `Some(prio)` for studio formats with an explicit tier (`90`, `89`, `88`, `80`,
/// `75`, `74`, `73`, or `62`), and `None` for formats that fall through to the caller's default
/// tier (`87` at depth-0).
fn studio_format_priority(format_id: &str) -> Option<u8> {
    match format_id {
        FORMAT_ID_PIFF_RBHF
        | FORMAT_ID_ROCKET_2N
        | FORMAT_ID_MISTIC_BURP
        | FORMAT_ID_MAGICPOCKETS_VFS
        | FORMAT_ID_TORUS_DPAK
        | FORMAT_ID_INDEPENDENT_ARTS_DAUP
        | FORMAT_ID_VISUAL_IMPACT_VFS
        | FORMAT_ID_VISUAL_IMPACT_VFS_V1
        | FORMAT_ID_HALFBRICK_HBPAK
        | FORMAT_ID_FIRE_EMBLEM_HUFF
        | FORMAT_ID_CHUNSOFT_SIRO
        | FORMAT_ID_WILL_SPRITE_PACK
        | FORMAT_ID_SABARASA_VFS
        | FORMAT_ID_JONFS
        | FORMAT_ID_NFP
        | FORMAT_ID_VV_SPRITE_BANK => Some(90),
        FORMAT_ID_MASS_MEDIA_ADPCM
        | FORMAT_ID_CAMELOT_M4A_DPCM
        | FORMAT_ID_BACKBONE_INDEXED_TILEBANK
        | FORMAT_ID_FLUID_TILEMAP_BANK
        | FORMAT_ID_VIRTUCRAFT_SPRITE_BANK
        | FORMAT_ID_MAJESCO_BOXING_BANK
        | FORMAT_ID_METRO3D_ANIM_BANK
        | FORMAT_ID_MOBIUS_RLE_SPRITE_BANK
        | FORMAT_ID_VV_3D_ANIM_BANK
        | FORMAT_ID_SCRABBLE_DICT
        | FORMAT_ID_AV_SPRITE_BANK
        | FORMAT_ID_HELIXE_3D_ANIM_BANK
        | FORMAT_ID_HELIXE_BITMASK_TILEBANK
        | FORMAT_ID_MARVELOUS_LZ_BANK
        | FORMAT_ID_BROWNIE_U16_BANK
        | FORMAT_ID_M4A_ELF_ADPCM4
        | FORMAT_ID_BROWNIE_SJIS_SCRIPT
        | FORMAT_ID_SKYWORKS_VOXEL_TERRAIN
        | FORMAT_ID_VIDEO_VV_AF12_LZ77
        | FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG
        | FORMAT_ID_COMM10_LH5_TEXT_BANK
        | FORMAT_ID_COMM10_HUFF_TEXT_BANK
        | FORMAT_ID_SHINEN_LZSH
        | FORMAT_ID_WILL_PACK
        | FORMAT_ID_FF6_LZSS
        | FORMAT_ID_TOSE_MDTP
        | FORMAT_ID_FULLFAT_3D_MODEL
        | FORMAT_ID_CRAWFISH_FPS_SPRITE
        | FORMAT_ID_GRAPHICSTATE_COL_SPRITE
        | FORMAT_ID_NAMCO_DICT13
        | FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV
        | FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE
        | FORMAT_ID_VANGUARD_BG_PACK
        | FORMAT_ID_MINDSEYE_SPRITE_BANK
        | FORMAT_ID_KONAMI_KCE_PACK
        | FORMAT_ID_AMUSEMENT_VISION_CHUNK
        | FORMAT_ID_NS_PACK
        | FORMAT_ID_CAPCOM_RMF_BANK
        | FORMAT_ID_BANPRESTO_SRW_ANIM
        | FORMAT_ID_ASMIK_MAJIN_PORTRAIT
        | FORMAT_ID_ALPHADREAM_DIALOGUE
        | FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST
        | FORMAT_ID_POCKET_APLIB
        | FORMAT_ID_CRAWFISH_ROW4_TILEBANK => Some(89),
        FORMAT_ID_AUTODESK_FLIC
        | FORMAT_ID_CULTURE_BRAIN_LZ_PACK
        | FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE
        | FORMAT_ID_MASS_MEDIA_BOLT
        | FORMAT_ID_EIGHTING_SPRITE_FRAME
        | FORMAT_ID_KONAMI_MUGENBORG_GFX
        | FORMAT_ID_MINDSEYE_LZ
        | FORMAT_ID_GRIPTONITE_LZRLE
        | FORMAT_ID_NINTENDO_BMG1
        | FORMAT_ID_MOBIUS_LZ_TILESET
        | FORMAT_ID_MOBIUS_SKEL_ANIM
        | FORMAT_ID_ARTOON_BE24_LZSS
        | FORMAT_ID_BPE
        | FORMAT_ID_ZLIB_NOTRAILER
        | FORMAT_ID_MTO_GTA_BANK
        | FORMAT_ID_IN2GAMES_LZSS
        | FORMAT_ID_SILICON_DREAMS_RLE
        | FORMAT_ID_VISUAL_IMPACT_RNC2
        | FORMAT_ID_SHINEN_LZSS
        | FORMAT_ID_EIGHTING_LZ
        | FORMAT_ID_STELLVIA_F2
        | FORMAT_ID_SPD1_RLE
        | FORMAT_ID_YOUKAIDOU_LZSS
        | FORMAT_ID_TAKARA_DPCM
        | FORMAT_ID_TONKINHOUSE_LZ
        | FORMAT_ID_KONAMI_LZFF
        | FORMAT_ID_TDK_BE24_LZ
        | FORMAT_ID_BANPRESTO_FC_LZ
        | FORMAT_ID_REFPACK
        | FORMAT_ID_RAYLIGHT_PUCRUNCH
        | FORMAT_ID_EIGHTING_KURURIN_LZ => Some(88),
        FORMAT_ID_MOBIUS_SFX_PCM => Some(80),
        FORMAT_ID_OFFSET_SIZE_PAIR_TABLE => Some(75),
        FORMAT_ID_PAYLOAD_REL_OFFSET_BANK => Some(74),
        FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK => Some(73),
        // Generic magicless Wave Y3/Z2 containers: strictly below magic-headed archives (87..90),
        // audio banks (78..82), Wave D2 offset-table archives (73..75), and BIOS compressed
        // streams (67..76), while strictly above heuristic raw-tile/table/palette gap passes (41..58).
        FORMAT_ID_STRIDED_DIR_ARCHIVE
        | FORMAT_ID_ABS_PTR_BANK
        | FORMAT_ID_REL_OFFSET_BANK_ALIGN2
        | FORMAT_ID_DETACHED_PTR_BANK
        | FORMAT_ID_VV_HEADERED_BANK => Some(62),
        _ => None,
    }
}

/// Preserve the native scanner priority hierarchy when re-emitting recursive depth-1
/// sub-ROM entries into the outer depth-0 overlap resolver so low-priority sub-ROM
/// probes (e.g. 32-byte `gfx.gba-palette` at 60) never shadow higher-priority outer
/// detections (e.g. `audio.*` at 80 or `compress.bios-*` at 70).
fn subrom_entry_priority(status: AssetStatus, format_id: Option<&str>, entry_id: &str) -> u8 {
    if status == AssetStatus::Opaque {
        if entry_id.starts_with("interior_padding_")
            || entry_id.starts_with("interior_fill_padding_")
            || entry_id.starts_with("build_fill_padding_")
            || entry_id.starts_with("alignment_slack_")
        {
            return 15;
        }
        return 94;
    }
    if let Some(fid) = format_id {
        if let Some(p) = studio_format_priority(fid) {
            return p;
        }
    }
    match format_id {
        Some(FORMAT_ID_JPEG_DQT_RAW | FORMAT_ID_COMM10_KANJI_FONT | FORMAT_ID_MOBIUS_LZ) => 87,
        Some(f) if f.starts_with("archive.") => 88,
        Some(f) if f.starts_with("studio.") => 87,
        Some("rom.multiboot") => 89,
        Some(f) if f.starts_with("video.") => 85,
        Some(FORMAT_ID_AUDIO_PCM8_POOL) => 44,
        Some(f) if f.starts_with("audio.") => 80,
        Some(f) if f.starts_with("compress.") => 70,
        Some("gfx.gba-palette") => {
            if entry_id.starts_with("sw_")
                || entry_id.starts_with("ptr_sw_")
                || entry_id.starts_with("sw_pal_")
                || entry_id.starts_with("pal_tail_")
            {
                41
            } else {
                53
            }
        }
        Some(f) if f.starts_with("gfx.gba-vram-") => 64,
        Some(FORMAT_ID_TEXT_ASCII_TABLE | FORMAT_ID_TEXT_SJIS_TABLE) => 56,
        Some(FORMAT_ID_POINTER_TABLE) => 54,
        Some(FORMAT_ID_TEXT_STRING_BANK) => 46,
        Some(FORMAT_ID_ROM_DATA_TABLE) => 42,
        Some(
            FORMAT_ID_GFX_TILES_4BPP
            | FORMAT_ID_GFX_TILES_8BPP
            | FORMAT_ID_GFX_TILEMAP
            | FORMAT_ID_GFX_FONT_1BPP
            | FORMAT_ID_GFX_BITMAP_RGB555,
        ) => {
            if entry_id.starts_with("le_")
                || entry_id.starts_with("gfx_")
                || entry_id.starts_with("grid2d_")
                || entry_id.starts_with("uniform_tm_")
                || entry_id.starts_with("solid_tiles")
                || entry_id.starts_with("sw_")
                || entry_id.starts_with("ptr_sw_")
                || entry_id.starts_with("sw_pal_")
                || entry_id.starts_with("pal_tail_")
            {
                41
            } else if entry_id.starts_with("ptr_")
                || entry_id.starts_with("sorted_ptr_")
                || entry_id.starts_with("sibling_")
            {
                47
            } else {
                58
            }
        }
        _ => 75,
    }
}

fn generate_asset_map_inner(
    rom: &[u8],
    opts: &GenerateOptions,
    merge_from: Option<&AssetMap>,
    depth: u8,
    base_bus_addr: u32,
) -> AssetMap {
    let mut candidates: Vec<CandidateExtent> = Vec::new();
    let mut free_space: Vec<FreeSpaceRegion> = merge_from
        .map(|prev| prev.free_space.clone())
        .unwrap_or_default();
    let shared = merge_from.and_then(|prev| prev.shared.clone());

    // 0. Curated entries from --merge (highest priority: 250; padding entries get 45 so
    // newly curated `mapped` entries and newly identified assets can always reclaim padding).
    if let Some(prev) = merge_from {
        for e in &prev.entries {
            if matches!(e.status, AssetStatus::Mapped | AssetStatus::Opaque) {
                if let Some(off_u64) = e.offset {
                    let off = off_u64 as usize;
                    let sz = e.size as usize;
                    if sz > 0 && off.checked_add(sz).is_some_and(|end| end <= rom.len()) {
                        let is_padding = e.status == AssetStatus::Opaque
                            && e.mapping.as_ref().and_then(|m| m.opaque_class)
                                == Some(OpaqueClass::Padding);
                        candidates.push(CandidateExtent {
                            priority: if is_padding { 45 } else { 250 },
                            offset: off,
                            size: sz,
                            id: e.id.clone(),
                            status: e.status,
                            format_id: e.format_id.clone(),
                            reserved_capacity: e.reserved_capacity,
                            references: e.references.clone(),
                            mapping: e.mapping.clone(),
                            verified: e.verified,
                        });
                    }
                }
            }
        }
    }

    // Detect bank-aligned multi-cart sub-ROMs at depth == 0 only (prevents infinite recursion).
    // Outer-ROM scanners still scan the full `rom` (so absolute `0x08xxxxxx` references and
    // cross-bank assets are never lost), while each sub-ROM is additionally mapped recursively
    // with its own `0x08000000`-relative address space and shifted by `+sub_base`.
    let subroms = if depth == 0 {
        scan_multicart_subroms(rom)
    } else {
        Vec::new()
    };
    let subrom_offsets: HashSet<usize> = subroms.iter().map(|s| s.offset).collect();

    // 1. GBA ROM header (0x000..0x0C0)
    if rom.len() >= HEADER_SIZE && AgbHeader::parse(rom).is_ok() {
        candidates.push(CandidateExtent {
            priority: 100,
            offset: 0,
            size: HEADER_SIZE,
            id: "rom_header".to_string(),
            status: AssetStatus::Identified,
            format_id: Some("gba.rom-header".to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }

    // 1b. Recursive multi-cart sub-ROM asset-map dispatch (depth == 0 -> depth == 1)
    if depth == 0 && !subroms.is_empty() {
        for (sub_idx, sub) in subroms.iter().enumerate() {
            let Some(sub_end) = sub.offset.checked_add(sub.length) else {
                continue;
            };
            if sub_end > rom.len() || sub.length < HEADER_SIZE {
                continue;
            }
            let sub_slice = &rom[sub.offset..sub_end];
            let sub_base_bus_addr = detect_subrom_base_bus_addr(sub_slice, sub.offset);
            let sub_map =
                generate_asset_map_inner(sub_slice, opts, None, depth + 1, sub_base_bus_addr);

            for fs_reg in sub_map.free_space {
                let shifted_off = fs_reg.offset.saturating_add(sub.offset as u64);
                if shifted_off.saturating_add(fs_reg.size) <= rom.len() as u64
                    && !free_space
                        .iter()
                        .any(|r| r.offset == shifted_off && r.size == fs_reg.size)
                {
                    free_space.push(FreeSpaceRegion {
                        offset: shifted_off,
                        size: fs_reg.size,
                        bank: fs_reg.bank,
                        note: Some(format!(
                            "subrom{sub_idx}: {}",
                            fs_reg.note.as_deref().unwrap_or("free space")
                        )),
                    });
                }
            }

            for entry in sub_map.entries {
                if entry.status == AssetStatus::Unknown {
                    continue;
                }
                let Some(rel_off_u64) = entry.offset else {
                    continue;
                };
                let rel_off = rel_off_u64 as usize;
                let sz = entry.size as usize;
                let Some(abs_off) = sub.offset.checked_add(rel_off) else {
                    continue;
                };
                if sz == 0 || abs_off.checked_add(sz).is_none_or(|e| e > rom.len()) {
                    continue;
                }

                let shifted_refs: Vec<PointerReference> = entry
                    .references
                    .into_iter()
                    .filter_map(|mut r| {
                        let new_at = r.at.checked_add(sub.offset as u64)?;
                        if new_at.checked_add(u64::from(r.width))? <= rom.len() as u64 {
                            r.at = new_at;
                            Some(r)
                        } else {
                            None
                        }
                    })
                    .collect();

                let (id, format_id, priority) =
                    if rel_off == 0 && entry.format_id.as_deref() == Some("gba.rom-header") {
                        (
                            format!("multicart_subrom_{sub_idx}_{:08x}", sub.offset),
                            Some(FORMAT_ID_MULTICART_SUBROM.to_string()),
                            100u8,
                        )
                    } else {
                        let prio = subrom_entry_priority(
                            entry.status,
                            entry.format_id.as_deref(),
                            &entry.id,
                        );
                        (
                            format!("subrom{sub_idx}_{}", entry.id),
                            entry.format_id,
                            prio,
                        )
                    };

                candidates.push(CandidateExtent {
                    priority,
                    offset: abs_off,
                    size: sz,
                    id,
                    status: entry.status,
                    format_id,
                    reserved_capacity: entry.reserved_capacity,
                    references: shifted_refs,
                    mapping: entry.mapping,
                    verified: entry.verified,
                });
            }
        }
    }

    // 2. Trailing ROM padding (and auto-populated free_space region when >= 64 bytes)
    if let Some(pad) = detect_rom_padding(rom, 64) {
        if pad.padding_bytes > 0 && pad.payload_size < rom.len() {
            if pad.padding_bytes >= 64 {
                let pad_off = pad.payload_size as u64;
                let pad_sz = pad.padding_bytes as u64;
                if !free_space
                    .iter()
                    .any(|r| r.offset == pad_off && r.size == pad_sz)
                {
                    free_space.push(FreeSpaceRegion {
                        offset: pad_off,
                        size: pad_sz,
                        bank: None,
                        note: Some("trailing ROM padding".to_string()),
                    });
                }
            }
            candidates.push(CandidateExtent {
                priority: 95,
                offset: pad.payload_size,
                size: pad.padding_bytes,
                id: format!("trailing_padding_{:08x}", pad.payload_size),
                status: AssetStatus::Opaque,
                format_id: None,
                reserved_capacity: None,
                references: Vec::new(),
                mapping: Some(AssetMapping {
                    kind: MappingKind::Opaque,
                    schema_ref: None,
                    params: None,
                    paired_with: None,
                    relations: BTreeMap::new(),
                    inner_format: None,
                    opaque_class: Some(OpaqueClass::Padding),
                    evidence: Some(format!("uniform trailing ROM padding ({:?})", pad.kind)),
                }),
                verified: Some(true),
            });
        }
    }

    // 2b. Inter-bank padding at the end of the outer boot-menu slice before the first multi-cart sub-ROM
    if let Some(first_sub) = subroms.first() {
        let menu_slice = &rom[..first_sub.offset.min(rom.len())];
        if let Some(pad) = detect_rom_padding(menu_slice, 64) {
            if pad.padding_bytes >= 64 && pad.payload_size < menu_slice.len() {
                let pad_off = pad.payload_size as u64;
                let pad_sz = pad.padding_bytes as u64;
                if !free_space
                    .iter()
                    .any(|r| r.offset == pad_off && r.size == pad_sz)
                {
                    free_space.push(FreeSpaceRegion {
                        offset: pad_off,
                        size: pad_sz,
                        bank: None,
                        note: Some("multicart pre-subrom bank padding".to_string()),
                    });
                }
                candidates.push(CandidateExtent {
                    priority: 94,
                    offset: pad.payload_size,
                    size: pad.padding_bytes,
                    id: format!("multicart_padding_{:08x}", pad.payload_size),
                    status: AssetStatus::Opaque,
                    format_id: None,
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::Opaque,
                        schema_ref: None,
                        params: None,
                        paired_with: None,
                        relations: BTreeMap::new(),
                        inner_format: None,
                        opaque_class: Some(OpaqueClass::Padding),
                        evidence: Some(format!(
                            "uniform pre-subrom bank padding ({:?})",
                            pad.kind
                        )),
                    }),
                    verified: Some(true),
                });
            }
        } else {
            collect_periodic_trailing_padding_candidate(
                menu_slice,
                94,
                "multicart_periodic_padding",
                "multicart pre-subrom periodic bank padding",
                &mut candidates,
                &mut free_space,
            );
        }
    }

    // 2c. Deterministic LCG PRNG ROM padding runs (>= 64 KiB)
    collect_prng_padding_candidates(rom, &mut candidates, &mut free_space);

    // 2d. Deterministic periodic trailing ROM / sub-ROM padding (>= 64 KiB, period 2..=256)
    collect_periodic_trailing_padding_candidate(
        rom,
        95,
        "periodic_padding",
        "trailing periodic ROM padding",
        &mut candidates,
        &mut free_space,
    );

    // 2e. Deterministic Classic NES / Famicom Mini quadratic-polynomial anti-piracy padding (>= 4 KiB)
    collect_classic_nes_padding_candidates(rom, &mut candidates, &mut free_space);

    // 3. Embedded archives (PACK, WAYFORWARD, SFCD)
    for arch in scan_archives(rom) {
        if arch.total_size > 0 && arch.rom_offset + arch.total_size <= rom.len() {
            let (fmt_id, prefix) = match arch.format {
                ArchiveFormat::Pack => ("archive.pack", "archive_pack"),
                ArchiveFormat::WayForward => ("archive.wayforward", "archive_wayforward"),
                ArchiveFormat::Sfcd => ("archive.sfcd", "archive_sfcd"),
            };
            candidates.push(CandidateExtent {
                priority: 88,
                offset: arch.rom_offset,
                size: arch.total_size,
                id: format!("{prefix}_{:08x}", arch.rom_offset),
                status: AssetStatus::Identified,
                format_id: Some(fmt_id.to_string()),
                reserved_capacity: None,
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
            });
        }
    }

    // 3b. Wave-1..Wave-5 unified studio formats
    // PIFF/RBHF uses priority 90 (> archive.pack's 88) to explicitly disambiguate PIFF PACK sub-chunks.
    // Studio scanners that follow 0x08000000 ROM pointers only apply when `base_bus_addr == ROM_BUS_BASE`
    // (statically re-linked sub-ROMs are already scanned at depth == 0 with outer ROM bus addresses).
    if base_bus_addr == ROM_BUS_BASE {
        for ext in scan_all_studio_formats(rom) {
            if ext.size > 0
                && ext
                    .offset
                    .checked_add(ext.size)
                    .is_some_and(|e| e <= rom.len())
            {
                let ext_end = ext.offset + ext.size;
                // If a verified studio container ends with sector/alignment zero-padding that blends
                // into trailing ROM zero-padding, advance the trailing padding start past `ext_end`
                // so the container is not discarded by priority-95 trailing padding.
                for cand in &mut candidates {
                    if (cand.id.starts_with("trailing_padding_")
                        || cand.id.contains("_trailing_padding_"))
                        && ext.offset < cand.offset
                        && ext_end > cand.offset
                        && ext_end <= cand.offset + cand.size
                    {
                        let old_off = cand.offset as u64;
                        let old_sz = cand.size as u64;
                        let trim = ext_end - cand.offset;
                        cand.offset = ext_end;
                        cand.size -= trim;
                        if let Some(prefix) = cand.id.split("trailing_padding_").next() {
                            cand.id = format!("{prefix}trailing_padding_{ext_end:08x}");
                        }
                        for fs in &mut free_space {
                            if fs.offset == old_off && fs.size == old_sz {
                                fs.offset = cand.offset as u64;
                                fs.size = cand.size as u64;
                            }
                        }
                    }
                }
                free_space.retain(|fs| fs.size > 0);
                let priority = studio_format_priority(ext.format_id).unwrap_or(87);
                candidates.push(CandidateExtent {
                    priority,
                    offset: ext.offset,
                    size: ext.size,
                    id: format!("{}_{:08x}", ext.subkind, ext.offset),
                    status: AssetStatus::Identified,
                    format_id: Some(ext.format_id.to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                });
            }
        }
    }

    // 3c. Tier-3 proprietary compression streams (RLE! magic + SYSTUNPK-gated SGGA)
    collect_tier3_codec_candidates(rom, &mut candidates);

    // 4. Embedded MultiBoot payloads (skip any offset already claimed as a multi-cart sub-ROM)
    for mb in scan_embedded_multiboot(rom) {
        if !subrom_offsets.contains(&mb.offset) && mb.length > 0 && mb.offset + mb.length <= rom.len()
        {
            candidates.push(CandidateExtent {
                priority: 89,
                offset: mb.offset,
                size: mb.length,
                id: format!("multiboot_{:08x}", mb.offset),
                status: AssetStatus::Identified,
                format_id: Some("rom.multiboot".to_string()),
                reserved_capacity: None,
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
            });
        }
    }

    // 5. Mobiclip video streams (MOC5 / VXGB)
    for v1 in scan_mobiclip_streams(rom) {
        if v1.total_size > 0 && v1.offset + v1.total_size <= rom.len() {
            candidates.push(CandidateExtent {
                priority: 85,
                offset: v1.offset,
                size: v1.total_size,
                id: format!("mobiclip_v1_{:08x}", v1.offset),
                status: AssetStatus::Identified,
                format_id: Some("video.mobiclip-v1".to_string()),
                reserved_capacity: None,
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
            });
        }
    }
    for v2 in scan_vxgb_streams(rom) {
        if v2.offset < rom.len() {
            let size = rom.len().saturating_sub(v2.offset).min(64);
            if size >= 16 {
                candidates.push(CandidateExtent {
                    priority: 85,
                    offset: v2.offset,
                    size,
                    id: format!("mobiclip_v2_{:08x}", v2.offset),
                    status: AssetStatus::Identified,
                    format_id: Some("video.mobiclip-v2".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                });
            }
        }
    }

    // 6. Audio engine sound tables & sample pools (all 21 engines)
    let audio_start_idx = candidates.len();
    collect_audio_candidates(rom, base_bus_addr, &mut candidates);
    // If a verified audio sample/pool ends with zero-padding that blends into trailing ROM
    // padding, advance the trailing padding start past `ext_end` so the sample is not discarded.
    if audio_start_idx < candidates.len() {
        let mut trim_ranges: Vec<(usize, usize)> = Vec::new();
        for cand in &candidates[audio_start_idx..] {
            if cand.size > 0 {
                trim_ranges.push((cand.offset, cand.offset.saturating_add(cand.size)));
            }
        }
        for (ext_off, ext_end) in trim_ranges {
            for cand in &mut candidates[..audio_start_idx] {
                if (cand.id.starts_with("trailing_padding_")
                    || cand.id.contains("_trailing_padding_"))
                    && ext_off < cand.offset
                    && ext_end > cand.offset
                    && ext_end <= cand.offset + cand.size
                {
                    let old_off = cand.offset as u64;
                    let old_sz = cand.size as u64;
                    let trim = ext_end - cand.offset;
                    cand.offset = ext_end;
                    cand.size -= trim;
                    if let Some(prefix) = cand.id.split("trailing_padding_").next() {
                        cand.id = format!("{prefix}trailing_padding_{ext_end:08x}");
                    }
                    for fs in &mut free_space {
                        if fs.offset == old_off && fs.size == old_sz {
                            fs.offset = cand.offset as u64;
                            fs.size = cand.size as u64;
                        }
                    }
                }
            }
        }
        free_space.retain(|fs| fs.size > 0);
    }

    // 6b. Pointer-table-guided BIOS LZ77/Huffman/RLE scanner over unclaimed ROM regions
    let mut ptr_table_emitted: HashSet<usize> = HashSet::new();
    collect_pointer_table_bios_candidates(
        rom,
        base_bus_addr,
        &mut candidates,
        &mut ptr_table_emitted,
    );

    // 7. Single-pass 4-byte-aligned ROM pointer scan (for fast BIOS compression & palette probes + code_refs)
    let mut ptr_refs: HashMap<usize, Vec<u32>> = HashMap::new();
    let mut probe_targets: Vec<usize> = Vec::new();
    scan_rom_pointers(
        rom,
        base_bus_addr,
        opts.with_code_refs,
        &mut ptr_refs,
        &mut probe_targets,
    );

    // 7a. Verified Wait State 0 (`0x08000000`) pointer tables (prio 54) and
    // pointer-guided ASCII / Shift-JIS null-terminated string pools (prio 56).
    let ptr_text_spans = if base_bus_addr == ROM_BUS_BASE {
        collect_pointer_table_and_text_candidates(rom, &mut candidates)
    } else {
        Vec::new()
    };

    // Probe pointer targets (plus bounded linear scan on small ROMs <= 256 KiB) for BIOS streams & palettes
    collect_probed_gfx_and_compress_candidates(
        rom,
        &probe_targets,
        &ptr_table_emitted,
        &ptr_text_spans,
        &mut candidates,
    );

    // 7b. Linear 4-byte-aligned BIOS LZ77 (`0x10`), Huffman (`0x24`/`0x28`), and RLE (`0x30`)
    // scanners over unclaimed ROM regions (recovers relative-offset / archive-indexed BIOS
    // streams with zero false positives).
    collect_linear_bios_lz77_candidates(rom, &mut candidates, &mut ptr_table_emitted);
    collect_linear_bios_huffman_candidates(rom, &mut candidates, &mut ptr_table_emitted);
    collect_linear_bios_rle_candidates(rom, &mut candidates, &mut ptr_table_emitted);

    // 7c. Static binary PPU-transfer scanner (CpuFastSet / CpuSet / inline DMA3)
    // recovering headerless VRAM tiles and Palette RAM extents in unclaimed ROM regions.
    // `scan_ppu_transfers` resolves literal-pool pointers relative to `0x08000000`, so skip it
    // on statically re-linked sub-ROM slices (already scanned accurately at depth == 0).
    if base_bus_addr == ROM_BUS_BASE {
        collect_ppu_transfer_candidates(rom, &mut candidates);
    }

    // 7d. Generalized relative-offset-table and `(offset, size)` pair-table archive scanners
    // (Wave D2). Placed strictly below all specialized studio/codec/audio/PPU-transfer scanners
    // (`67..=95`) so specialized formats always win, while recovering headerless offset-indexed
    // asset banks across remaining dark matter.
    if base_bus_addr == ROM_BUS_BASE {
        for ext in scan_offset_table_archives(rom) {
            if ext.size > 0
                && ext
                    .offset
                    .checked_add(ext.size)
                    .is_some_and(|e| e <= rom.len())
            {
                let ext_end = ext.offset + ext.size;
                for cand in &mut candidates {
                    if (cand.id.starts_with("trailing_padding_")
                        || cand.id.contains("_trailing_padding_"))
                        && ext.offset < cand.offset
                        && ext_end > cand.offset
                        && ext_end <= cand.offset + cand.size
                    {
                        let old_off = cand.offset as u64;
                        let old_sz = cand.size as u64;
                        let trim = ext_end - cand.offset;
                        cand.offset = ext_end;
                        cand.size -= trim;
                        if let Some(prefix) = cand.id.split("trailing_padding_").next() {
                            cand.id = format!("{prefix}trailing_padding_{ext_end:08x}");
                        }
                        for fs in &mut free_space {
                            if fs.offset == old_off && fs.size == old_sz {
                                fs.offset = cand.offset as u64;
                                fs.size = cand.size as u64;
                            }
                        }
                    }
                }
                free_space.retain(|fs| fs.size > 0);
                // Strictly below all specialized studio (87..90), generic archive (88),
                // Tier-3/pointer-probed codecs (85..86), audio engines (80..82), and PPU
                // transfers (76), while above unreferenced linear-scan heuristics (54..68).
                let priority = match ext.format_id {
                    FORMAT_ID_OFFSET_SIZE_PAIR_TABLE => 75,
                    FORMAT_ID_PAYLOAD_REL_OFFSET_BANK => 74,
                    _ => 73,
                };
                candidates.push(CandidateExtent {
                    priority,
                    offset: ext.offset,
                    size: ext.size,
                    id: format!("{}_{:08x}", ext.subkind, ext.offset),
                    status: AssetStatus::Identified,
                    format_id: Some(ext.format_id.to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                });
            }
        }
    }

    // Deterministic overlap resolution: higher priority wins, then earlier offset, then larger size.
    candidates.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| a.offset.cmp(&b.offset))
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.id.cmp(&b.id))
    });

    // BTreeMap keyed by start offset -> (end offset, CandidateExtent)
    let mut accepted: BTreeMap<usize, (usize, CandidateExtent)> = BTreeMap::new();
    for mut cand in candidates {
        let start = cand.offset;
        let mut end = match start.checked_add(cand.size) {
            Some(e) if e <= rom.len() && cand.size > 0 => e,
            _ => continue,
        };
        if overlaps_existing(&accepted, start, end) {
            // If a `studio.offset-size-pair-table` overlaps a higher-priority accepted extent
            // strictly after `start` (e.g. a `studio.will-sprite-pack` starting inside its tail
            // as in AKGE), trim cleanly to the last complete entry ending at or before that
            // higher-priority extent instead of dropping the entire valid prefix.
            if cand.format_id.as_deref() == Some(FORMAT_ID_OFFSET_SIZE_PAIR_TABLE) {
                let start_covered = accepted
                    .range(..=start)
                    .next_back()
                    .is_some_and(|(_, (prev_end, _))| *prev_end > start);
                if !start_covered {
                    if let Some((&next_start, _)) = accepted.range(start..end).next() {
                        if let Some(trimmed_size) =
                            gba_rom::formats::offset_size_pair_table::trim_to_limit(
                                rom,
                                start,
                                cand.size,
                                next_start,
                            )
                        {
                            let Some(trimmed_end) = start.checked_add(trimmed_size) else {
                                continue;
                            };
                            if trimmed_end <= next_start
                                && !overlaps_existing(&accepted, start, trimmed_end)
                            {
                                cand.size = trimmed_size;
                                end = trimmed_end;
                            } else {
                                continue;
                            }
                        } else {
                            continue;
                        }
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            } else if cand.format_id.as_deref() == Some(FORMAT_ID_STRIDED_DIR_ARCHIVE) {
                // Per-entry gap slicing: recover all unclaimed contiguous member/directory runs
                // of this verified `studio.strided-dir-archive` without evicting any higher-priority
                // inner asset (e.g. `studio.nitro-gba`, `audio.*`, `compress.bios-*`).
                let mut claimed: Vec<(usize, usize)> = Vec::new();
                if let Some((&prev_start, &(prev_end, _))) = accepted.range(..start).next_back() {
                    if prev_end > start {
                        claimed.push((prev_start, prev_end));
                    }
                }
                for (&acc_start, &(acc_end, _)) in accepted.range(start..end) {
                    claimed.push((acc_start, acc_end));
                }
                let ext = gba_rom::formats::DetectedFormatExtent {
                    offset: start,
                    size: cand.size,
                    format_id: FORMAT_ID_STRIDED_DIR_ARCHIVE,
                    subkind: "strided_rel_archive",
                };
                for slice_ext in
                    gba_rom::formats::strided_dir_archive::slice_unclaimed_member_extents(
                        rom, &ext, &claimed,
                    )
                {
                    let Some(s_end) = slice_ext.offset.checked_add(slice_ext.size) else {
                        continue;
                    };
                    if slice_ext.size > 0
                        && s_end <= rom.len()
                        && !overlaps_existing(&accepted, slice_ext.offset, s_end)
                    {
                        accepted.insert(
                            slice_ext.offset,
                            (
                                s_end,
                                CandidateExtent {
                                    priority: cand.priority,
                                    offset: slice_ext.offset,
                                    size: slice_ext.size,
                                    id: format!("{}_{:08x}", slice_ext.subkind, slice_ext.offset),
                                    status: AssetStatus::Identified,
                                    format_id: Some(FORMAT_ID_STRIDED_DIR_ARCHIVE.to_string()),
                                    reserved_capacity: None,
                                    references: Vec::new(),
                                    mapping: None,
                                    verified: Some(true),
                                },
                            ),
                        );
                    }
                }
                continue;
            } else {
                continue;
            }
        }
        accepted.insert(start, (end, cand));
    }

    // 7c2. Sandwiched unaligned BIOS LZ77 (`0x10`) / BIOS RLE (`0x30`) and M4A sibling-track
    // closure over unclaimed gaps touching or sandwiched between verified streams.
    collect_sandwiched_m4a_sequences_in_gaps(rom, base_bus_addr, &mut accepted);
    collect_sandwiched_bios_lz77_rle_in_gaps(rom, &mut accepted);

    // 7d. Monotonic 0x08xxxxxx Pointer-Table Typed Bank Slicer over unclaimed ROM gaps
    // (Wave D1, prio 48, runs strictly AFTER all specialized studio/codec/audio/PPU/offset-table scanners).
    if base_bus_addr == ROM_BUS_BASE {
        collect_ptr_typed_bank_in_gaps(rom, &mut accepted);
    }

    // 7d2. Sorted-target non-monotonic, struct-array, literal-pool, header-prefixed &
    // sibling-consensus 0x08xxxxxx pointer span slicer + sequential length-prefixed typed banks
    // over remaining unclaimed ROM gaps (Goal-95 G1 + K1, prio 47, strictly AFTER Wave D1 and BEFORE Wave D3).
    if base_bus_addr == ROM_BUS_BASE {
        collect_sorted_ptr_spans_in_gaps(rom, &mut accepted);
        collect_seq_len_prefixed_banks_in_gaps(rom, &mut accepted);
    }

    let (cached_sorted_rom_ptr_targets, cached_rom_ptr_target_bitset) =
        if depth == 0 || base_bus_addr == ROM_BUS_BASE {
            (
                gba_rom::formats::unaligned_scripts_and_text::collect_sorted_rom_ptr_targets(rom),
                gba_rom::formats::unaligned_scripts_and_text::collect_rom_ptr_target_bitset(rom),
            )
        } else {
            (Vec::new(), Vec::new())
        };

    // 7e. Standalone contiguous string banks, PCM8 wave pools, and unclaimed fixed-stride
    // record tables over remaining unclaimed ROM gaps (Wave D3, prio 42..46).
    // Also runs at depth == 1 for bank-switched (`base_bus_addr == ROM_BUS_BASE`) multi-cart
    // sub-ROMs so step 7h (`collect_ptr_sibling_consensus_in_gaps`) can propagate their spans.
    if depth == 0 || base_bus_addr == ROM_BUS_BASE {
        collect_contiguous_typed_banks_in_gaps(rom, &mut accepted);
        // 7f. Contiguous unclaimed-gap raw 4bpp/8bpp tilesets and BG screenblock tilemaps
        // (Goal-95 G2, prio 41 — strictly after all specialized/D1/D3 scanners, before padding at 40).
        collect_contiguous_gfx_banks_in_gaps(rom, &mut accepted);
        // 7g. Low-entropy structured tables, sparse 16-bit tilemaps, low-color 4bpp/8bpp
        // tilesets, and standalone 1bpp bitmap fonts (Goal-95 Wave I2, prio 41 — strictly
        // after G2 and before padding at 40).
        collect_low_entropy_struct_in_gaps(rom, &mut accepted);
        // 7g2. Context-aware sandwiched & palette-anchored raw graphics / tilemap / font
        // extender (Goal-95 Wave V1 Lever 1, prio 41 — strictly after I2 and before padding).
        collect_sandwiched_gfx_in_gaps(rom, &cached_sorted_rom_ptr_targets, &mut accepted);
    }

    // 7h. Post-7g Pointer-Table Sibling Consensus over remaining unclaimed ROM gaps
    // (Goal-95 K1, prio 41 — leverages ALL typed spans discovered in steps 1..7g).
    if base_bus_addr == ROM_BUS_BASE {
        collect_ptr_sibling_consensus_in_gaps(rom, &mut accepted);
    }
    // 7h2. Post-consensus sandwiched/adjacent graphics pass so newly discovered
    // sibling-consensus graphics/palettes also bridge their immediate neighbors.
    if depth == 0 || base_bus_addr == ROM_BUS_BASE {
        collect_sandwiched_gfx_in_gaps(rom, &cached_sorted_rom_ptr_targets, &mut accepted);
        // 7h3. Post-7h2 validated b1a/b1b solid-color tiles, uniform screenblocks,
        // padded 256-color RGB555 palette tails, and uniform 4-byte pointer/data tables.
        collect_b1_gfx_and_table_runs_in_gaps(rom, base_bus_addr, &probe_targets, &mut accepted);
    }

    // 7i. Sandwiched, adjacent, and pointer-anchored Audio PCM8 Bridging (`128 B ..= 64 KiB`,
    // prio 44 — runs before V2 scripts/text and padding).
    collect_sandwiched_audio_pcm8_in_gaps_with_ptrs(rom, base_bus_addr, &probe_targets, &mut accepted);

    // 7j. Goal-95 Wave V2 (Lever 2 + Lever 4): Pointer-indexed custom `.tbl` text pools,
    // unaligned pointer-bearing script/bytecode banks, and same-type sandwiched
    // `rom.data-table` / `text.gba-string-bank` bridging (prio 41..42 — strictly before padding).
    if depth == 0 || base_bus_addr == ROM_BUS_BASE {
        collect_unaligned_scripts_and_text_in_gaps(
            rom,
            &cached_sorted_rom_ptr_targets,
            &cached_rom_ptr_target_bitset,
            &mut accepted,
        );
    }

    // 8. Alternating 4 KiB 0xFF/0x00 noisy mask-ROM padding and interior uniform
    // 0xFF / 0x00 bank padding & inter-asset alignment slack over remaining unclaimed gaps (prio 40).
    collect_alternating_noisy_padding_in_gaps(rom, &mut accepted, &mut free_space);
    collect_interior_uniform_padding_in_gaps(rom, &mut accepted);

    // Assemble 100% byte-accounted entry list with unknown gaps filled
    let mut entries: Vec<AssetEntry> = Vec::with_capacity(accepted.len() * 2 + 1);
    let mut used_ids: HashMap<String, usize> = HashMap::new();
    let mut cursor = 0usize;

    for (start, (end, cand)) in accepted {
        if start > cursor {
            let gap_slice = &rom[cursor..start];
            let gap_id = unique_id(&mut used_ids, format!("unknown_{cursor:08x}"), cursor);
            entries.push(AssetEntry {
                id: gap_id,
                path: None,
                offset: Some(cursor as u64),
                lba: None,
                size: (start - cursor) as u64,
                reserved_capacity: None,
                sha256: Some(sha256_hex(gap_slice)),
                status: AssetStatus::Unknown,
                format_id: None,
                entropy: Some(shannon_entropy(gap_slice)),
                code_refs: Vec::new(),
                references: Vec::new(),
                mapping: None,
                verified: None,
            });
        }

        let slice = &rom[start..end];
        let id = unique_id(&mut used_ids, cand.id, start);
        entries.push(AssetEntry {
            id,
            path: None,
            offset: Some(start as u64),
            lba: None,
            size: (end - start) as u64,
            reserved_capacity: cand.reserved_capacity,
            sha256: Some(sha256_hex(slice)),
            status: cand.status,
            format_id: cand.format_id,
            entropy: Some(shannon_entropy(slice)),
            code_refs: Vec::new(),
            references: cand.references,
            mapping: cand.mapping,
            verified: cand.verified,
        });
        cursor = end;
    }

    if cursor < rom.len() {
        let gap_slice = &rom[cursor..];
        let gap_id = unique_id(&mut used_ids, format!("unknown_{cursor:08x}"), cursor);
        entries.push(AssetEntry {
            id: gap_id,
            path: None,
            offset: Some(cursor as u64),
            lba: None,
            size: (rom.len() - cursor) as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(gap_slice)),
            status: AssetStatus::Unknown,
            format_id: None,
            entropy: Some(shannon_entropy(gap_slice)),
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: None,
        });
    }

    // Preserve curated reserved_capacity, references, and mapping on re-detected entries across --merge
    if let Some(prev) = merge_from {
        let prev_by_span: HashMap<(u64, u64), &AssetEntry> = prev
            .entries
            .iter()
            .filter_map(|e| e.offset.map(|off| ((off, e.size), e)))
            .collect();
        for entry in &mut entries {
            if let Some(off) = entry.offset {
                if let Some(prev_entry) = prev_by_span.get(&(off, entry.size)) {
                    if entry.reserved_capacity.is_none() {
                        entry.reserved_capacity = prev_entry.reserved_capacity;
                    }
                    if entry.references.is_empty() && !prev_entry.references.is_empty() {
                        entry.references = prev_entry.references.clone();
                    }
                    if entry.mapping.is_none() && prev_entry.mapping.is_some() {
                        entry.mapping = prev_entry.mapping.clone();
                    }
                }
            }
        }
    }

    // Attach code_refs and structured GBA ROM pointer references when requested
    if opts.with_code_refs && !ptr_refs.is_empty() {
        for entry in &mut entries {
            if let Some(off) = entry.offset {
                if let Some(refs) = ptr_refs.get(&(off as usize)) {
                    entry.code_refs = refs
                        .iter()
                        .take(MAX_CODE_REFS_PER_ENTRY)
                        .map(|addr| format!("0x{addr:08x}"))
                        .collect();
                    for &addr in refs.iter().take(MAX_CODE_REFS_PER_ENTRY) {
                        let at = u64::from(addr.saturating_sub(base_bus_addr));
                        if !entry.references.iter().any(|r| r.at == at) {
                            entry.references.push(PointerReference {
                                at,
                                width: 4,
                                endian: Endian::Le,
                                form: "gba_rom_ptr".to_string(),
                                shift: None,
                                add: Some(i64::from(base_bus_addr)),
                                bank: None,
                                note: None,
                            });
                        }
                    }
                }
            }
        }
    }

    let mut map = AssetMap {
        schema: ASSET_MAP_SCHEMA.to_string(),
        schema_version: ASSET_MAP_SCHEMA_VERSION,
        kit: ASSET_MAP_KIT.to_string(),
        media: MediaDescriptor {
            kind: MediaKind::FlatRom,
            fingerprint: MediaFingerprint {
                rom_sha256: Some(sha256_hex(rom)),
                pvd_sha256: None,
                main_exe_sha256: None,
            },
            total_bytes: Some(rom.len() as u64),
            file_count: Some(entries.len() as u64),
        },
        free_space,
        shared,
        entries,
    };

    if depth == 0 {
        let _ = enrich_asset_map(rom, &mut map);
    }

    map
}

fn overlaps_existing(
    accepted: &BTreeMap<usize, (usize, CandidateExtent)>,
    start: usize,
    end: usize,
) -> bool {
    if let Some((&_prev_start, &(prev_end, _))) = accepted.range(..=start).next_back() {
        if prev_end > start {
            return true;
        }
    }
    if let Some((&next_start, _)) = accepted.range(start..).next() {
        if next_start < end {
            return true;
        }
    }
    false
}

fn unique_id(used: &mut HashMap<String, usize>, base: String, offset: usize) -> String {
    if !used.contains_key(&base) {
        used.insert(base.clone(), 1);
        return base;
    }
    let with_off = format!("{base}_{offset:08x}");
    if !used.contains_key(&with_off) {
        used.insert(with_off.clone(), 1);
        return with_off;
    }
    let count = used.entry(base.clone()).or_insert(1);
    *count += 1;
    format!("{base}_{}", *count)
}

/// Detect contiguous ROM padding runs (`>= 64 KiB`) matching the exact deterministic
/// 32-bit LCG byte stream (`state = state * 214013 + 2531011`, output `(state >> 16) & 0xFF`,
/// initial seed `1`). Every single byte in an emitted span is verified deterministically.
fn collect_prng_padding_candidates(
    rom: &[u8],
    out: &mut Vec<CandidateExtent>,
    free_space: &mut Vec<FreeSpaceRegion>,
) {
    if rom.len() < PRNG_PADDING_MIN_BYTES {
        return;
    }
    let limit = rom.len() - PRNG_PADDING_MIN_BYTES;
    let mut pos = 0usize;
    while pos <= limit {
        let Some(rel) = rom[pos..=limit]
            .iter()
            .position(|&b| b == PRNG_PADDING_PREFIX[0])
        else {
            break;
        };
        let start = pos + rel;
        if rom[start..start + PRNG_PADDING_PREFIX.len()] != PRNG_PADDING_PREFIX {
            pos = start + 1;
            continue;
        }
        // Verify every byte deterministically against the exact LCG recurrence.
        let mut state: u32 = 1;
        let mut matched = 0usize;
        for &byte in &rom[start..] {
            state = state.wrapping_mul(214_013).wrapping_add(2_531_011);
            let expected = ((state >> 16) & 0xFF) as u8;
            if byte != expected {
                break;
            }
            matched += 1;
        }
        if matched >= PRNG_PADDING_MIN_BYTES {
            let end = start + matched;
            if end == rom.len() {
                let pad_off = start as u64;
                let pad_sz = matched as u64;
                if !free_space
                    .iter()
                    .any(|r| r.offset == pad_off && r.size == pad_sz)
                {
                    free_space.push(FreeSpaceRegion {
                        offset: pad_off,
                        size: pad_sz,
                        bank: None,
                        note: Some("trailing PRNG ROM padding".to_string()),
                    });
                }
            }
            out.push(CandidateExtent {
                priority: 95,
                offset: start,
                size: matched,
                id: format!("prng_padding_{start:08x}"),
                status: AssetStatus::Opaque,
                format_id: None,
                reserved_capacity: None,
                references: Vec::new(),
                mapping: Some(AssetMapping {
                    kind: MappingKind::Opaque,
                    schema_ref: None,
                    params: None,
                    paired_with: None,
                    relations: BTreeMap::new(),
                    inner_format: None,
                    opaque_class: Some(OpaqueClass::Padding),
                    evidence: Some(format!(
                        "deterministic LCG PRNG ROM padding ({matched} bytes)"
                    )),
                }),
                verified: Some(true),
            });
            pos = end;
        } else {
            pos = start + 1;
        }
    }
}

/// Detect exact repeating periodic trailing padding (`period` in `2..=256`, non-uniform,
/// at least `PERIODIC_PADDING_MIN_BYTES` bytes ending at `slice.len()`).
///
/// Every byte in the returned `[start..slice.len()]` span is deterministically verified
/// against the repeating `period`-byte pattern. Returns `Some((start_offset, period))`.
fn detect_periodic_trailing_padding(slice: &[u8]) -> Option<(usize, usize)> {
    if slice.len() < PERIODIC_PADDING_MIN_BYTES {
        return None;
    }
    let tail_start = slice.len() - PERIODIC_PADDING_MIN_BYTES;
    let tail = &slice[tail_start..];
    // Uniform single-byte padding is already handled by `detect_rom_padding`.
    let first = tail[0];
    if tail.iter().all(|&b| b == first) {
        return None;
    }
    for period in 2..=PERIODIC_PADDING_MAX_PERIOD {
        if tail[..period] == tail[period..2 * period]
            && tail[period..] == tail[..tail.len() - period]
        {
            let mut pos = tail_start;
            while pos > 0 && slice[pos - 1] == slice[pos - 1 + period] {
                pos -= 1;
            }
            return Some((pos, period));
        }
    }
    None
}

/// Emit a deterministic `OpaqueClass::Padding` candidate for exact periodic trailing ROM
/// or multi-cart bank padding (e.g. repeating ASCII credit/studio filler strings).
fn collect_periodic_trailing_padding_candidate(
    slice: &[u8],
    priority: u8,
    id_prefix: &str,
    free_space_note: &str,
    out: &mut Vec<CandidateExtent>,
    free_space: &mut Vec<FreeSpaceRegion>,
) {
    let Some((start, period)) = detect_periodic_trailing_padding(slice) else {
        return;
    };
    let size = slice.len() - start;
    if size < PERIODIC_PADDING_MIN_BYTES {
        return;
    }
    let pad_off = start as u64;
    let pad_sz = size as u64;
    if !free_space
        .iter()
        .any(|r| r.offset == pad_off && r.size == pad_sz)
    {
        free_space.push(FreeSpaceRegion {
            offset: pad_off,
            size: pad_sz,
            bank: None,
            note: Some(free_space_note.to_string()),
        });
    }
    out.push(CandidateExtent {
        priority,
        offset: start,
        size,
        id: format!("{id_prefix}_{start:08x}"),
        status: AssetStatus::Opaque,
        format_id: None,
        reserved_capacity: None,
        references: Vec::new(),
        mapping: Some(AssetMapping {
            kind: MappingKind::Opaque,
            schema_ref: None,
            params: None,
            paired_with: None,
            relations: BTreeMap::new(),
            inner_format: None,
            opaque_class: Some(OpaqueClass::Padding),
            evidence: Some(format!(
                "deterministic periodic ROM padding (period {period}, {size} bytes)"
            )),
        }),
        verified: Some(true),
    });
}

/// Detect contiguous ROM padding runs (`>= 4 KiB`, 2-byte aligned) matching the exact
/// deterministic Classic NES / Famicom Mini anti-piracy quadratic-polynomial recurrence.
///
/// For halfword index `i` in `0..n_hw` (where `n_hw = rom.len() / 2`), let
/// `k(i) = ((n_hw - i + 1) & 0xFFFF) as u16`. The Nintendo Classic NES ROM filler maintains
/// a 32-bit unsigned accumulator:
/// ```text
/// nxt = acc + (n_hw - i + 1)
/// acc = if nxt >= 0x1_0000_0000 { n_hw - i + 1 } else { nxt }
/// hw[i] = (acc & 0xFFFF) as u16  (stored little-endian)
/// ```
/// Between `u32` overflow resets, consecutive halfwords satisfy the exact quadratic recurrence
/// `hw[i] == hw[i - 1].wrapping_add(k(i))` (constant second difference `Δ²hw ≡ -1 mod 65536`),
/// and at a `u32` overflow boundary `hw[i] == k(i)` followed immediately by a normal step at `i + 1`.
/// Every halfword in an emitted span is verified deterministically.
fn collect_classic_nes_padding_candidates(
    rom: &[u8],
    out: &mut Vec<CandidateExtent>,
    free_space: &mut Vec<FreeSpaceRegion>,
) {
    let n_hw = rom.len() / 2;
    let min_hw = CLASSIC_NES_PADDING_MIN_BYTES / 2;
    if n_hw < min_hw {
        return;
    }

    let read_hw = |idx: usize| -> u16 {
        let off = idx * 2;
        u16::from_le_bytes([rom[off], rom[off + 1]])
    };
    let step_k = |idx: usize| -> u16 { ((n_hw - idx + 1) & 0xFFFF) as u16 };

    let mut i = 1usize;
    while i < n_hw {
        // Fast check: a run must begin with a normal quadratic step hw[i] == hw[i-1] + k(i).
        let prev = read_hw(i - 1);
        let cur = read_hw(i);
        if cur != prev.wrapping_add(step_k(i)) {
            i += 1;
            continue;
        }

        // Extend the run across normal steps and isolated u32-overflow reset boundaries.
        let mut start_hw = i - 1;
        // If hw[start_hw] == 0x0000 and hw[start_hw + 1] == k(start_hw + 1), then
        // start_hw + 1 is a fresh accumulator start (acc = 0 -> k), so do not pull a
        // preceding zero halfword into the padding span.
        if prev == 0 && cur == step_k(i) {
            start_hw = i;
        }

        let mut end_hw = i + 1;
        let mut normal_steps = if start_hw == i - 1 { 1usize } else { 0usize };
        let mut prev_hw = cur;
        let mut prev_was_normal = true;

        while end_hw < n_hw {
            let h = read_hw(end_hw);
            let k = step_k(end_hw);
            if h == prev_hw.wrapping_add(k) {
                normal_steps += 1;
                prev_hw = h;
                prev_was_normal = true;
                end_hw += 1;
            } else if prev_was_normal
                && h == k
                && end_hw + 1 < n_hw
                && read_hw(end_hw + 1) == h.wrapping_add(step_k(end_hw + 1))
            {
                // Exact u32-accumulator overflow reset: hw[end_hw] == k(end_hw),
                // verified to resume normal quadratic stepping at end_hw + 1.
                prev_hw = h;
                prev_was_normal = false;
                end_hw += 1;
            } else {
                break;
            }
        }

        let len_hw = end_hw - start_hw;
        // Require >= 4 KiB (>= 2,048 halfwords) and >= 99% normal quadratic steps.
        if len_hw >= min_hw && normal_steps * 100 >= (len_hw - 1) * 99 {
            let start = start_hw * 2;
            let matched = len_hw * 2;
            let end = start + matched;
            if end == rom.len() {
                let pad_off = start as u64;
                let pad_sz = matched as u64;
                if !free_space
                    .iter()
                    .any(|r| r.offset == pad_off && r.size == pad_sz)
                {
                    free_space.push(FreeSpaceRegion {
                        offset: pad_off,
                        size: pad_sz,
                        bank: None,
                        note: Some("trailing Classic NES quadratic padding".to_string()),
                    });
                }
            }
            out.push(CandidateExtent {
                priority: 95,
                offset: start,
                size: matched,
                id: format!("classic_nes_padding_{start:08x}"),
                status: AssetStatus::Opaque,
                format_id: None,
                reserved_capacity: None,
                references: Vec::new(),
                mapping: Some(AssetMapping {
                    kind: MappingKind::Opaque,
                    schema_ref: None,
                    params: None,
                    paired_with: None,
                    relations: BTreeMap::new(),
                    inner_format: None,
                    opaque_class: Some(OpaqueClass::Padding),
                    evidence: Some(format!(
                        "deterministic Classic NES quadratic-polynomial ROM padding ({matched} bytes)"
                    )),
                }),
                verified: Some(true),
            });
            i = end_hw + 1;
        } else {
            i = end_hw.max(i + 1);
        }
    }
}

/// Classify a single 4 KiB page as noisy `0xFF`-dominant (`Some(0xFF)`) or
/// `0x00`-dominant (`Some(0x00)`) mask-ROM padding, or `None` otherwise.
fn classify_noisy_pad_page(page: &[u8]) -> Option<u8> {
    if page.len() != ALT_NOISY_PAD_PAGE_SIZE {
        return None;
    }
    let mut ff_count = 0usize;
    let mut zero_count = 0usize;
    for &b in page {
        if b == 0xFF {
            ff_count += 1;
        } else if b == 0x00 {
            zero_count += 1;
        }
    }
    if ff_count > ALT_NOISY_PAD_DOMINANT_MIN && zero_count < ALT_NOISY_PAD_OPPOSITE_MAX_EXCL {
        Some(0xFF)
    } else if zero_count > ALT_NOISY_PAD_DOMINANT_MIN && ff_count < ALT_NOISY_PAD_OPPOSITE_MAX_EXCL
    {
        Some(0x00)
    } else {
        None
    }
}

/// Detect contiguous runs of `>= 4` 4 KiB-aligned (`0x1000`) unclaimed pages strictly
/// alternating between `0xFF`-dominant (`> 75% 0xFF && < 2% 0x00`) and `0x00`-dominant
/// (`> 75% 0x00 && < 2% 0xFF`) noisy mask-ROM padding.
fn collect_alternating_noisy_padding_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
    free_space: &mut Vec<FreeSpaceRegion>,
) {
    let min_bytes = ALT_NOISY_PAD_MIN_PAGES * ALT_NOISY_PAD_PAGE_SIZE;
    if rom.len() < min_bytes {
        return;
    }

    // Collect unclaimed gaps from `accepted`.
    let mut gaps: Vec<(usize, usize)> = Vec::new();
    let mut cursor = 0usize;
    for (&start, &(end, _)) in accepted.iter() {
        if start > cursor {
            gaps.push((cursor, start));
        }
        if end > cursor {
            cursor = end;
        }
    }
    if cursor < rom.len() {
        gaps.push((cursor, rom.len()));
    }

    let mut new_extents: Vec<(usize, usize, usize)> = Vec::new();
    let page_mask = ALT_NOISY_PAD_PAGE_SIZE - 1;

    for (gap_start, gap_end) in gaps {
        let first_page = (gap_start + page_mask) & !page_mask;
        let last_page_end = gap_end & !page_mask;
        if last_page_end <= first_page || last_page_end - first_page < min_bytes {
            continue;
        }

        let mut run_start = 0usize;
        let mut run_pages = 0usize;
        let mut prev_polarity: Option<u8> = None;

        let mut off = first_page;
        while off < last_page_end {
            let pol = classify_noisy_pad_page(&rom[off..off + ALT_NOISY_PAD_PAGE_SIZE]);
            match (prev_polarity, pol) {
                (Some(prev), Some(curr)) if curr != prev => {
                    run_pages += 1;
                    prev_polarity = Some(curr);
                }
                (_, Some(curr)) => {
                    if run_pages >= ALT_NOISY_PAD_MIN_PAGES {
                        new_extents.push((
                            run_start,
                            run_start + run_pages * ALT_NOISY_PAD_PAGE_SIZE,
                            run_pages,
                        ));
                    }
                    run_start = off;
                    run_pages = 1;
                    prev_polarity = Some(curr);
                }
                (_, None) => {
                    if run_pages >= ALT_NOISY_PAD_MIN_PAGES {
                        new_extents.push((
                            run_start,
                            run_start + run_pages * ALT_NOISY_PAD_PAGE_SIZE,
                            run_pages,
                        ));
                    }
                    run_pages = 0;
                    prev_polarity = None;
                }
            }
            off += ALT_NOISY_PAD_PAGE_SIZE;
        }
        if run_pages >= ALT_NOISY_PAD_MIN_PAGES {
            new_extents.push((
                run_start,
                run_start + run_pages * ALT_NOISY_PAD_PAGE_SIZE,
                run_pages,
            ));
        }
    }

    for (start, end, pages) in new_extents {
        let size = end - start;
        if end == rom.len() {
            let pad_off = start as u64;
            let pad_sz = size as u64;
            if !free_space
                .iter()
                .any(|r| r.offset == pad_off && r.size == pad_sz)
            {
                free_space.push(FreeSpaceRegion {
                    offset: pad_off,
                    size: pad_sz,
                    bank: None,
                    note: Some("trailing alternating noisy mask-ROM padding".to_string()),
                });
            }
        }
        accepted.insert(
            start,
            (
                end,
                CandidateExtent {
                    priority: 40,
                    offset: start,
                    size,
                    id: format!("noisy_alt_padding_{start:08x}"),
                    status: AssetStatus::Opaque,
                    format_id: None,
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::Opaque,
                        schema_ref: None,
                        params: None,
                        paired_with: None,
                        relations: BTreeMap::new(),
                        inner_format: None,
                        opaque_class: Some(OpaqueClass::Padding),
                        evidence: Some(format!(
                            "alternating 4 KiB 0xFF/0x00 noisy mask-ROM padding ({pages} pages)"
                        )),
                    }),
                    verified: Some(true),
                },
            ),
        );
    }
}

/// Minimum contiguous length for an interior unclaimed `0xFF` mask-ROM padding run (32 B).
const INTERIOR_FF_PAD_MIN_BYTES: usize = 32;
/// Minimum contiguous length for an interior unclaimed `0x00` mask-ROM padding run (64 B,
/// 4-byte aligned on any side not flush against an accepted entry so adjacent Thumb/ARM
/// instructions such as `00 b5` (`push {lr}`) and small zero-initialized literal pools
/// inside functions are never clipped).
const INTERIOR_ZERO_PAD_MIN_BYTES: usize = 64;
/// Minimum contiguous length for a leading/trailing pure `0x00`/`0xFF` alignment slack run
/// flush against an already-accepted entry inside a larger gap (16 B after inward alignment).
const EDGE_ALIGNMENT_SLACK_MIN_BYTES: usize = 16;
/// Maximum byte length of a pure `0x00`/`0xFF` inter-asset alignment slack gap strictly
/// between two already-accepted entries (`1..=63` B).
const INTER_ASSET_SLACK_MAX_BYTES: usize = 63;
/// Minimum contiguous length for an explicit 4-byte linker/debug fill padding run (256 B).
const INTERIOR_DEBUG_FILL_MIN_BYTES: usize = 256;

/// Unmistakable 4-byte linker/debug fill words (both LE and BE byte orders) that never
/// occur as repeating GBA tilemaps, solid tiles, or valid ARM/Thumb instruction loops.
const DEBUG_FILL_PATTERNS: [[u8; 4]; 8] = [
    [0xDE, 0xAD, 0xBE, 0xEF],
    [0xEF, 0xBE, 0xAD, 0xDE],
    [0xCA, 0xFE, 0xBA, 0xBE],
    [0xBE, 0xBA, 0xFE, 0xCA],
    [0xFE, 0xED, 0xFA, 0xCE],
    [0xCE, 0xFA, 0xED, 0xFE],
    [0xBA, 0xAD, 0xF0, 0x0D],
    [0x0D, 0xF0, 0xAD, 0xBA],
];

/// Minimum contiguous length for a repeating period-4..=32 printable-ASCII build-tool
/// filler padding run (256 B, >= 8 exact repetitions; or 128 B, >= 4 repetitions when flush
/// against existing `OpaqueClass::Padding`).
const ASCII_BUILD_FILL_MIN_BYTES: usize = 256;
const ASCII_BUILD_FILL_ADJ_MIN_BYTES: usize = 128;
const ASCII_BUILD_FILL_MIN_PERIOD: usize = 4;
const ASCII_BUILD_FILL_MAX_PERIOD: usize = 32;
const ASCII_BUILD_FILL_MIN_REPS: usize = 8;
const ASCII_BUILD_FILL_ADJ_MIN_REPS: usize = 4;
/// Minimum length for a pure `0xFF` edge alignment slack run flush against an accepted entry.
const EDGE_FF_ALIGNMENT_SLACK_MIN_BYTES: usize = 8;

enum InteriorPadKind {
    UniformByte(u8),
    InterAssetSlack(u8),
    DebugFill4([u8; 4]),
    AsciiBuildFill { period: usize, preview: String },
}

#[inline]
fn is_ascii_build_fill_byte(b: u8) -> bool {
    (0x20..=0x7E).contains(&b) || b == 0x00
}

/// Check if `pat` (`4..=32` bytes) is a valid printable-ASCII (or ASCII + NUL) build-tool
/// filler pattern: 100% printable ASCII or NUL, at least half printable ASCII, at least
/// 3 distinct printable ASCII bytes, and minimal period `>= 4` (rejecting pure NUL,
/// single-byte fills, and 2-byte `u16` tilemap/RGB555 repeats like `M0M0` or `TKTK`).
fn is_valid_ascii_build_fill_pattern(pat: &[u8]) -> bool {
    let mut printable = 0usize;
    let mut seen = [false; 128];
    let mut distinct_printable = 0usize;
    let mut same_nibble = 0usize;
    for &b in pat {
        if (b & 0x0F) == (b >> 4) {
            same_nibble += 1;
        }
        if (0x20..=0x7E).contains(&b) {
            printable += 1;
            if !seen[b as usize] {
                seen[b as usize] = true;
                distinct_printable += 1;
            }
        } else if b != 0x00 {
            return false;
        }
    }
    if printable < pat.len().div_ceil(2)
        || distinct_printable < 3
        || same_nibble * 2 >= pat.len()
    {
        return false;
    }
    // Reject patterns whose true minimal period is 1, 2, or 3 bytes (e.g. repeated u16 tilemaps).
    for sub_p in 1..=3usize {
        if pat.len().is_multiple_of(sub_p)
            && pat.iter().enumerate().all(|(k, &b)| b == pat[k % sub_p])
        {
            return false;
        }
    }
    true
}

/// Format a short printable preview of a build-tool filler pattern for padding evidence.
fn format_build_fill_preview(pat: &[u8]) -> String {
    let mut out = String::with_capacity(pat.len());
    for &b in pat {
        if (0x20..=0x7E).contains(&b) {
            out.push(b as char);
        } else {
            out.push_str("\\0");
        }
    }
    out
}

/// Detect interior unclaimed mask-ROM padding and inter-asset alignment slack inside gaps
/// strictly outside all already-accepted entries:
/// - Inter-asset alignment slack (`1..=63 B`) of pure `0x00` or `0xFF` strictly between
///   two already-accepted entries.
/// - Interior uniform `0xFF` (`>= 64 B`) and `0x00` (`>= 64 B`) runs, with endpoints
///   4-byte aligned inward on any side not flush against an already-accepted entry.
/// - Explicit 4-byte linker/debug fill patterns (`>= 256 B`, 4-byte aligned).
fn collect_interior_uniform_padding_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    if rom.is_empty() {
        return;
    }

    // Collect every unclaimed gap along with whether its left/right boundaries touch
    // an already-accepted entry (and whether that neighbor is `OpaqueClass::Padding`).
    let is_pad_cand = |cand: &CandidateExtent| -> bool {
        cand.mapping.as_ref().and_then(|m| m.opaque_class) == Some(OpaqueClass::Padding)
    };
    let mut gaps: Vec<(usize, usize, bool, bool, bool, bool)> = Vec::new();
    let mut cursor = 0usize;
    let mut left_accepted = false;
    let mut left_is_pad = false;
    for (&start, &(end, ref cand)) in accepted.iter() {
        let cur_is_pad = is_pad_cand(cand);
        if start > cursor {
            gaps.push((cursor, start, left_accepted, true, left_is_pad, cur_is_pad));
        }
        if end > cursor {
            cursor = end;
            left_accepted = true;
            left_is_pad = cur_is_pad;
        }
    }
    if rom.len() > cursor {
        gaps.push((cursor, rom.len(), left_accepted, false, left_is_pad, false));
    }

    let mut new_extents: Vec<(usize, usize, InteriorPadKind)> = Vec::new();
    for (gap_start, gap_end, left_acc, right_acc, left_pad, right_pad) in gaps {
        let slice = &rom[gap_start..gap_end];
        let gap_len = slice.len();

        // 1d. Inter-asset alignment slack (< 64 B) strictly between two accepted entries
        // (or trailing ROM/sub-ROM pure 0x00/0xFF alignment slack flush at `rom.len()`).
        if left_acc && (right_acc || gap_end == rom.len()) && gap_len <= INTER_ASSET_SLACK_MAX_BYTES {
            let b0 = slice[0];
            if (b0 == 0x00 || b0 == 0xFF) && slice.iter().all(|&b| b == b0) {
                new_extents.push((gap_start, gap_end, InteriorPadKind::InterAssetSlack(b0)));
                continue;
            }
        }

        if gap_len < EDGE_FF_ALIGNMENT_SLACK_MIN_BYTES {
            continue;
        }

        // 1c, edge alignment slack, & explicit 4-byte debug fill scan inside the gap.
        let mut i = 0usize;
        while i < gap_len {
            let b = slice[i];
            if b == 0xFF || b == 0x00 {
                let mut j = i + 1;
                while j < gap_len && slice[j] == b {
                    j += 1;
                }
                let touches_accepted = (i == 0 && left_acc) || (j == gap_len && right_acc);
                let min_len = if touches_accepted {
                    if b == 0xFF {
                        EDGE_FF_ALIGNMENT_SLACK_MIN_BYTES
                    } else {
                        EDGE_ALIGNMENT_SLACK_MIN_BYTES
                    }
                } else if b == 0xFF {
                    INTERIOR_FF_PAD_MIN_BYTES
                } else {
                    INTERIOR_ZERO_PAD_MIN_BYTES
                };
                if j - i >= min_len {
                    let mut start = gap_start + i;
                    let mut end = gap_start + j;
                    // Align inward to 4 bytes on any side not flush against an accepted entry
                    // so we never clip a trailing null byte or a following Thumb `00 b5` prologue.
                    if i > 0 || !left_acc {
                        start = (start + 3) & !3;
                    }
                    if j < gap_len || !right_acc {
                        end &= !3;
                    }
                    let aligned_min = if min_len >= 64 { min_len - 4 } else { min_len };
                    if end > start && end - start >= aligned_min {
                        let kind = if touches_accepted && (end - start) <= INTER_ASSET_SLACK_MAX_BYTES
                        {
                            InteriorPadKind::InterAssetSlack(b)
                        } else {
                            InteriorPadKind::UniformByte(b)
                        };
                        new_extents.push((start, end, kind));
                    }
                }
                i = j;
                continue;
            }

            // Explicit 4-byte linker/debug fill patterns (4-byte aligned, >= 256 B).
            let abs_off = gap_start + i;
            if (abs_off & 3) == 0 && gap_len - i >= INTERIOR_DEBUG_FILL_MIN_BYTES {
                let word = [slice[i], slice[i + 1], slice[i + 2], slice[i + 3]];
                if DEBUG_FILL_PATTERNS.contains(&word) {
                    let mut j = i + 4;
                    while j + 4 <= gap_len && slice[j..j + 4] == word {
                        j += 4;
                    }
                    if j - i >= INTERIOR_DEBUG_FILL_MIN_BYTES {
                        new_extents.push((
                            gap_start + i,
                            gap_start + j,
                            InteriorPadKind::DebugFill4(word),
                        ));
                        i = j;
                        continue;
                    }
                }
            }

            // Period-4..=32 printable-ASCII (or ASCII + NUL) repeating build-tool filler
            // (e.g. "budcat01", "PADDING ", "FREE    ") — >= 256 B (>= 8 reps), or >= 128 B
            // (>= 4 reps) when flush against an already-accepted padding entry.
            let flush_left_pad = i == 0 && left_pad;
            let ascii_min_probe = if flush_left_pad || right_pad {
                ASCII_BUILD_FILL_ADJ_MIN_BYTES
            } else {
                ASCII_BUILD_FILL_MIN_BYTES
            };
            if gap_len - i >= ascii_min_probe && is_ascii_build_fill_byte(b) {
                let mut matched_end: Option<(usize, usize, String, bool)> = None;
                let max_p =
                    ASCII_BUILD_FILL_MAX_PERIOD.min((gap_len - i) / ASCII_BUILD_FILL_ADJ_MIN_REPS);
                for period in ASCII_BUILD_FILL_MIN_PERIOD..=max_p {
                    if slice[i..i + period] != slice[i + period..i + 2 * period] {
                        continue;
                    }
                    let pat = &slice[i..i + period];
                    if !is_valid_ascii_build_fill_pattern(pat) {
                        continue;
                    }
                    let mut j = i + 2 * period;
                    while j < gap_len && slice[j] == pat[(j - i) % period] {
                        j += 1;
                    }
                    let run_len = j - i;
                    let touches_pad = flush_left_pad || (j == gap_len && right_pad);
                    let req_bytes = if touches_pad {
                        ASCII_BUILD_FILL_ADJ_MIN_BYTES
                    } else {
                        ASCII_BUILD_FILL_MIN_BYTES
                    };
                    let req_reps = if touches_pad {
                        ASCII_BUILD_FILL_ADJ_MIN_REPS
                    } else {
                        ASCII_BUILD_FILL_MIN_REPS
                    };
                    if run_len >= req_bytes && run_len >= period * req_reps {
                        matched_end = Some((j, period, format_build_fill_preview(pat), touches_pad));
                        break;
                    }
                }
                if let Some((j, period, preview, touches_pad)) = matched_end {
                    let mut start = gap_start + i;
                    let mut end = gap_start + j;
                    if i > 0 || !left_acc {
                        start = (start + 3) & !3;
                    }
                    if j < gap_len || !right_acc {
                        end &= !3;
                    }
                    let req_bytes = if touches_pad {
                        ASCII_BUILD_FILL_ADJ_MIN_BYTES
                    } else {
                        ASCII_BUILD_FILL_MIN_BYTES
                    };
                    let req_reps = if touches_pad {
                        ASCII_BUILD_FILL_ADJ_MIN_REPS
                    } else {
                        ASCII_BUILD_FILL_MIN_REPS
                    };
                    if end > start
                        && end - start >= req_bytes
                        && end - start >= period * req_reps
                        && !gba_rom::formats::contiguous_typed_banks::region_has_code_signature(
                            &rom[start..end],
                        )
                    {
                        new_extents.push((
                            start,
                            end,
                            InteriorPadKind::AsciiBuildFill { period, preview },
                        ));
                    }
                    i = j;
                    continue;
                }
            }

            i += 1;
        }
    }

    for (start, end, kind) in new_extents {
        let size = end - start;
        let (id, evidence) = match kind {
            InteriorPadKind::UniformByte(fill) => (
                format!("interior_padding_{start:08x}"),
                format!("uniform interior mask-ROM 0x{fill:02X} padding ({size} bytes)"),
            ),
            InteriorPadKind::InterAssetSlack(fill) => (
                format!("alignment_slack_{start:08x}"),
                format!("inter-asset 0x{fill:02X} alignment slack ({size} bytes)"),
            ),
            InteriorPadKind::DebugFill4(word) => (
                format!("interior_fill_padding_{start:08x}"),
                format!(
                    "repeating 4-byte linker fill padding 0x{:08X} ({size} bytes)",
                    u32::from_be_bytes(word)
                ),
            ),
            InteriorPadKind::AsciiBuildFill { period, preview } => (
                format!("build_fill_padding_{start:08x}"),
                format!(
                    "repeating period-{period} ASCII build-tool filler \"{preview}\" ({size} bytes)"
                ),
            ),
        };
        accepted.insert(
            start,
            (
                end,
                CandidateExtent {
                    priority: 40,
                    offset: start,
                    size,
                    id,
                    status: AssetStatus::Opaque,
                    format_id: None,
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::Opaque,
                        schema_ref: None,
                        params: None,
                        paired_with: None,
                        relations: BTreeMap::new(),
                        inner_format: None,
                        opaque_class: Some(OpaqueClass::Padding),
                        evidence: Some(evidence),
                    }),
                    verified: Some(true),
                },
            ),
        );
    }
}

/// Helper to collect unclaimed gaps of at least `min_bytes` from `accepted`.
fn unclaimed_gaps(
    rom_len: usize,
    accepted: &BTreeMap<usize, (usize, CandidateExtent)>,
    min_bytes: usize,
) -> Vec<(usize, usize)> {
    let mut gaps = Vec::new();
    let mut cursor = HEADER_SIZE.min(rom_len);
    for (&start, &(end, _)) in accepted.iter() {
        if start > cursor && start - cursor >= min_bytes {
            gaps.push((cursor, start));
        }
        cursor = cursor.max(end);
    }
    if rom_len > cursor && rom_len - cursor >= min_bytes {
        gaps.push((cursor, rom_len));
    }
    gaps
}

/// Recover unindexed sibling M4A tracks or `PATT` subroutines sitting in unclaimed gaps
/// touching a verified `audio.m4a-sequence` or `audio.m4a-song-header` on at least one side.
/// Every emitted span is verified end-to-end by [`validate_m4a_sequence_slice`].
fn collect_sandwiched_m4a_sequences_in_gaps(
    rom: &[u8],
    base_bus_addr: u32,
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    const MIN_M4A_SANDWICHED_SEQ: usize = 16;
    const MIN_M4A_ADJACENT_SEQ: usize = 24;
    const MAX_M4A_SCAN_WINDOW: usize = 16 * 1024;
    const MAX_M4A_RIGHT_PROBE: usize = 4 * 1024;

    let is_m4a_seq_neighbor = |cand: &CandidateExtent| -> bool {
        matches!(
            cand.format_id.as_deref(),
            Some("audio.m4a-sequence" | "audio.m4a-song-header")
        )
    };
    let is_m4a_any_neighbor = |cand: &CandidateExtent| -> bool {
        matches!(
            cand.format_id.as_deref(),
            Some(
                "audio.m4a-sequence"
                    | "audio.m4a-song-header"
                    | "audio.m4a-voicegroup"
                    | "audio.m4a-song-table"
            )
        )
    };

    // (gap_start, gap_end, left_is_m4a, right_is_m4a, strictly_sandwiched)
    let mut target_gaps: Vec<(usize, usize, bool, bool, bool)> = Vec::new();
    let mut prev_end = HEADER_SIZE.min(rom.len());
    let mut prev_is_m4a = false;
    let mut prev_is_seq_hdr = false;
    for (&start, &(end, ref cand)) in accepted.iter() {
        let cur_is_m4a = is_m4a_any_neighbor(cand);
        let cur_is_seq_hdr = is_m4a_seq_neighbor(cand);
        if (prev_is_m4a || cur_is_m4a) && start > prev_end {
            let sz = start - prev_end;
            let strictly_sandwiched = prev_is_seq_hdr && cur_is_seq_hdr;
            let min_sz = if strictly_sandwiched {
                MIN_M4A_SANDWICHED_SEQ
            } else {
                MIN_M4A_ADJACENT_SEQ
            };
            if sz >= min_sz {
                target_gaps.push((prev_end, start, prev_is_m4a, cur_is_m4a, strictly_sandwiched));
            }
        }
        if end >= prev_end {
            prev_end = end;
            prev_is_m4a = cur_is_m4a;
            prev_is_seq_hdr = cur_is_seq_hdr;
        }
    }
    if rom.len() > prev_end && prev_is_m4a && rom.len() - prev_end >= MIN_M4A_ADJACENT_SEQ {
        target_gaps.push((prev_end, rom.len(), true, false, false));
    }

    let is_valid_m4a_gap_slice = |slice: &[u8], min_len: usize, one_sided: bool| -> bool {
        if slice.len() < min_len {
            return false;
        }
        if validate_m4a_sequence_slice(slice).is_err()
            || gba_rom::formats::contiguous_typed_banks::region_has_code_signature(slice)
        {
            return false;
        }
        if one_sided {
            let mut seen = [false; 256];
            let mut distinct = 0usize;
            for &b in slice {
                if !seen[b as usize] {
                    seen[b as usize] = true;
                    distinct += 1;
                    if distinct >= 4 {
                        return true;
                    }
                }
            }
            return false;
        }
        true
    };

    let mut new_seqs: Vec<(usize, usize)> = Vec::new();
    for (gs, ge, left_m4a, right_m4a, strictly_sandwiched) in target_gaps {
        let min_len = if strictly_sandwiched {
            MIN_M4A_SANDWICHED_SEQ
        } else {
            MIN_M4A_ADJACENT_SEQ
        };

        if left_m4a {
            let scan_limit = ge.min(gs.saturating_add(MAX_M4A_SCAN_WINDOW));
            let mut pos = gs;
            while pos + min_len <= scan_limit {
                // Skip up to 3 bytes of 0x00 alignment padding between adjacent tracks.
                let mut pad = 0usize;
                while pad < 3 && pos + pad < scan_limit && rom[pos + pad] == 0x00 {
                    pad += 1;
                }
                let cand_pos = pos + pad;
                if cand_pos + min_len > scan_limit || rom[cand_pos] < 0x80 {
                    break;
                }
                let Some(len) = scan_m4a_sequence_len(rom, cand_pos, base_bus_addr) else {
                    break;
                };
                let end = cand_pos + len;
                if end > scan_limit || !is_valid_m4a_gap_slice(&rom[cand_pos..end], min_len, !strictly_sandwiched) {
                    break;
                }
                new_seqs.push((cand_pos, len));
                pos = end;
            }
        } else if right_m4a {
            // Only right side is M4A: probe 4-byte-aligned candidate starts within the
            // trailing 4 KiB of the gap that decode cleanly and terminate flush (<= 3 B
            // of 0x00 alignment slack) against `ge`.
            let probe_start = ge.saturating_sub(MAX_M4A_RIGHT_PROBE).max(gs);
            let mut cand_pos = (probe_start + 3) & !3;
            while cand_pos + min_len <= ge {
                if rom[cand_pos] >= 0x80 {
                    if let Some(len) = scan_m4a_sequence_len(rom, cand_pos, base_bus_addr) {
                        let end = cand_pos + len;
                        if end <= ge
                            && ge - end <= 3
                            && rom[end..ge].iter().all(|&b| b == 0x00)
                            && is_valid_m4a_gap_slice(&rom[cand_pos..end], min_len, true)
                        {
                            new_seqs.push((cand_pos, len));
                            break;
                        }
                    }
                }
                cand_pos += 4;
            }
        }
    }

    for (start, size) in new_seqs {
        let end = start + size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 78,
                        offset: start,
                        size,
                        id: format!("m4a_seq_gap_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some("audio.m4a-sequence".to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
}

/// Zero-allocation structural dry-run validator for a BIOS LZ77 (`0x10`) stream inside a gap
/// sandwiched between (or touching) verified `compress.bios-*` entries.
///
/// Unlike the blind linear scanner, this allows slightly expanding incompressible BIOS LZ77
/// streams (`consumed <= dec_len + dec_len / 8 + 5`) inside strictly sandwiched BIOS banks.
fn validate_sandwiched_lz77_dry_run(
    slice: &[u8],
    strictly_sandwiched: bool,
    lead_pad: usize,
) -> Option<(usize, usize)> {
    if slice.len() < 12 || slice[0] != 0x10 {
        return None;
    }
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    let flush_adj = !strictly_sandwiched && lead_pad <= 3;
    let min_dec = if strictly_sandwiched {
        16
    } else if flush_adj {
        32
    } else {
        64
    };
    if !(min_dec..=AUTO_SCAN_MAX_DECOMPRESSED).contains(&dec_len) {
        return None;
    }
    let max_consumed = if strictly_sandwiched {
        dec_len.saturating_add(dec_len / 8).saturating_add(5)
    } else {
        dec_len
    };

    let mut out_len = 0usize;
    let mut pos = 4usize;
    let mut backrefs = 0usize;

    while out_len < dec_len {
        let flags = *slice.get(pos)?;
        pos += 1;
        if pos > max_consumed {
            return None;
        }
        for bit in 0..8 {
            if out_len >= dec_len {
                break;
            }
            if (flags & (0x80 >> bit)) != 0 {
                let b1 = *slice.get(pos)?;
                let b2 = *slice.get(pos + 1)?;
                pos += 2;
                let length = usize::from(b1 >> 4) + 3;
                let disp = ((usize::from(b1 & 0x0F) << 8) | usize::from(b2)) + 1;
                if disp > out_len {
                    return None;
                }
                out_len = out_len.checked_add(length)?;
                if out_len > dec_len {
                    return None;
                }
                backrefs += 1;
            } else {
                if pos >= slice.len() {
                    return None;
                }
                pos += 1;
                out_len += 1;
            }
        }
    }

    if pos > max_consumed {
        return None;
    }
    let trail_pad = slice.len().saturating_sub(pos);
    if strictly_sandwiched {
        let ok = (pos >= 16 && backrefs >= 2)
            || (pos >= 12 && backrefs >= 1 && (dec_len & 15) == 0 && trail_pad <= 3)
            || (backrefs == 0
                && dec_len >= 64
                && (dec_len & 31) == 0
                && lead_pad <= 3
                && trail_pad <= 3);
        if !ok {
            return None;
        }
    } else if flush_adj {
        if pos < 16 || backrefs < 3 || pos > dec_len {
            return None;
        }
    } else if pos < 24 || backrefs < 5 || pos > dec_len {
        return None;
    }
    Some((pos, dec_len))
}

/// Zero-allocation structural dry-run validator for a BIOS RLE (`0x30`) stream inside a gap
/// sandwiched between (or touching) verified `compress.bios-*` entries.
fn validate_sandwiched_rle_dry_run(
    slice: &[u8],
    strictly_sandwiched: bool,
    lead_pad: usize,
) -> Option<(usize, usize)> {
    if slice.len() < 12 || slice[0] != 0x30 {
        return None;
    }
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    let flush_adj = !strictly_sandwiched && lead_pad <= 3;
    let min_dec = if strictly_sandwiched || flush_adj { 32 } else { 64 };
    if !(min_dec..=AUTO_SCAN_MAX_DECOMPRESSED).contains(&dec_len) || (dec_len & 1) != 0 {
        return None;
    }

    let mut pos = 4usize;
    let mut out_len = 0usize;
    let mut rle_runs = 0usize;
    let mut packets = 0usize;
    let mut prev_short_lit = false;
    let mut prev_short_rle: Option<u8> = None;

    while out_len < dec_len {
        let flag = *slice.get(pos)?;
        pos += 1;
        packets += 1;
        if (flag & 0x80) != 0 {
            let run_len = usize::from(flag & 0x7F) + 3;
            let val = *slice.get(pos)?;
            pos += 1;
            if prev_short_rle == Some(val) {
                return None;
            }
            out_len = out_len.checked_add(run_len)?;
            if out_len > dec_len {
                return None;
            }
            prev_short_lit = false;
            prev_short_rle = if run_len < 130 { Some(val) } else { None };
            rle_runs += 1;
        } else {
            let run_len = usize::from(flag & 0x7F) + 1;
            if prev_short_lit {
                return None;
            }
            let next_pos = pos.checked_add(run_len)?;
            if next_pos > slice.len() {
                return None;
            }
            pos = next_pos;
            out_len = out_len.checked_add(run_len)?;
            if out_len > dec_len {
                return None;
            }
            prev_short_lit = run_len < 128;
            prev_short_rle = None;
        }
    }

    if strictly_sandwiched {
        if pos < 12 || rle_runs < 2 || packets < 4 || pos > dec_len {
            return None;
        }
    } else if flush_adj {
        if pos < 16 || rle_runs < 3 || packets < 5 || pos > dec_len {
            return None;
        }
    } else if pos < 24
        || rle_runs < 4
        || packets < 8
        || pos.saturating_mul(100) > dec_len.saturating_mul(90)
    {
        return None;
    }
    Some((pos, dec_len))
}

/// Scan unclaimed gaps (`>= 12 B`, up to `64 KiB` window from each touching edge) sandwiched
/// between or touching verified `compress.bios-*` entries at 1-byte alignment for BIOS LZ77
/// (`0x10`) and BIOS RLE (`0x30`) streams with full decompression verification and anti-code
/// firewall.
fn collect_sandwiched_bios_lz77_rle_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    const MIN_BIOS_GAP: usize = 12;
    const MAX_BIOS_GAP: usize = 64 * 1024;

    let is_bios_entry = |cand: &CandidateExtent| -> bool {
        cand.format_id
            .as_deref()
            .is_some_and(|f| f.starts_with("compress.bios-"))
    };

    // (scan_start, scan_end, strictly_sandwiched, left_is_bios)
    let mut target_gaps: Vec<(usize, usize, bool, bool)> = Vec::new();
    let mut prev_end = HEADER_SIZE.min(rom.len());
    let mut prev_is_bios = false;
    for (&start, &(end, ref cand)) in accepted.iter() {
        let cur_is_bios = is_bios_entry(cand);
        if start > prev_end && (prev_is_bios || cur_is_bios) {
            let sz = start - prev_end;
            if sz >= MIN_BIOS_GAP {
                if sz <= MAX_BIOS_GAP {
                    target_gaps.push((prev_end, start, prev_is_bios && cur_is_bios, prev_is_bios));
                } else {
                    if prev_is_bios {
                        let win_end = (prev_end + MAX_BIOS_GAP).min(start);
                        target_gaps.push((prev_end, win_end, false, true));
                    }
                    if cur_is_bios {
                        let win_start = start.saturating_sub(MAX_BIOS_GAP).max(prev_end);
                        target_gaps.push((win_start, start, false, false));
                    }
                }
            }
        }
        if end >= prev_end {
            prev_end = end;
            prev_is_bios = cur_is_bios;
        }
    }
    if rom.len() > prev_end && prev_is_bios {
        let sz = rom.len() - prev_end;
        if sz >= MIN_BIOS_GAP {
            let win_end = (prev_end + MAX_BIOS_GAP).min(rom.len());
            target_gaps.push((prev_end, win_end, false, true));
        }
    }

    let mut new_streams: Vec<(usize, usize, &'static str, &'static str, u8)> = Vec::new();
    for (gs, ge, strictly_sandwiched, left_is_bios) in target_gaps {
        let mut off = gs;
        // Only treat `off == gs` as flush (`lead_pad <= 3`) when the left boundary itself
        // is a verified `compress.bios-*` entry (or after we decode a stream in this gap).
        let mut last_end: Option<usize> = if left_is_bios { Some(gs) } else { None };
        while off + 12 <= ge {
            let tag = rom[off];
            let lead_pad = last_end.map_or(usize::MAX, |le| off.saturating_sub(le));
            if tag == 0x10 {
                if let Some((dry_consumed, dec_len)) =
                    validate_sandwiched_lz77_dry_run(&rom[off..ge], strictly_sandwiched, lead_pad)
                {
                    let end = off + dry_consumed;
                    if end <= ge
                        && !gba_rom::formats::contiguous_typed_banks::region_has_code_signature(
                            &rom[off..end],
                        )
                    {
                        if let Ok(outcome) = decode_lz77(&rom[off..end], AUTO_SCAN_MAX_DECOMPRESSED)
                        {
                            if outcome.consumed == dry_consumed && outcome.bytes.len() == dec_len {
                                new_streams.push((
                                    off,
                                    dry_consumed,
                                    "compress.bios-lz77",
                                    "sandwiched_lz77",
                                    67,
                                ));
                                off = end;
                                last_end = Some(end);
                                continue;
                            }
                        }
                    }
                }
            } else if tag == 0x30 {
                if let Some((dry_consumed, dec_len)) =
                    validate_sandwiched_rle_dry_run(&rom[off..ge], strictly_sandwiched, lead_pad)
                {
                    let end = off + dry_consumed;
                    if end <= ge
                        && !gba_rom::formats::contiguous_typed_banks::region_has_code_signature(
                            &rom[off..end],
                        )
                    {
                        if let Ok(outcome) = decode_rle(&rom[off..end], AUTO_SCAN_MAX_DECOMPRESSED)
                        {
                            if outcome.consumed == dry_consumed && outcome.bytes.len() == dec_len {
                                new_streams.push((
                                    off,
                                    dry_consumed,
                                    "compress.bios-rle",
                                    "sandwiched_rle",
                                    66,
                                ));
                                off = end;
                                last_end = Some(end);
                                continue;
                            }
                        }
                    }
                }
            }
            off += 1;
        }
    }

    for (start, size, format_id, prefix, priority) in new_streams {
        let end = start + size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority,
                        offset: start,
                        size,
                        id: format!("{prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(format_id.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
}

/// Bridge `128 B ..= 16 KiB` unclaimed gaps directly sandwiched between two verified
/// `audio.*` waveform/sample entries (`sandwiched_pcm8_*`) OR touching a verified `audio.*`
/// entry on at least one side (`adjacent_pcm8_*`, stricter `r1 >= 0.78` + per-block anti-code
/// firewall), including 256-byte outward edge growth into larger gaps.
#[cfg(test)]
fn collect_sandwiched_audio_pcm8_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    collect_sandwiched_audio_pcm8_in_gaps_with_ptrs(rom, ROM_BUS_BASE, &[], accepted);
}

fn collect_sandwiched_audio_pcm8_in_gaps_with_ptrs(
    rom: &[u8],
    base_bus_addr: u32,
    probe_targets: &[usize],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::contiguous_typed_banks::{
        validate_adjacent_pcm8_slice, validate_sandwiched_pcm8_slice, Pcm8Encoding,
        MAX_SANDWICHED_PCM8_BYTES, MIN_SANDWICHED_PCM8_BYTES,
    };
    const EDGE_STEP: usize = 256;

    let is_audio_sample_entry = |cand: &CandidateExtent| -> bool {
        let Some(fid) = cand.format_id.as_deref() else {
            return false;
        };
        if !fid.starts_with("audio.") {
            return false;
        }
        !matches!(
            fid,
            "audio.m4a-sequence"
                | "audio.m4a-song-table"
                | "audio.m4a-song-header"
                | "audio.m4a-voicegroup"
                | "audio.m4a-keysplit-table"
                | "audio.m4a-wave-ram"
        )
    };

    let is_audio_any_entry = |cand: &CandidateExtent| -> bool {
        cand.format_id
            .as_deref()
            .is_some_and(|fid| fid.starts_with("audio."))
    };

    // Up to 2 convergence rounds so newly bridged audio segments can extend across
    // multi-sample banks (up to `MAX_SANDWICHED_PCM8_BYTES` = 64 KiB per segment).
    for _round in 0..2 {
        // (aligned_start, aligned_end, left_is_audio, right_is_audio, strictly_sample_sandwiched)
        let mut target_gaps: Vec<(usize, usize, bool, bool, bool)> = Vec::new();
        let mut prev_end = HEADER_SIZE.min(rom.len());
        let mut prev_is_audio = false;
        let mut prev_is_sample = false;
        for (&start, &(end, ref cand)) in accepted.iter() {
            let cur_is_audio = is_audio_any_entry(cand);
            let cur_is_sample = is_audio_sample_entry(cand);
            if (prev_is_audio || cur_is_audio) && start > prev_end {
                let aligned_start = (prev_end + 3) & !3;
                let aligned_end = start & !3;
                if aligned_end > aligned_start
                    && aligned_end - aligned_start >= MIN_SANDWICHED_PCM8_BYTES
                {
                    target_gaps.push((
                        aligned_start,
                        aligned_end,
                        prev_is_audio,
                        cur_is_audio,
                        prev_is_sample && cur_is_sample,
                    ));
                }
            }
            if end >= prev_end {
                prev_end = end;
                prev_is_audio = cur_is_audio;
                prev_is_sample = cur_is_sample;
            }
        }
        if rom.len() > prev_end && prev_is_audio {
            let aligned_start = (prev_end + 3) & !3;
            let aligned_end = rom.len() & !3;
            if aligned_end > aligned_start
                && aligned_end - aligned_start >= MIN_SANDWICHED_PCM8_BYTES
            {
                target_gaps.push((aligned_start, aligned_end, true, false, false));
            }
        }

        // (start, size, is_sandwiched)
        let mut bridged: Vec<(usize, usize, bool)> = Vec::new();
        for (s, e, left_audio, right_audio, strictly_sample_sandwiched) in target_gaps {
            let sz = e - s;
            if strictly_sample_sandwiched && sz <= MAX_SANDWICHED_PCM8_BYTES {
                if validate_sandwiched_pcm8_slice(&rom[s..e], rom.len()).is_ok() {
                    bridged.push((s, sz, true));
                    continue;
                }
            } else if sz <= MAX_SANDWICHED_PCM8_BYTES
                && validate_adjacent_pcm8_slice(&rom[s..e], rom.len()).is_ok()
            {
                bridged.push((s, sz, false));
                continue;
            }

            // For larger or partially-audio gaps (>= 512 B), grow outward in 256 B chunks from
            // the touching `audio.*` edge(s) while each chunk passes PCM8 validation.
            if sz >= EDGE_STEP * 2 {
                let mut left_claimed_end = s;
                if left_audio {
                    let limit = e.min(s + MAX_SANDWICHED_PCM8_BYTES);
                    let mut cur = s;
                    while cur + EDGE_STEP <= limit {
                        let chunk = &rom[cur..cur + EDGE_STEP];
                        let ok = if strictly_sample_sandwiched {
                            validate_sandwiched_pcm8_slice(chunk, rom.len()).is_ok()
                        } else {
                            validate_adjacent_pcm8_slice(chunk, rom.len()).is_ok()
                        };
                        if ok {
                            cur += EDGE_STEP;
                        } else {
                            break;
                        }
                    }
                    if cur > s {
                        let whole_ok = if strictly_sample_sandwiched {
                            validate_sandwiched_pcm8_slice(&rom[s..cur], rom.len()).is_ok()
                        } else {
                            validate_adjacent_pcm8_slice(&rom[s..cur], rom.len()).is_ok()
                        };
                        if whole_ok {
                            bridged.push((s, cur - s, strictly_sample_sandwiched));
                            left_claimed_end = cur;
                        }
                    }
                }
                if right_audio && e.saturating_sub(left_claimed_end) >= EDGE_STEP {
                    let limit = left_claimed_end.max(e.saturating_sub(MAX_SANDWICHED_PCM8_BYTES));
                    let mut cur = e;
                    while cur >= limit + EDGE_STEP {
                        let chunk = &rom[cur - EDGE_STEP..cur];
                        let ok = if strictly_sample_sandwiched {
                            validate_sandwiched_pcm8_slice(chunk, rom.len()).is_ok()
                        } else {
                            validate_adjacent_pcm8_slice(chunk, rom.len()).is_ok()
                        };
                        if ok {
                            cur -= EDGE_STEP;
                        } else {
                            break;
                        }
                    }
                    if cur < e {
                        let whole_ok = if strictly_sample_sandwiched {
                            validate_sandwiched_pcm8_slice(&rom[cur..e], rom.len()).is_ok()
                        } else {
                            validate_adjacent_pcm8_slice(&rom[cur..e], rom.len()).is_ok()
                        };
                        if whole_ok {
                            bridged.push((cur, e - cur, strictly_sample_sandwiched));
                        }
                    }
                }
            }
        }

        let mut inserted_any = false;
        for (start, size, is_sandwiched) in bridged {
            let end = start + size;
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                let id = if is_sandwiched {
                    format!("sandwiched_pcm8_{start:08x}")
                } else {
                    format!("adjacent_pcm8_{start:08x}")
                };
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 44,
                            offset: start,
                            size,
                            id,
                            status: AssetStatus::Identified,
                            format_id: Some(FORMAT_ID_AUDIO_PCM8_POOL.to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
                inserted_any = true;
            }
        }
        if !inserted_any {
            break;
        }
    }

    // Pointer-anchored signed PCM8 waveform recovery (`>= 512 B`, 4-byte aligned):
    // recovers isolated ROM-pointer-referenced signed PCM8 SFX/voice samples that do not
    // touch an already-detected `audio.*` entry, while rejecting 16-bit LE tables, leading
    // zero padding, and 8bpp graphics neighbors.
    let chunk_is_clean_ptr_pcm8 = |blk: &[u8]| -> bool {
        if validate_adjacent_pcm8_slice(blk, rom.len()) != Ok(Pcm8Encoding::Signed) {
            return false;
        }
        // Reject sparse / zero-padded blocks (> 25% zeros or > 60% zeros in first 32 B)
        let zeros = blk.iter().filter(|&&b| b == 0).count();
        if zeros * 4 > blk.len() {
            return false;
        }
        let head_zeros = blk[..blk.len().min(32)].iter().filter(|&&b| b == 0).count();
        if head_zeros >= 20 {
            return false;
        }
        // Reject 16-bit LE tables where odd (high) bytes are heavily concentrated in 0x00..=0x07
        let mut even_small = 0usize;
        let mut odd_small = 0usize;
        for pair in blk.as_chunks::<2>().0 {
            if pair[0] <= 0x07 {
                even_small += 1;
            }
            if pair[1] <= 0x07 {
                odd_small += 1;
            }
        }
        let pairs = blk.len() / 2;
        if odd_small * 100 >= pairs * 40 && odd_small > even_small.saturating_mul(2) {
            return false;
        }
        true
    };
    if base_bus_addr == ROM_BUS_BASE && !probe_targets.is_empty() {
        let mut ptr_bridged: Vec<(usize, usize)> = Vec::new();
        let gaps = unclaimed_gaps(rom.len(), accepted, EDGE_STEP * 2);
        for (gs, ge) in gaps {
            // Skip gaps directly sandwiched between graphics entries to avoid 8bpp gradient FPs.
            let prev_is_gfx = accepted
                .range(..=gs)
                .next_back()
                .is_some_and(|(_, (_, ext))| {
                    ext.format_id
                        .as_deref()
                        .is_some_and(|f| f.starts_with("gfx."))
                });
            let next_is_gfx = accepted
                .range(ge..)
                .next()
                .is_some_and(|(_, (_, ext))| {
                    ext.format_id
                        .as_deref()
                        .is_some_and(|f| f.starts_with("gfx."))
                });
            if prev_is_gfx && next_is_gfx {
                continue;
            }
            let lo = probe_targets.partition_point(|&pt| pt < gs);
            let mut cursor = gs;
            for &pt in &probe_targets[lo..] {
                if pt + EDGE_STEP * 2 > ge {
                    break;
                }
                if pt < cursor || (pt & 3) != 0 || pt < 0x1000 {
                    continue;
                }
                if !chunk_is_clean_ptr_pcm8(&rom[pt..pt + EDGE_STEP])
                    || !chunk_is_clean_ptr_pcm8(&rom[pt + EDGE_STEP..pt + EDGE_STEP * 2])
                {
                    continue;
                }
                let limit = ge.min(pt + MAX_SANDWICHED_PCM8_BYTES);
                let mut cur = pt + EDGE_STEP * 2;
                while cur + EDGE_STEP <= limit && chunk_is_clean_ptr_pcm8(&rom[cur..cur + EDGE_STEP])
                {
                    cur += EDGE_STEP;
                }
                if cur - pt >= EDGE_STEP * 2
                    && validate_adjacent_pcm8_slice(&rom[pt..cur], rom.len())
                        == Ok(Pcm8Encoding::Signed)
                {
                    ptr_bridged.push((pt, cur - pt));
                    cursor = cur;
                }
            }
        }
        for (start, size) in ptr_bridged {
            let end = start + size;
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 44,
                            offset: start,
                            size,
                            id: format!("adjacent_pcm8_{start:08x}"),
                            status: AssetStatus::Identified,
                            format_id: Some(FORMAT_ID_AUDIO_PCM8_POOL.to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
            }
        }
    }
}

/// Scan unclaimed ROM gaps for standalone contiguous string banks
/// (`text.gba-string-bank`), raw 8-bit PCM wave pools (`audio.gba-pcm8-pool`),
/// and fixed-stride record tables (`rom.data-table`).
fn collect_contiguous_typed_banks_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::contiguous_typed_banks::{
        scan_contiguous_data_tables_in_range, scan_contiguous_pcm8_pools_in_range,
        scan_contiguous_string_banks_in_range, MIN_PCM8_POOL_BYTES, MIN_PTR_TABLE_BYTES,
        MIN_STRING_BANK_BYTES,
    };

    // Pass 1: Contiguous ASCII / Shift-JIS string banks (`text.gba-string-bank`, prio 46)
    let text_gaps = unclaimed_gaps(rom.len(), accepted, MIN_STRING_BANK_BYTES);
    let mut text_extents = Vec::new();
    for (gs, ge) in text_gaps {
        for bank in scan_contiguous_string_banks_in_range(rom, gs, ge) {
            text_extents.push(bank);
        }
    }
    for bank in text_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 46,
                        offset: start,
                        size: bank.size,
                        id: format!("text_bank_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_TEXT_STRING_BANK.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 2: Contiguous raw PCM8 audio wave pools (`audio.gba-pcm8-pool`, prio 44)
    let pcm_gaps = unclaimed_gaps(rom.len(), accepted, MIN_PCM8_POOL_BYTES);
    let mut pcm_extents = Vec::new();
    for (gs, ge) in pcm_gaps {
        for pool in scan_contiguous_pcm8_pools_in_range(rom, gs, ge) {
            pcm_extents.push(pool);
        }
    }
    for pool in pcm_extents {
        let start = pool.offset;
        let end = start + pool.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 44,
                        offset: start,
                        size: pool.size,
                        id: format!("pcm8_pool_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_AUDIO_PCM8_POOL.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 3: Unclaimed fixed-stride record tables & standalone pointer tables (`rom.data-table`, prio 42)
    let table_gaps = unclaimed_gaps(rom.len(), accepted, MIN_PTR_TABLE_BYTES);
    let mut table_extents = Vec::new();
    for (gs, ge) in table_gaps {
        for tbl in scan_contiguous_data_tables_in_range(rom, gs, ge) {
            table_extents.push(tbl);
        }
    }
    for tbl in table_extents {
        let start = tbl.offset;
        let end = start + tbl.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 42,
                        offset: start,
                        size: tbl.size,
                        id: format!("data_table_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_ROM_DATA_TABLE.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
}

/// Goal-95 G2: Scan remaining unclaimed ROM gaps (after all specialized, codec,
/// audio, PPU, D1, and D3 scanners, right before padding at priority 40) for
/// contiguous BG screenblock tilemaps (`gfx.gba-tilemap`), 8bpp tilesets / Mode-4
/// bitmaps (`gfx.gba-tiles-8bpp`), and 4bpp tilesets (`gfx.gba-tiles-4bpp`).
fn collect_contiguous_gfx_banks_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::contiguous_gfx_banks::{
        scan_contiguous_bitmaps_rgb555_in_range, scan_contiguous_fonts_1bpp_in_range,
        scan_contiguous_tilemaps_in_range, scan_contiguous_tiles_4bpp_in_range,
        scan_contiguous_tiles_8bpp_in_range, MIN_BITMAP_RGB555_BYTES, MIN_FONT_1BPP_BANK_BYTES,
        MIN_TILEMAP_BYTES, MIN_TILES_4BPP_BYTES, MIN_TILES_8BPP_BYTES,
    };

    // Pass 1: Contiguous GBA BG screenblock tilemap banks (`gfx.gba-tilemap`, prio 41)
    let tm_gaps = unclaimed_gaps(rom.len(), accepted, MIN_TILEMAP_BYTES);
    let mut tm_extents = Vec::new();
    for (gs, ge) in tm_gaps {
        for tm in scan_contiguous_tilemaps_in_range(rom, gs, ge) {
            tm_extents.push(tm);
        }
    }
    for tm in tm_extents {
        let start = tm.offset;
        let end = start + tm.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: tm.size,
                        id: format!("contig_tilemap_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILEMAP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 2: Contiguous 8bpp tileset / Mode-4 bitmap banks (`gfx.gba-tiles-8bpp`, prio 41)
    let t8_gaps = unclaimed_gaps(rom.len(), accepted, MIN_TILES_8BPP_BYTES);
    let mut t8_extents = Vec::new();
    for (gs, ge) in t8_gaps {
        for bank in scan_contiguous_tiles_8bpp_in_range(rom, gs, ge) {
            t8_extents.push(bank);
        }
    }
    for bank in t8_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: bank.size,
                        id: format!("contig_tiles8_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILES_8BPP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 3: Contiguous 4bpp tileset banks (`gfx.gba-tiles-4bpp`, prio 41)
    let t4_gaps = unclaimed_gaps(rom.len(), accepted, MIN_TILES_4BPP_BYTES);
    let mut t4_extents = Vec::new();
    for (gs, ge) in t4_gaps {
        for bank in scan_contiguous_tiles_4bpp_in_range(rom, gs, ge) {
            t4_extents.push(bank);
        }
    }
    for bank in t4_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: bank.size,
                        id: format!("contig_tiles4_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILES_4BPP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
    // Pass 4: Contiguous 15-bit RGB555 direct-color bitmap banks (`gfx.gba-bitmap-rgb555`, prio 41)
    let bmp_gaps = unclaimed_gaps(rom.len(), accepted, MIN_BITMAP_RGB555_BYTES);
    let mut bmp_extents = Vec::new();
    for (gs, ge) in bmp_gaps {
        for bank in scan_contiguous_bitmaps_rgb555_in_range(rom, gs, ge) {
            bmp_extents.push(bank);
        }
    }
    for bank in bmp_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: bank.size,
                        id: format!("contig_bmp555_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_BITMAP_RGB555.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
    // Pass 5: Contiguous 1bpp bitmap font banks (`gfx.gba-font-1bpp`, prio 41)
    let f1_gaps = unclaimed_gaps(rom.len(), accepted, MIN_FONT_1BPP_BANK_BYTES);
    let mut f1_extents = Vec::new();
    for (gs, ge) in f1_gaps {
        for bank in scan_contiguous_fonts_1bpp_in_range(rom, gs, ge) {
            f1_extents.push(bank);
        }
    }
    for bank in f1_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: bank.size,
                        id: format!("contig_font1bpp_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_FONT_1BPP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
}

/// Goal-95 Wave I2: Scan remaining unclaimed ROM gaps (strictly after G2 at prio 41
/// and before padding at prio 40) for low-entropy structured data:
/// pointer-bearing & low-entropy fixed-stride tables (`rom.data-table`), sparse
/// 16-bit GBA screenblock tilemaps (`gfx.gba-tilemap`), low-color / sparse 8bpp &
/// 4bpp tile sheets (`gfx.gba-tiles-8bpp`, `gfx.gba-tiles-4bpp`), and standalone
/// 1bpp bitmap fonts (`gfx.gba-font-1bpp`).
fn collect_low_entropy_struct_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::low_entropy_struct::{
        scan_2d_metatile_grids_in_range, scan_low_entropy_fonts_1bpp_in_range,
        scan_low_entropy_pointer_tables_in_range, scan_low_entropy_record_and_lut_tables_in_range,
        scan_low_entropy_tilemaps_in_range, scan_low_entropy_tiles_4bpp_in_range,
        scan_low_entropy_tiles_8bpp_in_range, scan_solid_color_tile_blocks_in_range,
        scan_uniform_tilemaps_in_range, MetatileGridKind, SolidTileKind, MIN_LE_FONT_1BPP_BYTES,
        MIN_LE_PTR_TABLE_BYTES, MIN_LE_TILEMAP_BYTES, MIN_LE_TILES_4BPP_BYTES,
        MIN_LE_TILES_8BPP_BYTES, MIN_METATILE_GRID_2D_BYTES, MIN_SOLID_TILE_BYTES,
        MIN_UNIFORM_TILEMAP_BYTES,
    };

    // Pass 1: Pointer-bearing fixed-stride & mixed-stride struct tables (`rom.data-table`, prio 41)
    let ptr_gaps = unclaimed_gaps(rom.len(), accepted, MIN_LE_PTR_TABLE_BYTES);
    let mut ptr_extents = Vec::new();
    for (gs, ge) in ptr_gaps {
        for tbl in scan_low_entropy_pointer_tables_in_range(rom, gs, ge) {
            ptr_extents.push(tbl);
        }
    }
    for tbl in ptr_extents {
        let start = tbl.offset;
        let end = start + tbl.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: tbl.size,
                        id: format!("le_table_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_ROM_DATA_TABLE.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 2: Sparse / low-entropy 16-bit GBA screenblock tilemaps (`gfx.gba-tilemap`, prio 41)
    let tm_gaps = unclaimed_gaps(rom.len(), accepted, MIN_LE_TILEMAP_BYTES);
    let mut tm_extents = Vec::new();
    for (gs, ge) in tm_gaps {
        for tm in scan_low_entropy_tilemaps_in_range(rom, gs, ge) {
            tm_extents.push(tm);
        }
    }
    for tm in tm_extents {
        let start = tm.offset;
        let end = start + tm.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: tm.size,
                        id: format!("le_tilemap_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILEMAP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 3: Low-color / sparse 8bpp tile sheets & Mode-4 bitmaps (`gfx.gba-tiles-8bpp`, prio 41)
    let t8_gaps = unclaimed_gaps(rom.len(), accepted, MIN_LE_TILES_8BPP_BYTES);
    let mut t8_extents = Vec::new();
    for (gs, ge) in t8_gaps {
        for bank in scan_low_entropy_tiles_8bpp_in_range(rom, gs, ge) {
            t8_extents.push(bank);
        }
    }
    for bank in t8_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: bank.size,
                        id: format!("le_tiles8_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILES_8BPP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 4: Low-color / sparse / 2-color 4bpp tile sheets & fonts (`gfx.gba-tiles-4bpp`, prio 41)
    let t4_gaps = unclaimed_gaps(rom.len(), accepted, MIN_LE_TILES_4BPP_BYTES);
    let mut t4_extents = Vec::new();
    for (gs, ge) in t4_gaps {
        for bank in scan_low_entropy_tiles_4bpp_in_range(rom, gs, ge) {
            t4_extents.push(bank);
        }
    }
    for bank in t4_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: bank.size,
                        id: format!("le_tiles4_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILES_4BPP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 5: Standalone 1bpp bitmap fonts (`gfx.gba-font-1bpp`, prio 41)
    let f1_gaps = unclaimed_gaps(rom.len(), accepted, MIN_LE_FONT_1BPP_BYTES);
    let mut f1_extents = Vec::new();
    for (gs, ge) in f1_gaps {
        for font in scan_low_entropy_fonts_1bpp_in_range(rom, gs, ge) {
            f1_extents.push(font);
        }
    }
    for font in f1_extents {
        let start = font.offset;
        let end = start + font.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: font.size,
                        id: format!("le_font1bpp_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_FONT_1BPP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 6: Non-pointer low-entropy fixed-stride record tables & 16-bit/32-bit smooth LUTs (`rom.data-table`, prio 41)
    let rec_gaps = unclaimed_gaps(rom.len(), accepted, MIN_LE_PTR_TABLE_BYTES);
    let mut rec_extents = Vec::new();
    for (gs, ge) in rec_gaps {
        for tbl in scan_low_entropy_record_and_lut_tables_in_range(rom, gs, ge) {
            rec_extents.push(tbl);
        }
    }
    for tbl in rec_extents {
        let start = tbl.offset;
        let end = start + tbl.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: tbl.size,
                        id: format!("le_table_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_ROM_DATA_TABLE.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 7: 8-bit & 16-bit 2D level metatile / collision grids (`rom.data-table` / `gfx.gba-tilemap`, prio 41)
    let grid_gaps = unclaimed_gaps(rom.len(), accepted, MIN_METATILE_GRID_2D_BYTES);
    let mut grid_extents = Vec::new();
    for (gs, ge) in grid_gaps {
        for g in scan_2d_metatile_grids_in_range(rom, gs, ge) {
            grid_extents.push(g);
        }
    }
    for g in grid_extents {
        let start = g.offset;
        let end = start + g.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            let (id_prefix, fmt_id) = match g.kind {
                MetatileGridKind::Grid16BitTilemap => ("grid2d_tm", FORMAT_ID_GFX_TILEMAP),
                MetatileGridKind::Grid8Bit | MetatileGridKind::Grid16BitTable => {
                    ("grid2d_tbl", FORMAT_ID_ROM_DATA_TABLE)
                }
            };
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: g.size,
                        id: format!("{id_prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(fmt_id.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 8: Validated uniform / repeating 16-bit screenblock tilemaps (`gfx.gba-tilemap`, prio 41)
    let is_gfx_neighbor = |ext: &CandidateExtent| -> bool {
        matches!(
            ext.format_id.as_deref(),
            Some(FORMAT_ID_GFX_TILEMAP | FORMAT_ID_GFX_TILES_4BPP | FORMAT_ID_GFX_TILES_8BPP)
        )
    };
    let utm_gaps = unclaimed_gaps(rom.len(), accepted, MIN_UNIFORM_TILEMAP_BYTES);
    let mut utm_extents = Vec::new();
    for (gs, ge) in utm_gaps {
        let adj_start = accepted
            .range(..=gs)
            .next_back()
            .is_some_and(|(_, (prev_end, ext))| {
                *prev_end <= gs && gs - *prev_end <= 16 && is_gfx_neighbor(ext)
            });
        let adj_end = accepted
            .range(ge..)
            .next()
            .is_some_and(|(&next_start, (_, ext))| {
                next_start >= ge && next_start - ge <= 16 && is_gfx_neighbor(ext)
            });
        for utm in scan_uniform_tilemaps_in_range(rom, gs, ge, adj_start, adj_end) {
            utm_extents.push(utm);
        }
    }
    for utm in utm_extents {
        let start = utm.offset;
        let end = start + utm.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: utm.size,
                        id: format!("uniform_tm_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILEMAP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 9: Adjacency-validated solid-color non-zero 4bpp/8bpp tile blocks (`b1a`, prio 41)
    // ONLY emitted when directly adjacent (<= 32 B) to a verified `gfx.gba-tiles-4bpp` or `gfx.gba-tiles-8bpp`.
    let solid_gaps = unclaimed_gaps(rom.len(), accepted, MIN_SOLID_TILE_BYTES);
    let mut solid_extents = Vec::new();
    for (gs, ge) in solid_gaps {
        let prev_fmt = accepted
            .range(..=gs)
            .next_back()
            .filter(|(_, (prev_end, _))| *prev_end <= gs && gs - *prev_end <= 32)
            .and_then(|(_, (_, ext))| ext.format_id.as_deref());
        let next_fmt = accepted
            .range(ge..)
            .next()
            .filter(|(&next_start, _)| next_start >= ge && next_start - ge <= 32)
            .and_then(|(_, (_, ext))| ext.format_id.as_deref());
        let adj_s4 = prev_fmt == Some(FORMAT_ID_GFX_TILES_4BPP);
        let adj_e4 = next_fmt == Some(FORMAT_ID_GFX_TILES_4BPP);
        let adj_s8 = prev_fmt == Some(FORMAT_ID_GFX_TILES_8BPP);
        let adj_e8 = next_fmt == Some(FORMAT_ID_GFX_TILES_8BPP);
        for blk in scan_solid_color_tile_blocks_in_range(
            rom, gs, ge, adj_s4, adj_e4, adj_s8, adj_e8,
        ) {
            solid_extents.push(blk);
        }
    }
    for blk in solid_extents {
        let start = blk.offset;
        let end = start + blk.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            let (id_prefix, fmt_id) = match blk.kind {
                SolidTileKind::Tiles4bpp => ("solid_tiles4", FORMAT_ID_GFX_TILES_4BPP),
                SolidTileKind::Tiles8bpp => ("solid_tiles8", FORMAT_ID_GFX_TILES_8BPP),
            };
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: blk.size,
                        id: format!("{id_prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(fmt_id.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
}

/// Goal-95 Wave X3: Post-`7h2` validated `b1a`/`b1b` pass over remaining unclaimed gaps:
/// 1. Padded 256-color RGB555 palette tails (`>= 256 B` immediately following a `32..=480 B` `gfx.gba-palette`)
/// 2. Adjacency-validated (`<= 64 B` to any `gfx.*`) & pointer-anchored uniform 16-bit screenblocks (`gfx.gba-tilemap`)
/// 3. Adjacency-validated (`<= 64 B` to `gfx.*`) & pointer-anchored solid-color 4bpp/8bpp tile blocks (`b1a`)
/// 4. Uniform 4-byte repeating `rom.pointer-table` (`0x08xxxxxx`) and `rom.data-table` runs (`b1b`).
fn collect_b1_gfx_and_table_runs_in_gaps(
    rom: &[u8],
    base_bus_addr: u32,
    probe_targets: &[usize],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::low_entropy_struct::{
        scan_pointer_anchored_solid_tiles_in_range, scan_solid_color_tile_blocks_in_range,
        scan_uniform_4byte_runs_in_range, scan_uniform_tilemaps_with_ptrs_in_range, SolidTileKind,
        Uniform4ByteRunKind, MIN_SOLID_TILE_BYTES, MIN_UNIFORM_TILEMAP_BYTES,
    };

    let ptr_set: HashSet<usize> = if base_bus_addr == ROM_BUS_BASE {
        probe_targets.iter().copied().collect()
    } else {
        HashSet::new()
    };

    let is_any_gfx = |ext: &CandidateExtent| -> bool {
        ext.format_id
            .as_deref()
            .is_some_and(|f| f.starts_with("gfx."))
    };
    let is_tbl_or_gfx = |ext: &CandidateExtent| -> bool {
        matches!(
            ext.format_id.as_deref(),
            Some(FORMAT_ID_ROM_DATA_TABLE | FORMAT_ID_POINTER_TABLE)
        ) || is_any_gfx(ext)
    };

    // 1. Padded 256-color RGB555 palette tails (`32..=480 B` palette + constant RGB555 tail up to 512 B).
    let pal_gaps = unclaimed_gaps(rom.len(), accepted, 256);
    let mut pal_tails: Vec<(usize, usize)> = Vec::new();
    for (gs, ge) in pal_gaps {
        if gs < 0x1000 || (gs & 1) != 0 {
            continue;
        }
        let Some((_, &(prev_end, ref prev_ext))) = accepted.range(..=gs).next_back() else {
            continue;
        };
        if prev_end != gs || prev_ext.format_id.as_deref() != Some("gfx.gba-palette") {
            continue;
        }
        if prev_ext.size < 32 || prev_ext.size > 480 || !prev_ext.size.is_multiple_of(32) {
            continue;
        }
        let max_tail = (512 - prev_ext.size).min(ge - gs);
        if max_tail < 256 || gs + 2 > ge {
            continue;
        }
        let w = u16::from_le_bytes([rom[gs], rom[gs + 1]]);
        let lo = (w & 0xFF) as u8;
        let hi = (w >> 8) as u8;
        // Valid non-black, non-constant-byte RGB555 color (bit 15 clear; includes 0x7FFF white)
        if (w & 0x8000) != 0 || w == 0x0000 || lo == hi {
            continue;
        }
        let mut run = 2usize;
        while run + 2 <= max_tail && rom[gs + run] == lo && rom[gs + run + 1] == hi {
            run += 2;
        }
        let emit_len = (run / 32) * 32;
        if emit_len >= 256 {
            pal_tails.push((gs, emit_len));
        }
    }
    for (start, size) in pal_tails {
        let end = start + size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size,
                        id: format!("pal_tail_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some("gfx.gba-palette".to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // 2. Expanded uniform 16-bit screenblocks (`<= 64 B` to any `gfx.*` or pointer-anchored).
    let utm_gaps = unclaimed_gaps(rom.len(), accepted, MIN_UNIFORM_TILEMAP_BYTES);
    let mut utm_extents = Vec::new();
    for (gs, ge) in utm_gaps {
        let adj_start = accepted
            .range(..=gs)
            .next_back()
            .is_some_and(|(_, (prev_end, ext))| {
                *prev_end <= gs && gs - *prev_end <= 64 && is_any_gfx(ext)
            });
        let adj_end = accepted
            .range(ge..)
            .next()
            .is_some_and(|(&next_start, (_, ext))| {
                next_start >= ge && next_start - ge <= 64 && is_any_gfx(ext)
            });
        for utm in scan_uniform_tilemaps_with_ptrs_in_range(
            rom,
            gs,
            ge,
            adj_start,
            adj_end,
            Some(&ptr_set),
        ) {
            utm_extents.push(utm);
        }
    }
    for utm in utm_extents {
        let start = utm.offset;
        let end = start + utm.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: utm.size,
                        id: format!("uniform_tm_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_GFX_TILEMAP.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // 3. Expanded solid-color non-`00`/`FF` 4bpp/8bpp tile blocks (`<= 64 B` to `gfx.*` or pointer-anchored).
    let solid_gaps = unclaimed_gaps(rom.len(), accepted, MIN_SOLID_TILE_BYTES);
    let mut solid_extents = Vec::new();
    for (gs, ge) in solid_gaps {
        let prev_fmt = accepted
            .range(..=gs)
            .next_back()
            .filter(|(_, (prev_end, _))| *prev_end <= gs && gs - *prev_end <= 64)
            .and_then(|(_, (_, ext))| ext.format_id.as_deref());
        let next_fmt = accepted
            .range(ge..)
            .next()
            .filter(|(&next_start, _)| next_start >= ge && next_start - ge <= 64)
            .and_then(|(_, (_, ext))| ext.format_id.as_deref());
        let is_4bpp_ctx = |f: Option<&str>| {
            matches!(
                f,
                Some(
                    FORMAT_ID_GFX_TILES_4BPP
                        | "gfx.gba-vram-bg"
                        | "gfx.gba-vram-obj"
                        | FORMAT_ID_GFX_TILEMAP
                        | "gfx.gba-palette"
                )
            )
        };
        let is_8bpp_ctx = |f: Option<&str>| {
            matches!(
                f,
                Some(
                    FORMAT_ID_GFX_TILES_8BPP
                        | "gfx.gba-vram-bg"
                        | "gfx.gba-vram-obj"
                        | FORMAT_ID_GFX_TILEMAP
                        | "gfx.gba-palette"
                )
            )
        };
        for blk in scan_solid_color_tile_blocks_in_range(
            rom,
            gs,
            ge,
            is_4bpp_ctx(prev_fmt),
            is_4bpp_ctx(next_fmt),
            is_8bpp_ctx(prev_fmt),
            is_8bpp_ctx(next_fmt),
        ) {
            solid_extents.push(blk);
        }
        for blk in scan_pointer_anchored_solid_tiles_in_range(rom, gs, ge, &ptr_set) {
            solid_extents.push(blk);
        }
    }
    for blk in solid_extents {
        let start = blk.offset;
        let end = start + blk.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            let (id_prefix, fmt_id) = match blk.kind {
                SolidTileKind::Tiles4bpp => ("solid_tiles4", FORMAT_ID_GFX_TILES_4BPP),
                SolidTileKind::Tiles8bpp => ("solid_tiles8", FORMAT_ID_GFX_TILES_8BPP),
            };
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: blk.size,
                        id: format!("{id_prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(fmt_id.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // 4. Uniform 4-byte repeating `rom.pointer-table` and `rom.data-table` runs (`b1b`).
    let u4_gaps = unclaimed_gaps(rom.len(), accepted, 256);
    let mut u4_extents = Vec::new();
    for (gs, ge) in u4_gaps {
        let adj_start = accepted
            .range(..=gs)
            .next_back()
            .is_some_and(|(_, (prev_end, ext))| {
                *prev_end <= gs && gs - *prev_end <= 64 && is_tbl_or_gfx(ext)
            });
        let adj_end = accepted
            .range(ge..)
            .next()
            .is_some_and(|(&next_start, (_, ext))| {
                next_start >= ge && next_start - ge <= 64 && is_tbl_or_gfx(ext)
            });
        for run in scan_uniform_4byte_runs_in_range(
            rom,
            gs,
            ge,
            base_bus_addr == ROM_BUS_BASE,
            adj_start,
            adj_end,
            &ptr_set,
        ) {
            u4_extents.push(run);
        }
    }
    for run in u4_extents {
        let start = run.offset;
        let end = start + run.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            let (id_prefix, fmt_id, prio) = match run.kind {
                Uniform4ByteRunKind::PointerTable => ("uniform_ptr_tbl", FORMAT_ID_POINTER_TABLE, 41),
                Uniform4ByteRunKind::DataTable => ("uniform_tbl4", FORMAT_ID_ROM_DATA_TABLE, 41),
            };
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: prio,
                        offset: start,
                        size: run.size,
                        id: format!("{id_prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(fmt_id.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }
}

/// Goal-95 Wave V1 + Wave W1: Context-aware sandwiched, double-sided, single-sided adjacent,
/// and palette-anchored raw graphics / tilemap / font extender over remaining unclaimed gaps
/// (prio 41). Runs up to 2 convergence rounds so newly verified graphics can anchor immediately
/// adjacent palettes/tilemaps/tiles.
fn collect_sandwiched_gfx_in_gaps(
    rom: &[u8],
    sorted_targets: &[usize],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::sandwiched_gfx::{
        is_gfx_neighbor_format, scan_ptr_sliced_gfx_gap, scan_sandwiched_gfx_gap,
        MAX_EDGE_ANCHORED_GAP_BYTES, MAX_SAME_TYPE_BRIDGE_BYTES, MIN_SANDWICHED_GAP_BYTES,
        MIN_SANDWICHED_SCAN_OFFSET,
    };

    let min_bus = ROM_BUS_BASE + MIN_SANDWICHED_SCAN_OFFSET as u32;
    let max_bus = ROM_BUS_BASE + rom.len().min(gba_rom::MAX_ROM_SIZE) as u32;

    for round in 0..2 {
        let gaps = unclaimed_gaps(rom.len(), accepted, MIN_SANDWICHED_GAP_BYTES);
        if gaps.is_empty() {
            return;
        }

        // Collect candidate gap-start offsets (and 4B-aligned offset within +3 B) for fast
        // single-pass 0x08xxxxxx ROM pointer target detection (only needed on round 0 or for small gaps).
        let mut candidate_starts: HashSet<usize> = HashSet::new();
        for &(gs, ge) in &gaps {
            let len = ge - gs;
            if gs >= MIN_SANDWICHED_SCAN_OFFSET && len <= MAX_SAME_TYPE_BRIDGE_BYTES {
                candidate_starts.insert(gs);
                let aligned = (gs + 3) & !3;
                if aligned < ge {
                    candidate_starts.insert(aligned);
                }
            }
        }

        let mut ptr_targeted_starts: HashSet<usize> = HashSet::new();
        if round == 0 && !candidate_starts.is_empty() {
            for &wb in rom.as_chunks::<4>().0 {
                let v = u32::from_le_bytes(wb);
                if v >= min_bus && v < max_bus {
                    let off = (v - ROM_BUS_BASE) as usize;
                    if candidate_starts.contains(&off) {
                        ptr_targeted_starts.insert(off);
                    }
                }
            }
        }

        let mut recovered = Vec::new();
        for (gs, ge) in gaps {
            let len = ge - gs;
            if gs < MIN_SANDWICHED_SCAN_OFFSET || len > MAX_EDGE_ANCHORED_GAP_BYTES {
                continue;
            }
            let prev_fmt = accepted
                .range(..=gs)
                .next_back()
                .filter(|(_, (prev_end, _))| *prev_end <= gs && gs - *prev_end <= 32)
                .and_then(|(_, (_, ext))| ext.format_id.as_deref());
            let next_fmt = accepted
                .range(ge..)
                .next()
                .filter(|(&next_start, _)| next_start >= ge && next_start - ge <= 32)
                .and_then(|(_, (_, ext))| ext.format_id.as_deref());

            let has_gfx_neighbor = prev_fmt.is_some_and(is_gfx_neighbor_format)
                || next_fmt.is_some_and(is_gfx_neighbor_format);
            if len > MAX_SAME_TYPE_BRIDGE_BYTES && !has_gfx_neighbor {
                continue;
            }

            let aligned = (gs + 3) & !3;
            let ptr_targeted = ptr_targeted_starts.contains(&gs)
                || (aligned < ge && ptr_targeted_starts.contains(&aligned));

            for ext in scan_sandwiched_gfx_gap(rom, gs, ge, prev_fmt, next_fmt, ptr_targeted) {
                recovered.push(ext);
            }
        }

        if recovered.is_empty() {
            break;
        }

        let mut inserted_any = false;
        for ext in recovered {
            let start = ext.offset;
            let end = start + ext.size;
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 41,
                            offset: start,
                            size: ext.size,
                            id: format!("{}_{start:08x}", ext.kind.id_prefix()),
                            status: AssetStatus::Identified,
                            format_id: Some(ext.kind.format_id().to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
                inserted_any = true;
            }
        }

        if !inserted_any {
            break;
        }
    }

    // Wave X2: Interior pointer-sliced raw graphics / tilemaps / palettes / bitmaps (`32 B ..= 8 KiB`)
    // across all remaining unclaimed gaps using sorted 4-byte-aligned `0x08/0x09xxxxxx` pointer targets.
    let ptr_gfx_gaps = unclaimed_gaps(rom.len(), accepted, MIN_SANDWICHED_GAP_BYTES);
    if !ptr_gfx_gaps.is_empty() && !sorted_targets.is_empty() {
        let mut ptr_recovered = Vec::new();
        for (gs, ge) in ptr_gfx_gaps {
            for ext in scan_ptr_sliced_gfx_gap(rom, gs, ge, sorted_targets) {
                ptr_recovered.push(ext);
            }
        }
        for ext in ptr_recovered {
            let start = ext.offset;
            let end = start + ext.size;
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 41,
                            offset: start,
                            size: ext.size,
                            id: format!("ptr_{}_{start:08x}", ext.kind.id_prefix()),
                            status: AssetStatus::Identified,
                            format_id: Some(ext.kind.format_id().to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
            }
        }
    }
}

/// Goal-95 Wave V2 (Lever 2 + Lever 4):
/// 1. Pointer-indexed custom `.tbl` text pools (`text.gba-string-bank`, prio 42).
/// 2. Unaligned pointer-bearing script/bytecode/struct banks (`rom.data-table`, prio 42).
/// 3. Same-type sandwiched `rom.data-table` gap bridging (`rom.data-table`, prio 41).
/// 4. Same-type sandwiched `text.gba-string-bank`/`text.gba-string-pool` gap bridging
///    (`text.gba-string-bank`, prio 41).
fn collect_unaligned_scripts_and_text_in_gaps(
    rom: &[u8],
    sorted_targets: &[usize],
    ptr_bitset: &[u64],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::unaligned_scripts_and_text::{
        extend_data_table_edge, extend_text_edge, is_rom_ptr_target, scan_b4_tables_in_large_gap,
        scan_pointer_indexed_custom_tbl_text, scan_ptr_sliced_tables_and_text_in_gap,
        scan_unaligned_ptr_scripts_in_range, validate_adjacent_data_table_gap,
        validate_adjacent_text_gap, validate_b4_small_int_table_gap,
        validate_custom_tbl_text_slice, validate_ptr_anchored_data_table_gap,
        validate_standalone_b4_table_gap, MAX_B4_SMALL_INT_TABLE_BYTES,
        MAX_SANDWICHED_DATA_TABLE_BYTES, MAX_SANDWICHED_TEXT_BYTES, MIN_B4_SMALL_INT_TABLE_BYTES,
        MIN_CUSTOM_TBL_TEXT_BYTES, MIN_SANDWICHED_DATA_TABLE_BYTES, MIN_SANDWICHED_TEXT_BYTES,
        MIN_UNALIGNED_PTR_SCRIPT_BYTES,
    };

    // Pass 1: Pointer/offset-indexed custom `.tbl` text pools (`text.gba-string-bank`, prio 42).
    let custom_pools = scan_pointer_indexed_custom_tbl_text(rom);
    if !custom_pools.is_empty() {
        let gaps = unclaimed_gaps(rom.len(), accepted, MIN_CUSTOM_TBL_TEXT_BYTES);
        let mut to_insert: Vec<(usize, usize)> = Vec::new();
        for pool in custom_pools {
            let ps = pool.offset;
            let pe = pool.offset + pool.size;
            if pe > rom.len() {
                continue;
            }
            if !overlaps_existing(accepted, ps, pe) {
                to_insert.push((ps, pe));
            } else {
                // Clip to unclaimed gaps so we never overlap higher-priority assets while still
                // recovering the unclaimed portion of a pointer-indexed dialogue bank.
                for &(gs, ge) in &gaps {
                    if ge <= ps {
                        continue;
                    }
                    if gs >= pe {
                        break;
                    }
                    let cs = gs.max(ps);
                    let ce = ge.min(pe);
                    if ce > cs
                        && ce - cs >= MIN_CUSTOM_TBL_TEXT_BYTES
                        && validate_custom_tbl_text_slice(&rom[cs..ce]).is_ok()
                    {
                        to_insert.push((cs, ce));
                    }
                }
            }
        }
        for (start, end) in to_insert {
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 42,
                            offset: start,
                            size: end - start,
                            id: format!("custom_tbl_text_{start:08x}"),
                            status: AssetStatus::Identified,
                            format_id: Some(FORMAT_ID_TEXT_STRING_BANK.to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
            }
        }
    }

    // Pass 2: Unaligned pointer-bearing script / bytecode / struct banks (`rom.data-table`, prio 42).
    let script_gaps = unclaimed_gaps(rom.len(), accepted, MIN_UNALIGNED_PTR_SCRIPT_BYTES);
    let mut script_extents = Vec::new();
    for (gs, ge) in script_gaps {
        for bank in scan_unaligned_ptr_scripts_in_range(rom, gs, ge) {
            script_extents.push(bank);
        }
    }
    for bank in script_extents {
        let start = bank.offset;
        let end = start + bank.size;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 42,
                        offset: start,
                        size: bank.size,
                        id: format!("ptr_script_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_ROM_DATA_TABLE.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 3: Sandwiched & single-sided adjacent `rom.data-table` gap bridging (64 B ..= 8 KiB)
    // plus windowed edge-extension (up to 16 KiB) into larger gaps touching a verified data table.
    let sw_dt_gaps = unclaimed_gaps(rom.len(), accepted, MIN_SANDWICHED_DATA_TABLE_BYTES);
    let mut sw_dt_extents: Vec<(usize, usize, bool)> = Vec::new();
    for (gs, ge) in sw_dt_gaps {
        let prev_is_dt = accepted
            .range(..=gs)
            .next_back()
            .is_some_and(|(_, (prev_end, ext))| {
                *prev_end <= gs
                    && gs - *prev_end <= 16
                    && ext.format_id.as_deref() == Some(FORMAT_ID_ROM_DATA_TABLE)
            });
        let next_is_dt = accepted
            .range(ge..)
            .next()
            .is_some_and(|(&next_start, (_, ext))| {
                next_start >= ge
                    && next_start - ge <= 16
                    && ext.format_id.as_deref() == Some(FORMAT_ID_ROM_DATA_TABLE)
            });
        if !prev_is_dt && !next_is_dt {
            continue;
        }
        if ge - gs <= MAX_SANDWICHED_DATA_TABLE_BYTES + 8 {
            let is_double = prev_is_dt && next_is_dt;
            if let Some((s, len)) = validate_adjacent_data_table_gap(rom, gs, ge, is_double) {
                sw_dt_extents.push((s, len, is_double));
            }
        } else {
            let mut left_end = gs;
            if prev_is_dt {
                if let Some((s, len)) = extend_data_table_edge(rom, gs, ge, true) {
                    sw_dt_extents.push((s, len, false));
                    left_end = s + len;
                }
            }
            if next_is_dt && ge > left_end + 512 {
                if let Some((s, len)) = extend_data_table_edge(rom, left_end, ge, false) {
                    sw_dt_extents.push((s, len, false));
                }
            }
        }
    }
    for (start, len, is_double) in sw_dt_extents {
        let end = start + len;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            let prefix = if is_double { "sw_table" } else { "adj_table" };
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: len,
                        id: format!("{prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_ROM_DATA_TABLE.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 4: Sandwiched & single-sided adjacent text bank gap bridging (64 B ..= 8 KiB)
    // plus windowed edge-extension (up to 16 KiB) into larger gaps touching a verified text bank.
    let is_text_bank = |ext: &CandidateExtent| -> bool {
        matches!(
            ext.format_id.as_deref(),
            Some(
                FORMAT_ID_TEXT_STRING_BANK
                    | FORMAT_ID_TEXT_STRING_POOL
                    | FORMAT_ID_TEXT_ASCII_TABLE
                    | FORMAT_ID_TEXT_SJIS_TABLE
                    | FORMAT_ID_CAMELOT_TEXT_BANK
                    | FORMAT_ID_ALPHADREAM_DIALOGUE
                    | FORMAT_ID_BROWNIE_SJIS_SCRIPT
                    | FORMAT_ID_SRW_E0_TEXT
                    | FORMAT_ID_NINTENDO_BMG1
            )
        )
    };
    let sw_txt_gaps = unclaimed_gaps(rom.len(), accepted, MIN_SANDWICHED_TEXT_BYTES);
    let mut sw_txt_extents: Vec<(usize, usize, bool)> = Vec::new();
    for (gs, ge) in sw_txt_gaps {
        let prev_is_txt = accepted
            .range(..=gs)
            .next_back()
            .is_some_and(|(_, (prev_end, ext))| {
                *prev_end <= gs && gs - *prev_end <= 16 && is_text_bank(ext)
            });
        let next_is_txt = accepted
            .range(ge..)
            .next()
            .is_some_and(|(&next_start, (_, ext))| {
                next_start >= ge && next_start - ge <= 16 && is_text_bank(ext)
            });
        if !prev_is_txt && !next_is_txt {
            continue;
        }
        if ge - gs <= MAX_SANDWICHED_TEXT_BYTES {
            let is_double = prev_is_txt && next_is_txt;
            if let Some((s, len)) = validate_adjacent_text_gap(rom, gs, ge, is_double) {
                sw_txt_extents.push((s, len, is_double));
            }
        } else {
            let mut left_end = gs;
            if prev_is_txt {
                if let Some((s, len)) = extend_text_edge(rom, gs, ge, true) {
                    sw_txt_extents.push((s, len, false));
                    left_end = s + len;
                }
            }
            if next_is_txt && ge > left_end + 512 {
                if let Some((s, len)) = extend_text_edge(rom, left_end, ge, false) {
                    sw_txt_extents.push((s, len, false));
                }
            }
        }
    }
    for (start, len, is_double) in sw_txt_extents {
        let end = start + len;
        if end <= rom.len() && !overlaps_existing(accepted, start, end) {
            let prefix = if is_double { "sw_text" } else { "adj_text" };
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 41,
                        offset: start,
                        size: len,
                        id: format!("{prefix}_{start:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some(FORMAT_ID_TEXT_STRING_BANK.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
    }

    // Pass 5: `b4` low-entropy 16-bit/32-bit small-int/index/LUT & 0xFF-heavy sparse-mask tables
    // (64 B ..= 8 KiB when ROM-pointer-anchored or adjacent to `rom.pointer-table`/`rom.data-table`,
    // `b3d` pointer-anchored structured tables 64 B ..= 4 KiB, standalone 256 B ..= 8 KiB strict `b4`,
    // plus sliding 512 B window `b4` scan in `> 8 KiB` gaps).
    let b4_gaps = unclaimed_gaps(rom.len(), accepted, MIN_B4_SMALL_INT_TABLE_BYTES);
    if !b4_gaps.is_empty() {
        let is_table_anchor = |ext: &CandidateExtent| -> bool {
            matches!(
                ext.format_id.as_deref(),
                Some(FORMAT_ID_ROM_DATA_TABLE | FORMAT_ID_POINTER_TABLE)
            )
        };
        let mut b4_extents: Vec<(usize, usize)> = Vec::new();
        for (gs, ge) in b4_gaps {
            if ge - gs > MAX_B4_SMALL_INT_TABLE_BYTES + 8 {
                for (a, len) in scan_b4_tables_in_large_gap(rom, gs, ge) {
                    b4_extents.push((a, len));
                }
                continue;
            }
            let s = (gs.saturating_add(3)) & !3;
            let ptr_anchored = is_rom_ptr_target(ptr_bitset, s);
            let adj_anchor = if ptr_anchored {
                true
            } else {
                let prev_ok = accepted
                    .range(..=gs)
                    .next_back()
                    .is_some_and(|(_, (prev_end, ext))| {
                        *prev_end <= gs && gs - *prev_end <= 16 && is_table_anchor(ext)
                    });
                let next_ok = accepted
                    .range(ge..)
                    .next()
                    .is_some_and(|(&next_start, (_, ext))| {
                        next_start >= ge && next_start - ge <= 16 && is_table_anchor(ext)
                    });
                prev_ok || next_ok
            };

            let hit = if ptr_anchored {
                validate_b4_small_int_table_gap(rom, gs, ge)
                    .or_else(|| validate_ptr_anchored_data_table_gap(rom, gs, ge))
            } else if adj_anchor {
                validate_b4_small_int_table_gap(rom, gs, ge)
            } else {
                validate_standalone_b4_table_gap(rom, gs, ge)
            };
            if let Some((as_, len)) = hit {
                b4_extents.push((as_, len));
            }
        }
        for (start, len) in b4_extents {
            let end = start + len;
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 41,
                            offset: start,
                            size: len,
                            id: format!("ptr_b4_table_{start:08x}"),
                            status: AssetStatus::Identified,
                            format_id: Some(FORMAT_ID_ROM_DATA_TABLE.to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
            }
        }
    }

    // Pass 6 (Wave X2): Interior pointer-sliced `rom.data-table` (fixed-stride, relative-offset,
    // small-int/LUT, 0xFF-mask, pointer-bearing structs) & `text.gba-string-bank` (ASCII/Latin-1/
    // UTF-16LE/Shift-JIS) sub-spans (`64 B ..= 8 KiB`) across remaining unclaimed gaps.
    let ptr_slice_gaps = unclaimed_gaps(rom.len(), accepted, MIN_B4_SMALL_INT_TABLE_BYTES);
    if !ptr_slice_gaps.is_empty() && !sorted_targets.is_empty() {
        let mut sliced_hits: Vec<(usize, usize, bool)> = Vec::new();
        for (gs, ge) in ptr_slice_gaps {
            for hit in scan_ptr_sliced_tables_and_text_in_gap(rom, gs, ge, sorted_targets) {
                sliced_hits.push(hit);
            }
        }
        for (start, len, is_text) in sliced_hits {
            let end = start + len;
            if end <= rom.len() && !overlaps_existing(accepted, start, end) {
                let (id, fmt) = if is_text {
                    (
                        format!("ptr_slice_text_{start:08x}"),
                        FORMAT_ID_TEXT_STRING_BANK,
                    )
                } else {
                    (
                        format!("ptr_slice_table_{start:08x}"),
                        FORMAT_ID_ROM_DATA_TABLE,
                    )
                };
                accepted.insert(
                    start,
                    (
                        end,
                        CandidateExtent {
                            priority: 41,
                            offset: start,
                            size: len,
                            id,
                            status: AssetStatus::Identified,
                            format_id: Some(fmt.to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        },
                    ),
                );
            }
        }
    }
}

fn collect_tier3_codec_candidates(rom: &[u8], out: &mut Vec<CandidateExtent>) {
    // 1. `RLE!` magic-framed flag-byte RLE streams (4-byte aligned).
    let mut off = 0x100usize;
    while off + 16 <= rom.len() {
        if &rom[off..off + 4] == MAGIC_RLE_EXCL {
            if let Ok(outcome) = decode_rle_excl(&rom[off..], RLE_EXCL_MAX_OUTPUT) {
                if outcome.consumed >= 16 && !outcome.bytes.is_empty() {
                    out.push(CandidateExtent {
                        priority: 86,
                        offset: off,
                        size: outcome.consumed,
                        id: format!("rle_excl_{off:08x}"),
                        status: AssetStatus::Identified,
                        format_id: Some("compress.rle-excl".to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    });
                    off = (off + outcome.consumed + 3) & !3;
                    continue;
                }
            }
        }
        off += 4;
    }

    // 2. SGGA LZ + Huffman/Elias-gamma streams (gated by `SYSTUNPK` engine marker).
    if rom.windows(8).any(|w| w == b"SYSTUNPK") {
        let mut pos = 0x100usize;
        while pos + 16 <= rom.len() {
            let uncomp = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]])
                as usize;
            let mode = rom[pos + 4];
            if mode == 1 && (32..=SGGA_MAX_OUTPUT).contains(&uncomp) {
                if let Ok(outcome) = decode_sgga(&rom[pos..], uncomp) {
                    if outcome.bytes.len() == uncomp
                        && outcome.consumed >= 16
                        && outcome.consumed < uncomp
                    {
                        out.push(CandidateExtent {
                            priority: 85,
                            offset: pos,
                            size: outcome.consumed,
                            id: format!("sgga_{pos:08x}"),
                            status: AssetStatus::Identified,
                            format_id: Some("compress.sgga".to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        });
                        pos = (pos + outcome.consumed + 3) & !3;
                        continue;
                    }
                }
            }
            pos += 4;
        }
    }
}

fn emit_m4a_scan_candidates(
    rom: &[u8],
    base_bus_addr: u32,
    scan: &M4aEngineScan,
    out: &mut Vec<CandidateExtent>,
) {
    let tbl_size = scan
        .song_count
        .saturating_mul(8)
        .min(rom.len().saturating_sub(scan.song_table_offset));
    if tbl_size > 0 {
        out.push(CandidateExtent {
            priority: 82,
            offset: scan.song_table_offset,
            size: tbl_size,
            id: format!("m4a_song_table_{:08x}", scan.song_table_offset),
            status: AssetStatus::Identified,
            format_id: Some("audio.m4a-song-table".to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }

    emit_m4a_wavedata_pointers(rom, base_bus_addr, &scan.sample_pointers, out);

    let graph = collect_m4a_song_extents(rom, base_bus_addr, scan);
    emit_m4a_graph_extents(rom.len(), &graph, out);
}

fn emit_m4a_graph_extents(
    rom_len: usize,
    graph: &gba_sound::M4aSongGraphExtents,
    out: &mut Vec<CandidateExtent>,
) {
    for &(off, sz) in &graph.song_headers {
        push_audio_sample(out, rom_len, off, sz, "m4a_song_hdr", "audio.m4a-song-header");
    }
    for &(off, sz) in &graph.sequences {
        push_audio_sample(out, rom_len, off, sz, "m4a_seq", "audio.m4a-sequence");
    }
    for &(off, sz) in &graph.voicegroups {
        push_audio_sample(out, rom_len, off, sz, "m4a_vg", "audio.m4a-voicegroup");
    }
    for &(off, sz) in &graph.keysplit_tables {
        push_audio_sample(out, rom_len, off, sz, "m4a_ks", "audio.m4a-keysplit-table");
    }
    for &(off, sz) in &graph.wave_ram_buffers {
        push_audio_sample(out, rom_len, off, sz, "m4a_wave", "audio.m4a-wave-ram");
    }
}

fn emit_m4a_wavedata_pointers(
    rom: &[u8],
    base_bus_addr: u32,
    sample_pointers: &[u32],
    out: &mut Vec<CandidateExtent>,
) -> usize {
    const MAX_WAVEDATA_SAMPLES: usize = 16 * 1024 * 1024;
    let all_sample_offsets: HashSet<usize> = sample_pointers
        .iter()
        .filter_map(|&p| rom_ptr_to_offset_at(p, base_bus_addr, rom.len()))
        .collect();
    let mut emitted = 0usize;
    let mut seen_sample_offsets: HashSet<usize> = HashSet::new();
    for &ptr in sample_pointers {
        let Some(off) = rom_ptr_to_offset_at(ptr, base_bus_addr, rom.len()) else {
            continue;
        };
        if !seen_sample_offsets.insert(off) {
            continue;
        }
        let Ok(view) = M4aSampleView::from_wavdata_bytes(&rom[off..]) else {
            continue;
        };
        let sample_count = view.header.size as usize;
        if sample_count == 0 || sample_count > MAX_WAVEDATA_SAMPLES {
            continue;
        }
        let payload_len = if view.header.is_compressed_dpcm() {
            let exact = dpcm_exact_encoded_len(sample_count);
            let padded = dpcm_encoded_len(sample_count);
            if exact != padded {
                let exact_end = off.saturating_add(gba_sound::WAVE_HEADER_SIZE).saturating_add(exact);
                let n1 = (exact_end + 3) & !3;
                let n2 = (exact_end + 4) & !3;
                if all_sample_offsets.contains(&n1) || all_sample_offsets.contains(&n2) {
                    exact
                } else {
                    padded
                }
            } else {
                padded
            }
        } else {
            sample_count
        };
        let Some(total) = gba_sound::WAVE_HEADER_SIZE.checked_add(payload_len) else {
            continue;
        };
        if off.checked_add(total).is_some_and(|end| end <= rom.len()) {
            emitted += 1;
            out.push(CandidateExtent {
                priority: 80,
                offset: off,
                size: total,
                id: format!("m4a_sample_{off:08x}"),
                status: AssetStatus::Identified,
                format_id: Some("audio.m4a-wavedata".to_string()),
                reserved_capacity: None,
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
            });
        }
    }
    emitted
}

/// Scan a ROM (or sub-ROM at `base_bus_addr`) for chained 8-byte `(len, ptr)` and
/// 60-byte multi-slot `(len, ptr, param) × 5` unsigned 8-bit PCM sample tables.
fn collect_digital_eclipse_pcm_candidates(
    rom: &[u8],
    base_bus_addr: u32,
    out: &mut Vec<CandidateExtent>,
) {
    let rlen = rom.len();
    let max_sample_len = 0x20_0000usize;
    let mut seen_pcm: HashSet<usize> = HashSet::new();

    // Variant A: contiguous 8-byte `(len: u32, ptr: u32)` table with `0xFFFF_FFFF` empty slots
    // and exact contiguous PCM chaining (`ptr[i] + len[i] == ptr[i + 1]`).
    let mut off = 0usize;
    while off + 32 <= rlen {
        let l0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        let p0 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
        if (16..=max_sample_len).contains(&l0)
            && rom_ptr_to_offset_at(p0, base_bus_addr, rlen).is_some()
        {
            let mut cur = off;
            let mut entries: Vec<(usize, usize)> = Vec::new();
            let mut chained = 0usize;
            let mut last_end: Option<usize> = None;

            while cur + 8 <= rlen && entries.len() < 256 {
                let l_raw =
                    u32::from_le_bytes([rom[cur], rom[cur + 1], rom[cur + 2], rom[cur + 3]]);
                let p_raw =
                    u32::from_le_bytes([rom[cur + 4], rom[cur + 5], rom[cur + 6], rom[cur + 7]]);
                if l_raw == 0xFFFF_FFFF {
                    cur += 8;
                    continue;
                }
                let l = l_raw as usize;
                let Some(po) = rom_ptr_to_offset_at(p_raw, base_bus_addr, rlen) else {
                    break;
                };
                if !(16..=max_sample_len).contains(&l)
                    || po.checked_add(l).is_none_or(|end| end > rlen)
                {
                    break;
                }
                if last_end == Some(po) {
                    chained += 1;
                }
                last_end = Some(po + l);
                entries.push((po, l));
                cur += 8;
            }

            if entries.len() >= 8 && chained * 2 >= entries.len() {
                push_audio_sample(
                    out,
                    rlen,
                    off,
                    cur - off,
                    "pcm_tbl_a",
                    "audio.pcm-table",
                );
                for (po, l) in entries {
                    if seen_pcm.insert(po) {
                        push_unsigned_pcm8_sample(out, rlen, po, l, "pcm_a");
                    }
                }
                off = cur;
                continue;
            }
        }
        off += 4;
    }

    // Variant B: stride-60 tables of 5 × 12-byte `(len: u32, ptr: u32, param: u32)` slots
    // with `0xFFFF_FFFF` sentinel entries for unused slots.
    let mut off_b = 0usize;
    while off_b + 8 * 60 <= rlen {
        let l0 = u32::from_le_bytes([rom[off_b], rom[off_b + 1], rom[off_b + 2], rom[off_b + 3]]);
        let p0 =
            u32::from_le_bytes([rom[off_b + 4], rom[off_b + 5], rom[off_b + 6], rom[off_b + 7]]);
        let w4 = u32::from_le_bytes([
            rom[off_b + 16],
            rom[off_b + 17],
            rom[off_b + 18],
            rom[off_b + 19],
        ]);
        if l0 != 0xFFFF_FFFF
            && (16..=max_sample_len).contains(&(l0 as usize))
            && rom_ptr_to_offset_at(p0, base_bus_addr, rlen).is_some()
            && w4 == 0xFFFF_FFFF
        {
            let mut cur = off_b;
            let mut active_rows = 0usize;
            let mut entries: Vec<(usize, usize)> = Vec::new();
            let mut total_rows = 0usize;

            while cur + 60 <= rlen && total_rows < 256 {
                let mut row_valid = true;
                let mut row_active = false;
                let mut row_has_sentinel = false;
                let mut row_entries: Vec<(usize, usize)> = Vec::new();
                for s in 0..5 {
                    let s_off = cur + s * 12;
                    let sl = u32::from_le_bytes([
                        rom[s_off],
                        rom[s_off + 1],
                        rom[s_off + 2],
                        rom[s_off + 3],
                    ]);
                    let sp = u32::from_le_bytes([
                        rom[s_off + 4],
                        rom[s_off + 5],
                        rom[s_off + 6],
                        rom[s_off + 7],
                    ]);
                    if sl == 0xFFFF_FFFF {
                        row_has_sentinel = true;
                        continue;
                    }
                    let l = sl as usize;
                    if let Some(po) = rom_ptr_to_offset_at(sp, base_bus_addr, rlen) {
                        if (16..=max_sample_len).contains(&l)
                            && po.checked_add(l).is_some_and(|end| end <= rlen)
                        {
                            row_active = true;
                            row_entries.push((po, l));
                            continue;
                        }
                    }
                    row_valid = false;
                    break;
                }
                if !row_valid || !row_has_sentinel {
                    break;
                }
                if row_active {
                    active_rows += 1;
                    entries.extend(row_entries);
                }
                total_rows += 1;
                cur += 60;
            }

            if active_rows >= 8 {
                push_audio_sample(
                    out,
                    rlen,
                    off_b,
                    cur - off_b,
                    "pcm_tbl_b",
                    "audio.pcm-table",
                );
                for (po, l) in entries {
                    if seen_pcm.insert(po) {
                        push_unsigned_pcm8_sample(out, rlen, po, l, "pcm_b");
                    }
                }
                off_b = cur;
                continue;
            }
        }
        off_b += 4;
    }
}

fn collect_audio_candidates(rom: &[u8], base_bus_addr: u32, out: &mut Vec<CandidateExtent>) {
    if base_bus_addr != ROM_BUS_BASE {
        let has_static_m4a = if let Some(scan) = scan_m4a_engine_with_base(rom, base_bus_addr) {
            let has_songs = scan.song_count > 0;
            emit_m4a_scan_candidates(rom, base_bus_addr, &scan, out);
            has_songs
        } else {
            false
        };
        let chain_ptrs = scan_m4a_wavedata_chains(rom, base_bus_addr);
        if !chain_ptrs.is_empty() {
            emit_m4a_wavedata_pointers(rom, base_bus_addr, &chain_ptrs, out);
            if !has_static_m4a {
                let graph =
                    collect_m4a_wavedata_anchored_extents(rom, base_bus_addr, &chain_ptrs);
                emit_m4a_graph_extents(rom.len(), &graph, out);
            }
        }
        collect_digital_eclipse_pcm_candidates(rom, base_bus_addr, out);
        return;
    }

    let mut has_m4a_song_table = false;
    for engine in detect_sound_engines(rom) {
        match engine {
            DetectedSoundEngine::M4a(scan) => {
                if scan.song_count > 0 {
                    has_m4a_song_table = true;
                }
                emit_m4a_scan_candidates(rom, ROM_BUS_BASE, &scan, out);
            }
        DetectedSoundEngine::Gax(_) => {
            for s in scan_gax_soundpool(rom) {
                push_audio_sample(out, rom.len(), s.rom_offset, s.size, "gax", "audio.gax-sample");
            }
            let gax_graph = scan_gax_song_extents(rom);
            for (off, sz) in gax_graph.song_headers {
                push_audio_sample(out, rom.len(), off, sz, "gax_song_hdr", "audio.gax-song-header");
            }
            for (off, sz) in gax_graph.sequences {
                push_audio_sample(out, rom.len(), off, sz, "gax_seq", "audio.gax-sequence");
            }
            for (off, sz) in gax_graph.instrument_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "gax_inst",
                    "audio.gax-instrument-table",
                );
            }
            for (off, sz) in gax_graph.sample_tables {
                push_audio_sample(out, rom.len(), off, sz, "gax_smptbl", "audio.gax-sample-table");
            }
            for (off, sz) in gax_graph.samples {
                push_audio_sample(out, rom.len(), off, sz, "gax", "audio.gax-sample");
            }
        }
        DetectedSoundEngine::Musyx(_) => {
            for s in scan_musyx_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    16usize.saturating_add(s.size),
                    "musyx",
                    "audio.musyx-sample",
                );
            }
            // String-stripped Factor 5 MusyX builds share the 32-byte RelocBank32 container
            // (identical layout to Konami KCEH soundbanks).
            let kceh_graph = scan_kceh_bank_extents(rom);
            for (off, sz) in kceh_graph.soundbanks {
                push_audio_sample(out, rom.len(), off, sz, "kceh_bank", "audio.kceh-soundbank");
            }
            for (off, sz) in kceh_graph.sample_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "kceh_smptbl",
                    "audio.kceh-sample-table",
                );
            }
            for (off, sz) in kceh_graph.samples {
                push_audio_sample(out, rom.len(), off, sz, "konami", "audio.konami-sample");
            }
        }
        DetectedSoundEngine::EadSma(_) => {
            for s in scan_ead_sma_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    16usize.saturating_add(s.size),
                    "ead_sma",
                    "audio.ead-sma-sample",
                );
            }
        }
        DetectedSoundEngine::EngineSw(_) => {
            for s in scan_engine_sw_soundpool(rom) {
                let total_size = s
                    .sample_start_offset
                    .saturating_sub(s.rom_offset)
                    .saturating_add(s.size);
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    total_size,
                    "engine_sw",
                    "audio.engine-sw-sample",
                );
            }
            let esw_graph = scan_engine_sw_graph_extents(rom);
            for (off, sz) in esw_graph.song_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "engine_sw_songtbl",
                    "audio.engine-sw-song-table",
                );
            }
            for (off, sz) in esw_graph.pattern_pools {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "engine_sw_pat",
                    "audio.engine-sw-pattern-pool",
                );
            }
            for (off, sz) in esw_graph.songs {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "engine_sw_song",
                    "audio.engine-sw-song",
                );
            }
            for (off, sz) in esw_graph.sfx_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "engine_sw_sfxtbl",
                    "audio.engine-sw-sfx-table",
                );
            }
            for (off, sz) in esw_graph.samples {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "engine_sw",
                    "audio.engine-sw-sample",
                );
            }
        }
        DetectedSoundEngine::CosmigoSonix(_) => {
            for s in scan_sonix_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.sample_start_offset,
                    s.size,
                    "sonix",
                    "audio.sonix-sample",
                );
            }
        }
        DetectedSoundEngine::Krawall(_) => {
            let mut krawall_samples = scan_krawall_soundpool(rom);
            krawall_samples.sort_by_key(|s| s.rom_offset);
            for idx in 0..krawall_samples.len() {
                let s = &krawall_samples[idx];
                let (emit_off, emit_size) = if s.format == KrawallSampleFormat::KrawallPcm8
                    && s.rom_offset >= 18
                    && (s.bus_address as usize).saturating_sub(ROM_BUS_BASE as usize)
                        == s.rom_offset - 18
                {
                    let hdr_off = s.rom_offset - 18;
                    let payload_end = s.rom_offset.saturating_add(s.size);
                    let next_hdr_off = krawall_samples
                        .get(idx + 1)
                        .filter(|n| {
                            n.format == KrawallSampleFormat::KrawallPcm8
                                && n.rom_offset >= 18
                                && (n.bus_address as usize).saturating_sub(ROM_BUS_BASE as usize)
                                    == n.rom_offset - 18
                        })
                        .map(|n| n.rom_offset - 18)
                        .unwrap_or(rom.len());
                    let tail = if payload_end + 64 <= rom.len() && payload_end + 64 <= next_hdr_off {
                        64usize
                    } else {
                        0usize
                    };
                    (hdr_off, 18usize.saturating_add(s.size).saturating_add(tail))
                } else {
                    (s.rom_offset, s.size)
                };
                push_audio_sample(
                    out,
                    rom.len(),
                    emit_off,
                    emit_size,
                    "krawall",
                    "audio.krawall-sample",
                );
            }
            let krawall_graph = scan_krawall_song_extents(rom);
            for (off, sz) in krawall_graph.modules {
                push_audio_sample(out, rom.len(), off, sz, "krawall_mod", "audio.krawall-module");
            }
            for (off, sz) in krawall_graph.patterns {
                push_audio_sample(out, rom.len(), off, sz, "krawall_pat", "audio.krawall-pattern");
            }
            for (off, sz) in krawall_graph.sample_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "krawall_smptbl",
                    "audio.krawall-sample-table",
                );
            }
        }
        DetectedSoundEngine::Rare(_) => {
            for s in scan_rare_soundpool(rom) {
                let pcm_with_guard = s
                    .size
                    .saturating_add(1)
                    .min(rom.len().saturating_sub(s.sample_start_offset));
                push_audio_sample(
                    out,
                    rom.len(),
                    s.sample_start_offset,
                    pcm_with_guard,
                    "rare",
                    "audio.rare-sample",
                );
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    68,
                    "rare_desc",
                    "audio.rare-descriptor",
                );
            }
            for song in scan_rare_songs(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    song.header_offset,
                    20,
                    "rare_song_hdr",
                    "audio.rare-song-header",
                );
                push_audio_sample(
                    out,
                    rom.len(),
                    song.track_table_offset,
                    song.track_table_size,
                    "rare_trk_tbl",
                    "audio.rare-track-table",
                );
                for (trk_off, trk_len) in song.tracks {
                    push_audio_sample(
                        out,
                        rom.len(),
                        trk_off,
                        trk_len,
                        "rare_seq",
                        "audio.rare-sequence",
                    );
                }
            }
        }
        DetectedSoundEngine::Konami(_, _) => {
            for s in scan_konami_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    s.size,
                    "konami",
                    "audio.konami-sample",
                );
            }
            let kceh_graph = scan_kceh_bank_extents(rom);
            for (off, sz) in kceh_graph.soundbanks {
                push_audio_sample(out, rom.len(), off, sz, "kceh_bank", "audio.kceh-soundbank");
            }
            for (off, sz) in kceh_graph.sample_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "kceh_smptbl",
                    "audio.kceh-sample-table",
                );
            }
            for (off, sz) in kceh_graph.samples {
                push_audio_sample(out, rom.len(), off, sz, "konami", "audio.konami-sample");
            }
        }
        DetectedSoundEngine::LogikState(_) => {
            for s in scan_logik_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.data_offset,
                    s.size,
                    "logik",
                    "audio.logik-sample",
                );
            }
            let logik_graph = scan_logik_song_extents(rom);
            for (off, sz) in logik_graph.modules {
                push_audio_sample(out, rom.len(), off, sz, "logik_mod", "audio.logik-module");
            }
            for (off, sz) in logik_graph.sample_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "logik_smptbl",
                    "audio.logik-sample-table",
                );
            }
        }
        DetectedSoundEngine::Paragon5(_) => {
            for s in scan_paragon5_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.sample_start_offset,
                    s.size,
                    "paragon5",
                    "audio.paragon5-sample",
                );
            }
        }
        DetectedSoundEngine::Rd1(_) => {
            for s in scan_rd1_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.sample_start_offset,
                    s.size,
                    "rd1",
                    "audio.rd1-sample",
                );
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    24,
                    "rd1_desc",
                    "audio.rd1-descriptor",
                );
            }
            let midi_spans = scan_rd1_midi_spans(rom);
            let mut midi_offsets = HashSet::with_capacity(midi_spans.len());
            for (midi_off, midi_len) in midi_spans {
                midi_offsets.insert(midi_off);
                push_audio_sample(
                    out,
                    rom.len(),
                    midi_off,
                    midi_len,
                    "rd1_midi",
                    "audio.rd1-midi",
                );
            }
            for (tbl_off, tbl_len) in scan_rd1_song_table_spans(rom, &midi_offsets) {
                push_audio_sample(
                    out,
                    rom.len(),
                    tbl_off,
                    tbl_len,
                    "rd1_song_tbl",
                    "audio.rd1-song-table",
                );
            }
        }
        DetectedSoundEngine::Southpaw(_) => {
            for s in scan_southpaw_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.sample_start_offset,
                    s.size,
                    "southpaw",
                    "audio.southpaw-sample",
                );
            }
        }
        DetectedSoundEngine::Natsume(_) => {
            for s in scan_natsume_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    16usize.saturating_add(s.size),
                    "natsume",
                    "audio.natsume-sample",
                );
            }
            let nat_graph = scan_natsume_graph_extents(rom);
            for (off, sz) in nat_graph.song_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "natsume_songtbl",
                    "audio.natsume-song-table",
                );
            }
            for (off, sz) in nat_graph.sample_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "natsume_smptbl",
                    "audio.natsume-sample-table",
                );
            }
            for (off, sz) in nat_graph.song_headers {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "natsume_songhdr",
                    "audio.natsume-song-header",
                );
            }
            for (off, sz) in nat_graph.sequences {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "natsume_seq",
                    "audio.natsume-sequence",
                );
            }
        }
        DetectedSoundEngine::Delaney => {
            for s in scan_delaney_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    s.size,
                    "delaney",
                    "audio.delaney-sample",
                );
            }
            let del_graph = scan_delaney_graph_extents(rom);
            for (off, sz) in del_graph.sample_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "delaney_smptbl",
                    "audio.delaney-sample-table",
                );
            }
            for (off, sz) in del_graph.song_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "delaney_songtbl",
                    "audio.delaney-song-table",
                );
            }
            for (off, sz) in del_graph.pattern_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "delaney_pattbl",
                    "audio.delaney-pattern-table",
                );
            }
            for (off, sz) in del_graph.wave_rams {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "delaney_wave",
                    "audio.delaney-wave-ram",
                );
            }
        }
        DetectedSoundEngine::FullFat(_) => {
            for s in scan_fullfat_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    16usize.saturating_add(s.size),
                    "fullfat",
                    "audio.fullfat-sample",
                );
            }
            let ff_graph = scan_fullfat_graph_extents(rom);
            for (off, sz) in ff_graph.freq_tables {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "fullfat_freq",
                    "audio.fullfat-freq-table",
                );
            }
            for (off, sz) in ff_graph.bank_headers {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "fullfat_bank",
                    "audio.fullfat-bank-header",
                );
            }
            for (off, sz) in ff_graph.sequences {
                push_audio_sample(
                    out,
                    rom.len(),
                    off,
                    sz,
                    "fullfat_seq",
                    "audio.fullfat-sequence",
                );
            }
        }
        DetectedSoundEngine::HudsonJp => {
            for s in scan_hudson_jp_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    6usize.saturating_add(s.size),
                    "hudson_jp",
                    "audio.hudson-jp-sample",
                );
            }
        }
        DetectedSoundEngine::SkyworksHybrid(_) => {
            for s in scan_skyworks_hybrid_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    s.size,
                    "skyworks_hybrid",
                    "audio.skyworks-hybrid-sample",
                );
            }
        }
        DetectedSoundEngine::Webfoot(_) => {
            for s in scan_webfoot_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    s.size,
                    "webfoot",
                    "audio.webfoot-sample",
                );
            }
        }
        DetectedSoundEngine::SkyworksPcm(_) => {
            for s in scan_skyworks_pcm_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    s.size,
                    "skyworks_pcm",
                    "audio.skyworks-pcm-sample",
                );
            }
        }
        DetectedSoundEngine::TorusGba(_) => {
            for s in scan_torus_soundpool(rom) {
                push_audio_sample(
                    out,
                    rom.len(),
                    s.rom_offset,
                    s.size,
                    "torus_gba",
                    "audio.torus-gba-sample",
                );
            }
        }
        DetectedSoundEngine::Custom => {}
        }
    }

    let chain_ptrs = scan_m4a_wavedata_chains(rom, ROM_BUS_BASE);
    if !chain_ptrs.is_empty() {
        emit_m4a_wavedata_pointers(rom, ROM_BUS_BASE, &chain_ptrs, out);
        if !has_m4a_song_table {
            let graph = collect_m4a_wavedata_anchored_extents(rom, ROM_BUS_BASE, &chain_ptrs);
            emit_m4a_graph_extents(rom.len(), &graph, out);
        }
    }
    collect_digital_eclipse_pcm_candidates(rom, ROM_BUS_BASE, out);

    // Streamed PCM / Voice Bank scanners (priority 79: below primary audio pools at 80 and
    // archives at 88 so existing samples/containers are never clobbered, above BIOS/gfx at <=76).
    for s in gba_rom::formats::pcm_voice::scan_krawall_voice(rom) {
        push_audio_sample_with_priority(
            out,
            rom.len(),
            s.offset,
            s.size,
            "krawall_voice",
            FORMAT_ID_KRAWALL_VOICE,
            79,
        );
    }
    for s in gba_rom::formats::pcm_voice::scan_gax_fx_sample(rom) {
        push_audio_sample_with_priority(
            out,
            rom.len(),
            s.offset,
            s.size,
            "gax_fx",
            FORMAT_ID_GAX_FX_SAMPLE,
            79,
        );
    }
    for s in gba_rom::formats::pcm_voice::scan_engine_sw_sfx(rom) {
        push_audio_sample_with_priority(
            out,
            rom.len(),
            s.offset,
            s.size,
            "engine_sw_sfx",
            FORMAT_ID_ENGINE_SW_SFX,
            79,
        );
    }
}

fn push_unsigned_pcm8_sample(
    out: &mut Vec<CandidateExtent>,
    rom_len: usize,
    offset: usize,
    size: usize,
    prefix: &str,
) {
    if size > 0 && offset.checked_add(size).is_some_and(|end| end <= rom_len) {
        let mut params = serde_json::Map::new();
        params.insert(
            "encoding".to_string(),
            serde_json::Value::String("pcm8-u8".to_string()),
        );
        out.push(CandidateExtent {
            priority: 80,
            offset,
            size,
            id: format!("{prefix}_sample_{offset:08x}"),
            status: AssetStatus::Identified,
            format_id: Some("audio.pcm8-raw".to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::RawAudio,
                schema_ref: None,
                params: Some(params),
                paired_with: None,
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: None,
                evidence: Some("Digital Eclipse unsigned 8-bit PCM sample".to_string()),
            }),
            verified: Some(true),
        });
    }
}

fn push_audio_sample(
    out: &mut Vec<CandidateExtent>,
    rom_len: usize,
    offset: usize,
    size: usize,
    prefix: &str,
    format_id: &str,
) {
    push_audio_sample_with_priority(out, rom_len, offset, size, prefix, format_id, 80);
}

fn push_audio_sample_with_priority(
    out: &mut Vec<CandidateExtent>,
    rom_len: usize,
    offset: usize,
    size: usize,
    prefix: &str,
    format_id: &str,
    priority: u8,
) {
    if size > 0 && offset.checked_add(size).is_some_and(|end| end <= rom_len) {
        out.push(CandidateExtent {
            priority,
            offset,
            size,
            id: format!("{prefix}_sample_{offset:08x}"),
            status: AssetStatus::Identified,
            format_id: Some(format_id.to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }
}

/// Single-pass 4-byte-aligned ROM scan collecting valid ROM pointer targets relative to `base_bus_addr`.
fn scan_rom_pointers(
    rom: &[u8],
    base_bus_addr: u32,
    collect_refs: bool,
    ptr_refs: &mut HashMap<usize, Vec<u32>>,
    probe_targets: &mut Vec<usize>,
) {
    let rom_len_u32 = u32::try_from(rom.len().min(gba_rom::MAX_ROM_SIZE)).unwrap_or(0);
    let bus_end = base_bus_addr.saturating_add(rom_len_u32);
    let mut seen_targets: HashMap<usize, ()> = HashMap::new();

    for (idx, chunk) in rom.as_chunks::<4>().0.iter().enumerate() {
        let word = u32::from_le_bytes(*chunk);
        if word >= base_bus_addr && word < bus_end {
            let target = (word - base_bus_addr) as usize;
            if target >= HEADER_SIZE
                && target.is_multiple_of(4)
                && seen_targets.insert(target, ()).is_none()
            {
                probe_targets.push(target);
            }
            if collect_refs {
                let src_addr = base_bus_addr.saturating_add((idx * 4) as u32);
                let refs = ptr_refs.entry(target).or_default();
                if refs.len() < MAX_CODE_REFS_PER_ENTRY && !refs.contains(&src_addr) {
                    refs.push(src_addr);
                }
            }
        }
    }
    probe_targets.sort_unstable();
}

/// Verified BIOS compressed stream metadata cached during pointer-table probing.
#[derive(Debug, Clone, Copy)]
struct BiosStreamProbe {
    consumed: usize,
    format_id: &'static str,
    prefix: &'static str,
}

/// Fast header-only pre-check for a plausible GBA BIOS compressed stream (`0x10`, `0x24`, `0x28`, `0x30`)
/// with decompressed size in `16..=512 KiB`.
fn is_plausible_bios_header(rom: &[u8], off: usize) -> bool {
    let Some(slice) = rom.get(off..) else {
        return false;
    };
    if slice.len() < 8 {
        return false;
    }
    let tag = slice[0];
    if !matches!(tag, 0x10 | 0x24 | 0x28 | 0x30) {
        return false;
    }
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    if !(PTR_TABLE_MIN_DECOMPRESSED..=PTR_TABLE_MAX_DECOMPRESSED).contains(&dec_len) {
        return false;
    }
    if matches!(tag, 0x24 | 0x28) {
        let tree_bytes = (slice[4] as usize + 1) * 2;
        if 5 + tree_bytes >= slice.len() {
            return false;
        }
    }
    true
}

/// Attempt to decompress a GBA BIOS compressed stream (`0x10` LZ77, `0x24`/`0x28` Huffman, `0x30` RLE)
/// at `off` and return its exact consumed input byte length on success.
fn verify_bios_stream_for_table(rom: &[u8], off: usize) -> Option<BiosStreamProbe> {
    if !is_plausible_bios_header(rom, off) {
        return None;
    }
    let slice = rom.get(off..)?;
    let tag = slice[0];
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);

    match tag {
        0x10 => {
            let outcome = decode_lz77(slice, PTR_TABLE_MAX_DECOMPRESSED).ok()?;
            if outcome.consumed >= 8 && outcome.bytes.len() == dec_len {
                Some(BiosStreamProbe {
                    consumed: outcome.consumed,
                    format_id: "compress.bios-lz77",
                    prefix: "lz77",
                })
            } else {
                None
            }
        }
        0x30 => {
            let outcome = decode_rle(slice, PTR_TABLE_MAX_DECOMPRESSED).ok()?;
            if outcome.consumed >= 8 && outcome.bytes.len() == dec_len {
                Some(BiosStreamProbe {
                    consumed: outcome.consumed,
                    format_id: "compress.bios-rle",
                    prefix: "rle",
                })
            } else {
                None
            }
        }
        0x24 | 0x28 => {
            validate_huffman_tree(slice, 2)?;
            let outcome = decode_huffman(slice, PTR_TABLE_MAX_DECOMPRESSED).ok()?;
            if outcome.consumed >= 8 && outcome.bytes.len() == dec_len {
                Some(BiosStreamProbe {
                    consumed: outcome.consumed,
                    format_id: "compress.bios-huffman",
                    prefix: "huffman",
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Build sorted, merged non-overlapping intervals from existing typed candidates with
/// `priority >= min_priority`.
fn build_claimed_intervals(
    candidates: &[CandidateExtent],
    rom_len: usize,
    min_priority: u8,
) -> Vec<(usize, usize)> {
    let mut raw: Vec<(usize, usize)> = candidates
        .iter()
        .filter(|c| c.priority >= min_priority)
        .filter_map(|c| {
            let end = c.offset.checked_add(c.size)?.min(rom_len);
            if c.offset < end {
                Some((c.offset, end))
            } else {
                None
            }
        })
        .collect();
    raw.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw.len());
    for (s, e) in raw {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

/// Scan unclaimed 4-byte-aligned ROM regions for contiguous pointer tables (`>= 4` valid
/// `0x08xxxxxx` 4-byte-aligned ROM pointers) where `>= 75%` of distinct targets start with
/// a valid GBA BIOS compression header (`0x10`, `0x24`/`0x28`, `0x30`) and decompress cleanly
/// via `gba-compress`. Emits each verified compressed stream with its exact consumed length.
fn collect_pointer_table_bios_candidates(
    rom: &[u8],
    base_bus_addr: u32,
    candidates: &mut Vec<CandidateExtent>,
    emitted_targets: &mut HashSet<usize>,
) {
    let rom_len = rom.len().min(gba_rom::MAX_ROM_SIZE);
    if rom_len < HEADER_SIZE + PTR_TABLE_MIN_ENTRIES * 4 {
        return;
    }
    let rom_len_u32 = u32::try_from(rom_len).unwrap_or(0);
    let bus_end = base_bus_addr.saturating_add(rom_len_u32);
    let claimed = build_claimed_intervals(candidates, rom_len, 76);

    let mut probe_cache: HashMap<usize, Option<BiosStreamProbe>> = HashMap::new();
    let mut total_probes = 0usize;
    let mut total_emitted = 0usize;

    let mut claimed_idx = 0usize;
    let mut off = HEADER_SIZE & !3;
    let mut run: Vec<usize> = Vec::new();
    let mut distinct: Vec<usize> = Vec::new();
    let mut distinct_set: HashSet<usize> = HashSet::new();

    let flush_run = |run: &mut Vec<usize>,
                     distinct: &mut Vec<usize>,
                     distinct_set: &mut HashSet<usize>,
                     probe_cache: &mut HashMap<usize, Option<BiosStreamProbe>>,
                     total_probes: &mut usize,
                     total_emitted: &mut usize,
                     candidates: &mut Vec<CandidateExtent>,
                     emitted_targets: &mut HashSet<usize>| {
        if run.len() < PTR_TABLE_MIN_ENTRIES || *total_emitted >= PTR_TABLE_MAX_EMITTED {
            run.clear();
            return;
        }
        distinct.clear();
        distinct_set.clear();
        for &target in run.iter() {
            if distinct.len() >= PTR_TABLE_MAX_TARGETS_PER_TABLE {
                break;
            }
            if distinct_set.insert(target) {
                distinct.push(target);
            }
        }
        run.clear();

        let n = distinct.len();
        if n < PTR_TABLE_MIN_DISTINCT {
            return;
        }

        // Fast header-only pre-filter: require >= 75% plausible BIOS headers before any decoding.
        let header_hits = distinct
            .iter()
            .filter(|&&t| is_plausible_bios_header(rom, t))
            .count();
        if header_hits.saturating_mul(4) < n.saturating_mul(3) {
            return;
        }

        // Decompress-validate distinct targets with memoization and early exit.
        let mut decoded_hits = 0usize;
        for (i, &target) in distinct.iter().enumerate() {
            let remaining = n - i;
            if (decoded_hits + remaining).saturating_mul(4) < n.saturating_mul(3) {
                return;
            }
            let result = if let Some(&cached) = probe_cache.get(&target) {
                cached
            } else {
                if *total_probes >= PTR_TABLE_MAX_TOTAL_PROBES {
                    return;
                }
                *total_probes += 1;
                let res = verify_bios_stream_for_table(rom, target);
                probe_cache.insert(target, res);
                res
            };
            if result.is_some() {
                decoded_hits += 1;
            }
        }

        if decoded_hits.saturating_mul(4) < n.saturating_mul(3) {
            return;
        }

        for &target in distinct.iter() {
            if *total_emitted >= PTR_TABLE_MAX_EMITTED {
                break;
            }
            if !emitted_targets.insert(target) {
                continue;
            }
            if let Some(Some(probe)) = probe_cache.get(&target) {
                if target.checked_add(probe.consumed).is_some_and(|e| e <= rom_len) {
                    candidates.push(CandidateExtent {
                        priority: 76,
                        offset: target,
                        size: probe.consumed,
                        id: format!("{}_{target:08x}", probe.prefix),
                        status: AssetStatus::Identified,
                        format_id: Some(probe.format_id.to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    });
                    *total_emitted += 1;
                }
            }
        }
    };

    while off + 4 <= rom_len {
        // Advance claimed cursor past intervals ending at or before `off`
        while claimed_idx < claimed.len() && claimed[claimed_idx].1 <= off {
            claimed_idx += 1;
        }
        // If `off..off+4` intersects a claimed interval, flush current run and jump past it
        if claimed_idx < claimed.len() && claimed[claimed_idx].0 < off + 4 {
            flush_run(
                &mut run,
                &mut distinct,
                &mut distinct_set,
                &mut probe_cache,
                &mut total_probes,
                &mut total_emitted,
                candidates,
                emitted_targets,
            );
            off = (claimed[claimed_idx].1 + 3) & !3;
            continue;
        }

        let word = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        if word >= base_bus_addr && word < bus_end {
            let target = (word - base_bus_addr) as usize;
            if target >= HEADER_SIZE && target.is_multiple_of(4) && target + 8 <= rom_len {
                run.push(target);
                off += 4;
                continue;
            }
        }

        if !run.is_empty() {
            flush_run(
                &mut run,
                &mut distinct,
                &mut distinct_set,
                &mut probe_cache,
                &mut total_probes,
                &mut total_emitted,
                candidates,
                emitted_targets,
            );
        }
        off += 4;
    }

    if !run.is_empty() {
        flush_run(
            &mut run,
            &mut distinct,
            &mut distinct_set,
            &mut probe_cache,
            &mut total_probes,
            &mut total_emitted,
            candidates,
            emitted_targets,
        );
    }
}

fn collect_probed_gfx_and_compress_candidates(
    rom: &[u8],
    probe_targets: &[usize],
    already_emitted: &HashSet<usize>,
    ptr_text_spans: &[(usize, usize)],
    out: &mut Vec<CandidateExtent>,
) {
    let mut bios_probed = 0usize;
    let mut pal_probed = 0usize;

    for &off in probe_targets {
        if bios_probed >= MAX_AUTO_PROBED_BIOS && pal_probed >= MAX_AUTO_PROBED_PALETTES {
            break;
        }
        if off < HEADER_SIZE || off + 8 > rom.len() || already_emitted.contains(&off) {
            continue;
        }
        if bios_probed < MAX_AUTO_PROBED_BIOS && is_plausible_bios_header(rom, off) {
            if let Some(cand) = probe_bios_stream_at(rom, off) {
                out.push(cand);
                bios_probed += 1;
                continue;
            }
        }
        if pal_probed < MAX_AUTO_PROBED_PALETTES && !offset_in_sorted_spans(off, ptr_text_spans) {
            if let Some(cand) = probe_palette_at(rom, off) {
                out.push(cand);
                pal_probed += 1;
            }
        }
    }

    // For small ROMs (<= 256 KiB, e.g., synthetic fixtures or tiny homebrew without pointer tables),
    // also do a quick 4-byte-aligned linear pass for BIOS LZ77/RLE/Huffman streams.
    if rom.len() <= 256 * 1024 && bios_probed < MAX_AUTO_PROBED_BIOS {
        let mut off = HEADER_SIZE;
        while off + 8 <= rom.len() && bios_probed < MAX_AUTO_PROBED_BIOS {
            if already_emitted.contains(&off) {
                off += 4;
                continue;
            }
            if let Some(cand) = probe_bios_stream_at(rom, off) {
                let advance = ((cand.size + 3) & !3).max(4);
                out.push(cand);
                bios_probed += 1;
                off = off.saturating_add(advance);
            } else {
                off += 4;
            }
        }
    }
}

/// Zero-allocation structural dry-run validator for a linear BIOS LZ77 (`0x10`) candidate.
///
/// Requires:
/// - decompressed size in `64..=AUTO_SCAN_MAX_DECOMPRESSED` (even or odd for WRAM LZ77),
/// - exact output termination with no overshoot (`out_len == dec_len`),
/// - valid back-reference displacements (`1 <= disp <= out_len`) and `>= 6` back-references,
/// - `consumed >= 24` and non-expanding (`consumed <= dec_len`, or `consumed * 100 <= dec_len * 95`
///   for odd `dec_len`? No — strict non-expanding `consumed <= dec_len` with `>= 6` back-references
///   already has 0 FP on 8 MiB random noise).
fn validate_linear_lz77_dry_run(slice: &[u8]) -> Option<(usize, usize)> {
    if slice.len() < 24 || slice[0] != 0x10 {
        return None;
    }
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    if !(64..=AUTO_SCAN_MAX_DECOMPRESSED).contains(&dec_len) {
        return None;
    }

    let mut out_len = 0usize;
    let mut pos = 4usize;
    let mut backrefs = 0usize;

    while out_len < dec_len {
        let flags = *slice.get(pos)?;
        pos += 1;
        for bit in 0..8 {
            if out_len >= dec_len {
                break;
            }
            if (flags & (0x80 >> bit)) != 0 {
                let b1 = *slice.get(pos)?;
                let b2 = *slice.get(pos + 1)?;
                pos += 2;
                let length = usize::from(b1 >> 4) + 3;
                let disp = ((usize::from(b1 & 0x0F) << 8) | usize::from(b2)) + 1;
                if disp > out_len {
                    return None;
                }
                out_len = out_len.checked_add(length)?;
                if out_len > dec_len {
                    return None;
                }
                backrefs += 1;
            } else {
                if pos >= slice.len() {
                    return None;
                }
                pos += 1;
                out_len += 1;
            }
        }
    }

    if pos < 24 || backrefs < 6 || pos > dec_len {
        return None;
    }
    Some((pos, dec_len))
}

/// Linear 4-byte-aligned scan for BIOS LZ77 (`0x10`) streams across unclaimed ROM regions.
///
/// Recovers relative-offset or archive-indexed BIOS LZ77 streams that are not referenced by
/// direct `0x08xxxxxx` absolute ROM pointers, while strictly confirming each stream via
/// [`decode_lz77`] so `verify_asset_map` passes 100%.
fn collect_linear_bios_lz77_candidates(
    rom: &[u8],
    candidates: &mut Vec<CandidateExtent>,
    emitted_targets: &mut HashSet<usize>,
) {
    let rom_len = rom.len();
    if rom_len < HEADER_SIZE + 24 {
        return;
    }
    let claimed = build_claimed_intervals(candidates, rom_len, 68);
    let mut claimed_idx = 0usize;
    let mut off = (HEADER_SIZE + 3) & !3;

    while off + 24 <= rom_len {
        while claimed_idx < claimed.len() && claimed[claimed_idx].1 <= off {
            claimed_idx += 1;
        }
        if claimed_idx < claimed.len() && claimed[claimed_idx].0 < off + 4 {
            off = (claimed[claimed_idx].1 + 3) & !3;
            continue;
        }

        if rom[off] == 0x10 && !emitted_targets.contains(&off) {
            if let Some((dry_consumed, dec_len)) = validate_linear_lz77_dry_run(&rom[off..]) {
                let end = off + dry_consumed;
                let overlaps_claimed = claimed_idx < claimed.len() && claimed[claimed_idx].0 < end;
                if !overlaps_claimed && end <= rom_len {
                    if let Ok(outcome) = decode_lz77(&rom[off..end], AUTO_SCAN_MAX_DECOMPRESSED) {
                        if outcome.consumed == dry_consumed
                            && outcome.bytes.len() == dec_len
                            && emitted_targets.insert(off)
                        {
                            candidates.push(CandidateExtent {
                                priority: 68,
                                offset: off,
                                size: outcome.consumed,
                                id: format!("lz77_{off:08x}"),
                                status: AssetStatus::Identified,
                                format_id: Some("compress.bios-lz77".to_string()),
                                reserved_capacity: None,
                                references: Vec::new(),
                                mapping: None,
                                verified: Some(true),
                            });
                            off = (off + outcome.consumed + 3) & !3;
                            continue;
                        }
                    }
                }
            }
        }
        off += 4;
    }
}

/// Zero-allocation structural validator for a GBA BIOS Huffman (`0x24`/`0x28`) tree table.
///
/// Validates:
/// - tag is `0x24` (4-bit) or `0x28` (8-bit),
/// - `tree_size_byte > 0` (and `<= 31` for 4-bit mode),
/// - tree table plus at least one 32-bit bitstream word fits in `slice`,
/// - full DFS reachability from root node `1` with all child indices in bounds,
/// - every 4-bit leaf symbol is `< 16`,
/// - at least `min_distinct_leaves` distinct leaf symbols are reachable,
/// - every unvisited padding byte in `table[1..]` is `0` (eliminates ARM/Thumb code
///   and pointer-table false positives where a small reachable root subtree leaves
///   dozens of non-zero unvisited bytes in the claimed tree table).
fn validate_huffman_tree(slice: &[u8], min_distinct_leaves: usize) -> Option<usize> {
    if slice.len() < 12 {
        return None;
    }
    let tag = slice[0];
    if tag != 0x24 && tag != 0x28 {
        return None;
    }
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    if dec_len == 0 {
        return None;
    }

    let tree_size_byte = usize::from(slice[4]);
    if tree_size_byte == 0 || (tag == 0x24 && tree_size_byte > 31) {
        return None;
    }
    let tree_bytes = (tree_size_byte + 1) * 2;
    if 4 + tree_bytes + 4 > slice.len() {
        return None;
    }

    let table = &slice[4..4 + tree_bytes];
    let mut visited = [false; 512];
    let mut stack = [0usize; 512];
    let mut sp = 0usize;
    let mut leaf_seen = [false; 256];
    let mut distinct_leaves = 0usize;

    visited[1] = true;
    stack[sp] = 1;
    sp += 1;

    while sp > 0 {
        sp -= 1;
        let idx = stack[sp];
        let node = table[idx];
        let off = usize::from(node & 0x3F);
        let child0 = (idx & !1) + (off + 1) * 2;
        let child1 = child0 + 1;
        if child1 >= table.len() {
            return None;
        }
        let left_leaf = (node & 0x80) != 0;
        let right_leaf = (node & 0x40) != 0;

        for (child, is_leaf) in [(child0, left_leaf), (child1, right_leaf)] {
            if is_leaf {
                visited[child] = true;
                let sym = table[child];
                if tag == 0x24 && sym >= 16 {
                    return None;
                }
                if !leaf_seen[usize::from(sym)] {
                    leaf_seen[usize::from(sym)] = true;
                    distinct_leaves += 1;
                }
            } else if !visited[child] {
                if sp >= stack.len() {
                    return None;
                }
                visited[child] = true;
                stack[sp] = child;
                sp += 1;
            }
        }
    }

    if distinct_leaves < min_distinct_leaves {
        return None;
    }
    // Any unvisited padding bytes in the tree table must be zero.
    for (i, &b) in table.iter().enumerate().skip(1) {
        if !visited[i] && b != 0 {
            return None;
        }
    }
    Some(dec_len)
}

/// Zero-allocation structural pre-check for a linear BIOS Huffman (`0x24`/`0x28`) candidate.
///
/// Validates header tag, 4-byte-aligned `dec_len` in `64..=AUTO_SCAN_MAX_DECOMPRESSED`,
/// tree table size, and full binary-tree node/leaf sanity (`>= 4` distinct leaf symbols,
/// zero unvisited padding, `< 16` leaf symbols for 4-bit mode) before invoking
/// [`decode_huffman`].
fn validate_linear_huffman_header_and_tree(slice: &[u8]) -> Option<usize> {
    if slice.len() < 24 {
        return None;
    }
    let dec_len = validate_huffman_tree(slice, 4)?;
    if !(64..=AUTO_SCAN_MAX_DECOMPRESSED).contains(&dec_len) || (dec_len & 3) != 0 {
        return None;
    }
    Some(dec_len)
}

/// Linear 4-byte-aligned scan for BIOS Huffman (`0x24`/`0x28`) streams across unclaimed ROM regions.
fn collect_linear_bios_huffman_candidates(
    rom: &[u8],
    candidates: &mut Vec<CandidateExtent>,
    emitted_targets: &mut HashSet<usize>,
) {
    let rom_len = rom.len();
    if rom_len < HEADER_SIZE + 24 {
        return;
    }
    let claimed = build_claimed_intervals(candidates, rom_len, 67);
    let mut claimed_idx = 0usize;
    let mut off = (HEADER_SIZE + 3) & !3;

    while off + 24 <= rom_len {
        while claimed_idx < claimed.len() && claimed[claimed_idx].1 <= off {
            claimed_idx += 1;
        }
        if claimed_idx < claimed.len() && claimed[claimed_idx].0 < off + 4 {
            off = (claimed[claimed_idx].1 + 3) & !3;
            continue;
        }

        let tag = rom[off];
        if (tag == 0x24 || tag == 0x28) && !emitted_targets.contains(&off) {
            let max_end = if claimed_idx < claimed.len() {
                claimed[claimed_idx].0.min(rom_len)
            } else {
                rom_len
            };
            let avail = &rom[off..max_end];
            if let Some(dec_len) = validate_linear_huffman_header_and_tree(avail) {
                if let Ok(outcome) = decode_huffman(avail, AUTO_SCAN_MAX_DECOMPRESSED) {
                    if outcome.bytes.len() == dec_len
                        && outcome.consumed >= 24
                        && outcome.consumed.saturating_mul(100) <= dec_len.saturating_mul(105)
                        && emitted_targets.insert(off)
                    {
                        candidates.push(CandidateExtent {
                            priority: 67,
                            offset: off,
                            size: outcome.consumed,
                            id: format!("huffman_{off:08x}"),
                            status: AssetStatus::Identified,
                            format_id: Some("compress.bios-huffman".to_string()),
                            reserved_capacity: None,
                            references: Vec::new(),
                            mapping: None,
                            verified: Some(true),
                        });
                        off = (off + outcome.consumed + 3) & !3;
                        continue;
                    }
                }
            }
        }
        off += 4;
    }
}

/// Zero-allocation structural dry-run validator for a linear BIOS RLE (`0x30`) candidate.
///
/// Requires:
/// - even `dec_len` in `64..=AUTO_SCAN_MAX_DECOMPRESSED`,
/// - exact output termination with zero overshoot (`out_len == dec_len`),
/// - at least `4` compressed RLE runs,
/// - `consumed >= 24` and at least 10% compression savings (`consumed * 100 <= dec_len * 90`).
fn validate_linear_rle_dry_run(slice: &[u8]) -> Option<(usize, usize)> {
    if slice.len() < 24 || slice[0] != 0x30 {
        return None;
    }
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    if !(64..=AUTO_SCAN_MAX_DECOMPRESSED).contains(&dec_len) || (dec_len & 1) != 0 {
        return None;
    }

    let mut pos = 4usize;
    let mut out_len = 0usize;
    let mut rle_runs = 0usize;
    let mut packets = 0usize;
    let mut prev_short_lit = false;
    let mut prev_short_rle: Option<u8> = None;

    while out_len < dec_len {
        let flag = *slice.get(pos)?;
        pos += 1;
        packets += 1;
        if (flag & 0x80) != 0 {
            let run_len = usize::from(flag & 0x7F) + 3;
            let val = *slice.get(pos)?;
            pos += 1;
            if prev_short_rle == Some(val) {
                return None;
            }
            out_len = out_len.checked_add(run_len)?;
            if out_len > dec_len {
                return None;
            }
            prev_short_lit = false;
            prev_short_rle = if run_len < 130 { Some(val) } else { None };
            rle_runs += 1;
        } else {
            let run_len = usize::from(flag & 0x7F) + 1;
            if prev_short_lit {
                return None;
            }
            let next_pos = pos.checked_add(run_len)?;
            if next_pos > slice.len() {
                return None;
            }
            pos = next_pos;
            out_len = out_len.checked_add(run_len)?;
            if out_len > dec_len {
                return None;
            }
            prev_short_lit = run_len < 128;
            prev_short_rle = None;
        }
    }

    if pos < 24
        || rle_runs < 4
        || packets < 8
        || pos.saturating_mul(100) > dec_len.saturating_mul(90)
    {
        return None;
    }
    Some((pos, dec_len))
}

/// Linear 4-byte-aligned scan for BIOS RLE (`0x30`) streams across unclaimed ROM regions.
fn collect_linear_bios_rle_candidates(
    rom: &[u8],
    candidates: &mut Vec<CandidateExtent>,
    emitted_targets: &mut HashSet<usize>,
) {
    let rom_len = rom.len();
    if rom_len < HEADER_SIZE + 24 {
        return;
    }
    let claimed = build_claimed_intervals(candidates, rom_len, 67);
    let mut claimed_idx = 0usize;
    let mut off = (HEADER_SIZE + 3) & !3;

    while off + 24 <= rom_len {
        while claimed_idx < claimed.len() && claimed[claimed_idx].1 <= off {
            claimed_idx += 1;
        }
        if claimed_idx < claimed.len() && claimed[claimed_idx].0 < off + 4 {
            off = (claimed[claimed_idx].1 + 3) & !3;
            continue;
        }

        if rom[off] == 0x30 && !emitted_targets.contains(&off) {
            if let Some((dry_consumed, dec_len)) = validate_linear_rle_dry_run(&rom[off..]) {
                let end = off + dry_consumed;
                let overlaps_claimed = claimed_idx < claimed.len() && claimed[claimed_idx].0 < end;
                if !overlaps_claimed && end <= rom_len {
                    if let Ok(outcome) = decode_rle(&rom[off..end], AUTO_SCAN_MAX_DECOMPRESSED) {
                        if outcome.consumed == dry_consumed
                            && outcome.bytes.len() == dec_len
                            && emitted_targets.insert(off)
                        {
                            candidates.push(CandidateExtent {
                                priority: 67,
                                offset: off,
                                size: outcome.consumed,
                                id: format!("rle_{off:08x}"),
                                status: AssetStatus::Identified,
                                format_id: Some("compress.bios-rle".to_string()),
                                reserved_capacity: None,
                                references: Vec::new(),
                                mapping: None,
                                verified: Some(true),
                            });
                            off = (off + outcome.consumed + 3) & !3;
                            continue;
                        }
                    }
                }
            }
        }
        off += 4;
    }
}

fn probe_bios_stream_at(rom: &[u8], off: usize) -> Option<CandidateExtent> {
    let slice = rom.get(off..)?;
    if slice.len() < 8 {
        return None;
    }
    let tag = slice[0];
    let dec_len = (slice[1] as usize) | ((slice[2] as usize) << 8) | ((slice[3] as usize) << 16);
    if !(32..=AUTO_SCAN_MAX_DECOMPRESSED).contains(&dec_len) {
        return None;
    }

    match tag {
        0x10 => {
            let outcome = decode_lz77(slice, AUTO_SCAN_MAX_DECOMPRESSED).ok()?;
            if outcome.consumed >= 16
                && outcome.bytes.len() == dec_len
                && outcome.consumed < dec_len
            {
                return Some(CandidateExtent {
                    priority: 72,
                    offset: off,
                    size: outcome.consumed,
                    id: format!("lz77_{off:08x}"),
                    status: AssetStatus::Identified,
                    format_id: Some("compress.bios-lz77".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                });
            }
        }
        0x30 => {
            let outcome = decode_rle(slice, AUTO_SCAN_MAX_DECOMPRESSED).ok()?;
            if outcome.consumed >= 16
                && outcome.bytes.len() == dec_len
                && outcome.consumed < dec_len
            {
                return Some(CandidateExtent {
                    priority: 71,
                    offset: off,
                    size: outcome.consumed,
                    id: format!("rle_{off:08x}"),
                    status: AssetStatus::Identified,
                    format_id: Some("compress.bios-rle".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                });
            }
        }
        0x24 | 0x28 => {
            validate_huffman_tree(slice, 2)?;
            let outcome = decode_huffman(slice, AUTO_SCAN_MAX_DECOMPRESSED).ok()?;
            if outcome.consumed >= 16
                && outcome.bytes.len() == dec_len
                && outcome.consumed < dec_len
            {
                return Some(CandidateExtent {
                    priority: 71,
                    offset: off,
                    size: outcome.consumed,
                    id: format!("huffman_{off:08x}"),
                    status: AssetStatus::Identified,
                    format_id: Some("compress.bios-huffman".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                });
            }
        }
        _ => {}
    }
    None
}

fn collect_ppu_transfer_candidates(rom: &[u8], out: &mut Vec<CandidateExtent>) {
    for ext in scan_ppu_transfers(rom) {
        let (priority, fmt_id, prefix) = match ext.target {
            PpuTargetKind::Palette => (64u8, "gfx.gba-palette", "ppu_pal"),
            PpuTargetKind::BgVram => (64u8, "gfx.gba-vram-bg", "ppu_bg_vram"),
            PpuTargetKind::ObjVram => (64u8, "gfx.gba-vram-obj", "ppu_obj_vram"),
            PpuTargetKind::AudioFifo => (64u8, "audio.pcm8-raw", "dma_fifo_pcm8"),
        };
        out.push(CandidateExtent {
            priority,
            offset: ext.offset,
            size: ext.size,
            id: format!("{prefix}_{:08x}", ext.offset),
            status: AssetStatus::Identified,
            format_id: Some(fmt_id.to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }
}

fn offset_in_sorted_spans(off: usize, spans: &[(usize, usize)]) -> bool {
    let idx = spans.partition_point(|&(_, end)| end <= off);
    spans
        .get(idx)
        .is_some_and(|&(start, end)| off >= start && off < end)
}

fn collect_pointer_table_and_text_candidates(
    rom: &[u8],
    out: &mut Vec<CandidateExtent>,
) -> Vec<(usize, usize)> {
    let tables = scan_pointer_tables(rom, PointerTableScanOptions::default());
    if tables.is_empty() {
        return Vec::new();
    }

    // Front 5: Pointer-guided ASCII / Shift-JIS string pools (priority 56, above raw pointer tables).
    let mut text_spans: Vec<(usize, usize)> = Vec::new();
    for ext in gba_rom::formats::ptr_text::scan_ptr_text_from_tables(rom, &tables) {
        if let Some(end) = ext.offset.checked_add(ext.size) {
            if end <= rom.len() {
                text_spans.push((ext.offset, end));
            }
        }
        out.push(CandidateExtent {
            priority: 56,
            offset: ext.offset,
            size: ext.size,
            id: format!("{}_{:08x}", ext.encoding.id_prefix(), ext.offset),
            status: AssetStatus::Identified,
            format_id: Some(ext.format_id().to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }
    text_spans.sort_unstable();

    // Front 4: Verified Wait State 0 (`0x08000000`) pointer tables (priority 54, strictly below
    // audio/archives/compression/PPU-transfers/palettes/text so higher-confidence assets always win).
    for tbl in tables {
        if tbl.byte_len > 0 && tbl.offset.checked_add(tbl.byte_len).is_some_and(|e| e <= rom.len()) {
            out.push(CandidateExtent {
                priority: 54,
                offset: tbl.offset,
                size: tbl.byte_len,
                id: format!("ptr_table_{:08x}", tbl.offset),
                status: AssetStatus::Identified,
                format_id: Some(FORMAT_ID_POINTER_TABLE.to_string()),
                reserved_capacity: None,
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
            });
        }
    }

    text_spans
}

fn collect_ptr_typed_bank_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::ptr_typed_bank::{
        scan_ptr_typed_banks, validate_data_table_slice, validate_pcm8_slice,
        validate_string_pool_slice, validate_tilemap_slice, validate_tiles_4bpp_slice,
        validate_tiles_8bpp_slice, PtrTypedBankKind,
    };

    let banks = scan_ptr_typed_banks(rom);
    for bank in banks {
        let mut run_start: Option<usize> = None;
        let mut run_end: usize = 0;

        let flush_run = |start: usize,
                         end: usize,
                         kind: PtrTypedBankKind,
                         rom: &[u8],
                         accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>| {
            let Some(slice) = rom.get(start..end) else {
                return;
            };
            if slice.is_empty() || overlaps_existing(accepted, start, end) {
                return;
            }
            let ok = match kind {
                PtrTypedBankKind::Tiles4bpp => validate_tiles_4bpp_slice(slice).is_ok(),
                PtrTypedBankKind::Tiles8bpp => validate_tiles_8bpp_slice(slice).is_ok(),
                PtrTypedBankKind::Tilemap => validate_tilemap_slice(slice).is_ok(),
                PtrTypedBankKind::StringPool => validate_string_pool_slice(slice).is_ok(),
                PtrTypedBankKind::Pcm8 => validate_pcm8_slice(slice).is_ok(),
                PtrTypedBankKind::DataTable => validate_data_table_slice(slice).is_ok(),
            };
            if !ok {
                return;
            }
            accepted.insert(
                start,
                (
                    end,
                    CandidateExtent {
                        priority: 48,
                        offset: start,
                        size: end - start,
                        id: format!("{}_{start:08x}", kind.id_prefix()),
                        status: AssetStatus::Identified,
                        format_id: Some(kind.format_id().to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        };

        for w in bank.slice_bounds.windows(2) {
            let s_start = w[0];
            let s_end = w[1];
            if s_end <= s_start || s_end > rom.len() || overlaps_existing(accepted, s_start, s_end)
            {
                if let Some(rs) = run_start.take() {
                    flush_run(rs, run_end, bank.kind, rom, accepted);
                }
                continue;
            }
            match run_start {
                Some(_) if s_start == run_end => {
                    run_end = s_end;
                }
                Some(rs) => {
                    flush_run(rs, run_end, bank.kind, rom, accepted);
                    run_start = Some(s_start);
                    run_end = s_end;
                }
                None => {
                    run_start = Some(s_start);
                    run_end = s_end;
                }
            }
        }
        if let Some(rs) = run_start {
            flush_run(rs, run_end, bank.kind, rom, accepted);
        }
    }
}

fn collect_sorted_ptr_spans_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::sorted_ptr_slicer::{
        scan_sorted_ptr_spans_in_gaps_with_context, SortedPtrSpanKind, MIN_STRING_POOL_SPAN_BYTES,
    };

    let gaps = unclaimed_gaps(rom.len(), accepted, 16);
    if gaps.is_empty() {
        return;
    }

    let mut pointer_table_ranges: Vec<(usize, usize)> = Vec::new();
    let mut extra_anchors: Vec<usize> = Vec::new();
    let mut existing_typed: Vec<(usize, usize, SortedPtrSpanKind)> = Vec::new();
    for (&start, &(end, ref cand)) in accepted.iter() {
        match cand.format_id.as_deref() {
            Some("rom.pointer-table") => {
                pointer_table_ranges.push((start, end));
            }
            Some("rom.data-table") => {
                pointer_table_ranges.push((start, end));
                existing_typed.push((start, end, SortedPtrSpanKind::DataTable));
            }
            Some("gfx.gba-palette") => {
                extra_anchors.push(end);
                existing_typed.push((start, end, SortedPtrSpanKind::Palette));
            }
            Some("gfx.gba-tilemap") => {
                extra_anchors.push(end);
                existing_typed.push((start, end, SortedPtrSpanKind::Tilemap));
            }
            Some("gfx.gba-tiles-4bpp") | Some("gfx.gba-vram-bg") | Some("gfx.gba-vram-obj") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Tiles4bpp));
            }
            Some("gfx.gba-tiles-8bpp") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Tiles8bpp));
            }
            Some("text.gba-string-pool")
            | Some("text.gba-string-bank")
            | Some("text.ascii-table")
            | Some("text.sjis-table") => {
                existing_typed.push((start, end, SortedPtrSpanKind::StringPool));
            }
            Some("audio.gba-pcm8") | Some("audio.gba-pcm8-pool") | Some("audio.pcm8-raw") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Pcm8));
            }
            _ => {}
        }
    }

    let _ = MIN_STRING_POOL_SPAN_BYTES;
    let spans = scan_sorted_ptr_spans_in_gaps_with_context(
        rom,
        &gaps,
        &pointer_table_ranges,
        &extra_anchors,
        &existing_typed,
    );
    for span in spans {
        let start = span.offset;
        let end = start.saturating_add(span.size);
        if span.size == 0 || end > rom.len() || overlaps_existing(accepted, start, end) {
            continue;
        }
        accepted.insert(
            start,
            (
                end,
                CandidateExtent {
                    priority: 47,
                    offset: start,
                    size: span.size,
                    id: format!("{}_{start:08x}", span.kind.id_prefix()),
                    status: AssetStatus::Identified,
                    format_id: Some(span.format_id().to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
    }
}

fn collect_seq_len_prefixed_banks_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::rel_offset_bank::scan_seq_len_prefixed_typed_banks_in_gaps;

    let gaps = unclaimed_gaps(rom.len(), accepted, 128);
    if gaps.is_empty() {
        return;
    }

    let spans = scan_seq_len_prefixed_typed_banks_in_gaps(rom, &gaps);
    for span in spans {
        let start = span.offset;
        let end = start.saturating_add(span.size);
        if span.size == 0 || end > rom.len() || overlaps_existing(accepted, start, end) {
            continue;
        }
        accepted.insert(
            start,
            (
                end,
                CandidateExtent {
                    priority: 47,
                    offset: start,
                    size: span.size,
                    id: format!("seqlen_{}_{start:08x}", span.kind.id_prefix()),
                    status: AssetStatus::Identified,
                    format_id: Some(span.format_id().to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
    }
}

fn collect_ptr_sibling_consensus_in_gaps(
    rom: &[u8],
    accepted: &mut BTreeMap<usize, (usize, CandidateExtent)>,
) {
    use gba_rom::formats::sorted_ptr_slicer::{
        scan_ptr_sibling_consensus_in_gaps, SortedPtrSpanKind,
    };

    let gaps = unclaimed_gaps(rom.len(), accepted, 16);
    if gaps.is_empty() {
        return;
    }

    let mut pointer_table_ranges: Vec<(usize, usize)> = Vec::new();
    let mut existing_typed: Vec<(usize, usize, SortedPtrSpanKind)> = Vec::new();
    for (&start, &(end, ref cand)) in accepted.iter() {
        match cand.format_id.as_deref() {
            Some("rom.pointer-table") => {
                pointer_table_ranges.push((start, end));
            }
            Some("rom.data-table") => {
                pointer_table_ranges.push((start, end));
                existing_typed.push((start, end, SortedPtrSpanKind::DataTable));
            }
            Some("gfx.gba-palette") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Palette));
            }
            Some("gfx.gba-tilemap") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Tilemap));
            }
            Some("gfx.gba-tiles-4bpp") | Some("gfx.gba-vram-bg") | Some("gfx.gba-vram-obj") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Tiles4bpp));
            }
            Some("gfx.gba-tiles-8bpp") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Tiles8bpp));
            }
            Some("text.gba-string-pool")
            | Some("text.gba-string-bank")
            | Some("text.ascii-table")
            | Some("text.sjis-table") => {
                existing_typed.push((start, end, SortedPtrSpanKind::StringPool));
            }
            Some("audio.gba-pcm8") | Some("audio.gba-pcm8-pool") | Some("audio.pcm8-raw") => {
                existing_typed.push((start, end, SortedPtrSpanKind::Pcm8));
            }
            _ => {}
        }
    }

    let spans =
        scan_ptr_sibling_consensus_in_gaps(rom, &gaps, &pointer_table_ranges, &existing_typed);
    for span in spans {
        let start = span.offset;
        let end = start.saturating_add(span.size);
        if span.size == 0 || end > rom.len() || overlaps_existing(accepted, start, end) {
            continue;
        }
        accepted.insert(
            start,
            (
                end,
                CandidateExtent {
                    priority: 41,
                    offset: start,
                    size: span.size,
                    id: format!("sib_{}_{start:08x}", span.kind.id_prefix()),
                    status: AssetStatus::Identified,
                    format_id: Some(span.format_id().to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
    }
}

fn probe_palette_at(rom: &[u8], off: usize) -> Option<CandidateExtent> {
    // Check 256-color (512B) then 16-color (32B) BGR555 palette with bit 15 clear and good color variety
    if off + 512 <= rom.len() && is_plausible_bgr555_palette(&rom[off..off + 512], 32) {
        return Some(CandidateExtent {
            priority: 53,
            offset: off,
            size: 512,
            id: format!("pal256_{off:08x}"),
            status: AssetStatus::Identified,
            format_id: Some("gfx.gba-palette".to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }
    if off + 32 <= rom.len() && is_plausible_bgr555_palette(&rom[off..off + 32], 6) {
        return Some(CandidateExtent {
            priority: 52,
            offset: off,
            size: 32,
            id: format!("pal16_{off:08x}"),
            status: AssetStatus::Identified,
            format_id: Some("gfx.gba-palette".to_string()),
            reserved_capacity: None,
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });
    }
    None
}

fn is_plausible_bgr555_palette(slice: &[u8], min_distinct: usize) -> bool {
    let mut seen = Vec::with_capacity(min_distinct);
    let mut non_zero = 0usize;
    for &pair in slice.as_chunks::<2>().0 {
        let w = u16::from_le_bytes(pair);
        if (w & 0x8000) != 0 {
            return false;
        }
        if w != 0 {
            non_zero += 1;
        }
        if seen.len() < min_distinct && !seen.contains(&w) {
            seen.push(w);
        }
    }
    non_zero >= min_distinct && seen.len() >= min_distinct
}

// -----------------------------------------------------------------------------
// Non-Destructive Palette Relation & Tile-Grid Width Enrichment
// -----------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct PaletteCandidate {
    entry_idx: usize,
    id: String,
    offset: u64,
    size: u64,
    decoded_bytes: usize,
    is_raw: bool,
    subrom_ns: String,
}

#[derive(Debug, Clone)]
struct TileCandidate {
    entry_idx: usize,
    offset: u64,
    size: u64,
    bpp: u64,
    uses_high_indices: bool,
    inferred_width: u64,
    is_compressed: bool,
    codec: Option<String>,
    needs_palette: bool,
    require_palette_to_enrich: bool,
    subrom_ns: String,
}

#[derive(Debug, Clone, Copy)]
struct TilePayloadInfo {
    bpp: u64,
    uses_high_indices: bool,
    inferred_width: u64,
}

/// Extract the multi-cart sub-ROM namespace prefix (e.g. `"subrom0_"`), or `""` for outer ROM.
fn subrom_namespace(id: &str) -> &str {
    if let Some(rest) = id.strip_prefix("subrom") {
        if let Some(us) = rest.find('_') {
            if us > 0 && rest[..us].bytes().all(|b| b.is_ascii_digit()) {
                return &id[..6 + us + 1];
            }
        }
    }
    ""
}

/// Non-destructively enrich an [`AssetMap`] with:
/// - `mapping.relations["palette"]` (and `mapping.params["palette_index"]` for 4bpp tiles)
///   linking tile/sprite entries to their co-referenced or nearest compatible validated BGR555
///   palette within the same sub-ROM namespace and proximity window;
/// - `mapping.params["width"]` (and `tiles_per_row` when unset) in tiles (`1..=32`) inferred from
///   GBA screen-grid geometry and vertical seam-continuity scoring;
/// - `mapping.inner_format` (`gfx.gba-tiles-4bpp`, `gfx.gba-tiles-8bpp`, or `gfx.gba-palette`)
///   when unset (`None`) on `RawImage` tile entries and compressed entries whose decompressed
///   payloads validate as tiles or palettes.
///
/// Never modifies existing entry offsets, sizes, statuses, `format_id`, curated `relations.palette`,
/// `paired_with`, or curated `width`/`tiles_per_row`/`palette_index`/`bpp`/`inner_format` fields.
/// Idempotent when invoked repeatedly.
pub fn enrich_asset_map(rom: &[u8], map: &mut AssetMap) -> EnrichReport {
    let mut report = EnrichReport::default();

    let mut palettes: Vec<PaletteCandidate> = Vec::new();
    let mut tiles: Vec<TileCandidate> = Vec::new();
    let mut compressed_pal_updates: Vec<(usize, String)> = Vec::new();
    let mut padding_barriers: Vec<(u64, u64)> = Vec::new();

    // Pass 1: Collect validated palettes, tile candidates, and structural padding barriers.
    for (idx, entry) in map.entries.iter().enumerate() {
        let Some(off_u64) = entry.offset else {
            continue;
        };
        let off = off_u64 as usize;
        let sz = entry.size as usize;
        if sz == 0 || off.checked_add(sz).is_none_or(|e| e > rom.len()) {
            continue;
        }
        let slice = &rom[off..off + sz];

        // Record large padding barriers that separate distinct ROM banks/sections.
        if entry.status == AssetStatus::Opaque
            && entry.size >= PADDING_BARRIER_MIN_SIZE
            && entry
                .mapping
                .as_ref()
                .and_then(|m| m.opaque_class)
                == Some(OpaqueClass::Padding)
        {
            padding_barriers.push((off_u64, off_u64.saturating_add(entry.size)));
            continue;
        }

        if !matches!(entry.status, AssetStatus::Identified | AssetStatus::Mapped) {
            continue;
        }

        let ns = subrom_namespace(&entry.id).to_string();

        // 1a. Raw BGR555 palette entry.
        if entry.format_id.as_deref() == Some("gfx.gba-palette")
            && (32..=1024).contains(&sz)
            && sz.is_multiple_of(32)
            && decode_palette(slice).is_ok()
        {
            palettes.push(PaletteCandidate {
                entry_idx: idx,
                id: entry.id.clone(),
                offset: off_u64,
                size: entry.size,
                decoded_bytes: sz,
                is_raw: true,
                subrom_ns: ns,
            });
            continue;
        }

        // 1b. Raw-image mapped tile entry.
        if let Some(mapping) = entry
            .mapping
            .as_ref()
            .filter(|m| m.kind == MappingKind::RawImage)
        {
            let bpp = param_u64(mapping, "bpp").unwrap_or(4);
            let tile_bytes = if bpp == 8 { 64usize } else { 32usize };
            if matches!(bpp, 4 | 8) && slice.len() >= tile_bytes {
                let existing_width = param_u64(mapping, "width")
                    .or_else(|| param_u64(mapping, "tiles_per_row"));
                let inferred_width =
                    existing_width.unwrap_or_else(|| infer_tile_grid_width(slice, bpp));
                let uses_high_indices = bpp == 8 && slice.iter().any(|&b| b >= 16);
                let needs_palette = !mapping.relations.contains_key("palette")
                    && mapping.paired_with.is_none();
                tiles.push(TileCandidate {
                    entry_idx: idx,
                    offset: off_u64,
                    size: entry.size,
                    bpp,
                    uses_high_indices,
                    inferred_width,
                    is_compressed: false,
                    codec: None,
                    needs_palette,
                    require_palette_to_enrich: false,
                    subrom_ns: ns,
                });
            }
            continue;
        }

        // 1b-ii. Raw PPU-transferred VRAM graphics (`gfx.gba-vram-bg` / `gfx.gba-vram-obj`).
        // Promote to `MappingKind::RawImage` with tile geometry ONLY when a compatible palette
        // is paired so unpaired VRAM spans remain cleanly typed without missing-palette warnings.
        if entry.mapping.is_none()
            && matches!(
                entry.format_id.as_deref(),
                Some("gfx.gba-vram-bg" | "gfx.gba-vram-obj")
            )
            && slice.len() >= 32
            && slice.len().is_multiple_of(32)
        {
            let (bpp, uses_high_indices, inferred_width) =
                if let Some(info) = classify_tile_payload(slice) {
                    (info.bpp, info.uses_high_indices, info.inferred_width)
                } else {
                    (4, false, infer_tile_grid_width(slice, 4))
                };
            tiles.push(TileCandidate {
                entry_idx: idx,
                offset: off_u64,
                size: entry.size,
                bpp,
                uses_high_indices,
                inferred_width,
                is_compressed: false,
                codec: None,
                needs_palette: true,
                require_palette_to_enrich: true,
                subrom_ns: ns,
            });
            continue;
        }

        // 1c. Compressed entries (auto-identified `compress.*` or mapped `MappingKind::Compressed`).
        let is_compressed = entry
            .mapping
            .as_ref()
            .is_some_and(|m| m.kind == MappingKind::Compressed)
            || (entry.mapping.is_none()
                && entry
                    .format_id
                    .as_deref()
                    .is_some_and(|f| f.starts_with("compress.")));
        if !is_compressed {
            continue;
        }

        let codec = entry
            .mapping
            .as_ref()
            .and_then(|m| param_str(m, "codec"))
            .or(entry.format_id.as_deref())
            .unwrap_or("lz77")
            .to_string();

        let existing_inner = entry
            .mapping
            .as_ref()
            .and_then(|m| m.inner_format.as_deref());

        match existing_inner {
            Some("gfx.gba-palette") => {
                if let Ok(dec) = decode_compressed_slice(&codec, slice) {
                    if (dec.len() == 32 || dec.len() == 512) && decode_palette(&dec).is_ok() {
                        palettes.push(PaletteCandidate {
                            entry_idx: idx,
                            id: entry.id.clone(),
                            offset: off_u64,
                            size: entry.size,
                            decoded_bytes: dec.len(),
                            is_raw: false,
                            subrom_ns: ns,
                        });
                    }
                }
            }
            Some("gfx.gba-tiles-4bpp" | "gfx.gba-tiles-8bpp") => {
                let explicit_bpp = if existing_inner == Some("gfx.gba-tiles-8bpp") {
                    8u64
                } else {
                    4u64
                };
                let bpp = entry
                    .mapping
                    .as_ref()
                    .and_then(|m| param_u64(m, "bpp"))
                    .unwrap_or(explicit_bpp);
                let existing_width = entry.mapping.as_ref().and_then(|m| {
                    param_u64(m, "width").or_else(|| param_u64(m, "tiles_per_row"))
                });
                let needs_palette = entry.mapping.as_ref().is_none_or(|m| {
                    !m.relations.contains_key("palette") && m.paired_with.is_none()
                });
                let (inferred_width, uses_high_indices) =
                    if existing_width.is_none() || (bpp == 8 && needs_palette) {
                        if let Ok(dec) = decode_compressed_slice(&codec, slice) {
                            let w = existing_width
                                .unwrap_or_else(|| infer_tile_grid_width(&dec, bpp));
                            let hi = bpp == 8 && dec.iter().any(|&b| b >= 16);
                            (w, hi)
                        } else {
                            continue;
                        }
                    } else {
                        (existing_width.unwrap_or(16), false)
                    };
                tiles.push(TileCandidate {
                    entry_idx: idx,
                    offset: off_u64,
                    size: entry.size,
                    bpp,
                    uses_high_indices,
                    inferred_width,
                    is_compressed: true,
                    codec: Some(codec),
                    needs_palette,
                    require_palette_to_enrich: false,
                    subrom_ns: ns,
                });
            }
            Some(_) => {
                // Curated non-tile, non-palette inner_format — leave untouched.
            }
            None => {
                let Ok(dec) = decode_compressed_slice(&codec, slice) else {
                    continue;
                };
                if is_valid_compressed_palette(&dec) {
                    compressed_pal_updates.push((idx, codec));
                    palettes.push(PaletteCandidate {
                        entry_idx: idx,
                        id: entry.id.clone(),
                        offset: off_u64,
                        size: entry.size,
                        decoded_bytes: dec.len(),
                        is_raw: false,
                        subrom_ns: ns,
                    });
                } else if let Some(info) = classify_tile_payload(&dec) {
                    let needs_palette = entry.mapping.as_ref().is_none_or(|m| {
                        !m.relations.contains_key("palette") && m.paired_with.is_none()
                    });
                    tiles.push(TileCandidate {
                        entry_idx: idx,
                        offset: off_u64,
                        size: entry.size,
                        bpp: info.bpp,
                        uses_high_indices: info.uses_high_indices,
                        inferred_width: info.inferred_width,
                        is_compressed: true,
                        codec: Some(codec),
                        needs_palette,
                        require_palette_to_enrich: false,
                        subrom_ns: ns,
                    });
                }
            }
        }
    }

    report.tile_entries_total = tiles.len();

    // Pass 2: Build palette pairing (pointer-table co-reference first, conservative proximity fallback).
    padding_barriers.sort_unstable();
    palettes.sort_by_key(|p| p.offset);

    let any_needs_palette = tiles.iter().any(|t| t.needs_palette);
    let mut chosen_palettes: Vec<Option<usize>> = vec![None; tiles.len()];

    if any_needs_palette && !palettes.is_empty() {
        // Map tracked entry offsets to their indices in `tiles` / `palettes` for fast pointer-site pairing.
        let mut tile_by_off: HashMap<usize, Vec<usize>> = HashMap::new();
        for (ti, t) in tiles.iter().enumerate() {
            if t.needs_palette {
                tile_by_off.entry(t.offset as usize).or_default().push(ti);
            }
        }
        let mut pal_by_off: HashMap<usize, Vec<usize>> = HashMap::new();
        for (pi, p) in palettes.iter().enumerate() {
            pal_by_off.entry(p.offset as usize).or_default().push(pi);
        }

        // Single-pass 4-byte-aligned ROM pointer scan collecting up to 4 pointer sites per tracked asset.
        let mut tile_ptr_sites: Vec<Vec<usize>> = vec![Vec::new(); tiles.len()];
        let mut pal_ptr_sites: Vec<(usize, usize)> = Vec::new(); // (rom_site, pal_idx)

        let rom_len_u32 = u32::try_from(rom.len().min(gba_rom::MAX_ROM_SIZE)).unwrap_or(0);
        let bus_end = ROM_BUS_BASE.saturating_add(rom_len_u32);
        let mut pal_site_counts: Vec<u8> = vec![0; palettes.len()];

        for (word_idx, chunk) in rom.as_chunks::<4>().0.iter().enumerate() {
            let word = u32::from_le_bytes(*chunk);
            if word >= ROM_BUS_BASE && word < bus_end {
                let target = (word - ROM_BUS_BASE) as usize;
                let site = word_idx * 4;
                if let Some(t_list) = tile_by_off.get(&target) {
                    for &ti in t_list {
                        if tile_ptr_sites[ti].len() < 4 {
                            tile_ptr_sites[ti].push(site);
                        }
                    }
                }
                if let Some(p_list) = pal_by_off.get(&target) {
                    for &pi in p_list {
                        if pal_site_counts[pi] < 4 {
                            pal_site_counts[pi] += 1;
                            pal_ptr_sites.push((site, pi));
                        }
                    }
                }
            }
        }
        pal_ptr_sites.sort_unstable_by_key(|&(site, _)| site);

        for (ti, tile) in tiles.iter().enumerate() {
            if !tile.needs_palette {
                continue;
            }

            // 2a. Highest-confidence rule: co-referenced ROM pointer pair within <= 32 bytes.
            let mut best_coref: Option<(usize, u8, usize)> = None; // (site_dist, tie_rank, pal_idx)
            for &t_site in &tile_ptr_sites[ti] {
                let lo_site = t_site.saturating_sub(PALETTE_PTR_CO_REF_WINDOW);
                let hi_site = t_site.saturating_add(PALETTE_PTR_CO_REF_WINDOW);
                let start_idx = pal_ptr_sites.partition_point(|&(s, _)| s < lo_site);
                for &(p_site, pi) in &pal_ptr_sites[start_idx..] {
                    if p_site > hi_site {
                        break;
                    }
                    let pal = &palettes[pi];
                    if pal.entry_idx == tile.entry_idx || !palette_compatible_with_tile(pal, tile) {
                        continue;
                    }
                    let dist = t_site.abs_diff(p_site);
                    let tie_rank = palette_preference_rank(pal, tile);
                    let cand = (dist, tie_rank, pi);
                    if best_coref.is_none_or(|b| cand < b) {
                        best_coref = Some(cand);
                    }
                }
            }
            if let Some((_, _, pi)) = best_coref {
                chosen_palettes[ti] = Some(pi);
                continue;
            }

            // 2b. Conservative proximity window (<= 64 KiB, same sub-ROM, no large padding barrier).
            let t_start = tile.offset;
            let t_end = tile.offset.saturating_add(tile.size);
            let win_lo = t_start.saturating_sub(PALETTE_PROXIMITY_WINDOW);
            let win_hi = t_end.saturating_add(PALETTE_PROXIMITY_WINDOW);

            let start_pi = palettes.partition_point(|p| p.offset.saturating_add(p.size) < win_lo);
            let mut best_prox: Option<(u64, u8, u8, usize)> = None; // (effective_gap, pref_rank, after_flag, pal_idx)

            for (pi, pal) in palettes.iter().enumerate().skip(start_pi) {
                if pal.offset > win_hi {
                    break;
                }
                if pal.entry_idx == tile.entry_idx || !palette_compatible_with_tile(pal, tile) {
                    continue;
                }
                let p_start = pal.offset;
                let p_end = pal.offset.saturating_add(pal.size);
                let (gap, span_lo, span_hi, after_flag) = if p_end <= t_start {
                    (t_start - p_end, p_end, t_start, 0u8)
                } else if t_end <= p_start {
                    (p_start - t_end, t_end, p_start, 1u8)
                } else {
                    continue;
                };
                if gap > PALETTE_PROXIMITY_WINDOW {
                    continue;
                }
                if crosses_padding_barrier(&padding_barriers, span_lo, span_hi) {
                    continue;
                }
                let pref_rank = palette_preference_rank(pal, tile);
                // Give a small 256-byte preference to exact BPP-size match so adjacent 32B/512B ties resolve cleanly.
                let effective_gap = gap.saturating_add(u64::from(pref_rank) * 128);
                let cand = (effective_gap, pref_rank, after_flag, pi);
                if best_prox.is_none_or(|b| cand < b) {
                    best_prox = Some(cand);
                }
            }

            if let Some((_, _, _, pi)) = best_prox {
                chosen_palettes[ti] = Some(pi);
            }
        }
    }

    // Pass 3: Apply non-destructive enrichments to entries.
    for (entry_idx, codec) in compressed_pal_updates {
        let entry = &mut map.entries[entry_idx];
        let mapping = entry.mapping.get_or_insert_with(|| {
            let mut params = serde_json::Map::new();
            params.insert("codec".to_string(), serde_json::json!(codec));
            AssetMapping {
                kind: MappingKind::Compressed,
                schema_ref: None,
                params: Some(params),
                paired_with: None,
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: None,
                evidence: Some("auto-classified compressed BGR555 palette".to_string()),
            }
        });
        if mapping.inner_format.is_none() {
            mapping.inner_format = Some("gfx.gba-palette".to_string());
            report.compressed_palettes_classified += 1;
        }
    }

    for (ti, tile) in tiles.iter().enumerate() {
        let pal_id = chosen_palettes[ti].map(|pi| palettes[pi].id.clone());
        if tile.require_palette_to_enrich && pal_id.is_none() {
            continue;
        }
        let entry = &mut map.entries[tile.entry_idx];

        let mapping = entry.mapping.get_or_insert_with(|| {
            let mut params = serde_json::Map::new();
            if let Some(ref c) = tile.codec {
                params.insert("codec".to_string(), serde_json::json!(c));
            }
            AssetMapping {
                kind: if tile.is_compressed {
                    MappingKind::Compressed
                } else {
                    MappingKind::RawImage
                },
                schema_ref: None,
                params: Some(params),
                paired_with: None,
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: None,
                evidence: Some("auto-enriched tile geometry and palette relation".to_string()),
            }
        });

        if mapping.inner_format.is_none() {
            let fmt = if tile.bpp == 8 {
                "gfx.gba-tiles-8bpp"
            } else {
                "gfx.gba-tiles-4bpp"
            };
            mapping.inner_format = Some(fmt.to_string());
        }

        let params = mapping.params.get_or_insert_with(serde_json::Map::new);
        if tile.is_compressed && !params.contains_key("codec") {
            if let Some(ref c) = tile.codec {
                params.insert("codec".to_string(), serde_json::json!(c));
            }
        }
        if !params.contains_key("bpp") {
            params.insert("bpp".to_string(), serde_json::json!(tile.bpp));
        }

        if !params.contains_key("width") {
            let w = params
                .get("tiles_per_row")
                .and_then(serde_json::Value::as_u64)
                .filter(|&v| v >= 1)
                .unwrap_or(tile.inferred_width);
            params.insert("width".to_string(), serde_json::json!(w));
            if !params.contains_key("tiles_per_row") {
                params.insert("tiles_per_row".to_string(), serde_json::json!(w));
            }
            report.widths_added += 1;
        }

        if !mapping.relations.contains_key("palette") && mapping.paired_with.is_none() {
            if let Some(pid) = pal_id {
                mapping
                    .relations
                    .insert("palette".to_string(), StringOrVec::One(pid));
                if tile.bpp == 4 && !params.contains_key("palette_index") {
                    params.insert("palette_index".to_string(), serde_json::json!(0));
                }
                report.palette_relations_added += 1;
            }
        }
    }

    report
}

fn palette_compatible_with_tile(pal: &PaletteCandidate, tile: &TileCandidate) -> bool {
    if pal.subrom_ns != tile.subrom_ns {
        return false;
    }
    if tile.bpp == 8 && tile.uses_high_indices && pal.decoded_bytes < 512 {
        return false;
    }
    true
}

fn palette_preference_rank(pal: &PaletteCandidate, tile: &TileCandidate) -> u8 {
    let size_mismatch = if tile.bpp == 8 {
        u8::from(pal.decoded_bytes < 512)
    } else {
        u8::from(pal.decoded_bytes != 32)
    };
    let compressed_penalty = u8::from(!pal.is_raw);
    size_mismatch * 2 + compressed_penalty
}

fn crosses_padding_barrier(barriers: &[(u64, u64)], lo: u64, hi: u64) -> bool {
    if lo >= hi || barriers.is_empty() {
        return false;
    }
    let idx = barriers.partition_point(|&(_, end)| end <= lo);
    barriers.get(idx).is_some_and(|&(start, _)| start < hi)
}

fn is_valid_compressed_palette(dec: &[u8]) -> bool {
    (dec.len() == 32 && is_plausible_bgr555_palette(dec, 6))
        || (dec.len() == 512 && is_plausible_bgr555_palette(dec, 32))
}

/// Classify a decompressed payload as a 4bpp or 8bpp GBA tile sheet, rejecting text,
/// tilemaps, pointer tables, uniform buffers, and high-entropy non-tile noise.
fn classify_tile_payload(dec: &[u8]) -> Option<TilePayloadInfo> {
    if dec.len() < 32 || !dec.len().is_multiple_of(32) {
        return None;
    }

    // Reject uniform/constant buffers (e.g. all 0x00 or all 0xFF).
    let first = dec[0];
    if dec.iter().all(|&b| b == first) {
        return None;
    }

    let sample_len = dec.len().min(4096);
    let sample = &dec[..sample_len];

    // Reject printable ASCII text blobs: require >= 80% printable ASCII, >= 50% letters/spaces,
    // low 4bpp same-nibble-pair ratio (< 40%), and low adjacent-byte repetition (< 25%) so
    // neither 4bpp nor 8bpp tiles using byte values in 0x20..=0x7E are misrejected.
    let mut non_zero = 0usize;
    let mut ascii_printable = 0usize;
    let mut ascii_alpha_space = 0usize;
    let mut same_nibble_nz = 0usize;
    let mut same_adj_nz = 0usize;
    let mut prev_b = 0u8;
    for &b in sample {
        if b != 0 {
            non_zero += 1;
            if matches!(b, 0x20..=0x7E | b'\n' | b'\r' | b'\t') {
                ascii_printable += 1;
            }
            if b.is_ascii_alphabetic() || b == b' ' {
                ascii_alpha_space += 1;
            }
            if (b & 0x0F) == (b >> 4) {
                same_nibble_nz += 1;
            }
            if b == prev_b {
                same_adj_nz += 1;
            }
        }
        prev_b = b;
    }
    if non_zero >= 16
        && ascii_printable.saturating_mul(5) >= non_zero.saturating_mul(4)
        && ascii_alpha_space.saturating_mul(2) >= non_zero
        && same_nibble_nz.saturating_mul(5) < non_zero.saturating_mul(2)
        && same_adj_nz.saturating_mul(4) < non_zero
    {
        return None;
    }

    // Reject pointer tables / ROM address arrays (>= 25% of 32-bit words in 0x08/0x02/0x03 space).
    if sample_len >= 32 {
        let words = sample.as_chunks::<4>().0;
        let ptr_hits = words
            .iter()
            .filter(|w| {
                let v = u32::from_le_bytes(**w);
                (0x0800_0000..0x0A00_0000).contains(&v)
                    || (0x0200_0000..0x0204_0000).contains(&v)
                    || (0x0300_0000..0x0300_8000).contains(&v)
            })
            .count();
        if ptr_hits.saturating_mul(4) >= words.len() {
            return None;
        }
    }

    // Reject standard GBA BG tilemaps (sequential u16 tile indices on screenblock sizes).
    if matches!(dec.len(), 1200 | 1280 | 2048 | 4096 | 8192) {
        let u16s = sample.as_chunks::<2>().0;
        if u16s.len() >= 16 {
            let mut seq_hits = 0usize;
            for pair in u16s.windows(2) {
                let a = u16::from_le_bytes(pair[0]) & 0x03FF;
                let b = u16::from_le_bytes(pair[1]) & 0x03FF;
                if b == a.wrapping_add(1) {
                    seq_hits += 1;
                }
            }
            if seq_hits.saturating_mul(5) >= u16s.len().saturating_mul(2) {
                return None;
            }
        }
    }

    // Measure 4bpp vs 8bpp spatial pixel coherence across sampled tiles.
    let score_4bpp = measure_tile_coherence_4bpp(dec);
    let score_8bpp = if dec.len().is_multiple_of(64) {
        measure_tile_coherence_8bpp(dec)
    } else {
        0.0
    };

    // Require at least modest spatial coherence to avoid classifying arbitrary binary tables as tiles.
    if score_4bpp < 0.14 && score_8bpp < 0.14 {
        return None;
    }

    let mut distinct_bytes = [false; 256];
    let mut distinct_count = 0usize;
    for &b in sample {
        if !distinct_bytes[b as usize] {
            distinct_bytes[b as usize] = true;
            distinct_count += 1;
        }
    }

    let bpp = if dec.len().is_multiple_of(64)
        && distinct_count >= 17
        && score_8bpp > score_4bpp + 0.12
    {
        8u64
    } else {
        4u64
    };

    let uses_high_indices = bpp == 8 && dec.iter().any(|&b| b >= 16);
    let inferred_width = infer_tile_grid_width(dec, bpp);

    Some(TilePayloadInfo {
        bpp,
        uses_high_indices,
        inferred_width,
    })
}

fn measure_tile_coherence_4bpp(data: &[u8]) -> f64 {
    let tiles = (data.len() / 32).min(128);
    let mut nz_pairs = 0u64;
    let mut nz_matches = 0u64;
    for t in 0..tiles {
        let base = t * 32;
        let mut px = [0u8; 64];
        for i in 0..32 {
            let b = data[base + i];
            px[i * 2] = b & 0x0F;
            px[i * 2 + 1] = b >> 4;
        }
        for y in 0..8 {
            for x in 0..7 {
                let a = px[y * 8 + x];
                let b = px[y * 8 + x + 1];
                if a != 0 || b != 0 {
                    nz_pairs += 1;
                    if a == b {
                        nz_matches += 1;
                    }
                }
            }
        }
        for y in 0..7 {
            for x in 0..8 {
                let a = px[y * 8 + x];
                let b = px[(y + 1) * 8 + x];
                if a != 0 || b != 0 {
                    nz_pairs += 1;
                    if a == b {
                        nz_matches += 1;
                    }
                }
            }
        }
    }
    if nz_pairs == 0 {
        0.0
    } else {
        nz_matches as f64 / nz_pairs as f64
    }
}

fn measure_tile_coherence_8bpp(data: &[u8]) -> f64 {
    let tiles = (data.len() / 64).min(128);
    let mut nz_pairs = 0u64;
    let mut nz_matches = 0u64;
    for t in 0..tiles {
        let tile = &data[t * 64..(t + 1) * 64];
        for y in 0..8 {
            for x in 0..7 {
                let a = tile[y * 8 + x];
                let b = tile[y * 8 + x + 1];
                if a != 0 || b != 0 {
                    nz_pairs += 1;
                    if a == b {
                        nz_matches += 1;
                    }
                }
            }
        }
        for y in 0..7 {
            for x in 0..8 {
                let a = tile[y * 8 + x];
                let b = tile[(y + 1) * 8 + x];
                if a != 0 || b != 0 {
                    nz_pairs += 1;
                    if a == b {
                        nz_matches += 1;
                    }
                }
            }
        }
    }
    if nz_pairs == 0 {
        0.0
    } else {
        nz_matches as f64 / nz_pairs as f64
    }
}

/// Infer canonical tile-grid width (in 8x8 tiles, `1..=32`) using GBA screen-grid priors
/// combined with vertical seam-continuity scoring between tile `t` (bottom row) and tile
/// `t + width` (top row).
pub(crate) fn infer_tile_grid_width(data: &[u8], bpp: u64) -> u64 {
    let tile_bytes = if bpp == 8 { 64usize } else { 32usize };
    let total_tiles = data.len() / tile_bytes;
    if total_tiles <= 1 {
        return 1;
    }

    let sample_n = total_tiles.min(MAX_ENRICH_SEAM_TILES);
    let mut top_rows: Vec<[u8; 8]> = Vec::with_capacity(sample_n);
    let mut bot_rows: Vec<[u8; 8]> = Vec::with_capacity(sample_n);

    if bpp == 8 {
        for t in 0..sample_n {
            let base = t * 64;
            let mut top = [0u8; 8];
            let mut bot = [0u8; 8];
            top.copy_from_slice(&data[base..base + 8]);
            bot.copy_from_slice(&data[base + 56..base + 64]);
            top_rows.push(top);
            bot_rows.push(bot);
        }
    } else {
        for t in 0..sample_n {
            let base = t * 32;
            let mut top = [0u8; 8];
            let mut bot = [0u8; 8];
            for i in 0..4 {
                let bt = data[base + i];
                top[i * 2] = bt & 0x0F;
                top[i * 2 + 1] = bt >> 4;
                let bb = data[base + 28 + i];
                bot[i * 2] = bb & 0x0F;
                bot[i * 2 + 1] = bb >> 4;
            }
            top_rows.push(top);
            bot_rows.push(bot);
        }
    }

    // Build candidate width list in 1..=32 (all divisors of total_tiles + standard GBA widths).
    let max_w = total_tiles.min(32);
    let mut candidates: Vec<usize> = Vec::with_capacity(16);
    for w in 1..=max_w {
        if total_tiles.is_multiple_of(w)
            || matches!(w, 1 | 2 | 4 | 8 | 12 | 16 | 20 | 24 | 30 | 32)
        {
            candidates.push(w);
        }
    }

    let mut best_w = max_w.min(16);
    let mut best_score = f64::NEG_INFINITY;

    for &w in &candidates {
        let seam_score = if w < sample_n {
            let pairs = sample_n - w;
            let mut nz_pairs = 0u64;
            let mut nz_matches = 0u64;
            let mut all_matches = 0u64;
            let total_px = (pairs * 8) as u64;
            for t in 0..pairs {
                let bot = bot_rows[t];
                let top = top_rows[t + w];
                for x in 0..8 {
                    let a = bot[x];
                    let b = top[x];
                    if a == b {
                        all_matches += 1;
                        if a != 0 {
                            nz_matches += 1;
                            nz_pairs += 1;
                        }
                    } else if a != 0 || b != 0 {
                        nz_pairs += 1;
                    }
                }
            }
            if nz_pairs > 0 {
                (nz_matches as f64 / nz_pairs as f64) * 0.75
                    + (all_matches as f64 / total_px as f64) * 0.25
            } else {
                0.0
            }
        } else {
            // Single-row horizontal strip (w == total_tiles <= 32): modest baseline so
            // multi-row widths with real vertical seams win, while pure strips still pick w == N.
            0.15
        };

        // Geometry & GBA screen-grid priors.
        let mut prior = 0.0f64;
        if total_tiles.is_multiple_of(w) {
            prior += 0.08;
            if matches!(w, 1 | 2 | 4 | 8 | 16 | 32) {
                prior += 0.04;
            }
            if w * w == total_tiles {
                prior += 0.04;
            }
        }
        // Full GBA 240x160 screen = 30x20 tiles (600 tiles) or 30-tile-wide BG strips.
        if w == 30 && (total_tiles == 600 || (total_tiles >= 300 && total_tiles.is_multiple_of(30)))
        {
            prior += 0.12;
        }
        // Standard 32x32 GBA BG screenblock (1024 tiles) or 32-wide BG banks.
        if w == 32 && (total_tiles == 1024 || (total_tiles >= 512 && total_tiles.is_multiple_of(32)))
        {
            prior += 0.06;
        }
        // Avoid degenerately picking width=1 when multi-column tile layouts exist.
        if w == 1 && total_tiles >= 4 {
            prior -= 0.06;
        }

        let total = seam_score + prior;
        if total > best_score {
            best_score = total;
            best_w = w;
        }
    }

    best_w as u64
}

// -----------------------------------------------------------------------------
// Verification
// -----------------------------------------------------------------------------

/// Verify an [`AssetMap`] against `rom`, checking schema metadata, fingerprint,
/// bounds, SHA-256 digests, and test-decoding every `identified` and `mapped` entry.
pub fn verify_asset_map(rom: &[u8], map: &AssetMap) -> VerifyReport {
    let mut errors = Vec::new();
    let total_bytes = rom.len() as u64;

    if map.schema != ASSET_MAP_SCHEMA {
        errors.push(format!(
            "unexpected schema {:?} (expected {:?})",
            map.schema, ASSET_MAP_SCHEMA
        ));
    }
    if map.schema_version != ASSET_MAP_SCHEMA_VERSION {
        errors.push(format!(
            "unexpected schema_version {} (expected {})",
            map.schema_version, ASSET_MAP_SCHEMA_VERSION
        ));
    }
    if let Some(expected_sha) = &map.media.fingerprint.rom_sha256 {
        let actual_sha = sha256_hex(rom);
        if !expected_sha.eq_ignore_ascii_case(&actual_sha) {
            errors.push(format!(
                "rom_sha256 mismatch: map has {expected_sha}, ROM has {actual_sha}"
            ));
        }
    }
    if let Some(expected_total) = map.media.total_bytes {
        if expected_total != total_bytes {
            errors.push(format!(
                "media.total_bytes mismatch: map has {expected_total}, ROM has {total_bytes}"
            ));
        }
    }

    for (idx, region) in map.free_space.iter().enumerate() {
        if region
            .offset
            .checked_add(region.size)
            .is_none_or(|end| end > total_bytes)
        {
            errors.push(format!(
                "free_space[{idx}] range 0x{:X}..+{} exceeds ROM length {total_bytes}",
                region.offset, region.size
            ));
        }
    }

    let entry_by_id: HashMap<&str, &AssetEntry> =
        map.entries.iter().map(|e| (e.id.as_str(), e)).collect();

    let mut identified_bytes = 0u64;
    let mut mapped_bytes = 0u64;
    let mut opaque_bytes = 0u64;
    let mut unknown_bytes = 0u64;
    let mut identified_count = 0usize;
    let mut mapped_count = 0usize;
    let mut opaque_count = 0usize;
    let mut unknown_count = 0usize;
    let mut entries_decoded = 0usize;

    let mut intervals: Vec<(u64, u64, &str)> = Vec::with_capacity(map.entries.len());
    let mut strided_dir_index: Option<gba_rom::formats::strided_dir_archive::StridedDirIndex> =
        None;

    for entry in &map.entries {
        match entry.status {
            AssetStatus::Identified => {
                identified_bytes = identified_bytes.saturating_add(entry.size);
                identified_count += 1;
            }
            AssetStatus::Mapped => {
                mapped_bytes = mapped_bytes.saturating_add(entry.size);
                mapped_count += 1;
            }
            AssetStatus::Opaque => {
                opaque_bytes = opaque_bytes.saturating_add(entry.size);
                opaque_count += 1;
            }
            AssetStatus::Unknown => {
                unknown_bytes = unknown_bytes.saturating_add(entry.size);
                unknown_count += 1;
            }
        }

        let Some(off_u64) = entry.offset else {
            errors.push(format!("entry {:?} is missing `offset`", entry.id));
            continue;
        };
        let end_u64 = match off_u64.checked_add(entry.size) {
            Some(e) if e <= total_bytes => e,
            _ => {
                errors.push(format!(
                    "entry {:?} range 0x{:X}..+{} exceeds ROM length {}",
                    entry.id, off_u64, entry.size, total_bytes
                ));
                continue;
            }
        };
        intervals.push((off_u64, end_u64, entry.id.as_str()));

        let off = off_u64 as usize;
        let end = end_u64 as usize;
        let slice = &rom[off..end];

        if let Some(expected_sha) = &entry.sha256 {
            let actual = sha256_hex(slice);
            if !expected_sha.eq_ignore_ascii_case(&actual) {
                errors.push(format!(
                    "entry {:?} sha256 mismatch: expected {expected_sha}, got {actual}",
                    entry.id
                ));
                continue;
            }
        }

        for (idx, pref) in entry.references.iter().enumerate() {
            if pref.width == 0 {
                errors.push(format!(
                    "entry {:?} references[{idx}] has invalid width 0",
                    entry.id
                ));
            } else if pref
                .at
                .checked_add(u64::from(pref.width))
                .is_none_or(|end| end > total_bytes)
            {
                errors.push(format!(
                    "entry {:?} references[{idx}] range 0x{:X}..+{} exceeds ROM length {total_bytes}",
                    entry.id, pref.at, pref.width
                ));
            }
        }

        if matches!(entry.status, AssetStatus::Identified | AssetStatus::Mapped) {
            match test_decode_entry(
                rom,
                entry,
                slice,
                &entry_by_id,
                map.shared.as_ref(),
                &mut strided_dir_index,
            ) {
                Ok(()) => entries_decoded += 1,
                Err(err) => errors.push(format!("entry {:?} decode failed: {err}", entry.id)),
            }
        }
    }

    // Check for overlapping extents
    intervals.sort_by_key(|&(s, e, _)| (s, e));
    for pair in intervals.windows(2) {
        let (s1, e1, id1) = pair[0];
        let (s2, _e2, id2) = pair[1];
        if s2 < e1 {
            errors.push(format!(
                "overlapping entries {id1:?} (0x{s1:X}..0x{e1:X}) and {id2:?} (starts at 0x{s2:X})"
            ));
        }
    }

    let accounted_bytes = identified_bytes
        .saturating_add(mapped_bytes)
        .saturating_add(opaque_bytes)
        .saturating_add(unknown_bytes);
    let pct = |bytes: u64| -> f64 {
        if total_bytes == 0 {
            0.0
        } else {
            ((bytes as f64 / total_bytes as f64) * 100.0 * 100.0).round() / 100.0
        }
    };
    let covered_bytes = identified_bytes
        .saturating_add(mapped_bytes)
        .saturating_add(opaque_bytes);

    VerifyReport {
        valid: errors.is_empty(),
        total_bytes,
        accounted_bytes,
        identified_bytes,
        mapped_bytes,
        opaque_bytes,
        unknown_bytes,
        identified_count,
        mapped_count,
        opaque_count,
        unknown_count,
        identified_pct: pct(identified_bytes),
        mapped_pct: pct(mapped_bytes),
        opaque_pct: pct(opaque_bytes),
        unknown_pct: pct(unknown_bytes),
        coverage_pct: pct(covered_bytes),
        entries_checked: map.entries.len(),
        entries_decoded,
        errors,
    }
}

/// Return `true` when `entry` is a declarative `formatkit.schema/1` data entry
/// (either `format_id == "gba.data.schema"` or `mapping.kind == MappingKind::Schema`).
pub fn is_schema_entry(entry: &AssetEntry) -> bool {
    entry.format_id.as_deref() == Some(FORMAT_ID_DATA_SCHEMA)
        || entry
            .mapping
            .as_ref()
            .is_some_and(|m| m.kind == MappingKind::Schema)
}

/// Resolve a declarative schema entry's `(schema_json, header_bytes, trailer_bytes)`.
///
/// Prefers `mapping.schema_ref` resolved against `shared["schemas"]` (per
/// `formatkit.asset-map.v1`), falling back to inline `mapping.params["schema"]`
/// for backward compatibility.
pub fn schema_entry_params<'a>(
    entry: &'a AssetEntry,
    shared: Option<&'a serde_json::Map<String, serde_json::Value>>,
) -> Result<(&'a serde_json::Value, usize, usize), String> {
    let mapping = entry.mapping.as_ref().ok_or_else(|| {
        format!(
            "entry {:?} ({FORMAT_ID_DATA_SCHEMA}) requires mapping.schema_ref or mapping.params.schema",
            entry.id
        )
    })?;
    let schema_val = if let Some(ref_key) = mapping.schema_ref.as_deref() {
        let schemas = shared
            .and_then(|s| s.get("schemas"))
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| {
                format!(
                    "entry {:?} schema_ref {ref_key:?} requires asset map shared.schemas",
                    entry.id
                )
            })?;
        let resolved_key = ref_key
            .strip_prefix("#/shared/schemas/")
            .or_else(|| ref_key.strip_prefix("schemas/"))
            .unwrap_or(ref_key);
        schemas.get(resolved_key).ok_or_else(|| {
            format!(
                "entry {:?} schema_ref {ref_key:?} not found in asset map shared.schemas",
                entry.id
            )
        })?
    } else {
        mapping
            .params
            .as_ref()
            .and_then(|p| p.get("schema"))
            .ok_or_else(|| {
                format!(
                    "entry {:?} ({FORMAT_ID_DATA_SCHEMA}) requires mapping.schema_ref or mapping.params.schema",
                    entry.id
                )
            })?
    };
    let header_bytes_u64 = mapping
        .params
        .as_ref()
        .and_then(|p| p.get("header_bytes"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let header_bytes = usize::try_from(header_bytes_u64).map_err(|_| {
        format!(
            "entry {:?} mapping.params.header_bytes ({header_bytes_u64}) exceeds platform usize",
            entry.id
        )
    })?;
    let trailer_bytes_u64 = mapping
        .params
        .as_ref()
        .and_then(|p| p.get("trailer_bytes"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let trailer_bytes = usize::try_from(trailer_bytes_u64).map_err(|_| {
        format!(
            "entry {:?} mapping.params.trailer_bytes ({trailer_bytes_u64}) exceeds platform usize",
            entry.id
        )
    })?;
    Ok((schema_val, header_bytes, trailer_bytes))
}

fn strip_framing<'a>(
    slice: &'a [u8],
    header_bytes: usize,
    trailer_bytes: usize,
    entry_id: &str,
) -> Result<&'a [u8], String> {
    let total_framing = header_bytes.saturating_add(trailer_bytes);
    if total_framing > slice.len() {
        return Err(format!(
            "entry {entry_id:?} framing (header={header_bytes} + trailer={trailer_bytes}) exceeds slice length {}",
            slice.len()
        ));
    }
    Ok(&slice[header_bytes..slice.len() - trailer_bytes])
}

fn test_decode_entry(
    rom: &[u8],
    entry: &AssetEntry,
    slice: &[u8],
    entry_by_id: &HashMap<&str, &AssetEntry>,
    shared: Option<&serde_json::Map<String, serde_json::Value>>,
    strided_dir_index: &mut Option<gba_rom::formats::strided_dir_archive::StridedDirIndex>,
) -> Result<(), String> {
    let off = entry.offset.unwrap_or(0) as usize;

    if is_schema_entry(entry) {
        let (schema_val, header_bytes, trailer_bytes) = schema_entry_params(entry, shared)?;
        if let Some(mapping) = entry
            .mapping
            .as_ref()
            .filter(|m| m.kind == MappingKind::Compressed)
        {
            let codec = param_str(mapping, "codec").unwrap_or("lz77");
            let decompressed = decode_compressed_slice(codec, slice)?;
            let body = strip_framing(&decompressed, header_bytes, trailer_bytes, &entry.id)?;
            verify_schema_data(schema_val, body).map_err(|e| e.to_string())?;
        } else {
            let body = strip_framing(slice, header_bytes, trailer_bytes, &entry.id)?;
            verify_schema_data(schema_val, body).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    if let Some(mapping) = &entry.mapping {
        return match mapping.kind {
            MappingKind::RawImage => {
                let bpp = param_u64(mapping, "bpp").unwrap_or(4);
                let tile_bytes = match bpp {
                    4 => 32usize,
                    8 => 64usize,
                    other => return Err(format!("unsupported raw-image bpp {other} (expected 4 or 8)")),
                };
                if slice.len() < tile_bytes {
                    return Err(format!(
                        "raw-image slice {} bytes smaller than one {bpp}bpp tile ({tile_bytes} bytes)",
                        slice.len()
                    ));
                }
                if bpp == 4 {
                    decode_tile_4bpp(&slice[..32]).map_err(|e| e.to_string())?;
                } else {
                    decode_tile_8bpp(&slice[..64]).map_err(|e| e.to_string())?;
                }
                if let Some(pal_id) = resolve_palette_id(mapping) {
                    let pal_entry = entry_by_id
                        .get(pal_id)
                        .ok_or_else(|| format!("paired palette {pal_id:?} not found in map"))?;
                    decode_entry_palette(rom, pal_entry)
                        .map_err(|e| format!("paired palette {pal_id:?}: {e}"))?;
                }
                Ok(())
            }
            MappingKind::Compressed => {
                let codec = param_str(mapping, "codec").unwrap_or("lz77");
                decode_compressed_slice(codec, slice)?;
                if let Some(pal_id) = resolve_palette_id(mapping) {
                    let pal_entry = entry_by_id
                        .get(pal_id)
                        .ok_or_else(|| format!("paired palette {pal_id:?} not found in map"))?;
                    decode_entry_palette(rom, pal_entry)
                        .map_err(|e| format!("paired palette {pal_id:?}: {e}"))?;
                }
                Ok(())
            }
            MappingKind::RawAudio => {
                let encoding = param_str(mapping, "encoding").unwrap_or("pcm8");
                let rate = param_u64(mapping, "sample_rate").unwrap_or(13_379) as u32;
                decode_raw_audio_slice(encoding, rate, slice).map(|_| ())
            }
            MappingKind::ExeIndexed
            | MappingKind::Companion
            | MappingKind::Opaque
            | MappingKind::Schema => Ok(()),
        };
    }

    if let Some(fmt) = entry.format_id.as_deref() {
        match fmt {
            "gba.rom-header" => {
                AgbHeader::parse(slice).map_err(|e| e.to_string())?;
            }
            FORMAT_ID_MULTICART_SUBROM => {
                let hdr = AgbHeader::parse(slice).map_err(|e| e.to_string())?;
                if hdr.fixed_value != gba_rom::FIXED_VALUE
                    || !has_agb_nintendo_logo(slice)
                    || (!hdr.is_valid() && (hdr.entry_opcode >> 24) != 0xEA)
                {
                    return Err("invalid multicart sub-ROM header or boot logo".to_string());
                }
            }
            "rom.multiboot" => {
                AgbHeader::parse(slice).map_err(|e| e.to_string())?;
            }
            "archive.pack" | "archive.wayforward" | "archive.sfcd" => {
                parse_archive_at(rom, off).map_err(|e| e.to_string())?;
            }
            FORMAT_ID_PLT_ENGINE
            | FORMAT_ID_IS_ASC03
            | FORMAT_ID_PIFF_RBHF
            | FORMAT_ID_RIFF_SCR
            | FORMAT_ID_ANIM_FRAM
            | FORMAT_ID_MBM_MCM
            | FORMAT_ID_MAP0
            | FORMAT_ID_MTO0
            | FORMAT_ID_BROW
            | FORMAT_ID_PAC3
            | FORMAT_ID_NITRO_GBA
            | FORMAT_ID_JCG_ENGINE
            | FORMAT_ID_MARKER_BUNDLES
            | FORMAT_ID_ANP_ENGINE
            | FORMAT_ID_SCRP
            | FORMAT_ID_NSQ0
            | FORMAT_ID_LV_DIR
            | FORMAT_ID_WEBFOOT
            | FORMAT_ID_CHUNSOFT_SIRO
            | FORMAT_ID_GRIPTONITE_GFX
            | FORMAT_ID_GRIPTONITE_HUFF
            | FORMAT_ID_GRIPTONITE_BG_M3
            | FORMAT_ID_GRIPTONITE_RAW_BG
            | FORMAT_ID_STING_LZ16
            | FORMAT_ID_KONAMI_KCE_CARDBANK
            | FORMAT_ID_A2M_ARCHIVE
            | FORMAT_ID_NATSUME_LE
            | FORMAT_ID_NFP
            | FORMAT_ID_FLIGHTPLAN
            | FORMAT_ID_KONAMI_KCE_CARDART
            | FORMAT_ID_VIDEO_FVGB
            | FORMAT_ID_VIDEO_SVQ1_GBA
            | FORMAT_ID_VV_TILES
            | FORMAT_ID_CLIMAX_AGB
            | FORMAT_ID_ROCKET_2N
            | FORMAT_ID_ORBITAL_TILES
            | FORMAT_ID_EZ00
            | FORMAT_ID_NSP8
            | FORMAT_ID_GIF
            | FORMAT_ID_SABARASA_VFS
            | FORMAT_ID_BANDAI_MMM
            | FORMAT_ID_STREAM53_AUDIO
            | FORMAT_ID_MISTIC_BURP
            | FORMAT_ID_RNC2
            | FORMAT_ID_HUMANSOFT_LZ
            | FORMAT_ID_GRIPTONITE_STRHUFF
            | FORMAT_ID_WINKYSOFT_LZ
            | FORMAT_ID_LHA_LH5
            | FORMAT_ID_MIT_P34
            | FORMAT_ID_ARTOON_PACK
            | FORMAT_ID_TREASURE_GFX
            | FORMAT_ID_JONFS
            | FORMAT_ID_CRAWFISH_LZNP
            | FORMAT_ID_IMPA
            | FORMAT_ID_RARE_HUFF50
            | FORMAT_ID_RARE_AHUFF
            | FORMAT_ID_JORUDAN_LZ
            | FORMAT_ID_ECD_LZSS
            | FORMAT_ID_CULTURE_BRAIN_LZ
            | FORMAT_ID_AUTODESK_FLIC
            | FORMAT_ID_TANTALUS_SPRITE_BANK
            | FORMAT_ID_NATSUME_SPRITE_BANK
            | FORMAT_ID_CAMELOT_SPRITE_BANK
            | FORMAT_ID_CAMELOT_DATA_BANK
            | FORMAT_ID_VV_S3D
            | FORMAT_ID_CAMELOT_TEXT_BANK
            | FORMAT_ID_BANPRESTO_SRW_BANK
            | FORMAT_ID_CRAWFISH_SFA3_BANK
            | FORMAT_ID_VV_RLE_TILEMAP
            | FORMAT_ID_EXIENT_DPCM4
            | FORMAT_ID_RAZORBACK_FMV
            | FORMAT_ID_IN2GAMES_LZSS
            | FORMAT_ID_SILICON_DREAMS_RLE
            | FORMAT_ID_BACKBONE_INDEXED_TILEBANK
            | FORMAT_ID_FLUID_TILEMAP_BANK
            | FORMAT_ID_SHINEN_LZSS
            | FORMAT_ID_VV_3D_ANIM_BANK
            | FORMAT_ID_SCRABBLE_DICT
            | FORMAT_ID_VISUAL_IMPACT_RNC2
            | FORMAT_ID_HELIXE_3D_ANIM_BANK
            | FORMAT_ID_HELIXE_BITMASK_TILEBANK
            | FORMAT_ID_TOSE_70
            | FORMAT_ID_HUDSON_80
            | FORMAT_ID_COMM10_SPRITE_PACK
            | FORMAT_ID_SRW_E0_TEXT
            | FORMAT_ID_VIRTUCRAFT_SPRITE_BANK
            | FORMAT_ID_MAJESCO_BOXING_BANK
            | FORMAT_ID_METRO3D_ANIM_BANK
            | FORMAT_ID_MOBIUS_RLE_SPRITE_BANK
            | FORMAT_ID_EIGHTING_LZ
            | FORMAT_ID_STELLVIA_F2
            | FORMAT_ID_AV_SPRITE_BANK
            | FORMAT_ID_SPD1_RLE
            | FORMAT_ID_YOUKAIDOU_LZSS
            | FORMAT_ID_TAKARA_DPCM
            | FORMAT_ID_TONKINHOUSE_LZ
            | FORMAT_ID_KONAMI_LZFF
            | FORMAT_ID_MARVELOUS_LZ_BANK
            | FORMAT_ID_BROWNIE_U16_BANK
            | FORMAT_ID_TDK_BE24_LZ
            | FORMAT_ID_BANPRESTO_FC_LZ
            | FORMAT_ID_M4A_ELF_ADPCM4
            | FORMAT_ID_SHINEN_LZSH
            | FORMAT_ID_WILL_PACK
            | FORMAT_ID_FF6_LZSS
            | FORMAT_ID_TOSE_MDTP
            | FORMAT_ID_FIRE_EMBLEM_HUFF
            | FORMAT_ID_NINTENDO_BMG1
            | FORMAT_ID_MOBIUS_LZ
            | FORMAT_ID_FULLFAT_3D_MODEL
            | FORMAT_ID_MOBIUS_SKEL_ANIM
            | FORMAT_ID_ARTOON_BE24_LZSS
            | FORMAT_ID_ZLIB_NOTRAILER
            | FORMAT_ID_CRAWFISH_FPS_SPRITE
            | FORMAT_ID_GRAPHICSTATE_COL_SPRITE
            | FORMAT_ID_NAMCO_DICT13
            | FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV
            | FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE
            | FORMAT_ID_VANGUARD_BG_PACK
            | FORMAT_ID_BANPRESTO_SRW_ANIM
            | FORMAT_ID_ASMIK_MAJIN_PORTRAIT
            | FORMAT_ID_ALPHADREAM_DIALOGUE
            | FORMAT_ID_MINDSEYE_SPRITE_BANK
            | FORMAT_ID_KONAMI_KCE_PACK
            | FORMAT_ID_AMUSEMENT_VISION_CHUNK
            | FORMAT_ID_NS_PACK
            | FORMAT_ID_WILL_SPRITE_PACK
            | FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST
            | FORMAT_ID_POCKET_APLIB
            | FORMAT_ID_CRAWFISH_ROW4_TILEBANK
            | FORMAT_ID_BROWNIE_SJIS_SCRIPT
            | FORMAT_ID_SKYWORKS_VOXEL_TERRAIN
            | FORMAT_ID_REFPACK
            | FORMAT_ID_RAYLIGHT_PUCRUNCH
            | FORMAT_ID_JPEG_DQT_RAW
            | FORMAT_ID_GRIPTONITE_LZRLE
            | FORMAT_ID_VIDEO_VV_AF12_LZ77
            | FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG
            | FORMAT_ID_COMM10_LH5_TEXT_BANK
            | FORMAT_ID_COMM10_HUFF_TEXT_BANK
            | FORMAT_ID_EIGHTING_KURURIN_LZ
            | FORMAT_ID_COMM10_KANJI_FONT
            | FORMAT_ID_WEBFOOT_LZ
            | FORMAT_ID_CAMELOT_LZ
            | FORMAT_ID_KONAMI_KCEO_F0
            | FORMAT_ID_PUCRUNCH
            | FORMAT_ID_MARVELOUS_BPE_DATA
            | FORMAT_ID_NAMCO_KW_BPE
            | FORMAT_ID_NAMCO_PF_BPE
            | FORMAT_ID_MAGICPOCKETS_VFS
            | FORMAT_ID_GRIPTONITE_SPRITE_LZRLE
            | FORMAT_ID_MOBIUS_CCSF
            | FORMAT_ID_MOBIUS_LZ_TILESET
            | FORMAT_ID_MOBIUS_GSM_VOICE
            | FORMAT_ID_MOBIUS_SFX_PCM
            | FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK
            | FORMAT_ID_BROWNIE_OFFSET_BANK
            | FORMAT_ID_TORUS_DPAK
            | FORMAT_ID_JPEG_JFIF
            | FORMAT_ID_ALPHADREAM_LZ
            | FORMAT_ID_VANGUARD_SPRITE_PACK
            | FORMAT_ID_INDEPENDENT_ARTS_DAUP
            | FORMAT_ID_VISUAL_IMPACT_VFS
            | FORMAT_ID_VISUAL_IMPACT_LZ87
            | FORMAT_ID_HALFBRICK_HBPAK
            | FORMAT_ID_FULLFAT_SAMPLE_BANK
            | FORMAT_ID_GZIP
            | FORMAT_ID_ZLIB
            | FORMAT_ID_CAPCOM_MMBN_SPRITE
            | FORMAT_ID_VISUAL_IMPACT_VFS_V1
            | FORMAT_ID_MTO_LZPACK
            | FORMAT_ID_BROCCOLI_MCM_PIPELINE
            | FORMAT_ID_BROCCOLI_MMM
            | FORMAT_ID_BROCCOLI_DSC
            | FORMAT_ID_BROCCOLI_DMS
            | FORMAT_ID_CHUNSOFT_AT3P_STANDALONE
            | FORMAT_ID_UBISOFT_MILAN_SOUNDBANK
            | FORMAT_ID_RFX_RAR20
            | FORMAT_ID_EUROCOM_EDL
            | FORMAT_ID_CULTURE_BRAIN_TILE_BANK
            | FORMAT_ID_NST_SOUNDBANK
            | FORMAT_ID_CULTURE_BRAIN_LZ_PACK
            | FORMAT_ID_KONAMI_PAWAPOKE_RLE
            | FORMAT_ID_UBISOFT_MONTREAL_TILEBANK
            | FORMAT_ID_SONIC_BATTLE_SPRITE_BANK
            | FORMAT_ID_VIDEO_VV_VPX2
            | FORMAT_ID_VD_DEV_VC
            | FORMAT_ID_DIMPS_SPRITE_BANK
            | FORMAT_ID_DE_CRS
            | FORMAT_ID_INTI_CREATES_GFX_BANK
            | FORMAT_ID_BARKING_LIZARDS_VFS
            | FORMAT_ID_MORGEN_VFS
            | FORMAT_ID_REL_OFFSET_BANK
            | FORMAT_ID_COUNTED_OFFSET_BANK
            | FORMAT_ID_MTO_GTA_BANK
            | FORMAT_ID_ALPHADREAM_UFB2
            | FORMAT_ID_REL_OFFSET_BANK_U16
            | FORMAT_ID_COUNTED_OFFSET_BANK_U16
            | FORMAT_ID_PAYLOAD_REL_OFFSET_BANK
            | FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK
            | FORMAT_ID_ABS_PTR_BANK
            | FORMAT_ID_REL_OFFSET_BANK_ALIGN2
            | FORMAT_ID_VV_HEADERED_BANK
            | FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE
            | FORMAT_ID_MASS_MEDIA_ADPCM
            | FORMAT_ID_MASS_MEDIA_BOLT
            | FORMAT_ID_CAMELOT_M4A_DPCM
            | FORMAT_ID_MINDSEYE_LZ
            | FORMAT_ID_MOBIUS_LZ12
            | FORMAT_ID_RAZORBACK_PUCRUNCH
            | FORMAT_ID_ART_SPRITE_FRAME_BANK
            | FORMAT_ID_EIGHTING_SPRITE_FRAME
            | FORMAT_ID_KONAMI_MUGENBORG_GFX => {
                validate_studio_format_slice(fmt, slice)?;
            }
            FORMAT_ID_CAPCOM_RMF_BANK => {
                gba_rom::formats::capcom_rmf_bank::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_OFFSET_SIZE_PAIR_TABLE => {
                gba_rom::formats::offset_size_pair_table::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_STRIDED_DIR_ARCHIVE => {
                let idx = strided_dir_index.get_or_insert_with(|| {
                    gba_rom::formats::strided_dir_archive::StridedDirIndex::build(rom)
                });
                idx.validate(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_DETACHED_PTR_BANK => {
                gba_rom::formats::detached_ptr_bank::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_CLIMAX_GFX_BUNDLE => {
                gba_rom::formats::climax_gfx::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_CRAVE_BIBLE_HUFF => {
                gba_rom::formats::crave_bible_huff::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_DIMPS_BG => {
                gba_rom::formats::dimps_stage::validate_bg_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_DIMPS_STAGE_MAP => {
                gba_rom::formats::dimps_stage::validate_stage_map_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_KCEJ_SPRITE_BUNDLE => {
                gba_rom::formats::kcej_bundle::validate_sprite_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_KCEJ_BG_BUNDLE => {
                gba_rom::formats::kcej_bundle::validate_bg_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_KONAMI_KCE_LZ2BIT => {
                gba_rom::formats::konami_kce_lz2bit::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_CAMELOT_ARCHIVE => {
                gba_rom::formats::camelot_archive::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_VV_ISO_LEVEL => {
                gba_rom::formats::vv_iso_level::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_VV_SPRITE_BANK => {
                gba_rom::formats::vv_sprite_bank::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_JUPITER_AOB => {
                gba_rom::formats::jupiter_aob::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_DE_SPRITE_BANK => {
                gba_rom::formats::digitaleclipse::validate_sprite_bank_in_rom(
                    rom,
                    off,
                    slice.len(),
                )
                .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_DE_LEVEL_TABLE => {
                gba_rom::formats::digitaleclipse::validate_level_table_in_rom(
                    rom,
                    off,
                    slice.len(),
                )
                .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_DE_ASSET_TABLE => {
                gba_rom::formats::digitaleclipse_asset_table::validate_in_rom(
                    rom,
                    off,
                    slice.len(),
                )
                .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_VV_ANIM_BANK => {
                gba_rom::formats::vv_anim_bank::validate_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            "video.mobiclip-v1" => {
                MobiclipStreamView::parse_at(rom, off).map_err(|e| e.to_string())?;
            }
            "video.mobiclip-v2" => {
                VxgbStreamView::parse_at(rom, off).map_err(|e| e.to_string())?;
            }
            "compress.bios-lz77" => {
                decode_lz77(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.bios-lz11" => {
                decode_lz11(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.bios-rle" => {
                decode_rle(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.bios-huffman" => {
                decode_huffman(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.bios-diff" => {
                decode_diff_filter(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.rle-excl" => {
                decode_rle_excl(slice, RLE_EXCL_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.sgga" => {
                decode_sgga(slice, SGGA_MAX_OUTPUT).map_err(|e| e.to_string())?;
            }
            "compress.bpe" => {
                decode_bpe_marvelous(slice, BPE_MAX_OUTPUT)
                    .or_else(|_| decode_bpe_namco(slice, BPE_MAX_OUTPUT))
                    .map_err(|e| e.to_string())?;
            }
            "gfx.gba-palette" => {
                decode_palette(slice).map_err(|e| e.to_string())?;
            }
            "gfx.gba-vram-bg" | "gfx.gba-vram-obj" => {
                if slice.len() < 32 || !slice.len().is_multiple_of(32) {
                    return Err(format!(
                        "raw VRAM slice {} bytes not a non-empty 32-byte tile multiple",
                        slice.len()
                    ));
                }
                decode_tile_4bpp(&slice[..32]).map_err(|e| e.to_string())?;
            }
            "audio.m4a-wavedata" => {
                extract_pcm_i8(slice, 16 * 1024 * 1024).map_err(|e| e.to_string())?;
            }
            "audio.m4a-song-header" => {
                validate_m4a_song_header_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.m4a-sequence" => {
                validate_m4a_sequence_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.m4a-voicegroup" => {
                validate_m4a_voicegroup_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.m4a-keysplit-table" => {
                validate_m4a_keysplit_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.m4a-wave-ram" => {
                if slice.len() != 16 {
                    return Err(format!(
                        "m4a wave RAM buffer must be 16 bytes, got {}",
                        slice.len()
                    ));
                }
            }
            "audio.gax-song-header" => {
                validate_gax_song_header_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.gax-sample-table" => {
                validate_gax_sample_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.gax-sequence" => {
                if slice.is_empty() {
                    return Err("gax sequence slice must be non-empty".to_string());
                }
            }
            "audio.gax-instrument-table" => {
                if slice.len() < 4 || !slice.len().is_multiple_of(4) {
                    return Err(format!(
                        "gax instrument table slice {} bytes is not a non-empty 4-byte multiple",
                        slice.len()
                    ));
                }
            }
            "audio.krawall-module" => {
                validate_krawall_module_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.krawall-pattern" => {
                validate_krawall_pattern_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.krawall-sample-table" => {
                validate_krawall_sample_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.kceh-soundbank" => {
                validate_kceh_soundbank_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.kceh-sample-table" => {
                validate_kceh_sample_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.logik-module" => {
                validate_logik_module_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.logik-sample-table" => {
                validate_logik_sample_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.engine-sw-song-table" => {
                validate_engine_sw_song_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.engine-sw-pattern-pool" => {
                if slice.is_empty() {
                    return Err("engine-sw pattern pool slice is empty".to_string());
                }
            }
            "audio.engine-sw-song" => {
                validate_engine_sw_song_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.engine-sw-sfx-table" => {
                validate_engine_sw_sfx_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.natsume-song-table" | "audio.natsume-sample-table" => {
                validate_natsume_ptr_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.natsume-song-header" => {
                validate_natsume_song_header_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.natsume-sequence" => {
                validate_natsume_sequence_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.fullfat-freq-table" => {
                validate_fullfat_freq_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.fullfat-bank-header" => {
                validate_fullfat_bank_header_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.fullfat-sequence" => {
                validate_fullfat_sequence_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.delaney-sample-table" => {
                validate_delaney_sample_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.delaney-song-table" => {
                validate_delaney_song_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.delaney-pattern-table" => {
                validate_delaney_pattern_table_slice(slice).map_err(|e| e.to_string())?;
            }
            "audio.delaney-wave-ram" => {
                if slice.len() != 16 {
                    return Err(format!(
                        "delaney wave RAM slice {} bytes != 16",
                        slice.len()
                    ));
                }
            }
            FORMAT_ID_KRAWALL_VOICE => {
                gba_rom::formats::pcm_voice::validate_krawall_voice_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_GAX_FX_SAMPLE => {
                gba_rom::formats::pcm_voice::validate_gax_fx_sample_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_ENGINE_SW_SFX => {
                gba_rom::formats::pcm_voice::validate_engine_sw_sfx_in_rom(rom, off, slice.len())
                    .map_err(|e| e.to_string())?;
            }
            FORMAT_ID_POINTER_TABLE => {
                if slice.len() < 4 || !slice.len().is_multiple_of(4) {
                    return Err(format!(
                        "pointer table slice {} bytes is not a non-empty 4-byte multiple",
                        slice.len()
                    ));
                }
                let effective_len = rom.len().min(gba_rom::MAX_ROM_SIZE);
                let min_bus = ROM_BUS_BASE + HEADER_SIZE as u32;
                let max_bus = ROM_BUS_BASE + effective_len as u32;
                let mut non_null = 0usize;
                for (idx, &chunk) in slice.as_chunks::<4>().0.iter().enumerate() {
                    let raw = u32::from_le_bytes(chunk);
                    if raw == 0 {
                        continue;
                    }
                    if raw < min_bus || raw >= max_bus {
                        return Err(format!(
                            "pointer table entry #{idx} (0x{raw:08X}) outside valid Wait State 0 ROM range [0x{min_bus:08X}, 0x{max_bus:08X})"
                        ));
                    }
                    non_null += 1;
                }
                if non_null == 0 {
                    return Err("pointer table contains no non-null ROM pointers".to_string());
                }
            }
            FORMAT_ID_TEXT_ASCII_TABLE => {
                gba_rom::formats::ptr_text::validate_ascii_table_slice(slice)?;
            }
            FORMAT_ID_TEXT_SJIS_TABLE => {
                gba_rom::formats::ptr_text::validate_sjis_table_slice(slice)?;
            }
            FORMAT_ID_GFX_TILES_4BPP => {
                gba_rom::formats::ptr_typed_bank::validate_tiles_4bpp_slice(slice)?;
            }
            FORMAT_ID_GFX_TILES_8BPP => {
                gba_rom::formats::ptr_typed_bank::validate_tiles_8bpp_slice(slice)?;
            }
            FORMAT_ID_GFX_TILEMAP => {
                gba_rom::formats::ptr_typed_bank::validate_tilemap_slice(slice)?;
            }
            FORMAT_ID_GFX_FONT_1BPP => {
                gba_rom::formats::sorted_ptr_slicer::validate_font_1bpp_slice(slice)?;
            }
            FORMAT_ID_GFX_BITMAP_RGB555 => {
                gba_rom::formats::contiguous_gfx_banks::validate_bitmap_rgb555_slice(slice)?;
            }
            FORMAT_ID_TEXT_STRING_POOL => {
                gba_rom::formats::ptr_typed_bank::validate_string_pool_slice(slice)?;
            }
            FORMAT_ID_AUDIO_PCM8 => {
                gba_rom::formats::ptr_typed_bank::validate_pcm8_slice(slice)?;
            }
            FORMAT_ID_TEXT_STRING_BANK => {
                gba_rom::formats::contiguous_typed_banks::validate_string_bank_slice(slice)?;
            }
            FORMAT_ID_AUDIO_PCM8_POOL => {
                gba_rom::formats::contiguous_typed_banks::validate_pcm8_pool_slice(
                    slice,
                    rom.len(),
                )
                .or_else(|e| {
                    if entry.id.contains("sandwiched_pcm8_") {
                        gba_rom::formats::contiguous_typed_banks::validate_sandwiched_pcm8_slice(
                            slice,
                            rom.len(),
                        )
                    } else if entry.id.contains("adjacent_pcm8_") {
                        gba_rom::formats::contiguous_typed_banks::validate_adjacent_pcm8_slice(
                            slice,
                            rom.len(),
                        )
                    } else {
                        Err(e)
                    }
                })?;
            }
            FORMAT_ID_ROM_DATA_TABLE => {
                gba_rom::formats::contiguous_typed_banks::validate_data_table_slice(
                    slice,
                    rom.len(),
                )
                .map(|_| ())
                .or_else(|_| gba_rom::formats::ptr_typed_bank::validate_data_table_slice(slice))
                .or_else(|e| {
                    if entry.id.contains("uniform_tbl4_") {
                        gba_rom::formats::low_entropy_struct::validate_uniform_4byte_table_slice(
                            slice,
                        )
                    } else {
                        Err(e)
                    }
                })?;
            }
            "audio.delaney-sample"
            | "audio.ead-sma-sample"
            | "audio.engine-sw-sample"
            | "audio.fullfat-sample"
            | "audio.gax-sample"
            | "audio.hudson-jp-sample"
            | "audio.konami-sample"
            | "audio.krawall-sample"
            | "audio.logik-sample"
            | "audio.musyx-sample"
            | "audio.natsume-sample"
            | "audio.paragon5-sample"
            | "audio.pcm8-raw"
            | "audio.rare-sample"
            | "audio.rd1-sample"
            | "audio.skyworks-hybrid-sample"
            | "audio.skyworks-pcm-sample"
            | "audio.sonix-sample"
            | "audio.southpaw-sample"
            | "audio.torus-gba-sample"
            | "audio.webfoot-sample" => {
                if slice.is_empty() {
                    return Err(format!("{fmt} sample slice must be non-empty"));
                }
            }
            "audio.m4a-song-table" => {
                if slice.len() < 8 || !slice.len().is_multiple_of(8) {
                    return Err(format!(
                        "m4a song table slice {} bytes is not a non-empty 8-byte multiple",
                        slice.len()
                    ));
                }
            }
            "audio.pcm-table" | "audio.rare-track-table" | "audio.rd1-song-table" => {
                if slice.len() < 4 || !slice.len().is_multiple_of(4) {
                    return Err(format!(
                        "{fmt} slice {} bytes is not a non-empty 4-byte multiple",
                        slice.len()
                    ));
                }
            }
            "audio.rare-descriptor" => {
                if slice.len() != 68 {
                    return Err(format!(
                        "rare audio descriptor slice {} bytes != 68",
                        slice.len()
                    ));
                }
            }
            "audio.rare-song-header" => {
                if slice.len() != 20 {
                    return Err(format!(
                        "rare song header slice {} bytes != 20",
                        slice.len()
                    ));
                }
            }
            "audio.rare-sequence" | "audio.rd1-midi" => {
                if slice.is_empty() {
                    return Err(format!("{fmt} slice must be non-empty"));
                }
            }
            "audio.rd1-descriptor" => {
                if slice.len() != 24 {
                    return Err(format!(
                        "rd1 audio descriptor slice {} bytes != 24",
                        slice.len()
                    ));
                }
            }
            "text.ascii-strings" => {
                if slice.is_empty() || !slice.iter().any(|&b| b.is_ascii_graphic()) {
                    return Err(
                        "text.ascii-strings slice must be non-empty with printable ASCII"
                            .to_string(),
                    );
                }
            }
            _ => {
                return Err(format!("unsupported format_id for verification: {fmt}"));
            }
        }
    }

    Ok(())
}

fn entry_slice<'a>(rom: &'a [u8], entry: &AssetEntry) -> Result<&'a [u8], String> {
    let off = entry
        .offset
        .ok_or_else(|| format!("entry {:?} missing offset", entry.id))? as usize;
    let end = off
        .checked_add(entry.size as usize)
        .filter(|&e| e <= rom.len())
        .ok_or_else(|| format!("entry {:?} out of bounds", entry.id))?;
    Ok(&rom[off..end])
}

fn resolve_palette_id(mapping: &AssetMapping) -> Option<&str> {
    mapping
        .relations
        .get("palette")
        .and_then(StringOrVec::first)
        .or_else(|| mapping.paired_with.as_ref().and_then(StringOrVec::first))
}

fn decode_entry_palette(rom: &[u8], pal_entry: &AssetEntry) -> Result<Vec<[u8; 4]>, String> {
    let pal_slice = entry_slice(rom, pal_entry)?;
    let is_compressed = pal_entry
        .mapping
        .as_ref()
        .is_some_and(|m| m.kind == MappingKind::Compressed)
        || pal_entry
            .format_id
            .as_deref()
            .is_some_and(|f| f.starts_with("compress."));
    if is_compressed {
        let codec = pal_entry
            .mapping
            .as_ref()
            .and_then(|m| param_str(m, "codec"))
            .or(pal_entry.format_id.as_deref())
            .unwrap_or("lz77");
        let decoded = decode_compressed_slice(codec, pal_slice)?;
        decode_palette(&decoded).map_err(|e| e.to_string())
    } else {
        decode_palette(pal_slice).map_err(|e| e.to_string())
    }
}

fn param_u64(mapping: &AssetMapping, key: &str) -> Option<u64> {
    mapping.params.as_ref()?.get(key)?.as_u64()
}

fn param_str<'a>(mapping: &'a AssetMapping, key: &str) -> Option<&'a str> {
    mapping.params.as_ref()?.get(key)?.as_str()
}

/// Decompress a ROM slice using any supported `compress.*` format ID or short codec alias.
pub fn decode_compressed_slice(codec: &str, slice: &[u8]) -> Result<Vec<u8>, String> {
    match codec.trim().to_ascii_lowercase().as_str() {
        "lz77" | "bios-lz77" | "lz77-vram" | "lz77_vram" | "bios-lz77-vram"
        | "compress.bios-lz77" => decode_lz77(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "lz11" | "bios-lz11" | "compress.bios-lz11" => decode_lz11(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "rle" | "bios-rle" | "compress.bios-rle" => decode_rle(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "huffman" | "bios-huffman" | "huff4" | "bios-huff4" | "huffman4" | "bios-huffman4"
        | "huff8" | "bios-huff8" | "huffman8" | "compress.bios-huffman" => {
            decode_huffman(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "diff" | "bios-diff" | "diff8" | "bios-diff8" | "diff16" | "bios-diff16"
        | "compress.bios-diff" => {
            decode_diff_filter(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "hudson" | "hudson-lz" | "hudson_lz" => decode_hudson_lz(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "konami" | "konami-dict" | "konami_dict" => decode_konami_dict(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "shinen" | "shinen-mode7" | "shinen_mode7" => {
            decode_shinen_mode7(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "rle-excl" | "rle_excl" | "rle-excl-halfword" | "compress.rle-excl" => {
            decode_rle_excl(slice, RLE_EXCL_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "sgga" | "compress.sgga" => decode_sgga(slice, SGGA_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "at4p" | "compress.at4p" => decode_at4p(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "griptonite-m3" | "griptonite_m3" | "compress.griptonite-m3" => {
            decode_griptonite_m3(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "griptonite-huff" | "griptonite_huff" | "compress.griptonite-huff" => {
            decode_griptonite_huff(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "sting-lz16" | "sting_lz16" | "compress.sting-lz16" => {
            decode_sting_lz16(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "a2m-lzss" | "a2m_lzss" | "compress.a2m-lzss" => decode_a2m_lzss(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "natsume-le" | "natsume_le" | "compress.natsume-le" => {
            decode_natsume_le(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "ez00" | "compress.ez00" => decode_ez00(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "nsp8" | "compress.nsp8" => decode_nsp8(slice, DEFAULT_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "webfoot-lz" | "webfoot_lz" | "compress.webfoot-lz" => {
            decode_webfoot_lz(slice, DEFAULT_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "camelot-lz" | "camelot_lz" | "compress.camelot-lz" => {
            decode_camelot_lz(slice, CAMELOT_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "camelot-lz0" | "camelot_lz0" => decode_camelot_format0(slice, CAMELOT_LZ_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "camelot-lz1" | "camelot_lz1" => decode_camelot_format1(slice, CAMELOT_LZ_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "camelot-lz1-raw" | "camelot_lz1_raw" | "camelot-decomp3" => {
            decode_camelot_format1_raw(slice, CAMELOT_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "camelot-lz2" | "camelot_lz2" | "camelot-lz2-mtf" => {
            decode_camelot_format2(slice, CAMELOT_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "pucrunch" | "compress.pucrunch" => decode_pucrunch(slice, PUCRUNCH_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "bpe" | "compress.bpe" => decode_bpe_marvelous(slice, BPE_MAX_OUTPUT)
            .or_else(|_| decode_bpe_namco(slice, BPE_MAX_OUTPUT))
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "bpe-marvelous" | "bpe_marvelous" => decode_bpe_marvelous(slice, BPE_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "bpe-namco" | "bpe_namco" => decode_bpe_namco(slice, BPE_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "rnc2" | "compress.rnc2" => decode_rnc2(slice, RNC2_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "humansoft-lz" | "humansoft_lz" | "compress.humansoft-lz" => {
            decode_humansoft_lz(slice, HUMANSOFT_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "winkysoft-lz" | "winkysoft_lz" | "compress.winkysoft-lz" => {
            decode_winkysoft_lz(slice, WINKYSOFT_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "lha-lh5" | "lha_lh5" | "lh5" | "compress.lha-lh5" => decode_lha(slice, LHA_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "artoon-pack" | "artoon_pack" | "artoon-lz" | "compress.artoon-pack" => {
            decode_artoon_pack(slice, ARTOON_PACK_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "treasure-lz" | "treasure_lz" | "compress.treasure-lz" => {
            decode_treasure_lz(slice, TREASURE_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "crawfish-lznp" | "crawfish_lznp" | "lznp" | "compress.crawfish-lznp" => {
            if slice.starts_with(MAGIC_CRAWFISH_LZNP) {
                decode_crawfish_lznp(slice, CRAWFISH_LZNP_MAX_OUTPUT)
            } else {
                decode_crawfish_lznp_raw(slice, CRAWFISH_LZNP_MAX_OUTPUT)
            }
            .map(|o| o.bytes)
            .map_err(|e| e.to_string())
        }
        "impa" | "compress.impa" => decode_impa(slice, IMPA_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "rare-huff50" | "rare_huff50" | "compress.rare-huff50" => {
            decode_rare_huff50(slice, RARE_HUFF_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "rare-ahuff" | "rare_ahuff" | "compress.rare-ahuff" => {
            decode_rare_ahuff(slice, RARE_HUFF_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "jorudan-lz" | "jorudan_lz" | "compress.jorudan-lz" => {
            decode_jorudan_lz(slice, JORUDAN_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "ecd-lzss" | "ecd_lzss" | "ecd" | "compress.ecd-lzss" => {
            decode_ecd_lzss(slice, ECD_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "culture-brain-lz" | "culture_brain_lz" | "cb-lz" | "compress.culture-brain-lz" => {
            decode_culture_brain_lz(slice, CULTURE_BRAIN_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "vv-rle" | "vv_rle" | "compress.vv-rle" | "studio.vv-rle-tilemap" => {
            decode_vv_rle_tilemap(slice, VV_RLE_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "exient-dpcm4" | "exient_dpcm4" | "audio.exient-dpcm4" => {
            decode_exient_dpcm4(slice, EXIENT_DPCM4_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "eighting-4bpp" | "eighting_4bpp" | "compress.eighting-4bpp" => {
            decode_eighting_4bpp_framed(slice, EIGHTING_4BPP_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "mindseye-lz" | "mindseye_lz" | "compress.mindseye-lz" => {
            decode_mindseye_lz(slice, MINDSEYE_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "konami-mugenborg-lz" | "konami_mugenborg_lz" | "mugenborg-lz"
        | "compress.konami-mugenborg-lz" => {
            decode_konami_mugenborg_lz(slice, KONAMI_MUGENBORG_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "in2games-lzss" | "in2games_lzss" | "compress.in2games-lzss" => {
            decode_in2games_lzss(slice, IN2GAMES_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "shinen-lzss" | "shinen_lzss" | "compress.shinen-lzss" => {
            decode_shinen_lzss(slice, SHINEN_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "shinen-lzsh" | "shinen_lzsh" | "lzsh" | "compress.shinen-lzsh" => {
            decode_shinen_lzsh(slice, SHINEN_LZSH_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "will-pack" | "will_pack" | "compress.will-pack" => {
            decode_will_pack(slice, WILL_PACK_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "artoon-be24-lzss" | "artoon_be24_lzss" | "compress.artoon-be24-lzss" => {
            decode_artoon_be24_lzss(slice, ARTOON_BE24_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "zlib-notrailer" | "zlib_notrailer" | "compress.zlib-notrailer" => {
            decode_zlib_notrailer(slice, ZLIB_NOTRAILER_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "ff6-lzss" | "ff6_lzss" | "compress.ff6-lzss" => {
            decode_ff6_lzss(slice, FF6_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "tose-mdtp" | "tose_mdtp" | "mdtp" | "compress.tose-mdtp" => {
            decode_tose_mdtp(slice, TOSE_MDTP_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "namco-dict13" | "namco_dict13" | "dict13" | "compress.namco-dict13" => {
            decode_namco_dict13(slice, NAMCO_DICT13_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "vanguard-lzss" | "vanguard_lzss" | "compress.vanguard-lzss" => {
            decode_vanguard_lzss(slice, VANGUARD_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "konami-kce-lz" | "konami_kce_lz" | "kce-lz" | "compress.konami-kce-lz" => {
            decode_konami_kce_lz(slice, KONAMI_KCE_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "konami-kce-lz4" | "konami_kce_lz4" | "kce-lz4" | "compress.konami-kce-lz4" => {
            decode_konami_kce_lz4(slice, KONAMI_KCE_LZ4_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "srw-affine" | "srw_affine" | "compress.srw-affine" => {
            decode_srw_affine(slice, SRW_AFFINE_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "griptonite-lzrle-v1" | "griptonite_lzrle_v1" | "compress.griptonite-lzrle-v1" => {
            decode_griptonite_lzrle_v1(slice, GRIPTONITE_LZRLE_V1_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "pocket-aplib" | "pocket_aplib" | "compress.pocket-aplib" => {
            decode_pocket_aplib(slice, POCKET_APLIB_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "mobius-lz" | "mobius_lz" | "compress.mobius-lz" => {
            decode_mobius_lz(slice, MOBIUS_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "visual-impact-rnc2" | "visual_impact_rnc2" | "vi-rnc2" | "compress.visual-impact-rnc2" => {
            decode_visual_impact_rnc2(slice, VISUAL_IMPACT_RNC2_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "refpack" | "qfs" | "ea-refpack" | "compress.refpack" => {
            decode_refpack(slice, REFPACK_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "raylight-pucrunch" | "raylight_pucrunch" | "compress.raylight-pucrunch" => {
            decode_raylight_pucrunch(slice, RAYLIGHT_PUCRUNCH_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "griptonite-lzrle" | "griptonite_lzrle" | "compress.griptonite-lzrle" => {
            decode_griptonite_lzrle(slice, GRIPTONITE_LZRLE_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "raw-lh5" | "raw_lh5" | "lh5-raw" | "compress.raw-lh5" => {
            decode_lh5_raw_framed(slice, LHA_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "helixe-bitmask-rle" | "helixe_bitmask_rle" | "compress.helixe-bitmask-rle" => {
            decode_helixe_bitmask_rle(slice, HELIXE_BITMASK_RLE_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "razorback-pucrunch" | "razorback_pucrunch" | "compress.razorback-pucrunch" => {
            decode_razorback_pucrunch(slice, RAZORBACK_PUCRUNCH_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "mobius-lz12" | "mobius_lz12" | "compress.mobius-lz12" => {
            decode_mobius_lz12(slice, MOBIUS_LZ12_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "silicon-dreams-rle" | "silicon_dreams_rle" | "compress.silicon-dreams-rle" => {
            decode_silicon_dreams_rle(slice, SILICON_DREAMS_RLE_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "tose-70" | "tose_70" | "tose70" | "compress.tose-70" => {
            decode_tose70(slice, TOSE70_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "hudson-80" | "hudson_80" | "hudson80" | "compress.hudson-80" => {
            decode_hudson80(slice, HUDSON80_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "majesco-nibble-rle" | "majesco_nibble_rle" | "compress.majesco-nibble-rle" => {
            decode_majesco_nibble_rle(slice)
                .map(|(b, _)| b)
                .map_err(|e| e.to_string())
        }
        "metro3d-rle" | "metro3d_rle" | "compress.metro3d-rle" => {
            decode_metro3d_rle(slice)
                .map(|(b, _)| b)
                .map_err(|e| e.to_string())
        }
        "mobius-rle" | "mobius_rle" | "compress.mobius-rle" => {
            decode_mobius_rle(slice, gba_compress::MOBIUS_RLE_DEFAULT_ROW_WIDTH)
                .map(|(b, _, _)| b)
                .map_err(|e| e.to_string())
        }
        "eighting-lz" | "eighting_lz" | "compress.eighting-lz" => {
            decode_eighting_lz(slice, EIGHTING_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "spd1-rle" | "spd1_rle" | "warioware-rle" | "compress.spd1-rle" => {
            decode_spd1_rle(slice, SPD1_RLE_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "youkaidou-lzss" | "youkaidou_lzss" | "compress.youkaidou-lzss" => {
            decode_youkaidou_lzss(slice, YOUKAIDOU_LZSS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "takara-dpcm" | "takara_dpcm" | "compress.takara-dpcm" => {
            decode_takara_dpcm(slice, TAKARA_DPCM_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "tonkinhouse-lz" | "tonkinhouse_lz" | "compress.tonkinhouse-lz" => {
            decode_tonkinhouse_lz(slice, TONKINHOUSE_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "stellvia-f2" | "stellvia_f2" | "f2" | "compress.stellvia-f2" => {
            decode_stellvia_f2(slice, STELLVIA_F2_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "av-chas" | "av_chas" | "chas" | "av-chac" | "av_chac" | "compress.av-chas" => {
            decode_av_chas(slice, AV_CHAS_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "konami-lzff" | "konami_lzff" | "compress.konami-lzff" => {
            decode_konami_lzff(slice, KONAMI_LZFF_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "tdk-be24-lz" | "tdk_be24_lz" | "compress.tdk-be24-lz" => {
            decode_tdk_be24_lz(slice, TDK_BE24_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "banpresto-fc-lz" | "banpresto_fc_lz" | "compress.banpresto-fc-lz" => {
            decode_banpresto_fc_lz(slice, BANPRESTO_FC_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "ns-lz" | "ns_lz" | "compress.ns-lz" => decode_ns_lz(slice, NS_LZ_MAX_OUTPUT)
            .map(|o| o.bytes)
            .map_err(|e| e.to_string()),
        "capcom-rmf-lz" | "capcom_rmf_lz" | "rmf-lz" | "compress.capcom-rmf-lz" => {
            decode_capcom_rmf_lz(slice, CAPCOM_RMF_LZ_MAX_OUTPUT)
                .map(|o| o.bytes)
                .map_err(|e| e.to_string())
        }
        "alphadream-lz" | "alphadream_lz" | "compress.alphadream-lz" => {
            gba_rom::formats::alphadream_lz::decode(slice).map_err(|e| e.to_string())
        }
        "visual-impact-lz87" | "visual_impact_lz87" | "lz87" | "compress.visual-impact-lz87" => {
            gba_rom::formats::visual_impact::parse_lz87(slice)
                .and_then(|asset| asset.decode())
                .map_err(|e| e.to_string())
        }
        "gzip" | "compress.gzip" => gba_rom::formats::deflate_streams::parse_gzip(slice)
            .and_then(|stream| stream.decompress())
            .map_err(|e| e.to_string()),
        "zlib" | "compress.zlib" => gba_rom::formats::deflate_streams::parse_zlib(slice)
            .and_then(|stream| stream.decompress())
            .map_err(|e| e.to_string()),
        "rfx-rar20" | "rfx_rar20" | "rar20" | "compress.rfx-rar20" => {
            gba_rom::formats::rfx_rar20::parse(slice)
                .and_then(|block| block.decode())
                .map_err(|e| e.to_string())
        }
        "eurocom-edl" | "eurocom_edl" | "edl" | "compress.eurocom-edl" => {
            gba_rom::formats::eurocom_edl::parse(slice)
                .and_then(|block| block.decode())
                .map_err(|e| e.to_string())
        }
        other => Err(format!("unsupported compression codec {other:?}")),
    }
}

/// Re-encode raw bytes with a named GBA BIOS or studio compression codec.
///
/// Symmetric write-side counterpart to [`decode_compressed_slice`] for
/// `gbakit assets replace-batch` and codec round-trip workflows.
/// Covers 100% (83/83) of encodable registered CLI codecs plus legacy aliases;
/// `compress.rfx-rar20` and `compress.eurocom-edl` are decode-only.
pub fn encode_compressed_slice(codec: &str, raw: &[u8]) -> Result<Vec<u8>, String> {
    match codec.trim().to_ascii_lowercase().as_str() {
        "lz77" | "bios-lz77" | "compress.bios-lz77" => {
            gba_compress::encode_lz77(raw).map_err(|e| e.to_string())
        }
        "lz77-vram" | "lz77_vram" | "bios-lz77-vram" => {
            gba_compress::encode_lz77_vram(raw).map_err(|e| e.to_string())
        }
        "lz11" | "bios-lz11" | "compress.bios-lz11" => {
            gba_compress::encode_lz11(raw).map_err(|e| e.to_string())
        }
        "rle" | "bios-rle" | "compress.bios-rle" => {
            gba_compress::encode_rle(raw).map_err(|e| e.to_string())
        }
        "huffman" | "huff8" | "bios-huff8" | "huffman8" | "bios-huffman"
        | "compress.bios-huffman" => {
            gba_compress::encode_huffman_8bit(raw).map_err(|e| e.to_string())
        }
        "huff4" | "bios-huff4" | "huffman4" | "bios-huffman4" => {
            gba_compress::encode_huffman_4bit(raw).map_err(|e| e.to_string())
        }
        "diff" | "diff8" | "bios-diff" | "bios-diff8" | "compress.bios-diff" => {
            gba_compress::encode_diff8(raw).map_err(|e| e.to_string())
        }
        "diff16" | "bios-diff16" => gba_compress::encode_diff16(raw).map_err(|e| e.to_string()),
        "hudson" | "hudson-lz" | "hudson_lz" => {
            gba_compress::encode_hudson_lz(raw).map_err(|e| e.to_string())
        }
        "konami" | "konami-dict" | "konami_dict" => {
            gba_compress::encode_konami_dict(raw).map_err(|e| e.to_string())
        }
        "shinen" | "shinen-mode7" | "shinen_mode7" => {
            gba_compress::encode_shinen_mode7(raw).map_err(|e| e.to_string())
        }
        "rle-excl" | "rle_excl" | "compress.rle-excl" => {
            gba_compress::encode_rle_excl_byte(raw).map_err(|e| e.to_string())
        }
        "rle-excl-halfword" => {
            gba_compress::encode_rle_excl_halfword(raw).map_err(|e| e.to_string())
        }
        "sgga" | "compress.sgga" => gba_compress::encode_sgga_raw(raw).map_err(|e| e.to_string()),
        "at4p" | "compress.at4p" => gba_compress::encode_at4p(raw).map_err(|e| e.to_string()),
        "griptonite-m3" | "griptonite_m3" | "compress.griptonite-m3" => {
            gba_compress::encode_griptonite_m3(raw).map_err(|e| e.to_string())
        }
        "griptonite-huff" | "griptonite_huff" | "compress.griptonite-huff" => {
            gba_compress::encode_griptonite_huff(raw, 18).map_err(|e| e.to_string())
        }
        "sting-lz16" | "sting_lz16" | "compress.sting-lz16" => {
            gba_compress::encode_sting_lz16(raw).map_err(|e| e.to_string())
        }
        "a2m-lzss" | "a2m_lzss" | "compress.a2m-lzss" => {
            gba_compress::encode_a2m_lzss(raw).map_err(|e| e.to_string())
        }
        "bpe" | "bpe-marvelous" | "bpe_marvelous" | "compress.bpe" => {
            gba_compress::encode_bpe(raw, gba_compress::BpeSizeMode::PayloadOnly)
                .map_err(|e| e.to_string())
        }
        "bpe-namco" | "bpe_namco" => {
            gba_compress::encode_bpe(raw, gba_compress::BpeSizeMode::IncludesHeader)
                .map_err(|e| e.to_string())
        }
        "natsume-le" | "natsume_le" | "compress.natsume-le" => {
            gba_compress::encode_natsume_le(raw).map_err(|e| e.to_string())
        }
        "ez00" | "compress.ez00" => gba_compress::encode_ez00(raw).map_err(|e| e.to_string()),
        "nsp8" | "compress.nsp8" => {
            gba_compress::encode_nsp8(raw, gba_compress::Nsp8Mode::Byte8).map_err(|e| e.to_string())
        }
        "rnc2" | "compress.rnc2" => gba_compress::encode_rnc2(raw).map_err(|e| e.to_string()),
        "humansoft-lz" | "humansoft_lz" | "compress.humansoft-lz" => {
            gba_compress::encode_humansoft_lz(raw).map_err(|e| e.to_string())
        }
        "winkysoft-lz" | "winkysoft_lz" | "compress.winkysoft-lz" => {
            gba_compress::encode_winkysoft_lz(raw).map_err(|e| e.to_string())
        }
        "lha-lh5" | "lha_lh5" | "lh5" | "compress.lha-lh5" => {
            gba_compress::encode_lha_lh5(raw).map_err(|e| e.to_string())
        }
        "artoon-pack" | "artoon_pack" | "artoon-lz" | "compress.artoon-pack" => {
            gba_compress::encode_artoon_pack(raw).map_err(|e| e.to_string())
        }
        "treasure-lz" | "treasure_lz" | "compress.treasure-lz" => {
            gba_compress::encode_treasure_lz(raw).map_err(|e| e.to_string())
        }
        "crawfish-lznp" | "crawfish_lznp" | "lznp" | "compress.crawfish-lznp" => {
            gba_compress::encode_crawfish_lznp(raw).map_err(|e| e.to_string())
        }
        "impa" | "compress.impa" => gba_compress::encode_impa(raw).map_err(|e| e.to_string()),
        "rare-huff50" | "rare_huff50" | "compress.rare-huff50" => {
            gba_compress::encode_rare_huff50(raw).map_err(|e| e.to_string())
        }
        "rare-ahuff" | "rare_ahuff" | "compress.rare-ahuff" => {
            gba_compress::encode_rare_ahuff(raw).map_err(|e| e.to_string())
        }
        "jorudan-lz" | "jorudan_lz" | "compress.jorudan-lz" => {
            gba_compress::encode_jorudan_lz(raw).map_err(|e| e.to_string())
        }
        "ecd-lzss" | "ecd_lzss" | "ecd" | "compress.ecd-lzss" => {
            gba_compress::encode_ecd_lzss(raw).map_err(|e| e.to_string())
        }
        "culture-brain-lz" | "culture_brain_lz" | "cb-lz" | "compress.culture-brain-lz" => {
            gba_compress::encode_culture_brain_lz(raw).map_err(|e| e.to_string())
        }
        "vv-rle" | "vv_rle" | "compress.vv-rle" | "studio.vv-rle-tilemap" => {
            gba_compress::encode_vv_rle(raw).map_err(|e| e.to_string())
        }
        "exient-dpcm4" | "exient_dpcm4" | "audio.exient-dpcm4" => {
            Ok(gba_compress::encode_exient_dpcm4(raw))
        }
        "eighting-4bpp" | "eighting_4bpp" | "compress.eighting-4bpp" => {
            gba_compress::encode_eighting_4bpp_framed(raw).map_err(|e| e.to_string())
        }
        "mindseye-lz" | "mindseye_lz" | "compress.mindseye-lz" => {
            gba_compress::encode_mindseye_lz(raw).map_err(|e| e.to_string())
        }
        "konami-mugenborg-lz" | "konami_mugenborg_lz" | "mugenborg-lz"
        | "compress.konami-mugenborg-lz" => {
            gba_compress::encode_konami_mugenborg_lz(raw).map_err(|e| e.to_string())
        }
        "in2games-lzss" | "in2games_lzss" | "compress.in2games-lzss" => {
            gba_compress::encode_in2games_lzss(raw).map_err(|e| e.to_string())
        }
        "shinen-lzss" | "shinen_lzss" | "compress.shinen-lzss" => {
            gba_compress::encode_shinen_lzss(raw).map_err(|e| e.to_string())
        }
        "visual-impact-rnc2" | "visual_impact_rnc2" | "vi-rnc2" | "compress.visual-impact-rnc2" => {
            gba_compress::encode_visual_impact_rnc2(raw).map_err(|e| e.to_string())
        }
        "helixe-bitmask-rle" | "helixe_bitmask_rle" | "compress.helixe-bitmask-rle" => {
            gba_compress::encode_helixe_bitmask_rle(raw).map_err(|e| e.to_string())
        }
        "razorback-pucrunch" | "razorback_pucrunch" | "compress.razorback-pucrunch" => {
            gba_compress::encode_razorback_pucrunch(raw).map_err(|e| e.to_string())
        }
        "mobius-lz12" | "mobius_lz12" | "compress.mobius-lz12" => {
            gba_compress::encode_mobius_lz12(raw).map_err(|e| e.to_string())
        }
        "silicon-dreams-rle" | "silicon_dreams_rle" | "compress.silicon-dreams-rle" => {
            Ok(gba_compress::encode_silicon_dreams_rle(raw))
        }
        "tose-70" | "tose_70" | "tose70" | "compress.tose-70" => {
            gba_compress::encode_tose70(raw).map_err(|e| e.to_string())
        }
        "hudson-80" | "hudson_80" | "hudson80" | "compress.hudson-80" => {
            gba_compress::encode_hudson80(raw).map_err(|e| e.to_string())
        }
        "majesco-nibble-rle" | "majesco_nibble_rle" | "compress.majesco-nibble-rle" => {
            gba_compress::encode_majesco_nibble_rle(raw).map_err(|e| e.to_string())
        }
        "metro3d-rle" | "metro3d_rle" | "compress.metro3d-rle" => {
            Ok(gba_compress::encode_metro3d_rle(raw))
        }
        "mobius-rle" | "mobius_rle" | "compress.mobius-rle" => {
            gba_compress::encode_mobius_rle(raw, gba_compress::MOBIUS_RLE_DEFAULT_ROW_WIDTH)
                .map_err(|e| e.to_string())
        }
        "eighting-lz" | "eighting_lz" | "compress.eighting-lz" => {
            if raw.is_empty() {
                return Err("compress.eighting-lz requires non-empty input".into());
            }
            Ok(gba_compress::encode_eighting_lz(raw))
        }
        "stellvia-f2" | "stellvia_f2" | "f2" | "compress.stellvia-f2" => {
            gba_compress::encode_stellvia_f2(raw).map_err(|e| e.to_string())
        }
        "av-chas" | "av_chas" | "chas" | "compress.av-chas" => {
            gba_compress::encode_av_chas(raw).map_err(|e| e.to_string())
        }
        "av-chac" | "av_chac" => gba_compress::encode_av_chac(raw).map_err(|e| e.to_string()),
        "spd1-rle" | "spd1_rle" | "warioware-rle" | "compress.spd1-rle" => {
            gba_compress::encode_spd1_rle(raw).map_err(|e| e.to_string())
        }
        "youkaidou-lzss" | "youkaidou_lzss" | "compress.youkaidou-lzss" => {
            gba_compress::encode_youkaidou_lzss(raw).map_err(|e| e.to_string())
        }
        "takara-dpcm" | "takara_dpcm" | "compress.takara-dpcm" => {
            gba_compress::encode_takara_dpcm(raw).map_err(|e| e.to_string())
        }
        "tonkinhouse-lz" | "tonkinhouse_lz" | "compress.tonkinhouse-lz" => {
            gba_compress::encode_tonkinhouse_lz(raw).map_err(|e| e.to_string())
        }
        "konami-lzff" | "konami_lzff" | "compress.konami-lzff" => {
            Ok(gba_compress::encode_konami_lzff(raw))
        }
        "tdk-be24-lz" | "tdk_be24_lz" | "compress.tdk-be24-lz" => {
            gba_compress::encode_tdk_be24_lz(raw).map_err(|e| e.to_string())
        }
        "banpresto-fc-lz" | "banpresto_fc_lz" | "compress.banpresto-fc-lz" => {
            gba_compress::encode_banpresto_fc_lz(raw).map_err(|e| e.to_string())
        }
        "shinen-lzsh" | "shinen_lzsh" | "lzsh" | "compress.shinen-lzsh" => {
            gba_compress::encode_shinen_lzsh(raw).map_err(|e| e.to_string())
        }
        "mobius-lz" | "mobius_lz" | "compress.mobius-lz" => {
            gba_compress::encode_mobius_lz(raw).map_err(|e| e.to_string())
        }
        "refpack" | "qfs" | "ea-refpack" | "compress.refpack" => {
            gba_compress::encode_refpack(raw).map_err(|e| e.to_string())
        }
        "raylight-pucrunch" | "raylight_pucrunch" | "compress.raylight-pucrunch" => {
            gba_compress::encode_raylight_pucrunch(raw).map_err(|e| e.to_string())
        }
        "griptonite-lzrle" | "griptonite_lzrle" | "compress.griptonite-lzrle" => {
            gba_compress::encode_griptonite_lzrle(raw).map_err(|e| e.to_string())
        }
        "raw-lh5" | "raw_lh5" | "lh5-raw" | "compress.raw-lh5" => {
            gba_compress::encode_lh5_raw_framed(raw).map_err(|e| e.to_string())
        }
        "will-pack" | "will_pack" | "compress.will-pack" => {
            gba_compress::encode_will_pack(raw).map_err(|e| e.to_string())
        }
        "ff6-lzss" | "ff6_lzss" | "compress.ff6-lzss" => {
            gba_compress::encode_ff6_lzss(raw).map_err(|e| e.to_string())
        }
        "tose-mdtp" | "tose_mdtp" | "mdtp" | "compress.tose-mdtp" => {
            gba_compress::encode_tose_mdtp(raw).map_err(|e| e.to_string())
        }
        "artoon-be24-lzss" | "artoon_be24_lzss" | "compress.artoon-be24-lzss" => {
            gba_compress::encode_artoon_be24_lzss(raw).map_err(|e| e.to_string())
        }
        "zlib-notrailer" | "zlib_notrailer" | "compress.zlib-notrailer" => {
            gba_compress::encode_zlib_notrailer(raw).map_err(|e| e.to_string())
        }
        "namco-dict13" | "namco_dict13" | "dict13" | "compress.namco-dict13" => {
            gba_compress::encode_namco_dict13(raw).map_err(|e| e.to_string())
        }
        "vanguard-lzss" | "vanguard_lzss" | "compress.vanguard-lzss" => {
            gba_compress::encode_vanguard_lzss(raw).map_err(|e| e.to_string())
        }
        "srw-affine" | "srw_affine" | "compress.srw-affine" => {
            gba_compress::encode_srw_affine(raw).map_err(|e| e.to_string())
        }
        "konami-kce-lz" | "konami_kce_lz" | "kce-lz" | "compress.konami-kce-lz" => {
            gba_compress::encode_konami_kce_lz(raw).map_err(|e| e.to_string())
        }
        "konami-kce-lz4" | "konami_kce_lz4" | "kce-lz4" | "compress.konami-kce-lz4" => {
            gba_compress::encode_konami_kce_lz4(raw).map_err(|e| e.to_string())
        }
        "ns-lz" | "ns_lz" | "compress.ns-lz" => {
            gba_compress::encode_ns_lz(raw).map_err(|e| e.to_string())
        }
        "capcom-rmf-lz" | "capcom_rmf_lz" | "rmf-lz" | "compress.capcom-rmf-lz" => {
            gba_compress::encode_capcom_rmf_lz(raw).map_err(|e| e.to_string())
        }
        "griptonite-lzrle-v1" | "griptonite_lzrle_v1" | "compress.griptonite-lzrle-v1" => {
            gba_compress::encode_griptonite_lzrle_v1(raw).map_err(|e| e.to_string())
        }
        "pocket-aplib" | "pocket_aplib" | "compress.pocket-aplib" => {
            gba_compress::encode_pocket_aplib(raw).map_err(|e| e.to_string())
        }
        "webfoot-lz" | "webfoot_lz" | "compress.webfoot-lz" => {
            gba_compress::encode_webfoot_lz_hdr8(raw).map_err(|e| e.to_string())
        }
        "camelot-lz" | "camelot_lz" | "camelot-lz0" | "camelot_lz0" | "compress.camelot-lz" => {
            gba_compress::encode_camelot_format0(raw).map_err(|e| e.to_string())
        }
        "camelot-lz1" | "camelot_lz1" => {
            gba_compress::encode_camelot_format1(raw).map_err(|e| e.to_string())
        }
        "camelot-lz1-raw" | "camelot_lz1_raw" | "camelot-decomp3" => {
            gba_compress::encode_camelot_format1_raw(raw).map_err(|e| e.to_string())
        }
        "camelot-lz2" | "camelot_lz2" | "camelot-lz2-mtf" => {
            gba_compress::encode_camelot_format2(raw).map_err(|e| e.to_string())
        }
        "pucrunch" | "compress.pucrunch" => {
            gba_compress::encode_pucrunch_wrapped(raw).map_err(|e| e.to_string())
        }
        "alphadream-lz" | "alphadream_lz" | "compress.alphadream-lz" => {
            gba_rom::formats::alphadream_lz::encode(raw).map_err(|e| e.to_string())
        }
        "visual-impact-lz87" | "visual_impact_lz87" | "lz87" | "compress.visual-impact-lz87" => {
            gba_rom::formats::visual_impact::ViLz87Asset::from_uncompressed(raw)
                .and_then(|a| a.to_bytes())
                .map_err(|e| e.to_string())
        }
        "gzip" | "compress.gzip" => gba_rom::formats::deflate_streams::GzipStream::compress(raw)
            .and_then(|s| s.to_bytes())
            .map_err(|e| e.to_string()),
        "zlib" | "compress.zlib" => gba_rom::formats::deflate_streams::ZlibStream::compress(raw)
            .and_then(|s| s.to_bytes())
            .map_err(|e| e.to_string()),
        "rfx-rar20" | "rfx_rar20" | "rar20" | "compress.rfx-rar20" => Err(
            "codec \"compress.rfx-rar20\" is decode-only (no encoder available)".into(),
        ),
        "eurocom-edl" | "eurocom_edl" | "edl" | "compress.eurocom-edl" => Err(
            "codec \"compress.eurocom-edl\" is decode-only (no encoder available)".into(),
        ),
        other => Err(format!("unsupported compression encoder {other:?}")),
    }
}

fn decode_raw_audio_slice(encoding: &str, sample_rate: u32, slice: &[u8]) -> Result<Vec<u8>, String> {
    if slice.is_empty() {
        return Err("empty raw-audio slice".into());
    }
    let (rate, pcm_i8): (u32, Vec<i8>) = match encoding.to_ascii_lowercase().as_str() {
        "wavedata" | "m4a" | "dpcm" => {
            let (hdr, pcm) = extract_pcm_i8(slice, 16 * 1024 * 1024).map_err(|e| e.to_string())?;
            (hdr.base_sample_rate_hz().max(1), pcm)
        }
        "pcm8" | "s8" | "signed8" => {
            (sample_rate.max(1), slice.iter().map(|&b| b as i8).collect())
        }
        "pcm8_unsigned" | "pcm8-u8" | "u8" | "unsigned" | "unsigned8" => (
            sample_rate.max(1),
            slice.iter().map(|&b| b.wrapping_sub(0x80) as i8).collect(),
        ),
        other => return Err(format!("unsupported raw-audio encoding {other:?}")),
    };
    encode_wav_i16_mono(rate, &pcm_i8).map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Markdown Rendering
// -----------------------------------------------------------------------------

/// Render a wiki-ready Markdown summary of an [`AssetMap`] and optional [`VerifyReport`].
pub fn render_asset_map_markdown(map: &AssetMap, verify: Option<&VerifyReport>) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let total_bytes = map
        .media
        .total_bytes
        .unwrap_or_else(|| map.entries.iter().map(|e| e.size).sum());
    let rom_sha = map
        .media
        .fingerprint
        .rom_sha256
        .as_deref()
        .unwrap_or("unknown");

    let _ = writeln!(out, "# GBA Asset Map (`{}`)\n", map.schema);
    let _ = writeln!(out, "- **Kit:** `{}`", map.kit);
    let _ = writeln!(out, "- **Media Kind:** `{:?}`", map.media.kind);
    let _ = writeln!(out, "- **ROM SHA-256:** `{rom_sha}`");
    let _ = writeln!(out, "- **Total Bytes:** `{total_bytes}`");
    let _ = writeln!(out, "- **Entries:** `{}`\n", map.entries.len());

    // Coverage breakdown
    let mut id_bytes = 0u64;
    let mut map_bytes = 0u64;
    let mut opq_bytes = 0u64;
    let mut unk_bytes = 0u64;
    let mut id_cnt = 0usize;
    let mut map_cnt = 0usize;
    let mut opq_cnt = 0usize;
    let mut unk_cnt = 0usize;
    for e in &map.entries {
        match e.status {
            AssetStatus::Identified => {
                id_bytes += e.size;
                id_cnt += 1;
            }
            AssetStatus::Mapped => {
                map_bytes += e.size;
                map_cnt += 1;
            }
            AssetStatus::Opaque => {
                opq_bytes += e.size;
                opq_cnt += 1;
            }
            AssetStatus::Unknown => {
                unk_bytes += e.size;
                unk_cnt += 1;
            }
        }
    }
    let pct = |b: u64| -> f64 {
        if total_bytes == 0 {
            0.0
        } else {
            (b as f64 / total_bytes as f64) * 100.0
        }
    };
    let cov_bytes = id_bytes + map_bytes + opq_bytes;

    let _ = writeln!(out, "## Coverage Summary\n");
    let _ = writeln!(out, "| Status | Entries | Bytes | % of ROM |");
    let _ = writeln!(out, "|---|---:|---:|---:|");
    let _ = writeln!(out, "| `identified` | {id_cnt} | {id_bytes} | {:.2}% |", pct(id_bytes));
    let _ = writeln!(out, "| `mapped` | {map_cnt} | {map_bytes} | {:.2}% |", pct(map_bytes));
    let _ = writeln!(out, "| `opaque` | {opq_cnt} | {opq_bytes} | {:.2}% |", pct(opq_bytes));
    let _ = writeln!(out, "| `unknown` | {unk_cnt} | {unk_bytes} | {:.2}% |", pct(unk_bytes));
    let _ = writeln!(
        out,
        "| **Total Accounted Coverage** | **{}** | **{cov_bytes}** | **{:.2}%** |\n",
        id_cnt + map_cnt + opq_cnt,
        pct(cov_bytes)
    );

    if let Some(v) = verify {
        let _ = writeln!(out, "## Verification\n");
        let _ = writeln!(
            out,
            "- **Valid:** `{}` ({} checked, {} decoded, {} error(s))",
            v.valid,
            v.entries_checked,
            v.entries_decoded,
            v.errors.len()
        );
        for err in &v.errors {
            let _ = writeln!(out, "  - {err}");
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "## Entries\n");
    let _ = writeln!(
        out,
        "| ID | Offset | Size | Status | Format / Mapping | Entropy | Code Refs |"
    );
    let _ = writeln!(out, "|---|---|---:|---|---|---:|---|");

    for e in &map.entries {
        let off_str = e
            .offset
            .map(|o| format!("`0x{o:08X}`"))
            .unwrap_or_else(|| "-".to_string());
        let status_str = match e.status {
            AssetStatus::Identified => "identified",
            AssetStatus::Mapped => "mapped",
            AssetStatus::Opaque => "opaque",
            AssetStatus::Unknown => "unknown",
        };
        let fmt_str = if let Some(f) = &e.format_id {
            format!("`{f}`")
        } else if let Some(m) = &e.mapping {
            if let Some(oc) = m.opaque_class {
                format!("`{:?}/{:?}`", m.kind, oc)
            } else {
                format!("`{:?}`", m.kind)
            }
        } else {
            "-".to_string()
        };
        let ent_str = e
            .entropy
            .map(|h| format!("{h:.3}"))
            .unwrap_or_else(|| "-".to_string());
        let refs_str = if e.code_refs.is_empty() {
            "-".to_string()
        } else {
            e.code_refs
                .iter()
                .take(4)
                .map(|r| format!("`{r}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | `{}` | {} | {} | {} |",
            e.id, off_str, e.size, status_str, fmt_str, ent_str, refs_str
        );
    }

    out
}

// -----------------------------------------------------------------------------
// Map-Driven Export
// -----------------------------------------------------------------------------

/// Export every `identified` and `mapped` entry from `rom` using `map` into `out_dir`.
///
/// Refuses to write into a non-empty `out_dir` unless `force` is `true`.
/// Writes `<out_dir>/export-manifest.json` summarizing all exported files.
pub fn export_assets_with_map(
    rom: &[u8],
    map: &AssetMap,
    out_dir: &Path,
    force: bool,
) -> Result<ExportReport, String> {
    if out_dir.exists() {
        let is_non_empty = fs::read_dir(out_dir)
            .map_err(|e| format!("read dir {}: {e}", out_dir.display()))?
            .next()
            .is_some();
        if is_non_empty && !force {
            return Err(format!(
                "refusing to overwrite non-empty output directory {} without --force",
                out_dir.display()
            ));
        }
    }

    fs::create_dir_all(out_dir).map_err(|e| format!("create dir {}: {e}", out_dir.display()))?;

    let entry_by_id: HashMap<&str, &AssetEntry> =
        map.entries.iter().map(|e| (e.id.as_str(), e)).collect();

    let mut exported = Vec::new();
    let mut files_written = 0usize;

    for entry in &map.entries {
        if !matches!(entry.status, AssetStatus::Identified | AssetStatus::Mapped) {
            continue;
        }
        let off = entry
            .offset
            .ok_or_else(|| format!("entry {:?} is missing offset", entry.id))?
            as usize;
        let slice = entry_slice(rom, entry)?;
        let safe_id = sanitize_filename(&entry.id);
        let mut output_files = Vec::new();

        // 0. Declarative formatkit.schema/1 data entries -> structured .json
        if is_schema_entry(entry) {
            let (schema_val, header_bytes, trailer_bytes) =
                schema_entry_params(entry, map.shared.as_ref())?;
            let decoded_buf;
            let raw_bytes: &[u8] = if let Some(mapping) = entry
                .mapping
                .as_ref()
                .filter(|m| m.kind == MappingKind::Compressed)
            {
                let codec = param_str(mapping, "codec").unwrap_or("lz77");
                decoded_buf = decode_compressed_slice(codec, slice)?;
                &decoded_buf
            } else {
                slice
            };
            let body = strip_framing(raw_bytes, header_bytes, trailer_bytes, &entry.id)?;
            let (schema_id, value, claimed_bytes) =
                decode_schema_json(schema_val, body).map_err(|e| format!("{}: {e}", entry.id))?;
            let payload = serde_json::json!({
                "schema_id": schema_id,
                "claimed_bytes": claimed_bytes,
                "value": value,
            });
            let json_text = serde_json::to_string_pretty(&payload)
                .map_err(|e| format!("serialize schema json for {:?}: {e}", entry.id))?;
            let rel = format!("{safe_id}.json");
            let dst = out_dir.join(&rel);
            fs::write(&dst, json_text).map_err(|e| format!("write {}: {e}", dst.display()))?;
            output_files.push(rel);
            files_written += 1;
        }
        // 1. Archives -> extract members into <out_dir>/<id>/
        else if matches!(
            entry.format_id.as_deref(),
            Some("archive.pack" | "archive.wayforward" | "archive.sfcd")
        ) {
            let parsed = parse_archive_at(rom, off)
                .map_err(|e| format!("parse archive {:?} at 0x{off:X}: {e}", entry.id))?;
            let members = extract_archive_entries(rom, &parsed)
                .map_err(|e| format!("extract archive {:?}: {e}", entry.id))?;
            let arch_dir = out_dir.join(&safe_id);
            fs::create_dir_all(&arch_dir)
                .map_err(|e| format!("create dir {}: {e}", arch_dir.display()))?;
            for (meta, payload) in members {
                let member_name = sanitize_filename(&meta.name);
                let rel = format!("{safe_id}/{member_name}.bin");
                let dst = arch_dir.join(format!("{member_name}.bin"));
                fs::write(&dst, payload).map_err(|e| format!("write {}: {e}", dst.display()))?;
                output_files.push(rel);
                files_written += 1;
            }
        }
        // 2. Mapped raw-image (4bpp/8bpp tiles with optional relations["palette"] or paired_with palette)
        else if let Some(mapping) = entry
            .mapping
            .as_ref()
            .filter(|m| m.kind == MappingKind::RawImage)
        {
            let bpp = param_u64(mapping, "bpp").unwrap_or(4);
            let cols = param_u64(mapping, "width")
                .or_else(|| param_u64(mapping, "tiles_per_row"))
                .unwrap_or(16)
                .max(1) as usize;
            if let Some(pal_id) = resolve_palette_id(mapping) {
                let pal_entry = entry_by_id
                    .get(pal_id)
                    .ok_or_else(|| format!("paired palette {pal_id:?} not found"))?;
                let palette = decode_entry_palette(rom, pal_entry)
                    .map_err(|e| format!("decode palette {pal_id:?}: {e}"))?;
                let (w, h, rgba) = render_raw_tiles_rgba(slice, bpp, cols, &palette)?;
                let png = RawPngEncoder::encode_rgba8(w, h, &rgba)
                    .map_err(|e| format!("encode png for {:?}: {e}", entry.id))?;
                let rel = format!("{safe_id}.png");
                let dst = out_dir.join(&rel);
                fs::write(&dst, &png).map_err(|e| format!("write {}: {e}", dst.display()))?;
                output_files.push(rel);
                files_written += 1;
            } else {
                let rel = format!("{safe_id}.bin");
                let dst = out_dir.join(&rel);
                fs::write(&dst, slice).map_err(|e| format!("write {}: {e}", dst.display()))?;
                output_files.push(rel);
                files_written += 1;
            }
        }
        // 3. Mapped compressed or auto-identified BIOS compressed streams
        else if entry
            .mapping
            .as_ref()
            .is_some_and(|m| m.kind == MappingKind::Compressed)
            || entry
                .format_id
                .as_deref()
                .is_some_and(|f| f.starts_with("compress."))
        {
            let codec = entry
                .mapping
                .as_ref()
                .and_then(|m| param_str(m, "codec"))
                .or(entry.format_id.as_deref())
                .unwrap_or("lz77");
            let decoded = decode_compressed_slice(codec, slice)?;
            let rel = format!("{safe_id}.bin");
            let dst = out_dir.join(&rel);
            fs::write(&dst, &decoded).map_err(|e| format!("write {}: {e}", dst.display()))?;
            output_files.push(rel);
            files_written += 1;
        }
        // 4. Raw audio, M4A WaveData, or identified PCM8 engine samples -> .wav
        else if entry
            .mapping
            .as_ref()
            .is_some_and(|m| m.kind == MappingKind::RawAudio)
            || entry.format_id.as_deref() == Some("audio.m4a-wavedata")
            || entry
                .format_id
                .as_deref()
                .is_some_and(is_structured_pcm8_audio_format)
        {
            let fmt = entry.format_id.as_deref().unwrap_or("");
            let is_explicit_raw = entry
                .mapping
                .as_ref()
                .is_some_and(|m| m.kind == MappingKind::RawAudio);
            let encoding = entry
                .mapping
                .as_ref()
                .and_then(|m| param_str(m, "encoding"))
                .unwrap_or(if fmt == "audio.m4a-wavedata" || is_explicit_raw {
                    "wavedata"
                } else {
                    "pcm8"
                });
            let (pcm_slice, default_rate) = if is_explicit_raw || fmt == "audio.m4a-wavedata" {
                (slice, 13_379u32)
            } else {
                extract_pcm8_sample_payload(fmt, slice)?
            };
            let rate = entry
                .mapping
                .as_ref()
                .and_then(|m| param_u64(m, "sample_rate"))
                .map(|r| r as u32)
                .unwrap_or(default_rate);
            let wav = decode_raw_audio_slice(encoding, rate, pcm_slice)?;
            let rel = format!("{safe_id}.wav");
            let dst = out_dir.join(&rel);
            fs::write(&dst, &wav).map_err(|e| format!("write {}: {e}", dst.display()))?;
            output_files.push(rel);
            files_written += 1;
        }
        // 5. Identified BGR555 palettes -> swatch .png
        else if entry.format_id.as_deref() == Some("gfx.gba-palette") {
            let palette = decode_palette(slice)
                .map_err(|e| format!("decode palette {:?}: {e}", entry.id))?;
            let (w, h, rgba) = render_palette_swatch_rgba(&palette);
            let png = RawPngEncoder::encode_rgba8(w, h, &rgba)
                .map_err(|e| format!("encode palette png {:?}: {e}", entry.id))?;
            let rel = format!("{safe_id}.png");
            let dst = out_dir.join(&rel);
            fs::write(&dst, &png).map_err(|e| format!("write {}: {e}", dst.display()))?;
            output_files.push(rel);
            files_written += 1;
        }
        // 6. Wave 8-12+ structured studio containers -> sub-files / PNG / manifest.json
        else if let Some(studio_files) =
            try_export_structured_studio(rom, off, slice, entry, &safe_id, out_dir)?
        {
            files_written += studio_files.len();
            output_files.extend(studio_files);
        }
        // 7. All other identified/mapped entries -> raw .bin slice
        else {
            let rel = format!("{safe_id}.bin");
            let dst = out_dir.join(&rel);
            fs::write(&dst, slice).map_err(|e| format!("write {}: {e}", dst.display()))?;
            output_files.push(rel);
            files_written += 1;
        }

        exported.push(ExportedAsset {
            id: entry.id.clone(),
            status: entry.status,
            format_id: entry.format_id.clone(),
            offset: off as u64,
            size: entry.size,
            output_files,
        });
    }

    let report = ExportReport {
        schema: "gbakit.asset-export-manifest.v1".to_string(),
        rom_sha256: sha256_hex(rom),
        exported_entries: exported.len(),
        files_written,
        assets: exported,
    };

    let manifest_path = out_dir.join("export-manifest.json");
    let manifest_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("serialize export manifest: {e}"))?;
    fs::write(&manifest_path, manifest_json)
        .map_err(|e| format!("write {}: {e}", manifest_path.display()))?;

    Ok(report)
}

/// Returns `true` for identified `audio.*` formats that carry signed 8-bit PCM sample data
/// suitable for direct `.wav` export in [`export_assets_with_map`].
fn is_structured_pcm8_audio_format(fmt: &str) -> bool {
    matches!(
        fmt,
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
            | "audio.torus-gba-sample"
    )
}

/// Strip any inline sample header for engine-specific `audio.*-sample` formats and return
/// `(pcm8_slice, default_sample_rate_hz)`.
fn extract_pcm8_sample_payload<'a>(fmt: &str, slice: &'a [u8]) -> Result<(&'a [u8], u32), String> {
    match fmt {
        "audio.ead-sma-sample" => {
            if slice.len() <= 16 {
                return Err(format!(
                    "{fmt} slice too short ({} bytes; need > 16)",
                    slice.len()
                ));
            }
            let hdr_rate = u32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]);
            let rate = if (4_000..=48_000).contains(&hdr_rate) {
                hdr_rate
            } else {
                13_379
            };
            Ok((&slice[16..], rate))
        }
        "audio.musyx-sample" | "audio.natsume-sample" | "audio.fullfat-sample" => {
            if slice.len() <= 16 {
                return Err(format!(
                    "{fmt} slice too short ({} bytes; need > 16)",
                    slice.len()
                ));
            }
            Ok((&slice[16..], 13_379))
        }
        "audio.hudson-jp-sample" => {
            if slice.len() <= 6 {
                return Err(format!(
                    "{fmt} slice too short ({} bytes; need > 6)",
                    slice.len()
                ));
            }
            Ok((&slice[6..], 13_379))
        }
        _ => Ok((slice, 13_379)),
    }
}

/// Export Wave 8-12+ `studio.*` containers into structured sub-files, PNGs, and JSON manifests.
///
/// Returns `Ok(Some(output_files))` when structured extraction succeeded, or `Ok(None)` to fall
/// back to raw `.bin` export (e.g., for unsupported formats or partial/gap-sliced extents).
fn try_export_structured_studio(
    rom: &[u8],
    off: usize,
    slice: &[u8],
    entry: &AssetEntry,
    safe_id: &str,
    out_dir: &Path,
) -> Result<Option<Vec<String>>, String> {
    let Some(fmt) = entry.format_id.as_deref() else {
        return Ok(None);
    };

    match fmt {
        "studio.ns-pack" => {
            let Ok(pack) = gba_rom::formats::ns_pack::parse_ns_pack(slice) else {
                return Ok(None);
            };
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let member_name = sanitize_filename(&pack.name);
            let payload_rel = format!("{safe_id}/{member_name}.bin");
            let payload_dst = dir.join(format!("{member_name}.bin"));
            fs::write(&payload_dst, &pack.decoded)
                .map_err(|e| format!("write {}: {e}", payload_dst.display()))?;
            let manifest = serde_json::json!({
                "format_id": fmt,
                "name": pack.name,
                "flags": pack.flags,
                "compressed_bytes": pack.compressed.len(),
                "decoded_bytes": pack.decoded.len(),
                "consumed_len": pack.consumed_len,
                "payload_file": format!("{member_name}.bin"),
            });
            let manifest_rel = format!("{safe_id}/manifest.json");
            let manifest_dst = dir.join("manifest.json");
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(&manifest_dst, json_text)
                .map_err(|e| format!("write {}: {e}", manifest_dst.display()))?;
            Ok(Some(vec![payload_rel, manifest_rel]))
        }
        "studio.will-sprite-pack" => {
            let Ok(pack) = gba_rom::formats::will_sprite_pack::parse_will_sprite_pack(slice) else {
                return Ok(None);
            };
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let mut files = Vec::new();
            let mut frames_meta = Vec::with_capacity(pack.frame_offsets.len());
            let hdr_len = gba_rom::formats::will_sprite_pack::WILL_FRAME_HEADER_LEN;
            for (idx, &f_start) in pack.frame_offsets.iter().enumerate() {
                let f_end = pack
                    .frame_offsets
                    .get(idx + 1)
                    .copied()
                    .unwrap_or(pack.sec2_off);
                let Some(hdr_end) = f_start.checked_add(hdr_len) else {
                    continue;
                };
                if f_end <= hdr_end || f_end > slice.len() {
                    continue;
                }
                let hdr_bytes = &slice[f_start..hdr_end];
                let comp_bytes = &slice[hdr_end..f_end];
                let hdr_name = format!("frame_{idx:04}.hdr.bin");
                let hdr_dst = dir.join(&hdr_name);
                fs::write(&hdr_dst, hdr_bytes)
                    .map_err(|e| format!("write {}: {e}", hdr_dst.display()))?;
                files.push(format!("{safe_id}/{hdr_name}"));

                let (bin_name, decoded_len, decoded_ok) =
                    match decode_will_pack(comp_bytes, WILL_PACK_MAX_OUTPUT) {
                        Ok(dec) => {
                            let name = format!("frame_{idx:04}.bin");
                            let dst = dir.join(&name);
                            fs::write(&dst, &dec.bytes)
                                .map_err(|e| format!("write {}: {e}", dst.display()))?;
                            files.push(format!("{safe_id}/{name}"));
                            (name, dec.bytes.len(), true)
                        }
                        Err(_) => {
                            let name = format!("frame_{idx:04}.raw.bin");
                            let dst = dir.join(&name);
                            fs::write(&dst, comp_bytes)
                                .map_err(|e| format!("write {}: {e}", dst.display()))?;
                            files.push(format!("{safe_id}/{name}"));
                            (name, comp_bytes.len(), false)
                        }
                    };
                frames_meta.push(serde_json::json!({
                    "index": idx,
                    "offset": f_start,
                    "compressed_bytes": comp_bytes.len(),
                    "decoded_bytes": decoded_len,
                    "decoded": decoded_ok,
                    "header_file": hdr_name,
                    "payload_file": bin_name,
                }));
            }
            let manifest = serde_json::json!({
                "format_id": fmt,
                "sec0_off": pack.sec0_off,
                "sec1_off": pack.sec1_off,
                "sec2_off": pack.sec2_off,
                "total_size": pack.total_size,
                "sec0_count": pack.sec0_count,
                "frame0_method": pack.frame0_method,
                "frames": frames_meta,
            });
            let manifest_dst = dir.join("manifest.json");
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(&manifest_dst, json_text)
                .map_err(|e| format!("write {}: {e}", manifest_dst.display()))?;
            files.push(format!("{safe_id}/manifest.json"));
            Ok(Some(files))
        }
        "studio.strided-dir-archive" => {
            let Ok(arch) = gba_rom::formats::strided_dir_archive::parse(slice) else {
                return Ok(None);
            };
            let payload_base = match arch.mode {
                gba_rom::formats::strided_dir_archive::StridedDirMode::RelativeToBase => 0usize,
                gba_rom::formats::strided_dir_archive::StridedDirMode::RelativeToPayload => {
                    arch.table_offset + arch.entries.len() * arch.stride_bytes
                }
                _ => return Ok(None),
            };
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let mut files = Vec::new();
            let mut entries_meta = Vec::with_capacity(arch.entries.len());
            for (idx, ent) in arch.entries.iter().enumerate() {
                let start = payload_base.saturating_add(ent.raw_offset as usize);
                if start > arch.raw.len() {
                    continue;
                }
                let end = start.saturating_add(ent.size as usize).min(arch.raw.len());
                let name = format!("entry_{idx:04}.bin");
                let dst = dir.join(&name);
                fs::write(&dst, &arch.raw[start..end])
                    .map_err(|e| format!("write {}: {e}", dst.display()))?;
                files.push(format!("{safe_id}/{name}"));
                entries_meta.push(serde_json::json!({
                    "index": idx,
                    "raw_offset": ent.raw_offset,
                    "declared_size": ent.size,
                    "extracted_bytes": end - start,
                    "file": name,
                }));
            }
            let manifest = serde_json::json!({
                "format_id": fmt,
                "mode": format!("{:?}", arch.mode),
                "stride_bytes": arch.stride_bytes,
                "table_offset": arch.table_offset,
                "consumed_end": arch.consumed_end,
                "entries": entries_meta,
            });
            let manifest_dst = dir.join("manifest.json");
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(&manifest_dst, json_text)
                .map_err(|e| format!("write {}: {e}", manifest_dst.display()))?;
            files.push(format!("{safe_id}/manifest.json"));
            Ok(Some(files))
        }
        "studio.vv-headered-bank" => {
            let Ok(bank) = gba_rom::formats::vv_headered_bank::parse(slice) else {
                return Ok(None);
            };
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let mut files = Vec::new();
            let entry_count = bank.offsets.len().saturating_sub(1);
            let mut entries_meta = Vec::with_capacity(entry_count);
            for idx in 0..entry_count {
                let Some(payload) = bank.entry_bytes(idx) else {
                    continue;
                };
                let name = format!("entry_{idx:04}.bin");
                let dst = dir.join(&name);
                fs::write(&dst, payload).map_err(|e| format!("write {}: {e}", dst.display()))?;
                files.push(format!("{safe_id}/{name}"));
                entries_meta.push(serde_json::json!({
                    "index": idx,
                    "offset": bank.offsets[idx],
                    "size": payload.len(),
                    "file": name,
                }));
            }
            let manifest = serde_json::json!({
                "format_id": fmt,
                "table_off": bank.table_off,
                "header_meta": bank.header_meta,
                "version": bank.version,
                "consumed_end": bank.consumed_end,
                "entries": entries_meta,
            });
            let manifest_dst = dir.join("manifest.json");
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(&manifest_dst, json_text)
                .map_err(|e| format!("write {}: {e}", manifest_dst.display()))?;
            files.push(format!("{safe_id}/manifest.json"));
            Ok(Some(files))
        }
        "studio.chunsoft-siro-at4p" => {
            let Ok(asset) = gba_rom::formats::chunsoft_siro::parse(slice) else {
                return Ok(None);
            };
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let mut files = Vec::new();
            let manifest = match asset {
                gba_rom::formats::chunsoft_siro::ChunsoftSiroAsset::PksDir(arch) => {
                    let mut entries_meta = Vec::with_capacity(arch.entries.len());
                    for (idx, ent) in arch.entries.iter().enumerate() {
                        let end = ent.data_offset.saturating_add(ent.data_len).min(slice.len());
                        let payload = if ent.data_offset <= end {
                            &slice[ent.data_offset..end]
                        } else {
                            &[]
                        };
                        let clean = sanitize_filename(&ent.name);
                        let name = format!("{idx:04}_{clean}.bin");
                        let dst = dir.join(&name);
                        fs::write(&dst, payload)
                            .map_err(|e| format!("write {}: {e}", dst.display()))?;
                        files.push(format!("{safe_id}/{name}"));
                        entries_meta.push(serde_json::json!({
                            "index": idx,
                            "name": ent.name,
                            "data_offset": ent.data_offset,
                            "data_len": payload.len(),
                            "file": name,
                        }));
                    }
                    serde_json::json!({
                        "format_id": fmt,
                        "kind": "pksdir0",
                        "base_addr": format!("0x{:08X}", arch.base_addr),
                        "consumed_end": arch.consumed_end,
                        "entries": entries_meta,
                    })
                }
                gba_rom::formats::chunsoft_siro::ChunsoftSiroAsset::SiroAt4p(siro) => {
                    let (payload_file, decoded_bytes, decoded_ok) =
                        match decode_at4p(&siro.at4p_raw, DEFAULT_MAX_OUTPUT) {
                            Ok(dec) => {
                                let dst = dir.join("payload.bin");
                                fs::write(&dst, &dec.bytes)
                                    .map_err(|e| format!("write {}: {e}", dst.display()))?;
                                files.push(format!("{safe_id}/payload.bin"));
                                ("payload.bin", dec.bytes.len(), true)
                            }
                            Err(_) => {
                                let dst = dir.join("payload.raw.bin");
                                fs::write(&dst, &siro.at4p_raw)
                                    .map_err(|e| format!("write {}: {e}", dst.display()))?;
                                files.push(format!("{safe_id}/payload.raw.bin"));
                                ("payload.raw.bin", siro.at4p_raw.len(), false)
                            }
                        };
                    serde_json::json!({
                        "format_id": fmt,
                        "kind": "siro_at4p",
                        "magic": String::from_utf8_lossy(&siro.magic),
                        "data_ptr": format!("0x{:08X}", siro.data_ptr),
                        "reloc_ptr": format!("0x{:08X}", siro.reloc_ptr),
                        "reserved": siro.reserved,
                        "compressed_bytes": siro.at4p_raw.len(),
                        "decoded_bytes": decoded_bytes,
                        "decoded": decoded_ok,
                        "payload_file": payload_file,
                    })
                }
                gba_rom::formats::chunsoft_siro::ChunsoftSiroAsset::At4p(standalone) => {
                    let (payload_file, decoded_bytes, decoded_ok) =
                        match decode_at4p(&standalone.raw, DEFAULT_MAX_OUTPUT) {
                            Ok(dec) => {
                                let dst = dir.join("payload.bin");
                                fs::write(&dst, &dec.bytes)
                                    .map_err(|e| format!("write {}: {e}", dst.display()))?;
                                files.push(format!("{safe_id}/payload.bin"));
                                ("payload.bin", dec.bytes.len(), true)
                            }
                            Err(_) => {
                                let dst = dir.join("payload.raw.bin");
                                fs::write(&dst, &standalone.raw)
                                    .map_err(|e| format!("write {}: {e}", dst.display()))?;
                                files.push(format!("{safe_id}/payload.raw.bin"));
                                ("payload.raw.bin", standalone.raw.len(), false)
                            }
                        };
                    serde_json::json!({
                        "format_id": fmt,
                        "kind": "standalone_at4p",
                        "compressed_bytes": standalone.raw.len(),
                        "decoded_bytes": decoded_bytes,
                        "decoded": decoded_ok,
                        "payload_file": payload_file,
                    })
                }
            };
            let manifest_dst = dir.join("manifest.json");
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(&manifest_dst, json_text)
                .map_err(|e| format!("write {}: {e}", manifest_dst.display()))?;
            files.push(format!("{safe_id}/manifest.json"));
            Ok(Some(files))
        }
        "studio.dimps-bg" => {
            let Ok(bg) = gba_rom::formats::dimps_stage::parse_bg(slice) else {
                return Ok(None);
            };
            let Ok((rgba, w_px, h_px)) = bg.decode_rgba() else {
                return Ok(None);
            };
            let png = RawPngEncoder::encode_rgba8(w_px as u32, h_px as u32, &rgba)
                .map_err(|e| format!("encode dimps-bg png for {:?}: {e}", entry.id))?;
            let png_rel = format!("{safe_id}.png");
            let png_dst = out_dir.join(&png_rel);
            fs::write(&png_dst, &png).map_err(|e| format!("write {}: {e}", png_dst.display()))?;
            let meta = serde_json::json!({
                "format_id": fmt,
                "width_px": w_px,
                "height_px": h_px,
                "width_tiles": bg.desc.w_tiles,
                "height_tiles": bg.desc.h_tiles,
                "map_bpp": bg.map_bpp,
                "palette_colors": bg.desc.pal_cnt,
                "tiles_bytes": bg.tiles.len(),
                "tilemap_bytes": bg.tilemap.len(),
                "consumed_end": bg.consumed_end,
                "image_file": png_rel,
            });
            let json_rel = format!("{safe_id}.json");
            let json_dst = out_dir.join(&json_rel);
            let json_text = serde_json::to_string_pretty(&meta)
                .map_err(|e| format!("serialize metadata for {:?}: {e}", entry.id))?;
            fs::write(&json_dst, json_text)
                .map_err(|e| format!("write {}: {e}", json_dst.display()))?;
            Ok(Some(vec![png_rel, json_rel]))
        }
        "studio.fluid-tilemap-bank" => {
            if gba_rom::formats::fluid_tilemap::validate(slice).is_err() {
                return Ok(None);
            }
            let w = u16::from_le_bytes([slice[0], slice[1]]) as usize;
            let h = u16::from_le_bytes([slice[2], slice[3]]) as usize;
            let table_check = u16::from_le_bytes([slice[4], slice[5]]);
            let Some(cells) = w.checked_mul(h) else {
                return Ok(None);
            };
            let Some(tab_end) = cells.checked_mul(3).and_then(|n| n.checked_add(6)) else {
                return Ok(None);
            };
            if tab_end > slice.len() {
                return Ok(None);
            }
            let mut non_empty = 0usize;
            for k in 0..cells {
                if slice[6 + k * 3 + 2] != 0xFF {
                    non_empty += 1;
                }
            }
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let tm_rel = format!("{safe_id}/tilemap_u24.bin");
            fs::write(dir.join("tilemap_u24.bin"), &slice[6..tab_end])
                .map_err(|e| format!("write tilemap_u24.bin: {e}"))?;
            let blob_rel = format!("{safe_id}/tiles_blob.bin");
            fs::write(dir.join("tiles_blob.bin"), &slice[tab_end..])
                .map_err(|e| format!("write tiles_blob.bin: {e}"))?;
            let manifest = serde_json::json!({
                "format_id": fmt,
                "width": w,
                "height": h,
                "table_check": table_check,
                "total_cells": w * h,
                "non_empty_cells": non_empty,
                "tilemap_bytes": tab_end - 6,
                "tiles_blob_bytes": slice.len() - tab_end,
                "tilemap_file": "tilemap_u24.bin",
                "tiles_blob_file": "tiles_blob.bin",
            });
            let manifest_rel = format!("{safe_id}/manifest.json");
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(dir.join("manifest.json"), json_text)
                .map_err(|e| format!("write manifest.json: {e}"))?;
            Ok(Some(vec![tm_rel, blob_rel, manifest_rel]))
        }
        "studio.capcom-rmf-bank" => {
            // Descriptor table + compressed LZ bank pairs discovered via ROM literal pool.
            let hits = gba_rom::formats::capcom_rmf_bank::scan_capcom_rmf_bank(rom);
            let mut paired_base = None;
            for pair in hits.as_chunks::<2>().0 {
                if pair[0].subkind == "descriptor_table"
                    && pair[1].subkind == "lz_data_bank"
                    && pair[0].offset == off
                    && pair[0].size == slice.len()
                {
                    paired_base = Some(pair[1].offset);
                    break;
                }
            }
            let Some(data_base) = paired_base else {
                return Ok(None);
            };
            let Ok(bank) =
                gba_rom::formats::capcom_rmf_bank::parse_capcom_rmf_bank(rom, off, data_base)
            else {
                return Ok(None);
            };
            let dir = out_dir.join(safe_id);
            fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
            let mut files = Vec::new();
            let mut entries_meta = Vec::with_capacity(bank.entries.len());
            for (idx, ent) in bank.entries.iter().enumerate() {
                let start = bank.data_base.saturating_add(ent.rel_offset);
                let end = start.saturating_add(ent.comp_size).min(rom.len());
                if start >= end {
                    continue;
                }
                let (name, decoded_bytes, decoded_ok) =
                    match gba_compress::decode_capcom_rmf_lz_raw(&rom[start..end], ent.decomp_size)
                    {
                        Ok(dec) => {
                            let name = format!("entry_{idx:04}.bin");
                            let dst = dir.join(&name);
                            fs::write(&dst, &dec.bytes)
                                .map_err(|e| format!("write {}: {e}", dst.display()))?;
                            files.push(format!("{safe_id}/{name}"));
                            (name, dec.bytes.len(), true)
                        }
                        Err(_) => {
                            let name = format!("entry_{idx:04}.raw.bin");
                            let dst = dir.join(&name);
                            fs::write(&dst, &rom[start..end])
                                .map_err(|e| format!("write {}: {e}", dst.display()))?;
                            files.push(format!("{safe_id}/{name}"));
                            (name, end - start, false)
                        }
                    };
                entries_meta.push(serde_json::json!({
                    "index": idx,
                    "rel_offset": ent.rel_offset,
                    "comp_size": ent.comp_size,
                    "decomp_size": ent.decomp_size,
                    "decoded_bytes": decoded_bytes,
                    "decoded": decoded_ok,
                    "file": name,
                }));
            }
            let manifest = serde_json::json!({
                "format_id": fmt,
                "table_offset": format!("0x{:X}", bank.table_offset),
                "data_base": format!("0x{:X}", bank.data_base),
                "table_size": bank.table_size,
                "data_size": bank.data_size,
                "entries": entries_meta,
            });
            let json_text = serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("serialize manifest for {:?}: {e}", entry.id))?;
            fs::write(dir.join("manifest.json"), json_text)
                .map_err(|e| format!("write manifest.json: {e}"))?;
            files.push(format!("{safe_id}/manifest.json"));
            Ok(Some(files))
        }
        _ => Ok(None),
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "asset".to_string()
    } else {
        cleaned
    }
}

fn render_raw_tiles_rgba(
    data: &[u8],
    bpp: u64,
    tiles_per_row: usize,
    palette: &[[u8; 4]],
) -> Result<(u32, u32, Vec<u8>), String> {
    let tile_bytes = if bpp == 8 { 64usize } else { 32usize };
    let tile_count = data.len() / tile_bytes;
    if tile_count == 0 {
        return Err("no complete tiles in raw-image slice".into());
    }
    let cols = tiles_per_row.min(tile_count).max(1);
    let rows = tile_count.div_ceil(cols);
    let width = (cols * 8) as u32;
    let height = (rows * 8) as u32;
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];

    for t in 0..tile_count {
        let tile_slice = &data[t * tile_bytes..(t + 1) * tile_bytes];
        let indices = if bpp == 8 {
            decode_tile_8bpp(tile_slice).map_err(|e| e.to_string())?
        } else {
            decode_tile_4bpp(tile_slice).map_err(|e| e.to_string())?
        };
        let tx = (t % cols) * 8;
        let ty = (t / cols) * 8;
        for py in 0..8 {
            for px in 0..8 {
                let idx = indices[py * 8 + px] as usize;
                let col = palette.get(idx).copied().unwrap_or([0, 0, 0, 255]);
                let dst = ((ty + py) * (width as usize) + (tx + px)) * 4;
                rgba[dst..dst + 4].copy_from_slice(&col);
            }
        }
    }

    Ok((width, height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_lz77;
    use gba_gfx::rgb8_to_bgr555;
    use gba_rom::{compute_header_complement, pack_archive};

    fn make_synthetic_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 4096];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"ASSETMAPTEST");
        rom[0xAC..0xB0].copy_from_slice(b"AMTE");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        // Pointer table at 0x100 referencing palette (0x200) and LZ77 blob (0x300)
        rom[0x100..0x104].copy_from_slice(&(ROM_BUS_BASE + 0x200).to_le_bytes());
        rom[0x104..0x108].copy_from_slice(&(ROM_BUS_BASE + 0x300).to_le_bytes());

        // 16-color BGR555 palette at 0x200
        for i in 0..16 {
            let c = rgb8_to_bgr555((i * 16) as u8, ((15 - i) * 16) as u8, (i * 8) as u8);
            rom[0x200 + i * 2..0x200 + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }

        // LZ77 compressed payload at 0x300
        let raw_payload = vec![0x42u8; 256];
        let lz = encode_lz77(&raw_payload).expect("encode lz77");
        rom[0x300..0x300 + lz.len()].copy_from_slice(&lz);

        // PACK archive at 0x500
        let pack = pack_archive(
            ArchiveFormat::Pack,
            &[("a", b"hello-pack-a".as_slice()), ("b", b"hello-pack-b".as_slice())],
        )
        .expect("pack archive");
        rom[0x500..0x500 + pack.len()].copy_from_slice(&pack);

        // Raw 4bpp tile at 0x700 (for manual mapped test)
        for i in 0..32 {
            rom[0x700 + i] = ((i % 16) as u8) | ((((i + 1) % 16) as u8) << 4);
        }

        // Trailing 0xFF padding at 0xC00..0x1000
        rom[0xC00..0x1000].fill(0xFF);
        rom
    }

    #[test]
    fn sha256_and_entropy_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(shannon_entropy(&[0xFF; 64]), 0.0);
        let uniform: Vec<u8> = (0..=255).collect();
        assert_eq!(shannon_entropy(&uniform), 8.0);
    }

    #[test]
    fn generate_merge_verify_markdown_and_export_roundtrip() {
        let rom = make_synthetic_rom();
        let map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: true }, None);

        assert_eq!(map.schema, ASSET_MAP_SCHEMA);
        assert_eq!(map.schema_version, 1);
        assert_eq!(map.kit, "gbakit");
        assert_eq!(map.media.total_bytes, Some(rom.len() as u64));

        // 100% byte accounting
        let accounted: u64 = map.entries.iter().map(|e| e.size).sum();
        assert_eq!(accounted, rom.len() as u64);

        // Expected auto-detected entries present
        assert!(map.entries.iter().any(|e| e.format_id.as_deref() == Some("gba.rom-header")));
        assert!(map.entries.iter().any(|e| e.format_id.as_deref() == Some("archive.pack")));
        assert!(map.entries.iter().any(|e| e.format_id.as_deref() == Some("compress.bios-lz77")));
        assert!(map.entries.iter().any(|e| e.format_id.as_deref() == Some("gfx.gba-palette")));
        assert!(map
            .entries
            .iter()
            .any(|e| e.status == AssetStatus::Opaque
                && e.mapping.as_ref().and_then(|m| m.opaque_class) == Some(OpaqueClass::Padding)));

        // Code refs and structured pointer references attached to palette at 0x200
        let pal = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x200))
            .expect("palette at 0x200");
        assert!(pal.code_refs.contains(&"0x08000100".to_string()));
        assert_eq!(pal.references.len(), 1);
        assert_eq!(
            pal.references[0],
            PointerReference {
                at: 0x100,
                width: 4,
                endian: Endian::Le,
                form: "gba_rom_ptr".to_string(),
                shift: None,
                add: Some(i64::from(ROM_BUS_BASE)),
                bank: None,
                note: None,
            }
        );

        // Trailing ROM padding auto-populated in free_space
        assert_eq!(map.free_space.len(), 1);
        assert_eq!(
            map.free_space[0],
            FreeSpaceRegion {
                offset: 0xC00,
                size: 0x400,
                bank: None,
                note: Some("trailing ROM padding".to_string()),
            }
        );

        // Verify passes
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);
        assert_eq!(vr.accounted_bytes, rom.len() as u64);
        assert!(vr.coverage_pct > 20.0);

        // Add a curated mapped raw-image entry paired with the palette and merge
        let mut curated = map.clone();
        let mut params = serde_json::Map::new();
        params.insert("bpp".to_string(), serde_json::json!(4));
        params.insert("tiles_per_row".to_string(), serde_json::json!(1));
        curated.entries.push(AssetEntry {
            id: "hero_tile".to_string(),
            path: None,
            offset: Some(0x700),
            lba: None,
            size: 32,
            reserved_capacity: Some(64),
            sha256: Some(sha256_hex(&rom[0x700..0x720])),
            status: AssetStatus::Mapped,
            format_id: None,
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::RawImage,
                schema_ref: None,
                params: Some(params),
                paired_with: Some(StringOrVec::One(pal.id.clone())),
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: None,
                evidence: Some("manual unit test tile".to_string()),
            }),
            verified: None,
        });

        let merged = generate_asset_map(
            &rom,
            &GenerateOptions { with_code_refs: false },
            Some(&curated),
        );
        let merged_hero = merged
            .entries
            .iter()
            .find(|e| e.id == "hero_tile" && e.status == AssetStatus::Mapped)
            .expect("hero_tile preserved across merge");
        assert_eq!(merged_hero.reserved_capacity, Some(64));
        let merged_vr = verify_asset_map(&rom, &merged);
        assert!(merged_vr.valid, "merged verify errors: {:?}", merged_vr.errors);
        assert_eq!(merged_vr.mapped_bytes, 32);

        // Markdown rendering
        let md = render_asset_map_markdown(&merged, Some(&merged_vr));
        assert!(md.contains("formatkit.asset-map.v1"));
        assert!(md.contains("hero_tile"));
        assert!(md.contains("Coverage Summary"));

        // Export assets + --force guard
        let out_dir = std::env::temp_dir().join(format!(
            "gbakit_asset_map_unit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&out_dir);
        let exp = export_assets_with_map(&rom, &merged, &out_dir, false).expect("export");
        assert!(exp.files_written >= 4);
        assert!(out_dir.join("hero_tile.png").is_file());
        assert!(out_dir.join("export-manifest.json").is_file());

        // Non-empty dir without --force fails
        let err = export_assets_with_map(&rom, &merged, &out_dir, false).unwrap_err();
        assert!(err.contains("refusing to overwrite"));

        // With --force succeeds
        export_assets_with_map(&rom, &merged, &out_dir, true).expect("export with force");
        let _ = fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn free_space_shared_and_relocation_preserved_across_merge() {
        let rom = make_synthetic_rom();
        let mut map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: true }, None);

        // Curate free_space, shared resources, and entry relocation metadata
        map.free_space.push(FreeSpaceRegion {
            offset: 0x800,
            size: 0x100,
            bank: Some(0),
            note: Some("curated scratch slack".to_string()),
        });
        let mut shared = serde_json::Map::new();
        shared.insert(
            "charmaps".to_string(),
            serde_json::json!({ "default": { "0x00": " " } }),
        );
        shared.insert(
            "palettes".to_string(),
            serde_json::json!({ "ui": "pal16_00000200" }),
        );
        map.shared = Some(shared.clone());

        // Curate reserved_capacity and a custom PointerReference on the identified LZ77 entry
        let lz_entry = map
            .entries
            .iter_mut()
            .find(|e| e.offset == Some(0x300))
            .expect("lz77 at 0x300");
        lz_entry.reserved_capacity = Some(512);
        lz_entry.references.push(PointerReference {
            at: 0x110,
            width: 4,
            endian: Endian::Le,
            form: "gba_rom_ptr".to_string(),
            shift: Some(0),
            add: Some(i64::from(ROM_BUS_BASE)),
            bank: Some(0),
            note: Some("curated table pointer".to_string()),
        });

        let merged = generate_asset_map(
            &rom,
            &GenerateOptions { with_code_refs: true },
            Some(&map),
        );

        // Curated free_space preserved without duplicating trailing padding
        assert_eq!(merged.free_space.len(), 2);
        assert!(merged
            .free_space
            .iter()
            .any(|r| r.offset == 0x800 && r.size == 0x100 && r.bank == Some(0)));
        assert_eq!(
            merged
                .free_space
                .iter()
                .filter(|r| r.offset == 0xC00 && r.size == 0x400)
                .count(),
            1
        );
        assert_eq!(merged.shared, Some(shared));

        // Curated reserved_capacity and references preserved on re-detected LZ77 entry
        let merged_lz = merged
            .entries
            .iter()
            .find(|e| e.offset == Some(0x300))
            .expect("merged lz77");
        assert_eq!(merged_lz.reserved_capacity, Some(512));
        assert!(merged_lz.references.iter().any(|r| r.at == 0x104));
        assert!(merged_lz
            .references
            .iter()
            .any(|r| r.at == 0x110 && r.note.as_deref() == Some("curated table pointer")));

        // JSON roundtrip preserves all v1.1 fields
        let json = serde_json::to_string_pretty(&merged).expect("serialize");
        let parsed: AssetMap = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, merged);
        let vr = verify_asset_map(&rom, &parsed);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);
    }

    #[test]
    fn multi_companion_relations_and_paired_with_resolution() {
        let one = StringOrVec::One("pal_a".to_string());
        assert_eq!(one.first(), Some("pal_a"));
        assert_eq!(one.as_slice_iter().collect::<Vec<_>>(), vec!["pal_a"]);

        let many = StringOrVec::Many(vec!["pal_a".to_string(), "pal_b".to_string()]);
        assert_eq!(many.first(), Some("pal_a"));
        assert_eq!(
            many.as_slice_iter().collect::<Vec<_>>(),
            vec!["pal_a", "pal_b"]
        );

        // JSON untagged roundtrip
        assert_eq!(serde_json::to_string(&one).unwrap(), "\"pal_a\"");
        assert_eq!(
            serde_json::to_string(&many).unwrap(),
            "[\"pal_a\",\"pal_b\"]"
        );
        assert_eq!(
            serde_json::from_str::<StringOrVec>("\"pal_a\"").unwrap(),
            one
        );
        assert_eq!(
            serde_json::from_str::<StringOrVec>("[\"pal_a\",\"pal_b\"]").unwrap(),
            many
        );

        // Test relations["palette"] precedence over paired_with during verify + export
        let rom = make_synthetic_rom();
        let mut map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let pal_id = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x200))
            .expect("palette")
            .id
            .clone();

        let mut relations = BTreeMap::new();
        relations.insert("palette".to_string(), StringOrVec::One(pal_id.clone()));
        relations.insert(
            "tilemap".to_string(),
            StringOrVec::Many(vec!["tm_a".to_string(), "tm_b".to_string()]),
        );

        let mut params = serde_json::Map::new();
        params.insert("bpp".to_string(), serde_json::json!(4));
        params.insert("tiles_per_row".to_string(), serde_json::json!(1));

        map.entries.push(AssetEntry {
            id: "rel_tile".to_string(),
            path: None,
            offset: Some(0x700),
            lba: None,
            size: 32,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&rom[0x700..0x720])),
            status: AssetStatus::Mapped,
            format_id: None,
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::RawImage,
                schema_ref: None,
                params: Some(params.clone()),
                // Intentionally bogus paired_with to prove relations["palette"] takes priority
                paired_with: Some(StringOrVec::Many(vec![
                    "nonexistent_pal".to_string(),
                    "other_pal".to_string(),
                ])),
                relations,
                inner_format: None,
                opaque_class: None,
                evidence: Some("relations precedence test".to_string()),
            }),
            verified: None,
        });

        // Also add a second tile using paired_with: Many([pal_id, ...]) fallback
        map.entries.push(AssetEntry {
            id: "paired_many_tile".to_string(),
            path: None,
            offset: Some(0x720),
            lba: None,
            size: 32,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&rom[0x720..0x740])),
            status: AssetStatus::Mapped,
            format_id: None,
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::RawImage,
                schema_ref: None,
                params: Some(params),
                paired_with: Some(StringOrVec::Many(vec![
                    pal_id,
                    "unused_secondary".to_string(),
                ])),
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: None,
                evidence: Some("paired_with Many fallback test".to_string()),
            }),
            verified: None,
        });

        let merged = generate_asset_map(&rom, &GenerateOptions::default(), Some(&map));
        let vr = verify_asset_map(&rom, &merged);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let out_dir = std::env::temp_dir().join(format!(
            "gbakit_asset_map_relations_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&out_dir);
        let exp = export_assets_with_map(&rom, &merged, &out_dir, false).expect("export");
        assert!(exp.files_written >= 5);
        assert!(out_dir.join("rel_tile.png").is_file());
        assert!(out_dir.join("paired_many_tile.png").is_file());
        let _ = fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn verify_rejects_out_of_bounds_free_space_and_references() {
        let rom = make_synthetic_rom();
        let mut map = generate_asset_map(&rom, &GenerateOptions::default(), None);

        // Add out-of-bounds free_space region
        map.free_space.push(FreeSpaceRegion {
            offset: rom.len() as u64 - 16,
            size: 32,
            bank: None,
            note: Some("oob".to_string()),
        });

        // Add out-of-bounds and zero-width references on the first entry
        map.entries[0].references.push(PointerReference {
            at: rom.len() as u64 - 2,
            width: 4,
            endian: Endian::Le,
            form: "gba_rom_ptr".to_string(),
            shift: None,
            add: Some(i64::from(ROM_BUS_BASE)),
            bank: None,
            note: None,
        });
        map.entries[0].references.push(PointerReference {
            at: 0x100,
            width: 0,
            endian: Endian::Be,
            form: "invalid_width".to_string(),
            shift: None,
            add: None,
            bank: None,
            note: None,
        });

        let vr = verify_asset_map(&rom, &map);
        assert!(!vr.valid);
        assert!(vr.errors.iter().any(|e| e.contains("free_space")));
        assert!(vr.errors.iter().any(|e| e.contains("references[0]") && e.contains("exceeds ROM length")));
        assert!(vr.errors.iter().any(|e| e.contains("references[1]") && e.contains("invalid width 0")));
    }

    #[test]
    fn generate_and_verify_detects_wave1_studio_formats() {
        let mut rom = make_synthetic_rom();
        rom.resize(0x2000, 0xEE);

        // 1. studio.plt-engine (PLT0 at 0x1000)
        let mut plt = Vec::with_capacity(48);
        plt.extend_from_slice(b"PLT\0");
        plt.extend_from_slice(&16u32.to_le_bytes());
        for i in 0u16..20 {
            plt.extend_from_slice(&(i * 0x0421).to_le_bytes());
        }
        rom[0x1000..0x1000 + plt.len()].copy_from_slice(&plt);

        // 2. studio.is-asc03 (CMNT chunk stream at 0x1100)
        let mut cmnt = Vec::new();
        for (tag, payload) in [
            (*b"CMNT", &[0x01u8, 0x01, b'X'][..]),
            (*b"CLRC", &[0x00, 0x00][..]),
            (*b"MODE", &[32, 32, 0, 2][..]),
            (*b"VER ", b"IS-ASC03"),
            (*b"END ", &[][..]),
        ] {
            cmnt.extend_from_slice(&tag);
            cmnt.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            cmnt.extend_from_slice(payload);
        }
        rom[0x1100..0x1100 + cmnt.len()].copy_from_slice(&cmnt);

        // 3. studio.piff-rbhf (PIFF + PACK sub-chunk + GLOB at 0x1200)
        let mut piff_body = Vec::new();
        piff_body.extend_from_slice(b"PACK");
        piff_body.extend_from_slice(&16u32.to_le_bytes());
        piff_body.extend_from_slice(&[0x55u8; 16]);
        piff_body.extend_from_slice(b"GLOB");
        piff_body.extend_from_slice(&16u32.to_le_bytes()); // header-inclusive
        piff_body.extend_from_slice(&[0x11u8; 8]);
        let total = 20u32 + 12 + piff_body.len() as u32;
        let mut piff = Vec::new();
        piff.extend_from_slice(b"PIFF");
        piff.extend_from_slice(&total.to_le_bytes());
        piff.extend_from_slice(b"RBHF");
        piff.extend_from_slice(b"RBHH");
        piff.extend_from_slice(&12u32.to_le_bytes());
        piff.extend_from_slice(&[0u8; 12]);
        piff.extend_from_slice(&piff_body);
        rom[0x1200..0x1200 + piff.len()].copy_from_slice(&piff);

        // 4. studio.riff-scr (header-inclusive RIFF SCR at 0x1400)
        let mut riff_body = Vec::new();
        riff_body.extend_from_slice(b"SCR ");
        riff_body.extend_from_slice(b"CODE");
        riff_body.extend_from_slice(&16u32.to_le_bytes());
        riff_body.extend_from_slice(&12u32.to_le_bytes());
        riff_body.extend_from_slice(&[0x23u8; 12]);
        riff_body.extend_from_slice(b"STR ");
        riff_body.extend_from_slice(&4u32.to_le_bytes());
        riff_body.extend_from_slice(&0u32.to_le_bytes());
        let riff_total = 8u32 + riff_body.len() as u32;
        let mut riff = Vec::new();
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&riff_total.to_le_bytes());
        riff.extend_from_slice(&riff_body);
        rom[0x1400..0x1400 + riff.len()].copy_from_slice(&riff);

        // 5. studio.anim-fram (FRAM table at 0x1500)
        let mut fram = Vec::new();
        fram.extend_from_slice(b"FRAM");
        fram.extend_from_slice(&20u32.to_le_bytes());
        fram.extend_from_slice(&2u32.to_le_bytes());
        fram.extend_from_slice(&0u32.to_le_bytes());
        fram.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0]);
        rom[0x1500..0x1500 + fram.len()].copy_from_slice(&fram);

        // 6. studio.mbm-mcm (MBM0+MCM0 raw at 0x1600)
        let mut mbm = vec![0u8; 48 + 32];
        mbm[0..4].copy_from_slice(b"MBM\0");
        mbm[4..8].copy_from_slice(&0x0020_0400u32.to_le_bytes());
        mbm[8..10].copy_from_slice(&16u16.to_le_bytes());
        mbm[10..12].copy_from_slice(&16u16.to_le_bytes());
        mbm[16..20].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        mbm[20..24].copy_from_slice(&(0x0800_0000u32 + 32).to_le_bytes());
        mbm[24..28].copy_from_slice(b"MCM\0");
        mbm[28..32].copy_from_slice(&32u32.to_le_bytes());
        mbm[32..36].copy_from_slice(&0x1000u32.to_le_bytes());
        mbm[36..40].copy_from_slice(&1u32.to_le_bytes());
        mbm[40..44].copy_from_slice(&0u32.to_le_bytes());
        mbm[44..48].copy_from_slice(&0x0800_0000u32.to_le_bytes());
        rom[0x1600..0x1600 + mbm.len()].copy_from_slice(&mbm);

        // 7. studio.map0 (8x8 MAP0 at 0x1700)
        let mut map0 = Vec::new();
        map0.extend_from_slice(b"MAP\0");
        map0.extend_from_slice(&8u16.to_le_bytes());
        map0.extend_from_slice(&8u16.to_le_bytes());
        map0.extend_from_slice(&[0x12u8; 32]);
        rom[0x1700..0x1700 + map0.len()].copy_from_slice(&map0);

        // 8. studio.mto0 (MTO0 big table at 0x1800)
        let mut mto0 = Vec::new();
        mto0.extend_from_slice(b"MTO\0");
        mto0.extend_from_slice(&100u32.to_le_bytes());
        mto0.extend_from_slice(&5u32.to_le_bytes());
        mto0.extend_from_slice(b"MTO\0");
        mto0.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        mto0.extend_from_slice(&0u32.to_le_bytes());
        rom[0x1800..0x1800 + mto0.len()].copy_from_slice(&mto0);

        // 9. studio.brow (BROWN small table at 0x1900)
        let mut brow = Vec::new();
        brow.extend_from_slice(b"BROWN01\0");
        for i in 0..11u8 {
            brow.push(i + 1);
            brow.push(0);
        }
        rom[0x1900..0x1900 + brow.len()].copy_from_slice(&brow);

        // 10. studio.pac3 (PAC3 stream at 0x1A00)
        let mut pac3 = Vec::new();
        pac3.extend_from_slice(b"PAC3");
        for w in [4u32, 0xB000_0001, 1, 0x8000_0001, 0, 0xFFFF_FFFF, 0] {
            pac3.extend_from_slice(&w.to_le_bytes());
        }
        rom[0x1A00..0x1A00 + pac3.len()].copy_from_slice(&pac3);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let fmt_ids: Vec<&str> = map
            .entries
            .iter()
            .filter_map(|e| e.format_id.as_deref())
            .collect();
        for expected in [
            FORMAT_ID_PLT_ENGINE,
            FORMAT_ID_IS_ASC03,
            FORMAT_ID_PIFF_RBHF,
            FORMAT_ID_RIFF_SCR,
            FORMAT_ID_ANIM_FRAM,
            FORMAT_ID_MBM_MCM,
            FORMAT_ID_MAP0,
            FORMAT_ID_MTO0,
            FORMAT_ID_BROW,
            FORMAT_ID_PAC3,
        ] {
            assert!(fmt_ids.contains(&expected), "missing format_id {expected}");
        }
        // Ensure the PACK sub-chunk inside PIFF at 0x1200..0x1300 was NOT misclassified as archive.pack
        assert!(!map.entries.iter().any(|e| {
            e.format_id.as_deref() == Some("archive.pack")
                && e.offset.is_some_and(|off| (0x1200..0x1300).contains(&off))
        }));
    }

    #[test]
    fn multicart_recursive_dispatch_shifts_offsets_and_verifies() {
        use gba_compress::encode_rle;
        use gba_rom::{AGB_LOGO_LEN, AGB_LOGO_OFFSET, AGB_NINTENDO_LOGO};

        let make_hdr = |title: &[u8; 12], code: &[u8; 4]| -> Vec<u8> {
            let mut h = vec![0u8; HEADER_SIZE];
            h[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
            h[AGB_LOGO_OFFSET..AGB_LOGO_OFFSET + AGB_LOGO_LEN]
                .copy_from_slice(&AGB_NINTENDO_LOGO);
            h[0xA0..0xAC].copy_from_slice(title);
            h[0xAC..0xB0].copy_from_slice(code);
            h[0xB0..0xB2].copy_from_slice(b"01");
            h[0xB2] = 0x96;
            h[0xBD] = compute_header_complement(&h[0xA0..0xBD]);
            h
        };

        let mut rom = vec![0u8; 0x30000];
        // Outer boot menu at 0x00000
        rom[0..HEADER_SIZE].copy_from_slice(&make_hdr(b"MULTICART   ", b"BMCE"));
        rom[0xF000..0x10000].fill(0xFF);

        // Sub-ROM #0 at 0x10000 with its own 0x08000000-relative pointer table -> LZ77 + trailing padding
        let sub0_base = 0x10000usize;
        rom[sub0_base..sub0_base + HEADER_SIZE]
            .copy_from_slice(&make_hdr(b"SUB GAME 0  ", b"BS0E"));
        let lz = encode_lz77(&vec![0x5Au8; 512]).expect("encode lz77");
        for i in 0..4usize {
            let off = sub0_base + 0x200 + i * 4;
            let rel_target = 0x400 + i * 0x100;
            rom[off..off + 4].copy_from_slice(&(ROM_BUS_BASE + rel_target as u32).to_le_bytes());
            rom[sub0_base + rel_target..sub0_base + rel_target + lz.len()].copy_from_slice(&lz);
        }
        rom[sub0_base + 0xE000..sub0_base + 0x10000].fill(0xFF);

        // Sub-ROM #1 at 0x20000 with a PACK archive + RLE pointer table
        let sub1_base = 0x20000usize;
        rom[sub1_base..sub1_base + HEADER_SIZE]
            .copy_from_slice(&make_hdr(b"SUB GAME 1  ", b"BS1E"));
        let pack = pack_archive(
            ArchiveFormat::Pack,
            &[("x", b"sub1-pack-x".as_slice()), ("y", b"sub1-pack-y".as_slice())],
        )
        .expect("pack");
        rom[sub1_base + 0x300..sub1_base + 0x300 + pack.len()].copy_from_slice(&pack);
        let rle = encode_rle(&vec![0x33u8; 256]).expect("encode rle");
        for i in 0..4usize {
            let off = sub1_base + 0x200 + i * 4;
            let rel_target = 0x600 + i * 0x80;
            rom[off..off + 4].copy_from_slice(&(ROM_BUS_BASE + rel_target as u32).to_le_bytes());
            rom[sub1_base + rel_target..sub1_base + rel_target + rle.len()].copy_from_slice(&rle);
        }

        let map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: true }, None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "multicart verify errors: {:?}", vr.errors);
        assert_eq!(vr.accounted_bytes, rom.len() as u64);

        // Both sub-ROM headers tagged as rom.multicart.subrom at exact shifted offsets
        assert!(map.entries.iter().any(|e| {
            e.format_id.as_deref() == Some(FORMAT_ID_MULTICART_SUBROM)
                && e.offset == Some(sub0_base as u64)
        }));
        assert!(map.entries.iter().any(|e| {
            e.format_id.as_deref() == Some(FORMAT_ID_MULTICART_SUBROM)
                && e.offset == Some(sub1_base as u64)
        }));

        // Inner sub-ROM assets shifted cleanly by +sub0_base / +sub1_base
        assert!(map.entries.iter().any(|e| {
            e.format_id.as_deref() == Some("compress.bios-lz77")
                && e.offset == Some((sub0_base + 0x400) as u64)
        }));
        assert!(map.entries.iter().any(|e| {
            e.format_id.as_deref() == Some("archive.pack")
                && e.offset == Some((sub1_base + 0x300) as u64)
        }));
        assert!(map.entries.iter().any(|e| {
            e.format_id.as_deref() == Some("compress.bios-rle")
                && e.offset == Some((sub1_base + 0x600) as u64)
        }));

        // Shifted free_space from sub-ROM #0 trailing padding
        assert!(map
            .free_space
            .iter()
            .any(|r| r.offset == (sub0_base + 0xE000) as u64 && r.size == 0x2000));
    }

    #[test]
    fn pointer_table_bios_scanner_detects_lz77_rle_huffman_and_verifies() {
        use gba_compress::{encode_huffman_4bit, encode_huffman_8bit, encode_rle};

        // Use a >256 KiB ROM so the small-ROM linear pass is NOT active
        let mut rom = vec![0u8; 300 * 1024];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"PTRTBLBIOS  ");
        rom[0xAC..0xB0].copy_from_slice(b"BPTE");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        let raw_a = vec![0x41u8; 256];
        let raw_b = vec![0x77u8; 256];
        let raw_c: Vec<u8> = (0..256).map(|i| (i % 4) as u8).collect();
        let raw_d: Vec<u8> = (0..256).map(|i| ((i / 8) % 16) as u8).collect();

        let s_lz = encode_lz77(&raw_a).expect("lz77");
        let s_rle = encode_rle(&raw_b).expect("rle");
        let s_h4 = encode_huffman_4bit(&raw_c).expect("huff4");
        let s_h8 = encode_huffman_8bit(&raw_d).expect("huff8");

        let targets = [0x1000usize, 0x1400, 0x1800, 0x1C00];
        rom[targets[0]..targets[0] + s_lz.len()].copy_from_slice(&s_lz);
        rom[targets[1]..targets[1] + s_rle.len()].copy_from_slice(&s_rle);
        rom[targets[2]..targets[2] + s_h4.len()].copy_from_slice(&s_h4);
        rom[targets[3]..targets[3] + s_h8.len()].copy_from_slice(&s_h8);

        // Contiguous 4-pointer table at 0x400 (100% valid BIOS streams)
        for (i, &t) in targets.iter().enumerate() {
            let off = 0x400 + i * 4;
            rom[off..off + 4].copy_from_slice(&(ROM_BUS_BASE + t as u32).to_le_bytes());
        }

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "ptr table verify errors: {:?}", vr.errors);

        let expect = [
            (targets[0], s_lz.len(), "compress.bios-lz77"),
            (targets[1], s_rle.len(), "compress.bios-rle"),
            (targets[2], s_h4.len(), "compress.bios-huffman"),
            (targets[3], s_h8.len(), "compress.bios-huffman"),
        ];
        for (off, sz, fmt) in expect {
            let found = map
                .entries
                .iter()
                .find(|e| e.offset == Some(off as u64))
                .expect("expected pointer-table BIOS entry");
            assert_eq!(found.format_id.as_deref(), Some(fmt));
            assert_eq!(found.size, sz as u64);
        }
    }

    /// Build a synthetic 4bpp tile grid of `cols x rows` tiles where each column `cx`
    /// carries a distinct vertical stripe pattern across rows so vertical seams at `width = cols`
    /// match 100% while wrong wraps mismatch.
    fn make_striped_4bpp_grid(cols: usize, rows: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(cols * rows * 32);
        for ry in 0..rows {
            for cx in 0..cols {
                let col_idx = ((cx % 15) + 1) as u8;
                let alt_idx = (((cx + ry) % 15) + 1) as u8;
                for py in 0..8 {
                    // Top and bottom rows carry the column signature so vertical seams lock onto `cols`.
                    let pix = if py == 0 || py == 7 { col_idx } else { alt_idx };
                    let byte = pix | (pix << 4);
                    for _ in 0..4 {
                        out.push(byte);
                    }
                }
            }
        }
        out
    }

    /// Build a synthetic 8bpp tile grid of `cols x rows` tiles using color indices >= 16.
    fn make_striped_8bpp_grid(cols: usize, rows: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(cols * rows * 64);
        for ry in 0..rows {
            for cx in 0..cols {
                let col_idx = (32 + (cx * 7) % 200) as u8;
                let mid_idx = (48 + ((cx * 7 + ry * 3) % 190)) as u8;
                for py in 0..8 {
                    let pix = if py == 0 || py == 7 { col_idx } else { mid_idx };
                    for _ in 0..8 {
                        out.push(pix);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn enrich_infers_tile_width_and_links_coref_and_proximity_palettes() {
        let mut rom = vec![0u8; 0x10000];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"ENRICHTEST  ");
        rom[0xAC..0xB0].copy_from_slice(b"ENRE");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        // 1. 16-color BGR555 palette at 0x0400 (32 bytes)
        for i in 0..16 {
            let c = rgb8_to_bgr555((i * 16) as u8, ((15 - i) * 16) as u8, (i * 8) as u8);
            rom[0x0400 + i * 2..0x0400 + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }

        // 2. 256-color BGR555 palette at 0x0800 (512 bytes)
        for i in 0..256 {
            let c = rgb8_to_bgr555((i % 32 * 8) as u8, ((i / 8) * 8) as u8, ((255 - i) % 32 * 8) as u8);
            rom[0x0800 + i * 2..0x0800 + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }

        // 3. Compressed 4x4 4bpp tiles at 0x2000 (LZ77)
        let tiles_4x4 = make_striped_4bpp_grid(4, 4);
        let lz_4x4 = encode_lz77(&tiles_4x4).expect("encode 4x4");
        rom[0x2000..0x2000 + lz_4x4.len()].copy_from_slice(&lz_4x4);

        // 4. Compressed 8x4 8bpp tiles at 0x4000 (LZ77) using color indices >= 16
        let tiles_8x4 = make_striped_8bpp_grid(8, 4);
        let lz_8x4 = encode_lz77(&tiles_8x4).expect("encode 8x4");
        rom[0x4000..0x4000 + lz_8x4.len()].copy_from_slice(&lz_8x4);

        // 5. Compressed ASCII text at 0x6000 (must NOT be classified as tiles)
        let text_blob = b"The quick brown fox jumps over the lazy dog! 0123456789 ABCDEFGH".repeat(4);
        let lz_text = encode_lz77(&text_blob).expect("encode text");
        rom[0x6000..0x6000 + lz_text.len()].copy_from_slice(&lz_text);

        // 6. Compressed 32x32 GBA tilemap at 0x7000 (sequential tile indices, must NOT be classified as tiles)
        let mut tilemap = Vec::with_capacity(2048);
        for i in 0u16..1024 {
            tilemap.extend_from_slice(&(i & 0x03FF).to_le_bytes());
        }
        let lz_tm = encode_lz77(&tilemap).expect("encode tilemap");
        rom[0x7000..0x7000 + lz_tm.len()].copy_from_slice(&lz_tm);

        // 7. Compressed 256-color BGR555 palette at 0x9000 (compresses < 512B) + co-referenced 30x20 GBA screen tiles at 0x9200
        let mut raw_pal = Vec::with_capacity(512);
        for i in 0..256 {
            let c = rgb8_to_bgr555((((i % 64) * 4) & 0xFF) as u8, ((63 - (i % 64)) * 4) as u8, 0x80);
            raw_pal.extend_from_slice(&c.to_le_bytes());
        }
        let lz_pal = encode_lz77(&raw_pal).expect("encode pal");
        assert!(lz_pal.len() < 512, "compressed pal should shrink");
        rom[0x9000..0x9000 + lz_pal.len()].copy_from_slice(&lz_pal);

        let screen_30x20 = make_striped_4bpp_grid(30, 20);
        let lz_screen = encode_lz77(&screen_30x20).expect("encode screen");
        rom[0x9200..0x9200 + lz_screen.len()].copy_from_slice(&lz_screen);

        // Co-reference pointer table at 0x100:
        // (0x0400 pal16, 0x2000 4x4 tiles), (0x0800 pal256, 0x4000 8x4 tiles),
        // (0x9000 compressed pal16, 0x9200 30x20 screen)
        let ptrs: [(usize, u32); 8] = [
            (0x100, ROM_BUS_BASE + 0x0400),
            (0x104, ROM_BUS_BASE + 0x2000),
            (0x140, ROM_BUS_BASE + 0x0800),
            (0x144, ROM_BUS_BASE + 0x4000),
            (0x180, ROM_BUS_BASE + 0x6000),
            (0x184, ROM_BUS_BASE + 0x7000),
            (0x1C0, ROM_BUS_BASE + 0x9000),
            (0x1C4, ROM_BUS_BASE + 0x9200),
        ];
        for (at, val) in ptrs {
            rom[at..at + 4].copy_from_slice(&val.to_le_bytes());
        }

        let mut map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: true }, None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "enriched map verify errors: {:?}", vr.errors);

        // 4x4 4bpp tiles enriched with width=4, bpp=4, palette_index=0, relations.palette -> pal16_00000400
        let e_4x4 = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x2000))
            .expect("4x4 entry");
        let m_4x4 = e_4x4.mapping.as_ref().expect("4x4 mapping");
        assert_eq!(m_4x4.kind, MappingKind::Compressed);
        assert_eq!(m_4x4.inner_format.as_deref(), Some("gfx.gba-tiles-4bpp"));
        assert_eq!(param_u64(m_4x4, "bpp"), Some(4));
        assert_eq!(param_u64(m_4x4, "width"), Some(4));
        assert_eq!(param_u64(m_4x4, "tiles_per_row"), Some(4));
        assert_eq!(param_u64(m_4x4, "palette_index"), Some(0));
        assert_eq!(resolve_palette_id(m_4x4), Some("pal16_00000400"));

        // 8x4 8bpp tiles enriched with width=8, bpp=8, relations.palette -> pal256_00000800
        let e_8x4 = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x4000))
            .expect("8x4 entry");
        let m_8x4 = e_8x4.mapping.as_ref().expect("8x4 mapping");
        assert_eq!(m_8x4.inner_format.as_deref(), Some("gfx.gba-tiles-8bpp"));
        assert_eq!(param_u64(m_8x4, "bpp"), Some(8));
        assert_eq!(param_u64(m_8x4, "width"), Some(8));
        assert_eq!(resolve_palette_id(m_8x4), Some("pal256_00000800"));

        // Compressed ASCII text and GBA tilemap are NOT misclassified as tiles
        let e_text = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x6000))
            .expect("text entry");
        assert!(e_text.mapping.is_none(), "text should not be enriched as tiles");

        let e_tm = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x7000))
            .expect("tilemap entry");
        assert!(e_tm.mapping.is_none(), "tilemap should not be enriched as tiles");

        // Compressed palette classified as gfx.gba-palette and linked to 30x20 screen
        let e_cpal = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x9000))
            .expect("compressed pal entry");
        assert_eq!(
            e_cpal.mapping.as_ref().and_then(|m| m.inner_format.as_deref()),
            Some("gfx.gba-palette")
        );
        let e_screen = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x9200))
            .expect("30x20 screen entry");
        let m_screen = e_screen.mapping.as_ref().expect("screen mapping");
        assert_eq!(param_u64(m_screen, "width"), Some(30));
        assert_eq!(resolve_palette_id(m_screen), Some(e_cpal.id.as_str()));

        // Idempotence: running enrich_asset_map a second time makes 0 changes
        let snapshot = map.clone();
        let rep2 = enrich_asset_map(&rom, &mut map);
        assert_eq!(rep2.palette_relations_added, 0);
        assert_eq!(rep2.widths_added, 0);
        assert_eq!(rep2.compressed_palettes_classified, 0);
        assert_eq!(map, snapshot);
    }

    #[test]
    fn enrich_is_non_destructive_and_respects_curated_fields_and_barriers() {
        let mut rom = make_synthetic_rom();
        rom.resize(0x8000, 0x00);

        // Place a 4x4 raw 4bpp tileset at 0x5000, separated from palette at 0x0200 by a >= 4 KiB padding barrier at 0x2000..0x4000
        let tiles = make_striped_4bpp_grid(4, 4);
        rom[0x5000..0x5000 + tiles.len()].copy_from_slice(&tiles);
        rom[0x2000..0x4000].fill(0xFF);

        let mut map = generate_asset_map(&rom, &GenerateOptions::default(), None);

        // Inject curated padding barrier + curated raw-image with explicit width=7 and explicit palette_index=3
        // plus a second raw-image behind the padding barrier without a palette.
        let mut curated_params = serde_json::Map::new();
        curated_params.insert("bpp".to_string(), serde_json::json!(4));
        curated_params.insert("width".to_string(), serde_json::json!(7));
        curated_params.insert("palette_index".to_string(), serde_json::json!(3));
        let mut curated_rels = BTreeMap::new();
        curated_rels.insert(
            "palette".to_string(),
            StringOrVec::One("pal16_00000200".to_string()),
        );

        map.entries.push(AssetEntry {
            id: "barrier_pad".to_string(),
            path: None,
            offset: Some(0x2000),
            lba: None,
            size: 0x2000,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&rom[0x2000..0x4000])),
            status: AssetStatus::Opaque,
            format_id: None,
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::Opaque,
                schema_ref: None,
                params: None,
                paired_with: None,
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: Some(OpaqueClass::Padding),
                evidence: Some("barrier test".to_string()),
            }),
            verified: Some(true),
        });
        map.entries.push(AssetEntry {
            id: "curated_tiles".to_string(),
            path: None,
            offset: Some(0x0700),
            lba: None,
            size: 32,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&rom[0x0700..0x0720])),
            status: AssetStatus::Mapped,
            format_id: None,
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::RawImage,
                schema_ref: None,
                params: Some(curated_params),
                paired_with: None,
                relations: curated_rels,
                inner_format: Some("gfx.gba-tiles-4bpp".to_string()),
                opaque_class: None,
                evidence: Some("curated".to_string()),
            }),
            verified: Some(true),
        });
        map.entries.push(AssetEntry {
            id: "isolated_tiles".to_string(),
            path: None,
            offset: Some(0x5000),
            lba: None,
            size: tiles.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&rom[0x5000..0x5000 + tiles.len()])),
            status: AssetStatus::Mapped,
            format_id: None,
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: Some(AssetMapping {
                kind: MappingKind::RawImage,
                schema_ref: None,
                params: None,
                paired_with: None,
                relations: BTreeMap::new(),
                inner_format: None,
                opaque_class: None,
                evidence: Some("isolated".to_string()),
            }),
            verified: None,
        });

        let merged = generate_asset_map(&rom, &GenerateOptions::default(), Some(&map));
        let vr = verify_asset_map(&rom, &merged);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        // Curated fields preserved untouched
        let cur = merged
            .entries
            .iter()
            .find(|e| e.id == "curated_tiles")
            .expect("curated_tiles");
        let cm = cur.mapping.as_ref().expect("curated mapping");
        assert_eq!(param_u64(cm, "width"), Some(7));
        assert_eq!(param_u64(cm, "palette_index"), Some(3));
        assert_eq!(resolve_palette_id(cm), Some("pal16_00000200"));

        // Isolated tiles gained width=4, but did NOT cross the >= 4 KiB padding barrier for palette
        let iso = merged
            .entries
            .iter()
            .find(|e| e.id == "isolated_tiles")
            .expect("isolated_tiles");
        let im = iso.mapping.as_ref().expect("isolated mapping");
        assert_eq!(param_u64(im, "width"), Some(4));
        assert!(resolve_palette_id(im).is_none());
    }

    #[test]
    fn m4a_wavedata_emits_exact_pcm_and_dpcm_spans_without_claiming_eof() {
        let mut rom = vec![0u8; 0x8000];
        // Valid M4A marker ("Smsh")
        rom[0x1000..0x1004].copy_from_slice(b"Smsh");

        // PCM WaveData (type=0, 64 bytes -> total 16 + 64 = 80 bytes) at 0x2400
        let pcm_off = 0x2400usize;
        rom[pcm_off..pcm_off + 2].copy_from_slice(&0u16.to_le_bytes());
        rom[pcm_off + 2..pcm_off + 4].copy_from_slice(&0u16.to_le_bytes());
        rom[pcm_off + 4..pcm_off + 8].copy_from_slice(&(13379u32 * 1024).to_le_bytes());
        rom[pcm_off + 8..pcm_off + 12].copy_from_slice(&0u32.to_le_bytes());
        rom[pcm_off + 12..pcm_off + 16].copy_from_slice(&64u32.to_le_bytes());

        // DPCM WaveData (type=1, 64 samples -> 1 block = 33 bytes -> total 16 + 33 = 49 bytes) at 0x2500
        let dpcm_off = 0x2500usize;
        rom[dpcm_off..dpcm_off + 2].copy_from_slice(&1u16.to_le_bytes());
        rom[dpcm_off + 2..dpcm_off + 4].copy_from_slice(&0u16.to_le_bytes());
        rom[dpcm_off + 4..dpcm_off + 8].copy_from_slice(&(13379u32 * 1024).to_le_bytes());
        rom[dpcm_off + 8..dpcm_off + 12].copy_from_slice(&0u32.to_le_bytes());
        rom[dpcm_off + 12..dpcm_off + 16].copy_from_slice(&64u32.to_le_bytes());

        // Voicegroup at 0x2200 referencing both PCM and DPCM samples
        let vg_off = 0x2200usize;
        rom[vg_off] = 0x00; // DirectSound
        rom[vg_off + 1] = 60;
        rom[vg_off + 4..vg_off + 8]
            .copy_from_slice(&(ROM_BUS_BASE + pcm_off as u32).to_le_bytes());
        rom[vg_off + 8..vg_off + 12].copy_from_slice(&[0xFF, 0x00, 0xFF, 0x00]);
        rom[vg_off + 12] = 0x00; // DirectSound (DPCM WaveData)
        rom[vg_off + 13] = 60;
        rom[vg_off + 16..vg_off + 20]
            .copy_from_slice(&(ROM_BUS_BASE + dpcm_off as u32).to_le_bytes());
        rom[vg_off + 20..vg_off + 24].copy_from_slice(&[0xFF, 0x00, 0xFF, 0x00]);

        // Track at 0x2300 (Fine = 0xB1)
        let track_off = 0x2300usize;
        rom[track_off] = 0xB1;

        // Song header at 0x2100 (1 track, voicegroup at 0x2200)
        let hdr_off = 0x2100usize;
        rom[hdr_off] = 1;
        rom[hdr_off + 4..hdr_off + 8]
            .copy_from_slice(&(ROM_BUS_BASE + vg_off as u32).to_le_bytes());
        rom[hdr_off + 8..hdr_off + 12]
            .copy_from_slice(&(ROM_BUS_BASE + track_off as u32).to_le_bytes());

        // Song table at 0x2000 (8 entries so structural scanner detects it even without Thumb stub)
        let tbl_off = 0x2000usize;
        for i in 0..8usize {
            let e = tbl_off + i * 8;
            rom[e..e + 4].copy_from_slice(&(ROM_BUS_BASE + hdr_off as u32).to_le_bytes());
        }

        // Trailing 0xFF padding at 0x4000..0x8000 (would have caused old EOF-sized WaveData to be dropped)
        rom[0x4000..].fill(0xFF);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let pcm_entry = map
            .entries
            .iter()
            .find(|e| e.offset == Some(pcm_off as u64) && e.format_id.as_deref() == Some("audio.m4a-wavedata"))
            .expect("PCM audio.m4a-wavedata entry should be emitted");
        assert_eq!(pcm_entry.size, 16 + 64);

        let dpcm_entry = map
            .entries
            .iter()
            .find(|e| e.offset == Some(dpcm_off as u64) && e.format_id.as_deref() == Some("audio.m4a-wavedata"))
            .expect("DPCM audio.m4a-wavedata entry should be emitted");
        assert_eq!(dpcm_entry.size, 16 + 33);
    }

    #[test]
    fn detect_subrom_base_bus_addr_distinguishes_relative_and_absolute() {
        let sub_offset = 0x0040_0000usize;
        let mut rel_sub = vec![0u8; 0x8000];
        let mut abs_sub = vec![0u8; 0x8000];
        for i in 0..32usize {
            let off = 0x200 + i * 4;
            let rel_ptr = ROM_BUS_BASE + 0x1000 + (i as u32) * 16;
            let abs_ptr = ROM_BUS_BASE + sub_offset as u32 + 0x1000 + (i as u32) * 16;
            rel_sub[off..off + 4].copy_from_slice(&rel_ptr.to_le_bytes());
            abs_sub[off..off + 4].copy_from_slice(&abs_ptr.to_le_bytes());
        }

        assert_eq!(detect_subrom_base_bus_addr(&rel_sub, sub_offset), ROM_BUS_BASE);
        assert_eq!(
            detect_subrom_base_bus_addr(&abs_sub, sub_offset),
            ROM_BUS_BASE + sub_offset as u32
        );
    }

    #[test]
    fn detect_subrom_base_bus_addr_handles_small_sub_offset_sparse_abs_pointers() {
        let sub_offset = 0x0003_0000usize;
        let mut abs_sub = vec![0u8; 0x80000];
        // Only 8 absolute pointers in [0x080300C0..0x08060000] and 0 relative pointers
        for i in 0..8usize {
            let off = 0x200 + i * 4;
            let abs_ptr = ROM_BUS_BASE + sub_offset as u32 + 0x1000 + (i as u32) * 16;
            abs_sub[off..off + 4].copy_from_slice(&abs_ptr.to_le_bytes());
        }
        assert_eq!(
            detect_subrom_base_bus_addr(&abs_sub, sub_offset),
            ROM_BUS_BASE + sub_offset as u32
        );
    }

    #[test]
    fn multicart_patched_checksum_subrom_and_interior_padding_verify() {
        let mut rom = vec![0x5Au8; 0x40000];
        // Valid outer header at 0x0
        rom[0x00..0x04].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0x04..0xA0].copy_from_slice(&gba_rom::AGB_NINTENDO_LOGO);
        rom[0xA0..0xAC].copy_from_slice(b"MULTICART\0\0\0");
        rom[0xAC..0xB0].copy_from_slice(b"TST1");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = gba_rom::FIXED_VALUE;
        rom[0xBD] = gba_rom::compute_header_complement(&rom[0xA0..0xBD]);

        // Sub-ROM at 0x10000 with patched/stale checksum byte (+0xBD) but exact logo + 0x96 + ARM branch
        let sub = 0x10000usize;
        rom[sub..sub + 4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[sub + 0x04..sub + 0xA0].copy_from_slice(&gba_rom::AGB_NINTENDO_LOGO);
        rom[sub + 0xA0..sub + 0xAC].copy_from_slice(b"PATCHEDSUB\0\0");
        rom[sub + 0xAC..sub + 0xB0].copy_from_slice(b"SUB1");
        rom[sub + 0xB0..sub + 0xB2].copy_from_slice(b"01");
        rom[sub + 0xB2] = gba_rom::FIXED_VALUE;
        rom[sub + 0xBD] = gba_rom::compute_header_complement(&rom[sub + 0xA0..sub + 0xBD]).wrapping_add(1);

        // Interior 0xFF padding run (72 KiB) followed by a non-FF trailer before ROM end
        rom[0x20000..0x32000].fill(0xFF);
        rom[0x32000..0x40000].fill(0xA5);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(sub as u64)
                    && e.format_id.as_deref() == Some(FORMAT_ID_MULTICART_SUBROM)
            }),
            "expected patched-checksum sub-ROM at 0x10000 to be detected"
        );
        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(0x20000)
                    && e.size == 0x12000
                    && e.status == AssetStatus::Opaque
                    && e.mapping.as_ref().and_then(|m| m.opaque_class) == Some(OpaqueClass::Padding)
            }),
            "expected 72 KiB interior 0xFF padding run to be detected"
        );
    }

    #[test]
    fn linear_bios_lz77_recovers_unreferenced_stream_on_large_rom() {
        // Larger than 256 KiB so the small-ROM linear fallback does not apply
        let mut rom = vec![0u8; 300 * 1024];
        let mut payload = Vec::with_capacity(1024);
        for blk in 0..16u8 {
            payload.extend_from_slice(&[blk, blk.wrapping_add(1), blk.wrapping_add(2), blk.wrapping_add(3)]);
            payload.extend_from_slice(&[blk.wrapping_mul(7); 60]);
        }
        let compressed = gba_compress::encode_lz77_vram(&payload).expect("encode_lz77_vram");
        let target_off = 0x20000usize;
        rom[target_off..target_off + compressed.len()].copy_from_slice(&compressed);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let lz_entry = map
            .entries
            .iter()
            .find(|e| e.offset == Some(target_off as u64) && e.format_id.as_deref() == Some("compress.bios-lz77"))
            .expect("unreferenced BIOS LZ77 stream should be recovered");
        assert_eq!(lz_entry.size as usize, compressed.len());
    }

    #[test]
    fn linear_bios_huffman_and_rle_recover_unreferenced_streams_on_large_rom() {
        let mut rom = vec![0u8; 300 * 1024];

        // 1. Unreferenced 4-bit Huffman stream
        let mut huff_payload = Vec::with_capacity(1024);
        for blk in 0..64u8 {
            huff_payload.extend_from_slice(&[0x11, 0x11, 0x11, 0x22, 0x11, 0x11, 0x33, blk & 0x0F]);
            huff_payload.extend_from_slice(&[0x00; 8]);
        }
        let huff_enc = gba_compress::encode_huffman_4bit(&huff_payload).expect("encode_huffman_4bit");
        let huff_off = 0x20000usize;
        rom[huff_off..huff_off + huff_enc.len()].copy_from_slice(&huff_enc);

        // 2. Unreferenced BIOS RLE stream (>= 4 runs, >= 10% savings)
        let mut rle_payload = Vec::with_capacity(512);
        for blk in 0..8u8 {
            rle_payload.extend_from_slice(&[blk.wrapping_add(1); 60]);
            rle_payload.extend_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        }
        let rle_enc = gba_compress::encode_rle(&rle_payload).expect("encode_rle");
        let rle_off = 0x30000usize;
        rom[rle_off..rle_off + rle_enc.len()].copy_from_slice(&rle_enc);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let huff_entry = map
            .entries
            .iter()
            .find(|e| e.offset == Some(huff_off as u64) && e.format_id.as_deref() == Some("compress.bios-huffman"))
            .expect("unreferenced BIOS Huffman stream should be recovered");
        assert_eq!(huff_entry.size as usize, huff_enc.len());

        let rle_entry = map
            .entries
            .iter()
            .find(|e| e.offset == Some(rle_off as u64) && e.format_id.as_deref() == Some("compress.bios-rle"))
            .expect("unreferenced BIOS RLE stream should be recovered");
        assert_eq!(rle_entry.size as usize, rle_enc.len());
    }

    #[test]
    fn linear_bios_huffman_rle_and_wave6_scanners_have_zero_fp_on_8mib_random_data() {
        // Deterministic xorshift64* 8 MiB pseudo-random buffer
        let len = 8 * 1024 * 1024usize;
        let mut noise = vec![0u8; len];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for chunk in noise.as_chunks_mut::<8>().0 {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let v = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
            *chunk = v.to_le_bytes();
        }

        let mut candidates = Vec::new();
        let mut emitted = HashSet::new();
        collect_linear_bios_huffman_candidates(&noise, &mut candidates, &mut emitted);
        assert!(
            candidates.is_empty(),
            "linear BIOS Huffman false positives on 8 MiB random data: {}",
            candidates.len()
        );

        collect_linear_bios_rle_candidates(&noise, &mut candidates, &mut emitted);
        assert!(
            candidates.is_empty(),
            "linear BIOS RLE false positives on 8 MiB random data: {}",
            candidates.len()
        );

        assert!(gba_rom::formats::ez00::scan_ez00(&noise).is_empty());
        assert!(gba_rom::formats::nsp8::scan_nsp8(&noise).is_empty());
        assert!(gba_rom::formats::webfoot_lz::scan_webfoot_lz(&noise).is_empty());
        assert!(gba_rom::formats::gif_embed::scan_gif(&noise).is_empty());
    }

    fn generate_msvcrt_lcg_bytes(len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut state: u32 = 1;
        for _ in 0..len {
            state = state.wrapping_mul(214_013).wrapping_add(2_531_011);
            out.push(((state >> 16) & 0xFF) as u8);
        }
        out
    }

    fn make_noisy_pad_page(dominant: u8, noise_bytes: usize, opposite_bytes: usize) -> Vec<u8> {
        let mut page = vec![dominant; ALT_NOISY_PAD_PAGE_SIZE];
        let opposite = if dominant == 0xFF { 0x00 } else { 0xFF };
        for slot in page.iter_mut().take(opposite_bytes) {
            *slot = opposite;
        }
        for (idx, slot) in page
            .iter_mut()
            .skip(opposite_bytes)
            .take(noise_bytes)
            .enumerate()
        {
            *slot = 0x55 ^ ((idx as u8).wrapping_mul(3) & 0x7E);
        }
        page
    }

    #[test]
    fn prng_padding_detects_tail_and_mid_rom_runs_and_rejects_short_or_corrupted() {
        // Tail PRNG padding (80 KiB) at 0x10000..0x24000
        let mut rom = vec![0xA5u8; 0x24000];
        let prng_tail = generate_msvcrt_lcg_bytes(80 * 1024);
        assert_eq!(&prng_tail[..16], &PRNG_PADDING_PREFIX);
        rom[0x10000..0x24000].copy_from_slice(&prng_tail);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let tail_entry = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x10000))
            .expect("PRNG tail padding entry should exist");
        assert_eq!(tail_entry.size, 80 * 1024);
        assert_eq!(tail_entry.status, AssetStatus::Opaque);
        assert_eq!(
            tail_entry.mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );
        assert!(
            map.free_space
                .iter()
                .any(|f| f.offset == 0x10000 && f.size == 80 * 1024),
            "trailing PRNG padding should populate free_space"
        );

        // Mid-ROM unaligned PRNG padding (64 KiB at 0x12345)
        let mut mid_rom = vec![0xA5u8; 0x30000];
        let prng_mid = generate_msvcrt_lcg_bytes(64 * 1024);
        mid_rom[0x12345..0x12345 + 64 * 1024].copy_from_slice(&prng_mid);
        let mid_map = generate_asset_map(&mid_rom, &GenerateOptions::default(), None);
        assert!(verify_asset_map(&mid_rom, &mid_map).valid);
        let mid_entry = mid_map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x12345))
            .expect("mid-ROM PRNG padding entry should exist");
        assert_eq!(mid_entry.size, 64 * 1024);
        assert_eq!(mid_entry.status, AssetStatus::Opaque);
        assert_eq!(
            mid_entry.mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );

        // Negative: short (32 KiB < 64 KiB) or corrupted at 32 KiB must NOT emit PRNG padding
        let mut neg_rom = vec![0xA5u8; 0x30000];
        let mut corrupted = generate_msvcrt_lcg_bytes(80 * 1024);
        corrupted[32 * 1024] ^= 0x01;
        neg_rom[0x10000..0x24000].copy_from_slice(&corrupted);
        let neg_map = generate_asset_map(&neg_rom, &GenerateOptions::default(), None);
        assert!(
            !neg_map.entries.iter().any(|e| e.id.starts_with("prng_padding_")),
            "corrupted <64 KiB PRNG prefix must not emit prng_padding"
        );
    }

    fn fill_classic_nes_quadratic_padding(rom: &mut [u8], start_byte: usize, end_byte: usize) {
        let n_hw = rom.len() / 2;
        let mut acc: u64 = 0;
        for hw_idx in (start_byte / 2)..(end_byte / 2) {
            let k = (n_hw - hw_idx + 1) as u64;
            let nxt = acc + k;
            acc = if nxt >= 0x1_0000_0000 { k } else { nxt };
            let bytes = ((acc & 0xFFFF) as u16).to_le_bytes();
            rom[hw_idx * 2] = bytes[0];
            rom[hw_idx * 2 + 1] = bytes[1];
        }
    }

    #[test]
    fn classic_nes_padding_detects_tail_mid_and_u32_reset_and_rejects_short_or_corrupted() {
        // 1 MiB synthetic ROM with Classic NES quadratic padding in tail (0x020000..0x100000),
        // which spans multiple genuine u32-accumulator overflow resets.
        let mut rom = vec![0xA5u8; 0x100000];
        fill_classic_nes_quadratic_padding(&mut rom, 0x020000, 0x100000);

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let tail_entry = map
            .entries
            .iter()
            .find(|e| e.id == "classic_nes_padding_00020000")
            .expect("Classic NES tail padding entry should exist");
        assert_eq!(tail_entry.offset, Some(0x020000));
        assert_eq!(tail_entry.size, 0x0E0000);
        assert_eq!(tail_entry.status, AssetStatus::Opaque);
        assert_eq!(
            tail_entry.mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );
        assert!(
            map.free_space
                .iter()
                .any(|f| f.offset == 0x020000 && f.size == 0x0E0000),
            "trailing Classic NES padding should populate free_space"
        );

        // Mid-ROM Classic NES padding (8 KiB at 0x010000..0x012000, preceded by 0x0000)
        let mut mid_rom = vec![0x5Au8; 0x040000];
        mid_rom[0x00FFFE] = 0x00;
        mid_rom[0x00FFFF] = 0x00;
        fill_classic_nes_quadratic_padding(&mut mid_rom, 0x010000, 0x012000);
        let mid_map = generate_asset_map(&mid_rom, &GenerateOptions::default(), None);
        assert!(verify_asset_map(&mid_rom, &mid_map).valid);
        let mid_entry = mid_map
            .entries
            .iter()
            .find(|e| e.id == "classic_nes_padding_00010000")
            .expect("mid-ROM Classic NES padding entry should exist at exact start");
        assert_eq!(mid_entry.offset, Some(0x010000));
        assert_eq!(mid_entry.size, 0x2000);
        assert_eq!(
            mid_entry.mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );

        // Negative: short (< 4 KiB) or corrupted at 2 KiB must NOT emit classic_nes_padding
        let mut neg_rom = vec![0x5Au8; 0x040000];
        fill_classic_nes_quadratic_padding(&mut neg_rom, 0x010000, 0x011800);
        neg_rom[0x010800] ^= 0x01; // split 6 KiB into two <4 KiB fragments
        let neg_map = generate_asset_map(&neg_rom, &GenerateOptions::default(), None);
        assert!(
            !neg_map
                .entries
                .iter()
                .any(|e| e.id.starts_with("classic_nes_padding_")),
            "corrupted <4 KiB Classic NES fragments must not emit classic_nes_padding"
        );
    }

    #[test]
    fn periodic_padding_detects_tail_and_multicart_interbank_and_rejects_short_or_uniform() {
        let pattern = b"* Engine by www.MagicPockets.com";
        assert_eq!(pattern.len(), 32);

        // 1. Standalone trailing periodic padding (80 KiB at 0x10000..0x24000)
        let mut rom = vec![0x5Au8; 0x24000];
        for (i, b) in rom[0x10000..0x24000].iter_mut().enumerate() {
            *b = pattern[i % pattern.len()];
        }
        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "periodic padding verify errors: {:?}", vr.errors);
        let tail = map
            .entries
            .iter()
            .find(|e| e.offset == Some(0x10000))
            .expect("periodic tail padding entry should exist");
        assert_eq!(tail.size, 80 * 1024);
        assert_eq!(tail.status, AssetStatus::Opaque);
        assert_eq!(
            tail.mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );
        assert!(map
            .free_space
            .iter()
            .any(|f| f.offset == 0x10000 && f.size == 80 * 1024));

        // 2. Negative: < 64 KiB periodic tail must NOT emit periodic_padding
        let mut short_rom = vec![0x5Au8; 0x20000];
        for (i, b) in short_rom[0x18000..0x20000].iter_mut().enumerate() {
            *b = pattern[i % pattern.len()];
        }
        let short_map = generate_asset_map(&short_rom, &GenerateOptions::default(), None);
        assert!(
            !short_map
                .entries
                .iter()
                .any(|e| e.id.starts_with("periodic_padding_")),
            "32 KiB periodic tail must not emit periodic_padding"
        );

        // 3. Negative: uniform 0xFF tail must emit trailing_padding_, not periodic_padding_
        let mut uniform_rom = vec![0x5Au8; 0x24000];
        uniform_rom[0x10000..0x24000].fill(0xFF);
        let uniform_map = generate_asset_map(&uniform_rom, &GenerateOptions::default(), None);
        assert!(
            !uniform_map
                .entries
                .iter()
                .any(|e| e.id.starts_with("periodic_padding_")),
            "uniform 0xFF tail must not emit periodic_padding"
        );
    }

    #[test]
    fn alternating_noisy_padding_detects_runs_and_preserves_code_and_compressed_data() {
        let mut rom = vec![0x5Au8; 0x30000];

        // Place real ARM/Thumb-like code in 0x0100..0x2000 (not 0xFF/0x00 alternating)
        for chunk in rom[0x0100..0x2000].as_chunks_mut::<4>().0 {
            *chunk = 0xE3A0_0001u32.to_le_bytes(); // mov r0, #1
        }

        // Place a valid BIOS LZ77 stream at 0x4000 inside what would otherwise be a noisy region
        let lz_payload: Vec<u8> = (0..4096usize)
            .map(|i| ((i / 16) ^ (i % 7)) as u8)
            .collect();
        let lz_enc = gba_compress::encode_lz77(&lz_payload).expect("encode_lz77");
        rom[0x4000..0x4000 + lz_enc.len()].copy_from_slice(&lz_enc);

        // Place 6 alternating noisy pages (F0F0F0) at 0x10000..0x16000 (15% noise, 1% opposite)
        for i in 0..6usize {
            let dom = if i % 2 == 0 { 0xFF } else { 0x00 };
            let pg = make_noisy_pad_page(dom, 600, 40);
            let off = 0x10000 + i * ALT_NOISY_PAD_PAGE_SIZE;
            rom[off..off + ALT_NOISY_PAD_PAGE_SIZE].copy_from_slice(&pg);
        }

        // Place a phase-flipped 4-page alternating run (0F0F) immediately after at 0x16000..0x1A000
        // (page at 0x15000 was 0x00, page at 0x16000 is also 0x00 -> starts a new 4-page run)
        for i in 0..4usize {
            let dom = if i % 2 == 0 { 0x00 } else { 0xFF };
            let pg = make_noisy_pad_page(dom, 500, 30);
            let off = 0x16000 + i * ALT_NOISY_PAD_PAGE_SIZE;
            rom[off..off + ALT_NOISY_PAD_PAGE_SIZE].copy_from_slice(&pg);
        }

        // Negative 1: only 3 alternating pages at 0x20000..0x23000 (< 4 pages minimum)
        for i in 0..3usize {
            let dom = if i % 2 == 0 { 0xFF } else { 0x00 };
            let pg = make_noisy_pad_page(dom, 400, 10);
            let off = 0x20000 + i * ALT_NOISY_PAD_PAGE_SIZE;
            rom[off..off + ALT_NOISY_PAD_PAGE_SIZE].copy_from_slice(&pg);
        }

        // Negative 2: 4 non-alternating 0xFF-dominant pages at 0x24000..0x28000
        for i in 0..4usize {
            let pg = make_noisy_pad_page(0xFF, 400, 10);
            let off = 0x24000 + i * ALT_NOISY_PAD_PAGE_SIZE;
            rom[off..off + ALT_NOISY_PAD_PAGE_SIZE].copy_from_slice(&pg);
        }

        // Negative 3: 4 alternating pages with >= 2% opposite bytes (100 >= 82) at 0x28000..0x2C000
        for i in 0..4usize {
            let dom = if i % 2 == 0 { 0xFF } else { 0x00 };
            let pg = make_noisy_pad_page(dom, 200, 100);
            let off = 0x28000 + i * ALT_NOISY_PAD_PAGE_SIZE;
            rom[off..off + ALT_NOISY_PAD_PAGE_SIZE].copy_from_slice(&pg);
        }

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let noisy_entries: Vec<&AssetEntry> = map
            .entries
            .iter()
            .filter(|e| e.id.starts_with("noisy_alt_padding_"))
            .collect();
        assert_eq!(noisy_entries.len(), 2, "expected exactly 2 alternating noisy padding runs");

        assert_eq!(noisy_entries[0].offset, Some(0x10000));
        assert_eq!(noisy_entries[0].size, 6 * ALT_NOISY_PAD_PAGE_SIZE as u64);
        assert_eq!(noisy_entries[0].status, AssetStatus::Opaque);
        assert_eq!(
            noisy_entries[0].mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );

        assert_eq!(noisy_entries[1].offset, Some(0x16000));
        assert_eq!(noisy_entries[1].size, 4 * ALT_NOISY_PAD_PAGE_SIZE as u64);
        assert_eq!(noisy_entries[1].status, AssetStatus::Opaque);
        assert_eq!(
            noisy_entries[1].mapping.as_ref().and_then(|m| m.opaque_class),
            Some(OpaqueClass::Padding)
        );

        // Claimed BIOS LZ77 stream at 0x4000 is preserved
        assert!(
            map.entries
                .iter()
                .any(|e| e.offset == Some(0x4000) && e.format_id.as_deref() == Some("compress.bios-lz77")),
            "claimed BIOS LZ77 stream must be preserved"
        );
    }

    #[test]
    fn enrolls_pointer_tables_and_ascii_sjis_text_pools_and_verifies() {
        let mut rom = vec![0xAAu8; 0x6000];
        let hdr = make_synthetic_rom();
        rom[..0xC0].copy_from_slice(&hdr[..0xC0]);

        // Place an ASCII string pool at 0x1000 referenced by a 10-entry pointer table at 0x0400
        let ascii_strings: &[&[u8]] = &[
            b"NEW GAME",
            b"CONTINUE",
            b"OPTIONS",
            b"SOUND TEST",
            b"HIGH SCORES",
            b"CREDITS",
            b"STAGE SELECT",
            b"TIME ATTACK",
            b"MULTIPLAYER",
            b"PRESS START",
        ];
        let mut cur = 0x1000usize;
        for (i, s) in ascii_strings.iter().enumerate() {
            let ptr = ROM_BUS_BASE + cur as u32;
            rom[0x0400 + i * 4..0x0400 + (i + 1) * 4].copy_from_slice(&ptr.to_le_bytes());
            rom[cur..cur + s.len()].copy_from_slice(s);
            rom[cur + s.len()] = 0;
            let next = cur + s.len() + 1;
            let aligned = (next + 3) & !3;
            rom[next..aligned].fill(0);
            cur = aligned;
        }

        // Place a Shift-JIS string pool at 0x2000 referenced by a 9-entry pointer table at 0x0600
        let sjis_strings: &[&[u8]] = &[
            &[0x82, 0xCD, 0x82, 0xB6, 0x82, 0xDF, 0x82, 0xE9],
            &[0x82, 0xC2, 0x82, 0xC3, 0x82, 0xAB, 0x82, 0xA9, 0x82, 0xE7],
            &[0x83, 0x49, 0x83, 0x76, 0x83, 0x56, 0x83, 0x87, 0x83, 0x93],
            &[0x83, 0x5A, 0x81, 0x5B, 0x83, 0x75],
            &[0x83, 0x8D, 0x81, 0x5B, 0x83, 0x68],
            &[0x83, 0x41, 0x83, 0x43, 0x83, 0x65, 0x83, 0x80],
            &[0x82, 0xBB, 0x82, 0xA4, 0x82, 0xD1],
            &[0x83, 0x58, 0x83, 0x65, 0x81, 0x5B, 0x83, 0x5E, 0x83, 0x58],
            &[0x82, 0xA0, 0x82, 0xA2, 0x82, 0xA4, 0x82, 0xA6, 0x82, 0xA8],
        ];
        let mut scur = 0x2000usize;
        for (i, s) in sjis_strings.iter().enumerate() {
            let ptr = ROM_BUS_BASE + scur as u32;
            rom[0x0600 + i * 4..0x0600 + (i + 1) * 4].copy_from_slice(&ptr.to_le_bytes());
            rom[scur..scur + s.len()].copy_from_slice(s);
            rom[scur + s.len()] = 0;
            let next = scur + s.len() + 1;
            let aligned = (next + 3) & !3;
            rom[next..aligned].fill(0);
            scur = aligned;
        }

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        assert!(
            map.entries
                .iter()
                .any(|e| e.offset == Some(0x0400) && e.format_id.as_deref() == Some(FORMAT_ID_POINTER_TABLE)),
            "expected ASCII pointer table at 0x0400"
        );
        assert!(
            map.entries
                .iter()
                .any(|e| e.offset == Some(0x0600) && e.format_id.as_deref() == Some(FORMAT_ID_POINTER_TABLE)),
            "expected Shift-JIS pointer table at 0x0600"
        );
        assert!(
            map.entries
                .iter()
                .any(|e| e.offset == Some(0x1000) && e.format_id.as_deref() == Some(FORMAT_ID_TEXT_ASCII_TABLE)),
            "expected text.ascii-table at 0x1000"
        );
        assert!(
            map.entries
                .iter()
                .any(|e| e.offset == Some(0x2000) && e.format_id.as_deref() == Some(FORMAT_ID_TEXT_SJIS_TABLE)),
            "expected text.sjis-table at 0x2000"
        );

        // Corrupt a pointer table entry to OOB address -> verify must fail
        let mut bad_rom = rom.clone();
        bad_rom[0x0400..0x0404].copy_from_slice(&0x09FF_FFF0u32.to_le_bytes());
        let mut bad_map = map.clone();
        for e in &mut bad_map.entries {
            if e.offset == Some(0x0400) {
                let slice = &bad_rom[0x0400..0x0400 + e.size as usize];
                e.sha256 = Some(sha256_hex(slice));
            }
        }
        let bad_vr = verify_asset_map(&bad_rom, &bad_map);
        assert!(!bad_vr.valid, "OOB pointer table must fail verify");
    }

    #[test]
    fn schema_mapping_kind_and_schema_ref_roundtrip() {
        let mut rom = make_synthetic_rom();
        // Write 2 x 4-byte records (u16 id, u16 power) at 0x740..0x748
        rom[0x740..0x742].copy_from_slice(&1u16.to_le_bytes());
        rom[0x742..0x744].copy_from_slice(&50u16.to_le_bytes());
        rom[0x744..0x746].copy_from_slice(&2u16.to_le_bytes());
        rom[0x746..0x748].copy_from_slice(&99u16.to_le_bytes());

        let schema_doc = serde_json::json!({
            "schema_version": "formatkit.schema/1",
            "id": "unit.item_table",
            "endian": "little",
            "coverage": "sparse",
            "body": {
                "kind": "record_table",
                "stride": 4,
                "count": { "kind": "fixed", "count": 2 },
                "fields": [
                    { "name": "item_id", "offset": 0, "field_type": { "kind": "u16" } },
                    { "name": "power", "offset": 2, "field_type": { "kind": "u16" } }
                ]
            }
        });

        let map_json = serde_json::json!({
            "schema": ASSET_MAP_SCHEMA,
            "schema_version": ASSET_MAP_SCHEMA_VERSION,
            "kit": ASSET_MAP_KIT,
            "media": {
                "kind": "flat-rom",
                "fingerprint": { "rom_sha256": sha256_hex(&rom) },
                "total_bytes": rom.len() as u64
            },
            "shared": {
                "schemas": {
                    "item_table": schema_doc
                }
            },
            "entries": [
                {
                    "id": "items",
                    "offset": 0x740,
                    "size": 8,
                    "sha256": sha256_hex(&rom[0x740..0x748]),
                    "status": "mapped",
                    "format_id": FORMAT_ID_DATA_SCHEMA,
                    "mapping": {
                        "kind": "schema",
                        "schema_ref": "item_table"
                    }
                }
            ]
        });

        // 1. Deserialize + serialize roundtrip preserves kind="schema" & schema_ref
        let map: AssetMap =
            serde_json::from_value(map_json).expect("deserialize schema_ref asset map");
        let entry = &map.entries[0];
        assert_eq!(entry.mapping.as_ref().map(|m| m.kind), Some(MappingKind::Schema));
        assert_eq!(
            entry.mapping.as_ref().and_then(|m| m.schema_ref.as_deref()),
            Some("item_table")
        );
        let reserialized = serde_json::to_string(&map).expect("serialize");
        let reparsed: AssetMap = serde_json::from_str(&reserialized).expect("reparse");
        assert_eq!(map, reparsed);

        // 2. deny_unknown_fields on AssetMapping rejects bogus keys
        let bad_mapping_json = serde_json::json!({
            "kind": "schema",
            "schema_ref": "item_table",
            "bogus_unknown_key": 123
        });
        assert!(
            serde_json::from_value::<AssetMapping>(bad_mapping_json).is_err(),
            "AssetMapping must reject unknown fields"
        );

        // 3. verify_asset_map passes with shared.schemas resolution
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify_asset_map failed: {:?}", vr.errors);
        assert_eq!(vr.entries_decoded, 1);

        // 4. export_assets_with_map exports structured JSON
        let out_dir = std::env::temp_dir().join(format!(
            "gbakit_schema_ref_unit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&out_dir);
        let exp = export_assets_with_map(&rom, &map, &out_dir, false).expect("export");
        assert_eq!(exp.files_written, 1);
        let exported_text = fs::read_to_string(out_dir.join("items.json")).expect("read json");
        let exported_val: serde_json::Value =
            serde_json::from_str(&exported_text).expect("parse exported json");
        assert_eq!(exported_val["schema_id"], "unit.item_table");
        assert_eq!(exported_val["value"]["rows"][0]["power"], 50);
        assert_eq!(exported_val["value"]["rows"][1]["power"], 99);
        let _ = fs::remove_dir_all(&out_dir);

        // 5. Patch via schema_entry_params + patch_schema_json + replace_extent_in_rom
        let (schema_val, hdr, trl) =
            schema_entry_params(entry, map.shared.as_ref()).expect("resolve schema_ref");
        assert_eq!((hdr, trl), (0, 0));
        let edits = serde_json::json!([
            { "path": "rows[1].power", "value": 250 }
        ]);
        let patched_slice =
            crate::schema_data::patch_schema_json(schema_val, &rom[0x740..0x748], &edits)
                .expect("patch_schema_json");
        let mut patched_rom = rom.clone();
        gba_rom::replace_extent_in_rom(
            &mut patched_rom,
            0x740,
            8,
            &patched_slice,
            gba_rom::ExtentReplaceOptions::default(),
        )
        .expect("replace_extent_in_rom");
        assert_eq!(
            u16::from_le_bytes([patched_rom[0x746], patched_rom[0x747]]),
            250
        );
        let mut patched_map = map.clone();
        patched_map.media.fingerprint.rom_sha256 = Some(sha256_hex(&patched_rom));
        patched_map.entries[0].sha256 = Some(sha256_hex(&patched_rom[0x740..0x748]));
        let patched_vr = verify_asset_map(&patched_rom, &patched_map);
        assert!(
            patched_vr.valid,
            "patched verify_asset_map failed: {:?}",
            patched_vr.errors
        );

        // 6. Missing schema_ref target fails verification cleanly
        let mut broken_map = map.clone();
        broken_map.entries[0]
            .mapping
            .as_mut()
            .unwrap()
            .schema_ref = Some("nonexistent_schema".to_string());
        let broken_vr = verify_asset_map(&rom, &broken_map);
        assert!(!broken_vr.valid);
        assert!(
            broken_vr
                .errors
                .iter()
                .any(|e| e.contains("nonexistent_schema")),
            "expected missing schema_ref error, got {:?}",
            broken_vr.errors
        );
    }

    #[test]
    fn decode_compressed_slice_covers_all_registered_compress_format_ids() {
        let all_compress_ids = [
            "compress.bios-lz77",
            "compress.bios-lz11",
            "compress.bios-rle",
            "compress.bios-huffman",
            "compress.bios-diff",
            "compress.rle-excl",
            "compress.sgga",
            "compress.at4p",
            "compress.griptonite-m3",
            "compress.griptonite-huff",
            "compress.sting-lz16",
            "compress.a2m-lzss",
            "compress.bpe",
            FORMAT_ID_NATSUME_LE,
            FORMAT_ID_EZ00,
            FORMAT_ID_NSP8,
            FORMAT_ID_RNC2,
            FORMAT_ID_WEBFOOT_LZ,
            FORMAT_ID_CAMELOT_LZ,
            FORMAT_ID_PUCRUNCH,
            FORMAT_ID_ALPHADREAM_LZ,
            FORMAT_ID_VISUAL_IMPACT_LZ87,
            FORMAT_ID_GZIP,
            FORMAT_ID_ZLIB,
            FORMAT_ID_RFX_RAR20,
            FORMAT_ID_EUROCOM_EDL,
            FORMAT_ID_TDK_BE24_LZ,
            FORMAT_ID_BANPRESTO_FC_LZ,
            "compress.ns-lz",
            "compress.capcom-rmf-lz",
        ];

        for fmt_id in all_compress_ids {
            let res = decode_compressed_slice(fmt_id, &[]);
            if let Err(err) = res {
                assert!(
                    !err.contains("unsupported compression codec"),
                    "format_id {fmt_id:?} is not wired in decode_compressed_slice: {err}"
                );
            }
        }

        // Verify live round-trip decode for newly wired codecs
        let sample = b"FormatKit GBA compression round-trip payload 0123456789ABCDEF! ".repeat(4);

        let rnc2_bytes = gba_compress::encode_rnc2(&sample).expect("encode_rnc2");
        assert_eq!(
            decode_compressed_slice(FORMAT_ID_RNC2, &rnc2_bytes).expect("decode rnc2"),
            sample
        );

        let ad_bytes = gba_rom::formats::alphadream_lz::encode(&sample).expect("encode alphadream");
        assert_eq!(
            decode_compressed_slice(FORMAT_ID_ALPHADREAM_LZ, &ad_bytes)
                .expect("decode alphadream-lz"),
            sample
        );

        let lz87_bytes = gba_rom::formats::visual_impact::ViLz87Asset::from_uncompressed(&sample)
            .expect("encode lz87")
            .to_bytes()
            .expect("lz87 to_bytes");
        assert_eq!(
            decode_compressed_slice(FORMAT_ID_VISUAL_IMPACT_LZ87, &lz87_bytes)
                .expect("decode visual-impact-lz87"),
            sample
        );

        let gz_bytes = gba_rom::formats::deflate_streams::GzipStream::compress(&sample)
            .expect("encode gzip")
            .to_bytes()
            .expect("gzip to_bytes");
        assert_eq!(
            decode_compressed_slice(FORMAT_ID_GZIP, &gz_bytes).expect("decode gzip"),
            sample
        );

        let zl_bytes = gba_rom::formats::deflate_streams::ZlibStream::compress(&sample)
            .expect("encode zlib")
            .to_bytes()
            .expect("zlib to_bytes");
        assert_eq!(
            decode_compressed_slice(FORMAT_ID_ZLIB, &zl_bytes).expect("decode zlib"),
            sample
        );

        // Eurocom EDL mode 0 (stored) block: "EDL\x00" + u32_le(total_len) + u32_le(uncomp_len) + payload
        let mut edl_bytes = Vec::new();
        edl_bytes.extend_from_slice(b"EDL\x00");
        edl_bytes.extend_from_slice(&((12 + sample.len()) as u32).to_le_bytes());
        edl_bytes.extend_from_slice(&(sample.len() as u32).to_le_bytes());
        edl_bytes.extend_from_slice(&sample);
        assert_eq!(
            decode_compressed_slice(FORMAT_ID_EUROCOM_EDL, &edl_bytes).expect("decode eurocom-edl"),
            sample
        );

        let ns_bytes = gba_compress::encode_ns_lz(&sample).expect("encode ns-lz");
        assert_eq!(
            decode_compressed_slice("compress.ns-lz", &ns_bytes).expect("decode ns-lz"),
            sample
        );
        let rmf_bytes = gba_compress::encode_capcom_rmf_lz(&sample).expect("encode capcom-rmf-lz");
        assert_eq!(
            decode_compressed_slice("compress.capcom-rmf-lz", &rmf_bytes)
                .expect("decode capcom-rmf-lz"),
            sample
        );
        let tdk_bytes = gba_compress::encode_tdk_be24_lz(&sample).expect("encode tdk-be24-lz");
        assert_eq!(
            decode_compressed_slice("compress.tdk-be24-lz", &tdk_bytes)
                .expect("decode tdk-be24-lz"),
            sample
        );
        let bfc_bytes =
            gba_compress::encode_banpresto_fc_lz(&sample).expect("encode banpresto-fc-lz");
        assert_eq!(
            decode_compressed_slice("compress.banpresto-fc-lz", &bfc_bytes)
                .expect("decode banpresto-fc-lz"),
            sample
        );
    }

    #[test]
    fn bios_huffman_pointer_probes_reject_unvisited_nonzero_tree_tables() {
        // Synthetic reproduction of the B2BP (0x3050c) / BPXE (0x8e30) false-positive pattern:
        // header starts with 0x28 (IWRAM pointer / Thumb code), tree_size_byte = 0x49 (148-byte table),
        // root node has both leaf bits set (0xDB -> offset 27, 2 leaves), leaving 144 unvisited
        // non-zero bytes in the claimed tree table.
        let mut fake_code = vec![0xA5u8; 512];
        fake_code[0] = 0x28; // tag = 8-bit Huffman
        fake_code[1] = 0x40; // dec_len = 64
        fake_code[2] = 0x00;
        fake_code[3] = 0x00;
        fake_code[4] = 0x10; // tree_size_byte = 16 -> 34-byte table
        fake_code[5] = 0xC0; // root: both children are leaves at table[2..4]
        fake_code[6] = b'A';
        fake_code[7] = b'B';
        // Remaining tree table bytes [8..38] are non-zero (0xA5), mimicking ARM/Thumb code.
        assert!(validate_huffman_tree(&fake_code, 2).is_none());
        assert!(probe_bios_stream_at(&fake_code, 0).is_none());
        assert!(verify_bios_stream_for_table(&fake_code, 0).is_none());

        // Also reject 4-bit Huffman with an out-of-range leaf symbol (>= 16).
        let mut bad_4bit = vec![0x00u8; 64];
        bad_4bit[0] = 0x24;
        bad_4bit[1] = 0x40;
        bad_4bit[4] = 0x01; // 4-byte table
        bad_4bit[5] = 0xC0; // both leaves at table[2..4]
        bad_4bit[6] = 0x03;
        bad_4bit[7] = 0x1F; // invalid 4-bit symbol >= 16
        assert!(validate_huffman_tree(&bad_4bit, 2).is_none());
        assert!(probe_bios_stream_at(&bad_4bit, 0).is_none());

        // Genuine 8-bit and 4-bit Huffman streams with clean tree tables must still pass.
        let payload = b"AAAABBBBCCCCDDDDAAAABBBBCCCCDDDDAAAABBBBCCCCDDDDAAAABBBBCCCCDDDD";
        let genuine_8 = gba_compress::encode_huffman_8bit(payload).expect("encode huff8");
        assert!(validate_huffman_tree(&genuine_8, 2).is_some());
        assert!(probe_bios_stream_at(&genuine_8, 0).is_some());
        assert!(verify_bios_stream_for_table(&genuine_8, 0).is_some());

        let genuine_4 = gba_compress::encode_huffman_4bit(payload).expect("encode huff4");
        assert!(validate_huffman_tree(&genuine_4, 2).is_some());
        assert!(probe_bios_stream_at(&genuine_4, 0).is_some());
        assert!(verify_bios_stream_for_table(&genuine_4, 0).is_some());
    }

    #[test]
    fn interior_padding_and_inter_asset_slack_classify_safely() {
        let mut rom = vec![0x5Au8; 0x4000];
        // Valid GBA header at 0x00..0xC0 so the ROM map starts cleanly.
        rom[0x00..0x04].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0x04..0xA0].copy_from_slice(&gba_rom::AGB_NINTENDO_LOGO);
        rom[0xA0..0xAC].copy_from_slice(b"PADTEST\0\0\0\0\0");
        rom[0xAC..0xB0].copy_from_slice(b"PAD1");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = gba_rom::FIXED_VALUE;
        rom[0xBD] = gba_rom::compute_header_complement(&rom[0xA0..0xBD]);

        // Place two valid BIOS LZ77 streams separated by 12 B of pure 0x00 alignment slack.
        let payload = b"INTERIOR_PADDING_TEST_PAYLOAD_0123456789_INTERIOR_PADDING_TEST_PAYLOAD";
        let lz = gba_compress::encode_lz77_vram(payload).expect("encode_lz77_vram");
        let lz1_off = 0x200usize;
        rom[lz1_off..lz1_off + lz.len()].copy_from_slice(&lz);
        let slack_start = lz1_off + lz.len();
        let slack_len = 12usize;
        rom[slack_start..slack_start + slack_len].fill(0x00);
        let lz2_off = (slack_start + slack_len + 3) & !3;
        let actual_slack_len = lz2_off - slack_start;
        rom[slack_start..lz2_off].fill(0x00);
        rom[lz2_off..lz2_off + lz.len()].copy_from_slice(&lz);

        // 1c: Short interior 0xFF run (96 B) inside an unmapped gap.
        rom[0x800..0x860].fill(0xFF);

        // 1c + alignment guard: Short interior 0x00 run (80 B) followed immediately by
        // Thumb `push {lr}` (`00 b5`) at 0xA50 — the run must stop at 0xA50 and NEVER clip 0xA50!
        rom[0xA00..0xA50].fill(0x00);
        rom[0xA50..0xA52].copy_from_slice(&[0x00, 0xB5]);

        // Explicit 4-byte linker/debug fill (0xDEADBEEF, 256 B) at 4-byte aligned 0xC00.
        for chunk in rom[0xC00..0xD00].as_chunks_mut::<4>().0 {
            *chunk = [0xDE, 0xAD, 0xBE, 0xEF];
        }

        // Non-padding rejections that MUST stay Unknown:
        // - 32 B of 0x00 inside an unmapped gap (not between two accepted entries)
        rom[0x1000..0x1020].fill(0x00);
        // - 512 B of solid 4bpp tile fill (0x55)
        rom[0x1200..0x1400].fill(0x55);
        // - 512 B of repeating 16-bit tilemap entry (0x03 0x00)
        for chunk in rom[0x1600..0x1800].as_chunks_mut::<2>().0 {
            *chunk = [0x03, 0x00];
        }
        // - 512 B of repeating Thumb `bx lr` + NOP stubs (70 47 00 00)
        for chunk in rom[0x1A00..0x1C00].as_chunks_mut::<4>().0 {
            *chunk = [0x70, 0x47, 0x00, 0x00];
        }

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let vr = verify_asset_map(&rom, &map);
        assert!(vr.valid, "verify errors: {:?}", vr.errors);

        let is_pad = |e: &AssetEntry| {
            e.status == AssetStatus::Opaque
                && e.mapping.as_ref().and_then(|m| m.opaque_class) == Some(OpaqueClass::Padding)
        };

        // Inter-asset alignment slack between the two LZ77 streams.
        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(slack_start as u64)
                    && e.size == actual_slack_len as u64
                    && is_pad(e)
            }),
            "expected {actual_slack_len} B inter-asset alignment slack at 0x{slack_start:x}"
        );

        // Short interior 0xFF run (96 B).
        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(0x800) && e.size == 0x60 && is_pad(e)
            }),
            "expected 96 B interior 0xFF padding at 0x800"
        );

        // Short interior 0x00 run (80 B) stops cleanly at 0xA50 without clipping Thumb `00 b5`.
        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(0xA00) && e.size == 0x50 && is_pad(e)
            }),
            "expected 80 B interior 0x00 padding at 0xA00..0xA50"
        );
        assert!(
            !map.entries.iter().any(|e| {
                let s = e.offset.unwrap_or(0);
                s <= 0xA50 && s + e.size > 0xA50 && is_pad(e)
            }),
            "Thumb `push {{lr}}` byte at 0xA50 must not be clipped into padding"
        );

        // Explicit 4-byte linker/debug fill (0xDEADBEEF, 256 B).
        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(0xC00) && e.size == 0x100 && is_pad(e)
            }),
            "expected 256 B 0xDEADBEEF debug fill padding at 0xC00"
        );

        // Non-padding rejections must NOT be classified as padding.
        for &(reject_off, label) in &[
            (0x1000u64, "32 B zero run in unmapped gap"),
            (0x1200u64, "512 B solid 0x55 4bpp tile fill"),
            (0x1600u64, "512 B repeating 0x0003 tilemap"),
            (0x1A00u64, "512 B repeating Thumb bx lr stubs"),
        ] {
            assert!(
                !map.entries.iter().any(|e| {
                    let s = e.offset.unwrap_or(0);
                    s <= reject_off && s + e.size > reject_off && is_pad(e)
                }),
                "{label} at 0x{reject_off:x} must NOT be classified as padding"
            );
        }
    }

    #[test]
    fn priority_hierarchy_prevents_low_confidence_shadowing() {
        // Magic-headered Chunsoft SIR0/AT4P container (90) beats AlphaDream dialogue (88/89).
        assert_eq!(
            subrom_entry_priority(AssetStatus::Identified, Some(FORMAT_ID_CHUNSOFT_SIRO), "siro"),
            90
        );
        // Verified 156-byte Nintendo logo MultiBoot ROM (89) beats generic studio heuristics (87).
        assert_eq!(
            subrom_entry_priority(AssetStatus::Identified, Some("rom.multiboot"), "mb"),
            89
        );
        // Specialized MTO GTA bank (88) beats generic rel-offset-bank (87).
        assert_eq!(
            subrom_entry_priority(AssetStatus::Identified, Some(FORMAT_ID_MTO_GTA_BANK), "mto"),
            88
        );
        // Statically verified PPU VRAM transfers (64) beat heuristic palette probes (53),
        // verified pointer-guided text tables (56), and verified Wait State 0 pointer tables (54).
        let vram_p = subrom_entry_priority(AssetStatus::Identified, Some("gfx.gba-vram-bg"), "v");
        let text_p =
            subrom_entry_priority(AssetStatus::Identified, Some(FORMAT_ID_TEXT_ASCII_TABLE), "t");
        let ptr_p =
            subrom_entry_priority(AssetStatus::Identified, Some(FORMAT_ID_POINTER_TABLE), "p");
        let pal_p = subrom_entry_priority(AssetStatus::Identified, Some("gfx.gba-palette"), "pal");
        assert!(vram_p > text_p && text_p > ptr_p && ptr_p > pal_p);

        // Unified studio priorities: `studio.will-sprite-pack` (90) beats `compress.will-pack` (89).
        assert_eq!(studio_format_priority(FORMAT_ID_WILL_SPRITE_PACK), Some(90));
        assert_eq!(studio_format_priority(FORMAT_ID_WILL_PACK), Some(89));
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_WILL_SPRITE_PACK),
                "sprite_pack_4sec_00100000"
            ),
            90
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_WILL_PACK),
                "will_pack_00100000"
            ),
            89
        );

        // Wave Z1 priority ordering: magic-headed/full-pack VFS containers (90) >
        // specialized inner formats (88..89) > audio banks (80) > BIOS compressed streams (70) >
        // Wave Y3 generic magicless containers (62) > raw-tile/table gap heuristics (41..58).
        let bios_lz_p =
            subrom_entry_priority(AssetStatus::Identified, Some("compress.bios-lz77"), "lz");
        let audio_gax_p =
            subrom_entry_priority(AssetStatus::Identified, Some("audio.gax-sample"), "gax");
        for high_fid in [
            FORMAT_ID_SABARASA_VFS,
            FORMAT_ID_JONFS,
            FORMAT_ID_NFP,
            FORMAT_ID_VV_SPRITE_BANK,
        ] {
            let p = studio_format_priority(high_fid).expect("explicit high priority");
            assert_eq!(p, 90);
            assert!(p > studio_format_priority(FORMAT_ID_FLUID_TILEMAP_BANK).unwrap());
            assert!(p > studio_format_priority(FORMAT_ID_BROWNIE_U16_BANK).unwrap());
            assert!(p > studio_format_priority(FORMAT_ID_EIGHTING_LZ).unwrap());
            assert!(p > studio_format_priority(FORMAT_ID_TDK_BE24_LZ).unwrap());
            assert!(p > audio_gax_p && audio_gax_p > bios_lz_p);
            assert_eq!(
                subrom_entry_priority(AssetStatus::Identified, Some(high_fid), "arch"),
                90
            );
        }
        for generic_fid in [
            FORMAT_ID_STRIDED_DIR_ARCHIVE,
            FORMAT_ID_ABS_PTR_BANK,
            FORMAT_ID_REL_OFFSET_BANK_ALIGN2,
        ] {
            let p = studio_format_priority(generic_fid).expect("explicit generic priority");
            assert_eq!(p, 62);
            assert!(bios_lz_p > p && p > 58 && p > 41);
            assert_eq!(
                subrom_entry_priority(AssetStatus::Identified, Some(generic_fid), "gen"),
                62
            );
        }

        // Depth-1 sandwiched/palette-tail heuristics must stay at prio 41 (never promoted to 58/53/47).
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_GFX_TILES_4BPP),
                "sw_tiles4_00100000"
            ),
            41
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_GFX_TILES_4BPP),
                "ptr_sw_tiles4_00100000"
            ),
            41
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some("gfx.gba-palette"),
                "sw_pal_00100000"
            ),
            41
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some("gfx.gba-palette"),
                "pal_tail_00100000"
            ),
            41
        );
    }

    #[test]
    fn ascii_build_fill_accepts_budcat01_and_rejects_period2_u16() {
        let mut rom = vec![0x5A; 0x3000];
        // Valid period-8 ASCII build-tool filler ("budcat01" * 64 = 512 B) at 0x800
        for i in 0..64 {
            rom[0x800 + i * 8..0x800 + (i + 1) * 8].copy_from_slice(b"budcat01");
        }
        // Period-2 repeated u16 ("M0" * 256 = 512 B) at 0x1000 — must NOT be classified as build fill
        for i in 0..256 {
            rom[0x1000 + i * 2..0x1000 + (i + 1) * 2].copy_from_slice(b"M0");
        }

        let mut accepted: BTreeMap<usize, (usize, CandidateExtent)> = BTreeMap::new();
        collect_interior_uniform_padding_in_gaps(&rom, &mut accepted);

        let is_build_fill = |c: &CandidateExtent| {
            c.id.starts_with("build_fill_padding_")
                && c.status == AssetStatus::Opaque
                && c.mapping.as_ref().and_then(|m| m.opaque_class) == Some(OpaqueClass::Padding)
        };
        assert!(
            accepted
                .get(&0x800)
                .is_some_and(|(end, c)| *end == 0xA00 && is_build_fill(c)),
            "expected 512 B budcat01 build-tool fill at 0x800..0xA00"
        );
        assert!(
            !accepted.values().any(|(end, c)| {
                c.offset <= 0x1000 && *end > 0x1000 && is_build_fill(c)
            }),
            "period-2 M0M0 repeat at 0x1000 must NOT be classified as build-tool filler"
        );
    }

    #[test]
    fn sandwiched_bios_lz77_and_pcm8_bridge_recover_and_verify() {
        use gba_compress::encode_lz77;

        let mut rom = vec![0x00; 0x4000];
        // Build two flanking LZ77 streams + one unaligned sandwiched LZ77 stream at +1 offset
        let payload_a: Vec<u8> = (0..128u8).map(|i| (i / 4) ^ 0x11).collect();
        let payload_mid: Vec<u8> = (0..=255u8).map(|i| (i / 8).wrapping_mul(3)).collect();
        let payload_b: Vec<u8> = (0..128u8).map(|i| (i / 4) ^ 0x22).collect();
        let enc_a = encode_lz77(&payload_a).expect("encode_lz77 a");
        let enc_mid = encode_lz77(&payload_mid).expect("encode_lz77 mid");
        let enc_b = encode_lz77(&payload_b).expect("encode_lz77 b");

        let off_a = 0x0400usize;
        let off_mid = off_a + enc_a.len() + 1; // intentionally 1-byte unaligned!
        let off_b = (off_mid + enc_mid.len() + 3) & !3;
        rom[off_a..off_a + enc_a.len()].copy_from_slice(&enc_a);
        rom[off_mid..off_mid + enc_mid.len()].copy_from_slice(&enc_mid);
        rom[off_b..off_b + enc_b.len()].copy_from_slice(&enc_b);

        let mut accepted: BTreeMap<usize, (usize, CandidateExtent)> = BTreeMap::new();
        for &(off, sz, id) in &[
            (off_a, enc_a.len(), "lz77_a"),
            (off_b, enc_b.len(), "lz77_b"),
        ] {
            accepted.insert(
                off,
                (
                    off + sz,
                    CandidateExtent {
                        priority: 70,
                        offset: off,
                        size: sz,
                        id: id.to_string(),
                        status: AssetStatus::Identified,
                        format_id: Some("compress.bios-lz77".to_string()),
                        reserved_capacity: None,
                        references: Vec::new(),
                        mapping: None,
                        verified: Some(true),
                    },
                ),
            );
        }
        collect_sandwiched_bios_lz77_rle_in_gaps(&rom, &mut accepted);
        assert!(
            accepted.get(&off_mid).is_some_and(|(end, c)| {
                *end == off_mid + enc_mid.len()
                    && c.format_id.as_deref() == Some("compress.bios-lz77")
            }),
            "expected unaligned sandwiched BIOS LZ77 at 0x{off_mid:x}"
        );

        // Sandwiched smooth signed PCM8 (512 B sine wave) between two audio.m4a-wavedata entries
        let pcm_off = 0x1400usize;
        let pcm_len = 512usize;
        for i in 0..pcm_len {
            let phase = (i as f64) * 2.0 * std::f64::consts::PI / 32.0;
            rom[pcm_off + i] = (phase.sin() * 90.0).round() as i8 as u8;
        }
        accepted.insert(
            0x1000,
            (
                pcm_off,
                CandidateExtent {
                    priority: 80,
                    offset: 0x1000,
                    size: pcm_off - 0x1000,
                    id: "wave_a".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("audio.m4a-wavedata".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        accepted.insert(
            pcm_off + pcm_len,
            (
                pcm_off + pcm_len + 0x200,
                CandidateExtent {
                    priority: 80,
                    offset: pcm_off + pcm_len,
                    size: 0x200,
                    id: "wave_b".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("audio.m4a-wavedata".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        collect_sandwiched_audio_pcm8_in_gaps(&rom, &mut accepted);
        assert!(
            accepted.get(&pcm_off).is_some_and(|(end, c)| {
                *end == pcm_off + pcm_len
                    && c.format_id.as_deref() == Some(FORMAT_ID_AUDIO_PCM8_POOL)
            }),
            "expected sandwiched PCM8 bridge at 0x{pcm_off:x}"
        );
    }

    #[test]
    fn w3_subrom_pcm8_verify_and_adjacent_audio_bios_pad() {
        use gba_compress::encode_lz77;

        let mut rom = vec![0xFFu8; 0x6000];
        // Valid minimal GBA header
        rom[0x00..0x04].copy_from_slice(&0xEA00002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"W3TESTROM\0\0\0");
        rom[0xAC..0xB0].copy_from_slice(b"W3TE");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        let mut chk: u8 = 0;
        for &b in &rom[0xA0..0xBD] {
            chk = chk.wrapping_sub(b);
        }
        rom[0xBD] = chk.wrapping_sub(0x19);

        // 1. Sub-ROM prefixed `subrom0_sandwiched_pcm8_*` and `subrom1_adjacent_pcm8_*`
        //    must pass `verify_asset_map` with 0 errors.
        let pcm1_off = 0x0400usize;
        let pcm1_len = 256usize;
        for i in 0..pcm1_len {
            let phase = (i as f64) * 2.0 * std::f64::consts::PI / 32.0;
            rom[pcm1_off + i] = (phase.sin() * 90.0).round() as i8 as u8;
        }
        let pcm2_off = 0x0800usize;
        let pcm2_len = 192usize;
        for i in 0..pcm2_len {
            let phase = (i as f64) * 2.0 * std::f64::consts::PI / 28.0;
            let s = phase.sin() * 70.0 + (phase * 1.7).cos() * 25.0;
            rom[pcm2_off + i] = s.round() as i8 as u8;
        }

        let mut map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let mk_unk = |id: &str, off: usize, sz: usize| AssetEntry {
            id: id.to_string(),
            path: None,
            offset: Some(off as u64),
            lba: None,
            size: sz as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&rom[off..off + sz])),
            status: AssetStatus::Unknown,
            format_id: None,
            references: Vec::new(),
            mapping: None,
            verified: None,
            entropy: None,
            code_refs: Vec::new(),
        };
        map.entries = vec![
            mk_unk("unknown_00000000", 0, pcm1_off),
            AssetEntry {
                id: "subrom0_sandwiched_pcm8_00000400".to_string(),
                path: None,
                offset: Some(pcm1_off as u64),
                lba: None,
                size: pcm1_len as u64,
                reserved_capacity: None,
                sha256: Some(sha256_hex(&rom[pcm1_off..pcm1_off + pcm1_len])),
                status: AssetStatus::Identified,
                format_id: Some(FORMAT_ID_AUDIO_PCM8_POOL.to_string()),
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
                entropy: None,
                code_refs: Vec::new(),
            },
            mk_unk("unknown_00000500", pcm1_off + pcm1_len, pcm2_off - (pcm1_off + pcm1_len)),
            AssetEntry {
                id: "subrom1_adjacent_pcm8_00000800".to_string(),
                path: None,
                offset: Some(pcm2_off as u64),
                lba: None,
                size: pcm2_len as u64,
                reserved_capacity: None,
                sha256: Some(sha256_hex(&rom[pcm2_off..pcm2_off + pcm2_len])),
                status: AssetStatus::Identified,
                format_id: Some(FORMAT_ID_AUDIO_PCM8_POOL.to_string()),
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
                entropy: None,
                code_refs: Vec::new(),
            },
            mk_unk("unknown_000008c0", pcm2_off + pcm2_len, rom.len() - (pcm2_off + pcm2_len)),
        ];
        let vr = verify_asset_map(&rom, &map);
        assert!(
            vr.valid,
            "subrom*_sandwiched_pcm8_* and subrom*_adjacent_pcm8_* must verify cleanly: {:?}",
            vr.errors
        );

        // 2. 1-sided adjacent PCM8 recovery (only left neighbor is `audio.m4a-wavedata`)
        let mut accepted: BTreeMap<usize, (usize, CandidateExtent)> = BTreeMap::new();
        accepted.insert(
            0x0200,
            (
                pcm1_off,
                CandidateExtent {
                    priority: 80,
                    offset: 0x0200,
                    size: pcm1_off - 0x0200,
                    id: "wave_left".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("audio.m4a-wavedata".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        accepted.insert(
            pcm1_off + pcm1_len,
            (
                pcm1_off + pcm1_len + 0x100,
                CandidateExtent {
                    priority: 60,
                    offset: pcm1_off + pcm1_len,
                    size: 0x100,
                    id: "pal_right".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("gfx.gba-palette".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        collect_sandwiched_audio_pcm8_in_gaps(&rom, &mut accepted);
        assert!(
            accepted.get(&pcm1_off).is_some_and(|(end, c)| {
                *end == pcm1_off + pcm1_len
                    && c.id.starts_with("adjacent_pcm8_")
                    && c.format_id.as_deref() == Some(FORMAT_ID_AUDIO_PCM8_POOL)
            }),
            "expected 1-sided adjacent PCM8 recovery at 0x{pcm1_off:x}"
        );

        // 3. 1-sided flush BIOS LZ77 (`dec_len = 48`, `lead_pad = 0`) next to a verified LZ77
        let payload_left: Vec<u8> = (0..128u8).map(|i| (i / 4) ^ 0x33).collect();
        let payload_adj: Vec<u8> = (0..48u8).map(|i| (i / 6).wrapping_mul(5)).collect();
        let enc_left = encode_lz77(&payload_left).expect("encode_lz77 left");
        let enc_adj = encode_lz77(&payload_adj).expect("encode_lz77 adj");
        let lz_left_off = 0x1000usize;
        let lz_adj_off = lz_left_off + enc_left.len();
        rom[lz_left_off..lz_left_off + enc_left.len()].copy_from_slice(&enc_left);
        rom[lz_adj_off..lz_adj_off + enc_adj.len()].copy_from_slice(&enc_adj);
        accepted.insert(
            lz_left_off,
            (
                lz_adj_off,
                CandidateExtent {
                    priority: 70,
                    offset: lz_left_off,
                    size: enc_left.len(),
                    id: "lz77_left".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("compress.bios-lz77".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        collect_sandwiched_bios_lz77_rle_in_gaps(&rom, &mut accepted);
        assert!(
            accepted.get(&lz_adj_off).is_some_and(|(end, c)| {
                *end == lz_adj_off + enc_adj.len()
                    && c.format_id.as_deref() == Some("compress.bios-lz77")
            }),
            "expected 1-sided flush BIOS LZ77 recovery at 0x{lz_adj_off:x}"
        );

        // 4. 128 B ASCII build-tool filler flush against existing padding
        let pad_off = 0x2000usize;
        let fill_off = 0x2100usize;
        let fill_len = 128usize;
        for chunk in rom[fill_off..fill_off + fill_len].as_chunks_mut::<8>().0 {
            chunk.copy_from_slice(b"budcat01");
        }
        accepted.insert(
            pad_off,
            (
                fill_off,
                CandidateExtent {
                    priority: 40,
                    offset: pad_off,
                    size: fill_off - pad_off,
                    id: "interior_padding_00002000".to_string(),
                    status: AssetStatus::Opaque,
                    format_id: None,
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: Some(AssetMapping {
                        kind: MappingKind::Opaque,
                        schema_ref: None,
                        params: None,
                        paired_with: None,
                        relations: BTreeMap::new(),
                        inner_format: None,
                        opaque_class: Some(OpaqueClass::Padding),
                        evidence: Some("test pad".to_string()),
                    }),
                    verified: Some(true),
                },
            ),
        );
        accepted.insert(
            fill_off + fill_len,
            (
                fill_off + fill_len + 0x100,
                CandidateExtent {
                    priority: 60,
                    offset: fill_off + fill_len,
                    size: 0x100,
                    id: "after_fill".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("gfx.gba-palette".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        collect_interior_uniform_padding_in_gaps(&rom, &mut accepted);
        assert!(
            accepted.get(&fill_off).is_some_and(|(end, c)| {
                *end == fill_off + fill_len
                    && c.id.starts_with("build_fill_padding_")
                    && c.mapping.as_ref().and_then(|m| m.opaque_class) == Some(OpaqueClass::Padding)
            }),
            "expected 128 B ASCII build-tool filler adjacent to padding at 0x{fill_off:x}"
        );
        // Same-nibble 4bpp striped tile (`0x55`/`0x33`/`0x77`) must NOT pass ASCII build-tool filler.
        let mut striped_tile = [0x33u8; 32];
        striped_tile[0..4].fill(0x55);
        striped_tile[20..24].fill(0x55);
        striped_tile[24..32].fill(0x77);
        assert!(
            !is_valid_ascii_build_fill_pattern(&striped_tile),
            "4bpp same-nibble striped tile must be rejected as ASCII build-tool filler"
        );
    }

    #[test]
    fn detect_subrom_base_bus_addr_prefers_64k_code_window_over_deep_noise() {
        let sub_off = 0x0080_0000usize;
        let mut sub = vec![0u8; 256 * 1024];
        // Boot/code region (first 64 KiB) has 40 relative 0x0800xxxx pointers (bank-switched)
        for i in 0..40usize {
            let addr = ROM_BUS_BASE + 0x1000 + (i as u32) * 16;
            let off = HEADER_SIZE + i * 4;
            sub[off..off + 4].copy_from_slice(&addr.to_le_bytes());
        }
        // Deeper data region (64..256 KiB) has 200 noisy words in the abs range 0x0880xxxx
        for i in 0..200usize {
            let addr = ROM_BUS_BASE + (sub_off as u32) + 0x1000 + (i as u32) * 16;
            let off = 0x1_0000 + i * 4;
            sub[off..off + 4].copy_from_slice(&addr.to_le_bytes());
        }
        assert_eq!(detect_subrom_base_bus_addr(&sub, sub_off), ROM_BUS_BASE);
    }

    #[test]
    fn wave_x3_b1_pal_tail_uniform_ptr_and_tbl4_roundtrip_verify() {
        let mut rom = vec![0u8; 0x8000];
        // 32-byte palette at 0x2000 followed by 480-byte RGB555 green (0x03E0) tail
        for i in 0..16usize {
            let c = (i as u16) * 0x0421;
            rom[0x2000 + i * 2..0x2000 + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        for i in 0..240usize {
            rom[0x2020 + i * 2..0x2020 + i * 2 + 2].copy_from_slice(&0x03E0u16.to_le_bytes());
        }
        // 256-byte uniform 0x08xxxxxx pointer table at 0x3000
        let ptr_word = ROM_BUS_BASE + 0x1234;
        for i in 0..64usize {
            rom[0x3000 + i * 4..0x3000 + i * 4 + 4].copy_from_slice(&ptr_word.to_le_bytes());
        }
        // 1024-byte uniform 4-byte signed-int table (-8 = 0xFFFFFFF8) at 0x4000
        for i in 0..256usize {
            rom[0x4000 + i * 4..0x4000 + i * 4 + 4].copy_from_slice(&0xFFFF_FFF8u32.to_le_bytes());
        }
        // 256-byte pointer-anchored 4bpp solid-color tiles (0x33) at 0x5000
        rom[0x5000..0x5100].fill(0x33);

        let mut accepted: BTreeMap<usize, (usize, CandidateExtent)> = BTreeMap::new();
        accepted.insert(
            0x2000,
            (
                0x2020,
                CandidateExtent {
                    priority: 53,
                    offset: 0x2000,
                    size: 32,
                    id: "pal_00002000".to_string(),
                    status: AssetStatus::Identified,
                    format_id: Some("gfx.gba-palette".to_string()),
                    reserved_capacity: None,
                    references: Vec::new(),
                    mapping: None,
                    verified: Some(true),
                },
            ),
        );
        collect_b1_gfx_and_table_runs_in_gaps(&rom, ROM_BUS_BASE, &[0x5000], &mut accepted);

        assert!(
            accepted.get(&0x2020).is_some_and(|(e, c)| *e == 0x2200
                && c.id.starts_with("pal_tail_")
                && c.format_id.as_deref() == Some("gfx.gba-palette")),
            "expected 480 B pal_tail at 0x2020"
        );
        assert!(
            accepted.get(&0x3000).is_some_and(|(e, c)| *e == 0x3100
                && c.id.starts_with("uniform_ptr_tbl_")
                && c.format_id.as_deref() == Some(FORMAT_ID_POINTER_TABLE)),
            "expected 256 B uniform_ptr_tbl at 0x3000"
        );
        assert!(
            accepted.get(&0x4000).is_some_and(|(e, c)| *e == 0x4400
                && c.id.starts_with("uniform_tbl4_")
                && c.format_id.as_deref() == Some(FORMAT_ID_ROM_DATA_TABLE)),
            "expected 1024 B uniform_tbl4 at 0x4000"
        );
        assert!(
            accepted.get(&0x5000).is_some_and(|(e, c)| *e == 0x5100
                && c.id.starts_with("solid_tiles4_")
                && c.format_id.as_deref() == Some(FORMAT_ID_GFX_TILES_4BPP)),
            "expected 256 B pointer-anchored solid_tiles4 at 0x5000"
        );
        assert!(
            gba_rom::formats::low_entropy_struct::validate_uniform_4byte_table_slice(
                &rom[0x4000..0x4400]
            )
            .is_ok()
        );
    }

    #[test]
    fn subrom_entry_priority_matches_native_offset_table_tiers() {
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_OFFSET_SIZE_PAIR_TABLE),
                "osp_00010000"
            ),
            75
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_PAYLOAD_REL_OFFSET_BANK),
                "prel_00010000"
            ),
            74
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK),
                "zrel_00010000"
            ),
            73
        );
        assert_eq!(
            subrom_entry_priority(
                AssetStatus::Identified,
                Some(FORMAT_ID_REL_OFFSET_BANK),
                "rel_00010000"
            ),
            87
        );
    }

    #[test]
    fn verify_asset_map_rejects_fictitious_detached_f0000000_and_trailing_garbage() {
        let make_single_entry_map = |rom: &[u8], id: &str, format_id: &str, offset: u64, size: u64| AssetMap {
            schema: ASSET_MAP_SCHEMA.to_string(),
            schema_version: 1,
            kit: "gbakit".to_string(),
            media: MediaDescriptor {
                kind: MediaKind::FlatRom,
                fingerprint: MediaFingerprint {
                    rom_sha256: Some(sha256_hex(rom)),
                    pvd_sha256: None,
                    main_exe_sha256: None,
                },
                total_bytes: Some(rom.len() as u64),
                file_count: Some(1),
            },
            free_space: Vec::new(),
            shared: None,
            entries: vec![AssetEntry {
                id: id.to_string(),
                path: None,
                offset: Some(offset),
                lba: None,
                size,
                reserved_capacity: None,
                sha256: None,
                status: AssetStatus::Identified,
                format_id: Some(format_id.to_string()),
                entropy: None,
                code_refs: Vec::new(),
                references: Vec::new(),
                mapping: None,
                verified: Some(true),
            }],
        };

        // 1. P0-1A: unknown / fictitious format_id must fail closed.
        let rom = vec![0x5Au8; 0x20000];
        let map_fictitious =
            make_single_entry_map(&rom, "fake_entry", "studio.fictitious", 0x1000, 0x100);
        let rep = verify_asset_map(&rom, &map_fictitious);
        assert!(
            !rep.valid,
            "verify_asset_map must reject unknown format_id studio.fictitious"
        );
        assert!(
            rep.errors
                .iter()
                .any(|e| e.contains("unsupported format_id for verification: studio.fictitious")),
            "unexpected errors: {:?}",
            rep.errors
        );

        // 2. P0-1B: studio.detached-ptr-bank with impossible 0xF000_0000 pointers must be rejected.
        let mut fake_dpb = Vec::new();
        let mut ptr = 0xF000_0000u32;
        for _ in 0..16 {
            fake_dpb.extend_from_slice(&ptr.to_le_bytes());
            ptr += 512;
        }
        fake_dpb.resize(16 * 4 + 15 * 512, 0x33);
        let mut rom_dpb = vec![0xFFu8; 0x10_0000];
        let dpb_off = 0x9_0000usize;
        rom_dpb[dpb_off..dpb_off + fake_dpb.len()].copy_from_slice(&fake_dpb);
        let map_dpb = make_single_entry_map(
            &rom_dpb,
            "fake_dpb",
            FORMAT_ID_DETACHED_PTR_BANK,
            dpb_off as u64,
            fake_dpb.len() as u64,
        );
        let rep_dpb = verify_asset_map(&rom_dpb, &map_dpb);
        assert!(
            !rep_dpb.valid,
            "verify_asset_map must reject studio.detached-ptr-bank with 0xF0000000 pointers"
        );

        // 3. P0-1C: valid ~4,300-byte studio.rel-offset-bank-align2 prefix + 65,536 bytes of
        // trailing garbage must be strictly rejected.
        let strides: [u32; 8] = [512, 640, 448, 768, 384, 576, 480, 448];
        let n = strides.len() + 1; // 9 entries (small-count 4B-aligned)
        let mut cur = (n * 4) as u32;
        let mut bank = Vec::new();
        bank.extend_from_slice(&cur.to_le_bytes());
        for &s in &strides {
            cur += s;
            bank.extend_from_slice(&cur.to_le_bytes());
        }
        let valid_len = cur as usize; // 36 + 4256 = 4292 bytes (~4,300 B)
        bank.resize(valid_len, 0x2A);
        let mut rom_garbage = vec![0xFFu8; 0x2_0000];
        let off = 0x1000usize;
        rom_garbage[off..off + valid_len].copy_from_slice(&bank);
        // Append 65,536 bytes of trailing garbage into the claimed extent.
        for b in &mut rom_garbage[off + valid_len..off + valid_len + 65_536] {
            *b = 0xDE;
        }
        let map_garbage = make_single_entry_map(
            &rom_garbage,
            "bloated_rel_align2",
            FORMAT_ID_REL_OFFSET_BANK_ALIGN2,
            off as u64,
            (valid_len + 65_536) as u64,
        );
        let rep_garbage = verify_asset_map(&rom_garbage, &map_garbage);
        assert!(
            !rep_garbage.valid,
            "verify_asset_map must reject studio.rel-offset-bank-align2 with 65,536B trailing garbage"
        );
        // Sanity check: the exact valid_len extent MUST pass!
        let mut map_exact = map_garbage;
        map_exact.entries[0].size = valid_len as u64;
        let rep_exact = verify_asset_map(&rom_garbage, &map_exact);
        assert!(
            rep_exact.valid,
            "exact studio.rel-offset-bank-align2 extent must pass: {:?}",
            rep_exact.errors
        );
    }

    #[test]
    fn strided_dir_archive_gap_slicing_preserves_inner_assets_and_rejects_unaligned() {
        // Build a synthetic ROM with a self-contained relative strided directory archive
        // whose member #2 contains a higher-priority `compress.bios-lz77` stream referenced
        // by a ROM pointer.
        let mut rom = vec![0u8; 0x2000];
        let base = 0x1000usize;
        let stride = 16usize;

        // Compress a 1024-byte non-trivial pattern with GBA BIOS LZ77 (header 0x10).
        let mut raw_lz_src = Vec::with_capacity(1024);
        for i in 0..1024usize {
            raw_lz_src.push(((i / 4) as u8).wrapping_mul(13).wrapping_add((i & 3) as u8));
        }
        let lz_stream = gba_compress::encode_lz77(&raw_lz_src).expect("encode_lz77");
        let lz_padded_len = (lz_stream.len() + 3) & !3;
        let m2_size = lz_padded_len.max(256) as u32;

        let sizes: [u32; 8] = [512, 768, m2_size, 1024, 520, 800, 600, 900];
        let tbl_len = sizes.len() * stride;
        let total_needed = base + tbl_len + sizes.iter().map(|&s| s as usize).sum::<usize>() + 0x1000;
        rom.resize(total_needed, 0xFF);

        let mut member_starts = Vec::new();
        let mut cur_off = tbl_len as u32;
        for (idx, &sz) in sizes.iter().enumerate() {
            member_starts.push(base + cur_off as usize);
            let rec = base + idx * stride;
            rom[rec..rec + 4].copy_from_slice(&cur_off.to_le_bytes());
            rom[rec + 4..rec + 8].copy_from_slice(&sz.to_le_bytes());
            rom[rec + 8..rec + 12].copy_from_slice(&(idx as u32).to_le_bytes());
            rom[rec + 12..rec + 16].copy_from_slice(&0x000F_0010u32.to_le_bytes());
            cur_off += sz;
        }
        // Fill all member payloads with deterministic non-code, non-padding bytes.
        for (idx, &sz) in sizes.iter().enumerate() {
            let ms = member_starts[idx];
            for i in 0..(sz as usize) {
                rom[ms + i] = (((idx * 97 + i * 37) ^ 0x5A) & 0xFF) as u8;
            }
        }
        // Place the verified BIOS LZ77 stream at the start of member #2, and add a ROM pointer to it.
        let m2_off = member_starts[2];
        rom[m2_off..m2_off + lz_stream.len()].copy_from_slice(&lz_stream);
        let m2_bus_ptr = ROM_BUS_BASE + m2_off as u32;
        rom[0x200..0x204].copy_from_slice(&m2_bus_ptr.to_le_bytes());

        let map = generate_asset_map(&rom, &GenerateOptions::default(), None);
        let rep = verify_asset_map(&rom, &map);
        assert!(
            rep.valid,
            "gap-sliced strided archive map must verify cleanly: {:?}",
            rep.errors
        );

        // Higher-priority inner LZ77 at member #2 must NOT be evicted.
        assert!(
            map.entries.iter().any(|e| {
                e.offset == Some(m2_off as u64)
                    && e.format_id.as_deref() == Some("compress.bios-lz77")
            }),
            "inner compress.bios-lz77 at 0x{m2_off:x} must be preserved"
        );

        // Sliced strided archive entries must be emitted for the unclaimed members.
        let slices: Vec<&AssetEntry> = map
            .entries
            .iter()
            .filter(|e| e.format_id.as_deref() == Some(FORMAT_ID_STRIDED_DIR_ARCHIVE))
            .collect();
        assert!(
            slices.len() >= 2,
            "expected at least 2 strided_member_slice entries around inner LZ77, got {}",
            slices.len()
        );
        assert!(slices.iter().all(|e| e.id.starts_with("strided_member_slice_")));

        // Adversarial check 1: shifting a slice start by +4 (unaligned) MUST fail verify_asset_map.
        let mut bad_unaligned = map.clone();
        let target = bad_unaligned
            .entries
            .iter_mut()
            .find(|e| e.id.starts_with("strided_member_slice_"))
            .unwrap();
        target.offset = Some(target.offset.unwrap() + 4);
        target.size -= 4;
        target.sha256 = None;
        let rep_bad1 = verify_asset_map(&rom, &bad_unaligned);
        assert!(
            !rep_bad1.valid,
            "verify_asset_map must reject unaligned strided_member_slice"
        );

        // Adversarial check 2: arbitrary garbage region tagged as studio.strided-dir-archive MUST fail.
        let mut bad_garbage = map;
        bad_garbage.entries = vec![AssetEntry {
            id: "fake_strided_slice".to_string(),
            path: None,
            offset: Some(0x300),
            lba: None,
            size: 0x200,
            reserved_capacity: None,
            sha256: None,
            status: AssetStatus::Identified,
            format_id: Some(FORMAT_ID_STRIDED_DIR_ARCHIVE.to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        }];
        let rep_bad2 = verify_asset_map(&rom, &bad_garbage);
        assert!(
            !rep_bad2.valid,
            "verify_asset_map must reject arbitrary garbage tagged as studio.strided-dir-archive"
        );
    }

    #[test]
    fn encode_and_decode_compressed_slice_write_parity() {
        // 384 bytes (multiple of 64, 32, 16, 8, 4, 2) with varied bytes,
        // repeated runs, and ASCII text to exercise LZ, RLE, Huffman, BPE,
        // tile, and affine codecs.
        let mut payload = Vec::with_capacity(384);
        for i in 0..256u16 {
            payload.push(((i * 7 + (i / 16)) & 0xFF) as u8);
        }
        payload.extend_from_slice(&[0x55u8; 64]);
        payload.extend_from_slice(b"GBAKIT_CODEC_ROUNDTRIP_TEST_DATA");
        payload.extend_from_slice(&[0x00u8; 32]);
        assert_eq!(payload.len(), 384);

        // All 83 encodable registered CLI codecs (lossless 82 + lossy audio.exient-dpcm4)
        // plus 3 legacy CLI codecs (hudson-lz, konami-dict, shinen-mode7).
        let lossless_codecs = [
            "compress.bios-lz77",
            "compress.bios-lz11",
            "compress.bios-rle",
            "compress.bios-huffman",
            "compress.bios-diff",
            "compress.rle-excl",
            "compress.sgga",
            "compress.at4p",
            "compress.griptonite-m3",
            "compress.griptonite-huff",
            "compress.sting-lz16",
            "compress.a2m-lzss",
            "compress.bpe",
            "compress.natsume-le",
            "compress.ez00",
            "compress.nsp8",
            "compress.rnc2",
            "compress.humansoft-lz",
            "compress.winkysoft-lz",
            "compress.lha-lh5",
            "compress.artoon-pack",
            "compress.treasure-lz",
            "compress.crawfish-lznp",
            "compress.impa",
            "compress.rare-huff50",
            "compress.rare-ahuff",
            "compress.jorudan-lz",
            "compress.ecd-lzss",
            "compress.culture-brain-lz",
            "studio.vv-rle-tilemap",
            "compress.eighting-4bpp",
            "compress.mindseye-lz",
            "compress.konami-mugenborg-lz",
            "compress.in2games-lzss",
            "compress.shinen-lzss",
            "compress.visual-impact-rnc2",
            "compress.helixe-bitmask-rle",
            "compress.razorback-pucrunch",
            "compress.mobius-lz12",
            "compress.silicon-dreams-rle",
            "compress.tose-70",
            "compress.hudson-80",
            "compress.majesco-nibble-rle",
            "compress.metro3d-rle",
            "compress.mobius-rle",
            "compress.eighting-lz",
            "compress.stellvia-f2",
            "compress.av-chas",
            "compress.spd1-rle",
            "compress.youkaidou-lzss",
            "compress.takara-dpcm",
            "compress.tonkinhouse-lz",
            "compress.konami-lzff",
            "compress.tdk-be24-lz",
            "compress.banpresto-fc-lz",
            "compress.shinen-lzsh",
            "compress.mobius-lz",
            "compress.refpack",
            "compress.raylight-pucrunch",
            "compress.griptonite-lzrle",
            "compress.raw-lh5",
            "compress.will-pack",
            "compress.ff6-lzss",
            "compress.tose-mdtp",
            "compress.artoon-be24-lzss",
            "compress.zlib-notrailer",
            "compress.vanguard-lzss",
            "compress.konami-kce-lz",
            "compress.konami-kce-lz4",
            "compress.ns-lz",
            "compress.capcom-rmf-lz",
            "compress.griptonite-lzrle-v1",
            "compress.pocket-aplib",
            "compress.webfoot-lz",
            "compress.camelot-lz",
            "compress.pucrunch",
            "compress.alphadream-lz",
            "compress.visual-impact-lz87",
            "compress.gzip",
            "compress.zlib",
            // Legacy CLI codecs
            "hudson-lz",
            "konami-dict",
            "shinen-mode7",
        ];

        for codec in lossless_codecs {
            let encoded = encode_compressed_slice(codec, &payload)
                .unwrap_or_else(|e| panic!("encode_compressed_slice({codec}) failed: {e}"));
            let decoded = decode_compressed_slice(codec, &encoded)
                .unwrap_or_else(|e| panic!("decode_compressed_slice({codec}) failed: {e}"));
            assert_eq!(
                decoded, payload,
                "round-trip mismatch for codec {codec}"
            );
        }

        // 13-bit u16-LE dictionary payload (valid code range 0x0000..=0x1FFE).
        let mut dict13_payload = Vec::with_capacity(256);
        for i in 0..128u16 {
            let code = (i * 53) % 0x1FFE;
            dict13_payload.extend_from_slice(&code.to_le_bytes());
        }
        let dict13_enc = encode_compressed_slice("compress.namco-dict13", &dict13_payload)
            .expect("encode compress.namco-dict13");
        let dict13_dec = decode_compressed_slice("compress.namco-dict13", &dict13_enc)
            .expect("decode compress.namco-dict13");
        assert_eq!(dict13_dec, dict13_payload);

        // SRW affine 12-byte slot update records: [tick_lo, tick_hi (<=0x07FF), slot (0..=63), carry, m0..m7].
        let mut srw_payload = Vec::with_capacity(12 * 8);
        for i in 0..8u16 {
            srw_payload.extend_from_slice(&(i * 4).to_le_bytes());
            srw_payload.push((i % 16) as u8);
            srw_payload.push(0);
            srw_payload.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x00, 0x00, (i as u8), 0x01]);
        }
        let srw_enc = encode_compressed_slice("compress.srw-affine", &srw_payload)
            .expect("encode compress.srw-affine");
        let srw_dec = decode_compressed_slice("compress.srw-affine", &srw_enc)
            .expect("decode compress.srw-affine");
        assert_eq!(srw_dec, srw_payload);

        // Lossy 4-bit DPCM codec: verify encode -> decode produces valid same-length PCM output.
        let dpcm_enc = encode_compressed_slice("audio.exient-dpcm4", &payload)
            .expect("encode audio.exient-dpcm4");
        let dpcm_dec = decode_compressed_slice("audio.exient-dpcm4", &dpcm_enc)
            .expect("decode audio.exient-dpcm4");
        assert_eq!(dpcm_dec.len(), payload.len());

        // Decode-only codecs must return a clear decode-only error on encode.
        for decode_only in ["compress.rfx-rar20", "compress.eurocom-edl"] {
            let err = encode_compressed_slice(decode_only, &payload)
                .expect_err(&format!("{decode_only} should be decode-only"));
            assert!(
                err.contains("decode-only"),
                "expected decode-only error for {decode_only}, got: {err}"
            );
        }

        // Edge-case payloads across ALL 83+3 encoders: if encode returns Ok(enc),
        // decode_compressed_slice(&enc) MUST return Ok and match!
        let mut prng_256 = Vec::with_capacity(256);
        let mut state: u32 = 0x1234_5678;
        for _ in 0..256 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            prng_256.push((state & 0xFF) as u8);
        }
        let edge_cases: [(&str, &[u8]); 4] = [
            ("empty", &[]),
            ("single_byte", &[0x42u8]),
            ("zeros_64", &[0x00u8; 64]),
            ("incompressible_256", &prng_256),
        ];

        for (label, edge) in edge_cases {
            for codec in lossless_codecs
                .iter()
                .copied()
                .chain(["compress.namco-dict13", "compress.srw-affine"])
            {
                if let Ok(enc) = encode_compressed_slice(codec, edge) {
                    let dec = decode_compressed_slice(codec, &enc).unwrap_or_else(|e| {
                        panic!(
                            "edge case {label:?} ({}B): encode({codec}) returned Ok({}B) but decode failed: {e}",
                            edge.len(),
                            enc.len()
                        )
                    });
                    assert_eq!(
                        dec, edge,
                        "edge case {label:?} round-trip mismatch for codec {codec}"
                    );
                }
            }
            if let Ok(enc) = encode_compressed_slice("audio.exient-dpcm4", edge) {
                let dec = decode_compressed_slice("audio.exient-dpcm4", &enc).unwrap_or_else(|e| {
                    panic!(
                        "edge case {label:?}: encode(audio.exient-dpcm4) returned Ok({}B) but decode failed: {e}",
                        enc.len()
                    )
                });
                let expected_len = (edge.len() + 1) & !1;
                assert_eq!(
                    dec.len(),
                    expected_len,
                    "edge case {label:?} length mismatch for audio.exient-dpcm4"
                );
            }
        }

        // Explicitly verify previously broken edge cases round-trip cleanly.
        let h80_enc = encode_compressed_slice("compress.hudson-80", &[0x00u8; 64])
            .expect("hudson-80 should encode 64 zeros");
        assert_eq!(
            decode_compressed_slice("compress.hudson-80", &h80_enc).expect("hudson-80 decode"),
            vec![0x00u8; 64]
        );
        let takara_enc = encode_compressed_slice("compress.takara-dpcm", &[0x42u8])
            .expect("takara-dpcm should encode 1 byte");
        assert_eq!(
            decode_compressed_slice("compress.takara-dpcm", &takara_enc)
                .expect("takara-dpcm decode"),
            vec![0x42u8]
        );
    }

    #[test]
    fn decode_raw_audio_slice_supports_pcm8_u8_and_rejects_short_headers() {
        let wav = decode_raw_audio_slice("pcm8-u8", 13_379, &[0x80, 0x00, 0xFF])
            .expect("decode pcm8-u8");
        assert!(wav.len() >= 44 + 6);
        let s0 = i16::from_le_bytes([wav[44], wav[45]]);
        let s1 = i16::from_le_bytes([wav[46], wav[47]]);
        let s2 = i16::from_le_bytes([wav[48], wav[49]]);
        assert_eq!(s0, 0);
        assert_eq!(s1, i16::MIN);
        assert_eq!(s2, 127 << 8);

        assert!(extract_pcm8_sample_payload("audio.ead-sma-sample", &[0u8; 16]).is_err());
        assert!(extract_pcm8_sample_payload("audio.musyx-sample", &[0u8; 16]).is_err());
        assert!(extract_pcm8_sample_payload("audio.hudson-jp-sample", &[0u8; 6]).is_err());
        assert!(extract_pcm8_sample_payload("audio.hudson-jp-sample", &[0u8; 7]).is_ok());
    }

    #[test]
    fn export_structured_wave8_12_studio_and_audio_formats() {
        let mut rom = vec![0xFFu8; 0x10000];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"STRUCTEXPORT");
        rom[0xAC..0xB0].copy_from_slice(b"STEX");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        let mut entries = Vec::new();

        // 1. studio.ns-pack at 0x200
        let ns_plain = b"hello from ns-pack structured export! hello from ns-pack structured export!".to_vec();
        let ns_comp = gba_compress::encode_ns_lz(&ns_plain).expect("encode ns-lz");
        let mut raw_name = [0xFFu8; 16];
        raw_name[..10].copy_from_slice(b"title.bin\0");
        let ns_pack = gba_rom::formats::ns_pack::NsPack {
            flags: 2,
            raw_name,
            name: "title.bin".to_string(),
            compressed: ns_comp,
            decoded: ns_plain.clone(),
            consumed_len: 0,
        };
        let ns_bytes = ns_pack.to_bytes();
        let ns_off = 0x200usize;
        rom[ns_off..ns_off + ns_bytes.len()].copy_from_slice(&ns_bytes);
        entries.push(AssetEntry {
            id: "ns_title".to_string(),
            path: None,
            offset: Some(ns_off as u64),
            lba: None,
            size: ns_bytes.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&ns_bytes)),
            status: AssetStatus::Identified,
            format_id: Some("studio.ns-pack".to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });

        // 2. studio.chunsoft-siro-at4p (SIRO + AT4P) at 0x400
        let at4p_plain = vec![0x33u8; 128];
        let at4p_raw = gba_compress::encode_at4p(&at4p_plain).expect("encode at4p");
        let siro_off = 0x400usize;
        let mut siro_bytes = Vec::with_capacity(16 + at4p_raw.len());
        siro_bytes.extend_from_slice(b"SIRO");
        siro_bytes.extend_from_slice(&0x0000_0010u32.to_le_bytes());
        siro_bytes.extend_from_slice(&0x0000_0000u32.to_le_bytes());
        siro_bytes.extend_from_slice(&0x0000_0000u32.to_le_bytes());
        siro_bytes.extend_from_slice(&at4p_raw);
        rom[siro_off..siro_off + siro_bytes.len()].copy_from_slice(&siro_bytes);
        entries.push(AssetEntry {
            id: "siro_asset".to_string(),
            path: None,
            offset: Some(siro_off as u64),
            lba: None,
            size: siro_bytes.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&siro_bytes)),
            status: AssetStatus::Identified,
            format_id: Some("studio.chunsoft-siro-at4p".to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });

        // 3. studio.vv-headered-bank at 0x800 (8 entries spanning >= 4096 bytes)
        let vv_off = 0x800usize;
        let table_off = 0x20u32;
        let mut offsets = Vec::new();
        let mut cur = table_off + 9 * 4;
        for i in 0..8u32 {
            offsets.push(cur);
            cur += 512 + (i % 3) * 64;
        }
        offsets.push(cur);
        let mut vv_bytes = vec![0u8; cur as usize];
        vv_bytes[0..4].copy_from_slice(&table_off.to_le_bytes());
        vv_bytes[4..8].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        vv_bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        for (i, &o) in offsets.iter().enumerate() {
            let p = table_off as usize + i * 4;
            vv_bytes[p..p + 4].copy_from_slice(&o.to_le_bytes());
        }
        for i in 0..8 {
            let s = offsets[i] as usize;
            let e = offsets[i + 1] as usize;
            vv_bytes[s..e].fill((0xA0 + i) as u8);
        }
        rom[vv_off..vv_off + vv_bytes.len()].copy_from_slice(&vv_bytes);
        entries.push(AssetEntry {
            id: "vv_bank".to_string(),
            path: None,
            offset: Some(vv_off as u64),
            lba: None,
            size: vv_bytes.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&vv_bytes)),
            status: AssetStatus::Identified,
            format_id: Some("studio.vv-headered-bank".to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });

        // 4. studio.dimps-bg at 0x2000 (2x2 tiles, 4bpp, 16-color palette)
        let bg_off = 0x2000usize;
        let pal_bytes = vec![0x1Fu8; 32]; // 16 colors
        let tiles_bytes = vec![0x11u8; 32 * 4]; // 4 tiles
        let mut tilemap_bytes = Vec::new();
        for t in 0..4u16 {
            tilemap_bytes.extend_from_slice(&t.to_le_bytes());
        }
        let pal_ptr = ROM_BUS_BASE + bg_off as u32;
        let tiles_ptr = pal_ptr + pal_bytes.len() as u32;
        let map_ptr = tiles_ptr + tiles_bytes.len() as u32;
        let mut bg_bytes = Vec::new();
        bg_bytes.extend_from_slice(&pal_bytes);
        bg_bytes.extend_from_slice(&tiles_bytes);
        bg_bytes.extend_from_slice(&tilemap_bytes);
        let desc = gba_rom::formats::dimps_stage::DimpsBgDesc {
            tiles_ptr,
            map_ptr,
            pal_ptr,
            tiles_sz: tiles_bytes.len() as u32,
            w_tiles: 2,
            h_tiles: 2,
            pal_cnt: 16,
            pal_off: 0,
            flags: 0,
        };
        bg_bytes.extend_from_slice(&desc.to_bytes());
        rom[bg_off..bg_off + bg_bytes.len()].copy_from_slice(&bg_bytes);
        entries.push(AssetEntry {
            id: "dimps_title_bg".to_string(),
            path: None,
            offset: Some(bg_off as u64),
            lba: None,
            size: bg_bytes.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&bg_bytes)),
            status: AssetStatus::Identified,
            format_id: Some("studio.dimps-bg".to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });

        // 5. audio.gax-sample (raw PCM8) and audio.ead-sma-sample (16B header + PCM8)
        let gax_off = 0x3000usize;
        let gax_pcm: Vec<u8> = (0..128u8).map(|i| i.wrapping_mul(3)).collect();
        rom[gax_off..gax_off + gax_pcm.len()].copy_from_slice(&gax_pcm);
        entries.push(AssetEntry {
            id: "gax_sfx".to_string(),
            path: None,
            offset: Some(gax_off as u64),
            lba: None,
            size: gax_pcm.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&gax_pcm)),
            status: AssetStatus::Identified,
            format_id: Some("audio.gax-sample".to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });

        let ead_off = 0x3200usize;
        let mut ead_slice = vec![0u8; 16 + 128];
        ead_slice[0..4].copy_from_slice(&128u32.to_le_bytes());
        ead_slice[4..8].copy_from_slice(&16_000u32.to_le_bytes());
        for (i, b) in ead_slice[16..].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(5);
        }
        rom[ead_off..ead_off + ead_slice.len()].copy_from_slice(&ead_slice);
        entries.push(AssetEntry {
            id: "ead_voice".to_string(),
            path: None,
            offset: Some(ead_off as u64),
            lba: None,
            size: ead_slice.len() as u64,
            reserved_capacity: None,
            sha256: Some(sha256_hex(&ead_slice)),
            status: AssetStatus::Identified,
            format_id: Some("audio.ead-sma-sample".to_string()),
            entropy: None,
            code_refs: Vec::new(),
            references: Vec::new(),
            mapping: None,
            verified: Some(true),
        });

        let map = AssetMap {
            schema: ASSET_MAP_SCHEMA.to_string(),
            schema_version: 1,
            kit: ASSET_MAP_KIT.to_string(),
            media: MediaDescriptor {
                kind: MediaKind::FlatRom,
                total_bytes: Some(rom.len() as u64),
                file_count: None,
                fingerprint: MediaFingerprint {
                    rom_sha256: Some(sha256_hex(&rom)),
                    ..MediaFingerprint::default()
                },
            },
            shared: None,
            free_space: Vec::new(),
            entries,
        };

        let out_dir = std::env::temp_dir().join(format!(
            "gbakit_struct_export_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&out_dir);
        let rep = export_assets_with_map(&rom, &map, &out_dir, true).expect("structured export");
        assert_eq!(rep.exported_entries, 6);

        // Verify ns-pack decompressed payload + manifest
        assert_eq!(
            fs::read(out_dir.join("ns_title/title.bin.bin")).unwrap(),
            ns_plain
        );
        assert!(out_dir.join("ns_title/manifest.json").exists());

        // Verify chunsoft-siro-at4p decompressed payload + manifest
        assert_eq!(
            fs::read(out_dir.join("siro_asset/payload.bin")).unwrap(),
            at4p_plain
        );
        assert!(out_dir.join("siro_asset/manifest.json").exists());

        // Verify vv-headered-bank 8 extracted members + manifest
        assert_eq!(
            fs::read(out_dir.join("vv_bank/entry_0000.bin")).unwrap().len(),
            512
        );
        assert_eq!(
            fs::read(out_dir.join("vv_bank/entry_0007.bin")).unwrap()[0],
            0xA7
        );
        assert!(out_dir.join("vv_bank/manifest.json").exists());

        // Verify dimps-bg PNG + JSON metadata
        let bg_png = fs::read(out_dir.join("dimps_title_bg.png")).unwrap();
        assert_eq!(&bg_png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(out_dir.join("dimps_title_bg.json").exists());

        // Verify audio WAV exports
        let gax_wav = fs::read(out_dir.join("gax_sfx.wav")).unwrap();
        assert_eq!(&gax_wav[0..4], b"RIFF");
        assert_eq!(&gax_wav[8..12], b"WAVE");
        let ead_wav = fs::read(out_dir.join("ead_voice.wav")).unwrap();
        assert_eq!(&ead_wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes([ead_wav[24], ead_wav[25], ead_wav[26], ead_wav[27]]), 16_000);

        let _ = fs::remove_dir_all(&out_dir);
    }
}
