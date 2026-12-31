//! Screen Ambilight color sampler (low-overhead 32x18 downscale).
//! - Windows: GDI StretchBlt + GetDIBits.
//! - macOS: CoreGraphics CGDisplayCreateImage + CGBitmapContext (requires Screen Recording permission).
//! Used by the unified dynamic lighting engine so Screen Ambilight can run solo OR combined with Music Rhythm!

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct AmbilightTelemetry {
    pub rgb: [u8; 3],
    pub active: bool,
    /// Optional platform hint (e.g. macOS Screen Recording permission missing).
    pub status: Option<String>,
}

pub fn boost_saturation(rgb: [f32; 3], factor: f32) -> [u8; 3] {
    let r = rgb[0] / 255.0;
    let g = rgb[1] / 255.0;
    let b = rgb[2] / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    if delta < 0.001 {
        return [
            rgb[0].clamp(0.0, 255.0) as u8,
            rgb[1].clamp(0.0, 255.0) as u8,
            rgb[2].clamp(0.0, 255.0) as u8,
        ];
    }
    let l = (max_c + min_c) * 0.5;
    let s = (delta / max_c) * factor;
    let s_clamped = s.clamp(0.0, 1.0);
    let avg = l;
    let scale = if delta > 0.0 {
        (s_clamped * max_c) / delta
    } else {
        1.0
    };
    let nr = (avg + (r - avg) * scale).clamp(0.0, 1.0);
    let ng = (avg + (g - avg) * scale).clamp(0.0, 1.0);
    let nb = (avg + (b - avg) * scale).clamp(0.0, 1.0);
    [(nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8]
}

/// Channel layout of the raw 4-byte pixel buffer handed to `sample_from_buffer`.
#[derive(Clone, Copy)]
pub enum PixelOrder {
    /// Windows GDI `BI_RGB` 32-bit DIB: B, G, R, X.
    Bgra,
    /// CoreGraphics `kCGImageAlphaPremultipliedLast`: R, G, B, A.
    Rgba,
}

/// Shared region-aware, chroma-weighted average used by both the Windows and macOS samplers.
pub fn sample_from_buffer(
    pixels: &[u8],
    width: usize,
    height: usize,
    region: &str,
    saturation_boost: f32,
    order: PixelOrder,
) -> Option<[u8; 3]> {
    if width == 0 || height == 0 || pixels.len() < width * height * 4 {
        return None;
    }

    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut weight_total = 0.0f32;
    let mut max_luma: u8 = 0;

    for y in 0..height {
        for x in 0..width {
            let include = match region {
                "bottom" => y >= height * 2 / 3,
                "edges" => x < 4 || x >= width.saturating_sub(4) || y < 3 || y >= height.saturating_sub(3),
                _ => true,
            };
            if !include {
                continue;
            }
            let idx = (y * width + x) * 4;
            let (r, g, b) = match order {
                PixelOrder::Bgra => (pixels[idx + 2], pixels[idx + 1], pixels[idx]),
                PixelOrder::Rgba => (pixels[idx], pixels[idx + 1], pixels[idx + 2]),
            };
            max_luma = max_luma.max(r).max(g).max(b);

            let rf = r as f32;
            let gf = g as f32;
            let bf = b as f32;
            let chroma = (rf.max(gf).max(bf) - rf.min(gf).min(bf)) / 255.0;
            let w = 0.25 + chroma * 1.8;
            sum_r += rf * w;
            sum_g += gf * w;
            sum_b += bf * w;
            weight_total += w;
        }
    }

    // Treat pitch-black / locked desktop as "no color picked" so Music Rhythm can fall back cleanly.
    if weight_total <= 0.0 || max_luma < 8 {
        return None;
    }

    let avg = [sum_r / weight_total, sum_g / weight_total, sum_b / weight_total];
    Some(boost_saturation(avg, saturation_boost.clamp(0.8, 2.2)))
}

/// One-time platform hint from the last capture attempt (macOS permission errors etc.).
#[cfg(target_os = "macos")]
pub fn platform_status() -> Option<String> {
    mac_impl::platform_status()
}

#[cfg(not(target_os = "macos"))]
pub fn platform_status() -> Option<String> {
    None
}

// ======================= Windows GDI Sampler =======================

#[cfg(target_os = "windows")]
pub struct ScreenSampler {
    hdc_screen: windows::Win32::Graphics::Gdi::HDC,
    hdc_mem: windows::Win32::Graphics::Gdi::HDC,
    hbm: windows::Win32::Graphics::Gdi::HBITMAP,
    old_obj: windows::Win32::Graphics::Gdi::HGDIOBJ,
    pixel_buf: Vec<u8>,
}

#[cfg(target_os = "windows")]
impl ScreenSampler {
    const SAMPLE_W: i32 = 32;
    const SAMPLE_H: i32 = 18;

    pub fn new() -> Option<Self> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, GetDC, ReleaseDC, SelectObject,
            SetStretchBltMode, HALFTONE, HGDIOBJ,
        };

        unsafe {
            let hdc_screen = GetDC(HWND::default());
            if hdc_screen.is_invalid() {
                return None;
            }
            let hdc_mem = CreateCompatibleDC(hdc_screen);
            if hdc_mem.is_invalid() {
                let _ = ReleaseDC(HWND::default(), hdc_screen);
                return None;
            }
            let hbm = CreateCompatibleBitmap(hdc_screen, Self::SAMPLE_W, Self::SAMPLE_H);
            if hbm.is_invalid() {
                let _ = DeleteDC(hdc_mem);
                let _ = ReleaseDC(HWND::default(), hdc_screen);
                return None;
            }
            let old_obj = SelectObject(hdc_mem, HGDIOBJ(hbm.0));
            let _ = SetStretchBltMode(hdc_mem, HALFTONE);
            Some(Self {
                hdc_screen,
                hdc_mem,
                hbm,
                old_obj,
                pixel_buf: vec![0u8; (Self::SAMPLE_W * Self::SAMPLE_H * 4) as usize],
            })
        }
    }

    /// Samples current screen color. Returns `None` if screen capture fails or frame is pitch-black (e.g. locked screen).
    pub fn sample(&mut self, region: &str, saturation_boost: f32) -> Option<[u8; 3]> {
        use std::mem;
        use windows::Win32::Graphics::Gdi::{
            GetDIBits, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
        };

        unsafe {
            let screen_w = GetSystemMetrics(SM_CXSCREEN).max(1);
            let screen_h = GetSystemMetrics(SM_CYSCREEN).max(1);

            let ok = StretchBlt(
                self.hdc_mem,
                0,
                0,
                Self::SAMPLE_W,
                Self::SAMPLE_H,
                self.hdc_screen,
                0,
                0,
                screen_w,
                screen_h,
                SRCCOPY,
            );
            if !ok.as_bool() {
                return None;
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: Self::SAMPLE_W,
                    biHeight: -Self::SAMPLE_H,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: self.pixel_buf.len() as u32,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [Default::default(); 1],
            };

            let copied = GetDIBits(
                self.hdc_mem,
                self.hbm,
                0,
                Self::SAMPLE_H as u32,
                Some(self.pixel_buf.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if copied <= 0 {
                return None;
            }

            sample_from_buffer(
                &self.pixel_buf,
                Self::SAMPLE_W as usize,
                Self::SAMPLE_H as usize,
                region,
                saturation_boost,
                PixelOrder::Bgra,
            )
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ScreenSampler {
    fn drop(&mut self) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::{
            DeleteDC, DeleteObject, ReleaseDC, SelectObject, HGDIOBJ,
        };
        unsafe {
            let _ = SelectObject(self.hdc_mem, self.old_obj);
            let _ = DeleteObject(HGDIOBJ(self.hbm.0));
            let _ = DeleteDC(self.hdc_mem);
            let _ = ReleaseDC(HWND::default(), self.hdc_screen);
        }
    }
}

// ======================= macOS CoreGraphics Sampler =======================

#[cfg(target_os = "macos")]
mod mac_impl {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    type CGImageRef = *mut c_void;
    type CGContextRef = *mut c_void;
    type CGColorSpaceRef = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayCreateImage(display: u32) -> CGImageRef;
        fn CGImageGetWidth(image: CGImageRef) -> usize;
        fn CGImageGetHeight(image: CGImageRef) -> usize;
        fn CGImageRelease(image: CGImageRef);
        fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
        fn CGColorSpaceRelease(space: CGColorSpaceRef);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: CGColorSpaceRef,
            bitmap_info: u32,
        ) -> CGContextRef;
        fn CGContextRelease(ctx: CGContextRef);
        fn CGContextSetInterpolationQuality(ctx: CGContextRef, quality: i32);
        fn CGContextDrawImage(ctx: CGContextRef, rect: CGRect, image: CGImageRef);
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }

    const SAMPLE_W: usize = 32;
    const SAMPLE_H: usize = 18;
    /// kCGImageAlphaPremultipliedLast (1) | kCGBitmapByteOrderDefault -> RGBA8 in memory.
    const BITMAP_INFO_RGBA: u32 = 1;
    /// kCGInterpolationLow = 2 (cheap box-like downscale, ideal for 32x18 sampling).
    const INTERPOLATION_LOW: i32 = 2;

    const PERMISSION_HINT: &str = "需要「屏幕录制」权限：请到 系统设置 → 隐私与安全性 → 屏幕与系统录音 中允许 Edifier Studio，然后重新开启本开关（授权后可能需要重启应用）。";

    fn status_slot() -> &'static Mutex<Option<String>> {
        static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
        SLOT.get_or_init(|| Mutex::new(None))
    }

    fn set_status(msg: Option<String>) {
        if let Ok(mut g) = status_slot().lock() {
            *g = msg;
        }
    }

    pub fn platform_status() -> Option<String> {
        status_slot().lock().ok().and_then(|g| g.clone())
    }

    pub struct ScreenSampler;

    impl ScreenSampler {
        pub fn new() -> Option<Self> {
            // Permission is checked lazily on each sample so granting it in System Settings
            // starts working without an app restart where possible.
            Some(Self)
        }

        pub fn sample(&mut self, region: &str, saturation_boost: f32) -> Option<[u8; 3]> {
            if !unsafe { CGPreflightScreenCaptureAccess() } {
                static REQUESTED: AtomicBool = AtomicBool::new(false);
                if !REQUESTED.swap(true, Ordering::SeqCst) {
                    // Triggers the macOS TCC prompt once and registers the app in System Settings.
                    let _ = unsafe { CGRequestScreenCaptureAccess() };
                }
                set_status(Some(PERMISSION_HINT.to_string()));
                return None;
            }

            let Some(pixels) = capture_scaled() else {
                set_status(Some("无法截取屏幕画面，请检查「屏幕录制」权限。".to_string()));
                return None;
            };

            match sample_from_buffer(
                &pixels,
                SAMPLE_W,
                SAMPLE_H,
                region,
                saturation_boost,
                PixelOrder::Rgba,
            ) {
                Some(rgb) => {
                    set_status(None);
                    Some(rgb)
                }
                None => {
                    set_status(Some("当前画面过暗或未取到颜色".to_string()));
                    None
                }
            }
        }
    }

    /// Captures the main display and downscales it into a 32x18 RGBA buffer in one CoreGraphics pass.
    fn capture_scaled() -> Option<Vec<u8>> {
        unsafe {
            let image = CGDisplayCreateImage(CGMainDisplayID());
            if image.is_null() {
                return None;
            }
            let w = CGImageGetWidth(image);
            let h = CGImageGetHeight(image);
            if w == 0 || h == 0 {
                CGImageRelease(image);
                return None;
            }

            let space = CGColorSpaceCreateDeviceRGB();
            if space.is_null() {
                CGImageRelease(image);
                return None;
            }

            let mut buf = vec![0u8; SAMPLE_W * SAMPLE_H * 4];
            let ctx = CGBitmapContextCreate(
                buf.as_mut_ptr().cast(),
                SAMPLE_W,
                SAMPLE_H,
                8,
                SAMPLE_W * 4,
                space,
                BITMAP_INFO_RGBA,
            );
            if ctx.is_null() {
                CGColorSpaceRelease(space);
                CGImageRelease(image);
                return None;
            }

            CGContextSetInterpolationQuality(ctx, INTERPOLATION_LOW);
            CGContextDrawImage(
                ctx,
                CGRect {
                    origin: CGPoint { x: 0.0, y: 0.0 },
                    size: CGSize {
                        width: SAMPLE_W as f64,
                        height: SAMPLE_H as f64,
                    },
                },
                image,
            );

            CGContextRelease(ctx);
            CGColorSpaceRelease(space);
            CGImageRelease(image);
            Some(buf)
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac_impl::ScreenSampler;

// ======================= Unsupported Platforms =======================

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub struct ScreenSampler;

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
impl ScreenSampler {
    pub fn new() -> Option<Self> {
        None
    }
    pub fn sample(&mut self, _region: &str, _saturation_boost: f32) -> Option<[u8; 3]> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_from_buffer_reads_bgra_and_rgba_identically() {
        let mut bgra = Vec::new();
        let mut rgba = Vec::new();
        for _ in 0..32 * 18 {
            bgra.extend_from_slice(&[10, 200, 240, 255]); // B, G, R
            rgba.extend_from_slice(&[240, 200, 10, 255]); // R, G, B
        }
        let a = sample_from_buffer(&bgra, 32, 18, "full", 1.0, PixelOrder::Bgra).unwrap();
        let b = sample_from_buffer(&rgba, 32, 18, "full", 1.0, PixelOrder::Rgba).unwrap();
        assert_eq!(a, b);
        assert!(a[0] > a[1] && a[1] > a[2], "rgb={a:?}");
    }

    #[test]
    fn sample_from_buffer_rejects_black_frames() {
        let black = vec![0u8; 32 * 18 * 4];
        assert!(sample_from_buffer(&black, 32, 18, "edges", 1.0, PixelOrder::Rgba).is_none());
    }
}
