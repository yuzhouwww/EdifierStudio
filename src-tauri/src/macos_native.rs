//! macOS native helpers (NSWorkspace / NSRunningApplication).
//! - Foreground application lookup for the auto-profile switcher.
//! - Resolving a process id obtained from MediaRemote into display name / app id.

#![cfg(target_os = "macos")]

use objc2_app_kit::{NSRunningApplication, NSWorkspace};

/// Best-effort process/executable name of a running application (e.g. `Spotify`, `Music`).
fn app_process_name(app: &NSRunningApplication) -> Option<String> {
    if let Some(url) = app.executableURL() {
        if let Some(name) = url.lastPathComponent() {
            let s = name.to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    app.localizedName()
        .map(|n| n.to_string())
        .filter(|s| !s.is_empty())
}

/// Executable name of the frontmost application (matches the Windows `process_name` semantics).
pub fn frontmost_app_name() -> Option<String> {
    let workspace = NSWorkspace::sharedWorkspace();
    let app = workspace.frontmostApplication()?;
    app_process_name(&app)
}

/// Resolves a running process into `(display_name, app_id)`.
/// `app_id` prefers the executable file name so rules typed as `Spotify` keep working,
/// falling back to the bundle identifier.
pub fn app_info_for_pid(pid: i32) -> Option<(String, String)> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    let localized = app
        .localizedName()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let bundle_id = app
        .bundleIdentifier()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let exec_name = app_process_name(&app);

    let app_id = exec_name.clone().or_else(|| bundle_id.clone())?;
    let display = localized.or(bundle_id).unwrap_or_else(|| app_id.clone());
    Some((display, app_id))
}
