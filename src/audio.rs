//! Lock-free-ish synchronized realtime multi-stem audio engine powered by `cpal`.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use parking_lot::Mutex;

use crate::ee_parse::{FadeCurve, FaderPreset, TransitionDef};
use crate::loader::LoadedTrack;

/// Live snapshot read by the GUI each frame.
#[derive(Clone, Debug, Default)]
pub struct StemMeterSnapshot {
    pub current_gain: f32,
    pub target_gain: f32,
    pub peak: f32,
    pub mute: bool,
    pub solo: bool,
    pub manual_gain: f32,
    pub fading: bool,
}

/// Shared audio playback state updated from the GUI and rendered in the audio callback.
pub struct MixerState {
    pub track: Option<Arc<LoadedTrack>>,
    pub playing: bool,
    pub looping: bool,
    pub master_volume: f32,
    pub frame_pos_f64: f64,
    pub stem_states: Vec<StemRuntime>,
    pub active_transition_label: String,
    pub device_sample_rate: u32,
    pub device_channels: usize,
    pub seek_ramp: f32,
}

#[derive(Clone, Debug)]
pub struct StemRuntime {
    pub current_gain: f32,
    pub start_gain: f32,
    pub target_gain: f32,
    pub delay_remaining: f32,
    pub fade_duration: f32,
    pub elapsed: f32,
    pub curve: FadeCurve,
    pub mute: bool,
    pub solo: bool,
    pub manual_gain: f32,
    pub peak: f32,
}

impl StemRuntime {
    fn new(initial_gain: f32) -> Self {
        Self {
            current_gain: initial_gain,
            start_gain: initial_gain,
            target_gain: initial_gain,
            delay_remaining: 0.0,
            fade_duration: 0.0,
            elapsed: 0.0,
            curve: FadeCurve::Linear,
            mute: false,
            solo: false,
            manual_gain: 1.0,
            peak: 0.0,
        }
    }

    fn set_target(&mut self, target: f32, duration: f32, delay: f32, curve: FadeCurve) {
        self.start_gain = self.current_gain;
        self.target_gain = target;
        self.fade_duration = duration.max(0.01);
        self.delay_remaining = delay.max(0.0);
        self.elapsed = 0.0;
        self.curve = curve;
    }

    fn tick(&mut self, dt: f32) {
        if self.delay_remaining > 0.0 {
            self.delay_remaining = (self.delay_remaining - dt).max(0.0);
            return;
        }
        if (self.current_gain - self.target_gain).abs() > 0.0005 {
            self.elapsed += dt;
            let t = (self.elapsed / self.fade_duration).clamp(0.0, 1.0);
            let k = self.curve.apply(t);
            self.current_gain = self.start_gain + (self.target_gain - self.start_gain) * k;
            if t >= 1.0 {
                self.current_gain = self.target_gain;
            }
        }
    }
}

/// Owns the active `cpal` output stream and exposes high-level mixer controls.
pub struct AudioEngine {
    pub state: Arc<Mutex<MixerState>>,
    _stream: Option<Stream>,
}

impl AudioEngine {
    pub fn new() -> Result<Self> {
        let state = Arc::new(Mutex::new(MixerState {
            track: None,
            playing: false,
            looping: true,
            master_volume: 0.8,
            frame_pos_f64: 0.0,
            stem_states: Vec::new(),
            active_transition_label: "Idle".to_string(),
            device_sample_rate: 48000,
            device_channels: 2,
            seek_ramp: 1.0,
        }));

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow!("No default audio output device found"))?;
        let config = device.default_output_config()?;
        let dev_sr = config.sample_rate().0;
        let dev_ch = config.channels() as usize;

        {
            let mut s = state.lock();
            s.device_sample_rate = dev_sr;
            s.device_channels = dev_ch;
        }

        let state_cb = Arc::clone(&state);
        let err_fn = |err| eprintln!("audio stream error: {err}");

