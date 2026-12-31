use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

use crate::protocol::codec::EdifierPacket;
use crate::protocol::profile::{DeviceProfile, EqCapability, LightingCapability, ProfileRegistry, TransportConfig};
use crate::protocol::transport::{
    scan_usb_hid, BleGattTransportStub, DiscoveredDevice, Transport, UsbHidTransport,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EqBand {
    pub index: u8,
    pub freq_hz: u16,
    pub gain_db: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightModeState {
    pub mode_id: u8,
    pub rgb: [u8; 3],
    pub brightness: u8,
    pub speed: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightingState {
    pub active_mode: u8,
    pub modes: Vec<LightModeState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceSnapshot {
    pub connected: bool,
    pub profile: DeviceProfile,
    pub transport_name: String,
    pub device_name: String,
    pub firmware_version: String,
    pub mac_address: String,
    pub volume: u8,
    pub volume_max: u8,
    pub input_source: u8,
    pub eq_mode: u8,
    pub eq_bands: Vec<EqBand>,
    pub eq_diy_name: String,
    pub lighting: LightingState,
    pub channel_mode: u8,
    pub prompt_tone_enabled: bool,
    pub timed_shutdown_raw: u8,
    pub auto_power_off_raw: u8,
}

pub struct DeviceManager {
    pub registry: ProfileRegistry,
    active_profile: Option<DeviceProfile>,
    active_path: Option<String>,
    transport: Option<Box<dyn Transport>>,
    last_snapshot: Option<DeviceSnapshot>,
    realtime_err_streak: u32,
    last_realtime_reconnect: Instant,
    lighting_needs_reinit: bool,
}

impl DeviceManager {
    pub fn new(registry: ProfileRegistry) -> Self {
        Self {
            registry,
            active_profile: None,
            active_path: None,
            transport: None,
            last_snapshot: None,
            realtime_err_streak: 0,
            last_realtime_reconnect: Instant::now() - Duration::from_secs(10),
            lighting_needs_reinit: false,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.transport.is_some()
    }

    pub fn active_profile(&self) -> Option<&DeviceProfile> {
        self.active_profile.as_ref()
    }

    pub fn last_snapshot(&self) -> Option<&DeviceSnapshot> {
        self.last_snapshot.as_ref()
    }

    pub fn scan_devices(&self) -> Vec<DiscoveredDevice> {
        scan_usb_hid(&self.registry)
    }

    pub fn connect(&mut self, profile_id: Option<&str>) -> Result<DeviceSnapshot, String> {
        // Release any existing HID handle before opening a new one. macOS IOKit refuses a
        // second open of the same device with kIOReturnExclusiveAccess (0xE00002C5), which
        // is what "重新检测设备" hit when the old transport was still alive.
        let had_transport = self.transport.take().is_some();
        if had_transport {
            // Give IOHIDDeviceClose a moment to release the interface before re-opening it.
            std::thread::sleep(Duration::from_millis(60));
        }

        let discovered = self.scan_devices();
        let target = if let Some(pid) = profile_id {
            discovered.into_iter().find(|d| d.profile_id == pid)
        } else {
            discovered.into_iter().next()
        };

        let Some(dev) = target else {
            // If user explicitly picked a BLE profile, surface the reserved BLE message cleanly.
            if let Some(pid) = profile_id {
                if let Some(prof) = self.registry.get(pid) {
                    if matches!(prof.transport, TransportConfig::BleGatt { .. }) {
                        let _ = BleGattTransportStub::open(prof)?;
                    }
                }
            }
            return Err("未检测到已支持的漫步者 USB HID 设备，请确认音箱已通过 USB 连接电脑。".to_string());
        };

        let profile = self
            .registry
            .get(&dev.profile_id)
            .ok_or_else(|| format!("未找到设备配置档案: {}", dev.profile_id))?
            .clone();

        let transport: Box<dyn Transport> = match &profile.transport {
            TransportConfig::UsbHid { .. } => Box::new(UsbHidTransport::open(&dev.path, &profile)?),
            TransportConfig::BleGatt { .. } => Box::new(BleGattTransportStub::open(&profile)?),
        };

        self.active_profile = Some(profile);
        self.active_path = Some(dev.path);
        self.transport = Some(transport);
        self.realtime_err_streak = 0;
        self.lighting_needs_reinit = true;

        self.refresh_state()
    }

    pub fn disconnect(&mut self) {
        self.transport = None;
        self.active_path = None;
        self.last_snapshot = None;
    }

    /// Lightweight read-only heartbeat (`0x66` volume query, 2ms, zero flash wear)
    /// that keeps ONLY the R20 HID interface out of Windows USB Selective Suspend.
    pub fn ping(&mut self) -> Result<u8, String> {
        let (profile, transport) = self.ensure_transport()?;
        let cmd = profile.capabilities.volume.query_cmd;
        let pkt = transport.send_and_recv(cmd, &[], 220)?;
        let vol = if pkt.payload.len() >= 2 {
            pkt.payload[1]
        } else {
            0
        };
        if let Some(snap) = self.last_snapshot.as_mut() {
            if pkt.payload.len() >= 2 {
                snap.volume_max = pkt.payload[0];
                snap.volume = pkt.payload[1];
            }
        }
        Ok(vol)
    }

    /// Re-enumerates the HID path and reopens the handle cleanly (recovers after Windows sleep/wake).
    pub fn reconnect_transport(&mut self) -> Result<(), String> {
        let target_id = self.active_profile.as_ref().map(|p| p.id.clone());
        self.transport = None;
        let discovered = self.scan_devices();
        let dev = if let Some(pid) = target_id {
            discovered.into_iter().find(|d| d.profile_id == pid)
        } else {
            discovered.into_iter().next()
        }
        .ok_or_else(|| "未检测到已连接的漫步者 USB 设备".to_string())?;
        let profile = self
            .registry
            .get(&dev.profile_id)
            .ok_or_else(|| "未找到设备配置档案".to_string())?
            .clone();
        let t = UsbHidTransport::open(&dev.path, &profile)?;
        self.active_profile = Some(profile);
        self.active_path = Some(dev.path);
        self.transport = Some(Box::new(t));
        self.realtime_err_streak = 0;
        self.lighting_needs_reinit = true;
        Ok(())
    }

    /// Forces the next realtime RGB push to cleanly reopen the HID handle and run the R20 lighting wake handshake.
    pub fn reset_transport_for_reheal(&mut self) {
        self.transport = None;
        self.realtime_err_streak = 0;
        self.lighting_needs_reinit = true;
        self.last_realtime_reconnect = Instant::now() - Duration::from_secs(10);
    }

    fn ensure_transport(&mut self) -> Result<(&DeviceProfile, &mut Box<dyn Transport>), String> {
        // Auto-reconnect seamlessly if previously connected device was replugged.
        if self.transport.is_none() {
            if let Some(profile) = self.active_profile.clone() {
                let discovered = self.scan_devices();
                if let Some(dev) = discovered.into_iter().find(|d| d.profile_id == profile.id) {
                    if let Ok(t) = UsbHidTransport::open(&dev.path, &profile) {
                        self.active_path = Some(dev.path);
                        self.transport = Some(Box::new(t));
                    }
                }
            }
        }
        let profile = self
            .active_profile
            .as_ref()
            .ok_or_else(|| "尚未连接音箱设备".to_string())?;
        let transport = self
            .transport
            .as_mut()
            .ok_or_else(|| "音箱连接已断开，请点击重连".to_string())?;
        Ok((profile, transport))
    }

    fn probe_alive(&mut self, profile: &DeviceProfile) -> Result<(String, String, String, bool), String> {
        let transport = self
            .transport
            .as_mut()
            .ok_or_else(|| "传输通道未打开".to_string())?;

        let transport_name = transport.transport_name().to_string();
        let mut core_ack_count: usize = 0;

        // Standard Edifier read-only queries (0xC9 name, 0xC6 fw)
        let device_name = match transport.send_and_recv(0xC9, &[], 300) {
            Ok(p) => {
                core_ack_count += 1;
                let s = String::from_utf8_lossy(&p.payload).trim().to_string();
                if s.is_empty() {
                    profile.name.clone()
                } else {
                    s
                }
            }
            Err(_) => profile.name.clone(),
        };

        let firmware_version = match transport.send_and_recv(0xC6, &[], 300) {
            Ok(p) if p.payload.len() >= 3 => {
                core_ack_count += 1;
                format!("v{}.{}.{}", p.payload[0], p.payload[1], p.payload[2])
            }
            _ => "unknown".to_string(),
        };

        let alive = if core_ack_count > 0 {
            true
        } else if profile.capabilities.volume.supported {
            transport
                .send_and_recv(profile.capabilities.volume.query_cmd, &[], 300)
                .is_ok()
        } else {
            false
        };

        Ok((transport_name, device_name, firmware_version, alive))
    }

    pub fn refresh_state(&mut self) -> Result<DeviceSnapshot, String> {
        if self.active_profile.is_none() || self.transport.is_none() {
            let _ = self.reconnect_transport();
        }
        let profile = self
            .active_profile
            .clone()
            .ok_or_else(|| "尚未连接设备".to_string())?;

        let mut probe = self.probe_alive(&profile)?;
        if !probe.3 {
            // Auto-heal stale handle after speaker power-off/on or USB sleep before failing.
            if self.reconnect_transport().is_ok() {
                if let Ok(retried) = self.probe_alive(&profile) {
                    probe = retried;
                }
            }
        }
        let (transport_name, device_name, firmware_version, alive) = probe;

        // Fail honestly instead of faking a connected state if the R20 HID endpoint is stalled!
        if !alive {
            self.transport = None;
            self.last_snapshot = None;
            return Err(
                "已检测到音箱 USB 接口，但控制通道未响应。可尝试点击「重置音箱 USB」，或重新插拔 USB 线后再点击「重新连接」。"
                    .to_string(),
            );
        }

        let transport = self
            .transport
            .as_mut()
            .ok_or_else(|| "传输通道未打开".to_string())?;

        let mac_address = transport
            .send_and_recv(0xC8, &[], 250)
            .ok()
            .filter(|p| p.payload.len() >= 6)
            .map(|p| {
                p.payload[..6]
                    .iter()
                    .map(|b| format!("{b:02X}"))
                    .collect::<Vec<_>>()
                    .join(":")
            })
            .unwrap_or_else(|| "--:--:--:--:--:--".to_string());

        // Volume (0x66 -> [max, current])
        let (volume_max, volume) = if profile.capabilities.volume.supported {
            transport
                .send_and_recv(profile.capabilities.volume.query_cmd, &[], 250)
                .ok()
                .filter(|p| p.payload.len() >= 2)
                .map(|p| (p.payload[0], p.payload[1]))
                .unwrap_or((profile.capabilities.volume.max, profile.capabilities.volume.max))
        } else {
            (profile.capabilities.volume.max, 0)
        };

        // Input source (0x61 -> [table_id, source_id])
        let input_source = if profile.capabilities.input_sources.supported {
            transport
                .send_and_recv(profile.capabilities.input_sources.query_cmd, &[], 250)
                .ok()
                .and_then(|p| p.payload.last().copied())
                .unwrap_or(2)
        } else {
            0
        };

        // EQ mode (0xC3) + 6-band detail (0x43)
        let eq_mode = if profile.capabilities.eq.supported {
            transport
                .send_and_recv(profile.capabilities.eq.mode_query_cmd, &[], 250)
                .ok()
                .and_then(|p| p.payload.first().copied())
                .unwrap_or(0)
        } else {
            0
        };

        let (eq_bands, eq_diy_name) = if profile.capabilities.eq.supported {
            transport
                .send_and_recv(profile.capabilities.eq.detail_query_cmd, &[], 300)
                .ok()
                .map(|p| parse_eq_detail(&p.payload, &profile.capabilities.eq))
                .unwrap_or_else(|| (default_eq_bands(&profile.capabilities.eq), "DIY".to_string()))
        } else {
            (Vec::new(), String::new())
        };

        // Ambient lighting (0x6A)
        let lighting = if profile.capabilities.lighting.supported {
            transport
                .send_and_recv(profile.capabilities.lighting.query_cmd, &[], 300)
                .ok()
                .map(|p| parse_lighting_detail(&p.payload, &profile.capabilities.lighting))
                .unwrap_or_else(|| default_lighting_state(&profile.capabilities.lighting))
        } else {
            LightingState {
                active_mode: 0,
                modes: Vec::new(),
            }
        };

        // Channel swap (0xBB -> [table_id, mode])
        let channel_mode = if profile.capabilities.channel_swap.supported {
            transport
                .send_and_recv(profile.capabilities.channel_swap.query_cmd, &[], 250)
                .ok()
                .and_then(|p| p.payload.last().copied())
                .unwrap_or(2)
        } else {
            0
        };

        // Prompt tone (0x86 -> [table_id, enabled])
        let prompt_tone_enabled = if profile.capabilities.prompt_tone.supported {
            transport
                .send_and_recv(profile.capabilities.prompt_tone.query_cmd, &[], 250)
                .ok()
                .and_then(|p| p.payload.last().copied())
                .map(|v| v != 0)
                .unwrap_or(true)
        } else {
            false
        };

        // Timed shutdown (0xD0) & Auto power-off (0xD5)
        let timed_shutdown_raw = if profile.capabilities.timed_shutdown.supported {
            transport
                .send_and_recv(profile.capabilities.timed_shutdown.query_cmd, &[], 250)
                .ok()
                .and_then(|p| p.payload.first().copied())
                .unwrap_or(0)
        } else {
            0
        };

        let auto_power_off_raw = if profile.capabilities.auto_power_off.supported {
            transport
                .send_and_recv(profile.capabilities.auto_power_off.query_cmd, &[], 250)
                .ok()
                .and_then(|p| p.payload.first().copied())
                .unwrap_or(0)
        } else {
            0
        };

        let snapshot = DeviceSnapshot {
            connected: true,
            profile,
            transport_name,
            device_name,
            firmware_version,
            mac_address,
            volume,
            volume_max,
            input_source,
            eq_mode,
            eq_bands,
            eq_diy_name,
            lighting,
            channel_mode,
            prompt_tone_enabled,
            timed_shutdown_raw,
            auto_power_off_raw,
        };

        self.last_snapshot = Some(snapshot.clone());
        Ok(snapshot)
    }

    /// Universal command sender with automatic path rediscovery & retry across sleep/wake/replug.
    fn send_with_reconnect(
        &mut self,
        cmd: u8,
        payload: &[u8],
        timeout_ms: i32,
    ) -> Result<EdifierPacket, String> {
        if !self.is_connected() {
            self.reconnect_transport()?;
        }
        let first = {
            let (_, transport) = self.ensure_transport()?;
            transport.send_and_recv(cmd, payload, timeout_ms)
        };
        match first {
            Ok(pkt) => Ok(pkt),
            Err(first_err) => {
                if self.reconnect_transport().is_ok() {
                    let (_, transport) = self.ensure_transport()?;
                    transport
                        .send_and_recv(cmd, payload, timeout_ms)
                        .map_err(|_| first_err)
                } else {
                    Err(first_err)
                }
            }
        }
    }

    pub fn set_volume(&mut self, level: u8) -> Result<u8, String> {
        let (supported, max_vol, cmd) = {
            let (profile, _) = self.ensure_transport()?;
            (
                profile.capabilities.volume.supported,
                profile.capabilities.volume.max,
                profile.capabilities.volume.set_cmd,
            )
        };
        if !supported {
            return Err("当前设备不支持硬件音量控制".to_string());
        }
        let clamped = level.min(max_vol);
        let pkt = self.send_with_reconnect(cmd, &[clamped], 300)?;
        let actual = if pkt.payload.len() >= 2 {
            pkt.payload[1]
        } else {
            clamped
        };
        if let Some(snap) = self.last_snapshot.as_mut() {
            snap.volume = actual;
        }
        Ok(actual)
    }

    pub fn set_input_source(&mut self, source_id: u8) -> Result<(), String> {
        let (supported, query_cmd, set_cmd, table_id) = {
            let (profile, _) = self.ensure_transport()?;
            let cap = &profile.capabilities.input_sources;
            (cap.supported, cap.query_cmd, cap.set_cmd, cap.table_id)
        };
        if !supported {
            return Err("当前设备不支持输入源切换".to_string());
        }

        // Do not trust an ACK alone: some firmware accepts the command but ignores it when the
        // payload shape differs (documented 1-byte `[source_id]` vs table-prefixed `[04, source]`).
        // Send, read the input source back, and only report success once the speaker confirms it.
        let candidates: [Vec<u8>; 2] = [vec![source_id], vec![table_id, source_id]];
        let mut last_err = String::from("输入源切换失败");
        for payload in candidates {
            match self.send_with_reconnect(set_cmd, &payload, 300) {
                Ok(_) => {}
                Err(e) => {
                    last_err = e;
                    continue;
                }
            }
            std::thread::sleep(Duration::from_millis(150));
            match self.wait_for_input_source(query_cmd, source_id) {
                Ok(()) => {
                    if let Some(snap) = self.last_snapshot.as_mut() {
                        snap.input_source = source_id;
                    }
                    return Ok(());
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn query_input_source(&mut self, query_cmd: u8) -> Option<u8> {
        self.ensure_transport().ok()?;
        let transport = self.transport.as_mut()?;
        transport
            .send_and_recv(query_cmd, &[], 250)
            .ok()
            .and_then(|p| p.payload.last().copied())
    }

    /// Polls the input source briefly until the speaker reports `expected` (MCU applies routing
    /// asynchronously, so the first read-back can still show the previous source).
    fn wait_for_input_source(&mut self, query_cmd: u8, expected: u8) -> Result<(), String> {
        let mut last_seen: Option<u8> = None;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(150));
            }
            match self.query_input_source(query_cmd) {
                Some(cur) if cur == expected => return Ok(()),
                Some(cur) => last_seen = Some(cur),
                None => {}
            }
        }
        Err(match last_seen {
            Some(cur) => format!("音箱未确认输入源切换（当前仍为 {cur}）"),
            None => "切换后无法读取音箱输入源状态".to_string(),
        })
    }

    pub fn set_eq_mode(&mut self, mode_id: u8) -> Result<(), String> {
        let (supported, cmd) = {
            let (profile, _) = self.ensure_transport()?;
            (
                profile.capabilities.eq.supported,
                profile.capabilities.eq.mode_set_cmd,
            )
        };
        if !supported {
            return Err("当前设备不支持硬件 EQ".to_string());
        }
        let _ = self.send_with_reconnect(cmd, &[mode_id], 300)?;
        if let Some(snap) = self.last_snapshot.as_mut() {
            snap.eq_mode = mode_id;
        }
        Ok(())
    }

    pub fn set_eq_band(&mut self, band_index: u8, freq_hz: u16, gain_db: i8) -> Result<(), String> {
        let eq_cap = {
            let (profile, _) = self.ensure_transport()?;
            profile.capabilities.eq.clone()
        };
        if !eq_cap.supported {
            return Err("当前设备不支持硬件 EQ".to_string());
        }
        if band_index >= eq_cap.band_count {
            return Err(format!("频段索引越界: {band_index}"));
        }
        let freq = freq_hz.clamp(eq_cap.min_freq_hz, eq_cap.max_freq_hz);
        let gain = gain_db.clamp(eq_cap.min_gain_db, eq_cap.max_gain_db);
        let gain_raw = (gain as i16 + eq_cap.gain_offset as i16).clamp(0, 255) as u8;
        let payload = [
            band_index,
            ((freq >> 8) & 0xFF) as u8,
            (freq & 0xFF) as u8,
            gain_raw,
        ];
        let _ = self.send_with_reconnect(eq_cap.band_set_cmd, &payload, 300)?;
        if let Some(snap) = self.last_snapshot.as_mut() {
            if let Some(b) = snap.eq_bands.iter_mut().find(|b| b.index == band_index) {
                b.freq_hz = freq;
                b.gain_db = gain;
            }
        }
        Ok(())
    }

    pub fn apply_eq_bands(&mut self, bands: &[EqBand]) -> Result<(), String> {
        // Ensure DIY mode is active first (find preset with key "diy", fallback 3).
        let diy_id = self
            .active_profile
            .as_ref()
            .and_then(|p| p.capabilities.eq.presets.iter().find(|pr| pr.key == "diy"))
            .map(|pr| pr.id)
            .unwrap_or(3);
        let _ = self.set_eq_mode(diy_id);
        for band in bands {
            self.set_eq_band(band.index, band.freq_hz, band.gain_db)?;
        }
        Ok(())
    }

    pub fn set_lighting(
        &mut self,
        mode: u8,
        r: u8,
        g: u8,
        b: u8,
        brightness: u8,
        speed: u8,
    ) -> Result<(), String> {
        let cap = {
            let (profile, _) = self.ensure_transport()?;
            profile.capabilities.lighting.clone()
        };
        if !cap.supported {
            return Err("当前设备不支持氛围灯控制".to_string());
        }
        let payload = [cap.profile_id, mode, r, g, b, brightness, speed];
        let _ = self.send_with_reconnect(cap.set_cmd, &payload, 300)?;
        if let Some(snap) = self.last_snapshot.as_mut() {
            snap.lighting.active_mode = mode;
            if let Some(m) = snap.lighting.modes.iter_mut().find(|m| m.mode_id == mode) {
                m.rgb = [r, g, b];
                m.brightness = brightness;
                m.speed = speed;
            }
        }
        Ok(())
    }

    /// Ultra-low-latency RGB push (~2.2 ms RTT on R20) with throttled auto-reconnect self-healing
    /// and a reliable post-power-on `0x6A` + 250ms `0x6B` wake handshake so speaker power-off/on
    /// automatically restores lighting without manual clicks.
    /// Returns `Ok(true)` when a stale/disconnected handle was just automatically healed.
    pub fn push_realtime_rgb(&mut self, r: u8, g: u8, b: u8, brightness: u8) -> Result<bool, String> {
        let mut healed = false;

        if !self.is_connected() {
            if self.last_realtime_reconnect.elapsed() < Duration::from_millis(1500) {
                return Err("等待音箱重新上线...".to_string());
            }
            self.last_realtime_reconnect = Instant::now();
            self.reconnect_transport()?;
            healed = true;
        }

        let (query_cmd, cmd, payload) = {
            let (profile, _) = self.ensure_transport()?;
            let cap = &profile.capabilities.lighting;
            if !cap.supported || cap.realtime_rgb_mode == 0 {
                return Err("当前设备不支持实时 RGB 推色".to_string());
            }
            let bright = brightness.min(cap.max_brightness);
            (
                cap.query_cmd,
                cap.set_cmd,
                [cap.profile_id, cap.realtime_rgb_mode, r, g, b, bright, 0xFF],
            )
        };

        // Right after power-on or reconnect, verify the R20 MCU lighting subsystem is booted (0x6A)
        // and send 0x6B with a generous 250ms timeout so mode 0x04 reliably takes over LED control.
        if healed || self.lighting_needs_reinit {
            let wake_res: Result<(), String> = match self.ensure_transport() {
                Ok((_, transport)) => transport
                    .send_and_recv(query_cmd, &[], 250)
                    .and_then(|_| transport.send_and_recv(cmd, &payload, 250))
                    .map(|_| ()),
                Err(e) => Err(e),
            };
            match wake_res {
                Ok(()) => {
                    self.lighting_needs_reinit = false;
                    self.realtime_err_streak = 0;
                    return Ok(true);
                }
                Err(e) => {
                    // MCU is likely still mid-boot or powered off -> drop handle cleanly and retry next tick.
                    self.transport = None;
                    self.lighting_needs_reinit = true;
                    return Err(e);
                }
            }
        }

        let first = {
            let (_, transport) = self.ensure_transport()?;
            transport.send_only(cmd, &payload)
        };

        match first {
            Ok(()) => {
                self.realtime_err_streak = 0;
                Ok(false)
            }
            Err(e) => {
                self.realtime_err_streak += 1;
                if self.realtime_err_streak >= 2
                    && self.last_realtime_reconnect.elapsed() >= Duration::from_millis(1500)
                {
                    self.last_realtime_reconnect = Instant::now();
                    if self.reconnect_transport().is_ok() {
                        let retry: Result<(), String> = match self.ensure_transport() {
                            Ok((_, transport)) => transport
                                .send_and_recv(query_cmd, &[], 250)
                                .and_then(|_| transport.send_and_recv(cmd, &payload, 250))
                                .map(|_| ()),
                            Err(e) => Err(e),
                        };
                        if retry.is_ok() {
                            self.lighting_needs_reinit = false;
                            self.realtime_err_streak = 0;
                            return Ok(true);
                        }
                    }
                    // Drop the dead handle cleanly so future probes use scan_usb_hid() instead of poking a stale handle.
                    self.transport = None;
                    self.lighting_needs_reinit = true;
                }
                Err(e)
            }
        }
    }

    pub fn set_channel_swap(&mut self, option_id: u8) -> Result<(), String> {
        let cap = {
            let (profile, _) = self.ensure_transport()?;
            profile.capabilities.channel_swap.clone()
        };
        if !cap.supported {
            return Err("当前设备不支持左右声道互换".to_string());
        }
        // Live-verified on R20: 0xBC takes 2 bytes [table_id(0x04), option_id(0x01|0x02)].
        let _ = self.send_with_reconnect(cap.set_cmd, &[cap.table_id, option_id], 300)?;
        if let Some(snap) = self.last_snapshot.as_mut() {
            snap.channel_mode = option_id;
        }
        Ok(())
    }

    pub fn set_prompt_tone(&mut self, enabled: bool) -> Result<(), String> {
        let (supported, query_cmd, set_cmd, table_id) = {
            let (profile, _) = self.ensure_transport()?;
            let cap = &profile.capabilities.prompt_tone;
            (cap.supported, cap.query_cmd, cap.set_cmd, cap.table_id)
        };
        if !supported {
            return Err("当前设备不支持提示音设置".to_string());
        }
        let val = if enabled { 0x01 } else { 0x00 };

        // Probe-verified on R20: 0x87 takes 3 bytes [table_id(0x02), field(0x01), enabled].
        // A 2-byte payload is echoed back by the MCU but never applied (silent no-op), and the
        // 0x86 read-back still shows the old state — so always verify after writing.
        let candidates: [Vec<u8>; 2] = [vec![table_id, 0x01, val], vec![table_id, val]];
        let mut last_err = String::from("蓝牙连接提示音设置失败");
        for payload in candidates {
            match self.send_with_reconnect(set_cmd, &payload, 300) {
                Ok(_) => {}
                Err(e) => {
                    last_err = e;
                    continue;
                }
            }
            std::thread::sleep(Duration::from_millis(120));
            match self.wait_for_prompt_tone(query_cmd, enabled) {
                Ok(()) => {
                    if let Some(snap) = self.last_snapshot.as_mut() {
                        snap.prompt_tone_enabled = enabled;
                    }
                    return Ok(());
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn query_prompt_tone(&mut self, query_cmd: u8) -> Option<bool> {
        self.ensure_transport().ok()?;
        let transport = self.transport.as_mut()?;
        transport
            .send_and_recv(query_cmd, &[], 250)
            .ok()
            .and_then(|p| p.payload.last().copied())
            .map(|v| v != 0)
    }

    fn wait_for_prompt_tone(&mut self, query_cmd: u8, expected: bool) -> Result<(), String> {
        let mut last_seen: Option<bool> = None;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(120));
            }
            match self.query_prompt_tone(query_cmd) {
                Some(cur) if cur == expected => return Ok(()),
                Some(cur) => last_seen = Some(cur),
                None => {}
            }
        }
        Err(match last_seen {
            Some(cur) => format!(
                "音箱未确认提示音切换（当前仍为{}）",
                if cur { "开启" } else { "关闭" }
            ),
            None => "切换后无法读取音箱提示音状态".to_string(),
        })
    }

    pub fn set_timed_shutdown(&mut self, minutes: u8) -> Result<(), String> {
        let cap = {
            let (profile, _) = self.ensure_transport()?;
            profile.capabilities.timed_shutdown.clone()
        };
        if !cap.supported {
            return Err("当前设备不支持定时关机".to_string());
        }
        if minutes == 0 {
            let _ = self.send_with_reconnect(cap.cancel_cmd, &[], 300)?;
        } else {
            let _ = self.send_with_reconnect(cap.set_cmd, &[minutes], 300)?;
        }
        if let Some(snap) = self.last_snapshot.as_mut() {
            snap.timed_shutdown_raw = minutes;
        }
        Ok(())
    }
}

pub fn default_eq_bands(cap: &EqCapability) -> Vec<EqBand> {
    cap.default_freqs_hz
        .iter()
        .enumerate()
        .map(|(i, &freq)| EqBand {
            index: i as u8,
            freq_hz: freq,
            gain_db: 0,
        })
        .collect()
}

pub fn parse_eq_detail(payload: &[u8], cap: &EqCapability) -> (Vec<EqBand>, String) {
    // Verified R20 0x43 format: [type(0x02), count(0x06), (idx, freq_hi, freq_lo, gain_raw) * count, 4B id, UTF-8 name...]
    if payload.len() < 2 {
        return (default_eq_bands(cap), "DIY".to_string());
    }
    let count = payload[1] as usize;
    let mut bands = Vec::with_capacity(count);
    let mut cursor = 2usize;
    for _ in 0..count {
        if cursor + 4 > payload.len() {
            break;
        }
        let index = payload[cursor];
        let freq_hz = ((payload[cursor + 1] as u16) << 8) | (payload[cursor + 2] as u16);
        let gain_raw = payload[cursor + 3];
        let gain_db = (gain_raw as i16 - cap.gain_offset as i16)
            .clamp(cap.min_gain_db as i16, cap.max_gain_db as i16) as i8;
        bands.push(EqBand {
            index,
            freq_hz,
            gain_db,
        });
        cursor += 4;
    }

    let name = if cursor + 4 < payload.len() {
        String::from_utf8_lossy(&payload[cursor + 4..])
            .trim()
            .to_string()
    } else {
        "DIY".to_string()
    };

    if bands.is_empty() {
        (default_eq_bands(cap), name)
    } else {
        (bands, name)
    }
}

pub fn default_lighting_state(cap: &LightingCapability) -> LightingState {
    LightingState {
        active_mode: 1,
        modes: cap
            .modes
            .iter()
            .map(|m| LightModeState {
                mode_id: m.id,
                rgb: m.default_rgb,
                brightness: if m.supports_brightness { 100 } else { 0xFF },
                speed: if m.supports_speed { 8 } else { 0xFF },
            })
            .collect(),
    }
}

pub fn parse_lighting_detail(payload: &[u8], cap: &LightingCapability) -> LightingState {
    // Verified R20 0x6A format: [profile_id(0x16), active_mode, (mode_id, p1, p2, p3, brightness, speed) * N]
    if payload.len() < 2 {
        return default_lighting_state(cap);
    }
    let active_mode = payload[1];
    let mut modes = Vec::new();
    let mut cursor = 2usize;
    while cursor + 6 <= payload.len() {
        modes.push(LightModeState {
            mode_id: payload[cursor],
            rgb: [payload[cursor + 1], payload[cursor + 2], payload[cursor + 3]],
            brightness: payload[cursor + 4],
            speed: payload[cursor + 5],
        });
        cursor += 6;
    }
    if modes.is_empty() {
        default_lighting_state(cap)
    } else {
        LightingState { active_mode, modes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parses_real_r20_eq_payload() {
        let reg = ProfileRegistry::load(PathBuf::from("none"));
        let r20 = reg.get("edifier_r20").unwrap();
        let raw: [u8; 36] = [
            0x02, 0x06,
            0x00, 0x00, 0x3E, 0x06,
            0x01, 0x00, 0xFA, 0x06,
            0x02, 0x03, 0xE8, 0x06,
            0x03, 0x0F, 0xA0, 0x06,
            0x04, 0x1F, 0x40, 0x06,
            0x05, 0x3E, 0x80, 0x06,
            0x6A, 0x2D, 0x36, 0xC9,
            0xE9, 0x9F, 0xB3, 0xE6, 0x95, 0x88,
        ];
        let (bands, name) = parse_eq_detail(&raw, &r20.capabilities.eq);
        assert_eq!(bands.len(), 6);
        assert_eq!(bands[0], EqBand { index: 0, freq_hz: 62, gain_db: 0 });
        assert_eq!(bands[2], EqBand { index: 2, freq_hz: 1000, gain_db: 0 });
        assert_eq!(bands[5], EqBand { index: 5, freq_hz: 16000, gain_db: 0 });
        assert_eq!(name, "音效");
    }

    #[test]
    fn parses_real_r20_lighting_payload() {
        let reg = ProfileRegistry::load(PathBuf::from("none"));
        let r20 = reg.get("edifier_r20").unwrap();
        let raw: [u8; 44] = [
            0x16, 0x01,
            0x01, 0x01, 0x00, 0x00, 0x64, 0x08,
            0x02, 0x77, 0xFF, 0xA2, 0xFF, 0xFF,
            0x03, 0x01, 0x00, 0x00, 0xFF, 0x08,
            0x04, 0xFF, 0x9D, 0x1C, 0x64, 0xFF,
            0x05, 0xBE, 0x82, 0x28, 0xFF, 0xFF,
            0x06, 0xE6, 0xE6, 0xFF, 0xFF, 0x08,
            0x07, 0x00, 0x00, 0x01, 0xFF, 0xFF,
        ];
        let state = parse_lighting_detail(&raw, &r20.capabilities.lighting);
        assert_eq!(state.active_mode, 1);
        assert_eq!(state.modes.len(), 7);
        assert_eq!(state.modes[3].mode_id, 4);
        assert_eq!(state.modes[3].rgb, [0xFF, 0x9D, 0x1C]);
        assert_eq!(state.modes[3].brightness, 100);
    }
}
