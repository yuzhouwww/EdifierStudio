pub mod config;
pub mod dsp;
pub mod protocol;
pub mod services;
pub mod win32_native;
#[cfg(target_os = "macos")]
pub mod macos_native;

use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_opener::OpenerExt;

use crate::config::{
    app_data_dir, load_config, save_config, AmbilightConfig, AppConfig, AutoProfileRule,
    FeatureToggles, LoudnessConfig, MediaColorConfig, MusicRhythmConfig, SavedEqPreset,
};
use crate::dsp::equalizer_apo::{
    apply_apo_config, hook_apo_config, inspect_apo_status, render_apo_config,
    run_elevated_hook_helper, ApoStatus, DspConfig, APO_DOWNLOAD_URL,
};
use crate::protocol::device::{DeviceManager, DeviceSnapshot, EqBand};
use crate::protocol::profile::{AcousticProfile, DeviceProfile, ProfileRegistry};
use crate::protocol::transport::DiscoveredDevice;
use crate::services::media_color::{list_active_sessions, MediaSessionInfo};
use crate::services::{ServiceManager, ServiceRuntimeStatus};

/// Handles internal elevated CLI helper modes (zero PowerShell!) before starting Tauri/WebView2.
pub fn try_handle_cli_helper() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--elevated-hook-apo" {
            if let Some(dir) = args.next() {
                return Some(match run_elevated_hook_helper(Path::new(&dir)) {
                    Ok(()) => 0,
                    Err(_) => 1,
                });
            }
            return Some(1);
        }
    }
    None
}

pub struct AppState {
    pub device: Arc<Mutex<DeviceManager>>,
    pub config: Arc<Mutex<AppConfig>>,
    pub services: Arc<Mutex<ServiceManager>>,
}

fn active_acoustic(state: &AppState) -> AcousticProfile {
    let dev = state.device.lock().unwrap();
    dev.active_profile()
        .map(|p| p.acoustic_profile.clone())
        .or_else(|| dev.registry.get("edifier_r20").map(|p| p.acoustic_profile.clone()))
        .unwrap_or(AcousticProfile {
            driver_size_inch: 2.75,
            rated_power_rms_w: 5.0,
            low_freq_limit_hz: 73,
            recommended_highpass_hz: 70,
            desk_bounce_freq_hz: 185,
            wall_boundary_freq_hz: 115,
            vocal_clarity_freq_hz: 2800,
            air_shelf_freq_hz: 10500,
            windows_endpoint_hint: "EDIFIER R20".to_string(),
        })
}

fn sync_global_shortcuts(app: &AppHandle, enable: bool) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if !enable {
        return;
    }

    let _ = gs.on_shortcut("CommandOrControl+Alt+Up", |app, _s, event| {
        if event.state == ShortcutState::Pressed {
            let state = app.state::<AppState>();
            if let Ok(mut dev) = state.device.lock() {
                if let Some(snap) = dev.last_snapshot().cloned() {
                    let next = (snap.volume + 1).min(snap.volume_max);
                    let _ = dev.set_volume(next);
                }
            };
        }
    });

    let _ = gs.on_shortcut("CommandOrControl+Alt+Down", |app, _s, event| {
        if event.state == ShortcutState::Pressed {
            let state = app.state::<AppState>();
            if let Ok(mut dev) = state.device.lock() {
                if let Some(snap) = dev.last_snapshot().cloned() {
                    let next = snap.volume.saturating_sub(1);
                    let _ = dev.set_volume(next);
                }
            };
        }
    });

    let _ = gs.on_shortcut("CommandOrControl+Alt+I", |app, _s, event| {
        if event.state == ShortcutState::Pressed {
            let state = app.state::<AppState>();
            if let Ok(mut dev) = state.device.lock() {
                if let Some(snap) = dev.last_snapshot().cloned() {
                    let next = if snap.input_source == 2 { 1 } else { 2 };
                    let _ = dev.set_input_source(next);
                }
            };
        }
    });
}

// ======================= Device & Profile Commands =======================

#[tauri::command]
fn list_profiles(state: State<AppState>) -> Vec<DeviceProfile> {
    state.device.lock().unwrap().registry.all().to_vec()
}

