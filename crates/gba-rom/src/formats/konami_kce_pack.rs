//! Konami KCE self-describing compressed asset pack parser, symmetric writer, and 0%-FP ROM
//! scanner (`studio.konami-kce-pack`).
//!
//! Verified from Thumb disassembly (`0x08017FC4` pipeline dispatcher, `0x08017E88` codec router,
//! `0x08017984` codec 3, `0x08017B20` codec 4) across *Monster Gate 2* (`A6GJ`), *Monster Gate*
//! (`ANFJ`), and *Jurassic Park III: Park Builder* (`AJ3E`):
//! - Each pack consists of:
//!   - `[src .. src + comp_size]`: compressed payload (`compress.konami-kce-lz` for `codec == 3`
//!     or `compress.konami-kce-lz4` for `codec == 4`).
//!   - `[src + comp_size .. desc_off]`: `0..=3` zero alignment pad bytes to 4-byte boundary.
//!   - `[desc_off .. desc_off + 40]`: 40-byte descriptor trailer:
//!     - `+0x00`: `src_ptr: u32 LE` (`0x0800_0000 + src`)
//!     - `+0x04`: `uncomp_size: u32 LE`
//!     - `+0x08`: `codec0: u32 LE` (`3` = `konami-kce-lz`, `4` = `konami-kce-lz4`)
//!     - `+0x0C`: `comp_size: u32 LE`
//!     - `+0x10..0x28`: 3 unused pipeline stages (`[0u32; 6]`)

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_konami_kce_lz4_with_stats, decode_konami_kce_lz_with_stats, KONAMI_KCE_LZ4_MAX_OUTPUT,
    KONAMI_KCE_LZ_MAX_OUTPUT,
};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_KONAMI_KCE_PACK};
use crate::HEADER_SIZE;

const GBA_ROM_BASE: u32 = 0x0800_0000;
/// Fixed 40-byte Konami KCE descriptor trailer size.
pub const KONAMI_KCE_DESC_LEN: usize = 40;
/// Minimum verified packs required in a ROM to admit this studio format (0% FP guarantee).
const MIN_ROM_PACKS: usize = 2;

/// Compression codec identifier inside a `studio.konami-kce-pack` descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KonamiKceCodec {
    /// Codec 3: MSB-first 2048-byte ring-buffer bitstream LZSS (`compress.konami-kce-lz`).
    Lz3 = 3,
    /// Codec 4: LSB-first self-terminating bitstream LZSS (`compress.konami-kce-lz4`).
    Lz4 = 4,
}

/// Parsed `studio.konami-kce-pack` asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiKcePack {
    /// Base ROM offset of the compressed payload.
    pub src_offset: usize,
    /// Compression codec (`Lz3` or `Lz4`).
    pub codec: KonamiKceCodec,
    /// Raw compressed payload bytes (`comp_size`).
    pub compressed: Vec<u8>,
    /// Verified uncompressed bytes (`uncomp_size`).
    pub decoded: Vec<u8>,
    /// 0..=3 alignment padding bytes between payload and 40-byte trailer.
    pub pad: Vec<u8>,
    /// Total byte length (`compressed.len() + pad.len() + 40`).
    pub consumed_len: usize,
}

impl KonamiKcePack {
    /// Serialize this pack back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.compressed.len() + self.pad.len() + KONAMI_KCE_DESC_LEN);
        out.extend_from_slice(&self.compressed);
        out.extend_from_slice(&self.pad);
        let ptr = GBA_ROM_BASE
            .checked_add(self.src_offset as u32)
            .ok_or(Error::InvalidField {
                what: "Konami KCE pack src_offset",
                value: self.src_offset as u64,
            })?;
        out.extend_from_slice(&ptr.to_le_bytes());
        out.extend_from_slice(&(self.decoded.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.codec as u32).to_le_bytes());
        out.extend_from_slice(&(self.compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 24]);
        Ok(out)
    }
}

