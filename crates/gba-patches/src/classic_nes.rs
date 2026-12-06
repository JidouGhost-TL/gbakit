//! Clean-room Classic NES Series / Famicom Mini (`F***`) anti-piracy unlock & IPS generator.
//!
//! Nintendo's protected Classic NES / Famicom Mini titles pack their emulator runtime
//! into a two-stage compressed boot loader:
//! 1. Stage 1 (GBA BIOS `SWI 0x11` LZ77 -> IWRAM `0x03007400`).
//! 2. Stage 2 (headerless Yaz0-style LZSS -> VRAM `0x06000000..dst_end`).
//!
//! Four anti-piracy / anti-emulation checks live inside unpacked Stage 2 and are
//! matched by four single-pattern signatures (0 multi-matches, 0 false negatives
//! across all protected `F***` releases):
//! - **Check 1** (`check1_rom_mirror`, 1 byte): `$4016` joypad strobe `0x08000000` vs
//!   `0x08300000` 1 MiB ROM-mirror check (`stmeq` -> `stm`). Present on 1 MiB cart titles;
//!   absent on FDS titles.
//! - **Check 2** (`check2_sram`, 2 bytes): `0x0E000000` writable SRAM probe (`bne` -> `b`).
//! - **Check 3** (`check3_eeprom`, 2 bytes): EEPROM block write-verify (`lsrs r5, r0, #16` -> `movs r5, #0`).
//! - **Check 4** (`check4_smc`, 1 byte): ARM7TDMI 3-stage pipeline self-modifying code
//!   check (`mov r1, #0` -> `mov r1, #0xff`).
//!
//! After patching Stage 2 and recompressing with raw Yaz0, if the recompressed stream
//! fits in the original Stage 2 slot it is written in-place (zero-padding any slack).
//! Otherwise, Stage 2 is relocated into free/tail ROM space and reached via a 12-byte
//! boot trampoline branched from `entry + 0x28` (`0x080000F4` on 1 MiB / `0x080000FC`
//! on 4 MiB) without disturbing the literal pool entry `[0x0800011C]`.

use formatkit_core::{Error, Result};
use gba_compress::{decode_lz77, decode_yaz0_raw, encode_yaz0_raw};
use gba_rom::AgbHeader;
use serde::Serialize;

const GBA_ROM_BASE: u32 = 0x0800_0000;
const MAX_STAGE1_UNCOMP: usize = 64 * 1024;
const MAX_STAGE2_UNCOMP: usize = 256 * 1024;
const ARM_POP_R0_PC: u32 = 0xE8BD_8001;
const ARM_LDR_R6_PC_0: u32 = 0xE59F_6000;

/// Check 1: ROM-mirror check on NES `$4016` joypad strobe (40 bytes).
/// Patch at `+39`: `0x08` -> `0xE8` (`stmeq r1!, {r2, lr}` -> `stm r1!, {r2, lr}`).
const PAT1_ROM_MIRROR: [u8; 40] = [
    0x00, 0x06, 0xA0, 0xE1, 0x02, 0x13, 0xA0, 0xE3, 0x20, 0x26, 0xD1, 0xE7, 0x03, 0x16, 0x81, 0xE2,
    0x20, 0xE6, 0xD1, 0xE7, 0x0E, 0x20, 0x32, 0xE0, 0x02, 0x0B, 0x8D, 0xE2, 0x08, 0x10, 0x80, 0xE2,
    0x04, 0x40, 0xB0, 0xE8, 0x04, 0x40, 0xA1, 0x08,
];

/// Check 2: Writable SRAM presence probe at `0x0E000000` (16 bytes).
/// Patch at `+14..+16`: `13 D1` (`bne`) -> `13 E0` (`b`).
const PAT2_SRAM: [u8; 16] = [
    0xE0, 0x26, 0x36, 0x05, 0x00, 0x24, 0x34, 0x70, 0x74, 0x70, 0x30, 0x78, 0x00, 0x28, 0x13, 0xD1,
];

