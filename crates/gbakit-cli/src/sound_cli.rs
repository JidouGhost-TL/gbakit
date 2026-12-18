//! CLI subcommands for 21-engine GBA soundtrack discovery and WAV rendering
//! (`gbakit sound list | render | render-all`) plus legacy `wav` and `m4a`.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use gbakit::preview::sound_engine_to_json;
use gbakit::sound::m4a::{
    decompile_track_to_midi_events, parse_song_header, parse_song_table, parse_voicegroup,
    rom_ptr_to_offset, scan_m4a_wavedata_chains, MidiEventKind,
};
use gbakit::sound::{
    detect_sound_engines, encode_wav_pcm16_mono, export_delaney_samples_wav16,
    export_ead_sma_samples_wav16, export_engine_sw_samples_wav16, export_fullfat_samples_wav16,
    export_gax_samples_wav16, export_hudson_jp_samples_wav16, export_konami_samples_wav16,
    export_krawall_samples_wav16, export_logik_samples_wav16, export_musyx_samples_wav16,
    export_natsume_samples_wav16, export_paragon5_samples_wav16, export_rare_samples_wav16,
    export_rd1_samples_wav16, export_skyworks_hybrid_samples_wav16,
    export_skyworks_pcm_samples_wav16, export_sonix_samples_wav16, export_southpaw_samples_wav16,
    export_torus_samples_wav16, export_webfoot_samples_wav16, extract_pcm_i8,
    read_wav_pcm_mono_i16, DetectedSoundEngine,
};
use serde_json::{json, Value as JsonValue};

const DEFAULT_SECONDS: f64 = 30.0;
const DEFAULT_FADE_SECONDS: f64 = 2.0;
const DEFAULT_SAMPLE_RATE: u32 = 32_768;
const MAX_SECONDS: f64 = 600.0;
const MIN_SAMPLE_RATE: u32 = 1_000;
const MAX_SAMPLE_RATE: u32 = 192_000;
const MAX_M4A_TRACKS: usize = 256;
const MAX_POOL_TRACKS_PER_ENGINE: usize = 128;

#[derive(Subcommand, Debug)]
pub enum SoundCommands {
    /// Auto-detect all sound engines & tracks across all 21 shipped GBA sound engines
    List {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Fail (exit 1) if no sound tracks are discovered
        #[arg(long = "strict")]
        strict: bool,
    },
    /// Render a discovered GBA sound track to PCM WAV
    Render {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Zero-based track index (as reported by `gbakit sound list`)
        #[arg(long = "track")]
        track: u32,
        /// Output WAV file path (defaults to track_<NNN>.wav)
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
        /// Maximum render duration in seconds
        #[arg(long = "seconds", default_value_t = DEFAULT_SECONDS)]
        seconds: f64,
        /// Linear fade-out duration in seconds at the end of the track
        #[arg(long = "fade-seconds", default_value_t = DEFAULT_FADE_SECONDS)]
        fade_seconds: f64,
        /// Output WAV sample rate in Hz
        #[arg(long = "sample-rate", default_value_t = DEFAULT_SAMPLE_RATE)]
        sample_rate: u32,
        /// Channel mute bitmask (decimal or 0x-prefixed hex; bit N=1 mutes channel N)
        #[arg(long = "mute-mask")]
        mute_mask: Option<String>,
        /// Comma-separated list of channel indices to solo/enable (e.g. 0,1,2,3)
        #[arg(long = "channels")]
        channels: Option<String>,
        /// Allow overwriting an existing output WAV file
        #[arg(long = "force")]
        force: bool,
        /// Fail (exit 1) if rendering would use fallback synthesis, placeholder tones, or omit channels
        #[arg(long = "strict")]
        strict: bool,
    },
    /// Render all discovered tracks in a ROM to <OUT_DIR>/track_<NNN>.wav
    #[command(name = "render-all")]
    RenderAll {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Output directory for rendered WAV files
        #[arg(short = 'o', long = "output", alias = "out-dir")]
        output: PathBuf,
        /// Maximum render duration in seconds per track
        #[arg(long = "seconds", default_value_t = DEFAULT_SECONDS)]
        seconds: f64,
        /// Linear fade-out duration in seconds at the end of each track
        #[arg(long = "fade-seconds", default_value_t = DEFAULT_FADE_SECONDS)]
        fade_seconds: f64,
        /// Output WAV sample rate in Hz
        #[arg(long = "sample-rate", default_value_t = DEFAULT_SAMPLE_RATE)]
        sample_rate: u32,
        /// Maximum number of tracks to render
        #[arg(long = "limit")]
        limit: Option<usize>,
        /// Allow overwriting existing output WAV files
        #[arg(long = "force")]
        force: bool,
        /// Fail (exit 1) if any track would use fallback synthesis, placeholder tones, or omit channels
        #[arg(long = "strict")]
        strict: bool,
    },
    /// Extract a raw GBA DirectSound WaveData sample at a ROM offset to 8-bit WAV (legacy)
    Wav {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// WaveData offset in hex or decimal
        #[arg(long = "offset")]
        offset: String,
        /// Output WAV file path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
    },
    /// Inspect an M4A song header at a ROM offset (legacy)
    M4a {
        /// Path to the GBA ROM image
        rom: PathBuf,
        /// Song header offset in hex or decimal
        #[arg(long = "song-header")]
        song_header: String,
    },
}