#[tauri::command]
fn get_custom_profiles_dir(state: State<AppState>) -> String {
    state
        .device
        .lock()
        .unwrap()
        .registry
        .custom_dir()
        .to_string_lossy()
        .to_string()
}

#[tauri::command]
fn scan_devices(state: State<AppState>) -> Vec<DiscoveredDevice> {
    state.device.lock().unwrap().scan_devices()
}

#[tauri::command]
fn connect_device(
    state: State<AppState>,
    profile_id: Option<String>,
) -> Result<DeviceSnapshot, String> {
    state.device.lock().unwrap().connect(profile_id.as_deref())
}

#[tauri::command]
fn disconnect_device(state: State<AppState>) {
    state.services.lock().unwrap().stop_lighting();
    state.device.lock().unwrap().disconnect();
}

#[tauri::command]
fn get_device_snapshot(state: State<AppState>) -> Option<DeviceSnapshot> {
    state.device.lock().unwrap().last_snapshot().cloned()
}

#[tauri::command]
fn refresh_device(state: State<AppState>) -> Result<DeviceSnapshot, String> {
    let mut dev = state.device.lock().unwrap();
    dev.refresh_state().or_else(|_| dev.connect(None))
}

/// Pure-Win32 USB soft-reset ONLY for the target Edifier VID/PID composite device (zero PowerShell!).
/// Uses `cfgmgr32.dll` to find the single parent USB node and `ShellExecuteExW("runas", "pnputil.exe", ...)` to restart it.
#[tauri::command]
fn soft_reset_usb_device(
    app: AppHandle,
    state: State<AppState>,
) -> Result<DeviceSnapshot, String> {
    let (vid, pid) = {
        let dev = state.device.lock().unwrap();
        let profile = dev
            .active_profile()
            .or_else(|| dev.registry.get("edifier_r20"));
        match profile.map(|p| &p.transport) {
            Some(crate::protocol::profile::TransportConfig::UsbHid { vid, pid, .. }) => (*vid, *pid),
            _ => (0x2D99u16, 0xA121u16),
        }
    };

    // Release our own HID handle cleanly before restarting the USB device.
    {
        state.services.lock().unwrap().stop_lighting();
        state.device.lock().unwrap().disconnect();
    }

    #[cfg(target_os = "windows")]
    {
        crate::win32_native::restart_usb_device(vid, pid)?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        // macOS/Linux have no pnputil equivalent we can invoke without admin rights:
        // closing and reopening the HID handle is enough to recover most stalled endpoints.
        let _ = (vid, pid);
    }

    // Give the USB endpoint time to come back (Windows PnP re-enumeration takes longer).
    let reenumerate_wait_ms: u64 = if cfg!(target_os = "windows") { 1600 } else { 350 };
    std::thread::sleep(std::time::Duration::from_millis(reenumerate_wait_ms));
    let mut last_err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(650));
        }
        match state.device.lock().unwrap().connect(None) {
            Ok(snap) => {
                state.services.lock().unwrap().sync_with_config(
                    &app,
                    Arc::clone(&state.device),
                    Arc::clone(&state.config),
                );
                return Ok(snap);
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

#[tauri::command]
fn set_volume(state: State<AppState>, level: u8) -> Result<u8, String> {
    state.device.lock().unwrap().set_volume(level)
}

#[tauri::command]
fn set_input_source(state: State<AppState>, source_id: u8) -> Result<(), String> {
    state.device.lock().unwrap().set_input_source(source_id)
}

#[tauri::command]
fn set_eq_mode(state: State<AppState>, mode_id: u8) -> Result<(), String> {
    state.device.lock().unwrap().set_eq_mode(mode_id)
}

#[tauri::command]
fn set_eq_band(
    state: State<AppState>,
    band_index: u8,
    freq_hz: u16,
    gain_db: i8,
) -> Result<(), String> {
    state
        .device
        .lock()
        .unwrap()
        .set_eq_band(band_index, freq_hz, gain_db)
}

#[tauri::command]
fn apply_eq_bands(state: State<AppState>, bands: Vec<EqBand>) -> Result<(), String> {
    state.device.lock().unwrap().apply_eq_bands(&bands)
}

#[tauri::command]
fn set_lighting(
    app: AppHandle,
    state: State<AppState>,
    mode: u8,
    r: u8,
    g: u8,
    b: u8,
    brightness: u8,
    speed: u8,
) -> Result<(), String> {
    // Manual hardware lighting overrides real-time RGB streamers cleanly.
    {
        let mut cfg = state.config.lock().unwrap();
        if cfg.toggles.music_rhythm || cfg.toggles.ambilight || cfg.toggles.media_color {
            cfg.toggles.music_rhythm = false;
            cfg.toggles.ambilight = false;
            cfg.toggles.media_color = false;
            let _ = save_config(&cfg);
        }
    }
    state.services.lock().unwrap().sync_with_config(
        &app,
        Arc::clone(&state.device),
        Arc::clone(&state.config),
    );
    state
        .device
        .lock()
        .unwrap()
        .set_lighting(mode, r, g, b, brightness, speed)
}

#[tauri::command]
fn set_channel_swap(state: State<AppState>, option_id: u8) -> Result<(), String> {
    state.device.lock().unwrap().set_channel_swap(option_id)
}

#[tauri::command]
fn set_prompt_tone(state: State<AppState>, enabled: bool) -> Result<(), String> {
    state.device.lock().unwrap().set_prompt_tone(enabled)
}

#[tauri::command]
fn set_timed_shutdown(state: State<AppState>, minutes: u8) -> Result<(), String> {
    state.device.lock().unwrap().set_timed_shutdown(minutes)
}

// ======================= Config, Toggles & Services Commands =======================

#[tauri::command]
fn get_app_config(state: State<AppState>) -> AppConfig {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
fn get_service_status(state: State<AppState>) -> ServiceRuntimeStatus {
    state.services.lock().unwrap().status()
}

#[tauri::command]
fn update_feature_toggles(
    app: AppHandle,
    state: State<AppState>,
    toggles: FeatureToggles,
) -> Result<(FeatureToggles, ServiceRuntimeStatus), String> {
    // Music Rhythm, Screen Ambilight, and Media Cover Color can all be freely combined!
    let prev = state.config.lock().unwrap().toggles.clone();

    // Apply OS autostart only when explicitly changed.
    if toggles.autostart != prev.autostart {
        let auto = app.autolaunch();
        let _ = if toggles.autostart {
            auto.enable()
        } else {
            auto.disable()
        };
    }

    // Apply global shortcuts only when explicitly changed.
    if toggles.global_shortcuts != prev.global_shortcuts {
        sync_global_shortcuts(&app, toggles.global_shortcuts);
    }

    let dsp_cfg = {
        let mut cfg = state.config.lock().unwrap();
        cfg.toggles = toggles.clone();
        save_config(&cfg)?;
        cfg.dsp.clone()
    };

    // Optional convenience: flatten hardware EQ to 0 dB when enabling PC DSP to prevent double-EQ stacking.
    if toggles.pc_dsp_enabled && !prev.pc_dsp_enabled && toggles.auto_flat_eq_on_dsp {
        if let Ok(mut dev) = state.device.lock() {
            if let Some(snap) = dev.last_snapshot().cloned() {
                if snap.profile.capabilities.eq.supported {
                    let flat: Vec<EqBand> = snap
                        .profile
                        .capabilities
                        .eq
                        .default_freqs_hz
                        .iter()
                        .enumerate()
                        .map(|(i, &f)| EqBand {
                            index: i as u8,
                            freq_hz: f,
                            gain_db: 0,
                        })
                        .collect();
                    let _ = dev.apply_eq_bands(&flat);
                }
            }
        }
    }

    // Update Equalizer APO config (or bypass cleanly if pc_dsp_enabled turned off).
    let acoustic = active_acoustic(&state);
    let _ = apply_apo_config(&dsp_cfg, &acoustic, toggles.pc_dsp_enabled, None);

    // Start/stop background worker threads strictly according to toggles.
    let runtime = {
        let mut svc = state.services.lock().unwrap();
        svc.sync_with_config(&app, Arc::clone(&state.device), Arc::clone(&state.config));
        svc.status()
    };

    Ok((toggles, runtime))
}

#[tauri::command]
fn save_eq_presets(
    state: State<AppState>,
    presets: Vec<SavedEqPreset>,
) -> Result<Vec<SavedEqPreset>, String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.eq_presets = presets.clone();
    save_config(&cfg)?;
    Ok(presets)
}

#[tauri::command]
fn update_music_rhythm_config(
    state: State<AppState>,
    rhythm: MusicRhythmConfig,
) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.music_rhythm = rhythm;
    save_config(&cfg)
}

#[tauri::command]
fn update_ambilight_config(
    state: State<AppState>,
    ambilight: AmbilightConfig,
) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.ambilight = ambilight;
    save_config(&cfg)
}

