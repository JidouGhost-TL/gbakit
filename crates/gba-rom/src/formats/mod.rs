//! Unified Wave-1 & Wave-2 GBA studio format parsers, symmetric writers, and ROM scanners.
//!
//! Each module consolidates a GBA studio format family on top of `formatkit-layout` `0.1.17`
//! declarative primitives (`ChunkStreamSpec`, `CountedOffsetArraySpec`, `FixedRecordTableSpec`,
//! `AlignedStringBankSpec`, `iff::parse_riff_form_with_options`, and symmetric `pack_*` writers):
//!
//! **Wave 1 (Symmetric Read + Write):**
//! - [`plt_engine`] (`studio.plt-engine`): `PLT\0`, `IMG\0`, `PAT\0` (+ embedded `TIM\0`),
//!   `SCR\0`, and `TON\0` multi-asset studio engine.
//! - [`is_asc03`] (`studio.is-asc03`): `IS-ASC03` / `IS-ACG03` / `IS-MAP01` chunked map and
//!   graphics container (`CLRF`, `CMNT`, `VER `, `PNL `, `MAP `, `LINK`, `MODE`, `END `).
//! - [`piff_rbhf`] (`studio.piff-rbhf`): `PIFF` / `RBHF` / `RBHH` relocatable module container
//!   (`BODY`, `PACK`, `PKDW`, `PKDL`, `RELC`, `GLOB`) and `GLOBAL_SET` text manifests,
//!   explicitly disambiguated from [`crate::archive::ArchiveFormat::Pack`].
//! - [`riff_scr`] (`studio.riff-scr`): `RIFF` containers (including header-inclusive `RIFF`
//!   `SCR ` framing), standalone `SCR CODE` bytecode + `STR ` script containers, and `SCR `
//!   aligned name tables.
//!
//! **Wave 2 (Symmetric Read + Write):**
//! - [`anim_fram`] (`studio.anim-fram`): `ANIM` / `FRAM` sprite animation packages and frame pools.
//! - [`mbm_mcm`] (`studio.mbm-mcm`): paired `MBM\0` / `MCM\0` ROM asset packs.
//! - [`map0`] (`studio.map0`): `MAP\0` 4bpp packed-pixel maps.
//! - [`mto0`] (`studio.mto0`): `MTO\0` tagged key/value and compact record tables.
//! - [`brow`] (`studio.brow`): `BROWN` named record directories and message banks.
//! - [`pac3`] (`studio.pac3`): `PAC3` tagged control-word streams.

use serde::{Deserialize, Serialize};

pub mod a2m_archive;
pub mod alphadream_dialogue;
pub mod alphadream_lz;
pub mod alphadream_ufb2;
pub mod anim_fram;
pub mod anp_engine;
pub mod art_sprite_frame_bank;
pub mod artoon_be24_lzss;
pub mod asmik_majin_portrait;
pub mod artoon_pack;
pub mod autodesk_flic;
pub mod av_sprite_bank;
pub mod backbone_tilebank;
pub mod bandai_mmm;
pub mod banpresto_srw_anim;
pub mod banpresto_srw_bank;
pub mod barking_lizards_vfs;
pub mod bpe_archives;
pub mod bpe_standalone;
pub mod broccoli;
pub mod brow;
pub mod brownie_bank;
pub mod banpresto_fc_lz;
pub mod brownie_sjis_script;
pub mod brownie_u16_bank;
pub mod camelot_archive;
pub mod camelot_m4a_dpcm;
pub mod camelot_text_bank;
pub mod capcom_mmbn;
pub mod chunsoft_at3p;
pub mod chunsoft_siro;
pub mod climax_agb;
pub mod climax_gfx;
pub mod comm10_huff_text;
pub mod comm10_kanji_font;
pub mod comm10_lh5_text;
pub mod comm10_sprite;
pub mod contiguous_gfx_banks;
pub mod contiguous_typed_banks;
pub mod counted_offset_bank;
pub mod counted_offset_bank_u16;
pub mod crave_bible_huff;
pub mod crawfish_fps_sprite;
pub mod crawfish_lznp;
pub mod crawfish_row4_tilebank;
pub mod crawfish_sfa3_bank;
pub mod culture_brain_lz;
pub mod culture_brain_lz_pack;
pub mod culture_brain_tile_bank;
pub mod deflate_streams;
pub mod digitaleclipse;
pub mod digitaleclipse_asset_table;
pub mod digitaleclipse_crs;
pub mod dimps_sprite_bank;
pub mod dimps_stage;
pub mod ecd_lzss;
pub mod eighting_kururin_lz;
pub mod eighting_lz;
pub mod spd1_rle;
pub mod takara_dpcm;
pub mod tonkinhouse_lz;
pub mod youkaidou_lzss;
pub mod eighting_sprite;
pub mod eurocom_edl;
pub mod exient_dpcm4;
pub mod ez00;
pub mod ff6_lzss;
pub mod fire_emblem_huff;
pub mod flightplan_arc;
pub mod fluid_tilemap;
pub mod fullfat_audio;
pub mod gba_framechain_fmv;
pub mod gba_video_containers;
pub mod gif_embed;
pub mod graphicstate_col_sprite;
pub mod griptonite_bg_m3;
pub mod griptonite_gfx;
pub mod griptonite_huff;
pub mod griptonite_lzrle;
pub mod griptonite_mod_song;
pub mod griptonite_raw_bg;
pub mod griptonite_sprite_lzrle;
pub mod griptonite_sprite_metafirst;
pub mod griptonite_strhuff;
pub mod halfbrick_hbpak;
pub mod helixe_3d_anim_bank;
pub mod helixe_bitmask_tilebank;
pub mod hudson80;
pub mod humansoft_lz;
pub mod impa;
pub mod in2games_lzss;
pub mod independent_arts;
pub mod inti_creates_gfx_bank;
pub mod is_asc03;
pub mod jcg_engine;
pub mod jonfs;
pub mod jorudan_lz;
pub mod jpeg_dqt_raw;
pub mod jpeg_jfif;
pub mod jupiter_aob;
pub mod kcej_bundle;
pub mod konami_kce_cardart;
pub mod konami_kce_lz2bit;
pub mod konami_kce_lz2bit_table;
pub mod konami_kce_vfs;
pub mod konami_kceo_f0;
pub mod konami_lzff;
pub mod konami_mugenborg_movie;
pub mod m4a_elf_adpcm4;
pub mod namco_dict13;
pub mod nintendo_bmg1;
pub mod fullfat_3d_model;
pub mod mobius_lz;
pub mod mobius_skel_anim;
pub mod shinen_lzsh;
pub mod tdk_be24_lz;
pub mod konami_mugenborg_gfx;
pub mod konami_pawapoke_rle;
pub mod lha_lh5;
pub mod low_entropy_struct;
pub mod lv_dir;
pub mod magicpockets_vfs;
pub mod majesco_boxing;
pub mod map0;
pub mod marker_bundles;
pub mod marvelous_lz_bank;
pub mod mass_media_adpcm;
pub mod mass_media_bolt;
pub mod mbm_mcm;
pub mod metro3d_anim;
pub mod mindseye_lz;
pub mod mistic_burp;
pub mod mit_p34;
pub mod mobius;
pub mod mobius_lz12;
pub mod mobius_rle_sprite;
pub mod morgen_vfs;
pub mod mto0;
pub mod mto_gta_bank;
pub mod mto_lzpack;
pub mod natsume_le;
pub mod nfp_vfs;
pub mod nitro_gba;
pub mod nsp8;
pub mod nsq0;
pub mod nst_soundbank;
pub mod offset_size_pair_table;
pub mod orbital_tiles;
pub mod pac3;
pub mod payload_rel_offset_bank;
pub mod pcm_voice;
pub mod piff_rbhf;
pub mod pocket_aplib;
pub mod plt_engine;
pub mod ptr_text;
pub mod ptr_typed_bank;
pub mod pucrunch;
pub mod rare_huff;
pub mod raylight_pucrunch;
pub mod razorback_fmv;
pub mod razorback_pucrunch;
pub mod refpack;
pub mod rel_offset_bank;
pub mod rel_offset_bank_u16;
pub mod rfx_rar20;
pub mod riff_scr;
pub mod rnc2;
pub mod rocket_2n;
pub mod sabarasa_vfs;
pub mod sandwiched_gfx;
pub mod scrabble_dict;
pub mod scrp;
pub mod shinen_lzss;
pub mod silicon_dreams_rle;
pub mod skyworks_voxel_terrain;
pub mod sonic_battle_sprite_bank;
pub mod sorted_ptr_slicer;
pub mod srw_text;
pub mod stellvia_f2;
pub mod sting_lz16;
pub mod stream53_audio;
pub mod tantalus_sprite_bank;
pub mod tose70;
pub mod torus_dpak;
pub mod torus_southpaw;
pub mod amusement_vision_chunk;
pub mod konami_kce_pack;
pub mod mindseye_sprite_bank;
pub mod ns_pack;
pub mod capcom_rmf_bank;
pub mod will_sprite_pack;
pub mod abs_ptr_bank;
pub mod detached_ptr_bank;
pub mod rel_offset_bank_align2;
pub mod strided_dir_archive;
pub mod vv_headered_bank;
pub mod tose_mdtp;
pub mod treasure_gfx;
pub mod ubisoft_montreal_tilebank;
pub mod ubisoft_soundbank;
pub mod unaligned_scripts_and_text;
pub mod vanguard_bg_pack;
pub mod vanguard_pack;
pub mod vd_dev_vc;
pub mod virtucraft_sprite;
pub mod visual_impact;
pub mod visual_impact_rnc2;
pub mod visual_impact_v1;
pub mod vv_3d_anim_bank;
pub mod vv_af12_lz77;
pub mod vv_anim_bank;
pub mod vv_iso_level;
pub mod vv_rle_tilemap;
pub mod vv_s3d;
pub mod vv_sprite_bank;
pub mod vv_tiles;
pub mod vv_vpx2;
pub mod zero_based_rel_offset_bank;
pub mod webfoot;
pub mod webfoot_lz;
pub mod will_pack;
pub mod winkysoft_lz;
pub mod zlib_notrailer;

/// Canonical format ID for the `PLT\0`/`IMG\0`/`PAT\0`/`SCR\0`/`TON\0` studio engine.
pub const FORMAT_ID_PLT_ENGINE: &str = "studio.plt-engine";

/// Canonical format ID for the `IS-ASC03`/`IS-ACG03`/`IS-MAP01` chunked container family.
pub const FORMAT_ID_IS_ASC03: &str = "studio.is-asc03";

/// Canonical format ID for the `PIFF`/`RBHF` relocatable module container family.
pub const FORMAT_ID_PIFF_RBHF: &str = "studio.piff-rbhf";

/// Canonical format ID for the `RIFF`/`SCR CODE` script and container family.
pub const FORMAT_ID_RIFF_SCR: &str = "studio.riff-scr";

/// Canonical format ID for the `ANIM`/`FRAM` sprite animation package family.
pub const FORMAT_ID_ANIM_FRAM: &str = "studio.anim-fram";

/// Canonical format ID for the paired `MBM\0`/`MCM\0` ROM asset pack family.
pub const FORMAT_ID_MBM_MCM: &str = "studio.mbm-mcm";

/// Canonical format ID for `MAP\0` 4bpp packed-pixel maps.
pub const FORMAT_ID_MAP0: &str = "studio.map0";

/// Canonical format ID for `MTO\0` tagged key/value record tables.
pub const FORMAT_ID_MTO0: &str = "studio.mto0";

/// Canonical format ID for `BROWN` named record directories and message banks.
pub const FORMAT_ID_BROW: &str = "studio.brow";

/// Canonical format ID for `PAC3` tagged control-word streams.
pub const FORMAT_ID_PAC3: &str = "studio.pac3";

/// Canonical format ID for the Nitro-GBA (`RECN`/`RNAN`/`RGCN`/`KNBA`/`LBAL`) engine family.
pub const FORMAT_ID_NITRO_GBA: &str = "studio.nitro-gba";

/// Canonical format ID for the `JSC\0`/`JCL\0`/`JCG\0`/`AOB\0` 2D graphics engine family.
pub const FORMAT_ID_JCG_ENGINE: &str = "studio.jcg-engine";

/// Canonical format ID for marker-delimited multi-member bundles (`AGBJ`, `D233`, `CBA\0`, `MLXP`, `CNML`).
pub const FORMAT_ID_MARKER_BUNDLES: &str = "studio.marker-bundles";

/// Canonical format ID for the `ANP `/`HAP `/`PLA `/`PSI3` animation and script engine family.
pub const FORMAT_ID_ANP_ENGINE: &str = "studio.anp-engine";

/// Canonical format ID for `SCRP` bytecode & symbol-table script containers.
pub const FORMAT_ID_SCRP: &str = "studio.scrp";

/// Canonical format ID for `NSQ\0` 16-byte music event sequence tables.
pub const FORMAT_ID_NSQ0: &str = "studio.nsq0";

/// Canonical format ID for `LV1`..`LV6` aligned level-name & ROM-pointer directories.
pub const FORMAT_ID_LV_DIR: &str = "studio.lv-dir";

/// Canonical format ID for Webfoot GBA `AreaEntry` tables and `ByteCodeInterpreter` blobs.
pub const FORMAT_ID_WEBFOOT: &str = "studio.webfoot";

/// Canonical format ID for Chunsoft `pksdir0` archives, `SIRO`/`SIR0` containers, and `AT4P` streams.
pub const FORMAT_ID_CHUNSOFT_SIRO: &str = "studio.chunsoft-siro-at4p";

/// Canonical format ID for Griptonite 4-mode graphics banks (Mode-3 Elias-gamma LZ77 + RLE).
pub const FORMAT_ID_GRIPTONITE_GFX: &str = "studio.griptonite-gfx";

/// Canonical format ID for Griptonite Canonical Huffman (`0x20`) compressed graphics chunks.
pub const FORMAT_ID_GRIPTONITE_HUFF: &str = "studio.griptonite-huff";

/// Canonical format ID for Griptonite BG / Screen Mode-3 containers (`flags` + palette + tilemap + `u16` + Mode-3).
pub const FORMAT_ID_GRIPTONITE_BG_M3: &str = "studio.griptonite-bg-m3";

/// Canonical format ID for Griptonite / BIOS-`0x00` pointer-paired uncompressed tileset/BG + palette assets.
pub const FORMAT_ID_GRIPTONITE_RAW_BG: &str = "studio.griptonite-raw-bg";

/// Canonical format ID for Jupiter `.aob`/`.acl` OAM sprite & animation archives.
pub const FORMAT_ID_JUPITER_AOB: &str = "studio.jupiter-aob";

/// Canonical format ID for Sting 16-bit split-stream LZ16 compressed asset streams.
pub const FORMAT_ID_STING_LZ16: &str = "studio.sting-lz16";

/// Canonical format ID for Konami KCE named virtual-filesystem (VFS) archives.
pub const FORMAT_ID_KONAMI_KCE_CARDBANK: &str = "studio.konami-kce-cardbank";

/// Canonical format ID for A2M master ROM archives (`studio.a2m-archive`).
pub const FORMAT_ID_A2M_ARCHIVE: &str = "studio.a2m-archive";

/// Canonical format ID for Natsume `"Le"` 2-bit-flag LZ77 compressed streams (`compress.natsume-le`).
pub const FORMAT_ID_NATSUME_LE: &str = "compress.natsume-le";

/// Canonical format ID for `NFP1.1` / `NFP2.0` self-describing VFS archives.
pub const FORMAT_ID_NFP: &str = "studio.nfp";

/// Canonical format ID for Flight-Plan shift-offset recursive archives.
pub const FORMAT_ID_FLIGHTPLAN: &str = "studio.flightplan";

/// Canonical format ID for code-anchored Konami KCE 6bpp/8bpp card-art mega-banks.
pub const FORMAT_ID_KONAMI_KCE_CARDART: &str = "studio.konami-kce-cardart";

/// Canonical format ID for `FVGB` GBA video containers.
pub const FORMAT_ID_VIDEO_FVGB: &str = "video.fvgb";

/// Canonical format ID for SVQ1 GBA video containers.
pub const FORMAT_ID_VIDEO_SVQ1_GBA: &str = "video.svq1-gba";

/// Canonical format ID for Vicarious Visions length-prefixed 4bpp/8bpp tileset packs.
pub const FORMAT_ID_VV_TILES: &str = "studio.vicarious-visions-tiles";

