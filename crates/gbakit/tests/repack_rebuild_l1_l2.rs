//! Comprehensive Level 1 (container/format extract -> rebuild -> byte-identical & mutated)
//! and Level 2 (whole-ROM surgical repack, slack-space relocation, pointer update, header
//! integrity, `formatkit.asset-map.v1` verification, and BPS/UPS patch round-trip) test suite
//! covering Wave-1, Wave-2, Wave-3, and Wave-4 GBA studio formats, archives, and multicarts.

#![deny(unsafe_code)]

use gba_compress::{
    decode_at4p, decode_griptonite_m3, decode_rle_excl, decode_sgga, decode_sting_lz16,
    encode_at4p, encode_griptonite_m3, encode_rle_excl_byte, encode_sgga_raw, encode_sting_lz16,
    AT4P_MAX_OUTPUT, RLE_EXCL_MAX_OUTPUT, SGGA_MAX_OUTPUT, STING_LZ16_MAX_OUTPUT,
};
use gba_patches::{apply_patch_unified, BpsPatch, UpsPatch};
use gba_rom::formats::{
    anim_fram, anp_engine, brow, chunsoft_siro, griptonite_gfx, is_asc03, jcg_engine,
    konami_kce_vfs, lv_dir, map0, marker_bundles, mbm_mcm, mto0, nitro_gba, nsq0, pac3, piff_rbhf,
    plt_engine, riff_scr, scrp, sting_lz16, webfoot,
};
use gba_rom::{
    compute_header_complement, extract_archive_entries, pack_archive, parse_archive,
    replace_archive_in_rom, replace_extent_in_rom, rom_offset_to_bus, scan_all_studio_formats,
    scan_multicart_subroms, validate_studio_format_slice, AgbHeader, ArchiveFormat,
    ArchiveReplaceOptions, ExtentReplaceOptions, AGB_LOGO_LEN, AGB_LOGO_OFFSET, AGB_NINTENDO_LOGO,
    FORMAT_ID_ANIM_FRAM, FORMAT_ID_ANP_ENGINE, FORMAT_ID_BROW, FORMAT_ID_CHUNSOFT_SIRO,
    FORMAT_ID_GRIPTONITE_GFX, FORMAT_ID_IS_ASC03, FORMAT_ID_JCG_ENGINE,
    FORMAT_ID_KONAMI_KCE_CARDBANK, FORMAT_ID_LV_DIR, FORMAT_ID_MAP0, FORMAT_ID_MARKER_BUNDLES,
    FORMAT_ID_MBM_MCM, FORMAT_ID_MTO0, FORMAT_ID_MULTICART_SUBROM, FORMAT_ID_NITRO_GBA,
    FORMAT_ID_NSQ0, FORMAT_ID_PAC3, FORMAT_ID_PIFF_RBHF, FORMAT_ID_PLT_ENGINE, FORMAT_ID_RIFF_SCR,
    FORMAT_ID_SCRP, FORMAT_ID_STING_LZ16, FORMAT_ID_WEBFOOT, HEADER_SIZE, ROM_BUS_BASE,
};
use gbakit::asset_map::{generate_asset_map, verify_asset_map, GenerateOptions};
use sha2::{Digest, Sha256};

// -----------------------------------------------------------------------------
// Deterministic synthetic fixture builders (zero retail ROM dependencies)
// -----------------------------------------------------------------------------

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn make_valid_agb_header(title: &[u8; 12], code: &[u8; 4]) -> [u8; HEADER_SIZE] {
    let mut h = [0u8; HEADER_SIZE];
    // ARM branch instruction at 0x00
    h[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    h[AGB_LOGO_OFFSET..AGB_LOGO_OFFSET + AGB_LOGO_LEN].copy_from_slice(&AGB_NINTENDO_LOGO);
    h[0xA0..0xAC].copy_from_slice(title);
    h[0xAC..0xB0].copy_from_slice(code);
    h[0xB0..0xB2].copy_from_slice(b"01");
    h[0xB2] = 0x96;
    h[0xBD] = compute_header_complement(&h[0xA0..0xBD]);
    h
}

fn make_plt0(fill_color: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(48);
    out.extend_from_slice(b"PLT\0");
    out.extend_from_slice(&16u32.to_le_bytes());
    for i in 0u16..20 {
        let c = fill_color.wrapping_add(i.wrapping_mul(0x0421)) & 0x7FFF;
        out.extend_from_slice(&c.to_le_bytes());
    }
    out
}

fn make_clrf_is_asc03(cmnt: &[u8]) -> Vec<u8> {
    let push_chunk = |out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]| {
        out.extend_from_slice(tag);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
    };
    let mut out = Vec::new();
    push_chunk(&mut out, b"CLRF", &[0u8; 128]);
    push_chunk(&mut out, b"LINK", b"bg_01.acg\0");
    push_chunk(&mut out, b"CMNT", cmnt);
    push_chunk(&mut out, b"CLRC", &[0x00, 0x00]);
    push_chunk(&mut out, b"MODE", &[32, 32, 0, 2]);
    push_chunk(&mut out, b"VER ", b"IS-ASC03");
    push_chunk(&mut out, b"END ", &[]);
    out
}

