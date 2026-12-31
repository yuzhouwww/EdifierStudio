//! Unified Dynamic Lighting Engine.
//! Decouples color source (Media Cover Color / Screen Ambilight / Rhythm Palette) from
//! audio-reactive beat & brightness modulation so users can freely combine:
//! - Music Rhythm alone (uses preset palette)
//! - Screen Ambilight alone
//! - Media Cover Color alone
//! - Music Rhythm + Media Cover Color (auto-falls back to Screen or Rhythm Palette when no cover is picked!)
//! - Music Rhythm + Screen Ambilight (auto-falls back to Rhythm Palette when screen cannot be sampled!)
//! - Media Cover Color + Screen Ambilight (+ optional Music Rhythm): cover while playing, screen when paused!

use rustfft::{num_complex::Complex, FftPlanner};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use crate::config::AppConfig;
use crate::protocol::device::DeviceManager;
use crate::services::ambilight::{AmbilightTelemetry, ScreenSampler};
use crate::services::media_color::SharedMediaColor;
use crate::services::music_rhythm::{blend_rgb, map_palette, RhythmTelemetry};

const FFT_SIZE: usize = 1024;

#[cfg(target_os = "windows")]
unsafe fn read_endpoint_id(mm_device: &windows::Win32::Media::Audio::IMMDevice) -> String {
    use std::ffi::c_void;
    use windows::Win32::System::Com::CoTaskMemFree;
    match mm_device.GetId() {
        Ok(pwstr) => {
            let s = pwstr.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pwstr.0 as *const c_void));
            s
        }
        Err(_) => String::new(),
    }
}

#[cfg(target_os = "windows")]
fn current_default_render_endpoint_id() -> Option<String> {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let mm_device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let id = read_endpoint_id(&mm_device);
        if id.is_empty() {
            None
        } else {
            Some(id)
        }
    }
}

#[cfg(target_os = "windows")]
struct WasapiCapture {
    mm_device: windows::Win32::Media::Audio::IMMDevice,
    endpoint_id: String,
    audio_client: windows::Win32::Media::Audio::IAudioClient,
    capture_client: windows::Win32::Media::Audio::IAudioCaptureClient,
    channels: u16,
    bits: u16,
    sample_rate: u32,
}