#[tauri::command]
fn update_media_color_config(
    state: State<AppState>,
    media_color: MediaColorConfig,
) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.media_color = media_color;
    save_config(&cfg)
}

#[tauri::command]
fn list_media_sessions() -> Vec<MediaSessionInfo> {
    list_active_sessions()
}

#[tauri::command]
fn update_loudness_config(
    state: State<AppState>,
    loudness: LoudnessConfig,
) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.loudness = loudness;
    save_config(&cfg)
}

#[tauri::command]
fn save_auto_rules(
    state: State<AppState>,
    rules: Vec<AutoProfileRule>,
) -> Result<Vec<AutoProfileRule>, String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.auto_rules = rules.clone();
    save_config(&cfg)?;
    Ok(rules)
}

// ======================= Equalizer APO Flagship DSP Commands =======================

#[tauri::command]
fn get_apo_status() -> ApoStatus {
    inspect_apo_status()
}

#[tauri::command]
fn hook_apo() -> Result<ApoStatus, String> {
    hook_apo_config()
}

#[tauri::command]
fn open_apo_download(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(APO_DOWNLOAD_URL, None::<&str>)
        .map_err(|e| format!("无法打开浏览器下载 Equalizer APO: {e}"))
}

#[tauri::command]
fn update_dsp_config(state: State<AppState>, dsp: DspConfig) -> Result<String, String> {
    let dsp_enabled = {
        let mut cfg = state.config.lock().unwrap();
        cfg.dsp = dsp.clone();
        save_config(&cfg)?;
        cfg.toggles.pc_dsp_enabled
    };
    let acoustic = active_acoustic(&state);
    apply_apo_config(&dsp, &acoustic, dsp_enabled, None)
}

