//! Engine Software / Bob Koon EIRE v2.0 DirectSound sample pool scanning,
//! signed 8-bit PCM extraction, WAV16 export, and SoundFont 2.04 soundbank
//! compilation.
//!
//! Retail EIRE v2.0 GBA ROMs pack instruments into contiguous 4-byte-aligned
//! banks of 124-byte (`0x7C`) [`engine_sw_audio::EngineSwSampleHeader`]
//! descriptors followed immediately at `+0x7C` by inline signed 8-bit PCM.

#![deny(unsafe_code)]

use std::collections::HashSet;

use engine_sw_audio::{
    EngineSwSampleHeader, EngineSwVersion, ENGINE_SW_HEADER_SIZE, ENGINE_SW_MIX_RATE,
};
use formatkit_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::encode_wav_i16_mono;
use crate::sf2::{
    compile_custom_samples_soundfont, extract_rom_title, RawSoundFontSample, SoundFontExport,
};

/// Minimum accepted EIRE instrument PCM length in bytes.
const MIN_SAMPLE_BYTES: usize = 32;

/// Maximum accepted EIRE instrument/SFX PCM length in bytes (`2 MiB`).
const MAX_SAMPLE_BYTES: usize = 2 * 1024 * 1024;

/// Minimum number of chained 124-byte EIRE instruments required to accept a bank.
const MIN_CHAIN_LEN: usize = 3;

/// Minimum number of zero bytes expected in the 100-byte envelope tail (`+24..+124`).
const MIN_ENVELOPE_TAIL_ZEROS: usize = 50;

/// Extracted Engine Software EIRE v2.0 signed 8-bit PCM sample entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSwSampleEntry {
    /// Sample index within the detected pool.
    pub index: usize,
    /// Absolute ROM file offset where the 124-byte `EngineSwSampleHeader` begins.
    pub rom_offset: usize,
    /// Absolute ROM file offset where the inline signed 8-bit PCM payload begins.
    pub sample_start_offset: usize,
    /// Sample payload length in bytes.
    pub size: usize,
    /// Playback sample rate in Hz (`ENGINE_SW_MIX_RATE` = 21,024 Hz).
    pub sample_rate: u32,
    /// MIDI root note (`60` = Middle C / C4).
    pub root_key: u8,
    /// Default volume byte (`0..=64`).
    pub vol_default: u8,
    /// Default pan (`-64..=63`).
    pub pan_default: i8,
    /// Signed pitch offset byte from header `+14`.
    pub pitch_offset: i8,
    /// Optional loop range `(loop_start, loop_end)` in samples.
    pub loop_range: Option<(u32, u32)>,
    /// Extracted raw signed 8-bit linear mono PCM samples.
    pub pcm_data: Vec<i8>,
}

/// Exact 16-byte middle anchor of the Engine Software EIRE v1.x ARM mixer
/// prologue (`ldmia r1, {r2, r5}; add r3, r0, r5; str r3, [r1, #4]; ldr r6, [r1, #0x10]`).
const EIRE_V1_MIXER_MID_SIG: [u8; 16] = [
    0x24, 0x00, 0x91, 0xe8, 0x05, 0x30, 0x80, 0xe0, 0x04, 0x30, 0x81, 0xe5, 0x10, 0x60, 0x91, 0xe5,
];

/// Detect the Engine Software EIRE v1.x ARM7TDMI software mixer prologue
/// (`stmfd sp!, {r0-r2, r4-r11}; ldr r1, [pc, #imm]; ldmia r1, {r2, r5}; ...`).
///
/// Captures early EIRE v1.x builds (e.g., *Mission Impossible: Operation Surma*,
/// *James Pond: Codename Robocod*, *Animaniacs*, *Spirits & Spells*, *xXx*,
/// *Max Payne*, *Bionicle*) that share the same 124-byte `EngineSwSampleHeader`
/// format as EIRE v2.0.
pub fn has_engine_sw_v1_mixer(rom: &[u8]) -> bool {
    if rom.len() < 32 {
        return false;
    }
    let mut start = 8usize;
    while start + 24 <= rom.len() {
        let Some(rel) = rom[start..]
            .windows(EIRE_V1_MIXER_MID_SIG.len())
            .position(|w| w == EIRE_V1_MIXER_MID_SIG)
        else {
            break;
        };
        let mid = start + rel;
        if mid >= 8 && mid + 24 <= rom.len() {
            let w0 = u32::from_le_bytes([rom[mid - 8], rom[mid - 7], rom[mid - 6], rom[mid - 5]]);
            let w1 = u32::from_le_bytes([rom[mid - 4], rom[mid - 3], rom[mid - 2], rom[mid - 1]]);
            let w6 =
                u32::from_le_bytes([rom[mid + 16], rom[mid + 17], rom[mid + 18], rom[mid + 19]]);
            let w7 =
                u32::from_le_bytes([rom[mid + 20], rom[mid + 21], rom[mid + 22], rom[mid + 23]]);
            if matches!(w0, 0xe92d_0ff6 | 0xe92d_0ff7)
                && (w1 & 0xFFFF_F000) == 0xe59f_1000
                && (w6 & 0xFFFF_F000) == 0xe59f_c000
                && w7 == 0xe1a0_400c
            {
                return true;
            }
        }
        start = mid + 4;
    }
    false
}

/// Detect early EIRE v1.x ROMs that carry an explicit Engine Software driver credit
/// (`"Sound Driver by Engine Software"` or `"ENGINE SOFTWARE BV"`) corroborated by a
/// valid chained 124-byte EIRE instrument bank.
pub fn has_engine_sw_v1_tag_with_bank(rom: &[u8]) -> bool {
    const TAG_DRV: &[u8] = b"Sound Driver by Engine Software";
    const TAG_BV: &[u8] = b"ENGINE SOFTWARE BV";
    let has_tag = (rom.len() >= TAG_DRV.len() && rom.windows(TAG_DRV.len()).any(|w| w == TAG_DRV))
        || (rom.len() >= TAG_BV.len() && rom.windows(TAG_BV.len()).any(|w| w == TAG_BV));
    has_tag && !scan_engine_sw_soundpool(rom).is_empty()
}

/// Detect whether a GBA ROM uses the Engine Software / Bob Koon EIRE engine (v1.x or v2.0).
pub fn detect_engine_sw_engine(rom: &[u8]) -> bool {
    EngineSwVersion::detect_from_bytes(rom).is_some()
        || has_engine_sw_v1_mixer(rom)
        || has_engine_sw_v1_tag_with_bank(rom)
}