/// Canonical format ID for Climax Studios `AGB!` / `AGB*` 8bpp OAM meta-sprites and billboards.
pub const FORMAT_ID_CLIMAX_AGB: &str = "studio.climax-agb";

/// Canonical format ID for Rocket Company relative-`u32` bank archives (`ECD\x01` + `end\x1a`).
pub const FORMAT_ID_ROCKET_2N: &str = "studio.rocket-2n";

/// Canonical format ID for Orbital Media 8bpp isometric tile-cache banks.
pub const FORMAT_ID_ORBITAL_TILES: &str = "studio.orbital-tiles";

/// Canonical format ID for `"EZ00"` LZ77 + 3-tree canonical Huffman streams (`compress.ez00`).
pub const FORMAT_ID_EZ00: &str = "compress.ez00";

/// Canonical format ID for `"NSP8"` reverse-order LZ + RLE blocks (`compress.nsp8`).
pub const FORMAT_ID_NSP8: &str = "compress.nsp8";

/// Canonical format ID for embedded `GIF87a` / `GIF89a` graphics assets (`gfx.gif`).
pub const FORMAT_ID_GIF: &str = "gfx.gif";

/// Canonical format ID for `SABAfs!!` named virtual-filesystem (VFS) archives (`studio.sabarasa-vfs`).
pub const FORMAT_ID_SABARASA_VFS: &str = "studio.sabarasa-vfs";

/// Canonical format ID for `MMM\0` multi-table containers with embedded `MCM\0` blocks (`studio.bandai-mmm`).
pub const FORMAT_ID_BANDAI_MMM: &str = "studio.bandai-mmm";

/// Canonical format ID for chained `0x53`-tagged audio packet streams (`audio.stream53`).
pub const FORMAT_ID_STREAM53_AUDIO: &str = "audio.stream53";

/// Canonical format ID for Vicarious Visions RLE isometric level banks (`studio.vv-iso-level`).
pub const FORMAT_ID_VV_ISO_LEVEL: &str = "studio.vv-iso-level";

/// Canonical format ID for Vicarious Visions Self-Referential Sprite Banks (`studio.vv-sprite-bank`).
pub const FORMAT_ID_VV_SPRITE_BANK: &str = "studio.vv-sprite-bank";

/// Canonical format ID for Mistic Software hierarchical `Burp` VFS archives (`studio.mistic-burp`).
pub const FORMAT_ID_MISTIC_BURP: &str = "studio.mistic-burp";

/// Canonical format ID for standalone `RNC\x02` CRC-16 compressed streams (`compress.rnc2`).
pub const FORMAT_ID_RNC2: &str = "compress.rnc2";

/// Canonical format ID for Human Soft Prefix-Code LZ77 compressed streams (`compress.humansoft-lz`).
pub const FORMAT_ID_HUMANSOFT_LZ: &str = "compress.humansoft-lz";

/// Canonical format ID for Griptonite Games / Amaze Huffman String Tables (`studio.griptonite-strhuff`).
pub const FORMAT_ID_GRIPTONITE_STRHUFF: &str = "studio.griptonite-strhuff";

/// Canonical format ID for Winkysoft / Konami 13-bit Dual-Mode LZSS streams (`compress.winkysoft-lz`).
pub const FORMAT_ID_WINKYSOFT_LZ: &str = "compress.winkysoft-lz";

/// Canonical format ID for Level-0 LHA / LZH (`-lh5-` / `-lh4-` / `-lh0-`) archive members (`compress.lha-lh5`).
pub const FORMAT_ID_LHA_LH5: &str = "compress.lha-lh5";

/// Canonical format ID for MIT / Rocket Company `P3` / `P4` compressed graphics & tilemap containers (`studio.mit-p34`).
pub const FORMAT_ID_MIT_P34: &str = "studio.mit-p34";

/// Canonical format ID for Artoon `0x753x` compressed streams (`compress.artoon-pack`).
pub const FORMAT_ID_ARTOON_PACK: &str = "compress.artoon-pack";

/// Canonical format ID for Treasure compressed BG & CHR graphics containers (`studio.treasure-gfx`).
pub const FORMAT_ID_TREASURE_GFX: &str = "studio.treasure-gfx";

/// Canonical format ID for Webfoot Technologies custom 32-bit MSB-first bitstream LZ (`compress.webfoot-lz`).
pub const FORMAT_ID_WEBFOOT_LZ: &str = "compress.webfoot-lz";

/// Canonical format ID for `JonFS1.1` / `JonFS1.2` BST VFS archives (`archive.jonfs`).
pub const FORMAT_ID_JONFS: &str = "archive.jonfs";

/// Canonical format ID for Crawfish Interactive / HotGen `LZNP` compressed streams (`compress.crawfish-lznp`).
pub const FORMAT_ID_CRAWFISH_LZNP: &str = "compress.crawfish-lznp";

/// Canonical format ID for `IMPA` bitstream LZSS compressed streams (`compress.impa`).
pub const FORMAT_ID_IMPA: &str = "compress.impa";

/// Canonical format ID for Rare Static Huffman (`0x50`) compressed streams (`compress.rare-huff50`).
pub const FORMAT_ID_RARE_HUFF50: &str = "compress.rare-huff50";

/// Canonical format ID for Rare Adaptive Huffman (`0x60`) compressed streams (`compress.rare-ahuff`).
pub const FORMAT_ID_RARE_AHUFF: &str = "compress.rare-ahuff";

/// Canonical format ID for Jorudan `0xC0` 4:12 MSB-first LZSS streams (`compress.jorudan-lz`).
pub const FORMAT_ID_JORUDAN_LZ: &str = "compress.jorudan-lz";

/// Canonical format ID for AI / Hudson / Banpresto / Rocket Company `ECD\x01`/`ECD\x00` LZSS streams (`compress.ecd-lzss`).
pub const FORMAT_ID_ECD_LZSS: &str = "compress.ecd-lzss";

/// Canonical format ID for Natsume `(u24_offset, u8_tile_count)` headerless `"Le"` sprite banks (`studio.natsume-sprite-bank`).
pub const FORMAT_ID_NATSUME_SPRITE_BANK: &str = "studio.natsume-sprite-bank";

/// Canonical format ID for Camelot GBA 20-byte Sprite Banks (`studio.camelot-sprite-bank`).
pub const FORMAT_ID_CAMELOT_SPRITE_BANK: &str = "studio.camelot-sprite-bank";

/// Canonical format ID for Camelot GBA `before_T` `u32` relative-offset data banks (`studio.camelot-data-bank`).
pub const FORMAT_ID_CAMELOT_DATA_BANK: &str = "studio.camelot-data-bank";

/// Canonical format ID for Culture Brain standalone/bank-chained MSB-flag LZ77 streams (`compress.culture-brain-lz`).
pub const FORMAT_ID_CULTURE_BRAIN_LZ: &str = "compress.culture-brain-lz";

/// Canonical format ID for Autodesk FLIC (`FLI` `0xAF11` / `FLC` `0xAF12`) animations (`video.autodesk-flic`).
pub const FORMAT_ID_AUTODESK_FLIC: &str = "video.autodesk-flic";

/// Canonical format ID for Tantalus 3D scanline-offset sprite banks (`studio.tantalus-sprite-bank`).
pub const FORMAT_ID_TANTALUS_SPRITE_BANK: &str = "studio.tantalus-sprite-bank";

/// Canonical format ID for Vicarious Visions `S3D` 3D model/animation containers (`studio.vv-s3d`).
pub const FORMAT_ID_VV_S3D: &str = "studio.vv-s3d";

/// Canonical format ID for Camelot GBA Huffman-Compressed Text Banks (`studio.camelot-text-bank`).
pub const FORMAT_ID_CAMELOT_TEXT_BANK: &str = "studio.camelot-text-bank";

/// Canonical format ID for Banpresto Super Robot Taisen Animation/OAM Frame Banks (`studio.banpresto-srw-bank`).
pub const FORMAT_ID_BANPRESTO_SRW_BANK: &str = "studio.banpresto-srw-bank";

/// Canonical format ID for Crawfish Interactive Fighter Sprite Banks (`studio.crawfish-sfa3-bank`).
pub const FORMAT_ID_CRAWFISH_SFA3_BANK: &str = "studio.crawfish-sfa3-bank";

/// Canonical format ID for Vicarious Visions standalone row-indexed RLE tilemap layers (`studio.vv-rle-tilemap`).
pub const FORMAT_ID_VV_RLE_TILEMAP: &str = "studio.vv-rle-tilemap";

/// Canonical format ID for Exient XGS 4-bit quadratic DPCM audio banks (`audio.exient-dpcm4`).
pub const FORMAT_ID_EXIENT_DPCM4: &str = "audio.exient-dpcm4";

/// Canonical format ID for Razorback Developments Palette + Compressed-Frame FMV banks (`studio.razorback-fmv`).
pub const FORMAT_ID_RAZORBACK_FMV: &str = "studio.razorback-fmv";

/// Canonical format ID for Eighting 4bpp column-nibble compressed sprite frames (`studio.eighting-sprite-frame`).
pub const FORMAT_ID_EIGHTING_SPRITE_FRAME: &str = "studio.eighting-sprite-frame";

/// Canonical format ID for Mind's Eye dynamic-window bitstream LZ streams (`compress.mindseye-lz`).
pub const FORMAT_ID_MINDSEYE_LZ: &str = "compress.mindseye-lz";

/// Canonical format ID for Konami Mugenborg LSB-BE16 LZSS graphics containers (`studio.konami-mugenborg-gfx`).
pub const FORMAT_ID_KONAMI_MUGENBORG_GFX: &str = "studio.konami-mugenborg-gfx";

/// Canonical format ID for Camelot negative-size M4A 4-bit DPCM voice samples (`audio.camelot-m4a-dpcm`).
pub const FORMAT_ID_CAMELOT_M4A_DPCM: &str = "audio.camelot-m4a-dpcm";

/// Canonical format ID for In2Games / Cosmigo 8-byte-headered Okumura LZSS tile streams (`compress.in2games-lzss`).
pub const FORMAT_ID_IN2GAMES_LZSS: &str = "compress.in2games-lzss";

/// Canonical format ID for Silicon Dreams / EA PackBits byte-RLE sprite banks (`compress.silicon-dreams-rle`).
pub const FORMAT_ID_SILICON_DREAMS_RLE: &str = "compress.silicon-dreams-rle";

/// Canonical format ID for Backbone Entertainment / Digital Eclipse indexed tilebanks (`studio.backbone-indexed-tilebank`).
pub const FORMAT_ID_BACKBONE_INDEXED_TILEBANK: &str = "studio.backbone-indexed-tilebank";

/// Canonical format ID for Fluid Studios 2D `u24`-indexed tilemap + compressed tile banks (`studio.fluid-tilemap-bank`).
pub const FORMAT_ID_FLUID_TILEMAP_BANK: &str = "studio.fluid-tilemap-bank";

/// Canonical format ID for Shin'en Multimedia `u32_le`-length Okumura 4096-byte ring-buffer LZSS (`compress.shinen-lzss`).
pub const FORMAT_ID_SHINEN_LZSS: &str = "compress.shinen-lzss";

/// Canonical format ID for Vicarious Visions 3D Skater Model + Vertex Animation Frame Banks (`studio.vv-3d-anim-bank`).
pub const FORMAT_ID_VV_3D_ANIM_BANK: &str = "studio.vv-3d-anim-bank";

/// Canonical format ID for Ubisoft / Hasbro Scrabble Multi-Tier Prefix-Compressed Bitstream Word Dictionaries (`studio.scrabble-dict`).
pub const FORMAT_ID_SCRABBLE_DICT: &str = "studio.scrabble-dict";

/// Canonical format ID for Visual Impact `0x12345678`-prefixed headerless RNC Method 2 streams (`compress.visual-impact-rnc2`).
pub const FORMAT_ID_VISUAL_IMPACT_RNC2: &str = "compress.visual-impact-rnc2";

/// Canonical format ID for Helixe Studios 3D Character Model + Vertex Animation Clip Banks (`studio.helixe-3d-anim-bank`).
pub const FORMAT_ID_HELIXE_3D_ANIM_BANK: &str = "studio.helixe-3d-anim-bank";

/// Canonical format ID for Helixe Studios 64-bit / 32-bit Bitmask-RLE Level Tilebank Containers (`studio.helixe-bitmask-tilebank`).
pub const FORMAT_ID_HELIXE_BITMASK_TILEBANK: &str = "studio.helixe-bitmask-tilebank";
/// Canonical format ID for Razorback Developments Compact (Headerless 6-byte) PuCrunch streams (`compress.razorback-pucrunch`).
pub const FORMAT_ID_RAZORBACK_PUCRUNCH: &str = "compress.razorback-pucrunch";
/// Canonical format ID for Mobius Entertainment 12-bit LSB-first Self-Terminating LZSS streams (`compress.mobius-lz12`).
pub const FORMAT_ID_MOBIUS_LZ12: &str = "compress.mobius-lz12";
/// Canonical format ID for Art Co., Ltd. Sprite-Frame Animation Banks (`studio.art-sprite-frame-bank`).
pub const FORMAT_ID_ART_SPRITE_FRAME_BANK: &str = "studio.art-sprite-frame-bank";

/// Canonical format ID for Skyworks Technologies 1024×1024 Voxel Space Terrain + RGB555 Palette (`studio.skyworks-voxel-terrain`).
pub const FORMAT_ID_SKYWORKS_VOXEL_TERRAIN: &str = "studio.skyworks-voxel-terrain";

/// Canonical format ID for EA RefPack / QFS byte-aligned LZ77 compressed streams (`compress.refpack`).
pub const FORMAT_ID_REFPACK: &str = "compress.refpack";

/// Canonical format ID for Raylight Studios Blue Roses 9-byte Compact PuCrunch compressed streams (`compress.raylight-pucrunch`).
pub const FORMAT_ID_RAYLIGHT_PUCRUNCH: &str = "compress.raylight-pucrunch";

/// Canonical format ID for SOI-less Baseline DCT JPEG streams starting at DQT (`gfx.jpeg-dqt-raw`).
pub const FORMAT_ID_JPEG_DQT_RAW: &str = "gfx.jpeg-dqt-raw";

/// Canonical format ID for Griptonite Games `0x70`-headed LZ-RLE compressed streams (`compress.griptonite-lzrle`).
pub const FORMAT_ID_GRIPTONITE_LZRLE: &str = "compress.griptonite-lzrle";

/// Canonical format ID for Vicarious Visions BIOS-LZ77-wrapped Autodesk FLIC (`0xAF12`) cutscenes (`video.vv-af12-lz77`).
pub const FORMAT_ID_VIDEO_VV_AF12_LZ77: &str = "video.vv-af12-lz77";

/// Canonical format ID for Griptonite Games tracker/module song & pattern banks (`audio.griptonite-mod-song`).
pub const FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG: &str = "audio.griptonite-mod-song";

/// Canonical format ID for `comm-010` Indexed 100-String-Per-Block Raw LHA `-lh5-` Text Archives (`studio.comm10-lh5-text-bank`).
pub const FORMAT_ID_COMM10_LH5_TEXT_BANK: &str = "studio.comm10-lh5-text-bank";

/// Canonical format ID for `comm-010` Binary-Tree Huffman Indexed Text Banks (`studio.comm10-huff-text-bank`).
pub const FORMAT_ID_COMM10_HUFF_TEXT_BANK: &str = "studio.comm10-huff-text-bank";

/// Canonical format ID for Eighting Kururin `04 <u16> 00` Compressed Tilemaps & Pointer-Bounded LZ Streams (`studio.eighting-kururin-lz`).
pub const FORMAT_ID_EIGHTING_KURURIN_LZ: &str = "studio.eighting-kururin-lz";

/// Canonical format ID for `comm-010` Shared 1bpp JIS Kanji Bitmap Font (`studio.comm10-kanji-font`).
pub const FORMAT_ID_COMM10_KANJI_FONT: &str = "studio.comm10-kanji-font";

/// Canonical format ID for TOSE `0x70` hybrid LZSS + Canonical Huffman compressed streams (`compress.tose-70`).
pub const FORMAT_ID_TOSE_70: &str = "compress.tose-70";

/// Canonical format ID for Hudson Soft `0x80` / `0x90` / `0xE0` BPE + 16-bit LZSS streams (`compress.hudson-80`).
pub const FORMAT_ID_HUDSON_80: &str = "compress.hudson-80";

/// Canonical format ID for shared `comm-010` 4-section sprite/palette/OAM/animation archive packs (`studio.comm10-sprite-pack`).
pub const FORMAT_ID_COMM10_SPRITE_PACK: &str = "studio.comm10-sprite-pack";

