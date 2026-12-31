//! macOS system audio loopback capture via ScreenCaptureKit (macOS 13+).
//!
//! Captures the system output mix (all apps, excluding our own audio) as mono 48 kHz PCM
//! and feeds it into the unified lighting engine's FFT (Music Rhythm).
//! Requires the "Screen Recording" (屏幕与系统录音) TCC permission, same as Ambilight.

#![cfg(target_os = "macos")]

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
use objc2_core_audio_types::AudioStreamBasicDescription;
use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMBlockBuffer, CMSampleBuffer, CMTime, CMAudioFormatDescriptionGetStreamBasicDescription};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate,
    SCStreamOutput, SCStreamOutputType, SCWindow,
};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
/// Keep up to 2 seconds of PCM queued so a slow UI/HID tick never drops audio.
const MAX_QUEUED_SAMPLES: usize = SAMPLE_RATE as usize * 2;

#[derive(Default)]
struct SharedPcm {
    samples: Mutex<VecDeque<f32>>,
}

/// Set `EDIFIER_DEBUG_AUDIO=1` to log ScreenCaptureKit audio callback summaries to stderr.
fn debug_audio_enabled() -> bool {
    static FLAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FLAG.get_or_init(|| std::env::var("EDIFIER_DEBUG_AUDIO").map(|v| v == "1").unwrap_or(false))
}

impl SharedPcm {
    fn push(&self, samples: &[f32]) {
        if let Ok(mut g) = self.samples.lock() {
            g.extend(samples.iter().copied().filter(|s| s.is_finite()));
            while g.len() > MAX_QUEUED_SAMPLES {
                g.pop_front();
            }
        }
    }
}

struct StreamOutputIvars {
    shared: Arc<SharedPcm>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and we do not implement Drop.
    #[unsafe(super(NSObject))]
    #[ivars = StreamOutputIvars]
    struct EdifierAudioStreamOutput;

    unsafe impl NSObjectProtocol for EdifierAudioStreamOutput {}

    unsafe impl SCStreamOutput for EdifierAudioStreamOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output_sample_buffer(
            &self,
            _stream: &SCStream,
            sample_buffer: &CMSampleBuffer,
            output_type: SCStreamOutputType,
        ) {
            if output_type != SCStreamOutputType::Audio {
                return;
            }
            let pcm = unsafe { extract_mono_pcm(sample_buffer) };
            if debug_audio_enabled() {
                eprintln!(
                    "[audio] cb type={} samples={} mono_len={}",
                    output_type.0,
                    unsafe { sample_buffer.num_samples() },
                    pcm.len()
                );
            }
            if !pcm.is_empty() {
                self.ivars().shared.push(&pcm);
            }
        }
    }

    unsafe impl SCStreamDelegate for EdifierAudioStreamOutput {
        #[unsafe(method(stream:didStopWithError:))]
        fn did_stop_with_error(&self, _stream: &SCStream, _error: &NSError) {
            // Nothing to do: the lighting engine will try to reopen on the next tick if needed.
        }
    }
);

impl EdifierAudioStreamOutput {
    fn new(shared: Arc<SharedPcm>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(StreamOutputIvars { shared });
        unsafe { msg_send![super(this), init] }
    }
}

/// Raw `AudioBufferList` layout (variable-length array of `AudioBuffer`).
#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioBuffer {
    number_channels: u32,
    data_byte_size: u32,
    data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioBufferList {
    number_buffers: u32,
    buffers: [RawAudioBuffer; 1],
}

