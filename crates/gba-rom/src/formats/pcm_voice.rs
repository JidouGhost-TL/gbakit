//! Streamed PCM / Voice Bank scanners and validators for multi-title GBA audio engines:
//!
//! 1. [`FORMAT_ID_KRAWALL_VOICE`] (`audio.krawall-voice`): Krawall full `Sample* samples[]`
//!    pointer tables (18-byte `Sample` header + unsigned 8-bit PCM + 64-byte `0x80` guard).
//! 2. [`FORMAT_ID_GAX_FX_SAMPLE`] (`audio.gax-fx-sample`): Shin'en GAX full `{rom_ptr, length}`
//!    sample descriptor tables (including `{0, 0}` empty slots and standalone FX/Speech banks).
//! 3. [`FORMAT_ID_ENGINE_SW_SFX`] (`audio.engine-sw-sfx`): Engine Software self-describing
//!    12-byte `{rel_offset, length, sample_rate}` signed 8-bit PCM SFX/voice banks.

use std::collections::{BTreeMap, HashSet};

use formatkit_core::{Error, Result};

const ROM_BUS_BASE: u32 = 0x0800_0000;
const MIN_SAMPLE_SIZE: usize = 16;
const MAX_SAMPLE_SIZE: usize = 4 * 1024 * 1024;
const MAX_SAMPLE_SIZE_U32: u32 = 4 * 1024 * 1024;

// Krawall constants
const KRAWALL_HEADER_SIZE: usize = 18;
const KRAWALL_MIN_FREQ: u32 = 2_000;
const KRAWALL_MAX_FREQ: u32 = 65_536;
const KRAWALL_MAX_VOL: u8 = 64;
const KRAWALL_MAX_LOOP_MODE: u8 = 2;
const KRAWALL_MAX_HQ: u8 = 1;
const KRAWALL_MAX_PACK_GAP: usize = 128;

// GAX FX constants
const GAX_SEED_MIN_LEN: usize = 64;
const GAX_MAX_CONTIG_GAP: usize = 0x1000;
const GAX_BACK_MAX_ZEROS: usize = 16;
const GAX_FWD_MAX_ZEROS: usize = 64;
const GAX_LONG_STREAM_BYTES: usize = 300_000;
const GAX_DEFAULT_RATE_HZ: u32 = 15_768;
const GAX_LONG_STREAM_RATE_HZ: u32 = 22_050;

// Engine Software SFX constants
const ENGINE_SW_MIN_RATE: u32 = 4_000;
const ENGINE_SW_MAX_RATE: u32 = 48_000;
const ENGINE_SW_MIN_ENTRIES: usize = 3;
const ENGINE_SW_MAX_ENTRIES: usize = 4_096;

/// Verified Krawall `Sample` entry discovered via a `Sample* samples[]` pointer table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KrawallVoiceSample {
    /// ROM offset of the master `Sample* samples[]` pointer table.
    pub table_offset: usize,
    /// ROM offset of the 18-byte `Sample` header (4-byte aligned).
    pub header_offset: usize,
    /// ROM offset of the unsigned 8-bit PCM payload (`header_offset + 18`).
    pub offset: usize,
    /// PCM payload length in bytes (`16..=4_194_304`).
    pub size: usize,
    /// Native playback rate (`c2Freq`) in Hz (`2000..=65536`).
    pub sample_rate: u32,
    /// Loop mode (`0` = one-shot, `1` = forward loop, `2` = ping-pong).
    pub loop_mode: u8,
    /// Loop length in bytes (`0` when `loop_mode == 0`).
    pub loop_length: u32,
}

/// Verified Shin'en GAX `{rom_ptr, length}` sample entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GaxFxSample {
    /// ROM offset of the `{rom_ptr, length}` descriptor table.
    pub table_offset: usize,
    /// ROM offset of the unsigned 8-bit PCM payload.
    pub offset: usize,
    /// PCM payload length in bytes (`16..=4_194_304`).
    pub size: usize,
    /// Nominal playback rate in Hz (`22050` for `>= 300,000 B` streams, else `15768`).
    pub sample_rate: u32,
}

/// Verified Engine Software 12-byte self-describing SFX/voice entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineSwSfxSample {
    /// ROM offset of the 12-byte-per-entry descriptor table.
    pub table_offset: usize,
    /// ROM offset of the signed 8-bit PCM payload (`table_offset + rel_offset`).
    pub offset: usize,
    /// PCM payload length in bytes (`16..=4_194_304`).
    pub size: usize,
    /// Native playback rate in Hz (`4000..=48000`).
    pub sample_rate: u32,
}

#[inline]
fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let bytes: [u8; 4] = data.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

#[inline]
fn read_word(data: &[u8], word_idx: usize) -> Option<u32> {
    let byte_off = word_idx.checked_mul(4)?;
    read_u32_le(data, byte_off)
}