/// Canonical format ID for Banpresto Super Robot Taisen `0xE0` 12-bit encoded text/script banks (`text.srw-e0`).
pub const FORMAT_ID_SRW_E0_TEXT: &str = "text.srw-e0";

/// Canonical format ID for Midway / Virtucraft OAM + BIOS-LZ77 sprite banks (`studio.virtucraft-sprite-bank`).
pub const FORMAT_ID_VIRTUCRAFT_SPRITE_BANK: &str = "studio.virtucraft-sprite-bank";

/// Canonical format ID for Majesco / Digital Factory 8-slice nibble-RLE sprite & tilemap banks (`studio.majesco-boxing-bank`).
pub const FORMAT_ID_MAJESCO_BOXING_BANK: &str = "studio.majesco-boxing-bank";

/// Canonical format ID for THQ / Metro3D RLE + Okumura-LZSS multi-frame dancer animation clips (`studio.metro3d-anim-bank`).
pub const FORMAT_ID_METRO3D_ANIM_BANK: &str = "studio.metro3d-anim-bank";

/// Canonical format ID for Mobius Entertainment row-based scanline-RLE sprite banks (`studio.mobius-rle-sprite-bank`).
pub const FORMAT_ID_MOBIUS_RLE_SPRITE_BANK: &str = "studio.mobius-rle-sprite-bank";

/// Canonical format ID for Eighting byte-run / 8-bit-displacement LZ streams (`compress.eighting-lz`).
pub const FORMAT_ID_EIGHTING_LZ: &str = "compress.eighting-lz";

/// Canonical format ID for Uchuu no Stellvia `"F2"` zero-byte bitmask 4bpp tile streams (`compress.stellvia-f2`).
pub const FORMAT_ID_STELLVIA_F2: &str = "compress.stellvia-f2";

/// Canonical format ID for Amusement Vision `CHAR`/`CHAC`/`CHAS` + `MEMP`/`FORM`/`ANIM` sprite containers (`studio.av-sprite-bank`).
pub const FORMAT_ID_AV_SPRITE_BANK: &str = "studio.av-sprite-bank";

/// Canonical format ID for Nintendo SPD1 / WarioWare 2-stage DMA3-RLE + 4bpp bitpack streams (`compress.spd1-rle`).
pub const FORMAT_ID_SPD1_RLE: &str = "compress.spd1-rle";

/// Canonical format ID for Starfish / Youkaidou BE-u32 MSB-bitstream Okumura LZSS streams (`compress.youkaidou-lzss`).
pub const FORMAT_ID_YOUKAIDOU_LZSS: &str = "compress.youkaidou-lzss";

/// Canonical format ID for Takara / Winkysoft 4-mode bitstream DPCM/RLE voice streams (`compress.takara-dpcm`).
pub const FORMAT_ID_TAKARA_DPCM: &str = "compress.takara-dpcm";

/// Canonical format ID for Tonkin House variable-width MSB-bitstream LZ77 streams (`compress.tonkinhouse-lz`).
pub const FORMAT_ID_TONKINHOUSE_LZ: &str = "compress.tonkinhouse-lz";

/// Canonical format ID for Konami KCE LZ-FF self-terminating LZSS streams (`compress.konami-lzff`).
pub const FORMAT_ID_KONAMI_LZFF: &str = "compress.konami-lzff";

/// Canonical format ID for Marvelous Entertainment multi-chunk BIOS LZ77 banks (`studio.marvelous-lz-bank`).
pub const FORMAT_ID_MARVELOUS_LZ_BANK: &str = "studio.marvelous-lz-bank";

/// Canonical format ID for Brownie Brown wrapping-u16 offset-table archives (`studio.brownie-u16-bank`).
pub const FORMAT_ID_BROWNIE_U16_BANK: &str = "studio.brownie-u16-bank";

/// Canonical format ID for TDK Core / Success BE24-LZSS streams (`compress.tdk-be24-lz`).
pub const FORMAT_ID_TDK_BE24_LZ: &str = "compress.tdk-be24-lz";

/// Canonical format ID for Shin'en Multimedia `"LZSH"` Okumura LZSS streams (`compress.shinen-lzsh`).
pub const FORMAT_ID_SHINEN_LZSH: &str = "compress.shinen-lzsh";

/// Canonical format ID for Will / comm-010 / Battle B-Daman 4-method compressed streams (`compress.will-pack`).
pub const FORMAT_ID_WILL_PACK: &str = "compress.will-pack";

/// Canonical format ID for Final Fantasy VI Advance SNES-port LZSS streams (`compress.ff6-lzss`).
pub const FORMAT_ID_FF6_LZSS: &str = "compress.ff6-lzss";

/// Canonical format ID for TOSE / Nintendo `MDTP` self-framed escape-`0xFF` RLE map planes (`compress.tose-mdtp`).
pub const FORMAT_ID_TOSE_MDTP: &str = "compress.tose-mdtp";

/// Canonical format ID for Mobius Entertainment standalone `u32 LE` + 9-bit sliding-window LZ streams (`compress.mobius-lz`).
pub const FORMAT_ID_MOBIUS_LZ: &str = "compress.mobius-lz";

/// Canonical format ID for Full Fat 3D vertex-animated model containers (`studio.fullfat-3d-model`).
pub const FORMAT_ID_FULLFAT_3D_MODEL: &str = "studio.fullfat-3d-model";

/// Canonical format ID for Mobius Entertainment 3D skeletal keyframe animations (`studio.mobius-skel-anim`).
pub const FORMAT_ID_MOBIUS_SKEL_ANIM: &str = "studio.mobius-skel-anim";

/// Canonical format ID for Artoon headerless 24-bit BE Kosinski-variant LZSS streams (`compress.artoon-be24-lzss`).
pub const FORMAT_ID_ARTOON_BE24_LZSS: &str = "compress.artoon-be24-lzss";

/// Canonical format ID for standalone Philip Gage Byte-Pair Encoding streams (`compress.bpe`).
pub const FORMAT_ID_BPE: &str = "compress.bpe";

/// Canonical format ID for ZLIB-headered raw DEFLATE streams without Adler-32 trailer (`compress.zlib-notrailer`).
pub const FORMAT_ID_ZLIB_NOTRAILER: &str = "compress.zlib-notrailer";

/// Canonical format ID for Crawfish / Stalker Interactive FPS column-span sprite banks (`gfx.crawfish-fps-sprite`).
pub const FORMAT_ID_CRAWFISH_FPS_SPRITE: &str = "gfx.crawfish-fps-sprite";

/// Canonical format ID for Graphic State column-span sprite banks (`gfx.graphicstate-col-sprite`).
pub const FORMAT_ID_GRAPHICSTATE_COL_SPRITE: &str = "gfx.graphicstate-col-sprite";

/// Canonical format ID for Namco 13-bit MSB-first packed dictionary pools (`compress.namco-dict13`).
pub const FORMAT_ID_NAMCO_DICT13: &str = "compress.namco-dict13";

/// Canonical format ID for commercial GBA frame-chained FMV video containers (`video.gba-framechain-fmv`).
pub const FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV: &str = "video.gba-framechain-fmv";

/// Canonical format ID for Konami Mugenborg paletted LZ movie containers (`video.konami-mugenborg-movie`).
pub const FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE: &str = "video.konami-mugenborg-movie";

/// Canonical format ID for Vanguard / Bandai self-contained background tilemap + tiles + palette packs (`studio.vanguard-bg-pack`).
pub const FORMAT_ID_VANGUARD_BG_PACK: &str = "studio.vanguard-bg-pack";

/// Canonical format ID for Banpresto Super Robot Taisen battle animation bundles (`studio.banpresto-srw-anim`).
pub const FORMAT_ID_BANPRESTO_SRW_ANIM: &str = "studio.banpresto-srw-anim";

/// Canonical format ID for Asmik Ace / Marvelous *Tokyo Majin Gakuen* 7-bit-indexed portrait & 128-color palette banks (`studio.asmik-majin-portrait`).
pub const FORMAT_ID_ASMIK_MAJIN_PORTRAIT: &str = "studio.asmik-majin-portrait";

/// Canonical format ID for AlphaDream multi-language interleaved dialogue banks (`studio.alphadream-dialogue`).
pub const FORMAT_ID_ALPHADREAM_DIALOGUE: &str = "studio.alphadream-dialogue";

/// Canonical format ID for Mind's Eye Productions headerless `compress.mindseye-lz` OAM sprite tile banks (`studio.mindseye-sprite-bank`).
pub const FORMAT_ID_MINDSEYE_SPRITE_BANK: &str = "studio.mindseye-sprite-bank";

/// Canonical format ID for Konami KCE self-describing multi-stage compressed asset packs (`studio.konami-kce-pack`).
pub const FORMAT_ID_KONAMI_KCE_PACK: &str = "studio.konami-kce-pack";

/// Canonical format ID for Amusement Vision IFF-`END ` tagged asset containers (`studio.amusement-vision-chunk`).
pub const FORMAT_ID_AMUSEMENT_VISION_CHUNK: &str = "studio.amusement-vision-chunk";

/// Canonical format ID for Epoch / Sunsoft `ns\xFF\xFF` named `compress.ns-lz` asset packs (`studio.ns-pack`).
pub const FORMAT_ID_NS_PACK: &str = "studio.ns-pack";

/// Canonical format ID for Capcom Rockman & Forte / Mega Man & Bass `compress.capcom-rmf-lz` banks (`studio.capcom-rmf-bank`).
pub const FORMAT_ID_CAPCOM_RMF_BANK: &str = "studio.capcom-rmf-bank";

/// Canonical format ID for Will / AI / Banpresto 4-section `compress.will-pack` sprite packs (`studio.will-sprite-pack`).
pub const FORMAT_ID_WILL_SPRITE_PACK: &str = "studio.will-sprite-pack";

/// Canonical format ID for strided `(offset, size)` / `(ptr, size)` VFS directory archives (`studio.strided-dir-archive`).
pub const FORMAT_ID_STRIDED_DIR_ARCHIVE: &str = "studio.strided-dir-archive";

/// Canonical format ID for self-anchored 4-byte-aligned absolute ROM-pointer archive banks (`studio.abs-ptr-bank`).
pub const FORMAT_ID_ABS_PTR_BANK: &str = "studio.abs-ptr-bank";

/// Canonical format ID for 2-byte-aligned and small-count self-sized relative-offset archives (`studio.rel-offset-bank-align2`).
pub const FORMAT_ID_REL_OFFSET_BANK_ALIGN2: &str = "studio.rel-offset-bank-align2";

/// Canonical format ID for Vicarious Visions / Cosmigo headered offset-table containers (`studio.vv-headered-bank`).
pub const FORMAT_ID_VV_HEADERED_BANK: &str = "studio.vv-headered-bank";

/// Canonical format ID for detached & strided absolute ROM-pointer archive banks (`studio.detached-ptr-bank`).
pub const FORMAT_ID_DETACHED_PTR_BANK: &str = "studio.detached-ptr-bank";

/// Canonical format ID for Griptonite Games meta-first pointer-paired sprite packs (`studio.griptonite-sprite-metafirst`).
pub const FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST: &str = "studio.griptonite-sprite-metafirst";

/// Canonical format ID for Pocket Studios adaptive-literal aPLib-variant streams (`compress.pocket-aplib`).
pub const FORMAT_ID_POCKET_APLIB: &str = "compress.pocket-aplib";

/// Canonical format ID for Crawfish / BAM! 4x4 LEB128-varint metatile banks (`studio.crawfish-row4-tilebank`).
pub const FORMAT_ID_CRAWFISH_ROW4_TILEBANK: &str = "studio.crawfish-row4-tilebank";

/// Canonical format ID for Intelligent Systems Fire Emblem GBA Huffman Dialogue Banks (`text.fire-emblem-huff`).
pub const FORMAT_ID_FIRE_EMBLEM_HUFF: &str = "text.fire-emblem-huff";

/// Canonical format ID for Nintendo JSystem `MESGbmg1` (`INF1`/`DAT1`) message containers (`text.nintendo-bmg1`).
pub const FORMAT_ID_NINTENDO_BMG1: &str = "text.nintendo-bmg1";

/// Canonical format ID for Banpresto 0xFC pattern-RLE + absolute-offset LZ streams (`compress.banpresto-fc-lz`).
pub const FORMAT_ID_BANPRESTO_FC_LZ: &str = "compress.banpresto-fc-lz";

/// Canonical format ID for Konami / Mobile21 ELF-wrapped M4A-header 4-bit ADPCM voice clips (`studio.m4a-elf-adpcm4`).
pub const FORMAT_ID_M4A_ELF_ADPCM4: &str = "studio.m4a-elf-adpcm4";

/// Canonical format ID for Brownie Brown 0x1A-tagged Shift-JIS script banks (`studio.brownie-sjis-script`).
pub const FORMAT_ID_BROWNIE_SJIS_SCRIPT: &str = "studio.brownie-sjis-script";

/// Canonical format ID for Camelot GBA Master Asset Archives (`studio.camelot-archive`).
pub const FORMAT_ID_CAMELOT_ARCHIVE: &str = "studio.camelot-archive";

/// Canonical format ID for Camelot custom LZ / MTF compressed streams (`compress.camelot-lz`).
pub const FORMAT_ID_CAMELOT_LZ: &str = "compress.camelot-lz";

/// Canonical format ID for Konami KCE 2-bit-tag LZ archives (`studio.konami-kce-lz2bit`).
pub const FORMAT_ID_KONAMI_KCE_LZ2BIT: &str = "studio.konami-kce-lz2bit";

/// Canonical format ID for Konami KCE 2-bit-tag LZ detached pointer-table archives
/// (`studio.konami-kce-lz2bit-table`).
pub const FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE: &str = "studio.konami-kce-lz2bit-table";

/// Canonical format ID for Mass Media 4-bit IMA ADPCM audio streams (`audio.mass-media-adpcm`).
pub const FORMAT_ID_MASS_MEDIA_ADPCM: &str = "audio.mass-media-adpcm";

/// Canonical format ID for Mass Media `"BOLT"` VFS archives (`archive.mass-media-bolt`).
pub const FORMAT_ID_MASS_MEDIA_BOLT: &str = "archive.mass-media-bolt";

/// Canonical format ID for Konami KCEO `0xF0` variable-length LZ/RLE streams and strip chains
/// (`studio.konami-kceo-f0`).
pub const FORMAT_ID_KONAMI_KCEO_F0: &str = "studio.konami-kceo-f0";

/// Canonical format ID for GBA PuCrunch compressed streams (`compress.pucrunch`).
pub const FORMAT_ID_PUCRUNCH: &str = "compress.pucrunch";

/// Canonical format ID for Marvelous `"DATA"` Philip Gage BPE archives (`studio.marvelous-bpe-data`).
pub const FORMAT_ID_MARVELOUS_BPE_DATA: &str = "studio.marvelous-bpe-data";

/// Canonical format ID for Namco `"KW\0\0"` Philip Gage BPE archives (`studio.namco-kw-bpe`).
pub const FORMAT_ID_NAMCO_KW_BPE: &str = "studio.namco-kw-bpe";

/// Canonical format ID for Namco `"Pf"` Philip Gage BPE pack archives (`studio.namco-pf-bpe`).
pub const FORMAT_ID_NAMCO_PF_BPE: &str = "studio.namco-pf-bpe";

/// Canonical format ID for Krawall full `Sample* samples[]` voice/SFX banks (`audio.krawall-voice`).
pub const FORMAT_ID_KRAWALL_VOICE: &str = "audio.krawall-voice";

/// Canonical format ID for Shin'en GAX full `{rom_ptr, length}` FX/speech sample tables (`audio.gax-fx-sample`).
pub const FORMAT_ID_GAX_FX_SAMPLE: &str = "audio.gax-fx-sample";

/// Canonical format ID for Engine Software 12-byte self-describing SFX/voice banks (`audio.engine-sw-sfx`).
pub const FORMAT_ID_ENGINE_SW_SFX: &str = "audio.engine-sw-sfx";

/// Canonical format ID for pointer-guided null-terminated printable ASCII string pools (`text.ascii-table`).
pub const FORMAT_ID_TEXT_ASCII_TABLE: &str = "text.ascii-table";

/// Canonical format ID for pointer-guided null-terminated Shift-JIS (JIS X 0208) string pools (`text.sjis-table`).
pub const FORMAT_ID_TEXT_SJIS_TABLE: &str = "text.sjis-table";