/// Check 3: EEPROM block write-verify anchor (12 bytes).
/// At `+30..+34` must be `00 04 05 0C`; patch `+32..+34`: `05 0C` -> `00 25` (`movs r5, #0`).
const PAT3_EEPROM: [u8; 12] = [
    0x00, 0x04, 0x00, 0x28, 0x07, 0xD1, 0x40, 0x46, 0x31, 0x1C, 0x08, 0x22,
];
const PAT3_EEPROM_TAIL: [u8; 4] = [0x00, 0x04, 0x05, 0x0C];

/// Check 4: ARM7TDMI 3-stage pipeline SMC check (16 bytes).
/// Patch at `+0`: `0x00` -> `0xFF` (`mov r1, #0` -> `mov r1, #0xff`).
const PAT4_SMC: [u8; 16] = [
    0x00, 0x10, 0xA0, 0xE3, 0x08, 0xE0, 0x8F, 0xE2, 0x10, 0x00, 0x1F, 0xE5, 0x00, 0x00, 0x8E, 0xE5,
];

/// Options controlling which Classic NES / Famicom Mini anti-piracy checks are patched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClassicNesUnlockOptions {
    /// When `true`, patch only Check 1 (ROM-mirror joypad strobe) for ROM expansion
    /// while preserving original SRAM, EEPROM, and SMC checks.
    /// Default (`false`) patches all present checks (Checks 1–4).
    pub mirror_only: bool,
}

/// Output artifact kind reported by Classic NES unlock operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ClassicNesOutputKind {
    Rom,
    Ips,
}

/// Structured report describing a Classic NES / Famicom Mini unlock operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassicNesUnlockReport {
    pub game_code: String,
    pub title: String,
    pub protected: bool,
    pub checks_patched: Vec<String>,
    pub stage2_rom_offset: usize,
    pub stage2_orig_comp_size: usize,
    pub stage2_new_comp_size: usize,
    pub relocated_via_trampoline: bool,
    pub output_kind: ClassicNesOutputKind,
}

struct Stage2Layout {
    pop_rom_offset: Option<usize>,
    stage2_rom_offset: usize,
    stage2_orig_comp_size: usize,
    stage2_bytes: Vec<u8>,
}

fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = data.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Find the unique occurrence of `needle` in `haystack`.
/// Returns `Ok(None)` if absent, `Ok(Some(idx))` if unique, or `Err` if multiple matches exist.
fn find_unique(haystack: &[u8], needle: &[u8], label: &str) -> Result<Option<usize>> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return Ok(None);
    }
    let mut found: Option<usize> = None;
    let limit = haystack.len() - needle.len();
    for i in 0..=limit {
        if &haystack[i..i + needle.len()] == needle {
            if found.is_some() {
                return Err(Error::Malformed(format!(
                    "multiple {label} signature matches in Stage 2"
                )));
            }
            found = Some(i);
        }
    }
    Ok(found)
}