/// Validate a candidate 124-byte (`0x7C`) EIRE instrument header at `off` within `rom`.
fn parse_valid_engine_sw_header(rom: &[u8], off: usize) -> Option<EngineSwSampleHeader> {
    let hdr_slice = rom.get(off..off.checked_add(ENGINE_SW_HEADER_SIZE)?)?;
    let hdr = EngineSwSampleHeader::parse(hdr_slice).ok()?;

    let length = hdr.length as usize;
    if !(MIN_SAMPLE_BYTES..=MAX_SAMPLE_BYTES).contains(&length) {
        return None;
    }
    if hdr.loop_start > hdr.length || hdr.loop_length > hdr.length - hdr.loop_start {
        return None;
    }
    if hdr.vol_default > 64 || !(-48..=48).contains(&hdr.pitch_offset) {
        return None;
    }

    let pcm_start = off.checked_add(ENGINE_SW_HEADER_SIZE)?;
    let pcm_end = pcm_start.checked_add(length)?;
    if pcm_end > rom.len() {
        return None;
    }

    // Retail EIRE 124-byte instrument headers carry a 0xFFFF envelope terminator
    // at bytes +22..+24 and a predominantly zero-padded envelope table in +24..+124.
    if hdr_slice[22] != 0xFF || hdr_slice[23] != 0xFF {
        return None;
    }
    let tail_zeros = hdr_slice[24..ENGINE_SW_HEADER_SIZE]
        .iter()
        .filter(|&&b| b == 0)
        .count();
    if tail_zeros < MIN_ENVELOPE_TAIL_ZEROS {
        return None;
    }

    Some(hdr)
}

/// Scan unconditionally for `0x21 0x01` EIRE music banks (present in both Mono and Stereo v2.0 ROMs).
fn scan_eire_music_banks(
    rom: &[u8],
    seen: &mut HashSet<usize>,
    out: &mut Vec<EngineSwSampleEntry>,
) {
    let rlen = rom.len();
    if rlen < 4 + ENGINE_SW_HEADER_SIZE + MIN_SAMPLE_BYTES {
        return;
    }

    let mut off = 0usize;
    while off + 8 <= rlen {
        if rom[off] != 0x21 || rom[off + 1] != 0x01 {
            off += 4;
            continue;
        }
        let song_count = rom[off + 2] as usize;
        let sample_count = rom[off + 3] as usize;
        if song_count == 0 || song_count > 64 || sample_count == 0 || sample_count > 128 {
            off += 4;
            continue;
        }

        let Some(samples_start) = off.checked_add(4 + song_count * 4) else {
            off += 4;
            continue;
        };
        if samples_start + ENGINE_SW_HEADER_SIZE > rlen {
            off += 4;
            continue;
        }

        // Validate song relative offsets: strictly increasing and past the song table.
        let mut first_song_off = 0usize;
        let mut prev_rel = 4 + song_count * 4;
        let mut songs_ok = true;
        for s_idx in 0..song_count {
            let p = off + 4 + s_idx * 4;
            let rel = u32::from_le_bytes([rom[p], rom[p + 1], rom[p + 2], rom[p + 3]]) as usize;
            if rel <= prev_rel || off.checked_add(rel).is_none_or(|a| a + 8 > rlen) {
                songs_ok = false;
                break;
            }
            if s_idx == 0 {
                first_song_off = off + rel;
            }
            prev_rel = rel;
        }
        if !songs_ok {
            off += 4;
            continue;
        }

        // Walk `sample_count` contiguous 124-byte music sample headers.
        struct ParsedMusicSample {
            hdr_off: usize,
            pcm_start: usize,
            pcm_len: usize,
            vol: u8,
            pan: i8,
            finetune: i8,
            loop_range: Option<(u32, u32)>,
        }
        let mut cur = samples_start;
        let mut parsed: Vec<ParsedMusicSample> = Vec::with_capacity(sample_count);
        let mut all_ok = true;
        for _ in 0..sample_count {
            if cur + ENGINE_SW_HEADER_SIZE > first_song_off || cur + ENGINE_SW_HEADER_SIZE > rlen {
                all_ok = false;
                break;
            }
            let hdr_slice = &rom[cur..cur + ENGINE_SW_HEADER_SIZE];
            if hdr_slice.iter().all(|&b| b == 0xFF) {
                all_ok = false;
                break;
            }
            let pcm_len = u32::from_le_bytes([hdr_slice[0], hdr_slice[1], hdr_slice[2], hdr_slice[3]]) as usize;
            let loop_start = u32::from_le_bytes([hdr_slice[4], hdr_slice[5], hdr_slice[6], hdr_slice[7]]);
            let loop_len = u32::from_le_bytes([hdr_slice[8], hdr_slice[9], hdr_slice[10], hdr_slice[11]]);
            let vol = hdr_slice[12];
            let raw_pan = hdr_slice[13];
            let finetune = hdr_slice[14] as i8;

            if pcm_len > MAX_SAMPLE_BYTES || vol > 64 {
                all_ok = false;
                break;
            }
            if loop_len > 0 && (loop_start as usize).saturating_add(loop_len as usize) > pcm_len {
                all_ok = false;
                break;
            }
            let pcm_start = cur + ENGINE_SW_HEADER_SIZE;
            let Some(pcm_end) = pcm_start.checked_add(pcm_len) else {
                all_ok = false;
                break;
            };
            if pcm_end > first_song_off || pcm_end > rlen {
                all_ok = false;
                break;
            }
            let pan = ((raw_pan >> 1) as i16 - 64).clamp(-64, 63) as i8;
            let loop_range = if loop_len > 0 {
                Some((loop_start, loop_start.saturating_add(loop_len)))
            } else {
                None
            };
            if pcm_len > 0 {
                parsed.push(ParsedMusicSample {
                    hdr_off: cur,
                    pcm_start,
                    pcm_len,
                    vol,
                    pan,
                    finetune,
                    loop_range,
                });
            }
            cur = (pcm_end + 3) & !3;
        }

        // The sample block must land right at (or within 16 bytes of) the first song header.
        if all_ok && !parsed.is_empty() && cur <= first_song_off && first_song_off - cur <= 16 {
            for s in parsed {
                if !seen.insert(s.pcm_start) {
                    continue;
                }
                let index = out.len();
                out.push(EngineSwSampleEntry {
                    index,
                    rom_offset: s.hdr_off,
                    sample_start_offset: s.pcm_start,
                    size: s.pcm_len,
                    sample_rate: ENGINE_SW_MIX_RATE,
                    root_key: 60,
                    vol_default: s.vol,
                    pan_default: s.pan,
                    pitch_offset: s.finetune,
                    loop_range: s.loop_range,
                    pcm_data: rom[s.pcm_start..s.pcm_start + s.pcm_len]
                        .iter()
                        .map(|&b| b as i8)
                        .collect(),
                });
            }
            off = first_song_off.max(off + 4);
        } else {
            off += 4;
        }
    }
}

