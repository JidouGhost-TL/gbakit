//! Takara / Winkysoft 4-Mode Bitstream DPCM/RLE Voice Codec scanner (`compress.takara-dpcm`).
//!
//! Verified on *Inuyasha: Naraku no Wana!* (`AIYJ`, `124` voice clips in `0x558EDC..0x6F8430`,
//! `~1.62 MiB` compressed -> `~2.24 MiB` 8-bit PCM, `0` FP across control ROMs).
//!
//! Locates contiguous chains of `>= 8` ROM-pointer-anchored voice clips (`>= 16 KiB` total)
//! where every clip **fully decompresses** via [`gba_compress::decode_takara_dpcm`] to an explicit
//! end-of-stream sentinel matching its 4-byte `u32_le` header within `0..=3` bytes, and the next
//! clip immediately follows at `off + consumed` (or `off + consumed + 1` flush byte).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use gba_compress::{decode_takara_dpcm, TAKARA_DPCM_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_TAKARA_DPCM};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum chained clips required to accept a voice bank.
const MIN_CHAIN_CLIPS: usize = 8;

/// Minimum total compressed bytes required to accept a voice bank.
const MIN_CHAIN_BYTES: usize = 16 * 1024;

/// Maximum compressed scan window per individual voice clip (`64 KiB`).
const MAX_CLIP_COMP_WINDOW: usize = 64 * 1024;

/// Minimum decoded sample length per voice clip (`512` samples).
const MIN_CLIP_DECODED: usize = 512;

/// Validate a standalone `compress.takara-dpcm` slice by full decompression.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    let dec = decode_takara_dpcm(slice, TAKARA_DPCM_MAX_OUTPUT).map_err(|e| e.to_string())?;
    if dec.consumed != slice.len() {
        return Err(format!(
            "takara_dpcm consumed {} != slice len {}",
            dec.consumed,
            slice.len()
        ));
    }
    if dec.bytes.is_empty() {
        return Err("takara_dpcm decoded empty output".to_string());
    }
    Ok(())
}

/// Try decoding a single clip at `off` in `rom`, requiring genuine compression and plausible size.
fn try_clip_at(rom: &[u8], off: usize) -> Option<usize> {
    if off + 16 > rom.len() {
        return None;
    }
    let hdr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
    if !(MIN_CLIP_DECODED..=TAKARA_DPCM_MAX_OUTPUT).contains(&hdr) {
        return None;
    }
    let end = (off + MAX_CLIP_COMP_WINDOW).min(rom.len());
    let dec = decode_takara_dpcm(&rom[off..end], TAKARA_DPCM_MAX_OUTPUT).ok()?;
    if dec.consumed >= 64 && dec.bytes.len() > dec.consumed {
        Some(dec.consumed)
    } else {
        None
    }
}

/// Scan a GBA ROM image for verified Takara / Winkysoft 4-mode DPCM/RLE voice clip banks.
pub fn scan_takara_dpcm(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + MIN_CHAIN_BYTES {
        return Vec::new();
    }

    let rom_end_bus = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let min_target_bus = ROM_BUS_BASE.saturating_add(HEADER_SIZE as u32);

    // Collect unique 4-byte-aligned ROM pointers as chain anchors.
    let mut anchors: BTreeSet<usize> = BTreeSet::new();
    let mut pos = HEADER_SIZE & !3;
    while pos + 4 <= rom.len() {
        let v = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        if v >= min_target_bus && v < rom_end_bus && (v & 3) == 0 {
            let target = (v - ROM_BUS_BASE) as usize;
            if target + 16 <= rom.len() {
                let hdr = u32::from_le_bytes([
                    rom[target],
                    rom[target + 1],
                    rom[target + 2],
                    rom[target + 3],
                ]) as usize;
                if (MIN_CLIP_DECODED..=TAKARA_DPCM_MAX_OUTPUT).contains(&hdr) {
                    anchors.insert(target);
                }
            }
        }
        pos += 4;
    }

    let mut raw_hits: Vec<(usize, usize)> = Vec::new();
    let mut covered_until = 0usize;

    for anchor in anchors {
        if anchor < covered_until {
            continue;
        }
        let Some(first_sz) = try_clip_at(rom, anchor) else {
            continue;
        };

        // Follow the contiguous chain of clips (allowing 0 or 1 trailing flush byte).
        let mut chain: Vec<(usize, usize)> = vec![(anchor, first_sz)];
        let mut cur = anchor + first_sz;

        loop {
            if let Some(sz) = try_clip_at(rom, cur) {
                chain.push((cur, sz));
                cur += sz;
            } else if cur + 1 < rom.len() {
                if let Some(sz) = try_clip_at(rom, cur + 1) {
                    chain.push((cur + 1, sz));
                    cur = cur + 1 + sz;
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        let total_bytes: usize = chain.iter().map(|(_, s)| *s).sum();
        if chain.len() >= MIN_CHAIN_CLIPS && total_bytes >= MIN_CHAIN_BYTES {
            covered_until = cur;
            raw_hits.extend(chain);
        }
    }

    raw_hits
        .into_iter()
        .map(|(offset, size)| DetectedFormatExtent {
            offset,
            size,
            format_id: FORMAT_ID_TAKARA_DPCM,
            subkind: "takara_dpcm_voice",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_takara_dpcm;

    #[test]
    fn scans_synthetic_takara_dpcm_chain() {
        let mut rom = vec![0u8; 0x400];
        let bank_start = rom.len();
        let mut expected_clips = Vec::new();

        for k in 0..20usize {
            let mut raw = Vec::new();
            for j in 0..320usize {
                raw.push(((k * 13 + j * 5) & 0xFF) as u8);
                raw.push(((k * 7 + j * 3) & 0xFF) as u8);
                raw.extend_from_slice(&[((j * 11 + k) & 0xFF) as u8; 8]);
            }
            let enc = encode_takara_dpcm(&raw).unwrap();
            expected_clips.push((rom.len(), enc.len()));
            rom.extend_from_slice(&enc);
            if k % 2 == 0 {
                rom.push(0); // optional 1-byte encoder flush
            }
        }

        // Write a ROM pointer to bank_start at 0x200.
        rom[0x200..0x204].copy_from_slice(&(ROM_BUS_BASE + bank_start as u32).to_le_bytes());

        let hits = scan_takara_dpcm(&rom);
        assert_eq!(hits.len(), 20);
        for (h, (exp_off, exp_sz)) in hits.iter().zip(expected_clips.iter()) {
            assert_eq!(h.offset, *exp_off);
            assert_eq!(h.size, *exp_sz);
            assert!(validate(&rom[h.offset..h.offset + h.size]).is_ok());
        }
    }

    #[test]
    fn zero_fp_on_zero_and_random_buffers() {
        assert!(scan_takara_dpcm(&vec![0u8; 32768]).is_empty());
        let mut prng = vec![0u8; 32768];
        let mut x = 0x9E37_79B9u32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        assert!(scan_takara_dpcm(&prng).is_empty());
    }
}
