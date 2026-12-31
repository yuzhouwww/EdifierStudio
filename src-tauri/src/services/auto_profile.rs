use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

use crate::config::AppConfig;
use crate::protocol::device::DeviceManager;

#[derive(Debug, Clone, Serialize)]
pub struct AutoProfileEvent {
    pub process_name: String,
    pub matched_rule_id: Option<String>,
    pub matched_rule_label: Option<String>,
}

pub fn run_loop(
    stop: Arc<AtomicBool>,
    device: Arc<Mutex<DeviceManager>>,
    config: Arc<Mutex<AppConfig>>,
    app: AppHandle,
) {
    let mut last_applied_rule: Option<String> = None;

    while !stop.load(Ordering::Relaxed) {
        if let Some(proc_name) = current_foreground_process() {
            let (matched_rule, eq_presets) = {
                let g = config.lock().unwrap();
                let rule = g
                    .auto_rules
                    .iter()
                    .find(|r| {
                        r.enabled
                            && !r.process_name.trim().is_empty()
                            && r.process_name.trim().eq_ignore_ascii_case(&proc_name)
                    })
                    .cloned();
                (rule, g.eq_presets.clone())
            };

            let matched_id = matched_rule.as_ref().map(|r| r.id.clone());
            if matched_id != last_applied_rule {
                if let Some(rule) = &matched_rule {
                    if let Ok(mut dev) = device.lock() {
                        if dev.is_connected() {
                            if let Some(preset_id) = &rule.eq_preset_id {
                                if let Some(preset) = eq_presets.iter().find(|p| &p.id == preset_id) {
                                    let _ = dev.apply_eq_bands(&preset.bands);
                                }
                            } else if let Some(mode_id) = rule.eq_mode_id {
                                let _ = dev.set_eq_mode(mode_id);
                            }

                            if let Some(light_mode) = rule.light_mode {
                                let rgb = rule.light_rgb.unwrap_or([255, 157, 28]);
                                let _ = dev.set_lighting(light_mode, rgb[0], rgb[1], rgb[2], 100, 0xFF);
                            }
                        }
                    }
                }

                let _ = app.emit(
                    "auto-profile-switched",
                    AutoProfileEvent {
                        process_name: proc_name,
                        matched_rule_id: matched_id.clone(),
                        matched_rule_label: matched_rule.map(|r| r.label),
                    },
                );
                last_applied_rule = matched_id;
            }
        }

        thread::sleep(Duration::from_millis(1200));
    }
}

#[cfg(target_os = "windows")]
fn current_foreground_process() -> Option<String> {
    use std::path::Path;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    }
}

#[cfg(target_os = "macos")]
fn current_foreground_process() -> Option<String> {
    crate::macos_native::frontmost_app_name()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn current_foreground_process() -> Option<String> {
    None
}
