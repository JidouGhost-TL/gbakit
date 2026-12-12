//! Standalone Chunsoft `AT3PX` / `AT3PN` LZ77 + 4bpp nibble-pattern stream parser,
//! decoder, byte-identical writer, and 0%-FP ROM scanner (`studio.chunsoft-at3p-standalone`).
//!
//! Layout (little-endian):
//! - `+0x00..+0x04`: magic `b"AT3P"`
//! - `+0x04`: mode byte (`b'X'` = compressed, `b'N'` = raw uncompressed)
//! - `+0x05..+0x07`: `comp_len` (`u16 LE`: total container length for `b'X'`,
//!   or payload length for `b'N'`)
//! - `+0x07..+0x10` (mode `b'X'` only): 9 distinct 4-bit nibble-pattern control codes
//!   (`ctrl[0..9]`, each `< 16`)
//! - `+0x10..comp_len` (mode `b'X'`): MSB-first flag-byte LZ77 + 4bpp nibble-pattern stream.

use formatkit_core::{u16_at, Error, Result};
use gba_compress::{AT3P_HEADER_LEN, AT4P_MAX_OUTPUT, AT4P_RAW_HEADER_LEN, MAGIC_AT3P};

use super::{DetectedFormatExtent, FORMAT_ID_CHUNSOFT_AT3P_STANDALONE};
use crate::MAX_ROM_SIZE;

const AT3P_MIN_COMP_LEN: usize = 18;
const AT3P_MIN_DECODED_LEN: usize = 16;
const AT3P_MIN_LZ_OPS: usize = 2;

/// Encoding mode for a standalone `AT3P` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At3pMode {
    /// `AT3PX` — LZ77 + 4bpp nibble-pattern compressed stream.
    Compressed,
    /// `AT3PN` — raw uncompressed payload.
    Raw,
}

/// Parsed standalone `studio.chunsoft-at3p-standalone` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunsoftAt3pAsset {
    /// Stream mode (`Compressed` for `AT3PX`, `Raw` for `AT3PN`).
    pub mode: At3pMode,
    /// `u16 LE` length field at `+0x05`.
    pub comp_len: u16,
    /// 9-byte pattern-code remap table at `+0x07..+0x10` (zeroed for `AT3PN`).
    pub ctrl: [u8; 9],
    /// Exact decompressed output length in bytes.
    pub decoded_len: usize,
    /// Number of LZ77 back-reference / nibble-pattern operations decoded (`0` for `AT3PN`).
    pub lz_ops: usize,
    /// Exact raw encoded bytes for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`raw.len()`).
    pub consumed_end: usize,
}

impl ChunsoftAt3pAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this `AT3PX` / `AT3PN` stream into its raw output bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        match self.mode {
            At3pMode::Raw => Ok(self.raw[AT4P_RAW_HEADER_LEN..].to_vec()),
            At3pMode::Compressed => {
                let (out, _) = decode_at3px_checked(&self.raw, &self.ctrl, self.consumed_end)?;
                Ok(out)
            }
        }
    }

    /// Serialize this stream back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

#[inline]
fn at3p_pattern_bytes(code: u8, low_nibble: u8) -> (u8, u8) {
    let n = low_nibble & 0x0F;
    let np1 = n.wrapping_add(1) & 0x0F;
    let nm1 = n.wrapping_sub(1) & 0x0F;
    match code {
        0x1F => ((n << 4) | n, (n << 4) | n),
        0x1E => ((n << 4) | np1, (np1 << 4) | np1),
        0x1D => ((n << 4) | nm1, (n << 4) | n),
        0x1C => ((n << 4) | n, (nm1 << 4) | n),
        0x1B => ((n << 4) | n, (n << 4) | nm1),
        0x1A => ((n << 4) | nm1, (nm1 << 4) | nm1),
        0x19 => ((n << 4) | np1, (n << 4) | n),
        0x18 => ((n << 4) | n, (np1 << 4) | n),
        0x17 => ((n << 4) | n, (n << 4) | np1),
        _ => unreachable!(),
    }
}