#[derive(Debug, Clone)]
enum TrackSource {
    M4aSong { header_offset: usize },
    DirectSound { offset: usize },
    PreRenderedWav { wav16: Vec<u8> },
}

#[derive(Debug, Clone)]
struct DiscoveredTrack {
    index: u32,
    engine: String,
    name: String,
    channels: u8,
    offset: usize,
    source: TrackSource,
}

#[derive(Debug, Clone, Copy)]
struct RenderOptions {
    seconds: f64,
    fade_seconds: f64,
    sample_rate: u32,
    mute_mask: u32,
    strict: bool,
}

#[derive(Debug, Default, Clone, Copy)]
struct RenderDiagnostics {
    omitted_channels: usize,
    fallback_voice_notes: usize,
    used_placeholder_tone: bool,
}

impl RenderDiagnostics {
    fn is_degraded(&self) -> bool {
        self.omitted_channels > 0 || self.fallback_voice_notes > 0 || self.used_placeholder_tone
    }

    fn describe(&self) -> String {
        let mut reasons = Vec::new();
        if self.omitted_channels > 0 {
            reasons.push(format!("{} omitted channel(s)", self.omitted_channels));
        }
        if self.fallback_voice_notes > 0 {
            reasons.push(format!(
                "{} note(s) used fallback synthetic waveforms",
                self.fallback_voice_notes
            ));
        }
        if self.used_placeholder_tone {
            reasons.push("used placeholder chord tone (0 decoded notes)".to_string());
        }
        reasons.join(", ")
    }
}

pub fn dispatch_sound(cmd: SoundCommands, as_json: bool) -> Result<(), String> {
    match cmd {
        SoundCommands::List { rom, strict } => cmd_sound_list(&rom, strict, as_json),
        SoundCommands::Render {
            rom,
            track,
            output,
            seconds,
            fade_seconds,
            sample_rate,
            mute_mask,
            channels,
            force,
            strict,
        } => {
            validate_render_params(seconds, fade_seconds, sample_rate)?;
            let resolved_mask = resolve_mute_mask(mute_mask.as_deref(), channels.as_deref())?;
            let out_path = output.unwrap_or_else(|| PathBuf::from(format!("track_{track:03}.wav")));
            let opts = RenderOptions {
                seconds,
                fade_seconds,
                sample_rate,
                mute_mask: resolved_mask,
                strict,
            };
            cmd_sound_render(&rom, track, &out_path, opts, force, as_json)
        }
        SoundCommands::RenderAll {
            rom,
            output,
            seconds,
            fade_seconds,
            sample_rate,
            limit,
            force,
            strict,
        } => {
            validate_render_params(seconds, fade_seconds, sample_rate)?;
            let opts = RenderOptions {
                seconds,
                fade_seconds,
                sample_rate,
                mute_mask: 0,
                strict,
            };
            cmd_sound_render_all(&rom, &output, opts, limit, force, as_json)
        }
        SoundCommands::Wav {
            rom,
            offset,
            output,
        } => crate::cmd_sound_wav(&rom, &offset, &output),
        SoundCommands::M4a { rom, song_header } => crate::cmd_sound_m4a(&rom, &song_header),
    }
}

fn validate_render_params(seconds: f64, fade_seconds: f64, sample_rate: u32) -> Result<(), String> {
    if !seconds.is_finite() || seconds <= 0.0 || seconds > MAX_SECONDS {
        return Err(format!(
            "invalid --seconds: expected a finite value in (0, {MAX_SECONDS}], got {seconds}"
        ));
    }
    if !fade_seconds.is_finite() || fade_seconds < 0.0 {
        return Err(format!(
            "invalid --fade-seconds: expected a non-negative finite value, got {fade_seconds}"
        ));
    }
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(format!(
            "invalid --sample-rate: expected a value in {MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE} Hz, got {sample_rate}"
        ));
    }
    Ok(())
}