        let stream = match config.sample_format() {
            SampleFormat::F32 => device.build_output_stream(
                &config.into(),
                move |data: &mut [f32], _| render_block(&state_cb, data),
                err_fn,
                None,
            )?,
            SampleFormat::I16 => device.build_output_stream(
                &config.into(),
                move |data: &mut [i16], _| {
                    let mut tmp = vec![0.0f32; data.len()];
                    render_block(&state_cb, &mut tmp);
                    for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                        *dst = (src.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err_fn,
                None,
            )?,
            other => return Err(anyhow!("Unsupported audio sample format: {other:?}")),
        };
        stream.play()?;

        Ok(Self {
            state,
            _stream: Some(stream),
        })
    }

    /// Loads a decoded track into the mixer and applies its first preset immediately.
    pub fn load_track(&self, track: Arc<LoadedTrack>, initial_preset: Option<usize>) {
        let mut s = self.state.lock();
        let n = track.stems.len();
        let preset_vols = initial_preset
            .and_then(|i| track.multi_track.fader_presets.get(i))
            .map(|p| p.volumes.as_slice());
        s.stem_states = (0..n)
            .map(|i| {
                let g = preset_vols
                    .and_then(|vs| vs.get(i).copied())
                    .unwrap_or(1.0);
                StemRuntime::new(g)
            })
            .collect();
        s.frame_pos_f64 = 0.0;
        s.track = Some(track);
        s.playing = true;
        s.active_transition_label = match initial_preset {
            Some(i) => format!("Preset {i} (instant)"),
            None => "All stems (1.0)".to_string(),
        };
    }

    /// Applies a `FaderPreset` using either the preset's own fade time or a sequencer `TransitionDef`.
    pub fn apply_preset(&self, preset: &FaderPreset, transition: Option<&TransitionDef>, label: String) {
        let mut s = self.state.lock();
        let n = s.stem_states.len();
        let mut cascade_slot = 0usize;

        // Build ordered stem indices for cascade fade-outs.
        let mut fade_out_order: Vec<usize> = transition
            .map(|t| t.track_order.iter().copied().filter(|&idx| idx < n).collect())
            .unwrap_or_default();
        for idx in 0..n {
            if !fade_out_order.contains(&idx) {
                fade_out_order.push(idx);
            }
        }

        let mut delays = vec![0.0f32; n];
        if let Some(tr) = transition {
            if tr.cascade_delay > 0.0 {
                for &idx in &fade_out_order {
                    let target = preset.volumes.get(idx).copied().unwrap_or(0.0);
                    if target < s.stem_states[idx].current_gain {
                        delays[idx] = cascade_slot as f32 * tr.cascade_delay;
                        cascade_slot += 1;
                    }
                }
            }
        }

        for (idx, st) in s.stem_states.iter_mut().enumerate() {
            let target = preset.volumes.get(idx).copied().unwrap_or(0.0);
            let is_fading_out = target < st.current_gain;
            let (duration, curve, delay) = if let Some(tr) = transition {
                if is_fading_out && tr.cross_fade_out_time > 0.0 {
                    (tr.cross_fade_out_time, tr.cross_fade_out_type, delays[idx])
                } else if !is_fading_out && tr.cross_fade_in_time > 0.0 {
                    (tr.cross_fade_in_time, tr.cross_fade_in_type, 0.0)
                } else {
                    (preset.transition_in_time, preset.fade_type, delays[idx])
                }
            } else {
                (preset.transition_in_time, preset.fade_type, 0.0)
            };
            st.set_target(target, duration, delay, curve);
        }

        s.active_transition_label = label;
    }

    /// Instantly snaps every stem to `preset`, rewinds playback to `0:00`, and starts playing.
    pub fn restart_with_preset(&self, preset: &FaderPreset, label: String) {
        let mut s = self.state.lock();
        for (idx, st) in s.stem_states.iter_mut().enumerate() {
            let target = preset.volumes.get(idx).copied().unwrap_or(0.0);
            st.current_gain = target;
            st.start_gain = target;
            st.target_gain = target;
            st.delay_remaining = 0.0;
            st.elapsed = 0.0;
            st.fade_duration = 0.0;
        }
        s.frame_pos_f64 = 0.0;
        s.playing = true;
        s.seek_ramp = 0.0;
        s.active_transition_label = label;
    }

    /// Click-free seek to `target_secs` using a short fade-in ramp.
    pub fn seek_to(&self, target_secs: f64) {
        let mut s = self.state.lock();
        if let Some(ref tr) = s.track {
            s.frame_pos_f64 = (target_secs * tr.sample_rate as f64)
                .clamp(0.0, tr.loop_frames as f64);
            s.seek_ramp = 0.0;
        }
    }

    pub fn snapshot(&self) -> (bool, f32, f32, String, Vec<StemMeterSnapshot>) {
        let mut s = self.state.lock();
        let (pos_secs, dur_secs) = if let Some(ref tr) = s.track {
            let sr = tr.sample_rate.max(1) as f32;
            (s.frame_pos_f64 as f32 / sr, tr.loop_frames as f32 / sr)
        } else {
            (0.0, 0.0)
        };
        let meters = s
            .stem_states
            .iter_mut()
            .map(|st| {
                let p = st.peak;
                st.peak *= 0.85; // smooth falloff
                StemMeterSnapshot {
                    current_gain: st.current_gain,
                    target_gain: st.target_gain,
                    peak: p,
                    mute: st.mute,
                    solo: st.solo,
                    manual_gain: st.manual_gain,
                    fading: st.delay_remaining > 0.0
                        || (st.current_gain - st.target_gain).abs() > 0.001,
                }
            })
            .collect();
        (
            s.playing,
            pos_secs,
            dur_secs,
            s.active_transition_label.clone(),
            meters,
        )
    }
}

fn render_block(state: &Arc<Mutex<MixerState>>, out: &mut [f32]) {
    let mut s = state.lock();
    out.fill(0.0);
    if !s.playing {
        return;
    }
    let Some(track) = s.track.clone() else {
        return;
    };
    if track.loop_frames == 0 || track.stems.is_empty() {
        return;
    }

    let dev_ch = s.device_channels.max(1);
    let dev_sr = s.device_sample_rate.max(1) as f64;
    let src_sr = track.sample_rate.max(1) as f64;
    let step = src_sr / dev_sr;
    let dt = 1.0 / dev_sr as f32;
    let seek_ramp_step = dt / 0.012; // 12 ms smooth de-click ramp after seek/restart
    let master = s.master_volume;
    let any_solo = s.stem_states.iter().any(|st| st.solo);
    let loop_len = track.loop_frames;
    let frame_count = out.len() / dev_ch;

    for f in 0..frame_count {
        let mut frame_pos = s.frame_pos_f64;
        if frame_pos >= loop_len as f64 {
            if s.looping {
                frame_pos %= loop_len as f64;
                s.frame_pos_f64 = frame_pos;
            } else {
                s.playing = false;
                break;
            }
        }
        let idx0 = frame_pos as usize;
        let frac = (frame_pos - idx0 as f64) as f32;
        let idx1 = if idx0 + 1 < loop_len { idx0 + 1 } else { 0 };

        if s.seek_ramp < 1.0 {
            s.seek_ramp = (s.seek_ramp + seek_ramp_step).min(1.0);
        }
        let declick = s.seek_ramp;

        for c in 0..dev_ch {
            let mut sum = 0.0f32;
            for (si, stem) in track.stems.iter().enumerate() {
                let st = &mut s.stem_states[si];
                if c == 0 {
                    st.tick(dt);
                }
                let audible = if any_solo { st.solo } else { !st.mute };
                if !audible {
                    continue;
                }
                let stem_ch = stem.channels.max(1) as usize;
                let sc = c % stem_ch;
                let total_frames = stem.samples.len() / stem_ch;
                if total_frames == 0 {
                    continue;
                }
                let s0 = stem.samples[(idx0 % total_frames) * stem_ch + sc];
                let s1 = stem.samples[(idx1 % total_frames) * stem_ch + sc];
                let sample = s0 + (s1 - s0) * frac;
                let gain = st.current_gain * st.manual_gain * stem.base_volume;
                let val = sample * gain;
                if val.abs() > st.peak {
                    st.peak = val.abs();
                }
                sum += val;
            }
            out[f * dev_ch + c] = (sum * master * declick).clamp(-1.0, 1.0);
        }

        s.frame_pos_f64 += step;
    }
}