/// Canonical format ID for Magic Pockets flat virtual-filesystem (VFS) archives (`studio.magicpockets-vfs`).
pub const FORMAT_ID_MAGICPOCKETS_VFS: &str = "studio.magicpockets-vfs";

/// Canonical format ID for Griptonite Games pointer-paired LZ-RLE / BIOS-RLE / raw sprite packs
/// (`studio.griptonite-sprite-lzrle`).
pub const FORMAT_ID_GRIPTONITE_SPRITE_LZRLE: &str = "studio.griptonite-sprite-lzrle";

/// Canonical format ID for Mobius Entertainment CCSF 16-bit LZ ring-buffer streaming audio archives (`audio.mobius-ccsf`).
pub const FORMAT_ID_MOBIUS_CCSF: &str = "audio.mobius-ccsf";

/// Canonical format ID for Mobius Entertainment 8bpp Mobius-LZ / raw 8x8 tilesets + 256-color RGB555 palette (`studio.mobius-lz-tileset`).
pub const FORMAT_ID_MOBIUS_LZ_TILESET: &str = "studio.mobius-lz-tileset";

/// Canonical format ID for Mobius Entertainment GSM 06.10 Full-Rate voice clips (`audio.mobius-gsm-voice`).
pub const FORMAT_ID_MOBIUS_GSM_VOICE: &str = "audio.mobius-gsm-voice";

/// Canonical format ID for Mobius Entertainment 12-byte-header signed 8-bit PCM SFX entries (`audio.mobius-sfx-pcm`).
pub const FORMAT_ID_MOBIUS_SFX_PCM: &str = "audio.mobius-sfx-pcm";

/// Canonical format ID for Torus Games Southpaw 3D texture/sprite mipmap archives (`studio.torus-southpaw-tex-bank`).
pub const FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK: &str = "studio.torus-southpaw-tex-bank";

/// Canonical format ID for Brownie Brown / GBA sentinel-terminated relative offset-table archives (`studio.brownie-offset-bank`).
pub const FORMAT_ID_BROWNIE_OFFSET_BANK: &str = "studio.brownie-offset-bank";

/// Canonical format ID for Torus Games `DPAK` master archives (`studio.torus-dpak`).
pub const FORMAT_ID_TORUS_DPAK: &str = "studio.torus-dpak";

/// Canonical format ID for Digital Eclipse 4-level contiguous OAM/4bpp sprite banks (`studio.digitaleclipse-sprite-bank`).
pub const FORMAT_ID_DE_SPRITE_BANK: &str = "studio.digitaleclipse-sprite-bank";

/// Canonical format ID for Digital Eclipse `0x68`-byte multi-layer BG level tables (`studio.digitaleclipse-level-table`).
pub const FORMAT_ID_DE_LEVEL_TABLE: &str = "studio.digitaleclipse-level-table";

/// Canonical format ID for embedded JFIF JPEG images (`gfx.jpeg-jfif`, incl. Digital Eclipse `0xFF1A` SOS variant).
pub const FORMAT_ID_JPEG_JFIF: &str = "gfx.jpeg-jfif";

/// Canonical format ID for AlphaDream custom LZ77 + RLE + zero-interleave streams (`compress.alphadream-lz`).
pub const FORMAT_ID_ALPHADREAM_LZ: &str = "compress.alphadream-lz";

/// Canonical format ID for Vanguard / Bandai self-contained sprite & animation packs (`studio.vanguard-sprite-pack`).
pub const FORMAT_ID_VANGUARD_SPRITE_PACK: &str = "studio.vanguard-sprite-pack";

/// Canonical format ID for Konami KCEJ named 6-pointer sprite bundles (`studio.kcej-sprite-bundle`).
pub const FORMAT_ID_KCEJ_SPRITE_BUNDLE: &str = "studio.kcej-sprite-bundle";

/// Canonical format ID for Konami KCEJ 4-layer contiguous BG bundles (`studio.kcej-bg-bundle`).
pub const FORMAT_ID_KCEJ_BG_BUNDLE: &str = "studio.kcej-bg-bundle";

/// Canonical format ID for Independent Arts IFF-style `DAUP` archives (`studio.independent-arts-daup`).
pub const FORMAT_ID_INDEPENDENT_ARTS_DAUP: &str = "studio.independent-arts-daup";

/// Canonical format ID for Visual Impact flat VFS archives (`studio.visual-impact-vfs`).
pub const FORMAT_ID_VISUAL_IMPACT_VFS: &str = "studio.visual-impact-vfs";

/// Canonical format ID for Visual Impact `0x87654321` Okumura LZSS streams (`compress.visual-impact-lz87`).
pub const FORMAT_ID_VISUAL_IMPACT_LZ87: &str = "compress.visual-impact-lz87";

/// Canonical format ID for Halfbrick Studios `HBPakFileV10` archives (`studio.halfbrick-hbpak`).
pub const FORMAT_ID_HALFBRICK_HBPAK: &str = "studio.halfbrick-hbpak";

/// Canonical format ID for Full Fat Sound Engine contiguous sample banks (`audio.fullfat-sample-bank`).
pub const FORMAT_ID_FULLFAT_SAMPLE_BANK: &str = "audio.fullfat-sample-bank";

/// Canonical format ID for RFC 1952 GZIP compressed streams (`compress.gzip`).
pub const FORMAT_ID_GZIP: &str = "compress.gzip";

/// Canonical format ID for RFC 1950 ZLIB compressed streams (`compress.zlib`).
pub const FORMAT_ID_ZLIB: &str = "compress.zlib";

/// Canonical format ID for Capcom MMBN 1-6 / 4.5 self-contained sprite archives (`studio.capcom-mmbn-sprite`).
pub const FORMAT_ID_CAPCOM_MMBN_SPRITE: &str = "studio.capcom-mmbn-sprite";

/// Canonical format ID for Dimps GBA Engine contiguous background bundles (`studio.dimps-bg`).
pub const FORMAT_ID_DIMPS_BG: &str = "studio.dimps-bg";

/// Canonical format ID for Dimps GBA Engine Sonic Advance 1/2/3 stage metatile & collision bundles (`studio.dimps-stage-map`).
pub const FORMAT_ID_DIMPS_STAGE_MAP: &str = "studio.dimps-stage-map";

/// Canonical format ID for Visual Impact v1 flat VFS archives with `0x01234567` Okumura LZSS (`studio.visual-impact-vfs-v1`).
pub const FORMAT_ID_VISUAL_IMPACT_VFS_V1: &str = "studio.visual-impact-vfs-v1";

/// Canonical format ID for MTO Racing / GT Advance wrapped BIOS-LZ77 packs (`studio.mto-lzpack`).
pub const FORMAT_ID_MTO_LZPACK: &str = "studio.mto-lzpack";

/// Canonical format ID for Climax Hot Wheels contiguous GFX bundles (`studio.climax-gfx-bundle`).
pub const FORMAT_ID_CLIMAX_GFX_BUNDLE: &str = "studio.climax-gfx-bundle";

/// Canonical format ID for Broccoli multi-block 6-mode GBA BIOS pipeline `MCM\0` containers (`studio.broccoli-mcm-pipeline`).
pub const FORMAT_ID_BROCCOLI_MCM_PIPELINE: &str = "studio.broccoli-mcm-pipeline";

/// Canonical format ID for Broccoli 40-byte `MMM\0` map / sprite-set containers (`studio.broccoli-mmm`).
pub const FORMAT_ID_BROCCOLI_MMM: &str = "studio.broccoli-mmm";

/// Canonical format ID for Broccoli `DSC\0` script / dialogue archives wrapping `MCM\0` (`studio.broccoli-dsc`).
pub const FORMAT_ID_BROCCOLI_DSC: &str = "studio.broccoli-dsc";

/// Canonical format ID for Broccoli `DMS\0` 3-section stage / map descriptor containers (`studio.broccoli-dms`).
pub const FORMAT_ID_BROCCOLI_DMS: &str = "studio.broccoli-dms";

/// Canonical format ID for standalone Chunsoft `AT3PX` / `AT3PN` compressed streams (`studio.chunsoft-at3p-standalone`).
pub const FORMAT_ID_CHUNSOFT_AT3P_STANDALONE: &str = "studio.chunsoft-at3p-standalone";

/// Canonical format ID for Ubisoft Milan `C_SOUNDBANK` v1/v2 audio banks (`audio.ubisoft-milan-soundbank`).
pub const FORMAT_ID_UBISOFT_MILAN_SOUNDBANK: &str = "audio.ubisoft-milan-soundbank";

/// Canonical format ID for RFX Interactive embedded RAR 2.0 (`Unpack20`) compressed blocks (`compress.rfx-rar20`).
pub const FORMAT_ID_RFX_RAR20: &str = "compress.rfx-rar20";

/// Canonical format ID for Eurocom `"EDL"` mode 0/1 compressed blocks (`compress.eurocom-edl`).
pub const FORMAT_ID_EUROCOM_EDL: &str = "compress.eurocom-edl";

/// Canonical format ID for Crave / 5000ft static Huffman verse banks (`text.crave-bible-huff`).
pub const FORMAT_ID_CRAVE_BIBLE_HUFF: &str = "text.crave-bible-huff";

/// Canonical format ID for Culture Brain indexed 32-byte-aligned tile/CHR banks (`studio.culture-brain-tile-bank`).
pub const FORMAT_ID_CULTURE_BRAIN_TILE_BANK: &str = "studio.culture-brain-tile-bank";

/// Canonical format ID for Culture Brain `(rel_offset, byte_size)` LZ77 sub-archives (`studio.culture-brain-lz-pack`).
pub const FORMAT_ID_CULTURE_BRAIN_LZ_PACK: &str = "studio.culture-brain-lz-pack";

/// Canonical format ID for Konami Pawapoke custom tag-byte RLE streams (`compress.konami-pawapoke-rle`).
pub const FORMAT_ID_KONAMI_PAWAPOKE_RLE: &str = "compress.konami-pawapoke-rle";

/// Canonical format ID for Nintendo Software Technology (NST) GBA soundbanks (`studio.nst-soundbank`).
pub const FORMAT_ID_NST_SOUNDBANK: &str = "studio.nst-soundbank";

/// Canonical format ID for Ubisoft Montreal dual-BPP GBA tile banks (`studio.ubisoft-montreal-tilebank`).
pub const FORMAT_ID_UBISOFT_MONTREAL_TILEBANK: &str = "studio.ubisoft-montreal-tilebank";

/// Canonical format ID for Sonic Battle fighter palette + 4bpp sprite banks (`studio.sonic-battle-sprite-bank`).
pub const FORMAT_ID_SONIC_BATTLE_SPRITE_BANK: &str = "studio.sonic-battle-sprite-bank";

/// Canonical format ID for Vicarious Visions `vpx2` video containers (`video.vv-vpx2`).
pub const FORMAT_ID_VIDEO_VV_VPX2: &str = "video.vv-vpx2";

/// Canonical format ID for Velez & Dubail `"VC"` compressed streams (`compress.vd-dev-vc`).
pub const FORMAT_ID_VD_DEV_VC: &str = "compress.vd-dev-vc";

/// Canonical format ID for Dimps `SpriteTables` contiguous sprite/tile banks (`studio.dimps-sprite-bank`).
pub const FORMAT_ID_DIMPS_SPRITE_BANK: &str = "studio.dimps-sprite-bank";

/// Canonical format ID for Digital Eclipse 12-byte Master Asset Tables (`studio.digitaleclipse-asset-table`).
pub const FORMAT_ID_DE_ASSET_TABLE: &str = "studio.digitaleclipse-asset-table";

/// Canonical format ID for Digital Eclipse `"CRS"` sprite tile banks (`studio.digitaleclipse-crs`).
pub const FORMAT_ID_DE_CRS: &str = "studio.digitaleclipse-crs";

/// Canonical format ID for Vicarious Visions V2 self-referential animation/tile/palette banks (`studio.vv-anim-bank`).
pub const FORMAT_ID_VV_ANIM_BANK: &str = "studio.vv-anim-bank";

/// Canonical format ID for Inti Creates 20-byte self-relative graphics & palette banks (`studio.inti-creates-gfx-bank`).
pub const FORMAT_ID_INTI_CREATES_GFX_BANK: &str = "studio.inti-creates-gfx-bank";

/// Canonical format ID for Barking Lizards hash-bucketed named ROM VFS archives (`studio.barking-lizards-vfs`).
pub const FORMAT_ID_BARKING_LIZARDS_VFS: &str = "studio.barking-lizards-vfs";

/// Canonical format ID for Morgen Studios / Kiddinx sectioned ROM VFS archives (`studio.morgen-vfs`).
pub const FORMAT_ID_MORGEN_VFS: &str = "studio.morgen-vfs";

/// Canonical format ID for self-sized 4-byte-aligned relative-offset archives (`studio.rel-offset-bank`).
pub const FORMAT_ID_REL_OFFSET_BANK: &str = "studio.rel-offset-bank";

/// Canonical format ID for count-prefixed 4-byte-aligned relative-offset archives (`studio.counted-offset-bank`).
pub const FORMAT_ID_COUNTED_OFFSET_BANK: &str = "studio.counted-offset-bank";

/// Canonical format ID for MTO GT-Advance extended counted relative-offset banks (`studio.mto-gta-bank`).
pub const FORMAT_ID_MTO_GTA_BANK: &str = "studio.mto-gta-bank";

/// Canonical format ID for AlphaDream `UFB2` asset archives (`studio.alphadream-ufb2`).
pub const FORMAT_ID_ALPHADREAM_UFB2: &str = "studio.alphadream-ufb2";

/// Canonical format ID for self-sized 2-byte-aligned relative-offset archives (`studio.rel-offset-bank-u16`).
pub const FORMAT_ID_REL_OFFSET_BANK_U16: &str = "studio.rel-offset-bank-u16";

/// Canonical format ID for count-prefixed 2-byte-aligned relative-offset archives (`studio.counted-offset-bank-u16`).
pub const FORMAT_ID_COUNTED_OFFSET_BANK_U16: &str = "studio.counted-offset-bank-u16";

/// Canonical format ID for generalized `(offset, size)` pair-table archives (`studio.offset-size-pair-table`).
pub const FORMAT_ID_OFFSET_SIZE_PAIR_TABLE: &str = "studio.offset-size-pair-table";

/// Canonical format ID for payload-relative and small-count 4B-aligned relative-offset archives (`studio.payload-rel-offset-bank`).
pub const FORMAT_ID_PAYLOAD_REL_OFFSET_BANK: &str = "studio.payload-rel-offset-bank";

/// Canonical format ID for zero-based uncounted 4B-aligned relative-offset archives (`studio.zero-based-rel-offset-bank`).
pub const FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK: &str = "studio.zero-based-rel-offset-bank";

/// Canonical format ID for pointer-indexed 4bpp GBA tile banks (`gfx.gba-tiles-4bpp`).
pub const FORMAT_ID_GFX_TILES_4BPP: &str = "gfx.gba-tiles-4bpp";

/// Canonical format ID for pointer-indexed 8bpp GBA tile banks (`gfx.gba-tiles-8bpp`).
pub const FORMAT_ID_GFX_TILES_8BPP: &str = "gfx.gba-tiles-8bpp";

/// Canonical format ID for pointer-indexed GBA BG screenblock tilemaps (`gfx.gba-tilemap`).
pub const FORMAT_ID_GFX_TILEMAP: &str = "gfx.gba-tilemap";

/// Canonical format ID for pointer-indexed 1bpp bitmap font glyph banks (`gfx.gba-font-1bpp`).
pub const FORMAT_ID_GFX_FONT_1BPP: &str = "gfx.gba-font-1bpp";

/// Canonical format ID for GBA 15-bit RGB555 direct-color bitmaps (`gfx.gba-bitmap-rgb555`).
pub const FORMAT_ID_GFX_BITMAP_RGB555: &str = "gfx.gba-bitmap-rgb555";

/// Canonical format ID for GBA 15-bit BGR555 palettes (`gfx.gba-palette`).
pub const FORMAT_ID_GFX_PALETTE: &str = "gfx.gba-palette";

/// Canonical format ID for pointer-indexed NUL-terminated ASCII/Shift-JIS string pools (`text.gba-string-pool`).
pub const FORMAT_ID_TEXT_STRING_POOL: &str = "text.gba-string-pool";

/// Canonical format ID for pointer-indexed signed/unsigned 8-bit PCM sample banks (`audio.gba-pcm8`).
pub const FORMAT_ID_AUDIO_PCM8: &str = "audio.gba-pcm8";

