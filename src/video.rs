//! Bink 2 (`.bk2`) video catalog loader and live frame player.
//!
//! Dynamically loads the user's own `bink2w64.dll` (found at
//! `..\Tools\Bink2\bink2w64.dll` next to `Cache.Windows`) at runtime without
//! bundling the proprietary DLL.
//!
//! ## Credits
//!
//! `bink2w64.dll` export signatures, `SURFACE_RGBA | COPY_ALL` flags, and
//! handle dimension verification adapted from
//! [`xRopers/wfscan`](https://github.com/xRopers/wfscan)
//! (`crates/wfscan-core/src/formats/video/decode.rs`, commit `164dd3e`).

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use lotus_lib::cache_pair::{CachePair, CachePairReader};
use lotus_lib::package::{PackageCollection, PackageType};
use lotus_lib::toc::FileNode;
use parking_lot::Mutex;

/// One `.bk2` video entry discovered in `H/B/F.VideoTexture`.
#[derive(Clone, Debug)]
pub struct VideoEntry {
    pub path: String,
    pub display_name: String,
    pub size_bytes: u64,
    pub source_cache: PackageType,
    pub duration_secs: Option<f32>,
    pub audio_tracks: Option<u32>,
}

/// Basic metadata parsed from the Bink 2 (`KB2*`) header.
#[derive(Clone, Copy, Debug)]
pub struct BinkInfo {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub fps: f32,
    pub audio_tracks: u32,
}

impl BinkInfo {
    pub fn parse_header(data: &[u8]) -> Option<Self> {
        if data.len() < 44 {
            return None;
        }
        if !data.starts_with(b"KB2") {
            return None;
        }
        let u32_at = |off: usize| -> u32 {
            u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
        };
        let frames = u32_at(8);
        let width = u32_at(20);
        let height = u32_at(24);
        let fps_num = u32_at(28);
        let fps_den = u32_at(32).max(1);
        let audio_tracks = u32_at(40);
        let fps = (fps_num as f32 / fps_den as f32).clamp(1.0, 240.0);
        if width == 0 || height == 0 || width > 8192 || height > 8192 || frames == 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            frames,
            fps,
            audio_tracks,
        })
    }

    pub fn duration_secs(&self) -> f32 {
        self.frames as f32 / self.fps.max(1.0)
    }
}

/// Peeks the 44-byte Bink 2 header directly from an uncompressed `.cache` entry (fast, <1ms).
fn peek_bink_header(cache_file: &Path, offset: i64, comp_len: i32, len: i32) -> Option<BinkInfo> {
    use std::io::{Read, Seek, SeekFrom};
    if comp_len != len || len < 44 || offset < 0 {
        return None;
    }
    let mut f = std::fs::File::open(cache_file).ok()?;
    f.seek(SeekFrom::Start(offset as u64)).ok()?;
    let mut hdr = [0u8; 44];
    f.read_exact(&mut hdr).ok()?;
    BinkInfo::parse_header(&hdr)
}

/// Lists all active `.bk2` videos in `Cache.Windows/H.VideoTexture` (+ `F`/`B` sizes).
pub fn scan_videos(cache_dir: &Path) -> Result<Vec<VideoEntry>> {
    let mut collection = PackageCollection::<CachePairReader>::new(cache_dir, true)?;
    let Some(mut pkg) = collection.take("VideoTexture") else {
        return Ok(Vec::new());
    };
    if let Some(h) = pkg.borrow_mut(PackageType::H) {
        h.read_toc()?;
    }
    if let Some(f) = pkg.borrow_mut(PackageType::F) {
        let _ = f.read_toc();
    }
    if let Some(b) = pkg.borrow_mut(PackageType::B) {
        let _ = b.read_toc();
    }

    let mut out = Vec::new();
    let f_cache = pkg.borrow(PackageType::F);
    let b_cache = pkg.borrow(PackageType::B);

    if let Some(h) = pkg.borrow(PackageType::H) {
        for node in h.files() {
            if node.is_deleted() {
                continue;
            }
            let raw = node.raw_name();
            if !raw.to_ascii_lowercase().ends_with(".bk2") {
                continue;
            }
            let path_str = node.path().to_string_lossy().to_string();
            let (source_cache, size_bytes, cache_file, off, comp_len, raw_len) =
                if let Some(fn_node) = f_cache.and_then(|c| c.get_file_node(&path_str)) {
                    (
                        PackageType::F,
                        fn_node.len().max(0) as u64,
                        cache_dir.join("F.VideoTexture.cache"),
                        fn_node.cache_offset(),
                        fn_node.comp_len(),
                        fn_node.len(),
                    )
                } else if let Some(bn_node) = b_cache.and_then(|c| c.get_file_node(&path_str)) {
                    (
                        PackageType::B,
                        bn_node.len().max(0) as u64,
                        cache_dir.join("B.VideoTexture.cache"),
                        bn_node.cache_offset(),
                        bn_node.comp_len(),
                        bn_node.len(),
                    )
                } else {
                    continue;
                };
            let info = peek_bink_header(&cache_file, off, comp_len, raw_len);
            let display_name = raw
                .rsplit_once('.')
                .map(|(s, _)| s)
                .unwrap_or(&raw)
                .to_string();
            out.push(VideoEntry {
                path: path_str,
                display_name,
                size_bytes,
                source_cache,
                duration_secs: info.map(|i| i.duration_secs()),
                audio_tracks: info.map(|i| i.audio_tracks),
            });
        }
    }

    out.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
    Ok(out)
}