/// Converts one ScreenCaptureKit audio sample buffer into mono float samples.
unsafe fn extract_mono_pcm(sample_buffer: &CMSampleBuffer) -> Vec<f32> {
    let num_samples = unsafe { sample_buffer.num_samples() };
    if num_samples <= 0 {
        return Vec::new();
    }

    let mut is_float = true;
    let mut bits: u32 = 32;
    let mut asbd_channels = CHANNELS as usize;
    if let Some(format) = unsafe { sample_buffer.format_description() } {
        let asbd_ptr: *const AudioStreamBasicDescription =
            unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format) };
        if !asbd_ptr.is_null() {
            let asbd = unsafe { &*asbd_ptr };
            if asbd.mBitsPerChannel != 0 {
                bits = asbd.mBitsPerChannel;
            }
            is_float = (asbd.mFormatFlags & 1) != 0; // kAudioFormatFlagIsFloat
            if asbd.mChannelsPerFrame > 0 {
                asbd_channels = asbd.mChannelsPerFrame as usize;
            }
        }
    }

    // Two-step ABL acquisition: first ask how many bytes are required, then call with a buffer
    // of *exactly* that size (passing a larger size makes CoreMedia return ArrayTooSmall).
    let mut needed: usize = 0;
    let mut block_buffer: *mut CMBlockBuffer = std::ptr::null_mut();
    let probe_status = unsafe {
        sample_buffer.audio_buffer_list_with_retained_block_buffer(
            &mut needed,
            std::ptr::null_mut(),
            0,
            None,
            None,
            0,
            std::ptr::null_mut(),
        )
    };
    if probe_status != 0 || needed == 0 || needed > 4096 {
        return Vec::new();
    }
    let mut storage: Vec<u128> = vec![0; needed.div_ceil(std::mem::size_of::<u128>())];
    let status = unsafe {
        sample_buffer.audio_buffer_list_with_retained_block_buffer(
            &mut needed,
            storage.as_mut_ptr().cast(),
            needed,
            None,
            None,
            0,
            &mut block_buffer,
        )
    };
    if status != 0 || block_buffer.is_null() {
        if debug_audio_enabled() {
            eprintln!("[audio] abl call failed status={status} needed={needed}");
        }
        return Vec::new();
    }
    // Take ownership of the retained block buffer (keeps the AudioBufferList data alive).
    let _block_guard = unsafe { CFRetained::from_raw(NonNull::new_unchecked(block_buffer)) };

    let list = storage.as_ptr() as *const RawAudioBufferList;
    let num_buffers = unsafe { (*list).number_buffers } as usize;
    if debug_audio_enabled() {
        eprintln!(
            "[audio] format float={is_float} bits={bits} ch={asbd_channels} nbuf={num_buffers} needed={needed} samples={num_samples}"
        );
    }
    if num_buffers == 0 {
        return Vec::new();
    }
    let buffers = unsafe { (*list).buffers.as_ptr() };
    let mut mono = Vec::with_capacity(num_samples as usize);

    if num_buffers == 1 {
        // Interleaved PCM: average all channels of each frame.
        let b = unsafe { *buffers };
        let ch = (b.number_channels as usize).max(1);
        let byte_len = b.data_byte_size as usize;
        if b.data.is_null() {
            return Vec::new();
        }
        if is_float && bits == 32 {
            let frames = byte_len / 4 / ch;
            let samples = unsafe { std::slice::from_raw_parts(b.data as *const f32, frames * ch) };
            for frame in samples.chunks_exact(ch) {
                mono.push(frame.iter().copied().sum::<f32>() / ch as f32);
            }
        } else if !is_float && bits == 16 {
            let frames = byte_len / 2 / ch;
            let samples = unsafe { std::slice::from_raw_parts(b.data as *const i16, frames * ch) };
            for frame in samples.chunks_exact(ch) {
                let sum: f32 = frame.iter().map(|&s| s as f32 / 32768.0).sum();
                mono.push(sum / ch as f32);
            }
        }
    } else {
        // Non-interleaved PCM: buffer 0 = left, buffer 1 = right (ScreenCaptureKit uses <= 2 channels).
        let use_buffers = num_buffers.min(asbd_channels.max(1)).min(2);
        if is_float && bits == 32 {
            let mut ptrs = [std::ptr::null::<f32>(); 2];
            let mut frames = usize::MAX;
            for (i, slot) in ptrs.iter_mut().enumerate().take(use_buffers) {
                let b = unsafe { *buffers.add(i) };
                if b.data.is_null() {
                    continue;
                }
                *slot = b.data as *const f32;
                frames = frames.min(b.data_byte_size as usize / 4);
            }
            if frames == usize::MAX || frames == 0 || frames > 1_000_000 {
                return Vec::new();
            }
            for i in 0..frames {
                let mut sum = 0.0f32;
                let mut cnt = 0usize;
                for p in ptrs.iter().take(use_buffers) {
                    if !p.is_null() {
                        sum += unsafe { *p.add(i) };
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    mono.push(sum / cnt as f32);
                }
            }
        }
    }

    mono
}

/// ScreenCaptureKit-backed system audio capture handle. Not `Send`: create and use on one thread.
pub struct SystemAudioCapture {
    stream: Retained<SCStream>,
    _output: Retained<EdifierAudioStreamOutput>,
    _queue: DispatchRetained<DispatchQueue>,
    shared: Arc<SharedPcm>,
}