/// Scan unconditionally for 12-byte `{rel_off, len, rate_hz}` EIRE SFX banks
/// (`rel_off[0] == N * 12`, monotonic offsets, `rate_hz in 4000..=44100`).
fn scan_eire_sfx_banks(
    rom: &[u8],
    seen: &mut HashSet<usize>,
    out: &mut Vec<EngineSwSampleEntry>,
) {
    let rlen = rom.len();
    if rlen < 36 {
        return;
    }

    let mut off = 0usize;
    while off + 36 <= rlen {
        let r0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        let l0 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]) as usize;
        let hz0 = u32::from_le_bytes([rom[off + 8], rom[off + 9], rom[off + 10], rom[off + 11]]);

        if r0 >= 24
            && r0.is_multiple_of(12)
            && (4_000..=44_100).contains(&hz0)
            && (MIN_SAMPLE_BYTES..=MAX_SAMPLE_BYTES).contains(&l0)
        {
            let count = r0 / 12;
            if (2..=512).contains(&count) && off + r0 <= rlen {
                let mut entries: Vec<(usize, usize, u32)> = Vec::with_capacity(count);
                let mut prev_end = r0;
                let mut ok = true;
                for k in 0..count {
                    let e_off = off + k * 12;
                    let rk = u32::from_le_bytes([
                        rom[e_off],
                        rom[e_off + 1],
                        rom[e_off + 2],
                        rom[e_off + 3],
                    ]) as usize;
                    let lk = u32::from_le_bytes([
                        rom[e_off + 4],
                        rom[e_off + 5],
                        rom[e_off + 6],
                        rom[e_off + 7],
                    ]) as usize;
                    let hzk = u32::from_le_bytes([
                        rom[e_off + 8],
                        rom[e_off + 9],
                        rom[e_off + 10],
                        rom[e_off + 11],
                    ]);
                    if !(4_000..=44_100).contains(&hzk)
                        || !(16..=MAX_SAMPLE_BYTES).contains(&lk)
                        || rk < prev_end
                        || rk > prev_end.saturating_add(16)
                        || off.checked_add(rk).and_then(|v| v.checked_add(lk)).is_none_or(|e| e > rlen)
                    {
                        ok = false;
                        break;
                    }
                    prev_end = rk + lk;
                    entries.push((off + rk, lk, hzk));
                }
                if ok {
                    for (pcm_start, pcm_len, rate_hz) in entries {
                        if !seen.insert(pcm_start) {
                            continue;
                        }
                        let index = out.len();
                        out.push(EngineSwSampleEntry {
                            index,
                            rom_offset: pcm_start,
                            sample_start_offset: pcm_start,
                            size: pcm_len,
                            sample_rate: rate_hz,
                            root_key: 60,
                            vol_default: 64,
                            pan_default: 0,
                            pitch_offset: 0,
                            loop_range: None,
                            pcm_data: rom[pcm_start..pcm_start + pcm_len]
                                .iter()
                                .map(|&b| b as i8)
                                .collect(),
                        });
                    }
                    off = ((off + prev_end + 3) & !3).max(off + 4);
                    continue;
                }
            }
        }
        off += 4;
    }
}

/// Scan a GBA ROM for Engine Software EIRE instrument banks (both Mono DirectSound A
/// `0x21 0x01` music/SFX banks and Stereo v2.0 chained 124-byte banks) and extract their
/// signed 8-bit PCM payloads.
pub fn scan_engine_sw_soundpool(rom: &[u8]) -> Vec<EngineSwSampleEntry> {
    let mut samples = Vec::new();
    let mut seen_pcm_offsets = HashSet::new();

    if let Ok(eire_rom) = engine_sw_audio::parse_mono_rom(rom) {
        for bank_idx in 0..eire_rom.music_bank_count() {
            let Some(iter) = eire_rom.music_samples(bank_idx) else {
                continue;
            };
            for s in iter {
                let pcm_start = s.pcm_offset;
                if s.pcm.is_empty() || !seen_pcm_offsets.insert(pcm_start) {
                    continue;
                }
                let loop_range = if s.header.loop_len > 0 {
                    Some((
                        s.header.loop_start,
                        s.header.loop_start.saturating_add(s.header.loop_len),
                    ))
                } else {
                    None
                };
                let index = samples.len();
                samples.push(EngineSwSampleEntry {
                    index,
                    rom_offset: s.header_offset,
                    sample_start_offset: pcm_start,
                    size: s.pcm.len(),
                    sample_rate: engine_sw_audio::BASE_SAMPLE_RATE_HZ,
                    root_key: engine_sw_audio::ROOT_KEY,
                    vol_default: s.header.default_volume,
                    pan_default: s.header.decoded_pan(),
                    pitch_offset: s.header.finetune,
                    loop_range,
                    pcm_data: s.pcm.iter().map(|&b| b as i8).collect(),
                });
            }
        }

        for bank_idx in 0..eire_rom.sfx_bank_count() {
            let Some(bank) = eire_rom.sfx_bank(bank_idx) else {
                continue;
            };
            for sfx_idx in 0..bank.sample_count {
                let Some(s) = eire_rom.sfx_sample(bank_idx, sfx_idx) else {
                    continue;
                };
                let pcm_start = s.pcm_offset;
                if s.pcm.is_empty() || !seen_pcm_offsets.insert(pcm_start) {
                    continue;
                }
                let index = samples.len();
                samples.push(EngineSwSampleEntry {
                    index,
                    rom_offset: pcm_start,
                    sample_start_offset: pcm_start,
                    size: s.pcm.len(),
                    sample_rate: s.entry.sample_rate,
                    root_key: engine_sw_audio::ROOT_KEY,
                    vol_default: 64,
                    pan_default: 0,
                    pitch_offset: 0,
                    loop_range: None,
                    pcm_data: s.pcm.iter().map(|&b| b as i8).collect(),
                });
            }
        }
    }

    // Unconditionally scan 0x21 0x01 music banks and 12-byte SFX banks (covers Stereo EIRE v2.0 too).
    scan_eire_music_banks(rom, &mut seen_pcm_offsets, &mut samples);
    scan_eire_sfx_banks(rom, &mut seen_pcm_offsets, &mut samples);

    let rlen = rom.len();
    if rlen < ENGINE_SW_HEADER_SIZE + MIN_SAMPLE_BYTES {
        return samples;
    }

    let mut off = 0usize;

    while off + ENGINE_SW_HEADER_SIZE + MIN_SAMPLE_BYTES <= rlen {
        if parse_valid_engine_sw_header(rom, off).is_none() {
            off += 4;
            continue;
        }

        let mut chain: Vec<(usize, EngineSwSampleHeader)> = Vec::new();
        let mut cur = off;
        while let Some(hdr) = parse_valid_engine_sw_header(rom, cur) {
            chain.push((cur, hdr));
            let next = (cur + ENGINE_SW_HEADER_SIZE + hdr.length as usize + 3) & !3;
            if next <= cur || next + ENGINE_SW_HEADER_SIZE > rlen {
                break;
            }
            cur = next;
        }

        if chain.len() >= MIN_CHAIN_LEN {
            let end_cursor = cur;
            for (hdr_off, hdr) in chain {
                let pcm_start = hdr_off + ENGINE_SW_HEADER_SIZE;
                let pcm_len = hdr.length as usize;
                if !seen_pcm_offsets.insert(pcm_start) {
                    continue;
                }
                let pcm_data: Vec<i8> = rom[pcm_start..pcm_start + pcm_len]
                    .iter()
                    .map(|&b| b as i8)
                    .collect();
                let loop_range = if hdr.loop_length > 0 {
                    Some((hdr.loop_start, hdr.loop_start + hdr.loop_length))
                } else {
                    None
                };

                let index = samples.len();
                samples.push(EngineSwSampleEntry {
                    index,
                    rom_offset: hdr_off,
                    sample_start_offset: pcm_start,
                    size: pcm_len,
                    sample_rate: ENGINE_SW_MIX_RATE,
                    root_key: 60,
                    vol_default: hdr.vol_default,
                    pan_default: hdr.pan_default,
                    pitch_offset: hdr.pitch_offset,
                    loop_range,
                    pcm_data,
                });
            }
            off = end_cursor.max(off + 4);
        } else {
            off += 4;
        }
    }

    samples
}

