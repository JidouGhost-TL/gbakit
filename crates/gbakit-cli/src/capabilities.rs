//! Code-generated build identity (`formatkit.build-identity.v1`) and
//! capability manifest (`formatkit.capabilities.v1`).

use serde::Serialize;

pub const BUILD_IDENTITY_SCHEMA: &str = "formatkit.build-identity.v1";
pub const CAPABILITIES_SCHEMA: &str = "formatkit.capabilities.v1";
pub const TOOL_NAME: &str = "gbakit";
pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const FORMATKIT_VERSION: &str = env!("GBAKIT_FORMATKIT_VERSION");

/// Machine-readable build identity emitted by `gbakit --version --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildIdentity {
    pub schema: &'static str,
    pub tool: &'static str,
    pub version: &'static str,
    pub git_commit: Option<&'static str>,
    pub git_dirty: bool,
    pub formatkit_version: &'static str,
    pub target: &'static str,
    pub profile: &'static str,
}

impl BuildIdentity {
    pub fn current() -> Self {
        let raw_commit = env!("GBAKIT_GIT_COMMIT");
        let git_commit = if raw_commit.is_empty() {
            None
        } else {
            Some(raw_commit)
        };
        let git_dirty = env!("GBAKIT_GIT_DIRTY") == "true";

        Self {
            schema: BUILD_IDENTITY_SCHEMA,
            tool: TOOL_NAME,
            version: TOOL_VERSION,
            git_commit,
            git_dirty,
            formatkit_version: FORMATKIT_VERSION,
            target: env!("GBAKIT_TARGET"),
            profile: env!("GBAKIT_PROFILE"),
        }
    }
}

/// A single format entry in `formatkit.capabilities.v1`.
///
/// Maturity `tier` semantics (`1..=3`, higher is more mature):
/// - `3`: Production-verified — full parse/decode/reproduce (and/or edit/author)
///   with retail-corpus verification and/or byte-identical repacking.
/// - `2`: Partial / heuristic / multi-format umbrella — functional support with
///   heuristic or incomplete coverage across studio variants.
/// - `1`: Experimental / prototype — early or minimal parse-only support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormatCapability {
    pub id: &'static str,
    pub category: &'static str,
    pub capabilities: Vec<&'static str>,
    /// Maturity tier (`3` = production-verified, `2` = partial/heuristic/umbrella, `1` = experimental).
    pub tier: u8,
    pub notes: &'static str,
}

/// Machine-readable capability manifest emitted by `gbakit capabilities --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilitiesManifest {
    pub schema: &'static str,
    pub tool: &'static str,
    pub version: &'static str,
    pub formatkit_version: &'static str,
    pub formats: Vec<FormatCapability>,
    pub save_engines: Vec<&'static str>,
    pub patch_formats: Vec<&'static str>,
}