/// Extracts a `.bk2` file's raw untouched bytes from `F.VideoTexture` / `B.VideoTexture`.
pub fn extract_video_bytes(cache_dir: &Path, entry: &VideoEntry) -> Result<Vec<u8>> {
    let mut collection = PackageCollection::<CachePairReader>::new(cache_dir, true)?;
    let mut pkg = collection
        .take("VideoTexture")
        .ok_or_else(|| anyhow!("VideoTexture package not found in {}", cache_dir.display()))?;
    let pair = pkg
        .borrow_mut(entry.source_cache)
        .ok_or_else(|| anyhow!("Video payload cache {:?} not found", entry.source_cache))?;
    pair.read_toc()?;
    let node = pair
        .get_file_node(&entry.path)
        .ok_or_else(|| anyhow!("Video not found: {}", entry.path))?;
    pair.decompress_data(node)
        .with_context(|| format!("decompressing {}", entry.path))
}

/// Finds `..\Tools\Bink2\bink2w64.dll` next to `Cache.Windows`.
pub fn find_bink_dll(cache_dir: &Path) -> Option<PathBuf> {
    let path = cache_dir
        .parent()?
        .join("Tools")
        .join("Bink2")
        .join("bink2w64.dll");
    path.is_file().then_some(path)
}

type BinkOpenFn = unsafe extern "system" fn(*const c_char, u32) -> *mut c_void;
type BinkDoFrameFn = unsafe extern "system" fn(*mut c_void) -> i32;
type BinkCopyToBufferFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, i32, u32, u32, u32, u32) -> i32;
type BinkNextFrameFn = unsafe extern "system" fn(*mut c_void);
type BinkGotoFn = unsafe extern "system" fn(*mut c_void, u32, i32);
type BinkCloseFn = unsafe extern "system" fn(*mut c_void);
type BinkGetErrorFn = unsafe extern "system" fn() -> *const c_char;
type BinkSetSoundSystemFn = unsafe extern "system" fn(*const c_void, usize) -> i32;
type BinkSetVolumeFn = unsafe extern "system" fn(*mut c_void, u32, i32);
type BinkPauseFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;

const SURFACE_RGBA: u32 = 6;
const COPY_ALL: u32 = 0x8000_0000;

/// Latest decoded RGBA frame shared with the `egui` render thread.
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub index: u32,
    pub rgba: Vec<u8>,
}