/// Check whether `buf` matches unsigned 8-bit mono PCM statistics (`0x80` = silence).
fn is_u8_pcm_sample(buf: &[u8]) -> bool {
    if buf.len() < 64 {
        return true;
    }
    let slice = &buf[..buf.len().min(4096)];
    let mut sum: u64 = 0;
    let mut near80: usize = 0;
    for &b in slice {
        sum += u64::from(b);
        if (0x58..=0xA8).contains(&b) {
            near80 += 1;
        }
    }
    let n = slice.len() as f64;
    let mean = (sum as f64) / n;
    let ratio = (near80 as f64) / n;
    (104.0..=152.0).contains(&mean) && ratio >= 0.45
}

/// Check whether `buf` matches signed 8-bit mono PCM statistics (`0x00` = silence).
fn is_s8_pcm_sample(buf: &[u8]) -> bool {
    if buf.len() < 64 {
        return true;
    }
    let slice = &buf[..buf.len().min(4096)];
    let mut sum: i64 = 0;
    let mut near0: usize = 0;
    for &b in slice {
        let s = b as i8;
        sum += i64::from(s);
        if (-48..=48).contains(&s) {
            near0 += 1;
        }
    }
    let n = slice.len() as f64;
    let mean = (sum as f64) / n;
    let ratio = (near0 as f64) / n;
    (-20.0..=20.0).contains(&mean) && ratio >= 0.45
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ParsedKrawallHeader {
    header_offset: usize,
    data_offset: usize,
    size: usize,
    c2_freq: u32,
    loop_length: u32,
    loop_mode: u8,
}

fn parse_krawall_header_at(rom: &[u8], off: usize) -> Option<ParsedKrawallHeader> {
    if !off.is_multiple_of(4) {
        return None;
    }
    let data_offset = off.checked_add(KRAWALL_HEADER_SIZE)?;
    if data_offset > rom.len() {
        return None;
    }
    let loop_length = read_u32_le(rom, off)?;
    let end_ptr = read_u32_le(rom, off.checked_add(4)?)?;
    let c2_freq = read_u32_le(rom, off.checked_add(8)?)?;

    if end_ptr < ROM_BUS_BASE {
        return None;
    }
    let end_off = (end_ptr - ROM_BUS_BASE) as usize;
    if end_off <= data_offset || end_off > rom.len() {
        return None;
    }
    let size = end_off - data_offset;
    if !(MIN_SAMPLE_SIZE..=MAX_SAMPLE_SIZE).contains(&size) {
        return None;
    }
    if !(KRAWALL_MIN_FREQ..=KRAWALL_MAX_FREQ).contains(&c2_freq) {
        return None;
    }

    let vol = *rom.get(off.checked_add(14)?)?;
    let loop_mode = *rom.get(off.checked_add(16)?)?;
    let hq = *rom.get(off.checked_add(17)?)?;
    if vol > KRAWALL_MAX_VOL || loop_mode > KRAWALL_MAX_LOOP_MODE || hq > KRAWALL_MAX_HQ {
        return None;
    }
    if loop_mode == 0 && loop_length != 0 {
        return None;
    }
    if loop_mode != 0 && (loop_length as usize) > size.saturating_add(64) {
        return None;
    }

    Some(ParsedKrawallHeader {
        header_offset: off,
        data_offset,
        size,
        c2_freq,
        loop_length,
        loop_mode,
    })
}

fn parse_krawall_ptr(rom: &[u8], ptr: u32) -> Option<ParsedKrawallHeader> {
    if ptr < ROM_BUS_BASE || (ptr & 3) != 0 {
        return None;
    }
    let off = (ptr - ROM_BUS_BASE) as usize;
    if off.checked_add(20).is_none_or(|e| e > rom.len()) {
        return None;
    }
    parse_krawall_header_at(rom, off)
}

#[inline]
fn is_aligned_krawall_rom_ptr(ptr: u32, rom_len: usize) -> bool {
    if ptr < ROM_BUS_BASE || (ptr & 3) != 0 {
        return false;
    }
    let off = (ptr - ROM_BUS_BASE) as usize;
    off.checked_add(20).is_some_and(|e| e <= rom_len)
}

/// Scan a GBA ROM for Krawall `Sample* samples[]` pointer tables (`audio.krawall-voice`).
pub fn scan_krawall_voice(rom: &[u8]) -> Vec<KrawallVoiceSample> {
    let rom_len = rom.len();
    if rom_len < 64 {
        return Vec::new();
    }
    let word_count = rom_len / 4;
    if word_count < 4 {
        return Vec::new();
    }

    let mut samples_by_off: BTreeMap<usize, KrawallVoiceSample> = BTreeMap::new();
    let mut idx = 0usize;

    while idx + 3 < word_count {
        let Some(w0) = read_word(rom, idx) else {
            break;
        };
        if !is_aligned_krawall_rom_ptr(w0, rom_len) {
            idx += 1;
            continue;
        }
        let Some(w1) = read_word(rom, idx + 1) else {
            break;
        };
        if !is_aligned_krawall_rom_ptr(w1, rom_len) {
            idx += 2;
            continue;
        }
        let Some(w2) = read_word(rom, idx + 2) else {
            break;
        };
        if !is_aligned_krawall_rom_ptr(w2, rom_len) {
            idx += 3;
            continue;
        }
        let Some(w3) = read_word(rom, idx + 3) else {
            break;
        };
        if !is_aligned_krawall_rom_ptr(w3, rom_len) {
            idx += 4;
            continue;
        }

        if parse_krawall_ptr(rom, w0).is_none() {
            idx += 1;
            continue;
        }
        if parse_krawall_ptr(rom, w1).is_none() {
            idx += 2;
            continue;
        }

        // Walk backward to start of contiguous valid Sample* table.
        let mut start = idx;
        while start > 0 {
            let Some(prev_w) = read_word(rom, start - 1) else {
                break;
            };
            if parse_krawall_ptr(rom, prev_w).is_some() {
                start -= 1;
            } else {
                break;
            }
        }

        // Walk forward across the full table.
        let mut pos = start;
        let mut ents: Vec<ParsedKrawallHeader> = Vec::new();
        while pos < word_count {
            let Some(w) = read_word(rom, pos) else {
                break;
            };
            let Some(hdr) = parse_krawall_ptr(rom, w) else {
                break;
            };
            ents.push(hdr);
            pos += 1;
        }

        // Advance past this maximal contiguous run (pos itself failed validation).
        idx = pos.saturating_add(1);

        if ents.len() < 4 {
            continue;
        }

        // Deduplicate entries by sample header offset.
        ents.sort_unstable();
        ents.dedup();
        if ents.len() < 4 {
            continue;
        }

        // Structural check: packed back-to-back with ~64 bytes of 0x80 guard.
        let mut packed = 0usize;
        for pair in ents.windows(2) {
            let prev_end = pair[0].data_offset.saturating_add(pair[0].size);
            if pair[1].header_offset >= prev_end
                && pair[1].header_offset - prev_end <= KRAWALL_MAX_PACK_GAP
            {
                packed += 1;
            }
        }

        let check_n = ents.len().min(12);
        let mut guard_ok = 0usize;
        for hdr in ents.iter().take(check_n) {
            let end_off = hdr.data_offset.saturating_add(hdr.size);
            let has_guard = end_off
                .checked_add(16)
                .is_some_and(|e16| e16 <= rom_len)
                && rom[end_off..end_off + 16]
                    .iter()
                    .filter(|&&b| b == 0x80)
                    .count()
                    >= 8;
            if has_guard || is_u8_pcm_sample(&rom[hdr.data_offset..end_off]) {
                guard_ok += 1;
            }
        }

        if packed >= (ents.len() / 2).max(2) && guard_ok >= (check_n / 2).max(2) {
            let table_offset = start * 4;
            for hdr in ents {
                samples_by_off.insert(
                    hdr.data_offset,
                    KrawallVoiceSample {
                        table_offset,
                        header_offset: hdr.header_offset,
                        offset: hdr.data_offset,
                        size: hdr.size,
                        sample_rate: hdr.c2_freq,
                        loop_mode: hdr.loop_mode,
                        loop_length: hdr.loop_length,
                    },
                );
            }
        }
    }

    samples_by_off.into_values().collect()
}

/// Validate a single `audio.krawall-voice` extent against its preceding 18-byte Krawall header.
pub fn validate_krawall_voice_in_rom(
    rom: &[u8],
    offset: usize,
    size: usize,
) -> Result<KrawallVoiceSample> {
    if offset < KRAWALL_HEADER_SIZE {
        return Err(Error::InvalidField {
            what: "krawall-voice offset smaller than 18-byte header",
            value: offset as u64,
        });
    }
    if !(MIN_SAMPLE_SIZE..=MAX_SAMPLE_SIZE).contains(&size) {
        return Err(Error::InvalidField {
            what: "krawall-voice sample size out of range",
            value: size as u64,
        });
    }
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::InvalidField {
            what: "krawall-voice offset+size overflow",
            value: offset as u64,
        });
    };
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        });
    }
    let header_offset = offset - KRAWALL_HEADER_SIZE;
    let hdr = parse_krawall_header_at(rom, header_offset).ok_or(Error::InvalidField {
        what: "invalid krawall-voice 18-byte sample header",
        value: header_offset as u64,
    })?;
    if hdr.data_offset != offset || hdr.size != size {
        return Err(Error::InvalidField {
            what: "krawall-voice header end_ptr does not match extent size",
            value: hdr.size as u64,
        });
    }
    Ok(KrawallVoiceSample {
        table_offset: 0,
        header_offset: hdr.header_offset,
        offset: hdr.data_offset,
        size: hdr.size,
        sample_rate: hdr.c2_freq,
        loop_mode: hdr.loop_mode,
        loop_length: hdr.loop_length,
    })
}

