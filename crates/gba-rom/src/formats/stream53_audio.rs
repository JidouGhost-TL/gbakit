//! Chained 4-byte-aligned `0x53` audio packet stream parser, symmetric writer, and ROM scanner
//! (`audio.kh-stream53`).
//!
//! Layout:
//! - Contiguous sequence of 4-byte-aligned packets with zero-byte inter-packet gaps.
//! - Each packet begins with a 4-byte header `[0x53, 0x00, 0x00, word_count]` (`word_count >= 2`).
//! - Total packet byte length is `word_count * 4`, comprising the 4-byte header followed by
//!   `(word_count - 1) * 4` payload bytes.

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_STREAM53_AUDIO};
use crate::HEADER_SIZE;

const PACKET_TAG: [u8; 3] = [0x53, 0x00, 0x00];
const MIN_WORD_COUNT: u8 = 2;
const MIN_SCAN_PACKETS: usize = 64;
const MIN_SCAN_BYTES: usize = 32 * 1024;

/// One `0x53`-tagged audio stream packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream53Packet {
    /// Total packet size in 32-bit words (`>= 2`, including the 4-byte header).
    pub word_count: u8,
    /// Raw packet payload (`(word_count - 1) * 4` bytes).
    pub payload: Vec<u8>,
}

/// Parsed contiguous chain of `audio.kh-stream53` packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream53Bank {
    /// Ordered packets in the stream bank.
    pub packets: Vec<Stream53Packet>,
    /// Exact consumed byte length of the packet chain.
    pub consumed_end: usize,
}

impl Stream53Bank {
    /// Exact consumed byte length of this packet bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this packet bank back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.packets.is_empty() {
            return Err(Error::InvalidField {
                what: "stream53 bank requires at least 1 packet",
                value: 0,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        for pkt in &self.packets {
            if pkt.word_count < MIN_WORD_COUNT {
                return Err(Error::InvalidField {
                    what: "stream53 packet word_count must be >= 2",
                    value: u64::from(pkt.word_count),
                });
            }
            let expected_payload_len = (pkt.word_count as usize - 1) * 4;
            if pkt.payload.len() != expected_payload_len {
                return Err(Error::InvalidField {
                    what: "stream53 packet payload length mismatch",
                    value: pkt.payload.len() as u64,
                });
            }
            out.extend_from_slice(&PACKET_TAG);
            out.push(pkt.word_count);
            out.extend_from_slice(&pkt.payload);
        }
        Ok(out)
    }
}

/// Fast, panic-free structural detector for `audio.kh-stream53` packet banks.
pub fn detect(data: &[u8]) -> bool {
    parse(data).is_ok()
}

/// Parse a contiguous chain of `0x53`-tagged audio stream packets from the start of `data`.
pub fn parse(data: &[u8]) -> Result<Stream53Bank> {
    if data.len() < 8 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 8,
            available: data.len(),
        });
    }

    let mut pos = 0usize;
    let mut packets = Vec::new();

    while pos + 4 <= data.len() {
        if data[pos..pos + 3] != PACKET_TAG {
            break;
        }
        let word_count = data[pos + 3];
        if word_count < MIN_WORD_COUNT {
            break;
        }
        let pkt_bytes = (word_count as usize) * 4;
        let Some(end) = pos.checked_add(pkt_bytes) else {
            break;
        };
        if end > data.len() {
            break;
        }
        packets.push(Stream53Packet {
            word_count,
            payload: data[pos + 4..end].to_vec(),
        });
        pos = end;
    }

    if packets.is_empty() {
        let found = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes([0x53, 0x00, 0x00, 0x02]),
            found,
        });
    }

    Ok(Stream53Bank {
        packets,
        consumed_end: pos,
    })
}

/// Scan a GBA ROM image for verified `audio.kh-stream53` packet banks.
///
/// Requires at least 64 consecutive zero-gap packets totaling at least 32 KiB with
/// `word_count >= 2` and non-degenerate packet length variety (`>= 2` distinct `word_count`
/// values) to guarantee 0% false positives on constant-stride tables.
pub fn scan_stream53_audio(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let mut offset = HEADER_SIZE;

    while offset + 8 <= rom.len() {
        if rom[offset..offset + 3] == PACKET_TAG && rom[offset + 3] >= MIN_WORD_COUNT {
            let mut cur = offset;
            let mut count = 0usize;
            let mut wc_mask = [false; 256];
            let mut distinct_wc = 0usize;

            while cur + 4 <= rom.len() && rom[cur..cur + 3] == PACKET_TAG {
                let wc = rom[cur + 3];
                if wc < MIN_WORD_COUNT {
                    break;
                }
                let pkt_bytes = (wc as usize) * 4;
                let Some(next) = cur.checked_add(pkt_bytes) else {
                    break;
                };
                if next > rom.len() {
                    break;
                }
                if !wc_mask[wc as usize] {
                    wc_mask[wc as usize] = true;
                    distinct_wc += 1;
                }
                cur = next;
                count += 1;
            }

            let total_bytes = cur - offset;
            if count >= MIN_SCAN_PACKETS && total_bytes >= MIN_SCAN_BYTES && distinct_wc >= 2 {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_STREAM53_AUDIO,
                    subkind: "stream53",
                    offset,
                    size: total_bytes,
                });
                offset = cur;
                continue;
            }
            if count > 0 {
                // Any suffix of a failed chain is strictly shorter, so advance past it.
                offset = cur;
                continue;
            }
        }
        offset += 4;
    }

    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_valid_stream53_bank(packet_count: usize) -> Vec<u8> {
        let mut packets = Vec::with_capacity(packet_count);
        let mut consumed_end = 0usize;
        for i in 0..packet_count {
            let word_count = (18 + (i % 17)) as u8;
            let payload_len = (word_count as usize - 1) * 4;
            let mut payload = vec![0u8; payload_len];
            for (j, b) in payload.iter_mut().enumerate() {
                *b = ((i.wrapping_mul(31) + j) & 0xFF) as u8;
            }
            consumed_end += (word_count as usize) * 4;
            packets.push(Stream53Packet {
                word_count,
                payload,
            });
        }
        Stream53Bank {
            packets,
            consumed_end,
        }
        .to_bytes()
        .unwrap()
    }

    #[test]
    fn roundtrip_packets() {
        let raw = make_valid_stream53_bank(8);
        assert!(detect(&raw));
        let parsed = parse(&raw).unwrap();
        assert_eq!(parsed.packets.len(), 8);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().unwrap(), raw);
    }

    #[test]
    fn scanner_enforces_thresholds() {
        // Short chain (< 64 packets) is ignored
        let short = make_valid_stream53_bank(32);
        let mut rom = vec![0u8; 0x20000];
        rom[0x200..0x200 + short.len()].copy_from_slice(&short);
        assert!(scan_stream53_audio(&rom).is_empty());

        // Long chain (>= 64 packets, >= 32 KiB) is detected
        let big = make_valid_stream53_bank(400);
        assert!(big.len() >= MIN_SCAN_BYTES);
        rom[0x4000..0x4000 + big.len()].copy_from_slice(&big);
        let hits = scan_stream53_audio(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x4000);
        assert_eq!(hits[0].size, big.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_STREAM53_AUDIO);
    }

    #[test]
    fn rejects_untrusted_malformed_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0x53, 0x00, 0x00, 0x01, 0, 0, 0, 0]).is_err());
        assert!(parse(&[0x53, 0x00, 0x00, 0x10, 0, 0, 0, 0]).is_err());
        assert!(parse(&[0x54, 0x00, 0x00, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    }
}