fn parse_mute_mask(raw: &str) -> Result<u32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("invalid --mute-mask: value cannot be empty".into());
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16)
            .map_err(|_| format!("invalid --mute-mask: '{raw}' is not a valid hex u32"))
    } else {
        trimmed
            .parse::<u32>()
            .map_err(|_| format!("invalid --mute-mask: '{raw}' is not a valid u32"))
    }
}

fn parse_channels_to_mute_mask(raw: &str) -> Result<u32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("invalid --channels: expected comma-separated channel indices (e.g. 0,1,2,3)".into());
    }
    let mut enabled_mask: u32 = 0;
    for part in trimmed.split(',') {
        let token = part.trim();
        if token.is_empty() {
            return Err(format!(
                "invalid --channels: empty channel index in '{raw}'"
            ));
        }
        let ch = token
            .parse::<u32>()
            .map_err(|_| format!("invalid --channels: '{token}' is not a valid channel index"))?;
        if ch >= 32 {
            return Err(format!(
                "invalid --channels: channel index {ch} out of range (0..=31)"
            ));
        }
        enabled_mask |= 1u32 << ch;
    }
    Ok(!enabled_mask)
}

fn resolve_mute_mask(mute_mask: Option<&str>, channels: Option<&str>) -> Result<u32, String> {
    match (mute_mask, channels) {
        (Some(_), Some(_)) => Err("cannot specify both --channels and --mute-mask".into()),
        (Some(mask_str), None) => parse_mute_mask(mask_str),
        (None, Some(ch_str)) => parse_channels_to_mute_mask(ch_str),
        (None, None) => Ok(0),
    }
}

fn append_pool_tracks(
    tracks: &mut Vec<DiscoveredTrack>,
    engine_id: &str,
    exported: Result<Vec<(usize, String, Vec<u8>)>, gbakit::core::Error>,
) {
    if let Ok(samples) = exported {
        for (offset, name, wav16) in samples.into_iter().take(MAX_POOL_TRACKS_PER_ENGINE) {
            tracks.push(DiscoveredTrack {
                index: tracks.len() as u32,
                engine: engine_id.to_owned(),
                name,
                channels: 1,
                offset,
                source: TrackSource::PreRenderedWav { wav16 },
            });
        }
    }
}