/// Locate and decompress the two-stage Classic NES / Famicom Mini Stage 2 payload.
/// Returns `Ok(None)` for ROMs that do not use the two-stage compressed loader
/// (e.g. iQue `FICC` or non-Classic-NES ROMs).
fn unpack_stage2(rom: &[u8]) -> Result<Option<Stage2Layout>> {
    let Some(b0) = read_u32_le(rom, 0) else {
        return Ok(None);
    };
    // Must be an unconditional ARM `b` instruction (`0xEAxxxxxx`).
    if (b0 & 0xFF00_0000) != 0xEA00_0000 {
        return Ok(None);
    }
    let entry = 8usize
        .checked_add(((b0 & 0x00FF_FFFF) as usize) << 2)
        .ok_or_else(|| Error::Malformed("ROM entry branch offset overflow".into()))?;
    let Some(w0) = read_u32_le(rom, entry) else {
        return Ok(None);
    };

    if (w0 & 0xFFFF_FF00) == 0xE28F_5000 {
        // Standard Classic NES / Famicom Mini boot stub (`add r5, pc, #imm`).
        let imm = (w0 & 0xFF) as usize;
        let pool = entry
            .checked_add(8)
            .and_then(|v| v.checked_add(imm))
            .ok_or_else(|| Error::Malformed("Stage 1 literal pool offset overflow".into()))?;
        let Some(r0) = read_u32_le(rom, pool) else {
            return Ok(None);
        };
        let Some(r6) = read_u32_le(rom, pool + 12) else {
            return Ok(None);
        };
        if r0 < GBA_ROM_BASE || r6 < GBA_ROM_BASE {
            return Ok(None);
        }
        let s1_off = (r0 - GBA_ROM_BASE) as usize;
        let s2_off = (r6 - GBA_ROM_BASE) as usize;
        if s1_off >= rom.len() || s2_off >= rom.len() {
            return Ok(None);
        }

        // Verify LZ77 tag byte `0x10` at Stage 1 before decoding.
        if rom[s1_off] != 0x10 {
            return Ok(None);
        }
        let s1 = decode_lz77(&rom[s1_off..], MAX_STAGE1_UNCOMP)?;
        if s1.bytes.len() < 0x54 {
            return Err(Error::Malformed("Stage 1 payload shorter than 0x54 bytes".into()));
        }
        let dst_start = read_u32_le(&s1.bytes, 0x4C)
            .ok_or_else(|| Error::Malformed("missing Stage 1 dst_start".into()))?;
        let dst_end = read_u32_le(&s1.bytes, 0x50)
            .ok_or_else(|| Error::Malformed("missing Stage 1 dst_end".into()))?;
        let s2_uncomp_len = dst_end
            .checked_sub(dst_start)
            .ok_or_else(|| Error::Malformed("Stage 1 dst_end < dst_start".into()))?
            as usize;

        let s2 = decode_yaz0_raw(&rom[s2_off..], s2_uncomp_len, MAX_STAGE2_UNCOMP)?;
        let pop_off = entry
            .checked_add(0x28)
            .filter(|&off| read_u32_le(rom, off) == Some(ARM_POP_R0_PC));

        Ok(Some(Stage2Layout {
            pop_rom_offset: pop_off,
            stage2_rom_offset: s2_off,
            stage2_orig_comp_size: s2.consumed,
            stage2_bytes: s2.bytes,
        }))
    } else if w0 == 0xE28F_0030 {
        // Wave-1 JP `FSOJ` alternate boot stub (unprotected, no anti-piracy checks).
        let s1_off = entry
            .checked_add(0x50)
            .ok_or_else(|| Error::Malformed("FSOJ Stage 1 offset overflow".into()))?;
        let Some(r5) = read_u32_le(rom, entry + 0x4C) else {
            return Ok(None);
        };
        let s2_off = s1_off
            .checked_add(((r5 & 0xFF) as usize) << 4)
            .ok_or_else(|| Error::Malformed("FSOJ Stage 2 offset overflow".into()))?;
        if s1_off >= rom.len() || s2_off >= rom.len() || rom[s1_off] != 0x10 {
            return Ok(None);
        }
        let s1 = decode_lz77(&rom[s1_off..], MAX_STAGE1_UNCOMP)?;
        if s1.bytes.len() < 0x200 {
            return Ok(None);
        }
        let dst_start = read_u32_le(&s1.bytes, 0x1F8)
            .ok_or_else(|| Error::Malformed("missing FSOJ dst_start".into()))?;
        let dst_end = read_u32_le(&s1.bytes, 0x1FC)
            .ok_or_else(|| Error::Malformed("missing FSOJ dst_end".into()))?;
        let s2_uncomp_len = dst_end
            .checked_sub(dst_start)
            .ok_or_else(|| Error::Malformed("FSOJ dst_end < dst_start".into()))?
            as usize;
        let s2 = decode_yaz0_raw(&rom[s2_off..], s2_uncomp_len, MAX_STAGE2_UNCOMP)?;
        Ok(Some(Stage2Layout {
            pop_rom_offset: None,
            stage2_rom_offset: s2_off,
            stage2_orig_comp_size: s2.consumed,
            stage2_bytes: s2.bytes,
        }))
    } else {
        Ok(None)
    }
}

