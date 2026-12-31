//! Windows native SMTC (GlobalSystemMediaTransportControls) album cover color extractor.
//! Uses WinRT `Windows.Media.Control` + `Windows.Graphics.Imaging` (zero PowerShell, zero extra image crates).

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use crate::config::AppConfig;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSessionInfo {
    pub app_id: String,
    pub display_name: String,
    pub status: String, // "playing" | "paused" | "stopped" | "other"
    pub title: String,
    pub artist: String,
    pub has_thumbnail: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaColorTelemetry {
    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub has_color: bool,
    pub playing: bool,
    pub app_id: String,
    pub title: String,
    pub artist: String,
    pub status: String,
}

#[derive(Debug, Clone, Default)]
pub struct SharedMediaColor {
    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub has_color: bool,
    pub playing: bool,
    pub app_id: String,
    pub title: String,
    pub artist: String,
}

pub fn format_app_display_name(app_id: &str) -> String {
    let trimmed = app_id.trim();
    if trimmed.is_empty() {
        return "未知应用".to_string();
    }
    // UWP AUMID like "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify" -> "Spotify"
    if let Some((_, tail)) = trimmed.split_once('!') {
        let t = tail.trim();
        if !t.is_empty() && !t.eq_ignore_ascii_case("App") {
            return t.to_string();
        }
    }
    // Desktop exe path or filename
    let file_part = trimmed
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(trimmed);
    let stem = file_part
        .strip_suffix(".exe")
        .or_else(|| file_part.strip_suffix(".EXE"))
        .unwrap_or(file_part);
    match stem.to_ascii_lowercase().as_str() {
        "cloudmusic" => "网易云音乐".to_string(),
        "qqmusic" => "QQ 音乐".to_string(),
        "kugou" => "酷狗音乐".to_string(),
        "kuwomusic" => "酷我音乐".to_string(),
        "sodamusic" => "汽水音乐".to_string(),
        "spotify" => "Spotify".to_string(),
        "msedge" => "Microsoft Edge".to_string(),
        "chrome" => "Google Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        _ => stem.to_string(),
    }
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let d = max_c - min_c;
    let h = if d < 1e-5 {
        0.0
    } else if (max_c - r).abs() < 1e-5 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max_c - g).abs() < 1e-5 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max_c < 1e-5 { 0.0 } else { d / max_c };
    (h, s, max_c)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn enhance_for_led(rgb: [f32; 3], sat_boost: f32) -> [u8; 3] {
    let (h, s, v) = rgb_to_hsv(rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0);
    let new_s = if s < 0.08 {
        s
    } else {
        (s * sat_boost.clamp(0.8, 2.2)).clamp(0.45, 1.0)
    };
    // Keep LED brightness lively so dark album art still produces visible rich ambient color.
    let new_v = v.clamp(0.55, 1.0);
    hsv_to_rgb(h, new_s, new_v)
}

/// Hue-bucketed vibrant color quantizer: extracts (primary_rgb, accent_rgb) from RGBA8 pixels.
/// Avoids washed-out muddy averages and handles both colorful and monochrome album art cleanly.
pub fn extract_cover_theme_colors(rgba: &[u8], sat_boost: f32) -> Option<([u8; 3], [u8; 3])> {
    if rgba.len() < 4 {
        return None;
    }

    const BUCKETS: usize = 18; // 20 degrees per hue bucket
    let mut bucket_r = [0.0f32; BUCKETS];
    let mut bucket_g = [0.0f32; BUCKETS];
    let mut bucket_b = [0.0f32; BUCKETS];
    let mut bucket_w = [0.0f32; BUCKETS];

    let mut fallback_r = 0.0f32;
    let mut fallback_g = 0.0f32;
    let mut fallback_b = 0.0f32;
    let mut fallback_w = 0.0f32;

    for px in rgba.chunks_exact(4) {
        if px[3] < 64 {
            continue;
        }
        let r = px[0] as f32;
        let g = px[1] as f32;
        let b = px[2] as f32;
        let (h, s, v) = rgb_to_hsv(r / 255.0, g / 255.0, b / 255.0);

        if v > 0.08 {
            let fw = 0.2 + v * 0.8;
            fallback_r += r * fw;
            fallback_g += g * fw;
            fallback_b += b * fw;
            fallback_w += fw;
        }

        // Ignore near-black / near-white / near-gray for vibrant hue buckets
        if v < 0.12 || (v > 0.96 && s < 0.12) || s < 0.14 {
            continue;
        }

        let idx = ((h / 20.0).floor() as usize) % BUCKETS;
        let value_pref = (1.0 - (v - 0.62).abs() * 0.9).max(0.25);
        let w = (s.powf(1.4) * 3.2 + 0.15) * value_pref;

        bucket_r[idx] += r * w;
        bucket_g[idx] += g * w;
        bucket_b[idx] += b * w;
        bucket_w[idx] += w;
    }

    let (best_idx, best_w) = bucket_w
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, &w)| (i, w))
        .unwrap_or((0, 0.0));

    if best_w > 1.5 {
        let primary_raw = [
            bucket_r[best_idx] / best_w,
            bucket_g[best_idx] / best_w,
            bucket_b[best_idx] / best_w,
        ];
        let primary = enhance_for_led(primary_raw, sat_boost);

        // Pick a contrasting secondary accent at least 40 deg away on the color wheel.
        let mut accent_idx: Option<usize> = None;
        let mut accent_w = 0.0f32;
        for (i, &w) in bucket_w.iter().enumerate() {
            let diff = (i as isize - best_idx as isize).abs() as usize;
            let circular_dist = diff.min(BUCKETS - diff);
            if circular_dist >= 2 && w > accent_w {
                accent_w = w;
                accent_idx = Some(i);
            }
        }

        let accent = if let Some(ai) = accent_idx.filter(|_| accent_w >= best_w * 0.15) {
            enhance_for_led(
                [
                    bucket_r[ai] / accent_w,
                    bucket_g[ai] / accent_w,
                    bucket_b[ai] / accent_w,
                ],
                sat_boost,
            )
        } else {
            // Monochromatic colorful cover -> harmonious analogous highlight
            let (h, s, v) = rgb_to_hsv(
                primary[0] as f32 / 255.0,
                primary[1] as f32 / 255.0,
                primary[2] as f32 / 255.0,
            );
            hsv_to_rgb((h + 28.0) % 360.0, (s * 0.85).max(0.35), (v * 1.15).min(1.0))
        };

        return Some((primary, accent));
    }

    // Monochrome / black-and-white album art fallback
    if fallback_w > 0.1 {
        let avg = [
            (fallback_r / fallback_w).clamp(110.0, 255.0) as u8,
            (fallback_g / fallback_w).clamp(110.0, 255.0) as u8,
            (fallback_b / fallback_w).clamp(110.0, 255.0) as u8,
        ];
        let accent = [
            avg[0].saturating_add(25),
            avg[1].saturating_add(25),
            avg[2].saturating_add(30),
        ];
        return Some((avg, accent));
    }

    None
}