impl SystemAudioCapture {
    pub fn open() -> Result<Self, String> {
        // 1. Obtain shareable content (displays). This is also where the Screen Recording TCC prompt fires.
        let (tx, rx) = mpsc::channel::<Result<usize, String>>();
        let block: RcBlock<dyn Fn(*mut SCShareableContent, *mut NSError)> =
            RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
                let result = if !content.is_null() {
                    match unsafe { Retained::retain(content) } {
                        Some(retained) => Ok(Retained::into_raw(retained) as usize),
                        None => Err("无法获取可捕获的屏幕内容".to_string()),
                    }
                } else if !error.is_null() {
                    Err(unsafe { describe_error(&*error) })
                } else {
                    Err("无法获取可捕获的屏幕内容".to_string())
                };
                let _ = tx.send(result);
            });
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };

        let content_raw = rx
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| "获取屏幕捕获权限超时，请检查「屏幕录制」权限后重试".to_string())??;
        let content = unsafe { Retained::from_raw(content_raw as *mut SCShareableContent) }
            .ok_or_else(|| "无法获取可捕获的屏幕内容".to_string())?;

        let displays = unsafe { content.displays() };
        if displays.count() == 0 {
            return Err("未找到可用的显示器，无法启动系统音频捕获".to_string());
        }
        let display = displays.objectAtIndex(0);

        // 2. Build a display filter that excludes nothing; audio comes from the system mix anyway.
        let excluded: Retained<NSArray<SCWindow>> = NSArray::new();
        let filter = unsafe {
            SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &display,
                &excluded,
            )
        };

        // 3. Audio-only configuration. The video side is kept tiny/slow (1 fps, 2x2) since we never
        //    register a screen output and only consume the audio sample buffers.
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setCapturesAudio(true);
            config.setExcludesCurrentProcessAudio(true);
            config.setSampleRate(SAMPLE_RATE as isize);
            config.setChannelCount(CHANNELS as isize);
            config.setWidth(2);
            config.setHeight(2);
            config.setShowsCursor(false);
            config.setMinimumFrameInterval(CMTime::new(1, 1));
        }

        let shared = Arc::new(SharedPcm::default());
        let output = EdifierAudioStreamOutput::new(Arc::clone(&shared));
        let delegate_obj: &ProtocolObject<dyn SCStreamDelegate> =
            ProtocolObject::from_ref(&*output);
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &config,
                Some(delegate_obj),
            )
        };

        // 4. Deliver audio sample buffers on a dedicated serial queue.
        let queue = DispatchQueue::new("com.edifierstudio.system-audio", None);
        let output_obj: &ProtocolObject<dyn SCStreamOutput> = ProtocolObject::from_ref(&*output);
        unsafe {
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    output_obj,
                    SCStreamOutputType::Audio,
                    Some(&*queue),
                )
                .map_err(|e| format!("无法添加系统音频输出: {}", describe_error(&e)))?;
        }

        // 5. Start capture and wait for the completion callback.
        let (start_tx, start_rx) = mpsc::channel::<Option<String>>();
        let start_block: RcBlock<dyn Fn(*mut NSError)> = RcBlock::new(move |error: *mut NSError| {
            let msg = if error.is_null() {
                None
            } else {
                Some(unsafe { describe_error(&*error) })
            };
            let _ = start_tx.send(msg);
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&*start_block)) };
        match start_rx.recv_timeout(Duration::from_secs(8)) {
            Ok(None) => {}
            Ok(Some(err)) => return Err(format!("启动系统音频捕获失败: {err}")),
            Err(_) => return Err("启动系统音频捕获超时".to_string()),
        }

        Ok(Self {
            stream,
            _output: output,
            _queue: queue,
            shared,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    pub fn channels(&self) -> u16 {
        CHANNELS
    }

    /// Drains captured PCM into the FFT ring buffer. Returns `Ok(had_audio)`.
    pub fn drain_into(&self, ring: &mut [f32], ring_pos: &mut usize) -> Result<bool, ()> {
        let len = ring.len();
        if len == 0 {
            return Ok(false);
        }
        let batch: Vec<f32> = match self.shared.samples.lock() {
            Ok(mut g) => g.drain(..).collect(),
            Err(_) => return Err(()),
        };
        let mut had_audio = false;
        for sample in batch {
            if sample.abs() > 0.0005 {
                had_audio = true;
            }
            ring[*ring_pos] = sample;
            *ring_pos = (*ring_pos + 1) % len;
        }
        Ok(had_audio)
    }
}

impl Drop for SystemAudioCapture {
    fn drop(&mut self) {
        unsafe {
            self.stream.stopCaptureWithCompletionHandler(None);
        }
    }
}

unsafe fn describe_error(error: &NSError) -> String {
    let code = error.code();
    let msg = error.localizedDescription().to_string();
    let lower = msg.to_ascii_lowercase();
    if code == -3801
        || lower.contains("declin")
        || lower.contains("denied")
        || lower.contains("permission")
    {
        format!(
            "需要「屏幕录制」权限：请到 系统设置 → 隐私与安全性 → 屏幕与系统录音 中允许 Edifier Studio，然后重启应用。({msg})"
        )
    } else {
        format!("{msg} (错误码 {code})")
    }
}
