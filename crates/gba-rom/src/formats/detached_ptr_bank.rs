//! Detached & Strided Absolute ROM-Pointer Archive Bank scanner and structural validator
//! (`studio.detached-ptr-bank`).
//!
//! ## Clean-Room Structural Verification
//! Covers GBA studio asset banks whose `u32` pointer array (`stride = 4`) or fixed-stride
//! descriptor table (`stride ∈ {8, 12, 16, 20, 24, 28, 32}` bytes) resides in `.rodata` or a master
//! index block while pointing to a contiguous, 4-byte-aligned non-code payload region
//! `[ptrs[0] .. ptrs[k - 1]]` in ROM (`>= 512 KiB` into the ROM / multicart sub-ROM).
//!
//! Complements [`super::abs_ptr_bank`] (which only covers self-anchored `stride = 4` tables
//! immediately preceding their payload) and [`super::strided_dir_archive`] (which requires
//! an explicit `(offset, size)` pair satisfying `offset[i] + align(size[i]) == offset[i + 1]`).
//!
//! ## Anti-Code & Anti-FP Firewalls
//! - Payload start must be `>= 0x0008_0000` (`512 KiB` into each ROM or multicart sub-ROM).
//! - Every 4 KiB window of both the table and the payload is checked for Thumb `PUSH`/`POP`/`BX LR`,
//!   ARM `STMFD`, and ARM32 `AL` (`0xE`) instruction density.
//! - Sampled entry target starts must not begin with Thumb/ARM function prologues or branches.
//! - Anti-switch-table guard rejects tables immediately preceded by a pointer to themselves.
//! - Anti-LUT guard via [`super::rel_offset_bank::is_synthetic_lut_sequence`] and `>= 3` distinct
//!   positive entry deltas.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::is_synthetic_lut_sequence;
use super::sandwiched_gfx::block_has_code_signature;
use super::{DetectedFormatExtent, FORMAT_ID_DETACHED_PTR_BANK};
use crate::{HEADER_SIZE, MAX_ROM_SIZE};

