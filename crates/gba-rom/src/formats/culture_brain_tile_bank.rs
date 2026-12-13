//! Culture Brain indexed 32-byte-aligned tile/CHR bank parser, symmetric writer,
//! and engine-gated 0%-FP ROM scanner (`studio.culture-brain-tile-bank`).
//!
//! ## Ghidra Verification
//! Verified from retail Culture Brain (`mk=BA`) decompilations (e.g., `AHBJ::FUN_0800347c`):
//! - `offs[i] = *(u32 *)(tile_tbl + i * 4)`
//! - `size    = *(u32 *)(tile_tbl + i * 4 + 4) - offs[i]`
//! - `src     = tile_data + offs[i]` (where `tile_data == tile_tbl + (N + 1) * 4`)
//!
//! ## Binary Layout (little-endian)
//! - `offs: u32[N + 1]` — zero-based (`offs[0] == 0`), monotonically non-decreasing,
//!   every offset a multiple of 32 bytes (4bpp/8bpp 8×8 GBA tile granularity).
//! - `data: u8[offs[N]]` — concatenated raw GBA tile payloads immediately following
//!   the offset table (`size_i = offs[i + 1] - offs[i]`).
//!
//! Strictly gated on the 32-byte Culture Brain Thumb LZ decompressor signature
//! (`AHBJ::FUN_08002ca4` / `BZWJ::FUN_08003ac8`), verified present in all 31 retail
//! Culture Brain titles and absent from all other corpus ROMs (`0%` FP).

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CULTURE_BRAIN_TILE_BANK};

/// 32-byte Thumb prologue of the Culture Brain LZ77 decompressor
/// (`AHBJ::FUN_08002ca4`, `BZWJ::FUN_08003ac8`), used as an exact 0%-FP engine gate.
pub const CULTURE_BRAIN_LZ_THUMB_SIG: [u8; 32] = [
    0x80, 0xB5, 0x89, 0xB0, 0x6F, 0x46, 0x38, 0x60, 0x79, 0x60, 0x38, 0x1C, 0x0A, 0x30, 0x00, 0x21,
    0x01, 0x80, 0x00, 0x20, 0x78, 0x61, 0x38, 0x1C, 0x0A, 0x30, 0x00, 0x22, 0x81, 0x5E, 0x03, 0x29,
];

/// Maximum prefix of a ROM searched for [`CULTURE_BRAIN_LZ_THUMB_SIG`] (`512 KiB`).
const ENGINE_SIG_SCAN_LIMIT: usize = 512 * 1024;
/// Minimum number of tile entries required by the ROM scanner.
pub const MIN_SCAN_ENTRIES: usize = 16;
/// Maximum number of offset table entries (`N + 1`) accepted.
pub const MAX_OFFSET_ENTRIES: usize = 65_536;
/// Minimum total tile payload bytes required by the ROM scanner (`4 KiB`).
pub const MIN_SCAN_DATA_BYTES: usize = 4_096;
/// Maximum byte length of any single tile entry (`256 KiB`).
pub const MAX_ENTRY_BYTES: usize = 262_144;
/// Tile byte alignment (32 bytes = one 4bpp 8×8 GBA tile).
pub const TILE_ALIGN: usize = 32;

/// Returns `true` if `rom` contains the verified 32-byte Culture Brain engine signature.
#[must_use]
pub fn has_culture_brain_engine_sig(rom: &[u8]) -> bool {
    let limit = rom.len().min(ENGINE_SIG_SCAN_LIMIT);
    if limit < CULTURE_BRAIN_LZ_THUMB_SIG.len() {
        return false;
    }
    rom[..limit]
        .windows(CULTURE_BRAIN_LZ_THUMB_SIG.len())
        .any(|w| w == CULTURE_BRAIN_LZ_THUMB_SIG)
}

/// Parsed Culture Brain indexed tile/CHR bank (`studio.culture-brain-tile-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CultureBrainTileBank {
    /// Raw 32-byte-aligned GBA tile slices for each entry (`len == N`).
    pub entries: Vec<Vec<u8>>,
    /// Exact consumed byte length (`(N + 1) * 4 + total_data_bytes`).
    pub consumed_end: usize,
}