fn decode_at3px_checked(input: &[u8], ctrl: &[u8; 9], comp_end: usize) -> Result<(Vec<u8>, usize)> {
    let mut pos = AT3P_HEADER_LEN;
    let mut out = Vec::new();
    let mut flags: u8 = 0;
    let mut bit_idx: u8 = 8;
    let mut lz_ops = 0usize;

    while pos < comp_end {
        if bit_idx == 8 {
            flags = input[pos];
            pos += 1;
            bit_idx = 0;
            if pos >= comp_end {
                break;
            }
        }
        if (flags & 0x80) != 0 {
            if out.len() >= AT4P_MAX_OUTPUT {
                return Err(Error::InvalidField {
                    what: "AT3PX output limit",
                    value: out.len() as u64,
                });
            }
            out.push(input[pos]);
            pos += 1;
        } else {
            let b0 = input[pos];
            let mut code = (b0 >> 4) + 3;
            for (idx, &c) in ctrl.iter().enumerate() {
                if code == c.wrapping_add(3) {
                    code = 0x1F - (idx as u8);
                    break;
                }
            }
            if (0x17..=0x1F).contains(&code) {
                pos += 1;
                if out.len() + 2 > AT4P_MAX_OUTPUT {
                    return Err(Error::InvalidField {
                        what: "AT3PX pattern output overflow",
                        value: (out.len() + 2) as u64,
                    });
                }
                let (p0, p1) = at3p_pattern_bytes(code, b0 & 0x0F);
                out.push(p0);
                out.push(p1);
                lz_ops += 1;
            } else {
                if pos + 1 >= comp_end {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: comp_end.saturating_sub(pos),
                    });
                }
                let b1 = input[pos + 1];
                pos += 2;
                let disp_raw = ((usize::from(b0 & 0x0F)) << 8) | usize::from(b1);
                let dist = 0x1000usize - disp_raw;
                if dist == 0 || dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "AT3PX back-reference distance",
                        value: dist as u64,
                    });
                }
                let count = usize::from(code);
                if out.len() + count > AT4P_MAX_OUTPUT {
                    return Err(Error::InvalidField {
                        what: "AT3PX back-reference output overflow",
                        value: (out.len() + count) as u64,
                    });
                }
                for _ in 0..count {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                lz_ops += 1;
            }
        }
        flags <<= 1;
        bit_idx += 1;
    }

    if pos != comp_end || out.len() < AT3P_MIN_DECODED_LEN || lz_ops < AT3P_MIN_LZ_OPS {
        return Err(Error::InvalidField {
            what: "AT3PX stream validation",
            value: out.len() as u64,
        });
    }

    Ok((out, lz_ops))
}

/// Parse and validate a standalone `AT3PX` / `AT3PN` stream starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<ChunsoftAt3pAsset> {
    if data.len() < AT4P_RAW_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: AT4P_RAW_HEADER_LEN,
            available: data.len(),
        });
    }
    if &data[..4] != MAGIC_AT3P {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*MAGIC_AT3P),
            found,
        });
    }

    let mode_byte = data[4];
    let comp_len = u16_at(data, 5)?;

    match mode_byte {
        b'N' => {
            let payload_len = usize::from(comp_len);
            if payload_len < AT3P_MIN_DECODED_LEN {
                return Err(Error::InvalidField {
                    what: "AT3PN payload length",
                    value: u64::from(comp_len),
                });
            }
            let total = AT4P_RAW_HEADER_LEN + payload_len;
            if total > data.len() {
                return Err(Error::Truncated {
                    offset: AT4P_RAW_HEADER_LEN,
                    needed: payload_len,
                    available: data.len().saturating_sub(AT4P_RAW_HEADER_LEN),
                });
            }
            Ok(ChunsoftAt3pAsset {
                mode: At3pMode::Raw,
                comp_len,
                ctrl: [0u8; 9],
                decoded_len: payload_len,
                lz_ops: 0,
                raw: data[..total].to_vec(),
                consumed_end: total,
            })
        }
        b'X' => {
            let total = usize::from(comp_len);
            if total < AT3P_MIN_COMP_LEN || total > data.len() {
                return Err(Error::InvalidField {
                    what: "AT3PX comp_len",
                    value: u64::from(comp_len),
                });
            }
            let mut ctrl = [0u8; 9];
            ctrl.copy_from_slice(&data[7..16]);

            // All 9 control codes must be distinct 4-bit nibble values (< 16).
            let mut seen_mask = 0u16;
            for &c in &ctrl {
                if c >= 16 {
                    return Err(Error::InvalidField {
                        what: "AT3PX control code >= 16",
                        value: u64::from(c),
                    });
                }
                let bit = 1u16 << c;
                if (seen_mask & bit) != 0 {
                    return Err(Error::InvalidField {
                        what: "AT3PX duplicate control code",
                        value: u64::from(c),
                    });
                }
                seen_mask |= bit;
            }

            let (out, lz_ops) = decode_at3px_checked(data, &ctrl, total)?;
            Ok(ChunsoftAt3pAsset {
                mode: At3pMode::Compressed,
                comp_len,
                ctrl,
                decoded_len: out.len(),
                lz_ops,
                raw: data[..total].to_vec(),
                consumed_end: total,
            })
        }
        other => Err(Error::InvalidField {
            what: "AT3P mode",
            value: u64::from(other),
        }),
    }
}

/// Fast, panic-free structural detector for `studio.chunsoft-at3p-standalone`.
#[must_use]
pub fn detect(data: &[u8]) -> bool {
    parse(data).is_ok()
}