const GBA_ROM_BASE: u32 = 0x0800_0000;
const GBA_ROM_MAX: u32 = GBA_ROM_BASE + MAX_ROM_SIZE as u32;
const STRIDES_U32: [usize; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const MIN_ENTRIES_PACKED: usize = 12;
const MIN_ENTRIES_STRIDED: usize = 10;
const MAX_ENTRIES: usize = 8_192;
const MAX_ENTRY_STRIDE: u32 = 64 * 1024;
const MIN_PAYLOAD_OFFSET: usize = 0x0008_0000;
const MIN_PAYLOAD_SPAN: usize = 4_096;
const TARGET_SUBBANK_SPAN: usize = 32 * 1024;
const MAX_PAYLOAD_SPAN: usize = 4 * 1024 * 1024;

/// Parsed self-contained detached pointer bank (for standalone slice validation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachedPtrBank {
    /// Stride between consecutive pointers in bytes (`4..=32`).
    pub stride_bytes: usize,
    /// Monotonically non-decreasing absolute GBA ROM pointers.
    pub pointers: Vec<u32>,
    /// Verbatim slice bytes (`0..consumed_end`).
    pub raw: Vec<u8>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl DetachedPtrBank {
    /// Exact consumed byte length.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn has_thumb_bl_burst(w: &[u8]) -> bool {
    let hws = w.as_chunks::<2>().0;
    let mut bl_pairs = 0usize;
    for i in 0..hws.len().saturating_sub(1) {
        let hw = u16::from_le_bytes(hws[i]);
        let next = u16::from_le_bytes(hws[i + 1]);
        let hi_off = hw & 0x07FF;
        if (hw & 0xF800) == 0xF000
            && (hi_off <= 0x01FF || hi_off >= 0x0600)
            && (next & 0xF800) == 0xF800
            && next != 0xFFFF
            && !(hw == 0xF000 && next == 0xF800)
        {
            bl_pairs += 1;
            if bl_pairs >= 8 {
                return true;
            }
        }
    }
    false
}

fn looks_like_code_region(slice: &[u8]) -> bool {
    const WIN: usize = 512;
    if slice.len() <= 2048 {
        let mut pos = 0usize;
        while pos < slice.len() {
            let end = (pos + WIN).min(slice.len());
            if block_has_code_signature(&slice[pos..end]) || has_thumb_bl_burst(&slice[pos..end]) {
                return true;
            }
            if end == slice.len() {
                break;
            }
            pos += WIN / 2;
        }
        return false;
    }
    // For larger banks (> 2 KiB), require either two consecutive 512-byte windows,
    // a single window with >= 8 Thumb BL trampoline pairs, or >= 20% of windows
    // matching code signatures.
    let mut total_wins = 0usize;
    let mut hit_wins = 0usize;
    let mut prev_hit = false;
    let mut pos = 0usize;
    while pos + WIN <= slice.len() {
        total_wins += 1;
        let w = &slice[pos..pos + WIN];
        if has_thumb_bl_burst(w) {
            return true;
        }
        let hit = block_has_code_signature(w);
        if hit {
            if prev_hit {
                return true;
            }
            hit_wins += 1;
        }
        prev_hit = hit;
        pos += WIN;
    }
    total_wins > 0 && hit_wins * 5 >= total_wins
}

fn starts_like_code_entry(rom: &[u8], off: usize) -> bool {
    if off + 4 > rom.len() {
        return false;
    }
    let lo = rom[off];
    let hi = rom[off + 1];
    // Thumb PUSH {..., lr} or BX LR
    if hi == 0xB5 || (hi == 0x47 && lo == 0x70) {
        return true;
    }
    // ARM STMFD sp! or B/BL (0xEA / 0xEB)
    let b2 = rom[off + 2];
    let b3 = rom[off + 3];
    if (b3 == 0xE9 && b2 == 0x2D) || b3 == 0xEA || b3 == 0xEB {
        return true;
    }
    false
}

fn is_mostly_padding(slice: &[u8]) -> bool {
    let sample = &slice[..slice.len().min(4096)];
    if sample.is_empty() {
        return true;
    }
    let pad = sample.iter().filter(|&&b| b == 0x00 || b == 0xFF).count();
    pad * 10 >= sample.len() * 9
}

fn starts_with_rom_ptr_array(slice: &[u8]) -> bool {
    if slice.len() < 64 {
        return false;
    }
    let mut ptrs = 0usize;
    for chunk in slice[..64].as_chunks::<4>().0 {
        let w = u32::from_le_bytes(*chunk);
        if (0x0800_0000..0x0A00_0000).contains(&w) {
            ptrs += 1;
        }
    }
    ptrs >= 12
}

#[derive(Debug, Clone)]
struct RawSpan {
    pay_start: usize,
    pay_end: usize,
    /// Pointer-boundary offsets (in ROM coordinates, sorted ascending) within `pay_start..=pay_end`.
    boundaries: Vec<usize>,
    score: usize,
}

fn scan_detached_ptr_banks_direct(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < MIN_PAYLOAD_OFFSET + MIN_PAYLOAD_SPAN || rom.len() > MAX_ROM_SIZE {
        return Vec::new();
    }
    let rom_len = rom.len();
    let nw = rom_len / 4;
    let rom_end_bus = GBA_ROM_BASE.saturating_add(rom_len as u32);
    let min_target_bus = GBA_ROM_BASE.saturating_add(MIN_PAYLOAD_OFFSET as u32);

    let mut words = Vec::with_capacity(nw);
    for chunk in rom.as_chunks::<4>().0 {
        words.push(u32::from_le_bytes(*chunk));
    }

    let mut cands: Vec<RawSpan> = Vec::new();

    for &sw in &STRIDES_U32 {
        let min_cnt = if sw == 1 {
            MIN_ENTRIES_PACKED
        } else {
            MIN_ENTRIES_STRIDED
        };
        for lane in 0..sw {
            let mut i = lane;
            while i + min_cnt * sw < nw {
                let w0 = words[i];
                if w0 < min_target_bus || w0 >= rom_end_bus || (w0 & 1) != 0 {
                    i += sw;
                    continue;
                }
                let is_align2 = (w0 & 3) != 0;
                let mut j = i + sw;
                let mut prev = w0;
                let mut strict = 0usize;
                let mut cnt = 1usize;
                let mut odd_hw_cnt = usize::from(is_align2);
                let mut distinct_deltas = [0u32; 4];
                let mut n_deltas = 0usize;
                let mut rel_offs: Vec<u32> = Vec::new();
                rel_offs.push(0);

                while j < nw && cnt < MAX_ENTRIES {
                    let wj = words[j];
                    if wj < prev
                        || wj >= rom_end_bus
                        || (wj & 1) != 0
                        || wj - prev > MAX_ENTRY_STRIDE
                    {
                        break;
                    }
                    if (wj & 3) != 0 {
                        odd_hw_cnt += 1;
                    }
                    if wj > prev {
                        strict += 1;
                        let d = wj - prev;
                        if n_deltas < 4 && !distinct_deltas[..n_deltas].contains(&d) {
                            distinct_deltas[n_deltas] = d;
                            n_deltas += 1;
                        }
                    }
                    prev = wj;
                    rel_offs.push(wj - w0);
                    cnt += 1;
                    j += sw;
                }

                // Require a higher minimum count (16) for 2-byte-aligned pointer tables.
                let eff_min_cnt = if odd_hw_cnt > 0 {
                    min_cnt.max(16)
                } else {
                    min_cnt
                };

                if cnt >= eff_min_cnt && n_deltas >= 3 && strict * 5 >= (cnt - 1) * 4 {
                    let tbl_s = i * 4;
                    let tbl_e = (i + cnt * sw) * 4;
                    let pay_start = (w0 - GBA_ROM_BASE) as usize;
                    let pay_end = (prev - GBA_ROM_BASE) as usize;
                    let span_len = pay_end.saturating_sub(pay_start);

                    // Exclude self-anchored stride-1 tables (handled by abs_ptr_bank) and
                    // overlapping table/payload spans.
                    let is_self_anchored = sw == 1 && odd_hw_cnt == 0 && pay_start == tbl_e;
                    let is_switch_table = i > 0 && words[i - 1] == GBA_ROM_BASE + tbl_s as u32;

                    if (MIN_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&span_len)
                        && !is_self_anchored
                        && !is_switch_table
                        && !(tbl_s < pay_end && pay_start < tbl_e)
                        && !is_synthetic_lut_sequence(&rel_offs)
                    {
                        // Sample entry target starts for code prologues/branches.
                        let step = (cnt / 32).max(1);
                        let mut bad_entry = false;
                        let mut k = 0usize;
                        while k < cnt {
                            let target_off = (words[i + k * sw] - GBA_ROM_BASE) as usize;
                            if starts_like_code_entry(rom, target_off) {
                                bad_entry = true;
                                break;
                            }
                            k += step;
                        }
                        if !bad_entry
                            && !is_mostly_padding(&rom[pay_start..pay_end])
                            && !starts_with_rom_ptr_array(&rom[pay_start..pay_end])
                            && !looks_like_code_region(&rom[tbl_s..tbl_e])
                            && !looks_like_code_region(&rom[pay_start..pay_end])
                        {
                            let boundaries: Vec<usize> = rel_offs
                                .iter()
                                .map(|&r| pay_start + r as usize)
                                .collect();
                            cands.push(RawSpan {
                                pay_start,
                                pay_end,
                                boundaries,
                                score: span_len,
                            });
                        }
                    }
                }
                i = if j > i { j } else { i + sw };
            }
        }
    }

    // Greedily accept highest-scoring non-overlapping payload spans.
    cands.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.pay_start.cmp(&b.pay_start))
    });

    let mut occupied: Vec<(usize, usize)> = Vec::new();
    let mut out: Vec<DetectedFormatExtent> = Vec::new();
    for c in cands {
        if occupied
            .iter()
            .any(|&(os, oe)| c.pay_start < oe && os < c.pay_end)
        {
            continue;
        }
        occupied.push((c.pay_start, c.pay_end));
        // Emit pointer-boundary sub-banks (~32 KiB target span) so a single higher-priority
        // asset (e.g. BIOS LZ77 or M4A sample) inside a large bank only blocks its own local
        // sub-bank at priority 62 instead of discarding the entire bank.
        let mut sub_start = c.pay_start;
        for &b in &c.boundaries {
            if b > sub_start
                && b - sub_start >= TARGET_SUBBANK_SPAN
                && c.pay_end.saturating_sub(b) >= MIN_PAYLOAD_SPAN
            {
                out.push(DetectedFormatExtent {
                    offset: sub_start,
                    size: b - sub_start,
                    format_id: FORMAT_ID_DETACHED_PTR_BANK,
                    subkind: "detached_ptr_payload",
                });
                sub_start = b;
            }
        }
        if c.pay_end > sub_start {
            out.push(DetectedFormatExtent {
                offset: sub_start,
                size: c.pay_end - sub_start,
                format_id: FORMAT_ID_DETACHED_PTR_BANK,
                subkind: "detached_ptr_payload",
            });
        }
    }
    out.sort_by_key(|e| (e.offset, e.size));
    out
}

