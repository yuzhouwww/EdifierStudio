use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::protocol::profile::AcousticProfile;

pub const INCLUDE_FILENAME: &str = "edifier_studio.txt";
pub const APO_DOWNLOAD_URL: &str = "https://sourceforge.net/projects/equalizerapo/files/latest/download";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApoStatus {
    pub installed: bool,
    pub config_dir: Option<String>,
    pub hooked: bool,
    pub writable: bool,
    pub active_filter_count: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeqFilter {
    pub id: String,
    pub enabled: bool,
    pub filter_type: String, // "PK", "LSC", "HSC", "HPQ", "LPQ"
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopCorrectionConfig {
    pub enabled: bool,
    pub wall_distance: String, // "close" (<15cm), "medium" (15-40cm), "far" (>40cm)
    pub desk_placement: String, // "flat_desk", "angled_stand", "isolated_tall"
    pub desk_material: String,  // "wood", "glass_metal", "desk_mat"
    pub highpass_protection: bool,
    pub highpass_hz: f32,
}

impl Default for DesktopCorrectionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            wall_distance: "close".to_string(),
            desk_placement: "flat_desk".to_string(),
            desk_material: "wood".to_string(),
            highpass_protection: true,
            highpass_hz: 70.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DspConfig {
    pub target_endpoint: String,
    pub preamp_db: f32,
    pub auto_preamp: bool,
    pub desktop_correction: DesktopCorrectionConfig,
    pub virtual_bass: bool,
    pub virtual_bass_amount: f32, // 0.0 .. 1.0
    pub stereo_widener: bool,
    pub stereo_width: f32, // 0.0 .. 1.0
    pub vocal_clarity: bool,
    pub late_night_mode: bool,
    pub peq_enabled: bool,
    pub peq_bands: Vec<PeqFilter>,
}

impl Default for DspConfig {
    fn default() -> Self {
        Self {
            target_endpoint: "EDIFIER R20".to_string(),
            preamp_db: 0.0,
            auto_preamp: true,
            desktop_correction: DesktopCorrectionConfig::default(),
            virtual_bass: false,
            virtual_bass_amount: 0.45,
            stereo_widener: false,
            stereo_width: 0.35,
            vocal_clarity: false,
            late_night_mode: false,
            peq_enabled: false,
            peq_bands: vec![
                PeqFilter {
                    id: "peq_1".to_string(),
                    enabled: true,
                    filter_type: "LSC".to_string(),
                    freq_hz: 95.0,
                    gain_db: 1.5,
                    q: 0.71,
                },
                PeqFilter {
                    id: "peq_2".to_string(),
                    enabled: true,
                    filter_type: "PK".to_string(),
                    freq_hz: 185.0,
                    gain_db: -2.5,
                    q: 1.6,
                },
                PeqFilter {
                    id: "peq_3".to_string(),
                    enabled: true,
                    filter_type: "PK".to_string(),
                    freq_hz: 2800.0,
                    gain_db: 1.5,
                    q: 1.4,
                },
                PeqFilter {
                    id: "peq_4".to_string(),
                    enabled: true,
                    filter_type: "HSC".to_string(),
                    freq_hz: 10500.0,
                    gain_db: 1.5,
                    q: 0.71,
                },
            ],
        }
    }
}

#[cfg(target_os = "windows")]
fn read_registry_sz(subkey: &str, value_name: &str) -> Option<String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const HKEY_LOCAL_MACHINE: isize = -2147483646; // 0x80000002
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const RRF_RT_REG_EXPAND_SZ: u32 = 0x0000_0004;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let sub_w: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let val_w: Vec<u16> = std::ffi::OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut buf = [0u16; 512];
    let mut byte_len: u32 = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sub_w.as_ptr(),
            val_w.as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut byte_len,
        )
    };
    if rc != 0 || byte_len < 2 {
        return None;
    }
    let wchar_len = (byte_len as usize / 2).saturating_sub(1);
    let s = String::from_utf16_lossy(&buf[..wchar_len]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

pub fn find_apo_config_dir() -> Option<PathBuf> {
    // Equalizer APO is a Windows-only system audio engine (Audio Processing Object).
    #[cfg(not(target_os = "windows"))]
    {
        None
    }

    #[cfg(target_os = "windows")]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();

        // 1. Authoritative: Windows Registry keys written by official Equalizer APO installer
        for subkey in [r"SOFTWARE\EqualizerAPO", r"SOFTWARE\WOW6432Node\EqualizerAPO"] {
            if let Some(cfg_path) = read_registry_sz(subkey, "ConfigPath") {
                candidates.push(PathBuf::from(cfg_path));
            }
            if let Some(inst_path) = read_registry_sz(subkey, "InstallPath") {
                candidates.push(PathBuf::from(inst_path).join("config"));
            }
        }

        // 2. Portable / co-located alongside our executable (e.g., <dir>/apo/config)
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                candidates.push(exe_dir.join("apo").join("config"));
                if let Some(parent) = exe_dir.parent() {
                    candidates.push(parent.join("apo").join("config"));
                }
            }
        }

        // 3. Common standard install locations across C: and D:
        candidates.extend([
            PathBuf::from(r"C:\Program Files\EqualizerAPO\config"),
            PathBuf::from(r"C:\Program Files (x86)\EqualizerAPO\config"),
            PathBuf::from(r"D:\Program Files\EqualizerAPO\config"),
            PathBuf::from(r"D:\EqualizerAPO\config"),
        ]);

        for dir in candidates {
            if dir.is_dir() && dir.join("config.txt").exists() {
                return Some(dir);
            }
        }
        None
    }
}