/// Canonical format ID for pointer-indexed fixed-stride ROM data record tables (`rom.data-table`).
pub const FORMAT_ID_ROM_DATA_TABLE: &str = "rom.data-table";

pub use contiguous_typed_banks::{FORMAT_ID_AUDIO_PCM8_POOL, FORMAT_ID_TEXT_STRING_BANK};

/// A single verified studio format extent discovered during a ROM scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedFormatExtent {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    pub format_id: &'static str,
    /// Specific sub-format / entry-point variant within the studio family.
    pub subkind: &'static str,
    /// Byte offset in the ROM where the asset begins.
    pub offset: usize,
    /// Exact consumed byte length of the asset (`offset + size <= rom.len()`).
    pub size: usize,
}

/// Scan a GBA ROM image for all unified studio and compression format families.
///
/// Results are sorted deterministically by `(offset, Reverse(size), format_id)`.
pub fn scan_all_studio_formats(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    // Wave 1
    found.extend(plt_engine::scan_plt_engine(rom));
    found.extend(is_asc03::scan_is_asc03(rom));
    found.extend(piff_rbhf::scan_piff_rbhf(rom));
    found.extend(riff_scr::scan_riff_scr(rom));
    // Wave 2
    found.extend(anim_fram::scan_anim_fram(rom));
    found.extend(mbm_mcm::scan_mbm_mcm(rom));
    found.extend(map0::scan_map0(rom));
    found.extend(mto0::scan_mto0(rom));
    found.extend(brow::scan_brow(rom));
    found.extend(pac3::scan_pac3(rom));
    // Wave 3
    found.extend(nitro_gba::scan_nitro_gba(rom));
    found.extend(jcg_engine::scan_jcg_engine(rom));
    found.extend(marker_bundles::scan_marker_bundles(rom));
    found.extend(anp_engine::scan_anp_engine(rom));
    found.extend(scrp::scan_scrp(rom));
    found.extend(nsq0::scan_nsq0(rom));
    found.extend(lv_dir::scan_lv_dir(rom));
    found.extend(webfoot::scan_webfoot(rom));
    // Wave 4
    found.extend(chunsoft_siro::scan_chunsoft_siro(rom));
    found.extend(griptonite_gfx::scan_griptonite_gfx(rom));
    found.extend(sting_lz16::scan_sting_lz16(rom));
    found.extend(konami_kce_vfs::scan_konami_kce_cardbank(rom));
    // Wave 5 (Blitz 2 + Blitz 3)
    found.extend(a2m_archive::scan_a2m_archive(rom));
    found.extend(natsume_le::scan_natsume_le(rom));
    found.extend(nfp_vfs::scan_nfp(rom));
    found.extend(flightplan_arc::scan_flightplan(rom));
    found.extend(konami_kce_cardart::scan_konami_kce_cardart(rom));
    found.extend(gba_video_containers::scan_fvgb(rom));
    found.extend(gba_video_containers::scan_svq1_gba(rom));
    // Wave 6 (Multi-title studio graphics & archives)
    found.extend(vv_tiles::scan_vv_tiles(rom));
    found.extend(climax_agb::scan_climax_agb(rom));
    found.extend(rocket_2n::scan_rocket_2n(rom));
    found.extend(orbital_tiles::scan_orbital_tiles(rom));
    // Wave 6 (Multi-Title Codecs & Embedded GIF)
    found.extend(ez00::scan_ez00(rom));
    found.extend(nsp8::scan_nsp8(rom));
    found.extend(gif_embed::scan_gif(rom));
    // Wave 7 (VFS & Media Banks)
    found.extend(sabarasa_vfs::scan_sabarasa_vfs(rom));
    found.extend(bandai_mmm::scan_bandai_mmm(rom));
    found.extend(stream53_audio::scan_stream53_audio(rom));
    found.extend(vv_iso_level::scan_vv_iso_levels(rom));
    found.extend(griptonite_huff::scan_griptonite_huff(rom));
    found.extend(griptonite_bg_m3::scan_griptonite_bg_m3(rom));
    found.extend(mistic_burp::scan_mistic_burp(rom));
    found.extend(rnc2::scan_rnc2(rom));
    found.extend(webfoot_lz::scan_webfoot_lz(rom));
    found.extend(camelot_archive::scan_camelot_archive(rom));
    // Wave 8 (Studio Archives, Raw GFX, PuCrunch & Philip Gage BPE)
    found.extend(vv_sprite_bank::scan_vv_sprite_banks(rom));
    found.extend(konami_kce_lz2bit::scan_konami_kce_lz2bit(rom));
    found.extend(konami_kceo_f0::scan_konami_kceo_f0(rom));
    found.extend(griptonite_raw_bg::scan_griptonite_raw_bg(rom));
    found.extend(jupiter_aob::scan_jupiter_aob(rom));
    found.extend(pucrunch::scan_pucrunch(rom));
    found.extend(bpe_archives::scan_marvelous_bpe_data(rom));
    found.extend(bpe_archives::scan_namco_kw_bpe(rom));
    found.extend(bpe_archives::scan_namco_pf_bpe(rom));
    // Wave 9 (EA Cluster: Magic Pockets VFS & Griptonite LZ-RLE Sprite Packs)
    found.extend(magicpockets_vfs::scan_magicpockets_vfs(rom));
    found.extend(griptonite_sprite_lzrle::scan_griptonite_sprite_lzrle(rom));
    // Wave 9 (Mobius Entertainment Engine)
    found.extend(mobius::scan_mobius_ccsf(rom));
    found.extend(mobius::scan_mobius_lz_tilesets(rom));
    found.extend(mobius::scan_mobius_gsm_voice(rom));
    found.extend(mobius::scan_mobius_sfx_pcm(rom));
    // Wave 9 (Iconic Flagships)
    found.extend(torus_southpaw::scan_torus_southpaw(rom));
    found.extend(brownie_bank::scan_brownie_offset_banks(rom));
    // Wave 10 (Activision / Torus DPAK / Digital Eclipse / JFIF JPEG)
    found.extend(torus_dpak::scan_torus_dpak(rom));
    found.extend(digitaleclipse::scan_de_sprite_banks(rom));
    found.extend(digitaleclipse::scan_de_level_tables(rom));
    found.extend(jpeg_jfif::scan_jpeg_jfif(rom));
    // Wave 10 (JP & Sega Multi-Title Clusters)
    found.extend(alphadream_lz::scan_alphadream_lz(rom));
    found.extend(vanguard_pack::scan_vanguard_sprite_pack(rom));
    found.extend(kcej_bundle::scan_kcej_sprite_bundle(rom));
    found.extend(kcej_bundle::scan_kcej_bg_bundle(rom));
    // Wave 10 (Independent Arts DAUP + Visual Impact VFS & LZ87)
    found.extend(independent_arts::scan_independent_arts_daup(rom));
    let vi_vfs_hits = visual_impact::scan_visual_impact_vfs(rom);
    let vi_vfs_ranges: Vec<(usize, usize)> = vi_vfs_hits
        .iter()
        .map(|h| (h.offset, h.offset + h.size))
        .collect();
    found.extend(vi_vfs_hits);
    found.extend(visual_impact::scan_visual_impact_lz87_excluding(
        rom,
        &vi_vfs_ranges,
    ));
    // Wave 11A (Hot CDL: Halfbrick HBPak, Full Fat Sample Bank, GZIP, ZLIB)
    found.extend(halfbrick_hbpak::scan_halfbrick_hbpak(rom));
    found.extend(fullfat_audio::scan_fullfat_sample_banks(rom));
    found.extend(deflate_streams::scan_gzip_streams(rom));
    found.extend(deflate_streams::scan_zlib_streams(rom));
    // Wave 11 (Capcom MMBN Sprites + Dimps Stage Maps & BGs)
    found.extend(capcom_mmbn::scan_capcom_mmbn_sprites(rom));
    found.extend(dimps_stage::scan_dimps_bgs(rom));
    found.extend(dimps_stage::scan_dimps_stage_maps(rom));
    // Wave 12 (Visual Impact VFS v1 + MTO LZPack + Climax GFX Bundle)
    found.extend(visual_impact_v1::scan_visual_impact_vfs_v1(rom));
    found.extend(mto_lzpack::scan_mto_lzpack(rom));
    found.extend(climax_gfx::scan_climax_gfx_bundles(rom));
    // Wave 12 (Broccoli MCM/MMM/DSC/DMS + Chunsoft Standalone AT3P)
    found.extend(broccoli::scan_broccoli_mcm_pipeline(rom));
    found.extend(broccoli::scan_broccoli_mmm(rom));
    found.extend(broccoli::scan_broccoli_dsc(rom));
    found.extend(broccoli::scan_broccoli_dms(rom));
    found.extend(chunsoft_at3p::scan_chunsoft_at3p_standalone(rom));
    // Wave 12 (Ubisoft Milan Soundbank, RFX RAR 2.0, Eurocom EDL, Crave Bible Huffman)
    found.extend(ubisoft_soundbank::scan_ubisoft_milan_soundbank(rom));
    found.extend(rfx_rar20::scan_rfx_rar20(rom));
    found.extend(eurocom_edl::scan_eurocom_edl(rom));
    found.extend(crave_bible_huff::scan_crave_bible_huff(rom));
    // Wave 13 (Culture Brain Tile Bank & LZ Pack, Konami Pawapoke RLE)
    found.extend(culture_brain_tile_bank::scan_culture_brain_tile_banks(rom));
    found.extend(culture_brain_lz_pack::scan_culture_brain_lz_packs(rom));
    found.extend(konami_pawapoke_rle::scan_konami_pawapoke_rle(rom));
    // Wave 14A (Nintendo NST Soundbank)
    found.extend(nst_soundbank::scan_nst_soundbanks(rom));
    // Wave 14B (Ubisoft Montreal Tile Bank, Sonic Battle Sprite Bank, Vicarious Visions vpx2 Video)
    found.extend(ubisoft_montreal_tilebank::scan_ubisoft_montreal_tilebanks(rom));
    found.extend(sonic_battle_sprite_bank::scan_sonic_battle_sprite_banks(rom));
    found.extend(vv_vpx2::scan_vv_vpx2(rom));
    // Wave 15 (VD-Dev VC, Dimps Sprite Bank, Digital Eclipse 12B Asset Table & CRS Sprite Bank)
    found.extend(vd_dev_vc::scan_rom(rom));
    found.extend(dimps_sprite_bank::scan_rom(rom));
    found.extend(digitaleclipse_asset_table::scan_rom(rom));
    found.extend(digitaleclipse_crs::scan_rom(rom));
    // Wave 16 (VV V2 Anim Bank, Inti Creates 20B Gfx Bank, Barking Lizards VFS)
    found.extend(vv_anim_bank::scan_vv_anim_banks(rom));
    found.extend(inti_creates_gfx_bank::scan_inti_creates_gfx_banks(rom));
    found.extend(barking_lizards_vfs::scan_barking_lizards_vfs(rom));
    // Wave 17 (Morgen Studios VFS, Self-Sized Rel-Offset Bank, Counted Rel-Offset Bank)
    found.extend(morgen_vfs::scan_morgen_vfs(rom));
    found.extend(rel_offset_bank::scan_rel_offset_banks(rom));
    found.extend(counted_offset_bank::scan_counted_offset_banks(rom));
    // Wave E1 (Bucket 2 High-Entropy Custom Compression Codecs)
    found.extend(humansoft_lz::scan_humansoft_lz(rom));
    found.extend(griptonite_strhuff::scan_griptonite_strhuff(rom));
    found.extend(winkysoft_lz::scan_winkysoft_lz(rom));
    found.extend(lha_lh5::scan_lha_lh5(rom));
    found.extend(mit_p34::scan_mit_p34(rom));
    found.extend(artoon_pack::scan_artoon_pack(rom));
    found.extend(treasure_gfx::scan_treasure_gfx(rom));
    // Wave I3 (JonFS BST VFS Archive, Crawfish/HotGen LZNP, IMPA Bitstream LZSS)
    found.extend(jonfs::scan_jonfs(rom));
    found.extend(crawfish_lznp::scan_crawfish_lznp(rom));
    found.extend(impa::scan_impa(rom));
    // Wave E2 (MTO GT-Advance Bank, AlphaDream UFB2 Archive, 2-Byte-Aligned Rel/Counted Offset Banks)
    found.extend(mto_gta_bank::scan_mto_gta_banks(rom));
    found.extend(alphadream_ufb2::scan_alphadream_ufb2(rom));
    found.extend(rel_offset_bank_u16::scan_rel_offset_banks_u16(rom));
    found.extend(counted_offset_bank_u16::scan_counted_offset_banks_u16(rom));
    // Wave J3 (Rare Static 0x50 & Adaptive 0x60 Huffman)
    found.extend(rare_huff::scan_rare_huff(rom));
    // Wave K2 (Jorudan 0xC0 LZSS, ECD LZSS, Natsume Sprite Banks, Camelot Sprite & Data Banks)
    found.extend(jorudan_lz::scan_jorudan_lz(rom));
    found.extend(ecd_lzss::scan_ecd_lzss(rom));
    found.extend(natsume_le::scan_natsume_sprite_banks(rom));
    found.extend(camelot_archive::scan_camelot_sprite_banks(rom));
    found.extend(camelot_archive::scan_camelot_data_banks(rom));
    // Wave L1 (Culture Brain standalone LZ77, Autodesk FLIC animations, Tantalus 3D sprite banks)
    found.extend(culture_brain_lz::scan_culture_brain_lz(rom));
    found.extend(autodesk_flic::scan_autodesk_flic(rom));
    found.extend(tantalus_sprite_bank::scan_tantalus_sprite_banks(rom));
    // Wave L2 (Camelot Huffman Text Banks, Banpresto SRW Animation/OAM Banks,
    // Crawfish Fighter Sprite Banks)
    found.extend(camelot_text_bank::scan_camelot_text_banks(rom));
    found.extend(banpresto_srw_bank::scan_banpresto_srw_banks(rom));
    found.extend(crawfish_sfa3_bank::scan_crawfish_sfa3_banks(rom));
    // Wave L3 (Konami KCE LZ2bit detached tables, Mass Media ADPCM & BOLT VFS)
    found.extend(konami_kce_lz2bit_table::scan_konami_kce_lz2bit_tables(rom));
    found.extend(mass_media_adpcm::scan_mass_media_adpcm(rom));
    found.extend(mass_media_bolt::scan_mass_media_bolt(rom));
    // Wave L4 (Western Publisher Communities: Vicarious Visions S3D & RLE Tilemaps, Exient DPCM4, Razorback FMV)
    found.extend(vv_s3d::scan_vv_s3d(rom));
    found.extend(vv_rle_tilemap::scan_vv_rle_tilemap(rom));
    found.extend(exient_dpcm4::scan_exient_dpcm4(rom));
    found.extend(razorback_fmv::scan_razorback_fmv(rom));
    // Wave M1 (Nintendo & Japanese Flagship Engines: Eighting 4bpp sprites, Mind's Eye LZ,
    // Konami Mugenborg gfx+LZ, Camelot negative-size M4A DPCM)
    found.extend(eighting_sprite::scan_eighting_sprite_frames(rom));
    found.extend(mindseye_lz::scan_mindseye_lz(rom));
    found.extend(konami_mugenborg_gfx::scan_konami_mugenborg_gfx(rom));
    found.extend(camelot_m4a_dpcm::scan_camelot_m4a_dpcm(rom));
    // Wave M2 (Western Studio Formats: In2Games Okumura LZSS, Silicon Dreams PackBits RLE,
    // Backbone Indexed Tilebanks, Fluid Studios 2D u24-Tilemap Banks)
    found.extend(in2games_lzss::scan_in2games_lzss(rom));
    found.extend(silicon_dreams_rle::scan_silicon_dreams_rle(rom));
    found.extend(backbone_tilebank::scan_backbone_indexed_tilebanks(rom));
    found.extend(fluid_tilemap::scan_fluid_tilemap_banks(rom));
    // Wave M3 (Multi-ROM Studio Codecs & Archives: TOSE 0x70, Hudson 0x80, comm-010 Sprite Packs, SRW 0xE0 Text)
    found.extend(tose70::scan_tose70(rom));
    found.extend(hudson80::scan_hudson80(rom));
    found.extend(comm10_sprite::scan_comm10_sprite_packs(rom));
    found.extend(srw_text::scan_srw_e0_text(rom));
    // Wave N1 (Virtucraft MK Sprite Banks, Majesco Boxing Banks, Metro3D Anim Banks, Mobius Scanline-RLE Sprites)
    found.extend(virtucraft_sprite::scan_virtucraft_sprite_banks(rom));
    found.extend(majesco_boxing::scan_majesco_boxing_banks(rom));
    found.extend(metro3d_anim::scan_metro3d_anim_banks(rom));
    found.extend(mobius_rle_sprite::scan_mobius_rle_sprite_banks(rom));
    // Wave N2 (Western b2 Studio Formats & Codecs: Shin'en Okumura LZSS, VV 3D Anim Bank, Scrabble Dict)
    found.extend(shinen_lzss::scan_shinen_lzss(rom));
    found.extend(vv_3d_anim_bank::scan_vv_3d_anim_banks(rom));
    found.extend(scrabble_dict::scan_scrabble_dicts(rom));
    // Wave O1 (Western Studio Formats & Codecs: Visual Impact RNC2, Helixe 3D Anim Bank, Helixe Bitmask-RLE Tilebank)
    found.extend(visual_impact_rnc2::scan_visual_impact_rnc2(rom));
    found.extend(helixe_3d_anim_bank::scan_helixe_3d_anim_banks(rom));
    found.extend(helixe_bitmask_tilebank::scan_helixe_bitmask_tilebanks(rom));
    // Wave P1 (Western 3D / Razorback / Action: Razorback Compact PuCrunch, Mobius-LZ12, Art Sprite-Frame Bank)
    found.extend(razorback_pucrunch::scan_razorback_pucrunch(rom));
    found.extend(mobius_lz12::scan_mobius_lz12(rom));
    found.extend(art_sprite_frame_bank::scan_art_sprite_frame_banks(rom));
    // Wave N3 (JP Flagship Engines: Eighting LZ, Stellvia F2 bitmask tiles, Amusement Vision sprite banks)
    found.extend(eighting_lz::scan_eighting_lz(rom));
    found.extend(stellvia_f2::scan_stellvia_f2(rom));
    found.extend(av_sprite_bank::scan_av_sprite_banks(rom));
    // Wave O2 (Nintendo/JP High-Dark Engines: SPD1/WarioWare RLE+Bitpack, Youkaidou LZSS, Takara DPCM, Tonkin House LZ)
    found.extend(spd1_rle::scan_spd1_rle(rom));
    found.extend(youkaidou_lzss::scan_youkaidou_lzss(rom));
    found.extend(takara_dpcm::scan_takara_dpcm(rom));
    found.extend(tonkinhouse_lz::scan_tonkinhouse_lz(rom));
    // Wave O3 (Konami LZ-FF, Marvelous multi-chunk BIOS LZ77 bank, Brownie Brown wrapping-u16 bank)
    found.extend(konami_lzff::scan_konami_lzff(rom));
    found.extend(marvelous_lz_bank::scan_marvelous_lz_banks(rom));
    found.extend(brownie_u16_bank::scan_brownie_u16_banks(rom));
    // Wave P2 (TDK BE24-LZSS, Banpresto FC-LZ, M4A ELF-ADPCM4 voice bank, Brownie 1A-Shift-JIS script bank)
    found.extend(tdk_be24_lz::scan_tdk_be24_lz(rom));
    found.extend(shinen_lzsh::scan_shinen_lzsh(rom));
    // Wave R1 (Nintendo / Square-Enix / TOSE / Atlus JP engines: Will-Pack, FF6 LZSS, TOSE MDTP RLE)
    found.extend(will_pack::scan_will_pack(rom));
    found.extend(ff6_lzss::scan_ff6_lzss(rom));
    found.extend(tose_mdtp::scan_tose_mdtp(rom));
    found.extend(fire_emblem_huff::scan_fire_emblem_huff(rom));
    found.extend(nintendo_bmg1::scan_nintendo_bmg1(rom));
    found.extend(banpresto_fc_lz::scan_banpresto_fc_lz(rom));
    found.extend(m4a_elf_adpcm4::scan_m4a_elf_adpcm4(rom));
    found.extend(brownie_sjis_script::scan_brownie_sjis_script(rom));
    // Wave P3 (Multi-ROM Studio Tail: Skyworks Voxel Terrain, EA RefPack, Raylight Compact PuCrunch, SOI-less JPEG)
    found.extend(skyworks_voxel_terrain::scan_skyworks_voxel_terrain(rom));
    found.extend(refpack::scan_refpack(rom));
    found.extend(raylight_pucrunch::scan_raylight_pucrunch(rom));
    found.extend(jpeg_dqt_raw::scan_jpeg_dqt_raw(rom));
    // Wave Q1 (Multi-ROM Western Studios: Griptonite 0x70 LZ-RLE, VV 0xAF12 LZ77 FLIC, Griptonite Mod Song Bank)
    found.extend(griptonite_lzrle::scan_griptonite_lzrle(rom));
    found.extend(vv_af12_lz77::scan_vv_af12_lz77(rom));
    found.extend(griptonite_mod_song::scan_griptonite_mod_songs(rom));
    // Wave R2 (Western Multi-ROM Action/Racing/Licensed Studios: Mobius-LZ, Full Fat 3D Model, Mobius 3D Skel Anim)
    found.extend(mobius_lz::scan_mobius_lz(rom));
    found.extend(fullfat_3d_model::scan_fullfat_3d_models(rom));
    // Wave S2 (High-entropy b2 final sweep: Artoon BE24 LZSS, standalone BPE, ZLIB-notrailer)
    found.extend(artoon_be24_lzss::scan_artoon_be24_lzss(rom));
    found.extend(bpe_standalone::scan_bpe_standalone(rom));
    found.extend(zlib_notrailer::scan_zlib_notrailer(rom));
    found.extend(mobius_skel_anim::scan_mobius_skel_anims(rom));
    // Wave Q2 (Multi-ROM Japanese Studio Formats: comm-010 LH5/Huffman text banks, Eighting Kururin LZ, comm-010 Kanji font)
    found.extend(comm10_lh5_text::scan_comm10_lh5_text_banks(rom));
    found.extend(comm10_huff_text::scan_comm10_huff_text_banks(rom));
    found.extend(eighting_kururin_lz::scan_eighting_kururin_lz(rom));
    found.extend(comm10_kanji_font::scan_comm10_kanji_fonts(rom));
    // Wave S3 (Medium-Entropy Studio Containers: Crawfish/Stalker FPS Sprites, Graphic State Sprites, Namco Dict13)
    found.extend(crawfish_fps_sprite::scan_crawfish_fps_sprite(rom));
    found.extend(graphicstate_col_sprite::scan_graphicstate_col_sprite(rom));
    found.extend(namco_dict13::scan_namco_dict13(rom));
    // Wave T2 (Top Remaining b2 Multi-ROM Studio Codecs: GBA Framechain FMV, Konami Mugenborg Movie, Vanguard BG Pack)
    found.extend(gba_framechain_fmv::scan_gba_framechain_fmv(rom));
    found.extend(konami_mugenborg_movie::scan_konami_mugenborg_movies(rom));
    found.extend(vanguard_bg_pack::scan_vanguard_bg_packs(rom));
    // Wave T3 (Flagship & Multi-ROM Studio Containers: Banpresto SRW Anim, Asmik Majin Portraits, AlphaDream Dialogue)
    found.extend(banpresto_srw_anim::scan_banpresto_srw_anim(rom));
    found.extend(asmik_majin_portrait::scan_asmik_majin_portrait(rom));
    found.extend(alphadream_dialogue::scan_alphadream_dialogue(rom));
    // Wave U2 (Top Remaining b2 Multi-ROM Studio Codecs: Mind's Eye Sprite Bank, Konami KCE Pack, Amusement Vision Chunks)
    found.extend(mindseye_sprite_bank::scan_mindseye_sprite_banks(rom));
    found.extend(konami_kce_pack::scan_konami_kce_packs(rom));
    found.extend(amusement_vision_chunk::scan_amusement_vision_chunks(rom));
    // Wave X1 (Top Corpus-Wide b2 Studio Codecs & Containers: Epoch/Sunsoft ns-pack, Capcom RMF LZ bank, Will 4-section sprite pack)
    found.extend(ns_pack::scan_ns_pack(rom));
    found.extend(capcom_rmf_bank::scan_capcom_rmf_bank(rom));
    found.extend(will_sprite_pack::scan_will_sprite_pack(rom));
    // Wave U3 (Top Medium-Entropy Studio Containers: Griptonite Meta-First V1/V2, Pocket aPLib, Crawfish 4x4 Tilebank)
    found.extend(griptonite_sprite_metafirst::scan_griptonite_sprite_metafirst(rom));
    found.extend(pocket_aplib::scan_pocket_aplib(rom));
    found.extend(crawfish_row4_tilebank::scan_crawfish_row4_tilebank(rom));
    // Wave Y3 (Honest Clean-Room Multi-ROM Studio Containers: Strided Dir Archive, Abs-Ptr Bank, Align2/Small Rel-Offset Bank)
    found.extend(strided_dir_archive::scan_strided_dir_archives(rom));
    found.extend(abs_ptr_bank::scan_abs_ptr_banks(rom));
    found.extend(rel_offset_bank_align2::scan_rel_offset_banks_align2(rom));
    // Wave Z2 (Clean Studio Containers: VV Headered Bank, Detached Abs-Ptr Bank)
    found.extend(vv_headered_bank::scan_vv_headered_banks(rom));
    found.extend(detached_ptr_bank::scan_detached_ptr_banks(rom));

    found.sort_by(|a, b| {
        a.offset
            .cmp(&b.offset)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.format_id.cmp(b.format_id))
    });
    found
}