fn make_piff_rbhf(body_payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"PACK");
    body.extend_from_slice(&16u32.to_le_bytes());
    body.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    body.extend_from_slice(b"BODY");
    body.extend_from_slice(&(body_payload.len() as u32).to_le_bytes());
    body.extend_from_slice(body_payload);
    body.extend_from_slice(b"RELC");
    body.extend_from_slice(&12u32.to_le_bytes());
    body.extend_from_slice(&[0u8; 12]);
    body.extend_from_slice(b"GLOB");
    body.extend_from_slice(&24u32.to_le_bytes());
    body.extend_from_slice(&[0x11u8; 16]);

    let table_len = 24u32;
    let total_size = 20u32 + table_len + body.len() as u32;
    let mut out = Vec::with_capacity(total_size as usize);
    out.extend_from_slice(b"PIFF");
    out.extend_from_slice(&total_size.to_le_bytes());
    out.extend_from_slice(b"RBHF");
    out.extend_from_slice(b"RBHH");
    out.extend_from_slice(&table_len.to_le_bytes());
    // Entry 0 (PACK)
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&64u32.to_le_bytes());
    out.extend_from_slice(&0x0004_0002u32.to_le_bytes());
    // Entry 1 (BODY)
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(body_payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x0004_0000u32.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn make_riff_scr(code_payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"SCR ");
    // CODE chunk: inner code_len + payload
    let code_chunk_len = (4 + code_payload.len()) as u32;
    body.extend_from_slice(b"CODE");
    body.extend_from_slice(&code_chunk_len.to_le_bytes());
    body.extend_from_slice(&(code_payload.len() as u32).to_le_bytes());
    body.extend_from_slice(code_payload);
    if !code_payload.len().is_multiple_of(2) {
        body.push(0);
    }
    // STR chunk with 2 strings
    let strings: &[&[u8]] = &[b"hello", b"world"];
    let mut str_payload = Vec::new();
    str_payload.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    let mut off = 0u32;
    for s in strings {
        str_payload.extend_from_slice(&off.to_le_bytes());
        off += (s.len() + 1) as u32;
    }
    for s in strings {
        str_payload.extend_from_slice(s);
        str_payload.push(0);
    }
    body.extend_from_slice(b"STR ");
    body.extend_from_slice(&(str_payload.len() as u32).to_le_bytes());
    body.extend_from_slice(&str_payload);
    if !str_payload.len().is_multiple_of(2) {
        body.push(0);
    }

    let total = 8 + body.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn make_anim_fram(fram_w: u32, fram_h: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"ANIM");
    buf.extend_from_slice(&0xC0u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(b"XY  ");
    buf.extend_from_slice(&8u32.to_le_bytes());
    buf.extend_from_slice(&fram_w.to_le_bytes());
    buf.extend_from_slice(&fram_h.to_le_bytes());
    buf.extend_from_slice(b"FRAM");
    buf.extend_from_slice(&8u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(b"PAL ");
    buf.extend_from_slice(&8u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x001Fu16.to_le_bytes());
    buf.extend_from_slice(&0x03E0u16.to_le_bytes());
    buf
}

fn make_mbm_mcm(stored: usize, decoded: u32, fill: u8) -> Vec<u8> {
    let mut d = vec![0u8; 48 + stored];
    d[0..4].copy_from_slice(b"MBM\0");
    d[4..8].copy_from_slice(&0x0020_0400u32.to_le_bytes());
    d[8..10].copy_from_slice(&0x20u16.to_le_bytes());
    d[10..12].copy_from_slice(&0x10u16.to_le_bytes());
    d[14..16].copy_from_slice(&0x10u16.to_le_bytes());
    d[16..20].copy_from_slice(&0x0800_1000u32.to_le_bytes());
    d[20..24].copy_from_slice(&(0x0800_0000u32 + stored as u32).to_le_bytes());
    d[24..28].copy_from_slice(b"MCM\0");
    d[28..32].copy_from_slice(&decoded.to_le_bytes());
    d[32..36].copy_from_slice(&0x0000_1000u32.to_le_bytes());
    d[36..40].copy_from_slice(&1u32.to_le_bytes());
    d[40..44].copy_from_slice(&0u32.to_le_bytes());
    d[44..48].copy_from_slice(&0x0800_0000u32.to_le_bytes());
    d[48..].fill(fill);
    d
}

fn make_map0(w: u16, h: u16, fill: u8) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MAP\0");
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    let byte_len = (usize::from(w) * usize::from(h)).div_ceil(2);
    out.extend_from_slice(&vec![fill; byte_len]);
    out
}

fn make_mto0() -> Vec<u8> {
    let mut out = Vec::new();
    for (k, v) in [(3000u32, 0u32), (4500, 13), (17157, 1)] {
        out.extend_from_slice(b"MTO\0");
        out.extend_from_slice(&k.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"MTO\0");
    out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    out.extend_from_slice(&9u32.to_le_bytes());
    out
}

fn make_brow_dir() -> Vec<u8> {
    let mut data = Vec::new();
    for (r, name) in [b"BROWN001", b"BROWN002"].iter().enumerate() {
        data.extend_from_slice(&name[..]);
        for w in [0x1008u32, 0x80, 0x40, 8, 0, 0] {
            data.extend_from_slice(&w.to_le_bytes());
        }
        let base: u32 = if r == 0 { 0x1000 } else { 0x2000 };
        for i in 0..8 {
            data.extend_from_slice(&(base + i * 0x100).to_le_bytes());
        }
    }
    data
}

fn make_pac3() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"PAC3");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&0xB000_0001u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    for w in [0x8000_0001u32, 0u32, 0xFFFF_FFFFu32, 0u32] {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

fn make_nitro_rgcn(tile_bytes: &[u8]) -> Vec<u8> {
    let mut rahc_payload = Vec::new();
    rahc_payload.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    rahc_payload.extend_from_slice(&3u32.to_le_bytes());
    rahc_payload.extend_from_slice(&0x10u32.to_le_bytes());
    rahc_payload.extend_from_slice(&256u32.to_le_bytes());
    rahc_payload.extend_from_slice(&(tile_bytes.len() as u32).to_le_bytes());
    rahc_payload.extend_from_slice(&0x18u32.to_le_bytes());
    rahc_payload.extend_from_slice(tile_bytes);

    let container = nitro_gba::NitroContainer {
        magic: *b"RGCN",
        version: 0x0100,
        total_size: (16 + 8 + rahc_payload.len()) as u32,
        blocks: vec![nitro_gba::NitroBlock {
            tag: *b"RAHC",
            payload: rahc_payload,
        }],
        record_count: tile_bytes.len() / 32,
        consumed_end: 16 + 8 + 24 + tile_bytes.len(),
    };
    nitro_gba::NitroGbaAsset::Rgcn(container).to_bytes().unwrap()
}

fn make_jcg_jsc0() -> Vec<u8> {
    jcg_engine::JcgEngineAsset::Jsc(jcg_engine::JscTilemap {
        reserved: 0,
        flags: 0,
        width: 8,
        height: 4,
        cells_le: vec![0x01; 64],
        consumed_end: 80,
    })
    .to_bytes()
    .unwrap()
}

fn make_agbj_bundle() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"AGBJ");
    out.extend_from_slice(&0x0096_3130u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[0x11; 16]);
    out
}

fn make_anp_pla() -> Vec<u8> {
    anp_engine::AnpEngineAsset::Pla(anp_engine::PlaAsset {
        flags: 0x0200_0100,
        steps: vec![[0x05, 0], [0x05, 1], [0x05, 0]],
        palette_count: 2,
        palette_bytes: vec![0x00; 64],
        consumed_end: 0,
    })
    .to_bytes()
    .unwrap()
}

fn make_scrp(bytecode: &[u8]) -> Vec<u8> {
    let mut nvar_payload = Vec::new();
    nvar_payload.extend_from_slice(b"g_var\0");
    nvar_payload.extend_from_slice(&8u32.to_le_bytes());
    nvar_payload.push(0);

    let mut func_payload = Vec::new();
    func_payload.extend_from_slice(b"OnInit\0");
    func_payload.extend_from_slice(&6u32.to_le_bytes());
    func_payload.extend_from_slice(&0u32.to_le_bytes());
    func_payload.extend_from_slice(b"OnTick\0");
    func_payload.extend_from_slice(&10u32.to_le_bytes());
    func_payload.push(0);

    scrp::ScrpAsset {
        version: 0x0400,
        script_type: 1,
        sub: 0,
        bytecode: bytecode.to_vec(),
        sections: vec![
            scrp::ScrpSection {
                tag: *b"NVAR",
                symbol_count: 1,
                payload: nvar_payload,
            },
            scrp::ScrpSection {
                tag: *b"FUNC",
                symbol_count: 2,
                payload: func_payload,
            },
        ],
        total_symbols: 3,
        consumed_end: 0,
    }
    .to_bytes()
    .unwrap()
}

fn make_nsq0() -> Vec<u8> {
    let mut ev0 = [0xCCu8; 16];
    ev0[0..4].copy_from_slice(&100u32.to_le_bytes());
    ev0[4..8].copy_from_slice(&0x0000_0200u32.to_le_bytes());
    ev0[8..10].copy_from_slice(&10u16.to_le_bytes());
    ev0[10] = 9;
    ev0[11] = 2;
    ev0[12] = 60;

    let mut ev1 = [0xCCu8; 16];
    ev1[0..4].copy_from_slice(&0x0000_0200u32.to_le_bytes());
    ev1[4..8].copy_from_slice(&0u32.to_le_bytes());
    ev1[8..10].copy_from_slice(&20u16.to_le_bytes());
    ev1[10] = 8;
    ev1[11] = 2;
    ev1[12] = 60;

    let mut end = [0xCCu8; 16];
    end[0..4].copy_from_slice(&0u32.to_le_bytes());
    end[4..8].copy_from_slice(&0u32.to_le_bytes());
    end[8..10].copy_from_slice(&20u16.to_le_bytes());
    end[10] = 0x2F;
    end[11] = 0;
    end[12] = 0;

    nsq0::Nsq0Asset {
        start_tick: 0,
        header_param1: 2,
        header_param2: 60,
        records: vec![
            nsq0::NsqRecord { raw: ev0 },
            nsq0::NsqRecord { raw: ev1 },
            nsq0::NsqRecord { raw: end },
        ],
        consumed_end: 0,
    }
    .to_bytes()
    .unwrap()
}

