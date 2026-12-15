//! Static binary PPU-transfer (`CpuFastSet` / `CpuSet` / inline `DMA3`) scanner.
//!
//! Recovers headerless raw GBA VRAM graphics (`0x06000000..=0x06017FFF`) and
//! Palette RAM (`0x05000000..=0x050003FF`) extents directly from ARM7TDMI
//! Thumb and ARM machine code in retail GBA ROMs:
//!
//! - **Stage A (Direct)**: Constant source/destination/count arguments passed to
//!   `SWI 0x0C` (`CpuFastSet`), `SWI 0x0B` (`CpuSet`), or written directly to
//!   `DMA3SAD`/`DMA3DAD`/`DMA3CNT` (`0x040000D4..=0x040000DF`).
//! - **Stage B (Table-Driven)**: ROM pointer tables and fixed-stride descriptor
//!   tables indexed by a scaled register (`LDR r0, [rBase, rIdx]` or
//!   `LDR r0, [rBase + idx*stride + field]`) with either a constant count or a
//!   sibling size/count field in the same descriptor struct.
//!
//! Strictly excludes fixed-source fills (`bit 24 == 1`), out-of-bounds spans,
//! constant-byte spans, ASCII text spans, and invalid BGR555 palettes.

use std::collections::{BTreeMap, HashSet};

/// Minimum valid PPU transfer payload size in bytes (one 4bpp tile / one 16-color palette).
const MIN_SPAN_SIZE: usize = 32;
/// Maximum valid VRAM transfer payload size in bytes (96 KiB GBA VRAM).
const MAX_VRAM_SIZE: usize = 98_304;
/// Maximum valid Palette RAM transfer payload size in bytes (1 KiB GBA PRAM).
const MAX_PAL_SIZE: usize = 1_024;
/// Maximum valid DMA1/DMA2 FIFO PCM8 audio transfer size in bytes (256 KiB).
const MAX_FIFO_PCM_SIZE: usize = 262_144;
/// Maximum number of entries walked per Stage-B ROM pointer/struct table.
const MAX_TABLE_ENTRIES: usize = 2_048;
/// Thumb backward simulation window before a callsite (in bytes, 64 halfwords).
const THUMB_WINDOW_BYTES: usize = 128;
/// ARM backward simulation window before a callsite (in bytes, 48 words).
const ARM_WINDOW_BYTES: usize = 192;

/// GBA ROM bus base address.
const ROM_BUS_BASE: u32 = 0x0800_0000;
/// First ROM offset after the 192-byte AGB cartridge header.
const ROM_DATA_START: usize = 0xC0;

/// Hardware PPU / Audio-FIFO destination region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PpuTargetKind {
    /// Palette RAM (`0x05000000..=0x050003FF`).
    Palette,
    /// Background VRAM (`0x06000000..=0x0600FFFF`).
    BgVram,
    /// Object / Sprite VRAM (`0x06010000..=0x06017FFF`).
    ObjVram,
    /// Sound Direct FIFO_A / FIFO_B (`0x040000A0` / `0x040000A4`) PCM8 audio.
    AudioFifo,
}

/// Transfer mechanism that referenced the ROM extent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PpuTransferMechanism {
    /// BIOS `SWI 0x0C` (`CpuFastSet`).
    CpuFastSet,
    /// BIOS `SWI 0x0B` (`CpuSet`).
    CpuSet,
    /// Inline `DMA3` (`0x040000D4`/`D8`/`DC`) register writes.
    Dma3Inline,
    /// 1-hop or 2-hop `DMA3` wrapper function (`Dma3Copy` / `DmaCopy32` / `DmaCopy16`).
    Dma3Wrapper,
    /// `DMA1` / `DMA2` (`0x040000BC`/`C8`) transfer targeting `FIFO_A`/`FIFO_B` (`0x040000A0`/`A4`).
    Dma12Fifo,
}