#[cfg(target_os = "windows")]
impl WasapiCapture {
    fn open() -> Result<Self, String> {
        use std::ffi::c_void;
        use windows::Win32::Media::Audio::{
            eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
            MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
        };
        use windows::Win32::System::Com::{
            CoCreateInstance, CoTaskMemFree, CLSCTX_ALL,
        };

        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("{e}"))?;
            let mm_device = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("{e}"))?;
            let endpoint_id = read_endpoint_id(&mm_device);
            let audio_client: IAudioClient = mm_device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("{e}"))?;
            let fmt_ptr = audio_client.GetMixFormat().map_err(|e| format!("{e}"))?;
            let fmt = *fmt_ptr;
            let channels = { fmt.nChannels }.max(1);
            let bits = { fmt.wBitsPerSample };
            let sample_rate = { fmt.nSamplesPerSec }.max(8000);

            let init_res = audio_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                10_000_000,
                0,
                fmt_ptr,
                None,
            );
            CoTaskMemFree(Some(fmt_ptr as *const c_void));
            init_res.map_err(|e| format!("{e}"))?;

            let capture_client: IAudioCaptureClient =
                audio_client.GetService().map_err(|e| format!("{e}"))?;
            audio_client.Start().map_err(|e| format!("{e}"))?;

            Ok(Self {
                mm_device,
                endpoint_id,
                audio_client,
                capture_client,
                channels,
                bits,
                sample_rate,
            })
        }
    }

    /// Returns false if this endpoint is no longer ACTIVE or Windows switched the default output device
    /// (e.g., speaker powered off -> fell back to Monitor HDMI -> speaker powered back ON!).
    fn is_still_active_default(&self, current_default_id: Option<&str>) -> bool {
        use windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE;
        let state_ok = unsafe {
            self.mm_device
                .GetState()
                .map(|st| st == DEVICE_STATE_ACTIVE)
                .unwrap_or(false)
        };
        if !state_ok {
            return false;
        }
        if let Some(cur) = current_default_id {
            if !self.endpoint_id.is_empty() && cur != self.endpoint_id {
                return false;
            }
        }
        true
    }

    /// Drains pending WASAPI loopback frames into `ring`. Returns `Ok(had_audio)` or `Err(())` if stream broke.
    fn drain_into(&self, ring: &mut [f32], ring_pos: &mut usize) -> Result<bool, ()> {
        use windows::Win32::Media::Audio::AUDCLNT_BUFFERFLAGS_SILENT;

        let mut had_audio = false;
        let len = ring.len();
        unsafe {
            loop {
                match self.capture_client.GetNextPacketSize() {
                    Ok(0) => break,
                    Ok(_) => {
                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut num_frames: u32 = 0;
                        let mut flags: u32 = 0;
                        if self
                            .capture_client
                            .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                            .is_err()
                        {
                            return Err(());
                        }

                        let is_silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0
                            || data_ptr.is_null();
                        let ch = self.channels as usize;

                        if is_silent {
                            for _ in 0..num_frames {
                                ring[*ring_pos] = 0.0;
                                *ring_pos = (*ring_pos + 1) % len;
                            }
                        } else if self.bits == 32 {
                            let floats = std::slice::from_raw_parts(
                                data_ptr as *const f32,
                                num_frames as usize * ch,
                            );
                            for frame in floats.chunks_exact(ch) {
                                let mono = frame.iter().sum::<f32>() / ch as f32;
                                if mono.abs() > 0.0005 {
                                    had_audio = true;
                                }
                                ring[*ring_pos] = mono;
                                *ring_pos = (*ring_pos + 1) % len;
                            }
                        } else if self.bits == 16 {
                            let ints = std::slice::from_raw_parts(
                                data_ptr as *const i16,
                                num_frames as usize * ch,
                            );
                            for frame in ints.chunks_exact(ch) {
                                let mono =
                                    frame.iter().map(|&s| s as f32 / 32768.0).sum::<f32>()
                                        / ch as f32;
                                if mono.abs() > 0.0005 {
                                    had_audio = true;
                                }
                                ring[*ring_pos] = mono;
                                *ring_pos = (*ring_pos + 1) % len;
                            }
                        }

                        let _ = self.capture_client.ReleaseBuffer(num_frames);
                    }
                    Err(_) => return Err(()),
                }
            }
        }
        Ok(had_audio)
    }
}

#[cfg(target_os = "windows")]
impl Drop for WasapiCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.audio_client.Stop();
        }
    }
}

