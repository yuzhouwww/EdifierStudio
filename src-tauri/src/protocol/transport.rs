use hidapi::HidApi;
use serde::{Deserialize, Serialize};

use crate::protocol::codec::{EdifierCodec, EdifierPacket};
use crate::protocol::profile::{DeviceProfile, ProfileRegistry, TransportConfig};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub profile_id: String,
    pub name: String,
    pub series: String,
    pub transport_kind: String,
    pub path: String,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub verified: bool,
}

/// Extensible transport abstraction: USB HID is implemented today, BLE GATT is reserved
/// for future wireless Edifier models (M60 / M90 / MR3 / S880DB MKII).
pub trait Transport: Send {
    fn send_and_recv(
        &mut self,
        cmd: u8,
        payload: &[u8],
        timeout_ms: i32,
    ) -> Result<EdifierPacket, String>;

    fn send_only(&mut self, cmd: u8, payload: &[u8]) -> Result<(), String>;

    fn transport_name(&self) -> &'static str;
}

pub fn scan_usb_hid(registry: &ProfileRegistry) -> Vec<DiscoveredDevice> {
    let Ok(api) = HidApi::new() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for info in api.device_list() {
        if let Some(profile) = registry.match_usb_hid(
            info.vendor_id(),
            info.product_id(),
            info.usage_page(),
            info.usage(),
        ) {
            let path = info.path().to_string_lossy().to_string();
            found.push(DiscoveredDevice {
                profile_id: profile.id.clone(),
                name: info
                    .product_string()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| profile.name.clone()),
                series: profile.series.clone(),
                transport_kind: "usb_hid".to_string(),
                path,
                vid: Some(info.vendor_id()),
                pid: Some(info.product_id()),
                verified: profile.verified,
            });
        }
    }
    found
}

/// Minimum MCU pacing gap for commands that commit to flash / DSP vs fast queries.
fn command_pacing_ms(cmd: u8) -> u64 {
    match cmd {
        0x44 | 0xC4 | 0x62 | 0xBC | 0x87 | 0xD1 | 0xD2 | 0xD6 => 32,
        0x6B => 22,
        _ => 15,
    }
}

/// True for unsolicited status pushes (`CC EC ...`) the R20 MCU may emit while idle.
/// They are not replies to any request and must never be matched to a pending query.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn is_unsolicited_push(codec: &EdifierCodec, data: &[u8]) -> bool {
    let frame = match codec.rx_report_id {
        Some(rid) => match data.first() {
            Some(&b) if b == rid => &data[1..],
            _ => return false,
        },
        None => data,
    };
    frame.len() >= 2 && frame[0] == 0xCC && frame[1] == codec.rx_magic[1]
}

// ======================= Windows Native Clean Overlapped HID Transport =======================
// Replaces hidapi's Windows hid_write/hid_read_timeout (which suffers from dangling read_timeout(0)
// overlapped IRPs and CancelIo races causing ERROR_IO_PENDING 0x3E5 lockups on Edifier MCU).