/// A validated ROM extent statically transferred to GBA PPU memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PpuTransferExtent {
    /// Byte offset inside the ROM image.
    pub offset: usize,
    /// Transfer payload length in bytes.
    pub size: usize,
    /// Destination PPU memory region.
    pub target: PpuTargetKind,
    /// Transfer mechanism (`CpuFastSet`, `CpuSet`, or `Dma3Inline`).
    pub mechanism: PpuTransferMechanism,
    /// `true` if harvested from a Stage-B ROM pointer/descriptor table.
    pub is_table_driven: bool,
    /// Resolved PPU destination bus address (or base address for dynamic dst).
    pub dst_addr: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RegVal {
    #[default]
    Unknown,
    /// Known 32-bit constant.
    Const(u32),
    /// Dynamic index scaled by `stride` (plus optional constant `bias`).
    Scaled { stride: u32, bias: u32 },
    /// ROM table element address: `base_off + idx * stride + field_off`.
    RomTableAddr {
        base_off: usize,
        stride: u32,
        field_off: u32,
    },
    /// Dereferenced 32-bit ROM pointer from a table: `*(u32 *)(base_off + idx * stride + field_off)`.
    RomTablePtr {
        base_off: usize,
        stride: u32,
        field_off: u32,
    },
    /// Dereferenced 16-bit or 32-bit field from a table (used for sibling count/size fields).
    RomTableField {
        base_off: usize,
        stride: u32,
        field_off: u32,
        width: u8,
    },
    /// PPU base address plus a dynamic offset (e.g. `0x06000000 + offset`).
    PpuBase(u32),
    /// Symbolic function parameter `r0..=r3` (used for DMA3 wrapper discovery).
    Param(u8),
    /// Transformed count parameter: `(param >> shr) | or_mask` (used for DMA3 wrapper discovery).
    ParamCnt { param: u8, shr: u8, or_mask: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WrapperCntTransform {
    /// Raw DMA3CNT value passed directly in `cnt_param`.
    RawDma3,
    /// `(val >> shr) | or_mask` applied to `cnt_param` before writing `DMA3CNT`.
    ShiftOr { shr: u8, or_mask: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dma3WrapperSig {
    src_param: u8,
    dst_param: Option<u8>,
    fixed_dst: Option<u32>,
    cnt_param: Option<u8>,
    fixed_cnt: Option<u32>,
    cnt_transform: WrapperCntTransform,
}

#[inline]
fn read_u16_le(rom: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = rom.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

#[inline]
fn read_u32_le(rom: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = rom.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

#[inline]
fn classify_ppu_dst(dst: u32) -> Option<PpuTargetKind> {
    match dst {
        0x0500_0000..=0x0500_03FF => Some(PpuTargetKind::Palette),
        0x0600_0000..=0x0600_FFFF => Some(PpuTargetKind::BgVram),
        0x0601_0000..=0x0601_7FFF => Some(PpuTargetKind::ObjVram),
        0x0400_00A0 | 0x0400_00A4 => Some(PpuTargetKind::AudioFifo),
        _ => None,
    }
}

#[inline]
fn rom_addr_to_off(addr: u32, rom_len: usize) -> Option<usize> {
    if addr < ROM_BUS_BASE + ROM_DATA_START as u32 {
        return None;
    }
    let off = (addr - ROM_BUS_BASE) as usize;
    if off < rom_len {
        Some(off)
    } else {
        None
    }
}

#[inline]
fn is_valid_table_stride(stride: u32) -> bool {
    (4..=64).contains(&stride) && stride.is_multiple_of(4)
}

#[inline]
fn decode_cpufastset_cnt(cnt: u32) -> Option<(usize, usize)> {
    // Bit 24 == 1 is fixed-source fill -> strictly exclude.
    if (cnt & 0x0100_0000) != 0 {
        return None;
    }
    let count = cnt & 0x001F_FFFF;
    if count == 0 {
        return None;
    }
    // CpuFastSet rounds word count up to a multiple of 8 words (32 bytes).
    let words = (count + 7) & !7;
    Some(((words as usize) * 4, 4))
}

#[inline]
fn decode_cpuset_cnt(cnt: u32) -> Option<(usize, usize)> {
    // Bit 24 == 1 is fixed-source fill -> strictly exclude.
    if (cnt & 0x0100_0000) != 0 {
        return None;
    }
    let unit: usize = if (cnt & 0x0400_0000) != 0 { 4 } else { 2 };
    let count = (cnt & 0x001F_FFFF) as usize;
    if count == 0 {
        return None;
    }
    Some((count.checked_mul(unit)?, unit))
}

#[inline]
fn decode_dma3_cnt(cnt: u32) -> Option<(usize, usize)> {
    // Bit 31 == 1 (DMA enable) required.
    if (cnt & 0x8000_0000) == 0 {
        return None;
    }
    // Exclude fixed-source (bit 24 == 1) and decrement/prohibited (bit 23 == 1).
    if (cnt & 0x0180_0000) != 0 {
        return None;
    }
    let unit: usize = if (cnt & 0x0400_0000) != 0 { 4 } else { 2 };
    let raw_count = (cnt & 0xFFFF) as usize;
    let count = if raw_count == 0 { 0x10000 } else { raw_count };
    Some((count * unit, unit))
}

#[inline]
fn decode_dma12_fifo_cnt(cnt: u32) -> Option<(usize, usize)> {
    // Bit 31 == 1 (DMA enable) required; exclude fixed-source/decrement.
    if (cnt & 0x8000_0000) == 0 || (cnt & 0x0180_0000) != 0 {
        return None;
    }
    let raw_count = (cnt & 0xFFFF) as usize;
    // Require explicit non-zero count >= 16 units (excludes Special Repeat mode with count==0).
    if raw_count < 16 {
        return None;
    }
    let unit: usize = if (cnt & 0x0400_0000) != 0 { 4 } else { 2 };
    Some((raw_count * unit, unit))
}

#[inline]
fn decode_cnt(mech: PpuTransferMechanism, cnt: u32) -> Option<(usize, usize)> {
    match mech {
        PpuTransferMechanism::CpuFastSet => decode_cpufastset_cnt(cnt),
        PpuTransferMechanism::CpuSet => decode_cpuset_cnt(cnt),
        PpuTransferMechanism::Dma3Inline | PpuTransferMechanism::Dma3Wrapper => {
            decode_dma3_cnt(cnt)
        }
        PpuTransferMechanism::Dma12Fifo => decode_dma12_fifo_cnt(cnt),
    }
}

/// Content sanity guard for a candidate PPU transfer span.
fn passes_content_guard(slice: &[u8], target: PpuTargetKind) -> bool {
    if slice.len() < MIN_SPAN_SIZE {
        return false;
    }
    // Reject constant-byte spans (all 0x00, all 0xFF, or single repeated byte).
    let first = slice[0];
    if slice.iter().all(|&b| b == first) {
        return false;
    }

    // Reject ASCII prose spans (e.g. text buffers copied into VRAM/tiles).
    let mut printable = 0usize;
    let mut text_like = 0usize;
    for &b in slice {
        if (0x20..=0x7E).contains(&b) {
            printable += 1;
            text_like += 1;
        } else if b == 0x00 || b == b'\t' || b == b'\n' || b == b'\r' {
            text_like += 1;
        }
    }
    if text_like * 100 >= slice.len() * 85 && printable * 100 >= slice.len() * 60 {
        return false;
    }

    if target == PpuTargetKind::Palette {
        // Require >= 90% of BGR555 u16 colors to have bit 15 clear and >= 2 distinct colors.
        let n_colors = slice.len() / 2;
        let mut valid_bgr555 = 0usize;
        let mut first_color = None;
        let mut has_distinct = false;
        for chunk in slice.as_chunks::<2>().0 {
            let c = u16::from_le_bytes(*chunk);
            if (c & 0x8000) == 0 {
                valid_bgr555 += 1;
            }
            match first_color {
                None => first_color = Some(c),
                Some(fc) if fc != c => has_distinct = true,
                _ => {}
            }
        }
        if !has_distinct || valid_bgr555 * 100 < n_colors * 90 {
            return false;
        }
    } else if target == PpuTargetKind::AudioFifo {
        // Reject Thumb/ARM code-like regions (PUSH/POP/BX LR prologues).
        let n_h = (slice.len() / 2).min(512);
        let mut prologues = 0usize;
        for chunk in slice[..n_h * 2].as_chunks::<2>().0 {
            let h = u16::from_le_bytes(*chunk);
            if (h & 0xFF00) == 0xB500 || (h & 0xFF00) == 0xBD00 || h == 0x4770 {
                prologues += 1;
            }
        }
        if n_h >= 16 && prologues * 100 >= n_h * 4 {
            return false;
        }
    }

    true
}

fn validate_span(
    rom: &[u8],
    src_addr: u32,
    dst_addr: u32,
    byte_size: usize,
    align: usize,
    mechanism: PpuTransferMechanism,
    is_table_driven: bool,
) -> Option<PpuTransferExtent> {
    let target = classify_ppu_dst(dst_addr)?;
    if byte_size < MIN_SPAN_SIZE {
        return None;
    }
    match target {
        PpuTargetKind::Palette => {
            if !byte_size.is_multiple_of(32)
                || byte_size > MAX_PAL_SIZE
                || (dst_addr as usize) + byte_size > 0x0500_0400
            {
                return None;
            }
        }
        PpuTargetKind::BgVram | PpuTargetKind::ObjVram => {
            if !byte_size.is_multiple_of(32)
                || byte_size > MAX_VRAM_SIZE
                || (dst_addr as usize) + byte_size > 0x0601_8000
            {
                return None;
            }
        }
        PpuTargetKind::AudioFifo => {
            if byte_size > MAX_FIFO_PCM_SIZE {
                return None;
            }
        }
    }
    let off = rom_addr_to_off(src_addr, rom.len())?;
    if align > 1 && !off.is_multiple_of(align) {
        return None;
    }
    let end = off.checked_add(byte_size)?;
    if end > rom.len() {
        return None;
    }
    let slice = &rom[off..end];
    if !passes_content_guard(slice, target) {
        return None;
    }
    Some(PpuTransferExtent {
        offset: off,
        size: byte_size,
        target,
        mechanism,
        is_table_driven,
        dst_addr,
    })
}

/// Emit Stage-A or Stage-B transfer(s) from resolved abstract register values.
fn harvest_from_args(
    rom: &[u8],
    src: RegVal,
    dst: RegVal,
    cnt: RegVal,
    mechanism: PpuTransferMechanism,
    out: &mut Vec<PpuTransferExtent>,
) {
    let (dst_addr, dst_is_exact) = match dst {
        RegVal::Const(d) if classify_ppu_dst(d).is_some() => (d, true),
        RegVal::PpuBase(d) if classify_ppu_dst(d).is_some() => (d, false),
        _ => return,
    };

    // Stage A: direct constant src + constant cnt.
    if let (RegVal::Const(src_addr), RegVal::Const(cnt_val)) = (src, cnt) {
        if let Some((byte_size, align)) = decode_cnt(mechanism, cnt_val) {
            if let Some(ext) = validate_span(
                rom,
                src_addr,
                dst_addr,
                byte_size,
                align,
                mechanism,
                false,
            ) {
                out.push(ext);
            }
        }
        return;
    }

    // Stage B: ROM pointer table or fixed-stride descriptor table.
    // Allow either exact constant dst or PpuBase(dst) for table-driven transfers.
    let _ = dst_is_exact;
    if let RegVal::RomTablePtr {
        base_off,
        stride,
        field_off,
    } = src
    {
        if !is_valid_table_stride(stride) || field_off >= stride {
            return;
        }
        let stride_us = stride as usize;
        let field_us = field_off as usize;

        enum CntSource {
            Constant(usize, usize),
            SiblingField { off: usize, width: u8 },
        }

        let cnt_src = match cnt {
            RegVal::Const(c) => match decode_cnt(mechanism, c) {
                Some((sz, al)) => CntSource::Constant(sz, al),
                None => return,
            },
            RegVal::RomTableField {
                base_off: b2,
                stride: s2,
                field_off: f2,
                width,
            } if b2 == base_off && s2 == stride && f2 < stride => CntSource::SiblingField {
                off: f2 as usize,
                width,
            },
            _ => return,
        };

        let mut table_hits: Vec<PpuTransferExtent> = Vec::new();
        for idx in 0..MAX_TABLE_ENTRIES {
            let Some(entry_off) = idx
                .checked_mul(stride_us)
                .and_then(|d| base_off.checked_add(d))
            else {
                break;
            };
            let Some(ptr_off) = entry_off.checked_add(field_us) else {
                break;
            };
            let Some(src_addr) = read_u32_le(rom, ptr_off) else {
                break;
            };
            if rom_addr_to_off(src_addr, rom.len()).is_none() {
                break;
            }
            let (byte_size, align) = match cnt_src {
                CntSource::Constant(sz, al) => (sz, al),
                CntSource::SiblingField { off, width } => {
                    let Some(c_off) = entry_off.checked_add(off) else {
                        break;
                    };
                    let raw_c = if width == 2 {
                        match read_u16_le(rom, c_off) {
                            Some(v) => u32::from(v),
                            None => break,
                        }
                    } else {
                        match read_u32_le(rom, c_off) {
                            Some(v) => v,
                            None => break,
                        }
                    };
                    match decode_cnt(mechanism, raw_c) {
                        Some(pair) => pair,
                        None => break,
                    }
                }
            };
            if let Some(ext) = validate_span(
                rom,
                src_addr,
                dst_addr,
                byte_size,
                align,
                mechanism,
                true,
            ) {
                table_hits.push(ext);
            } else {
                // Stop at first invalid entry (table terminator or out-of-bounds).
                break;
            }
        }

        // Require at least 2 consecutive valid entries to confirm a genuine ROM table.
        if table_hits.len() >= 2 {
            out.extend(table_hits);
        }
    }
}

/// Abstract arithmetic helpers for register propagation.
fn eval_add(a: RegVal, b: RegVal, rom_len: usize) -> RegVal {
    match (a, b) {
        (RegVal::Const(x), RegVal::Const(y)) => RegVal::Const(x.wrapping_add(y)),
        (RegVal::Const(addr), RegVal::Scaled { stride, bias })
        | (RegVal::Scaled { stride, bias }, RegVal::Const(addr)) => {
            if let Some(base_off) = rom_addr_to_off(addr, rom_len) {
                if is_valid_table_stride(stride) {
                    return RegVal::RomTableAddr {
                        base_off,
                        stride,
                        field_off: bias,
                    };
                }
            }
            if classify_ppu_dst(addr).is_some() {
                return RegVal::PpuBase(addr);
            }
            if addr < 256 {
                return RegVal::Scaled {
                    stride,
                    bias: bias.wrapping_add(addr),
                };
            }
            RegVal::Unknown
        }
        (RegVal::Const(addr), RegVal::Unknown) | (RegVal::Unknown, RegVal::Const(addr)) => {
            if classify_ppu_dst(addr).is_some() {
                RegVal::PpuBase(addr)
            } else if let Some(base_off) = rom_addr_to_off(addr, rom_len) {
                if base_off.is_multiple_of(4) {
                    RegVal::RomTableAddr {
                        base_off,
                        stride: 4,
                        field_off: 0,
                    }
                } else {
                    RegVal::Unknown
                }
            } else {
                RegVal::Unknown
            }
        }
        (
            RegVal::RomTableAddr {
                base_off,
                stride,
                field_off,
            },
            RegVal::Const(imm),
        )
        | (
            RegVal::Const(imm),
            RegVal::RomTableAddr {
                base_off,
                stride,
                field_off,
            },
        ) => {
            if imm < 256 {
                RegVal::RomTableAddr {
                    base_off,
                    stride,
                    field_off: field_off.wrapping_add(imm),
                }
            } else {
                RegVal::Unknown
            }
        }
        (RegVal::PpuBase(p), _) | (_, RegVal::PpuBase(p)) => RegVal::PpuBase(p),
        _ => RegVal::Unknown,
    }
}

fn eval_lsl(val: RegVal, shift: u32) -> RegVal {
    if shift >= 32 {
        return RegVal::Unknown;
    }
    match val {
        RegVal::Const(x) => RegVal::Const(x.wrapping_shl(shift)),
        RegVal::Unknown => {
            if (2..=6).contains(&shift) {
                RegVal::Scaled {
                    stride: 1u32 << shift,
                    bias: 0,
                }
            } else {
                RegVal::Unknown
            }
        }
        RegVal::Scaled { stride, bias } => {
            if let Some(new_s) = stride.checked_shl(shift) {
                if is_valid_table_stride(new_s) {
                    return RegVal::Scaled {
                        stride: new_s,
                        bias: bias.wrapping_shl(shift),
                    };
                }
            }
            RegVal::Unknown
        }
        _ => RegVal::Unknown,
    }
}

fn eval_mul(a: RegVal, b: RegVal) -> RegVal {
    match (a, b) {
        (RegVal::Const(x), RegVal::Const(y)) => RegVal::Const(x.wrapping_mul(y)),
        (RegVal::Const(c), RegVal::Unknown) | (RegVal::Unknown, RegVal::Const(c)) => {
            if is_valid_table_stride(c) {
                RegVal::Scaled { stride: c, bias: 0 }
            } else {
                RegVal::Unknown
            }
        }
        _ => RegVal::Unknown,
    }
}

fn eval_load_u32(rom: &[u8], base: RegVal, imm: u32) -> RegVal {
    match base {
        RegVal::Const(addr) => {
            let eff = addr.wrapping_add(imm);
            if let Some(off) = rom_addr_to_off(eff, rom.len()) {
                if let Some(v) = read_u32_le(rom, off) {
                    return RegVal::Const(v);
                }
            }
            RegVal::Unknown
        }
        RegVal::RomTableAddr {
            base_off,
            stride,
            field_off,
        } => {
            let f = field_off.wrapping_add(imm);
            if f < stride {
                RegVal::RomTablePtr {
                    base_off,
                    stride,
                    field_off: f,
                }
            } else {
                RegVal::Unknown
            }
        }
        _ => RegVal::Unknown,
    }
}

fn eval_load_u32_reg(rom: &[u8], base: RegVal, offset: RegVal) -> RegVal {
    let addr = eval_add(base, offset, rom.len());
    eval_load_u32(rom, addr, 0)
}

fn eval_load_u16(rom: &[u8], base: RegVal, imm: u32) -> RegVal {
    match base {
        RegVal::Const(addr) => {
            let eff = addr.wrapping_add(imm);
            if let Some(off) = rom_addr_to_off(eff, rom.len()) {
                if let Some(v) = read_u16_le(rom, off) {
                    return RegVal::Const(u32::from(v));
                }
            }
            RegVal::Unknown
        }
        RegVal::RomTableAddr {
            base_off,
            stride,
            field_off,
        } => {
            let f = field_off.wrapping_add(imm);
            if f < stride {
                RegVal::RomTableField {
                    base_off,
                    stride,
                    field_off: f,
                    width: 2,
                }
            } else {
                RegVal::Unknown
            }
        }
        _ => RegVal::Unknown,
    }
}

#[derive(Default)]
struct Dma3Tracker {
    src: RegVal,
    dst: RegVal,
    cnt_l: Option<u16>,
    dma1_src: RegVal,
    dma1_dst: RegVal,
    dma2_src: RegVal,
    dma2_dst: RegVal,
    /// When `Some`, records symbolic DMA3 wrapper signature instead of emitting extents.
    capture_wrapper: Option<Option<Dma3WrapperSig>>,
}

#[inline]
fn eval_lsr_const(val: RegVal, shift: u32) -> RegVal {
    match val {
        RegVal::Const(x) => RegVal::Const(if shift >= 32 { 0 } else { x >> shift }),
        RegVal::Param(p) if shift <= 4 => RegVal::ParamCnt {
            param: p,
            shr: shift as u8,
            or_mask: 0,
        },
        RegVal::ParamCnt {
            param,
            shr,
            or_mask: 0,
        } if u32::from(shr) + shift <= 4 => RegVal::ParamCnt {
            param,
            shr: shr + shift as u8,
            or_mask: 0,
        },
        _ => RegVal::Unknown,
    }
}

#[inline]
fn eval_orr(a: RegVal, b: RegVal) -> RegVal {
    match (a, b) {
        (RegVal::Const(x), RegVal::Const(y)) => RegVal::Const(x | y),
        (RegVal::Param(p), RegVal::Const(mask)) | (RegVal::Const(mask), RegVal::Param(p)) => {
            RegVal::ParamCnt {
                param: p,
                shr: 0,
                or_mask: mask,
            }
        }
        (
            RegVal::ParamCnt {
                param,
                shr,
                or_mask,
            },
            RegVal::Const(mask),
        )
        | (
            RegVal::Const(mask),
            RegVal::ParamCnt {
                param,
                shr,
                or_mask,
            },
        ) => RegVal::ParamCnt {
            param,
            shr,
            or_mask: or_mask | mask,
        },
        _ => RegVal::Unknown,
    }
}

/// Execute a single Thumb halfword on `regs`. Returns `true` if the instruction
/// was the first halfword of a 32-bit `BL` (caller should skip the next halfword).
fn step_thumb(
    rom: &[u8],
    pc: usize,
    h: u16,
    regs: &mut [RegVal; 16],
    dma3: Option<&mut Dma3Tracker>,
    dma_out: Option<&mut Vec<PpuTransferExtent>>,
) -> bool {
    let top3 = h >> 13;
    match top3 {
        0 => {
            let op = (h >> 11) & 3;
            let rd = (h & 7) as usize;
            let rs = ((h >> 3) & 7) as usize;
            if op == 3 {
                // ADD/SUB reg or imm3
                let sub_op = (h >> 9) & 3;
                let rn_or_imm = ((h >> 6) & 7) as usize;
                regs[rd] = match sub_op {
                    0 => eval_add(regs[rs], regs[rn_or_imm], rom.len()),
                    1 => match (regs[rs], regs[rn_or_imm]) {
                        (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a.wrapping_sub(b)),
                        _ => RegVal::Unknown,
                    },
                    2 => eval_add(regs[rs], RegVal::Const(rn_or_imm as u32), rom.len()),
                    3 => match regs[rs] {
                        RegVal::Const(a) => RegVal::Const(a.wrapping_sub(rn_or_imm as u32)),
                        _ => RegVal::Unknown,
                    },
                    _ => RegVal::Unknown,
                };
            } else {
                let imm5 = u32::from((h >> 6) & 0x1F);
                regs[rd] = match op {
                    0 => eval_lsl(regs[rs], imm5),
                    1 => {
                        let s = if imm5 == 0 { 32 } else { imm5 };
                        eval_lsr_const(regs[rs], s)
                    }
                    2 => match regs[rs] {
                        RegVal::Const(x) => {
                            let s = if imm5 == 0 { 31 } else { imm5 };
                            RegVal::Const(((x as i32) >> s) as u32)
                        }
                        _ => RegVal::Unknown,
                    },
                    _ => RegVal::Unknown,
                };
            }
        }
        1 => {
            // MOV / CMP / ADD / SUB #imm8
            let op = (h >> 11) & 3;
            let rd = ((h >> 8) & 7) as usize;
            let imm8 = u32::from(h & 0xFF);
            match op {
                0 => regs[rd] = RegVal::Const(imm8),
                1 => {} // CMP does not modify rd
                2 => regs[rd] = eval_add(regs[rd], RegVal::Const(imm8), rom.len()),
                3 => {
                    regs[rd] = match regs[rd] {
                        RegVal::Const(a) => RegVal::Const(a.wrapping_sub(imm8)),
                        _ => RegVal::Unknown,
                    };
                }
                _ => {}
            }
        }
        2 => {
            let sub = (h >> 10) & 7;
            if sub == 0 {
                // ALU operations
                let alu_op = (h >> 6) & 0xF;
                let rd = (h & 7) as usize;
                let rs = ((h >> 3) & 7) as usize;
                match alu_op {
                    0 => {
                        // AND
                        regs[rd] = match (regs[rd], regs[rs]) {
                            (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a & b),
                            _ => RegVal::Unknown,
                        };
                    }
                    1 => {
                        // EOR
                        regs[rd] = match (regs[rd], regs[rs]) {
                            (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a ^ b),
                            _ => RegVal::Unknown,
                        };
                    }
                    2 => {
                        // LSL
                        regs[rd] = match regs[rs] {
                            RegVal::Const(s) => eval_lsl(regs[rd], s & 0xFF),
                            _ => RegVal::Unknown,
                        };
                    }
                    3 => {
                        // LSR
                        regs[rd] = match regs[rs] {
                            RegVal::Const(s) => eval_lsr_const(regs[rd], s & 0xFF),
                            _ => RegVal::Unknown,
                        };
                    }
                    9 => {
                        // NEG
                        regs[rd] = match regs[rs] {
                            RegVal::Const(b) => RegVal::Const(0u32.wrapping_sub(b)),
                            _ => RegVal::Unknown,
                        };
                    }
                    12 => {
                        // ORR
                        regs[rd] = eval_orr(regs[rd], regs[rs]);
                    }
                    13 => {
                        // MUL
                        regs[rd] = eval_mul(regs[rd], regs[rs]);
                    }
                    14 => {
                        // BIC
                        regs[rd] = match (regs[rd], regs[rs]) {
                            (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a & !b),
                            _ => RegVal::Unknown,
                        };
                    }
                    15 => {
                        // MVN
                        regs[rd] = match regs[rs] {
                            RegVal::Const(b) => RegVal::Const(!b),
                            _ => RegVal::Unknown,
                        };
                    }
                    8 | 10 | 11 => {} // TST, CMP, CMN
                    _ => regs[rd] = RegVal::Unknown,
                }
            } else if sub == 1 {
                // Hi register operations / BX
                let op = (h >> 8) & 3;
                let h1 = ((h >> 7) & 1) as usize;
                let h2 = ((h >> 6) & 1) as usize;
                let rd = (h1 << 3) | ((h & 7) as usize);
                let rs = (h2 << 3) | (((h >> 3) & 7) as usize);
                match op {
                    0 => regs[rd] = eval_add(regs[rd], regs[rs], rom.len()),
                    1 => {} // CMP
                    2 => regs[rd] = regs[rs],
                    3 => {
                        // BX -> function return / indirect jump: reset state
                        regs.fill(RegVal::Unknown);
                    }
                    _ => {}
                }
            } else if sub == 2 || sub == 3 {
                // LDR rD, [pc, #imm8*4]
                let rd = ((h >> 8) & 7) as usize;
                let imm = usize::from(h & 0xFF) * 4;
                let pool_off = ((pc + 4) & !3) + imm;
                regs[rd] = read_u32_le(rom, pool_off).map_or(RegVal::Unknown, RegVal::Const);
            } else {
                // Load/store with register offset (0101xxx)
                let op = (h >> 9) & 7;
                let rm = ((h >> 6) & 7) as usize;
                let rn = ((h >> 3) & 7) as usize;
                let rd = (h & 7) as usize;
                match op {
                    0 => {
                        // STR rD, [rN, rM]
                        if let (Some(tr), Some(out)) = (dma3, dma_out) {
                            if let RegVal::Const(addr) = eval_add(regs[rn], regs[rm], rom.len()) {
                                record_dma3_store(rom, addr, regs[rd], false, tr, out);
                            }
                        }
                    }
                    1 => {
                        // STRH rD, [rN, rM]
                        if let (Some(tr), Some(out)) = (dma3, dma_out) {
                            if let RegVal::Const(addr) = eval_add(regs[rn], regs[rm], rom.len()) {
                                record_dma3_store(rom, addr, regs[rd], true, tr, out);
                            }
                        }
                    }
                    4 => {
                        // LDR rD, [rN, rM]
                        regs[rd] = eval_load_u32_reg(rom, regs[rn], regs[rm]);
                    }
                    5 => {
                        // LDRH rD, [rN, rM]
                        let addr = eval_add(regs[rn], regs[rm], rom.len());
                        regs[rd] = eval_load_u16(rom, addr, 0);
                    }
                    3 | 6 | 7 => regs[rd] = RegVal::Unknown,
                    _ => {}
                }
            }
        }
        3 => {
            // LDR/STR/LDRB/STRB with imm5
            let b = (h >> 12) & 1;
            let l = (h >> 11) & 1;
            let imm5 = u32::from((h >> 6) & 0x1F);
            let rn = ((h >> 3) & 7) as usize;
            let rd = (h & 7) as usize;
            if b == 0 {
                let off = imm5 * 4;
                if l == 1 {
                    regs[rd] = eval_load_u32(rom, regs[rn], off);
                } else if let (Some(tr), Some(out)) = (dma3, dma_out) {
                    if let RegVal::Const(base) = regs[rn] {
                        record_dma3_store(rom, base.wrapping_add(off), regs[rd], false, tr, out);
                    }
                }
            } else if l == 1 {
                regs[rd] = RegVal::Unknown;
            }
        }
        4 => {
            // LDRH/STRH imm5*2 (1000x) or LDR/STR SP-rel (1001x)
            let sp_rel = (h >> 12) & 1;
            let l = (h >> 11) & 1;
            if sp_rel == 0 {
                let imm5 = u32::from((h >> 6) & 0x1F) * 2;
                let rn = ((h >> 3) & 7) as usize;
                let rd = (h & 7) as usize;
                if l == 1 {
                    regs[rd] = eval_load_u16(rom, regs[rn], imm5);
                } else if let (Some(tr), Some(out)) = (dma3, dma_out) {
                    if let RegVal::Const(base) = regs[rn] {
                        record_dma3_store(rom, base.wrapping_add(imm5), regs[rd], true, tr, out);
                    }
                }
            } else if l == 1 {
                let rd = ((h >> 8) & 7) as usize;
                regs[rd] = RegVal::Unknown;
            }
        }
        5 => {
            // ADD rD, pc/sp, #imm8*4 (1010x) or PUSH/POP (1011x)
            if (h & 0xF800) == 0xA000 {
                let rd = ((h >> 8) & 7) as usize;
                let imm = usize::from(h & 0xFF) * 4;
                let addr = ROM_BUS_BASE.wrapping_add((((pc + 4) & !3) + imm) as u32);
                regs[rd] = RegVal::Const(addr);
            } else if (h & 0xF800) == 0xA800 {
                let rd = ((h >> 8) & 7) as usize;
                regs[rd] = RegVal::Unknown;
            } else if (h & 0xFF00) == 0xBD00 {
                // POP {..., pc} -> previous function epilogue
                regs.fill(RegVal::Unknown);
            } else if (h & 0xFF00) == 0xBC00 {
                // POP {rlist}
                for (r, reg) in regs.iter_mut().enumerate().take(8) {
                    if (h & (1 << r)) != 0 {
                        *reg = RegVal::Unknown;
                    }
                }
            }
        }
        6 => {
            // LDMIA/STMIA (1100x)
            let rn = ((h >> 8) & 7) as usize;
            if (h & 0xF800) == 0xC800 {
                for (r, reg) in regs.iter_mut().enumerate().take(8) {
                    if (h & (1 << r)) != 0 {
                        *reg = RegVal::Unknown;
                    }
                }
                regs[rn] = RegVal::Unknown;
            } else if (h & 0xF800) == 0xC000 {
                // STMIA rN!, {rlist} — common GCC idiom for DMA3SAD/DAD/CNT or DMA1/2
                if let RegVal::Const(mut base) = regs[rn] {
                    if let (Some(tr), Some(out)) = (dma3, dma_out) {
                        for (r, &rv) in regs.iter().enumerate().take(8) {
                            if (h & (1 << r)) != 0 {
                                record_dma3_store(rom, base, rv, false, tr, out);
                                base = base.wrapping_add(4);
                            }
                        }
                    } else {
                        let count = (h & 0xFF).count_ones();
                        base = base.wrapping_add(count * 4);
                    }
                    regs[rn] = RegVal::Const(base);
                }
            }
        }
        7 if (h & 0xF800) == 0xF000 => {
            // 32-bit BL prefix (11110): clobber caller-saved r0..r3; keep callee-saved r4..r7
            for r in regs.iter_mut().take(4) {
                *r = RegVal::Unknown;
            }
            return true;
        }
        _ => {}
    }
    false
}

fn try_capture_dma3_wrapper(tr: &mut Dma3Tracker, cnt_val: RegVal) {
    let Some(slot) = tr.capture_wrapper.as_mut() else {
        return;
    };
    if slot.is_some() {
        return;
    }
    let RegVal::Param(src_param) = tr.src else {
        return;
    };
    let (dst_param, fixed_dst) = match tr.dst {
        RegVal::Param(p) => (Some(p), None),
        RegVal::Const(d) if classify_ppu_dst(d).is_some() => (None, Some(d)),
        _ => return,
    };
    let (cnt_param, fixed_cnt, cnt_transform) = match cnt_val {
        RegVal::Param(p) => (Some(p), None, WrapperCntTransform::RawDma3),
        RegVal::ParamCnt {
            param,
            shr,
            or_mask,
        } => {
            // Require DMA enable bit 31 in or_mask when transforming count
            if (or_mask & 0x8000_0000) == 0 || (or_mask & 0x0180_0000) != 0 {
                return;
            }
            (
                Some(param),
                None,
                WrapperCntTransform::ShiftOr { shr, or_mask },
            )
        }
        RegVal::Const(c) if decode_dma3_cnt(c).is_some() => {
            (None, Some(c), WrapperCntTransform::RawDma3)
        }
        _ => return,
    };
    *slot = Some(Dma3WrapperSig {
        src_param,
        dst_param,
        fixed_dst,
        cnt_param,
        fixed_cnt,
        cnt_transform,
    });
}

fn record_dma3_store(
    rom: &[u8],
    addr: u32,
    val: RegVal,
    is_halfword: bool,
    tr: &mut Dma3Tracker,
    out: &mut Vec<PpuTransferExtent>,
) {
    match addr {
        0x0400_00BC => tr.dma1_src = val,
        0x0400_00C0 => tr.dma1_dst = val,
        0x0400_00C4 if !is_halfword => {
            if matches!(tr.dma1_dst, RegVal::Const(0x0400_00A0 | 0x0400_00A4)) {
                harvest_from_args(
                    rom,
                    tr.dma1_src,
                    tr.dma1_dst,
                    val,
                    PpuTransferMechanism::Dma12Fifo,
                    out,
                );
            }
        }
        0x0400_00C8 => tr.dma2_src = val,
        0x0400_00CC => tr.dma2_dst = val,
        0x0400_00D0 if !is_halfword => {
            if matches!(tr.dma2_dst, RegVal::Const(0x0400_00A0 | 0x0400_00A4)) {
                harvest_from_args(
                    rom,
                    tr.dma2_src,
                    tr.dma2_dst,
                    val,
                    PpuTransferMechanism::Dma12Fifo,
                    out,
                );
            }
        }
        0x0400_00D4 => {
            tr.src = val;
            tr.cnt_l = None;
        }
        0x0400_00D8 => {
            tr.dst = val;
        }
        0x0400_00DC => {
            if is_halfword {
                if let RegVal::Const(v) = val {
                    tr.cnt_l = Some((v & 0xFFFF) as u16);
                } else {
                    tr.cnt_l = None;
                }
            } else if tr.capture_wrapper.is_some() {
                try_capture_dma3_wrapper(tr, val);
                tr.cnt_l = None;
            } else {
                harvest_from_args(
                    rom,
                    tr.src,
                    tr.dst,
                    val,
                    PpuTransferMechanism::Dma3Inline,
                    out,
                );
                tr.cnt_l = None;
            }
        }
        0x0400_00DE if is_halfword => {
            if let (Some(cl), RegVal::Const(ch)) = (tr.cnt_l, val) {
                let cnt32 = ((ch & 0xFFFF) << 16) | u32::from(cl);
                if tr.capture_wrapper.is_some() {
                    try_capture_dma3_wrapper(tr, RegVal::Const(cnt32));
                } else {
                    harvest_from_args(
                        rom,
                        tr.src,
                        tr.dst,
                        RegVal::Const(cnt32),
                        PpuTransferMechanism::Dma3Inline,
                        out,
                    );
                }
            }
            tr.cnt_l = None;
        }
        _ => {}
    }
}

/// Analyze a Thumb `BL` (or inline `SWI`) callsite at `call_off`.
fn analyze_thumb_callsite(
    rom: &[u8],
    call_off: usize,
    mechanism: PpuTransferMechanism,
    out: &mut Vec<PpuTransferExtent>,
) {
    let start = call_off.saturating_sub(THUMB_WINDOW_BYTES).max(ROM_DATA_START) & !1;
    let mut regs = [RegVal::Unknown; 16];
    let mut pc = start;
    while pc < call_off {
        let Some(h) = read_u16_le(rom, pc) else {
            break;
        };
        let is_bl_hi = step_thumb(rom, pc, h, &mut regs, None, None);
        pc += if is_bl_hi { 4 } else { 2 };
    }
    harvest_from_args(rom, regs[0], regs[1], regs[2], mechanism, out);
}

/// Analyze a Thumb inline `DMA3` neighborhood around `trigger_off`.
fn analyze_thumb_dma3_site(
    rom: &[u8],
    trigger_off: usize,
    out: &mut Vec<PpuTransferExtent>,
) {
    let start = trigger_off.saturating_sub(48).max(ROM_DATA_START) & !1;
    let end = (trigger_off + 48).min(rom.len().saturating_sub(2)) & !1;
    let mut regs = [RegVal::Unknown; 16];
    let mut tr = Dma3Tracker::default();
    let mut pc = start;
    while pc < end {
        let Some(h) = read_u16_le(rom, pc) else {
            break;
        };
        if pc > trigger_off && ((h & 0xFF00) == 0xBD00 || h == 0x4770) {
            break;
        }
        let is_bl_hi = step_thumb(rom, pc, h, &mut regs, Some(&mut tr), Some(out));
        pc += if is_bl_hi { 4 } else { 2 };
    }
}

/// Decode rotated 12-bit ARM immediate (`imm8 ROR (rot*2)`).
#[inline]
fn decode_arm_imm12(w: u32) -> u32 {
    let imm8 = w & 0xFF;
    let rot = ((w >> 8) & 0xF) * 2;
    imm8.rotate_right(rot)
}

/// Execute a single ARM instruction word on `regs`.
fn step_arm(
    rom: &[u8],
    pc: usize,
    w: u32,
    regs: &mut [RegVal; 16],
    dma3: Option<&mut Dma3Tracker>,
    dma_out: Option<&mut Vec<PpuTransferExtent>>,
) {
    // Only simulate unconditional (cond == 0xE) instructions to avoid bogus paths.
    if (w >> 28) != 0xE {
        return;
    }
    // BX rM
    if (w & 0x0FFF_FFF0) == 0x012F_FF10 {
        regs.fill(RegVal::Unknown);
        return;
    }
    // BL
    if (w & 0x0F00_0000) == 0x0B00_0000 {
        for r in regs.iter_mut().take(4) {
            *r = RegVal::Unknown;
        }
        return;
    }
    // LDM/POP with PC
    if (w & 0x0E10_8000) == 0x0810_8000 {
        regs.fill(RegVal::Unknown);
        return;
    }

    let op_class = (w >> 25) & 7;
    match op_class {
        0 | 1 => {
            // Data processing
            let is_imm = op_class == 1;
            let opcode = (w >> 21) & 0xF;
            let rn = ((w >> 16) & 0xF) as usize;
            let rd = ((w >> 12) & 0xF) as usize;
            if rd == 15 {
                return;
            }
            let op2 = if is_imm {
                RegVal::Const(decode_arm_imm12(w))
            } else {
                let rm = (w & 0xF) as usize;
                let shift_by_reg = (w & 0x10) != 0;
                if shift_by_reg {
                    RegVal::Unknown
                } else {
                    let shift_type = (w >> 5) & 3;
                    let shift_imm = (w >> 7) & 0x1F;
                    if shift_imm == 0 && shift_type == 0 {
                        regs[rm]
                    } else if shift_type == 0 {
                        eval_lsl(regs[rm], shift_imm)
                    } else if shift_type == 1 {
                        let s = if shift_imm == 0 { 32 } else { shift_imm };
                        eval_lsr_const(regs[rm], s)
                    } else {
                        RegVal::Unknown
                    }
                }
            };
            let rn_val = if rn == 15 {
                RegVal::Const(ROM_BUS_BASE.wrapping_add((pc + 8) as u32))
            } else {
                regs[rn]
            };
            match opcode {
                0x0 => {
                    // AND
                    regs[rd] = match (rn_val, op2) {
                        (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a & b),
                        _ => RegVal::Unknown,
                    };
                }
                0x2 => {
                    // SUB
                    regs[rd] = match (rn_val, op2) {
                        (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a.wrapping_sub(b)),
                        _ => RegVal::Unknown,
                    };
                }
                0x4 => {
                    // ADD
                    regs[rd] = eval_add(rn_val, op2, rom.len());
                }
                0xC => {
                    // ORR
                    regs[rd] = eval_orr(rn_val, op2);
                }
                0xD => {
                    // MOV
                    regs[rd] = op2;
                }
                0xE => {
                    // BIC
                    regs[rd] = match (rn_val, op2) {
                        (RegVal::Const(a), RegVal::Const(b)) => RegVal::Const(a & !b),
                        _ => RegVal::Unknown,
                    };
                }
                0xF => {
                    // MVN
                    regs[rd] = match op2 {
                        RegVal::Const(b) => RegVal::Const(!b),
                        _ => RegVal::Unknown,
                    };
                }
                0x8..=0xB => {} // TST/TEQ/CMP/CMN
                _ => regs[rd] = RegVal::Unknown,
            }
        }
        2 | 3 => {
            // Single data transfer (LDR/STR word/byte)
            let is_reg_off = op_class == 3;
            let u_bit = (w & (1 << 23)) != 0;
            let b_bit = (w & (1 << 22)) != 0;
            let l_bit = (w & (1 << 20)) != 0;
            let rn = ((w >> 16) & 0xF) as usize;
            let rd = ((w >> 12) & 0xF) as usize;
            if rd == 15 {
                return;
            }
            if b_bit {
                if l_bit {
                    regs[rd] = RegVal::Unknown;
                }
                return;
            }
            if !is_reg_off {
                let imm12 = w & 0xFFF;
                if l_bit {
                    if rn == 15 {
                        let pool_off = if u_bit {
                            (pc + 8).wrapping_add(imm12 as usize)
                        } else {
                            (pc + 8).wrapping_sub(imm12 as usize)
                        };
                        regs[rd] = read_u32_le(rom, pool_off)
                            .map_or(RegVal::Unknown, RegVal::Const);
                    } else if u_bit {
                        regs[rd] = eval_load_u32(rom, regs[rn], imm12);
                    } else {
                        regs[rd] = RegVal::Unknown;
                    }
                } else if let (Some(tr), Some(out)) = (dma3, dma_out) {
                    if let RegVal::Const(base) = regs[rn] {
                        let eff = if u_bit {
                            base.wrapping_add(imm12)
                        } else {
                            base.wrapping_sub(imm12)
                        };
                        record_dma3_store(rom, eff, regs[rd], false, tr, out);
                    }
                }
            } else {
                let rm = (w & 0xF) as usize;
                let shift_type = (w >> 5) & 3;
                let shift_imm = (w >> 7) & 0x1F;
                let off_val = if shift_type == 0 {
                    if shift_imm == 0 {
                        regs[rm]
                    } else {
                        eval_lsl(regs[rm], shift_imm)
                    }
                } else {
                    RegVal::Unknown
                };
                if l_bit && u_bit {
                    regs[rd] = eval_load_u32_reg(rom, regs[rn], off_val);
                } else if l_bit {
                    regs[rd] = RegVal::Unknown;
                }
            }
        }
        4 => {
            // Block data transfer (STMIA / LDMIA) — common GCC idiom for DMA3SAD/DAD/CNT
            let p_bit = (w & (1 << 24)) != 0;
            let u_bit = (w & (1 << 23)) != 0;
            let w_bit = (w & (1 << 21)) != 0;
            let l_bit = (w & (1 << 20)) != 0;
            let rn = ((w >> 16) & 0xF) as usize;
            let rlist = w & 0xFFFF;
            if !l_bit && !p_bit && u_bit {
                // STMIA rN{!}, {rlist}
                if let RegVal::Const(mut base) = regs[rn] {
                    if let (Some(tr), Some(out)) = (dma3, dma_out) {
                        for (r, &rv) in regs.iter().enumerate().take(15) {
                            if (rlist & (1 << r)) != 0 {
                                record_dma3_store(rom, base, rv, false, tr, out);
                                base = base.wrapping_add(4);
                            }
                        }
                    } else {
                        base = base.wrapping_add(rlist.count_ones() * 4);
                    }
                    if w_bit {
                        regs[rn] = RegVal::Const(base);
                    }
                }
            } else if l_bit {
                for (r, reg) in regs.iter_mut().enumerate().take(15) {
                    if (rlist & (1 << r)) != 0 {
                        *reg = RegVal::Unknown;
                    }
                }
            }
        }
        _ => {}
    }
}

fn analyze_arm_callsite(
    rom: &[u8],
    call_off: usize,
    mechanism: PpuTransferMechanism,
    out: &mut Vec<PpuTransferExtent>,
) {
    let start = call_off.saturating_sub(ARM_WINDOW_BYTES).max(ROM_DATA_START) & !3;
    let mut regs = [RegVal::Unknown; 16];
    let mut pc = start;
    while pc < call_off {
        let Some(w) = read_u32_le(rom, pc) else {
            break;
        };
        step_arm(rom, pc, w, &mut regs, None, None);
        pc += 4;
    }
    harvest_from_args(rom, regs[0], regs[1], regs[2], mechanism, out);
}

fn analyze_arm_dma3_site(rom: &[u8], trigger_off: usize, out: &mut Vec<PpuTransferExtent>) {
    let start = trigger_off.saturating_sub(96).max(ROM_DATA_START) & !3;
    let end = (trigger_off + 48).min(rom.len().saturating_sub(4)) & !3;
    let mut regs = [RegVal::Unknown; 16];
    let mut tr = Dma3Tracker::default();
    let mut pc = start;
    // Track if a `STR [rBase, #0xD4]` was just seen so a companion register holding
    // `0x040000D4` (e.g. GCC's `r4=0x04000000, r12=0x040000D4`) resolves even when
    // initialized before the window start.
    let mut saw_d4_store_at: Option<usize> = None;
    while pc < end {
        let Some(w) = read_u32_le(rom, pc) else {
            break;
        };
        if (w >> 28) == 0xE {
            let op_class = (w >> 25) & 7;
            if op_class == 2 && (w & (1 << 22)) == 0 && (w & (1 << 20)) == 0 && (w & (1 << 23)) != 0
            {
                let rn = ((w >> 16) & 0xF) as usize;
                let imm12 = w & 0xFFF;
                if imm12 == 0xD4 && matches!(regs[rn], RegVal::Unknown) {
                    regs[rn] = RegVal::Const(0x0400_0000);
                }
                if imm12 == 0xD4 && regs[rn] == RegVal::Const(0x0400_0000) {
                    saw_d4_store_at = Some(pc);
                } else if (imm12 == 4 || imm12 == 8)
                    && matches!(regs[rn], RegVal::Unknown)
                    && saw_d4_store_at.is_some_and(|d4_pc| pc.saturating_sub(d4_pc) <= 16)
                {
                    regs[rn] = RegVal::Const(0x0400_00D4);
                }
            }
        }
        step_arm(rom, pc, w, &mut regs, Some(&mut tr), Some(out));
        pc += 4;
    }
}

fn apply_wrapper_cnt(cnt_val: RegVal, transform: WrapperCntTransform) -> RegVal {
    match transform {
        WrapperCntTransform::RawDma3 => cnt_val,
        WrapperCntTransform::ShiftOr { shr, or_mask } => match cnt_val {
            RegVal::Const(v) => RegVal::Const((v >> u32::from(shr)) | or_mask),
            _ => RegVal::Unknown,
        },
    }
}

fn analyze_thumb_wrapper_callsite(
    rom: &[u8],
    call_off: usize,
    sig: Dma3WrapperSig,
    out: &mut Vec<PpuTransferExtent>,
) {
    let start = call_off.saturating_sub(THUMB_WINDOW_BYTES).max(ROM_DATA_START) & !1;
    let mut regs = [RegVal::Unknown; 16];
    let mut pc = start;
    while pc < call_off {
        let Some(h) = read_u16_le(rom, pc) else {
            break;
        };
        let is_bl_hi = step_thumb(rom, pc, h, &mut regs, None, None);
        pc += if is_bl_hi { 4 } else { 2 };
    }
    let src = regs[usize::from(sig.src_param)];
    let dst = match (sig.dst_param, sig.fixed_dst) {
        (Some(p), _) => regs[usize::from(p)],
        (None, Some(d)) => RegVal::Const(d),
        _ => return,
    };
    let cnt = match (sig.cnt_param, sig.fixed_cnt) {
        (Some(p), _) => apply_wrapper_cnt(regs[usize::from(p)], sig.cnt_transform),
        (None, Some(c)) => RegVal::Const(c),
        _ => return,
    };
    harvest_from_args(rom, src, dst, cnt, PpuTransferMechanism::Dma3Wrapper, out);
}

fn analyze_arm_wrapper_callsite(
    rom: &[u8],
    call_off: usize,
    sig: Dma3WrapperSig,
    out: &mut Vec<PpuTransferExtent>,
) {
    let start = call_off.saturating_sub(ARM_WINDOW_BYTES).max(ROM_DATA_START) & !3;
    let mut regs = [RegVal::Unknown; 16];
    let mut pc = start;
    while pc < call_off {
        let Some(w) = read_u32_le(rom, pc) else {
            break;
        };
        step_arm(rom, pc, w, &mut regs, None, None);
        pc += 4;
    }
    let src = regs[usize::from(sig.src_param)];
    let dst = match (sig.dst_param, sig.fixed_dst) {
        (Some(p), _) => regs[usize::from(p)],
        (None, Some(d)) => RegVal::Const(d),
        _ => return,
    };
    let cnt = match (sig.cnt_param, sig.fixed_cnt) {
        (Some(p), _) => apply_wrapper_cnt(regs[usize::from(p)], sig.cnt_transform),
        (None, Some(c)) => RegVal::Const(c),
        _ => return,
    };
    harvest_from_args(rom, src, dst, cnt, PpuTransferMechanism::Dma3Wrapper, out);
}

fn probe_thumb_dma3_wrapper(rom: &[u8], entry: usize) -> Option<Dma3WrapperSig> {
    let end = (entry + 56).min(rom.len().saturating_sub(2)) & !1;
    let mut regs = [RegVal::Unknown; 16];
    for r in 0..4u8 {
        regs[usize::from(r)] = RegVal::Param(r);
    }
    let mut tr = Dma3Tracker {
        capture_wrapper: Some(None),
        ..Dma3Tracker::default()
    };
    let mut dummy_out = Vec::new();
    let mut pc = entry;
    let mut saw_ret = false;
    while pc < end {
        let h = read_u16_le(rom, pc)?;
        if pc > entry && ((h & 0xFF00) == 0xBD00 || h == 0x4770) {
            saw_ret = true;
            break;
        }
        // Reject wrappers that call out to another function
        if (h & 0xF800) == 0xF000 {
            return None;
        }
        step_thumb(rom, pc, h, &mut regs, Some(&mut tr), Some(&mut dummy_out));
        pc += 2;
    }
    if !saw_ret {
        return None;
    }
    tr.capture_wrapper.flatten()
}

fn probe_arm_dma3_wrapper(rom: &[u8], entry: usize) -> Option<Dma3WrapperSig> {
    let end = (entry + 72).min(rom.len().saturating_sub(4)) & !3;
    let mut regs = [RegVal::Unknown; 16];
    for r in 0..4u8 {
        regs[usize::from(r)] = RegVal::Param(r);
    }
    let mut tr = Dma3Tracker {
        capture_wrapper: Some(None),
        ..Dma3Tracker::default()
    };
    let mut dummy_out = Vec::new();
    let mut pc = entry;
    let mut saw_ret = false;
    while pc < end {
        let w = read_u32_le(rom, pc)?;
        if pc > entry
            && (w == 0xE12F_FF1E || w == 0xE1A0_F00E || (w & 0xFFFF_8000) == 0xE8BD_8000)
        {
            saw_ret = true;
            break;
        }
        if (w & 0x0F00_0000) == 0x0B00_0000 {
            return None;
        }
        step_arm(rom, pc, w, &mut regs, Some(&mut tr), Some(&mut dummy_out));
        pc += 4;
    }
    if !saw_ret {
        return None;
    }
    tr.capture_wrapper.flatten()
}

/// Scan a GBA ROM image for static PPU & Audio-FIFO transfers
/// (`CpuFastSet`, `CpuSet`, inline `DMA3`, `DMA3` wrappers, and `DMA1/2` FIFO audio).
///
/// Returns deduplicated, validated ROM extents sorted by offset.
pub fn scan_ppu_transfers(rom: &[u8]) -> Vec<PpuTransferExtent> {
    if rom.len() < ROM_DATA_START + MIN_SPAN_SIZE {
        return Vec::new();
    }

    // Pass 1: Locate Thumb and ARM SWI 0x0B (CpuSet) / SWI 0x0C (CpuFastSet) stubs.
    let mut thumb_cpuset_stubs: HashSet<usize> = HashSet::new();
    let mut thumb_cpufastset_stubs: HashSet<usize> = HashSet::new();
    let mut arm_cpuset_stubs: HashSet<usize> = HashSet::new();
    let mut arm_cpufastset_stubs: HashSet<usize> = HashSet::new();

    let mut off = ROM_DATA_START;
    let end_t = rom.len().saturating_sub(4);
    while off <= end_t {
        let h0 = u16::from_le_bytes([rom[off], rom[off + 1]]);
        if h0 == 0xDF0B || h0 == 0xDF0C {
            let mut is_stub = false;
            for lookahead in [2usize, 4, 6] {
                if let Some(hn) = read_u16_le(rom, off + lookahead) {
                    if hn == 0x4770 || hn == 0x46F7 || (hn & 0xFF00) == 0xBD00 {
                        is_stub = true;
                        break;
                    }
                }
            }
            if is_stub {
                let set = if h0 == 0xDF0C {
                    &mut thumb_cpufastset_stubs
                } else {
                    &mut thumb_cpuset_stubs
                };
                set.insert(off);
                // If preceded by `push {..., lr}` (0xB5xx), record that entry too.
                if off >= ROM_DATA_START + 2 {
                    if let Some(prev) = read_u16_le(rom, off - 2) {
                        if (prev & 0xFF00) == 0xB500 {
                            set.insert(off - 2);
                        }
                    }
                }
            }
        }
        off += 2;
    }

    let mut off_a = ROM_DATA_START;
    let end_a = rom.len().saturating_sub(8);
    while off_a <= end_a {
        let w0 = u32::from_le_bytes([rom[off_a], rom[off_a + 1], rom[off_a + 2], rom[off_a + 3]]);
        if w0 == 0xEF0B_0000 || w0 == 0xEF0C_0000 {
            let mut is_stub = false;
            for lookahead in [4usize, 8] {
                if let Some(wn) = read_u32_le(rom, off_a + lookahead) {
                    if wn == 0xE12F_FF1E
                        || wn == 0xE1A0_F00E
                        || (wn & 0xFFFF_8000) == 0xE8BD_8000
                    {
                        is_stub = true;
                        break;
                    }
                }
            }
            if is_stub {
                let set = if w0 == 0xEF0C_0000 {
                    &mut arm_cpufastset_stubs
                } else {
                    &mut arm_cpuset_stubs
                };
                set.insert(off_a);
            }
        }
        off_a += 4;
    }

    // Pass 1b: Discover 1-hop & 2-hop thin Thumb wrappers around CpuFastSet/CpuSet stubs
    // (`push {..., lr}; [<= 2 halfwords preserving r0/r1/r2]; bl stub; pop {..., pc}`).
    if !thumb_cpuset_stubs.is_empty() || !thumb_cpufastset_stubs.is_empty() {
        for _hop in 0..2 {
            let mut extra_fast: Vec<usize> = Vec::new();
            let mut extra_set: Vec<usize> = Vec::new();
            let mut scan_pc = ROM_DATA_START;
            while scan_pc <= end_t {
                let h0 = u16::from_le_bytes([rom[scan_pc], rom[scan_pc + 1]]);
                if (h0 & 0xF800) == 0xF000 {
                    let h1 = u16::from_le_bytes([rom[scan_pc + 2], rom[scan_pc + 3]]);
                    if (h1 & 0xF800) == 0xF800 {
                        let mut hi = i32::from(h0 & 0x7FF);
                        if (hi & 0x400) != 0 {
                            hi -= 0x800;
                        }
                        let lo = i32::from(h1 & 0x7FF);
                        let dest = (scan_pc as isize + 4 + ((hi << 12) + (lo << 1)) as isize) as usize;
                        let is_fast = thumb_cpufastset_stubs.contains(&dest);
                        let is_set = !is_fast && thumb_cpuset_stubs.contains(&dest);
                        if is_fast || is_set {
                            let mut has_ret = false;
                            for la in [4usize, 6, 8] {
                                if let Some(hn) = read_u16_le(rom, scan_pc + la) {
                                    if (hn & 0xFF00) == 0xBD00 || hn == 0x4770 {
                                        has_ret = true;
                                        break;
                                    }
                                }
                            }
                            if has_ret {
                                for back in [2usize, 4] {
                                    if scan_pc >= ROM_DATA_START + back {
                                        if let Some(hp) = read_u16_le(rom, scan_pc - back) {
                                            if (hp & 0xFF00) == 0xB500 {
                                                let entry = scan_pc - back;
                                                if is_fast && !thumb_cpufastset_stubs.contains(&entry) {
                                                    extra_fast.push(entry);
                                                } else if is_set && !thumb_cpuset_stubs.contains(&entry) {
                                                    extra_set.push(entry);
                                                }
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                scan_pc += 2;
            }
            if extra_fast.is_empty() && extra_set.is_empty() {
                break;
            }
            thumb_cpufastset_stubs.extend(extra_fast);
            thumb_cpuset_stubs.extend(extra_set);
        }
    }

    // Pass 1c: Discover Thumb & ARM DMA3 wrapper functions (`Dma3Copy(src, dst, cnt/bytes)`).
    let mut thumb_dma3_wrappers: BTreeMap<usize, Dma3WrapperSig> = BTreeMap::new();
    let mut arm_dma3_wrappers: BTreeMap<usize, Dma3WrapperSig> = BTreeMap::new();
    {
        let mut scan_pc = ROM_DATA_START;
        while scan_pc <= end_t {
            let h0 = u16::from_le_bytes([rom[scan_pc], rom[scan_pc + 1]]);
            if (h0 & 0xF800) == 0x4800 {
                let pool_off = ((scan_pc + 4) & !3) + usize::from(h0 & 0xFF) * 4;
                if let Some(w) = read_u32_le(rom, pool_off) {
                    if w == 0x0400_00D4 || w == 0x0400_00D0 {
                        // Look backward up to 24 bytes for function entry (`push {..., lr}` or leaf entry)
                        let mut found_entry = None;
                        let mut back = 2usize;
                        while back <= 24 && scan_pc >= ROM_DATA_START + back {
                            if let Some(hp) = read_u16_le(rom, scan_pc - back) {
                                if (hp & 0xFF00) == 0xB500 || (hp & 0xFF00) == 0xB400 {
                                    found_entry = Some(scan_pc - back);
                                    break;
                                }
                                if (hp & 0xFF00) == 0xBD00 || hp == 0x4770 {
                                    found_entry = Some(scan_pc - back + 2);
                                    break;
                                }
                            }
                            back += 2;
                        }
                        let candidates = [found_entry, Some(scan_pc)];
                        for cand in candidates.into_iter().flatten() {
                            if let std::collections::btree_map::Entry::Vacant(e) =
                                thumb_dma3_wrappers.entry(cand)
                            {
                                if let Some(sig) = probe_thumb_dma3_wrapper(rom, cand) {
                                    e.insert(sig);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            scan_pc += 2;
        }

        // Propagate 1-hop thin Thumb pass-through wrappers around discovered DMA3 wrappers
        if !thumb_dma3_wrappers.is_empty() {
            let mut extra_w: Vec<(usize, Dma3WrapperSig)> = Vec::new();
            let mut w_pc = ROM_DATA_START;
            while w_pc <= end_t {
                let h0 = u16::from_le_bytes([rom[w_pc], rom[w_pc + 1]]);
                if (h0 & 0xF800) == 0xF000 {
                    let h1 = u16::from_le_bytes([rom[w_pc + 2], rom[w_pc + 3]]);
                    if (h1 & 0xF800) == 0xF800 {
                        let mut hi = i32::from(h0 & 0x7FF);
                        if (hi & 0x400) != 0 {
                            hi -= 0x800;
                        }
                        let lo = i32::from(h1 & 0x7FF);
                        let dest = (w_pc as isize + 4 + ((hi << 12) + (lo << 1)) as isize) as usize;
                        if let Some(&sig) = thumb_dma3_wrappers.get(&dest) {
                            let mut has_ret = false;
                            for la in [4usize, 6, 8] {
                                if let Some(hn) = read_u16_le(rom, w_pc + la) {
                                    if (hn & 0xFF00) == 0xBD00 || hn == 0x4770 {
                                        has_ret = true;
                                        break;
                                    }
                                }
                            }
                            if has_ret {
                                for back in [2usize, 4] {
                                    if w_pc >= ROM_DATA_START + back {
                                        if let Some(hp) = read_u16_le(rom, w_pc - back) {
                                            if (hp & 0xFF00) == 0xB500 {
                                                extra_w.push((w_pc - back, sig));
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                w_pc += 2;
            }
            for (entry, sig) in extra_w {
                thumb_dma3_wrappers.entry(entry).or_insert(sig);
            }
        }

        // ARM DMA3 wrapper discovery
        let mut scan_a = ROM_DATA_START;
        while scan_a <= end_a {
            let w = u32::from_le_bytes([
                rom[scan_a],
                rom[scan_a + 1],
                rom[scan_a + 2],
                rom[scan_a + 3],
            ]);
            if (w & 0x0F7F_0000) == 0x051F_0000 {
                let u_bit = (w & (1 << 23)) != 0;
                let imm12 = (w & 0xFFF) as usize;
                let pool_off = if u_bit {
                    (scan_a + 8).wrapping_add(imm12)
                } else {
                    (scan_a + 8).wrapping_sub(imm12)
                };
                if let Some(val) = read_u32_le(rom, pool_off) {
                    if val == 0x0400_00D4 || val == 0x0400_00D0 {
                        let mut found_entry = None;
                        let mut back = 4usize;
                        while back <= 24 && scan_a >= ROM_DATA_START + back {
                            if let Some(wp) = read_u32_le(rom, scan_a - back) {
                                if (wp & 0xFFFF_0000) == 0xE92D_0000 {
                                    found_entry = Some(scan_a - back);
                                    break;
                                }
                                if wp == 0xE12F_FF1E || (wp & 0xFFFF_8000) == 0xE8BD_8000 {
                                    found_entry = Some(scan_a - back + 4);
                                    break;
                                }
                            }
                            back += 4;
                        }
                        for cand in [found_entry, Some(scan_a)].into_iter().flatten() {
                            if let std::collections::btree_map::Entry::Vacant(e) =
                                arm_dma3_wrappers.entry(cand)
                            {
                                if let Some(sig) = probe_arm_dma3_wrapper(rom, cand) {
                                    e.insert(sig);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            scan_a += 4;
        }
    }

    // Pass 2: Scan Thumb callsites, inline SWIs, DMA3 wrappers & inline DMA1/2/3 triggers.
    let mut raw_hits: Vec<PpuTransferExtent> = Vec::new();
    let has_thumb_targets = !thumb_cpuset_stubs.is_empty()
        || !thumb_cpufastset_stubs.is_empty()
        || !thumb_dma3_wrappers.is_empty();
    let mut last_dma_trigger = 0usize;

    let mut pc = ROM_DATA_START;
    while pc <= end_t {
        let h0 = u16::from_le_bytes([rom[pc], rom[pc + 1]]);

        // Direct inline Thumb SWI 0x0B / 0x0C (not a standalone stub)
        if h0 == 0xDF0C && !thumb_cpufastset_stubs.contains(&pc) {
            analyze_thumb_callsite(rom, pc, PpuTransferMechanism::CpuFastSet, &mut raw_hits);
        } else if h0 == 0xDF0B && !thumb_cpuset_stubs.contains(&pc) {
            analyze_thumb_callsite(rom, pc, PpuTransferMechanism::CpuSet, &mut raw_hits);
        }

        // Thumb 32-bit BL
        if has_thumb_targets && (h0 & 0xF800) == 0xF000 {
            let h1 = u16::from_le_bytes([rom[pc + 2], rom[pc + 3]]);
            if (h1 & 0xF800) == 0xF800 {
                let mut hi = i32::from(h0 & 0x7FF);
                if (hi & 0x400) != 0 {
                    hi -= 0x800;
                }
                let lo = i32::from(h1 & 0x7FF);
                let disp = (hi << 12) + (lo << 1);
                let dest = (pc as isize + 4 + disp as isize) as usize;
                if thumb_cpufastset_stubs.contains(&dest) {
                    analyze_thumb_callsite(rom, pc, PpuTransferMechanism::CpuFastSet, &mut raw_hits);
                } else if thumb_cpuset_stubs.contains(&dest) {
                    analyze_thumb_callsite(rom, pc, PpuTransferMechanism::CpuSet, &mut raw_hits);
                } else if let Some(&sig) = thumb_dma3_wrappers.get(&dest) {
                    analyze_thumb_wrapper_callsite(rom, pc, sig, &mut raw_hits);
                }
            }
        }

        // Thumb inline DMA3 / DMA1 / DMA2 FIFO trigger
        if pc >= last_dma_trigger + 16 {
            let mut is_dma_trigger = false;
            if (h0 & 0xF800) == 0x4800 {
                let pool_off = ((pc + 4) & !3) + usize::from(h0 & 0xFF) * 4;
                if let Some(w) = read_u32_le(rom, pool_off) {
                    if matches!(
                        w,
                        0x0400_00D4
                            | 0x0400_00D0
                            | 0x0400_00DC
                            | 0x0400_00BC
                            | 0x0400_00C8
                            | 0x0400_00A0
                            | 0x0400_00A4
                    ) {
                        is_dma_trigger = true;
                    }
                }
            } else if (h0 & 0xF8FF) == 0x30D4 || (h0 & 0xF8FF) == 0x20D4 {
                is_dma_trigger = true;
            }
            if is_dma_trigger {
                analyze_thumb_dma3_site(rom, pc, &mut raw_hits);
                last_dma_trigger = pc;
            }
        }

        pc += 2;
    }

    // Pass 3: ARM callsites, inline SWIs, DMA3 wrappers & ARM inline DMA1/2/3 triggers.
    let has_arm_targets = !arm_cpuset_stubs.is_empty()
        || !arm_cpufastset_stubs.is_empty()
        || !arm_dma3_wrappers.is_empty();
    let mut pc_a = ROM_DATA_START;
    let mut last_arm_dma = 0usize;
    while pc_a <= end_a {
        let w = u32::from_le_bytes([rom[pc_a], rom[pc_a + 1], rom[pc_a + 2], rom[pc_a + 3]]);
        if w == 0xEF0C_0000 && !arm_cpufastset_stubs.contains(&pc_a) {
            analyze_arm_callsite(rom, pc_a, PpuTransferMechanism::CpuFastSet, &mut raw_hits);
        } else if w == 0xEF0B_0000 && !arm_cpuset_stubs.contains(&pc_a) {
            analyze_arm_callsite(rom, pc_a, PpuTransferMechanism::CpuSet, &mut raw_hits);
        }
        if has_arm_targets && (w & 0xFF00_0000) == 0xEB00_0000 {
            let mut imm24 = (w & 0x00FF_FFFF) as i32;
            if (imm24 & 0x0080_0000) != 0 {
                imm24 -= 0x0100_0000;
            }
            let dest = (pc_a as isize + 8 + ((imm24 as isize) << 2)) as usize;
            if arm_cpufastset_stubs.contains(&dest) {
                analyze_arm_callsite(rom, pc_a, PpuTransferMechanism::CpuFastSet, &mut raw_hits);
            } else if arm_cpuset_stubs.contains(&dest) {
                analyze_arm_callsite(rom, pc_a, PpuTransferMechanism::CpuSet, &mut raw_hits);
            } else if let Some(&sig) = arm_dma3_wrappers.get(&dest) {
                analyze_arm_wrapper_callsite(rom, pc_a, sig, &mut raw_hits);
            }
        }
        if pc_a >= last_arm_dma + 16 {
            let mut is_arm_dma = (w & 0x0FF0_0FFF) == 0x0580_00DC
                || (w & 0x0FF0_0FFF) == 0x0580_00D4
                || (w & 0x0FF0_0FFF) == 0x0580_00C4
                || (w & 0x0FF0_0FFF) == 0x0580_00D0;
            if !is_arm_dma && (w & 0x0F7F_0000) == 0x051F_0000 {
                let u_bit = (w & (1 << 23)) != 0;
                let imm12 = (w & 0xFFF) as usize;
                let pool_off = if u_bit {
                    (pc_a + 8).wrapping_add(imm12)
                } else {
                    (pc_a + 8).wrapping_sub(imm12)
                };
                if let Some(val) = read_u32_le(rom, pool_off) {
                    if matches!(
                        val,
                        0x0400_00D4
                            | 0x0400_00D0
                            | 0x0400_00DC
                            | 0x0400_00BC
                            | 0x0400_00C8
                            | 0x0400_00A0
                            | 0x0400_00A4
                    ) {
                        is_arm_dma = true;
                    }
                }
            }
            if is_arm_dma {
                analyze_arm_dma3_site(rom, pc_a, &mut raw_hits);
                last_arm_dma = pc_a;
            }
        }
        pc_a += 4;
    }

    // Deduplicate by (offset, size), preferring Stage A over Stage B, then larger size at same offset.
    let mut best_by_offset: BTreeMap<usize, PpuTransferExtent> = BTreeMap::new();
    for hit in raw_hits {
        best_by_offset
            .entry(hit.offset)
            .and_modify(|prev| {
                let replace = (prev.is_table_driven && !hit.is_table_driven)
                    || (prev.is_table_driven == hit.is_table_driven && hit.size > prev.size);
                if replace {
                    *prev = hit;
                }
            })
            .or_insert(hit);
    }

    best_by_offset.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emit_thumb_bl(from: usize, to: usize) -> [u8; 4] {
        let disp = (to as isize) - ((from + 4) as isize);
        let hi = ((disp >> 12) & 0x7FF) as u16;
        let lo = ((disp >> 1) & 0x7FF) as u16;
        let h0 = 0xF000 | hi;
        let h1 = 0xF800 | lo;
        let b0 = h0.to_le_bytes();
        let b1 = h1.to_le_bytes();
        [b0[0], b0[1], b1[0], b1[1]]
    }

    fn make_tile_bytes(len: usize) -> Vec<u8> {
        (0..len).map(|i| ((i * 37 + 11) & 0xFF) as u8).collect()
    }

    fn make_bgr555_palette(n_colors: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n_colors * 2);
        for i in 0..n_colors {
            let c: u16 = ((i as u16 * 123) & 0x7FFF) | 1;
            out.extend_from_slice(&c.to_le_bytes());
        }
        out
    }

    #[test]
    fn detects_thumb_cpufastset_stage_a_vram_and_palette() {
        let mut rom = vec![0u8; 0x4000];
        // Stub at 0x200: swi #0x0C; bx lr
        rom[0x200..0x202].copy_from_slice(&0xDF0Cu16.to_le_bytes());
        rom[0x202..0x204].copy_from_slice(&0x4770u16.to_le_bytes());

        // Tile data at 0x1000 (256 bytes = 64 words)
        rom[0x1000..0x1100].copy_from_slice(&make_tile_bytes(256));
        // Palette data at 0x1200 (32 bytes = 8 words)
        rom[0x1200..0x1220].copy_from_slice(&make_bgr555_palette(16));

        // Callsite 1 at 0x100:
        // 0x100: ldr r0, [pc, #0x10] -> pool at ((0x104)&~3)+0x10 = 0x114
        // 0x102: ldr r1, [pc, #0x10] -> pool at ((0x106)&~3)+0x10 = 0x114? No, 0x106&~3=0x104 -> +0x14=0x118
        // 0x104: mov r2, #0x40 (64 words = 256 bytes)
        // 0x106: bl 0x200
        rom[0x100..0x102].copy_from_slice(&0x4804u16.to_le_bytes()); // pool 0x114
        rom[0x102..0x104].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x118
        rom[0x104..0x106].copy_from_slice(&0x2240u16.to_le_bytes()); // mov r2, #64
        let bl1 = emit_thumb_bl(0x106, 0x200);
        rom[0x106..0x10A].copy_from_slice(&bl1);
        rom[0x114..0x118].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        rom[0x118..0x11C].copy_from_slice(&0x0600_4000u32.to_le_bytes());

        // Callsite 2 at 0x140 (palette):
        rom[0x140..0x142].copy_from_slice(&0x4804u16.to_le_bytes()); // pool 0x154
        rom[0x142..0x144].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x158
        rom[0x144..0x146].copy_from_slice(&0x2208u16.to_le_bytes()); // mov r2, #8 (32 bytes)
        let bl2 = emit_thumb_bl(0x146, 0x200);
        rom[0x146..0x14A].copy_from_slice(&bl2);
        rom[0x154..0x158].copy_from_slice(&0x0800_1200u32.to_le_bytes());
        rom[0x158..0x15C].copy_from_slice(&0x0500_0000u32.to_le_bytes());

        let hits = scan_ppu_transfers(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, 256);
        assert_eq!(hits[0].target, PpuTargetKind::BgVram);
        assert_eq!(hits[0].mechanism, PpuTransferMechanism::CpuFastSet);
        assert!(!hits[0].is_table_driven);

        assert_eq!(hits[1].offset, 0x1200);
        assert_eq!(hits[1].size, 32);
        assert_eq!(hits[1].target, PpuTargetKind::Palette);
    }

    #[test]
    fn detects_thumb_stage_b_pointer_table() {
        let mut rom = vec![0u8; 0x4000];
        // Stub at 0x200: swi #0x0C; bx lr
        rom[0x200..0x202].copy_from_slice(&0xDF0Cu16.to_le_bytes());
        rom[0x202..0x204].copy_from_slice(&0x4770u16.to_le_bytes());

        // Pointer table at 0x800 with 3 valid entries pointing to 0x1000, 0x1100, 0x1200 + 0 terminator
        rom[0x800..0x804].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        rom[0x804..0x808].copy_from_slice(&0x0800_1100u32.to_le_bytes());
        rom[0x808..0x80C].copy_from_slice(&0x0800_1200u32.to_le_bytes());
        rom[0x80C..0x810].copy_from_slice(&0u32.to_le_bytes());
        for off in [0x1000usize, 0x1100, 0x1200] {
            rom[off..off + 256].copy_from_slice(&make_tile_bytes(256));
        }

        // Callsite at 0x100:
        // 0x100: lsl r0, r4, #2       (0x00A0) -> Scaled(4)
        // 0x102: ldr r1, [pc, #0x10]  (0x4904) -> pool 0x114 = 0x08000800
        // 0x104: ldr r0, [r1, r0]     (0x5808) -> RomTablePtr(0x800, 4, 0)
        // 0x106: ldr r1, [pc, #0x10]  (0x4904) -> pool 0x118 = 0x06010000
        // 0x108: mov r2, #0x40        (0x2240) -> 64 words = 256 bytes
        // 0x10A: bl 0x200
        rom[0x100..0x102].copy_from_slice(&0x00A0u16.to_le_bytes());
        rom[0x102..0x104].copy_from_slice(&0x4904u16.to_le_bytes());
        rom[0x104..0x106].copy_from_slice(&0x5808u16.to_le_bytes());
        rom[0x106..0x108].copy_from_slice(&0x4904u16.to_le_bytes());
        rom[0x108..0x10A].copy_from_slice(&0x2240u16.to_le_bytes());
        let bl = emit_thumb_bl(0x10A, 0x200);
        rom[0x10A..0x10E].copy_from_slice(&bl);
        rom[0x114..0x118].copy_from_slice(&0x0800_0800u32.to_le_bytes());
        rom[0x118..0x11C].copy_from_slice(&0x0601_0000u32.to_le_bytes());

        let hits = scan_ppu_transfers(&rom);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[1].offset, 0x1100);
        assert_eq!(hits[2].offset, 0x1200);
        assert!(hits.iter().all(|h| h.is_table_driven && h.target == PpuTargetKind::ObjVram));
    }

    #[test]
    fn detects_thumb_inline_dma3_and_rejects_fixed_source_and_ascii() {
        let mut rom = vec![0u8; 0x4000];
        // Valid tile data at 0x1000 (128 bytes)
        rom[0x1000..0x1080].copy_from_slice(&make_tile_bytes(128));
        // ASCII prose at 0x1200 (128 bytes) -> must be rejected
        rom[0x1200..0x1280].copy_from_slice(&b"Hello world this is ASCII prose text buffer! ".repeat(3)[..128]);

        // Inline DMA3 at 0x100:
        // 0x100: ldr r3, [pc, #0x14] -> pool 0x118 = 0x040000D4
        // 0x102: ldr r0, [pc, #0x18] -> pool 0x11C = 0x08001000
        // 0x104: ldr r1, [pc, #0x18] -> pool 0x120 = 0x06000000
        // 0x106: ldr r2, [pc, #0x1C] -> pool 0x124 = 0x84000020 (32 words = 128 bytes)
        // 0x108: str r0, [r3, #0]    (0x6018)
        // 0x10A: str r1, [r3, #4]    (0x6059)
        // 0x10C: str r2, [r3, #8]    (0x609A)
        rom[0x100..0x102].copy_from_slice(&0x4B05u16.to_le_bytes()); // pool 0x118
        rom[0x102..0x104].copy_from_slice(&0x4806u16.to_le_bytes()); // pool 0x11C
        rom[0x104..0x106].copy_from_slice(&0x4906u16.to_le_bytes()); // pool 0x120
        rom[0x106..0x108].copy_from_slice(&0x4A07u16.to_le_bytes()); // pool 0x124
        rom[0x108..0x10A].copy_from_slice(&0x6018u16.to_le_bytes());
        rom[0x10A..0x10C].copy_from_slice(&0x6059u16.to_le_bytes());
        rom[0x10C..0x10E].copy_from_slice(&0x609Au16.to_le_bytes());
        rom[0x118..0x11C].copy_from_slice(&0x0400_00D4u32.to_le_bytes());
        rom[0x11C..0x120].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        rom[0x120..0x124].copy_from_slice(&0x0600_0000u32.to_le_bytes());
        rom[0x124..0x128].copy_from_slice(&0x8400_0020u32.to_le_bytes());

        // Fixed-source fill at 0x140 (bit 24 set = 0x85000020) -> must be rejected
        rom[0x140..0x142].copy_from_slice(&0x4B05u16.to_le_bytes());
        rom[0x142..0x144].copy_from_slice(&0x4806u16.to_le_bytes());
        rom[0x144..0x146].copy_from_slice(&0x4906u16.to_le_bytes());
        rom[0x146..0x148].copy_from_slice(&0x4A07u16.to_le_bytes());
        rom[0x148..0x14A].copy_from_slice(&0x6018u16.to_le_bytes());
        rom[0x14A..0x14C].copy_from_slice(&0x6059u16.to_le_bytes());
        rom[0x14C..0x14E].copy_from_slice(&0x609Au16.to_le_bytes());
        rom[0x158..0x15C].copy_from_slice(&0x0400_00D4u32.to_le_bytes());
        rom[0x15C..0x160].copy_from_slice(&0x0800_1200u32.to_le_bytes());
        rom[0x160..0x164].copy_from_slice(&0x0600_2000u32.to_le_bytes());
        rom[0x164..0x168].copy_from_slice(&0x8500_0020u32.to_le_bytes());

        let hits = scan_ppu_transfers(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, 128);
        assert_eq!(hits[0].mechanism, PpuTransferMechanism::Dma3Inline);
    }

    #[test]
    fn detects_two_hop_thumb_wrapper_and_arm_inline_dma3() {
        let mut rom = vec![0u8; 0x4000];
        // SWI 0x0C stub at 0x300: swi #0x0C; bx lr
        rom[0x300..0x302].copy_from_slice(&0xDF0Cu16.to_le_bytes());
        rom[0x302..0x304].copy_from_slice(&0x4770u16.to_le_bytes());

        // 1-hop thin wrapper at 0x240: push {lr} (0xB500); bl 0x300; pop {pc} (0xBD00)
        rom[0x240..0x242].copy_from_slice(&0xB500u16.to_le_bytes());
        let bl_inner = emit_thumb_bl(0x242, 0x300);
        rom[0x242..0x246].copy_from_slice(&bl_inner);
        rom[0x246..0x248].copy_from_slice(&0xBD00u16.to_le_bytes());

        // Tile payloads at 0x1000 (256B) and 0x1400 (128B)
        rom[0x1000..0x1100].copy_from_slice(&make_tile_bytes(256));
        rom[0x1400..0x1480].copy_from_slice(&make_tile_bytes(128));

        // 2-hop Thumb callsite at 0x100 calling wrapper at 0x240
        rom[0x100..0x102].copy_from_slice(&0x4804u16.to_le_bytes()); // pool 0x114
        rom[0x102..0x104].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x118
        rom[0x104..0x106].copy_from_slice(&0x2240u16.to_le_bytes()); // mov r2, #64 (256B)
        let bl_wrap = emit_thumb_bl(0x106, 0x240);
        rom[0x106..0x10A].copy_from_slice(&bl_wrap);
        rom[0x114..0x118].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        rom[0x118..0x11C].copy_from_slice(&0x0600_8000u32.to_le_bytes());

        // ARM inline DMA3 at 0x400:
        // 0x400: ldr r0, [pc, #0x14] -> pool 0x41C = 0x08001400
        // 0x404: ldr r1, [pc, #0x14] -> pool 0x420 = 0x06000000
        // 0x408: ldr r2, [pc, #0x14] -> pool 0x424 = 0x84000020 (128B)
        // 0x40C: str r0, [r4, #0xd4] -> implicit r4 = 0x04000000
        // 0x410: str r1, [r12, #4]   -> implicit r12 = 0x040000D4
        // 0x414: str r2, [r12, #8]   -> trigger!
        rom[0x400..0x404].copy_from_slice(&0xE59F_0014u32.to_le_bytes());
        rom[0x404..0x408].copy_from_slice(&0xE59F_1014u32.to_le_bytes());
        rom[0x408..0x40C].copy_from_slice(&0xE59F_2014u32.to_le_bytes());
        rom[0x40C..0x410].copy_from_slice(&0xE584_00D4u32.to_le_bytes());
        rom[0x410..0x414].copy_from_slice(&0xE58C_1004u32.to_le_bytes());
        rom[0x414..0x418].copy_from_slice(&0xE58C_2008u32.to_le_bytes());
        rom[0x41C..0x420].copy_from_slice(&0x0800_1400u32.to_le_bytes());
        rom[0x420..0x424].copy_from_slice(&0x0600_0000u32.to_le_bytes());
        rom[0x424..0x428].copy_from_slice(&0x8400_0020u32.to_le_bytes());

        let hits = scan_ppu_transfers(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, 256);
        assert_eq!(hits[0].mechanism, PpuTransferMechanism::CpuFastSet);
        assert_eq!(hits[1].offset, 0x1400);
        assert_eq!(hits[1].size, 128);
        assert_eq!(hits[1].mechanism, PpuTransferMechanism::Dma3Inline);
    }

    #[test]
    fn detects_thumb_dma3_wrapper_stmia_inline_swi_and_dma1_fifo() {
        let mut rom = vec![0u8; 0x6000];
        // Payloads
        rom[0x1000..0x1100].copy_from_slice(&make_tile_bytes(256)); // DMA3 wrapper
        rom[0x1200..0x1280].copy_from_slice(&make_tile_bytes(128)); // STMIA inline DMA3
        rom[0x1400..0x1480].copy_from_slice(&make_tile_bytes(128)); // Inline SWI 0x0C
        rom[0x1600..0x1700].copy_from_slice(&make_tile_bytes(256)); // DMA1 -> FIFO_A PCM8

        // 1) Thumb DMA3 wrapper at 0x300: Dma3Copy32(r0=src, r1=dst, r2=bytes)
        // 0x300: push {r4, lr}          (0xB510)
        // 0x302: ldr r3, [pc, #0x10]    (0x4B04) -> pool 0x314 = 0x040000D4
        // 0x304: lsr r2, r2, #2         (0x0892)
        // 0x306: ldr r4, [pc, #0x10]    (0x4C04) -> pool 0x318 = 0x84000000
        // 0x308: orr r2, r4             (0x4322)
        // 0x30A: stmia r3!, {r0,r1,r2}  (0xC307)
        // 0x30C: pop {r4, pc}           (0xBD10)
        rom[0x300..0x302].copy_from_slice(&0xB510u16.to_le_bytes());
        rom[0x302..0x304].copy_from_slice(&0x4B04u16.to_le_bytes());
        rom[0x304..0x306].copy_from_slice(&0x0892u16.to_le_bytes());
        rom[0x306..0x308].copy_from_slice(&0x4C04u16.to_le_bytes());
        rom[0x308..0x30A].copy_from_slice(&0x4322u16.to_le_bytes());
        rom[0x30A..0x30C].copy_from_slice(&0xC307u16.to_le_bytes());
        rom[0x30C..0x30E].copy_from_slice(&0xBD10u16.to_le_bytes());
        rom[0x314..0x318].copy_from_slice(&0x0400_00D4u32.to_le_bytes());
        rom[0x318..0x31C].copy_from_slice(&0x8400_0000u32.to_le_bytes());

        // Callsite at 0x100 calling wrapper at 0x300 with (0x08001000, 0x06000000, 0x100)
        rom[0x100..0x102].copy_from_slice(&0x4804u16.to_le_bytes()); // pool 0x114
        rom[0x102..0x104].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x118
        rom[0x104..0x106].copy_from_slice(&0x2280u16.to_le_bytes()); // mov r2, #0x80
        rom[0x106..0x108].copy_from_slice(&0x0052u16.to_le_bytes()); // lsl r2, r2, #1 -> 0x100
        let bl_wrap = emit_thumb_bl(0x108, 0x300);
        rom[0x108..0x10C].copy_from_slice(&bl_wrap);
        rom[0x114..0x118].copy_from_slice(&0x0800_1000u32.to_le_bytes());
        rom[0x118..0x11C].copy_from_slice(&0x0600_0000u32.to_le_bytes());

        // 2) Inline Thumb STMIA DMA3 at 0x140
        rom[0x140..0x142].copy_from_slice(&0x4B04u16.to_le_bytes()); // pool 0x154 = 0x040000D4
        rom[0x142..0x144].copy_from_slice(&0x4805u16.to_le_bytes()); // pool 0x158 = 0x08001200
        rom[0x144..0x146].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x15C = 0x06010000
        rom[0x146..0x148].copy_from_slice(&0x4A06u16.to_le_bytes()); // pool 0x160 = 0x84000020
        rom[0x148..0x14A].copy_from_slice(&0xC307u16.to_le_bytes()); // stmia r3!, {r0,r1,r2}
        rom[0x154..0x158].copy_from_slice(&0x0400_00D4u32.to_le_bytes());
        rom[0x158..0x15C].copy_from_slice(&0x0800_1200u32.to_le_bytes());
        rom[0x15C..0x160].copy_from_slice(&0x0601_0000u32.to_le_bytes());
        rom[0x160..0x164].copy_from_slice(&0x8400_0020u32.to_le_bytes());

        // 3) Inline non-stub Thumb SWI 0x0C at 0x180 (followed by non-return instructions)
        rom[0x180..0x182].copy_from_slice(&0x4804u16.to_le_bytes()); // pool 0x194 = 0x08001400
        rom[0x182..0x184].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x198 = 0x06004000
        rom[0x184..0x186].copy_from_slice(&0x2220u16.to_le_bytes()); // mov r2, #32 (128B)
        rom[0x186..0x188].copy_from_slice(&0xDF0Cu16.to_le_bytes()); // swi #0x0C (inline!)
        rom[0x188..0x18A].copy_from_slice(&0x2000u16.to_le_bytes()); // mov r0, #0
        rom[0x18A..0x18C].copy_from_slice(&0x2100u16.to_le_bytes()); // mov r1, #0
        rom[0x18C..0x18E].copy_from_slice(&0x2200u16.to_le_bytes()); // mov r2, #0
        rom[0x18E..0x190].copy_from_slice(&0x2300u16.to_le_bytes()); // mov r3, #0
        rom[0x194..0x198].copy_from_slice(&0x0800_1400u32.to_le_bytes());
        rom[0x198..0x19C].copy_from_slice(&0x0600_4000u32.to_le_bytes());

        // 4) Inline Thumb DMA1 -> FIFO_A at 0x1C0
        rom[0x1C0..0x1C2].copy_from_slice(&0x4B04u16.to_le_bytes()); // pool 0x1D4 = 0x040000BC
        rom[0x1C2..0x1C4].copy_from_slice(&0x4805u16.to_le_bytes()); // pool 0x1D8 = 0x08001600
        rom[0x1C4..0x1C6].copy_from_slice(&0x4905u16.to_le_bytes()); // pool 0x1DC = 0x040000A0
        rom[0x1C6..0x1C8].copy_from_slice(&0x4A06u16.to_le_bytes()); // pool 0x1E0 = 0x84000040 (256B)
        rom[0x1C8..0x1CA].copy_from_slice(&0xC307u16.to_le_bytes()); // stmia r3!, {r0,r1,r2}
        rom[0x1D4..0x1D8].copy_from_slice(&0x0400_00BCu32.to_le_bytes());
        rom[0x1D8..0x1DC].copy_from_slice(&0x0800_1600u32.to_le_bytes());
        rom[0x1DC..0x1E0].copy_from_slice(&0x0400_00A0u32.to_le_bytes());
        rom[0x1E0..0x1E4].copy_from_slice(&0x8400_0040u32.to_le_bytes());

        let hits = scan_ppu_transfers(&rom);
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, 256);
        assert_eq!(hits[0].mechanism, PpuTransferMechanism::Dma3Wrapper);
        assert_eq!(hits[1].offset, 0x1200);
        assert_eq!(hits[1].size, 128);
        assert_eq!(hits[1].mechanism, PpuTransferMechanism::Dma3Inline);
        assert_eq!(hits[2].offset, 0x1400);
        assert_eq!(hits[2].size, 128);
        assert_eq!(hits[2].mechanism, PpuTransferMechanism::CpuFastSet);
        assert_eq!(hits[3].offset, 0x1600);
        assert_eq!(hits[3].size, 256);
        assert_eq!(hits[3].target, PpuTargetKind::AudioFifo);
        assert_eq!(hits[3].mechanism, PpuTransferMechanism::Dma12Fifo);
    }
}