#[inline]
fn parse_gax_entry(ptr: u32, len: u32, min_len: usize, rom_len: usize) -> Option<(usize, usize)> {
    if ptr < ROM_BUS_BASE {
        return None;
    }
    let off = (ptr - ROM_BUS_BASE) as usize;
    let sz = len as usize;
    if off >= rom_len || !(min_len..=MAX_SAMPLE_SIZE).contains(&sz) {
        return None;
    }
    if off.checked_add(sz).is_none_or(|e| e > rom_len) {
        return None;
    }
    Some((off, sz))
}

/// Scan a GBA ROM for Shin'en GAX `{rom_ptr, length}` sample tables (`audio.gax-fx-sample`),
/// including `{0, 0}` empty slots and standalone FX/speech banks.
pub fn scan_gax_fx_sample(rom: &[u8]) -> Vec<GaxFxSample> {
    let rom_len = rom.len();
    if rom_len < 64 {
        return Vec::new();
    }
    if !rom.windows(3).any(|w| w == b"GAX") {
        return Vec::new();
    }
    let word_count = rom_len / 4;
    if word_count < 6 {
        return Vec::new();
    }

    let mut visited: HashSet<usize> = HashSet::new();
    let mut samples_by_off: BTreeMap<usize, GaxFxSample> = BTreeMap::new();

    for k in 0..word_count - 1 {
        if visited.contains(&k) {
            continue;
        }
        let Some(p0) = read_word(rom, k) else {
            continue;
        };
        let Some(l0) = read_word(rom, k + 1) else {
            continue;
        };
        let Some((off0, len0)) = parse_gax_entry(p0, l0, GAX_SEED_MIN_LEN, rom_len) else {
            continue;
        };
        let Some(end0) = off0.checked_add(len0) else {
            continue;
        };

        // Check if next non-zero entry within 16 slots (stride 2 u32s = 8 bytes) is contiguous.
        let mut next_ok = false;
        for step in 1..=16usize {
            let Some(j) = k.checked_add(step * 2) else {
                break;
            };
            if j + 1 >= word_count {
                break;
            }
            let Some(pk) = read_word(rom, j) else {
                break;
            };
            let Some(lk) = read_word(rom, j + 1) else {
                break;
            };
            if pk == 0 && lk == 0 {
                continue;
            }
            if let Some((offk, _lenk)) = parse_gax_entry(pk, lk, MIN_SAMPLE_SIZE, rom_len) {
                if offk >= end0 && offk - end0 <= GAX_MAX_CONTIG_GAP {
                    next_ok = true;
                }
            }
            break;
        }
        if !next_ok {
            continue;
        }

        // Walk backward to start of table, allowing up to 16 consecutive {0, 0} empty slots.
        let mut start = k;
        let mut zeros = 0usize;
        while start >= 2 {
            let Some(p) = read_word(rom, start - 2) else {
                break;
            };
            let Some(l) = read_word(rom, start - 1) else {
                break;
            };
            if p == 0 && l == 0 {
                zeros += 1;
                if zeros > GAX_BACK_MAX_ZEROS {
                    break;
                }
                start -= 2;
            } else if parse_gax_entry(p, l, MIN_SAMPLE_SIZE, rom_len).is_some() {
                zeros = 0;
                start -= 2;
            } else {
                break;
            }
        }
        // Trim leading {0, 0} empty slots.
        while start + 1 < word_count
            && read_word(rom, start) == Some(0)
            && read_word(rom, start + 1) == Some(0)
        {
            start += 2;
        }

        // Walk forward across the full table, allowing up to 64 consecutive {0, 0} empty slots.
        let mut pos = start;
        let mut ents: Vec<(usize, usize, usize)> = Vec::new();
        zeros = 0;
        while pos + 1 < word_count {
            let Some(p) = read_word(rom, pos) else {
                break;
            };
            let Some(l) = read_word(rom, pos + 1) else {
                break;
            };
            if p == 0 && l == 0 {
                zeros += 1;
                if zeros > GAX_FWD_MAX_ZEROS {
                    break;
                }
            } else if let Some((off, len)) = parse_gax_entry(p, l, MIN_SAMPLE_SIZE, rom_len) {
                zeros = 0;
                ents.push((pos, off, len));
                visited.insert(pos);
            } else {
                break;
            }
            pos += 2;
        }

        if ents.len() < 3 {
            continue;
        }

        // Contiguity: >= 60% (min 2) of consecutive non-null pairs within 0x1000 bytes.
        let contig = ents
            .windows(2)
            .filter(|w| {
                w[0].1
                    .checked_add(w[0].2)
                    .is_some_and(|e0| w[1].1 >= e0 && w[1].1 - e0 <= GAX_MAX_CONTIG_GAP)
            })
            .count();
        let min_contig = ((ents.len() as f64) * 0.6) as usize;
        if contig < min_contig.max(2) {
            continue;
        }

        // Verify payload is U8 PCM (0x80-centered) on up to 10 entries with length >= 256.
        let check_ents: Vec<(usize, usize)> = ents
            .iter()
            .filter(|e| e.2 >= 256)
            .take(10)
            .map(|e| (e.1, e.2))
            .collect();
        if check_ents.is_empty() {
            continue;
        }
        let u8_ok = check_ents
            .iter()
            .filter(|&&(off, sz)| is_u8_pcm_sample(&rom[off..off + sz]))
            .count();
        let min_u8 = ((check_ents.len() as f64) * 0.7) as usize;
        if u8_ok < min_u8.max(2) {
            continue;
        }

        let table_offset = start * 4;
        for &(_, off, sz) in &ents {
            let replace = samples_by_off
                .get(&off)
                .is_none_or(|prev| sz > prev.size);
            if replace {
                let sample_rate = if sz >= GAX_LONG_STREAM_BYTES {
                    GAX_LONG_STREAM_RATE_HZ
                } else {
                    GAX_DEFAULT_RATE_HZ
                };
                samples_by_off.insert(
                    off,
                    GaxFxSample {
                        table_offset,
                        offset: off,
                        size: sz,
                        sample_rate,
                    },
                );
            }
        }
    }

    samples_by_off.into_values().collect()
}

