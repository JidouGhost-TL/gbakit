//! Shin'en Multimedia `"LZSH"` Okumura LZSS stream scanner (`compress.shinen-lzsh`).
//!
//! Verified on *Maya the Bee - The Great Adventure* (`ABVP`, 299 streams) and
//! *Maya the Bee - Sweet Gold* (`BEEP`, 141 streams).

#![forbid(unsafe_code)]

use gba_compress::{
    decode_shinen_lzsh, decode_shinen_lzsh_with_stats, parse_shinen_lzsh_header,
    MAGIC_SHINEN_LZSH, SHINEN_LZSH_HEADER_LEN, SHINEN_LZSH_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_SHINEN_LZSH};
use crate::HEADER_SIZE;

/// Maximum decompressed output size allowed during ROM auto-scanning (`512 KiB`).
const MAX_SCAN_OUTPUT: usize = 512 * 1024;
/// Maximum compressed payload size allowed during ROM auto-scanning (`256 KiB`).
const MAX_SCAN_COMP: usize = 256 * 1024;

/// Validate a standalone `compress.shinen-lzsh` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_shinen_lzsh(slice, SHINEN_LZSH_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "shinen_lzsh consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("shinen_lzsh decoded empty output".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Shin'en `"LZSH"` compressed streams.
pub fn scan_shinen_lzsh(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + SHINEN_LZSH_HEADER_LEN + 2 {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut pos = HEADER_SIZE;

    while pos + SHINEN_LZSH_HEADER_LEN < n {
        let Some(rel) = rom[pos..]
            .windows(4)
            .position(|w| w == MAGIC_SHINEN_LZSH)
        else {
            break;
        };
        let off = pos + rel;

        if let Ok(hdr) = parse_shinen_lzsh_header(&rom[off..]) {
            if hdr.compressed_size <= MAX_SCAN_COMP
                && off + SHINEN_LZSH_HEADER_LEN + hdr.compressed_size <= n
            {
                if let Ok((dec, _stats)) =
                    decode_shinen_lzsh_with_stats(&rom[off..], MAX_SCAN_OUTPUT)
                {
                    if dec.consumed == SHINEN_LZSH_HEADER_LEN + hdr.compressed_size
                        && !dec.bytes.is_empty()
                    {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_SHINEN_LZSH,
                            subkind: "shinen_lzsh",
                            offset: off,
                            size: dec.consumed,
                        });
                        pos = off + dec.consumed;
                        continue;
                    }
                }
            }
        }
        pos = off + 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_shinen_lzsh;

    #[test]
    fn scan_and_validate_embedded_shinen_lzsh() {
        let plain = b"Maya the Bee LZSH test payload! Maya the Bee LZSH test payload!";
        let comp = encode_shinen_lzsh(plain).expect("encode");
        assert!(validate(&comp).is_ok());

        let mut rom = vec![0xFFu8; 0x2000];
        // Embed an error string that must NOT match.
        rom[0x400..0x40C].copy_from_slice(b"LZSH FAILED\0");
        // Embed a real compressed stream.
        rom[0x800..0x800 + comp.len()].copy_from_slice(&comp);

        let hits = scan_shinen_lzsh(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x800);
        assert_eq!(hits[0].size, comp.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_SHINEN_LZSH);
    }

    #[test]
    fn zero_fp_on_random_noise() {
        let mut noise = vec![0u8; 64 * 1024];
        let mut x = 0xDEAD_BEEFu32;
        for b in &mut noise {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (x >> 24) as u8;
        }
        assert!(scan_shinen_lzsh(&noise).is_empty());
    }
}