#[cfg(target_os = "windows")]
mod win32_hid {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::thread;
    use std::time::{Duration, Instant};

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const ERROR_IO_PENDING: u32 = 997;
    const WAIT_OBJECT_0: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: Handle,
    }

    impl Default for Overlapped {
        fn default() -> Self {
            Self {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: std::ptr::null_mut(),
            }
        }
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *mut c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: Handle,
        ) -> Handle;
        fn ReadFile(
            h_file: Handle,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
        fn WriteFile(
            h_file: Handle,
            lp_buffer: *const u8,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
        fn GetOverlappedResult(
            h_file: Handle,
            lp_overlapped: *mut Overlapped,
            lp_number_of_bytes_transferred: *mut u32,
            b_wait: i32,
        ) -> i32;
        fn CancelIoEx(h_file: Handle, lp_overlapped: *mut Overlapped) -> i32;
        fn CreateEventW(
            lp_event_attributes: *mut c_void,
            b_manual_reset: i32,
            b_initial_state: i32,
            lp_name: *const u16,
        ) -> Handle;
        fn ResetEvent(h_event: Handle) -> i32;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    #[link(name = "hid")]
    extern "system" {
        fn HidD_FlushQueue(hid_device_object: Handle) -> u8;
    }

    pub struct UsbHidTransport {
        path: String,
        handle: Handle,
        ev_read: Handle,
        ev_write: Handle,
        codec: EdifierCodec,
        last_tx: Instant,
        min_next_gap_ms: u64,
    }

    // SAFETY: Handle and Win32 events are exclusively owned by this struct and only accessed under Mutex.
    unsafe impl Send for UsbHidTransport {}

    impl UsbHidTransport {
        fn open_raw_handle(path: &str) -> Result<Handle, String> {
            let wide: Vec<u16> = std::ffi::OsStr::new(path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let h = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                let err = unsafe { GetLastError() };
                return Err(format!("无法打开 HID 设备句柄 (Win32 错误 {err})"));
            }
            unsafe {
                let _ = HidD_FlushQueue(h);
            }
            Ok(h)
        }

        pub fn open(path: &str, profile: &DeviceProfile) -> Result<Self, String> {
            let handle = Self::open_raw_handle(path)?;
            let ev_read = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            let ev_write = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            if ev_read.is_null() || ev_write.is_null() {
                unsafe {
                    if !ev_read.is_null() {
                        CloseHandle(ev_read);
                    }
                    if !ev_write.is_null() {
                        CloseHandle(ev_write);
                    }
                    CloseHandle(handle);
                }
                return Err("创建 Win32 重叠事件句柄失败".to_string());
            }

            Ok(Self {
                path: path.to_string(),
                handle,
                ev_read,
                ev_write,
                codec: profile.transport.build_codec(),
                last_tx: Instant::now() - Duration::from_secs(1),
                min_next_gap_ms: 0,
            })
        }

        fn reopen(&mut self) -> Result<(), String> {
            if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
                unsafe {
                    CancelIoEx(self.handle, std::ptr::null_mut());
                    CloseHandle(self.handle);
                }
                self.handle = INVALID_HANDLE_VALUE;
            }
            thread::sleep(Duration::from_millis(50));
            self.handle = Self::open_raw_handle(&self.path)?;
            Ok(())
        }

        fn pace(&mut self, cmd: u8) {
            let elapsed = self.last_tx.elapsed();
            let required = Duration::from_millis(self.min_next_gap_ms);
            if elapsed < required {
                thread::sleep(required - elapsed);
            }
            self.last_tx = Instant::now();
            self.min_next_gap_ms = command_pacing_ms(cmd);
        }

        /// Executes one clean overlapped Read-then-Write transaction with zero dangling IRPs.
        fn exchange_once(
            &mut self,
            cmd: u8,
            payload: &[u8],
            read_timeout_ms: u32,
        ) -> Result<EdifierPacket, String> {
            if self.handle == INVALID_HANDLE_VALUE || self.handle.is_null() {
                return Err("HID 句柄已关闭".to_string());
            }

            self.pace(cmd);
            let frame = self.codec.encode_hid(cmd, payload);
            let mut rx_buf = vec![0u8; self.codec.report_len];

            unsafe {
                let _ = HidD_FlushQueue(self.handle);
                ResetEvent(self.ev_read);
                ResetEvent(self.ev_write);

                // 1. Queue overlapped ReadFile BEFORE WriteFile so the 2ms reply is never missed.
                let mut ol_read = Overlapped {
                    h_event: self.ev_read,
                    ..Default::default()
                };
                let mut bytes_read: u32 = 0;
                let r_ok = ReadFile(
                    self.handle,
                    rx_buf.as_mut_ptr(),
                    rx_buf.len() as u32,
                    &mut bytes_read,
                    &mut ol_read,
                );
                let r_err = if r_ok == 0 { GetLastError() } else { 0 };
                let read_pending = r_ok == 0 && r_err == ERROR_IO_PENDING;
                if r_ok == 0 && !read_pending {
                    return Err(format!("HID 读取排队失败 (0x{cmd:02X}, Win32={r_err})"));
                }

                // 2. Execute overlapped WriteFile with bounded 500ms wait and clean CancelIoEx on timeout.
                let mut ol_write = Overlapped {
                    h_event: self.ev_write,
                    ..Default::default()
                };
                let mut bytes_written: u32 = 0;
                let w_ok = WriteFile(
                    self.handle,
                    frame.as_ptr(),
                    frame.len() as u32,
                    &mut bytes_written,
                    &mut ol_write,
                );
                if w_ok == 0 {
                    let w_err = GetLastError();
                    if w_err == ERROR_IO_PENDING {
                        let wr = WaitForSingleObject(self.ev_write, 500);
                        if wr != WAIT_OBJECT_0 {
                            CancelIoEx(self.handle, &mut ol_write);
                            if read_pending {
                                CancelIoEx(self.handle, &mut ol_read);
                                let mut dummy = 0u32;
                                GetOverlappedResult(self.handle, &mut ol_read, &mut dummy, 1);
                            }
                            let mut dummy_w = 0u32;
                            GetOverlappedResult(self.handle, &mut ol_write, &mut dummy_w, 1);
                            return Err(format!(
                                "HID 写入超时 (0x{cmd:02X})：音箱 USB HID 端点无响应，若持续报错请拔插一次 USB 线"
                            ));
                        }
                        if GetOverlappedResult(self.handle, &mut ol_write, &mut bytes_written, 0) == 0
                        {
                            let e = GetLastError();
                            if read_pending {
                                CancelIoEx(self.handle, &mut ol_read);
                                let mut dummy = 0u32;
                                GetOverlappedResult(self.handle, &mut ol_read, &mut dummy, 1);
                            }
                            return Err(format!("HID 写入结果失败 (0x{cmd:02X}, Win32={e})"));
                        }
                    } else {
                        if read_pending {
                            CancelIoEx(self.handle, &mut ol_read);
                            let mut dummy = 0u32;
                            GetOverlappedResult(self.handle, &mut ol_read, &mut dummy, 1);
                        }
                        return Err(format!("HID 写入失败 (0x{cmd:02X}, Win32={w_err})"));
                    }
                }

                // 3. Wait for the queued ReadFile to complete.
                if read_pending {
                    let rr = WaitForSingleObject(self.ev_read, read_timeout_ms);
                    if rr != WAIT_OBJECT_0 {
                        CancelIoEx(self.handle, &mut ol_read);
                        let mut dummy = 0u32;
                        GetOverlappedResult(self.handle, &mut ol_read, &mut dummy, 1);
                        return Err(format!("设备响应超时 (0x{cmd:02X})"));
                    }
                    if GetOverlappedResult(self.handle, &mut ol_read, &mut bytes_read, 0) == 0 {
                        let e = GetLastError();
                        return Err(format!("HID 读取结果失败 (0x{cmd:02X}, Win32={e})"));
                    }
                }

                let len = (bytes_read as usize).min(rx_buf.len());
                self.codec
                    .decode_hid(&rx_buf[..len])
                    .map_err(|e| format!("响应帧解析失败 (0x{cmd:02X}): {e}"))
            }
        }
    }

    impl Drop for UsbHidTransport {
        fn drop(&mut self) {
            unsafe {
                if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
                    CancelIoEx(self.handle, std::ptr::null_mut());
                    CloseHandle(self.handle);
                }
                if !self.ev_read.is_null() {
                    CloseHandle(self.ev_read);
                }
                if !self.ev_write.is_null() {
                    CloseHandle(self.ev_write);
                }
            }
        }
    }

    impl Transport for UsbHidTransport {
        fn send_and_recv(
            &mut self,
            cmd: u8,
            payload: &[u8],
            timeout_ms: i32,
        ) -> Result<EdifierPacket, String> {
            let timeout = timeout_ms.max(80) as u32;
            match self.exchange_once(cmd, payload, timeout) {
                Ok(pkt) => Ok(pkt),
                Err(first_err) => {
                    // Self-heal once by cleanly reopening the Win32 HID handle.
                    if self.reopen().is_ok() {
                        self.exchange_once(cmd, payload, timeout)
                            .map_err(|_| first_err)
                    } else {
                        Err(first_err)
                    }
                }
            }
        }

        fn send_only(&mut self, cmd: u8, payload: &[u8]) -> Result<(), String> {
            // Even for high-rate RGB streaming, cleanly wait for the ~2ms ACK (up to 60ms)
            // so the R20 HID queue NEVER overflows or stalls!
            self.exchange_once(cmd, payload, 60).map(|_| ())
        }

        fn transport_name(&self) -> &'static str {
            "USB HID (Win32)"
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod fallback_hid {
    use super::*;
    use hidapi::HidDevice;
    use std::ffi::CString;
    use std::thread;
    use std::time::{Duration, Instant};

    use std::sync::OnceLock;

    /// Set `EDIFIER_DEBUG_HID=1` to log raw HID exchange summaries to stderr (troubleshooting).
    fn debug_hid_enabled() -> bool {
        static FLAG: OnceLock<bool> = OnceLock::new();
        *FLAG.get_or_init(|| std::env::var("EDIFIER_DEBUG_HID").map(|v| v == "1").unwrap_or(false))
    }

    pub struct UsbHidTransport {
        device: HidDevice,
        codec: EdifierCodec,
        last_tx: Instant,
        min_next_gap_ms: u64,
    }

    impl UsbHidTransport {
        pub fn open(path: &str, profile: &DeviceProfile) -> Result<Self, String> {
            let api = HidApi::new().map_err(|e| format!("HID 初始化失败: {e}"))?;
            let cpath = CString::new(path).map_err(|e| format!("无效 HID 路径: {e}"))?;
            let device = api
                .open_path(cpath.as_c_str())
                .map_err(|e| format!("无法打开 HID 设备 ({path}): {e}"))?;
            Ok(Self {
                device,
                codec: profile.transport.build_codec(),
                last_tx: Instant::now() - Duration::from_secs(1),
                min_next_gap_ms: 0,
            })
        }

        /// Same MCU pacing as the Windows transport so rapid refresh sequences never overrun the speaker.
        fn pace(&mut self, cmd: u8) {
            let elapsed = self.last_tx.elapsed();
            let required = Duration::from_millis(self.min_next_gap_ms);
            if elapsed < required {
                thread::sleep(required - elapsed);
            }
            self.last_tx = Instant::now();
            self.min_next_gap_ms = command_pacing_ms(cmd);
        }

        /// Discards stale replies and unsolicited status pushes queued while the transport was idle.
        /// Without this, the reply to the next query would consume an old packet and every following
        /// response would be shifted by one (garbled device name, firmware `unknown`, wrong state).
        fn drain_pending_input(&self) {
            let mut buf = vec![0u8; self.codec.report_len.max(64)];
            for _ in 0..32 {
                match self.device.read_timeout(&mut buf, 0) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => continue,
                }
            }
        }

        /// Clean request/response exchange: drain → pace → write → read until the reply for
        /// `cmd` arrives, skipping unsolicited pushes and stale replies addressed to other commands.
        fn exchange(
            &mut self,
            cmd: u8,
            payload: &[u8],
            timeout_ms: i32,
        ) -> Result<EdifierPacket, String> {
            self.pace(cmd);
            self.drain_pending_input();

            let frame = self.codec.encode_hid(cmd, payload);
            if debug_hid_enabled() {
                eprintln!(
                    "[hid] tx cmd=0x{cmd:02X} len={} payload={:02X?}",
                    frame.len(),
                    payload
                );
            }
            self.device
                .write(&frame)
                .map_err(|e| format!("HID 写入失败 (0x{cmd:02X}): {e}"))?;

            let total = Duration::from_millis(timeout_ms.max(80) as u64);
            let deadline = Instant::now() + total;
            let mut buf = vec![0u8; self.codec.report_len.max(64)];
            let mut first_non_matching: Option<(EdifierPacket, Instant)> = None;
            let mut last_decode_err: Option<String> = None;

            loop {
                let now = Instant::now();
                let mut wait_deadline = deadline;
                if let Some((_, seen_at)) = &first_non_matching {
                    // A reply for another command is most likely stale; give the real reply
                    // a short grace period, then keep the old behaviour of returning what we saw.
                    wait_deadline = wait_deadline.min(*seen_at + Duration::from_millis(80));
                }
                if now >= wait_deadline {
                    break;
                }
                let remain_ms = wait_deadline
                    .duration_since(now)
                    .as_millis()
                    .clamp(1, i32::MAX as u128) as i32;
                let n = self
                    .device
                    .read_timeout(&mut buf, remain_ms)
                    .map_err(|e| format!("HID 读取失败 (0x{cmd:02X}): {e}"))?;
                if n == 0 {
                    break;
                }

                let data = &buf[..n];
                if debug_hid_enabled() {
                    let head = &data[..data.len().min(16)];
                    eprintln!(
                        "[hid] rx expected=0x{cmd:02X} n={n} head={:02X?} push={}",
                        head,
                        is_unsolicited_push(&self.codec, data)
                    );
                }
                if is_unsolicited_push(&self.codec, data) {
                    continue;
                }
                let pkt = match self.codec.decode_hid(data) {
                    Ok(pkt) => pkt,
                    Err(e) => {
                        // Keep waiting for a well-formed reply to this command; a single corrupt
                        // frame (e.g. a leftover reply) must not poison the whole refresh sequence.
                        last_decode_err = Some(format!("响应帧解析失败 (0x{cmd:02X}): {e}"));
                        continue;
                    }
                };
                if pkt.cmd == cmd {
                    return Ok(pkt);
                }
                if first_non_matching.is_none() {
                    first_non_matching = Some((pkt, Instant::now()));
                }
            }

            if let Some((pkt, _)) = first_non_matching {
                return Ok(pkt);
            }
            if let Some(err) = last_decode_err {
                return Err(err);
            }
            Err(format!("设备响应超时 (0x{cmd:02X})"))
        }
    }

    impl Transport for UsbHidTransport {
        fn send_and_recv(
            &mut self,
            cmd: u8,
            payload: &[u8],
            timeout_ms: i32,
        ) -> Result<EdifierPacket, String> {
            self.exchange(cmd, payload, timeout_ms)
        }

        fn send_only(&mut self, cmd: u8, payload: &[u8]) -> Result<(), String> {
            // Wait for the reply (~2ms) and consume it so no stale packet is left in the queue.
            self.exchange(cmd, payload, 60).map(|_| ())
        }

        fn transport_name(&self) -> &'static str {
            if cfg!(target_os = "macos") {
                "USB HID (IOKit)"
            } else {
                "USB HID"
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use win32_hid::UsbHidTransport;
#[cfg(not(target_os = "windows"))]
pub use fallback_hid::UsbHidTransport;

/// Reserved BLE GATT transport stub for future wireless Edifier speakers (M60 / M90 / MR3).
pub struct BleGattTransportStub {
    _service_uuid: String,
}

impl BleGattTransportStub {
    pub fn open(profile: &DeviceProfile) -> Result<Self, String> {
        match &profile.transport {
            TransportConfig::BleGatt {
                ble_service_uuid, ..
            } => Err(format!(
                "BLE 传输后端预留接口已就绪（Service UUID: {ble_service_uuid}），当前版本优先启用 USB HID；后续接入 btleplug 后即可直连该设备。"
            )),
            _ => Err("该设备配置不是 BLE 类型".to_string()),
        }
    }
}

impl Transport for BleGattTransportStub {
    fn send_and_recv(
        &mut self,
        _cmd: u8,
        _payload: &[u8],
        _timeout_ms: i32,
    ) -> Result<EdifierPacket, String> {
        Err("BLE 传输尚未激活".to_string())
    }

    fn send_only(&mut self, _cmd: u8, _payload: &[u8]) -> Result<(), String> {
        Err("BLE 传输尚未激活".to_string())
    }

    fn transport_name(&self) -> &'static str {
        "BLE GATT"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_unsolicited_push_frames() {
        let codec = EdifierCodec::r20_default();
        // Push frame: report id 0x2F followed by the unsolicited-push magic `CC EC`.
        let mut frame = vec![0x2F, 0xCC, 0xEC, 0x66, 0x00, 0x02, 0x10, 0x10];
        assert!(is_unsolicited_push(&codec, &frame));
        // A regular reply frame (`BB EC`) must not be treated as a push.
        frame[1] = 0xBB;
        assert!(!is_unsolicited_push(&codec, &frame));
        // Wrong report id is never a push.
        assert!(!is_unsolicited_push(&codec, &[0x2E, 0xCC, 0xEC]));
    }
}
