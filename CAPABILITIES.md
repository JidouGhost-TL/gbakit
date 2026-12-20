gbakit 0.3.1 (FormatKit 0.2.5)
Schema: formatkit.capabilities.v1

Formats:
  - rom.agb-header [rom] (tier 3): parse, decode, reproduce, edit
    192-byte AGB cartridge header, complement checksum, SDK save tags, trailing padding, peripheral signatures, and safe power-of-2 ROM expansion up to 32 MiB
  - rom.multiboot [rom] (tier 3): parse, decode, reproduce
    Embedded 256 KiB EWRAM MultiBoot payload scanning, extraction, and serial link server
  - rom.multicart [rom] (tier 3): parse, decode
    Bank-aligned (64 KiB) multi-cart compilation sub-ROM detection and recursive asset-map dispatch
  - rom.pointer-table [rom] (tier 3): parse, decode, edit
    Wait State 0 (0x08000000) ROM pointer-table discovery with zero-FP guards, sparse-NULL support, and formatkit.schema/1 export
  - rom.data-table [rom] (tier 3): parse, decode
    Pointer-indexed fixed-stride ROM data record banks (4..=512 B stride, >=8 slices) and unclaimed contiguous fixed-stride (8..=128 B even, >=16 rows, >=1 KiB) structured ROM record tables validated via dual-coprime column-entropy drop and code/tile rejection
  - rom.record-table [rom] (tier 3): parse, decode, edit
    Fixed-stride ROM data-table discovery via RuntimeFixedRecords column-entropy drop, automatic column inference, and formatkit.schema/1 CSV round-trip patching
  - code.arm-thumb-analysis [code] (tier 2): parse, decode
    ARM/Thumb pointer-table scanning, boot reachability trace, and callgraph extraction
  - compress.bios-lz77 [compress] (tier 3): parse, decode, reproduce
    GBA BIOS SWI 0x11/0x12 LZ77 (VRAM-safe and WRAM) and LZ11 codecs
  - compress.bios-rle [compress] (tier 3): parse, decode, reproduce
    GBA BIOS SWI 0x14/0x15 run-length encoding
  - compress.bios-huffman [compress] (tier 3): parse, decode, reproduce
    GBA BIOS SWI 0x13 4-bit and 8-bit Huffman codecs
  - compress.bios-diff [compress] (tier 3): parse, decode, reproduce
    GBA BIOS SWI 0x16/0x18 8-bit and 16-bit differential filters
  - compress.studio-codecs [compress] (tier 2): parse, decode, reproduce
    Third-party GBA studio codecs (Hudson LZ, Konami dictionary, Shin'en Mode 7, RLE! byte/halfword RLE, SGGA LZ+Huffman/Elias-gamma, Chunsoft AT4P/AT3P, Griptonite Mode-3 Elias-gamma LZ/RLE, Sting 16-bit split-stream LZ16)
  - compress.yaz0-raw [compress] (tier 3): parse, decode, reproduce
    Headerless Yaz0-style LZSS codec (used by Classic NES / Famicom Mini Stage 2 payloads)
  - gfx.gba-tiles-palettes [gfx] (tier 3): parse, decode, reproduce, edit
    BGR555 palettes, 4bpp/8bpp 8x8 tiles, OBJ sprites, and BG screenblock tilemaps (SCR/TMX)
  - gfx.gba-tiles-4bpp [gfx] (tier 3): parse, decode, reproduce, edit
    Pointer-indexed 4bpp 8x8 GBA tile banks validated via 2D nibble/row spatial autocorrelation and zero-code-overlap guards
  - gfx.gba-tiles-8bpp [gfx] (tier 3): parse, decode, reproduce, edit
    Pointer-indexed 8bpp 8x8 GBA tile banks validated via 2D byte/row spatial autocorrelation and zero-code-overlap guards
  - gfx.gba-tilemap [gfx] (tier 3): parse, decode, reproduce, edit
    Pointer-indexed GBA BG screenblock tilemap banks validated via 10-bit tile-index coherence and 4-bit palette-bank distribution
  - gfx.gba-font-1bpp [gfx] (tier 3): parse, decode, reproduce, edit
    Pointer-indexed 1bpp bitmap font glyph banks validated via bit density, periodic 8B/16B zero-row glyph boundaries, and zero-code-overlap guards
  - gfx.gba-bitmap-rgb555 [gfx] (tier 3): parse, decode, reproduce, edit
    Uncompressed GBA Mode-3 / 15-bit RGB555 direct-color bitmaps validated via bit-15 clear ratio, 2D RGB channel smoothness, and zero-code-overlap guards
  - audio.m4a-sappy [audio] (tier 3): parse, decode, reproduce, edit
    MP2000/M4A song tables, song headers (`audio.m4a-song-header`), bytecode sequence tracks + PATT subroutines (`audio.m4a-sequence`), voicegroups + keysplit tables + PSG wave RAM (`audio.m4a-voicegroup`, `audio.m4a-keysplit-table`, `audio.m4a-wave-ram`), PCM/DPCM/IMA-ADPCM sample replacement, and WAV/MIDI/SF2 export
  - audio.m4a-song-graph [audio] (tier 3): parse, decode
    Nintendo M4A/Sappy full song graph recovery (`audio.m4a-song-header`, `audio.m4a-sequence`, `audio.m4a-voicegroup`, `audio.m4a-keysplit-table`, `audio.m4a-wave-ram`) with deterministic bytecode termination and voicegroup/keysplit verification
  - audio.gax-song-graph [audio] (tier 3): parse, decode
    Shin'en GAX2/GAX3 song headers (`audio.gax-song-header`), channel order tables + compressed pattern pools (`audio.gax-sequence`), instrument pointer tables + descriptors (`audio.gax-instrument-table`), and null-slot-bridged sample pointer tables (`audio.gax-sample-table`)
  - audio.krawall-song-graph [audio] (tier 3): parse, decode
    Krawall / ProTracker MOD / S3M full song graph recovery (`audio.krawall-module`, `audio.krawall-pattern`, `audio.krawall-sample-table`) covering native 364-byte Module headers + packed Pattern pools + `samples[]` pointer tables as well as MOD/S3M headers and patterns
  - audio.kceh-soundbank [audio] (tier 3): parse, decode
    Konami KCEH and string-stripped Factor 5 MusyX `RelocBank32` full soundbank containers (`audio.kceh-soundbank`, `audio.kceh-sample-table`) recovering 32-byte bank headers, instrument/sequence/sub/SFX/auxiliary tables, sample offset tables, and 16-byte sample headers
  - audio.logik-song-graph [audio] (tier 3): parse, decode
    Logik State GBAModPlay song modules (`audio.logik-module` for `GBAMOD1.`/`GBAMOD2.`/`GBAMOD30`) and V2/V3 contiguous sample descriptor tables (`audio.logik-sample-table`)
  - audio.engine-sw-song-graph [audio] (tier 3): parse, decode
    Engine Software EIRE `0x21 0x01` music bank headers + song offset tables (`audio.engine-sw-song-table`), compressed row/channel pattern pools (`audio.engine-sw-pattern-pool`), exact song descriptors (`audio.engine-sw-song`), and 12-byte `{rel_off, len, rate_hz}` SFX descriptor tables (`audio.engine-sw-sfx-table`)
  - audio.natsume-song-graph [audio] (tier 3): parse, decode
    Natsume Hybrid PSG+PCM BGM/SFX song pointer tables (`audio.natsume-song-table`), melodic/drum sample pointer tables (`audio.natsume-sample-table`), song headers (`audio.natsume-song-header`), and `0xFF`-terminated track bytecode sequences (`audio.natsume-sequence`)
  - audio.fullfat-song-graph [audio] (tier 3): parse, decode
    Full Fat Mono DirectSound 128-entry 16.16 MIDI frequency table (`audio.fullfat-freq-table`), `SoundBank` header + song/sample pointer tables (`audio.fullfat-bank-header`), and `SeqIter`-verified music sequences (`audio.fullfat-sequence`)
  - audio.delaney-song-graph [audio] (tier 3): parse, decode
    Michael Delaney / Allister Brimble 16-byte sample descriptor tables (`audio.delaney-sample-table`), 60-byte 12-channel song descriptor tables (`audio.delaney-song-table`), 32-bit pattern pointer tables (`audio.delaney-pattern-table`), and PSG Ch3 16-byte wave RAM buffers (`audio.delaney-wave-ram`)
  - audio.arm-sound-engines [audio] (tier 2): parse, decode
    21 GBA ARM audio engines (M4A + dynamic MPlayStart, GAX2/GAX3 song graphs + sample pools, MusyX, Krawall full 18B-header + PCM + 64B-tail records, Konami KCE, Rare, Logik State, Southpaw, RD1 Kaede, Paragon5, EAD SMA, Engine SW EIRE Stereo/Mono/v1.x, Cosmigo Sonix, Natsume PSG+PCM, Michael Delaney Stereo, Full Fat DirectSound, Hudson JP, Skyworks Hybrid PSG+PCM, Webfoot Stereo DirectSound, Skyworks PCM Stream, Torus Games Stereo DirectSound) with multi-engine detection, ARM7TDMI mixer fallbacks, and WAV/SF2 extraction
  - audio.gba-pcm8 [audio] (tier 3): parse, decode
    Pointer-indexed signed/unsigned 8-bit PCM sample banks validated via waveform smoothness, mean-centering, and zero-crossing regularity
  - video.mobiclip [video] (tier 3): parse, decode
    ActImagine Mobiclip MOC5 (GBA v1) and VXGB (GBA v2) video and audio streams
  - ereader.dotcode [ereader] (tier 3): parse, decode, reproduce, author
    GBA e-Reader short/long DotCode strips, Reed-Solomon ECC, and BMP/PBM/PGM strip rendering
  - ereader.vpk0 [ereader] (tier 3): parse, decode, reproduce, author
    e-Reader VPK0 LZ/Huffman compression (methods 0 and 1)
  - archive.pack [archive] (tier 2): parse, decode, reproduce, edit
    PACK studio container scanning, extraction, repacking, and in-ROM replacement
  - archive.wayforward [archive] (tier 2): parse, decode, reproduce, edit
    WAYFORWARD container scanning, extraction, repacking, and in-ROM replacement
  - archive.sfcd [archive] (tier 2): parse, decode, reproduce, edit
    SFCD container scanning, extraction, repacking, and in-ROM replacement
  - studio.plt-engine [studio] (tier 3): parse, decode, reproduce
    Unified PLT0/IMG0/PAT0(+TIM0)/SCR0/TON0 multi-asset GBA studio engine container parser, scanner, and byte-identical packer
  - studio.is-asc03 [studio] (tier 3): parse, decode, reproduce
    IS-ASC03/IS-ACG03/IS-MAP01 chunked map and graphics container (CLRF, CMNT, VER, PNL, MAP, LINK, MODE, END) with symmetric repacking
  - studio.piff-rbhf [studio] (tier 3): parse, decode, reproduce
    PIFF/RBHF/RBHH relocatable module container (BODY, PACK, PKDW, PKDL, RELC, GLOB) and GLOBAL_SET manifests with symmetric repacking
  - studio.riff-scr [studio] (tier 2): parse, decode, reproduce
    RIFF (standard and header-inclusive SCR framing), SCR CODE bytecode + STR string tables, and SCR aligned name tables with symmetric repacking
  - studio.anim-fram [studio] (tier 3): parse, decode, reproduce
    ANIM/FRAM sprite animation packages (chunked XY/FRAM/PAL/END CHAR, table, inline, name bank, FRAM tables/dirs/pools) with symmetric repacking
  - studio.mbm-mcm [studio] (tier 3): parse, decode, reproduce
    Paired MBM0/MCM0 ROM asset packs (raw and 0x203 encoded payloads) with symmetric repacking
  - studio.map0 [studio] (tier 3): parse, decode, reproduce
    MAP0 4bpp packed-pixel map parser, ROM scanner, and byte-identical packer
  - studio.mto0 [studio] (tier 2): parse, decode, reproduce
    MTO0 tagged key/value and compact record tables (multi-sentinel termination) with symmetric repacking
  - studio.brow [studio] (tier 2): parse, decode, reproduce
    BROWN named record directories (64B/30B fixed-stride) and aligned message banks with symmetric repacking
  - studio.pac3 [studio] (tier 2): parse, decode, reproduce
    PAC3 tagged control-word stream parser, ROM scanner, and byte-identical packer
  - studio.nitro-gba [studio] (tier 3): parse, decode, reproduce
    Nitro-GBA BOM-framed RECN/RNAN/RGCN/KNBA/LBAL cell, animation, tile, and label containers with symmetric repacking
  - studio.jcg-engine [studio] (tier 3): parse, decode, reproduce
    JSC0 tilemaps, JCL0 BGR555 palette banks, JCG0 4bpp/8bpp tilesets, and AOB0 animated-object banks with symmetric repacking
  - studio.marker-bundles [studio] (tier 3): parse, decode, reproduce
    Marker-delimited multi-member studio bundles (AGBJ, D233, CBA0, MLXP, CNML) with symmetric repacking
  - studio.anp-engine [studio] (tier 3): parse, decode, reproduce
    ANP animation bundles, HAP (+CG4) sprite banks, PLA palette-animation timelines, and PSI3 parameter scripts with symmetric repacking
  - studio.scrp [studio] (tier 2): parse, decode, reproduce
    SCRP bytecode and NVAR/SVAR/FUNC symbol-table script containers with per-tag size modes and symmetric repacking
  - studio.nsq0 [studio] (tier 3): parse, decode, reproduce
    NSQ0 16-byte music event sequence tables with 0x2F END terminator and symmetric repacking
  - studio.lv-dir [studio] (tier 3): parse, decode, reproduce
    LV1..LV6 4-byte-aligned level-name and GBA ROM-pointer directories with symmetric repacking
  - studio.webfoot [studio] (tier 3): parse, decode, reproduce
    Webfoot GBA 0x2C-byte AreaEntry map tables and ByteCodeInterpreter script blobs with symmetric repacking
  - studio.chunsoft-siro-at4p [studio] (tier 3): parse, decode, reproduce
    Chunsoft pksdir0 named ROM archives, SIRO/SIR0 relocatable containers, and AT4P (AT4PX/AT4PN) LZ77+nibble-pattern streams with symmetric repacking
  - studio.griptonite-gfx [studio] (tier 3): parse, decode, reproduce
    Griptonite 4-mode graphics wrapper and Mode-3 Elias-gamma LZ77+dictionary-RLE banks with symmetric repacking
  - studio.griptonite-huff [studio] (tier 3): parse, decode, reproduce
    Griptonite Canonical Huffman (0x20, max_bits in {18, 20}) LSB-first compressed graphics chunks with symmetric repacking
  - studio.griptonite-bg-m3 [studio] (tier 3): parse, decode, reproduce
    Griptonite BG/Screen Mode-3 containers (flags, inline BGR555 palette, optional tilemap, u16 length, and Mode-3 payload) with symmetric repacking
  - studio.sting-lz16 [studio] (tier 3): parse, decode, reproduce
    Sting 16-bit split-stream LZ16 compressed asset streams indexed by verified ROM pointer tables with symmetric repacking
  - studio.konami-kce-cardbank [studio] (tier 3): parse, decode, reproduce
    Konami KCE named virtual-filesystem (VFS) archives with fixed-stride ASCII directories and symmetric repacking
  - studio.a2m-archive [studio] (tier 3): parse, decode, reproduce
    A2M master ROM archives with sequential 16-color palette tables, section directories, and embedded A2M-LZSS tilesets
  - compress.a2m-lzss [compress] (tier 3): parse, decode, reproduce
    A2M parameterized non-linear LZSS compression codec (decode and encode)
  - compress.natsume-le [compress] (tier 3): parse, decode, reproduce
    Natsume "Le" 2-bit-flag LZ77 compression codec and verified 4-byte-aligned ROM stream scanner
  - studio.nfp [studio] (tier 3): parse, decode, reproduce
    NFP1.1/NFP2.0 self-describing named virtual-filesystem (VFS) archives with symmetric repacking
  - studio.flightplan [studio] (tier 3): parse, decode, reproduce
    Flight-Plan shift-offset recursive sector archives with typed chunk/LZ77/ADPCM leaf validation and symmetric repacking
  - studio.konami-kce-cardart [studio] (tier 3): parse, decode, reproduce
    Code-anchored Konami KCE 6bpp/8bpp card-art mega-banks with symmetric 6bpp codec and byte-identical repacking
  - studio.konami-kce-lz2bit [studio] (tier 3): parse, decode, reproduce
    Code-anchored Konami KCE 2-bit-tag LZ archives (v1, v2_nohdr, v2_hdr, Layout 1A/1B, and 32 MiB dual-bank cartridges) with full decompression and byte-identical repacking
  - studio.konami-kceo-f0 [studio] (tier 3): parse, decode, reproduce
    Code-anchored Konami KCEO 0xF0 variable-length LZ/RLE streams and strip-chained frames with shared sliding-window history and byte-identical repacking
  - video.fvgb [video] (tier 3): parse, decode, reproduce
    FVGB GBA video containers with length-prefixed frames, audio track, chapter seek table, and symmetric repacking
  - video.svq1-gba [video] (tier 3): parse, decode, reproduce
    SVQ1 GBA video containers with frame timing flags, monotonic keyframe tables, SVQ1 bitstream, audio track, and symmetric repacking
  - studio.vicarious-visions-tiles [studio] (tier 3): parse, decode, reproduce
    Vicarious Visions contiguous length-prefixed 4bpp/8bpp tileset packs with blank tile #0 validation and byte-identical repacking
  - studio.climax-agb [studio] (tier 3): parse, decode, reproduce
    Climax Studios AGB!/AGB* 8bpp OAM meta-sprites (raw and BIOS RLE 0x30) and column-span RLE billboards with symmetric repacking
  - studio.rocket-2n [studio] (tier 3): parse, decode, reproduce
    Rocket Company relative-u32 bank archives with ECD\x01 chunk header inspection, end\x1a sentinels, and byte-identical repacking
  - studio.orbital-tiles [studio] (tier 3): parse, decode, reproduce
    Orbital Media pointer-table-anchored 8bpp isometric tile-cache banks with blank tile #0 validation and byte-identical repacking
  - compress.ez00 [compress] (tier 3): parse, decode, reproduce
    EZ00 LZ77 + 3-tree canonical Huffman codec and verified 4-byte-aligned ROM stream scanner
  - compress.nsp8 [compress] (tier 3): parse, decode, reproduce
    NSP8 reverse-order LZ + RLE codec (8-bit, 16-bit, and inter-frame delta modes) and verified ROM scanner
  - compress.webfoot-lz [compress] (tier 3): parse, decode, reproduce
    Webfoot Technologies custom 32-bit MSB-first bitstream LZ codec (hdr8, hdr4, and raw wrappers) with ARM prologue-gated ROM scanner
  - gfx.gif [gfx] (tier 3): parse, decode, reproduce
    Embedded GIF87a/GIF89a graphics assets with full block-stream validation and 1-byte-unaligned ROM scanner
  - studio.sabarasa-vfs [studio] (tier 3): parse, decode, reproduce
    SABAfs!! named virtual-filesystem (VFS) archives with 12-byte directory tables, ASCII string tables, and byte-identical repacking
  - studio.bandai-mmm [studio] (tier 3): parse, decode, reproduce
    MMM\0 multi-table media containers with embedded multi-block MCM\0 payloads and byte-identical repacking
  - audio.stream53 [audio] (tier 3): parse, decode, reproduce
    Chained 4-byte-aligned 0x53-tagged audio packet streams with zero-gap verification and byte-identical repacking
  - audio.krawall-voice [audio] (tier 3): parse, decode
    Krawall full Sample* pointer tables (18-byte Sample headers, unsigned 8-bit PCM voice/commentary/SFX banks, and 64-byte 0x80 interpolation guard verification)
  - audio.gax-fx-sample [audio] (tier 3): parse, decode
    Shin'en GAX full {rom_ptr, length} FX/speech sample tables with {0, 0} empty-slot traversal and unsigned 8-bit PCM verification
  - audio.engine-sw-sfx [audio] (tier 3): parse, decode
    Engine Software 12-byte self-describing {rel_offset, length, sample_rate} signed 8-bit PCM SFX/voice banks with exact zero-gap contiguity verification
  - audio.mobius-ccsf [audio] (tier 3): parse, decode, reproduce
    Mobius Entertainment CCSF 16-bit LZ ring-buffer streaming audio archives with 4096-byte ring-buffer PCM decoding and byte-identical repacking
  - studio.mobius-lz-tileset [studio] (tier 3): parse, decode, reproduce
    Mobius Entertainment 8bpp Mobius-LZ and raw 8x8 tilesets with leading 256-color GBA RGB555 palette and byte-identical repacking
  - audio.mobius-gsm-voice [audio] (tier 3): parse, decode, reproduce
    Mobius Entertainment GSM 06.10 Full-Rate voice clips (u32 payload size + 33-byte 0xD0..0xDF frames) with byte-identical repacking
  - audio.mobius-sfx-pcm [audio] (tier 3): parse, decode, reproduce
    Mobius Entertainment 12-byte-header signed 8-bit PCM SFX chains with validated playback rates and byte-identical repacking
  - studio.vv-iso-level [studio] (tier 3): parse, decode, reproduce
    Vicarious Visions RLE isometric level banks (metatiles, row-indexed RLE tilemap layers, 256-color RGB555 palette, and hybrid 4bpp/8bpp/mini-palette tile banks) with byte-identical repacking
  - studio.vv-sprite-bank [studio] (tier 3): parse, decode
    Vicarious Visions self-referential sprite banks (20-byte header, 24-byte animations, 44-byte frames, 8-byte OAM pieces, 4bpp tile pools, and RGB555 palettes in self-contained and pooled pack layouts)
  - studio.mistic-burp [studio] (tier 3): parse, decode, reproduce
    Mistic Software hierarchical Burp VFS archives with 20-byte LE TOC, recursive sub-archives, Raw DEFLATE (RFC 1951), RNC2 CRC-16, and BIOS Huff+LZ77 leaf decoders
  - compress.rnc2 [compress] (tier 3): parse, decode, reproduce
    Rob Northen Compression Method 2 (RNC\x02) codec with 18-byte BE header, dual CRC-16 (0xA001) verification, and verified ROM scanner
  - compress.humansoft-lz [compress] (tier 3): parse, decode, reproduce
    Human Soft Prefix-Code LZ77 codec (1/2/4-byte LE size, Kraft-complete length/distance prefix tables, 32-bit MSB-first bitstream) with pointer-referenced ROM scanner
  - studio.griptonite-strhuff [studio] (tier 3): parse, decode, reproduce
    Griptonite Games / Amaze Entertainment Huffman String Tables (u16 binary tree + monotonic u32 offset table + LSB-first bit-packed NUL-terminated string pool)
  - compress.winkysoft-lz [compress] (tier 3): parse, decode, reproduce
    Winkysoft / Konami 13-bit dual-mode LZSS codec (MSB-first flag bits, 8-bit short / 13-bit long back-references, 3-byte EOF sentinel) with Thumb-signature-gated self-relative bank scanner
  - compress.lha-lh5 [compress] (tier 3): parse, decode, reproduce
    Level-0 LHA / LZH (-lh5- / -lh4- / -lh0-) canonical-Huffman LZSS archive members with 8-bit header checksum and CRC-16-IBM (0xA001) verification
  - compress.artoon-pack [compress] (tier 3): parse, decode, reproduce
    Artoon 0x753x GBA compression codec (Mode 3 0x7533 split-plane 16-bit bitflag RLE/ramp and Mode 4 0x7534 Kosinski-variant LSB-first LZSS with 24-bit BE size and 0x0000 EOF sentinel)
  - compress.treasure-lz [compress] (tier 3): parse, decode, reproduce
    Treasure GBA 4-class byte-token LZSS codec (0x80 1-byte short ref, 0x40 2-byte far ref, 0x20 2-byte long near ref, 0x01..0x1F literal runs, 0x00 chunk EOF)
  - studio.mit-p34 [studio] (tier 3): parse, decode, reproduce
    MIT / Rocket Company P3 (0x50-byte header) and P4 (0x60-byte header) compressed graphics & tilemap containers with 8 chained 4-byte-aligned section pairs and inner raw LHA -lh5- / 16-bit RLE verification
  - studio.treasure-gfx [studio] (tier 3): parse, decode, reproduce
    Treasure GBA compressed BG (40-byte header, 4 self-referencing ROM pointers) and CHR (44-byte header) graphics containers with Treasure byte-token LZSS decompression verification
  - archive.jonfs [archive] (tier 3): parse
    JonFS1.1 / JonFS1.2 binary-search-tree (BST) Virtual Filesystem archives (Powerhead Games / Acclaim / Digital Eclipse) with full acyclic BST traversal, ASCII filename, and payload bounds validation
  - compress.crawfish-lznp [compress] (tier 3): parse, decode, reproduce
    Crawfish Interactive / HotGen LZNP compression codec (framed LZNP + u32_be length and ARM-fingerprint-gated pointer-anchored headerless LSB-first LZSS with dist==0 EOF)
  - compress.impa [compress] (tier 3): parse, decode, reproduce
    IMPA MSB-first sentinel-bit LZSS compression codec (9-byte header + negative-offset back-references and exact EOF sentinel)
  - compress.rare-huff50 [compress] (tier 3): parse, decode, reproduce
    Rare GBA Static Huffman (0x50) compression codec (4-byte header + RLE byte-frequency table + greedy Huffman tree + 32-bit LSB-first bitstream with 0x100 EOF)
  - compress.rare-ahuff [compress] (tier 3): parse, decode, reproduce
    Rare GBA Adaptive Huffman (0x60) compression codec (4-byte header + dynamic FGK/Vitter tree with 0x8000 weight rescaling + 0x100 EOF / 0x101 NYT)
  - compress.jorudan-lz [compress] (tier 3): parse, decode, reproduce
    Jorudan 0xC0 4:12 MSB-first LZSS compression codec (8-byte LE header with 0xC0 tag, u24 decomp_size, u32 exact comp_size)
  - compress.ecd-lzss [compress] (tier 3): parse, decode, reproduce
    AI / Hudson / Banpresto / Rocket Company ECD\x01 / ECD\x00 10-bit ring-buffer LZSS compression codec (16-byte BE header + raw prefix + 1024-byte ring buffer)
  - compress.culture-brain-lz [compress] (tier 3): parse, decode, reproduce
    Culture Brain MSB-flag hybrid 1-byte/2-byte LZ77 compression codec and engine-gated standalone/bank stream scanner (4-byte LE uncompressed size)
  - video.autodesk-flic [video] (tier 2): parse, decode, reproduce
    Autodesk FLIC (FLI 0xAF11 / FLC 0xAF12) animation container with full 0xF100/0xF1FA chunk-chain and frame sub-chunk structural validation
  - studio.tantalus-sprite-bank [studio] (tier 2): parse, decode, reproduce
    Tantalus 3D Engine scanline-offset sprite bank (u8 height, i8 y_offset, strictly increasing u16 row_offsets starting at height*2+2)
  - studio.natsume-sprite-bank [studio] (tier 3): parse
    Natsume GBA (u24_offset, u8_tile_count) headerless "Le" compressed sprite banks (ARM IWRAM decompressor fingerprint-gated)
  - studio.camelot-sprite-bank [studio] (tier 3): parse
    Camelot GBA before-T 20-byte Sprite Banks (sprite descriptors, animation script tables, and NUL-terminated compressed sprite frames across Golden Sun 1/2, Mario Golf, and Mario Tennis)
  - studio.camelot-data-bank [studio] (tier 3): parse
    Camelot GBA before-T u32 relative-offset data banks anchored by the Camelot Master Asset Table
  - studio.vv-s3d [studio] (tier 3): parse, reproduce
    Vicarious Visions S3D 3D skater/model/animation banks (versions 6, 7, 8, 11 across Tony Hawk's Pro Skater 4, Underground 1/2, American Sk8land, Extreme Skate Adventure, and Jet Grind Radio)
  - studio.camelot-text-bank [studio] (tier 3): parse, reproduce
    Camelot GBA Huffman-Compressed Text Banks (256-string blocks with exact per-string length sum tables across Golden Sun 1/2, Mario Golf, and Mario Tennis)
  - studio.banpresto-srw-bank [studio] (tier 3): parse, reproduce
    Banpresto Super Robot Taisen (ptr, count, flags) Animation/OAM Frame Banks with verified NUL-terminated bitmask payloads
  - studio.crawfish-sfa3-bank [studio] (tier 3): parse, reproduce
    Crawfish Interactive Fighter Sprite Banks (8-byte u24-offset + 0x6094 metadata directories and contiguous compressed frame payloads, ARM-fingerprint gated)
  - studio.konami-kce-lz2bit-table [studio] (tier 3): parse, decode
    Code-anchored Konami KCE 2-bit-tag LZ detached pointer-table archives (6-byte, detached 5-byte, and 11-byte dual-pointer tables with full decompression and byte-exact pointer-chain verification)
  - audio.mass-media-adpcm [audio] (tier 3): parse, decode, reproduce
    Code-anchored Mass Media 4-bit IMA ADPCM audio streams (12-byte 0x02 0x04 header + high-nibble-first IMA ADPCM payload, anchored by 89-entry u16 IMA step table)
  - archive.mass-media-bolt [archive] (tier 3): parse
    Mass Media BOLT VFS archives (v1 'e' and v2 'f' 16-byte root group tables and 16-byte hashed leaf asset directories with contiguous chaining verification)
  - studio.vv-rle-tilemap [studio] (tier 3): parse, decode, reproduce
    Vicarious Visions standalone 16-bit row-indexed RLE tilemap layers (0x8000 repeat / 0xC000 literal run tokens with full row-by-row decompression verification)
  - audio.exient-dpcm4 [audio] (tier 3): parse, decode, reproduce
    Exient XGS 4-bit quadratic DPCM audio banks (low-nibble-first signed quadratic delta decoded to clamped 8-bit PCM across FIFA Soccer 06/07 and 2006 FIFA World Cup)
  - studio.razorback-fmv [studio] (tier 3): parse, reproduce
    Razorback Developments interleaved 256-color BGR555 palette and compressed-frame FMV banks anchored by strictly-increasing ROM pointer tables
  - compress.eighting-4bpp [compress] (tier 3): decode, reproduce
    Eighting 4bpp column-nibble tile compression (tile presence bitmask + per-column low/high nibble delta bitmasks)
  - studio.eighting-sprite-frame [studio] (tier 3): parse, decode, reproduce
    Eighting OAM-descriptor + 4bpp column-nibble compressed sprite frames (Tekken Advance; verified via OAM tile sums and exact pointer-chaining)
  - compress.mindseye-lz [compress] (tier 3): parse, decode, reproduce
    Mind's Eye dynamic-window (0..12-bit) bitstream LZ with interleaved gamma match lengths (Sheep AEPP/AHIJ; gated on Thumb decompressor prologue)
  - compress.konami-mugenborg-lz [compress] (tier 3): decode, reproduce
    Konami Mugenborg LSB-BE16 LZSS (short 2..5 + long 3..256 backrefs with 0x0000 EOF sentinel)
  - studio.konami-mugenborg-gfx [studio] (tier 3): parse, decode, reproduce
    Konami Mugenborg 16-byte palette + multi-chunk tile graphics containers (compressed via compress.konami-mugenborg-lz)
  - audio.camelot-m4a-dpcm [audio] (tier 3): parse, reproduce
    Camelot extended M4A negative-size 4-bit DPCM voice samples (16-byte WaveData header with negative sample count + 4-byte state + 4-bit nibble payload; contiguous chain verified)
  - compress.in2games-lzss [compress] (tier 3): parse, decode, reproduce
    In2Games / Cosmigo 8-byte-headered Okumura 4096-byte ring-buffer LZSS tile streams (Little Einsteins, Ultimate Arcade Games)
  - compress.silicon-dreams-rle [compress] (tier 3): parse, decode, reproduce
    Silicon Dreams / EA PackBits byte-RLE sprite banks (0x01/0x02 header, 0x80 EOF, 0xCD 4-byte align pad decoding to exact GBA OAM sprite sizes; LEGO Soccer Mania)
  - studio.backbone-indexed-tilebank [studio] (tier 3): parse, reproduce
    Backbone Entertainment / Digital Eclipse indexed tilebanks with 0x55 base-16 skip-sentinel invariant and 20-byte trailing descriptor (Rayman: Hoodlum's Revenge)
  - studio.fluid-tilemap-bank [studio] (tier 3): parse, reproduce
    Fluid Studios 2D u24-indexed tilemap + compressed tile payload banks (Creatures, The Amazing Virtual Sea-Monkeys)
  - compress.shinen-lzss [compress] (tier 3): parse, decode, reproduce
    Shin'en Multimedia u32_le-length-prefixed Okumura 4096-byte ring-buffer LZSS streams (Maya the Bee, Maya the Bee: Sweet Gold, Iridion 3D, Iridion II)
  - studio.vv-3d-anim-bank [studio] (tier 3): parse, reproduce
    Vicarious Visions 3D Skater Model + Vertex Animation Frame Bank (32-byte Vv3dModelHeader with exact stride formula + clip table + u16 frame index map + triangle array + contiguous vertex/normal frames; Tony Hawk's Pro Skater 2)
  - studio.scrabble-dict [studio] (tier 3): parse, reproduce
    Ubisoft / Hasbro Scrabble multi-tier 32-bit MSB-first prefix-compressed bitstream word dictionaries (Scrabble)
  - compress.visual-impact-rnc2 [compress] (tier 3): parse, decode, reproduce
    Visual Impact 0x12345678-prefixed headerless RNC Method 2 VRAM-safe bitstream codec (Harry Potter and the Order of the Phoenix)
  - compress.helixe-bitmask-rle [compress] (tier 3): parse, decode, reproduce
    Helixe Studios 64-bit / 32-bit MSB-first Bitmask-RLE 8bpp/4bpp tile codec (Tak 2, The Incredibles, Cars, Ratatouille, Fairly OddParents)
  - studio.helixe-3d-anim-bank [studio] (tier 3): parse, reproduce
    Helixe Studios 3D Character Model + Vertex Animation Clip Bank (exact stride 4 + align4(n_verts*3) + align4(n_tris*2), contiguous clips + mesh + nullable clip pointer table; Star Wars: The New Droid Army)
  - studio.helixe-bitmask-tilebank [studio] (tier 3): parse, reproduce
    Helixe Studios 8bpp/4bpp Bitmask-RLE Level Tilebank Container (8-pointer descriptor + deduplicated word-offset table + exact Bitmask-RLE tile blob + anim/composite tables; 13+ Helixe GBA titles)
  - compress.razorback-pucrunch [compress] (tier 3): parse, decode, reproduce
    Razorback Developments compact headerless 6-byte PuCrunch bitstream codec (LEGO Knights' Kingdom, Bionicle: Maze of Shadows, 2-in-1 LEGO Knights' Kingdom + Bionicle, Atomic Betty)
  - compress.mobius-lz12 [compress] (tier 3): parse, decode, reproduce
    Mobius Entertainment 12-bit LSB-first 0x0000-terminated LZSS codec (A Sound of Thunder)
  - studio.art-sprite-frame-bank [studio] (tier 3): parse, reproduce
    Art Co., Ltd. 8-byte sprite-frame animation descriptor tables + contiguous 4bpp frame payload banks (Space Channel 5: Ulala's Cosmic Attack)
  - studio.skyworks-voxel-terrain [studio] (tier 3): parse, reproduce
    Skyworks Technologies 1024x1024 Voxel Space interleaved (color_idx, height) terrain map + 256-color RGB555 palette (Quad Desert Fury, ATV: Thunder Ridge Riders, 2-in-1 Quad Desert Fury + Monster Trucks)
  - compress.refpack [compress] (tier 3): parse, decode, reproduce
    EA RefPack / QFS (0x10/0x11/0x90/0x91 0xFB) byte-aligned LZ77 compression (Pinky and the Brain, Robot Wars: Extreme Destruction, Looney Tunes: Back in Action)
  - compress.raylight-pucrunch [compress] (tier 3): parse, decode, reproduce
    Raylight Studios Blue Roses 9-byte Compact PuCrunch (u24 uncompressed size + PuCrunch parameters + RLE table; Street Racing Syndicate, Big Mutha Truckers)
  - compress.griptonite-lzrle [compress] (tier 3): parse, decode, reproduce
    Griptonite Games 0x70-headed LZ-RLE byte-oriented compression (Harry Potter and the Prisoner of Azkaban, Harry Potter Collection, Lord of the Rings: The Return of the King, Lemony Snicket)
  - video.vv-af12-lz77 [video] (tier 3): parse, decode, reproduce
    Vicarious Visions GBA BIOS-LZ77-wrapped Autodesk FLIC (0xAF12) cutscene video containers (Crash & Spyro, Spyro Orange, Shark Tale, Finding Nemo, Shrek 2, SpongeBob, Spider-Man 2)
  - audio.griptonite-mod-song [audio] (tier 3): parse, reproduce
    Griptonite Games tracker/module song & u16-channel-indexed pattern banks with 364-byte song header and pattern pointer table (The Sims 2, Harry Potter, The Sims Bustin' Out, The Urbz, Star Wars Episode III)
  - gfx.jpeg-dqt-raw [gfx] (tier 3): parse, reproduce
    SOI-less Baseline DCT JPEG streams starting directly at DQT (FF DB 00 43 00) through EOI (FF D9) (Raylight Blue Roses: Street Racing Syndicate, Big Mutha Truckers)
  - compress.raw-lh5 [compress] (tier 3): parse, decode, reproduce
    Headerless raw LHA -lh5- (8 KiB canonical-Huffman LZSS) framed with u32 LE uncompressed size (comm-010 text archives, MIT P3/P4 blocks)
  - studio.comm10-lh5-text-bank [studio] (tier 3): parse, reproduce
    comm-010 Indexed 100-String-Per-Block Raw LHA -lh5- Text Archive (u16 id_map + block offset/size table + raw -lh5- Shift-JIS string blocks; Princess Blue, Pluster World, Devil Children Messiah Riser, Dynamic, PukuPuku)
  - studio.comm10-huff-text-bank [studio] (tier 3): parse, reproduce
    comm-010 Binary-Tree Huffman Indexed Text Bank (8-byte and 16-byte tree nodes + u24/u16 offset table + MSB-first Huffman-coded Shift-JIS strings; Pluster World, Messiah Riser, Silent Hill, Suikoden Card Stories, Princess Blue, PukuPuku)
  - studio.eighting-kururin-lz [studio] (tier 3): parse, reproduce
    Eighting Kururin 04 <u16> 00 self-terminating (w, h) compressed tilemaps and pointer-bounded eighting-lz graphics streams (Kururin Paradise, Kuru Kuru Kururin, Eyeshield 21)
  - studio.comm10-kanji-font [studio] (tier 3): parse, reproduce
    comm-010 Shared 1bpp JIS Kanji Bitmap Font (3,378 x 16-byte glyphs = 54,048 B shared across 11 Japanese comm-010 titles)
  - compress.tose-70 [compress] (tier 3): parse, decode, reproduce
    TOSE 0x70 hybrid LZSS + 4-bit/8-bit canonical Huffman + optional nibble/byte/halfword delta post-filter (v1 interleaved and v2 counts-first variants across FF1&2/4/5, DQM Caravan Heart, Slime MoriMori, Harvest Moon FoMT/MFoMT, Kawa no Nushi Tsuri 5)
  - compress.hudson-80 [compress] (tier 3): parse, decode, reproduce
    Hudson Soft 0x80/0x90/0xE0 Byte-Pair Encoding (BPE) and 1024-halfword ring-buffer 16-bit LZSS compression streams
  - studio.virtucraft-sprite-bank [studio] (tier 3): parse, decode, reproduce
    Midway / Virtucraft contiguous OAM-header + GBA BIOS LZ77 4bpp sprite frame banks (Mortal Kombat: Tournament Edition, Mortal Kombat: Deadly Alliance)
  - compress.majesco-nibble-rle [compress] (tier 3): parse, decode, reproduce
    Majesco / Digital Factory 8-slice 4bpp nibble-RLE sprite tile codec (Boxing Fever)
  - studio.majesco-boxing-bank [studio] (tier 3): parse, decode, reproduce
    Majesco / Digital Factory pointer-indexed 8-slice nibble-RLE sprite and 2-bit-opcode RLE tilemap banks (Boxing Fever)
  - compress.metro3d-rle [compress] (tier 3): parse, decode, reproduce
    THQ / Metro3D double-byte RLE keyframe codec ([b, b, 0x01] EOF) paired with 4096B Okumura LZSS delta frames
  - studio.metro3d-anim-bank [studio] (tier 3): parse, decode, reproduce
    THQ / Metro3D multi-frame dancer animation clips (double-byte RLE keyframe + packed Okumura LZSS delta frames; Britney's Dance Beat)
  - compress.mobius-rle [compress] (tier 3): parse, decode, reproduce
    Mobius Entertainment row-based scanline-RLE 4bpp sprite codec (skip + literal runs, 0xFF EOF)
  - studio.mobius-rle-sprite-bank [studio] (tier 3): parse, decode, reproduce
    Mobius Entertainment OAM+scanline-RLE 4bpp sprite banks (A Sound of Thunder)
  - studio.comm10-sprite-pack [studio] (tier 3): parse, reproduce
    Shared comm-010 4-section sprite/palette/OAM/animation archive packs (01 00 CC CC 44 00 00 00 header with monotonic palette/tile/OAM/anim offsets across Pluster World, SMT Devil Children, Legend of Dynamic, PukuPuku Tennen Kairanban)
  - text.srw-e0 [text] (tier 3): parse, reproduce
    Banpresto Super Robot Taisen 0xE0..0xEF 12-bit glyph-encoded 0xFF-terminated dialogue and script text banks
  - compress.eighting-lz [compress] (tier 3): parse, decode, reproduce
    Eighting byte-run / 8-bit-displacement LZ compression streams wrapping IS-ACG03 graphics (Eyeshield 21 - DevilBats DevilDays)
  - compress.stellvia-f2 [compress] (tier 3): parse, decode, reproduce
    Uchuu no Stellvia "F2" zero-byte bitmask 4bpp tile compression streams (4-byte LE mask per tile + strictly non-zero payload bytes)
  - compress.av-chas [compress] (tier 3): parse, decode, reproduce
    Amusement Vision CHAR (raw) / CHAC (byte RLE) / CHAS (Okumura 4096-byte ring-buffer LZSS) character compression codec (Shining Force: Resurrection of the Dark Dragon)
  - studio.av-sprite-bank [studio] (tier 3): parse, reproduce
    Amusement Vision CHAR/CHAC/CHAS + MEMP/FORM/ANIM sprite containers with full CHAS/CHAC decompression verification (Shining Force: Resurrection of the Dark Dragon)
  - compress.spd1-rle [compress] (tier 3): parse, decode, reproduce
    Nintendo SPD1 / WarioWare 2-stage DMA3-RLE + 4bpp palette-indexed 1bpp/2bpp bitpack compression (WarioWare: Twisted!, WarioWare Inc., Rhythm Tengoku, Nintendo MP3 Player)
  - compress.youkaidou-lzss [compress] (tier 3): parse, decode, reproduce
    Starfish / Youkaidou BE-u32 MSB-bitstream 4096-byte Okumura ring-buffer LZSS compression streams
  - compress.takara-dpcm [compress] (tier 3): parse, decode, reproduce
    Takara / Winkysoft 4-mode 128-sample-block bitstream DPCM/RLE voice compression streams (Inuyasha: Naraku no Wana!)
  - compress.tonkinhouse-lz [compress] (tier 3): parse, decode, reproduce
    Tonkin House variable-width MSB-bitstream LZ77 compression streams (Hime Kishi Monogatari: Princess Blue)
  - compress.konami-lzff [compress] (tier 3): parse, decode, reproduce
    Konami KCE self-terminating (0xFF) LZSS codec with 10-bit/4-bit backrefs and literal runs (Kinniku Banzuke - Kongou-kun no Daibouken!)
  - studio.marvelous-lz-bank [studio] (tier 3): parse, decode, reproduce
    Marvelous Entertainment multi-chunk GBA BIOS LZ77 graphics bank container (Galaxy Angel, Sister Princess)
  - studio.brownie-u16-bank [studio] (tier 3): parse, decode, reproduce
    Brownie Brown wrapping-u16 offset-table dialogue and asset archive (Sword of Mana, Magical Vacation, Mother 3)
  - compress.tdk-be24-lz [compress] (tier 3): parse, decode, reproduce
    TDK Core / Success 24-bit big-endian length-prefixed LZSS codec with 10-bit distance / 5-bit match length (Cardcaptor Sakura, Shimura Ken no Baka Tonosama)
  - compress.shinen-lzsh [compress] (tier 3): parse, decode, reproduce
    Shin'en Multimedia LZSH Okumura LZSS compression (4096-byte 0x20-filled ring buffer, 8-bit LSB flags, Maya the Bee: The Great Adventure & Sweet Gold)
  - compress.will-pack [compress] (tier 3): parse, decode, reproduce
    Will / comm-010 / Battle B-Daman 4-method compression container (u24 LE size + method: 0=Raw, 1=LZSS16, 2=Raw LHA -lh5-, 3=Bit-LZ77; Battle B-Daman - Fire Spirits!, Legend of Dynamic, comm-010)
  - compress.ff6-lzss [compress] (tier 3): parse, decode, reproduce
    Final Fantasy VI Advance SNES-port LZSS compression (u16 LE compressed size, 2048-byte zero-filled ring @ 0x7DE, LSB-first flag byte, BZ6E)
  - compress.tose-mdtp [compress] (tier 3): parse, decode, reproduce
    TOSE / Nintendo MDTP self-framed escape-0xFF RLE map-plane compression (Densetsu no Stafy 2 & 3)
  - compress.mobius-lz [compress] (tier 3): parse, decode, reproduce
    Mobius Entertainment standalone u32-prefixed 9-bit sliding-window LZ streams (Bionicle, 2-in-1 Lego Bionicle + Knights' Kingdom, Max Payne, Inspector Gadget)
  - studio.fullfat-3d-model [studio] (tier 3): parse, reproduce
    Full Fat 3D vertex-animated model containers with 56-byte header, base/keyframe vertices, triangles, animation sequences, and triangle groups (Dave Mirra BMX 3, Backyard Skateboarding 2006, Aggressive Inline, Freekstyle)
  - studio.mobius-skel-anim [studio] (tier 3): parse, reproduce
    Mobius Entertainment 3D skeletal keyframe animations with monotonic u16 frame timestamps, 3x3 orthogonal i8 rotation matrices, and XYZ translations (Bionicle, Bionicle: Maze of Shadows, Max Payne)
  - compress.artoon-be24-lzss [compress] (tier 3): parse, decode, reproduce
    Artoon headerless 24-bit BE Kosinski-variant LZSS compression with 0x0000 EOF sentinel, strictly gated on Thumb IWRAM decompressor signature (Yoshi Topsy-Turvy)
  - compress.zlib-notrailer [compress] (tier 3): parse, decode, reproduce
    ZLIB-headered (0x78) RFC 1951 raw DEFLATE streams with stripped 4-byte Adler-32 trailer (An American Tail: Fievel's Gold Rush)
  - gfx.crawfish-fps-sprite [gfx] (tier 3): parse, decode, reproduce
    Crawfish / Stalker Interactive FPS column-span 8bpp sprite banks with 16-byte descriptors and Doom-padded or compact 0xFF-terminated vertical posts (Ecks vs Sever, Ballistic: Ecks vs. Sever, Wolfenstein 3D)
  - gfx.graphicstate-col-sprite [gfx] (tier 3): parse, decode, reproduce
    Graphic State column-span 8bpp sprite banks indexed by ROM pointer tables with 8-byte headers and single-span vertical columns (Dark Arena, Cruis'n Velocity)
  - compress.namco-dict13 [compress] (tier 3): parse, decode, reproduce
    Namco 13-bit MSB-first packed dictionary bitstream with 0x1FFF end-of-stream sentinel and monotonic pointer-table index (Kotoba no Puzzle: Mojipittan Advance)
  - compress.vanguard-lzss [compress] (tier 3): parse, decode, reproduce
    Vanguard / Bandai Okumura 4096-byte zero-initialized LZSS (init 0xFEE, Thumb 0x08001A84 in SD Gundam G Generation Advance)
  - video.gba-framechain-fmv [video] (tier 3): parse, reproduce
    Commercial GBA frame-chained FMV container with 16-byte header and BE24 length-prefixed I/P frames + 0x00000000 trailers (Totally Spies!, Spider-Man 2, 2-in-1 Spider-Man, Kim Possible 2 & 3, Ed Edd n Eddy, The Ant Bully)
  - video.konami-mugenborg-movie [video] (tier 3): parse, decode, reproduce
    Konami Mugenborg paletted LZ movie container with 12-byte header and per-frame 256-color BGR555 palette + compress.konami-mugenborg-lz bitmap frames (Mugenborg)
  - studio.vanguard-bg-pack [studio] (tier 3): parse, decode, reproduce
    Vanguard / Bandai self-contained 4bpp/8bpp background tilemap + raw/compress.vanguard-lzss tiles + BGR555 palette packs (SD Gundam G Generation Advance)
  - compress.srw-affine [compress] (tier 3): parse, decode, reproduce
    Banpresto Super Robot Taisen per-slot 8-bit-mask delta-compressed GBA affine matrix stream with 0xFFFF EOS sentinel (Super Robot Taisen OG2)
  - studio.banpresto-srw-anim [studio] (tier 3): parse, decode, reproduce
    Banpresto Super Robot Taisen battle animation bundles combining OAM frame payloads, monotonic 8-byte frame index tables, delta-compressed GBA affine matrix streams, and 16-byte trailing descriptors (Super Robot Taisen OG2)
  - studio.asmik-majin-portrait [studio] (tier 3): parse, reproduce
    Asmik Ace / Marvelous 3-pointer character portrait banks referencing 7-bit-indexed 8bpp portrait tile blocks and 128-color GBA RGB555 palettes (Tokyo Majin Gakuen: Fuju Houroku)
  - studio.alphadream-dialogue [studio] (tier 3): parse, reproduce
    AlphaDream multi-language interleaved ROM pointer-table dialogue banks with 0xFF 0x0A / 0xFF 0x00 / 0xFF 0x1F end-of-message sentinels (Mario & Luigi: Superstar Saga, Mario & Luigi Demo, Hamtaro: Rainbow Rescue)
  - compress.griptonite-lzrle-v1 [compress] (tier 3): parse, decode, reproduce
    Griptonite Games v1 self-terminating LZ-RLE stream with un-biased counts (The Lord of the Rings: The Two Towers)
  - studio.griptonite-sprite-metafirst [studio] (tier 3): parse, decode, reproduce
    Griptonite Games meta-first pointer-paired sprite packs supporting V1 sequential (griptonite-lzrle-v1 + BIOS RLE) and V2 indexed (griptonite-lzrle + BIOS RLE + raw) multi-frame sprites (LOTR: Two Towers, Return of the King, Harry Potter, 007, Star Wars, and 10+ Griptonite titles)
  - compress.pocket-aplib [compress] (tier 3): parse, decode, reproduce
    Pocket Studios 32-bit MSB-first adaptive-literal aPLib-variant compression stream with 8-byte (uncompressed_size, total_size) header (The Haunted Mansion, Rocket Power: Zero Gravity Zone, Star Wars)
  - studio.crawfish-row4-tilebank [studio] (tier 3): parse, decode, reproduce
    Crawfish / BAM! 4x4 LEB128-varint metatile bank with 8-byte (offset, flags) index table and 4-row attribute-masked varint blocks (Reign of Fire)
  - compress.konami-kce-lz [compress] (tier 3): parse, decode, reproduce
    Konami KCE MSB-first 2048-byte ring-buffer bitstream LZSS (codec 3, Thumb 0x08017984 in Monster Gate 2, Monster Gate, JP3 Park Builder)
  - compress.konami-kce-lz4 [compress] (tier 3): parse, decode, reproduce
    Konami KCE LSB-first self-terminating bitstream LZSS with 0x0000 EOS sentinel (codec 4, Thumb 0x08017B20 in Monster Gate 2, Monster Gate, JP3 Park Builder)
  - studio.konami-kce-pack [studio] (tier 3): parse, decode, reproduce
    Konami KCE self-describing compressed asset packs with 40-byte multi-stage pipeline trailer verified via byte-exact codec 3/4 decompression (Monster Gate 1 & 2, JP3 Park Builder)
  - studio.mindseye-sprite-bank [studio] (tier 3): parse, decode, reproduce
    Mind's Eye Productions OAM sprite tile banks packing headerless compress.mindseye-lz bitstreams indexed by 12-byte/8-byte animation tables (Sheep)
  - studio.amusement-vision-chunk [studio] (tier 3): parse, decode, reproduce
    Amusement Vision IFF-END tagged asset containers (BG0/BG1/BG10/CHRB/CHAR/PAL + END) with byte-exact Okumura LZSS MAPS tilemap verification (Shining Force: Resurrection of the Dark Dragon)
  - compress.ns-lz [compress] (tier 3): parse, decode, reproduce
    Epoch / Sunsoft ns\xFF\xFF 2-mode MSB-first bitstream LZSS (Thumb 0x08006DBC in Shanghai Advance & Angelic Layer)
  - studio.ns-pack [studio] (tier 3): parse, decode, reproduce
    Epoch / Sunsoft 32-byte-headered ns\xFF\xFF named compressed asset packs wrapping compress.ns-lz (Shanghai Advance, Kidou Tenshi Angelic Layer)
  - compress.capcom-rmf-lz [compress] (tier 3): parse, decode, reproduce
    Capcom Rockman & Forte / Mega Man & Bass MSB-first flag-byte LZ77 with 6-bit length and 10-bit distance (Thumb 0x08002880)
  - studio.capcom-rmf-bank [studio] (tier 3): parse, decode
    Capcom Rockman & Forte / Mega Man & Bass 8-byte descriptor tables and contiguous 4B-aligned compress.capcom-rmf-lz banks
  - studio.will-sprite-pack [studio] (tier 3): parse, decode
    Will / AI / Banpresto (comm-010) 4-section sprite and animation packs wrapping verified compress.will-pack Header32 frames (10 retail ROMs incl. Legend of Dynamic, Pukupuku 1-3, Mesia, Pluster World 1-2, Mech Platoon)
  - studio.strided-dir-archive [studio] (tier 3): parse, decode, reproduce
    Contiguous strided (offset, size) / (ptr, size) VFS directory archives (strides 8..=32 bytes, exact offset[i]+align(size[i])==offset[i+1] packing)
  - studio.abs-ptr-bank [studio] (tier 3): parse, decode, reproduce
    Self-anchored 4-byte-aligned absolute GBA ROM-pointer contiguous archive banks (ptrs[0]==base+4*k, anti-switch-table and anti-LUT guarded)
  - studio.rel-offset-bank-align2 [studio] (tier 3): parse, decode, reproduce
    2-byte-aligned and small-count (8..19) self-sized relative-offset archives with anti-LUT and anti-16-bit-tilemap guards
  - studio.vv-headered-bank [studio] (tier 3): parse, decode, reproduce
    Vicarious Visions / Cosmigo headered offset-table containers (+0x00 table_off, +0x08 version==1, self-sized u32 offset table at +table_off)
  - studio.detached-ptr-bank [studio] (tier 3): parse, decode, reproduce
    Detached & strided (4..=32B) absolute GBA ROM-pointer contiguous archive banks (>=512 KiB, pointer-boundary sub-banked, per-window ARM/Thumb code firewall, anti-switch-table & anti-LUT guarded)
  - compress.banpresto-fc-lz [compress] (tier 3): parse, decode, reproduce
    Banpresto NUL-terminated 0xFC absolute-offset LZ + multi-byte pattern-repeat RLE codec (Dragon Drive: World D Break)
  - studio.m4a-elf-adpcm4 [studio] (tier 3): parse, decode
    Konami / Mobile21 ELF32-wrapped M4A WaveData 4-bit ADPCM voice bank with embedded .symtab/.strtab/.shstrtab metadata tail (Mini Moni.: Mika no Happy Morning Chatty)
  - studio.brownie-sjis-script [studio] (tier 3): parse, decode
    Brownie Brown 0x1A-opcode tagged, 0x1A 0xFF-terminated 4-byte-aligned Shift-JIS dialogue and event script banks (Sennen Kazoku)
  - compress.camelot-lz [compress] (tier 3): parse, decode, reproduce
    Camelot GBA IWRAM custom decompressors (Format 0 LSB-first adaptive LZSS, Format 1 / Raw DECOMP3 MSB-first LZSS, Format 2 16-nibble MTF LZSS, and Thumb BL BCJ post-filter)
  - studio.camelot-archive [studio] (tier 3): parse, decode, reproduce
    Camelot GBA Master Asset Archives (self-pointer table + 16-byte ASCII build timestamp, language-nibble pointer masking, nested u32/u16 sub-archives, and embedded Format 0/1/2/DECOMP3 streams) with byte-identical repacking
  - studio.griptonite-raw-bg [studio] (tier 3): parse, decode, reproduce
    Griptonite / BIOS-0x00 pointer-paired uncompressed tileset/BG blobs and companion 16/256-color BGR555 palettes with byte-identical repacking
  - studio.jupiter-aob [studio] (tier 3): parse, decode, reproduce
    Jupiter 32-byte .aob/.acl sprite archives with GBA hardware OAM frame descriptors, exact OAM-derived 4bpp/8bpp tile sheet sizing, and companion BGR555 palettes
  - compress.pucrunch [compress] (tier 3): parse, decode, reproduce
    GBA PuCrunch bitstream codec (raw streams and Full Fat 4-byte u32 LE wrapped streams) with strict header invariants, exact EOF verification, and 0%-FP ROM scanner
  - compress.bpe [compress] (tier 3): parse, decode, reproduce
    Philip Gage Byte-Pair Encoding (BPE) codec supporting both Marvelous (payload-only size) and Namco (header-inclusive size) 8-byte headers with cycle-safe LIFO expansion
  - studio.marvelous-bpe-data [studio] (tier 3): parse, decode, reproduce
    Marvelous DATA master archives with sequential 8-byte group directories, relative-offset sub-tables, verified Philip Gage BPE entries, and byte-identical repacking
  - studio.namco-kw-bpe [studio] (tier 3): parse, decode, reproduce
    Namco KW\0\0 archives with 16-byte TOC records, verified header-inclusive Philip Gage BPE entries, and byte-identical repacking
  - studio.namco-pf-bpe [studio] (tier 3): parse, decode, reproduce
    Namco Pf pack archives with contiguous size/offset tables, verified header-inclusive Philip Gage BPE entries, and byte-identical repacking
  - studio.magicpockets-vfs [studio] (tier 3): parse, decode, reproduce
    Magic Pockets flat VFS archives with 8-byte (rel_offset, byte_size) contiguous directories, EZ00/EZ01/PACK/raw entry classification, and byte-identical repacking
  - studio.griptonite-sprite-lzrle [studio] (tier 3): parse, decode, reproduce
    Griptonite Games pointer-paired multi-frame sprite packs with custom self-terminating byte-stream LZ77+RLE, GBA BIOS RLE, and raw 4bpp frame decoding
  - studio.torus-southpaw-tex-bank [studio] (tier 3): parse, decode, reproduce
    Torus Games Southpaw 3D texture/sprite mipmap archives (64-byte descriptor table + pixel pool with column-span RLE sprites, column-raw walls, and uncompressed mipmapped flats) with byte-identical repacking
  - studio.brownie-offset-bank [studio] (tier 3): parse, decode, reproduce
    Brownie Brown / GBA pointer-anchored sentinel-terminated relative offset-table archives (u32 count + u32 offsets[count] + u32 end_offset) with entry extraction and byte-identical repacking
  - studio.torus-dpak [studio] (tier 3): parse, decode, reproduce
    Torus Games DPAK master archives (16-byte header, contiguous 16-byte section directory, MUSC/PATH/localized string-table classification and decoding) with byte-identical repacking
  - studio.digitaleclipse-sprite-bank [studio] (tier 3): parse, decode, reproduce
    Digital Eclipse 4-level contiguous OAM/4bpp sprite banks (SpriteBankHeader, AnimEntry, FrameEntry, FrameDesc, ImageStruct, OamPart, and RGBA compositing) with byte-identical repacking
  - studio.digitaleclipse-level-table [studio] (tier 3): parse, decode, reproduce
    Digital Eclipse 0x68-byte multi-layer BG0/BG1/BG2 level descriptor tables referencing contiguous 16-bit tilemaps, 4bpp tilesets, collision tables, and 256-color RGB555 palettes with byte-identical table repacking
  - gfx.jpeg-jfif [gfx] (tier 3): parse, decode, reproduce
    Embedded JFIF JPEG bitstreams with strict marker-segment validation (SOI/APP0/DQT/SOF/DHT/SOS/EOI), Digital Eclipse 0xFF1A SOS normalization, and byte-identical repacking
  - compress.alphadream-lz [compress] (tier 3): parse, decode, reproduce
    AlphaDream custom LZ77 + RLE + zero-interleave compressed streams (1..4-byte varint header, 5 opcodes, 0x7FFF EOF sentinel) with two-stage 0%-FP ROM scanner and byte-identical repacking
  - studio.vanguard-sprite-pack [studio] (tier 3): parse, decode, reproduce
    Vanguard / Bandai self-contained sprite & animation packs (flags=0, format=6 header, monotonic anim table, 4bpp GBA tiles, and BGR555 palette) with byte-identical repacking
  - studio.kcej-sprite-bundle [studio] (tier 3): parse, decode, reproduce
    Konami KCEJ named 6-pointer sprite bundles (28-byte descriptor tables referencing contiguous BGR555 palette, 4bpp tiles, OAM, frame indices, animations, and ASCII name) with byte-identical repacking
  - studio.kcej-bg-bundle [studio] (tier 3): parse, decode, reproduce
    Konami KCEJ 4-layer contiguous BG bundles (96-byte descriptors with exact pal+tile+map pointer contiguity, 4bpp/8bpp BGR555 palettes, tiles, and GBA screenblock tilemaps) with byte-identical repacking
  - studio.independent-arts-daup [studio] (tier 3): parse, decode, reproduce
    Independent Arts IFF-style DAUP archives with sorted hash-indexed 12-byte directories, zero sentinel, payload classification, and byte-identical 0x00-padded repacking
  - studio.visual-impact-vfs [studio] (tier 3): parse, decode, reproduce
    Visual Impact flat VFS archives with 16-byte contiguous directories, VIMGV2.0/VIVQV1.0/VICBV1.1/TBUFV1.0/LZ87 sub-asset verification, and byte-identical 0xCD-padded repacking
  - compress.visual-impact-lz87 [compress] (tier 3): parse, decode, reproduce
    Visual Impact 0x87654321 Haruhiko Okumura LZSS streams (4096-byte 0x20-initialized ring buffer) with exact unpacked-size verification and byte-identical repacking
  - studio.halfbrick-hbpak [studio] (tier 3): parse, decode, reproduce
    Halfbrick Studios HBPakFileV10 named VFS archives (128-byte unhashed and 132-byte hashed sorted directories) with file extraction and byte-identical repacking
  - audio.fullfat-sample-bank [audio] (tier 3): parse, decode, reproduce
    Full Fat Sound Engine pointer-anchored contiguous sample banks (16-byte header, XOR-0xEC 4-bit OKI ADPCM and signed 8-bit PCM) with bit-exact decoding and byte-identical repacking
  - compress.gzip [compress] (tier 3): parse, decode, reproduce
    Self-verifying RFC 1952 GZIP DEFLATE streams (CRC-32 and ISIZE trailer verified) with pure-Rust inflation and byte-identical repacking
  - compress.zlib [compress] (tier 3): parse, decode, reproduce
    Self-verifying RFC 1950 ZLIB DEFLATE streams (Adler-32 trailer verified) with pure-Rust inflation and byte-identical repacking
  - studio.capcom-mmbn-sprite [studio] (tier 3): parse, decode, reproduce
    Capcom Mega Man Battle Network 1-6 / 4.5 self-contained uncompressed sprite archives (animation tables, 20-byte frame descriptors, 4bpp tile chunks, RGB555 palettes, and 5-byte OAM piece lists) with RGBA compositing and byte-identical repacking
  - studio.dimps-bg [studio] (tier 3): parse, decode, reproduce
    Dimps GBA Engine contiguous background bundles (RGB555 palette, 4bpp/8bpp tileset, 8-bit/16-bit tilemap, and trailing 28-byte descriptor) with RGBA rendering and byte-identical repacking
  - studio.dimps-stage-map [studio] (tier 3): parse, decode, reproduce
    Dimps GBA Engine Sonic Advance 1/2/3 stage bundles (RGB555 palette, 4bpp tileset, collision heightmaps/angles/flags, 12x12 metatiles, 8-bit/16-bit FG/BG layouts, and trailing 0x64-byte MapLayer0/MapLayer1/Collision triad) with metatile rendering and byte-identical repacking
  - studio.visual-impact-vfs-v1 [studio] (tier 3): parse, decode, reproduce
    Visual Impact v1 flat VFS archives (16-byte directory records in Mode A and Mode B, raw payloads, and 0x01234567 Haruhiko Okumura LZSS streams) with full decompression and byte-identical repacking
  - studio.mto-lzpack [studio] (tier 3): parse, decode, reproduce
    MTO Racing / GT Advance wrapped GBA BIOS-LZ77 packs (Variants A, B, and C with BIOS mid-match truncation support and contiguous chain verification) with decompression and byte-identical repacking
  - studio.climax-gfx-bundle [studio] (tier 3): parse, decode, reproduce
    Climax Hot Wheels contiguous GFX bundles (BGR555 palette, 4bpp/8bpp tiles, 16-bit screenblock tilemaps, trailing 48-byte descriptor, and companion frame-pointer table) with RGBA frame rendering and byte-identical repacking
  - studio.broccoli-mcm-pipeline [studio] (tier 3): parse, decode, reproduce
    Broccoli multi-block (1..=64 x 4 KiB) 6-mode GBA BIOS compression pipeline MCM\0 containers (raw, RLE, LZ77, Huffman, Huffman->RLE, Huffman->LZ77) with full decompression and byte-identical repacking
  - studio.broccoli-mmm [studio] (tier 3): parse, decode, reproduce
    Broccoli 40-byte MMM\0 map and sprite-set containers with 5 monotonic ROM pointers (p0..=p4), trailing pointer table validation, embedded MCM\0 decoding, and byte-identical repacking
  - studio.broccoli-dsc [studio] (tier 3): parse, decode, reproduce
    Broccoli DSC\0 script and dialogue archives wrapping an MCM\0 pipeline stream with (count+1) decompressed record offsets, record extraction, and byte-identical repacking
  - studio.broccoli-dms [studio] (tier 3): parse, decode, reproduce
    Broccoli DMS\0 3-section stage and map descriptor containers (p0 stage header, p1 tile/collision MCM\0 streams, p2 end boundary) with primary MCM\0 decoding and byte-identical repacking
  - studio.chunsoft-at3p-standalone [studio] (tier 3): parse, decode, reproduce
    Standalone Chunsoft AT3PX / AT3PN LZ77 + 4bpp nibble-pattern compressed streams outside SIR0 containers with full decompression and byte-identical repacking
  - audio.ubisoft-milan-soundbank [audio] (tier 3): parse, decode, reproduce
    Ubisoft Milan C_SOUNDBANK v1/v2 audio banks (instrument table, sample offset table, DirectSound signed 8-bit PCM samples, and PSG/envelope descriptors) with PCM decoding and byte-identical repacking
  - audio.gba-pcm8-pool [audio] (tier 3): parse, decode
    Contiguous standalone signed/unsigned 8-bit DirectSound PCM waveform pools (>=4 KiB) validated via smooth autocorrelation, amplitude, zero-crossing rate, and code/tile rejection
  - compress.rfx-rar20 [compress] (tier 3): parse, decode, reproduce
    RFX Interactive embedded RAR 2.0 (Unpack20) canonical Huffman + LZ77 compressed blocks with exact bit-consumption verification and byte-identical repacking
  - compress.eurocom-edl [compress] (tier 3): parse, decode, reproduce
    Eurocom EDL mode 0 (stored) and mode 1 (LSB-first canonical Huffman + DEFLATE-table LZ77) compressed blocks with full decompression verification and byte-identical repacking
  - text.crave-bible-huff [text] (tier 3): parse, decode, reproduce
    Crave / 5000ft static 85-node binary Huffman tree and contiguous ASCII verse banks with full Huffman decoding and byte-identical repacking
  - text.fire-emblem-huff [text] (tier 3): parse, decode, reproduce
    Intelligent Systems Fire Emblem GBA binary Huffman dialogue banks (compressed bitstream pool + binary tree + root pointer + ROM pointer table) with full string decoding and byte-identical repacking (FE6/FE7/FE8)
  - text.nintendo-bmg1 [text] (tier 3): parse, decode, reproduce
    Nintendo JSystem MESGbmg1 big-endian message containers (INF1 offset table + DAT1 string pool + optional sections) with full offset verification and byte-identical repacking (Densetsu no Stafy 3, Dr. Mario + Puzzle League)
  - studio.culture-brain-tile-bank [studio] (tier 3): parse, decode, reproduce
    Culture Brain indexed 32-byte-aligned 4bpp/8bpp tile/CHR banks (zero-based monotonic u32 offset table + contiguous raw tile pool, gated on verified Thumb engine signature) with byte-identical repacking
  - studio.culture-brain-lz-pack [studio] (tier 3): parse, decode, reproduce
    Culture Brain contiguous (rel_offset, byte_size) sub-archives and custom MSB-flag LZ77 codec (1-byte short + 2-byte long backreferences) with full decompression, encoding, and byte-identical repacking
  - compress.konami-pawapoke-rle [compress] (tier 3): parse, decode, reproduce
    Konami Pawapoke custom tag-byte RLE codec and 12-byte VRAM/PRAM/EWRAM descriptor-driven stream scanner (gated on verified 24-byte Thumb decompressor signature) with lossless round-trip verification
  - studio.nst-soundbank [studio] (tier 3): parse, decode, reproduce
    Nintendo Software Technology (NST) GBA soundbank (28-byte SFX descriptor table + contiguous signed 8-bit SFX PCM pool + 12-byte song table + music PCM wave pool + S3M/IT-packed XM song modules) with byte-identical repacking
  - studio.ubisoft-montreal-tilebank [studio] (tier 3): parse, decode, reproduce
    Ubisoft Montreal dual-BPP GBA tile banks (4bpp + 8bpp tile counts and variable extra header verified from BPYE loader at 0x0808f1e6) with post-bank palette context validation and byte-identical repacking
  - studio.sonic-battle-sprite-bank [studio] (tier 3): parse, decode, reproduce
    Sonic Team / Sonic Battle fighter 16-color RGB555 palette + contiguous 4bpp sprite tile banks (verified from BSBE routines at 0x0800186c/0x080069ac, supporting standalone and 2-in-1 multi-carts) with byte-identical repacking
  - video.vv-vpx2 [video] (tier 3): parse, decode, reproduce
    Vicarious Visions vpx2 GBA video containers (24-byte header, optional 255-node Huffman tables, and exact chained variable-length frame streams) with byte-identical repacking
  - compress.vd-dev-vc [compress] (tier 3): parse, decode, reproduce
    Velez & Dubail (VD-Dev) VC escape-coded and Elias-gamma LZ77+RLE compression (verified from decompressors in AVRE at 0x080040d8, B3RE at 0x08254348, and BLXP at 0x08458f3c) with full decode, encode, and byte-identical repacking
  - studio.dimps-sprite-bank [studio] (tier 3): parse, decode, reproduce
    Dimps GBA Engine 6-pointer SpriteTables contiguous animation/dimension/OAM/palette/4bpp-tile banks (verified from loaders in ASOE at 0x0801a6e4 and BDVE at 0x080014ce) with byte-identical repacking
  - studio.digitaleclipse-asset-table [studio] (tier 3): parse, decode, reproduce
    Digital Eclipse 12-byte (rom_ptr, size, mode) Master Asset Tables (verified from A2SE loader at 0x08009f74, supporting single-ROM and bank-switched multi-carts) with BIOS-header cross-validation and byte-identical repacking
  - studio.digitaleclipse-crs [studio] (tier 3): parse, decode, reproduce
    Digital Eclipse CRS (0x05CRS) character/sprite 4bpp tile banks (verified from ASYE routines at 0x0801584c/0x08004e3c, supporting single-ROM and bank-switched multi-carts) with byte-identical repacking
  - studio.vv-anim-bank [studio] (tier 3): parse, decode, reproduce
    Vicarious Visions V2 self-referential 16-byte animation/tile/palette banks (verified from routines in BSQE at 0x08030a90, BLKE at 0x08003716, and BCNE at 0x08029c42) with byte-identical repacking
  - studio.inti-creates-gfx-bank [studio] (tier 3): parse, decode, reproduce
    Inti Creates 20-byte self-relative tile & palette descriptor banks (verified from loaders in AZCE at 0x08006326 and B4ZE at 0x0800249a across Mega Man Zero 1-4, Battle Chip Challenge, Crayon Shin-chan, and Fantastic Children) with byte-identical repacking
  - studio.barking-lizards-vfs [studio] (tier 3): parse, decode, reproduce
    Barking Lizards hash-bucketed named ROM VFS archives (verified from VFS lookup routines in BXFE and B4ME at 0x080001ca) with exact filename extraction and byte-identical repacking
  - studio.morgen-vfs [studio] (tier 3): parse, decode, reproduce
    Morgen Studios / Kiddinx sectioned ROM VFS archives (verified from VFS loaders in BUXD at 0x08117930, BWUD at 0x08125688, and BBXD at 0x080d0f8c) with empty-section support and byte-identical repacking
  - studio.rel-offset-bank [studio] (tier 3): parse, decode, reproduce
    Self-sized 4-byte-aligned relative-offset archives (verified from loaders in AROP at 0x080026d6, AFPE at 0x08037c10, A88E at 0x0805d8dc, and BS5J at 0x0802aeea) with anti-LUT/pow2 guards and byte-identical repacking
  - studio.counted-offset-bank [studio] (tier 3): parse, decode, reproduce
    Count-prefixed 4-byte-aligned relative-offset archives (verified from AUCJ loader at 0x08000628 and BWFJ table at 0x0800e734 across Namco, Konami, Hudson, Nextech, Banpresto, and Kemco) with byte-identical repacking
  - studio.mto-gta-bank [studio] (tier 3): parse, decode, reproduce
    MTO GT-Advance / Advance Rally extended counted relative-offset banks (ZeroTerminated12 & Trailer16; verified from ACAE routines at 0x08004372/0x080043a2 across ACAE, AG7J, AGWE, AR7J, A2GE, BI4E, BI7E, BARP) with byte-identical repacking
  - studio.alphadream-ufb2 [studio] (tier 3): parse, decode, reproduce
    AlphaDream UFB2 asset archives (verified from B85P routines at 0x08000914/0x08000926 for bank at 0x0834C000, 3,005 contiguous (offset, size) entries) with byte-identical repacking
  - studio.rel-offset-bank-u16 [studio] (tier 3): parse, decode, reproduce
    Self-sized 2-byte-aligned relative-offset archives (verified from ACLJ loader at 0x08004018 across ACLJ, A8LJ, B3CJ, ATOE, A9CE, BC3P) with anti-packed-u16/LUT guards and byte-identical repacking
  - studio.counted-offset-bank-u16 [studio] (tier 3): parse, decode, reproduce
    Count-prefixed 2-byte-aligned relative-offset archives (verified from LSP CT Special Forces 2 & 3 A9CE/BC3P) with anti-packed-u16/LUT guards and byte-identical repacking
  - studio.offset-size-pair-table [studio] (tier 3): parse, decode, reproduce
    Generalized (offset, size) contiguous pair-table archives (table-start relative, table-end relative, and absolute 0x08xxxxxx ROM pointer tables) with code-prologue rejection and byte-identical repacking
  - studio.payload-rel-offset-bank [studio] (tier 3): parse, decode, reproduce
    Payload-relative and small-count 4-byte-aligned relative-offset archives with anti-LUT/tilemap/code-prologue guards and byte-identical repacking
  - studio.zero-based-rel-offset-bank [studio] (tier 3): parse, decode, reproduce
    Zero-based uncounted 4-byte-aligned relative-offset archives with anti-LUT/tilemap/constant-stride/code-prologue guards and byte-identical repacking
  - text.charmap-scripts [text] (tier 2): parse, decode, reproduce, edit
    Charmap table scanning, string extraction, and pointer-aware in-ROM replacement
  - text.huffman-scripts [text] (tier 2): parse, decode, reproduce, edit
    IS-style and Camelot-style Huffman compressed text extraction and replacement
  - text.vwf-fonts [text] (tier 2): parse, decode, reproduce, edit
    1bpp/2bpp variable-width bitmap font dumping, replacement, and glyph width tables
  - text.ascii-table [text] (tier 3): parse, decode
    Pointer-guided null-terminated printable ASCII string pools discovered via verified Wait State 0 pointer tables
  - text.sjis-table [text] (tier 3): parse, decode
    Pointer-guided null-terminated Shift-JIS (JIS X 0208) string pools discovered via verified Wait State 0 pointer tables
  - text.gba-string-pool [text] (tier 3): parse, decode
    Pointer-indexed NUL-terminated printable ASCII and JIS X 0208 Shift-JIS string pools discovered via monotonic 0x08xxxxxx pointer tables
  - text.gba-string-bank [text] (tier 3): parse, decode
    Standalone contiguous NUL-terminated printable ASCII and strict JIS X 0208 Shift-JIS string banks (>=6 strings, >=256 B) in unclaimed ROM gaps
  - save.gba-schema-v2 [save] (tier 3): parse, decode, reproduce, edit
    Declarative Schema v2 save inspection, JSON export/import, field editing, checksum verification/repair, and canonical trimming across EEPROM 512B/8KB, SRAM 32KB, and Flash 64KB/128KB
  - patch.ips-bps-ups [patch] (tier 3): parse, decode, reproduce, author
    IPS, BPS, and UPS binary patch creation and CRC-verified application
  - patch.classic-nes-unlock [patch] (tier 3): parse, decode, reproduce, author
    Generic Classic NES / Famicom Mini (F***) Stage 2 anti-piracy unlock (ROM-mirror, SRAM, EEPROM, SMC) with in-place Yaz0 recompression or boot trampoline and IPS generation
  - link.gba-protocols [link] (tier 3): parse, decode
    Multi-Play 16-bit, MultiBoot, Normal SPI, GameCube JOYBus, and Wireless Adapter (AGB-015 / RFU) capture dissection and virtual link bridge
  - map.asset-map-v1 [map] (tier 3): parse, decode, reproduce, author
    Declarative formatkit.asset-map.v1 ROM asset map generation, merge, verification, Markdown reporting, and map-driven export
  - schema.formatkit-v1 [schema] (tier 3): parse, decode, reproduce, edit, author
    Declarative formatkit.schema/1 binary schema verification, decoding, CSV/field patching with sparse byte conservation, and export of all 1,451 GBA save definitions (`gbakit schema`, `gbakit save export-schema`)
  - gba.data.schema [schema] (tier 3): parse, decode, reproduce, edit
    First-class formatkit.schema/1 declarative ROM data entries in asset maps with 4-step verification, bit-exact no-op patch checks, structured JSON extraction, and byte-preserving patching (`gbakit map verify`, `gbakit assets extract|replace`)

Save Engines:  gba-save-v2, eeprom-512b, eeprom-8k, sram-32k, flash-64k, flash-128k
Patch Formats: ips, bps, ups