impl CapabilitiesManifest {
    pub fn generate() -> Self {
        Self {
            schema: CAPABILITIES_SCHEMA,
            tool: TOOL_NAME,
            version: TOOL_VERSION,
            formatkit_version: FORMATKIT_VERSION,
            formats: vec![
                FormatCapability {
                    id: "rom.agb-header",
                    category: "rom",
                    capabilities: vec!["parse", "decode", "edit"],
                    tier: 3,
                    notes: "192-byte AGB cartridge header, complement checksum, SDK save tags, trailing padding, peripheral signatures, and safe power-of-2 ROM expansion up to 32 MiB",
                },
                FormatCapability {
                    id: "rom.multiboot",
                    category: "rom",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Embedded 256 KiB EWRAM MultiBoot payload scanning, extraction, and serial link server",
                },
                FormatCapability {
                    id: "rom.multicart",
                    category: "rom",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Bank-aligned (64 KiB) multi-cart compilation sub-ROM detection and recursive asset-map dispatch",
                },
                FormatCapability {
                    id: "rom.pointer-table",
                    category: "rom",
                    capabilities: vec!["parse", "decode", "edit"],
                    tier: 3,
                    notes: "Wait State 0 (0x08000000) ROM pointer-table discovery with zero-FP guards, sparse-NULL support, and formatkit.schema/1 export",
                },
                FormatCapability {
                    id: "rom.data-table",
                    category: "rom",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed fixed-stride ROM data record banks (4..=512 B stride, >=8 slices) and unclaimed contiguous fixed-stride (8..=128 B even, >=16 rows, >=1 KiB) structured ROM record tables validated via dual-coprime column-entropy drop and code/tile rejection",
                },
                FormatCapability {
                    id: "rom.record-table",
                    category: "rom",
                    capabilities: vec!["parse", "decode", "edit"],
                    tier: 3,
                    notes: "Fixed-stride ROM data-table discovery via RuntimeFixedRecords column-entropy drop, automatic column inference, and formatkit.schema/1 CSV round-trip patching",
                },
                FormatCapability {
                    id: "code.arm-thumb-analysis",
                    category: "code",
                    capabilities: vec!["parse", "decode"],
                    tier: 2,
                    notes: "ARM/Thumb pointer-table scanning, boot reachability trace, and callgraph extraction",
                },
                FormatCapability {
                    id: "compress.bios-lz77",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "GBA BIOS SWI 0x11/0x12 LZ77 (VRAM-safe and WRAM) and LZ11 codecs",
                },
                FormatCapability {
                    id: "compress.bios-rle",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "GBA BIOS SWI 0x14/0x15 run-length encoding",
                },
                FormatCapability {
                    id: "compress.bios-huffman",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "GBA BIOS SWI 0x13 4-bit and 8-bit Huffman codecs",
                },
                FormatCapability {
                    id: "compress.bios-diff",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "GBA BIOS SWI 0x16/0x18 8-bit and 16-bit differential filters",
                },
                FormatCapability {
                    id: "compress.studio-codecs",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "Third-party GBA studio codecs (Hudson LZ, Konami dictionary, Shin'en Mode 7, RLE! byte/halfword RLE, SGGA LZ+Huffman/Elias-gamma, Chunsoft AT4P/AT3P, Griptonite Mode-3 Elias-gamma LZ/RLE, Sting 16-bit split-stream LZ16)",
                },
                FormatCapability {
                    id: "compress.yaz0-raw",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Headerless Yaz0-style LZSS codec (used by Classic NES / Famicom Mini Stage 2 payloads)",
                },
                FormatCapability {
                    id: "gfx.gba-tiles-palettes",
                    category: "gfx",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 3,
                    notes: "BGR555 palettes, 4bpp/8bpp 8x8 tiles, OBJ sprites, and BG screenblock tilemaps (SCR/TMX)",
                },
                FormatCapability {
                    id: "gfx.gba-tiles-4bpp",
                    category: "gfx",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed 4bpp 8x8 GBA tile banks validated via 2D nibble/row spatial autocorrelation and zero-code-overlap guards",
                },
                FormatCapability {
                    id: "gfx.gba-tiles-8bpp",
                    category: "gfx",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed 8bpp 8x8 GBA tile banks validated via 2D byte/row spatial autocorrelation and zero-code-overlap guards",
                },
                FormatCapability {
                    id: "gfx.gba-tilemap",
                    category: "gfx",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed GBA BG screenblock tilemap banks validated via 10-bit tile-index coherence and 4-bit palette-bank distribution",
                },
                FormatCapability {
                    id: "gfx.gba-font-1bpp",
                    category: "gfx",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed 1bpp bitmap font glyph banks validated via bit density, periodic 8B/16B zero-row glyph boundaries, and zero-code-overlap guards",
                },
                FormatCapability {
                    id: "gfx.gba-bitmap-rgb555",
                    category: "gfx",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Uncompressed GBA Mode-3 / 15-bit RGB555 direct-color bitmaps validated via bit-15 clear ratio, 2D RGB channel smoothness, and zero-code-overlap guards",
                },
                FormatCapability {
                    id: "audio.m4a-sappy",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 3,
                    notes: "MP2000/M4A voicegroups, song tables, PCM/DPCM/IMA-ADPCM sample replacement, and WAV/MIDI/SF2 export",
                },
                FormatCapability {
                    id: "audio.arm-sound-engines",
                    category: "audio",
                    capabilities: vec!["parse", "decode"],
                    tier: 2,
                    notes: "21 GBA ARM audio engines (M4A + dynamic MPlayStart, GAX, MusyX, Krawall, Konami KCE, Rare, Logik State, Southpaw, RD1 Kaede, Paragon5, EAD SMA, Engine SW EIRE Stereo/Mono/v1.x, Cosmigo Sonix, Natsume PSG+PCM, Michael Delaney Stereo, Full Fat DirectSound, Hudson JP, Skyworks Hybrid PSG+PCM, Webfoot Stereo DirectSound, Skyworks PCM Stream, Torus Games Stereo DirectSound) with multi-engine detection, ARM7TDMI mixer fallbacks, and WAV/SF2 extraction",
                },
                FormatCapability {
                    id: "audio.gba-pcm8",
                    category: "audio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed signed/unsigned 8-bit PCM sample banks validated via waveform smoothness, mean-centering, and zero-crossing regularity",
                },
                FormatCapability {
                    id: "video.mobiclip",
                    category: "video",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "ActImagine Mobiclip MOC5 (GBA v1) and VXGB (GBA v2) video and audio streams",
                },
                FormatCapability {
                    id: "ereader.dotcode",
                    category: "ereader",
                    capabilities: vec!["parse", "decode", "reproduce", "author"],
                    tier: 3,
                    notes: "GBA e-Reader short/long DotCode strips, Reed-Solomon ECC, and BMP/PBM/PGM strip rendering",
                },
                FormatCapability {
                    id: "ereader.vpk0",
                    category: "ereader",
                    capabilities: vec!["parse", "decode", "reproduce", "author"],
                    tier: 3,
                    notes: "e-Reader VPK0 LZ/Huffman compression (methods 0 and 1)",
                },
                FormatCapability {
                    id: "archive.pack",
                    category: "archive",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 2,
                    notes: "PACK studio container scanning, extraction, repacking, and in-ROM replacement",
                },
                FormatCapability {
                    id: "archive.wayforward",
                    category: "archive",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 2,
                    notes: "WAYFORWARD container scanning, extraction, repacking, and in-ROM replacement",
                },
                FormatCapability {
                    id: "archive.sfcd",
                    category: "archive",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 2,
                    notes: "SFCD container scanning, extraction, repacking, and in-ROM replacement",
                },
                FormatCapability {
                    id: "studio.plt-engine",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Unified PLT0/IMG0/PAT0(+TIM0)/SCR0/TON0 multi-asset GBA studio engine container parser, scanner, and byte-identical packer",
                },
                FormatCapability {
                    id: "studio.is-asc03",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "IS-ASC03/IS-ACG03/IS-MAP01 chunked map and graphics container (CLRF, CMNT, VER, PNL, MAP, LINK, MODE, END) with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.piff-rbhf",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "PIFF/RBHF/RBHH relocatable module container (BODY, PACK, PKDW, PKDL, RELC, GLOB) and GLOBAL_SET manifests with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.riff-scr",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "RIFF (standard and header-inclusive SCR framing), SCR CODE bytecode + STR string tables, and SCR aligned name tables with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.anim-fram",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "ANIM/FRAM sprite animation packages (chunked XY/FRAM/PAL/END CHAR, table, inline, name bank, FRAM tables/dirs/pools) with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.mbm-mcm",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Paired MBM0/MCM0 ROM asset packs (raw and 0x203 encoded payloads) with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.map0",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "MAP0 4bpp packed-pixel map parser, ROM scanner, and byte-identical packer",
                },
                FormatCapability {
                    id: "studio.mto0",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "MTO0 tagged key/value and compact record tables (multi-sentinel termination) with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.brow",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "BROWN named record directories (64B/30B fixed-stride) and aligned message banks with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.pac3",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "PAC3 tagged control-word stream parser, ROM scanner, and byte-identical packer",
                },
                FormatCapability {
                    id: "studio.nitro-gba",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Nitro-GBA BOM-framed RECN/RNAN/RGCN/KNBA/LBAL cell, animation, tile, and label containers with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.jcg-engine",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "JSC0 tilemaps, JCL0 BGR555 palette banks, JCG0 4bpp/8bpp tilesets, and AOB0 animated-object banks with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.marker-bundles",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Marker-delimited multi-member studio bundles (AGBJ, D233, CBA0, MLXP, CNML) with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.anp-engine",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "ANP animation bundles, HAP (+CG4) sprite banks, PLA palette-animation timelines, and PSI3 parameter scripts with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.scrp",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "SCRP bytecode and NVAR/SVAR/FUNC symbol-table script containers with per-tag size modes and symmetric repacking",
                },
                FormatCapability {
                    id: "studio.nsq0",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "NSQ0 16-byte music event sequence tables with 0x2F END terminator and symmetric repacking",
                },
                FormatCapability {
                    id: "studio.lv-dir",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "LV1..LV6 4-byte-aligned level-name and GBA ROM-pointer directories with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.webfoot",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Webfoot GBA 0x2C-byte AreaEntry map tables and ByteCodeInterpreter script blobs with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.chunsoft-siro-at4p",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Chunsoft pksdir0 named ROM archives, SIRO/SIR0 relocatable containers, and AT4P (AT4PX/AT4PN) LZ77+nibble-pattern streams with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.griptonite-gfx",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Griptonite 4-mode graphics wrapper and Mode-3 Elias-gamma LZ77+dictionary-RLE banks with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.griptonite-huff",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Griptonite Canonical Huffman (0x20, max_bits in {18, 20}) LSB-first compressed graphics chunks with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.griptonite-bg-m3",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Griptonite BG/Screen Mode-3 containers (flags, inline BGR555 palette, optional tilemap, u16 length, and Mode-3 payload) with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.sting-lz16",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Sting 16-bit split-stream LZ16 compressed asset streams indexed by verified ROM pointer tables with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.konami-kce-cardbank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Konami KCE named virtual-filesystem (VFS) archives with fixed-stride ASCII directories and symmetric repacking",
                },
                FormatCapability {
                    id: "studio.a2m-archive",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "A2M master ROM archives with sequential 16-color palette tables, section directories, and embedded A2M-LZSS tilesets",
                },
                FormatCapability {
                    id: "compress.a2m-lzss",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "A2M parameterized non-linear LZSS compression codec (decode and encode)",
                },
                FormatCapability {
                    id: "compress.natsume-le",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Natsume \"Le\" 2-bit-flag LZ77 compression codec and verified 4-byte-aligned ROM stream scanner",
                },
                FormatCapability {
                    id: "studio.nfp",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "NFP1.1/NFP2.0 self-describing named virtual-filesystem (VFS) archives with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.flightplan",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Flight-Plan shift-offset recursive sector archives with typed chunk/LZ77/ADPCM leaf validation and symmetric repacking",
                },
                FormatCapability {
                    id: "studio.konami-kce-cardart",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Code-anchored Konami KCE 6bpp/8bpp card-art mega-banks with symmetric 6bpp codec and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.konami-kce-lz2bit",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Code-anchored Konami KCE 2-bit-tag LZ archives (v1, v2_nohdr, v2_hdr, Layout 1A/1B, and 32 MiB dual-bank cartridges) with full decompression and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.konami-kceo-f0",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Code-anchored Konami KCEO 0xF0 variable-length LZ/RLE streams and strip-chained frames with shared sliding-window history and byte-identical repacking",
                },
                FormatCapability {
                    id: "video.fvgb",
                    category: "video",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "FVGB GBA video containers with length-prefixed frames, audio track, chapter seek table, and symmetric repacking",
                },
                FormatCapability {
                    id: "video.svq1-gba",
                    category: "video",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "SVQ1 GBA video containers with frame timing flags, monotonic keyframe tables, SVQ1 bitstream, audio track, and symmetric repacking",
                },
                FormatCapability {
                    id: "studio.vicarious-visions-tiles",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions contiguous length-prefixed 4bpp/8bpp tileset packs with blank tile #0 validation and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.climax-agb",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Climax Studios AGB!/AGB* 8bpp OAM meta-sprites (raw and BIOS RLE 0x30) and column-span RLE billboards with symmetric repacking",
                },
                FormatCapability {
                    id: "studio.rocket-2n",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Rocket Company relative-u32 bank archives with ECD\\x01 chunk header inspection, end\\x1a sentinels, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.orbital-tiles",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Orbital Media pointer-table-anchored 8bpp isometric tile-cache banks with blank tile #0 validation and byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.ez00",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "EZ00 LZ77 + 3-tree canonical Huffman codec and verified 4-byte-aligned ROM stream scanner",
                },
                FormatCapability {
                    id: "compress.nsp8",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "NSP8 reverse-order LZ + RLE codec (8-bit, 16-bit, and inter-frame delta modes) and verified ROM scanner",
                },
                FormatCapability {
                    id: "compress.webfoot-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Webfoot Technologies custom 32-bit MSB-first bitstream LZ codec (hdr8, hdr4, and raw wrappers) with ARM prologue-gated ROM scanner",
                },
                FormatCapability {
                    id: "gfx.gif",
                    category: "gfx",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Embedded GIF87a/GIF89a graphics assets with full block-stream validation and 1-byte-unaligned ROM scanner",
                },
                FormatCapability {
                    id: "studio.sabarasa-vfs",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "SABAfs!! named virtual-filesystem (VFS) archives with 12-byte directory tables, ASCII string tables, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.bandai-mmm",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "MMM\\0 multi-table media containers with embedded multi-block MCM\\0 payloads and byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.stream53",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Chained 4-byte-aligned 0x53-tagged audio packet streams with zero-gap verification and byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.krawall-voice",
                    category: "audio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Krawall full Sample* pointer tables (18-byte Sample headers, unsigned 8-bit PCM voice/commentary/SFX banks, and 64-byte 0x80 interpolation guard verification)",
                },
                FormatCapability {
                    id: "audio.gax-fx-sample",
                    category: "audio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Shin'en GAX full {rom_ptr, length} FX/speech sample tables with {0, 0} empty-slot traversal and unsigned 8-bit PCM verification",
                },
                FormatCapability {
                    id: "audio.engine-sw-sfx",
                    category: "audio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Engine Software 12-byte self-describing {rel_offset, length, sample_rate} signed 8-bit PCM SFX/voice banks with exact zero-gap contiguity verification",
                },
                FormatCapability {
                    id: "audio.mobius-ccsf",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Mobius Entertainment CCSF 16-bit LZ ring-buffer streaming audio archives with 4096-byte ring-buffer PCM decoding and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.mobius-lz-tileset",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Mobius Entertainment 8bpp Mobius-LZ and raw 8x8 tilesets with leading 256-color GBA RGB555 palette and byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.mobius-gsm-voice",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Mobius Entertainment GSM 06.10 Full-Rate voice clips (u32 payload size + 33-byte 0xD0..0xDF frames) with byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.mobius-sfx-pcm",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Mobius Entertainment 12-byte-header signed 8-bit PCM SFX chains with validated playback rates and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.vv-iso-level",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions RLE isometric level banks (metatiles, row-indexed RLE tilemap layers, 256-color RGB555 palette, and hybrid 4bpp/8bpp/mini-palette tile banks) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.vv-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Vicarious Visions self-referential sprite banks (20-byte header, 24-byte animations, 44-byte frames, 8-byte OAM pieces, 4bpp tile pools, and RGB555 palettes in self-contained and pooled pack layouts)",
                },
                FormatCapability {
                    id: "studio.mistic-burp",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Mistic Software hierarchical Burp VFS archives with 20-byte LE TOC, recursive sub-archives, Raw DEFLATE (RFC 1951), RNC2 CRC-16, and BIOS Huff+LZ77 leaf decoders",
                },
                FormatCapability {
                    id: "compress.rnc2",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Rob Northen Compression Method 2 (RNC\\x02) codec with 18-byte BE header, dual CRC-16 (0xA001) verification, and verified ROM scanner",
                },
                FormatCapability {
                    id: "compress.humansoft-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Human Soft Prefix-Code LZ77 codec (1/2/4-byte LE size, Kraft-complete length/distance prefix tables, 32-bit MSB-first bitstream) with pointer-referenced ROM scanner",
                },
                FormatCapability {
                    id: "studio.griptonite-strhuff",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Griptonite Games / Amaze Entertainment Huffman String Tables (u16 binary tree + monotonic u32 offset table + LSB-first bit-packed NUL-terminated string pool)",
                },
                FormatCapability {
                    id: "compress.winkysoft-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Winkysoft / Konami 13-bit dual-mode LZSS codec (MSB-first flag bits, 8-bit short / 13-bit long back-references, 3-byte EOF sentinel) with Thumb-signature-gated self-relative bank scanner",
                },
                FormatCapability {
                    id: "compress.lha-lh5",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Level-0 LHA / LZH (-lh5- / -lh4- / -lh0-) canonical-Huffman LZSS archive members with 8-bit header checksum and CRC-16-IBM (0xA001) verification",
                },
                FormatCapability {
                    id: "compress.artoon-pack",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Artoon 0x753x GBA compression codec (Mode 3 0x7533 split-plane 16-bit bitflag RLE/ramp and Mode 4 0x7534 Kosinski-variant LSB-first LZSS with 24-bit BE size and 0x0000 EOF sentinel)",
                },
                FormatCapability {
                    id: "compress.treasure-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Treasure GBA 4-class byte-token LZSS codec (0x80 1-byte short ref, 0x40 2-byte far ref, 0x20 2-byte long near ref, 0x01..0x1F literal runs, 0x00 chunk EOF)",
                },
                FormatCapability {
                    id: "studio.mit-p34",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "MIT / Rocket Company P3 (0x50-byte header) and P4 (0x60-byte header) compressed graphics & tilemap containers with 8 chained 4-byte-aligned section pairs and inner raw LHA -lh5- / 16-bit RLE verification",
                },
                FormatCapability {
                    id: "studio.treasure-gfx",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Treasure GBA compressed BG (40-byte header, 4 self-referencing ROM pointers) and CHR (44-byte header) graphics containers with Treasure byte-token LZSS decompression verification",
                },
                FormatCapability {
                    id: "archive.jonfs",
                    category: "archive",
                    capabilities: vec!["parse"],
                    tier: 3,
                    notes: "JonFS1.1 / JonFS1.2 binary-search-tree (BST) Virtual Filesystem archives (Powerhead Games / Acclaim / Digital Eclipse) with full acyclic BST traversal, ASCII filename, and payload bounds validation",
                },
                FormatCapability {
                    id: "compress.crawfish-lznp",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Crawfish Interactive / HotGen LZNP compression codec (framed LZNP + u32_be length and ARM-fingerprint-gated pointer-anchored headerless LSB-first LZSS with dist==0 EOF)",
                },
                FormatCapability {
                    id: "compress.impa",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "IMPA MSB-first sentinel-bit LZSS compression codec (9-byte header + negative-offset back-references and exact EOF sentinel)",
                },
                FormatCapability {
                    id: "compress.rare-huff50",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Rare GBA Static Huffman (0x50) compression codec (4-byte header + RLE byte-frequency table + greedy Huffman tree + 32-bit LSB-first bitstream with 0x100 EOF)",
                },
                FormatCapability {
                    id: "compress.rare-ahuff",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Rare GBA Adaptive Huffman (0x60) compression codec (4-byte header + dynamic FGK/Vitter tree with 0x8000 weight rescaling + 0x100 EOF / 0x101 NYT)",
                },
                FormatCapability {
                    id: "compress.jorudan-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Jorudan 0xC0 4:12 MSB-first LZSS compression codec (8-byte LE header with 0xC0 tag, u24 decomp_size, u32 exact comp_size)",
                },
                FormatCapability {
                    id: "compress.ecd-lzss",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "AI / Hudson / Banpresto / Rocket Company ECD\\x01 / ECD\\x00 10-bit ring-buffer LZSS compression codec (16-byte BE header + raw prefix + 1024-byte ring buffer)",
                },
                FormatCapability {
                    id: "compress.culture-brain-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Culture Brain MSB-flag hybrid 1-byte/2-byte LZ77 compression codec and engine-gated standalone/bank stream scanner (4-byte LE uncompressed size)",
                },
                FormatCapability {
                    id: "video.autodesk-flic",
                    category: "video",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "Autodesk FLIC (FLI 0xAF11 / FLC 0xAF12) animation container with full 0xF100/0xF1FA chunk-chain and frame sub-chunk structural validation",
                },
                FormatCapability {
                    id: "studio.tantalus-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 2,
                    notes: "Tantalus 3D Engine scanline-offset sprite bank (u8 height, i8 y_offset, strictly increasing u16 row_offsets starting at height*2+2)",
                },
                FormatCapability {
                    id: "studio.natsume-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse"],
                    tier: 3,
                    notes: "Natsume GBA (u24_offset, u8_tile_count) headerless \"Le\" compressed sprite banks (ARM IWRAM decompressor fingerprint-gated)",
                },
                FormatCapability {
                    id: "studio.camelot-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse"],
                    tier: 3,
                    notes: "Camelot GBA before-T 20-byte Sprite Banks (sprite descriptors, animation script tables, and NUL-terminated compressed sprite frames across Golden Sun 1/2, Mario Golf, and Mario Tennis)",
                },
                FormatCapability {
                    id: "studio.camelot-data-bank",
                    category: "studio",
                    capabilities: vec!["parse"],
                    tier: 3,
                    notes: "Camelot GBA before-T u32 relative-offset data banks anchored by the Camelot Master Asset Table",
                },
                FormatCapability {
                    id: "studio.vv-s3d",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions S3D 3D skater/model/animation banks (versions 6, 7, 8, 11 across Tony Hawk's Pro Skater 4, Underground 1/2, American Sk8land, Extreme Skate Adventure, and Jet Grind Radio)",
                },
                FormatCapability {
                    id: "studio.camelot-text-bank",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Camelot GBA Huffman-Compressed Text Banks (256-string blocks with exact per-string length sum tables across Golden Sun 1/2, Mario Golf, and Mario Tennis)",
                },
                FormatCapability {
                    id: "studio.banpresto-srw-bank",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Banpresto Super Robot Taisen (ptr, count, flags) Animation/OAM Frame Banks with verified NUL-terminated bitmask payloads",
                },
                FormatCapability {
                    id: "studio.crawfish-sfa3-bank",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Crawfish Interactive Fighter Sprite Banks (8-byte u24-offset + 0x6094 metadata directories and contiguous compressed frame payloads, ARM-fingerprint gated)",
                },
                FormatCapability {
                    id: "studio.konami-kce-lz2bit-table",
                    category: "studio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Code-anchored Konami KCE 2-bit-tag LZ detached pointer-table archives (6-byte, detached 5-byte, and 11-byte dual-pointer tables with full decompression and byte-exact pointer-chain verification)",
                },
                FormatCapability {
                    id: "audio.mass-media-adpcm",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Code-anchored Mass Media 4-bit IMA ADPCM audio streams (12-byte 0x02 0x04 header + high-nibble-first IMA ADPCM payload, anchored by 89-entry u16 IMA step table)",
                },
                FormatCapability {
                    id: "archive.mass-media-bolt",
                    category: "archive",
                    capabilities: vec!["parse"],
                    tier: 3,
                    notes: "Mass Media BOLT VFS archives (v1 'e' and v2 'f' 16-byte root group tables and 16-byte hashed leaf asset directories with contiguous chaining verification)",
                },
                FormatCapability {
                    id: "studio.vv-rle-tilemap",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions standalone 16-bit row-indexed RLE tilemap layers (0x8000 repeat / 0xC000 literal run tokens with full row-by-row decompression verification)",
                },
                FormatCapability {
                    id: "audio.exient-dpcm4",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Exient XGS 4-bit quadratic DPCM audio banks (low-nibble-first signed quadratic delta decoded to clamped 8-bit PCM across FIFA Soccer 06/07 and 2006 FIFA World Cup)",
                },
                FormatCapability {
                    id: "studio.razorback-fmv",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Razorback Developments interleaved 256-color BGR555 palette and compressed-frame FMV banks anchored by strictly-increasing ROM pointer tables",
                },
                FormatCapability {
                    id: "compress.eighting-4bpp",
                    category: "compress",
                    capabilities: vec!["decode", "reproduce"],
                    tier: 3,
                    notes: "Eighting 4bpp column-nibble tile compression (tile presence bitmask + per-column low/high nibble delta bitmasks)",
                },
                FormatCapability {
                    id: "studio.eighting-sprite-frame",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Eighting OAM-descriptor + 4bpp column-nibble compressed sprite frames (Tekken Advance; verified via OAM tile sums and exact pointer-chaining)",
                },
                FormatCapability {
                    id: "compress.mindseye-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Mind's Eye dynamic-window (0..12-bit) bitstream LZ with interleaved gamma match lengths (Sheep AEPP/AHIJ; gated on Thumb decompressor prologue)",
                },
                FormatCapability {
                    id: "compress.konami-mugenborg-lz",
                    category: "compress",
                    capabilities: vec!["decode", "reproduce"],
                    tier: 3,
                    notes: "Konami Mugenborg LSB-BE16 LZSS (short 2..5 + long 3..256 backrefs with 0x0000 EOF sentinel)",
                },
                FormatCapability {
                    id: "studio.konami-mugenborg-gfx",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Konami Mugenborg 16-byte palette + multi-chunk tile graphics containers (compressed via compress.konami-mugenborg-lz)",
                },
                FormatCapability {
                    id: "audio.camelot-m4a-dpcm",
                    category: "audio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Camelot extended M4A negative-size 4-bit DPCM voice samples (16-byte WaveData header with negative sample count + 4-byte state + 4-bit nibble payload; contiguous chain verified)",
                },
                FormatCapability {
                    id: "compress.in2games-lzss",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "In2Games / Cosmigo 8-byte-headered Okumura 4096-byte ring-buffer LZSS tile streams (Little Einsteins, Ultimate Arcade Games)",
                },
                FormatCapability {
                    id: "compress.silicon-dreams-rle",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Silicon Dreams / EA PackBits byte-RLE sprite banks (0x01/0x02 header, 0x80 EOF, 0xCD 4-byte align pad decoding to exact GBA OAM sprite sizes; LEGO Soccer Mania)",
                },
                FormatCapability {
                    id: "studio.backbone-indexed-tilebank",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Backbone Entertainment / Digital Eclipse indexed tilebanks with 0x55 base-16 skip-sentinel invariant and 20-byte trailing descriptor (Rayman: Hoodlum's Revenge)",
                },
                FormatCapability {
                    id: "studio.fluid-tilemap-bank",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Fluid Studios 2D u24-indexed tilemap + compressed tile payload banks (Creatures, The Amazing Virtual Sea-Monkeys)",
                },
                FormatCapability {
                    id: "compress.shinen-lzss",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Shin'en Multimedia u32_le-length-prefixed Okumura 4096-byte ring-buffer LZSS streams (Maya the Bee, Maya the Bee: Sweet Gold, Iridion 3D, Iridion II)",
                },
                FormatCapability {
                    id: "studio.vv-3d-anim-bank",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions 3D Skater Model + Vertex Animation Frame Bank (32-byte Vv3dModelHeader with exact stride formula + clip table + u16 frame index map + triangle array + contiguous vertex/normal frames; Tony Hawk's Pro Skater 2)",
                },
                FormatCapability {
                    id: "studio.scrabble-dict",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Ubisoft / Hasbro Scrabble multi-tier 32-bit MSB-first prefix-compressed bitstream word dictionaries (Scrabble)",
                },
                FormatCapability {
                    id: "compress.tose-70",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "TOSE 0x70 hybrid LZSS + 4-bit/8-bit canonical Huffman + optional nibble/byte/halfword delta post-filter (v1 interleaved and v2 counts-first variants across FF1&2/4/5, DQM Caravan Heart, Slime MoriMori, Harvest Moon FoMT/MFoMT, Kawa no Nushi Tsuri 5)",
                },
                FormatCapability {
                    id: "compress.hudson-80",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Hudson Soft 0x80/0x90/0xE0 Byte-Pair Encoding (BPE) and 1024-halfword ring-buffer 16-bit LZSS compression streams",
                },
                FormatCapability {
                    id: "studio.comm10-sprite-pack",
                    category: "studio",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Shared comm-010 4-section sprite/palette/OAM/animation archive packs (01 00 CC CC 44 00 00 00 header with monotonic palette/tile/OAM/anim offsets across Pluster World, SMT Devil Children, Legend of Dynamic, PukuPuku Tennen Kairanban)",
                },
                FormatCapability {
                    id: "text.srw-e0",
                    category: "text",
                    capabilities: vec!["parse", "reproduce"],
                    tier: 3,
                    notes: "Banpresto Super Robot Taisen 0xE0..0xEF 12-bit glyph-encoded 0xFF-terminated dialogue and script text banks",
                },
                FormatCapability {
                    id: "compress.camelot-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Camelot GBA IWRAM custom decompressors (Format 0 LSB-first adaptive LZSS, Format 1 / Raw DECOMP3 MSB-first LZSS, Format 2 16-nibble MTF LZSS, and Thumb BL BCJ post-filter)",
                },
                FormatCapability {
                    id: "studio.camelot-archive",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Camelot GBA Master Asset Archives (self-pointer table + 16-byte ASCII build timestamp, language-nibble pointer masking, nested u32/u16 sub-archives, and embedded Format 0/1/2/DECOMP3 streams) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.griptonite-raw-bg",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Griptonite / BIOS-0x00 pointer-paired uncompressed tileset/BG blobs and companion 16/256-color BGR555 palettes with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.jupiter-aob",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Jupiter 32-byte .aob/.acl sprite archives with GBA hardware OAM frame descriptors, exact OAM-derived 4bpp/8bpp tile sheet sizing, and companion BGR555 palettes",
                },
                FormatCapability {
                    id: "compress.pucrunch",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "GBA PuCrunch bitstream codec (raw streams and Full Fat 4-byte u32 LE wrapped streams) with strict header invariants, exact EOF verification, and 0%-FP ROM scanner",
                },
                FormatCapability {
                    id: "compress.bpe",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Philip Gage Byte-Pair Encoding (BPE) codec supporting both Marvelous (payload-only size) and Namco (header-inclusive size) 8-byte headers with cycle-safe LIFO expansion",
                },
                FormatCapability {
                    id: "studio.marvelous-bpe-data",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Marvelous DATA master archives with sequential 8-byte group directories, relative-offset sub-tables, verified Philip Gage BPE entries, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.namco-kw-bpe",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Namco KW\\0\\0 archives with 16-byte TOC records, verified header-inclusive Philip Gage BPE entries, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.namco-pf-bpe",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Namco Pf pack archives with contiguous size/offset tables, verified header-inclusive Philip Gage BPE entries, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.magicpockets-vfs",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Magic Pockets flat VFS archives with 8-byte (rel_offset, byte_size) contiguous directories, EZ00/EZ01/PACK/raw entry classification, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.griptonite-sprite-lzrle",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Griptonite Games pointer-paired multi-frame sprite packs with custom self-terminating byte-stream LZ77+RLE, GBA BIOS RLE, and raw 4bpp frame decoding",
                },
                FormatCapability {
                    id: "studio.torus-southpaw-tex-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Torus Games Southpaw 3D texture/sprite mipmap archives (64-byte descriptor table + pixel pool with column-span RLE sprites, column-raw walls, and uncompressed mipmapped flats) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.brownie-offset-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Brownie Brown / GBA pointer-anchored sentinel-terminated relative offset-table archives (u32 count + u32 offsets[count] + u32 end_offset) with entry extraction and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.torus-dpak",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Torus Games DPAK master archives (16-byte header, contiguous 16-byte section directory, MUSC/PATH/localized string-table classification and decoding) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.digitaleclipse-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Digital Eclipse 4-level contiguous OAM/4bpp sprite banks (SpriteBankHeader, AnimEntry, FrameEntry, FrameDesc, ImageStruct, OamPart, and RGBA compositing) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.digitaleclipse-level-table",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Digital Eclipse 0x68-byte multi-layer BG0/BG1/BG2 level descriptor tables referencing contiguous 16-bit tilemaps, 4bpp tilesets, collision tables, and 256-color RGB555 palettes with byte-identical table repacking",
                },
                FormatCapability {
                    id: "gfx.jpeg-jfif",
                    category: "gfx",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Embedded JFIF JPEG bitstreams with strict marker-segment validation (SOI/APP0/DQT/SOF/DHT/SOS/EOI), Digital Eclipse 0xFF1A SOS normalization, and byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.alphadream-lz",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "AlphaDream custom LZ77 + RLE + zero-interleave compressed streams (1..4-byte varint header, 5 opcodes, 0x7FFF EOF sentinel) with two-stage 0%-FP ROM scanner and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.vanguard-sprite-pack",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Vanguard / Bandai self-contained sprite & animation packs (flags=0, format=6 header, monotonic anim table, 4bpp GBA tiles, and BGR555 palette) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.kcej-sprite-bundle",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Konami KCEJ named 6-pointer sprite bundles (28-byte descriptor tables referencing contiguous BGR555 palette, 4bpp tiles, OAM, frame indices, animations, and ASCII name) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.kcej-bg-bundle",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Konami KCEJ 4-layer contiguous BG bundles (96-byte descriptors with exact pal+tile+map pointer contiguity, 4bpp/8bpp BGR555 palettes, tiles, and GBA screenblock tilemaps) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.independent-arts-daup",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Independent Arts IFF-style DAUP archives with sorted hash-indexed 12-byte directories, zero sentinel, payload classification, and byte-identical 0x00-padded repacking",
                },
                FormatCapability {
                    id: "studio.visual-impact-vfs",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Visual Impact flat VFS archives with 16-byte contiguous directories, VIMGV2.0/VIVQV1.0/VICBV1.1/TBUFV1.0/LZ87 sub-asset verification, and byte-identical 0xCD-padded repacking",
                },
                FormatCapability {
                    id: "compress.visual-impact-lz87",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Visual Impact 0x87654321 Haruhiko Okumura LZSS streams (4096-byte 0x20-initialized ring buffer) with exact unpacked-size verification and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.halfbrick-hbpak",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Halfbrick Studios HBPakFileV10 named VFS archives (128-byte unhashed and 132-byte hashed sorted directories) with file extraction and byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.fullfat-sample-bank",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Full Fat Sound Engine pointer-anchored contiguous sample banks (16-byte header, XOR-0xEC 4-bit OKI ADPCM and signed 8-bit PCM) with bit-exact decoding and byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.gzip",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Self-verifying RFC 1952 GZIP DEFLATE streams (CRC-32 and ISIZE trailer verified) with pure-Rust inflation and byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.zlib",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Self-verifying RFC 1950 ZLIB DEFLATE streams (Adler-32 trailer verified) with pure-Rust inflation and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.capcom-mmbn-sprite",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Capcom Mega Man Battle Network 1-6 / 4.5 self-contained uncompressed sprite archives (animation tables, 20-byte frame descriptors, 4bpp tile chunks, RGB555 palettes, and 5-byte OAM piece lists) with RGBA compositing and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.dimps-bg",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Dimps GBA Engine contiguous background bundles (RGB555 palette, 4bpp/8bpp tileset, 8-bit/16-bit tilemap, and trailing 28-byte descriptor) with RGBA rendering and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.dimps-stage-map",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Dimps GBA Engine Sonic Advance 1/2/3 stage bundles (RGB555 palette, 4bpp tileset, collision heightmaps/angles/flags, 12x12 metatiles, 8-bit/16-bit FG/BG layouts, and trailing 0x64-byte MapLayer0/MapLayer1/Collision triad) with metatile rendering and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.visual-impact-vfs-v1",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Visual Impact v1 flat VFS archives (16-byte directory records in Mode A and Mode B, raw payloads, and 0x01234567 Haruhiko Okumura LZSS streams) with full decompression and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.mto-lzpack",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "MTO Racing / GT Advance wrapped GBA BIOS-LZ77 packs (Variants A, B, and C with BIOS mid-match truncation support and contiguous chain verification) with decompression and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.climax-gfx-bundle",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Climax Hot Wheels contiguous GFX bundles (BGR555 palette, 4bpp/8bpp tiles, 16-bit screenblock tilemaps, trailing 48-byte descriptor, and companion frame-pointer table) with RGBA frame rendering and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.broccoli-mcm-pipeline",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Broccoli multi-block (1..=64 x 4 KiB) 6-mode GBA BIOS compression pipeline MCM\\0 containers (raw, RLE, LZ77, Huffman, Huffman->RLE, Huffman->LZ77) with full decompression and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.broccoli-mmm",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Broccoli 40-byte MMM\\0 map and sprite-set containers with 5 monotonic ROM pointers (p0..=p4), trailing pointer table validation, embedded MCM\\0 decoding, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.broccoli-dsc",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Broccoli DSC\\0 script and dialogue archives wrapping an MCM\\0 pipeline stream with (count+1) decompressed record offsets, record extraction, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.broccoli-dms",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Broccoli DMS\\0 3-section stage and map descriptor containers (p0 stage header, p1 tile/collision MCM\\0 streams, p2 end boundary) with primary MCM\\0 decoding and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.chunsoft-at3p-standalone",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Standalone Chunsoft AT3PX / AT3PN LZ77 + 4bpp nibble-pattern compressed streams outside SIR0 containers with full decompression and byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.ubisoft-milan-soundbank",
                    category: "audio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Ubisoft Milan C_SOUNDBANK v1/v2 audio banks (instrument table, sample offset table, DirectSound signed 8-bit PCM samples, and PSG/envelope descriptors) with PCM decoding and byte-identical repacking",
                },
                FormatCapability {
                    id: "audio.gba-pcm8-pool",
                    category: "audio",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Contiguous standalone signed/unsigned 8-bit DirectSound PCM waveform pools (>=4 KiB) validated via smooth autocorrelation, amplitude, zero-crossing rate, and code/tile rejection",
                },
                FormatCapability {
                    id: "compress.rfx-rar20",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "RFX Interactive embedded RAR 2.0 (Unpack20) canonical Huffman + LZ77 compressed blocks with exact bit-consumption verification and byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.eurocom-edl",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Eurocom EDL mode 0 (stored) and mode 1 (LSB-first canonical Huffman + DEFLATE-table LZ77) compressed blocks with full decompression verification and byte-identical repacking",
                },
                FormatCapability {
                    id: "text.crave-bible-huff",
                    category: "text",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Crave / 5000ft static 85-node binary Huffman tree and contiguous ASCII verse banks with full Huffman decoding and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.culture-brain-tile-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Culture Brain indexed 32-byte-aligned 4bpp/8bpp tile/CHR banks (zero-based monotonic u32 offset table + contiguous raw tile pool, gated on verified Thumb engine signature) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.culture-brain-lz-pack",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Culture Brain contiguous (rel_offset, byte_size) sub-archives and custom MSB-flag LZ77 codec (1-byte short + 2-byte long backreferences) with full decompression, encoding, and byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.konami-pawapoke-rle",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Konami Pawapoke custom tag-byte RLE codec and 12-byte VRAM/PRAM/EWRAM descriptor-driven stream scanner (gated on verified 24-byte Thumb decompressor signature) with lossless round-trip verification",
                },
                FormatCapability {
                    id: "studio.nst-soundbank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Nintendo Software Technology (NST) GBA soundbank (28-byte SFX descriptor table + contiguous signed 8-bit SFX PCM pool + 12-byte song table + music PCM wave pool + S3M/IT-packed XM song modules) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.ubisoft-montreal-tilebank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Ubisoft Montreal dual-BPP GBA tile banks (4bpp + 8bpp tile counts and variable extra header verified from BPYE::FUN_0808f1e6) with post-bank palette context validation and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.sonic-battle-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Sonic Team / Sonic Battle fighter 16-color RGB555 palette + contiguous 4bpp sprite tile banks (verified from BSBE::FUN_0800186c/FUN_080069ac, supporting standalone and 2-in-1 multi-carts) with byte-identical repacking",
                },
                FormatCapability {
                    id: "video.vv-vpx2",
                    category: "video",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions vpx2 GBA video containers (24-byte header, optional 255-node Huffman tables, and exact chained variable-length frame streams) with byte-identical repacking",
                },
                FormatCapability {
                    id: "compress.vd-dev-vc",
                    category: "compress",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Velez & Dubail (VD-Dev) VC escape-coded and Elias-gamma LZ77+RLE compression (verified from AVRE::FUN_080040d8, B3RE::FUN_08254348, BLXP::FUN_08458f3c) with full decode, encode, and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.dimps-sprite-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Dimps GBA Engine 6-pointer SpriteTables contiguous animation/dimension/OAM/palette/4bpp-tile banks (verified from ASOE::FUN_0801a6e4 and BDVE::FUN_080014ce) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.digitaleclipse-asset-table",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Digital Eclipse 12-byte (rom_ptr, size, mode) Master Asset Tables (verified from A2SE::FUN_08009f74, supporting single-ROM and bank-switched multi-carts) with BIOS-header cross-validation and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.digitaleclipse-crs",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Digital Eclipse CRS (0x05CRS) character/sprite 4bpp tile banks (verified from ASYE::FUN_0801584c/FUN_08004e3c, supporting single-ROM and bank-switched multi-carts) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.vv-anim-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Vicarious Visions V2 self-referential 16-byte animation/tile/palette banks (verified from BSQE::FUN_08030a90, BLKE::FUN_08003716, BCNE::FUN_08029c42) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.inti-creates-gfx-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Inti Creates 20-byte self-relative tile & palette descriptor banks (verified from AZCE::FUN_08006326 and B4ZE::FUN_0800249a across Mega Man Zero 1-4, Battle Chip Challenge, Crayon Shin-chan, and Fantastic Children) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.barking-lizards-vfs",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Barking Lizards hash-bucketed named ROM VFS archives (verified from BXFE::FUN_080001ca and B4ME::FUN_080001ca) with exact filename extraction and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.morgen-vfs",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Morgen Studios / Kiddinx sectioned ROM VFS archives (verified from BUXD::FUN_08117930, BWUD::FUN_08125688, BBXD::FUN_080d0f8c) with empty-section support and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.rel-offset-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Self-sized 4-byte-aligned relative-offset archives (verified from AROP::FUN_080026d6, AFPE::FUN_08037c10, A88E::FUN_0805d8dc, BS5J::FUN_0802aeea) with anti-LUT/pow2 guards and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.counted-offset-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Count-prefixed 4-byte-aligned relative-offset archives (verified from AUCJ::FUN_08000628 and BWFJ::DAT_0800e734 across Namco, Konami, Hudson, Nextech, Banpresto, and Kemco) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.mto-gta-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "MTO GT-Advance / Advance Rally extended counted relative-offset banks (ZeroTerminated12 & Trailer16; verified from ACAE::FUN_08004372/FUN_080043a2 across ACAE, AG7J, AGWE, AR7J, A2GE, BI4E, BI7E, BARP) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.alphadream-ufb2",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "AlphaDream UFB2 asset archives (verified from B85P::FUN_08000914/FUN_08000926 at 0x0834C000, 3,005 contiguous (offset, size) entries) with byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.rel-offset-bank-u16",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Self-sized 2-byte-aligned relative-offset archives (verified from ACLJ::FUN_08004018 across ACLJ, A8LJ, B3CJ, ATOE, A9CE, BC3P) with anti-packed-u16/LUT guards and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.counted-offset-bank-u16",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Count-prefixed 2-byte-aligned relative-offset archives (verified from LSP CT Special Forces 2 & 3 A9CE/BC3P) with anti-packed-u16/LUT guards and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.offset-size-pair-table",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Generalized (offset, size) contiguous pair-table archives (table-start relative, table-end relative, and absolute 0x08xxxxxx ROM pointer tables) with code-prologue rejection and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.payload-rel-offset-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Payload-relative and small-count 4-byte-aligned relative-offset archives with anti-LUT/tilemap/code-prologue guards and byte-identical repacking",
                },
                FormatCapability {
                    id: "studio.zero-based-rel-offset-bank",
                    category: "studio",
                    capabilities: vec!["parse", "decode", "reproduce"],
                    tier: 3,
                    notes: "Zero-based uncounted 4-byte-aligned relative-offset archives with anti-LUT/tilemap/constant-stride/code-prologue guards and byte-identical repacking",
                },
                FormatCapability {
                    id: "text.charmap-scripts",
                    category: "text",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 2,
                    notes: "Charmap table scanning, string extraction, and pointer-aware in-ROM replacement",
                },
                FormatCapability {
                    id: "text.huffman-scripts",
                    category: "text",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 2,
                    notes: "IS-style and Camelot-style Huffman compressed text extraction and replacement",
                },
                FormatCapability {
                    id: "text.vwf-fonts",
                    category: "text",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 2,
                    notes: "1bpp/2bpp variable-width bitmap font dumping, replacement, and glyph width tables",
                },
                FormatCapability {
                    id: "text.ascii-table",
                    category: "text",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-guided null-terminated printable ASCII string pools discovered via verified Wait State 0 pointer tables",
                },
                FormatCapability {
                    id: "text.sjis-table",
                    category: "text",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-guided null-terminated Shift-JIS (JIS X 0208) string pools discovered via verified Wait State 0 pointer tables",
                },
                FormatCapability {
                    id: "text.gba-string-pool",
                    category: "text",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Pointer-indexed NUL-terminated printable ASCII and JIS X 0208 Shift-JIS string pools discovered via monotonic 0x08xxxxxx pointer tables",
                },
                FormatCapability {
                    id: "text.gba-string-bank",
                    category: "text",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Standalone contiguous NUL-terminated printable ASCII and strict JIS X 0208 Shift-JIS string banks (>=6 strings, >=256 B) in unclaimed ROM gaps",
                },
                FormatCapability {
                    id: "save.gba-schema-v2",
                    category: "save",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 3,
                    notes: "Declarative Schema v2 save inspection, JSON export/import, field editing, checksum verification/repair, and canonical trimming across EEPROM 512B/8KB, SRAM 32KB, and Flash 64KB/128KB",
                },
                FormatCapability {
                    id: "patch.ips-bps-ups",
                    category: "patch",
                    capabilities: vec!["parse", "decode", "reproduce", "author"],
                    tier: 3,
                    notes: "IPS, BPS, and UPS binary patch creation and CRC-verified application",
                },
                FormatCapability {
                    id: "patch.classic-nes-unlock",
                    category: "patch",
                    capabilities: vec!["parse", "decode", "reproduce", "author"],
                    tier: 3,
                    notes: "Generic Classic NES / Famicom Mini (F***) Stage 2 anti-piracy unlock (ROM-mirror, SRAM, EEPROM, SMC) with in-place Yaz0 recompression or boot trampoline and IPS generation",
                },
                FormatCapability {
                    id: "link.gba-protocols",
                    category: "link",
                    capabilities: vec!["parse", "decode"],
                    tier: 3,
                    notes: "Multi-Play 16-bit, MultiBoot, Normal SPI, GameCube JOYBus, and Wireless Adapter (AGB-015 / RFU) capture dissection and virtual link bridge",
                },
                FormatCapability {
                    id: "map.asset-map-v1",
                    category: "map",
                    capabilities: vec!["parse", "decode", "reproduce", "author"],
                    tier: 3,
                    notes: "Declarative formatkit.asset-map.v1 ROM asset map generation, merge, verification, Markdown reporting, and map-driven export",
                },
                FormatCapability {
                    id: "schema.formatkit-v1",
                    category: "schema",
                    capabilities: vec!["parse", "decode", "reproduce", "edit", "author"],
                    tier: 3,
                    notes: "Declarative formatkit.schema/1 binary schema verification, decoding, CSV/field patching with sparse byte conservation, and export of all 1,451 GBA save definitions (`gbakit schema`, `gbakit save export-schema`)",
                },
                FormatCapability {
                    id: "gba.data.schema",
                    category: "schema",
                    capabilities: vec!["parse", "decode", "reproduce", "edit"],
                    tier: 3,
                    notes: "First-class formatkit.schema/1 declarative ROM data entries in asset maps with 4-step verification, bit-exact no-op patch checks, structured JSON extraction, and byte-preserving patching (`gbakit map verify`, `gbakit assets extract|replace`)",
                },
            ],
            save_engines: vec![
                "gba-save-v2",
                "eeprom-512b",
                "eeprom-8k",
                "sram-32k",
                "flash-64k",
                "flash-128k",
            ],
            patch_formats: vec!["ips", "bps", "ups"],
        }
    }

    pub fn render_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "{} {} (FormatKit {})\n",
            self.tool, self.version, self.formatkit_version
        ));
        out.push_str(&format!("Schema: {}\n\n", self.schema));
        out.push_str("Formats:\n");
        for fmt in &self.formats {
            out.push_str(&format!(
                "  - {} [{}] (tier {}): {}\n    {}\n",
                fmt.id,
                fmt.category,
                fmt.tier,
                fmt.capabilities.join(", "),
                fmt.notes
            ));
        }
        out.push_str(&format!(
            "\nSave Engines:  {}\n",
            self.save_engines.join(", ")
        ));
        out.push_str(&format!(
            "Patch Formats: {}\n",
            self.patch_formats.join(", ")
        ));
        out
    }

    #[allow(dead_code)]
    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# gbakit Capabilities\n\n");
        out.push_str(&format!(
            "Generated directly from `gbakit capabilities --json` (`{}`) for **{} {}** (FormatKit `{}`).\n\n",
            self.schema, self.tool, self.version, self.formatkit_version
        ));
        out.push_str("## Tier Semantics\n\n");
        out.push_str("- **Tier 3**: Production-verified — full parse/decode/reproduce (and/or edit/author) with retail-corpus verification and/or byte-identical repacking.\n");
        out.push_str("- **Tier 2**: Partial / heuristic / umbrella — functional support with heuristic detection or multi-variant umbrella coverage.\n");
        out.push_str("- **Tier 1**: Experimental / prototype — early or minimal parse-only support.\n\n");
        out.push_str("## Supported Formats\n\n");
        out.push_str("| ID | Category | Capabilities | Tier | Notes |\n");
        out.push_str("|---|---|---|---:|---|\n");
        for fmt in &self.formats {
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} | {} |\n",
                fmt.id,
                fmt.category,
                fmt.capabilities.join(", "),
                fmt.tier,
                fmt.notes
            ));
        }
        out.push_str("\n## Save Engines\n\n");
        for engine in &self.save_engines {
            out.push_str(&format!("- `{engine}`\n"));
        }
        out.push_str("\n## Patch Formats\n\n");
        for patch in &self.patch_formats {
            out.push_str(&format!("- `{patch}`\n"));
        }
        out
    }
}

pub fn cmd_capabilities(as_json: bool) -> Result<(), String> {
    let manifest = CapabilitiesManifest::generate();
    if as_json {
        let text = serde_json::to_string_pretty(&manifest)
            .map_err(|e| format!("serialize capabilities: {e}"))?;
        println!("{text}");
    } else {
        print!("{}", manifest.render_text());
    }
    Ok(())
}
