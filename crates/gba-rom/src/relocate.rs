//! Canonical GBA ROM free-space discovery and ROM bus pointer relocation primitives.

#![deny(unsafe_code)]

use formatkit_core::{Error, Result};
use formatkit_layout::free_space::{
    find_free_space as fk_find_free_space,
    find_free_space_prefer_ff as fk_find_free_space_prefer_ff, FreeSpaceQuery,
};
use serde::{Deserialize, Serialize};

use crate::{rom_offset_to_bus, HEADER_SIZE, MAX_ROM_SIZE};

/// Minimum safe ROM offset when falling back to `0x00`-filled free space.
///
/// The region `0xC0..0x200` often contains zero-initialized boot/header tables,
/// so `0x00` free-space searches must start at or past `0x200`.
pub const SAFE_ZERO_FREE_SPACE_START: usize = 0x200;

fn align_up_checked(value: usize, align: usize) -> Option<usize> {
    if align <= 1 {
        return Some(value);
    }
    let rem = value % align;
    if rem == 0 {
        Some(value)
    } else {
        value.checked_add(align - rem)
    }
}

/// Find a contiguous run of `needed_len` bytes matching any fill byte in `fill_bytes`
/// (searched in the order given), aligned to `alignment`, starting at or after
/// `start_offset`, clamped to [`MAX_ROM_SIZE`], and avoiding `exclude_range`.
///
/// Returns `None` if `needed_len == 0`, if arithmetic would overflow, or if no
/// suitable region exists within `rom.len().min(MAX_ROM_SIZE)`.
pub fn find_free_space(
    rom: &[u8],
    needed_len: usize,
    alignment: usize,
    start_offset: usize,
    fill_bytes: &[u8],
    exclude_range: Option<(usize, usize)>,
) -> Option<usize> {
    if needed_len == 0 {
        return None;
    }
    let limit = rom.len().min(MAX_ROM_SIZE);
    if limit < needed_len {
        return None;
    }
    let align = alignment.max(1);
    let base_start = align_up_checked(start_offset, align)?;
    if base_start.checked_add(needed_len).is_none_or(|end| end > limit) {
        return None;
    }

    let windows: [(usize, usize); 2] = match exclude_range {
        None => [(base_start, limit), (0, 0)],
        Some((ex_start, ex_end)) => {
            let before_end = ex_start.min(limit);
            let after_start = ex_end.max(base_start).min(limit);
            [(base_start, before_end), (after_start, limit)]
        }
    };

    for &fill in fill_bytes {
        for &(win_start, win_end) in &windows {
            if win_end.saturating_sub(win_start) < needed_len {
                continue;
            }
            let query = FreeSpaceQuery::new(needed_len)
                .with_fill_byte(fill)
                .with_alignment(align)
                .with_range(win_start, win_end);
            if let Ok(Some(range)) = fk_find_free_space(rom, query) {
                return Some(range.start);
            }
        }
    }
    None
}

/// Find free space in `rom`, preferring erased NOR Flash (`0xFF`) starting at
/// `start_offset.max(HEADER_SIZE)` before falling back to `0x00` starting at
/// `start_offset.max(SAFE_ZERO_FREE_SPACE_START)`.
pub fn find_free_space_prefer_ff(
    rom: &[u8],
    needed_len: usize,
    alignment: usize,
    start_offset: usize,
    exclude_range: Option<(usize, usize)>,
) -> Option<usize> {
    if exclude_range.is_none() && start_offset >= SAFE_ZERO_FREE_SPACE_START && needed_len > 0 {
        let limit = rom.len().min(MAX_ROM_SIZE);
        let align = alignment.max(1);
        let base_start = align_up_checked(start_offset, align)?;
        if base_start.checked_add(needed_len).is_some_and(|end| end <= limit) {
            let query = FreeSpaceQuery::new(needed_len)
                .with_alignment(align)
                .with_range(base_start, limit);
            return fk_find_free_space_prefer_ff(rom, query)
                .ok()
                .flatten()
                .map(|r| r.start);
        }
        return None;
    }
    find_free_space(
        rom,
        needed_len,
        alignment,
        start_offset.max(HEADER_SIZE),
        &[0xFF],
        exclude_range,
    )
    .or_else(|| {
        find_free_space(
            rom,
            needed_len,
            alignment,
            start_offset.max(SAFE_ZERO_FREE_SPACE_START),
            &[0x00],
            exclude_range,
        )
    })
}