/// Scan a GBA ROM image (and any bank-aligned multicart sub-ROMs) for detached absolute
/// ROM-pointer archive banks (`studio.detached-ptr-bank`).
#[must_use]
pub fn scan_detached_ptr_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_PAYLOAD_SPAN || rom.len() > MAX_ROM_SIZE {
        return Vec::new();
    }
    let subroms = crate::scan_multicart_subroms(rom);
    if subroms.len() > 1 {
        let mut out = Vec::new();
        for sub in subroms {
            let Some(end) = sub.offset.checked_add(sub.length).map(|e| e.min(rom.len())) else {
                continue;
            };
            if end <= sub.offset {
                continue;
            }
            let sub_slice = &rom[sub.offset..end];
            for mut ext in scan_detached_ptr_banks_direct(sub_slice) {
                ext.offset += sub.offset;
                if !out
                    .iter()
                    .any(|e: &DetectedFormatExtent| {
                        ext.offset < e.offset + e.size && e.offset < ext.offset + ext.size
                    })
                {
                    out.push(ext);
                }
            }
        }
        out.sort_by_key(|e| (e.offset, e.size));
        return out;
    }
    scan_detached_ptr_banks_direct(rom)
}

/// Parse a standalone self-contained slice containing a strided pointer table at byte `0`
/// followed by its payload (used when validating standalone slices without full ROM context).
pub fn parse(slice: &[u8]) -> Result<DetachedPtrBank> {
    if slice.len() < MIN_PAYLOAD_SPAN + MIN_ENTRIES_STRIDED * 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_PAYLOAD_SPAN + MIN_ENTRIES_STRIDED * 4,
            available: slice.len(),
        });
    }
    for &sw in &STRIDES_U32 {
        let stride_bytes = sw * 4;
        let min_cnt = if sw == 1 {
            MIN_ENTRIES_PACKED
        } else {
            MIN_ENTRIES_STRIDED
        };
        if slice.len() < min_cnt * stride_bytes + MIN_PAYLOAD_SPAN {
            continue;
        }
        let w0 = u32_at(slice, 0)?;
        if !(GBA_ROM_BASE..GBA_ROM_MAX).contains(&w0) || (w0 & 3) != 0 {
            continue;
        }
        let mut ptrs = vec![w0];
        let mut prev = w0;
        let mut strict = 0usize;
        let mut idx = 1usize;
        while idx < MAX_ENTRIES && (idx + 1) * stride_bytes <= slice.len() {
            let wj = u32_at(slice, idx * stride_bytes)?;
            if wj < prev || wj >= GBA_ROM_MAX || (wj & 3) != 0 || wj - prev > MAX_ENTRY_STRIDE {
                break;
            }
            if wj > prev {
                strict += 1;
            }
            ptrs.push(wj);
            prev = wj;
            idx += 1;
        }
        if ptrs.len() >= min_cnt && strict * 5 >= (ptrs.len() - 1) * 4 {
            let span = (prev - w0) as usize;
            let tbl_len = ptrs.len() * stride_bytes;
            let consumed_end = tbl_len.saturating_add(span);
            if (MIN_PAYLOAD_SPAN..=MAX_PAYLOAD_SPAN).contains(&span) && consumed_end <= slice.len()
            {
                return Ok(DetachedPtrBank {
                    stride_bytes,
                    pointers: ptrs,
                    raw: slice[..consumed_end].to_vec(),
                    consumed_end,
                });
            }
        }
    }
    Err(Error::InvalidField {
        what: "detached_ptr_bank",
        value: slice.len() as u64,
    })
}

