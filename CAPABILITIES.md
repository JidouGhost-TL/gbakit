# gbakit Capabilities

Generated directly from `gbakit capabilities --json` (`formatkit.capabilities.v1`) for **gbakit 0.2.9** (FormatKit `0.2.3`).

## Tier Semantics

- **Tier 3**: Production-verified — full parse/decode/reproduce (and/or edit/author) with retail-corpus verification and/or byte-identical repacking.
- **Tier 2**: Partial / heuristic / umbrella — functional support with heuristic detection or multi-variant umbrella coverage.
- **Tier 1**: Experimental / prototype — early or minimal parse-only support.

## Supported Formats

| ID | Category | Capabilities | Tier | Notes |
|---|---|---|---:|---|
| `rom.agb-header` | `rom` | parse, decode, edit | 3 | 192-byte AGB cartridge header, complement checksum, SDK save tags, trailing padding, peripheral signatures, and safe power-of-2 ROM expansion up to 32 MiB |
| `rom.multiboot` | `rom` | parse, decode, reproduce | 3 | Embedded 256 KiB EWRAM MultiBoot payload scanning, extraction, and serial link server |
| `rom.multicart` | `rom` | parse, decode | 3 | Bank-aligned (64 KiB) multi-cart compilation sub-ROM detection and recursive asset-map dispatch |
| `rom.pointer-table` | `rom` | parse, decode, edit | 3 | Wait State 0 (0x08000000) ROM pointer-table discovery with zero-FP guards, sparse-NULL support, and formatkit.schema/1 export |
| `rom.record-table` | `rom` | parse, decode, edit | 3 | Fixed-stride ROM data-table discovery via RuntimeFixedRecords column-entropy drop, automatic column inference, and formatkit.schema/1 CSV round-trip patching |
| `code.arm-thumb-analysis` | `code` | parse, decode | 2 | ARM/Thumb pointer-table scanning, boot reachability trace, and callgraph extraction |
| `compress.bios-lz77` | `compress` | parse, decode, reproduce | 3 | GBA BIOS SWI 0x11/0x12 LZ77 (VRAM-safe and WRAM) and LZ11 codecs |
| `compress.bios-rle` | `compress` | parse, decode, reproduce | 3 | GBA BIOS SWI 0x14/0x15 run-length encoding |
| `compress.bios-huffman` | `compress` | parse, decode, reproduce | 3 | GBA BIOS SWI 0x13 4-bit and 8-bit Huffman codecs |
| `compress.bios-diff` | `compress` | parse, decode, reproduce | 3 | GBA BIOS SWI 0x16/0x18 8-bit and 16-bit differential filters |
| `compress.studio-codecs` | `compress` | parse, decode, reproduce | 2 | Third-party GBA studio codecs (Hudson LZ, Konami dictionary, Shin'en Mode 7, RLE! byte/halfword RLE, SGGA LZ+Huffman/Elias-gamma, Chunsoft AT4P/AT3P, Griptonite Mode-3 Elias-gamma LZ/RLE, Sting 16-bit split-stream LZ16) |
| `compress.yaz0-raw` | `compress` | parse, decode, reproduce | 3 | Headerless Yaz0-style LZSS codec (used by Classic NES / Famicom Mini Stage 2 payloads) |
| `gfx.gba-tiles-palettes` | `gfx` | parse, decode, reproduce, edit | 3 | BGR555 palettes, 4bpp/8bpp 8x8 tiles, OBJ sprites, and BG screenblock tilemaps (SCR/TMX) |
| `audio.m4a-sappy` | `audio` | parse, decode, reproduce, edit | 3 | MP2000/M4A voicegroups, song tables, PCM/DPCM/IMA-ADPCM sample replacement, and WAV/MIDI/SF2 export |
| `audio.arm-sound-engines` | `audio` | parse, decode | 2 | 21 GBA ARM audio engines (M4A + dynamic MPlayStart, GAX, MusyX, Krawall, Konami KCE, Rare, Logik State, Southpaw, RD1 Kaede, Paragon5, EAD SMA, Engine SW EIRE Stereo/Mono/v1.x, Cosmigo Sonix, Natsume PSG+PCM, Michael Delaney Stereo, Full Fat DirectSound, Hudson JP, Skyworks Hybrid PSG+PCM, Webfoot Stereo DirectSound, Skyworks PCM Stream, Torus Games Stereo DirectSound) with multi-engine detection, ARM7TDMI mixer fallbacks, and WAV/SF2 extraction |
| `video.mobiclip` | `video` | parse, decode | 3 | ActImagine Mobiclip MOC5 (GBA v1) and VXGB (GBA v2) video and audio streams |
| `ereader.dotcode` | `ereader` | parse, decode, reproduce, author | 3 | GBA e-Reader short/long DotCode strips, Reed-Solomon ECC, and BMP/PBM/PGM strip rendering |
| `ereader.vpk0` | `ereader` | parse, decode, reproduce, author | 3 | e-Reader VPK0 LZ/Huffman compression (methods 0 and 1) |
| `archive.pack` | `archive` | parse, decode, reproduce, edit | 2 | PACK studio container scanning, extraction, repacking, and in-ROM replacement |
| `archive.wayforward` | `archive` | parse, decode, reproduce, edit | 2 | WAYFORWARD container scanning, extraction, repacking, and in-ROM replacement |
| `archive.sfcd` | `archive` | parse, decode, reproduce, edit | 2 | SFCD container scanning, extraction, repacking, and in-ROM replacement |
| `studio.plt-engine` | `studio` | parse, decode, reproduce | 3 | Unified PLT0/IMG0/PAT0(+TIM0)/SCR0/TON0 multi-asset GBA studio engine container parser, scanner, and byte-identical packer |
| `studio.is-asc03` | `studio` | parse, decode, reproduce | 3 | IS-ASC03/IS-ACG03/IS-MAP01 chunked map and graphics container (CLRF, CMNT, VER, PNL, MAP, LINK, MODE, END) with symmetric repacking |
| `studio.piff-rbhf` | `studio` | parse, decode, reproduce | 3 | PIFF/RBHF/RBHH relocatable module container (BODY, PACK, PKDW, PKDL, RELC, GLOB) and GLOBAL_SET manifests with symmetric repacking |
| `studio.riff-scr` | `studio` | parse, decode, reproduce | 2 | RIFF (standard and header-inclusive SCR framing), SCR CODE bytecode + STR string tables, and SCR aligned name tables with symmetric repacking |
| `studio.anim-fram` | `studio` | parse, decode, reproduce | 3 | ANIM/FRAM sprite animation packages (chunked XY/FRAM/PAL/END CHAR, table, inline, name bank, FRAM tables/dirs/pools) with symmetric repacking |
| `studio.mbm-mcm` | `studio` | parse, decode, reproduce | 3 | Paired MBM0/MCM0 ROM asset packs (raw and 0x203 encoded payloads) with symmetric repacking |
| `studio.map0` | `studio` | parse, decode, reproduce | 3 | MAP0 4bpp packed-pixel map parser, ROM scanner, and byte-identical packer |
| `studio.mto0` | `studio` | parse, decode, reproduce | 2 | MTO0 tagged key/value and compact record tables (multi-sentinel termination) with symmetric repacking |
| `studio.brow` | `studio` | parse, decode, reproduce | 2 | BROWN named record directories (64B/30B fixed-stride) and aligned message banks with symmetric repacking |
| `studio.pac3` | `studio` | parse, decode, reproduce | 2 | PAC3 tagged control-word stream parser, ROM scanner, and byte-identical packer |
| `studio.nitro-gba` | `studio` | parse, decode, reproduce | 3 | Nitro-GBA BOM-framed RECN/RNAN/RGCN/KNBA/LBAL cell, animation, tile, and label containers with symmetric repacking |
| `studio.jcg-engine` | `studio` | parse, decode, reproduce | 3 | JSC0 tilemaps, JCL0 BGR555 palette banks, JCG0 4bpp/8bpp tilesets, and AOB0 animated-object banks with symmetric repacking |
| `studio.marker-bundles` | `studio` | parse, decode, reproduce | 3 | Marker-delimited multi-member studio bundles (AGBJ, D233, CBA0, MLXP, CNML) with symmetric repacking |
| `studio.anp-engine` | `studio` | parse, decode, reproduce | 3 | ANP animation bundles, HAP (+CG4) sprite banks, PLA palette-animation timelines, and PSI3 parameter scripts with symmetric repacking |
| `studio.scrp` | `studio` | parse, decode, reproduce | 2 | SCRP bytecode and NVAR/SVAR/FUNC symbol-table script containers with per-tag size modes and symmetric repacking |
| `studio.nsq0` | `studio` | parse, decode, reproduce | 3 | NSQ0 16-byte music event sequence tables with 0x2F END terminator and symmetric repacking |
| `studio.lv-dir` | `studio` | parse, decode, reproduce | 3 | LV1..LV6 4-byte-aligned level-name and GBA ROM-pointer directories with symmetric repacking |
| `studio.webfoot` | `studio` | parse, decode, reproduce | 3 | Webfoot GBA 0x2C-byte AreaEntry map tables and ByteCodeInterpreter script blobs with symmetric repacking |
| `studio.chunsoft-siro-at4p` | `studio` | parse, decode, reproduce | 3 | Chunsoft pksdir0 named ROM archives, SIRO/SIR0 relocatable containers, and AT4P (AT4PX/AT4PN) LZ77+nibble-pattern streams with symmetric repacking |
| `studio.griptonite-gfx` | `studio` | parse, decode, reproduce | 3 | Griptonite 4-mode graphics wrapper and Mode-3 Elias-gamma LZ77+dictionary-RLE banks with symmetric repacking |
| `studio.griptonite-huff` | `studio` | parse, decode, reproduce | 3 | Griptonite Canonical Huffman (0x20, max_bits in {18, 20}) LSB-first compressed graphics chunks with symmetric repacking |
| `studio.griptonite-bg-m3` | `studio` | parse, decode, reproduce | 3 | Griptonite BG/Screen Mode-3 containers (flags, inline BGR555 palette, optional tilemap, u16 length, and Mode-3 payload) with symmetric repacking |
| `studio.sting-lz16` | `studio` | parse, decode, reproduce | 3 | Sting 16-bit split-stream LZ16 compressed asset streams indexed by verified ROM pointer tables with symmetric repacking |
| `studio.konami-kce-cardbank` | `studio` | parse, decode, reproduce | 3 | Konami KCE named virtual-filesystem (VFS) archives with fixed-stride ASCII directories and symmetric repacking |
| `studio.a2m-archive` | `studio` | parse, decode, reproduce | 3 | A2M master ROM archives with sequential 16-color palette tables, section directories, and embedded A2M-LZSS tilesets |
| `compress.a2m-lzss` | `compress` | parse, decode, reproduce | 3 | A2M parameterized non-linear LZSS compression codec (decode and encode) |
| `compress.natsume-le` | `compress` | parse, decode, reproduce | 3 | Natsume "Le" 2-bit-flag LZ77 compression codec and verified 4-byte-aligned ROM stream scanner |
| `studio.nfp` | `studio` | parse, decode, reproduce | 3 | NFP1.1/NFP2.0 self-describing named virtual-filesystem (VFS) archives with symmetric repacking |
| `studio.flightplan` | `studio` | parse, decode, reproduce | 3 | Flight-Plan shift-offset recursive sector archives with typed chunk/LZ77/ADPCM leaf validation and symmetric repacking |
| `studio.konami-kce-cardart` | `studio` | parse, decode, reproduce | 3 | Code-anchored Konami KCE 6bpp/8bpp card-art mega-banks with symmetric 6bpp codec and byte-identical repacking |
| `studio.konami-kce-lz2bit` | `studio` | parse, decode, reproduce | 3 | Code-anchored Konami KCE 2-bit-tag LZ archives (v1, v2_nohdr, v2_hdr, Layout 1A/1B, and 32 MiB dual-bank cartridges) with full decompression and byte-identical repacking |
| `studio.konami-kceo-f0` | `studio` | parse, decode, reproduce | 3 | Code-anchored Konami KCEO 0xF0 variable-length LZ/RLE streams and strip-chained frames with shared sliding-window history and byte-identical repacking |
| `video.fvgb` | `video` | parse, decode, reproduce | 3 | FVGB GBA video containers with length-prefixed frames, audio track, chapter seek table, and symmetric repacking |
| `video.svq1-gba` | `video` | parse, decode, reproduce | 3 | SVQ1 GBA video containers with frame timing flags, monotonic keyframe tables, SVQ1 bitstream, audio track, and symmetric repacking |
| `studio.vicarious-visions-tiles` | `studio` | parse, decode, reproduce | 3 | Vicarious Visions contiguous length-prefixed 4bpp/8bpp tileset packs with blank tile #0 validation and byte-identical repacking |
| `studio.climax-agb` | `studio` | parse, decode, reproduce | 3 | Climax Studios AGB!/AGB* 8bpp OAM meta-sprites (raw and BIOS RLE 0x30) and column-span RLE billboards with symmetric repacking |
| `studio.rocket-2n` | `studio` | parse, decode, reproduce | 3 | Rocket Company relative-u32 bank archives with ECD\x01 chunk header inspection, end\x1a sentinels, and byte-identical repacking |
| `studio.orbital-tiles` | `studio` | parse, decode, reproduce | 3 | Orbital Media pointer-table-anchored 8bpp isometric tile-cache banks with blank tile #0 validation and byte-identical repacking |
| `compress.ez00` | `compress` | parse, decode, reproduce | 3 | EZ00 LZ77 + 3-tree canonical Huffman codec and verified 4-byte-aligned ROM stream scanner |
| `compress.nsp8` | `compress` | parse, decode, reproduce | 3 | NSP8 reverse-order LZ + RLE codec (8-bit, 16-bit, and inter-frame delta modes) and verified ROM scanner |
| `compress.webfoot-lz` | `compress` | parse, decode, reproduce | 3 | Webfoot Technologies custom 32-bit MSB-first bitstream LZ codec (hdr8, hdr4, and raw wrappers) with ARM prologue-gated ROM scanner |
| `gfx.gif` | `gfx` | parse, decode, reproduce | 3 | Embedded GIF87a/GIF89a graphics assets with full block-stream validation and 1-byte-unaligned ROM scanner |
| `studio.sabarasa-vfs` | `studio` | parse, decode, reproduce | 3 | SABAfs!! named virtual-filesystem (VFS) archives with 12-byte directory tables, ASCII string tables, and byte-identical repacking |
| `studio.bandai-mmm` | `studio` | parse, decode, reproduce | 3 | MMM\0 multi-table media containers with embedded multi-block MCM\0 payloads and byte-identical repacking |
| `audio.stream53` | `audio` | parse, decode, reproduce | 3 | Chained 4-byte-aligned 0x53-tagged audio packet streams with zero-gap verification and byte-identical repacking |
| `audio.krawall-voice` | `audio` | parse, decode | 3 | Krawall full Sample* pointer tables (18-byte Sample headers, unsigned 8-bit PCM voice/commentary/SFX banks, and 64-byte 0x80 interpolation guard verification) |
| `audio.gax-fx-sample` | `audio` | parse, decode | 3 | Shin'en GAX full {rom_ptr, length} FX/speech sample tables with {0, 0} empty-slot traversal and unsigned 8-bit PCM verification |
| `audio.engine-sw-sfx` | `audio` | parse, decode | 3 | Engine Software 12-byte self-describing {rel_offset, length, sample_rate} signed 8-bit PCM SFX/voice banks with exact zero-gap contiguity verification |
| `audio.mobius-ccsf` | `audio` | parse, decode, reproduce | 3 | Mobius Entertainment CCSF 16-bit LZ ring-buffer streaming audio archives with 4096-byte ring-buffer PCM decoding and byte-identical repacking |
| `studio.mobius-lz-tileset` | `studio` | parse, decode, reproduce | 3 | Mobius Entertainment 8bpp Mobius-LZ and raw 8x8 tilesets with leading 256-color GBA RGB555 palette and byte-identical repacking |
| `audio.mobius-gsm-voice` | `audio` | parse, decode, reproduce | 3 | Mobius Entertainment GSM 06.10 Full-Rate voice clips (u32 payload size + 33-byte 0xD0..0xDF frames) with byte-identical repacking |
| `audio.mobius-sfx-pcm` | `audio` | parse, decode, reproduce | 3 | Mobius Entertainment 12-byte-header signed 8-bit PCM SFX chains with validated playback rates and byte-identical repacking |
| `studio.vv-iso-level` | `studio` | parse, decode, reproduce | 3 | Vicarious Visions RLE isometric level banks (metatiles, row-indexed RLE tilemap layers, 256-color RGB555 palette, and hybrid 4bpp/8bpp/mini-palette tile banks) with byte-identical repacking |
| `studio.vv-sprite-bank` | `studio` | parse, decode | 3 | Vicarious Visions self-referential sprite banks (20-byte header, 24-byte animations, 44-byte frames, 8-byte OAM pieces, 4bpp tile pools, and RGB555 palettes in self-contained and pooled pack layouts) |
| `studio.mistic-burp` | `studio` | parse, decode, reproduce | 3 | Mistic Software hierarchical Burp VFS archives with 20-byte LE TOC, recursive sub-archives, Raw DEFLATE (RFC 1951), RNC2 CRC-16, and BIOS Huff+LZ77 leaf decoders |
| `compress.rnc2` | `compress` | parse, decode, reproduce | 3 | Rob Northen Compression Method 2 (RNC\x02) codec with 18-byte BE header, dual CRC-16 (0xA001) verification, and verified ROM scanner |
| `compress.camelot-lz` | `compress` | parse, decode, reproduce | 3 | Camelot GBA IWRAM custom decompressors (Format 0 LSB-first adaptive LZSS, Format 1 / Raw DECOMP3 MSB-first LZSS, Format 2 16-nibble MTF LZSS, and Thumb BL BCJ post-filter) |
| `studio.camelot-archive` | `studio` | parse, decode, reproduce | 3 | Camelot GBA Master Asset Archives (self-pointer table + 16-byte ASCII build timestamp, language-nibble pointer masking, nested u32/u16 sub-archives, and embedded Format 0/1/2/DECOMP3 streams) with byte-identical repacking |
| `studio.griptonite-raw-bg` | `studio` | parse, decode, reproduce | 3 | Griptonite / BIOS-0x00 pointer-paired uncompressed tileset/BG blobs and companion 16/256-color BGR555 palettes with byte-identical repacking |
| `studio.jupiter-aob` | `studio` | parse, decode, reproduce | 3 | Jupiter 32-byte .aob/.acl sprite archives with GBA hardware OAM frame descriptors, exact OAM-derived 4bpp/8bpp tile sheet sizing, and companion BGR555 palettes |
| `compress.pucrunch` | `compress` | parse, decode, reproduce | 3 | GBA PuCrunch bitstream codec (raw streams and Full Fat 4-byte u32 LE wrapped streams) with strict header invariants, exact EOF verification, and 0%-FP ROM scanner |
| `compress.bpe` | `compress` | parse, decode, reproduce | 3 | Philip Gage Byte-Pair Encoding (BPE) codec supporting both Marvelous (payload-only size) and Namco (header-inclusive size) 8-byte headers with cycle-safe LIFO expansion |
| `studio.marvelous-bpe-data` | `studio` | parse, decode, reproduce | 3 | Marvelous DATA master archives with sequential 8-byte group directories, relative-offset sub-tables, verified Philip Gage BPE entries, and byte-identical repacking |
| `studio.namco-kw-bpe` | `studio` | parse, decode, reproduce | 3 | Namco KW\0\0 archives with 16-byte TOC records, verified header-inclusive Philip Gage BPE entries, and byte-identical repacking |
| `studio.namco-pf-bpe` | `studio` | parse, decode, reproduce | 3 | Namco Pf pack archives with contiguous size/offset tables, verified header-inclusive Philip Gage BPE entries, and byte-identical repacking |
| `studio.magicpockets-vfs` | `studio` | parse, decode, reproduce | 3 | Magic Pockets flat VFS archives with 8-byte (rel_offset, byte_size) contiguous directories, EZ00/EZ01/PACK/raw entry classification, and byte-identical repacking |
| `studio.griptonite-sprite-lzrle` | `studio` | parse, decode, reproduce | 3 | Griptonite Games pointer-paired multi-frame sprite packs with custom self-terminating byte-stream LZ77+RLE, GBA BIOS RLE, and raw 4bpp frame decoding |
| `studio.torus-southpaw-tex-bank` | `studio` | parse, decode, reproduce | 3 | Torus Games Southpaw 3D texture/sprite mipmap archives (64-byte descriptor table + pixel pool with column-span RLE sprites, column-raw walls, and uncompressed mipmapped flats) with byte-identical repacking |
| `studio.brownie-offset-bank` | `studio` | parse, decode, reproduce | 3 | Brownie Brown / GBA pointer-anchored sentinel-terminated relative offset-table archives (u32 count + u32 offsets[count] + u32 end_offset) with entry extraction and byte-identical repacking |
| `studio.torus-dpak` | `studio` | parse, decode, reproduce | 3 | Torus Games DPAK master archives (16-byte header, contiguous 16-byte section directory, MUSC/PATH/localized string-table classification and decoding) with byte-identical repacking |
| `studio.digitaleclipse-sprite-bank` | `studio` | parse, decode, reproduce | 3 | Digital Eclipse 4-level contiguous OAM/4bpp sprite banks (SpriteBankHeader, AnimEntry, FrameEntry, FrameDesc, ImageStruct, OamPart, and RGBA compositing) with byte-identical repacking |
| `studio.digitaleclipse-level-table` | `studio` | parse, decode, reproduce | 3 | Digital Eclipse 0x68-byte multi-layer BG0/BG1/BG2 level descriptor tables referencing contiguous 16-bit tilemaps, 4bpp tilesets, collision tables, and 256-color RGB555 palettes with byte-identical table repacking |
| `gfx.jpeg-jfif` | `gfx` | parse, decode, reproduce | 3 | Embedded JFIF JPEG bitstreams with strict marker-segment validation (SOI/APP0/DQT/SOF/DHT/SOS/EOI), Digital Eclipse 0xFF1A SOS normalization, and byte-identical repacking |
| `compress.alphadream-lz` | `compress` | parse, decode, reproduce | 3 | AlphaDream custom LZ77 + RLE + zero-interleave compressed streams (1..4-byte varint header, 5 opcodes, 0x7FFF EOF sentinel) with two-stage 0%-FP ROM scanner and byte-identical repacking |
| `studio.vanguard-sprite-pack` | `studio` | parse, decode, reproduce | 3 | Vanguard / Bandai self-contained sprite & animation packs (flags=0, format=6 header, monotonic anim table, 4bpp GBA tiles, and BGR555 palette) with byte-identical repacking |
| `studio.kcej-sprite-bundle` | `studio` | parse, decode, reproduce | 3 | Konami KCEJ named 6-pointer sprite bundles (28-byte descriptor tables referencing contiguous BGR555 palette, 4bpp tiles, OAM, frame indices, animations, and ASCII name) with byte-identical repacking |
| `studio.kcej-bg-bundle` | `studio` | parse, decode, reproduce | 3 | Konami KCEJ 4-layer contiguous BG bundles (96-byte descriptors with exact pal+tile+map pointer contiguity, 4bpp/8bpp BGR555 palettes, tiles, and GBA screenblock tilemaps) with byte-identical repacking |
| `studio.independent-arts-daup` | `studio` | parse, decode, reproduce | 3 | Independent Arts IFF-style DAUP archives with sorted hash-indexed 12-byte directories, zero sentinel, payload classification, and byte-identical 0x00-padded repacking |
| `studio.visual-impact-vfs` | `studio` | parse, decode, reproduce | 3 | Visual Impact flat VFS archives with 16-byte contiguous directories, VIMGV2.0/VIVQV1.0/VICBV1.1/TBUFV1.0/LZ87 sub-asset verification, and byte-identical 0xCD-padded repacking |
| `compress.visual-impact-lz87` | `compress` | parse, decode, reproduce | 3 | Visual Impact 0x87654321 Haruhiko Okumura LZSS streams (4096-byte 0x20-initialized ring buffer) with exact unpacked-size verification and byte-identical repacking |
| `studio.halfbrick-hbpak` | `studio` | parse, decode, reproduce | 3 | Halfbrick Studios HBPakFileV10 named VFS archives (128-byte unhashed and 132-byte hashed sorted directories) with file extraction and byte-identical repacking |
| `audio.fullfat-sample-bank` | `audio` | parse, decode, reproduce | 3 | Full Fat Sound Engine pointer-anchored contiguous sample banks (16-byte header, XOR-0xEC 4-bit OKI ADPCM and signed 8-bit PCM) with bit-exact decoding and byte-identical repacking |
| `compress.gzip` | `compress` | parse, decode, reproduce | 3 | Self-verifying RFC 1952 GZIP DEFLATE streams (CRC-32 and ISIZE trailer verified) with pure-Rust inflation and byte-identical repacking |
| `compress.zlib` | `compress` | parse, decode, reproduce | 3 | Self-verifying RFC 1950 ZLIB DEFLATE streams (Adler-32 trailer verified) with pure-Rust inflation and byte-identical repacking |
| `studio.capcom-mmbn-sprite` | `studio` | parse, decode, reproduce | 3 | Capcom Mega Man Battle Network 1-6 / 4.5 self-contained uncompressed sprite archives (animation tables, 20-byte frame descriptors, 4bpp tile chunks, RGB555 palettes, and 5-byte OAM piece lists) with RGBA compositing and byte-identical repacking |
| `studio.dimps-bg` | `studio` | parse, decode, reproduce | 3 | Dimps GBA Engine contiguous background bundles (RGB555 palette, 4bpp/8bpp tileset, 8-bit/16-bit tilemap, and trailing 28-byte descriptor) with RGBA rendering and byte-identical repacking |
| `studio.dimps-stage-map` | `studio` | parse, decode, reproduce | 3 | Dimps GBA Engine Sonic Advance 1/2/3 stage bundles (RGB555 palette, 4bpp tileset, collision heightmaps/angles/flags, 12x12 metatiles, 8-bit/16-bit FG/BG layouts, and trailing 0x64-byte MapLayer0/MapLayer1/Collision triad) with metatile rendering and byte-identical repacking |
| `studio.visual-impact-vfs-v1` | `studio` | parse, decode, reproduce | 3 | Visual Impact v1 flat VFS archives (16-byte directory records in Mode A and Mode B, raw payloads, and 0x01234567 Haruhiko Okumura LZSS streams) with full decompression and byte-identical repacking |
| `studio.mto-lzpack` | `studio` | parse, decode, reproduce | 3 | MTO Racing / GT Advance wrapped GBA BIOS-LZ77 packs (Variants A, B, and C with BIOS mid-match truncation support and contiguous chain verification) with decompression and byte-identical repacking |
| `studio.climax-gfx-bundle` | `studio` | parse, decode, reproduce | 3 | Climax Hot Wheels contiguous GFX bundles (BGR555 palette, 4bpp/8bpp tiles, 16-bit screenblock tilemaps, trailing 48-byte descriptor, and companion frame-pointer table) with RGBA frame rendering and byte-identical repacking |
| `studio.broccoli-mcm-pipeline` | `studio` | parse, decode, reproduce | 3 | Broccoli multi-block (1..=64 x 4 KiB) 6-mode GBA BIOS compression pipeline MCM\0 containers (raw, RLE, LZ77, Huffman, Huffman->RLE, Huffman->LZ77) with full decompression and byte-identical repacking |
| `studio.broccoli-mmm` | `studio` | parse, decode, reproduce | 3 | Broccoli 40-byte MMM\0 map and sprite-set containers with 5 monotonic ROM pointers (p0..=p4), trailing pointer table validation, embedded MCM\0 decoding, and byte-identical repacking |
| `studio.broccoli-dsc` | `studio` | parse, decode, reproduce | 3 | Broccoli DSC\0 script and dialogue archives wrapping an MCM\0 pipeline stream with (count+1) decompressed record offsets, record extraction, and byte-identical repacking |
| `studio.broccoli-dms` | `studio` | parse, decode, reproduce | 3 | Broccoli DMS\0 3-section stage and map descriptor containers (p0 stage header, p1 tile/collision MCM\0 streams, p2 end boundary) with primary MCM\0 decoding and byte-identical repacking |
| `studio.chunsoft-at3p-standalone` | `studio` | parse, decode, reproduce | 3 | Standalone Chunsoft AT3PX / AT3PN LZ77 + 4bpp nibble-pattern compressed streams outside SIR0 containers with full decompression and byte-identical repacking |
| `audio.ubisoft-milan-soundbank` | `audio` | parse, decode, reproduce | 3 | Ubisoft Milan C_SOUNDBANK v1/v2 audio banks (instrument table, sample offset table, DirectSound signed 8-bit PCM samples, and PSG/envelope descriptors) with PCM decoding and byte-identical repacking |
| `compress.rfx-rar20` | `compress` | parse, decode, reproduce | 3 | RFX Interactive embedded RAR 2.0 (Unpack20) canonical Huffman + LZ77 compressed blocks with exact bit-consumption verification and byte-identical repacking |
| `compress.eurocom-edl` | `compress` | parse, decode, reproduce | 3 | Eurocom EDL mode 0 (stored) and mode 1 (LSB-first canonical Huffman + DEFLATE-table LZ77) compressed blocks with full decompression verification and byte-identical repacking |
| `text.crave-bible-huff` | `text` | parse, decode, reproduce | 3 | Crave / 5000ft static 85-node binary Huffman tree and contiguous ASCII verse banks with full Huffman decoding and byte-identical repacking |
| `studio.culture-brain-tile-bank` | `studio` | parse, decode, reproduce | 3 | Culture Brain indexed 32-byte-aligned 4bpp/8bpp tile/CHR banks (zero-based monotonic u32 offset table + contiguous raw tile pool, gated on verified Thumb engine signature) with byte-identical repacking |
| `studio.culture-brain-lz-pack` | `studio` | parse, decode, reproduce | 3 | Culture Brain contiguous (rel_offset, byte_size) sub-archives and custom MSB-flag LZ77 codec (1-byte short + 2-byte long backreferences) with full decompression, encoding, and byte-identical repacking |
| `compress.konami-pawapoke-rle` | `compress` | parse, decode, reproduce | 3 | Konami Pawapoke custom tag-byte RLE codec and 12-byte VRAM/PRAM/EWRAM descriptor-driven stream scanner (gated on verified 24-byte Thumb decompressor signature) with lossless round-trip verification |
| `studio.ubisoft-montreal-tilebank` | `studio` | parse, decode, reproduce | 3 | Ubisoft Montreal dual-BPP GBA tile banks (4bpp + 8bpp tile counts and variable extra header verified from BPYE::FUN_0808f1e6) with post-bank palette context validation and byte-identical repacking |
| `studio.sonic-battle-sprite-bank` | `studio` | parse, decode, reproduce | 3 | Sonic Team / Sonic Battle fighter 16-color RGB555 palette + contiguous 4bpp sprite tile banks (verified from BSBE::FUN_0800186c/FUN_080069ac, supporting standalone and 2-in-1 multi-carts) with byte-identical repacking |
| `video.vv-vpx2` | `video` | parse, decode, reproduce | 3 | Vicarious Visions vpx2 GBA video containers (24-byte header, optional 255-node Huffman tables, and exact chained variable-length frame streams) with byte-identical repacking |
| `text.charmap-scripts` | `text` | parse, decode, reproduce, edit | 2 | Charmap table scanning, string extraction, and pointer-aware in-ROM replacement |
| `text.huffman-scripts` | `text` | parse, decode, reproduce, edit | 2 | IS-style and Camelot-style Huffman compressed text extraction and replacement |
| `text.vwf-fonts` | `text` | parse, decode, reproduce, edit | 2 | 1bpp/2bpp variable-width bitmap font dumping, replacement, and glyph width tables |
| `text.ascii-table` | `text` | parse, decode | 3 | Pointer-guided null-terminated printable ASCII string pools discovered via verified Wait State 0 pointer tables |
| `text.sjis-table` | `text` | parse, decode | 3 | Pointer-guided null-terminated Shift-JIS (JIS X 0208) string pools discovered via verified Wait State 0 pointer tables |
| `save.gba-schema-v2` | `save` | parse, decode, reproduce, edit | 3 | Declarative Schema v2 save inspection, JSON export/import, field editing, checksum verification/repair, and canonical trimming across EEPROM 512B/8KB, SRAM 32KB, and Flash 64KB/128KB |
| `patch.ips-bps-ups` | `patch` | parse, decode, reproduce, author | 3 | IPS, BPS, and UPS binary patch creation and CRC-verified application |
| `patch.classic-nes-unlock` | `patch` | parse, decode, reproduce, author | 3 | Generic Classic NES / Famicom Mini (F***) Stage 2 anti-piracy unlock (ROM-mirror, SRAM, EEPROM, SMC) with in-place Yaz0 recompression or boot trampoline and IPS generation |
| `link.gba-protocols` | `link` | parse, decode | 3 | Multi-Play 16-bit, MultiBoot, Normal SPI, GameCube JOYBus, and Wireless Adapter (AGB-015 / RFU) capture dissection and virtual link bridge |
| `map.asset-map-v1` | `map` | parse, decode, reproduce, author | 3 | Declarative formatkit.asset-map.v1 ROM asset map generation, merge, verification, Markdown reporting, and map-driven export |
| `schema.formatkit-v1` | `schema` | parse, decode, reproduce, edit, author | 3 | Declarative formatkit.schema/1 binary schema verification, decoding, CSV/field patching with sparse byte conservation, and export of all 1,451 GBA save definitions (`gbakit schema`, `gbakit save export-schema`) |
| `gba.data.schema` | `schema` | parse, decode, reproduce, edit | 3 | First-class formatkit.schema/1 declarative ROM data entries in asset maps with 4-step verification, bit-exact no-op patch checks, structured JSON extraction, and byte-preserving patching (`gbakit map verify`, `gbakit assets extract|replace`) |

## Save Engines

- `gba-save-v2`
- `eeprom-512b`
- `eeprom-8k`
- `sram-32k`
- `flash-64k`
- `flash-128k`

## Patch Formats

- `ips`
- `bps`
- `ups`