fn make_lv_dir() -> Vec<u8> {
    lv_dir::LvDirAsset {
        groups: vec![
            lv_dir::LvDirGroup {
                names: vec![b"LV1_01_00".to_vec(), b"LV1_02_00".to_vec()],
                pointers: vec![0x0812_BC54, 0x0812_BC60],
            },
            lv_dir::LvDirGroup {
                names: vec![b"LV2_01_00".to_vec(), b"LV2_02_00".to_vec()],
                pointers: vec![0x0812_BC54, 0x0812_BC6C],
            },
        ],
        total_names: 4,
        consumed_end: 0,
    }
    .to_bytes()
    .unwrap()
}

fn make_webfoot_table(count: u8) -> Vec<u8> {
    let mut entries = Vec::new();
    for i in 0..count {
        entries.push(webfoot::AreaEntry {
            area_group: 1,
            area_id: i,
            flags_a: 2,
            flags_b: 1,
            words: [
                0x0810_0000 + u32::from(i) * 0x100,
                0x0810_1000 + u32::from(i) * 0x100,
                0x0810_2000 + u32::from(i) * 0x100,
                0,
                1,
                0,
                0,
                0,
                0,
                0,
            ],
        });
    }
    webfoot::WebfootAreaTable {
        entries,
        consumed_end: 0,
    }
    .to_bytes()
    .unwrap()
}

fn make_siro_at4p(raw_uncompressed: &[u8]) -> Vec<u8> {
    let at4p = encode_at4p(raw_uncompressed).expect("encode_at4p");
    let mut out = Vec::new();
    out.extend_from_slice(chunsoft_siro::MAGIC_SIRO);
    out.extend_from_slice(&0x0800_2010u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&at4p);
    out
}

fn make_pksdir0(base_addr: u32, payload0: &[u8], payload1: &[u8]) -> Vec<u8> {
    let align4 = |x: usize| (x + 3) & !3;
    let names_off = 0x28usize;
    let name1_off = names_off;
    let name0_off = names_off + 8;
    let data0_off = names_off + 16;
    let data1_off = align4(data0_off + payload0.len());
    let end_off = align4(data1_off + payload1.len());

    let mut buf = vec![0u8; end_off];
    buf[0..8].copy_from_slice(chunsoft_siro::MAGIC_PKSDIR0);
    buf[8..12].copy_from_slice(&2u32.to_le_bytes());
    buf[12..16].copy_from_slice(&(base_addr + 0x18).to_le_bytes());
    buf[16..24].copy_from_slice(chunsoft_siro::MAGIC_PKSDIR0);
    buf[24..28].copy_from_slice(&(base_addr + name0_off as u32).to_le_bytes());
    buf[28..32].copy_from_slice(&(base_addr + data0_off as u32).to_le_bytes());
    buf[32..36].copy_from_slice(&(base_addr + name1_off as u32).to_le_bytes());
    buf[36..40].copy_from_slice(&(base_addr + data1_off as u32).to_le_bytes());
    buf[name1_off..name1_off + 4].copy_from_slice(b"beta");
    buf[name0_off..name0_off + 5].copy_from_slice(b"alpha");
    buf[data0_off..data0_off + payload0.len()].copy_from_slice(payload0);
    buf[data1_off..data1_off + payload1.len()].copy_from_slice(payload1);
    buf
}

fn make_griptonite_bank(raw_entries: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for (idx, raw) in raw_entries.iter().enumerate() {
        let enc = encode_griptonite_m3(raw).expect("encode_griptonite_m3");
        let flags = if idx % 2 == 0 { 0xE0u32 } else { 0x60u32 };
        let hdr = flags | ((raw.len() as u32) << 8);
        out.extend_from_slice(&hdr.to_le_bytes());
        out.extend_from_slice(&enc);
    }
    out
}

fn make_konami_vfs(name_stride: usize, items: &[(&str, &[u8])]) -> Vec<u8> {
    let mut entries = Vec::with_capacity(items.len());
    let mut data_region = Vec::new();
    for &(name, bytes) in items {
        let off = data_region.len() as u32;
        data_region.extend_from_slice(bytes);
        entries.push(konami_kce_vfs::KonamiVfsEntry {
            name: name.to_string(),
            offset: off,
            size: bytes.len() as u32,
        });
    }
    let header_and_tables = 0x14 + items.len() * (name_stride + 8);
    let arch = konami_kce_vfs::KonamiVfsArchive {
        name_stride,
        entries,
        consumed_end: header_and_tables + data_region.len(),
        data_region,
    };
    arch.to_bytes().expect("konami_vfs to_bytes")
}

// =============================================================================
// LEVEL 1: Container / Format Extract -> Rebuild -> Byte-Identical + Mutated
// =============================================================================

#[test]
fn level1_wave1_extract_rebuild_byte_identical_and_mutated() {
    // 1. studio.plt-engine (PLT0)
    let plt_bytes = make_plt0(0x0421);
    assert!(validate_studio_format_slice(FORMAT_ID_PLT_ENGINE, &plt_bytes).is_ok());
    let mut parsed_plt = plt_engine::parse(&plt_bytes).expect("parse plt0");
    assert_eq!(parsed_plt.to_bytes().unwrap(), plt_bytes);
    if let plt_engine::PltEngineAsset::Plt(ref mut p) = parsed_plt {
        p.colors_bgr555[0] = 0x7FFF;
        p.colors_bgr555[1] = 0x001F;
    }
    let mutated_plt = parsed_plt.to_bytes().unwrap();
    assert_ne!(mutated_plt, plt_bytes);
    let reparsed_plt = plt_engine::parse(&mutated_plt).expect("reparse mutated plt0");
    assert_eq!(reparsed_plt.to_bytes().unwrap(), mutated_plt);

    // 2. studio.is-asc03
    let asc_bytes = make_clrf_is_asc03(&[0x01, 0x01]);
    assert!(validate_studio_format_slice(FORMAT_ID_IS_ASC03, &asc_bytes).is_ok());
    let mut parsed_asc = is_asc03::parse(&asc_bytes).expect("parse is_asc03");
    assert_eq!(parsed_asc.to_bytes().unwrap(), asc_bytes);
    parsed_asc.chunks[2].payload = b"MUTATED_COMMENT_DATA".to_vec();
    let mutated_asc = parsed_asc.to_bytes().unwrap();
    assert_ne!(mutated_asc, asc_bytes);
    let reparsed_asc = is_asc03::parse(&mutated_asc).expect("reparse mutated is_asc03");
    assert_eq!(reparsed_asc.to_bytes().unwrap(), mutated_asc);

    // 3. studio.piff-rbhf
    let piff_bytes = make_piff_rbhf(&[0x42u8; 12]);
    assert!(validate_studio_format_slice(FORMAT_ID_PIFF_RBHF, &piff_bytes).is_ok());
    let mut parsed_piff = piff_rbhf::parse(&piff_bytes).expect("parse piff");
    assert_eq!(parsed_piff.to_bytes().unwrap(), piff_bytes);
    parsed_piff.chunks[1].payload = vec![0x99u8; 12];
    let mutated_piff = parsed_piff.to_bytes().unwrap();
    assert_ne!(mutated_piff, piff_bytes);
    let reparsed_piff = piff_rbhf::parse(&mutated_piff).expect("reparse mutated piff");
    assert_eq!(reparsed_piff.to_bytes().unwrap(), mutated_piff);

    // 4. studio.riff-scr
    let riff_bytes = make_riff_scr(&[0x23u8; 16]);
    assert!(validate_studio_format_slice(FORMAT_ID_RIFF_SCR, &riff_bytes).is_ok());
    let mut parsed_riff = riff_scr::parse(&riff_bytes).expect("parse riff_scr");
    assert_eq!(parsed_riff.to_bytes().unwrap(), riff_bytes);
    parsed_riff.chunk_payloads[0][4..].fill(0x5A);
    let mutated_riff = parsed_riff.to_bytes().unwrap();
    assert_ne!(mutated_riff, riff_bytes);
    let reparsed_riff = riff_scr::parse(&mutated_riff).expect("reparse mutated riff_scr");
    assert_eq!(reparsed_riff.to_bytes().unwrap(), mutated_riff);
}

