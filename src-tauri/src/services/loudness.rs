//! Event-driven Dynamic Loudness (ISO-226 low-volume compensation).
//! Uses Windows Core Audio `IMMNotificationClient` + `IAudioEndpointVolumeCallback` (zero COM polling!).

use serde::Serialize;
#[cfg(target_os = "windows")]
use std::sync::atomic::Ordering;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
#[cfg(target_os = "windows")]
use std::thread;
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};
use tauri::AppHandle;
#[cfg(target_os = "windows")]
use tauri::Emitter;

use crate::config::AppConfig;
#[cfg(target_os = "windows")]
use crate::dsp::equalizer_apo::apply_apo_config;
use crate::protocol::device::DeviceManager;
#[cfg(target_os = "windows")]
use crate::protocol::profile::AcousticProfile;

#[derive(Debug, Clone, Serialize)]
pub struct LoudnessTelemetry {
    pub volume_percent: u8,
    pub bass_boost_db: f32,
    pub treble_boost_db: f32,
}

pub fn run_loop(
    stop: Arc<AtomicBool>,
    device: Arc<Mutex<DeviceManager>>,
    config: Arc<Mutex<AppConfig>>,
    app: AppHandle,
) {
    #[cfg(target_os = "windows")]
    {
        run_windows_loudness_loop(stop, device, config, app);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (stop, device, config, app);
    }
}

#[cfg(target_os = "windows")]
fn run_windows_loudness_loop(
    stop: Arc<AtomicBool>,
    device: Arc<Mutex<DeviceManager>>,
    config: Arc<Mutex<AppConfig>>,
    app: AppHandle,
) {
    use crate::services::audio_events::{EndpointChangeWatcher, VolumeChangeWatcher};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let com_inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };

    let endpoint_watcher = EndpointChangeWatcher::new();
    let mut vol_watcher: Option<VolumeChangeWatcher> = None;
    let mut last_rebind_try = Instant::now() - Duration::from_secs(10);
    let mut last_vol: f32 = -1.0;

    let apply_volume = |vol: f32, last_vol: &mut f32, force: bool| {
        if !force && (vol - *last_vol).abs() < 0.01 {
            return;
        }
        *last_vol = vol;
        let (dsp_cfg, dsp_on, l_cfg) = {
            let g = config.lock().unwrap();
            (g.dsp.clone(), g.toggles.pc_dsp_enabled, g.loudness.clone())
        };
        let acoustic = {
            let dev = device.lock().unwrap();
            dev.active_profile()
                .map(|p| p.acoustic_profile.clone())
                .unwrap_or_else(fallback_r20_acoustic)
        };

        let _ = apply_apo_config(
            &dsp_cfg,
            &acoustic,
            dsp_on,
            Some((vol, l_cfg.reference_volume, l_cfg.strength)),
        );

        let deficit = (l_cfg.reference_volume.clamp(0.2, 1.0) - vol).max(0.0);
        let factor =
            (deficit / l_cfg.reference_volume.max(0.2)) * l_cfg.strength.clamp(0.0, 1.0);
        let _ = app.emit(
            "loudness-telemetry",
            LoudnessTelemetry {
                volume_percent: (vol * 100.0).round() as u8,
                bass_boost_db: (6.5 * factor).min(6.5),
                treble_boost_db: (3.2 * factor).min(3.5),
            },
        );
    };

    while !stop.load(Ordering::Relaxed) {
        let (def_ev, topo_ev) = endpoint_watcher
            .as_ref()
            .map(|w| w.take_events())
            .unwrap_or((false, false));

        if def_ev || topo_ev {
            vol_watcher = None;
            last_rebind_try = Instant::now() - Duration::from_secs(10);
        }

        if vol_watcher.is_none() && last_rebind_try.elapsed() >= Duration::from_secs(1) {
            last_rebind_try = Instant::now();
            if let Some((w, init_vol)) = VolumeChangeWatcher::open_default() {
                vol_watcher = Some(w);
                apply_volume(init_vol, &mut last_vol, true);
            }
        }

        if let Some(w) = vol_watcher.as_ref() {
            if let Some(vol) = w.take_volume() {
                apply_volume(vol, &mut last_vol, false);
            }
        }

        // Pure atomic-flag check sleep (zero COM calls while volume & endpoints are unchanged).
        thread::sleep(Duration::from_millis(80));
    }

    drop(vol_watcher);
    drop(endpoint_watcher);

    if com_inited {
        unsafe {
            CoUninitialize();
        }
    }
}

#[cfg(target_os = "windows")]
fn fallback_r20_acoustic() -> AcousticProfile {
    AcousticProfile {
        driver_size_inch: 2.75,
        rated_power_rms_w: 5.0,
        low_freq_limit_hz: 73,
        recommended_highpass_hz: 70,
        desk_bounce_freq_hz: 185,
        wall_boundary_freq_hz: 115,
        vocal_clarity_freq_hz: 2800,
        air_shelf_freq_hz: 10500,
        windows_endpoint_hint: "EDIFIER R20".to_string(),
    }
}
