//! Compression CLI (`gbakit compress list | decode | encode`)
//! plus 100% backward-compatible legacy `decode-*` subcommands.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use gbakit::compress::{
    decode_a2m_lzss, decode_artoon_be24_lzss, decode_artoon_pack, decode_at4p, decode_av_chas, decode_banpresto_fc_lz,
    decode_bpe_marvelous,
    decode_bpe_namco, decode_camelot_format0, decode_camelot_format1, decode_camelot_format1_raw,
    decode_camelot_format2, decode_camelot_lz, decode_crawfish_lznp, decode_crawfish_lznp_raw,
    decode_culture_brain_lz, decode_diff_filter, decode_ecd_lzss, decode_eighting_4bpp_framed,
    decode_eighting_lz, decode_exient_dpcm4, decode_ez00, decode_griptonite_huff,
    decode_griptonite_lzrle, decode_griptonite_lzrle_v1, decode_griptonite_m3, decode_hudson80, decode_hudson_lz, decode_huffman, decode_humansoft_lz,
    decode_impa, decode_in2games_lzss, decode_jorudan_lz, decode_konami_dict, decode_konami_lzff,
    decode_konami_mugenborg_lz, decode_lha, decode_lh5_raw_framed, decode_lz11, decode_lz77, decode_majesco_nibble_rle,
    decode_metro3d_rle, decode_mindseye_lz, decode_mobius_lz, decode_mobius_lz12, decode_mobius_rle,
    decode_konami_kce_lz, decode_konami_kce_lz4, decode_namco_dict13, decode_natsume_le,
    decode_capcom_rmf_lz, decode_ns_lz,
    decode_nsp8, decode_pocket_aplib, decode_srw_affine, decode_vanguard_lzss,
    decode_pucrunch, decode_rare_ahuff, decode_rare_huff50, decode_raylight_pucrunch,
    decode_razorback_pucrunch, decode_refpack, decode_rle, decode_rle_excl,
    decode_rnc2, decode_sgga, decode_ff6_lzss, decode_shinen_lzsh, decode_shinen_lzss, decode_shinen_mode7, decode_silicon_dreams_rle,
    decode_tose_mdtp, decode_will_pack,
    decode_helixe_bitmask_rle, decode_spd1_rle, decode_stellvia_f2, decode_sting_lz16,
    decode_takara_dpcm, decode_tdk_be24_lz, decode_tonkinhouse_lz, decode_tose70, decode_treasure_lz,
    decode_visual_impact_rnc2, decode_vv_rle_tilemap, decode_webfoot_lz, decode_winkysoft_lz,
    decode_youkaidou_lzss, decode_zlib_notrailer, encode_a2m_lzss,
    encode_artoon_be24_lzss, encode_artoon_pack, encode_at4p, encode_av_chac, encode_av_chas, encode_banpresto_fc_lz,
    encode_bpe,
    encode_camelot_format0, encode_camelot_format1, encode_camelot_format1_raw,
    encode_camelot_format2, encode_crawfish_lznp, encode_culture_brain_lz, encode_diff16,
    encode_diff8, encode_ecd_lzss, encode_eighting_4bpp_framed, encode_eighting_lz,
    encode_exient_dpcm4, encode_ez00, encode_griptonite_huff, encode_griptonite_lzrle, encode_griptonite_lzrle_v1, encode_griptonite_m3,
    encode_hudson80, encode_hudson_lz, encode_huffman_4bit, encode_huffman_8bit,
    encode_humansoft_lz, encode_impa, encode_in2games_lzss, encode_jorudan_lz, encode_konami_dict,
    encode_konami_lzff, encode_konami_mugenborg_lz, encode_lha_lh5, encode_lh5_raw_framed, encode_lz11, encode_lz77, encode_lz77_vram,
    encode_majesco_nibble_rle, encode_metro3d_rle, encode_mindseye_lz, encode_mobius_lz, encode_mobius_lz12, encode_mobius_rle,
    encode_namco_dict13, encode_natsume_le, encode_nsp8, encode_pocket_aplib, encode_pucrunch_wrapped, encode_rare_ahuff,
    encode_konami_kce_lz, encode_konami_kce_lz4, encode_srw_affine, encode_vanguard_lzss,
    encode_capcom_rmf_lz, encode_ns_lz,
    encode_rare_huff50, encode_raylight_pucrunch, encode_razorback_pucrunch, encode_refpack,
    encode_rle, encode_rle_excl_byte, encode_rle_excl_halfword, encode_rnc2,
    encode_sgga_raw, encode_ff6_lzss, encode_shinen_lzsh, encode_shinen_lzss, encode_shinen_mode7, encode_silicon_dreams_rle,
    encode_tose_mdtp, encode_will_pack,
    encode_helixe_bitmask_rle, encode_spd1_rle, encode_stellvia_f2, encode_sting_lz16,
    encode_takara_dpcm, encode_tdk_be24_lz, encode_tonkinhouse_lz, encode_tose70, encode_treasure_lz,
    encode_visual_impact_rnc2, encode_vv_rle, encode_webfoot_lz_hdr8, encode_winkysoft_lz,
    encode_youkaidou_lzss, encode_zlib_notrailer, BpeSizeMode, Nsp8Mode,
    ARTOON_BE24_LZSS_MAX_OUTPUT, ARTOON_PACK_MAX_OUTPUT, ZLIB_NOTRAILER_MAX_OUTPUT,
    AV_CHAS_MAX_OUTPUT, BANPRESTO_FC_LZ_MAX_OUTPUT, BPE_MAX_OUTPUT, CAMELOT_LZ_MAX_OUTPUT,
    CRAWFISH_LZNP_MAX_OUTPUT,
    CULTURE_BRAIN_LZ_MAX_OUTPUT, DEFAULT_MAX_OUTPUT, ECD_LZSS_MAX_OUTPUT, EIGHTING_4BPP_MAX_OUTPUT,
    EIGHTING_LZ_MAX_OUTPUT, EXIENT_DPCM4_MAX_OUTPUT, GRIPTONITE_LZRLE_MAX_OUTPUT, GRIPTONITE_LZRLE_V1_MAX_OUTPUT, HUDSON80_MAX_OUTPUT, HUMANSOFT_LZ_MAX_OUTPUT,
    IMPA_MAX_OUTPUT, IN2GAMES_LZSS_MAX_OUTPUT, JORUDAN_LZ_MAX_OUTPUT, KONAMI_LZFF_MAX_OUTPUT,
    KONAMI_MUGENBORG_LZ_MAX_OUTPUT, LHA_MAX_OUTPUT, MAGIC_CRAWFISH_LZNP, MINDSEYE_LZ_MAX_OUTPUT,
    MOBIUS_LZ12_MAX_OUTPUT, MOBIUS_LZ_MAX_OUTPUT, NAMCO_DICT13_MAX_OUTPUT, POCKET_APLIB_MAX_OUTPUT, PUCRUNCH_MAX_OUTPUT, RARE_HUFF_MAX_OUTPUT,
    SRW_AFFINE_MAX_OUTPUT, VANGUARD_LZSS_MAX_OUTPUT,
    KONAMI_KCE_LZ_MAX_OUTPUT, KONAMI_KCE_LZ4_MAX_OUTPUT,
    CAPCOM_RMF_LZ_MAX_OUTPUT, NS_LZ_MAX_OUTPUT,
    RAYLIGHT_PUCRUNCH_MAX_OUTPUT, RAZORBACK_PUCRUNCH_MAX_OUTPUT, REFPACK_MAX_OUTPUT,
    RLE_EXCL_MAX_OUTPUT, RNC2_MAX_OUTPUT,
    HELIXE_BITMASK_RLE_MAX_OUTPUT, SGGA_MAX_OUTPUT, FF6_LZSS_MAX_OUTPUT, SHINEN_LZSH_MAX_OUTPUT, SHINEN_LZSS_MAX_OUTPUT,
    TOSE_MDTP_MAX_OUTPUT, WILL_PACK_MAX_OUTPUT,
    SILICON_DREAMS_RLE_MAX_OUTPUT, SPD1_RLE_MAX_OUTPUT, STELLVIA_F2_MAX_OUTPUT,
    TAKARA_DPCM_MAX_OUTPUT, TDK_BE24_LZ_MAX_OUTPUT, TONKINHOUSE_LZ_MAX_OUTPUT, TOSE70_MAX_OUTPUT,
    TREASURE_LZ_MAX_OUTPUT,
    VISUAL_IMPACT_RNC2_MAX_OUTPUT, VV_RLE_MAX_OUTPUT, WINKYSOFT_LZ_MAX_OUTPUT,
    YOUKAIDOU_LZSS_MAX_OUTPUT,
};
use gbakit::rom::formats::{
    alphadream_lz, deflate_streams, eurocom_edl, rfx_rar20, visual_impact,
};
use serde::Serialize;

use super::parse_offset;

/// Metadata for one registered `compress.*` codec.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct CodecDescriptor {
    /// Canonical `compress.*` format ID.
    pub id: &'static str,
    /// Whether `gbakit compress decode --codec <id>` is supported.
    pub decode: bool,
    /// Whether `gbakit compress encode --codec <id>` is supported.
    pub encode: bool,
    /// Accepted short aliases (case-insensitive).
    pub aliases: &'static [&'static str],
    /// Concise human-readable description.
    pub description: &'static str,
}