#[test]
fn level1_wave2_extract_rebuild_byte_identical_and_mutated() {
    // 1. studio.anim-fram
    let anim_bytes = make_anim_fram(64, 64);
    assert!(validate_studio_format_slice(FORMAT_ID_ANIM_FRAM, &anim_bytes).is_ok());
    let parsed_anim = anim_fram::parse(&anim_bytes).expect("parse anim_fram");
    assert_eq!(parsed_anim.to_bytes().unwrap(), anim_bytes);

    // 2. studio.mbm-mcm
    let mbm_bytes = make_mbm_mcm(64, 64, 0x2A);
    assert!(validate_studio_format_slice(FORMAT_ID_MBM_MCM, &mbm_bytes).is_ok());
    let mut parsed_mbm = mbm_mcm::parse(&mbm_bytes).expect("parse mbm_mcm");
    assert_eq!(parsed_mbm.to_bytes().unwrap(), mbm_bytes);
    parsed_mbm.payload.fill(0x77);
    let mutated_mbm = parsed_mbm.to_bytes().unwrap();
    assert_ne!(mutated_mbm, mbm_bytes);
    let reparsed_mbm = mbm_mcm::parse(&mutated_mbm).expect("reparse mutated mbm_mcm");
    assert_eq!(reparsed_mbm.payload, vec![0x77; 64]);
    assert_eq!(reparsed_mbm.to_bytes().unwrap(), mutated_mbm);

    // 3. studio.map0
    let map0_bytes = make_map0(12, 12, 0x12);
    assert!(validate_studio_format_slice(FORMAT_ID_MAP0, &map0_bytes).is_ok());
    let mut parsed_map0 = map0::parse(&map0_bytes).expect("parse map0");
    assert_eq!(parsed_map0.to_bytes().unwrap(), map0_bytes);
    parsed_map0.packed_4bpp.fill(0x34);
    let mutated_map0 = parsed_map0.to_bytes().unwrap();
    assert_ne!(mutated_map0, map0_bytes);
    let reparsed_map0 = map0::parse(&mutated_map0).expect("reparse mutated map0");
    assert_eq!(reparsed_map0.to_bytes().unwrap(), mutated_map0);

    // 4. studio.mto0
    let mto0_bytes = make_mto0();
    assert!(validate_studio_format_slice(FORMAT_ID_MTO0, &mto0_bytes).is_ok());
    let parsed_mto0 = mto0::parse(&mto0_bytes).expect("parse mto0");
    assert_eq!(parsed_mto0.to_bytes().unwrap(), mto0_bytes);

    // 5. studio.brow
    let brow_bytes = make_brow_dir();
    assert!(validate_studio_format_slice(FORMAT_ID_BROW, &brow_bytes).is_ok());
    let parsed_brow = brow::parse(&brow_bytes).expect("parse brow");
    assert_eq!(parsed_brow.to_bytes().unwrap(), brow_bytes);

    // 6. studio.pac3
    let pac3_bytes = make_pac3();
    assert!(validate_studio_format_slice(FORMAT_ID_PAC3, &pac3_bytes).is_ok());
    let parsed_pac3 = pac3::parse(&pac3_bytes).expect("parse pac3");
    assert_eq!(parsed_pac3.to_bytes().unwrap(), pac3_bytes);
}

#[test]
fn level1_wave3_extract_rebuild_byte_identical_and_mutated() {
    // 1. studio.nitro-gba (RGCN)
    let rgcn_bytes = make_nitro_rgcn(&[0x33; 64]);
    assert!(validate_studio_format_slice(FORMAT_ID_NITRO_GBA, &rgcn_bytes).is_ok());
    let mut parsed_rgcn = nitro_gba::parse(&rgcn_bytes).expect("parse nitro_gba");
    assert_eq!(parsed_rgcn.to_bytes().unwrap(), rgcn_bytes);
    if let nitro_gba::NitroGbaAsset::Rgcn(ref mut g) = parsed_rgcn {
        g.blocks[0].payload[24..].fill(0x99);
    }
    let mutated_rgcn = parsed_rgcn.to_bytes().unwrap();
    assert_ne!(mutated_rgcn, rgcn_bytes);
    let reparsed_rgcn = nitro_gba::parse(&mutated_rgcn).expect("reparse mutated nitro_gba");
    assert_eq!(reparsed_rgcn.to_bytes().unwrap(), mutated_rgcn);

    // 2. studio.jcg-engine
    let jsc_bytes = make_jcg_jsc0();
    assert!(validate_studio_format_slice(FORMAT_ID_JCG_ENGINE, &jsc_bytes).is_ok());
    let parsed_jsc = jcg_engine::parse(&jsc_bytes).expect("parse jcg_engine");
    assert_eq!(parsed_jsc.to_bytes().unwrap(), jsc_bytes);

    // 3. studio.marker-bundles
    let agbj_bytes = make_agbj_bundle();
    assert!(validate_studio_format_slice(FORMAT_ID_MARKER_BUNDLES, &agbj_bytes).is_ok());
    let parsed_agbj = marker_bundles::parse(&agbj_bytes).expect("parse marker_bundles");
    assert_eq!(parsed_agbj.to_bytes().unwrap(), agbj_bytes);

    // 4. studio.anp-engine
    let pla_bytes = make_anp_pla();
    assert!(validate_studio_format_slice(FORMAT_ID_ANP_ENGINE, &pla_bytes).is_ok());
    let parsed_pla = anp_engine::parse(&pla_bytes).expect("parse anp_engine");
    assert_eq!(parsed_pla.to_bytes().unwrap(), pla_bytes);

    // 5. studio.scrp
    let scrp_bytes = make_scrp(&[0x29; 16]);
    assert!(validate_studio_format_slice(FORMAT_ID_SCRP, &scrp_bytes).is_ok());
    let mut parsed_scrp = scrp::parse(&scrp_bytes).expect("parse scrp");
    assert_eq!(parsed_scrp.to_bytes().unwrap(), scrp_bytes);
    parsed_scrp.bytecode = vec![0xFF; 24];
    let mutated_scrp = parsed_scrp.to_bytes().unwrap();
    assert_ne!(mutated_scrp, scrp_bytes);
    let reparsed_scrp = scrp::parse(&mutated_scrp).expect("reparse mutated scrp");
    assert_eq!(reparsed_scrp.to_bytes().unwrap(), mutated_scrp);

    // 6. studio.nsq0
    let nsq_bytes = make_nsq0();
    assert!(validate_studio_format_slice(FORMAT_ID_NSQ0, &nsq_bytes).is_ok());
    let parsed_nsq = nsq0::parse(&nsq_bytes).expect("parse nsq0");
    assert_eq!(parsed_nsq.to_bytes().unwrap(), nsq_bytes);

    // 7. studio.lv-dir
    let lv_bytes = make_lv_dir();
    assert!(validate_studio_format_slice(FORMAT_ID_LV_DIR, &lv_bytes).is_ok());
    let parsed_lv = lv_dir::parse(&lv_bytes).expect("parse lv_dir");
    assert_eq!(parsed_lv.to_bytes().unwrap(), lv_bytes);

    // 8. studio.webfoot
    let wf_bytes = make_webfoot_table(8);
    assert!(validate_studio_format_slice(FORMAT_ID_WEBFOOT, &wf_bytes).is_ok());
    let parsed_wf = webfoot::parse(&wf_bytes).expect("parse webfoot");
    assert_eq!(parsed_wf.to_bytes().unwrap(), wf_bytes);
}