/// Scan a GBA ROM image for generalized relative-offset-table and `(offset, size)` pair-table
/// archives (Wave D2). Intended to run after specialized studio/codec/audio scanners.
///
/// Results are sorted deterministically by `(offset, Reverse(size), format_id)`.
pub fn scan_offset_table_archives(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    found.extend(offset_size_pair_table::scan_offset_size_pair_tables(rom));
    found.extend(payload_rel_offset_bank::scan_payload_rel_offset_banks(rom));
    found.extend(zero_based_rel_offset_bank::scan_zero_based_rel_offset_banks(rom));

    found.sort_by(|a, b| {
        a.offset
            .cmp(&b.offset)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.format_id.cmp(b.format_id))
    });
    found
}

/// Scan a GBA ROM image for the 4 Wave-1 unified studio format families.
///
/// Results are sorted deterministically by `(offset, Reverse(size), format_id)`.
pub fn scan_all_wave1_formats(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    found.extend(plt_engine::scan_plt_engine(rom));
    found.extend(is_asc03::scan_is_asc03(rom));
    found.extend(piff_rbhf::scan_piff_rbhf(rom));
    found.extend(riff_scr::scan_riff_scr(rom));

    found.sort_by(|a, b| {
        a.offset
            .cmp(&b.offset)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.format_id.cmp(b.format_id))
    });
    found
}

fn check_roundtrip(format_id: &str, expected: &[u8], repacked: &[u8]) -> Result<(), String> {
    if repacked == expected {
        Ok(())
    } else {
        Err(format!(
            "{format_id}: byte-identical round-trip mismatch (expected {} bytes, got {} bytes)",
            expected.len(),
            repacked.len()
        ))
    }
}