/// All registered `compress.*` codecs supported by `gbakit compress`.
pub const REGISTERED_CODECS: &[CodecDescriptor] = &[
    CodecDescriptor {
        id: "compress.bios-lz77",
        decode: true,
        encode: true,
        aliases: &["lz77", "bios-lz77", "bios-lz77-vram", "lz77-vram"],
        description: "GBA BIOS LZ77 (0x10, SWI 0x11 WRAM / 0x12 VRAM)",
    },
    CodecDescriptor {
        id: "compress.bios-lz11",
        decode: true,
        encode: true,
        aliases: &["lz11", "bios-lz11"],
        description: "Capcom / Nintendo Extended LZ11 (0x11)",
    },
    CodecDescriptor {
        id: "compress.bios-rle",
        decode: true,
        encode: true,
        aliases: &["rle", "bios-rle"],
        description: "GBA BIOS RLE (0x30, SWI 0x14 / 0x15)",
    },
    CodecDescriptor {
        id: "compress.bios-huffman",
        decode: true,
        encode: true,
        aliases: &["huffman", "bios-huffman", "huff4", "bios-huff4", "huff8", "bios-huff8"],
        description: "GBA BIOS Huffman 4-bit (0x24) / 8-bit (0x28) (SWI 0x13)",
    },
    CodecDescriptor {
        id: "compress.bios-diff",
        decode: true,
        encode: true,
        aliases: &["diff", "bios-diff", "diff8", "bios-diff8", "diff16", "bios-diff16"],
        description: "GBA BIOS Delta Filter Diff8bit (0x81) / Diff16bit (0x82)",
    },
    CodecDescriptor {
        id: "compress.rle-excl",
        decode: true,
        encode: true,
        aliases: &["rle-excl", "rle_excl", "rle-excl-halfword"],
        description: "RLE! byte/halfword flag-byte RLE",
    },
    CodecDescriptor {
        id: "compress.sgga",
        decode: true,
        encode: true,
        aliases: &["sgga"],
        description: "SGGA LZ + Canonical-Huffman / Elias-Gamma (SYSTUNPK)",
    },
    CodecDescriptor {
        id: "compress.at4p",
        decode: true,
        encode: true,
        aliases: &["at4p"],
        description: "Chunsoft AT4P (AT4PX/AT4PN) & AT3P LZ77 + 4bpp nibble-pattern",
    },
    CodecDescriptor {
        id: "compress.griptonite-m3",
        decode: true,
        encode: true,
        aliases: &["griptonite-m3", "griptonite_m3"],
        description: "Griptonite Mode-3 Elias-gamma LZ77 + dictionary RLE",
    },
    CodecDescriptor {
        id: "compress.griptonite-huff",
        decode: true,
        encode: true,
        aliases: &["griptonite-huff", "griptonite_huff"],
        description: "Griptonite canonical Huffman stream",
    },
    CodecDescriptor {
        id: "compress.sting-lz16",
        decode: true,
        encode: true,
        aliases: &["sting-lz16", "sting_lz16"],
        description: "Sting 16-bit split-stream LZ16",
    },
    CodecDescriptor {
        id: "compress.a2m-lzss",
        decode: true,
        encode: true,
        aliases: &["a2m-lzss", "a2m_lzss"],
        description: "A2M parameterized non-linear LZSS",
    },
    CodecDescriptor {
        id: "compress.bpe",
        decode: true,
        encode: true,
        aliases: &["bpe", "bpe-marvelous", "bpe-namco"],
        description: "Philip Gage Byte Pair Encoding (Marvelous / Namco)",
    },
    CodecDescriptor {
        id: "compress.natsume-le",
        decode: true,
        encode: true,
        aliases: &["natsume-le", "natsume_le"],
        description: "Natsume \"Le\" 2-bit-flag LZ77",
    },
    CodecDescriptor {
        id: "compress.ez00",
        decode: true,
        encode: true,
        aliases: &["ez00"],
        description: "EZ00 LZ77 + 3-tree canonical Huffman",
    },
    CodecDescriptor {
        id: "compress.nsp8",
        decode: true,
        encode: true,
        aliases: &["nsp8"],
        description: "NSP8 reverse-order LZ + RLE",
    },
    CodecDescriptor {
        id: "compress.rnc2",
        decode: true,
        encode: true,
        aliases: &["rnc2"],
        description: "Rob Northen Compression v2 (RNC\\x02)",
    },
    CodecDescriptor {
        id: "compress.humansoft-lz",
        decode: true,
        encode: true,
        aliases: &["humansoft-lz", "humansoft_lz"],
        description: "Human Soft prefix-code LZ77 (Kraft-complete length/distance tables)",
    },
    CodecDescriptor {
        id: "compress.winkysoft-lz",
        decode: true,
        encode: true,
        aliases: &["winkysoft-lz", "winkysoft_lz"],
        description: "Winkysoft / Konami 13-bit dual-mode LZSS",
    },
    CodecDescriptor {
        id: "compress.lha-lh5",
        decode: true,
        encode: true,
        aliases: &["lha-lh5", "lha_lh5", "lh5"],
        description: "Level-0 LHA / LZH (-lh5-/-lh4-/-lh0-) canonical-Huffman LZSS with CRC-16",
    },
    CodecDescriptor {
        id: "compress.artoon-pack",
        decode: true,
        encode: true,
        aliases: &["artoon-pack", "artoon_pack", "artoon-lz"],
        description: "Artoon 0x753x compression (Mode 3 split-plane RLE/ramp & Mode 4 Kosinski LZSS)",
    },
    CodecDescriptor {
        id: "compress.treasure-lz",
        decode: true,
        encode: true,
        aliases: &["treasure-lz", "treasure_lz"],
        description: "Treasure 4-class byte-token LZSS (0x80/0x40/0x20 back-refs, 0x01..0x1F lits)",
    },
    CodecDescriptor {
        id: "compress.crawfish-lznp",
        decode: true,
        encode: true,
        aliases: &["crawfish-lznp", "crawfish_lznp", "lznp"],
        description: "Crawfish / HotGen LZNP (framed LZNP + raw LSB-first LZSS with dist==0 EOF)",
    },
    CodecDescriptor {
        id: "compress.impa",
        decode: true,
        encode: true,
        aliases: &["impa"],
        description: "IMPA MSB-first sentinel-bit LZSS (9-byte header + negative-offset back-refs)",
    },
    CodecDescriptor {
        id: "compress.rare-huff50",
        decode: true,
        encode: true,
        aliases: &["rare-huff50", "rare_huff50"],
        description: "Rare GBA Static Huffman (0x50 + u24_le size + RLE frequency table + LSB-first bitstream)",
    },
    CodecDescriptor {
        id: "compress.rare-ahuff",
        decode: true,
        encode: true,
        aliases: &["rare-ahuff", "rare_ahuff"],
        description: "Rare GBA Adaptive Huffman (0x60 + u24_le size + dynamic FGK/Vitter tree + 0x100 EOF)",
    },
    CodecDescriptor {
        id: "compress.jorudan-lz",
        decode: true,
        encode: true,
        aliases: &["jorudan-lz", "jorudan_lz"],
        description: "Jorudan 0xC0 4:12 MSB-first LZSS (8-byte LE header + exact comp_size payload)",
    },
    CodecDescriptor {
        id: "compress.ecd-lzss",
        decode: true,
        encode: true,
        aliases: &["ecd-lzss", "ecd_lzss", "ecd"],
        description: "AI / Hudson / Banpresto / Rocket Company ECD\\x01 / ECD\\x00 10-bit ring-buffer LZSS",
    },
    CodecDescriptor {
        id: "compress.culture-brain-lz",
        decode: true,
        encode: true,
        aliases: &["culture-brain-lz", "culture_brain_lz", "cb-lz"],
        description: "Culture Brain MSB-flag hybrid 1-byte/2-byte LZ77 (4-byte LE uncompressed size)",
    },
    CodecDescriptor {
        id: "studio.vv-rle-tilemap",
        decode: true,
        encode: true,
        aliases: &["vv-rle", "vv_rle"],
        description: "Vicarious Visions 16-bit row-indexed RLE tilemap codec (0x8000 repeat / 0xC000 literal run)",
    },
    CodecDescriptor {
        id: "audio.exient-dpcm4",
        decode: true,
        encode: true,
        aliases: &["exient-dpcm4", "exient_dpcm4"],
        description: "Exient XGS 4-bit quadratic DPCM audio codec (low nibble first, clamped signed 8-bit PCM)",
    },
    CodecDescriptor {
        id: "compress.eighting-4bpp",
        decode: true,
        encode: true,
        aliases: &["eighting-4bpp", "eighting_4bpp"],
        description: "Eighting 4bpp column-nibble tile compression (2-byte LE tile count prefix in CLI framing)",
    },
    CodecDescriptor {
        id: "compress.mindseye-lz",
        decode: true,
        encode: true,
        aliases: &["mindseye-lz", "mindseye_lz"],
        description: "Mind's Eye dynamic-window bitstream LZ (4-byte LE uncompressed size + interleaved gamma length)",
    },
    CodecDescriptor {
        id: "compress.konami-mugenborg-lz",
        decode: true,
        encode: true,
        aliases: &["konami-mugenborg-lz", "konami_mugenborg_lz", "mugenborg-lz"],
        description: "Konami Mugenborg LSB-BE16 LZSS (short 2..5 + long 3..256 backrefs, 0x0000 EOF sentinel)",
    },
    CodecDescriptor {
        id: "compress.in2games-lzss",
        decode: true,
        encode: true,
        aliases: &["in2games-lzss", "in2games_lzss"],
        description: "In2Games / Cosmigo 8-byte-headered Okumura 4096-byte ring-buffer LZSS tile codec",
    },
    CodecDescriptor {
        id: "compress.shinen-lzss",
        decode: true,
        encode: true,
        aliases: &["shinen-lzss", "shinen_lzss"],
        description: "Shin'en Multimedia u32_le-length Okumura 4096-byte ring-buffer LZSS codec",
    },
    CodecDescriptor {
        id: "compress.visual-impact-rnc2",
        decode: true,
        encode: true,
        aliases: &["visual-impact-rnc2", "visual_impact_rnc2", "vi-rnc2"],
        description: "Visual Impact 0x12345678-prefixed headerless RNC Method 2 bitstream codec",
    },
    CodecDescriptor {
        id: "compress.helixe-bitmask-rle",
        decode: true,
        encode: true,
        aliases: &["helixe-bitmask-rle", "helixe_bitmask_rle"],
        description: "Helixe Studios 64-bit / 32-bit MSB-first Bitmask-RLE 8bpp/4bpp tile codec",
    },
    CodecDescriptor {
        id: "compress.razorback-pucrunch",
        decode: true,
        encode: true,
        aliases: &["razorback-pucrunch", "razorback_pucrunch"],
        description: "Razorback Developments headerless 6-byte compact PuCrunch bitstream codec",
    },
    CodecDescriptor {
        id: "compress.mobius-lz12",
        decode: true,
        encode: true,
        aliases: &["mobius-lz12", "mobius_lz12"],
        description: "Mobius Entertainment 12-bit LSB-first 0x0000-terminated LZSS codec",
    },
    CodecDescriptor {
        id: "compress.silicon-dreams-rle",
        decode: true,
        encode: true,
        aliases: &["silicon-dreams-rle", "silicon_dreams_rle"],
        description: "Silicon Dreams / EA PackBits byte-RLE sprite codec (0x01/0x02 header, 0x80 EOF, 0xCD 4B align pad)",
    },
    CodecDescriptor {
        id: "compress.tose-70",
        decode: true,
        encode: true,
        aliases: &["tose-70", "tose_70", "tose70"],
        description: "TOSE 0x70 hybrid LZSS + canonical Huffman + post-filter compression (v1 & v2)",
    },
    CodecDescriptor {
        id: "compress.hudson-80",
        decode: true,
        encode: true,
        aliases: &["hudson-80", "hudson_80", "hudson80"],
        description: "Hudson Soft 0x80/0x90/0xE0 BPE + 16-bit ring-buffer LZSS compression",
    },
    CodecDescriptor {
        id: "compress.majesco-nibble-rle",
        decode: true,
        encode: true,
        aliases: &["majesco-nibble-rle", "majesco_nibble_rle"],
        description: "Majesco / Digital Factory 8-slice 4bpp nibble-RLE sprite codec (Boxing Fever)",
    },
    CodecDescriptor {
        id: "compress.metro3d-rle",
        decode: true,
        encode: true,
        aliases: &["metro3d-rle", "metro3d_rle"],
        description: "THQ / Metro3D double-byte RLE keyframe codec ([b, b, 0x01] EOF)",
    },
    CodecDescriptor {
        id: "compress.mobius-rle",
        decode: true,
        encode: true,
        aliases: &["mobius-rle", "mobius_rle"],
        description: "Mobius Entertainment row-based scanline RLE 4bpp sprite codec (32B default row width, 0xFF EOF)",
    },
    CodecDescriptor {
        id: "compress.eighting-lz",
        decode: true,
        encode: true,
        aliases: &["eighting-lz", "eighting_lz"],
        description: "Eighting byte-run / 8-bit-displacement LZ compression (Eyeshield 21)",
    },
    CodecDescriptor {
        id: "compress.stellvia-f2",
        decode: true,
        encode: true,
        aliases: &["stellvia-f2", "stellvia_f2", "f2"],
        description: "Uchuu no Stellvia \"F2\" zero-byte bitmask 4bpp tile compression",
    },
    CodecDescriptor {
        id: "compress.av-chas",
        decode: true,
        encode: true,
        aliases: &["av-chas", "av_chas", "chas", "av-chac", "av_chac"],
        description: "Amusement Vision CHAR/CHAC RLE / CHAS Okumura LZSS character compression (Shining Force)",
    },
    CodecDescriptor {
        id: "compress.spd1-rle",
        decode: true,
        encode: true,
        aliases: &["spd1-rle", "spd1_rle", "warioware-rle"],
        description: "Nintendo SPD1 / WarioWare 2-stage DMA3-RLE + 4bpp bitpack compression",
    },
    CodecDescriptor {
        id: "compress.youkaidou-lzss",
        decode: true,
        encode: true,
        aliases: &["youkaidou-lzss", "youkaidou_lzss"],
        description: "Starfish / Youkaidou BE-u32 MSB-bitstream Okumura LZSS compression",
    },
    CodecDescriptor {
        id: "compress.takara-dpcm",
        decode: true,
        encode: true,
        aliases: &["takara-dpcm", "takara_dpcm"],
        description: "Takara / Winkysoft 4-mode bitstream DPCM/RLE voice compression (Inuyasha)",
    },
    CodecDescriptor {
        id: "compress.tonkinhouse-lz",
        decode: true,
        encode: true,
        aliases: &["tonkinhouse-lz", "tonkinhouse_lz"],
        description: "Tonkin House variable-width MSB-bitstream LZ77 compression (Princess Blue)",
    },
    CodecDescriptor {
        id: "compress.konami-lzff",
        decode: true,
        encode: true,
        aliases: &["konami-lzff", "konami_lzff"],
        description: "Konami KCE self-terminating (0xFF) LZSS with 10-bit/4-bit backrefs and literal runs (Kinniku Banzuke)",
    },
    CodecDescriptor {
        id: "compress.tdk-be24-lz",
        decode: true,
        encode: true,
        aliases: &["tdk-be24-lz", "tdk_be24_lz"],
        description: "TDK Core / Success 24-bit big-endian length-prefixed LZSS (Cardcaptor Sakura, Shimura Ken)",
    },
    CodecDescriptor {
        id: "compress.banpresto-fc-lz",
        decode: true,
        encode: true,
        aliases: &["banpresto-fc-lz", "banpresto_fc_lz"],
        description: "Banpresto NUL-terminated 0xFC absolute-offset LZ + pattern-repeat RLE (Dragon Drive)",
    },
    CodecDescriptor {
        id: "compress.shinen-lzsh",
        decode: true,
        encode: true,
        aliases: &["shinen-lzsh", "shinen_lzsh", "lzsh"],
        description: "Shin'en Multimedia LZSH Okumura LZSS compression with 4096-byte 0x20-filled ring buffer (Maya the Bee 1 & 2)",
    },
    CodecDescriptor {
        id: "compress.mobius-lz",
        decode: true,
        encode: true,
        aliases: &["mobius-lz", "mobius_lz"],
        description: "Mobius Entertainment u32-prefixed 9-bit sliding-window LZ compression (Bionicle, Max Payne, Inspector Gadget)",
    },
    CodecDescriptor {
        id: "compress.refpack",
        decode: true,
        encode: true,
        aliases: &["refpack", "qfs", "ea-refpack"],
        description: "EA RefPack / QFS (0x10 0xFB) byte-aligned LZ77 compression (Pinky and the Brain, Robot Wars, Looney Tunes)",
    },
    CodecDescriptor {
        id: "compress.raylight-pucrunch",
        decode: true,
        encode: true,
        aliases: &["raylight-pucrunch", "raylight_pucrunch"],
        description: "Raylight Studios Blue Roses 9-byte Compact PuCrunch (Street Racing Syndicate, Big Mutha Truckers)",
    },
    CodecDescriptor {
        id: "compress.griptonite-lzrle",
        decode: true,
        encode: true,
        aliases: &["griptonite-lzrle", "griptonite_lzrle"],
        description: "Griptonite Games 0x70-headed LZ-RLE compression (Harry Potter, Lord of the Rings, Lemony Snicket)",
    },
    CodecDescriptor {
        id: "compress.raw-lh5",
        decode: true,
        encode: true,
        aliases: &["raw-lh5", "raw_lh5", "lh5-raw"],
        description: "Headerless raw LHA -lh5- (8 KiB canonical-Huffman LZSS) with u32 LE size framing (comm-010, MIT P3/P4)",
    },
    CodecDescriptor {
        id: "compress.will-pack",
        decode: true,
        encode: true,
        aliases: &["will-pack", "will_pack"],
        description: "Will / comm-010 / Battle B-Daman 4-method compression (Raw, LZSS16, Raw LHA -lh5-, Bit-LZ77)",
    },
    CodecDescriptor {
        id: "compress.ff6-lzss",
        decode: true,
        encode: true,
        aliases: &["ff6-lzss", "ff6_lzss"],
        description: "Final Fantasy VI Advance SNES-port LZSS (u16 LE comp_size, 2048-byte ring @ 0x7DE, LSB flags)",
    },
    CodecDescriptor {
        id: "compress.tose-mdtp",
        decode: true,
        encode: true,
        aliases: &["tose-mdtp", "tose_mdtp", "mdtp"],
        description: "TOSE / Nintendo MDTP self-framed escape-0xFF RLE map-plane compression (Densetsu no Stafy 2/3)",
    },
    CodecDescriptor {
        id: "compress.artoon-be24-lzss",
        decode: true,
        encode: true,
        aliases: &["artoon-be24-lzss", "artoon_be24_lzss"],
        description: "Artoon headerless u24 BE Kosinski-variant LZSS (Yoshi Topsy-Turvy)",
    },
    CodecDescriptor {
        id: "compress.zlib-notrailer",
        decode: true,
        encode: true,
        aliases: &["zlib-notrailer", "zlib_notrailer"],
        description: "ZLIB-headered raw DEFLATE without 4-byte Adler-32 trailer (An American Tail)",
    },
    CodecDescriptor {
        id: "compress.namco-dict13",
        decode: true,
        encode: true,
        aliases: &["namco-dict13", "namco_dict13", "dict13"],
        description: "Namco 13-bit MSB-first packed dictionary bitstream with 0x1FFF EOS (Mojipittan Advance)",
    },
    CodecDescriptor {
        id: "compress.vanguard-lzss",
        decode: true,
        encode: true,
        aliases: &["vanguard-lzss", "vanguard_lzss"],
        description: "Vanguard / Bandai Okumura 4096-byte zero-initialized LZSS (init 0xFEE, SD Gundam G Generation Advance)",
    },
    CodecDescriptor {
        id: "compress.srw-affine",
        decode: true,
        encode: true,
        aliases: &["srw-affine", "srw_affine"],
        description: "Banpresto SRW per-slot 8-bit-mask delta-compressed GBA affine matrix stream with 0xFFFF EOS (Super Robot Taisen OG2)",
    },
    CodecDescriptor {
        id: "compress.konami-kce-lz",
        decode: true,
        encode: true,
        aliases: &["konami-kce-lz", "konami_kce_lz", "kce-lz"],
        description: "Konami KCE MSB-first 2048-byte ring-buffer bitstream LZSS (codec 3; Monster Gate 1 & 2, JP3 Park Builder)",
    },
    CodecDescriptor {
        id: "compress.konami-kce-lz4",
        decode: true,
        encode: true,
        aliases: &["konami-kce-lz4", "konami_kce_lz4", "kce-lz4"],
        description: "Konami KCE LSB-first self-terminating bitstream LZSS with 0x0000 EOS (codec 4; Monster Gate 1 & 2, JP3 Park Builder)",
    },
    CodecDescriptor {
        id: "compress.ns-lz",
        decode: true,
        encode: true,
        aliases: &["ns-lz", "ns_lz"],
        description: "Epoch / Sunsoft ns\\xFF\\xFF 2-mode MSB-first bitstream LZSS (Shanghai Advance, Angelic Layer)",
    },
    CodecDescriptor {
        id: "compress.capcom-rmf-lz",
        decode: true,
        encode: true,
        aliases: &["capcom-rmf-lz", "capcom_rmf_lz", "rmf-lz"],
        description: "Capcom Rockman & Forte / Mega Man & Bass MSB-first flag-byte LZ77 (6-bit len, 10-bit dist)",
    },
    CodecDescriptor {
        id: "compress.griptonite-lzrle-v1",
        decode: true,
        encode: true,
        aliases: &["griptonite-lzrle-v1", "griptonite_lzrle_v1"],
        description: "Griptonite Games v1 self-terminating LZ-RLE stream with un-biased counts (LOTR: The Two Towers)",
    },
    CodecDescriptor {
        id: "compress.pocket-aplib",
        decode: true,
        encode: true,
        aliases: &["pocket-aplib", "pocket_aplib"],
        description: "Pocket Studios 32-bit MSB-first adaptive-literal aPLib-variant stream (Haunted Mansion, Rocket Power, Star Wars)",
    },
    CodecDescriptor {
        id: "compress.webfoot-lz",
        decode: true,
        encode: true,
        aliases: &["webfoot-lz", "webfoot_lz"],
        description: "Webfoot Technologies 32-bit MSB-first bitstream LZ",
    },
    CodecDescriptor {
        id: "compress.camelot-lz",
        decode: true,
        encode: true,
        aliases: &[
            "camelot-lz",
            "camelot_lz",
            "camelot-lz0",
            "camelot-lz1",
            "camelot-lz1-raw",
            "camelot-lz2",
        ],
        description: "Camelot LZ (Format 0 / Format 1 / Format 2 MTF)",
    },
    CodecDescriptor {
        id: "compress.pucrunch",
        decode: true,
        encode: true,
        aliases: &["pucrunch"],
        description: "Pasi Ojala PuCrunch LZ77 + RLE",
    },
    CodecDescriptor {
        id: "compress.alphadream-lz",
        decode: true,
        encode: true,
        aliases: &["alphadream-lz", "alphadream_lz"],
        description: "AlphaDream LZ / RLE / zero-interleave stream",
    },
    CodecDescriptor {
        id: "compress.visual-impact-lz87",
        decode: true,
        encode: true,
        aliases: &["visual-impact-lz87", "visual_impact_lz87", "lz87"],
        description: "Visual Impact LZ87 (Okumura LZSS)",
    },
    CodecDescriptor {
        id: "compress.gzip",
        decode: true,
        encode: true,
        aliases: &["gzip"],
        description: "RFC 1952 GZIP DEFLATE stream",
    },
    CodecDescriptor {
        id: "compress.zlib",
        decode: true,
        encode: true,
        aliases: &["zlib"],
        description: "RFC 1950 ZLIB DEFLATE stream",
    },
    CodecDescriptor {
        id: "compress.rfx-rar20",
        decode: true,
        encode: false,
        aliases: &["rfx-rar20", "rfx_rar20", "rar20"],
        description: "RFX / Rare RAR 2.0 bitstream (decode only)",
    },
    CodecDescriptor {
        id: "compress.eurocom-edl",
        decode: true,
        encode: false,
        aliases: &["eurocom-edl", "eurocom_edl", "edl"],
        description: "Eurocom EDL Huffman + LZ77 / stored block (decode only)",
    },
];

