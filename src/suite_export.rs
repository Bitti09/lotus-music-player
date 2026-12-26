//! Offline dynamic music suite renderer with ingame-like fades, cascade transitions,
//! and embedded chapter metadata (via `ffmpeg` + `FFMETADATA1`, or `.cue` for WAV).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, Context, Result};

use crate::ee_parse::FadeCurve;
use crate::loader::LoadedTrack;

/// Export container/codec options for the Suite Exporter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Flac,
    MkaFlac,
    Wav,
    OggVorbis,
    M4aAac,
    Mp3,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 6] = [
        Self::Flac,
        Self::MkaFlac,
        Self::Wav,
        Self::OggVorbis,
        Self::M4aAac,
        Self::Mp3,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Flac => "FLAC (lossless + chapters)",
            Self::MkaFlac => "MKA / FLAC (lossless + Matroska chapters)",
            Self::Wav => "WAV 16-bit (lossless + .cue sheet)",
            Self::OggVorbis => "OGG Vorbis (chapters)",
            Self::M4aAac => "M4A / AAC (native MP4 chapters)",
            Self::Mp3 => "MP3 320k (ID3 chapters)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::MkaFlac => "mka",
            Self::Wav => "wav",
            Self::OggVorbis => "ogg",
            Self::M4aAac => "m4a",
            Self::Mp3 => "mp3",
        }
    }

    pub fn supports_embedded_chapters(self) -> bool {
        !matches!(self, Self::Wav)
    }
}

/// One row in the user's Suite Export configuration.
#[derive(Clone, Debug)]
pub struct SuiteStep {
    pub enabled: bool,
    pub state_idx: usize,
    pub state_name: String,
    pub preset_idx: usize,
    pub duration_secs: f32,
}

/// Full configuration passed to the background suite render thread.
#[derive(Clone, Debug)]
pub struct SuiteExportJob {
    pub out_path: PathBuf,
    pub format: ExportFormat,
    pub steps: Vec<SuiteStep>,
    pub use_game_fades: bool,
    pub custom_fade_secs: f32,
    pub master_volume: f32,
}

#[derive(Clone, Debug)]
struct Chapter {
    title: String,
    start_ms: u64,
    end_ms: u64,
}

#[derive(Clone, Debug)]
struct StemEnv {
    current: f32,
    start: f32,
    target: f32,
    delay: f32,
    duration: f32,
    elapsed: f32,
    curve: FadeCurve,
}

impl StemEnv {
    fn new(gain: f32) -> Self {
        Self {
            current: gain,
            start: gain,
            target: gain,
            delay: 0.0,
            duration: 0.01,
            elapsed: 0.0,
            curve: FadeCurve::Linear,
        }
    }

    fn set_target(&mut self, target: f32, duration: f32, delay: f32, curve: FadeCurve) {
        self.start = self.current;
        self.target = target;
        self.duration = duration.max(0.01);
        self.delay = delay.max(0.0);
        self.elapsed = 0.0;
        self.curve = curve;
    }

    fn tick(&mut self, dt: f32) {
        if self.delay > 0.0 {
            self.delay = (self.delay - dt).max(0.0);
            return;
        }
        if (self.current - self.target).abs() > 0.0005 {
            self.elapsed += dt;
            let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
            self.current = self.start + (self.target - self.start) * self.curve.apply(t);
            if t >= 1.0 {
                self.current = self.target;
            }
        }
    }
}