/// Human-readable explanation returned when PC DSP is requested on a non-Windows platform.
pub const NON_WINDOWS_DSP_MESSAGE: &str =
    "Equalizer APO 仅支持 Windows；当前平台请到「音箱均衡器」把 6 段硬件 EQ 直接写入音箱芯片，关闭软件后依然生效。";

pub fn inspect_apo_status() -> ApoStatus {
    #[cfg(not(target_os = "windows"))]
    {
        return ApoStatus {
            installed: false,
            config_dir: None,
            hooked: false,
            writable: false,
            active_filter_count: 0,
            message: NON_WINDOWS_DSP_MESSAGE.to_string(),
        };
    }

    #[cfg(target_os = "windows")]
    {
    let Some(dir) = find_apo_config_dir() else {
        return ApoStatus {
            installed: false,
            config_dir: None,
            hooked: false,
            writable: false,
            active_filter_count: 0,
            message: "未检测到 Equalizer APO，请先下载安装。".to_string(),
        };
    };

    let main_cfg = dir.join("config.txt");
    let main_content = fs::read_to_string(&main_cfg).unwrap_or_default();
    let hooked = main_content
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case(&format!("Include: {INCLUDE_FILENAME}")));

    let studio_cfg = dir.join(INCLUDE_FILENAME);
    let active_filter_count = fs::read_to_string(&studio_cfg)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.trim_start().starts_with("Filter: ON"))
        .count();

    // Non-destructive writability probe on edifier_studio.txt (or dir if not yet created)
    let writable = if studio_cfg.exists() {
        fs::OpenOptions::new().append(true).open(&studio_cfg).is_ok()
    } else {
        let probe = dir.join(".edifier_studio_probe");
        let ok = fs::write(&probe, "").is_ok();
        let _ = fs::remove_file(&probe);
        ok
    };

    let message = if hooked && writable {
        "已关联并就绪，关闭软件后静态音效依然生效。".to_string()
    } else if hooked {
        "已关联，但缺少配置目录写入权限，请点击「一键关联配置」授权。".to_string()
    } else {
        "已检测到安装目录，点击「一键关联配置」即可接入。".to_string()
    };

    ApoStatus {
        installed: true,
        config_dir: Some(dir.to_string_lossy().to_string()),
        hooked,
        writable,
        active_filter_count,
        message,
    }
    }
}