/// Extract all Engine Software EIRE v2.0 samples from a ROM and encode them as
/// standard 16-bit uncompressed mono RIFF WAV files.
///
/// Returns a list of `(sample_index, recommended_filename, wav_bytes)`.
pub fn export_engine_sw_samples_wav16(rom: &[u8]) -> Result<Vec<(usize, String, Vec<u8>)>> {
    let samples = scan_engine_sw_soundpool(rom);
    if samples.is_empty() {
        return Err(Error::InvalidField {
            what: "no_engine_sw_samples_found",
            value: 0,
        });
    }

    let mut out = Vec::with_capacity(samples.len());
    for s in &samples {
        let wav = encode_wav_i16_mono(s.sample_rate, &s.pcm_data)?;
        let name = format!(
            "engine_sw_sample_{:03}_{:06X}.wav",
            s.index, s.sample_start_offset
        );
        out.push((s.index, name, wav));
    }

    Ok(out)
}

/// Compile all extracted Engine Software EIRE v2.0 samples into a standard
/// SoundFont 2.04 (`.sf2`) soundbank.
pub fn compile_engine_sw_soundfont(
    rom: &[u8],
    title_override: Option<&str>,
) -> Result<SoundFontExport> {
    let samples = scan_engine_sw_soundpool(rom);
    if samples.is_empty() {
        return Err(Error::InvalidField {
            what: "no_engine_sw_samples_found",
            value: 0,
        });
    }

    let bank_title = title_override
        .map(str::to_string)
        .unwrap_or_else(|| {
            let t = extract_rom_title(rom);
            format!("{t} (Engine Software EIRE)")
        });

    let raw_samples: Vec<RawSoundFontSample> = samples
        .iter()
        .map(|s| {
            let pcm16: Vec<i16> = s.pcm_data.iter().map(|&b| (b as i16) << 8).collect();
            RawSoundFontSample {
                name: format!("EIRE_{:03}", s.index),
                sample_rate: s.sample_rate,
                root_key: s.root_key,
                loop_range: s.loop_range,
                pcm16,
            }
        })
        .collect();

    compile_custom_samples_soundfont(
        &bank_title,
        "Engine Software EIRE v2.0 DirectSound Engine",
        &raw_samples,
    )
}

/// Verified Engine Software EIRE sound-graph extents recovered from a GBA ROM.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EngineSwGraphExtents {
    /// `(rom_offset, byte_len)` for each verified `0x21 0x01` bank header + song offset table.
    pub song_tables: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each bank's compressed row/channel pattern pool.
    pub pattern_pools: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each verified EIRE song descriptor + pattern pointer arrays.
    pub songs: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each verified 12-byte `{rel_off, len, rate_hz}` SFX table.
    pub sfx_tables: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for verified 124-byte header + inline PCM samples inside `0x21 0x01` banks.
    pub samples: Vec<(usize, usize)>,
}

/// Parse an EIRE song descriptor at `song_off` and return `(exact_byte_len, non_zero_row_ptrs)`.
///
/// Layout:
/// - `+0`: `num_channels` (`1..=16`)
/// - `+1`: `order_len` (`1..=255`)
/// - `+2`: `restart_pos`
/// - `+3`: `num_patterns` (`1..=255`)
/// - `+4`: `speed`, `+5`: `bpm`, `+6..+8`: padding
/// - `+8 .. +8 + align4(order_len)`: order list
/// - Followed by `num_patterns` blocks of `{ row_count: u32, row_rel_offsets: [u32; row_count] }`.
fn parse_eire_song_extent(
    rom: &[u8],
    song_off: usize,
    pat_start_rel: usize,
    first_song_rel: usize,
) -> Option<(usize, usize)> {
    let rlen = rom.len();
    if song_off + 12 > rlen {
        return None;
    }
    let n_ch = rom[song_off];
    let order_len = rom[song_off + 1] as usize;
    let n_pat = rom[song_off + 3] as usize;
    if !(1..=16).contains(&n_ch) || order_len == 0 || n_pat == 0 {
        return None;
    }
    let order_aligned = (order_len + 3) & !3;
    let mut cur = song_off.checked_add(8)?.checked_add(order_aligned)?;
    let mut non_zero_ptrs = 0usize;
    for _ in 0..n_pat {
        if cur + 4 > rlen {
            return None;
        }
        let row_cnt = u32::from_le_bytes([rom[cur], rom[cur + 1], rom[cur + 2], rom[cur + 3]]) as usize;
        if row_cnt > 256 {
            return None;
        }
        cur += 4;
        let ptr_bytes = row_cnt.checked_mul(4)?;
        if cur.checked_add(ptr_bytes)? > rlen {
            return None;
        }
        for r in 0..row_cnt {
            let p = cur + r * 4;
            let rp = u32::from_le_bytes([rom[p], rom[p + 1], rom[p + 2], rom[p + 3]]) as usize;
            if rp != 0 {
                if !(pat_start_rel <= rp && rp < first_song_rel) {
                    return None;
                }
                non_zero_ptrs += 1;
            }
        }
        cur += ptr_bytes;
    }
    Some((cur - song_off, non_zero_ptrs))
}