#[test]
fn level1_wave4_and_codecs_extract_rebuild_byte_identical_and_mutated() {
    // 1. studio.chunsoft-siro-at4p (pksdir0 + SIRO/AT4P + standalone AT4P)
    let raw_a = [0x11u8, 0x22, 0x33, 0x44].repeat(16);
    let raw_b = [0xAAu8; 64];
    let at4p_a = encode_at4p(&raw_a).expect("encode_at4p a");
    let at4p_b = encode_at4p(&raw_b).expect("encode_at4p b");
    assert_eq!(decode_at4p(&at4p_a, AT4P_MAX_OUTPUT).unwrap().bytes, raw_a);
    assert!(validate_studio_format_slice(FORMAT_ID_CHUNSOFT_SIRO, &at4p_a).is_ok());

    let pks = make_pksdir0(0x0800_1000, &at4p_a, &at4p_b);
    assert!(validate_studio_format_slice(FORMAT_ID_CHUNSOFT_SIRO, &pks).is_ok());
    let parsed_pks = chunsoft_siro::parse(&pks).expect("parse pksdir0");
    assert_eq!(parsed_pks.to_bytes().unwrap(), pks);

    let siro = make_siro_at4p(&raw_a);
    assert!(validate_studio_format_slice(FORMAT_ID_CHUNSOFT_SIRO, &siro).is_ok());
    let mut parsed_siro = chunsoft_siro::parse(&siro).expect("parse siro");
    assert_eq!(parsed_siro.to_bytes().unwrap(), siro);
    let mutated_raw = [0x55u8, 0x66, 0x77, 0x88].repeat(24);
    let mutated_at4p = encode_at4p(&mutated_raw).expect("encode mutated at4p");
    if let chunsoft_siro::ChunsoftSiroAsset::SiroAt4p(ref mut s) = parsed_siro {
        s.at4p_raw = mutated_at4p;
        s.consumed_end = 0x10 + s.at4p_raw.len();
    }
    let mutated_siro = parsed_siro.to_bytes().unwrap();
    let reparsed_siro = chunsoft_siro::parse(&mutated_siro).expect("reparse mutated siro");
    assert_eq!(reparsed_siro.to_bytes().unwrap(), mutated_siro);
    if let chunsoft_siro::ChunsoftSiroAsset::SiroAt4p(s) = reparsed_siro {
        assert_eq!(
            decode_at4p(&s.at4p_raw, AT4P_MAX_OUTPUT).unwrap().bytes,
            mutated_raw
        );
    }

    // 2. studio.griptonite-gfx (Mode-3 bank)
    let m3_raw0 = [0x11u8, 0x22, 0x33, 0x44].repeat(32);
    let m3_raw1 = [0x00u8; 128];
    let bank_bytes = make_griptonite_bank(&[&m3_raw0, &m3_raw1]);
    assert!(validate_studio_format_slice(FORMAT_ID_GRIPTONITE_GFX, &bank_bytes).is_ok());
    let mut bank = griptonite_gfx::parse(&bank_bytes).expect("parse griptonite bank");
    assert_eq!(bank.to_bytes().unwrap(), bank_bytes);
    assert_eq!(bank.entries[0].decode().unwrap(), m3_raw0);
    assert_eq!(bank.entries[1].decode().unwrap(), m3_raw1);
    let m3_mut_raw = [0x9Au8, 0xBC, 0xDE, 0xF0].repeat(40);
    bank.entries[0].encoded = encode_griptonite_m3(&m3_mut_raw).unwrap();
    bank.entries[0].unpacked_size = m3_mut_raw.len() as u32;
    let mutated_bank = bank.to_bytes().unwrap();
    let reparsed_bank = griptonite_gfx::parse(&mutated_bank).expect("reparse mutated bank");
    assert_eq!(reparsed_bank.entries[0].decode().unwrap(), m3_mut_raw);
    assert_eq!(
        decode_griptonite_m3(&reparsed_bank.entries[0].encoded, m3_mut_raw.len())
            .unwrap()
            .bytes,
        m3_mut_raw
    );

    // 3. studio.sting-lz16
    let mut sting_raw = vec![0x42u8; 160];
    for (j, b) in sting_raw.iter_mut().enumerate().take(16) {
        *b = (j as u8).wrapping_mul(7);
    }
    let sting_asset = sting_lz16::StingLz16Asset::from_uncompressed(&sting_raw).unwrap();
    let sting_bytes = sting_asset.to_bytes().unwrap();
    assert!(validate_studio_format_slice(FORMAT_ID_STING_LZ16, &sting_bytes).is_ok());
    assert_eq!(sting_asset.decode().unwrap(), sting_raw);
    let mut sting_mut_raw = vec![0x7Fu8; 256];
    for (j, b) in sting_mut_raw.iter_mut().enumerate().take(24) {
        *b = (j as u8).wrapping_mul(11);
    }
    let sting_mut_bytes = encode_sting_lz16(&sting_mut_raw).unwrap();
    assert_eq!(
        decode_sting_lz16(&sting_mut_bytes, STING_LZ16_MAX_OUTPUT)
            .unwrap()
            .bytes,
        sting_mut_raw
    );
    assert!(validate_studio_format_slice(FORMAT_ID_STING_LZ16, &sting_mut_bytes).is_ok());

    // 4. studio.konami-kce-cardbank (VFS)
    let vfs_bytes = make_konami_vfs(
        32,
        &[
            ("deck/starter.ydc", b"STARTER_DECK_001"),
            ("deck/boss.ydc", b"BOSS_DECK_PAYLOAD_000002"),
        ],
    );
    assert!(validate_studio_format_slice(FORMAT_ID_KONAMI_KCE_CARDBANK, &vfs_bytes).is_ok());
    let parsed_vfs = konami_kce_vfs::parse(&vfs_bytes).expect("parse konami vfs");
    assert_eq!(parsed_vfs.to_bytes().unwrap(), vfs_bytes);
    assert_eq!(parsed_vfs.entry_bytes(0).unwrap(), b"STARTER_DECK_001");
    assert_eq!(parsed_vfs.entry_bytes(1).unwrap(), b"BOSS_DECK_PAYLOAD_000002");
    let mutated_vfs_bytes = make_konami_vfs(
        32,
        &[
            ("deck/starter.ydc", b"MUTATED_STARTER_DECK_EXPANDED_001"),
            ("deck/boss.ydc", b"BOSS_DECK_PAYLOAD_000002"),
        ],
    );
    let reparsed_vfs = konami_kce_vfs::parse(&mutated_vfs_bytes).expect("reparse mutated vfs");
    assert_eq!(
        reparsed_vfs.entry_bytes(0).unwrap(),
        b"MUTATED_STARTER_DECK_EXPANDED_001"
    );

    // 5. Wave-4 companion compression codecs: RLE! and SGGA
    let rle_in = [0x33u8; 96];
    let rle_enc = encode_rle_excl_byte(&rle_in).expect("encode_rle_excl_byte");
    assert_eq!(
        decode_rle_excl(&rle_enc, RLE_EXCL_MAX_OUTPUT).unwrap().bytes,
        rle_in
    );
    let sgga_in = [0x12u8, 0x34, 0x56, 0x78].repeat(16);
    let sgga_enc = encode_sgga_raw(&sgga_in).expect("encode_sgga_raw");
    assert_eq!(
        decode_sgga(&sgga_enc, SGGA_MAX_OUTPUT).unwrap().bytes,
        sgga_in
    );
}