/// Scan a GBA ROM image for standalone Chunsoft `AT3PX` / `AT3PN` streams.
pub fn scan_chunsoft_at3p_standalone(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len().min(MAX_ROM_SIZE);
    let mut pos = 0usize;

    while pos + 4 <= n {
        let Some(rel) = rom[pos..n].windows(4).position(|w| w == MAGIC_AT3P) else {
            break;
        };
        let i = pos + rel;
        if let Ok(asset) = parse(&rom[i..n]) {
            hits.push(DetectedFormatExtent {
                format_id: FORMAT_ID_CHUNSOFT_AT3P_STANDALONE,
                subkind: match asset.mode {
                    At3pMode::Compressed => "at3px",
                    At3pMode::Raw => "at3pn",
                },
                offset: i,
                size: asset.consumed_end,
            });
            pos = i + asset.consumed_end;
            continue;
        }
        pos = i + 4;
    }

    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_at3px() -> (Vec<u8>, Vec<u8>) {
        // Control codes 0..9 distinct (< 16): ctrl[0]=15 -> 0x1F (repeat nibble x4), etc.
        let ctrl: [u8; 9] = [15, 14, 13, 12, 11, 10, 9, 8, 7];
        // Flag byte 0xC0 = 1100_0000:
        //   bit 7 (1): literal 0x12
        //   bit 6 (1): literal 0x34
        //   bit 5 (0): pattern 0x1F (b0 = (15<<4)|0x5 = 0xF5) -> emits 0x55, 0x55
        //   bit 4 (0): backref dist=4 (disp_raw = 0x1000 - 4 = 0x0FFC), len=6 (code=6 -> hi=3)
        //              b0 = 0x3F, b1 = 0xFC -> emits 0x12, 0x34, 0x55, 0x55, 0x12, 0x34
        //   bit 3 (0): backref dist=6 (disp_raw = 0x1000 - 6 = 0x0FFA), len=8 (code=8 -> hi=5)
        //              b0 = 0x5F, b1 = 0xFA -> emits 0x55, 0x55, 0x12, 0x34, 0x55, 0x55, 0x12, 0x34
        let stream: Vec<u8> = vec![
            0xC0, // flags
            0x12, 0x34, // 2 literals
            0xF5, // pattern 0x1F, n=5 -> 0x55, 0x55
            0x3F, 0xFC, // backref dist=4, len=6
            0x5F, 0xFA, // backref dist=6, len=8
        ];
        let comp_len = (AT3P_HEADER_LEN + stream.len()) as u16;
        let mut raw = Vec::with_capacity(usize::from(comp_len));
        raw.extend_from_slice(MAGIC_AT3P);
        raw.push(b'X');
        raw.extend_from_slice(&comp_len.to_le_bytes());
        raw.extend_from_slice(&ctrl);
        raw.extend_from_slice(&stream);

        let expected = vec![
            0x12, 0x34, 0x55, 0x55, // initial 4
            0x12, 0x34, 0x55, 0x55, 0x12, 0x34, // backref 1 (dist=4, len=6)
            0x12, 0x34, 0x55, 0x55, 0x12, 0x34, 0x12, 0x34, // backref 2 (dist=6, len=8)
        ];
        (raw, expected)
    }

    #[test]
    fn parses_decodes_and_scans_at3px_and_at3pn() {
        let (at3px, expected_x) = make_synthetic_at3px();
        let parsed_x = parse(&at3px).unwrap();
        assert_eq!(parsed_x.mode, At3pMode::Compressed);
        assert_eq!(parsed_x.consumed_end(), at3px.len());
        assert_eq!(parsed_x.decoded_len, expected_x.len());
        assert!(parsed_x.lz_ops >= 2);
        assert_eq!(parsed_x.decode().unwrap(), expected_x);
        assert_eq!(parsed_x.to_bytes().unwrap(), at3px);

        let raw_payload: Vec<u8> = (0..32u8).collect();
        let mut at3pn = Vec::new();
        at3pn.extend_from_slice(MAGIC_AT3P);
        at3pn.push(b'N');
        at3pn.extend_from_slice(&(raw_payload.len() as u16).to_le_bytes());
        at3pn.extend_from_slice(&raw_payload);
        let parsed_n = parse(&at3pn).unwrap();
        assert_eq!(parsed_n.mode, At3pMode::Raw);
        assert_eq!(parsed_n.consumed_end(), at3pn.len());
        assert_eq!(parsed_n.decode().unwrap(), raw_payload);
        assert_eq!(parsed_n.to_bytes().unwrap(), at3pn);

        let mut rom = vec![0xFFu8; 0x1000];
        // Test unaligned offset for AT3PX as well as aligned AT3PN
        rom[0x201..0x201 + at3px.len()].copy_from_slice(&at3px);
        rom[0x400..0x400 + at3pn.len()].copy_from_slice(&at3pn);
        let hits = scan_chunsoft_at3p_standalone(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].format_id, FORMAT_ID_CHUNSOFT_AT3P_STANDALONE);
        assert_eq!(hits[0].subkind, "at3px");
        assert_eq!(hits[0].offset, 0x201);
        assert_eq!(hits[0].size, at3px.len());
        assert_eq!(hits[1].subkind, "at3pn");
        assert_eq!(hits[1].offset, 0x400);
        assert_eq!(hits[1].size, at3pn.len());
    }

    #[test]
    fn rejects_duplicate_or_out_of_range_ctrl_codes() {
        let (mut bad, _) = make_synthetic_at3px();
        bad[8] = bad[7]; // duplicate control code
        assert!(!detect(&bad));

        let (mut bad2, _) = make_synthetic_at3px();
        bad2[7] = 16; // >= 16
        assert!(!detect(&bad2));
    }
}