/// Validate that `slice` is a valid EIRE `0x21 0x01` bank header + relative song offset table.
pub fn validate_engine_sw_song_table_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 8 || !slice.len().is_multiple_of(4) {
        return Err(Error::InvalidField {
            what: "engine_sw_song_table_len",
            value: slice.len() as u64,
        });
    }
    if slice[0] != 0x21 || slice[1] != 0x01 {
        return Err(Error::InvalidField {
            what: "engine_sw_song_table_magic",
            value: u16::from_le_bytes([slice[0], slice[1]]) as u64,
        });
    }
    let sample_count = slice[2] as usize;
    let song_count = slice[3] as usize;
    if sample_count == 0 || song_count == 0 || slice.len() != 4 + song_count * 4 {
        return Err(Error::InvalidField {
            what: "engine_sw_song_table_counts",
            value: ((sample_count as u64) << 8) | song_count as u64,
        });
    }
    let mut prev = 4 + song_count * 4;
    for i in 0..song_count {
        let p = 4 + i * 4;
        let rel = u32::from_le_bytes([slice[p], slice[p + 1], slice[p + 2], slice[p + 3]]) as usize;
        if rel <= prev {
            return Err(Error::InvalidField {
                what: "engine_sw_song_table_order",
                value: rel as u64,
            });
        }
        prev = rel;
    }
    Ok(())
}

/// Validate that `slice` is an exact EIRE song descriptor + pattern row-pointer array.
pub fn validate_engine_sw_song_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 12 {
        return Err(Error::InvalidField {
            what: "engine_sw_song_len",
            value: slice.len() as u64,
        });
    }
    let n_ch = slice[0];
    let order_len = slice[1] as usize;
    let n_pat = slice[3] as usize;
    if !(1..=16).contains(&n_ch) || order_len == 0 || n_pat == 0 {
        return Err(Error::InvalidField {
            what: "engine_sw_song_header",
            value: u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as u64,
        });
    }
    let order_aligned = (order_len + 3) & !3;
    let mut cur = 8usize.saturating_add(order_aligned);
    for _ in 0..n_pat {
        if cur + 4 > slice.len() {
            return Err(Error::InvalidField {
                what: "engine_sw_song_pat_eof",
                value: cur as u64,
            });
        }
        let row_cnt =
            u32::from_le_bytes([slice[cur], slice[cur + 1], slice[cur + 2], slice[cur + 3]])
                as usize;
        if row_cnt > 256 {
            return Err(Error::InvalidField {
                what: "engine_sw_song_row_count",
                value: row_cnt as u64,
            });
        }
        cur = cur.saturating_add(4).saturating_add(row_cnt.saturating_mul(4));
        if cur > slice.len() {
            return Err(Error::InvalidField {
                what: "engine_sw_song_pat_overflow",
                value: cur as u64,
            });
        }
    }
    if cur != slice.len() {
        return Err(Error::InvalidField {
            what: "engine_sw_song_trailing_bytes",
            value: (slice.len() - cur) as u64,
        });
    }
    Ok(())
}

/// Validate that `slice` is a 12-byte `{rel_off, len, rate_hz}` EIRE SFX descriptor table.
pub fn validate_engine_sw_sfx_table_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 24 || !slice.len().is_multiple_of(12) {
        return Err(Error::InvalidField {
            what: "engine_sw_sfx_table_len",
            value: slice.len() as u64,
        });
    }
    let count = slice.len() / 12;
    let r0 = u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as usize;
    if r0 != slice.len() {
        return Err(Error::InvalidField {
            what: "engine_sw_sfx_table_r0",
            value: r0 as u64,
        });
    }
    let mut prev_end = r0;
    for k in 0..count {
        let e = k * 12;
        let rk = u32::from_le_bytes([slice[e], slice[e + 1], slice[e + 2], slice[e + 3]]) as usize;
        let lk = u32::from_le_bytes([slice[e + 4], slice[e + 5], slice[e + 6], slice[e + 7]])
            as usize;
        let hzk = u32::from_le_bytes([slice[e + 8], slice[e + 9], slice[e + 10], slice[e + 11]]);
        if !(4_000..=44_100).contains(&hzk)
            || !(16..=MAX_SAMPLE_BYTES).contains(&lk)
            || rk < prev_end
            || rk > prev_end.saturating_add(16)
        {
            return Err(Error::InvalidField {
                what: "engine_sw_sfx_table_entry",
                value: k as u64,
            });
        }
        prev_end = rk.saturating_add(lk);
    }
    Ok(())
}