#[test]
fn level1_archives_extract_rebuild_byte_identical_and_mutated() {
    let entries: &[(&str, &[u8])] = &[
        ("FILE_A", b"alpha_payload_0001"),
        ("FILE_B", b"beta_payload_00000002"),
        ("FILE_C", b"gamma_03"),
    ];

    for fmt in [
        ArchiveFormat::Pack,
        ArchiveFormat::WayForward,
        ArchiveFormat::Sfcd,
    ] {
        let packed = pack_archive(fmt, entries).expect("pack_archive");
        let parsed = parse_archive(&packed).expect("parse_archive");
        assert_eq!(parsed.format, fmt);
        assert_eq!(parsed.entries.len(), 3);

        let extracted = extract_archive_entries(&packed, &parsed).expect("extract_archive_entries");
        let repack_inputs: Vec<(&str, &[u8])> = extracted
            .iter()
            .map(|(e, data)| (e.name.as_str(), *data))
            .collect();
        let rebuilt = pack_archive(fmt, &repack_inputs).expect("repack byte-identical");
        assert_eq!(rebuilt, packed, "Level 1 byte-identical mismatch for {fmt:?}");

        // Mutated-entry rebuild (expanded entry 1)
        let mut mutated_owned: Vec<(String, Vec<u8>)> = extracted
            .into_iter()
            .map(|(e, data)| (e.name, data.to_vec()))
            .collect();
        mutated_owned[1].1 = b"MUTATED_AND_EXPANDED_BETA_PAYLOAD_9999999999".to_vec();
        let mut_inputs: Vec<(&str, &[u8])> = mutated_owned
            .iter()
            .map(|(n, d)| (n.as_str(), d.as_slice()))
            .collect();
        let mutated_packed = pack_archive(fmt, &mut_inputs).expect("repack mutated");
        let reparsed = parse_archive(&mutated_packed).expect("reparse mutated");
        let re_extracted = extract_archive_entries(&mutated_packed, &reparsed).unwrap();
        assert_eq!(
            re_extracted[1].1,
            b"MUTATED_AND_EXPANDED_BETA_PAYLOAD_9999999999"
        );
    }
}

// =============================================================================
// LEVEL 2: Whole-ROM Surgical Repack, Relocation, Pointer Update & Verify
// =============================================================================

struct SyntheticMultiWaveRom {
    rom: Vec<u8>,
    placements: Vec<(usize, &'static str, usize)>, // (offset, format_id, size)
    ptr_table_offset: usize,
    pack_offset: usize,
    pack_size: usize,
    sting_ptr_table_offset: usize,
    sting_offsets: Vec<(usize, usize)>,
}

fn build_synthetic_multiwave_rom() -> SyntheticMultiWaveRom {
    // 128 KiB synthetic GBA ROM: 0x00000..0x0C000 used, 0x0C000..0x20000 erased 0xFF free space
    let mut rom = vec![0xEEu8; 0x20000];
    rom[0..HEADER_SIZE].copy_from_slice(&make_valid_agb_header(b"REPACK L2   ", b"BR2E"));
    rom[0x0C000..0x20000].fill(0xFF);

    let fixtures: Vec<(usize, &'static str, Vec<u8>)> = vec![
        // Wave 1
        (0x1000, FORMAT_ID_PLT_ENGINE, make_plt0(0x0421)),
        (0x1400, FORMAT_ID_IS_ASC03, make_clrf_is_asc03(&[0x01, 0x01])),
        (0x1800, FORMAT_ID_PIFF_RBHF, make_piff_rbhf(&[0x42u8; 12])),
        (0x1C00, FORMAT_ID_RIFF_SCR, make_riff_scr(&[0x23u8; 16])),
        // Wave 2
        (0x2000, FORMAT_ID_ANIM_FRAM, make_anim_fram(64, 64)),
        (0x2400, FORMAT_ID_MBM_MCM, make_mbm_mcm(64, 64, 0x33)),
        (0x2800, FORMAT_ID_MAP0, make_map0(12, 12, 0x44)),
        (0x2C00, FORMAT_ID_MTO0, make_mto0()),
        (0x3000, FORMAT_ID_BROW, make_brow_dir()),
        (0x3400, FORMAT_ID_PAC3, make_pac3()),
        // Wave 3
        (0x3800, FORMAT_ID_NITRO_GBA, make_nitro_rgcn(&[0x55; 64])),
        (0x3C00, FORMAT_ID_JCG_ENGINE, make_jcg_jsc0()),
        (0x4000, FORMAT_ID_MARKER_BUNDLES, make_agbj_bundle()),
        (0x4400, FORMAT_ID_ANP_ENGINE, make_anp_pla()),
        (0x4800, FORMAT_ID_SCRP, make_scrp(&[0x29; 16])),
        (0x4C00, FORMAT_ID_NSQ0, make_nsq0()),
        (0x5000, FORMAT_ID_LV_DIR, make_lv_dir()),
        (0x5400, FORMAT_ID_WEBFOOT, make_webfoot_table(8)),
        // Wave 4
        (
            0x5800,
            FORMAT_ID_CHUNSOFT_SIRO,
            make_siro_at4p(&[0x11, 0x22, 0x33, 0x44].repeat(16)),
        ),
        (
            0x5C00,
            FORMAT_ID_GRIPTONITE_GFX,
            make_griptonite_bank(&[&[0x12, 0x34, 0x56, 0x78].repeat(32)]),
        ),
        (
            0x6000,
            FORMAT_ID_KONAMI_KCE_CARDBANK,
            make_konami_vfs(
                32,
                &[
                    ("card/a.bin", b"CARD_A_PAYLOAD_0"),
                    ("card/b.bin", b"CARD_B_PAYLOAD_1"),
                ],
            ),
        ),
    ];

    let mut placements = Vec::new();
    let ptr_table_offset = 0x0400usize;
    for (idx, (off, fmt_id, bytes)) in fixtures.into_iter().enumerate() {
        rom[off..off + bytes.len()].copy_from_slice(&bytes);
        let bus = rom_offset_to_bus(off).unwrap();
        let p_off = ptr_table_offset + idx * 4;
        rom[p_off..p_off + 4].copy_from_slice(&bus.to_le_bytes());
        placements.push((off, fmt_id, bytes.len()));
    }

    // Add a PACK archive at 0x6800 with a ROM pointer at 0x0500
    let pack_offset = 0x6800usize;
    let pack_bytes = pack_archive(
        ArchiveFormat::Pack,
        &[("A", b"pack_entry_a"), ("B", b"pack_entry_b")],
    )
    .unwrap();
    rom[pack_offset..pack_offset + pack_bytes.len()].copy_from_slice(&pack_bytes);
    rom[0x0500..0x0504].copy_from_slice(&rom_offset_to_bus(pack_offset).unwrap().to_le_bytes());

    // Add a 4-entry Sting LZ16 pointer table at 0x0600 -> streams at 0x7000+
    let sting_ptr_table_offset = 0x0600usize;
    let mut sting_cur = 0x7000usize;
    let mut sting_offsets = Vec::new();
    for i in 0..4u8 {
        let mut raw = vec![i.wrapping_add(0x10); 128];
        for (j, b) in raw.iter_mut().enumerate().take(16) {
            *b = i.wrapping_add(j as u8);
        }
        let enc = encode_sting_lz16(&raw).unwrap();
        rom[sting_cur..sting_cur + enc.len()].copy_from_slice(&enc);
        let p_off = sting_ptr_table_offset + (i as usize) * 4;
        rom[p_off..p_off + 4]
            .copy_from_slice(&rom_offset_to_bus(sting_cur).unwrap().to_le_bytes());
        sting_offsets.push((sting_cur, enc.len()));
        sting_cur += enc.len();
    }

    SyntheticMultiWaveRom {
        rom,
        placements,
        ptr_table_offset,
        pack_offset,
        pack_size: pack_bytes.len(),
        sting_ptr_table_offset,
        sting_offsets,
    }
}

#[test]
fn level2_whole_rom_byte_identical_rebuild_all_waves() {
    let fixture = build_synthetic_multiwave_rom();
    let orig_sha = sha256_hex(&fixture.rom);
    let mut rebuilt = fixture.rom.clone();

    // Verify AGB header before rebuild
    let hdr_before = AgbHeader::parse(&rebuilt).expect("valid AGB header");
    assert_eq!(hdr_before.game_code, "BR2E");

    // Scan every studio format across Wave 1/2/3/4 and rewrite each back in-place
    let scanned = scan_all_studio_formats(&fixture.rom);
    assert!(
        scanned.len() >= fixture.placements.len() + fixture.sting_offsets.len(),
        "expected all 22 studio families to be discovered"
    );

    for ext in &scanned {
        let slice = &fixture.rom[ext.offset..ext.offset + ext.size];
        assert!(
            validate_studio_format_slice(ext.format_id, slice).is_ok(),
            "L1 validation failed for {} at 0x{:X}",
            ext.format_id,
            ext.offset
        );
        // Re-write exact slice via Level 2 surgical extent writer
        let rep = replace_extent_in_rom(
            &mut rebuilt,
            ext.offset,
            ext.size,
            slice,
            ExtentReplaceOptions::default(),
        )
        .expect("in-place surgical write");
        assert!(!rep.relocated);
        assert_eq!(rep.slack_bytes, 0);
    }

    // Whole-ROM byte-identical SHA-256 check
    assert_eq!(sha256_hex(&rebuilt), orig_sha);
    assert_eq!(rebuilt, fixture.rom);

    // Header & AssetMap integrity verification
    assert!(AgbHeader::parse(&rebuilt).is_ok());
    let map = generate_asset_map(&rebuilt, &GenerateOptions { with_code_refs: true }, None);
    let vr = verify_asset_map(&rebuilt, &map);
    assert!(vr.valid, "asset_map verify failed: {:?}", vr.errors);
}

#[test]
fn level2_whole_rom_mutated_inplace_and_patch_roundtrip() {
    let fixture = build_synthetic_multiwave_rom();
    let mut rom = fixture.rom.clone();

    // Mutate Wave-1 PLT0 in-place (same size)
    let (plt_off, _, plt_size) = fixture.placements[0];
    let new_plt = make_plt0(0x1234);
    assert_eq!(new_plt.len(), plt_size);
    let rep_plt = replace_extent_in_rom(
        &mut rom,
        plt_off,
        plt_size,
        &new_plt,
        ExtentReplaceOptions::default(),
    )
    .unwrap();
    assert!(!rep_plt.relocated);

    // Mutate Wave-2 MBM/MCM in-place (smaller payload -> exercises slack padding)
    let (mbm_off, _, mbm_size) = fixture.placements[5];
    let smaller_mbm = make_mbm_mcm(32, 32, 0x99);
    assert!(smaller_mbm.len() < mbm_size);
    let rep_mbm = replace_extent_in_rom(
        &mut rom,
        mbm_off,
        mbm_size,
        &smaller_mbm,
        ExtentReplaceOptions {
            pad_byte: 0x00,
            allow_relocate: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!rep_mbm.relocated);
    assert_eq!(rep_mbm.slack_bytes, mbm_size - smaller_mbm.len());

    // Mutate Wave-4 Konami VFS in-place (same size)
    let (vfs_off, _, vfs_size) = fixture.placements[20];
    let new_vfs = make_konami_vfs(
        32,
        &[
            ("card/a.bin", b"CARD_A_MUTATED_0"),
            ("card/b.bin", b"CARD_B_MUTATED_1"),
        ],
    );
    assert_eq!(new_vfs.len(), vfs_size);
    let rep_vfs = replace_extent_in_rom(
        &mut rom,
        vfs_off,
        vfs_size,
        &new_vfs,
        ExtentReplaceOptions::default(),
    )
    .unwrap();
    assert!(!rep_vfs.relocated);

    // Verify AGB header + AssetMap on mutated ROM
    assert!(AgbHeader::parse(&rom).is_ok());
    let map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: false }, None);
    let vr = verify_asset_map(&rom, &map);
    assert!(vr.valid, "asset_map verify failed: {:?}", vr.errors);