/// Lists all currently active media sessions on a clean worker thread.
pub fn list_active_sessions() -> Vec<MediaSessionInfo> {
    #[cfg(target_os = "windows")]
    {
        thread::spawn(list_active_sessions_winrt)
            .join()
            .unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        list_active_sessions_macos()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn playback_status_str(
    st: windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus,
) -> &'static str {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
    match st {
        S::Playing => "playing",
        S::Paused => "paused",
        S::Stopped | S::Closed => "stopped",
        _ => "other",
    }
}

#[cfg(target_os = "windows")]
fn list_active_sessions_winrt() -> Vec<MediaSessionInfo> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let mut out = Vec::new();

    if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
        if let Ok(mgr) = op.get() {
            if let Ok(sessions) = mgr.GetSessions() {
                let count = sessions.Size().unwrap_or(0);
                for i in 0..count {
                    let Ok(sess) = sessions.GetAt(i) else {
                        continue;
                    };
                    let app_id = sess
                        .SourceAppUserModelId()
                        .map(|h| h.to_string())
                        .unwrap_or_default();
                    if app_id.is_empty() {
                        continue;
                    }
                    let status = sess
                        .GetPlaybackInfo()
                        .and_then(|p| p.PlaybackStatus())
                        .map(playback_status_str)
                        .unwrap_or("other")
                        .to_string();

                    let (title, artist, has_thumbnail) = sess
                        .TryGetMediaPropertiesAsync()
                        .and_then(|op| op.get())
                        .map(|props| {
                            let t = props.Title().map(|h| h.to_string()).unwrap_or_default();
                            let a = props.Artist().map(|h| h.to_string()).unwrap_or_default();
                            let has_t = props.Thumbnail().is_ok();
                            (t, a, has_t)
                        })
                        .unwrap_or_default();

                    out.push(MediaSessionInfo {
                        display_name: format_app_display_name(&app_id),
                        app_id,
                        status,
                        title,
                        artist,
                        has_thumbnail,
                    });
                }
            }
        }
    }

    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn decode_thumbnail_colors(
    thumb_ref: &windows::Storage::Streams::IRandomAccessStreamReference,
    sat_boost: f32,
) -> Option<([u8; 3], [u8; 3])> {
    use windows::core::Interface;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };
    use windows::Storage::Streams::IRandomAccessStream;

    let stream_ct = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let stream: IRandomAccessStream = stream_ct.cast().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.get().ok()?;

    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(32).ok()?;
    transform.SetScaledHeight(32).ok()?;

    let provider = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )
        .ok()?
        .get()
        .ok()?;

    let pixels = provider.DetachPixelData().ok()?;
    extract_cover_theme_colors(&pixels, sat_boost)
}