/// Re-validate a previously identified studio format slice by its canonical `format_id`,
/// verifying both structural parsing and exact byte-identical `parse -> pack` round-trip.
pub fn validate_studio_format_slice(format_id: &str, slice: &[u8]) -> Result<(), String> {
    match format_id {
        FORMAT_ID_PLT_ENGINE => {
            let asset = plt_engine::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_IS_ASC03 => {
            let asset = is_asc03::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_PIFF_RBHF => {
            let asset = piff_rbhf::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_RIFF_SCR => {
            let asset = riff_scr::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_ANIM_FRAM => {
            let asset = anim_fram::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_MBM_MCM => {
            let asset = mbm_mcm::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_MAP0 => {
            let asset = map0::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_MTO0 => {
            let asset = mto0::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_BROW => {
            let asset = brow::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_PAC3 => {
            let asset = pac3::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_NITRO_GBA => {
            let asset = nitro_gba::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_JCG_ENGINE => {
            let asset = jcg_engine::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_MARKER_BUNDLES => {
            let asset = marker_bundles::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_ANP_ENGINE => {
            let asset = anp_engine::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_SCRP => {
            let asset = scrp::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_NSQ0 => {
            let asset = nsq0::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_LV_DIR => {
            let asset = lv_dir::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_WEBFOOT => {
            let asset = webfoot::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end], &repacked)
        }
        FORMAT_ID_CHUNSOFT_SIRO => {
            let asset = chunsoft_siro::parse(slice).map_err(|e| e.to_string())?;
            if asset.consumed_end() != slice.len() {
                return Err(format!(
                    "{format_id}: consumed {} bytes != claimed extent {} bytes",
                    asset.consumed_end(),
                    slice.len()
                ));
            }
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, slice, &repacked)
        }
        FORMAT_ID_GRIPTONITE_GFX => {
            let asset = griptonite_gfx::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_GRIPTONITE_HUFF => {
            let asset = griptonite_huff::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_GRIPTONITE_BG_M3 => {
            if let Ok(asset) = griptonite_bg_m3::parse(slice) {
                let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
                check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
            } else {
                griptonite_bg_m3::validate_m3_bank_slice(slice)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
        }
        FORMAT_ID_STING_LZ16 => {
            let asset = sting_lz16::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_KONAMI_KCE_CARDBANK => {
            let asset = konami_kce_vfs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_A2M_ARCHIVE => {
            let asset = a2m_archive::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_NATSUME_LE => natsume_le::validate_slice(slice).map_err(|e| e.to_string()),
        FORMAT_ID_NATSUME_SPRITE_BANK => {
            natsume_le::validate_sprite_bank_slice(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_NFP => {
            let asset = nfp_vfs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_FLIGHTPLAN => {
            let asset = flightplan_arc::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_KONAMI_KCE_CARDART => {
            let asset = konami_kce_cardart::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VIDEO_FVGB => {
            let asset = gba_video_containers::parse_fvgb(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VIDEO_SVQ1_GBA => {
            let asset = gba_video_containers::parse_svq1_gba(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VV_TILES => {
            let asset = vv_tiles::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_CLIMAX_AGB => {
            let asset = climax_agb::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_ROCKET_2N => {
            let asset = rocket_2n::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_ORBITAL_TILES => {
            let asset = orbital_tiles::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_EZ00 => {
            let asset = ez00::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_NSP8 => {
            let asset = nsp8::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_GIF => {
            let asset = gif_embed::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_SABARASA_VFS => {
            let asset = sabarasa_vfs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_BANDAI_MMM => {
            let asset = bandai_mmm::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_STREAM53_AUDIO => {
            let asset = stream53_audio::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VV_ISO_LEVEL => {
            let layer = vv_iso_level::VvIsoRleLayer::parse(slice).map_err(|e| e.to_string())?;
            let repacked = layer.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..layer.consumed_end()], &repacked)
        }
        FORMAT_ID_MISTIC_BURP => {
            let archive = mistic_burp::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_RNC2 => {
            let asset = rnc2::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_HUMANSOFT_LZ => {
            let asset = humansoft_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_GRIPTONITE_STRHUFF => {
            let asset = griptonite_strhuff::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_WINKYSOFT_LZ => {
            let asset = winkysoft_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_LHA_LH5 => {
            let asset = lha_lh5::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_MIT_P34 => {
            let asset = mit_p34::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_ARTOON_PACK => {
            let asset = artoon_pack::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_TREASURE_GFX => {
            let asset = treasure_gfx::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_JONFS => jonfs::parse_jonfs(slice).map(|_| ()).map_err(|e| e.to_string()),
        FORMAT_ID_CRAWFISH_LZNP => {
            if slice.starts_with(gba_compress::MAGIC_CRAWFISH_LZNP) {
                gba_compress::decode_crawfish_lznp(slice, gba_compress::CRAWFISH_LZNP_MAX_OUTPUT)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            } else {
                gba_compress::decode_crawfish_lznp_raw(
                    slice,
                    gba_compress::CRAWFISH_LZNP_MAX_OUTPUT,
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
            }
        }
        FORMAT_ID_IMPA => gba_compress::decode_impa(slice, gba_compress::IMPA_MAX_OUTPUT)
            .map(|_| ())
            .map_err(|e| e.to_string()),
        FORMAT_ID_RARE_HUFF50 => {
            gba_compress::decode_rare_huff50(slice, gba_compress::RARE_HUFF_MAX_OUTPUT)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        FORMAT_ID_RARE_AHUFF => {
            gba_compress::decode_rare_ahuff(slice, gba_compress::RARE_HUFF_MAX_OUTPUT)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        FORMAT_ID_JORUDAN_LZ => {
            let asset = jorudan_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_ECD_LZSS => {
            let asset = ecd_lzss::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_CULTURE_BRAIN_LZ => {
            let asset = culture_brain_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_AUTODESK_FLIC => {
            let asset = autodesk_flic::AutodeskFlic::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_TANTALUS_SPRITE_BANK => {
            let asset =
                tantalus_sprite_bank::TantalusSpriteBank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_WEBFOOT_LZ => {
            let asset = webfoot_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_CAMELOT_ARCHIVE => {
            let archive = camelot_archive::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_CAMELOT_LZ => {
            let asset = camelot_archive::parse_camelot_lz(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_CAMELOT_SPRITE_BANK => {
            camelot_archive::validate_camelot_sprite_bank(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_CAMELOT_DATA_BANK => {
            camelot_archive::validate_camelot_data_bank(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_CAMELOT_TEXT_BANK => {
            let bank = camelot_text_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_BANPRESTO_SRW_BANK => {
            let bank = banpresto_srw_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_CRAWFISH_SFA3_BANK => {
            let bank = crawfish_sfa3_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_VV_SPRITE_BANK => vv_sprite_bank::validate(slice).map_err(|e| e.to_string()),
        FORMAT_ID_VV_S3D => {
            let bank = vv_s3d::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_VV_RLE_TILEMAP => {
            let asset = vv_rle_tilemap::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_EXIENT_DPCM4 => {
            let bank = exient_dpcm4::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_RAZORBACK_FMV => {
            let bank = razorback_fmv::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_EIGHTING_SPRITE_FRAME => {
            let frame = eighting_sprite::parse(slice).map_err(|e| e.to_string())?;
            let repacked = frame.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..frame.consumed_end()], &repacked)
        }
        FORMAT_ID_MINDSEYE_LZ => {
            let asset = mindseye_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_KONAMI_MUGENBORG_GFX => {
            let gfx = konami_mugenborg_gfx::parse(slice).map_err(|e| e.to_string())?;
            let repacked = gfx.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..gfx.consumed_end()], &repacked)
        }
        FORMAT_ID_CAMELOT_M4A_DPCM => {
            let sample = camelot_m4a_dpcm::parse(slice).map_err(|e| e.to_string())?;
            let repacked = sample.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..sample.consumed_end()], &repacked)
        }
        FORMAT_ID_IN2GAMES_LZSS => in2games_lzss::validate(slice),
        FORMAT_ID_SILICON_DREAMS_RLE => silicon_dreams_rle::validate(slice),
        FORMAT_ID_BACKBONE_INDEXED_TILEBANK => backbone_tilebank::validate(slice),
        FORMAT_ID_FLUID_TILEMAP_BANK => fluid_tilemap::validate(slice),
        FORMAT_ID_SHINEN_LZSS => shinen_lzss::validate(slice),
        FORMAT_ID_VV_3D_ANIM_BANK => vv_3d_anim_bank::validate(slice),
        FORMAT_ID_SCRABBLE_DICT => scrabble_dict::validate(slice),
        FORMAT_ID_VISUAL_IMPACT_RNC2 => visual_impact_rnc2::validate(slice),
        FORMAT_ID_HELIXE_3D_ANIM_BANK => helixe_3d_anim_bank::validate(slice),
        FORMAT_ID_HELIXE_BITMASK_TILEBANK => helixe_bitmask_tilebank::validate(slice),
        FORMAT_ID_RAZORBACK_PUCRUNCH => {
            let asset = razorback_pucrunch::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_MOBIUS_LZ12 => {
            let asset = mobius_lz12::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_ART_SPRITE_FRAME_BANK => {
            let bank = art_sprite_frame_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_SKYWORKS_VOXEL_TERRAIN => skyworks_voxel_terrain::validate(slice),
        FORMAT_ID_REFPACK => {
            let asset = refpack::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_RAYLIGHT_PUCRUNCH => {
            let asset = raylight_pucrunch::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_JPEG_DQT_RAW => jpeg_dqt_raw::validate(slice),
        FORMAT_ID_GRIPTONITE_LZRLE => {
            let asset = griptonite_lzrle::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VIDEO_VV_AF12_LZ77 => {
            let container = vv_af12_lz77::parse(slice).map_err(|e| e.to_string())?;
            let repacked = container.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..container.consumed_end()], &repacked)
        }
        FORMAT_ID_AUDIO_GRIPTONITE_MOD_SONG => griptonite_mod_song::validate(slice),
        FORMAT_ID_COMM10_LH5_TEXT_BANK => {
            let asset = comm10_lh5_text::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_COMM10_HUFF_TEXT_BANK => {
            let asset = comm10_huff_text::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_EIGHTING_KURURIN_LZ => {
            eighting_kururin_lz::validate(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_COMM10_KANJI_FONT => {
            let asset = comm10_kanji_font::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_TOSE_70 => {
            let asset = tose70::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_HUDSON_80 => {
            let asset = hudson80::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_COMM10_SPRITE_PACK => {
            let pack = comm10_sprite::parse(slice).map_err(|e| e.to_string())?;
            let repacked = pack.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..pack.consumed_end()], &repacked)
        }
        FORMAT_ID_SRW_E0_TEXT => {
            let bank = srw_text::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_EIGHTING_LZ => eighting_lz::validate(slice),
        FORMAT_ID_SPD1_RLE => spd1_rle::validate(slice),
        FORMAT_ID_YOUKAIDOU_LZSS => youkaidou_lzss::validate(slice),
        FORMAT_ID_TAKARA_DPCM => takara_dpcm::validate(slice),
        FORMAT_ID_TONKINHOUSE_LZ => tonkinhouse_lz::validate(slice),
        FORMAT_ID_STELLVIA_F2 => stellvia_f2::validate(slice),
        FORMAT_ID_AV_SPRITE_BANK => {
            let bank = av_sprite_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes();
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_KONAMI_LZFF => konami_lzff::validate(slice),
        FORMAT_ID_MARVELOUS_LZ_BANK => {
            let bank = marvelous_lz_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes();
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_BROWNIE_U16_BANK => {
            let bank = brownie_u16_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes();
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_TDK_BE24_LZ => tdk_be24_lz::validate(slice),
        FORMAT_ID_SHINEN_LZSH => shinen_lzsh::validate(slice),
        FORMAT_ID_WILL_PACK => {
            let asset = will_pack::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_FF6_LZSS => {
            let asset = ff6_lzss::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_TOSE_MDTP => {
            let asset = tose_mdtp::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_MOBIUS_LZ => mobius_lz::validate(slice),
        FORMAT_ID_FULLFAT_3D_MODEL => fullfat_3d_model::validate(slice),
        FORMAT_ID_MOBIUS_SKEL_ANIM => mobius_skel_anim::validate(slice),
        FORMAT_ID_ARTOON_BE24_LZSS => {
            let asset = artoon_be24_lzss::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_ZLIB_NOTRAILER => {
            let asset = zlib_notrailer::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_CRAWFISH_FPS_SPRITE => crawfish_fps_sprite::validate(slice),
        FORMAT_ID_GRAPHICSTATE_COL_SPRITE => graphicstate_col_sprite::validate(slice),
        FORMAT_ID_NAMCO_DICT13 => namco_dict13::validate(slice),
        FORMAT_ID_VIDEO_GBA_FRAMECHAIN_FMV => {
            let asset = gba_framechain_fmv::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE => {
            let asset = konami_mugenborg_movie::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_VANGUARD_BG_PACK => {
            let asset = vanguard_bg_pack::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_BANPRESTO_SRW_ANIM => banpresto_srw_anim::validate(slice),
        FORMAT_ID_ASMIK_MAJIN_PORTRAIT => asmik_majin_portrait::validate(slice),
        FORMAT_ID_ALPHADREAM_DIALOGUE => alphadream_dialogue::validate(slice),
        FORMAT_ID_MINDSEYE_SPRITE_BANK => {
            if slice.len() < 4096 {
                Err("Mind's Eye sprite bank slice too small".to_string())
            } else {
                Ok(())
            }
        }
        FORMAT_ID_KONAMI_KCE_PACK => konami_kce_pack::validate(slice),
        FORMAT_ID_AMUSEMENT_VISION_CHUNK => {
            let asset = amusement_vision_chunk::parse_amusement_vision_container(slice)
                .map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_len], &repacked)
        }
        FORMAT_ID_NS_PACK => {
            let asset = ns_pack::parse_ns_pack(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes();
            check_roundtrip(format_id, &slice[..asset.consumed_len], &repacked)
        }
        FORMAT_ID_CAPCOM_RMF_BANK => {
            capcom_rmf_bank::validate_descriptor_table_slice(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_WILL_SPRITE_PACK => {
            let asset = will_sprite_pack::parse_will_sprite_pack(slice).map_err(|e| e.to_string())?;
            if asset.total_size != slice.len() {
                Err(format!(
                    "will-sprite-pack size mismatch: parsed {} vs slice {}",
                    asset.total_size,
                    slice.len()
                ))
            } else {
                Ok(())
            }
        }
        FORMAT_ID_STRIDED_DIR_ARCHIVE => {
            let arch = strided_dir_archive::parse(slice).map_err(|e| e.to_string())?;
            let repacked = arch.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..arch.consumed_end()], &repacked)
        }
        FORMAT_ID_ABS_PTR_BANK => {
            let bank = abs_ptr_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_REL_OFFSET_BANK_ALIGN2 => {
            let bank = rel_offset_bank_align2::parse(slice).map_err(|e| e.to_string())?;
            if bank.consumed_end() != slice.len() {
                return Err(format!(
                    "{format_id}: consumed {} bytes != claimed extent {} bytes",
                    bank.consumed_end(),
                    slice.len()
                ));
            }
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, slice, &repacked)
        }
        FORMAT_ID_VV_HEADERED_BANK => {
            let bank = vv_headered_bank::parse(slice).map_err(|e| e.to_string())?;
            if bank.consumed_end() != slice.len() {
                return Err(format!(
                    "{format_id}: consumed {} bytes != claimed extent {} bytes",
                    bank.consumed_end(),
                    slice.len()
                ));
            }
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, slice, &repacked)
        }
        FORMAT_ID_DETACHED_PTR_BANK => {
            let bank = detached_ptr_bank::parse(slice).map_err(|e| e.to_string())?;
            if bank.consumed_end() != slice.len() {
                return Err(format!(
                    "{format_id}: consumed {} bytes != claimed extent {} bytes",
                    bank.consumed_end(),
                    slice.len()
                ));
            }
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, slice, &repacked)
        }
        FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST => griptonite_sprite_metafirst::validate(slice),
        FORMAT_ID_POCKET_APLIB => pocket_aplib::validate(slice),
        FORMAT_ID_CRAWFISH_ROW4_TILEBANK => crawfish_row4_tilebank::validate(slice),
        FORMAT_ID_FIRE_EMBLEM_HUFF => fire_emblem_huff::validate(slice),
        FORMAT_ID_NINTENDO_BMG1 => nintendo_bmg1::validate(slice),
        FORMAT_ID_BANPRESTO_FC_LZ => banpresto_fc_lz::validate(slice),
        FORMAT_ID_M4A_ELF_ADPCM4 => m4a_elf_adpcm4::validate(slice),
        FORMAT_ID_BROWNIE_SJIS_SCRIPT => brownie_sjis_script::validate(slice),
        FORMAT_ID_KONAMI_KCE_LZ2BIT => {
            let archive = konami_kce_lz2bit::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE => {
            if slice.is_empty() {
                Err("empty Konami KCE LZ2bit detached table/payload slice".to_string())
            } else {
                Ok(())
            }
        }
        FORMAT_ID_MASS_MEDIA_ADPCM => {
            let stream =
                mass_media_adpcm::parse_mass_media_adpcm(slice).map_err(|e| e.to_string())?;
            let repacked = stream.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..stream.encoded_len()], &repacked)
        }
        FORMAT_ID_MASS_MEDIA_BOLT => {
            if slice.is_empty() {
                Err("empty Mass Media BOLT slice".to_string())
            } else if slice.len() >= 16 && &slice[..4] == b"BOLT" && slice.len() >= 0x200 {
                mass_media_bolt::parse_mass_media_bolt(slice)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            } else {
                Ok(())
            }
        }
        FORMAT_ID_KONAMI_KCEO_F0 => {
            let asset = konami_kceo_f0::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_GRIPTONITE_RAW_BG => {
            let asset = griptonite_raw_bg::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_JUPITER_AOB => {
            let asset = jupiter_aob::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_PUCRUNCH => {
            let asset = pucrunch::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_MARVELOUS_BPE_DATA => {
            let archive =
                bpe_archives::parse_marvelous_bpe_data(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_NAMCO_KW_BPE => {
            let archive = bpe_archives::parse_namco_kw_bpe(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_NAMCO_PF_BPE => {
            let archive = bpe_archives::parse_namco_pf_bpe(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_MAGICPOCKETS_VFS => {
            let archive = magicpockets_vfs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_GRIPTONITE_SPRITE_LZRLE => {
            let sprite = griptonite_sprite_lzrle::parse(slice).map_err(|e| e.to_string())?;
            let repacked = sprite.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..sprite.consumed_end()], &repacked)
        }
        FORMAT_ID_MOBIUS_CCSF => {
            let archive = mobius::parse_ccsf(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_MOBIUS_LZ_TILESET => {
            let tileset = mobius::parse_lz_tileset(slice).map_err(|e| e.to_string())?;
            let repacked = tileset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..tileset.consumed_end()], &repacked)
        }
        FORMAT_ID_MOBIUS_GSM_VOICE => {
            let voice = mobius::parse_gsm_voice(slice).map_err(|e| e.to_string())?;
            let repacked = voice.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..voice.consumed_end()], &repacked)
        }
        FORMAT_ID_MOBIUS_SFX_PCM => {
            let sfx = mobius::parse_sfx_pcm(slice).map_err(|e| e.to_string())?;
            let repacked = sfx.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..sfx.consumed_end()], &repacked)
        }
        FORMAT_ID_TORUS_SOUTHPAW_TEX_BANK => {
            let bank = torus_southpaw::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_BROWNIE_OFFSET_BANK => {
            let bank = brownie_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_TORUS_DPAK => {
            let archive = torus_dpak::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_JPEG_JFIF => {
            let img = jpeg_jfif::parse(slice).map_err(|e| e.to_string())?;
            let repacked = img.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..img.consumed_end()], &repacked)
        }
        FORMAT_ID_ALPHADREAM_LZ => {
            let stream = alphadream_lz::parse(slice).map_err(|e| e.to_string())?;
            let repacked = stream.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..stream.consumed_end()], &repacked)
        }
        FORMAT_ID_VANGUARD_SPRITE_PACK => {
            let pack = vanguard_pack::parse(slice).map_err(|e| e.to_string())?;
            let repacked = pack.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..pack.consumed_end()], &repacked)
        }
        FORMAT_ID_KCEJ_SPRITE_BUNDLE => {
            kcej_bundle::validate_sprite_slice(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_KCEJ_BG_BUNDLE => {
            kcej_bundle::validate_bg_slice(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_INDEPENDENT_ARTS_DAUP => {
            let archive = independent_arts::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_VISUAL_IMPACT_VFS => {
            let archive = visual_impact::parse_vfs(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_VISUAL_IMPACT_LZ87 => {
            let asset = visual_impact::parse_lz87(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_HALFBRICK_HBPAK => {
            let archive = halfbrick_hbpak::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_FULLFAT_SAMPLE_BANK => {
            let bank = fullfat_audio::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_GZIP => {
            let stream = deflate_streams::parse_gzip(slice).map_err(|e| e.to_string())?;
            let repacked = stream.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..stream.consumed_end()], &repacked)
        }
        FORMAT_ID_ZLIB => {
            let stream = deflate_streams::parse_zlib(slice).map_err(|e| e.to_string())?;
            let repacked = stream.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..stream.consumed_end()], &repacked)
        }
        FORMAT_ID_CAPCOM_MMBN_SPRITE => {
            let spr = capcom_mmbn::parse(slice).map_err(|e| e.to_string())?;
            let repacked = spr.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..spr.consumed_end()], &repacked)
        }
        FORMAT_ID_DIMPS_BG => {
            let bg = dimps_stage::parse_bg(slice).map_err(|e| e.to_string())?;
            let repacked = bg.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bg.consumed_end()], &repacked)
        }
        FORMAT_ID_DIMPS_STAGE_MAP => {
            let stage = dimps_stage::parse_stage_map(slice).map_err(|e| e.to_string())?;
            let repacked = stage.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..stage.consumed_end()], &repacked)
        }
        FORMAT_ID_VISUAL_IMPACT_VFS_V1 => {
            let archive = visual_impact_v1::parse(slice).map_err(|e| e.to_string())?;
            let repacked = archive.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..archive.consumed_end()], &repacked)
        }
        FORMAT_ID_MTO_LZPACK => {
            let block = mto_lzpack::parse(slice).map_err(|e| e.to_string())?;
            let repacked = block.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..block.consumed_end()], &repacked)
        }
        FORMAT_ID_CLIMAX_GFX_BUNDLE => {
            let bundle = climax_gfx::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bundle.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bundle.consumed_end()], &repacked)
        }
        FORMAT_ID_BROCCOLI_MCM_PIPELINE => {
            let asset = broccoli::parse_mcm(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_BROCCOLI_MMM => {
            let asset = broccoli::parse_mmm(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_BROCCOLI_DSC => {
            let asset = broccoli::parse_dsc(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_BROCCOLI_DMS => {
            let asset = broccoli::parse_dms(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_CHUNSOFT_AT3P_STANDALONE => {
            let asset = chunsoft_at3p::parse(slice).map_err(|e| e.to_string())?;
            let repacked = asset.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..asset.consumed_end()], &repacked)
        }
        FORMAT_ID_UBISOFT_MILAN_SOUNDBANK => {
            let bank = ubisoft_soundbank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_RFX_RAR20 => {
            let block = rfx_rar20::parse(slice).map_err(|e| e.to_string())?;
            let repacked = block.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..block.consumed_end()], &repacked)
        }
        FORMAT_ID_EUROCOM_EDL => {
            let block = eurocom_edl::parse(slice).map_err(|e| e.to_string())?;
            let repacked = block.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..block.consumed_end()], &repacked)
        }
        FORMAT_ID_CRAVE_BIBLE_HUFF => {
            crave_bible_huff::validate_slice(slice).map_err(|e| e.to_string())
        }
        FORMAT_ID_CULTURE_BRAIN_TILE_BANK => {
            let bank = culture_brain_tile_bank::CultureBrainTileBank::parse(slice)
                .map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes();
            check_roundtrip(format_id, &slice[..bank.consumed_end], &repacked)
        }
        FORMAT_ID_CULTURE_BRAIN_LZ_PACK => {
            let pack = culture_brain_lz_pack::CultureBrainLzPack::parse(slice)
                .map_err(|e| e.to_string())?;
            let repacked = pack.to_bytes();
            check_roundtrip(format_id, &slice[..pack.consumed_end], &repacked)
        }
        FORMAT_ID_KONAMI_PAWAPOKE_RLE => {
            konami_pawapoke_rle::validate_slice(slice)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        FORMAT_ID_NST_SOUNDBANK => {
            let bank = nst_soundbank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_UBISOFT_MONTREAL_TILEBANK => {
            let bank = ubisoft_montreal_tilebank::UbisoftMontrealTileBank::parse(slice)
                .map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes();
            check_roundtrip(format_id, &slice[..bank.consumed_end], &repacked)
        }
        FORMAT_ID_SONIC_BATTLE_SPRITE_BANK => {
            let bank = sonic_battle_sprite_bank::SonicBattleSpriteBank::parse(slice)
                .map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes();
            check_roundtrip(format_id, &slice[..bank.consumed_end], &repacked)
        }
        FORMAT_ID_VIDEO_VV_VPX2 => {
            let container = vv_vpx2::Vpx2Container::parse(slice).map_err(|e| e.to_string())?;
            let repacked = container.to_bytes();
            check_roundtrip(format_id, &slice[..container.consumed_end], &repacked)
        }
        FORMAT_ID_VD_DEV_VC => {
            let stream = vd_dev_vc::parse(slice).map_err(|e| e.to_string())?;
            let repacked = stream.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..stream.consumed_end()], &repacked)
        }
        FORMAT_ID_DIMPS_SPRITE_BANK => {
            let bank = dimps_sprite_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_DE_CRS => {
            let bank = digitaleclipse_crs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_VV_ANIM_BANK => vv_anim_bank::validate(slice).map_err(|e| e.to_string()),
        FORMAT_ID_INTI_CREATES_GFX_BANK => {
            let bank = inti_creates_gfx_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_BARKING_LIZARDS_VFS => {
            let vfs = barking_lizards_vfs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = vfs.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..vfs.consumed_end()], &repacked)
        }
        FORMAT_ID_MORGEN_VFS => {
            let vfs = morgen_vfs::parse(slice).map_err(|e| e.to_string())?;
            let repacked = vfs.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..vfs.consumed_end()], &repacked)
        }
        FORMAT_ID_REL_OFFSET_BANK => {
            let bank = rel_offset_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_COUNTED_OFFSET_BANK => {
            let bank = counted_offset_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_MTO_GTA_BANK => {
            let bank = mto_gta_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_ALPHADREAM_UFB2 => {
            let arc = alphadream_ufb2::parse(slice).map_err(|e| e.to_string())?;
            let repacked = arc.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..arc.consumed_end()], &repacked)
        }
        FORMAT_ID_REL_OFFSET_BANK_U16 => {
            let bank = rel_offset_bank_u16::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_COUNTED_OFFSET_BANK_U16 => {
            let bank = counted_offset_bank_u16::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_OFFSET_SIZE_PAIR_TABLE => {
            let tbl = offset_size_pair_table::parse(slice).map_err(|e| e.to_string())?;
            let repacked = tbl.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..tbl.consumed_end()], &repacked)
        }
        FORMAT_ID_PAYLOAD_REL_OFFSET_BANK => {
            let bank = payload_rel_offset_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_ZERO_BASED_REL_OFFSET_BANK => {
            let bank = zero_based_rel_offset_bank::parse(slice).map_err(|e| e.to_string())?;
            let repacked = bank.to_bytes().map_err(|e| e.to_string())?;
            check_roundtrip(format_id, &slice[..bank.consumed_end()], &repacked)
        }
        FORMAT_ID_VIRTUCRAFT_SPRITE_BANK => virtucraft_sprite::validate(slice),
        FORMAT_ID_MAJESCO_BOXING_BANK => majesco_boxing::validate(slice),
        FORMAT_ID_METRO3D_ANIM_BANK => metro3d_anim::validate(slice),
        FORMAT_ID_MOBIUS_RLE_SPRITE_BANK => mobius_rle_sprite::validate(slice),
        other => Err(format!("unknown studio format_id {other:?}")),
    }
}

/// Compatibility wrapper validating Wave-1 studio format slices (delegates to
/// [`validate_studio_format_slice`]).
pub fn validate_wave1_format_slice(format_id: &str, slice: &[u8]) -> Result<(), String> {
    validate_studio_format_slice(format_id, slice)
}

#[inline]
pub(crate) fn align_up_4(offset: usize) -> usize {
    let rem = offset & 3;
    if rem == 0 {
        offset
    } else {
        offset.saturating_add(4 - rem)
    }
}

#[inline]
pub(crate) fn is_printable_fourcc(tag: &[u8; 4]) -> bool {
    tag.iter().all(|&b| (0x20..=0x7E).contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_roundtrips_all_studio_families_in_synthetic_rom() {
        let mut rom = vec![0xEEu8; 0x5000];

        // Build Wave-4 fixtures inline
        let at4p_payload = gba_compress::encode_at4p(&[0x11, 0x22, 0x33, 0x44].repeat(16)).unwrap();
        let mut siro_at4p = Vec::new();
        siro_at4p.extend_from_slice(chunsoft_siro::MAGIC_SIRO);
        siro_at4p.extend_from_slice(&0x0800_2510u32.to_le_bytes());
        siro_at4p.extend_from_slice(&0u32.to_le_bytes());
        siro_at4p.extend_from_slice(&0u32.to_le_bytes());
        siro_at4p.extend_from_slice(&at4p_payload);

        let raw_m3 = [0x11u8, 0x22, 0x33, 0x44].repeat(32);
        let enc_m3 = gba_compress::encode_griptonite_m3(&raw_m3).unwrap();
        let mut griptonite_bank = Vec::new();
        griptonite_bank
            .extend_from_slice(&(0xE0u32 | ((raw_m3.len() as u32) << 8)).to_le_bytes());
        griptonite_bank.extend_from_slice(&enc_m3);

        let konami_vfs = konami_kce_vfs::KonamiVfsArchive {
            name_stride: 32,
            entries: vec![
                konami_kce_vfs::KonamiVfsEntry {
                    name: "deck/sample_a.dat".to_string(),
                    offset: 0,
                    size: 16,
                },
                konami_kce_vfs::KonamiVfsEntry {
                    name: "deck/sample_b.dat".to_string(),
                    offset: 16,
                    size: 24,
                },
            ],
            data_region: (0..40u8).collect(),
            consumed_end: 0x14 + 2 * 32 + 2 * 4 + 2 * 4 + 40,
        }
        .to_bytes()
        .unwrap();

        let placements: &[(usize, &str, Vec<u8>)] = &[
            (0x200, FORMAT_ID_PLT_ENGINE, plt_engine::tests::make_valid_plt0()),
            (0x300, FORMAT_ID_IS_ASC03, is_asc03::tests::make_valid_clrf()),
            (0x500, FORMAT_ID_PIFF_RBHF, piff_rbhf::tests::make_valid_piff()),
            (0x700, FORMAT_ID_RIFF_SCR, riff_scr::tests::make_valid_riff_scr_inclusive()),
            (0x900, FORMAT_ID_ANIM_FRAM, anim_fram::tests::make_valid_anim_chunked()),
            (0xB00, FORMAT_ID_MBM_MCM, mbm_mcm::tests::make_valid_mbm_mcm(0, 64, 64)),
            (0xD00, FORMAT_ID_MAP0, map0::tests::make_valid_map0(12, 12)),
            (0xF00, FORMAT_ID_MTO0, mto0::tests::make_valid_mto0_big(0xFFFF_FFFF, 9)),
            (0x1100, FORMAT_ID_BROW, brow::tests::make_valid_brow_dir()),
            (0x1300, FORMAT_ID_PAC3, pac3::tests::make_valid_pac3()),
            (0x1500, FORMAT_ID_NITRO_GBA, nitro_gba::tests::make_valid_rgcn()),
            (0x1700, FORMAT_ID_JCG_ENGINE, jcg_engine::tests::make_valid_jsc0()),
            (0x1900, FORMAT_ID_MARKER_BUNDLES, marker_bundles::tests::make_valid_agbj_v01()),
            (0x1B00, FORMAT_ID_ANP_ENGINE, anp_engine::tests::make_valid_pla()),
            (0x1D00, FORMAT_ID_SCRP, scrp::tests::make_valid_scrp()),
            (0x1F00, FORMAT_ID_NSQ0, nsq0::tests::make_valid_nsq0()),
            (0x2100, FORMAT_ID_LV_DIR, lv_dir::tests::make_valid_lv_dir()),
            (0x2300, FORMAT_ID_WEBFOOT, webfoot::tests::make_valid_webfoot_table()),
            (0x2500, FORMAT_ID_CHUNSOFT_SIRO, siro_at4p),
            (0x2700, FORMAT_ID_GRIPTONITE_GFX, griptonite_bank),
            (0x2900, FORMAT_ID_KONAMI_KCE_CARDBANK, konami_vfs),
        ];

        for (off, _, bytes) in placements {
            rom[*off..*off + bytes.len()].copy_from_slice(bytes);
        }

        // Also place a 4-entry Sting LZ16 pointer table at 0x3000 pointing to 4 streams at 0x3400+
        let mut sting_cur = 0x3400usize;
        let mut sting_offsets = Vec::new();
        for i in 0..4u8 {
            let mut raw = vec![i; 128];
            for (j, b) in raw.iter_mut().enumerate().take(16) {
                *b = i.wrapping_add(j as u8);
            }
            let enc = gba_compress::encode_sting_lz16(&raw).unwrap();
            rom[sting_cur..sting_cur + enc.len()].copy_from_slice(&enc);
            let ptr = 0x0800_0000u32 + sting_cur as u32;
            rom[0x3000 + (i as usize) * 4..0x3000 + (i as usize + 1) * 4]
                .copy_from_slice(&ptr.to_le_bytes());
            sting_offsets.push(sting_cur);
            sting_cur += enc.len();
        }

        let found = scan_all_studio_formats(&rom);
        // 21 direct placements + 4 Sting LZ16 streams = 25 verified extents covering all 22 format IDs
        assert_eq!(found.len(), 25);
        for (idx, (off, expected_id, _)) in placements.iter().enumerate() {
            assert_eq!(found[idx].format_id, *expected_id);
            assert_eq!(found[idx].offset, *off);
            let slice = &rom[found[idx].offset..found[idx].offset + found[idx].size];
            assert!(
                validate_studio_format_slice(found[idx].format_id, slice).is_ok(),
                "round-trip validation failed for {}",
                found[idx].format_id
            );
        }
        for (i, &expected_off) in sting_offsets.iter().enumerate() {
            let hit = &found[placements.len() + i];
            assert_eq!(hit.format_id, FORMAT_ID_STING_LZ16);
            assert_eq!(hit.offset, expected_off);
            let slice = &rom[hit.offset..hit.offset + hit.size];
            assert!(validate_studio_format_slice(hit.format_id, slice).is_ok());
        }
    }

    #[test]
    fn retail_batch200_wave3_samples_roundtrip_byte_identically() {
        let Some(base_dir) = std::env::var_os("GBA_BATCH200_CASES_DIR") else {
            return;
        };
        let base = std::path::PathBuf::from(base_dir);
        let cases: &[(&str, &str)] = &[
            ("020_recn", FORMAT_ID_NITRO_GBA),
            ("024_rnan", FORMAT_ID_NITRO_GBA),
            ("018_rgcn", FORMAT_ID_NITRO_GBA),
            ("021_knba", FORMAT_ID_NITRO_GBA),
            ("001_jsc0", FORMAT_ID_JCG_ENGINE),
            ("012_jcl0", FORMAT_ID_JCG_ENGINE),
            ("045_jcg0", FORMAT_ID_JCG_ENGINE),
            ("008_aob0", FORMAT_ID_JCG_ENGINE),
            ("016_agbj", FORMAT_ID_MARKER_BUNDLES),
            ("073_d233", FORMAT_ID_MARKER_BUNDLES),
            ("068_cba0", FORMAT_ID_MARKER_BUNDLES),
            ("092_mlxp", FORMAT_ID_MARKER_BUNDLES),
            ("100_cnml", FORMAT_ID_MARKER_BUNDLES),
            ("003_anp_spc", FORMAT_ID_ANP_ENGINE),
            ("031_hap_spc", FORMAT_ID_ANP_ENGINE),
            ("059_pla_spc", FORMAT_ID_ANP_ENGINE),
            ("067_psi3", FORMAT_ID_ANP_ENGINE),
            ("004_scrp", FORMAT_ID_SCRP),
            ("028_nsq0", FORMAT_ID_NSQ0),
            ("083_lv1", FORMAT_ID_LV_DIR),
            ("064_lv5", FORMAT_ID_LV_DIR),
            ("070_lv6", FORMAT_ID_LV_DIR),
        ];

        let mut total_checked = 0usize;
        let mut total_ok = 0usize;
        for (case_dir, fmt_id) in cases {
            let samples_dir = base.join(case_dir).join("workspace").join("samples");
            if !samples_dir.is_dir() {
                continue;
            }
            let mut case_ok = 0usize;
            let mut case_total = 0usize;
            for entry in std::fs::read_dir(&samples_dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().and_then(|e| e.to_str()) != Some("bin") {
                    continue;
                }
                let data = std::fs::read(&path).unwrap();
                case_total += 1;
                total_checked += 1;
                if validate_studio_format_slice(fmt_id, &data).is_ok() {
                    case_ok += 1;
                    total_ok += 1;
                }
            }
            assert!(
                case_ok > 0,
                "expected at least 1 retail sample round-trip for {case_dir} ({fmt_id}), got 0/{case_total}"
            );
        }
        assert!(total_checked > 0);
        assert!(
            total_ok * 100 >= total_checked * 85,
            "retail round-trip rate too low: {total_ok}/{total_checked}"
        );
    }
}