    // Verify BPS & UPS patch round-trip reproduces exact repacked ROM
    let bps = BpsPatch::create(&fixture.rom, &rom, None);
    let from_bps = apply_patch_unified(&bps, &fixture.rom).expect("apply BPS");
    assert_eq!(from_bps, rom);

    let ups = UpsPatch::create(&fixture.rom, &rom);
    let from_ups = apply_patch_unified(&ups, &fixture.rom).expect("apply UPS");
    assert_eq!(from_ups, rom);
}

#[test]
fn level2_whole_rom_slack_relocation_pointer_update_and_verify() {
    let fixture = build_synthetic_multiwave_rom();
    let mut rom = fixture.rom.clone();

    let reloc_opts = ExtentReplaceOptions {
        pad_byte: 0xFF,
        allow_relocate: true,
        relocate_alignment: 4,
        free_space_start: 0x0C000,
        clear_old_slot_on_relocate: true,
        ..Default::default()
    };

    // Grow & relocate representative formats across Wave-1, Wave-2, Wave-3, Wave-4:
    let expanded_cases: Vec<(usize, &'static str, Vec<u8>)> = vec![
        // Wave 1: IS-ASC03 grown with longer CMNT chunk
        (1, FORMAT_ID_IS_ASC03, make_clrf_is_asc03(&[0x77; 48])),
        // Wave 2: MBM/MCM grown from 64 -> 192 bytes
        (5, FORMAT_ID_MBM_MCM, make_mbm_mcm(192, 192, 0xAB)),
        // Wave 3: RGCN grown from 64 -> 192 bytes
        (10, FORMAT_ID_NITRO_GBA, make_nitro_rgcn(&[0xCD; 192])),
        // Wave 3: SCRP grown from 16 -> 128 bytes bytecode
        (14, FORMAT_ID_SCRP, make_scrp(&[0x9E; 128])),
        // Wave 4: Chunsoft SIRO+AT4P grown
        (
            18,
            FORMAT_ID_CHUNSOFT_SIRO,
            make_siro_at4p(&[0x13, 0x37, 0x42, 0x99].repeat(64)),
        ),
        // Wave 4: Griptonite Mode-3 bank grown (2 entries)
        (
            19,
            FORMAT_ID_GRIPTONITE_GFX,
            make_griptonite_bank(&[
                &[0x12, 0x34, 0x56, 0x78].repeat(48),
                &[0x9A, 0xBC, 0xDE, 0xF0].repeat(48),
            ]),
        ),
        // Wave 4: Konami KCE VFS grown (3 entries)
        (
            20,
            FORMAT_ID_KONAMI_KCE_CARDBANK,
            make_konami_vfs(
                32,
                &[
                    ("card/a.bin", b"EXPANDED_CARD_A_PAYLOAD_00001"),
                    ("card/b.bin", b"EXPANDED_CARD_B_PAYLOAD_00002"),
                    ("card/c.bin", b"NEW_CARD_C_PAYLOAD_0000000003"),
                ],
            ),
        ),
    ];

    let mut relocated_extents = Vec::new();
    for (placement_idx, expected_fmt, new_bytes) in expanded_cases {
        let (orig_off, fmt_id, orig_size) = fixture.placements[placement_idx];
        assert_eq!(fmt_id, expected_fmt);
        assert!(new_bytes.len() > orig_size);

        let rep = replace_extent_in_rom(
            &mut rom,
            orig_off,
            orig_size,
            &new_bytes,
            reloc_opts.clone(),
        )
        .expect("relocate studio format");
        assert!(rep.relocated, "expected relocation for {fmt_id}");
        assert!(rep.written_offset >= 0x0C000, "should land in 0xFF free space");
        assert_eq!(rep.written_offset & 3, 0, "must be 4-byte aligned");
        assert!(
            rep.patched_pointers >= 1,
            "expected pointer table entry to be updated for {fmt_id}"
        );
        let expected_ptr_slot = fixture.ptr_table_offset + placement_idx * 4;
        assert!(
            rep.patched_pointer_offsets.contains(&expected_ptr_slot),
            "pointer slot 0x{expected_ptr_slot:X} not patched for {fmt_id}"
        );

        // Validate relocated format parses cleanly and round-trips byte-identically
        let reloc_slice = &rom[rep.written_offset..rep.written_offset + rep.written_bytes];
        assert!(
            validate_studio_format_slice(fmt_id, reloc_slice).is_ok(),
            "relocated {fmt_id} failed L1 validation"
        );
        relocated_extents.push((fmt_id, rep.written_offset));
    }

    // Also relocate a Wave-4 Sting LZ16 stream (pointer at sting_ptr_table_offset)
    let (sting0_off, sting0_size) = fixture.sting_offsets[0];
    let mut big_sting_raw = vec![0x5Au8; 512];
    for (j, b) in big_sting_raw.iter_mut().enumerate().take(64) {
        *b = (j as u8).wrapping_mul(13);
    }
    let big_sting_enc = encode_sting_lz16(&big_sting_raw).unwrap();
    assert!(big_sting_enc.len() > sting0_size);
    let sting_rep =
        replace_extent_in_rom(&mut rom, sting0_off, sting0_size, &big_sting_enc, reloc_opts.clone())
            .expect("relocate sting lz16");
    assert!(sting_rep.relocated);
    assert!(sting_rep
        .patched_pointer_offsets
        .contains(&fixture.sting_ptr_table_offset));
    assert_eq!(
        sting_lz16::parse(&rom[sting_rep.written_offset..])
            .unwrap()
            .decode()
            .unwrap(),
        big_sting_raw
    );

    // Also relocate the PACK archive via replace_archive_in_rom
    let big_pack = pack_archive(
        ArchiveFormat::Pack,
        &[
            ("A", b"expanded_pack_entry_a_00000000000001"),
            ("B", b"expanded_pack_entry_b_00000000000002"),
            ("C", b"brand_new_pack_entry_c_0000000000003"),
        ],
    )
    .unwrap();
    assert!(big_pack.len() > fixture.pack_size);
    let pack_rep = replace_archive_in_rom(
        &mut rom,
        fixture.pack_offset,
        &big_pack,
        &ArchiveReplaceOptions {
            original_capacity: Some(fixture.pack_size),
            allow_relocate: true,
            ..Default::default()
        },
    )
    .expect("relocate PACK archive");
    assert!(pack_rep.relocated);
    assert!(pack_rep.patched_pointer_offsets.contains(&0x0500));

    // Verify AGB header integrity + AssetMap verification on the relocated ROM
    let hdr = AgbHeader::parse(&rom).expect("AGB header intact after relocation");
    assert_eq!(hdr.game_code, "BR2E");

    let map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: true }, None);
    let vr = verify_asset_map(&rom, &map);
    assert!(vr.valid, "asset_map verify failed after relocation: {:?}", vr.errors);

    // Confirm relocated studio formats are present in the newly generated AssetMap
    for (fmt_id, new_off) in relocated_extents {
        assert!(
            map.entries.iter().any(|e| {
                e.format_id.as_deref() == Some(fmt_id) && e.offset == Some(new_off as u64)
            }),
            "relocated {fmt_id} at 0x{new_off:X} missing from generated AssetMap"
        );
    }

    // Verify BPS & UPS patch round-trip reproduces exact relocated ROM
    let bps = BpsPatch::create(&fixture.rom, &rom, None);
    assert_eq!(apply_patch_unified(&bps, &fixture.rom).unwrap(), rom);
    let ups = UpsPatch::create(&fixture.rom, &rom);
    assert_eq!(apply_patch_unified(&ups, &fixture.rom).unwrap(), rom);
}

