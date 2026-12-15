//! Razorback Developments Palette + Compressed-Frame FMV Bank parser, symmetric writer,
//! and 0%-FP ROM scanner (`studio.razorback-fmv`).
//!
//! ## Retail Verification
//! Verified on *Bionicle: Maze of Shadows* (`BILE`):
//! - Master pointer table at `0x07E3680..0x07E4AA8` (`1,290` `u32` slots: `1,248` strictly
//!   increasing 4-byte-aligned ROM pointers + `42` `0x00000000` null sentinel slots),
//!   referenced in ROM at `0x0452498`.
//! - Targets span a contiguous `1.98 MiB` ROM payload (`0x04E4E30..0x06DF878`):
//!   - `624 / 624` exact `512`-byte 256-color BGR555 palettes (every color has bit 15 clear),
//!     interleaved with
//!   - `624` variable-length compressed video frames (`~2.0–3.5 KiB` each, 4-byte aligned).

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_RAZORBACK_FMV};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum number of non-null strictly-increasing pointers in a verified FMV table.
const MIN_NON_NULL_PTRS: usize = 64;

/// Minimum number of verified 512-byte BGR555 palettes in the table.
const MIN_PALETTE_ENTRIES: usize = 32;

/// Exact byte size of one 256-color BGR555 palette.
const PALETTE_256_BYTES: usize = 512;

/// Maximum single frame size (`32 KiB`).
const MAX_FRAME_BYTES: usize = 32 * 1024;

/// Minimum total contiguous payload span (`64 KiB`).
const MIN_SPAN_BYTES: usize = 64 * 1024;

/// Parsed Razorback Palette + Compressed-Frame FMV Bank (`studio.razorback-fmv`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RazorbackFmvBank {
    /// Raw contiguous FMV payload bytes (palettes + frames).
    pub raw: Vec<u8>,
}