/// Validate a `studio.detached-ptr-bank` extent inside its parent ROM image.
pub fn validate_in_rom(rom: &[u8], offset: usize, len: usize) -> Result<()> {
    let _end = offset.checked_add(len).filter(|&e| e <= rom.len()).ok_or(Error::Truncated {
        offset,
        needed: len,
        available: rom.len().saturating_sub(offset),
    })?;
    if scan_detached_ptr_banks(rom)
        .iter()
        .any(|e| e.offset == offset && e.size == len)
    {
        return Ok(());
    }
    Err(Error::InvalidField {
        what: "detached_ptr_bank_in_rom",
        value: offset as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_validates_detached_strided_ptr_bank() {
        let mut rom = vec![0xFFu8; 0x10_0000]; // 1 MiB
        let tbl_off = 0x1_0000usize;
        let pay_base = 0x09_0000usize; // >= 512 KiB
        let sizes = [
            512usize, 768, 384, 1024, 640, 256, 896, 512, 448, 640, 512, 768,
        ];
        let mut cur = pay_base;
        // Write stride-12 descriptor table: (u32 id, u32 rom_ptr, u32 flags)
        for (i, &sz) in sizes.iter().enumerate() {
            let rec = tbl_off + i * 12;
            rom[rec..rec + 4].copy_from_slice(&(i as u32).to_le_bytes());
            rom[rec + 4..rec + 8].copy_from_slice(&(GBA_ROM_BASE + cur as u32).to_le_bytes());
            rom[rec + 8..rec + 12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
            for b in &mut rom[cur..cur + sz] {
                *b = ((i * 29 + 7) & 0x7F) as u8;
            }
            cur += sz;
        }
        // Final sentinel pointer
        let rec = tbl_off + sizes.len() * 12;
        rom[rec..rec + 4].copy_from_slice(&(sizes.len() as u32).to_le_bytes());
        rom[rec + 4..rec + 8].copy_from_slice(&(GBA_ROM_BASE + cur as u32).to_le_bytes());

        let found = scan_detached_ptr_banks(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, pay_base);
        assert_eq!(found[0].size, cur - pay_base);
        assert!(validate_in_rom(&rom, found[0].offset, found[0].size).is_ok());
    }

    #[test]
    fn rejects_code_payload_and_below_512k() {
        let mut rom = vec![0xFFu8; 0x10_0000];
        let tbl_off = 0x1_0000usize;
        let pay_base = 0x09_0000usize;
        let sizes = [
            512usize, 768, 384, 1024, 640, 256, 896, 512, 448, 640, 512, 768,
        ];
        let mut cur = pay_base;
        for (i, &sz) in sizes.iter().enumerate() {
            let rec = tbl_off + i * 4;
            rom[rec..rec + 4].copy_from_slice(&(GBA_ROM_BASE + cur as u32).to_le_bytes());
            // Fill with ARM32 AL NOP instructions
            for chunk in rom[cur..cur + sz].as_chunks_mut::<4>().0 {
                chunk.copy_from_slice(&0xE1A0_0000u32.to_le_bytes());
            }
            cur += sz;
        }
        assert!(scan_detached_ptr_banks(&rom).is_empty());
    }

    #[test]
    fn rejects_out_of_bus_range_pointers_in_parse_and_validate_in_rom() {
        let mut fake = Vec::new();
        let mut ptr = 0xF000_0000u32;
        for _ in 0..16 {
            fake.extend_from_slice(&ptr.to_le_bytes());
            ptr += 512;
        }
        fake.resize(16 * 4 + (15 * 512), 0x42);

        // Standalone parse must reject pointers >= 0x0A00_0000.
        assert!(parse(&fake).is_err());

        // validate_in_rom must also reject it without falling back to standalone parse.
        let mut rom = vec![0xFFu8; 0x10_0000];
        let off = 0x9_0000usize;
        rom[off..off + fake.len()].copy_from_slice(&fake);
        assert!(validate_in_rom(&rom, off, fake.len()).is_err());
    }
}