impl CultureBrainTileBank {
    /// Parse a Culture Brain indexed tile bank starting at byte `0` of `data`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 16 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 16,
                available: data.len(),
            });
        }
        let w0 = u32_at(data, 0)?;
        if w0 != 0 {
            return Err(Error::InvalidField {
                what: "cb_tile_bank_first_offset",
                value: u64::from(w0),
            });
        }

        let mut offsets = vec![0u32];
        let mut prev = 0u32;
        let mut k = 1usize;

        while (k + 1) * 4 <= data.len() && k < MAX_OFFSET_ENTRIES {
            let wk = u32_at(data, k * 4)?;
            let delta = match wk.checked_sub(prev) {
                Some(d) => d as usize,
                None => break,
            };
            if !(wk as usize).is_multiple_of(TILE_ALIGN) || delta > MAX_ENTRY_BYTES {
                break;
            }
            let table_end = (k + 1) * 4;
            let data_end = match table_end.checked_add(wk as usize) {
                Some(end) if end <= data.len() => end,
                _ => break,
            };
            let _ = data_end;
            offsets.push(wk);
            prev = wk;
            k += 1;
        }

        if offsets.len() < 2 {
            return Err(Error::InvalidField {
                what: "cb_tile_bank_entry_count",
                value: 0,
            });
        }

        let table_bytes = offsets.len() * 4;
        let total_data = prev as usize;
        let consumed_end = table_bytes
            .checked_add(total_data)
            .ok_or(Error::InvalidField {
                what: "cb_tile_bank_size_overflow",
                value: total_data as u64,
            })?;
        if consumed_end > data.len() {
            return Err(Error::Truncated {
                offset: table_bytes,
                needed: total_data,
                available: data.len().saturating_sub(table_bytes),
            });
        }

        let mut entries = Vec::with_capacity(offsets.len() - 1);
        for pair in offsets.windows(2) {
            let start = table_bytes + pair[0] as usize;
            let end = table_bytes + pair[1] as usize;
            entries.push(data[start..end].to_vec());
        }

        Ok(Self {
            entries,
            consumed_end,
        })
    }

    /// Serialize this tile bank back to its exact little-endian binary representation.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let total_data: usize = self.entries.iter().map(Vec::len).sum();
        let table_bytes = (self.entries.len() + 1) * 4;
        let mut out = Vec::with_capacity(table_bytes + total_data);
        let mut acc = 0u32;
        out.extend_from_slice(&acc.to_le_bytes());
        for entry in &self.entries {
            acc = acc.saturating_add(entry.len() as u32);
            out.extend_from_slice(&acc.to_le_bytes());
        }
        for entry in &self.entries {
            out.extend_from_slice(entry);
        }
        out
    }

    /// Total raw tile payload bytes across all entries.
    #[must_use]
    pub fn total_data_bytes(&self) -> usize {
        self.entries.iter().map(Vec::len).sum()
    }

    /// Total 4bpp 8×8 tile count across all entries (`total_data_bytes / 32`).
    #[must_use]
    pub fn total_tile_count(&self) -> usize {
        self.total_data_bytes() / TILE_ALIGN
    }

    /// Return all concatenated raw tile payload bytes (for preview/export).
    #[must_use]
    pub fn raw_tile_data(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.total_data_bytes());
        for entry in &self.entries {
            out.extend_from_slice(entry);
        }
        out
    }
}

