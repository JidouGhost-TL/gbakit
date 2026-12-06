//! Safe GBA cartridge ROM expansion primitives.
//!
//! The Game Boy Advance Wait State 0 cartridge bus maps up to 32 MiB
//! (`0x0800_0000..=0x09FF_FFFF`) of flat ROM address space. Standard retail
//! cartridge mask ROMs are power-of-two sizes from 1 MiB to 32 MiB, and
//! erased NOR flash reads as `0xFF`, which is immediately discoverable by
//! [`crate::find_free_space_prefer_ff`] and [`crate::replace_extent_in_rom`].

#![deny(unsafe_code)]

use formatkit_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::{AgbHeader, HEADER_SIZE, MAX_ROM_SIZE, ROM_BUS_BASE};

/// Default fill byte appended when expanding a GBA ROM (erased NOR flash state).
pub const DEFAULT_EXPAND_FILL_BYTE: u8 = 0xFF;

/// Standard GBA cartridge power-of-two ROM sizes in bytes (1 MiB through 32 MiB).
pub const VALID_POW2_ROM_SIZES: [usize; 6] = [
    1024 * 1024,
    2 * 1024 * 1024,
    4 * 1024 * 1024,
    8 * 1024 * 1024,
    16 * 1024 * 1024,
    32 * 1024 * 1024,
];

/// IPS patch format 24-bit offset ceiling (16 MiB).
pub const IPS_MAX_ROM_SIZE: usize = 16 * 1024 * 1024;

/// Options controlling GBA ROM expansion via [`expand_rom`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpandOptions {
    /// Target expanded ROM size in bytes (`> rom.len()` and `<= MAX_ROM_SIZE`).
    pub target_size: usize,
    /// Fill byte written to the appended free-space tail (default: `0xFF`).
    pub fill_byte: u8,
    /// When `false` (default), `target_size` must be one of [`VALID_POW2_ROM_SIZES`].
    /// When `true` (`--exact`), any 4-byte-aligned size up to [`MAX_ROM_SIZE`] is accepted.
    pub allow_non_pow2: bool,
}

impl ExpandOptions {
    /// Construct default expansion options for `target_size` (`0xFF` fill, power-of-2 enforced).
    pub const fn new(target_size: usize) -> Self {
        Self {
            target_size,
            fill_byte: DEFAULT_EXPAND_FILL_BYTE,
            allow_non_pow2: false,
        }
    }
}

impl Default for ExpandOptions {
    fn default() -> Self {
        Self {
            target_size: 0,
            fill_byte: DEFAULT_EXPAND_FILL_BYTE,
            allow_non_pow2: false,
        }
    }
}

/// Structured report describing a completed GBA ROM expansion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpandReport {
    /// Original ROM size in bytes.
    pub original_size: usize,
    /// Expanded ROM size in bytes.
    pub expanded_size: usize,
    /// Number of fill bytes appended (`expanded_size - original_size`).
    pub added_bytes: usize,
    /// Start byte offset of the appended free-space region (`original_size`).
    pub free_space_start: usize,
    /// Exclusive end byte offset of the appended free-space region (`expanded_size`).
    pub free_space_end: usize,
    /// Wait State 0 bus address corresponding to `free_space_start`.
    pub free_space_bus_start: u32,
    /// Exclusive Wait State 0 bus address corresponding to `free_space_end`.
    pub free_space_bus_end: u32,
    /// Fill byte written to the appended region.
    pub fill_byte: u8,
    /// Parsed 4-character GBA header game code, if present.
    pub game_code: Option<String>,
    /// Parsed GBA header title, if present.
    pub title: Option<String>,
    /// Non-fatal compatibility or patching advisories.
    pub warnings: Vec<String>,
}

/// Returns `true` if `size` is a standard GBA power-of-two cartridge ROM size
/// (`1 MiB`, `2 MiB`, `4 MiB`, `8 MiB`, `16 MiB`, or `32 MiB`).
pub const fn is_valid_pow2_rom_size(size: usize) -> bool {
    matches!(
        size,
        0x0010_0000 | 0x0020_0000 | 0x0040_0000 | 0x0080_0000 | 0x0100_0000 | 0x0200_0000
    )
}