/// Rewrite all 4-byte-aligned Wait State 0 ROM bus pointers (`0x08xxxxxx`)
/// from `old_offset` to `new_offset` across `HEADER_SIZE..rom.len().min(MAX_ROM_SIZE)`,
/// skipping any 4-byte word overlapping `skip_range`.
///
/// Validates both `old_offset` and `new_offset` via [`rom_offset_to_bus`] before
/// mutating `rom`. Returns the sorted list of ROM byte offsets that were patched.
pub fn patch_rom_pointers(
    rom: &mut [u8],
    old_offset: usize,
    new_offset: usize,
    skip_range: Option<(usize, usize)>,
) -> Result<Vec<usize>> {
    let old_bus = rom_offset_to_bus(old_offset).ok_or(Error::InvalidField {
        what: "old_rom_offset",
        value: old_offset as u64,
    })?;
    let new_bus = rom_offset_to_bus(new_offset).ok_or(Error::InvalidField {
        what: "new_rom_offset",
        value: new_offset as u64,
    })?;

    let old_bytes = old_bus.to_le_bytes();
    let new_bytes = new_bus.to_le_bytes();
    let mut patched = Vec::new();

    let scan_end = rom.len().min(MAX_ROM_SIZE) & !3;
    let mut pos = HEADER_SIZE;
    while pos < scan_end {
        if let Some((skip_start, skip_end)) = skip_range {
            if pos < skip_end && pos + 4 > skip_start {
                let Some(next) = align_up_checked(skip_end, 4) else {
                    break;
                };
                pos = next.max(pos + 4);
                continue;
            }
        }
        if rom[pos..pos + 4] == old_bytes {
            rom[pos..pos + 4].copy_from_slice(&new_bytes);
            patched.push(pos);
        }
        pos += 4;
    }
    Ok(patched)
}

fn overlaps_any(pos: usize, len: usize, ranges: &[(usize, usize)]) -> Option<usize> {
    let end = pos.checked_add(len)?;
    for &(s, e) in ranges {
        if pos < e && end > s {
            return Some(e);
        }
    }
    None
}

/// Options controlling safe capacity-checked extent replacement and relocation in a GBA ROM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtentReplaceOptions {
    /// Fill byte written to slack bytes when `new_bytes.len() < original_capacity`,
    /// or to the vacated old slot when `clear_old_slot_on_relocate` is `true`.
    pub pad_byte: u8,
    /// When `true`, relocate overflowing payloads to `0xFF` (then `0x00`) free space
    /// and rewrite 4-byte-aligned `0x08xxxxxx` ROM bus pointers.
    pub allow_relocate: bool,
    /// Alignment (in bytes) for relocated payloads (minimum `4`).
    pub relocate_alignment: usize,
    /// Minimum ROM offset to begin scanning for free space (default: `0x200`).
    pub free_space_start: usize,
    /// When `true` and relocated, overwrite the vacated old slot with `pad_byte`.
    pub clear_old_slot_on_relocate: bool,
    /// When `true` and relocated, return an error (without mutating `rom`) if zero
    /// ROM pointers were patched.
    #[serde(default)]
    pub require_patched_pointers: bool,
    /// Optional explicit list of 4-byte-aligned ROM byte offsets to patch on relocation
    /// instead of scanning the entire ROM.
    #[serde(default)]
    pub explicit_pointer_offsets: Option<Vec<usize>>,
}

impl Default for ExtentReplaceOptions {
    fn default() -> Self {
        Self {
            pad_byte: 0xFF,
            allow_relocate: false,
            relocate_alignment: 4,
            free_space_start: SAFE_ZERO_FREE_SPACE_START,
            clear_old_slot_on_relocate: true,
            require_patched_pointers: false,
            explicit_pointer_offsets: None,
        }
    }
}