/// Find a 4-byte-aligned placement offset for `[12-byte trampoline | relocated Stage 2]`.
/// Prefers trailing `0xFF`/`0x00` free space (e.g. on expanded ROMs); falls back to the
/// end of the ROM (inside the unverified quadratic filler tail on retail 1 MiB / 4 MiB ROMs).
fn choose_relocation_offset(rom: &[u8], needed: usize, min_after: usize) -> Result<usize> {
    let aligned_needed = (needed + 3) & !3;
    let rom_end = rom.len() & !3;
    if aligned_needed > rom_end || rom_end - aligned_needed < min_after {
        return Err(Error::Malformed(format!(
            "ROM too small ({} bytes) to relocate {aligned_needed}-byte Stage 2 payload",
            rom.len()
        )));
    }

    // Prefer a contiguous trailing 0xFF or 0x00 region if present.
    let mut run_start = rom_end;
    if rom_end > 0 {
        let pad_byte = rom[rom_end - 1];
        if pad_byte == 0xFF || pad_byte == 0x00 {
            while run_start > min_after && rom[run_start - 1] == pad_byte {
                run_start -= 1;
            }
            let aligned_start = (run_start + 3) & !3;
            if rom_end.saturating_sub(aligned_start) >= aligned_needed {
                return Ok(aligned_start);
            }
        }
    }

    // Fall back to placing cleanly at the end of the ROM (inside the unverified quadratic tail).
    Ok(rom_end - aligned_needed)
}