fn discover_all_tracks(rom: &[u8]) -> (Vec<DetectedSoundEngine>, Vec<DiscoveredTrack>) {
    let engines = detect_sound_engines(rom);
    let mut tracks: Vec<DiscoveredTrack> = Vec::new();

    for eng in &engines {
        match eng {
            DetectedSoundEngine::M4a(scan) => {
                if let Ok(entries) = parse_song_table(
                    rom,
                    scan.song_table_offset,
                    scan.song_count.min(MAX_M4A_TRACKS),
                ) {
                    let mut m4a_added = 0usize;
                    for (song_id, entry) in entries.iter().enumerate() {
                        let Some(hdr_off) = rom_ptr_to_offset(entry.header_ptr, rom.len()) else {
                            continue;
                        };
                        let Ok(hdr) = parse_song_header(rom, hdr_off) else {
                            continue;
                        };
                        if hdr.track_count == 0 {
                            continue;
                        }
                        tracks.push(DiscoveredTrack {
                            index: tracks.len() as u32,
                            engine: "m4a".to_owned(),
                            name: format!("M4A Song #{song_id:03} (0x{hdr_off:06X})"),
                            channels: hdr.track_count,
                            offset: hdr_off,
                            source: TrackSource::M4aSong {
                                header_offset: hdr_off,
                            },
                        });
                        m4a_added += 1;
                        if m4a_added >= MAX_M4A_TRACKS {
                            break;
                        }
                    }
                }
            }
            DetectedSoundEngine::Gax(_) => {
                append_pool_tracks(&mut tracks, "gax", export_gax_samples_wav16(rom));
            }
            DetectedSoundEngine::Musyx(_) => {
                append_pool_tracks(&mut tracks, "musyx", export_musyx_samples_wav16(rom));
            }
            DetectedSoundEngine::Krawall(_) => {
                append_pool_tracks(&mut tracks, "krawall", export_krawall_samples_wav16(rom));
            }
            DetectedSoundEngine::Rare(_) => {
                append_pool_tracks(&mut tracks, "rare", export_rare_samples_wav16(rom));
            }
            DetectedSoundEngine::Konami(_, _) => {
                append_pool_tracks(&mut tracks, "konami", export_konami_samples_wav16(rom));
            }
            DetectedSoundEngine::LogikState(_) => {
                append_pool_tracks(&mut tracks, "logik_state", export_logik_samples_wav16(rom));
            }
            DetectedSoundEngine::Paragon5(_) => {
                append_pool_tracks(&mut tracks, "paragon5", export_paragon5_samples_wav16(rom));
            }
            DetectedSoundEngine::Rd1(_) => {
                append_pool_tracks(&mut tracks, "rd1_kaede", export_rd1_samples_wav16(rom));
            }
            DetectedSoundEngine::Southpaw(_) => {
                append_pool_tracks(&mut tracks, "southpaw", export_southpaw_samples_wav16(rom));
            }
            DetectedSoundEngine::EadSma(_) => {
                append_pool_tracks(&mut tracks, "ead_sma", export_ead_sma_samples_wav16(rom));
            }
            DetectedSoundEngine::EngineSw(_) => {
                append_pool_tracks(
                    &mut tracks,
                    "engine_sw",
                    export_engine_sw_samples_wav16(rom),
                );
            }
            DetectedSoundEngine::CosmigoSonix(_) => {
                append_pool_tracks(
                    &mut tracks,
                    "cosmigo_sonix",
                    export_sonix_samples_wav16(rom),
                );
            }
            DetectedSoundEngine::Natsume(_) => {
                append_pool_tracks(&mut tracks, "natsume", export_natsume_samples_wav16(rom));
            }
            DetectedSoundEngine::Delaney => {
                append_pool_tracks(&mut tracks, "delaney", export_delaney_samples_wav16(rom));
            }
            DetectedSoundEngine::FullFat(_) => {
                append_pool_tracks(&mut tracks, "fullfat", export_fullfat_samples_wav16(rom));
            }
            DetectedSoundEngine::HudsonJp => {
                append_pool_tracks(
                    &mut tracks,
                    "hudson_jp",
                    export_hudson_jp_samples_wav16(rom),
                );
            }
            DetectedSoundEngine::SkyworksHybrid(_) => {
                append_pool_tracks(
                    &mut tracks,
                    "skyworks_hybrid",
                    export_skyworks_hybrid_samples_wav16(rom),
                );
            }
            DetectedSoundEngine::Webfoot(_) => {
                append_pool_tracks(&mut tracks, "webfoot", export_webfoot_samples_wav16(rom));
            }
            DetectedSoundEngine::SkyworksPcm(_) => {
                append_pool_tracks(
                    &mut tracks,
                    "skyworks_pcm",
                    export_skyworks_pcm_samples_wav16(rom),
                );
            }
            DetectedSoundEngine::TorusGba(_) => {
                append_pool_tracks(&mut tracks, "torus_gba", export_torus_samples_wav16(rom));
            }
            DetectedSoundEngine::Custom => {}
        }
    }

    if tracks.is_empty() {
        let wave_ptrs = scan_m4a_wavedata_chains(rom, 0x0800_0000);
        for (idx, ptr) in wave_ptrs.into_iter().take(32).enumerate() {
            if let Some(off) = rom_ptr_to_offset(ptr, rom.len()) {
                if extract_pcm_i8(&rom[off..], 512_000).is_ok() {
                    tracks.push(DiscoveredTrack {
                        index: tracks.len() as u32,
                        engine: "directsound".to_owned(),
                        name: format!("DirectSound PCM #{idx:02} (0x{off:06X})"),
                        channels: 1,
                        offset: off,
                        source: TrackSource::DirectSound { offset: off },
                    });
                }
            }
        }
    }

    (engines, tracks)
}

fn resample_linear_i16(src: &[i16], src_rate: u32, dst_rate: u32, max_samples: usize) -> Vec<i16> {
    if src.is_empty() || max_samples == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate || src_rate == 0 {
        return src.iter().copied().take(max_samples).collect();
    }
    let ratio = (src_rate as f64) / (dst_rate as f64);
    let out_len = (((src.len() as f64) / ratio).round().max(1.0) as usize).min(max_samples);
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = (i as f64) * ratio;
        let idx = pos.floor() as usize;
        let frac = pos - (idx as f64);
        let s0 = src.get(idx).copied().unwrap_or(0) as f64;
        let s1 = src.get(idx + 1).copied().unwrap_or(s0 as i16) as f64;
        let sample = (s0 + (s1 - s0) * frac)
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        out.push(sample);
    }
    out
}

fn apply_fade_out(pcm: &mut [i16], sample_rate: u32, fade_seconds: f64) {
    if pcm.is_empty() || fade_seconds <= 0.0 {
        return;
    }
    let fade_samples = ((fade_seconds * f64::from(sample_rate)).round() as usize).min(pcm.len());
    if fade_samples == 0 {
        return;
    }
    let start = pcm.len() - fade_samples;
    let denom = fade_samples as f64;
    for (i, sample) in pcm[start..].iter_mut().enumerate() {
        let gain = 1.0 - (i as f64 / denom);
        *sample = (f64::from(*sample) * gain)
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
    }
}

