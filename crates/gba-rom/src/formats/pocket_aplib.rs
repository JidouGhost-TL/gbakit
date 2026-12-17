//! Pocket Studios adaptive-literal aPLib-variant ROM scanner (`compress.pocket-aplib`).
//!
//! Clean-room reverse-engineered from retail Pocket Studios GBA ROMs (*The Haunted Mansion*
//! `ALIE` @ `0x085BFA9C`, *Rocket Power: Zero Gravity Zone* `A8QE` @ `0x08000290`, and
//! *Star Wars* `BSWE` @ `0x084568D0`). Every candidate is verified by full decompression
//! against both the declared `uncompressed_size` and exact 4-byte-aligned `total_size`.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;
use gba_compress::{decode_pocket_aplib, POCKET_APLIB_HEADER_LEN, POCKET_APLIB_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_POCKET_APLIB};

/// Minimum uncompressed byte length for ROM-scanned `compress.pocket-aplib` streams.
const MIN_SCAN_UNCOMPRESSED: usize = 64;
/// Maximum uncompressed byte length for ROM-scanned `compress.pocket-aplib` streams (`256 KiB`).
const MAX_SCAN_UNCOMPRESSED: usize = 256 * 1024;
/// Minimum total compressed byte length (8-byte header + >= 8 bytes bitstream).
const MIN_SCAN_TOTAL: usize = 16;

/// Scan a GBA ROM image for `compress.pocket-aplib` streams verified by full decompression.
pub fn scan_pocket_aplib(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_SCAN_TOTAL {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut off = 0usize;

    while off + MIN_SCAN_TOTAL <= n {
        // Fast filter: first 32-bit LE bitstream word begins with `001 0000 0` (adaptive-literal
        // setup opcode at MSB -> top byte 0x20 or 0x21).
        if (rom[off + POCKET_APLIB_HEADER_LEN + 3] & 0xFE) == 0x20 {
            if let (Ok(u), Ok(c)) = (u32_at(rom, off), u32_at(rom, off + 4)) {
                let uncomp = u as usize;
                let total = c as usize;
                if (MIN_SCAN_UNCOMPRESSED..=MAX_SCAN_UNCOMPRESSED).contains(&uncomp)
                    && total >= MIN_SCAN_TOTAL
                    && total.is_multiple_of(4)
                    && total <= uncomp.saturating_mul(2)
                    && off.saturating_add(total) <= n
                {
                    if let Ok(dec) =
                        decode_pocket_aplib(&rom[off..off + total], POCKET_APLIB_MAX_OUTPUT)
                    {
                        if dec.bytes.len() == uncomp && dec.consumed == total {
                            out.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_POCKET_APLIB,
                                offset: off,
                                size: total,
                                subkind: "pocket_aplib_stream",
                            });
                            off += total;
                            continue;
                        }
                    }
                }
            }
        }
        off += 4;
    }

    out
}

/// Validate a standalone `compress.pocket-aplib` slice (for `gbakit map verify`).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let dec = decode_pocket_aplib(slice, POCKET_APLIB_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "pocket_aplib: consumed {} bytes, slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_pocket_aplib;

    #[test]
    fn scans_synthetic_pocket_aplib_stream() {
        let payload = vec![0x42u8; 256];
        let enc = encode_pocket_aplib(&payload).expect("encode");
        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&enc);
        rom.resize(rom.len() + 64, 0xFF);

        let hits = scan_pocket_aplib(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, enc.len());
    }
}