#[derive(Subcommand, Debug)]
pub enum CompressCommands {
    /// List all supported compression codecs, capabilities, and short aliases
    List,
    /// Decode a compressed stream using any supported codec
    Decode {
        /// Codec ID or short alias (see `gbakit compress list`)
        #[arg(long = "codec")]
        codec: String,
        /// Input file (compressed stream or ROM image)
        input: PathBuf,
        /// Byte offset into the input file (decimal or 0x hex; default: 0)
        #[arg(long = "offset", default_value = "0")]
        offset: String,
        /// Output path for the raw decompressed bytes
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
    },
    /// Encode raw bytes using any encoder-capable GBA BIOS or studio codec
    Encode {
        /// Codec ID or short alias (e.g. bios-lz77, bios-lz77-vram, bios-rle, bios-huff4, bios-huff8, bios-diff8, bios-diff16, rnc2, gzip, ...)
        #[arg(long = "codec")]
        codec: String,
        /// Input file containing raw uncompressed bytes
        input: PathBuf,
        /// Output path for the compressed stream
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
        /// Overwrite an existing output file
        #[arg(long = "force")]
        force: bool,
    },
    /// Legacy alias: decode GBA BIOS LZ77 (0x10) stream at offset
    #[command(name = "decode-lz77")]
    DecodeLz77 {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode Capcom/Nintendo Extended LZ11 (0x11) stream at offset
    #[command(name = "decode-lz11")]
    DecodeLz11 {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode Hudson Soft LZ (0x48 / HLZ) stream at offset
    #[command(name = "decode-hudson", alias = "decode-hudson-lz")]
    DecodeHudson {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode Konami Dictionary / Huffman (0x4B) stream at offset
    #[command(name = "decode-konami", alias = "decode-konami-dict")]
    DecodeKonami {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode Shin'en Mode 7 Delta RLE (0x53) stream at offset
    #[command(name = "decode-shinen", alias = "decode-shinen-mode7")]
    DecodeShinen {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode GBA BIOS Huffman (0x24 / 0x28) stream at offset
    #[command(name = "decode-huffman")]
    DecodeHuffman {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode GBA BIOS Diff8/Diff16 (0x81 / 0x82) stream at offset
    #[command(name = "decode-diff")]
    DecodeDiff {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
    /// Legacy alias: decode GBA BIOS RLE (0x30) stream at offset
    #[command(name = "decode-rle")]
    DecodeRle {
        input: PathBuf,
        offset: String,
        output: PathBuf,
    },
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

/// Decode a compressed byte slice with any supported codec, returning
/// `(canonical_codec_id, decoded_bytes, compressed_len)`.
pub fn decode_with_codec(codec: &str, slice: &[u8]) -> Result<(&'static str, Vec<u8>, usize), String> {
    match codec.trim().to_ascii_lowercase().as_str() {
        "lz77" | "bios-lz77" | "bios-lz77-vram" | "lz77-vram" | "compress.bios-lz77" => {
            let out = decode_lz77(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bios-lz77", out.bytes, out.consumed))
        }
        "lz11" | "bios-lz11" | "compress.bios-lz11" => {
            let out = decode_lz11(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bios-lz11", out.bytes, out.consumed))
        }
        "rle" | "bios-rle" | "compress.bios-rle" => {
            let out = decode_rle(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bios-rle", out.bytes, out.consumed))
        }
        "huffman" | "bios-huffman" | "huff4" | "bios-huff4" | "huff8" | "bios-huff8"
        | "compress.bios-huffman" => {
            let out = decode_huffman(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bios-huffman", out.bytes, out.consumed))
        }
        "diff" | "bios-diff" | "diff8" | "bios-diff8" | "diff16" | "bios-diff16"
        | "compress.bios-diff" => {
            let out = decode_diff_filter(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bios-diff", out.bytes, out.consumed))
        }
        "hudson" | "hudson-lz" | "hudson_lz" => {
            let out = decode_hudson_lz(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("hudson-lz", out.bytes, out.consumed))
        }
        "konami" | "konami-dict" | "konami_dict" => {
            let out = decode_konami_dict(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("konami-dict", out.bytes, out.consumed))
        }
        "shinen" | "shinen-mode7" | "shinen_mode7" => {
            let out = decode_shinen_mode7(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("shinen-mode7", out.bytes, out.consumed))
        }
        "rle-excl" | "rle_excl" | "rle-excl-halfword" | "compress.rle-excl" => {
            let out = decode_rle_excl(slice, RLE_EXCL_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.rle-excl", out.bytes, out.consumed))
        }
        "sgga" | "compress.sgga" => {
            let out = decode_sgga(slice, SGGA_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.sgga", out.bytes, out.consumed))
        }
        "at4p" | "compress.at4p" => {
            let out = decode_at4p(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.at4p", out.bytes, out.consumed))
        }
        "griptonite-m3" | "griptonite_m3" | "compress.griptonite-m3" => {
            let out =
                decode_griptonite_m3(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-m3", out.bytes, out.consumed))
        }
        "griptonite-huff" | "griptonite_huff" | "compress.griptonite-huff" => {
            let out =
                decode_griptonite_huff(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-huff", out.bytes, out.consumed))
        }
        "sting-lz16" | "sting_lz16" | "compress.sting-lz16" => {
            let out = decode_sting_lz16(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.sting-lz16", out.bytes, out.consumed))
        }
        "a2m-lzss" | "a2m_lzss" | "compress.a2m-lzss" => {
            let out = decode_a2m_lzss(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.a2m-lzss", out.bytes, out.consumed))
        }
        "natsume-le" | "natsume_le" | "compress.natsume-le" => {
            let out = decode_natsume_le(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.natsume-le", out.bytes, out.consumed))
        }
        "ez00" | "compress.ez00" => {
            let out = decode_ez00(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.ez00", out.bytes, out.consumed))
        }
        "nsp8" | "compress.nsp8" => {
            let out = decode_nsp8(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.nsp8", out.bytes, out.consumed))
        }
        "webfoot-lz" | "webfoot_lz" | "compress.webfoot-lz" => {
            let out = decode_webfoot_lz(slice, DEFAULT_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.webfoot-lz", out.bytes, out.consumed))
        }
        "camelot-lz" | "camelot_lz" | "compress.camelot-lz" => {
            let out =
                decode_camelot_lz(slice, CAMELOT_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", out.bytes, out.consumed))
        }
        "camelot-lz0" | "camelot_lz0" => {
            let out =
                decode_camelot_format0(slice, CAMELOT_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", out.bytes, out.consumed))
        }
        "camelot-lz1" | "camelot_lz1" => {
            let out =
                decode_camelot_format1(slice, CAMELOT_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", out.bytes, out.consumed))
        }
        "camelot-lz1-raw" | "camelot_lz1_raw" | "camelot-decomp3" => {
            let out = decode_camelot_format1_raw(slice, CAMELOT_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", out.bytes, out.consumed))
        }
        "camelot-lz2" | "camelot_lz2" | "camelot-lz2-mtf" => {
            let out =
                decode_camelot_format2(slice, CAMELOT_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", out.bytes, out.consumed))
        }
        "pucrunch" | "compress.pucrunch" => {
            let out = decode_pucrunch(slice, PUCRUNCH_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.pucrunch", out.bytes, out.consumed))
        }
        "bpe" | "compress.bpe" => {
            let out = decode_bpe_marvelous(slice, BPE_MAX_OUTPUT)
                .or_else(|_| decode_bpe_namco(slice, BPE_MAX_OUTPUT))
                .map_err(|e| e.to_string())?;
            Ok(("compress.bpe", out.bytes, out.consumed))
        }
        "bpe-marvelous" | "bpe_marvelous" => {
            let out = decode_bpe_marvelous(slice, BPE_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bpe", out.bytes, out.consumed))
        }
        "bpe-namco" | "bpe_namco" => {
            let out = decode_bpe_namco(slice, BPE_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.bpe", out.bytes, out.consumed))
        }
        "rnc2" | "compress.rnc2" => {
            let out = decode_rnc2(slice, RNC2_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.rnc2", out.bytes, out.consumed))
        }
        "humansoft-lz" | "humansoft_lz" | "compress.humansoft-lz" => {
            let out =
                decode_humansoft_lz(slice, HUMANSOFT_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.humansoft-lz", out.bytes, out.consumed))
        }
        "winkysoft-lz" | "winkysoft_lz" | "compress.winkysoft-lz" => {
            let out =
                decode_winkysoft_lz(slice, WINKYSOFT_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.winkysoft-lz", out.bytes, out.consumed))
        }
        "lha-lh5" | "lha_lh5" | "lh5" | "compress.lha-lh5" => {
            let out = decode_lha(slice, LHA_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.lha-lh5", out.bytes, out.consumed))
        }
        "artoon-pack" | "artoon_pack" | "artoon-lz" | "compress.artoon-pack" => {
            let out =
                decode_artoon_pack(slice, ARTOON_PACK_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.artoon-pack", out.bytes, out.consumed))
        }
        "treasure-lz" | "treasure_lz" | "compress.treasure-lz" => {
            let out =
                decode_treasure_lz(slice, TREASURE_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.treasure-lz", out.bytes, out.consumed))
        }
        "crawfish-lznp" | "crawfish_lznp" | "lznp" | "compress.crawfish-lznp" => {
            let out = if slice.starts_with(MAGIC_CRAWFISH_LZNP) {
                decode_crawfish_lznp(slice, CRAWFISH_LZNP_MAX_OUTPUT)
            } else {
                decode_crawfish_lznp_raw(slice, CRAWFISH_LZNP_MAX_OUTPUT)
            }
            .map_err(|e| e.to_string())?;
            Ok(("compress.crawfish-lznp", out.bytes, out.consumed))
        }
        "impa" | "compress.impa" => {
            let out = decode_impa(slice, IMPA_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.impa", out.bytes, out.consumed))
        }
        "rare-huff50" | "rare_huff50" | "compress.rare-huff50" => {
            let out = decode_rare_huff50(slice, RARE_HUFF_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.rare-huff50", out.bytes, out.consumed))
        }
        "rare-ahuff" | "rare_ahuff" | "compress.rare-ahuff" => {
            let out = decode_rare_ahuff(slice, RARE_HUFF_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.rare-ahuff", out.bytes, out.consumed))
        }
        "jorudan-lz" | "jorudan_lz" | "compress.jorudan-lz" => {
            let out = decode_jorudan_lz(slice, JORUDAN_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.jorudan-lz", out.bytes, out.consumed))
        }
        "ecd-lzss" | "ecd_lzss" | "ecd" | "compress.ecd-lzss" => {
            let out = decode_ecd_lzss(slice, ECD_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.ecd-lzss", out.bytes, out.consumed))
        }
        "culture-brain-lz" | "culture_brain_lz" | "cb-lz" | "compress.culture-brain-lz" => {
            let out = decode_culture_brain_lz(slice, CULTURE_BRAIN_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.culture-brain-lz", out.bytes, out.consumed))
        }
        "vv-rle" | "vv_rle" | "studio.vv-rle-tilemap" => {
            let out = decode_vv_rle_tilemap(slice, VV_RLE_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("studio.vv-rle-tilemap", out.bytes, out.consumed))
        }
        "exient-dpcm4" | "exient_dpcm4" | "audio.exient-dpcm4" => {
            let out =
                decode_exient_dpcm4(slice, EXIENT_DPCM4_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("audio.exient-dpcm4", out.bytes, out.consumed))
        }
        "eighting-4bpp" | "eighting_4bpp" | "compress.eighting-4bpp" => {
            let out = decode_eighting_4bpp_framed(slice, EIGHTING_4BPP_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.eighting-4bpp", out.bytes, out.consumed))
        }
        "mindseye-lz" | "mindseye_lz" | "compress.mindseye-lz" => {
            let out =
                decode_mindseye_lz(slice, MINDSEYE_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.mindseye-lz", out.bytes, out.consumed))
        }
        "konami-mugenborg-lz" | "konami_mugenborg_lz" | "mugenborg-lz"
        | "compress.konami-mugenborg-lz" => {
            let out = decode_konami_mugenborg_lz(slice, KONAMI_MUGENBORG_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.konami-mugenborg-lz", out.bytes, out.consumed))
        }
        "in2games-lzss" | "in2games_lzss" | "compress.in2games-lzss" => {
            let out =
                decode_in2games_lzss(slice, IN2GAMES_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.in2games-lzss", out.bytes, out.consumed))
        }
        "shinen-lzss" | "shinen_lzss" | "compress.shinen-lzss" => {
            let out =
                decode_shinen_lzss(slice, SHINEN_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.shinen-lzss", out.bytes, out.consumed))
        }
        "visual-impact-rnc2" | "visual_impact_rnc2" | "vi-rnc2" | "compress.visual-impact-rnc2" => {
            let out = decode_visual_impact_rnc2(slice, VISUAL_IMPACT_RNC2_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.visual-impact-rnc2", out.bytes, out.consumed))
        }
        "helixe-bitmask-rle" | "helixe_bitmask_rle" | "compress.helixe-bitmask-rle" => {
            let out = decode_helixe_bitmask_rle(slice, HELIXE_BITMASK_RLE_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.helixe-bitmask-rle", out.bytes, out.consumed))
        }
        "razorback-pucrunch" | "razorback_pucrunch" | "compress.razorback-pucrunch" => {
            let out = decode_razorback_pucrunch(slice, RAZORBACK_PUCRUNCH_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.razorback-pucrunch", out.bytes, out.consumed))
        }
        "mobius-lz12" | "mobius_lz12" | "compress.mobius-lz12" => {
            let out = decode_mobius_lz12(slice, MOBIUS_LZ12_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.mobius-lz12", out.bytes, out.consumed))
        }
        "silicon-dreams-rle" | "silicon_dreams_rle" | "compress.silicon-dreams-rle" => {
            let out = decode_silicon_dreams_rle(slice, SILICON_DREAMS_RLE_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.silicon-dreams-rle", out.bytes, out.consumed))
        }
        "tose-70" | "tose_70" | "tose70" | "compress.tose-70" => {
            let out = decode_tose70(slice, TOSE70_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.tose-70", out.bytes, out.consumed))
        }
        "hudson-80" | "hudson_80" | "hudson80" | "compress.hudson-80" => {
            let out = decode_hudson80(slice, HUDSON80_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.hudson-80", out.bytes, out.consumed))
        }
        "majesco-nibble-rle" | "majesco_nibble_rle" | "compress.majesco-nibble-rle" => {
            let (bytes, consumed) =
                decode_majesco_nibble_rle(slice).map_err(|e| e.to_string())?;
            Ok(("compress.majesco-nibble-rle", bytes, consumed))
        }
        "metro3d-rle" | "metro3d_rle" | "compress.metro3d-rle" => {
            let (bytes, consumed) = decode_metro3d_rle(slice).map_err(|e| e.to_string())?;
            Ok(("compress.metro3d-rle", bytes, consumed))
        }
        "mobius-rle" | "mobius_rle" | "compress.mobius-rle" => {
            let (bytes, consumed, _) =
                decode_mobius_rle(slice, gbakit::compress::MOBIUS_RLE_DEFAULT_ROW_WIDTH)
                    .map_err(|e| e.to_string())?;
            Ok(("compress.mobius-rle", bytes, consumed))
        }
        "eighting-lz" | "eighting_lz" | "compress.eighting-lz" => {
            let out =
                decode_eighting_lz(slice, EIGHTING_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.eighting-lz", out.bytes, out.consumed))
        }
        "stellvia-f2" | "stellvia_f2" | "f2" | "compress.stellvia-f2" => {
            let out =
                decode_stellvia_f2(slice, STELLVIA_F2_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.stellvia-f2", out.bytes, out.consumed))
        }
        "av-chas" | "av_chas" | "chas" | "av-chac" | "av_chac" | "compress.av-chas" => {
            let out = decode_av_chas(slice, AV_CHAS_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.av-chas", out.bytes, out.consumed))
        }
        "spd1-rle" | "spd1_rle" | "warioware-rle" | "compress.spd1-rle" => {
            let out = decode_spd1_rle(slice, SPD1_RLE_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.spd1-rle", out.bytes, out.consumed))
        }
        "youkaidou-lzss" | "youkaidou_lzss" | "compress.youkaidou-lzss" => {
            let out = decode_youkaidou_lzss(slice, YOUKAIDOU_LZSS_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.youkaidou-lzss", out.bytes, out.consumed))
        }
        "takara-dpcm" | "takara_dpcm" | "compress.takara-dpcm" => {
            let out =
                decode_takara_dpcm(slice, TAKARA_DPCM_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.takara-dpcm", out.bytes, out.consumed))
        }
        "tonkinhouse-lz" | "tonkinhouse_lz" | "compress.tonkinhouse-lz" => {
            let out = decode_tonkinhouse_lz(slice, TONKINHOUSE_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.tonkinhouse-lz", out.bytes, out.consumed))
        }
        "konami-lzff" | "konami_lzff" | "compress.konami-lzff" => {
            let out =
                decode_konami_lzff(slice, KONAMI_LZFF_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.konami-lzff", out.bytes, out.consumed))
        }
        "tdk-be24-lz" | "tdk_be24_lz" | "compress.tdk-be24-lz" => {
            let out =
                decode_tdk_be24_lz(slice, TDK_BE24_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.tdk-be24-lz", out.bytes, out.consumed))
        }
        "banpresto-fc-lz" | "banpresto_fc_lz" | "compress.banpresto-fc-lz" => {
            let out = decode_banpresto_fc_lz(slice, BANPRESTO_FC_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.banpresto-fc-lz", out.bytes, out.consumed))
        }
        "shinen-lzsh" | "shinen_lzsh" | "lzsh" | "compress.shinen-lzsh" => {
            let out = decode_shinen_lzsh(slice, SHINEN_LZSH_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.shinen-lzsh", out.bytes, out.consumed))
        }
        "mobius-lz" | "mobius_lz" | "compress.mobius-lz" => {
            let out = decode_mobius_lz(slice, MOBIUS_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.mobius-lz", out.bytes, out.consumed))
        }
        "refpack" | "qfs" | "ea-refpack" | "compress.refpack" => {
            let out = decode_refpack(slice, REFPACK_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.refpack", out.bytes, out.consumed))
        }
        "raylight-pucrunch" | "raylight_pucrunch" | "compress.raylight-pucrunch" => {
            let out = decode_raylight_pucrunch(slice, RAYLIGHT_PUCRUNCH_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.raylight-pucrunch", out.bytes, out.consumed))
        }
        "griptonite-lzrle" | "griptonite_lzrle" | "compress.griptonite-lzrle" => {
            let out = decode_griptonite_lzrle(slice, GRIPTONITE_LZRLE_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-lzrle", out.bytes, out.consumed))
        }
        "raw-lh5" | "raw_lh5" | "lh5-raw" | "compress.raw-lh5" => {
            let out = decode_lh5_raw_framed(slice, LHA_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.raw-lh5", out.bytes, out.consumed))
        }
        "will-pack" | "will_pack" | "compress.will-pack" => {
            let out = decode_will_pack(slice, WILL_PACK_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.will-pack", out.bytes, out.consumed))
        }
        "ff6-lzss" | "ff6_lzss" | "compress.ff6-lzss" => {
            let out = decode_ff6_lzss(slice, FF6_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.ff6-lzss", out.bytes, out.consumed))
        }
        "tose-mdtp" | "tose_mdtp" | "mdtp" | "compress.tose-mdtp" => {
            let out = decode_tose_mdtp(slice, TOSE_MDTP_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.tose-mdtp", out.bytes, out.consumed))
        }
        "artoon-be24-lzss" | "artoon_be24_lzss" | "compress.artoon-be24-lzss" => {
            let out = decode_artoon_be24_lzss(slice, ARTOON_BE24_LZSS_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.artoon-be24-lzss", out.bytes, out.consumed))
        }
        "zlib-notrailer" | "zlib_notrailer" | "compress.zlib-notrailer" => {
            let out = decode_zlib_notrailer(slice, ZLIB_NOTRAILER_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.zlib-notrailer", out.bytes, out.consumed))
        }
        "namco-dict13" | "namco_dict13" | "dict13" | "compress.namco-dict13" => {
            let out =
                decode_namco_dict13(slice, NAMCO_DICT13_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.namco-dict13", out.bytes, out.consumed))
        }
        "vanguard-lzss" | "vanguard_lzss" | "compress.vanguard-lzss" => {
            let out =
                decode_vanguard_lzss(slice, VANGUARD_LZSS_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.vanguard-lzss", out.bytes, out.consumed))
        }
        "konami-kce-lz" | "konami_kce_lz" | "kce-lz" | "compress.konami-kce-lz" => {
            let out = decode_konami_kce_lz(slice, KONAMI_KCE_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.konami-kce-lz", out.bytes, out.consumed))
        }
        "konami-kce-lz4" | "konami_kce_lz4" | "kce-lz4" | "compress.konami-kce-lz4" => {
            let out = decode_konami_kce_lz4(slice, KONAMI_KCE_LZ4_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.konami-kce-lz4", out.bytes, out.consumed))
        }
        "ns-lz" | "ns_lz" | "compress.ns-lz" => {
            let out = decode_ns_lz(slice, NS_LZ_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.ns-lz", out.bytes, out.consumed))
        }
        "capcom-rmf-lz" | "capcom_rmf_lz" | "rmf-lz" | "compress.capcom-rmf-lz" => {
            let out = decode_capcom_rmf_lz(slice, CAPCOM_RMF_LZ_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.capcom-rmf-lz", out.bytes, out.consumed))
        }
        "srw-affine" | "srw_affine" | "compress.srw-affine" => {
            let out =
                decode_srw_affine(slice, SRW_AFFINE_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.srw-affine", out.bytes, out.consumed))
        }
        "griptonite-lzrle-v1" | "griptonite_lzrle_v1" | "compress.griptonite-lzrle-v1" => {
            let out = decode_griptonite_lzrle_v1(slice, GRIPTONITE_LZRLE_V1_MAX_OUTPUT)
                .map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-lzrle-v1", out.bytes, out.consumed))
        }
        "pocket-aplib" | "pocket_aplib" | "compress.pocket-aplib" => {
            let out =
                decode_pocket_aplib(slice, POCKET_APLIB_MAX_OUTPUT).map_err(|e| e.to_string())?;
            Ok(("compress.pocket-aplib", out.bytes, out.consumed))
        }
        "alphadream-lz" | "alphadream_lz" | "compress.alphadream-lz" => {
            let stream = alphadream_lz::parse(slice).map_err(|e| e.to_string())?;
            let consumed = stream.consumed_end;
            let bytes = stream.decode().map_err(|e| e.to_string())?;
            Ok(("compress.alphadream-lz", bytes, consumed))
        }
        "visual-impact-lz87" | "visual_impact_lz87" | "lz87" | "compress.visual-impact-lz87" => {
            let asset = visual_impact::parse_lz87(slice).map_err(|e| e.to_string())?;
            let consumed = asset.consumed_end;
            let bytes = asset.decode().map_err(|e| e.to_string())?;
            Ok(("compress.visual-impact-lz87", bytes, consumed))
        }
        "gzip" | "compress.gzip" => {
            let stream = deflate_streams::parse_gzip(slice).map_err(|e| e.to_string())?;
            let consumed = stream.consumed_end;
            let bytes = stream.decompress().map_err(|e| e.to_string())?;
            Ok(("compress.gzip", bytes, consumed))
        }
        "zlib" | "compress.zlib" => {
            let stream = deflate_streams::parse_zlib(slice).map_err(|e| e.to_string())?;
            let consumed = stream.raw_stream.len();
            let bytes = stream.decompress().map_err(|e| e.to_string())?;
            Ok(("compress.zlib", bytes, consumed))
        }
        "rfx-rar20" | "rfx_rar20" | "rar20" | "compress.rfx-rar20" => {
            let block = rfx_rar20::parse(slice).map_err(|e| e.to_string())?;
            let consumed = 8 + block.compressed_size as usize;
            let bytes = block.decode().map_err(|e| e.to_string())?;
            Ok(("compress.rfx-rar20", bytes, consumed))
        }
        "eurocom-edl" | "eurocom_edl" | "edl" | "compress.eurocom-edl" => {
            let block = eurocom_edl::parse(slice).map_err(|e| e.to_string())?;
            let consumed = block.comp_size as usize;
            let bytes = block.decode().map_err(|e| e.to_string())?;
            Ok(("compress.eurocom-edl", bytes, consumed))
        }
        other => Err(format!(
            "unsupported compression codec {other:?} (run `gbakit compress list` to see all supported codecs)"
        )),
    }
}

/// Encode raw uncompressed bytes with any encoder-capable codec, returning
/// `(canonical_codec_id, encoded_bytes)`.
pub fn encode_with_codec(codec: &str, data: &[u8]) -> Result<(&'static str, Vec<u8>), String> {
    match codec.trim().to_ascii_lowercase().as_str() {
        "lz77" | "bios-lz77" | "compress.bios-lz77" => {
            let bytes = encode_lz77(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-lz77", bytes))
        }
        "lz77-vram" | "bios-lz77-vram" => {
            let bytes = encode_lz77_vram(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-lz77", bytes))
        }
        "lz11" | "bios-lz11" | "compress.bios-lz11" => {
            let bytes = encode_lz11(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-lz11", bytes))
        }
        "rle" | "bios-rle" | "compress.bios-rle" => {
            let bytes = encode_rle(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-rle", bytes))
        }
        "huff4" | "bios-huff4" => {
            let bytes = encode_huffman_4bit(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-huffman", bytes))
        }
        "huff8" | "bios-huff8" | "huffman" | "bios-huffman" | "compress.bios-huffman" => {
            let bytes = encode_huffman_8bit(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-huffman", bytes))
        }
        "diff" | "bios-diff" | "diff8" | "bios-diff8" | "compress.bios-diff" => {
            let bytes = encode_diff8(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-diff", bytes))
        }
        "diff16" | "bios-diff16" => {
            let bytes = encode_diff16(data).map_err(|e| e.to_string())?;
            Ok(("compress.bios-diff", bytes))
        }
        "hudson" | "hudson-lz" | "hudson_lz" => {
            let bytes = encode_hudson_lz(data).map_err(|e| e.to_string())?;
            Ok(("hudson-lz", bytes))
        }
        "konami" | "konami-dict" | "konami_dict" => {
            let bytes = encode_konami_dict(data).map_err(|e| e.to_string())?;
            Ok(("konami-dict", bytes))
        }
        "shinen" | "shinen-mode7" | "shinen_mode7" => {
            let bytes = encode_shinen_mode7(data).map_err(|e| e.to_string())?;
            Ok(("shinen-mode7", bytes))
        }
        "rle-excl" | "rle_excl" | "compress.rle-excl" => {
            let bytes = encode_rle_excl_byte(data).map_err(|e| e.to_string())?;
            Ok(("compress.rle-excl", bytes))
        }
        "rle-excl-halfword" => {
            let bytes = encode_rle_excl_halfword(data).map_err(|e| e.to_string())?;
            Ok(("compress.rle-excl", bytes))
        }
        "sgga" | "compress.sgga" => {
            let bytes = encode_sgga_raw(data).map_err(|e| e.to_string())?;
            Ok(("compress.sgga", bytes))
        }
        "at4p" | "compress.at4p" => {
            let bytes = encode_at4p(data).map_err(|e| e.to_string())?;
            Ok(("compress.at4p", bytes))
        }
        "griptonite-m3" | "griptonite_m3" | "compress.griptonite-m3" => {
            let bytes = encode_griptonite_m3(data).map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-m3", bytes))
        }
        "griptonite-huff" | "griptonite_huff" | "compress.griptonite-huff" => {
            let bytes = encode_griptonite_huff(data, 18).map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-huff", bytes))
        }
        "sting-lz16" | "sting_lz16" | "compress.sting-lz16" => {
            let bytes = encode_sting_lz16(data).map_err(|e| e.to_string())?;
            Ok(("compress.sting-lz16", bytes))
        }
        "a2m-lzss" | "a2m_lzss" | "compress.a2m-lzss" => {
            let bytes = encode_a2m_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.a2m-lzss", bytes))
        }
        "natsume-le" | "natsume_le" | "compress.natsume-le" => {
            let bytes = encode_natsume_le(data).map_err(|e| e.to_string())?;
            Ok(("compress.natsume-le", bytes))
        }
        "ez00" | "compress.ez00" => {
            let bytes = encode_ez00(data).map_err(|e| e.to_string())?;
            Ok(("compress.ez00", bytes))
        }
        "nsp8" | "compress.nsp8" => {
            let bytes = encode_nsp8(data, Nsp8Mode::Byte8).map_err(|e| e.to_string())?;
            Ok(("compress.nsp8", bytes))
        }
        "rnc2" | "compress.rnc2" => {
            let bytes = encode_rnc2(data).map_err(|e| e.to_string())?;
            Ok(("compress.rnc2", bytes))
        }
        "humansoft-lz" | "humansoft_lz" | "compress.humansoft-lz" => {
            let bytes = encode_humansoft_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.humansoft-lz", bytes))
        }
        "winkysoft-lz" | "winkysoft_lz" | "compress.winkysoft-lz" => {
            let bytes = encode_winkysoft_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.winkysoft-lz", bytes))
        }
        "lha-lh5" | "lha_lh5" | "lh5" | "compress.lha-lh5" => {
            let bytes = encode_lha_lh5(data).map_err(|e| e.to_string())?;
            Ok(("compress.lha-lh5", bytes))
        }
        "artoon-pack" | "artoon_pack" | "artoon-lz" | "compress.artoon-pack" => {
            let bytes = encode_artoon_pack(data).map_err(|e| e.to_string())?;
            Ok(("compress.artoon-pack", bytes))
        }
        "treasure-lz" | "treasure_lz" | "compress.treasure-lz" => {
            let bytes = encode_treasure_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.treasure-lz", bytes))
        }
        "crawfish-lznp" | "crawfish_lznp" | "lznp" | "compress.crawfish-lznp" => {
            let bytes = encode_crawfish_lznp(data).map_err(|e| e.to_string())?;
            Ok(("compress.crawfish-lznp", bytes))
        }
        "impa" | "compress.impa" => {
            let bytes = encode_impa(data).map_err(|e| e.to_string())?;
            Ok(("compress.impa", bytes))
        }
        "rare-huff50" | "rare_huff50" | "compress.rare-huff50" => {
            let bytes = encode_rare_huff50(data).map_err(|e| e.to_string())?;
            Ok(("compress.rare-huff50", bytes))
        }
        "rare-ahuff" | "rare_ahuff" | "compress.rare-ahuff" => {
            let bytes = encode_rare_ahuff(data).map_err(|e| e.to_string())?;
            Ok(("compress.rare-ahuff", bytes))
        }
        "jorudan-lz" | "jorudan_lz" | "compress.jorudan-lz" => {
            let bytes = encode_jorudan_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.jorudan-lz", bytes))
        }
        "ecd-lzss" | "ecd_lzss" | "ecd" | "compress.ecd-lzss" => {
            let bytes = encode_ecd_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.ecd-lzss", bytes))
        }
        "culture-brain-lz" | "culture_brain_lz" | "cb-lz" | "compress.culture-brain-lz" => {
            let bytes = encode_culture_brain_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.culture-brain-lz", bytes))
        }
        "webfoot-lz" | "webfoot_lz" | "compress.webfoot-lz" => {
            let bytes = encode_webfoot_lz_hdr8(data).map_err(|e| e.to_string())?;
            Ok(("compress.webfoot-lz", bytes))
        }
        "vv-rle" | "vv_rle" | "studio.vv-rle-tilemap" => {
            let bytes = encode_vv_rle(data).map_err(|e| e.to_string())?;
            Ok(("studio.vv-rle-tilemap", bytes))
        }
        "exient-dpcm4" | "exient_dpcm4" | "audio.exient-dpcm4" => {
            let bytes = encode_exient_dpcm4(data);
            Ok(("audio.exient-dpcm4", bytes))
        }
        "eighting-4bpp" | "eighting_4bpp" | "compress.eighting-4bpp" => {
            let bytes = encode_eighting_4bpp_framed(data).map_err(|e| e.to_string())?;
            Ok(("compress.eighting-4bpp", bytes))
        }
        "mindseye-lz" | "mindseye_lz" | "compress.mindseye-lz" => {
            let bytes = encode_mindseye_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.mindseye-lz", bytes))
        }
        "konami-mugenborg-lz" | "konami_mugenborg_lz" | "mugenborg-lz"
        | "compress.konami-mugenborg-lz" => {
            let bytes = encode_konami_mugenborg_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.konami-mugenborg-lz", bytes))
        }
        "in2games-lzss" | "in2games_lzss" | "compress.in2games-lzss" => {
            let bytes = encode_in2games_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.in2games-lzss", bytes))
        }
        "shinen-lzss" | "shinen_lzss" | "compress.shinen-lzss" => {
            let bytes = encode_shinen_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.shinen-lzss", bytes))
        }
        "visual-impact-rnc2" | "visual_impact_rnc2" | "vi-rnc2" | "compress.visual-impact-rnc2" => {
            let bytes = encode_visual_impact_rnc2(data).map_err(|e| e.to_string())?;
            Ok(("compress.visual-impact-rnc2", bytes))
        }
        "helixe-bitmask-rle" | "helixe_bitmask_rle" | "compress.helixe-bitmask-rle" => {
            let bytes = encode_helixe_bitmask_rle(data).map_err(|e| e.to_string())?;
            Ok(("compress.helixe-bitmask-rle", bytes))
        }
        "razorback-pucrunch" | "razorback_pucrunch" | "compress.razorback-pucrunch" => {
            let bytes = encode_razorback_pucrunch(data).map_err(|e| e.to_string())?;
            Ok(("compress.razorback-pucrunch", bytes))
        }
        "mobius-lz12" | "mobius_lz12" | "compress.mobius-lz12" => {
            let bytes = encode_mobius_lz12(data).map_err(|e| e.to_string())?;
            Ok(("compress.mobius-lz12", bytes))
        }
        "silicon-dreams-rle" | "silicon_dreams_rle" | "compress.silicon-dreams-rle" => {
            let bytes = encode_silicon_dreams_rle(data);
            Ok(("compress.silicon-dreams-rle", bytes))
        }
        "tose-70" | "tose_70" | "tose70" | "compress.tose-70" => {
            let bytes = encode_tose70(data).map_err(|e| e.to_string())?;
            Ok(("compress.tose-70", bytes))
        }
        "hudson-80" | "hudson_80" | "hudson80" | "compress.hudson-80" => {
            let bytes = encode_hudson80(data).map_err(|e| e.to_string())?;
            Ok(("compress.hudson-80", bytes))
        }
        "majesco-nibble-rle" | "majesco_nibble_rle" | "compress.majesco-nibble-rle" => {
            let bytes = encode_majesco_nibble_rle(data).map_err(|e| e.to_string())?;
            Ok(("compress.majesco-nibble-rle", bytes))
        }
        "metro3d-rle" | "metro3d_rle" | "compress.metro3d-rle" => {
            let bytes = encode_metro3d_rle(data);
            Ok(("compress.metro3d-rle", bytes))
        }
        "mobius-rle" | "mobius_rle" | "compress.mobius-rle" => {
            let bytes = encode_mobius_rle(data, gbakit::compress::MOBIUS_RLE_DEFAULT_ROW_WIDTH)
                .map_err(|e| e.to_string())?;
            Ok(("compress.mobius-rle", bytes))
        }
        "eighting-lz" | "eighting_lz" | "compress.eighting-lz" => {
            if data.is_empty() {
                return Err("compress.eighting-lz requires non-empty input".into());
            }
            let bytes = encode_eighting_lz(data);
            Ok(("compress.eighting-lz", bytes))
        }
        "stellvia-f2" | "stellvia_f2" | "f2" | "compress.stellvia-f2" => {
            let bytes = encode_stellvia_f2(data).map_err(|e| e.to_string())?;
            Ok(("compress.stellvia-f2", bytes))
        }
        "av-chas" | "av_chas" | "chas" | "compress.av-chas" => {
            let bytes = encode_av_chas(data).map_err(|e| e.to_string())?;
            Ok(("compress.av-chas", bytes))
        }
        "av-chac" | "av_chac" => {
            let bytes = encode_av_chac(data).map_err(|e| e.to_string())?;
            Ok(("compress.av-chas", bytes))
        }
        "spd1-rle" | "spd1_rle" | "warioware-rle" | "compress.spd1-rle" => {
            let bytes = encode_spd1_rle(data).map_err(|e| e.to_string())?;
            Ok(("compress.spd1-rle", bytes))
        }
        "youkaidou-lzss" | "youkaidou_lzss" | "compress.youkaidou-lzss" => {
            let bytes = encode_youkaidou_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.youkaidou-lzss", bytes))
        }
        "takara-dpcm" | "takara_dpcm" | "compress.takara-dpcm" => {
            let bytes = encode_takara_dpcm(data).map_err(|e| e.to_string())?;
            Ok(("compress.takara-dpcm", bytes))
        }
        "tonkinhouse-lz" | "tonkinhouse_lz" | "compress.tonkinhouse-lz" => {
            let bytes = encode_tonkinhouse_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.tonkinhouse-lz", bytes))
        }
        "konami-lzff" | "konami_lzff" | "compress.konami-lzff" => {
            let bytes = encode_konami_lzff(data);
            Ok(("compress.konami-lzff", bytes))
        }
        "tdk-be24-lz" | "tdk_be24_lz" | "compress.tdk-be24-lz" => {
            let bytes = encode_tdk_be24_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.tdk-be24-lz", bytes))
        }
        "banpresto-fc-lz" | "banpresto_fc_lz" | "compress.banpresto-fc-lz" => {
            let bytes = encode_banpresto_fc_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.banpresto-fc-lz", bytes))
        }
        "shinen-lzsh" | "shinen_lzsh" | "lzsh" | "compress.shinen-lzsh" => {
            let bytes = encode_shinen_lzsh(data).map_err(|e| e.to_string())?;
            Ok(("compress.shinen-lzsh", bytes))
        }
        "mobius-lz" | "mobius_lz" | "compress.mobius-lz" => {
            let bytes = encode_mobius_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.mobius-lz", bytes))
        }
        "refpack" | "qfs" | "ea-refpack" | "compress.refpack" => {
            let bytes = encode_refpack(data).map_err(|e| e.to_string())?;
            Ok(("compress.refpack", bytes))
        }
        "raylight-pucrunch" | "raylight_pucrunch" | "compress.raylight-pucrunch" => {
            let bytes = encode_raylight_pucrunch(data).map_err(|e| e.to_string())?;
            Ok(("compress.raylight-pucrunch", bytes))
        }
        "griptonite-lzrle" | "griptonite_lzrle" | "compress.griptonite-lzrle" => {
            let bytes = encode_griptonite_lzrle(data).map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-lzrle", bytes))
        }
        "raw-lh5" | "raw_lh5" | "lh5-raw" | "compress.raw-lh5" => {
            let bytes = encode_lh5_raw_framed(data).map_err(|e| e.to_string())?;
            Ok(("compress.raw-lh5", bytes))
        }
        "will-pack" | "will_pack" | "compress.will-pack" => {
            let bytes = encode_will_pack(data).map_err(|e| e.to_string())?;
            Ok(("compress.will-pack", bytes))
        }
        "ff6-lzss" | "ff6_lzss" | "compress.ff6-lzss" => {
            let bytes = encode_ff6_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.ff6-lzss", bytes))
        }
        "tose-mdtp" | "tose_mdtp" | "mdtp" | "compress.tose-mdtp" => {
            let bytes = encode_tose_mdtp(data).map_err(|e| e.to_string())?;
            Ok(("compress.tose-mdtp", bytes))
        }
        "artoon-be24-lzss" | "artoon_be24_lzss" | "compress.artoon-be24-lzss" => {
            let bytes = encode_artoon_be24_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.artoon-be24-lzss", bytes))
        }
        "zlib-notrailer" | "zlib_notrailer" | "compress.zlib-notrailer" => {
            let bytes = encode_zlib_notrailer(data).map_err(|e| e.to_string())?;
            Ok(("compress.zlib-notrailer", bytes))
        }
        "namco-dict13" | "namco_dict13" | "dict13" | "compress.namco-dict13" => {
            let bytes = encode_namco_dict13(data).map_err(|e| e.to_string())?;
            Ok(("compress.namco-dict13", bytes))
        }
        "vanguard-lzss" | "vanguard_lzss" | "compress.vanguard-lzss" => {
            let bytes = encode_vanguard_lzss(data).map_err(|e| e.to_string())?;
            Ok(("compress.vanguard-lzss", bytes))
        }
        "konami-kce-lz" | "konami_kce_lz" | "kce-lz" | "compress.konami-kce-lz" => {
            let bytes = encode_konami_kce_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.konami-kce-lz", bytes))
        }
        "konami-kce-lz4" | "konami_kce_lz4" | "kce-lz4" | "compress.konami-kce-lz4" => {
            let bytes = encode_konami_kce_lz4(data).map_err(|e| e.to_string())?;
            Ok(("compress.konami-kce-lz4", bytes))
        }
        "ns-lz" | "ns_lz" | "compress.ns-lz" => {
            let bytes = encode_ns_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.ns-lz", bytes))
        }
        "capcom-rmf-lz" | "capcom_rmf_lz" | "rmf-lz" | "compress.capcom-rmf-lz" => {
            let bytes = encode_capcom_rmf_lz(data).map_err(|e| e.to_string())?;
            Ok(("compress.capcom-rmf-lz", bytes))
        }
        "srw-affine" | "srw_affine" | "compress.srw-affine" => {
            let bytes = encode_srw_affine(data).map_err(|e| e.to_string())?;
            Ok(("compress.srw-affine", bytes))
        }
        "griptonite-lzrle-v1" | "griptonite_lzrle_v1" | "compress.griptonite-lzrle-v1" => {
            let bytes = encode_griptonite_lzrle_v1(data).map_err(|e| e.to_string())?;
            Ok(("compress.griptonite-lzrle-v1", bytes))
        }
        "pocket-aplib" | "pocket_aplib" | "compress.pocket-aplib" => {
            let bytes = encode_pocket_aplib(data).map_err(|e| e.to_string())?;
            Ok(("compress.pocket-aplib", bytes))
        }
        "camelot-lz" | "camelot_lz" | "camelot-lz0" | "camelot_lz0" | "compress.camelot-lz" => {
            let bytes = encode_camelot_format0(data).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", bytes))
        }
        "camelot-lz1" | "camelot_lz1" => {
            let bytes = encode_camelot_format1(data).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", bytes))
        }
        "camelot-lz1-raw" | "camelot_lz1_raw" | "camelot-decomp3" => {
            let bytes = encode_camelot_format1_raw(data).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", bytes))
        }
        "camelot-lz2" | "camelot_lz2" | "camelot-lz2-mtf" => {
            let bytes = encode_camelot_format2(data).map_err(|e| e.to_string())?;
            Ok(("compress.camelot-lz", bytes))
        }
        "pucrunch" | "compress.pucrunch" => {
            let bytes = encode_pucrunch_wrapped(data).map_err(|e| e.to_string())?;
            Ok(("compress.pucrunch", bytes))
        }
        "bpe" | "bpe-marvelous" | "bpe_marvelous" | "compress.bpe" => {
            let bytes = encode_bpe(data, BpeSizeMode::PayloadOnly).map_err(|e| e.to_string())?;
            Ok(("compress.bpe", bytes))
        }
        "bpe-namco" | "bpe_namco" => {
            let bytes =
                encode_bpe(data, BpeSizeMode::IncludesHeader).map_err(|e| e.to_string())?;
            Ok(("compress.bpe", bytes))
        }
        "alphadream-lz" | "alphadream_lz" | "compress.alphadream-lz" => {
            let bytes = alphadream_lz::encode(data).map_err(|e| e.to_string())?;
            Ok(("compress.alphadream-lz", bytes))
        }
        "visual-impact-lz87" | "visual_impact_lz87" | "lz87" | "compress.visual-impact-lz87" => {
            let bytes = visual_impact::ViLz87Asset::from_uncompressed(data)
                .and_then(|a| a.to_bytes())
                .map_err(|e| e.to_string())?;
            Ok(("compress.visual-impact-lz87", bytes))
        }
        "gzip" | "compress.gzip" => {
            let bytes = deflate_streams::GzipStream::compress(data)
                .and_then(|s| s.to_bytes())
                .map_err(|e| e.to_string())?;
            Ok(("compress.gzip", bytes))
        }
        "zlib" | "compress.zlib" => {
            let bytes = deflate_streams::ZlibStream::compress(data)
                .and_then(|s| s.to_bytes())
                .map_err(|e| e.to_string())?;
            Ok(("compress.zlib", bytes))
        }
        "rfx-rar20" | "rfx_rar20" | "rar20" | "compress.rfx-rar20" => Err(
            "codec \"compress.rfx-rar20\" is decode-only (no encoder available)".into(),
        ),
        "eurocom-edl" | "eurocom_edl" | "edl" | "compress.eurocom-edl" => Err(
            "codec \"compress.eurocom-edl\" is decode-only (no encoder available)".into(),
        ),
        other => Err(format!(
            "unsupported compression codec {other:?} (run `gbakit compress list` to see all supported codecs)"
        )),
    }
}

fn run_legacy_decode(
    kind: &str,
    path: &Path,
    offset_str: &str,
    out_path: &Path,
) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let off = parse_offset(offset_str)?;
    if off >= bytes.len() {
        return Err(format!(
            "offset 0x{off:X} exceeds file length {}",
            bytes.len()
        ));
    }
    let decoded = match kind {
        "decode-lz77" => decode_lz77(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-lz11" => decode_lz11(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-hudson" => decode_hudson_lz(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-konami" => decode_konami_dict(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-shinen" => decode_shinen_mode7(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-huffman" => decode_huffman(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-diff" => decode_diff_filter(&bytes[off..], DEFAULT_MAX_OUTPUT),
        "decode-rle" => decode_rle(&bytes[off..], DEFAULT_MAX_OUTPUT),
        _ => return Err(format!("unknown compress subcommand: {kind}")),
    }
    .map_err(|e| format!("{kind} failed: {e}"))?;

    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    fs::write(out_path, &decoded.bytes)
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;
    println!(
        "{{\"codec\":\"{}\",\"offset\":\"0x{:X}\",\"consumed_bytes\":{},\"decoded_bytes\":{}}}",
        kind,
        off,
        decoded.consumed,
        decoded.bytes.len()
    );
    Ok(())
}

pub fn dispatch_compress(cmd: CompressCommands, as_json: bool) -> Result<(), String> {
    match cmd {
        CompressCommands::List => {
            if as_json {
                let payload = serde_json::json!({
                    "count": REGISTERED_CODECS.len(),
                    "codecs": REGISTERED_CODECS,
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Supported GBA Compression Codecs ({} total):",
                    REGISTERED_CODECS.len()
                );
                for c in REGISTERED_CODECS {
                    let caps = match (c.decode, c.encode) {
                        (true, true) => "decode+encode",
                        (true, false) => "decode-only  ",
                        (false, true) => "encode-only  ",
                        (false, false) => "none         ",
                    };
                    println!(
                        "  {:<28} [{}]  aliases: {}",
                        c.id,
                        caps,
                        c.aliases.join(", ")
                    );
                }
            }
            Ok(())
        }
        CompressCommands::Decode {
            codec,
            input,
            offset,
            output,
            force,
        } => {
            check_file_overwrite(&output, force)?;
            let bytes = fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?;
            let off = parse_offset(&offset).map_err(|e| format!("invalid --offset: {e}"))?;
            if off >= bytes.len() && !bytes.is_empty() {
                return Err(format!(
                    "offset 0x{off:X} exceeds file length {}",
                    bytes.len()
                ));
            }
            let slice = if bytes.is_empty() && off == 0 {
                &[][..]
            } else {
                &bytes[off..]
            };
            let (canonical_id, decoded, compressed_len) = decode_with_codec(&codec, slice)
                .map_err(|e| format!("decode {codec:?} at 0x{off:X}: {e}"))?;

            if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
            }
            fs::write(&output, &decoded)
                .map_err(|e| format!("write {}: {e}", output.display()))?;

            if as_json {
                let payload = serde_json::json!({
                    "codec": canonical_id,
                    "requested_codec": codec,
                    "offset": off,
                    "input_bytes": slice.len(),
                    "compressed_len": compressed_len,
                    "output_bytes": decoded.len(),
                    "output": output.display().to_string(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Decoded {} ({} compressed -> {} bytes) -> {}",
                    canonical_id,
                    compressed_len,
                    decoded.len(),
                    output.display()
                );
            }
            Ok(())
        }
        CompressCommands::Encode {
            codec,
            input,
            output,
            force,
        } => {
            check_file_overwrite(&output, force)?;
            let raw = fs::read(&input).map_err(|e| format!("read {}: {e}", input.display()))?;
            let (canonical_id, encoded) = encode_with_codec(&codec, &raw)
                .map_err(|e| format!("encode {codec:?}: {e}"))?;

            if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
            }
            fs::write(&output, &encoded)
                .map_err(|e| format!("write {}: {e}", output.display()))?;

            if as_json {
                let ratio = if raw.is_empty() {
                    0.0
                } else {
                    encoded.len() as f64 / raw.len() as f64
                };
                let payload = serde_json::json!({
                    "codec": canonical_id,
                    "requested_codec": codec,
                    "input_bytes": raw.len(),
                    "output_bytes": encoded.len(),
                    "ratio": ratio,
                    "output": output.display().to_string(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Encoded {} ({} -> {} bytes) -> {}",
                    canonical_id,
                    raw.len(),
                    encoded.len(),
                    output.display()
                );
            }
            Ok(())
        }
        CompressCommands::DecodeLz77 {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-lz77", &input, &offset, &output),
        CompressCommands::DecodeLz11 {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-lz11", &input, &offset, &output),
        CompressCommands::DecodeHudson {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-hudson", &input, &offset, &output),
        CompressCommands::DecodeKonami {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-konami", &input, &offset, &output),
        CompressCommands::DecodeShinen {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-shinen", &input, &offset, &output),
        CompressCommands::DecodeHuffman {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-huffman", &input, &offset, &output),
        CompressCommands::DecodeDiff {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-diff", &input, &offset, &output),
        CompressCommands::DecodeRle {
            input,
            offset,
            output,
        } => run_legacy_decode("decode-rle", &input, &offset, &output),
    }
}