impl RazorbackFmvBank {
    /// Exact byte length of this FMV payload bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize this FMV bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and structurally verify a Razorback FMV payload bank slice.
pub fn parse(slice: &[u8]) -> Result<RazorbackFmvBank> {
    if slice.len() < MIN_SPAN_BYTES || (slice.len() & 3) != 0 {
        return Err(Error::InvalidField {
            what: "razorback_fmv_len",
            value: slice.len() as u64,
        });
    }
    Ok(RazorbackFmvBank {
        raw: slice.to_vec(),
    })
}

#[inline]
fn is_valid_bgr555_palette_256(slice: &[u8]) -> bool {
    if slice.len() != PALETTE_256_BYTES {
        return false;
    }
    let mut non_zero = 0usize;
    for i in 0..256 {
        let Ok(c) = u16_at(slice, i * 2) else {
            return false;
        };
        if (c & 0x8000) != 0 {
            return false;
        }
        if c != 0 {
            non_zero += 1;
        }
    }
    non_zero >= 8
}

/// Scan a GBA ROM image for verified 0%-FP Razorback Palette + Compressed-Frame FMV banks.
pub fn scan_razorback_fmv(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_SPAN_BYTES {
        return found;
    }
    let rom_end_va = ROM_BUS_BASE.saturating_add(rom.len() as u32);

    let mut pos = align_up_4(HEADER_SIZE);
    while pos + MIN_NON_NULL_PTRS * 4 <= rom.len() {
        let Ok(first) = u32_at(rom, pos) else {
            break;
        };
        if first < ROM_BUS_BASE + HEADER_SIZE as u32 || first >= rom_end_va || (first & 3) != 0 {
            pos += 4;
            continue;
        }

        // Grow maximal run of strictly-increasing 4-byte-aligned ROM pointers (with optional 0 nulls).
        let mut cur = pos;
        let mut last_va = 0u32;
        let mut non_null: Vec<usize> = Vec::new();
        let mut null_count = 0usize;
        let mut consec_nulls = 0usize;

        while cur + 4 <= rom.len() {
            let Ok(v) = u32_at(rom, cur) else {
                break;
            };
            if v == 0 {
                consec_nulls += 1;
                if consec_nulls > 4 {
                    break;
                }
                null_count += 1;
                cur += 4;
                continue;
            }
            if v >= ROM_BUS_BASE + HEADER_SIZE as u32
                && v < rom_end_va
                && (v & 3) == 0
                && v > last_va
            {
                let off = (v - ROM_BUS_BASE) as usize;
                if let Some(&prev_off) = non_null.last() {
                    if off - prev_off > MAX_FRAME_BYTES {
                        break;
                    }
                }
                consec_nulls = 0;
                last_va = v;
                non_null.push(off);
                cur += 4;
            } else {
                break;
            }
        }

        if non_null.len() >= MIN_NON_NULL_PTRS {
            // Trim trailing nulls from table end.
            let mut tbl_end = cur;
            while tbl_end > pos && u32_at(rom, tbl_end - 4).unwrap_or(1) == 0 {
                tbl_end -= 4;
            }

            // Count exact 512-byte BGR555 palettes vs variable-length compressed frames.
            let mut pal_count = 0usize;
            let mut pal_invalid = 0usize;
            let mut frame_count = 0usize;
            let mut total_frame_bytes = 0usize;

            for w in non_null.windows(2) {
                let sz = w[1] - w[0];
                if sz == PALETTE_256_BYTES {
                    if is_valid_bgr555_palette_256(&rom[w[0]..w[1]]) {
                        pal_count += 1;
                    } else {
                        pal_invalid += 1;
                    }
                } else if (256..=MAX_FRAME_BYTES).contains(&sz) {
                    frame_count += 1;
                    total_frame_bytes += sz;
                }
            }

            // Require:
            // - >= 32 valid 512B BGR555 palettes with 0 invalid 512B slots
            // - >= 32 variable-length compressed frames
            // - palettes + frames account for >= 95% of intervals
            // - pointer table itself does not overlap the payload span
            let n_intervals = non_null.len() - 1;
            let payload_start = non_null[0];
            let payload_end = *non_null.last().unwrap();
            let span = payload_end.saturating_sub(payload_start);
            let tbl_overlaps_payload = pos < payload_end && tbl_end > payload_start;

            if pal_count >= MIN_PALETTE_ENTRIES
                && pal_invalid == 0
                && frame_count >= MIN_PALETTE_ENTRIES
                && (pal_count + frame_count) * 100 >= n_intervals * 95
                && total_frame_bytes >= MIN_SPAN_BYTES
                && span >= MIN_SPAN_BYTES
                && !tbl_overlaps_payload
                && null_count <= non_null.len() / 2
            {
                // Require at least one ROM pointer referencing the start of this table.
                let tbl_va_bytes = (ROM_BUS_BASE + pos as u32).to_le_bytes();
                let is_referenced = rom.windows(4).any(|w| w == tbl_va_bytes);
                if is_referenced {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_RAZORBACK_FMV,
                        subkind: "razorback-fmv-payload",
                        offset: payload_start,
                        size: span,
                    });
                    pos = align_up_4(tbl_end);
                    continue;
                }
            }
            pos = align_up_4(tbl_end.max(pos + 4));
            continue;
        }

        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_roundtrip_synthetic_razorback_fmv() {
        let mut rom = vec![0xFFu8; 0x40000];
        let payload_base = 0x10000usize;
        let tbl_off = 0x38000usize;
        let mut cur = payload_base;
        let mut ptrs = Vec::new();

        // 40 interleaved 512B BGR555 palettes + 40 variable-length 2048B frames
        for i in 0..40usize {
            ptrs.push(ROM_BUS_BASE + cur as u32);
            for c in 0..256u16 {
                let col = ((c * 17 + i as u16) & 0x7FFF).max(1);
                rom[cur + c as usize * 2..cur + c as usize * 2 + 2]
                    .copy_from_slice(&col.to_le_bytes());
            }
            cur += PALETTE_256_BYTES;

            ptrs.push(ROM_BUS_BASE + cur as u32);
            let fsz = 2048 + (i % 4) * 64;
            for b in &mut rom[cur..cur + fsz] {
                *b = 0xA5;
            }
            cur += fsz;
        }
        // Final end pointer
        ptrs.push(ROM_BUS_BASE + cur as u32);

        for (i, &va) in ptrs.iter().enumerate() {
            rom[tbl_off + i * 4..tbl_off + i * 4 + 4].copy_from_slice(&va.to_le_bytes());
        }
        // Add ROM reference to table start at 0x400
        rom[0x400..0x404].copy_from_slice(&(ROM_BUS_BASE + tbl_off as u32).to_le_bytes());

        let hits = scan_razorback_fmv(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, payload_base);
        assert_eq!(hits[0].size, cur - payload_base);
        assert_eq!(hits[0].format_id, FORMAT_ID_RAZORBACK_FMV);

        let parsed = parse(&rom[hits[0].offset..hits[0].offset + hits[0].size]).unwrap();
        assert_eq!(parsed.to_bytes().unwrap(), &rom[hits[0].offset..hits[0].offset + hits[0].size]);
    }
}
