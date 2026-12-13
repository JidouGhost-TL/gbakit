//! Pure-Rust Game Boy Advance (AGB) Hardware PPU X-Ray layer splitter.
//!
//! Parses GBA 96 KiB VRAM, 1 KiB PRAM (BGR555 palettes), 1 KiB OAM (128 sprites),
//! and optional 1 KiB I/O register dumps (`DISPCNT`, `BG0CNT..BG3CNT`, `BG0HOFS..BG3VOFS`)
//! to emit individual transparent-alpha 240x160 RGBA layer buffers (`bg0`, `bg1`, `bg2`,
//! `bg3`, `obj`) and a hardware-priority `composite` frame across Mode 0/1/2 text/affine
//! and Mode 3/4/5 bitmap modes.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use crate::{
    bgr555_to_rgba8, decode_palette,
    oam::{ObjAttr, ObjColorMode, ObjMode},
    render::{screen_block_entry_index, GBA_MODE5_HEIGHT, GBA_MODE5_WIDTH, GBA_SCREEN_HEIGHT, GBA_SCREEN_WIDTH},
    ScrEntry,
};

/// Canonical GBA VRAM size (96 KiB: 64 KiB BG + 32 KiB OBJ).
pub const GBA_VRAM_SIZE: usize = 96 * 1024;
/// BG VRAM region size (64 KiB, `0x00000..0x10000`).
pub const GBA_BG_VRAM_SIZE: usize = 64 * 1024;
/// OBJ VRAM start offset inside GBA VRAM (`0x10000`).
pub const GBA_OBJ_VRAM_OFFSET: usize = 0x10000;
/// Canonical GBA Palette RAM size (1 KiB: 512 B BG + 512 B OBJ).
pub const GBA_PRAM_SIZE: usize = 1024;
/// Canonical GBA OAM size (1 KiB: 128 x 8-byte sprite entries).
pub const GBA_OAM_SIZE: usize = 1024;
/// Canonical GBA LCD I/O register dump size (1 KiB).
pub const GBA_IO_SIZE: usize = 1024;
/// Minimum I/O register slice length required (`DISPCNT` through `BG3VOFS`, `0x00..0x20`).
pub const GBA_MIN_IO_SIZE: usize = 0x20;

/// GBA PPU display mode (`DISPCNT` bits `0..=2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PpuMode {
    Mode0 = 0,
    Mode1 = 1,
    Mode2 = 2,
    Mode3 = 3,
    Mode4 = 4,
    Mode5 = 5,
}

impl PpuMode {
    /// Parse a PPU mode from the lower 3 bits of `DISPCNT`.
    pub fn from_dispcnt(dispcnt: u16) -> Result<Self> {
        match dispcnt & 0x07 {
            0 => Ok(Self::Mode0),
            1 => Ok(Self::Mode1),
            2 => Ok(Self::Mode2),
            3 => Ok(Self::Mode3),
            4 => Ok(Self::Mode4),
            5 => Ok(Self::Mode5),
            raw => Err(Error::InvalidField {
                what: "ppu_bg_mode",
                value: u64::from(raw),
            }),
        }
    }

    /// Numeric GBA PPU mode (`0..=5`).
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Human-readable mode label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mode0 => "mode0-text",
            Self::Mode1 => "mode1-mixed",
            Self::Mode2 => "mode2-affine",
            Self::Mode3 => "mode3-bitmap16",
            Self::Mode4 => "mode4-bitmap8",
            Self::Mode5 => "mode5-bitmap16-small",
        }
    }

    /// Returns `true` for bitmap modes (3, 4, 5) where OBJ tiles `< 512` are hardware-inaccessible.
    pub const fn is_bitmap(self) -> bool {
        matches!(self, Self::Mode3 | Self::Mode4 | Self::Mode5)
    }
}