/// Parse a human-friendly GBA ROM size specification into bytes.
///
/// Supported formats (case-insensitive):
/// - Power-of-two / binary MiB suffixes: `4m`, `8m`, `16m`, `32m`, `4mb`, `8mib`
/// - KiB suffixes: `512k`, `512kb`, `512kib`
/// - Byte suffix or plain decimal integer: `16777216`, `16777216b`
/// - Hexadecimal with `0x` / `0X` prefix: `0x1000000`, `0x0200_0000`
pub fn parse_rom_size_spec(spec: &str) -> Result<usize> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(Error::Malformed("empty ROM size specification".into()));
    }

    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        let clean: String = hex.chars().filter(|&c| c != '_').collect();
        if clean.is_empty() {
            return Err(Error::Malformed(format!(
                "invalid hex ROM size specification {spec:?}"
            )));
        }
        let val = usize::from_str_radix(&clean, 16)
            .map_err(|_| Error::Malformed(format!("invalid hex ROM size specification {spec:?}")))?;
        if val == 0 {
            return Err(Error::Malformed("ROM size must be greater than zero".into()));
        }
        return Ok(val);
    }

    let lower = trimmed.to_ascii_lowercase();
    let (num_part, mult): (&str, usize) = if let Some(s) = lower.strip_suffix("mib") {
        (s, 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix("mb") {
        (s, 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix('m') {
        (s, 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix("kib") {
        (s, 1024)
    } else if let Some(s) = lower.strip_suffix("kb") {
        (s, 1024)
    } else if let Some(s) = lower.strip_suffix('k') {
        (s, 1024)
    } else if let Some(s) = lower.strip_suffix('b') {
        (s, 1)
    } else {
        (lower.as_str(), 1)
    };

    let clean_num: String = num_part.trim().chars().filter(|&c| c != '_').collect();
    if clean_num.is_empty() || !clean_num.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Malformed(format!(
            "invalid ROM size specification {spec:?}"
        )));
    }

    let base = clean_num
        .parse::<usize>()
        .map_err(|_| Error::Malformed(format!("ROM size specification overflow: {spec:?}")))?;
    let total = base
        .checked_mul(mult)
        .ok_or_else(|| Error::Malformed(format!("ROM size specification overflow: {spec:?}")))?;
    if total == 0 {
        return Err(Error::Malformed("ROM size must be greater than zero".into()));
    }
    Ok(total)
}

/// Return the next standard GBA power-of-two ROM size strictly larger than `current_len`.
///
/// Maps e.g. `1 MiB -> 2 MiB`, `4 MiB -> 8 MiB`, `16 MiB -> 32 MiB`, and any non-power-of-two
/// size (such as `3 MiB`) to the next valid power-of-two size (`4 MiB`).
/// Returns an error if `current_len >= MAX_ROM_SIZE` (`32 MiB`).
pub fn next_power_of_two_rom_size(current_len: usize) -> Result<usize> {
    VALID_POW2_ROM_SIZES
        .iter()
        .copied()
        .find(|&sz| sz > current_len)
        .ok_or_else(|| {
            Error::Malformed(format!(
                "ROM size ({current_len} bytes) is already at or exceeds the 32 MiB GBA hardware maximum ({MAX_ROM_SIZE} bytes)"
            ))
        })
}

/// Expand a GBA ROM image to `opts.target_size`, preserving all original bytes bit-for-bit
/// and appending `opts.target_size - rom.len()` bytes of `opts.fill_byte`.
///
/// Validates:
/// - `rom.len() >= HEADER_SIZE` (`0xC0` bytes)
/// - `opts.target_size > rom.len()` (shrinking is rejected)
/// - `opts.target_size <= MAX_ROM_SIZE` (`32 MiB`)
/// - `opts.target_size` is a standard GBA power-of-2 ROM size (`1..=32 MiB`) unless
///   `opts.allow_non_pow2` is `true`, in which case 4-byte alignment is required.
pub fn expand_rom(rom: &[u8], opts: ExpandOptions) -> Result<(Vec<u8>, ExpandReport)> {
    if rom.len() < HEADER_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_SIZE,
            available: rom.len(),
        });
    }
    if opts.target_size <= rom.len() {
        return Err(Error::Malformed(format!(
            "target size ({} bytes) must be larger than current ROM size ({} bytes); shrinking is not supported",
            opts.target_size,
            rom.len()
        )));
    }
    if opts.target_size > MAX_ROM_SIZE {
        return Err(Error::Malformed(format!(
            "target size ({} bytes) exceeds maximum GBA ROM size of 32 MiB ({MAX_ROM_SIZE} bytes)",
            opts.target_size
        )));
    }
    if !opts.allow_non_pow2 {
        if !is_valid_pow2_rom_size(opts.target_size) {
            return Err(Error::Malformed(format!(
                "target size ({} bytes) is not a standard GBA power-of-2 ROM size (1, 2, 4, 8, 16, or 32 MiB); enable --exact for a custom 4-byte-aligned size",
                opts.target_size
            )));
        }
    } else if !opts.target_size.is_multiple_of(4) {
        return Err(Error::Malformed(format!(
            "target size ({} bytes) must be 4-byte aligned for the GBA 32-bit ROM bus",
            opts.target_size
        )));
    }

    let hdr = AgbHeader::parse(rom).ok();
    let game_code = hdr
        .as_ref()
        .map(|h| h.game_code.clone())
        .filter(|s| !s.is_empty());
    let title = hdr
        .as_ref()
        .map(|h| h.title.clone())
        .filter(|s| !s.is_empty());

    let mut warnings = Vec::new();
    if let Some(code) = game_code.as_deref() {
        if code.starts_with('F') {
            warnings.push(format!(
                "Game code '{code}' starts with 'F' (Classic NES Series / Famicom Mini); these titles may perform ROM-mirror checks that fail when expanded."
            ));
        }
    }
    if opts.target_size > IPS_MAX_ROM_SIZE {
        warnings.push(
            "Expanded ROM exceeds 16 MiB (0x01000000); IPS patches cap at 16 MiB, so distribute BPS or UPS patches instead."
                .to_string(),
        );
    }

    let original_size = rom.len();
    let expanded_size = opts.target_size;
    let added_bytes = expanded_size - original_size;

    let mut out = Vec::with_capacity(expanded_size);
    out.extend_from_slice(rom);
    out.resize(expanded_size, opts.fill_byte);

    let report = ExpandReport {
        original_size,
        expanded_size,
        added_bytes,
        free_space_start: original_size,
        free_space_end: expanded_size,
        free_space_bus_start: ROM_BUS_BASE + original_size as u32,
        free_space_bus_end: ROM_BUS_BASE + expanded_size as u32,
        fill_byte: opts.fill_byte,
        game_code,
        title,
        warnings,
    };

    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        compute_header_complement, replace_extent_in_rom, rom_offset_to_bus, ExtentReplaceOptions,
        FIXED_VALUE,
    };

    fn make_test_rom(size: usize, game_code: &[u8; 4], fill: u8) -> Vec<u8> {
        let mut rom = vec![fill; size];
        rom[0..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
        rom[0xA0..0xAC].copy_from_slice(b"EXPAND TEST ");
        rom[0xAC..0xB0].copy_from_slice(game_code);
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = FIXED_VALUE;
        rom[0xBD] = compute_header_complement(&rom[0xA0..0xBD]);
        rom
    }

    #[test]
    fn parses_rom_size_specs_across_units_and_rejects_invalid() {
        assert_eq!(parse_rom_size_spec("1m").unwrap(), 1024 * 1024);
        assert_eq!(parse_rom_size_spec("4m").unwrap(), 4 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("8M").unwrap(), 8 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("16m").unwrap(), 16 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("32m").unwrap(), 32 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("4mib").unwrap(), 4 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("8MiB").unwrap(), 8 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("8mb").unwrap(), 8 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("16MB").unwrap(), 16 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("512k").unwrap(), 512 * 1024);
        assert_eq!(parse_rom_size_spec("512kb").unwrap(), 512 * 1024);
        assert_eq!(parse_rom_size_spec("512KiB").unwrap(), 512 * 1024);
        assert_eq!(parse_rom_size_spec("16777216").unwrap(), 16 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("16777216b").unwrap(), 16 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("0x1000000").unwrap(), 16 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec("0X0200_0000").unwrap(), 32 * 1024 * 1024);
        assert_eq!(parse_rom_size_spec(" 8m ").unwrap(), 8 * 1024 * 1024);

        for bad in [
            "",
            "   ",
            "0",
            "0m",
            "0x0",
            "0x",
            "-4m",
            "4g",
            "4mx",
            "abc",
            "0xZZZ",
            "999999999999999999999999m",
        ] {
            assert!(
                parse_rom_size_spec(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn computes_next_power_of_two_rom_sizes() {
        assert_eq!(next_power_of_two_rom_size(512).unwrap(), 1024 * 1024);
        assert_eq!(
            next_power_of_two_rom_size(1024 * 1024).unwrap(),
            2 * 1024 * 1024
        );
        assert_eq!(
            next_power_of_two_rom_size(3 * 1024 * 1024).unwrap(),
            4 * 1024 * 1024
        );
        assert_eq!(
            next_power_of_two_rom_size(4 * 1024 * 1024).unwrap(),
            8 * 1024 * 1024
        );
        assert_eq!(
            next_power_of_two_rom_size(5 * 1024 * 1024).unwrap(),
            8 * 1024 * 1024
        );
        assert_eq!(
            next_power_of_two_rom_size(16 * 1024 * 1024).unwrap(),
            32 * 1024 * 1024
        );
        assert_eq!(
            next_power_of_two_rom_size(20 * 1024 * 1024).unwrap(),
            32 * 1024 * 1024
        );
        assert!(next_power_of_two_rom_size(32 * 1024 * 1024).is_err());
        assert!(next_power_of_two_rom_size(32 * 1024 * 1024 + 4).is_err());
    }

    #[test]
    fn expand_rom_preserves_bytes_fills_tail_and_emits_warnings() {
        let orig = make_test_rom(1024 * 1024, b"BPEE", 0x5A);
        let (expanded, rep) = expand_rom(&orig, ExpandOptions::new(2 * 1024 * 1024)).unwrap();

        assert_eq!(expanded.len(), 2 * 1024 * 1024);
        assert_eq!(&expanded[..orig.len()], &orig[..]);
        assert!(expanded[orig.len()..].iter().all(|&b| b == 0xFF));
        assert_eq!(rep.original_size, 1024 * 1024);
        assert_eq!(rep.expanded_size, 2 * 1024 * 1024);
        assert_eq!(rep.added_bytes, 1024 * 1024);
        assert_eq!(rep.free_space_start, 0x0010_0000);
        assert_eq!(rep.free_space_end, 0x0020_0000);
        assert_eq!(rep.free_space_bus_start, 0x0810_0000);
        assert_eq!(rep.free_space_bus_end, 0x0820_0000);
        assert_eq!(rep.fill_byte, 0xFF);
        assert_eq!(rep.game_code.as_deref(), Some("BPEE"));
        assert_eq!(rep.title.as_deref(), Some("EXPAND TEST"));
        assert!(rep.warnings.is_empty());

        // Classic NES Series ('F' game code) + >16 MiB target emits both warnings
        let famicom = make_test_rom(512, b"FSMJ", 0x33);
        let (exp32, rep32) = expand_rom(
            &famicom,
            ExpandOptions {
                target_size: 32 * 1024 * 1024,
                fill_byte: 0x00,
                allow_non_pow2: false,
            },
        )
        .unwrap();
        assert_eq!(exp32.len(), 32 * 1024 * 1024);
        assert_eq!(&exp32[..512], &famicom[..]);
        assert!(exp32[512..].iter().all(|&b| b == 0x00));
        assert_eq!(rep32.fill_byte, 0x00);
        assert_eq!(rep32.free_space_bus_end, 0x0A00_0000);
        assert_eq!(rep32.warnings.len(), 2);
        assert!(rep32.warnings[0].contains("Classic NES"));
        assert!(rep32.warnings[1].contains("IPS"));
    }

    #[test]
    fn expand_rom_rejects_invalid_inputs_and_supports_exact_mode() {
        // Truncated ROM (< 0xC0)
        assert!(expand_rom(&[0u8; 0xBF], ExpandOptions::new(1024 * 1024)).is_err());

        let rom = make_test_rom(2 * 1024 * 1024, b"BPEE", 0xAA);
        // Equal size or shrink rejected
        assert!(expand_rom(&rom, ExpandOptions::new(2 * 1024 * 1024)).is_err());
        assert!(expand_rom(&rom, ExpandOptions::new(1024 * 1024)).is_err());
        // > 32 MiB rejected
        assert!(expand_rom(
            &rom,
            ExpandOptions {
                target_size: MAX_ROM_SIZE + 4,
                fill_byte: 0xFF,
                allow_non_pow2: true,
            }
        )
        .is_err());
        // Non-power-of-2 rejected when allow_non_pow2 = false
        assert!(expand_rom(&rom, ExpandOptions::new(3 * 1024 * 1024)).is_err());
        // Non-power-of-2 unaligned rejected even with allow_non_pow2 = true
        assert!(expand_rom(
            &rom,
            ExpandOptions {
                target_size: 2 * 1024 * 1024 + 2,
                fill_byte: 0xFF,
                allow_non_pow2: true,
            }
        )
        .is_err());
        // Non-power-of-2 4-byte-aligned accepted with allow_non_pow2 = true
        let (exact_rom, exact_rep) = expand_rom(
            &rom,
            ExpandOptions {
                target_size: 2 * 1024 * 1024 + 0x100,
                fill_byte: 0xFF,
                allow_non_pow2: true,
            },
        )
        .unwrap();
        assert_eq!(exact_rom.len(), 2 * 1024 * 1024 + 0x100);
        assert_eq!(exact_rep.added_bytes, 0x100);
    }

    #[test]
    fn expanded_rom_enables_automatic_relocation_into_new_ff_region() {
        // Construct a 1 MiB ROM completely packed with 0xAA (zero free space).
        let mut rom = make_test_rom(1024 * 1024, b"BPEE", 0xAA);
        let old_off = 0x200usize;
        let old_cap = 0x40usize;
        rom[old_off..old_off + old_cap].fill(0x11);
        let old_bus = rom_offset_to_bus(old_off).unwrap();
        rom[0x100..0x104].copy_from_slice(&old_bus.to_le_bytes());
        rom[0x110..0x114].copy_from_slice(&old_bus.to_le_bytes());

        let enlarged_asset = vec![0x77u8; 0x80];

        // Before expansion: relocation fails because no free space exists.
        assert!(replace_extent_in_rom(
            &mut rom,
            old_off,
            old_cap,
            &enlarged_asset,
            ExtentReplaceOptions {
                allow_relocate: true,
                ..Default::default()
            }
        )
        .is_err());

        // Expand 1 MiB -> 2 MiB with default 0xFF erased NOR flash fill.
        let target = next_power_of_two_rom_size(rom.len()).unwrap();
        let (mut expanded, expand_rep) = expand_rom(&rom, ExpandOptions::new(target)).unwrap();
        assert_eq!(expand_rep.free_space_start, 0x0010_0000);

        // After expansion: replace_extent_in_rom automatically relocates into 0x0010_0000!
        let reloc_rep = replace_extent_in_rom(
            &mut expanded,
            old_off,
            old_cap,
            &enlarged_asset,
            ExtentReplaceOptions {
                allow_relocate: true,
                require_patched_pointers: true,
                ..Default::default()
            },
        )
        .unwrap();

        assert!(reloc_rep.relocated);
        assert_eq!(reloc_rep.written_offset, 0x0010_0000);
        assert_eq!(reloc_rep.written_bus_address, 0x0810_0000);
        assert_eq!(reloc_rep.patched_pointers, 2);
        assert_eq!(reloc_rep.patched_pointer_offsets, vec![0x100, 0x110]);
        assert_eq!(&expanded[0x0010_0000..0x0010_0080], &enlarged_asset[..]);
        assert_eq!(&expanded[0x100..0x104], &0x0810_0000u32.to_le_bytes());
        assert_eq!(&expanded[0x110..0x114], &0x0810_0000u32.to_le_bytes());
    }
}