#[tauri::command]
fn preview_dsp_config(state: State<AppState>, dsp: DspConfig) -> String {
    let dsp_enabled = state.config.lock().unwrap().toggles.pc_dsp_enabled;
    let acoustic = active_acoustic(&state);
    render_apo_config(&dsp, &acoustic, dsp_enabled, None)
}

// ======================= Platform Capabilities =======================

#[derive(Debug, Clone, serde::Serialize)]
pub struct PlatformInfo {
    pub os: String,
    pub supports_pc_dsp: bool,
    pub supports_music_rhythm: bool,
    pub supports_ambilight: bool,
    pub supports_media_color: bool,
    pub supports_usb_restart: bool,
}

#[tauri::command]
fn get_platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS.to_string(),
        // Equalizer APO system audio engine is Windows-only.
        supports_pc_dsp: cfg!(target_os = "windows"),
        // Windows: WASAPI loopback; macOS: ScreenCaptureKit system audio capture (needs Screen Recording permission).
        supports_music_rhythm: cfg!(any(target_os = "windows", target_os = "macos")),
        supports_ambilight: cfg!(any(target_os = "windows", target_os = "macos")),
        supports_media_color: cfg!(any(target_os = "windows", target_os = "macos")),
        // Real USB re-enumeration (pnputil) is Windows-only; other platforms reopen the HID handle.
        supports_usb_restart: cfg!(target_os = "windows"),
    }
}