/// Structured report describing a completed surgical ROM extent replacement or relocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtentReplaceReport {
    pub original_offset: usize,
    pub written_offset: usize,
    pub written_bus_address: u32,
    pub original_capacity: usize,
    pub written_bytes: usize,
    pub slack_bytes: usize,
    pub relocated: bool,
    pub patched_pointers: usize,
    pub patched_pointer_offsets: Vec<usize>,
}

/// Surgically write a rebuilt format/container payload into a GBA ROM image.
///
/// - If `new_bytes.len() <= original_capacity`, writes in-place and pads any slack bytes with
///   `options.pad_byte`.
/// - If `new_bytes.len() > original_capacity` and `options.allow_relocate` is `true`, locates
///   aligned free space via [`find_free_space_prefer_ff`], writes `new_bytes` there, optionally
///   clears the vacated slot, and rewrites all 4-byte-aligned Wait State 0 ROM bus pointers
///   (`0x08xxxxxx`) via [`patch_rom_pointers`].
/// - Never modifies the 192-byte AGB cartridge header (`0x00..0xC0`) or grows `rom.len()`.
pub fn replace_extent_in_rom(
    rom: &mut [u8],
    rom_offset: usize,
    original_capacity: usize,
    new_bytes: &[u8],
    options: ExtentReplaceOptions,
) -> Result<ExtentReplaceReport> {
    let limit = rom.len().min(MAX_ROM_SIZE);
    if rom_offset < HEADER_SIZE || rom_offset >= limit {
        return Err(Error::InvalidField {
            what: "extent_rom_offset",
            value: rom_offset as u64,
        });
    }
    let old_end = rom_offset
        .checked_add(original_capacity)
        .ok_or(Error::InvalidField {
            what: "extent_original_capacity",
            value: original_capacity as u64,
        })?;
    if old_end > limit {
        return Err(Error::Truncated {
            offset: rom_offset,
            needed: original_capacity,
            available: limit.saturating_sub(rom_offset),
        });
    }

    if new_bytes.len() <= original_capacity {
        let written_bus_address =
            rom_offset_to_bus(rom_offset).ok_or(Error::InvalidField {
                what: "extent_rom_offset",
                value: rom_offset as u64,
            })?;
        rom[rom_offset..rom_offset + new_bytes.len()].copy_from_slice(new_bytes);
        let slack_bytes = original_capacity - new_bytes.len();
        if slack_bytes > 0 {
            rom[rom_offset + new_bytes.len()..old_end].fill(options.pad_byte);
        }
        return Ok(ExtentReplaceReport {
            original_offset: rom_offset,
            written_offset: rom_offset,
            written_bus_address,
            original_capacity,
            written_bytes: new_bytes.len(),
            slack_bytes,
            relocated: false,
            patched_pointers: 0,
            patched_pointer_offsets: Vec::new(),
        });
    }

    if !options.allow_relocate {
        return Err(Error::InvalidField {
            what: "extent_capacity_overflow",
            value: new_bytes.len() as u64,
        });
    }

    let align = options.relocate_alignment.max(4);
    let new_offset = find_free_space_prefer_ff(
        rom,
        new_bytes.len(),
        align,
        options.free_space_start,
        Some((rom_offset, old_end)),
    )
    .ok_or(Error::InvalidField {
        what: "relocate_free_space_unavailable",
        value: new_bytes.len() as u64,
    })?;
    let old_bus = rom_offset_to_bus(rom_offset).ok_or(Error::InvalidField {
        what: "extent_rom_offset",
        value: rom_offset as u64,
    })?;
    let written_bus_address =
        rom_offset_to_bus(new_offset).ok_or(Error::InvalidField {
            what: "relocated_rom_offset",
            value: new_offset as u64,
        })?;

    let new_end = new_offset + new_bytes.len();
    let old_bus_bytes = old_bus.to_le_bytes();
    let new_bus_bytes = written_bus_address.to_le_bytes();
    // Always exclude both the new slot and the old slot so self-pointers inside the old slot
    // are never mutated when `!clear_old_slot_on_relocate`.
    let skip_ranges = [(rom_offset, old_end), (new_offset, new_end)];

    let patched_pointer_offsets = if let Some(mut explicit) = options.explicit_pointer_offsets {
        explicit.sort_unstable();
        explicit.dedup();
        for &off in &explicit {
            if off < HEADER_SIZE
                || (off & 3) != 0
                || off.checked_add(4).is_none_or(|e| e > limit)
            {
                return Err(Error::InvalidField {
                    what: "explicit_pointer_offset",
                    value: off as u64,
                });
            }
            if overlaps_any(off, 4, &skip_ranges).is_some() {
                return Err(Error::InvalidField {
                    what: "explicit_pointer_offset_in_excluded_range",
                    value: off as u64,
                });
            }
            if rom[off..off + 4] != old_bus_bytes {
                return Err(Error::InvalidField {
                    what: "explicit_pointer_mismatch",
                    value: off as u64,
                });
            }
        }
        explicit
    } else {
        let mut matched = Vec::new();
        let scan_end = limit & !3;
        let mut pos = HEADER_SIZE;
        while pos < scan_end {
            if let Some(skip_end) = overlaps_any(pos, 4, &skip_ranges) {
                let Some(next) = align_up_checked(skip_end, 4) else {
                    break;
                };
                pos = next.max(pos + 4);
                continue;
            }
            if rom[pos..pos + 4] == old_bus_bytes {
                matched.push(pos);
            }
            pos += 4;
        }
        matched
    };

    if options.require_patched_pointers && patched_pointer_offsets.is_empty() {
        return Err(Error::InvalidField {
            what: "relocate_no_pointers_patched",
            value: rom_offset as u64,
        });
    }

    rom[new_offset..new_end].copy_from_slice(new_bytes);
    if options.clear_old_slot_on_relocate && original_capacity > 0 {
        rom[rom_offset..old_end].fill(options.pad_byte);
    }
    for &off in &patched_pointer_offsets {
        rom[off..off + 4].copy_from_slice(&new_bus_bytes);
    }

    Ok(ExtentReplaceReport {
        original_offset: rom_offset,
        written_offset: new_offset,
        written_bus_address,
        original_capacity,
        written_bytes: new_bytes.len(),
        slack_bytes: 0,
        relocated: true,
        patched_pointers: patched_pointer_offsets.len(),
        patched_pointer_offsets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_free_space_handles_zero_len_zero_align_and_overflow() {
        let rom = vec![0xFFu8; 0x400];
        assert_eq!(find_free_space(&rom, 0, 4, 0x200, &[0xFF], None), None);
        // alignment == 0 treated as 1
        assert_eq!(
            find_free_space(&rom, 16, 0, 0x201, &[0xFF], None),
            Some(0x201)
        );
        // Overflow in start_offset / align_up / needed_len must return None, never panic or loop
        assert_eq!(
            find_free_space(&rom, 16, 4, usize::MAX, &[0xFF], None),
            None
        );
        assert_eq!(
            find_free_space(&rom, 16, 4, usize::MAX - 2, &[0xFF], None),
            None
        );
        assert_eq!(
            find_free_space(&rom, 16, usize::MAX, 0x201, &[0xFF], None),
            None
        );
        assert_eq!(
            find_free_space(&rom, usize::MAX, 4, 0x200, &[0xFF], None),
            None
        );
        assert_eq!(
            find_free_space(&rom, 16, 4, 0x200, &[0xFF], Some((0x200, usize::MAX))),
            None
        );
    }

    #[test]
    fn find_free_space_clamps_to_32mib_cap() {
        let mut rom = vec![0xAAu8; MAX_ROM_SIZE + 64];
        rom[MAX_ROM_SIZE..MAX_ROM_SIZE + 64].fill(0xFF);
        assert_eq!(
            find_free_space(&rom, 32, 4, MAX_ROM_SIZE - 16, &[0xFF], None),
            None
        );
    }

    #[test]
    fn find_free_space_prefer_ff_respects_safe_zero_start_and_exclude() {
        let mut rom = vec![0xAAu8; 0x600];
        // 0x00 region in 0xC0..0x200 must be ignored by prefer_ff fallback
        rom[0xC0..0x200].fill(0x00);
        assert_eq!(find_free_space_prefer_ff(&rom, 32, 4, 0, None), None);

        // 0x00 region at 0x200..0x240 is eligible
        rom[0x200..0x240].fill(0x00);
        assert_eq!(find_free_space_prefer_ff(&rom, 32, 4, 0, None), Some(0x200));

        // 0xFF region at 0x100..0x140 is preferred over 0x00 at 0x200
        rom[0x100..0x140].fill(0xFF);
        assert_eq!(find_free_space_prefer_ff(&rom, 32, 4, 0, None), Some(0x100));

        // Excluding 0x100..0x140 falls back to 0x00 at 0x200
        assert_eq!(
            find_free_space_prefer_ff(&rom, 32, 4, 0, Some((0x100, 0x140))),
            Some(0x200)
        );
    }

    #[test]
    fn patch_rom_pointers_validates_before_mutating_and_skips_range() {
        let mut rom = vec![0u8; 0x400];
        let old_off = 0x200usize;
        let new_off = 0x300usize;
        let old_bus = rom_offset_to_bus(old_off).unwrap();
        let new_bus = rom_offset_to_bus(new_off).unwrap();

        rom[0x100..0x104].copy_from_slice(&old_bus.to_le_bytes());
        rom[0x120..0x124].copy_from_slice(&old_bus.to_le_bytes());
        rom[0x140..0x144].copy_from_slice(&old_bus.to_le_bytes());

        // Invalid new_offset leaves ROM untouched
        let snapshot = rom.clone();
        assert!(patch_rom_pointers(&mut rom, old_off, MAX_ROM_SIZE, None).is_err());
        assert_eq!(rom, snapshot);

        // Skip range overlapping 0x120 (even unaligned start 0x122..0x126)
        let patched = patch_rom_pointers(&mut rom, old_off, new_off, Some((0x122, 0x126))).unwrap();
        assert_eq!(patched, vec![0x100, 0x140]);
        assert_eq!(&rom[0x100..0x104], &new_bus.to_le_bytes());
        assert_eq!(&rom[0x120..0x124], &old_bus.to_le_bytes());
        assert_eq!(&rom[0x140..0x144], &new_bus.to_le_bytes());
    }

    #[test]
    fn replace_extent_in_rom_in_place_and_relocate() {
        let mut rom = vec![0xAAu8; 0x800];
        let old_off = 0x200usize;
        let cap = 0x40usize;
        rom[old_off..old_off + cap].fill(0x11);
        // Pointer table referencing old_off
        let old_bus = rom_offset_to_bus(old_off).unwrap();
        rom[0x100..0x104].copy_from_slice(&old_bus.to_le_bytes());
        rom[0x110..0x114].copy_from_slice(&old_bus.to_le_bytes());
        // Free space at 0x400..0x600
        rom[0x400..0x600].fill(0xFF);

        // 1. In-place smaller payload pads slack with pad_byte
        let small = vec![0x22u8; 0x20];
        let rep = replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &small,
            ExtentReplaceOptions {
                pad_byte: 0x00,
                allow_relocate: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!rep.relocated);
        assert_eq!(rep.written_offset, old_off);
        assert_eq!(rep.slack_bytes, 0x20);
        assert_eq!(&rom[old_off..old_off + 0x20], &small[..]);
        assert!(rom[old_off + 0x20..old_off + cap].iter().all(|&b| b == 0x00));

        // 2. Overflow without allow_relocate fails without mutating ROM
        let big = vec![0x33u8; 0x80];
        let snap = rom.clone();
        assert!(replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &big,
            ExtentReplaceOptions {
                allow_relocate: false,
                ..Default::default()
            }
        )
        .is_err());
        assert_eq!(rom, snap);

        // 3. Overflow with allow_relocate moves to 0x400, clears old slot, and patches both pointers
        let rep2 = replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &big,
            ExtentReplaceOptions {
                pad_byte: 0xFF,
                allow_relocate: true,
                relocate_alignment: 4,
                free_space_start: 0x200,
                clear_old_slot_on_relocate: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(rep2.relocated);
        assert_eq!(rep2.written_offset, 0x400);
        assert_eq!(rep2.patched_pointers, 2);
        assert_eq!(rep2.patched_pointer_offsets, vec![0x100, 0x110]);
        assert_eq!(&rom[0x400..0x480], &big[..]);
        assert!(rom[old_off..old_off + cap].iter().all(|&b| b == 0xFF));
        let new_bus = rom_offset_to_bus(0x400).unwrap();
        assert_eq!(&rom[0x100..0x104], &new_bus.to_le_bytes());
        assert_eq!(&rom[0x110..0x114], &new_bus.to_le_bytes());
    }

    #[test]
    fn replace_extent_in_rom_preserves_old_slot_when_clear_disabled() {
        let mut rom = vec![0xAAu8; 0x800];
        let old_off = 0x200usize;
        let cap = 0x40usize;
        let old_bus = rom_offset_to_bus(old_off).unwrap();
        rom[old_off..old_off + cap].fill(0x11);
        // Place a self-pointer inside the old slot itself.
        rom[old_off + 0x10..old_off + 0x14].copy_from_slice(&old_bus.to_le_bytes());
        // External pointer at 0x100.
        rom[0x100..0x104].copy_from_slice(&old_bus.to_le_bytes());
        // Free space at 0x400..0x600.
        rom[0x400..0x600].fill(0xFF);

        let old_slot_snapshot = rom[old_off..old_off + cap].to_vec();
        let big = vec![0x33u8; 0x80];
        let rep = replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &big,
            ExtentReplaceOptions {
                allow_relocate: true,
                clear_old_slot_on_relocate: false,
                ..Default::default()
            },
        )
        .unwrap();

        assert!(rep.relocated);
        assert_eq!(rep.written_offset, 0x400);
        assert_eq!(rep.patched_pointer_offsets, vec![0x100]);
        // Old slot (including its internal self-pointer) must be completely untouched.
        assert_eq!(&rom[old_off..old_off + cap], &old_slot_snapshot[..]);
        let new_bus = rom_offset_to_bus(0x400).unwrap();
        assert_eq!(&rom[0x100..0x104], &new_bus.to_le_bytes());
    }

    #[test]
    fn replace_extent_in_rom_explicit_pointer_offsets() {
        let mut rom = vec![0xAAu8; 0x800];
        let old_off = 0x200usize;
        let cap = 0x40usize;
        let old_bus = rom_offset_to_bus(old_off).unwrap();
        rom[0x100..0x104].copy_from_slice(&old_bus.to_le_bytes());
        rom[0x110..0x114].copy_from_slice(&old_bus.to_le_bytes());
        rom[0x400..0x600].fill(0xFF);

        let big = vec![0x44u8; 0x80];
        // Mismatched explicit offset must fail without mutating ROM.
        let snap = rom.clone();
        assert!(replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &big,
            ExtentReplaceOptions {
                allow_relocate: true,
                explicit_pointer_offsets: Some(vec![0x120]),
                ..Default::default()
            },
        )
        .is_err());
        assert_eq!(rom, snap);

        // Explicit offset list patches ONLY 0x110 and leaves 0x100 untouched.
        let rep = replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &big,
            ExtentReplaceOptions {
                allow_relocate: true,
                explicit_pointer_offsets: Some(vec![0x110]),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(rep.relocated);
        assert_eq!(rep.patched_pointers, 1);
        assert_eq!(rep.patched_pointer_offsets, vec![0x110]);
        let new_bus = rom_offset_to_bus(0x400).unwrap();
        assert_eq!(&rom[0x100..0x104], &old_bus.to_le_bytes());
        assert_eq!(&rom[0x110..0x114], &new_bus.to_le_bytes());
    }

    #[test]
    fn replace_extent_in_rom_require_patched_pointers_errors_on_zero() {
        let mut rom = vec![0xAAu8; 0x800];
        let old_off = 0x200usize;
        let cap = 0x40usize;
        rom[0x400..0x600].fill(0xFF);

        let big = vec![0x55u8; 0x80];
        let snap = rom.clone();
        let err = replace_extent_in_rom(
            &mut rom,
            old_off,
            cap,
            &big,
            ExtentReplaceOptions {
                allow_relocate: true,
                require_patched_pointers: true,
                ..Default::default()
            },
        );
        assert!(err.is_err());
        assert_eq!(rom, snap);
    }
}