/// Decoded RGBA8 layer buffers and metadata produced by [`split_ppu_layers`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PpuSplitLayers {
    pub width: u32,
    pub height: u32,
    pub mode: PpuMode,
    pub forced_blank: bool,
    pub obj_1d_mapping: bool,
    pub bg0_enabled: bool,
    pub bg1_enabled: bool,
    pub bg2_enabled: bool,
    pub bg3_enabled: bool,
    pub obj_enabled: bool,
    pub sprite_count: usize,
    pub composite: Vec<u8>,
    pub bg0: Vec<u8>,
    pub bg1: Vec<u8>,
    pub bg2: Vec<u8>,
    pub bg3: Vec<u8>,
    pub obj: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
struct BgReg {
    priority: u8,
    char_base: usize,
    is_8bpp: bool,
    screen_base: usize,
    screen_size: u8,
    hofs: usize,
    vofs: usize,
}

impl BgReg {
    fn from_regs(cnt: u16, hofs: u16, vofs: u16) -> Self {
        Self {
            priority: (cnt & 0x03) as u8,
            char_base: usize::from((cnt >> 2) & 0x03) * 0x4000,
            is_8bpp: (cnt & 0x0080) != 0,
            screen_base: usize::from((cnt >> 8) & 0x1F) * 0x0800,
            screen_size: ((cnt >> 14) & 0x03) as u8,
            hofs: usize::from(hofs & 0x01FF),
            vofs: usize::from(vofs & 0x01FF),
        }
    }

    const fn text_dims_tiles(self) -> (usize, usize) {
        match self.screen_size {
            0 => (32, 32),
            1 => (64, 32),
            2 => (32, 64),
            _ => (64, 64),
        }
    }
}

fn read_u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn put_rgba(buf: &mut [u8], x: usize, y: usize, rgba: [u8; 4]) {
    let at = (y * GBA_SCREEN_WIDTH + x) * 4;
    buf[at..at + 4].copy_from_slice(&rgba);
}

fn render_text_bg(vram: &[u8], bg_pal: &[[u8; 4]], reg: BgReg) -> Vec<u8> {
    let mut out = vec![0u8; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT * 4];
    let (w_tiles, h_tiles) = reg.text_dims_tiles();
    let map_w_px = w_tiles * 8;
    let map_h_px = h_tiles * 8;

    for sy in 0..GBA_SCREEN_HEIGHT {
        let my = (sy + reg.vofs) % map_h_px;
        let ty = my / 8;
        let py = my % 8;
        for sx in 0..GBA_SCREEN_WIDTH {
            let mx = (sx + reg.hofs) % map_w_px;
            let tx = mx / 8;
            let px = mx % 8;

            let entry_idx = screen_block_entry_index(tx, ty, w_tiles, h_tiles);
            let entry_off = (reg.screen_base + entry_idx * 2) % GBA_BG_VRAM_SIZE;
            let raw = read_u16_le(vram, entry_off);
            let entry = ScrEntry::from_u16(raw);

            let fx = if entry.h_flip { 7 - px } else { px };
            let fy = if entry.v_flip { 7 - py } else { py };

            if reg.is_8bpp {
                let tile_off = reg.char_base + usize::from(entry.tile_index) * 64;
                if tile_off + 64 <= GBA_BG_VRAM_SIZE {
                    let idx = vram[tile_off + fy * 8 + fx];
                    if idx != 0 {
                        put_rgba(&mut out, sx, sy, bg_pal[usize::from(idx)]);
                    }
                }
            } else {
                let tile_off = reg.char_base + usize::from(entry.tile_index) * 32;
                if tile_off + 32 <= GBA_BG_VRAM_SIZE {
                    let b = vram[tile_off + fy * 4 + (fx / 2)];
                    let idx = if fx % 2 == 0 { b & 0x0F } else { b >> 4 };
                    if idx != 0 {
                        let pal_idx = usize::from(entry.palette_bank) * 16 + usize::from(idx);
                        put_rgba(&mut out, sx, sy, bg_pal[pal_idx]);
                    }
                }
            }
        }
    }
    out
}