pub fn run_watcher_loop(
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<AppConfig>>,
    shared: Arc<Mutex<SharedMediaColor>>,
    app: AppHandle,
) {
    #[cfg(target_os = "windows")]
    {
        run_windows_smtc_loop(stop, config, shared, app);
    }
    #[cfg(target_os = "macos")]
    {
        run_macos_now_playing_loop(stop, config, shared, app);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (stop, config, shared, app);
    }
}

#[cfg(target_os = "windows")]
fn run_windows_smtc_loop(
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<AppConfig>>,
    shared: Arc<Mutex<SharedMediaColor>>,
    app: AppHandle,
) {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PStatus,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };

    let mut cached_key = String::new();
    let mut cached_colors: Option<([u8; 3], [u8; 3])> = None;

    while !stop.load(Ordering::Relaxed) {
        let media_cfg = { config.lock().unwrap().media_color.clone() };
        let target_filter = media_cfg.target_app.trim().to_ascii_lowercase();
        let sat_quant = (media_cfg.saturation_boost * 20.0).round() as i32;

        let mut selected: Option<(
            GlobalSystemMediaTransportControlsSession,
            String,
            bool,
        )> = None;

        if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
            if let Ok(mgr) = op.get() {
                if let Ok(sessions) = mgr.GetSessions() {
                    let count = sessions.Size().unwrap_or(0);
                    let mut best_score: i32 = -1;

                    for i in 0..count {
                        let Ok(sess) = sessions.GetAt(i) else {
                            continue;
                        };
                        let app_id = sess
                            .SourceAppUserModelId()
                            .map(|h| h.to_string())
                            .unwrap_or_default();
                        if app_id.is_empty() {
                            continue;
                        }
                        let is_playing = sess
                            .GetPlaybackInfo()
                            .and_then(|p| p.PlaybackStatus())
                            .map(|s| s == PStatus::Playing)
                            .unwrap_or(false);

                        let app_low = app_id.to_ascii_lowercase();
                        let display_low = format_app_display_name(&app_id).to_ascii_lowercase();

                        let score = if target_filter.is_empty() {
                            if is_playing { 100 } else { 20 }
                        } else if app_low == target_filter || display_low == target_filter {
                            if is_playing { 200 } else { 60 }
                        } else if app_low.contains(&target_filter)
                            || display_low.contains(&target_filter)
                        {
                            if is_playing { 150 } else { 40 }
                        } else {
                            -1
                        };

                        if score > best_score {
                            best_score = score;
                            selected = Some((sess, app_id, is_playing));
                        }
                    }
                }
            }
        }

        let telemetry = if let Some((sess, app_id, is_playing)) = selected {
            let props_opt = sess.TryGetMediaPropertiesAsync().and_then(|op| op.get()).ok();
            let (title, artist, thumb_opt) = match props_opt {
                Some(p) => (
                    p.Title().map(|h| h.to_string()).unwrap_or_default(),
                    p.Artist().map(|h| h.to_string()).unwrap_or_default(),
                    p.Thumbnail().ok(),
                ),
                None => (String::new(), String::new(), None),
            };

            let track_key = format!("{app_id}|{title}|{artist}|{sat_quant}");
            if track_key != cached_key || cached_colors.is_none() {
                if let Some(thumb) = thumb_opt.as_ref() {
                    if let Some(cols) = decode_thumbnail_colors(thumb, media_cfg.saturation_boost) {
                        cached_colors = Some(cols);
                        cached_key = track_key;
                    } else if track_key != cached_key {
                        cached_colors = None;
                        cached_key = track_key;
                    }
                } else {
                    cached_colors = None;
                    cached_key = track_key;
                }
            }

            let (has_color, primary_rgb, accent_rgb) = match cached_colors {
                Some((p, a)) => (true, p, a),
                None => (false, [0, 0, 0], [0, 0, 0]),
            };

            {
                let mut g = shared.lock().unwrap();
                g.primary_rgb = primary_rgb;
                g.accent_rgb = accent_rgb;
                g.has_color = has_color;
                g.playing = is_playing;
                g.app_id = app_id.clone();
                g.title = title.clone();
                g.artist = artist.clone();
            }

            let app_short = format_app_display_name(&app_id);
            let status = if !has_color {
                if title.is_empty() {
                    format!("{app_short} 暂无歌曲封面信息")
                } else {
                    format!("{app_short} 当前歌曲无封面图，已自动回退")
                }
            } else if is_playing {
                format!("正在同步 {app_short} 歌曲封面主题色")
            } else {
                format!("{app_short} 已暂停")
            };

            MediaColorTelemetry {
                primary_rgb,
                accent_rgb,
                has_color,
                playing: is_playing,
                app_id,
                title,
                artist,
                status,
            }
        } else {
            cached_key.clear();
            cached_colors = None;
            {
                let mut g = shared.lock().unwrap();
                *g = SharedMediaColor::default();
            }
            let status = if target_filter.is_empty() {
                "未检测到正在播放的音乐软件".to_string()
            } else {
                format!("未检测到「{}」播放会话", media_cfg.target_app.trim())
            };
            MediaColorTelemetry {
                primary_rgb: [0, 0, 0],
                accent_rgb: [0, 0, 0],
                has_color: false,
                playing: false,
                app_id: String::new(),
                title: String::new(),
                artist: String::new(),
                status,
            }
        };

        let _ = app.emit("media-color-telemetry", telemetry);

        for _ in 0..8 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    // Clear shared state cleanly on stop.
    if let Ok(mut g) = shared.lock() {
        *g = SharedMediaColor::default();
    }

    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
}