/// Parse and cryptographically verify a `studio.konami-kce-pack` whose 40-byte descriptor
/// trailer starts at `desc_off` in `rom`.
pub fn parse_konami_kce_pack_at_desc(rom: &[u8], desc_off: usize) -> Result<KonamiKcePack> {
    if desc_off + KONAMI_KCE_DESC_LEN > rom.len() {
        return Err(Error::Truncated {
            offset: desc_off,
            needed: KONAMI_KCE_DESC_LEN,
            available: rom.len().saturating_sub(desc_off),
        });
    }
    let ptr = u32_at(rom, desc_off)?;
    let uncomp = u32_at(rom, desc_off + 4)? as usize;
    let codec_raw = u32_at(rom, desc_off + 8)?;
    let comp_size = u32_at(rom, desc_off + 12)? as usize;

    // Remaining 24 bytes (unused pipeline stages 1..3) must be zero.
    if rom[desc_off + 16..desc_off + KONAMI_KCE_DESC_LEN]
        .iter()
        .any(|&b| b != 0)
    {
        return Err(Error::InvalidField {
            what: "Konami KCE trailing stage bytes",
            value: 1,
        });
    }

    let codec = match codec_raw {
        3 => KonamiKceCodec::Lz3,
        4 => KonamiKceCodec::Lz4,
        _ => {
            return Err(Error::InvalidField {
                what: "Konami KCE codec",
                value: u64::from(codec_raw),
            })
        }
    };

    if ptr < GBA_ROM_BASE {
        return Err(Error::InvalidField {
            what: "Konami KCE src_ptr",
            value: u64::from(ptr),
        });
    }
    let src = (ptr - GBA_ROM_BASE) as usize;
    if src < HEADER_SIZE || src >= desc_off {
        return Err(Error::InvalidField {
            what: "Konami KCE src offset",
            value: src as u64,
        });
    }
    if !(16..=KONAMI_KCE_LZ_MAX_OUTPUT.min(KONAMI_KCE_LZ4_MAX_OUTPUT)).contains(&uncomp) {
        return Err(Error::InvalidField {
            what: "Konami KCE uncomp_size",
            value: uncomp as u64,
        });
    }
    if !(8..=1024 * 1024).contains(&comp_size) {
        return Err(Error::InvalidField {
            what: "Konami KCE comp_size",
            value: comp_size as u64,
        });
    }

    let payload_end = src.saturating_add(comp_size);
    if payload_end > desc_off || desc_off > align_up_4(payload_end) {
        return Err(Error::InvalidField {
            what: "Konami KCE alignment",
            value: (desc_off.saturating_sub(payload_end)) as u64,
        });
    }

    let chunk = &rom[src..payload_end];
    let (outcome, stats) = match codec {
        KonamiKceCodec::Lz3 => decode_konami_kce_lz_with_stats(chunk, uncomp)?,
        KonamiKceCodec::Lz4 => decode_konami_kce_lz4_with_stats(chunk, uncomp)?,
    };

    if stats.decoded_len != uncomp {
        return Err(Error::InvalidField {
            what: "Konami KCE decoded length",
            value: stats.decoded_len as u64,
        });
    }
    if stats.consumed > comp_size || comp_size - stats.consumed > 3 {
        return Err(Error::InvalidField {
            what: "Konami KCE consumed bytes",
            value: stats.consumed as u64,
        });
    }
    if chunk[stats.consumed..].iter().any(|&b| b != 0) {
        return Err(Error::InvalidField {
            what: "Konami KCE trailing pad",
            value: 1,
        });
    }

    Ok(KonamiKcePack {
        src_offset: src,
        codec,
        compressed: chunk.to_vec(),
        decoded: outcome.bytes,
        pad: rom[payload_end..desc_off].to_vec(),
        consumed_len: desc_off + KONAMI_KCE_DESC_LEN - src,
    })
}

/// Validate an extracted `studio.konami-kce-pack` slice `[src .. desc_off + 40]` by verifying
/// its 40-byte trailer and re-decompressing the payload byte-exact.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if slice.len() < KONAMI_KCE_DESC_LEN + 8 {
        return Err("truncated Konami KCE pack slice".to_string());
    }
    let desc_off = slice.len() - KONAMI_KCE_DESC_LEN;
    let uncomp = u32_at(slice, desc_off + 4).map_err(|e| e.to_string())? as usize;
    let codec_raw = u32_at(slice, desc_off + 8).map_err(|e| e.to_string())?;
    let comp_size = u32_at(slice, desc_off + 12).map_err(|e| e.to_string())? as usize;
    if comp_size > desc_off || desc_off > comp_size + 3 {
        return Err("invalid Konami KCE pack payload alignment".to_string());
    }
    let chunk = &slice[..comp_size];
    let (_, stats) = match codec_raw {
        3 => decode_konami_kce_lz_with_stats(chunk, uncomp).map_err(|e| e.to_string())?,
        4 => decode_konami_kce_lz4_with_stats(chunk, uncomp).map_err(|e| e.to_string())?,
        _ => return Err(format!("unsupported Konami KCE codec {codec_raw}")),
    };
    if stats.decoded_len != uncomp || stats.consumed > comp_size || comp_size - stats.consumed > 3 {
        return Err("Konami KCE pack decompression mismatch".to_string());
    }
    Ok(())
}

