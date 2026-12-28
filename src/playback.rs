use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use eframe::egui;

use crate::app::{FadeMode, LibraryFilter, LoadingState, MusicPlayerApp, PoolCycleMode, WorkerMsg};
use crate::languages;
use crate::loader::{CacheCatalog, EntryKind};
use crate::video::{self, VideoPlayer};

fn normalize_track_ref(raw: &str) -> String {
    raw.trim()
        .trim_end_matches(".wav")
        .trim_end_matches(".WAV")
        .to_ascii_lowercase()
}

fn build_used_track_paths(catalog: &CacheCatalog) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    let parent_of = |path: &str| -> String {
        match path.rfind('/') {
            Some(pos) => path[..=pos].to_string(),
            None => String::new(),
        }
    };
    let resolve_and_insert = |set: &mut std::collections::HashSet<String>, base_path: &str, name: &str| {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let resolved = if name.starts_with('/') {
            name.to_string()
        } else {
            format!("{}{}", parent_of(base_path), name)
        };
        set.insert(normalize_track_ref(&resolved));
    };

    for mtm in catalog.multi_tracks.values() {
        for stem in &mtm.tracks {
            resolve_and_insert(&mut set, &mtm.path, &stem.name);
        }
    }
    for seq in catalog.sequencers.values() {
        if !seq.default_transition.transition_sound.is_empty() {
            resolve_and_insert(&mut set, &seq.path, &seq.default_transition.transition_sound);
        }
        for tr in &seq.transitions {
            if !tr.transition_sound.is_empty() {
                resolve_and_insert(&mut set, &seq.path, &tr.transition_sound);
            }
        }
    }
    set
}

impl MusicPlayerApp {
    pub(crate) fn is_busy(&self) -> bool {
        self.loading.is_some()
    }