// ======================= macOS MediaRemote (Now Playing) =======================

#[cfg(target_os = "macos")]
mod mac_media {
    use super::*;
    use block2::RcBlock;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::sync::mpsc;
    use std::sync::OnceLock;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFStringGetLength(the_string: *const c_void) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFStringGetCString(
            the_string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFDataGetLength(the_data: *const c_void) -> isize;
        fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
        fn CFNumberGetValue(number: *const c_void, the_type: c_int, value_ptr: *mut c_void) -> u8;
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFDataGetTypeID() -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "System")]
    extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dispatch_queue_create(label: *const c_char, attr: *mut c_void) -> *mut c_void;
    }

    const RTLD_NOW: c_int = 2;
    const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const CF_NUMBER_FLOAT64: c_int = 6;

    /// Every MediaRemote callback has the ABI shape `(dispatch_queue_t, block) -> void`.
    type MediaRemoteCall = unsafe extern "C" fn(*mut c_void, *mut c_void);

    struct MediaRemote {
        get_info: MediaRemoteCall,
        is_playing: MediaRemoteCall,
        get_pid: MediaRemoteCall,
        queue: *mut c_void,
    }

    // SAFETY: the dispatch queue and dlsym'd function pointers are process-global and thread-safe.
    unsafe impl Send for MediaRemote {}
    unsafe impl Sync for MediaRemote {}

    fn api() -> Option<&'static MediaRemote> {
        static API: OnceLock<Option<MediaRemote>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let framework = CStr::from_bytes_with_nul_unchecked(
                b"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote\0",
            );
            let handle = dlopen(framework.as_ptr(), RTLD_NOW);
            if handle.is_null() {
                return None;
            }
            let sym = |name: &CStr| -> Option<MediaRemoteCall> {
                let p = dlsym(handle, name.as_ptr());
                if p.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, MediaRemoteCall>(p))
                }
            };
            let get_info = sym(c"MRMediaRemoteGetNowPlayingInfo")?;
            let is_playing = sym(c"MRMediaRemoteGetNowPlayingApplicationIsPlaying")?;
            let get_pid = sym(c"MRMediaRemoteGetNowPlayingApplicationPID")?;
            let queue = dispatch_queue_create(c"com.edifierstudio.nowplaying".as_ptr(), std::ptr::null_mut());
            if queue.is_null() {
                return None;
            }
            Some(MediaRemote {
                get_info,
                is_playing,
                get_pid,
                queue,
            })
        })
        .as_ref()
    }

    pub fn is_available() -> bool {
        api().is_some()
    }

    struct Info {
        title: String,
        artist: String,
        artwork: Option<Vec<u8>>,
        playback_rate: f64,
    }

    pub struct PlayingInfo {
        pub title: String,
        pub artist: String,
        pub artwork: Option<Vec<u8>>,
        pub playing: bool,
        pub pid: Option<i32>,
    }

    /// Queries the current system-wide Now Playing info (Apple Music, Spotify, browsers, etc.).
    pub fn now_playing() -> Option<PlayingInfo> {
        let api = api()?;
        let info = query_info(api)?;
        let playing = query_is_playing(api).unwrap_or(info.playback_rate > 0.01);
        let pid = query_pid(api);
        Some(PlayingInfo {
            title: info.title,
            artist: info.artist,
            artwork: info.artwork,
            playing,
            pid,
        })
    }

    fn query_info(api: &MediaRemote) -> Option<Info> {
        let (tx, rx) = mpsc::channel::<Option<Info>>();
        let block = RcBlock::new(move |dict: *const c_void| {
            let _ = tx.send(unsafe { extract_info(dict) });
        });
        unsafe {
            (api.get_info)(api.queue, RcBlock::as_ptr(&block) as *mut c_void);
        }
        match rx.recv_timeout(Duration::from_millis(600)) {
            Ok(v) => v,
            Err(_) => {
                // The framework may still invoke the block later; leak instead of risking a dangling callback.
                std::mem::forget(block);
                None
            }
        }
    }

    fn query_is_playing(api: &MediaRemote) -> Option<bool> {
        let (tx, rx) = mpsc::channel::<bool>();
        let block = RcBlock::new(move |playing: u8| {
            let _ = tx.send(playing != 0);
        });
        unsafe {
            (api.is_playing)(api.queue, RcBlock::as_ptr(&block) as *mut c_void);
        }
        match rx.recv_timeout(Duration::from_millis(400)) {
            Ok(v) => Some(v),
            Err(_) => {
                std::mem::forget(block);
                None
            }
        }
    }

    fn query_pid(api: &MediaRemote) -> Option<i32> {
        let (tx, rx) = mpsc::channel::<i32>();
        let block = RcBlock::new(move |pid: i32| {
            let _ = tx.send(pid);
        });
        unsafe {
            (api.get_pid)(api.queue, RcBlock::as_ptr(&block) as *mut c_void);
        }
        match rx.recv_timeout(Duration::from_millis(400)) {
            Ok(v) if v > 0 => Some(v),
            Ok(_) => None,
            Err(_) => {
                std::mem::forget(block);
                None
            }
        }
    }

    unsafe fn cf_string_to_rust(ptr: *const c_void) -> Option<String> {
        if ptr.is_null() || CFGetTypeID(ptr) != CFStringGetTypeID() {
            return None;
        }
        let len = CFStringGetLength(ptr);
        let max = CFStringGetMaximumSizeForEncoding(len, CF_STRING_ENCODING_UTF8) + 1;
        if max <= 0 || max > (1 << 20) {
            return None;
        }
        let mut buf = vec![0 as c_char; max as usize];
        if CFStringGetCString(ptr, buf.as_mut_ptr(), max, CF_STRING_ENCODING_UTF8) == 0 {
            return None;
        }
        Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    }

    unsafe fn dict_string(dict: *const c_void, key: &str) -> String {
        let Ok(key_c) = CString::new(key) else {
            return String::new();
        };
        let cf_key = CFStringCreateWithCString(std::ptr::null(), key_c.as_ptr(), CF_STRING_ENCODING_UTF8);
        if cf_key.is_null() {
            return String::new();
        }
        let val = CFDictionaryGetValue(dict, cf_key);
        let out = cf_string_to_rust(val).unwrap_or_default();
        CFRelease(cf_key);
        out
    }

    unsafe fn dict_data(dict: *const c_void, key: &str) -> Option<Vec<u8>> {
        let key_c = CString::new(key).ok()?;
        let cf_key = CFStringCreateWithCString(std::ptr::null(), key_c.as_ptr(), CF_STRING_ENCODING_UTF8);
        if cf_key.is_null() {
            return None;
        }
        let val = CFDictionaryGetValue(dict, cf_key);
        CFRelease(cf_key);
        if val.is_null() || CFGetTypeID(val) != CFDataGetTypeID() {
            return None;
        }
        let len = CFDataGetLength(val);
        if len <= 0 || len > (32 * 1024 * 1024) {
            return None;
        }
        let ptr = CFDataGetBytePtr(val);
        if ptr.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(ptr, len as usize).to_vec())
    }

    unsafe fn dict_f64(dict: *const c_void, key: &str) -> Option<f64> {
        let key_c = CString::new(key).ok()?;
        let cf_key = CFStringCreateWithCString(std::ptr::null(), key_c.as_ptr(), CF_STRING_ENCODING_UTF8);
        if cf_key.is_null() {
            return None;
        }
        let val = CFDictionaryGetValue(dict, cf_key);
        CFRelease(cf_key);
        if val.is_null() || CFGetTypeID(val) != CFNumberGetTypeID() {
            return None;
        }
        let mut out: f64 = 0.0;
        if CFNumberGetValue(val, CF_NUMBER_FLOAT64, (&mut out as *mut f64).cast()) != 0 {
            Some(out)
        } else {
            None
        }
    }

    unsafe fn extract_info(dict: *const c_void) -> Option<Info> {
        if dict.is_null() {
            return None;
        }
        let title = dict_string(dict, "kMRMediaRemoteNowPlayingInfoTitle");
        let artist = dict_string(dict, "kMRMediaRemoteNowPlayingInfoArtist");
        let artwork = dict_data(dict, "kMRMediaRemoteNowPlayingInfoArtworkData");
        let playback_rate =
            dict_f64(dict, "kMRMediaRemoteNowPlayingInfoPlaybackRate").unwrap_or(0.0);
        if title.is_empty() && artist.is_empty() && artwork.is_none() && playback_rate == 0.0 {
            return None;
        }
        Some(Info {
            title,
            artist,
            artwork,
            playback_rate,
        })
    }

    /// Decodes embedded cover art (JPEG/PNG/WebP/GIF/BMP) to a 32x32 thumbnail and extracts its theme colors.
    pub fn decode_artwork_colors(data: &[u8], sat_boost: f32) -> Option<([u8; 3], [u8; 3])> {
        let img = image::load_from_memory(data).ok()?;
        let small = img
            .resize_exact(32, 32, image::imageops::FilterType::Triangle)
            .to_rgba8();
        extract_cover_theme_colors(small.as_raw(), sat_boost)
    }
}