/// Validate a single `audio.gax-fx-sample` extent in a GAX ROM.
pub fn validate_gax_fx_sample_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    if !(MIN_SAMPLE_SIZE..=MAX_SAMPLE_SIZE).contains(&size) {
        return Err(Error::InvalidField {
            what: "gax-fx-sample size out of range",
            value: size as u64,
        });
    }
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::InvalidField {
            what: "gax-fx-sample offset+size overflow",
            value: offset as u64,
        });
    };
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        });
    }
    if !rom.windows(3).any(|w| w == b"GAX") {
        return Err(Error::InvalidField {
            what: "gax-fx-sample ROM missing ASCII GAX marker",
            value: 0,
        });
    }
    Ok(())
}

/// Scan a GBA ROM for Engine Software 12-byte self-describing SFX/voice banks
/// (`audio.engine-sw-sfx`).
pub fn scan_engine_sw_sfx(rom: &[u8]) -> Vec<EngineSwSfxSample> {
    let rom_len = rom.len();
    if rom_len < 64 {
        return Vec::new();
    }
    let word_count = rom_len / 4;
    if word_count < 9 {
        return Vec::new();
    }

    let mut visited: HashSet<usize> = HashSet::new();
    let mut samples_by_off: BTreeMap<usize, EngineSwSfxSample> = BTreeMap::new();

    for k in 0..=word_count - 7 {
        if visited.contains(&k) {
            continue;
        }
        let Some(o0) = read_word(rom, k) else {
            continue;
        };
        let Some(l0) = read_word(rom, k + 1) else {
            continue;
        };
        let Some(r0) = read_word(rom, k + 2) else {
            continue;
        };
        if !(MIN_SAMPLE_SIZE as u32..=MAX_SAMPLE_SIZE_U32).contains(&l0)
            || !(ENGINE_SW_MIN_RATE..=ENGINE_SW_MAX_RATE).contains(&r0)
        {
            continue;
        }
        let Some(o1) = read_word(rom, k + 3) else {
            continue;
        };
        if o0.checked_add(l0) != Some(o1) {
            continue;
        }
        let Some(l1) = read_word(rom, k + 4) else {
            continue;
        };
        let Some(r1) = read_word(rom, k + 5) else {
            continue;
        };
        if !(MIN_SAMPLE_SIZE as u32..=MAX_SAMPLE_SIZE_U32).contains(&l1)
            || !(ENGINE_SW_MIN_RATE..=ENGINE_SW_MAX_RATE).contains(&r1)
        {
            continue;
        }
        let Some(o2) = read_word(rom, k + 6) else {
            continue;
        };
        if o1.checked_add(l1) != Some(o2) {
            continue;
        }

        // Walk backward to start of 12-byte table.
        let mut start = k;
        while start >= 3 {
            let Some(po) = read_word(rom, start - 3) else {
                break;
            };
            let Some(pl) = read_word(rom, start - 2) else {
                break;
            };
            let Some(pr) = read_word(rom, start - 1) else {
                break;
            };
            let Some(co) = read_word(rom, start) else {
                break;
            };
            if (MIN_SAMPLE_SIZE as u32..=MAX_SAMPLE_SIZE_U32).contains(&pl)
                && (ENGINE_SW_MIN_RATE..=ENGINE_SW_MAX_RATE).contains(&pr)
                && po.checked_add(pl) == Some(co)
            {
                start -= 3;
            } else {
                break;
            }
        }

        let Some(first_rel_u32) = read_word(rom, start) else {
            continue;
        };
        let first_rel = first_rel_u32 as usize;
        if first_rel < 36 || !first_rel.is_multiple_of(12) {
            continue;
        }
        let n_entries = first_rel / 12;
        if !(ENGINE_SW_MIN_ENTRIES..=ENGINE_SW_MAX_ENTRIES).contains(&n_entries) {
            continue;
        }
        let Some(table_words) = n_entries.checked_mul(3) else {
            continue;
        };
        if start.checked_add(table_words).is_none_or(|e| e > word_count) {
            continue;
        }

        let table_off = start * 4;
        let mut ents: Vec<(usize, usize, u32)> = Vec::with_capacity(n_entries);
        let mut ok = true;
        let mut prev_end: Option<usize> = None;

        for i in 0..n_entries {
            let entry_word = start + i * 3;
            let (Some(o_u32), Some(l_u32), Some(r)) = (
                read_word(rom, entry_word),
                read_word(rom, entry_word + 1),
                read_word(rom, entry_word + 2),
            ) else {
                ok = false;
                break;
            };
            let o = o_u32 as usize;
            let l = l_u32 as usize;
            if !(MIN_SAMPLE_SIZE..=MAX_SAMPLE_SIZE).contains(&l)
                || !(ENGINE_SW_MIN_RATE..=ENGINE_SW_MAX_RATE).contains(&r)
            {
                ok = false;
                break;
            }
            if let Some(pe) = prev_end {
                if o != pe {
                    ok = false;
                    break;
                }
            }
            let Some(abs_off) = table_off.checked_add(o) else {
                ok = false;
                break;
            };
            let Some(abs_end) = abs_off.checked_add(l) else {
                ok = false;
                break;
            };
            if abs_end > rom_len {
                ok = false;
                break;
            }
            let Some(next_rel_end) = o.checked_add(l) else {
                ok = false;
                break;
            };
            ents.push((abs_off, l, r));
            prev_end = Some(next_rel_end);
        }

        if !ok {
            continue;
        }

        for i in 0..n_entries {
            visited.insert(start + i * 3);
        }

        // Verify S8 PCM payload on up to 10 entries with length >= 256.
        let check_ents: Vec<(usize, usize)> = ents
            .iter()
            .filter(|e| e.1 >= 256)
            .take(10)
            .map(|e| (e.0, e.1))
            .collect();
        if !check_ents.is_empty() {
            let s8_ok = check_ents
                .iter()
                .filter(|&&(off, sz)| is_s8_pcm_sample(&rom[off..off + sz]))
                .count();
            let min_s8 = ((check_ents.len() as f64) * 0.6) as usize;
            if s8_ok < min_s8.max(2) {
                continue;
            }
        }

        for (off, sz, rate) in ents {
            samples_by_off.insert(
                off,
                EngineSwSfxSample {
                    table_offset: table_off,
                    offset: off,
                    size: sz,
                    sample_rate: rate,
                },
            );
        }
    }

    samples_by_off.into_values().collect()
}