/// Unlock anti-piracy checks in a Classic NES / Famicom Mini (`F***`) GBA ROM.
///
/// Unprotected Wave-1 JP / iQue titles (or ROMs with no matching checks) are returned
/// unchanged with `report.protected == false` and `report.checks_patched.is_empty()`.
pub fn unlock_classic_nes_rom(
    rom: &[u8],
    opts: ClassicNesUnlockOptions,
) -> Result<(Vec<u8>, ClassicNesUnlockReport)> {
    let header = AgbHeader::parse(rom)?;
    let game_code = header.game_code.clone();
    let title = header.title.clone();

    let Some(mut layout) = unpack_stage2(rom)? else {
        return Ok((
            rom.to_vec(),
            ClassicNesUnlockReport {
                game_code,
                title,
                protected: false,
                checks_patched: Vec::new(),
                stage2_rom_offset: 0,
                stage2_orig_comp_size: 0,
                stage2_new_comp_size: 0,
                relocated_via_trampoline: false,
                output_kind: ClassicNesOutputKind::Rom,
            },
        ));
    };

    let idx1 = find_unique(&layout.stage2_bytes, &PAT1_ROM_MIRROR, "Check 1 (ROM mirror)")?;
    let idx2 = find_unique(&layout.stage2_bytes, &PAT2_SRAM, "Check 2 (SRAM)")?;
    let idx3 = find_unique(&layout.stage2_bytes, &PAT3_EEPROM, "Check 3 (EEPROM)")?;
    let idx4 = find_unique(&layout.stage2_bytes, &PAT4_SMC, "Check 4 (SMC)")?;

    let protected = idx1.is_some() || idx2.is_some() || idx3.is_some() || idx4.is_some();
    if !protected {
        return Ok((
            rom.to_vec(),
            ClassicNesUnlockReport {
                game_code,
                title,
                protected: false,
                checks_patched: Vec::new(),
                stage2_rom_offset: layout.stage2_rom_offset,
                stage2_orig_comp_size: layout.stage2_orig_comp_size,
                stage2_new_comp_size: layout.stage2_orig_comp_size,
                relocated_via_trampoline: false,
                output_kind: ClassicNesOutputKind::Rom,
            },
        ));
    }

    let mut checks_patched = Vec::new();

    if let Some(i1) = idx1 {
        layout.stage2_bytes[i1 + 39] = 0xE8;
        checks_patched.push("check1_rom_mirror".to_string());
    }

    if !opts.mirror_only {
        if let Some(i2) = idx2 {
            layout.stage2_bytes[i2 + 14] = 0x13;
            layout.stage2_bytes[i2 + 15] = 0xE0;
            checks_patched.push("check2_sram".to_string());
        }

        if let Some(i3) = idx3 {
            let tail_end = i3
                .checked_add(34)
                .ok_or_else(|| Error::Malformed("Check 3 offset overflow".into()))?;
            let tail = layout
                .stage2_bytes
                .get(i3 + 30..tail_end)
                .ok_or_else(|| Error::Malformed("Check 3 tail truncated in Stage 2".into()))?;
            if tail != PAT3_EEPROM_TAIL {
                return Err(Error::Malformed(format!(
                    "Check 3 tail bytes mismatch at +0x{:x}: expected {:02x?}, found {:02x?}",
                    i3 + 30,
                    PAT3_EEPROM_TAIL,
                    tail
                )));
            }
            layout.stage2_bytes[i3 + 32] = 0x00;
            layout.stage2_bytes[i3 + 33] = 0x25;
            checks_patched.push("check3_eeprom".to_string());
        }

        if let Some(i4) = idx4 {
            layout.stage2_bytes[i4] = 0xFF;
            checks_patched.push("check4_smc".to_string());
        }
    }

    if checks_patched.is_empty() {
        return Ok((
            rom.to_vec(),
            ClassicNesUnlockReport {
                game_code,
                title,
                protected: true,
                checks_patched,
                stage2_rom_offset: layout.stage2_rom_offset,
                stage2_orig_comp_size: layout.stage2_orig_comp_size,
                stage2_new_comp_size: layout.stage2_orig_comp_size,
                relocated_via_trampoline: false,
                output_kind: ClassicNesOutputKind::Rom,
            },
        ));
    }

    let recomp = encode_yaz0_raw(&layout.stage2_bytes);
    let mut out = rom.to_vec();

    let relocated_via_trampoline = if recomp.len() <= layout.stage2_orig_comp_size {
        // Fits in-place: write recompressed Stage 2 and zero-pad any slack.
        let s2_start = layout.stage2_rom_offset;
        let s2_end = s2_start
            .checked_add(layout.stage2_orig_comp_size)
            .ok_or_else(|| Error::Malformed("Stage 2 ROM span overflow".into()))?;
        out[s2_start..s2_start + recomp.len()].copy_from_slice(&recomp);
        out[s2_start + recomp.len()..s2_end].fill(0x00);
        false
    } else {
        // Relocate via 12-byte trampoline branched from `entry + 0x28` (`pop {r0, pc}`).
        // Never touches `[0x0800011C]` (used by runtime to locate the embedded NES ROM).
        let pop_off = layout.pop_rom_offset.ok_or_else(|| {
            Error::Malformed("cannot relocate Stage 2: boot stub pop {r0, pc} not found".into())
        })?;
        let min_after = layout
            .stage2_rom_offset
            .saturating_add(layout.stage2_orig_comp_size);
        let needed = 12usize
            .checked_add(recomp.len())
            .ok_or_else(|| Error::Malformed("relocated Stage 2 size overflow".into()))?;
        let tramp_off = choose_relocation_offset(&out, needed, min_after)?;
        let s2_reloc_off = tramp_off + 12;
        let s2_reloc_addr = GBA_ROM_BASE
            .checked_add(
                u32::try_from(s2_reloc_off)
                    .map_err(|_| Error::Malformed("relocated Stage 2 address overflow".into()))?,
            )
            .ok_or_else(|| Error::Malformed("relocated Stage 2 GBA address overflow".into()))?;

        // Trampoline at `tramp_off`:
        //   +0: ldr r6, [pc, #0]   (0xE59F6000)
        //   +4: pop {r0, pc}       (0xE8BD8001)
        //   +8: .word s2_reloc_addr
        out[tramp_off..tramp_off + 4].copy_from_slice(&ARM_LDR_R6_PC_0.to_le_bytes());
        out[tramp_off + 4..tramp_off + 8].copy_from_slice(&ARM_POP_R0_PC.to_le_bytes());
        out[tramp_off + 8..tramp_off + 12].copy_from_slice(&s2_reloc_addr.to_le_bytes());
        out[s2_reloc_off..s2_reloc_off + recomp.len()].copy_from_slice(&recomp);

        // Branch from `pop_off` (`0x080000F4` on 1 MiB / `0x080000FC` on 4 MiB) -> `tramp_off`.
        let rel_words = (tramp_off as isize - (pop_off as isize + 8)) >> 2;
        let branch_word = 0xEA00_0000u32 | ((rel_words as u32) & 0x00FF_FFFF);
        out[pop_off..pop_off + 4].copy_from_slice(&branch_word.to_le_bytes());
        true
    };

    Ok((
        out,
        ClassicNesUnlockReport {
            game_code,
            title,
            protected: true,
            checks_patched,
            stage2_rom_offset: layout.stage2_rom_offset,
            stage2_orig_comp_size: layout.stage2_orig_comp_size,
            stage2_new_comp_size: recomp.len(),
            relocated_via_trampoline,
            output_kind: ClassicNesOutputKind::Rom,
        },
    ))
}

