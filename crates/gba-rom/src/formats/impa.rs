//! `IMPA` compressed stream ROM scanner (`compress.impa`).
//!
//! Scans GBA ROMs for `"IMPA"` headers and verifies every candidate via full
//! clean-room decompression (`gba_compress::decode_impa`), guaranteeing exact
//! compressed extents and zero false positives on English strings such as
//! `"IMPATIENT"`.

#![forbid(unsafe_code)]

use gba_compress::{decode_impa, IMPA_HEADER_LEN, MAGIC_IMPA};

use super::{DetectedFormatExtent, FORMAT_ID_IMPA};

/// Maximum decoded output size during automated ROM scanning (256 KiB).
const IMPA_SCAN_MAX_OUTPUT: usize = 256 * 1024;

/// Scan `rom` for verified `"IMPA"` compressed streams (`compress.impa`).
pub fn scan_impa(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < IMPA_HEADER_LEN + 8 {
        return out;
    }

    let mut pos = 0usize;
    while pos + IMPA_HEADER_LEN < rom.len() {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == MAGIC_IMPA) else {
            break;
        };
        let off = pos + rel;
        // Fast reject English words like "IMPATIENT" / "IMPASSE" / "IMPACT" (all 4 bytes ASCII alpha)
        if rom
            .get(off + 4..off + 8)
            .is_some_and(|w| w.iter().all(u8::is_ascii_alphabetic))
        {
            pos = off + 4;
            continue;
        }
        if let Ok(dec) = decode_impa(&rom[off..], IMPA_SCAN_MAX_OUTPUT) {
            if dec.consumed >= 16 && dec.bytes.len() >= 32 {
                let end = off + dec.consumed;
                out.push(DetectedFormatExtent {
                    offset: off,
                    size: dec.consumed,
                    format_id: FORMAT_ID_IMPA,
                    subkind: "impa_stream",
                });
                pos = end;
                continue;
            }
        }
        pos = off + 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use gba_compress::encode_impa;

    use super::*;

    #[test]
    fn scans_valid_impa_and_ignores_english_text() {
        let plain = b"IMPA_SCANNER_UNIT_TEST_PAYLOAD_0123456789ABCDEF";
        let enc = encode_impa(plain).expect("encode IMPA");

        let mut rom = vec![0u8; 0x200];
        rom[0x20..0x29].copy_from_slice(b"IMPATIENT");
        rom[0x80..0x80 + enc.len()].copy_from_slice(&enc);

        let hits = scan_impa(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[0].size, enc.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_IMPA);
    }
}