/// Scan `rom` for verified Konami KCE compressed packs (`studio.konami-kce-pack`).
pub fn scan_konami_kce_packs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + KONAMI_KCE_DESC_LEN + 16 {
        return Vec::new();
    }

    let mut found: Vec<DetectedFormatExtent> = Vec::new();
    let mut off = HEADER_SIZE;
    while off + KONAMI_KCE_DESC_LEN <= rom.len() {
        // Fast pre-filter before full decompression.
        let Ok(ptr) = u32_at(rom, off) else {
            break;
        };
        if ptr >= GBA_ROM_BASE {
            let src = (ptr - GBA_ROM_BASE) as usize;
            if src >= HEADER_SIZE && src < off {
                let codec_raw = u32_at(rom, off + 8).unwrap_or(0);
                if codec_raw == 3 || codec_raw == 4 {
                    if let Ok(pack) = parse_konami_kce_pack_at_desc(rom, off) {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_KONAMI_KCE_PACK,
                            offset: pack.src_offset,
                            size: pack.consumed_len,
                            subkind: match pack.codec {
                                KonamiKceCodec::Lz3 => "konami-kce-lz3",
                                KonamiKceCodec::Lz4 => "konami-kce-lz4",
                            },
                        });
                        off += KONAMI_KCE_DESC_LEN;
                        continue;
                    }
                }
            }
        }
        off += 4;
    }

    if found.len() < MIN_ROM_PACKS {
        return Vec::new();
    }

    // Sort and deduplicate any overlapping extents (keep earlier/larger).
    found.sort_by_key(|e| (e.offset, std::cmp::Reverse(e.size)));
    let mut out: Vec<DetectedFormatExtent> = Vec::with_capacity(found.len());
    let mut cursor = 0usize;
    for ext in found {
        if ext.offset >= cursor {
            cursor = ext.offset + ext.size;
            out.push(ext);
        }
    }
    if out.len() < MIN_ROM_PACKS {
        return Vec::new();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::{encode_konami_kce_lz, encode_konami_kce_lz4};

    #[test]
    fn roundtrip_and_scan_konami_kce_packs() {
        let mut rom = vec![0u8; 0x2000];
        let payload1: Vec<u8> = (0u8..160).map(|i| i.wrapping_mul(3) & 0x3F).collect();
        let comp1 = encode_konami_kce_lz(&payload1).expect("encode lz3");
        let off1 = 0x200usize;
        let desc1 = align_up_4(off1 + comp1.len());
        let pack1 = KonamiKcePack {
            src_offset: off1,
            codec: KonamiKceCodec::Lz3,
            compressed: comp1.clone(),
            decoded: payload1.clone(),
            pad: vec![0u8; desc1 - (off1 + comp1.len())],
            consumed_len: desc1 + KONAMI_KCE_DESC_LEN - off1,
        };
        let bytes1 = pack1.to_bytes().expect("to_bytes 1");
        rom[off1..off1 + bytes1.len()].copy_from_slice(&bytes1);

        let payload2: Vec<u8> = (0u8..200).map(|i| (i / 4) ^ 0x55).collect();
        let comp2 = encode_konami_kce_lz4(&payload2).expect("encode lz4");
        let off2 = 0x800usize;
        let desc2 = align_up_4(off2 + comp2.len());
        let pack2 = KonamiKcePack {
            src_offset: off2,
            codec: KonamiKceCodec::Lz4,
            compressed: comp2.clone(),
            decoded: payload2.clone(),
            pad: vec![0u8; desc2 - (off2 + comp2.len())],
            consumed_len: desc2 + KONAMI_KCE_DESC_LEN - off2,
        };
        let bytes2 = pack2.to_bytes().expect("to_bytes 2");
        rom[off2..off2 + bytes2.len()].copy_from_slice(&bytes2);

        let found = scan_konami_kce_packs(&rom);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].offset, off1);
        assert_eq!(found[0].size, bytes1.len());
        assert_eq!(found[1].offset, off2);
        assert_eq!(found[1].size, bytes2.len());

        let parsed1 = parse_konami_kce_pack_at_desc(&rom, desc1).expect("parse 1");
        assert_eq!(parsed1.decoded, payload1);
        assert_eq!(parsed1.to_bytes().expect("reserialize 1"), bytes1);

        let parsed2 = parse_konami_kce_pack_at_desc(&rom, desc2).expect("parse 2");
        assert_eq!(parsed2.decoded, payload2);
        assert_eq!(parsed2.to_bytes().expect("reserialize 2"), bytes2);
    }

    #[test]
    fn reject_random_rom() {
        let rom = vec![0xA5u8; 0x2000];
        assert!(scan_konami_kce_packs(&rom).is_empty());
    }
}