/// Generate a standard IPS patch that unlocks a Classic NES / Famicom Mini (`F***`) ROM.
pub fn generate_classic_nes_unlock_ips(
    rom: &[u8],
    opts: ClassicNesUnlockOptions,
) -> Result<(Vec<u8>, ClassicNesUnlockReport)> {
    let (patched, mut report) = unlock_classic_nes_rom(rom, opts)?;
    let ips_bytes = formatkit_patch::ips::create(rom, &patched)?;
    report.output_kind = ClassicNesOutputKind::Ips;
    Ok((ips_bytes, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_lz77;
    use gba_rom::compute_header_complement;

    /// Build a synthetic Classic NES ROM containing a valid two-stage boot stub,
    /// LZ77 Stage 1, and Yaz0 Stage 2 with all 4 anti-piracy check anchors.
    fn build_synthetic_classic_nes_rom(include_checks: bool) -> Vec<u8> {
        let mut rom = vec![0xFFu8; 0x10000];
        // Entry branch to 0x080000CC: ((0xCC - 8) >> 2) = 0x31 -> 0xEA000031
        rom[0..4].copy_from_slice(&0xEA00_0031u32.to_le_bytes());
        rom[0x04] = 0x24;
        rom[0xA0..0xAC].copy_from_slice(b"CLASSIC NES ");
        rom[0xAC..0xB0].copy_from_slice(b"FP7E");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);

        // Boot stub at 0xCC:
        //   0xCC: add r5, pc, #0x3C -> pool = 0xCC + 8 + 0x3C = 0x110
        rom[0xCC..0xD0].copy_from_slice(&0xE28F_503Cu32.to_le_bytes());
        //   0xF4 (0xCC + 0x28): pop {r0, pc}
        rom[0xF4..0xF8].copy_from_slice(&ARM_POP_R0_PC.to_le_bytes());

        // Construct Stage 2 uncompressed payload
        let mut s2 = vec![0u8; 0x400];
        if include_checks {
            s2[0x40..0x40 + PAT1_ROM_MIRROR.len()].copy_from_slice(&PAT1_ROM_MIRROR);
            s2[0x100..0x100 + PAT2_SRAM.len()].copy_from_slice(&PAT2_SRAM);
            s2[0x180..0x180 + PAT3_EEPROM.len()].copy_from_slice(&PAT3_EEPROM);
            s2[0x180 + 30..0x180 + 34].copy_from_slice(&PAT3_EEPROM_TAIL);
            s2[0x240..0x240 + PAT4_SMC.len()].copy_from_slice(&PAT4_SMC);
        }
        let s2_comp = encode_yaz0_raw(&s2);

        // Construct Stage 1 (276 bytes) with dst_start = 0x06000000, dst_end = 0x06000000 + s2.len()
        let mut s1 = vec![0u8; 276];
        s1[0x48..0x4C].copy_from_slice(&0x4014u32.to_le_bytes());
        s1[0x4C..0x50].copy_from_slice(&0x0600_0000u32.to_le_bytes());
        s1[0x50..0x54].copy_from_slice(&(0x0600_0000u32 + s2.len() as u32).to_le_bytes());
        s1[0x54..0x58].copy_from_slice(&0x0600_0080u32.to_le_bytes());
        let s1_comp = encode_lz77(&s1).unwrap();

        let s1_off = 0x200usize;
        let s2_off = 0x400usize;
        rom[s1_off..s1_off + s1_comp.len()].copy_from_slice(&s1_comp);
        rom[s2_off..s2_off + s2_comp.len()].copy_from_slice(&s2_comp);

        // Literal pool at 0x110: r0 = 0x08000000 + s1_off, r6 = 0x08000000 + s2_off (at 0x11C)
        rom[0x110..0x114].copy_from_slice(&(GBA_ROM_BASE + s1_off as u32).to_le_bytes());
        rom[0x11C..0x120].copy_from_slice(&(GBA_ROM_BASE + s2_off as u32).to_le_bytes());
        rom
    }

    #[test]
    fn unlock_all_four_checks_and_ips_roundtrip() {
        let rom = build_synthetic_classic_nes_rom(true);
        let (patched, report) =
            unlock_classic_nes_rom(&rom, ClassicNesUnlockOptions::default()).unwrap();
        assert!(report.protected);
        assert_eq!(
            report.checks_patched,
            vec![
                "check1_rom_mirror",
                "check2_sram",
                "check3_eeprom",
                "check4_smc",
            ]
        );
        assert_eq!(report.game_code, "FP7E");
        assert_eq!(report.output_kind, ClassicNesOutputKind::Rom);

        // Verify literal pool [0x11C] was never touched
        assert_eq!(rom[0x11C..0x120], patched[0x11C..0x120]);

        // Verify IPS roundtrip matches direct ROM output byte-for-byte
        let (ips_bytes, ips_report) =
            generate_classic_nes_unlock_ips(&rom, ClassicNesUnlockOptions::default()).unwrap();
        assert_eq!(ips_report.output_kind, ClassicNesOutputKind::Ips);
        let applied = crate::apply_patch_unified(&ips_bytes, &rom).unwrap();
        assert_eq!(applied, patched);

        // Verify patched ROM Stage 2 unpacks cleanly and has 0 remaining unpatched anchors
        let layout = unpack_stage2(&patched).unwrap().unwrap();
        assert_eq!(layout.stage2_bytes[0x40 + 39], 0xE8);
        assert_eq!(&layout.stage2_bytes[0x100 + 14..0x100 + 16], &[0x13, 0xE0]);
        assert_eq!(&layout.stage2_bytes[0x180 + 32..0x180 + 34], &[0x00, 0x25]);
        assert_eq!(layout.stage2_bytes[0x240], 0xFF);
    }

    #[test]
    fn unlock_mirror_only_preserves_other_checks() {
        let rom = build_synthetic_classic_nes_rom(true);
        let (patched, report) =
            unlock_classic_nes_rom(&rom, ClassicNesUnlockOptions { mirror_only: true }).unwrap();
        assert!(report.protected);
        assert_eq!(report.checks_patched, vec!["check1_rom_mirror"]);

        let layout = unpack_stage2(&patched).unwrap().unwrap();
        assert_eq!(layout.stage2_bytes[0x40 + 39], 0xE8);
        assert_eq!(&layout.stage2_bytes[0x100 + 14..0x100 + 16], &[0x13, 0xD1]);
        assert_eq!(&layout.stage2_bytes[0x180 + 32..0x180 + 34], &[0x05, 0x0C]);
        assert_eq!(layout.stage2_bytes[0x240], 0x00);
    }

    #[test]
    fn trampoline_relocation_preserves_literal_pool_0x11c() {
        // Place a 15-byte prefix matching PAT2_SRAM right before PAT2_SRAM (with a different
        // last byte) and same for PAT4_SMC so patching breaks matches and grows compressed size.
        let mut rom = vec![0xFFu8; 0x10000];
        rom[0..4].copy_from_slice(&0xEA00_0031u32.to_le_bytes());
        rom[0x04] = 0x24;
        rom[0xA0..0xAC].copy_from_slice(b"CLASSIC NES ");
        rom[0xAC..0xB0].copy_from_slice(b"FP7E");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
        rom[0xCC..0xD0].copy_from_slice(&0xE28F_503Cu32.to_le_bytes());
        rom[0xF4..0xF8].copy_from_slice(&ARM_POP_R0_PC.to_le_bytes());

        let mut s2 = vec![0u8; 0x200];
        // Decoy copies differing by 1 byte outside the patched region so original compresses tighter
        let mut decoy1 = PAT1_ROM_MIRROR;
        decoy1[0] ^= 0xFF;
        s2[0x10..0x10 + 40].copy_from_slice(&decoy1);
        s2[0x40..0x40 + 40].copy_from_slice(&PAT1_ROM_MIRROR);
        let mut decoy2 = PAT2_SRAM;
        decoy2[0] ^= 0xFF;
        s2[0x80..0x80 + 16].copy_from_slice(&decoy2);
        s2[0xA0..0xA0 + 16].copy_from_slice(&PAT2_SRAM);
        let mut decoy4 = PAT4_SMC;
        decoy4[15] ^= 0xFF;
        s2[0xC0..0xC0 + 16].copy_from_slice(&decoy4);
        s2[0xE0..0xE0 + 16].copy_from_slice(&PAT4_SMC);

        let s2_comp = encode_yaz0_raw(&s2);
        let mut s1 = vec![0u8; 276];
        s1[0x4C..0x50].copy_from_slice(&0x0600_0000u32.to_le_bytes());
        s1[0x50..0x54].copy_from_slice(&(0x0600_0000u32 + s2.len() as u32).to_le_bytes());
        let s1_comp = encode_lz77(&s1).unwrap();

        let s1_off = 0x200usize;
        let s2_off = 0x400usize;
        rom[s1_off..s1_off + s1_comp.len()].copy_from_slice(&s1_comp);
        rom[s2_off..s2_off + s2_comp.len()].copy_from_slice(&s2_comp);
        rom[0x110..0x114].copy_from_slice(&(GBA_ROM_BASE + s1_off as u32).to_le_bytes());
        rom[0x11C..0x120].copy_from_slice(&(GBA_ROM_BASE + s2_off as u32).to_le_bytes());

        let (patched, report) =
            unlock_classic_nes_rom(&rom, ClassicNesUnlockOptions::default()).unwrap();
        assert!(report.relocated_via_trampoline);
        assert!(report.stage2_new_comp_size > report.stage2_orig_comp_size);
        // [0x0800011C] MUST NOT be overwritten!
        assert_eq!(rom[0x11C..0x120], patched[0x11C..0x120]);

        // Decode branch at 0xF4 and follow trampoline
        let br = read_u32_le(&patched, 0xF4).unwrap();
        assert_eq!(br & 0xFF00_0000, 0xEA00_0000);
        let tramp_off = 0xF4 + 8 + (((br & 0x00FF_FFFF) as usize) << 2);
        assert_eq!(read_u32_le(&patched, tramp_off).unwrap(), ARM_LDR_R6_PC_0);
        assert_eq!(read_u32_le(&patched, tramp_off + 4).unwrap(), ARM_POP_R0_PC);
        let new_r6 = read_u32_le(&patched, tramp_off + 8).unwrap();
        let new_s2_off = (new_r6 - GBA_ROM_BASE) as usize;
        assert_eq!(new_s2_off, tramp_off + 12);

        let dec = decode_yaz0_raw(&patched[new_s2_off..], s2.len(), MAX_STAGE2_UNCOMP).unwrap();
        assert_eq!(dec.bytes[0x40 + 39], 0xE8);
        assert_eq!(&dec.bytes[0xA0 + 14..0xA0 + 16], &[0x13, 0xE0]);
        assert_eq!(dec.bytes[0xE0], 0xFF);
    }

    #[test]
    fn unprotected_rom_returns_unchanged() {
        let rom = build_synthetic_classic_nes_rom(false);
        let (patched, report) =
            unlock_classic_nes_rom(&rom, ClassicNesUnlockOptions::default()).unwrap();
        assert!(!report.protected);
        assert!(report.checks_patched.is_empty());
        assert_eq!(patched, rom);

        let (ips_bytes, ips_report) =
            generate_classic_nes_unlock_ips(&rom, ClassicNesUnlockOptions::default()).unwrap();
        assert!(!ips_report.protected);
        let applied = crate::apply_patch_unified(&ips_bytes, &rom).unwrap();
        assert_eq!(applied, rom);
    }
}