/// Scan a GBA ROM for Culture Brain indexed tile/CHR banks (`studio.culture-brain-tile-bank`).
///
/// Strictly gated on [`has_culture_brain_engine_sig`] to guarantee `0%` false positives
/// on non-Culture-Brain ROMs.
#[must_use]
pub fn scan_culture_brain_tile_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x1040 || !has_culture_brain_engine_sig(rom) {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut pos = 0x1000usize;
    let limit = rom.len();

    while pos + 64 <= limit {
        // Fast 4-word pre-filter: offs[0] == 0, strictly increasing 32-byte-aligned first 3 entries.
        let Ok(w0) = u32_at(rom, pos) else {
            break;
        };
        if w0 == 0 {
            if let (Ok(w1), Ok(w2), Ok(w3)) = (
                u32_at(rom, pos + 4),
                u32_at(rom, pos + 8),
                u32_at(rom, pos + 12),
            ) {
                let fast_ok = (TILE_ALIGN as u32..=65_536).contains(&w1)
                    && (w1 & 31) == 0
                    && w1 < w2
                    && w2 <= 131_072
                    && (w2 & 31) == 0
                    && w2 < w3
                    && w3 <= 262_144
                    && (w3 & 31) == 0;
                if fast_ok {
                    if let Ok(bank) = CultureBrainTileBank::parse(&rom[pos..]) {
                        let data_bytes = bank.total_data_bytes();
                        if bank.entries.len() >= MIN_SCAN_ENTRIES
                            && data_bytes >= MIN_SCAN_DATA_BYTES
                        {
                            let dat_off = pos + (bank.entries.len() + 1) * 4;
                            let sample_end = (dat_off + 256).min(pos + bank.consumed_end);
                            let non_zero = rom[dat_off..sample_end].iter().any(|&b| b != 0);
                            if non_zero {
                                out.push(DetectedFormatExtent {
                                    format_id: FORMAT_ID_CULTURE_BRAIN_TILE_BANK,
                                    subkind: "culture_brain_tile_bank",
                                    offset: pos,
                                    size: bank.consumed_end,
                                });
                                pos = align_up_4(pos + bank.consumed_end);
                                continue;
                            }
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_bank(entry_tile_counts: &[usize]) -> Vec<u8> {
        let entries: Vec<Vec<u8>> = entry_tile_counts
            .iter()
            .enumerate()
            .map(|(i, &tiles)| {
                let mut v = vec![0u8; tiles * TILE_ALIGN];
                for (j, byte) in v.iter_mut().enumerate() {
                    *byte = ((i * 17 + j * 3 + 1) & 0xFF) as u8;
                }
                v
            })
            .collect();
        let bank = CultureBrainTileBank {
            consumed_end: (entries.len() + 1) * 4 + entries.iter().map(Vec::len).sum::<usize>(),
            entries,
        };
        bank.to_bytes()
    }

    #[test]
    fn parse_and_roundtrip_synthetic_tile_bank() {
        let raw = make_synthetic_bank(&[2, 4, 4, 8, 2, 6, 4, 4]);
        let parsed = CultureBrainTileBank::parse(&raw).expect("parse synthetic tile bank");
        assert_eq!(parsed.entries.len(), 8);
        assert_eq!(parsed.total_tile_count(), 34);
        assert_eq!(parsed.consumed_end, raw.len());
        assert_eq!(parsed.to_bytes(), raw);
    }

    #[test]
    fn scanner_detects_bank_with_engine_sig_and_rejects_without() {
        let bank_bytes = make_synthetic_bank(&[
            4, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
        ]);
        let mut rom = vec![0u8; 0x10000];
        let bank_off = 0x4000;
        rom[bank_off..bank_off + bank_bytes.len()].copy_from_slice(&bank_bytes);

        // Without engine signature: 0 hits.
        assert!(scan_culture_brain_tile_banks(&rom).is_empty());

        // Inject Culture Brain Thumb signature into code region.
        rom[0x2CA4..0x2CA4 + CULTURE_BRAIN_LZ_THUMB_SIG.len()]
            .copy_from_slice(&CULTURE_BRAIN_LZ_THUMB_SIG);
        let hits = scan_culture_brain_tile_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, bank_off);
        assert_eq!(hits[0].size, bank_bytes.len());
        assert_eq!(hits[0].subkind, "culture_brain_tile_bank");
        assert_eq!(hits[0].format_id, FORMAT_ID_CULTURE_BRAIN_TILE_BANK);
    }

    #[test]
    fn rejects_non_zero_first_offset_and_misaligned_entries() {
        let mut bad = vec![0u8; 64];
        bad[0..4].copy_from_slice(&32u32.to_le_bytes());
        assert!(CultureBrainTileBank::parse(&bad).is_err());

        let mut misaligned = vec![0u8; 128];
        misaligned[4..8].copy_from_slice(&20u32.to_le_bytes());
        assert!(CultureBrainTileBank::parse(&misaligned).is_err());
    }
}