#[cfg(target_os = "macos")]
fn resolve_mac_app_identity(pid: Option<i32>, bundle_id: &str) -> (String, String) {
    let bundle = bundle_id.trim();
    let (display_name, exec_name) = pid
        .and_then(crate::macos_native::app_info_for_pid)
        .unwrap_or_else(|| (String::new(), String::new()));
    let display = if !display_name.is_empty() {
        display_name
    } else if !bundle.is_empty() {
        bundle.to_string()
    } else {
        "正在播放".to_string()
    };
    let app_id = if !bundle.is_empty() {
        bundle.to_string()
    } else if !exec_name.is_empty() {
        exec_name
    } else {
        "NowPlaying".to_string()
    };
    (display, app_id)
}

#[cfg(target_os = "macos")]
fn list_active_sessions_macos() -> Vec<MediaSessionInfo> {
    // Preferred: bundled mediaremote-adapter (works on macOS 15.4+ where direct MediaRemote is blocked).
    if crate::services::macos_media::is_available() {
        match crate::services::macos_media::fetch(false) {
            Ok(Some(track)) => {
                let (display_name, app_id) =
                    resolve_mac_app_identity(track.pid, &track.bundle_id);
                return vec![MediaSessionInfo {
                    app_id,
                    display_name,
                    status: if track.playing { "playing" } else { "paused" }.to_string(),
                    title: track.title,
                    artist: track.artist,
                    has_thumbnail: true,
                }];
            }
            Ok(None) => return Vec::new(),
            Err(_) => {
                // Fall through to the legacy direct MediaRemote path below.
            }
        }
    }

    let Some(np) = mac_media::now_playing() else {
        return Vec::new();
    };
    let (display_name, app_id) = match np.pid.and_then(crate::macos_native::app_info_for_pid) {
        Some(pair) => pair,
        None => ("正在播放".to_string(), "NowPlaying".to_string()),
    };
    vec![MediaSessionInfo {
        app_id,
        display_name,
        status: if np.playing { "playing" } else { "paused" }.to_string(),
        title: np.title,
        artist: np.artist,
        has_thumbnail: np.artwork.is_some(),
    }]
}