    pub(crate) fn load_catalog(&mut self) {
        if self.is_busy() {
            return;
        }
        let path = PathBuf::from(self.cache_dir_input.trim());
        self.available_languages = languages::scan_available_languages(&path);
        if !self.available_languages.iter().any(|l| l == &self.selected_language) {
            self.selected_language = if self.available_languages.iter().any(|l| l == "en") {
                "en".to_string()
            } else {
                self.available_languages.first().cloned().unwrap_or_default()
            };
        }
        let lang_code = self.selected_language.clone();
        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Cache",
            progress: 0.02,
            message: "Starting cache scan...".to_string(),
        });
        self.status = "Loading cache...".to_string();

        thread::spawn(move || {
            let vids = video::scan_videos(&path).map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::VideosScanned(vids));
            let res = CacheCatalog::open_with_progress(&path, |p, msg| {
                let _ = tx.send(WorkerMsg::Progress(p, msg));
            })
            .map(|cat| {
                let _ = tx.send(WorkerMsg::Progress(0.92, "Building Mix match index...".to_string()));
                let groups = crate::related::build_match_groups(&cat);
                (cat, groups)
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::CatalogLoaded(res));
            if !lang_code.is_empty() {
                let lres = languages::load_language_pack(&path, &lang_code)
                    .map(Arc::new)
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(WorkerMsg::LanguageLoaded(lres));
            }
        });
    }

    pub(crate) fn reload_language(&mut self, lang_code: String) {
        if self.is_busy() || lang_code.is_empty() {
            return;
        }
        let path = PathBuf::from(self.cache_dir_input.trim());
        self.selected_language = lang_code.clone();
        self.language_status = format!("Loading H.Misc_{lang_code}...");
        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Language",
            progress: 0.35,
            message: format!("Parsing Languages.bin ({lang_code})..."),
        });
        thread::spawn(move || {
            let lres = languages::load_language_pack(&path, &lang_code)
                .map(Arc::new)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::LanguageLoaded(lres));
        });
    }

    pub(crate) fn select_video(&mut self, idx: usize) {
        if self.is_busy() {
            return;
        }
        let Some(entry) = self.videos.get(idx).cloned() else {
            return;
        };
        let cache_dir = PathBuf::from(self.cache_dir_input.trim());
        let sc = self.stem_cache.clone();
        let title = entry.display_name.clone();

        // Pause audio when switching to video player.
        if let Some(ref audio) = self.audio {
            audio.state.lock().playing = false;
        }

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Video",
            progress: 0.15,
            message: format!("Extracting '{title}.bk2'..."),
        });
        self.status = format!("Loading video '{title}'...");

        thread::spawn(move || {
            let res = (|| -> anyhow::Result<(String, PathBuf, video::BinkInfo)> {
                let safe_stem = entry
                    .display_name
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&entry.display_name);
                let file_name = format!("{safe_stem}.bk2");
                let cfg = sc.config();
                let disk_dir = cfg.disk_dir.join("videos");
                let _ = std::fs::create_dir_all(&disk_dir);
                let bk2_path = disk_dir.join(&file_name);

                let bytes = if cfg.disk_enabled && bk2_path.is_file() {
                    let existing = std::fs::read(&bk2_path)?;
                    if existing.len() as u64 == entry.size_bytes {
                        existing
                    } else {
                        let b = video::extract_video_bytes(&cache_dir, &entry)?;
                        let _ = std::fs::write(&bk2_path, &b);
                        b
                    }
                } else {
                    let b = video::extract_video_bytes(&cache_dir, &entry)?;
                    let _ = std::fs::write(&bk2_path, &b);
                    b
                };

                let info = video::BinkInfo::parse_header(&bytes)
                    .ok_or_else(|| anyhow::anyhow!("Invalid Bink 2 header in {file_name}"))?;
                Ok((entry.display_name.clone(), bk2_path, info))
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::VideoReady {
                entry_idx: idx,
                result: res,
            });
        });
    }

    pub(crate) fn play_dialog_overlay(&mut self, dialog_idx: usize, restart_entry_idx: Option<usize>) {
        let Some(dialog) = self
            .catalog
            .as_ref()
            .and_then(|c| c.dialogs.get(dialog_idx))
            .cloned()
        else {
            return;
        };
        // In-game behavior: hold music at 0:00 until dialog audio is decoded, then start both in sync.
        self.pending_overlay = None;
        self.overlay_delayed = None;
        self.overlay_close_sound = (!dialog.close_sound.is_empty()).then(|| dialog.close_sound.clone());
        self.overlay_next_tx = (!dialog.next_transmission.is_empty()).then(|| dialog.next_transmission.clone());
        self.overlay_was_active = false;
        let delay_secs = dialog.start_delay.max(0.0);
        let open_snd = dialog.open_sound.clone();
        let catalog_opt = self.catalog.clone();
        let restarting = restart_entry_idx.is_some();
        if let Some(entry_idx) = restart_entry_idx {
            if self.selected_entry_idx == Some(entry_idx) {
                if let Some(ref audio) = self.audio {
                    let mut st = audio.state.lock();
                    st.playing = false;
                    st.frame_pos_f64 = 0.0;
                    st.stinger = None;
                }
            } else {
                self.select_track(entry_idx);
            }
        }
        let char_name = if !dialog.sender_key.is_empty() {
            self.languages
                .as_ref()
                .and_then(|l| l.get(&dialog.sender_key))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&dialog.speaker)
                .to_string()
        } else {
            dialog.speaker.clone()
        };
        let subtitle_text = self
            .languages
            .as_ref()
            .and_then(|l| l.get(&dialog.subtitle_key))
            .unwrap_or(&dialog.subtitle_key)
            .to_string();
        self.active_dialog_subtitle = Some((char_name.clone(), subtitle_text.clone()));
        self.active_dialog_filename = Some(dialog.sound_wav.clone());
        self.active_dialog_portrait = if dialog.portrait_path.is_empty() {
            None
        } else {
            Some(dialog.portrait_path.clone())
        };
        if !dialog.portrait_path.is_empty()
            && !self.portrait_textures.contains_key(&dialog.portrait_path)
        {
            self.request_portrait(dialog.portrait_path.clone());
        }
        let cache_dir = PathBuf::from(self.cache_dir_input.trim());
        let lang = self.selected_language.clone();
        let sc = self.stem_cache.clone();
        let (tx, rx) = mpsc::channel();
        self.overlay_rx = Some(rx);
        self.status = format!("Loading overlay dialog ({char_name})...");
        thread::spawn(move || {
            let res = crate::loader::load_dialog_track(&cache_dir, &dialog, &lang, Some(&sc))
                .map(|t| {
                    let s = &t.stems[0];
                    // Prepend optional OpenSound SFX chime right before the voice line.
                    let mut samples = Vec::new();
                    if !open_snd.is_empty() {
                        if let Some(ref cat) = catalog_opt {
                            if let Some((o_samples, o_sr, o_ch)) = cat.load_stinger(&open_snd) {
                                let o_ch = o_ch.max(1) as usize;
                                let v_ch = s.channels.max(1) as usize;
                                let o_frames = o_samples.len() / o_ch;
                                let out_frames = ((o_frames as f64) * (s.sample_rate.max(1) as f64 / o_sr.max(1) as f64)) as usize;
                                samples.reserve(out_frames * v_ch + s.samples.len());
                                for f in 0..out_frames {
                                    let src_f = ((f as f64 * o_sr.max(1) as f64) / s.sample_rate.max(1) as f64) as usize;
                                    let src_f = src_f.min(o_frames.saturating_sub(1));
                                    for c in 0..v_ch {
                                        samples.push(o_samples[src_f * o_ch + (c % o_ch)] * 0.75);
                                    }
                                }
                            }
                        }
                    }
                    samples.extend_from_slice(&s.samples);
                    (samples, s.sample_rate, s.channels)
                })
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::OverlayLoaded {
                speaker: char_name,
                subtitle: if delay_secs > 0.05 && restarting {
                    format!("[+{delay_secs:.1}s] {subtitle_text}")
                } else {
                    subtitle_text
                },
                result: res,
            });
        });
    }

    pub(crate) fn select_dialog(&mut self, idx: usize) {
        if self.is_busy() {
            return;
        }
        let Some(dialog) = self
            .catalog
            .as_ref()
            .and_then(|c| c.dialogs.get(idx))
            .cloned()
        else {
            return;
        };
        let cache_dir = PathBuf::from(self.cache_dir_input.trim());
        let lang = self.selected_language.clone();
        let sc = self.stem_cache.clone();
        let char_name = if !dialog.sender_key.is_empty() {
            self.languages
                .as_ref()
                .and_then(|l| l.get(&dialog.sender_key))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&dialog.speaker)
                .to_string()
        } else {
            dialog.speaker.clone()
        };
        let subtitle_text = self
            .languages
            .as_ref()
            .and_then(|l| l.get(&dialog.subtitle_key))
            .unwrap_or(&dialog.subtitle_key)
            .to_string();
        self.selected_dialog_idx = Some(idx);
        self.active_dialog_subtitle = Some((char_name.clone(), subtitle_text));
        self.active_dialog_filename = Some(dialog.sound_wav.clone());
        self.active_dialog_portrait = if dialog.portrait_path.is_empty() {
            None
        } else {
            Some(dialog.portrait_path.clone())
        };
        if !dialog.portrait_path.is_empty()
            && !self.portrait_textures.contains_key(&dialog.portrait_path)
        {
            self.request_portrait(dialog.portrait_path.clone());
        }

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Dialog",
            progress: 0.35,
            message: format!("Extracting {}...", dialog.sound_wav),
        });
        self.status = format!("Loading dialog ({})...", dialog.speaker);

        thread::spawn(move || {
            let res = crate::loader::load_dialog_track(&cache_dir, &dialog, &lang, Some(&sc))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::TrackLoaded {
                entry_idx: idx,
                state_override: None,
                preset_override: None,
                result: res,
            });
        });
    }

    fn restore_track_with_saved_state(
        &mut self,
        idx: usize,
        state_override: Option<usize>,
        preset_override: Option<usize>,
    ) {
        if self.is_busy() {
            return;
        }
        let Some(ref catalog) = self.catalog else {
            return;
        };
        let Some(entry) = catalog.entries.get(idx).cloned() else {
            return;
        };
        let catalog_bg = catalog.clone();
        let cache_bg = self.stem_cache.clone();
        let title = entry.display_name.clone();

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Restoring Last Track",
            progress: 0.02,
            message: format!("Restoring '{title}'..."),
        });
        self.status = format!("Restoring '{title}'...");

        thread::spawn(move || {
            let res = catalog_bg
                .load_track_with_progress(&entry, Some(&cache_bg), |p, msg| {
                    let _ = tx.send(WorkerMsg::Progress(p, msg));
                })
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::TrackLoaded {
                entry_idx: idx,
                state_override,
                preset_override,
                result: res,
            });
        });
    }

    pub(crate) fn select_track(&mut self, idx: usize) {
        if self.is_busy() {
            return;
        }
        self.selected_dialog_idx = None;
        self.active_dialog_subtitle = None;
        self.active_dialog_filename = None;
        self.active_dialog_portrait = None;
        let Some(ref catalog) = self.catalog else {
            return;
        };
        let Some(entry) = catalog.entries.get(idx).cloned() else {
            return;
        };
        let catalog_bg = catalog.clone();
        let cache_bg = self.stem_cache.clone();
        let title = entry.display_name.clone();

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Track",
            progress: 0.02,
            message: format!("Loading '{title}'..."),
        });
        self.status = format!("Loading '{title}'...");

        thread::spawn(move || {
            let res = catalog_bg
                .load_track_with_progress(&entry, Some(&cache_bg), |p, msg| {
                    let _ = tx.send(WorkerMsg::Progress(p, msg));
                })
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::TrackLoaded {
                entry_idx: idx,
                state_override: None,
                preset_override: None,
                result: res,
            });
        });
    }

    pub(crate) fn request_portrait(&mut self, portrait_path: String) {
        let cache_dir = PathBuf::from(self.cache_dir_input.trim());
        let existing_cache = self.portrait_cache.clone();
        let (tx, rx) = mpsc::channel();
        self.portrait_rx = Some(rx);
        // Reserve key as None so we don't spam duplicate threads while loading.
        self.portrait_textures.insert(portrait_path.clone(), None);
        thread::spawn(move || {
            let cache_arc = match existing_cache {
                Some(c) => Some(c),
                None => crate::portrait::PortraitCache::open(&cache_dir)
                    .ok()
                    .map(|c| Arc::new(parking_lot::Mutex::new(c))),
            };
            let img = cache_arc
                .as_ref()
                .and_then(|c| c.lock().load_color_image(&portrait_path).ok());
            let _ = tx.send(WorkerMsg::PortraitLoaded {
                path: portrait_path,
                image: img,
            });
        });
    }

    pub(crate) fn poll_worker(&mut self) {
        // Fire delayed dialog overlay once its StartDelay elapsed over the running music.
        if let Some((due, ..)) = self.overlay_delayed.as_ref() {
            if Instant::now() >= *due {
                if let Some((_, speaker, subtitle, samples, sr, ch)) = self.overlay_delayed.take() {
                    if let Some(ref audio) = self.audio {
                        audio.play_stinger(samples, sr, ch, 1.0);
                    }
                    self.active_dialog_subtitle = Some((speaker.clone(), subtitle));
                    self.overlay_was_active = true;
                    self.status = format!("Playing overlay: {speaker}");
                }
            }
        }

        // Detect end of active dialog overlay -> play CloseSound SFX and chain NextTransmission.
        if let Some(ref audio) = self.audio {
            let active_now = audio.is_stinger_active();
            if self.overlay_was_active && !active_now && self.overlay_delayed.is_none() {
                self.overlay_was_active = false;
                if let Some(close_snd) = self.overlay_close_sound.take() {
                    if let Some(ref cat) = self.catalog {
                        if let Some((cs, csr, cch)) = cat.load_stinger(&close_snd) {
                            audio.play_stinger(cs, csr, cch, 0.7);
                        }
                    }
                }
                if let Some(next_path) = self.overlay_next_tx.take() {
                    let next_idx = self.catalog.as_ref().and_then(|cat| {
                        cat.dialogs
                            .iter()
                            .position(|d| d.path.eq_ignore_ascii_case(&next_path))
                    });
                    if let Some(ni) = next_idx {
                        self.play_dialog_overlay(ni, None);
                    }
                }
            } else if active_now {
                self.overlay_was_active = true;
            }
        }

        // Poll async dialog overlay (plays over running music with SoundBank ducking).
        if let Some(ref rx) = self.overlay_rx {
            while let Ok(msg) = rx.try_recv() {
                if let WorkerMsg::OverlayLoaded { speaker, subtitle, result } = msg {
                    match result {
                        Ok((samples, sr, ch)) => {
                            if self.loading.is_some() {
                                // Music track is still loading; hold overlay until TrackLoaded finishes
                                // so `load_track` does not wipe the dialog stinger.
                                self.pending_overlay = Some((speaker.clone(), subtitle, samples, sr, ch));
                                self.status = format!("Queued overlay: {speaker} (waiting for track...)");
                            } else {
                                if let Some(ref audio) = self.audio {
                                    audio.play_stinger_synced(samples, sr, ch, 1.0);
                                }
                                self.overlay_was_active = true;
                                self.active_dialog_subtitle = Some((speaker.clone(), subtitle));
                                self.status = format!("Playing overlay: {speaker}");
                            }
                        }
                        Err(err) => {
                            self.status = format!("Overlay failed: {err}");
                        }
                    }
                }
            }
        }

        // Poll async portrait texture decode independently of the main worker.
        if let Some(ref rx) = self.portrait_rx {
            while let Ok(msg) = rx.try_recv() {
                if let WorkerMsg::PortraitLoaded { path, image } = msg {
                    if let Some(ctx) = self.last_egui_ctx.as_ref() {
                        if self.portrait_textures.len() >= 64 {
                            if let Some(evict_key) = self.portrait_textures.keys().next().cloned() {
                                self.portrait_textures.remove(&evict_key);
                            }
                        }
                        let handle = image.map(|img| {
                            ctx.load_texture(
                                format!("portrait:{path}"),
                                img,
                                egui::TextureOptions::LINEAR,
                            )
                        });
                        self.portrait_textures.insert(path, handle);
                    }
                }
            }
        }
        let mut done = false;
        let mut catalog_ready_for_restore = false;
        let mut loaded_track_msg = None;

        if let Some(ref rx) = self.worker_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    WorkerMsg::Progress(p, text) => {
                        if let Some(ref mut l) = self.loading {
                            l.progress = p.clamp(0.0, 1.0);
                            l.message = text.clone();
                        }
                        self.status = text;
                    }
                    WorkerMsg::CatalogLoaded(res) => {
                        match res {
                            Ok((catalog, groups)) => {
                                let count = catalog.entries.len();
                                let cache_info = catalog.cache_status.clone();
                                self.match_groups = groups;
                                self.used_track_paths = build_used_track_paths(&catalog);
                                self.catalog = Some(catalog);
                                self.show_settings = false;
                                self.status = format!("{count} items ({cache_info}) — pick a track on the left");
                                if self.selected_language.is_empty() {
                                    done = true;
                                    catalog_ready_for_restore = true;
                                } else if let Some(ref mut l) = self.loading {
                                    l.progress = 0.96;
                                    l.message = format!("Parsing Languages.bin ({})...", self.selected_language);
                                }
                            }
                            Err(err) => {
                                done = true;
                                self.status = format!("Error: {err}");
                            }
                        }
                    }
                    WorkerMsg::LanguageLoaded(res) => {
                        done = true;
                        catalog_ready_for_restore = true;
                        match res {
                            Ok(lang) => {
                                let fail_note = if lang.failed_count > 0 {
                                    format!(", {} failed", lang.failed_count)
                                } else {
                                    String::new()
                                };
                                self.language_status = format!(
                                    "{} (v{}) · {} strings ({} subtitles{fail_note})",
                                    lang.lang_code.to_uppercase(),
                                    lang.format_version,
                                    lang.entries.len(),
                                    lang.subtitle_count
                                );
                                self.selected_language = lang.lang_code.clone();
                                // Refresh currently shown dialog subtitle in the newly selected language.
                                if let (Some(d_idx), Some(ref cat)) = (self.selected_dialog_idx, self.catalog.as_ref()) {
                                    if let Some(d) = cat.dialogs.get(d_idx) {
                                        let char_name = if !d.sender_key.is_empty() {
                                            lang.get(&d.sender_key)
                                                .filter(|s| !s.trim().is_empty())
                                                .unwrap_or(&d.speaker)
                                                .to_string()
                                        } else {
                                            d.speaker.clone()
                                        };
                                        let sub = lang
                                            .get(&d.subtitle_key)
                                            .unwrap_or(&d.subtitle_key)
                                            .to_string();
                                        self.active_dialog_subtitle = Some((char_name, sub));
                                    }
                                }
                                self.languages = Some(lang);
                            }
                            Err(err) => {
                                self.language_status = format!("Language error: {err}");
                            }
                        }
                    }
                    WorkerMsg::TrackLoaded {
                        entry_idx,
                        state_override,
                        preset_override,
                        result,
                    } => {
                        done = true;
                        loaded_track_msg = Some((entry_idx, state_override, preset_override, result));
                    }
                    WorkerMsg::VideosScanned(res) => {
                        if let Ok(vids) = res {
                            self.videos = vids;
                        }
                    }
                    WorkerMsg::VideoReady { entry_idx, result } => {
                        done = true;
                        match result {
                            Ok((title, bk2_path, info)) => {
                                let cache_dir = PathBuf::from(self.cache_dir_input.trim());
                                match video::find_bink_dll(&cache_dir) {
                                    Some(dll) => match VideoPlayer::start(title.clone(), bk2_path, dll, info) {
                                        Ok(player) => {
                                            self.selected_video_idx = Some(entry_idx);
                                            self.video_texture = None;
                                            self.video_last_frame_idx = u32::MAX;
                                            self.status = format!(
                                                "Video: {title} ({}x{} @ {:.1} fps)",
                                                info.width, info.height, info.fps
                                            );
                                            self.video_player = Some(player);
                                        }
                                        Err(err) => {
                                            self.status = format!("Video start failed: {err:#}");
                                        }
                                    },
                                    None => {
                                        self.status = format!(
                                            "bink2w64.dll not found at ..\\Tools\\Bink2\\bink2w64.dll (saved {})",
                                            bk2_path.display()
                                        );
                                    }
                                }
                            }
                            Err(err) => {
                                self.status = format!("Video load failed: {err}");
                            }
                        }
                    }
                    WorkerMsg::PortraitLoaded { .. } => {}
                    WorkerMsg::OverlayLoaded { .. } => {}
                    #[cfg(has_export)]
                    WorkerMsg::SuiteExported(res) => {
                        done = true;
                        match res {
                            Ok(path) => {
                                let msg = format!("Suite exported: {}", path.display());
                                self.status = msg.clone();
                                self.suite_status = msg;
                            }
                            Err(err) => {
                                let msg = format!("Suite export failed: {err}");
                                self.status = msg.clone();
                                self.suite_status = msg;
                            }
                        }
                    }
                }
            }
        }

        if done {
            self.worker_rx = None;
            self.loading = None;
        }
        if catalog_ready_for_restore && self.active_track.is_none() && !self.config.last_track_path.is_empty() {
            let saved_path = self.config.last_track_path.clone();
            let restore_idx = self
                .catalog
                .as_ref()
                .and_then(|c| c.entries.iter().position(|e| e.path == saved_path));
            if let Some(ri) = restore_idx {
                self.restore_track_with_saved_state(ri, self.config.last_state_idx, self.config.last_preset_idx);
            }
        }

        if let Some((idx, state_override, preset_override, res)) = loaded_track_msg {
            match res {
                Ok(track) => {
                    let initial_state = state_override.or_else(|| {
                        track.sequencer.as_ref().and_then(|s| {
                            let loaded_mtm = track.multi_track.path.as_str();
                            // Prefer GeneralAmbient inside the ACTUALLY loaded MultiTrackMusic set,
                            // otherwise the first query belonging to that loaded set.
                            s.queries
                                .iter()
                                .position(|q| {
                                    CacheCatalog::resolve_mtm_path(&s.path, &q.multi_track_music)
                                        == loaded_mtm
                                        && q.preset_name.eq_ignore_ascii_case("GeneralAmbient")
                                })
                                .or_else(|| {
                                    s.queries.iter().position(|q| {
                                        CacheCatalog::resolve_mtm_path(&s.path, &q.multi_track_music)
                                            == loaded_mtm
                                    })
                                })
                                .or_else(|| (!s.queries.is_empty()).then_some(0))
                        })
                    });
                    let initial_preset = preset_override
                        .or_else(|| {
                            initial_state.and_then(|si| {
                                track
                                    .sequencer
                                    .as_ref()?
                                    .queries
                                    .get(si)?
                                    .fader_presets
                                    .first()
                                    .copied()
                            })
                        })
                        .or_else(|| (!track.multi_track.fader_presets.is_empty()).then_some(0));

                    let track = Arc::new(track);
                    let start_sec = if state_override.is_none()
                        && preset_override.is_none()
                        && self.selected_dialog_idx.is_none()
                        && !track.multi_track.start_times.is_empty()
                    {
                        self.pick_start_time(&track)
                    } else {
                        None
                    };
                    if let Some(ref audio) = self.audio {
                        audio.load_track(Arc::clone(&track), initial_preset);
                        // Apply SoundBank pitch, attack envelope, and ONE_SHOT play_mode.
                        if let Some(first_stem) = track.stems.first() {
                            let mut st = audio.state.lock();
                            st.pitch_rate = first_stem
                                .bank_meta
                                .pitch
                                .map(|(lo, hi)| ((lo + hi) * 0.5).clamp(0.5, 2.0))
                                .unwrap_or(1.0);
                            if let Some((att, _dec)) = first_stem.bank_meta.envelope_secs {
                                st.attack_secs = att.clamp(0.0, 2.0);
                                st.attack_ramp = if att > 0.01 { 0.0 } else { 1.0 };
                            } else {
                                st.attack_secs = 0.0;
                                st.attack_ramp = 1.0;
                            }
                            if let Some((att, _sus, dec)) = first_stem.bank_meta.ducking_secs {
                                st.duck_attack_secs = att.clamp(0.01, 1.0);
                                st.duck_release_secs = dec.clamp(0.05, 2.0);
                            } else {
                                st.duck_attack_secs = 0.05;
                                st.duck_release_secs = 0.35;
                            }
                            if first_stem.bank_meta.play_mode_looping == Some(false) {
                                st.looping = false;
                            }
                        }
                        if let Some(sec) = start_sec {
                            if sec > 0.05 {
                                audio.seek_to(sec as f64);
                            }
                        }
                        if self.config.audio_autoplay && self.pending_overlay.is_none() {
                            audio.state.lock().playing = true;
                        }
                    }
                    self.status = format!(
                        "{} · {} stems · {} Hz · Lossless",
                        track.title,
                        track.stems.len(),
                        track.sample_rate
                    );
                    if self.selected_dialog_idx.is_none() {
                        self.selected_entry_idx = Some(idx);
                        if let Some(entry_path) = self
                            .catalog
                            .as_ref()
                            .and_then(|c| c.entries.get(idx))
                            .map(|e| e.path.clone())
                        {
                            self.config.last_track_path = entry_path;
                            self.config.last_state_idx = initial_state;
                            self.config.last_preset_idx = initial_preset;
                            let _ = self.config.save();
                        }
                    }
                    self.active_state_idx = initial_state;
                    self.active_preset_idx = initial_preset;
                    self.active_track = Some(track);
                    self.pool_cursor = 0;
                    self.schedule_next_pool_switch();
                    // If a Mix dialog overlay finished loading before the music track, start both in exact sync.
                    if let Some((speaker, subtitle, samples, sr, ch)) = self.pending_overlay.take() {
                        if let Some(ref audio) = self.audio {
                            audio.play_stinger_synced(samples, sr, ch, 1.0);
                        }
                        self.active_dialog_subtitle = Some((speaker.clone(), subtitle));
                        self.status = format!("Playing overlay: {speaker}");
                    }
                }
                Err(err) => {
                    self.status = format!("Load failed: {err}");
                    if let Some((ref spk, ref mut sub)) = self.active_dialog_subtitle {
                        if !sub.contains("⚠ Audio:") {
                            sub.push_str(&format!("\n\n⚠ Audio: {err}"));
                        }
                        let _ = spk;
                    }
                }
            }
        }
    }

    pub(crate) fn visible_indices(&self) -> Vec<usize> {
        let Some(ref catalog) = self.catalog else {
            return Vec::new();
        };
        let filter = self.search.to_lowercase();
        let kind_filter = self.library_filter;
        catalog
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let kind_ok = match kind_filter {
                    LibraryFilter::All => true,
                    LibraryFilter::Sequencer => e.kind == EntryKind::Sequencer,
                    LibraryFilter::MultiTrack => e.kind == EntryKind::MultiTrack,
                    LibraryFilter::SingleTrack => e.kind == EntryKind::SingleTrack,
                };
                let text_ok = filter.is_empty()
                    || e.display_name.to_lowercase().contains(&filter)
                    || e.path.to_lowercase().contains(&filter)
                    || catalog
                        .level_refs
                        .get(&e.path)
                        .is_some_and(|lvls| lvls.iter().any(|l| l.to_lowercase().contains(&filter)));
                kind_ok && text_ok
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn step_track(&mut self, delta: isize) {
        if self.is_busy() {
            return;
        }
        let visible = self.visible_indices();
        if visible.is_empty() {
            return;
        }
        let next_pos = match self
            .selected_entry_idx
            .and_then(|sel| visible.iter().position(|&i| i == sel))
        {
            Some(pos) => (pos as isize + delta).rem_euclid(visible.len() as isize) as usize,
            None => 0,
        };
        self.select_track(visible[next_pos]);
    }

    pub(crate) fn switch_state(&mut self, state_idx: usize, preset_override: Option<usize>, restart_instant: bool) {
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(seq) = track.sequencer.as_ref() else {
            return;
        };
        let Some(query) = seq.queries.get(state_idx) else {
            return;
        };
        let Some(preset_idx) = preset_override.or_else(|| query.fader_presets.first().copied()) else {
            return;
        };

        // If this state references a different MultiTrackMusic (e.g. RailjackOneCmbt <-> RailjackOneAmb),
        // load that track in the background (or instantly from RAM cache) while keeping the sequencer!
        if !query.multi_track_music.is_empty() {
            let target_mtm = CacheCatalog::resolve_mtm_path(&seq.path, &query.multi_track_music);
            if !target_mtm.eq_ignore_ascii_case(&track.multi_track.path) {
                if self.is_busy() {
                    return;
                }
                if let Some(ref catalog) = self.catalog {
                    let catalog_bg = catalog.clone();
                    let cache_bg = self.stem_cache.clone();
                    let seq_owned = seq.clone();
                    let entry_idx = self.selected_entry_idx.unwrap_or(0);
                    let title = query.preset_name.clone();
                    let (tx, rx) = mpsc::channel();
                    self.worker_rx = Some(rx);
                    self.loading = Some(LoadingState {
                        kind: "Switching MultiTrackMusic",
                        progress: 0.05,
                        message: format!("Loading '{title}' stems..."),
                    });
                    self.status = format!("Switching to {target_mtm}...");
                    thread::spawn(move || {
                        let res = catalog_bg
                            .load_multi_track_with_progress(
                                &target_mtm,
                                &title,
                                Some(seq_owned),
                                Some(&cache_bg),
                                |p, msg| {
                                    let _ = tx.send(WorkerMsg::Progress(p, msg));
                                },
                            )
                            .map_err(|e| format!("{e:#}"));
                        let _ = tx.send(WorkerMsg::TrackLoaded {
                            entry_idx,
                            state_override: Some(state_idx),
                            preset_override: Some(preset_idx),
                            result: res,
                        });
                    });
                }
                return;
            }
        }

        let Some(preset) = track.multi_track.fader_presets.get(preset_idx) else {
            return;
        };

        self.pool_cursor = query
            .fader_presets
            .iter()
            .position(|&p| p == preset_idx)
            .unwrap_or(0);

        if restart_instant {
            let label = format!("{} · P{preset_idx}", query.preset_name);
            if let Some(ref audio) = self.audio {
                audio.restart_with_preset(preset, label);
            }
            self.active_state_idx = Some(state_idx);
            self.active_preset_idx = Some(preset_idx);
            self.schedule_next_pool_switch();
            return;
        }

        let transition = if self.fade_mode == FadeMode::Game {
            self.active_state_idx
                .map(|from| seq.transition_for(from, state_idx))
        } else {
            None
        };
        let mut preset_owned = preset.clone();
        if let Some(secs) = self.fade_mode.override_secs() {
            preset_owned.transition_in_time = secs;
        }
        let label = format!("{} · P{preset_idx}", query.preset_name);
        if let Some(ref audio) = self.audio {
            audio.apply_preset(&preset_owned, transition, label);
            // Apply real MixEffect snapshot Duckings (matched against SoundBank.mixing_group).
        if let Some(ref audio) = self.audio {
            if self.fade_mode == FadeMode::Game {
                let clean = query.mix_effect.trim().trim_matches('"');
                let info = self.catalog.as_ref().and_then(|c| {
                    c.mix_effects.get(clean).or_else(|| {
                        clean
                            .rsplit('/')
                            .next()
                            .and_then(|short| c.mix_effects.get(short))
                    })
                });
                audio.set_mix_effect_snapshot(info);
            } else {
                audio.set_mix_effect_snapshot(None);
            }
        }

        // Fire optional TransitionSound stinger in Game Fade mode.
            if let Some(tr) = transition {
                if !tr.transition_sound.is_empty() {
                    if let Some(ref catalog) = self.catalog {
                        if let Some((samples, sr, ch)) = catalog.load_stinger(&tr.transition_sound) {
                            audio.play_stinger(samples, sr, ch, 0.85);
                        }
                    }
                }
            }
        }
        self.active_state_idx = Some(state_idx);
        self.active_preset_idx = Some(preset_idx);
        self.schedule_next_pool_switch();
    }

    pub(crate) fn schedule_next_pool_switch(&mut self) {
        let Some(track) = self.active_track.as_ref() else {
            self.pool_next_switch_at = None;
            return;
        };
        let Some(si) = self.active_state_idx else {
            self.pool_next_switch_at = None;
            return;
        };
        let Some(q) = track.sequencer.as_ref().and_then(|s| s.queries.get(si)) else {
            self.pool_next_switch_at = None;
            return;
        };
        if q.fader_presets.len() <= 1 {
            self.pool_next_switch_at = None;
            return;
        }
        let should_cycle = match self.pool_cycle_mode {
            PoolCycleMode::Off => false,
            PoolCycleMode::GameRules => q.randomized_fader_preset,
            PoolCycleMode::ForceSequential => true,
        };
        if !should_cycle {
            self.pool_next_switch_at = None;
            return;
        }
        let min_s = q.randomize_fader_time.0.max(0) as u64;
        let max_s = q.randomize_fader_time.1.max(min_s as i32) as u64;
        let wait_secs = if max_s == 0 {
            15
        } else if min_s == max_s {
            min_s
        } else {
            // Simple deterministic jitter using current subsec nanos (no extra rand dep).
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as u64)
                .unwrap_or(0);
            min_s + (nanos % (max_s - min_s + 1))
        };
        self.pool_next_switch_at = Some(Instant::now() + std::time::Duration::from_secs(wait_secs));
    }

    pub(crate) fn tick_pool_cycle(&mut self) {
        let Some(due) = self.pool_next_switch_at else {
            return;
        };
        if Instant::now() < due {
            return;
        }
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(si) = self.active_state_idx else {
            return;
        };
        let Some(q) = track.sequencer.as_ref().and_then(|s| s.queries.get(si)) else {
            return;
        };
        if q.fader_presets.len() <= 1 {
            self.pool_next_switch_at = None;
            return;
        }
        let next_pos = match self.pool_cycle_mode {
            PoolCycleMode::GameRules => {
                // Pick a different preset from the pool using subsec nanos.
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() as usize)
                    .unwrap_or(1);
                let offset = 1 + (nanos % (q.fader_presets.len() - 1));
                (self.pool_cursor + offset) % q.fader_presets.len()
            }
            PoolCycleMode::ForceSequential => (self.pool_cursor + 1) % q.fader_presets.len(),
            PoolCycleMode::Off => return,
        };
        self.pool_cursor = next_pos;
        let next_preset_idx = q.fader_presets[next_pos];
        if let Some(preset) = track.multi_track.fader_presets.get(next_preset_idx) {
            let mut preset_owned = preset.clone();
            if let Some(secs) = self.fade_mode.override_secs() {
                preset_owned.transition_in_time = secs;
            }
            let label = format!("{} · P{next_preset_idx} (pool)", q.preset_name);
            if let Some(ref audio) = self.audio {
                audio.apply_preset(&preset_owned, None, label);
            }
            self.active_preset_idx = Some(next_preset_idx);
        }
        self.schedule_next_pool_switch();
    }

    pub(crate) fn switch_preset(&mut self, preset_idx: usize) {
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(preset) = track.multi_track.fader_presets.get(preset_idx) else {
            return;
        };
        let label = format!("Preset P{preset_idx}");
        if let Some(ref audio) = self.audio {
            audio.restart_with_preset(preset, label);
        }
        self.active_preset_idx = Some(preset_idx);
        if self.selected_dialog_idx.is_none() {
            self.config.last_preset_idx = Some(preset_idx);
            let _ = self.config.save();
        }
    }

    fn pick_start_time(&mut self, track: &crate::loader::LoadedTrack) -> Option<f32> {
        let times = &track.multi_track.start_times;
        if times.is_empty() {
            return None;
        }
        let method = track.multi_track.start_time_pick_method.as_str();
        if self.start_time_track_key != track.multi_track.path {
            self.start_time_track_key = track.multi_track.path.clone();
            self.start_time_bag.clear();
        }
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as usize)
            .unwrap_or(0)
            ^ self.pool_rng_state as usize;
        self.pool_rng_state = self
            .pool_rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);

        let idx = if method.contains("NO_REPEAT") {
            if self.start_time_bag.is_empty() {
                self.start_time_bag = (0..times.len()).collect();
            }
            let pos = seed % self.start_time_bag.len();
            self.start_time_bag.remove(pos)
        } else if method.contains("RANDOM") {
            seed % times.len()
        } else {
            // Sequential / default: first cue
            0
        };
        times.get(idx).copied()
    }

    pub(crate) fn tick_simulator(&mut self) {
        if !self.sim_enabled || self.last_sim_eval.elapsed().as_secs_f32() < 0.35 {
            return;
        }
        if let Some(until) = self.sim_cooldown_until {
            if Instant::now() < until {
                return;
            }
        }
        self.last_sim_eval = Instant::now();
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(seq) = track.sequencer.as_ref() else {
            return;
        };

        let cur = self.active_state_idx;
        let matched = seq.queries.iter().position(|q| {
            let alerted_ok =
                self.sim_alerted >= q.alerted_agents.0 && self.sim_alerted <= q.alerted_agents.1;
            let dist_ok = self.sim_distance >= q.nearness_threshold.0
                && self.sim_distance <= q.nearness_threshold.1;
            let intensity_ok =
                self.sim_intensity >= q.intensity.0 && self.sim_intensity <= q.intensity.1;
            let prev_ok = q.valid_previous_states.is_empty()
                || cur.is_some_and(|c| q.valid_previous_states.contains(&c));
            alerted_ok && dist_ok && intensity_ok && prev_ok
        });

        // Apply VariableLinks (e.g. Soulframe's RTV_DISTANCE_TO_ENEMY -> faderTrack) when simulator is enabled.
        if let Some(active_idx) = self.active_state_idx {
            if let Some(q) = seq.queries.get(active_idx) {
                if !q.variable_links.is_empty() {
                    if let Some(ref audio) = self.audio {
                        let d_min = seq.distance_to_enemy_limits.0 as f32;
                        let d_max = seq.distance_to_enemy_limits.1.max(seq.distance_to_enemy_limits.0 + 1) as f32;
                        let norm = ((self.sim_distance as f32 - d_min) / (d_max - d_min)).clamp(0.0, 1.0);
                        for vl in &q.variable_links {
                            if vl.var.eq_ignore_ascii_case("RTV_DISTANCE_TO_ENEMY") {
                                let t = if vl.invert_range { 1.0 - norm } else { norm };
                                let gain = vl.fader_range.0 + (vl.fader_range.1 - vl.fader_range.0) * t;
                                audio.set_stem_fader_gain(vl.fader_track, gain);
                            }
                        }
                    }
                }
            }
        }

        if let Some(next_idx) = matched {
            if Some(next_idx) != self.active_state_idx {
                let q = &seq.queries[next_idx];
                // Roll ChanceToPlay (< 1.0) before switching state.
                if q.chance_to_play < 0.999 {
                    self.pool_rng_state = self
                        .pool_rng_state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    let roll = ((self.pool_rng_state >> 32) as f32) / (u32::MAX as f32);
                    if roll > q.chance_to_play.clamp(0.0, 1.0) {
                        if q.min_time_post_state_fail > 0.0 {
                            self.sim_cooldown_until = Some(
                                Instant::now()
                                    + std::time::Duration::from_secs_f32(q.min_time_post_state_fail),
                            );
                        }
                        return;
                    }
                }
                self.switch_state(next_idx, None, false);
                if q.min_reeval_delay > 0.0 {
                    self.sim_cooldown_until = Some(
                        Instant::now() + std::time::Duration::from_secs_f32(q.min_reeval_delay),
                    );
                }
            }
        }
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut toggle_play = false;
        let mut seek_delta = 0.0f64;
        let mut step_delta = 0isize;

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) {
                toggle_play = true;
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                seek_delta = -5.0;
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                seek_delta = 5.0;
            }
            if i.key_pressed(egui::Key::N) {
                step_delta = 1;
            }
            if i.key_pressed(egui::Key::P) {
                step_delta = -1;
            }
        });

        if let Some(ref audio) = self.audio {
            if toggle_play {
                let mut s = audio.state.lock();
                s.playing = !s.playing;
            }
            if seek_delta != 0.0 {
                let mut s = audio.state.lock();
                if let Some(ref tr) = s.track {
                    s.frame_pos_f64 = (s.frame_pos_f64 + seek_delta * tr.sample_rate as f64)
                        .clamp(0.0, tr.loop_frames as f64);
                    s.seek_ramp = 0.0;
                }
            }
        }
        if step_delta != 0 {
            self.step_track(step_delta);
        }
    }
}