/// Handle to a background Bink 2 playback thread.
pub struct VideoPlayer {
    pub info: BinkInfo,
    pub title: String,
    #[allow(dead_code)]
    pub bk2_path: PathBuf,
    pub latest_frame: Arc<Mutex<Option<DecodedFrame>>>,
    pub playing: Arc<AtomicBool>,
    pub looping: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
    pub seek_frame: Arc<AtomicU32>,
    pub current_frame: Arc<AtomicU32>,
    /// Playback volume `0..=100` (mapped to Bink's `0..=32768`).
    pub volume_pct: Arc<AtomicU32>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl VideoPlayer {
    /// Starts playing `bk2_path` using the user's `bink2w64.dll` in a background thread.
    pub fn start(title: String, bk2_path: PathBuf, dll_path: PathBuf, info: BinkInfo) -> Result<Self> {
        let latest_frame = Arc::new(Mutex::new(None));
        let playing = Arc::new(AtomicBool::new(false));
        let looping = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let seek_frame = Arc::new(AtomicU32::new(u32::MAX));
        let current_frame = Arc::new(AtomicU32::new(0));
        let volume_pct = Arc::new(AtomicU32::new(80));
        let error = Arc::new(Mutex::new(None));

        let lf = Arc::clone(&latest_frame);
        let pl = Arc::clone(&playing);
        let lp = Arc::clone(&looping);
        let sf = Arc::clone(&stop_flag);
        let sk = Arc::clone(&seek_frame);
        let cf = Arc::clone(&current_frame);
        let vp = Arc::clone(&volume_pct);
        let er = Arc::clone(&error);
        let path_bg = bk2_path.clone();

        thread::spawn(move || {
            if let Err(err) = run_bink_loop(dll_path, path_bg, info, lf, pl, lp, sf, sk, cf, vp) {
                *er.lock() = Some(format!("{err:#}"));
            }
        });

        Ok(Self {
            info,
            title,
            bk2_path,
            latest_frame,
            playing,
            looping,
            stop_flag,
            seek_frame,
            current_frame,
            volume_pct,
            error,
        })
    }

    pub fn request_seek_frame(&self, frame: u32) {
        let clamped = frame.clamp(1, self.info.frames.max(1));
        self.seek_frame.store(clamped, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_bink_loop(
    dll_path: PathBuf,
    bk2_path: PathBuf,
    info: BinkInfo,
    latest_frame: Arc<Mutex<Option<DecodedFrame>>>,
    playing: Arc<AtomicBool>,
    looping: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    seek_frame: Arc<AtomicU32>,
    current_frame: Arc<AtomicU32>,
    volume_pct: Arc<AtomicU32>,
) -> Result<()> {
    let lib = unsafe { libloading::Library::new(&dll_path) }
        .with_context(|| format!("loading {}", dll_path.display()))?;

    let get = |name: &[u8]| -> Result<*const c_void> {
        let sym = unsafe { lib.get::<*const c_void>(name) }
            .map_err(|_| anyhow!("{} missing export {:?}", dll_path.display(), String::from_utf8_lossy(name)))?;
        Ok(*sym)
    };

    let bink_open: BinkOpenFn = unsafe { std::mem::transmute(get(b"BinkOpen\0")?) };
    let bink_do_frame: BinkDoFrameFn = unsafe { std::mem::transmute(get(b"BinkDoFrame\0")?) };
    let bink_copy: BinkCopyToBufferFn = unsafe { std::mem::transmute(get(b"BinkCopyToBuffer\0")?) };
    let bink_next: BinkNextFrameFn = unsafe { std::mem::transmute(get(b"BinkNextFrame\0")?) };
    let bink_goto: Option<BinkGotoFn> = unsafe { lib.get::<*const c_void>(b"BinkGoto\0").ok().map(|s| std::mem::transmute(*s)) };
    let bink_close: BinkCloseFn = unsafe { std::mem::transmute(get(b"BinkClose\0")?) };
    let bink_err: BinkGetErrorFn = unsafe { std::mem::transmute(get(b"BinkGetError\0")?) };
    let bink_set_sound_sys: Option<BinkSetSoundSystemFn> = unsafe {
        lib.get::<*const c_void>(b"BinkSetSoundSystem\0")
            .ok()
            .map(|s| std::mem::transmute(*s))
    };
    let bink_open_wave_out: Option<*const c_void> = unsafe {
        lib.get::<*const c_void>(b"BinkOpenWaveOut\0")
            .ok()
            .map(|s| *s)
    };
    let bink_set_volume: Option<BinkSetVolumeFn> = unsafe {
        lib.get::<*const c_void>(b"BinkSetVolume\0")
            .ok()
            .map(|s| std::mem::transmute(*s))
    };
    let bink_pause: Option<BinkPauseFn> = unsafe {
        lib.get::<*const c_void>(b"BinkPause\0")
            .ok()
            .map(|s| std::mem::transmute(*s))
    };

    // Enable native Bink 2 audio output via WaveOut (no COM/HWND required).
    if let (Some(set_sys), Some(wave_out)) = (bink_set_sound_sys, bink_open_wave_out) {
        unsafe { set_sys(wave_out, 0) };
    }

    let c_path = CString::new(bk2_path.to_string_lossy().into_owned())?;
    let handle = unsafe { bink_open(c_path.as_ptr(), 0) };
    if handle.is_null() {
        let why = unsafe { bink_err() };
        let msg = if why.is_null() {
            "unknown error".to_string()
        } else {
            unsafe { CStr::from_ptr(why) }.to_string_lossy().into_owned()
        };
        return Err(anyhow!("BinkOpen failed: {msg}"));
    }

    struct HandleGuard {
        h: *mut c_void,
        close: BinkCloseFn,
    }
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe { (self.close)(self.h) };
        }
    }
    let _guard = HandleGuard {
        h: handle,
        close: bink_close,
    };

    let opened = unsafe { std::slice::from_raw_parts(handle as *const u32, 3) };
    if opened[0] != info.width || opened[1] != info.height || opened[2] != info.frames {
        return Err(anyhow!(
            "bink2w64.dll mismatch: DLL {}x{} ({}f) vs header {}x{} ({}f)",
            opened[0], opened[1], opened[2], info.width, info.height, info.frames
        ));
    }

    let pitch = info.width as usize * 4;
    let buf_len = pitch * info.height as usize;
    let frame_dur = Duration::from_secs_f64(1.0 / info.fps.max(1.0) as f64);
    let mut idx = 0u32;
    let mut last_vol = u32::MAX;
    let mut was_paused = false;
    let mut decoded_first = false;
    let mut next_frame_at = Instant::now();
    // Recycled buffer pool so we never allocate/clone 8 MB 1080p frames every tick.
    let mut spare_buf = vec![0u8; buf_len];

    while !stop_flag.load(Ordering::Relaxed) {
        let cur_vol = volume_pct.load(Ordering::Relaxed).min(100);
        if cur_vol != last_vol {
            last_vol = cur_vol;
            if let Some(set_vol) = bink_set_volume {
                let bink_vol = ((cur_vol as i32) * 32768) / 100;
                unsafe { set_vol(handle, 0, bink_vol) };
            }
        }

        let req_seek = seek_frame.swap(u32::MAX, Ordering::Relaxed);
        if req_seek != u32::MAX {
            if let Some(goto_fn) = bink_goto {
                unsafe { goto_fn(handle, req_seek, 0) };
                idx = req_seek.saturating_sub(1);
                decoded_first = false;
                next_frame_at = Instant::now();
            }
        }

        if decoded_first && !playing.load(Ordering::Relaxed) {
            if !was_paused {
                was_paused = true;
                if let Some(pause_fn) = bink_pause {
                    unsafe { pause_fn(handle, 1) };
                }
            }
            thread::sleep(Duration::from_millis(16));
            next_frame_at = Instant::now();
            continue;
        } else if was_paused {
            was_paused = false;
            next_frame_at = Instant::now();
            if let Some(pause_fn) = bink_pause {
                unsafe { pause_fn(handle, 0) };
            }
        }

        // Wait until the scheduled display time (accurate clock, no cumulative drift).
        let now = Instant::now();
        if now < next_frame_at {
            let wait = next_frame_at - now;
            if wait > Duration::from_millis(2) {
                thread::sleep(wait - Duration::from_millis(1));
            }
        }
        next_frame_at += frame_dur;
        if next_frame_at + frame_dur * 3 < Instant::now() {
            // Reset clock if we fell far behind (e.g. window minimized).
            next_frame_at = Instant::now();
        }

        let rc = unsafe {
            bink_do_frame(handle);
            let r = bink_copy(
                handle,
                spare_buf.as_mut_ptr().cast(),
                pitch as i32,
                info.height,
                0,
                0,
                SURFACE_RGBA | COPY_ALL,
            );
            bink_next(handle);
            r
        };
        if rc == 0 {
            current_frame.store(idx, Ordering::Relaxed);
            let mut slot = latest_frame.lock();
            let old = slot.replace(DecodedFrame {
                width: info.width,
                height: info.height,
                index: idx,
                rgba: std::mem::take(&mut spare_buf),
            });
            drop(slot);
            if let Some(mut recycled) = old {
                recycled.rgba.resize(buf_len, 0);
                spare_buf = recycled.rgba;
            } else {
                spare_buf = vec![0u8; buf_len];
            }
            decoded_first = true;
        }

        idx += 1;
        if idx >= info.frames {
            if looping.load(Ordering::Relaxed) {
                idx = 0;
                if let Some(goto_fn) = bink_goto {
                    unsafe { goto_fn(handle, 1, 0) };
                }
            } else {
                playing.store(false, Ordering::Relaxed);
                idx = 0;
            }
        }
    }

    Ok(())
}