#[test]
fn level2_multicart_subrom_repack_relocate_and_verify() {
    let mut rom = vec![0xEEu8; 0x30000];
    // Outer boot menu at 0x00000
    rom[0..HEADER_SIZE].copy_from_slice(&make_valid_agb_header(b"MULTICART   ", b"BMCE"));
    rom[0xF000..0x10000].fill(0xFF);

    // Sub-ROM #0 at 0x10000 with Wave-1 PLT0 + Wave-4 Griptonite bank + free space
    let sub0 = 0x10000usize;
    rom[sub0..sub0 + HEADER_SIZE].copy_from_slice(&make_valid_agb_header(b"SUB GAME 0  ", b"BS0E"));
    let plt = make_plt0(0x0246);
    rom[sub0 + 0x400..sub0 + 0x400 + plt.len()].copy_from_slice(&plt);
    let gript = make_griptonite_bank(&[&[0x11, 0x22, 0x33, 0x44].repeat(32)]);
    rom[sub0 + 0x800..sub0 + 0x800 + gript.len()].copy_from_slice(&gript);
    rom[sub0 + 0xE000..sub0 + 0x10000].fill(0xFF);

    // Sub-ROM #1 at 0x20000 with Wave-4 Konami VFS + PACK archive + free space
    let sub1 = 0x20000usize;
    rom[sub1..sub1 + HEADER_SIZE].copy_from_slice(&make_valid_agb_header(b"SUB GAME 1  ", b"BS1E"));
    let vfs = make_konami_vfs(
        32,
        &[("sub/a.dat", b"SUB1_DATA_A_0001"), ("sub/b.dat", b"SUB1_DATA_B_0002")],
    );
    rom[sub1 + 0x400..sub1 + 0x400 + vfs.len()].copy_from_slice(&vfs);
    rom[sub1 + 0xE000..sub1 + 0x10000].fill(0xFF);

    // Verify multicart sub-ROM detection before rebuild
    let subs_before = scan_multicart_subroms(&rom);
    assert_eq!(subs_before.len(), 2);
    assert_eq!(subs_before[0].offset, sub0);
    assert_eq!(subs_before[1].offset, sub1);

    // Perform surgical in-place rebuild inside Sub-ROM #0 and Sub-ROM #1
    let new_plt = make_plt0(0x5555);
    let rep0 = replace_extent_in_rom(
        &mut rom[sub0..sub0 + 0x10000],
        0x400,
        plt.len(),
        &new_plt,
        ExtentReplaceOptions::default(),
    )
    .expect("sub0 in-place plt0");
    assert!(!rep0.relocated);

    // Perform slack-space relocation inside Sub-ROM #1 (isolated to sub1's 64 KiB bank!)
    let big_vfs = make_konami_vfs(
        32,
        &[
            ("sub/a.dat", b"SUB1_EXPANDED_DATA_A_0000000001"),
            ("sub/b.dat", b"SUB1_EXPANDED_DATA_B_0000000002"),
            ("sub/c.dat", b"SUB1_NEW_ENTRY_C_00000000000003"),
        ],
    );
    // Write a sub-ROM-relative pointer at sub1 + 0x200 pointing to 0x0800_0400
    rom[sub1 + 0x200..sub1 + 0x204].copy_from_slice(&(ROM_BUS_BASE + 0x400).to_le_bytes());
    let rep1 = replace_extent_in_rom(
        &mut rom[sub1..sub1 + 0x10000],
        0x400,
        vfs.len(),
        &big_vfs,
        ExtentReplaceOptions {
            allow_relocate: true,
            ..Default::default()
        },
    )
    .expect("sub1 relocate konami vfs");
    assert!(rep1.relocated);
    assert_eq!(rep1.written_offset, 0xE000);
    assert_eq!(rep1.patched_pointer_offsets, vec![0x200]);

    // Verify all sub-ROM headers remain valid and AssetMap verifies cleanly
    let subs_after = scan_multicart_subroms(&rom);
    assert_eq!(subs_after.len(), 2);
    let map = generate_asset_map(&rom, &GenerateOptions { with_code_refs: false }, None);
    let vr = verify_asset_map(&rom, &map);
    assert!(vr.valid, "multicart asset_map verify failed: {:?}", vr.errors);
    assert!(map.entries.iter().any(|e| {
        e.format_id.as_deref() == Some(FORMAT_ID_MULTICART_SUBROM) && e.offset == Some(sub0 as u64)
    }));
    assert!(map.entries.iter().any(|e| {
        e.format_id.as_deref() == Some(FORMAT_ID_MULTICART_SUBROM) && e.offset == Some(sub1 as u64)
    }));
    assert!(map.entries.iter().any(|e| {
        e.format_id.as_deref() == Some(FORMAT_ID_KONAMI_KCE_CARDBANK)
            && e.offset == Some((sub1 + 0xE000) as u64)
    }));
}