/// Renders a multi-state dynamic music suite offline and writes the requested format
/// (with embedded chapters when supported, or a `.cue` file for WAV).
pub fn render_suite<F>(track: &LoadedTrack, job: &SuiteExportJob, mut on_progress: F) -> Result<PathBuf>
where
    F: FnMut(f32, String),
{
    let active_steps: Vec<&SuiteStep> = job.steps.iter().filter(|s| s.enabled).collect();
    if active_steps.is_empty() {
        return Err(anyhow!("No Game States selected for export"));
    }
    if track.stems.is_empty() || track.loop_frames == 0 {
        return Err(anyhow!("Track has no decoded audio stems"));
    }
    if let Some(parent) = job.out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating export directory {}", parent.display()))?;
        }
    }

    let sr = track.sample_rate.max(1);
    let ch = track.channels.max(1) as usize;
    let dt = 1.0 / sr as f32;
    let total_frames: usize = active_steps
        .iter()
        .map(|s| (s.duration_secs.max(1.0) * sr as f32) as usize)
        .sum();

    let tmp_wav = job.out_path.with_extension("suite_tmp.wav");
    let wav_target = if job.format == ExportFormat::Wav {
        &job.out_path
    } else {
        &tmp_wav
    };

    on_progress(0.02, format!("Rendering {} chapters offline...", active_steps.len()));

    let mut chapters = Vec::with_capacity(active_steps.len());
    let mut writer = BufWriter::with_capacity(1 << 20, File::create(wav_target)?);
    write_wav_header(&mut writer, sr, ch as u16, 16, total_frames as u64)?;

    let first_preset = track
        .multi_track
        .fader_presets
        .get(active_steps[0].preset_idx)
        .ok_or_else(|| anyhow!("Invalid preset P{}", active_steps[0].preset_idx))?;

    let mut envs: Vec<StemEnv> = (0..track.stems.len())
        .map(|i| StemEnv::new(first_preset.volumes.get(i).copied().unwrap_or(0.0)))
        .collect();

    let mut frame_cursor = 0usize;
    let mut rendered_frames = 0usize;
    let mut prev_state_idx = active_steps[0].state_idx;
    let mut pcm_chunk = Vec::<u8>::with_capacity(4096 * ch * 2);

    for (step_i, step) in active_steps.iter().enumerate() {
        let preset = track
            .multi_track
            .fader_presets
            .get(step.preset_idx)
            .ok_or_else(|| anyhow!("Invalid preset P{}", step.preset_idx))?;

        let start_ms = (rendered_frames as f64 * 1000.0 / sr as f64).round() as u64;
        let step_frames = (step.duration_secs.max(1.0) * sr as f32) as usize;
        let end_ms = ((rendered_frames + step_frames) as f64 * 1000.0 / sr as f64).round() as u64;

        chapters.push(Chapter {
            title: format!("{} (P{})", step.state_name, step.preset_idx),
            start_ms,
            end_ms,
        });

        // Apply fade transition for every step after the first.
        if step_i > 0 {
            let tr_opt = if job.use_game_fades {
                track
                    .sequencer
                    .as_ref()
                    .map(|seq| seq.transition_for(prev_state_idx, step.state_idx))
            } else {
                None
            };

            let n = envs.len();
            let mut delays = vec![0.0f32; n];
            if let Some(tr) = tr_opt {
                if tr.cascade_delay > 0.0 {
                    let mut order: Vec<usize> = tr
                        .track_order
                        .iter()
                        .copied()
                        .filter(|&i| i < n)
                        .collect();
                    for i in 0..n {
                        if !order.contains(&i) {
                            order.push(i);
                        }
                    }
                    let mut slot = 0usize;
                    for idx in order {
                        let target = preset.volumes.get(idx).copied().unwrap_or(0.0);
                        if target < envs[idx].current {
                            delays[idx] = slot as f32 * tr.cascade_delay;
                            slot += 1;
                        }
                    }
                }
            }

            for (idx, env) in envs.iter_mut().enumerate() {
                let target = preset.volumes.get(idx).copied().unwrap_or(0.0);
                let fading_out = target < env.current;
                let (dur, curve, delay) = if let Some(tr) = tr_opt {
                    if fading_out && tr.cross_fade_out_time > 0.0 {
                        (tr.cross_fade_out_time, tr.cross_fade_out_type, delays[idx])
                    } else if !fading_out && tr.cross_fade_in_time > 0.0 {
                        (tr.cross_fade_in_time, tr.cross_fade_in_type, 0.0)
                    } else {
                        (preset.transition_in_time, preset.fade_type, delays[idx])
                    }
                } else {
                    (job.custom_fade_secs.max(0.01), FadeCurve::Linear, 0.0)
                };
                env.set_target(target, dur, delay, curve);
            }
        }
        prev_state_idx = step.state_idx;

        on_progress(
            0.05 + 0.70 * (rendered_frames as f32 / total_frames.max(1) as f32),
            format!("Rendering {}/{}: {} (P{})...", step_i + 1, active_steps.len(), step.state_name, step.preset_idx),
        );

        let mut remaining = step_frames;
        while remaining > 0 {
            let block = remaining.min(4096);
            pcm_chunk.clear();
            for _ in 0..block {
                let idx = frame_cursor % track.loop_frames;
                for env in &mut envs {
                    env.tick(dt);
                }
                for c in 0..ch {
                    let mut sum = 0.0f32;
                    for (si, stem) in track.stems.iter().enumerate() {
                        let s_ch = stem.channels.max(1) as usize;
                        let total_s_frames = stem.samples.len() / s_ch;
                        if total_s_frames == 0 {
                            continue;
                        }
                        let sc = c % s_ch;
                        let s = stem.samples[(idx % total_s_frames) * s_ch + sc];
                        sum += s * envs[si].current * stem.base_volume;
                    }
                    let sample = (sum * job.master_volume).clamp(-1.0, 1.0);
                    let pcm = (sample * 32767.0) as i16;
                    pcm_chunk.extend_from_slice(&pcm.to_le_bytes());
                }
                frame_cursor += 1;
            }
            writer.write_all(&pcm_chunk)?;
            remaining -= block;
            rendered_frames += block;
        }
    }
    writer.flush()?;
    drop(writer);

    // WAV: write companion .cue chapter sheet.
    if job.format == ExportFormat::Wav {
        let cue_path = job.out_path.with_extension("cue");
        write_cue_sheet(&cue_path, &job.out_path, &track.title, &chapters)?;
        on_progress(1.0, format!("Exported WAV + .cue to {}", job.out_path.display()));
        return Ok(job.out_path.clone());
    }

    // Write FFMETADATA1 chapter file.
    on_progress(0.80, format!("Encoding {} with chapters via ffmpeg...", job.format.extension().to_uppercase()));
    let meta_path = job.out_path.with_extension("ffmeta.txt");
    write_ffmetadata(&meta_path, &track.title, &chapters)?;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-y", "-loglevel", "error", "-i"])
        .arg(&tmp_wav)
        .args(["-i"])
        .arg(&meta_path)
        .args(["-map_metadata", "1", "-map_chapters", "1"]);

    match job.format {
        ExportFormat::Flac => {
            cmd.args(["-c:a", "flac"]);
        }
        ExportFormat::MkaFlac => {
            cmd.args(["-c:a", "flac"]);
        }
        ExportFormat::OggVorbis => {
            cmd.args(["-c:a", "libvorbis", "-q:a", "7"]);
        }
        ExportFormat::M4aAac => {
            cmd.args(["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]);
        }
        ExportFormat::Mp3 => {
            cmd.args(["-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3"]);
        }
        ExportFormat::Wav => unreachable!(),
    }

    cmd.arg(&job.out_path);
    let output = cmd.output().context("running ffmpeg for suite export")?;

    let _ = std::fs::remove_file(&tmp_wav);
    let _ = std::fs::remove_file(&meta_path);

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("ffmpeg export failed: {}", err.trim()));
    }

    on_progress(
        1.0,
        format!(
            "Exported {} ({} chapters) to {}",
            job.format.extension().to_uppercase(),
            chapters.len(),
            job.out_path.display()
        ),
    );
    Ok(job.out_path.clone())
}

