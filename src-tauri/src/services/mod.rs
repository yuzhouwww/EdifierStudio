use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use tauri::{AppHandle, Emitter};

use crate::config::AppConfig;
use crate::protocol::device::DeviceManager;
use crate::services::media_color::SharedMediaColor;

pub mod ambilight;
pub mod audio_events;
pub mod auto_profile;
pub mod connection_guard;
pub mod lighting_engine;
pub mod loudness;
#[cfg(target_os = "macos")]
pub mod macos_audio;
#[cfg(target_os = "macos")]
pub mod macos_media;
pub mod media_color;
pub mod music_rhythm;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceRuntimeStatus {
    pub connection_guard_running: bool,
    pub music_rhythm_running: bool,
    pub ambilight_running: bool,
    pub media_color_running: bool,
    pub dynamic_loudness_running: bool,
    pub auto_profile_running: bool,
}

struct RunningWorker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl RunningWorker {
    fn stop_and_join(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub struct ServiceManager {
    connection_guard: Option<RunningWorker>,
    lighting_engine: Option<RunningWorker>,
    media_watcher: Option<RunningWorker>,
    shared_media: Arc<Mutex<SharedMediaColor>>,
    active_rhythm: bool,
    active_ambilight: bool,
    active_media_color: bool,
    dynamic_loudness: Option<RunningWorker>,
    auto_profile: Option<RunningWorker>,
}

impl ServiceManager {
    pub fn new() -> Self {
        Self {
            connection_guard: None,
            lighting_engine: None,
            media_watcher: None,
            shared_media: Arc::new(Mutex::new(SharedMediaColor::default())),
            active_rhythm: false,
            active_ambilight: false,
            active_media_color: false,
            dynamic_loudness: None,
            auto_profile: None,
        }
    }

    pub fn status(&self) -> ServiceRuntimeStatus {
        let engine_on = self.lighting_engine.is_some();
        ServiceRuntimeStatus {
            connection_guard_running: self.connection_guard.is_some(),
            music_rhythm_running: engine_on && self.active_rhythm,
            ambilight_running: engine_on && self.active_ambilight,
            media_color_running: self.media_watcher.is_some() && self.active_media_color,
            dynamic_loudness_running: self.dynamic_loudness.is_some(),
            auto_profile_running: self.auto_profile.is_some(),
        }
    }

    pub fn stop_connection_guard(&mut self) {
        if let Some(mut w) = self.connection_guard.take() {
            w.stop_and_join();
        }
    }

    pub fn stop_lighting(&mut self) {
        if let Some(mut w) = self.lighting_engine.take() {
            w.stop_and_join();
        }
        if let Some(mut w) = self.media_watcher.take() {
            w.stop_and_join();
        }
        self.active_rhythm = false;
        self.active_ambilight = false;
        self.active_media_color = false;
    }

    pub fn stop_media_watcher(&mut self) {
        if let Some(mut w) = self.media_watcher.take() {
            w.stop_and_join();
        }
        self.active_media_color = false;
    }

    pub fn stop_dynamic_loudness(&mut self) {
        if let Some(mut w) = self.dynamic_loudness.take() {
            w.stop_and_join();
        }
    }

    pub fn stop_auto_profile(&mut self) {
        if let Some(mut w) = self.auto_profile.take() {
            w.stop_and_join();
        }
    }

    pub fn stop_all(&mut self) {
        self.stop_connection_guard();
        self.stop_lighting();
        self.stop_dynamic_loudness();
        self.stop_auto_profile();
    }

    pub fn sync_with_config(
        &mut self,
        app: &AppHandle,
        device: Arc<Mutex<DeviceManager>>,
        config: Arc<Mutex<AppConfig>>,
    ) {
        let toggles = {
            let guard = config.lock().unwrap();
            guard.toggles.clone()
        };

        // R20 Auto-Reconnect & Anti-Suspend Keep-Alive Guard (default OFF)
        if toggles.auto_reconnect || toggles.keep_alive_heartbeat {
            if self.connection_guard.is_none() {
                let stop = Arc::new(AtomicBool::new(false));
                let stop_clone = Arc::clone(&stop);
                let dev_clone = Arc::clone(&device);
                let cfg_clone = Arc::clone(&config);
                let app_clone = app.clone();
                let handle = thread::spawn(move || {
                    connection_guard::run_loop(stop_clone, dev_clone, cfg_clone, app_clone);
                });
                self.connection_guard = Some(RunningWorker {
                    stop,
                    handle: Some(handle),
                });
            }
        } else {
            self.stop_connection_guard();
        }

        // Media Cover Color Watcher (only spawns when media_color is ON)
        self.active_media_color = toggles.media_color;
        if toggles.media_color {
            if self.media_watcher.is_none() {
                let stop = Arc::new(AtomicBool::new(false));
                let stop_clone = Arc::clone(&stop);
                let cfg_clone = Arc::clone(&config);
                let shared_clone = Arc::clone(&self.shared_media);
                let app_clone = app.clone();
                let handle = thread::spawn(move || {
                    media_color::run_watcher_loop(stop_clone, cfg_clone, shared_clone, app_clone);
                });
                self.media_watcher = Some(RunningWorker {
                    stop,
                    handle: Some(handle),
                });
            }
        } else {
            self.stop_media_watcher();
        }

        // Unified Dynamic Lighting Engine: supports Music Rhythm, Screen Ambilight, and Media Cover Color simultaneously!
        self.active_rhythm = toggles.music_rhythm;
        self.active_ambilight = toggles.ambilight;
        let need_lighting_engine =
            toggles.music_rhythm || toggles.ambilight || toggles.media_color;
        if need_lighting_engine {
            if self.lighting_engine.is_none() {
                let stop = Arc::new(AtomicBool::new(false));
                let stop_clone = Arc::clone(&stop);
                let dev_clone = Arc::clone(&device);
                let cfg_clone = Arc::clone(&config);
                let shared_clone = Arc::clone(&self.shared_media);
                let app_clone = app.clone();
                let handle = thread::spawn(move || {
                    lighting_engine::run_loop(
                        stop_clone,
                        dev_clone,
                        cfg_clone,
                        shared_clone,
                        app_clone,
                    );
                });
                self.lighting_engine = Some(RunningWorker {
                    stop,
                    handle: Some(handle),
                });
            }
        } else if let Some(mut w) = self.lighting_engine.take() {
            w.stop_and_join();
        }

        // Dynamic loudness rides on Equalizer APO's low-volume filter updates and is Windows-only for now.
        if cfg!(target_os = "windows") && toggles.dynamic_loudness && toggles.pc_dsp_enabled {
            if self.dynamic_loudness.is_none() {
                let stop = Arc::new(AtomicBool::new(false));
                let stop_clone = Arc::clone(&stop);
                let dev_clone = Arc::clone(&device);
                let cfg_clone = Arc::clone(&config);
                let app_clone = app.clone();
                let handle = thread::spawn(move || {
                    loudness::run_loop(stop_clone, dev_clone, cfg_clone, app_clone);
                });
                self.dynamic_loudness = Some(RunningWorker {
                    stop,
                    handle: Some(handle),
                });
            }
        } else {
            self.stop_dynamic_loudness();
        }

        if toggles.auto_profile {
            if self.auto_profile.is_none() {
                let stop = Arc::new(AtomicBool::new(false));
                let stop_clone = Arc::clone(&stop);
                let dev_clone = Arc::clone(&device);
                let cfg_clone = Arc::clone(&config);
                let app_clone = app.clone();
                let handle = thread::spawn(move || {
                    auto_profile::run_loop(stop_clone, dev_clone, cfg_clone, app_clone);
                });
                self.auto_profile = Some(RunningWorker {
                    stop,
                    handle: Some(handle),
                });
            }
        } else {
            self.stop_auto_profile();
        }

        let _ = app.emit("service-status", self.status());
    }
}

impl Drop for ServiceManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}