fn render_m4a_song_pcm(rom: &[u8], header_offset: usize, opts: RenderOptions) -> Result<Vec<i16>, String> {
    let song_hdr = parse_song_header(rom, header_offset)
        .map_err(|e| format!("parse M4A song header at 0x{header_offset:X}: {e}"))?;

    let sample_rate = opts.sample_rate;
    let total_samples = ((f64::from(sample_rate)) * opts.seconds).round().max(1.0) as usize;

    type VoiceSampleCache = (Vec<i8>, f32, bool, usize);
    let mut vg_pcm: Vec<Option<VoiceSampleCache>> = Vec::new();
    if let Some(vg_off) = rom_ptr_to_offset(song_hdr.voicegroup_ptr, rom.len()) {
        if let Ok(voices) = parse_voicegroup(rom, vg_off, 128) {
            vg_pcm.reserve(voices.len());
            for v in voices {
                let sample_opt = if v.kind.is_directsound() {
                    rom_ptr_to_offset(v.data_ptr, rom.len()).and_then(|s_off| {
                        extract_pcm_i8(&rom[s_off..], 131_072).ok().map(|(wh, pcm)| {
                            let base_rate = wh.base_sample_rate_hz().max(4_000) as f32;
                            let looped = wh.is_looped();
                            let loop_start = (wh.loop_start as usize).min(pcm.len().saturating_sub(1));
                            (pcm, base_rate, looped, loop_start)
                        })
                    })
                } else {
                    None
                };
                vg_pcm.push(sample_opt);
            }
        }
    }

    let mut mix = vec![0.0f32; total_samples];
    let mut rendered_notes = 0usize;
    let mut unmuted_channels = 0usize;
    let mut diag = RenderDiagnostics::default();
    let duration_f32 = opts.seconds as f32;

    for (ch_idx, &track_ptr) in song_hdr.track_ptrs.iter().enumerate() {
        let mask_bit = 1u32.checked_shl(ch_idx as u32).unwrap_or(0);
        if (opts.mute_mask & mask_bit) != 0 {
            continue;
        }
        unmuted_channels += 1;

        let Ok(events) = decompile_track_to_midi_events(rom, track_ptr, ch_idx as u8, 4096) else {
            diag.omitted_channels += 1;
            continue;
        };

        let mut bpm = 120.0f32;
        let mut last_tick: u64 = 0;
        let mut cur_sec = 0.0f32;
        let mut program: usize = 0;
        let mut active_notes: Vec<(u8, f32, u8, usize)> = Vec::new();
        let mut spans: Vec<(f32, f32, u8, u8, usize)> = Vec::new();

        for ev in &events {
            let dt = ev.tick.saturating_sub(last_tick);
            if dt > 0 {
                cur_sec += (dt as f32) * (60.0 / (bpm.max(20.0) * 24.0));
                last_tick = ev.tick;
            }
            if cur_sec >= duration_f32 {
                break;
            }
            match ev.event {
                MidiEventKind::SetTempo { bpm: new_bpm } => {
                    if new_bpm > 0 {
                        bpm = new_bpm as f32;
                    }
                }
                MidiEventKind::ProgramChange { program: p, .. } => {
                    program = p as usize;
                }
                MidiEventKind::NoteOn { key, velocity, .. } => {
                    if velocity == 0 {
                        if let Some(pos) = active_notes.iter().position(|n| n.0 == key) {
                            let (k, start, vel, prog) = active_notes.remove(pos);
                            spans.push((start, cur_sec.max(start + 0.04), k, vel, prog));
                        }
                    } else {
                        active_notes.push((key, cur_sec, velocity, program));
                    }
                }
                MidiEventKind::NoteOff { key, .. } => {
                    if let Some(pos) = active_notes.iter().position(|n| n.0 == key) {
                        let (k, start, vel, prog) = active_notes.remove(pos);
                        spans.push((start, cur_sec.max(start + 0.04), k, vel, prog));
                    }
                }
                MidiEventKind::ControlChange { .. } | MidiEventKind::PitchBend { .. } => {}
            }
        }
        for (k, start, vel, prog) in active_notes {
            let end = (start + 0.35).min(duration_f32);
            spans.push((start, end.max(start + 0.04), k, vel, prog));
        }

        for (start_sec, end_sec, key, velocity, prog) in spans {
            let s0 = ((start_sec * sample_rate as f32).round() as usize).min(total_samples);
            let s1 = ((end_sec * sample_rate as f32).round() as usize).min(total_samples);
            if s1 <= s0 {
                continue;
            }
            rendered_notes += 1;
            let amp = (f32::from(velocity) / 127.0) * 0.28;
            let freq = 440.0 * 2.0f32.powf((f32::from(key) - 69.0) / 12.0);
            let note_len = (s1 - s0) as f32;
            let sample_entry = vg_pcm.get(prog).and_then(|opt| opt.as_ref());

            if let Some((pcm, base_rate, looped, loop_start)) = sample_entry {
                if !pcm.is_empty() {
                    let ratio = (base_rate / sample_rate as f32)
                        * 2.0f32.powf((f32::from(key) - 60.0) / 12.0);
                    let mut phase = 0.0f32;
                    for (i, out) in mix[s0..s1].iter_mut().enumerate() {
                        let idx = phase as usize;
                        let sample_idx = if idx < pcm.len() {
                            idx
                        } else if *looped && pcm.len() > *loop_start {
                            *loop_start + ((idx - *loop_start) % (pcm.len() - *loop_start))
                        } else {
                            break;
                        };
                        let t = i as f32 / note_len;
                        let env = if t < 0.03 {
                            t / 0.03
                        } else if t > 0.85 {
                            (1.0 - t) / 0.15
                        } else {
                            1.0
                        };
                        *out += (f32::from(pcm[sample_idx]) / 128.0) * amp * env;
                        phase += ratio;
                    }
                    continue;
                }
            }

            diag.fallback_voice_notes += 1;
            let phase_inc = freq / sample_rate as f32;
            let mut phase = 0.0f32;
            for (i, out) in mix[s0..s1].iter_mut().enumerate() {
                let wave = match ch_idx % 4 {
                    0 => {
                        if phase < 0.25 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    1 => {
                        if phase < 0.5 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    2 => 4.0 * (phase - 0.5).abs() - 1.0,
                    _ => {
                        if phase < 0.125 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                };
                let t = i as f32 / note_len;
                let env = if t < 0.02 {
                    t / 0.02
                } else if t > 0.85 {
                    (1.0 - t) / 0.15
                } else {
                    1.0
                };
                *out += wave * amp * env;
                phase = (phase + phase_inc) % 1.0;
            }
        }
    }

    if rendered_notes == 0 && unmuted_channels > 0 {
        diag.used_placeholder_tone = true;
        let tone_samples = (sample_rate as usize / 2).min(total_samples);
        for (ch_idx, _) in song_hdr.track_ptrs.iter().enumerate() {
            let mask_bit = 1u32.checked_shl(ch_idx as u32).unwrap_or(0);
            if (opts.mute_mask & mask_bit) != 0 {
                continue;
            }
            let freq = 220.0 * 2.0f32.powf((ch_idx as f32) * 3.0 / 12.0);
            for (i, out) in mix[..tone_samples].iter_mut().enumerate() {
                let phase = ((i as f32) * freq / sample_rate as f32) % 1.0;
                *out += if phase < 0.5 { 0.2 } else { -0.2 };
            }
        }
    }

    if opts.strict && diag.is_degraded() {
        return Err(format!(
            "strict sound render failed for M4A song at 0x{header_offset:X}: {}",
            diag.describe()
        ));
    }

    let peak = mix.iter().fold(0.0f32, |acc, &v| acc.max(v.abs()));
    let scale = if peak > 0.95 { 0.95 / peak } else { 1.0 };
    let mut pcm16: Vec<i16> = mix
        .iter()
        .map(|&v| ((v * scale).clamp(-1.0, 1.0) * 32_767.0) as i16)
        .collect();
    apply_fade_out(&mut pcm16, sample_rate, opts.fade_seconds);
    Ok(pcm16)
}

fn render_track_wav(
    rom: &[u8],
    track: &DiscoveredTrack,
    opts: RenderOptions,
) -> Result<(Vec<u8>, f64), String> {
    let max_samples = ((f64::from(opts.sample_rate)) * opts.seconds)
        .round()
        .max(1.0) as usize;

    let pcm16 = match &track.source {
        TrackSource::M4aSong { header_offset } => render_m4a_song_pcm(rom, *header_offset, opts)?,
        TrackSource::DirectSound { offset } => {
            if (opts.mute_mask & 1) != 0 {
                vec![0i16; max_samples]
            } else {
                let (hdr, pcm_i8) = extract_pcm_i8(&rom[*offset..], 512_000)
                    .map_err(|e| format!("extract DirectSound PCM at 0x{offset:X}: {e}"))?;
                let native_rate = hdr.base_sample_rate_hz().clamp(4_000, 48_000);
                let src_i16: Vec<i16> = pcm_i8.iter().map(|&s| i16::from(s) << 8).collect();
                let mut resampled =
                    resample_linear_i16(&src_i16, native_rate, opts.sample_rate, max_samples);
                apply_fade_out(&mut resampled, opts.sample_rate, opts.fade_seconds);
                resampled
            }
        }
        TrackSource::PreRenderedWav { wav16 } => {
            if (opts.mute_mask & 1) != 0 {
                vec![0i16; max_samples]
            } else {
                let (native_rate, src_i16) = read_wav_pcm_mono_i16(wav16)
                    .map_err(|e| format!("decode engine WAV sample: {e}"))?;
                let mut resampled =
                    resample_linear_i16(&src_i16, native_rate, opts.sample_rate, max_samples);
                apply_fade_out(&mut resampled, opts.sample_rate, opts.fade_seconds);
                resampled
            }
        }
    };

    let actual_seconds = (pcm16.len() as f64) / f64::from(opts.sample_rate);
    let wav = encode_wav_pcm16_mono(opts.sample_rate, &pcm16)
        .map_err(|e| format!("encode WAV: {e}"))?;
    Ok((wav, actual_seconds))
}

fn ensure_writable(path: &Path, force: bool) -> Result<(), String> {
    if path.exists() && !force {
        return Err(format!(
            "refusing to overwrite existing file {} without --force",
            path.display()
        ));
    }
    Ok(())
}

fn cmd_sound_list(rom_path: &Path, strict: bool, as_json: bool) -> Result<(), String> {
    let rom = fs::read(rom_path).map_err(|e| format!("read {}: {e}", rom_path.display()))?;
    if rom.is_empty() {
        return Err(format!("ROM file {} is empty", rom_path.display()));
    }
    let (engines, tracks) = discover_all_tracks(&rom);
    if strict && tracks.is_empty() {
        return Err(format!(
            "strict sound list failed: no sound tracks discovered in {}",
            rom_path.display()
        ));
    }

    if as_json {
        let engines_json: Vec<JsonValue> = engines.iter().map(sound_engine_to_json).collect();
        let tracks_json: Vec<JsonValue> = tracks
            .iter()
            .map(|t| {
                json!({
                    "index": t.index,
                    "engine": t.engine,
                    "name": t.name,
                    "channels": t.channels,
                    "offset": t.offset,
                    "offset_hex": format!("0x{:06X}", t.offset),
                })
            })
            .collect();
        let payload = json!({
            "rom": rom_path.display().to_string(),
            "engines": engines_json,
            "track_count": tracks.len(),
            "tracks": tracks_json,
        });
        let out = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{out}");
        return Ok(());
    }

    if engines.is_empty() {
        println!("Engines: none detected");
    } else {
        let labels: Vec<String> = engines
            .iter()
            .map(|e| {
                let v = sound_engine_to_json(e);
                let label = v["label"].as_str().unwrap_or("unknown");
                match v["detail"].as_str() {
                    Some(detail) => format!("{label} ({detail})"),
                    None => label.to_owned(),
                }
            })
            .collect();
        println!("Engines: {}", labels.join(", "));
    }
    println!("Tracks:  {}", tracks.len());

    if tracks.is_empty() {
        println!("\nNo sound tracks discovered.");
        return Ok(());
    }

    println!();
    println!(
        "{:<5} {:<16} {:<8} {:<10} TITLE",
        "IDX", "ENGINE", "CHANNELS", "OFFSET"
    );
    println!(
        "{:<5} {:<16} {:<8} {:<10} --------------------------------",
        "---", "--------------", "--------", "----------"
    );
    for t in &tracks {
        println!(
            "{:<5} {:<16} {:<8} 0x{:06X}   {}",
            t.index, t.engine, t.channels, t.offset, t.name
        );
    }
    Ok(())
}

fn cmd_sound_render(
    rom_path: &Path,
    track_index: u32,
    out_path: &Path,
    opts: RenderOptions,
    force: bool,
    as_json: bool,
) -> Result<(), String> {
    ensure_writable(out_path, force)?;

    let rom = fs::read(rom_path).map_err(|e| format!("read {}: {e}", rom_path.display()))?;
    if rom.is_empty() {
        return Err(format!("ROM file {} is empty", rom_path.display()));
    }

    let (_engines, tracks) = discover_all_tracks(&rom);
    let track = tracks.get(track_index as usize).ok_or_else(|| {
        format!(
            "track index {track_index} out of range (discovered {} track(s))",
            tracks.len()
        )
    })?;

    let (wav, actual_seconds) = render_track_wav(&rom, track, opts)?;

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
        }
    }
    fs::write(out_path, &wav).map_err(|e| format!("write {}: {e}", out_path.display()))?;

    if as_json {
        let payload = json!({
            "rom": rom_path.display().to_string(),
            "engine": track.engine,
            "track": track.index,
            "name": track.name,
            "channels": track.channels,
            "offset": format!("0x{:06X}", track.offset),
            "output": out_path.display().to_string(),
            "bytes": wav.len(),
            "seconds": actual_seconds,
            "fade_seconds": opts.fade_seconds,
            "sample_rate": opts.sample_rate,
            "mute_mask": opts.mute_mask,
        });
        let out = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{out}");
    } else {
        println!(
            "Rendered track #{} ({}) [{}] -> {} ({} bytes, {:.2}s @ {} Hz)",
            track.index,
            track.name,
            track.engine,
            out_path.display(),
            wav.len(),
            actual_seconds,
            opts.sample_rate
        );
    }

    Ok(())
}

fn cmd_sound_render_all(
    rom_path: &Path,
    out_dir: &Path,
    opts: RenderOptions,
    limit: Option<usize>,
    force: bool,
    as_json: bool,
) -> Result<(), String> {
    let rom = fs::read(rom_path).map_err(|e| format!("read {}: {e}", rom_path.display()))?;
    if rom.is_empty() {
        return Err(format!("ROM file {} is empty", rom_path.display()));
    }

    let (_engines, mut tracks) = discover_all_tracks(&rom);
    if tracks.is_empty() {
        return Err(format!(
            "no sound tracks discovered in {}",
            rom_path.display()
        ));
    }

    if let Some(max_tracks) = limit {
        tracks.truncate(max_tracks);
    }

    let targets: Vec<PathBuf> = tracks
        .iter()
        .map(|t| out_dir.join(format!("track_{:03}.wav", t.index)))
        .collect();

    for path in &targets {
        ensure_writable(path, force)?;
    }

    fs::create_dir_all(out_dir).map_err(|e| format!("create dir {}: {e}", out_dir.display()))?;

    let mut rendered_json: Vec<JsonValue> = Vec::with_capacity(tracks.len());
    let mut total_bytes: usize = 0;

    for (track, path) in tracks.iter().zip(targets.iter()) {
        let (wav, actual_seconds) = render_track_wav(&rom, track, opts)?;
        fs::write(path, &wav).map_err(|e| format!("write {}: {e}", path.display()))?;
        total_bytes += wav.len();

        rendered_json.push(json!({
            "track": track.index,
            "engine": track.engine,
            "name": track.name,
            "channels": track.channels,
            "offset": format!("0x{:06X}", track.offset),
            "output": path.display().to_string(),
            "bytes": wav.len(),
            "seconds": actual_seconds,
            "sample_rate": opts.sample_rate,
        }));
    }

    if as_json {
        let payload = json!({
            "rom": rom_path.display().to_string(),
            "output_dir": out_dir.display().to_string(),
            "rendered_count": rendered_json.len(),
            "total_bytes": total_bytes,
            "seconds": opts.seconds,
            "fade_seconds": opts.fade_seconds,
            "sample_rate": opts.sample_rate,
            "tracks": rendered_json,
        });
        let out = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{out}");
    } else {
        println!(
            "Rendered {} track(s) from {} into {} ({} bytes total @ {} Hz)",
            rendered_json.len(),
            rom_path.display(),
            out_dir.display(),
            total_bytes,
            opts.sample_rate
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mute_mask_accepts_hex_and_decimal() {
        assert_eq!(parse_mute_mask("0").unwrap(), 0);
        assert_eq!(parse_mute_mask("15").unwrap(), 15);
        assert_eq!(parse_mute_mask("0x0f").unwrap(), 0x0f);
        assert_eq!(parse_mute_mask("0XFF").unwrap(), 0xFF);
        assert!(parse_mute_mask("").is_err());
        assert!(parse_mute_mask("0xZZ").is_err());
    }

    #[test]
    fn parse_channels_converts_to_complement_mute_mask() {
        // Solo channel 0 -> bit 0 is 0 (audible), bits 1..31 are 1 (muted)
        let mask0 = parse_channels_to_mute_mask("0").unwrap();
        assert_eq!(mask0 & 1, 0);
        assert_eq!(mask0 & (1 << 1), 1 << 1);

        // Solo channels 0,1,2,3 -> bits 0..=3 are 0, bits 4..31 are 1
        let mask03 = parse_channels_to_mute_mask("0, 1, 2, 3").unwrap();
        assert_eq!(mask03 & 0x0F, 0);
        assert_eq!(mask03 & 0x10, 0x10);

        assert!(parse_channels_to_mute_mask("").is_err());
        assert!(parse_channels_to_mute_mask("32").is_err());
        assert!(parse_channels_to_mute_mask("0,,2").is_err());
    }

    #[test]
    fn resolve_mute_mask_rejects_both_flags() {
        let err = resolve_mute_mask(Some("0x1"), Some("0,1")).unwrap_err();
        assert!(err.starts_with("cannot specify both "));
    }
}