/// Scan a verified Engine Software EIRE ROM for `0x21 0x01` music bank headers, song offset
/// tables, compressed pattern pools, exact song descriptors, embedded samples, and 12-byte
/// SFX descriptor tables.
pub fn scan_engine_sw_graph_extents(rom: &[u8]) -> EngineSwGraphExtents {
    let mut out = EngineSwGraphExtents::default();
    let rlen = rom.len();
    if rlen < 4 + ENGINE_SW_HEADER_SIZE + MIN_SAMPLE_BYTES {
        return out;
    }

    let mut seen_banks = HashSet::new();
    let mut seen_samples = HashSet::new();

    // 1. Scan for `0x21 0x01 <sample_count> <song_count>` EIRE music banks.
    let mut off = 0usize;
    while off + 132 <= rlen {
        if rom[off] != 0x21 || rom[off + 1] != 0x01 {
            off += 4;
            continue;
        }
        let sample_count = rom[off + 2] as usize;
        let song_count = rom[off + 3] as usize;
        if sample_count == 0
            || song_count == 0
            || song_count > 200
            || off
                .checked_add(4 + song_count * 4 + ENGINE_SW_HEADER_SIZE)
                .is_none_or(|e| e > rlen)
        {
            off += 4;
            continue;
        }

        let tbl_size = 4 + song_count * 4;
        let samples_start = off + tbl_size;

        // Validate strictly ascending song relative offsets.
        let mut song_rels = Vec::with_capacity(song_count);
        let mut prev_rel = tbl_size + ENGINE_SW_HEADER_SIZE - 1;
        let mut rels_ok = true;
        for s_idx in 0..song_count {
            let p = off + 4 + s_idx * 4;
            let rel = u32::from_le_bytes([rom[p], rom[p + 1], rom[p + 2], rom[p + 3]]) as usize;
            if rel <= prev_rel || off.checked_add(rel).and_then(|a| a.checked_add(12)).is_none_or(|e| e > rlen) {
                rels_ok = false;
                break;
            }
            song_rels.push(rel);
            prev_rel = rel;
        }
        if !rels_ok {
            off += 4;
            continue;
        }

        let first_song_rel = song_rels[0];
        let first_song_off = off + first_song_rel;

        // Walk `sample_count` contiguous 4-byte-aligned 124-byte instrument headers.
        let mut cur = samples_start;
        let mut bank_samples: Vec<(usize, usize)> = Vec::with_capacity(sample_count);
        let mut has_eire_env_sig = false;
        let mut smp_ok = true;
        for _ in 0..sample_count {
            if cur + ENGINE_SW_HEADER_SIZE > first_song_off || cur + ENGINE_SW_HEADER_SIZE > rlen {
                smp_ok = false;
                break;
            }
            let hdr_slice = &rom[cur..cur + ENGINE_SW_HEADER_SIZE];
            if hdr_slice.iter().all(|&b| b == 0xFF) {
                smp_ok = false;
                break;
            }
            let pcm_len =
                u32::from_le_bytes([hdr_slice[0], hdr_slice[1], hdr_slice[2], hdr_slice[3]])
                    as usize;
            let loop_start =
                u32::from_le_bytes([hdr_slice[4], hdr_slice[5], hdr_slice[6], hdr_slice[7]]);
            let loop_len =
                u32::from_le_bytes([hdr_slice[8], hdr_slice[9], hdr_slice[10], hdr_slice[11]]);
            let vol = hdr_slice[12];
            if pcm_len > MAX_SAMPLE_BYTES
                || vol > 64
                || (loop_len > 0
                    && (loop_start as usize).saturating_add(loop_len as usize) > pcm_len)
            {
                smp_ok = false;
                break;
            }
            let Some(pcm_end) = cur.checked_add(ENGINE_SW_HEADER_SIZE).and_then(|s| s.checked_add(pcm_len)) else {
                smp_ok = false;
                break;
            };
            if pcm_end > first_song_off || pcm_end > rlen {
                smp_ok = false;
                break;
            }
            let tail_zeros = hdr_slice[24..ENGINE_SW_HEADER_SIZE]
                .iter()
                .filter(|&&b| b == 0)
                .count();
            if (hdr_slice[22] == 0xFF && hdr_slice[23] == 0xFF) || tail_zeros >= MIN_ENVELOPE_TAIL_ZEROS {
                has_eire_env_sig = true;
            }
            if pcm_len > 0 {
                bank_samples.push((cur, ENGINE_SW_HEADER_SIZE + pcm_len));
            }
            cur = (pcm_end + 3) & !3;
        }
        if !smp_ok || !has_eire_env_sig || bank_samples.is_empty() || cur > first_song_off {
            off += 4;
            continue;
        }

        let pat_start_off = cur;
        let pat_start_rel = pat_start_off - off;

        // Validate every song in the bank and compute exact lengths.
        let mut parsed_songs: Vec<(usize, usize)> = Vec::with_capacity(song_count);
        let mut total_row_ptrs = 0usize;
        let mut songs_ok = true;
        for (j, &rel) in song_rels.iter().enumerate() {
            let song_off = off + rel;
            let Some((slen, nz_ptrs)) =
                parse_eire_song_extent(rom, song_off, pat_start_rel, first_song_rel)
            else {
                songs_ok = false;
                break;
            };
            if let Some(&next_rel) = song_rels.get(j + 1) {
                let expected = next_rel - rel;
                if slen != expected {
                    songs_ok = false;
                    break;
                }
            }
            total_row_ptrs += nz_ptrs;
            parsed_songs.push((song_off, slen));
        }
        if !songs_ok || parsed_songs.is_empty() {
            off += 4;
            continue;
        }
        if first_song_off > pat_start_off && total_row_ptrs == 0 {
            off += 4;
            continue;
        }

        if seen_banks.insert(off) {
            out.song_tables.push((off, tbl_size));
            if first_song_off > pat_start_off {
                out.pattern_pools.push((pat_start_off, first_song_off - pat_start_off));
            }
            let mut bank_end = first_song_off;
            for (so, slen) in parsed_songs {
                out.songs.push((so, slen));
                bank_end = bank_end.max(so + slen);
            }
            for (ho, hsz) in bank_samples {
                if seen_samples.insert(ho) {
                    out.samples.push((ho, hsz));
                }
            }
            off = ((bank_end + 3) & !3).max(off + 4);
            continue;
        }
        off += 4;
    }

    // 2. Scan for 12-byte `{rel_off, len, rate_hz}` EIRE SFX descriptor tables.
    let mut sfx_off = 0usize;
    while sfx_off + 36 <= rlen {
        let r0 = u32::from_le_bytes([
            rom[sfx_off],
            rom[sfx_off + 1],
            rom[sfx_off + 2],
            rom[sfx_off + 3],
        ]) as usize;
        let l0 = u32::from_le_bytes([
            rom[sfx_off + 4],
            rom[sfx_off + 5],
            rom[sfx_off + 6],
            rom[sfx_off + 7],
        ]) as usize;
        let hz0 = u32::from_le_bytes([
            rom[sfx_off + 8],
            rom[sfx_off + 9],
            rom[sfx_off + 10],
            rom[sfx_off + 11],
        ]);
        if r0 >= 24
            && r0.is_multiple_of(12)
            && (4_000..=44_100).contains(&hz0)
            && (MIN_SAMPLE_BYTES..=MAX_SAMPLE_BYTES).contains(&l0)
        {
            let count = r0 / 12;
            if (2..=512).contains(&count) && sfx_off + r0 <= rlen {
                let mut prev_end = r0;
                let mut ok = true;
                for k in 0..count {
                    let e = sfx_off + k * 12;
                    let rk = u32::from_le_bytes([rom[e], rom[e + 1], rom[e + 2], rom[e + 3]])
                        as usize;
                    let lk = u32::from_le_bytes([
                        rom[e + 4],
                        rom[e + 5],
                        rom[e + 6],
                        rom[e + 7],
                    ]) as usize;
                    let hzk = u32::from_le_bytes([
                        rom[e + 8],
                        rom[e + 9],
                        rom[e + 10],
                        rom[e + 11],
                    ]);
                    if !(4_000..=44_100).contains(&hzk)
                        || !(16..=MAX_SAMPLE_BYTES).contains(&lk)
                        || rk < prev_end
                        || rk > prev_end.saturating_add(16)
                        || sfx_off
                            .checked_add(rk)
                            .and_then(|v| v.checked_add(lk))
                            .is_none_or(|end| end > rlen)
                    {
                        ok = false;
                        break;
                    }
                    prev_end = rk + lk;
                }
                if ok {
                    out.sfx_tables.push((sfx_off, r0));
                    sfx_off = ((sfx_off + prev_end + 3) & !3).max(sfx_off + 4);
                    continue;
                }
            }
        }
        sfx_off += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sf2::validate_soundfont;

    #[allow(clippy::too_many_arguments)]
    fn write_eire_instrument(
        rom: &mut [u8],
        off: usize,
        length: usize,
        loop_start: u32,
        loop_length: u32,
        vol: u8,
        pan_raw: u8,
        pitch_offset: i8,
    ) -> usize {
        rom[off..off + 4].copy_from_slice(&(length as u32).to_le_bytes());
        rom[off + 4..off + 8].copy_from_slice(&loop_start.to_le_bytes());
        rom[off + 8..off + 12].copy_from_slice(&loop_length.to_le_bytes());
        rom[off + 12] = vol;
        rom[off + 13] = pan_raw;
        rom[off + 14] = pitch_offset as u8;
        rom[off + 15] = 5;
        rom[off + 16..off + 24].copy_from_slice(&[0x00, 0x04, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);
        for k in 0..length {
            let v = (((k as i32) % 16) - 8) * 7;
            rom[off + ENGINE_SW_HEADER_SIZE + k] = (v as i8) as u8;
        }
        (off + ENGINE_SW_HEADER_SIZE + length + 3) & !3
    }

    fn build_synthetic_engine_sw_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        rom[0xA0..0xAC].copy_from_slice(b"EIREV2TEST\0\0");

        let mut cur = 0x0400usize;
        cur = write_eire_instrument(&mut rom, cur, 64, 0, 0, 64, 128, 0);
        cur = write_eire_instrument(&mut rom, cur, 128, 16, 96, 60, 128, -12);
        let _ = write_eire_instrument(&mut rom, cur, 96, 0, 0, 48, 64, 12);

        rom
    }

    #[test]
    fn scans_chained_eire_instruments_with_metadata() {
        let rom = build_synthetic_engine_sw_rom();
        let samples = scan_engine_sw_soundpool(&rom);
        assert_eq!(samples.len(), 3);

        assert_eq!(samples[0].rom_offset, 0x0400);
        assert_eq!(samples[0].sample_start_offset, 0x0400 + ENGINE_SW_HEADER_SIZE);
        assert_eq!(samples[0].size, 64);
        assert_eq!(samples[0].sample_rate, ENGINE_SW_MIX_RATE);
        assert_eq!(samples[0].vol_default, 64);
        assert_eq!(samples[0].pan_default, 0);
        assert_eq!(samples[0].pitch_offset, 0);
        assert_eq!(samples[0].loop_range, None);
        assert_eq!(samples[0].pcm_data[0], -56);

        assert_eq!(samples[1].size, 128);
        assert_eq!(samples[1].loop_range, Some((16, 112)));
        assert_eq!(samples[1].pitch_offset, -12);

        assert_eq!(samples[2].size, 96);
        assert_eq!(samples[2].vol_default, 48);
        assert_eq!(samples[2].pan_default, -32);
    }

    #[test]
    fn exports_valid_engine_sw_wav16_and_soundfont() {
        let rom = build_synthetic_engine_sw_rom();

        let wavs = export_engine_sw_samples_wav16(&rom).expect("wav export should succeed");
        assert_eq!(wavs.len(), 3);
        assert_eq!(wavs[0].2.len(), 44 + 64 * 2);
        assert_eq!(&wavs[0].2[0..4], b"RIFF");
        assert_eq!(&wavs[0].2[8..12], b"WAVE");

        let sf2 = compile_engine_sw_soundfont(&rom, Some("Synthetic EIRE"))
            .expect("sf2 compile should succeed");
        let validation = validate_soundfont(&sf2.sf2_bytes).expect("sf2 should validate");
        assert_eq!(validation.sample_count, 3);
        assert_eq!(validation.preset_count, 3);
        assert_eq!(validation.instrument_count, 3);
        assert_eq!(validation.bank_name, "Synthetic EIRE");
        assert_eq!(
            validation.sound_engine,
            "Engine Software EIRE v2.0 DirectSound Engine"
        );
    }

    #[test]
    fn rejects_short_chains_and_missing_envelope_markers() {
        let mut rom = vec![0u8; 0x1000];
        let mut cur = 0x0200usize;
        cur = write_eire_instrument(&mut rom, cur, 64, 0, 0, 64, 128, 0);
        let _ = write_eire_instrument(&mut rom, cur, 64, 0, 0, 64, 128, 0);

        assert!(scan_engine_sw_soundpool(&rom).is_empty());
        assert!(export_engine_sw_samples_wav16(&rom).is_err());
        assert!(compile_engine_sw_soundfont(&rom, None).is_err());
    }

    #[test]
    fn detects_eire_v1_arm_mixer_signature() {
        let mut rom = vec![0u8; 0x200];
        let words: [u32; 8] = [
            0xe92d_0ff7,
            0xe59f_1044,
            0xe891_0024,
            0xe080_3005,
            0xe581_3004,
            0xe591_6010,
            0xe59f_c02c,
            0xe1a0_400c,
        ];
        for (i, word) in words.iter().enumerate() {
            rom[0x80 + i * 4..0x84 + i * 4].copy_from_slice(&word.to_le_bytes());
        }
        assert!(has_engine_sw_v1_mixer(&rom));
        assert!(detect_engine_sw_engine(&rom));
        assert_eq!(
            crate::detect_sound_engine(&rom),
            crate::DetectedSoundEngine::EngineSw(None)
        );

        // Earlier v1.x builds omitting r0 (`0xe92d_0ff6`) must also match
        rom[0x80..0x84].copy_from_slice(&0xe92d_0ff6u32.to_le_bytes());
        assert!(has_engine_sw_v1_mixer(&rom));
        assert!(detect_engine_sw_engine(&rom));

        // Corrupting w0 to another opcode must reject
        rom[0x80] ^= 0x04;
        assert!(!has_engine_sw_v1_mixer(&rom));
        assert!(!detect_engine_sw_engine(&rom));
    }

    #[test]
    fn scans_unconditional_music_and_sfx_banks_and_rejects_all_ff() {
        let mut rom = vec![0u8; 0x2000];
        // 1. 12-byte {rel_off, len, rate_hz} SFX bank at 0x0400 with 2 samples (N*12 = 24)
        let sfx_off = 0x0400usize;
        let entries: [(u32, u32, u32); 2] = [(24, 64, 11_025), (88, 128, 22_050)];
        for (i, (rel, len, hz)) in entries.iter().enumerate() {
            let e = sfx_off + i * 12;
            rom[e..e + 4].copy_from_slice(&rel.to_le_bytes());
            rom[e + 4..e + 8].copy_from_slice(&len.to_le_bytes());
            rom[e + 8..e + 12].copy_from_slice(&hz.to_le_bytes());
        }
        for k in 0..64 {
            rom[sfx_off + 24 + k] = ((k as i8).wrapping_mul(3)) as u8;
        }
        for k in 0..128 {
            rom[sfx_off + 88 + k] = ((k as i8).wrapping_mul(5)) as u8;
        }

        // 2. 0x21 0x01 music bank at 0x0800 with 1 song and 1 sample
        let mb_off = 0x0800usize;
        rom[mb_off] = 0x21;
        rom[mb_off + 1] = 0x01;
        rom[mb_off + 2] = 1; // song_count
        rom[mb_off + 3] = 1; // sample_count
        let first_song_rel = (4 + 4 + ENGINE_SW_HEADER_SIZE + 64) as u32;
        rom[mb_off + 4..mb_off + 8].copy_from_slice(&first_song_rel.to_le_bytes());
        let hdr_off = mb_off + 8;
        rom[hdr_off..hdr_off + 4].copy_from_slice(&64u32.to_le_bytes()); // pcm_len
        rom[hdr_off + 12] = 64; // vol
        for k in 0..64 {
            rom[hdr_off + ENGINE_SW_HEADER_SIZE + k] = ((k as i8).wrapping_mul(7)) as u8;
        }

        // 3. All-0xFF fake music bank at 0x0C00 must be rejected
        rom[0x0C00] = 0x21;
        rom[0x0C01] = 0x01;
        rom[0x0C02] = 1;
        rom[0x0C03] = 1;
        rom[0x0C04..0x0C08].copy_from_slice(&first_song_rel.to_le_bytes());
        rom[0x0C08..0x0C08 + ENGINE_SW_HEADER_SIZE].fill(0xFF);

        let samples = scan_engine_sw_soundpool(&rom);
        assert_eq!(samples.len(), 3);
        assert!(samples.iter().any(|s| s.sample_start_offset == sfx_off + 24 && s.size == 64));
        assert!(samples.iter().any(|s| s.sample_start_offset == sfx_off + 88 && s.size == 128));
        assert!(samples.iter().any(|s| s.rom_offset == hdr_off && s.sample_start_offset == hdr_off + ENGINE_SW_HEADER_SIZE && s.size == 64));
    }

    #[test]
    fn detects_eire_v1_tag_with_valid_bank() {
        let mut rom = build_synthetic_engine_sw_rom();
        assert!(!has_engine_sw_v1_tag_with_bank(&rom));
        rom[0x100..0x112].copy_from_slice(b"ENGINE SOFTWARE BV");
        assert!(has_engine_sw_v1_tag_with_bank(&rom));
        assert!(detect_engine_sw_engine(&rom));
    }

    #[test]
    fn scans_and_validates_eire_music_bank_graph() {
        let mut rom = vec![0u8; 0x2000];
        let bank_off = 0x0400usize;
        // Header: 0x21 0x01, sample_count=2, song_count=2
        rom[bank_off] = 0x21;
        rom[bank_off + 1] = 0x01;
        rom[bank_off + 2] = 2;
        rom[bank_off + 3] = 2;

        // Samples start at bank_off + 4 + 2*4 = bank_off + 12
        let mut cur = bank_off + 12;
        cur = write_eire_instrument(&mut rom, cur, 64, 0, 0, 64, 128, 0);
        cur = write_eire_instrument(&mut rom, cur, 48, 0, 0, 48, 128, 0);
        let pat_start_off = cur;
        let pat_start_rel = pat_start_off - bank_off;
        // 32 bytes of compressed pattern pool
        let pat_pool_len = 32usize;
        for k in 0..pat_pool_len {
            rom[pat_start_off + k] = (k as u8).wrapping_mul(5);
        }

        // Song 0 at pat_start_off + pat_pool_len: 4ch, order_len=4, n_pat=1, 2 rows
        let song0_off = pat_start_off + pat_pool_len;
        let song0_rel = song0_off - bank_off;
        rom[song0_off] = 4; // n_ch
        rom[song0_off + 1] = 4; // order_len
        rom[song0_off + 2] = 0; // restart
        rom[song0_off + 3] = 1; // n_pat
        rom[song0_off + 4] = 6; // speed
        rom[song0_off + 5] = 125; // bpm
        rom[song0_off + 12..song0_off + 16].copy_from_slice(&2u32.to_le_bytes()); // row_cnt=2
        rom[song0_off + 16..song0_off + 20]
            .copy_from_slice(&(pat_start_rel as u32).to_le_bytes());
        rom[song0_off + 20..song0_off + 24]
            .copy_from_slice(&((pat_start_rel + 8) as u32).to_le_bytes());
        let song0_len = 24usize;

        // Song 1 at song0_off + song0_len: 6ch, order_len=5 (align4=8), n_pat=2 (row_cnt=1, 0)
        let song1_off = song0_off + song0_len;
        let song1_rel = song1_off - bank_off;
        rom[song1_off] = 6;
        rom[song1_off + 1] = 5;
        rom[song1_off + 3] = 2;
        rom[song1_off + 16..song1_off + 20].copy_from_slice(&1u32.to_le_bytes());
        rom[song1_off + 20..song1_off + 24]
            .copy_from_slice(&((pat_start_rel + 16) as u32).to_le_bytes());
        rom[song1_off + 24..song1_off + 28].copy_from_slice(&0u32.to_le_bytes());
        let song1_len = 28usize;

        // Write song relative offsets into bank header
        rom[bank_off + 4..bank_off + 8].copy_from_slice(&(song0_rel as u32).to_le_bytes());
        rom[bank_off + 8..bank_off + 12].copy_from_slice(&(song1_rel as u32).to_le_bytes());

        let graph = scan_engine_sw_graph_extents(&rom);
        assert_eq!(graph.song_tables, vec![(bank_off, 12)]);
        assert_eq!(graph.pattern_pools, vec![(pat_start_off, pat_pool_len)]);
        assert_eq!(graph.songs, vec![(song0_off, song0_len), (song1_off, song1_len)]);
        assert_eq!(graph.samples.len(), 2);

        validate_engine_sw_song_table_slice(&rom[bank_off..bank_off + 12]).unwrap();
        validate_engine_sw_song_slice(&rom[song0_off..song0_off + song0_len]).unwrap();
        validate_engine_sw_song_slice(&rom[song1_off..song1_off + song1_len]).unwrap();
        assert!(validate_engine_sw_song_slice(&rom[song0_off..song0_off + song0_len - 4]).is_err());
    }
}