// ======================= Tauri Bootstrap =======================

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = app_data_dir();
    let registry = ProfileRegistry::load(data_dir.join("profiles"));
    let cfg = load_config();
    let initial_shortcuts = cfg.toggles.global_shortcuts;
    let initial_autostart = cfg.toggles.autostart;
    let launched_by_autostart = std::env::args().any(|a| a == "--autostart");

    let app_state = AppState {
        device: Arc::new(Mutex::new(DeviceManager::new(registry))),
        config: Arc::new(Mutex::new(cfg)),
        services: Arc::new(Mutex::new(ServiceManager::new())),
    };

    tauri::Builder::default()
        // Register single-instance FIRST: double-clicking the app while it's silently in the tray opens the main window.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if !argv.iter().any(|a| a == "--autostart") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }
        }))
        .manage(app_state)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |app| {
            let show_i = MenuItem::with_id(app, "show", "打开主界面", true, None::<&str>)?;
            let usb_i = MenuItem::with_id(app, "input_usb", "输入源：USB", true, None::<&str>)?;
            let bt_i = MenuItem::with_id(app, "input_bt", "输入源：蓝牙", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &usb_i, &bt_i, &quit_i])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Edifier Studio")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                    "input_usb" => {
                        let state = app.state::<AppState>();
                        let _ = state.device.lock().unwrap().set_input_source(2);
                    }
                    "input_bt" => {
                        let state = app.state::<AppState>();
                        let _ = state.device.lock().unwrap().set_input_source(1);
                    }
                    "quit" => {
                        let state = app.state::<AppState>();
                        state.services.lock().unwrap().stop_all();
                        app.exit(0);
                    }
                    _ => {}
                });
            // On macOS a left click opens the native menu (standard menu bar app behavior),
            // so only bind the click-to-show-window shortcut on other platforms.
            #[cfg(not(target_os = "macos"))]
            {
                tray_builder = tray_builder.on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                });
            }

            // macOS: draw the menu bar icon as a monochrome template glyph so the system tints it
            // for light/dark menu bars and highlight states. Other platforms keep the app icon.
            #[cfg(target_os = "macos")]
            match tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png")) {
                Ok(tray_icon) => {
                    tray_builder = tray_builder.icon_templated(tray_icon);
                }
                Err(_) => {
                    if let Some(icon) = app.default_window_icon() {
                        tray_builder = tray_builder.icon(icon.clone());
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _ = tray_builder.build(app)?;

            // Show main window only on normal manual launch; stay silently in the tray/menu bar on autostart.
            if !launched_by_autostart {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }

            // Refresh autostart registry entry so upgrades automatically pick up `--autostart` & current exe path.
            if initial_autostart {
                let _ = app.autolaunch().enable();
            }

            if initial_shortcuts {
                sync_global_shortcuts(app.handle(), true);
            }

            // Respect user's saved toggles on startup (all extra services default OFF unless enabled).
            let state = app.state::<AppState>();
            let _ = state.device.lock().unwrap().connect(None);
            state.services.lock().unwrap().sync_with_config(
                app.handle(),
                Arc::clone(&state.device),
                Arc::clone(&state.config),
            );

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                let tray_enabled = state.config.lock().unwrap().toggles.minimize_to_tray;
                if tray_enabled {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    state.services.lock().unwrap().stop_all();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_profiles,
            get_custom_profiles_dir,
            scan_devices,
            connect_device,
            disconnect_device,
            get_device_snapshot,
            refresh_device,
            soft_reset_usb_device,
            set_volume,
            set_input_source,
            set_eq_mode,
            set_eq_band,
            apply_eq_bands,
            set_lighting,
            set_channel_swap,
            set_prompt_tone,
            set_timed_shutdown,
            get_app_config,
            get_service_status,
            update_feature_toggles,
            save_eq_presets,
            update_music_rhythm_config,
            update_ambilight_config,
            update_media_color_config,
            list_media_sessions,
            update_loudness_config,
            save_auto_rules,
            get_apo_status,
            hook_apo,
            open_apo_download,
            update_dsp_config,
            preview_dsp_config,
            get_platform_info,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Edifier Studio")
        .run(|app_handle, event| {
            // macOS: clicking the Dock icon (or reactivating the app) fires `Reopen`.
            // When "minimize to tray" is on the main window is only hidden, so bring it back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows,
                ..
            } = event
            {
                if !has_visible_windows {
                    if let Some(w) = app_handle.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.unminimize();
                        let _ = w.set_focus();
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app_handle, event);
        });
}