fn render_mode3_bg2(vram: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT * 4];
    for sy in 0..GBA_SCREEN_HEIGHT {
        for sx in 0..GBA_SCREEN_WIDTH {
            let off = (sy * GBA_SCREEN_WIDTH + sx) * 2;
            let rgba = bgr555_to_rgba8(read_u16_le(vram, off));
            put_rgba(&mut out, sx, sy, rgba);
        }
    }
    out
}

fn render_mode4_bg2(vram: &[u8], bg_pal: &[[u8; 4]], frame_select: bool) -> Vec<u8> {
    let mut out = vec![0u8; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT * 4];
    let base = if frame_select { 0xA000 } else { 0x0000 };
    for sy in 0..GBA_SCREEN_HEIGHT {
        for sx in 0..GBA_SCREEN_WIDTH {
            let idx = vram[base + sy * GBA_SCREEN_WIDTH + sx];
            if idx != 0 {
                put_rgba(&mut out, sx, sy, bg_pal[usize::from(idx)]);
            }
        }
    }
    out
}

fn render_mode5_bg2(vram: &[u8], frame_select: bool) -> Vec<u8> {
    let mut out = vec![0u8; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT * 4];
    let base = if frame_select { 0xA000 } else { 0x0000 };
    for sy in 0..GBA_MODE5_HEIGHT {
        for sx in 0..GBA_MODE5_WIDTH {
            let off = base + (sy * GBA_MODE5_WIDTH + sx) * 2;
            let rgba = bgr555_to_rgba8(read_u16_le(vram, off));
            put_rgba(&mut out, sx, sy, rgba);
        }
    }
    out
}

type ObjPixel = Option<([u8; 4], u8)>;

/// Render all OAM sprites into an RGBA layer and a per-pixel `(rgba, priority)` plane.
fn render_oam_layer(
    vram: &[u8],
    obj_pal: &[[u8; 4]],
    oam: &[u8],
    obj_1d: bool,
    bitmap_mode: bool,
) -> (Vec<u8>, Vec<ObjPixel>, usize) {
    let pixel_count = GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT;
    let mut obj_rgba = vec![0u8; pixel_count * 4];
    let mut obj_plane: Vec<Option<([u8; 4], u8)>> = vec![None; pixel_count];
    let mut sprite_count = 0usize;

    for i in 0..128 {
        let entry: &[u8; 8] = match oam[i * 8..i * 8 + 8].try_into() {
            Ok(e) => e,
            Err(_) => continue,
        };
        let Ok(attr) = ObjAttr::from_oam_entry(entry) else {
            continue;
        };
        if attr.is_disabled() || attr.mode == ObjMode::ObjWindow {
            continue;
        }
        let Some((w_u16, h_u16)) = attr.dimensions() else {
            continue;
        };
        if bitmap_mode && attr.tile_index < 512 {
            continue;
        }

        sprite_count += 1;
        let w = usize::from(w_u16);
        let h = usize::from(h_u16);
        let tiles_w = w / 8;

        let ox = if attr.x >= 256 {
            i32::from(attr.x) - 512
        } else {
            i32::from(attr.x)
        };
        let oy = if attr.y >= 160 {
            i32::from(attr.y) - 256
        } else {
            i32::from(attr.y)
        };

        for py in 0..h {
            let sy = oy + py as i32;
            if !(0..GBA_SCREEN_HEIGHT as i32).contains(&sy) {
                continue;
            }
            let sy_u = sy as usize;
            let fy = if !attr.affine && attr.v_flip {
                h - 1 - py
            } else {
                py
            };
            let sty = fy / 8;
            let iy = fy % 8;

            for px in 0..w {
                let sx = ox + px as i32;
                if !(0..GBA_SCREEN_WIDTH as i32).contains(&sx) {
                    continue;
                }
                let sx_u = sx as usize;
                let flat_idx = sy_u * GBA_SCREEN_WIDTH + sx_u;
                if obj_plane[flat_idx].is_some() {
                    continue;
                }

                let fx = if !attr.affine && attr.h_flip {
                    w - 1 - px
                } else {
                    px
                };
                let stx = fx / 8;
                let ix = fx % 8;

                let color = match attr.color_mode {
                    ObjColorMode::Bpp4 => {
                        let base_tile = usize::from(attr.tile_index);
                        let tile_num = if obj_1d {
                            (base_tile + sty * tiles_w + stx) & 0x3FF
                        } else {
                            (base_tile + sty * 32 + stx) & 0x3FF
                        };
                        let byte_off = GBA_OBJ_VRAM_OFFSET + tile_num * 32 + iy * 4 + (ix / 2);
                        if byte_off >= GBA_VRAM_SIZE {
                            None
                        } else {
                            let b = vram[byte_off];
                            let idx = if ix % 2 == 0 { b & 0x0F } else { b >> 4 };
                            if idx == 0 {
                                None
                            } else {
                                Some(obj_pal[usize::from(attr.palette_bank) * 16 + usize::from(idx)])
                            }
                        }
                    }
                    ObjColorMode::Bpp8 => {
                        let base_tile = usize::from(attr.tile_index) & !1;
                        let tile_num = if obj_1d {
                            (base_tile + (sty * tiles_w + stx) * 2) & 0x3FF
                        } else {
                            (base_tile + sty * 32 + stx * 2) & 0x3FF
                        };
                        let byte_off = GBA_OBJ_VRAM_OFFSET + tile_num * 32 + iy * 8 + ix;
                        if byte_off >= GBA_VRAM_SIZE {
                            None
                        } else {
                            let idx = vram[byte_off];
                            if idx == 0 {
                                None
                            } else {
                                Some(obj_pal[usize::from(idx)])
                            }
                        }
                    }
                };

                if let Some(rgba) = color {
                    obj_plane[flat_idx] = Some((rgba, attr.priority));
                    put_rgba(&mut obj_rgba, sx_u, sy_u, rgba);
                }
            }
        }
    }

    (obj_rgba, obj_plane, sprite_count)
}