/// Writes `edifier_studio.txt` and adds `Include: edifier_studio.txt` to `config.txt` directly.
pub fn hook_apo_files_direct(dir: &Path) -> std::io::Result<()> {
    let main_cfg = dir.join("config.txt");
    let studio_cfg = dir.join(INCLUDE_FILENAME);
    let include_line = format!("Include: {INCLUDE_FILENAME}");

    let existing = fs::read_to_string(&main_cfg).unwrap_or_default();
    let already_hooked = existing
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case(&include_line));

    if !studio_cfg.exists() {
        fs::write(&studio_cfg, "# Edifier Studio DSP Engine (Idle)\n")?;
    }
    if !already_hooked {
        // If this is a stock fresh Equalizer APO config.txt, comment out the factory demo lines
        // (`Preamp: -6 dB` and `Include: example.txt`) so they don't cut volume by 6 dB unexpectedly.
        let is_stock_demo = existing.contains("Include: example.txt")
            && existing.contains("Preamp: -6 dB")
            && existing.lines().count() <= 6;
        let mut updated = if is_stock_demo {
            existing
                .lines()
                .map(|l| {
                    let t = l.trim();
                    if t == "Preamp: -6 dB" || t == "Include: example.txt" {
                        format!("# (disabled by Edifier Studio) {l}")
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            existing
        };
        if !updated.ends_with('\n') && !updated.is_empty() {
            updated.push('\n');
        }
        updated.push_str("\n# Managed by Edifier Studio\n");
        updated.push_str(&include_line);
        updated.push('\n');
        fs::write(&main_cfg, updated)?;
    }
    Ok(())
}

/// Runs inside the elevated `--elevated-hook-apo <dir>` helper (no PowerShell, direct Win32 `icacls.exe`).
pub fn run_elevated_hook_helper(dir: &Path) -> Result<(), String> {
    hook_apo_files_direct(dir).map_err(|e| format!("写入 APO 配置失败: {e}"))?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let studio_cfg = dir.join(INCLUDE_FILENAME);
        let status = Command::new("icacls.exe")
            .args([
                studio_cfg.to_string_lossy().as_ref(),
                "/grant",
                "*S-1-5-32-545:(M)",
                "/Q",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("调用 icacls 失败: {e}"))?;
        if !status.success() {
            return Err("设置配置文件写入权限失败。".to_string());
        }
    }
    Ok(())
}

/// Safely mount `Include: edifier_studio.txt` in Equalizer APO's `config.txt` without erasing user's rules.
/// Falls back to native Win32 UAC elevation (our own binary `--elevated-hook-apo`) if needed — zero PowerShell.
pub fn hook_apo_config() -> Result<ApoStatus, String> {
    let dir = find_apo_config_dir().ok_or_else(|| {
        if cfg!(target_os = "windows") {
            "尚未安装 Equalizer APO，请先点击下载并安装 Equalizer APO。".to_string()
        } else {
            NON_WINDOWS_DSP_MESSAGE.to_string()
        }
    })?;

    if hook_apo_files_direct(&dir).is_err() {
        #[cfg(target_os = "windows")]
        {
            crate::win32_native::hook_apo_elevated(&dir)?;
        }
        #[cfg(not(target_os = "windows"))]
        {
            return Err("无法写入 Equalizer APO 配置目录，请检查文件权限。".to_string());
        }
    }

    Ok(inspect_apo_status())
}

/// Generate complete Equalizer APO filter config text from Edifier Studio's DSP settings.
/// Pure function so it is thoroughly unit-tested and previewable in the UI!
pub fn render_apo_config(
    dsp: &DspConfig,
    acoustic: &AcousticProfile,
    dsp_enabled: bool,
    loudness_volume: Option<(f32, f32, f32)>, // (current_vol 0..1, reference_vol, strength 0..1)
) -> String {
    if !dsp_enabled {
        return "# Edifier Studio PC DSP is currently OFF (Bypass)\n".to_string();
    }

    let mut lines: Vec<String> = Vec::new();
    let mut peak_boost_db: f32 = 0.0;

    lines.push("# ============================================================".to_string());
    lines.push("# Managed automatically by Edifier Studio — DO NOT EDIT MANUALLY".to_string());
    lines.push("# Persists natively inside Windows Audio Engine even after app exit.".to_string());
    lines.push("# ============================================================".to_string());

    let endpoint = if dsp.target_endpoint.trim().is_empty() {
        acoustic.windows_endpoint_hint.as_str()
    } else {
        dsp.target_endpoint.trim()
    };
    lines.push(format!("Device: {endpoint}"));
    lines.push(String::new());

    // Placeholder index for Preamp so we can compute exact headroom protection.
    let preamp_line_idx = lines.len();
    lines.push("Preamp: 0.0 dB".to_string());
    lines.push(String::new());

    // 1. Flagship Desktop & Wall Boundary Correction Wizard (KEF Connect / Genelec GLM inspired)
    if dsp.desktop_correction.enabled {
        lines.push("# --- 1. 桌面与贴墙声学补偿 ---".to_string());
        let dc = &dsp.desktop_correction;

        if dc.highpass_protection {
            let hp_hz = dc.highpass_hz.clamp(40.0, 120.0);
            lines.push(format!("Filter: ON HPQ Fc {hp_hz:.1} Hz Q 0.707"));
        }

        let wall_cut = match dc.wall_distance.as_str() {
            "close" => -3.5,
            "medium" => -1.8,
            _ => 0.0,
        };
        if wall_cut < -0.1 {
            lines.push(format!(
                "Filter: ON PK Fc {} Hz Gain {wall_cut:.1} dB Q 1.35",
                acoustic.wall_boundary_freq_hz
            ));
        }

        let mut desk_cut: f32 = match dc.desk_placement.as_str() {
            "flat_desk" => -3.2,
            "angled_stand" => -1.4,
            _ => 0.0,
        };
        if dc.desk_material == "glass_metal" {
            desk_cut -= 0.8;
        } else if dc.desk_material == "desk_mat" {
            desk_cut += 0.6;
        }
        if desk_cut < -0.1 {
            lines.push(format!(
                "Filter: ON PK Fc {} Hz Gain {desk_cut:.1} dB Q 1.75",
                acoustic.desk_bounce_freq_hz
            ));
        }

        // Subtle nearfield clarity & air recovery for 2.75" single full-range drivers
        if dc.desk_placement == "flat_desk" {
            lines.push(format!(
                "Filter: ON HSC Fc {} Hz Gain 1.2 dB Q 0.71",
                acoustic.air_shelf_freq_hz
            ));
            peak_boost_db += 1.2;
        }
        lines.push(String::new());
    }

    // 2. Psychoacoustic Virtual Bass (harmonic upper-bass illusion without woofer bottom-out)
    if dsp.virtual_bass && dsp.virtual_bass_amount > 0.01 {
        lines.push("# --- 2. 心理声学虚拟低音 ---".to_string());
        let amt = dsp.virtual_bass_amount.clamp(0.0, 1.0);
        let punch = 3.5 * amt;
        let harmonic = 2.0 * amt;
        lines.push(format!("Filter: ON HPQ Fc {:.1} Hz Q 0.707", (acoustic.low_freq_limit_hz as f32 - 5.0).max(55.0)));
        lines.push(format!("Filter: ON PK Fc 96 Hz Gain {punch:.2} dB Q 1.30"));
        lines.push(format!("Filter: ON PK Fc 165 Hz Gain {harmonic:.2} dB Q 1.80"));
        peak_boost_db += punch;
        lines.push(String::new());
    }

    // 3. Vocal Clarity / Dialog+
    if dsp.vocal_clarity {
        lines.push("# --- 3. 人声清晰度增强 (Dialog+) ---".to_string());
        lines.push("Filter: ON PK Fc 220 Hz Gain -2.0 dB Q 1.20".to_string());
        lines.push(format!(
            "Filter: ON PK Fc {} Hz Gain 3.0 dB Q 1.15",
            acoustic.vocal_clarity_freq_hz
        ));
        peak_boost_db += 3.0;
        lines.push(String::new());
    }

    // 4. Late-Night Mode (tame piercing peaks & wall-shaking rumble)
    if dsp.late_night_mode {
        lines.push("# --- 4. 深夜观影柔和模式 ---".to_string());
        lines.push("Filter: ON HPQ Fc 85 Hz Q 0.707".to_string());
        lines.push("Filter: ON PK Fc 2400 Hz Gain 2.0 dB Q 1.10".to_string());
        lines.push("Filter: ON HSC Fc 7500 Hz Gain -2.2 dB Q 0.71".to_string());
        peak_boost_db += 2.0;
        lines.push(String::new());
    }

    // 5. Unlimited Parametric EQ (PEQ)
    if dsp.peq_enabled {
        let active: Vec<&PeqFilter> = dsp.peq_bands.iter().filter(|b| b.enabled).collect();
        if !active.is_empty() {
            lines.push("# --- 5. 自定义参数均衡器 (PEQ) ---".to_string());
            let mut max_peq_gain: f32 = 0.0;
            for b in active {
                let ft = match b.filter_type.as_str() {
                    "PK" | "LSC" | "HSC" | "HPQ" | "LPQ" => b.filter_type.as_str(),
                    _ => "PK",
                };
                let fc = b.freq_hz.clamp(20.0, 20000.0);
                let q = b.q.clamp(0.1, 20.0);
                if ft == "HPQ" || ft == "LPQ" {
                    lines.push(format!("Filter: ON {ft} Fc {fc:.1} Hz Q {q:.3}"));
                } else {
                    let g = b.gain_db.clamp(-18.0, 18.0);
                    if g > max_peq_gain {
                        max_peq_gain = g;
                    }
                    lines.push(format!(
                        "Filter: ON {ft} Fc {fc:.1} Hz Gain {g:.2} dB Q {q:.3}"
                    ));
                }
            }
            peak_boost_db += max_peq_gain;
            lines.push(String::new());
        }
    }

    // 6. Dynamic Loudness (ISO-226 simplified low-volume ear sensitivity compensation)
    if let Some((vol, ref_vol, strength)) = loudness_volume {
        let deficit = (ref_vol.clamp(0.2, 1.0) - vol.clamp(0.0, 1.0)).max(0.0);
        let factor = (deficit / ref_vol.max(0.2)) * strength.clamp(0.0, 1.0);
        if factor > 0.03 {
            let bass_boost = (6.5 * factor).min(6.5);
            let treble_boost = (3.2 * factor).min(3.5);
            lines.push(format!(
                "# --- 6. 动态等响度补偿 (当前音量 {:.0}%) ---",
                vol * 100.0
            ));
            lines.push(format!(
                "Filter: ON LSC Fc 105 Hz Gain {bass_boost:.2} dB Q 0.65"
            ));
            lines.push(format!(
                "Filter: ON HSC Fc 9500 Hz Gain {treble_boost:.2} dB Q 0.70"
            ));
            peak_boost_db += bass_boost;
            lines.push(String::new());
        }
    }

    // 7. Stereo Widener (Mid/Side expansion matrix via Equalizer APO Copy)
    if dsp.stereo_widener && dsp.stereo_width > 0.01 {
        let w = dsp.stereo_width.clamp(0.0, 1.0) * 0.28; // safe musical width ceiling
        let main_gain = 1.0 / (1.0 + w);
        let cross_gain = w / (1.0 + w);
        lines.push("# --- 7. 近场立体声声场展宽 ---".to_string());
        lines.push(format!(
            "Copy: L={main_gain:.3}*L+-{cross_gain:.3}*R R={main_gain:.3}*R+-{cross_gain:.3}*L"
        ));
        lines.push(String::new());
    }

    let final_preamp = if dsp.auto_preamp {
        -(peak_boost_db + 0.5).max(0.0) + dsp.preamp_db
    } else {
        dsp.preamp_db
    };
    lines[preamp_line_idx] = format!("Preamp: {:.2} dB", final_preamp.clamp(-24.0, 6.0));

    lines.join("\n")
}

pub fn apply_apo_config(
    dsp: &DspConfig,
    acoustic: &AcousticProfile,
    dsp_enabled: bool,
    loudness_volume: Option<(f32, f32, f32)>,
) -> Result<String, String> {
    let rendered = render_apo_config(dsp, acoustic, dsp_enabled, loudness_volume);
    if let Some(dir) = find_apo_config_dir() {
        let target = dir.join(INCLUDE_FILENAME);
        // Atomic-style write so Equalizer APO hot-reloads cleanly in <10ms
        fs::write(&target, &rendered)
            .map_err(|e| format!("写入 {} 失败（可点击「一键关联配置」）: {e}", target.display()))?;
    }
    Ok(rendered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::profile::ProfileRegistry;

    #[test]
    fn renders_r20_acoustic_and_loudness_filters() {
        let reg = ProfileRegistry::load(PathBuf::from("none"));
        let r20 = reg.get("edifier_r20").unwrap();
        let mut dsp = DspConfig::default();
        dsp.virtual_bass = true;
        dsp.stereo_widener = true;
        dsp.peq_enabled = true;

        let out = render_apo_config(&dsp, &r20.acoustic_profile, true, Some((0.20, 0.70, 0.8)));
        assert!(out.contains("Device: EDIFIER R20"));
        assert!(out.contains("Filter: ON HPQ Fc 70.0 Hz"));
        assert!(out.contains("Filter: ON PK Fc 185 Hz"));
        assert!(out.contains("Copy: L="));
        assert!(out.contains("动态等响度补偿"));
        assert!(out.contains("Preamp: -"));
    }

    #[test]
    fn renders_clean_bypass_when_disabled() {
        let reg = ProfileRegistry::load(PathBuf::from("none"));
        let r20 = reg.get("edifier_r20").unwrap();
        let dsp = DspConfig::default();
        let out = render_apo_config(&dsp, &r20.acoustic_profile, false, None);
        assert!(out.contains("Bypass"));
        assert!(!out.contains("Filter: ON"));
    }
}