fn write_wav_header<W: Write>(w: &mut W, sr: u32, ch: u16, bits: u16, frames: u64) -> Result<()> {
    let block_align = ch * (bits / 8);
    let byte_rate = sr * block_align as u32;
    let data_bytes = (frames * block_align as u64).min(u32::MAX as u64 - 36) as u32;
    let riff_size = data_bytes + 36;

    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&ch.to_le_bytes())?;
    w.write_all(&sr.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&bits.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}

fn write_ffmetadata(path: &Path, title: &str, chapters: &[Chapter]) -> Result<()> {
    let mut out = format!(";FFMETADATA1\ntitle={title} (Dynamic Suite)\nartist=Warframe\n\n");
    for ch in chapters {
        let escaped = ch
            .title
            .replace('\\', "\\\\")
            .replace('=', "\\=")
            .replace(';', "\\;")
            .replace('#', "\\#");
        out.push_str(&format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={escaped}\n\n",
            ch.start_ms, ch.end_ms
        ));
    }
    std::fs::write(path, out)?;
    Ok(())
}

fn write_cue_sheet(cue_path: &Path, wav_path: &Path, title: &str, chapters: &[Chapter]) -> Result<()> {
    let wav_name = wav_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("suite.wav");
    let mut out = format!(
        "PERFORMER \"Warframe\"\nTITLE \"{title} (Dynamic Suite)\"\nFILE \"{wav_name}\" WAVE\n"
    );
    for (i, ch) in chapters.iter().enumerate() {
        let total_frames_75 = (ch.start_ms * 75) / 1000;
        let frames = total_frames_75 % 75;
        let total_secs = total_frames_75 / 75;
        let secs = total_secs % 60;
        let mins = total_secs / 60;
        out.push_str(&format!(
            "  TRACK {:02} AUDIO\n    TITLE \"{}\"\n    INDEX 01 {:02}:{:02}:{:02}\n",
            i + 1,
            ch.title,
            mins,
            secs,
            frames
        ));
    }
    std::fs::write(cue_path, out)?;
    Ok(())
}
