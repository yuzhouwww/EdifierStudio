//! macOS "Now Playing" via the bundled `mediaremote-adapter` (BSD-3-Clause, see
//! `resources/mediaremote-adapter/LICENSE`).
//!
//! Since macOS 15.4 `mediaremoted` rejects now-playing queries from third-party apps that lack
//! Apple-private entitlements; direct `MediaRemote.framework` access returns nothing.
//! The adapter runs the bundled `MediaRemoteAdapter` framework inside Apple's `/usr/bin/perl`
//! process (reported as `com.apple.perl`), which is still granted access. It prints the current
//! now-playing metadata (including base64 cover art) as JSON.

#![cfg(target_os = "macos")]

use base64::Engine as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct AdapterTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub bundle_id: String,
    pub content_id: String,
    pub pid: Option<i32>,
    pub artwork: Option<Vec<u8>>,
}

fn resource_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            // `tauri_build` copies resources next to unbundled binaries (dev / cargo run).
            out.push(exe_dir.join("Resources").join("mediaremote-adapter"));
            out.push(
                exe_dir
                    .join("Resources")
                    .join("resources")
                    .join("mediaremote-adapter"),
            );
            // Bundled .app: Contents/MacOS/edifier-studio -> Contents/Resources/resources/mediaremote-adapter
            if let Some(contents) = exe_dir.parent() {
                out.push(
                    contents
                        .join("Resources")
                        .join("resources")
                        .join("mediaremote-adapter"),
                );
                out.push(contents.join("Resources").join("mediaremote-adapter"));
            }
        }
    }
    // `cargo run` / unit tests (unbundled): read straight from the source tree resources.
    out.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("mediaremote-adapter"),
    );
    out
}

fn valid_dir(dir: &PathBuf) -> bool {
    dir.join("mediaremote-adapter.pl").is_file()
        && dir
            .join("MediaRemoteAdapter.framework")
            .join("MediaRemoteAdapter")
            .is_file()
}

pub fn adapter_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| resource_candidates().into_iter().find(valid_dir))
        .as_ref()
}

pub fn is_available() -> bool {
    std::path::Path::new("/usr/bin/perl").is_file() && adapter_dir().is_some()
}

fn parse_track(v: &serde_json::Value) -> Option<AdapterTrack> {
    let title = v
        .get("title")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let artist = v
        .get("artist")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let album = v
        .get("album")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let playing = v.get("playing").and_then(|x| x.as_bool()).unwrap_or(false);
    let bundle_id = v
        .get("bundleIdentifier")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let content_id = v
        .get("contentItemIdentifier")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let pid = v
        .get("processIdentifier")
        .and_then(|x| x.as_i64())
        .map(|x| x as i32);
    let artwork = v
        .get("artworkData")
        .and_then(|x| x.as_str())
        .and_then(|b64| {
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64))
                .ok()
        });
    Some(AdapterTrack {
        title,
        artist,
        album,
        playing,
        bundle_id,
        content_id,
        pid,
        artwork,
    })
}

/// Queries the currently playing media through the bundled adapter.
/// `with_artwork = false` skips the (large) base64 cover payload for cheap polling.
pub fn fetch(with_artwork: bool) -> Result<Option<AdapterTrack>, String> {
    let dir = adapter_dir().ok_or_else(|| "未找到内置的 MediaRemote 适配器资源".to_string())?;
    let script = dir.join("mediaremote-adapter.pl");
    let framework = dir.join("MediaRemoteAdapter.framework");
    let mut cmd = Command::new("/usr/bin/perl");
    cmd.arg(&script).arg(&framework).arg("get");
    if !with_artwork {
        cmd.arg("--no-artwork");
    }
    let output = cmd
        .output()
        .map_err(|e| format!("无法启动 /usr/bin/perl: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr
            .lines()
            .rev()
            .map(|l| l.trim())
            .find(|l| !l.is_empty())
            .unwrap_or("");
        return Err(if msg.is_empty() {
            format!("适配器退出异常 ({:?})", output.status.code())
        } else {
            msg.to_string()
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(None);
    }
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|e| format!("播放信息 JSON 解析失败: {e}"))?;
    Ok(parse_track(&value))
}

/// Decodes cover art (JPEG/PNG/WebP/GIF/BMP) to a 32x32 thumbnail and extracts theme colors.
pub fn decode_artwork_colors(data: &[u8], sat_boost: f32) -> Option<([u8; 3], [u8; 3])> {
    let img = image::load_from_memory(data).ok()?;
    let small = img
        .resize_exact(32, 32, image::imageops::FilterType::Triangle)
        .to_rgba8();
    crate::services::media_color::extract_cover_theme_colors(small.as_raw(), sat_boost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adapter_payload_without_artwork() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"title":"Highs & Lows","artist":"Prinz, Gabriela Bee","playing":true,"bundleIdentifier":"dev.egoist.music","processIdentifier":70585}"#,
        )
        .unwrap();
        let t = parse_track(&v).unwrap();
        assert_eq!(t.title, "Highs & Lows");
        assert_eq!(t.bundle_id, "dev.egoist.music");
        assert_eq!(t.pid, Some(70585));
        assert!(t.playing);
        assert!(t.artwork.is_none());
    }

    #[test]
    fn rejects_payload_without_title_or_artist() {
        let v: serde_json::Value = serde_json::from_str(r#"{"playing":false}"#).unwrap();
        assert!(parse_track(&v).is_none());
    }
}