#[cfg(target_os = "macos")]
fn run_macos_now_playing_loop(
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<AppConfig>>,
    shared: Arc<Mutex<SharedMediaColor>>,
    app: AppHandle,
) {
    if crate::services::macos_media::is_available() {
        run_macos_adapter_loop(stop, config, shared, app);
    } else {
        run_macos_media_remote_loop(stop, config, shared, app);
    }
}

/// macOS >= 15.4 path: poll the bundled mediaremote-adapter (metadata first, cover art on demand).
#[cfg(target_os = "macos")]
fn run_macos_adapter_loop(
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<AppConfig>>,
    shared: Arc<Mutex<SharedMediaColor>>,
    app: AppHandle,
) {
    use crate::services::macos_media;

    let mut cached_key = String::new();
    let mut cached_colors: Option<([u8; 3], [u8; 3])> = None;
    let mut last_art_attempt = Instant::now() - Duration::from_secs(10);

    while !stop.load(Ordering::Relaxed) {
        let media_cfg = { config.lock().unwrap().media_color.clone() };
        let target_filter = media_cfg.target_app.trim().to_ascii_lowercase();
        let sat_quant = (media_cfg.saturation_boost * 20.0).round() as i32;

        let mut adapter_err: Option<String> = None;
        let selected = match macos_media::fetch(false) {
            Ok(Some(track)) => {
                let (display_name, app_id) = resolve_mac_app_identity(track.pid, &track.bundle_id);
                let app_low = app_id.to_ascii_lowercase();
                let display_low = display_name.to_ascii_lowercase();
                let accepted = target_filter.is_empty()
                    || app_low == target_filter
                    || display_low == target_filter
                    || app_low.contains(&target_filter)
                    || display_low.contains(&target_filter);
                if accepted {
                    Some((track, display_name, app_id))
                } else {
                    None
                }
            }
            Ok(None) => None,
            Err(e) => {
                adapter_err = Some(e);
                None
            }
        };

        let telemetry = if let Some((track, display_name, app_id)) = selected {
            let playing = track.playing;
            let title = track.title;
            let artist = track.artist;

            let track_key = format!(
                "{app_id}|{}|{}|{}|{sat_quant}",
                track.content_id, title, artist
            );
            let key_changed = track_key != cached_key;
            // Retry artwork fetch for the same track if it was not ready right after a switch.
            let retry_art =
                cached_colors.is_none() && playing && last_art_attempt.elapsed() >= Duration::from_secs(3);
            if key_changed || retry_art {
                last_art_attempt = Instant::now();
                cached_key = track_key;
                cached_colors = match macos_media::fetch(true) {
                    Ok(Some(full)) => full.artwork.as_deref().and_then(|art| {
                        macos_media::decode_artwork_colors(art, media_cfg.saturation_boost)
                    }),
                    _ => None,
                };
            }

            let (has_color, primary_rgb, accent_rgb) = match cached_colors {
                Some((p, a)) => (true, p, a),
                None => (false, [0, 0, 0], [0, 0, 0]),
            };

            {
                let mut g = shared.lock().unwrap();
                g.primary_rgb = primary_rgb;
                g.accent_rgb = accent_rgb;
                g.has_color = has_color;
                g.playing = playing;
                g.app_id = app_id.clone();
                g.title = title.clone();
                g.artist = artist.clone();
            }

            let status = if !has_color {
                if title.is_empty() {
                    format!("{display_name} 暂无歌曲封面信息")
                } else {
                    format!("{display_name} 当前歌曲无封面图，已自动回退")
                }
            } else if playing {
                format!("正在同步 {display_name} 歌曲封面主题色")
            } else {
                format!("{display_name} 已暂停")
            };

            MediaColorTelemetry {
                primary_rgb,
                accent_rgb,
                has_color,
                playing,
                app_id,
                title,
                artist,
                status,
            }
        } else {
            cached_key.clear();
            cached_colors = None;
            {
                let mut g = shared.lock().unwrap();
                *g = SharedMediaColor::default();
            }
            let status = if let Some(err) = &adapter_err {
                format!("读取正在播放信息失败: {err}")
            } else if target_filter.is_empty() {
                "未检测到正在播放的媒体，请先在音乐 / Spotify 等应用中播放".to_string()
            } else {
                format!("未检测到「{}」播放会话", media_cfg.target_app.trim())
            };
            MediaColorTelemetry {
                primary_rgb: [0, 0, 0],
                accent_rgb: [0, 0, 0],
                has_color: false,
                playing: false,
                app_id: String::new(),
                title: String::new(),
                artist: String::new(),
                status,
            }
        };

        let _ = app.emit("media-color-telemetry", telemetry);

        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    // Clear shared state cleanly on stop.
    if let Ok(mut g) = shared.lock() {
        *g = SharedMediaColor::default();
    }
}

/// Legacy macOS < 15.4 path: direct MediaRemote.framework queries.
#[cfg(target_os = "macos")]
fn run_macos_media_remote_loop(
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<AppConfig>>,
    shared: Arc<Mutex<SharedMediaColor>>,
    app: AppHandle,
) {
    let mut cached_key = String::new();
    let mut cached_colors: Option<([u8; 3], [u8; 3])> = None;

    while !stop.load(Ordering::Relaxed) {
        let media_cfg = { config.lock().unwrap().media_color.clone() };
        let target_filter = media_cfg.target_app.trim().to_ascii_lowercase();
        let sat_quant = (media_cfg.saturation_boost * 20.0).round() as i32;

        let selected = mac_media::now_playing().and_then(|np| {
            let (display_name, app_id) =
                match np.pid.and_then(crate::macos_native::app_info_for_pid) {
                    Some(pair) => pair,
                    None => ("正在播放".to_string(), "NowPlaying".to_string()),
                };
            let app_low = app_id.to_ascii_lowercase();
            let display_low = display_name.to_ascii_lowercase();
            let accepted = target_filter.is_empty()
                || app_low == target_filter
                || display_low == target_filter
                || app_low.contains(&target_filter)
                || display_low.contains(&target_filter);
            if accepted {
                Some((np, display_name, app_id))
            } else {
                None
            }
        });

        let telemetry = if let Some((np, display_name, app_id)) = selected {
            let playing = np.playing;
            let title = np.title;
            let artist = np.artist;

            let track_key = format!("{app_id}|{title}|{artist}|{sat_quant}");
            if track_key != cached_key || cached_colors.is_none() {
                if let Some(art) = np.artwork.as_deref() {
                    if let Some(cols) = mac_media::decode_artwork_colors(art, media_cfg.saturation_boost)
                    {
                        cached_colors = Some(cols);
                        cached_key = track_key;
                    } else if track_key != cached_key {
                        cached_colors = None;
                        cached_key = track_key;
                    }
                } else {
                    cached_colors = None;
                    cached_key = track_key;
                }
            }

            let (has_color, primary_rgb, accent_rgb) = match cached_colors {
                Some((p, a)) => (true, p, a),
                None => (false, [0, 0, 0], [0, 0, 0]),
            };

            {
                let mut g = shared.lock().unwrap();
                g.primary_rgb = primary_rgb;
                g.accent_rgb = accent_rgb;
                g.has_color = has_color;
                g.playing = playing;
                g.app_id = app_id.clone();
                g.title = title.clone();
                g.artist = artist.clone();
            }

            let status = if !has_color {
                if title.is_empty() {
                    format!("{display_name} 暂无歌曲封面信息")
                } else {
                    format!("{display_name} 当前歌曲无封面图，已自动回退")
                }
            } else if playing {
                format!("正在同步 {display_name} 歌曲封面主题色")
            } else {
                format!("{display_name} 已暂停")
            };

            MediaColorTelemetry {
                primary_rgb,
                accent_rgb,
                has_color,
                playing,
                app_id,
                title,
                artist,
                status,
            }
        } else {
            cached_key.clear();
            cached_colors = None;
            {
                let mut g = shared.lock().unwrap();
                *g = SharedMediaColor::default();
            }
            let status = if !mac_media::is_available() {
                "当前系统无法读取正在播放信息（MediaRemote 不可用），请手动选择屏幕光同步".to_string()
            } else if target_filter.is_empty() {
                "未检测到正在播放的媒体，请先在音乐 / Spotify 等应用中播放".to_string()
            } else {
                format!("未检测到「{}」播放会话", media_cfg.target_app.trim())
            };
            MediaColorTelemetry {
                primary_rgb: [0, 0, 0],
                accent_rgb: [0, 0, 0],
                has_color: false,
                playing: false,
                app_id: String::new(),
                title: String::new(),
                artist: String::new(),
                status,
            }
        };

        let _ = app.emit("media-color-telemetry", telemetry);

        for _ in 0..8 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    // Clear shared state cleanly on stop.
    if let Ok(mut g) = shared.lock() {
        *g = SharedMediaColor::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_vivid_primary_and_accent_from_cover() {
        // 70% vivid red + 30% vivid cyan pixels
        let mut rgba = Vec::with_capacity(100 * 4);
        for i in 0..100 {
            if i < 70 {
                rgba.extend_from_slice(&[225, 35, 45, 255]);
            } else {
                rgba.extend_from_slice(&[25, 210, 235, 255]);
            }
        }
        let (primary, accent) = extract_cover_theme_colors(&rgba, 1.3).unwrap();
        assert!(primary[0] > 180 && primary[1] < 100, "primary={primary:?}");
        assert!(accent[2] > 160 && accent[1] > 150, "accent={accent:?}");
    }

    #[test]
    fn handles_monochrome_cover_gracefully() {
        let mut rgba = Vec::with_capacity(64 * 4);
        for _ in 0..64 {
            rgba.extend_from_slice(&[180, 180, 180, 255]);
        }
        let (primary, _accent) = extract_cover_theme_colors(&rgba, 1.3).unwrap();
        assert!(primary[0] >= 110 && primary[1] >= 110 && primary[2] >= 110);
    }

    #[test]
    fn returns_none_on_empty_buffer() {
        assert!(extract_cover_theme_colors(&[], 1.3).is_none());
    }
}