/// Split GBA hardware VRAM (96 KiB), PRAM (1 KiB), OAM (1 KiB), and optional I/O
/// registers into individual transparent-alpha 240x160 RGBA layers and a priority-composited
/// framebuffer.
pub fn split_ppu_layers(
    vram: &[u8],
    pram: &[u8],
    oam: &[u8],
    io: Option<&[u8]>,
) -> Result<PpuSplitLayers> {
    if vram.len() < GBA_VRAM_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: GBA_VRAM_SIZE,
            available: vram.len(),
        });
    }
    if pram.len() < GBA_PRAM_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: GBA_PRAM_SIZE,
            available: pram.len(),
        });
    }
    if oam.len() < GBA_OAM_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: GBA_OAM_SIZE,
            available: oam.len(),
        });
    }
    if let Some(io_bytes) = io {
        if io_bytes.len() < GBA_MIN_IO_SIZE {
            return Err(Error::Truncated {
                offset: 0,
                needed: GBA_MIN_IO_SIZE,
                available: io_bytes.len(),
            });
        }
    }

    let bg_pal = decode_palette(&pram[0..512])?;
    let obj_pal = decode_palette(&pram[512..1024])?;

    let (dispcnt, bg_regs) = if let Some(io_bytes) = io {
        let dispcnt = read_u16_le(io_bytes, 0x00);
        let regs = [
            BgReg::from_regs(
                read_u16_le(io_bytes, 0x08),
                read_u16_le(io_bytes, 0x10),
                read_u16_le(io_bytes, 0x12),
            ),
            BgReg::from_regs(
                read_u16_le(io_bytes, 0x0A),
                read_u16_le(io_bytes, 0x14),
                read_u16_le(io_bytes, 0x16),
            ),
            BgReg::from_regs(
                read_u16_le(io_bytes, 0x0C),
                read_u16_le(io_bytes, 0x18),
                read_u16_le(io_bytes, 0x1A),
            ),
            BgReg::from_regs(
                read_u16_le(io_bytes, 0x0E),
                read_u16_le(io_bytes, 0x1C),
                read_u16_le(io_bytes, 0x1E),
            ),
        ];
        (dispcnt, regs)
    } else {
        // Default when --io is omitted: Mode 0, 1D OBJ, BG0..BG3 + OBJ enabled,
        // charblock 0, screenblocks 28..31 (standard high SBBs) or 0..3.
        let dispcnt = 0x1F40u16;
        let regs = [
            BgReg::from_regs(0x0000, 0, 0),
            BgReg::from_regs(0x0101, 0, 0),
            BgReg::from_regs(0x0202, 0, 0),
            BgReg::from_regs(0x0303, 0, 0),
        ];
        (dispcnt, regs)
    };

    let mode = PpuMode::from_dispcnt(dispcnt)?;
    let frame_select = (dispcnt & 0x0010) != 0;
    let obj_1d_mapping = (dispcnt & 0x0040) != 0;
    let forced_blank = (dispcnt & 0x0080) != 0;

    let raw_bg_en = [
        (dispcnt & 0x0100) != 0,
        (dispcnt & 0x0200) != 0,
        (dispcnt & 0x0400) != 0,
        (dispcnt & 0x0800) != 0,
    ];
    let obj_enabled = (dispcnt & 0x1000) != 0;

    let blank_layer = || vec![0u8; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT * 4];

    let (bg_active, bgs): ([bool; 4], [Vec<u8>; 4]) = match mode {
        PpuMode::Mode0 => {
            let active = raw_bg_en;
            let layers = [
                if active[0] {
                    render_text_bg(vram, &bg_pal, bg_regs[0])
                } else {
                    blank_layer()
                },
                if active[1] {
                    render_text_bg(vram, &bg_pal, bg_regs[1])
                } else {
                    blank_layer()
                },
                if active[2] {
                    render_text_bg(vram, &bg_pal, bg_regs[2])
                } else {
                    blank_layer()
                },
                if active[3] {
                    render_text_bg(vram, &bg_pal, bg_regs[3])
                } else {
                    blank_layer()
                },
            ];
            (active, layers)
        }
        PpuMode::Mode1 => {
            let active = [raw_bg_en[0], raw_bg_en[1], false, false];
            let layers = [
                if active[0] {
                    render_text_bg(vram, &bg_pal, bg_regs[0])
                } else {
                    blank_layer()
                },
                if active[1] {
                    render_text_bg(vram, &bg_pal, bg_regs[1])
                } else {
                    blank_layer()
                },
                blank_layer(),
                blank_layer(),
            ];
            (active, layers)
        }
        PpuMode::Mode2 => ([false; 4], [blank_layer(), blank_layer(), blank_layer(), blank_layer()]),
        PpuMode::Mode3 => {
            let active = [false, false, raw_bg_en[2], false];
            let bg2 = if active[2] {
                render_mode3_bg2(vram)
            } else {
                blank_layer()
            };
            (active, [blank_layer(), blank_layer(), bg2, blank_layer()])
        }
        PpuMode::Mode4 => {
            let active = [false, false, raw_bg_en[2], false];
            let bg2 = if active[2] {
                render_mode4_bg2(vram, &bg_pal, frame_select)
            } else {
                blank_layer()
            };
            (active, [blank_layer(), blank_layer(), bg2, blank_layer()])
        }
        PpuMode::Mode5 => {
            let active = [false, false, raw_bg_en[2], false];
            let bg2 = if active[2] {
                render_mode5_bg2(vram, frame_select)
            } else {
                blank_layer()
            };
            (active, [blank_layer(), blank_layer(), bg2, blank_layer()])
        }
    };

    let (obj, obj_plane, sprite_count) = if obj_enabled {
        render_oam_layer(vram, &obj_pal, oam, obj_1d_mapping, mode.is_bitmap())
    } else {
        (blank_layer(), vec![None; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT], 0)
    };

    // Composite: backdrop first, then priority 3 -> 0 (BG3..BG0 then OBJ at each priority).
    let mut composite = vec![0u8; GBA_SCREEN_WIDTH * GBA_SCREEN_HEIGHT * 4];
    let backdrop = if forced_blank {
        [255, 255, 255, 255]
    } else {
        bg_pal[0]
    };
    for chunk in composite.as_chunks_mut::<4>().0 {
        *chunk = backdrop;
    }

    if !forced_blank {
        for prio in (0u8..=3).rev() {
            for bg_idx in (0..4).rev() {
                if !bg_active[bg_idx] || bg_regs[bg_idx].priority != prio {
                    continue;
                }
                let layer = &bgs[bg_idx];
                for (dst, src) in composite
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(layer.as_chunks::<4>().0.iter())
                {
                    if src[3] != 0 {
                        *dst = *src;
                    }
                }
            }
            if obj_enabled {
                for (dst, px) in composite
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(obj_plane.iter())
                {
                    if let Some((rgba, p)) = px {
                        if *p == prio {
                            *dst = *rgba;
                        }
                    }
                }
            }
        }
    }

    let [bg0, bg1, bg2, bg3] = bgs;
    Ok(PpuSplitLayers {
        width: GBA_SCREEN_WIDTH as u32,
        height: GBA_SCREEN_HEIGHT as u32,
        mode,
        forced_blank,
        obj_1d_mapping,
        bg0_enabled: bg_active[0],
        bg1_enabled: bg_active[1],
        bg2_enabled: bg_active[2],
        bg3_enabled: bg_active[3],
        obj_enabled,
        sprite_count,
        composite,
        bg0,
        bg1,
        bg2,
        bg3,
        obj,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{encode_tile_4bpp, rgb8_to_bgr555, ObjShape};

    fn write_u16(buf: &mut [u8], off: usize, val: u16) {
        buf[off..off + 2].copy_from_slice(&val.to_le_bytes());
    }

    #[test]
    fn mode0_text_bg_and_oam_sprite_priority() {
        let mut vram = vec![0u8; GBA_VRAM_SIZE];
        let mut pram = vec![0u8; GBA_PRAM_SIZE];
        let mut oam = vec![0u8; GBA_OAM_SIZE];
        let mut io = vec![0u8; GBA_IO_SIZE];

        // Backdrop = dark blue, BG color 1 = green, OBJ color 1 = red.
        write_u16(&mut pram, 0, rgb8_to_bgr555(0, 0, 128));
        write_u16(&mut pram, 2, rgb8_to_bgr555(0, 255, 0));
        write_u16(&mut pram, 512 + 2, rgb8_to_bgr555(255, 0, 0));

        // BG0 tile 1 at CBB 0 (solid index 1).
        let tile = encode_tile_4bpp(&[1u8; 64]).unwrap();
        vram[32..64].copy_from_slice(&tile);
        // SBB 8 (offset 0x4000): place tile 1 at (0, 0).
        write_u16(&mut vram, 8 * 0x0800, ScrEntry {
            tile_index: 1,
            h_flip: false,
            v_flip: false,
            palette_bank: 0,
        }.to_u16());

        // OBJ tile 0 at 0x10000 (solid index 1).
        vram[GBA_OBJ_VRAM_OFFSET..GBA_OBJ_VRAM_OFFSET + 32].copy_from_slice(&tile);
        // Sprite 0 at (4, 4), 8x8 4bpp, priority 1 (same as BG0 -> OBJ wins!).
        let attr = ObjAttr {
            y: 4,
            affine: false,
            double_size_or_disable: false,
            mode: ObjMode::Normal,
            mosaic: false,
            color_mode: ObjColorMode::Bpp4,
            shape: ObjShape::Square,
            x: 4,
            affine_param: 0,
            h_flip: false,
            v_flip: false,
            size: 0,
            tile_index: 0,
            priority: 1,
            palette_bank: 0,
        };
        let words = attr.to_attrs();
        write_u16(&mut oam, 0, words[0]);
        write_u16(&mut oam, 2, words[1]);
        write_u16(&mut oam, 4, words[2]);
        // Disable sprites 1..128.
        for i in 1..128 {
            write_u16(&mut oam, i * 8, 0x0200);
        }

        // DISPCNT: Mode 0, 1D OBJ, BG0 + OBJ enabled.
        write_u16(&mut io, 0x00, 0x1140);
        // BG0CNT: priority 1, CBB 0, 4bpp, SBB 8, 32x32.
        write_u16(&mut io, 0x08, 0x0801);

        let res = split_ppu_layers(&vram, &pram, &oam, Some(&io)).unwrap();
        assert_eq!(res.mode, PpuMode::Mode0);
        assert!(res.bg0_enabled);
        assert!(!res.bg1_enabled);
        assert!(res.obj_enabled);
        assert_eq!(res.sprite_count, 1);

        let px = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
            let at = (y * GBA_SCREEN_WIDTH + x) * 4;
            [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]
        };
        // (0,0): BG0 green, OBJ transparent, composite green.
        assert_eq!(px(&res.bg0, 0, 0), [0, 255, 0, 255]);
        assert_eq!(px(&res.obj, 0, 0), [0, 0, 0, 0]);
        assert_eq!(px(&res.composite, 0, 0), [0, 255, 0, 255]);
        // (5,5): BG0 green, OBJ red, composite red (OBJ beats equal-priority BG).
        assert_eq!(px(&res.bg0, 5, 5), [0, 255, 0, 255]);
        assert_eq!(px(&res.obj, 5, 5), [255, 0, 0, 255]);
        assert_eq!(px(&res.composite, 5, 5), [255, 0, 0, 255]);
        // (20,20): BG0 transparent, OBJ transparent, composite backdrop.
        assert_eq!(px(&res.bg0, 20, 20), [0, 0, 0, 0]);
        assert_eq!(px(&res.composite, 20, 20), bgr555_to_rgba8(rgb8_to_bgr555(0, 0, 128)));
    }

    #[test]
    fn mode3_bitmap_and_mode4_page_flip() {
        let mut vram = vec![0u8; GBA_VRAM_SIZE];
        let mut pram = vec![0u8; GBA_PRAM_SIZE];
        let mut oam = vec![0u8; GBA_OAM_SIZE];
        for i in 0..128 {
            write_u16(&mut oam, i * 8, 0x0200);
        }
        let mut io = vec![0u8; GBA_IO_SIZE];

        // Mode 3: pixel (2, 1) = pure red.
        let red = rgb8_to_bgr555(255, 0, 0);
        write_u16(&mut vram, (GBA_SCREEN_WIDTH + 2) * 2, red);
        write_u16(&mut io, 0x00, 0x0403); // Mode 3, BG2 enabled.
        let m3 = split_ppu_layers(&vram, &pram, &oam, Some(&io)).unwrap();
        assert_eq!(m3.mode, PpuMode::Mode3);
        assert!(m3.bg2_enabled);
        let at = (GBA_SCREEN_WIDTH + 2) * 4;
        assert_eq!(&m3.bg2[at..at + 4], &[255, 0, 0, 255]);
        assert_eq!(&m3.composite[at..at + 4], &[255, 0, 0, 255]);

        // Mode 4 frame 1: pixel (3, 2) = palette index 5 (cyan).
        write_u16(&mut pram, 5 * 2, rgb8_to_bgr555(0, 255, 255));
        vram[0xA000 + 2 * GBA_SCREEN_WIDTH + 3] = 5;
        write_u16(&mut io, 0x00, 0x0414); // Mode 4, frame 1, BG2 enabled.
        let m4 = split_ppu_layers(&vram, &pram, &oam, Some(&io)).unwrap();
        assert_eq!(m4.mode, PpuMode::Mode4);
        let at4 = (2 * GBA_SCREEN_WIDTH + 3) * 4;
        assert_eq!(&m4.bg2[at4..at4 + 4], &[0, 255, 255, 255]);
        assert_eq!(&m4.composite[at4..at4 + 4], &[0, 255, 255, 255]);
    }
}