// WASAPI-specific state is conditionally compiled, so non-Windows builds leave a few locals untouched.
#[cfg_attr(not(target_os = "windows"), allow(unused_mut, unused_variables))]
pub fn run_loop(
    stop: Arc<AtomicBool>,
    device: Arc<Mutex<DeviceManager>>,
    config: Arc<Mutex<AppConfig>>,
    shared_media: Arc<Mutex<SharedMediaColor>>,
    app: AppHandle,
) {
    #[cfg(target_os = "windows")]
    let com_ok = unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        CoInitializeEx(None, COINIT_MULTITHREADED).is_ok()
    };

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let hann: Vec<f32> = (0..FFT_SIZE)
        .map(|i| {
            0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos())
        })
        .collect();

    let mut ring = vec![0.0f32; FFT_SIZE];
    let mut ring_pos = 0usize;
    let mut agc_peak = 0.012f32;
    let mut last_audio_at = Instant::now() - Duration::from_secs(5);

    #[cfg(target_os = "windows")]
    let endpoint_watcher = crate::services::audio_events::EndpointChangeWatcher::new();
    #[cfg(target_os = "windows")]
    let mut wasapi: Option<WasapiCapture> = None;
    let mut last_wasapi_retry = Instant::now() - Duration::from_secs(10);
    let mut last_fallback_check = Instant::now() - Duration::from_secs(10);
    #[cfg(target_os = "windows")]
    let mut last_seen_default_ep: Option<String> = current_default_render_endpoint_id();
    let mut capture_err_msg: Option<String> = None;

    // macOS ScreenCaptureKit system audio loopback (Music Rhythm). Created while the loop runs.
    #[cfg(target_os = "macos")]
    let mut mac_audio: Option<crate::services::macos_audio::SystemAudioCapture> = None;

    let mut screen_sampler: Option<ScreenSampler> = None;
    let mut last_screen_sample = Instant::now() - Duration::from_secs(10);
    let mut cached_screen_rgb: Option<[u8; 3]> = None;

    let mut smooth_rgb = [24.0f32, 28.0, 48.0];
    let mut last_frame = Instant::now() - Duration::from_secs(1);
    let mut last_hid_send = Instant::now() - Duration::from_secs(10);
    let mut last_sent_rgb = [0u8; 3];
    let mut last_sent_bright = 0u8;

    while !stop.load(Ordering::Relaxed) {
        let (toggles, rhythm_cfg, ambilight_cfg, media_cfg) = {
            let g = config.lock().unwrap();
            (
                g.toggles.clone(),
                g.music_rhythm.clone(),
                g.ambilight.clone(),
                g.media_color.clone(),
            )
        };

        let want_rhythm = toggles.music_rhythm;
        let want_screen = toggles.ambilight;
        let want_media = toggles.media_color;

        if !want_rhythm && !want_screen && !want_media {
            break;
        }

        // 1. Event-driven Windows Core Audio notification (`IMMNotificationClient`, ZERO steady-state polling!).
        //    When default playback device switches or an audio device powers off/on, immediately rebind WASAPI
        //    to the new default playback device (Option A) and trigger HID lighting self-healing!
        #[cfg(target_os = "windows")]
        {
            let (def_ev, topo_ev) = if let Some(w) = endpoint_watcher.as_ref() {
                w.take_events()
            } else if last_fallback_check.elapsed() >= Duration::from_secs(2) {
                last_fallback_check = Instant::now();
                (true, true)
            } else {
                (false, false)
            };

            if def_ev || topo_ev {
                let current_ep = current_default_render_endpoint_id();
                let ep_changed = def_ev || current_ep != last_seen_default_ep;
                if ep_changed || topo_ev {
                    last_seen_default_ep = current_ep.clone();
                    if let Ok(mut dev) = device.try_lock() {
                        dev.reset_transport_for_reheal();
                    }
                    last_sent_rgb = [0, 0, 0];
                    last_sent_bright = 0;
                    last_hid_send = Instant::now() - Duration::from_secs(10);
                }

                if want_rhythm {
                    let need_rebind = match wasapi.as_ref() {
                        Some(cap) => def_ev || !cap.is_still_active_default(current_ep.as_deref()),
                        None => true,
                    };
                    if need_rebind {
                        wasapi = None;
                        agc_peak = 0.012;
                        ring.fill(0.0);
                        last_wasapi_retry = Instant::now() - Duration::from_secs(10);
                    }
                }
            }

            if want_rhythm {
                if wasapi.is_none() && last_wasapi_retry.elapsed() >= Duration::from_secs(1) {
                    last_wasapi_retry = Instant::now();
                    match WasapiCapture::open() {
                        Ok(cap) => {
                            last_seen_default_ep = Some(cap.endpoint_id.clone());
                            wasapi = Some(cap);
                            capture_err_msg = None;
                        }
                        Err(e) => {
                            capture_err_msg = Some(format!("音频回环初始化失败: {e}"));
                        }
                    }
                }
                if let Some(cap) = wasapi.as_ref() {
                    match cap.drain_into(&mut ring, &mut ring_pos) {
                        Ok(true) => last_audio_at = Instant::now(),
                        Ok(false) => {}
                        Err(()) => {
                            // Audio endpoint invalidated -> drop and reopen cleanly.
                            wasapi = None;
                            agc_peak = 0.012;
                            ring.fill(0.0);
                            last_wasapi_retry = Instant::now() - Duration::from_secs(1);
                        }
                    }
                }
            } else if wasapi.is_some() {
                wasapi = None;
                capture_err_msg = None;
            }
        }

        // 1b. macOS: ScreenCaptureKit audio-only capture of system output (needs Screen Recording permission).
        #[cfg(target_os = "macos")]
        {
            if want_rhythm {
                if mac_audio.is_none() && last_wasapi_retry.elapsed() >= Duration::from_secs(1) {
                    last_wasapi_retry = Instant::now();
                    match crate::services::macos_audio::SystemAudioCapture::open() {
                        Ok(cap) => {
                            mac_audio = Some(cap);
                            capture_err_msg = None;
                        }
                        Err(e) => {
                            capture_err_msg = Some(format!("系统音频回环初始化失败: {e}"));
                        }
                    }
                }
                if let Some(cap) = mac_audio.as_ref() {
                    match cap.drain_into(&mut ring, &mut ring_pos) {
                        Ok(true) => last_audio_at = Instant::now(),
                        Ok(false) => {}
                        Err(()) => {
                            mac_audio = None;
                            agc_peak = 0.012;
                            ring.fill(0.0);
                            last_wasapi_retry = Instant::now() - Duration::from_secs(1);
                        }
                    }
                }
            } else if mac_audio.is_some() {
                mac_audio = None;
                capture_err_msg = None;
            }
        }

        // 2. Lazily manage GDI Screen Sampler ONLY when Screen Ambilight is ON.
        if want_screen {
            if screen_sampler.is_none() {
                screen_sampler = ScreenSampler::new();
            }
            let screen_interval = (1000 / ambilight_cfg.fps.clamp(5, 20) as u64).max(50);
            if last_screen_sample.elapsed() >= Duration::from_millis(screen_interval) {
                last_screen_sample = Instant::now();
                cached_screen_rgb = screen_sampler
                    .as_mut()
                    .and_then(|s| s.sample(&ambilight_cfg.region, ambilight_cfg.saturation_boost));
                if let Some(rgb) = cached_screen_rgb {
                    let _ = app.emit(
                        "ambilight-telemetry",
                        AmbilightTelemetry {
                            rgb,
                            active: true,
                            status: None,
                        },
                    );
                } else {
                    let _ = app.emit(
                        "ambilight-telemetry",
                        AmbilightTelemetry {
                            rgb: [0, 0, 0],
                            active: false,
                            status: crate::services::ambilight::platform_status(),
                        },
                    );
                }
            }
        } else {
            screen_sampler = None;
            cached_screen_rgb = None;
        }

        // Determine frame cadence (capped at <=22 FPS so R20 HID endpoint never saturates).
        let target_fps: u64 = if want_rhythm {
            rhythm_cfg.fps.clamp(10, 22) as u64
        } else if want_screen {
            ambilight_cfg.fps.clamp(5, 20) as u64
        } else {
            10 // Smooth cross-fade cadence for pure Media Cover Color
        };
        let frame_interval_ms = (1000 / target_fps).max(45);

        if last_frame.elapsed() < Duration::from_millis(frame_interval_ms) {
            thread::sleep(Duration::from_millis(8));
            continue;
        }
        last_frame = Instant::now();

        // 3. Compute audio FFT metrics if Music Rhythm is ON.
        let mut norm_bass = 0.0f32;
        let mut norm_mid = 0.0f32;
        let mut norm_high = 0.0f32;
        let mut overall_energy = 0.0f32;
        let mut ui_bars = [0.0f32; 16];
        let mut has_recent_audio = false;
        #[cfg(target_os = "windows")]
        let audio_info = wasapi
            .as_ref()
            .map(|c| (c.sample_rate, c.channels))
            .unwrap_or((48000, 2));
        #[cfg(target_os = "macos")]
        let audio_info = mac_audio
            .as_ref()
            .map(|c| (c.sample_rate(), c.channels()))
            .unwrap_or((48000, 2));
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let audio_info = (48000u32, 2u16);

        if want_rhythm {
            let mut spectrum = Vec::with_capacity(FFT_SIZE);
            for i in 0..FFT_SIZE {
                let sample = ring[(ring_pos + i) % FFT_SIZE] * hann[i];
                spectrum.push(Complex::new(sample, 0.0));
            }
            fft.process(&mut spectrum);

            let bin_hz = audio_info.0 as f32 / FFT_SIZE as f32;
            let half = FFT_SIZE / 2;
            let band_level = |lo_hz: f32, hi_hz: f32| -> f32 {
                let b0 = ((lo_hz / bin_hz).floor() as usize).clamp(1, half - 1);
                let b1 = ((hi_hz / bin_hz).ceil() as usize).clamp(b0 + 1, half);
                let mut sum = 0.0f32;
                let mut peak = 0.0f32;
                for c in &spectrum[b0..b1] {
                    let mag = c.norm() / (FFT_SIZE as f32 * 0.25);
                    sum += mag;
                    if mag > peak {
                        peak = mag;
                    }
                }
                let avg = sum / (b1 - b0) as f32;
                peak * 0.65 + avg * 0.35
            };

            let bass_e = band_level(40.0, 220.0);
            let mid_e = band_level(220.0, 2200.0);
            let high_e = band_level(2200.0, 12000.0);

            let raw_energy =
                (bass_e * 1.4 + mid_e * 1.1 + high_e * 1.3) * rhythm_cfg.sensitivity;
            agc_peak = (agc_peak * 0.965).max(raw_energy).max(0.004);

            norm_bass = ((bass_e * rhythm_cfg.sensitivity * 1.5) / agc_peak)
                .clamp(0.0, 1.0)
                .powf(0.7);
            norm_mid = ((mid_e * rhythm_cfg.sensitivity * 1.4) / agc_peak)
                .clamp(0.0, 1.0)
                .powf(0.75);
            norm_high = ((high_e * rhythm_cfg.sensitivity * 1.6) / agc_peak)
                .clamp(0.0, 1.0)
                .powf(0.75);
            overall_energy = (raw_energy / agc_peak).clamp(0.0, 1.0).powf(0.72);

            for (bar_idx, bar_val) in ui_bars.iter_mut().enumerate() {
                let f0 = 40.0 * (12000.0f32 / 40.0).powf(bar_idx as f32 / 16.0);
                let f1 = 40.0 * (12000.0f32 / 40.0).powf((bar_idx + 1) as f32 / 16.0);
                let lvl = band_level(f0, f1);
                *bar_val = ((lvl * rhythm_cfg.sensitivity * 1.6) / agc_peak)
                    .clamp(0.0, 1.0)
                    .powf(0.65);
            }

            has_recent_audio = last_audio_at.elapsed() < Duration::from_millis(600);
        }

        // 4. Resolve active color source with smart priority & automatic fallback to non-color-picked palette!
        let media_snap = if want_media {
            shared_media.lock().unwrap().clone()
        } else {
            SharedMediaColor::default()
        };

        // When Music Rhythm is ON, media cover color only applies while the target music app is actively playing
        // and has a valid cover thumbnail; otherwise we fall back cleanly to Screen or Rhythm Palette!
        let media_picked: Option<([u8; 3], [u8; 3])> = if want_media && media_snap.has_color {
            if want_rhythm {
                if media_snap.playing {
                    Some((media_snap.primary_rgb, media_snap.accent_rgb))
                } else {
                    None
                }
            } else if media_snap.playing || !want_screen {
                Some((media_snap.primary_rgb, media_snap.accent_rgb))
            } else {
                None
            }
        } else {
            None
        };

        let screen_picked: Option<[u8; 3]> = if want_screen {
            cached_screen_rgb
        } else {
            None
        };

        let (target_rgb, target_bright, color_source): ([u8; 3], u8, &'static str) = if want_rhythm {
            if has_recent_audio && overall_energy > 0.02 {
                if let Some((prim, acc)) = media_picked {
                    let accent_mix = (norm_high * 0.50 + norm_bass * 0.35).clamp(0.0, 0.55);
                    let col = blend_rgb(prim, acc, accent_mix);
                    let max_b = rhythm_cfg.brightness.max(media_cfg.brightness) as f32;
                    let b = ((0.20 + 0.80 * overall_energy) * max_b).clamp(14.0, 100.0) as u8;
                    (col, b, "media")
                } else if let Some(scr) = screen_picked {
                    let max_b = rhythm_cfg.brightness.max(ambilight_cfg.brightness) as f32;
                    let b = ((0.22 + 0.78 * overall_energy) * max_b).clamp(14.0, 100.0) as u8;
                    (scr, b, "screen")
                } else {
                    // Automatic fallback to Music Rhythm's own preset palette when no color could be picked!
                    let col = map_palette(&rhythm_cfg.palette, norm_bass, norm_mid, norm_high);
                    let b = ((0.20 + 0.80 * overall_energy) * rhythm_cfg.brightness as f32)
                        .clamp(12.0, 100.0) as u8;
                    (col, b, "palette")
                }
            } else if let Some((prim, _)) = media_picked {
                let b = (media_cfg.brightness as f32 * 0.35).clamp(12.0, 45.0) as u8;
                (prim, b, "media")
            } else if let Some(scr) = screen_picked {
                let b = (ambilight_cfg.brightness as f32 * 0.55).clamp(15.0, 65.0) as u8;
                (scr, b, "screen")
            } else {
                ([18, 24, 38], 10, "palette")
            }
        } else if let Some((prim, _)) = media_picked {
            let b = if media_snap.playing {
                media_cfg.brightness.clamp(10, 100)
            } else {
                (media_cfg.brightness as f32 * 0.40).clamp(12.0, 50.0) as u8
            };
            (prim, b, "media")
        } else if let Some(scr) = screen_picked {
            (scr, ambilight_cfg.brightness.clamp(10, 100), "screen")
        } else {
            ([24, 30, 44], 15, "palette")
        };

        // 5. Smooth RGB transition
        let alpha = if want_rhythm && has_recent_audio {
            0.55f32
        } else if want_screen {
            (1.0 - ambilight_cfg.smoothing.clamp(0.05, 0.92)).clamp(0.08, 0.85)
        } else {
            0.18f32 // Silky cross-fade when switching songs
        };
        for c in 0..3 {
            smooth_rgb[c] = smooth_rgb[c] * (1.0 - alpha) + target_rgb[c] as f32 * alpha;
        }
        let out_rgb = [
            smooth_rgb[0].round().clamp(0.0, 255.0) as u8,
            smooth_rgb[1].round().clamp(0.0, 255.0) as u8,
            smooth_rgb[2].round().clamp(0.0, 255.0) as u8,
        ];

        // 6. Push to R20 HID (with 2s refresh tick so speaker power-off/on auto-heals even on static colors!).
        let color_delta = (out_rgb[0] as i16 - last_sent_rgb[0] as i16).abs()
            + (out_rgb[1] as i16 - last_sent_rgb[1] as i16).abs()
            + (out_rgb[2] as i16 - last_sent_rgb[2] as i16).abs()
            + (target_bright as i16 - last_sent_bright as i16).abs();

        let mut status_text = if let Some(err) = &capture_err_msg {
            err.clone()
        } else if has_recent_audio {
            let src_label = match color_source {
                "media" => "歌曲封面色",
                "screen" => "屏幕取色",
                _ => {
                    if want_media || want_screen {
                        "默认配色（未取到颜色，已自动回退）"
                    } else {
                        "默认配色"
                    }
                }
            };
            format!("律动中 · {src_label} · {}Hz", audio_info.0)
        } else {
            format!("等待音频播放 · {}Hz ({}ch)", audio_info.0, audio_info.1)
        };

        if color_delta >= 3 || last_hid_send.elapsed() >= Duration::from_secs(2) {
            if let Ok(mut dev) = device.try_lock() {
                match dev.push_realtime_rgb(out_rgb[0], out_rgb[1], out_rgb[2], target_bright) {
                    Ok(just_healed) => {
                        last_sent_rgb = out_rgb;
                        last_sent_bright = target_bright;
                        last_hid_send = Instant::now();
                        if just_healed {
                            // Also refresh WASAPI loopback immediately in case speaker power-cycle reused the same endpoint ID!
                            #[cfg(target_os = "windows")]
                            if want_rhythm {
                                wasapi = None;
                                agc_peak = 0.012;
                                last_wasapi_retry = Instant::now() - Duration::from_secs(10);
                            }
                            #[cfg(target_os = "macos")]
                            if want_rhythm {
                                mac_audio = None;
                                agc_peak = 0.012;
                                last_wasapi_retry = Instant::now() - Duration::from_secs(10);
                            }
                            if let Ok(snap) = dev.refresh_state() {
                                let _ = app.emit("device-state-changed", Some(snap));
                            }
                        }
                    }
                    Err(e) => {
                        last_hid_send = Instant::now();
                        status_text = format!("灯控重连中: {e}");
                    }
                }
            }
        }

        if want_rhythm {
            let _ = app.emit(
                "rhythm-telemetry",
                RhythmTelemetry {
                    rgb: out_rgb,
                    energy: if has_recent_audio { overall_energy } else { 0.0 },
                    bands: if has_recent_audio { ui_bars } else { [0.0; 16] },
                    status: status_text,
                    color_source: color_source.to_string(),
                },
            );
        }
    }

    #[cfg(target_os = "windows")]
    {
        drop(wasapi);
        drop(endpoint_watcher);
        if com_ok {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}