/// Validate a single `audio.engine-sw-sfx` extent in a ROM.
pub fn validate_engine_sw_sfx_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    if !(MIN_SAMPLE_SIZE..=MAX_SAMPLE_SIZE).contains(&size) {
        return Err(Error::InvalidField {
            what: "engine-sw-sfx size out of range",
            value: size as u64,
        });
    }
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::InvalidField {
            what: "engine-sw-sfx offset+size overflow",
            value: offset as u64,
        });
    };
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        });
    }
    Ok(())
}

/// Convert signed 8-bit PCM (`0x00` = silence) to unsigned 8-bit PCM (`0x80` = silence)
/// suitable for standard 8-bit RIFF/WAVE files.
#[must_use]
pub fn s8_to_u8_pcm(s8_pcm: &[u8]) -> Vec<u8> {
    s8_pcm.iter().map(|&b| b.wrapping_add(0x80)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_u8_sine_pcm(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| {
                // Smooth triangle wave around 0x80 with amplitude 24 (well within [0x58, 0xA8]).
                let phase = (i % 32) as i32;
                let delta = if phase < 16 {
                    phase * 3 - 24
                } else {
                    (32 - phase) * 3 - 24
                };
                (128 + delta) as u8
            })
            .collect()
    }

    fn make_s8_sine_pcm(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| {
                // Smooth triangle wave around 0 with amplitude 24 (well within [-48, 48]).
                let phase = (i % 32) as i32;
                let delta = if phase < 16 {
                    phase * 3 - 24
                } else {
                    (32 - phase) * 3 - 24
                };
                (delta as i8) as u8
            })
            .collect()
    }

    fn build_synthetic_krawall_rom() -> (Vec<u8>, Vec<(usize, usize, u32)>) {
        let mut rom = vec![0u8; 0x10000];
        let table_off = 0x0400usize;
        let mut cur = 0x1000usize;
        let specs: [(usize, u32, u8, u32); 5] = [
            (512, 16_002, 0, 0),
            (1024, 16_002, 1, 256),
            (768, 11_025, 0, 0),
            (2048, 16_384, 2, 512),
            (640, 8_363, 0, 0),
        ];
        let mut expected = Vec::new();
        for (i, &(sz, freq, loop_mode, loop_len)) in specs.iter().enumerate() {
            // Align header to 4 bytes
            cur = (cur + 3) & !3;
            let hdr_off = cur;
            let data_off = hdr_off + KRAWALL_HEADER_SIZE;
            let end_off = data_off + sz;
            let end_ptr = ROM_BUS_BASE + end_off as u32;

            rom[hdr_off..hdr_off + 4].copy_from_slice(&loop_len.to_le_bytes());
            rom[hdr_off + 4..hdr_off + 8].copy_from_slice(&end_ptr.to_le_bytes());
            rom[hdr_off + 8..hdr_off + 12].copy_from_slice(&freq.to_le_bytes());
            rom[hdr_off + 12..hdr_off + 14].copy_from_slice(&0u16.to_le_bytes());
            rom[hdr_off + 14] = 64; // volDefault
            rom[hdr_off + 15] = 64; // pan
            rom[hdr_off + 16] = loop_mode;
            rom[hdr_off + 17] = 1; // hq

            let pcm = make_u8_sine_pcm(sz);
            rom[data_off..end_off].copy_from_slice(&pcm);
            // 64-byte 0x80 interpolation guard
            for b in &mut rom[end_off..end_off + 64] {
                *b = 0x80;
            }

            let ptr = ROM_BUS_BASE + hdr_off as u32;
            let p_off = table_off + i * 4;
            rom[p_off..p_off + 4].copy_from_slice(&ptr.to_le_bytes());
            expected.push((data_off, sz, freq));
            cur = end_off + 64;
        }
        (rom, expected)
    }

    #[test]
    fn krawall_voice_detects_and_validates_synthetic_table() {
        let (rom, expected) = build_synthetic_krawall_rom();
        let found = scan_krawall_voice(&rom);
        assert_eq!(found.len(), expected.len());
        for (s, &(off, sz, freq)) in found.iter().zip(expected.iter()) {
            assert_eq!(s.offset, off);
            assert_eq!(s.size, sz);
            assert_eq!(s.sample_rate, freq);
            assert_eq!(s.table_offset, 0x0400);
            let v = validate_krawall_voice_in_rom(&rom, s.offset, s.size).unwrap();
            assert_eq!(v.sample_rate, freq);
        }
    }

    #[test]
    fn krawall_voice_rejects_malformed_and_fewer_than_4() {
        assert!(scan_krawall_voice(&[]).is_empty());
        assert!(scan_krawall_voice(&[0u8; 63]).is_empty());

        // Corrupt volDefault > 64 on 2 of 5 entries so only 3 valid entries remain
        let (mut rom, expected) = build_synthetic_krawall_rom();
        rom[expected[0].0 - KRAWALL_HEADER_SIZE + 14] = 65;
        rom[expected[1].0 - KRAWALL_HEADER_SIZE + 14] = 99;
        assert!(scan_krawall_voice(&rom).is_empty());

        // Corrupt loop == 0 with non-zero loopLength -> validator rejects
        let (mut rom2, expected2) = build_synthetic_krawall_rom();
        let hdr0 = expected2[0].0 - KRAWALL_HEADER_SIZE;
        rom2[hdr0..hdr0 + 4].copy_from_slice(&128u32.to_le_bytes());
        assert!(validate_krawall_voice_in_rom(&rom2, expected2[0].0, expected2[0].1).is_err());

        // Overflow / out-of-bounds validator checks
        assert!(validate_krawall_voice_in_rom(&rom2, 4, 32).is_err());
        assert!(validate_krawall_voice_in_rom(&rom2, usize::MAX, 32).is_err());
    }

    #[test]
    fn gax_fx_sample_detects_with_empty_slots_and_rate_heuristic() {
        let mut rom = vec![0u8; 0x80000];
        rom[0x200..0x20E].copy_from_slice(b"GAX Sound 3.05");

        let table_off = 0x0400usize;
        let mut cur = 0x1000usize;
        // 4 samples with {0, 0} empty slots in between, including one >= 300,000 B stream
        let slots: [Option<usize>; 7] = [
            Some(512),
            None, // {0, 0} gap
            None, // {0, 0} gap
            Some(1024),
            Some(300_512),
            None,
            Some(768),
        ];
        let mut expected = Vec::new();
        for (slot_idx, opt_sz) in slots.iter().enumerate() {
            let e_off = table_off + slot_idx * 8;
            if let Some(sz) = *opt_sz {
                let pcm = make_u8_sine_pcm(sz);
                rom[cur..cur + sz].copy_from_slice(&pcm);
                let ptr = ROM_BUS_BASE + cur as u32;
                rom[e_off..e_off + 4].copy_from_slice(&ptr.to_le_bytes());
                rom[e_off + 4..e_off + 8].copy_from_slice(&(sz as u32).to_le_bytes());
                let exp_rate = if sz >= GAX_LONG_STREAM_BYTES {
                    GAX_LONG_STREAM_RATE_HZ
                } else {
                    GAX_DEFAULT_RATE_HZ
                };
                expected.push((cur, sz, exp_rate));
                cur += sz + 0x40; // inter-sample guard <= 0x1000
            } else {
                rom[e_off..e_off + 8].fill(0);
            }
        }

        let found = scan_gax_fx_sample(&rom);
        assert_eq!(found.len(), expected.len());
        for (s, &(off, sz, rate)) in found.iter().zip(expected.iter()) {
            assert_eq!(s.offset, off);
            assert_eq!(s.size, sz);
            assert_eq!(s.sample_rate, rate);
            assert!(validate_gax_fx_sample_in_rom(&rom, s.offset, s.size).is_ok());
        }

        // Removing the ASCII "GAX" marker must reject the ROM cleanly.
        rom[0x200..0x203].copy_from_slice(b"XXX");
        assert!(scan_gax_fx_sample(&rom).is_empty());
        assert!(validate_gax_fx_sample_in_rom(&rom, expected[0].0, expected[0].1).is_err());
    }

    #[test]
    fn gax_fx_sample_rejects_non_pcm_payload() {
        let mut rom = vec![0u8; 0x8000];
        rom[0x200..0x203].copy_from_slice(b"GAX");
        let table_off = 0x0400usize;
        let mut cur = 0x1000usize;
        for i in 0..4 {
            let sz = 512usize;
            // All-zero payload fails U8 PCM mean check (mean == 0, not in [104, 152])
            let ptr = ROM_BUS_BASE + cur as u32;
            let e_off = table_off + i * 8;
            rom[e_off..e_off + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[e_off + 4..e_off + 8].copy_from_slice(&(sz as u32).to_le_bytes());
            cur += sz;
        }
        assert!(scan_gax_fx_sample(&rom).is_empty());
    }

    #[test]
    fn engine_sw_sfx_detects_exact_12b_bank_and_rejects_gaps() {
        let mut rom = vec![0u8; 0x10000];
        let table_off = 0x0800usize;
        let specs: [(usize, u32); 4] = [
            (512, 8_000),
            (1024, 11_025),
            (768, 22_050),
            (640, 44_100),
        ];
        let n = specs.len();
        let mut rel = n * 12;
        let mut expected = Vec::new();
        for (i, &(sz, rate)) in specs.iter().enumerate() {
            let e_off = table_off + i * 12;
            rom[e_off..e_off + 4].copy_from_slice(&(rel as u32).to_le_bytes());
            rom[e_off + 4..e_off + 8].copy_from_slice(&(sz as u32).to_le_bytes());
            rom[e_off + 8..e_off + 12].copy_from_slice(&rate.to_le_bytes());

            let abs_off = table_off + rel;
            let pcm = make_s8_sine_pcm(sz);
            rom[abs_off..abs_off + sz].copy_from_slice(&pcm);
            expected.push((abs_off, sz, rate));
            rel += sz;
        }

        let found = scan_engine_sw_sfx(&rom);
        assert_eq!(found.len(), expected.len());
        for (s, &(off, sz, rate)) in found.iter().zip(expected.iter()) {
            assert_eq!(s.table_offset, table_off);
            assert_eq!(s.offset, off);
            assert_eq!(s.size, sz);
            assert_eq!(s.sample_rate, rate);
            assert!(validate_engine_sw_sfx_in_rom(&rom, s.offset, s.size).is_ok());
        }

        // Convert S8 -> U8 PCM check
        let u8_wav = s8_to_u8_pcm(&[0x00, 0x7F, 0x80, 0xFF]);
        assert_eq!(u8_wav, vec![0x80, 0xFF, 0x00, 0x7F]);

        // Break exact contiguity by 1 byte on entry 3 -> must reject the whole bank
        let mut broken = rom.clone();
        let bad_rel = (n * 12 + 512 + 1024 + 768 + 1) as u32;
        broken[table_off + 3 * 12..table_off + 3 * 12 + 4].copy_from_slice(&bad_rel.to_le_bytes());
        assert!(scan_engine_sw_sfx(&broken).is_empty());

        // Fill payload with constant 0x7F (+127) -> fails S8 PCM check
        let mut non_pcm = rom;
        for &(off, sz, _) in &expected {
            non_pcm[off..off + sz].fill(0x7F);
        }
        assert!(scan_engine_sw_sfx(&non_pcm).is_empty());
    }
}
