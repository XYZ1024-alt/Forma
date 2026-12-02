//! Safe, panic-safe Rust FFI wrapper around Forma's C17 FFmpeg 7.1 LTS engine
//! (`csrc/forma_media.h` / `csrc/forma_media.c`).

use std::{
    cell::UnsafeCell,
    ffi::{CStr, CString, c_char, c_double, c_float, c_int, c_void},
    fmt,
    path::Path,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

const FORMA_OK: i32 = 0;
const FORMA_ERR_INVALID_ARG: i32 = -1;
const FORMA_ERR_CANCELLED: i32 = -2;
const FORMA_ERR_IO: i32 = -3;
const FORMA_ERR_NO_STREAM: i32 = -4;
const FORMA_ERR_UNSUPPORTED: i32 = -5;
const FORMA_ERR_FFMPEG: i32 = -6;
const FORMA_ERR_OOM: i32 = -7;

const FORMA_ERR_BUF_SIZE: usize = 512;
const FORMA_CODEC_NAME_LEN: usize = 64;
const FORMA_PIX_FMT_NAME_LEN: usize = 32;

mod raw {
    use super::*;

    pub type FormaCancelCallback = Option<unsafe extern "C" fn(user_data: *mut c_void) -> c_int>;
    pub type FormaProgressCallback = Option<
        unsafe extern "C" fn(progress: c_float, out_time_secs: c_double, user_data: *mut c_void),
    >;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct FormaKvOption {
        pub key: *const c_char,
        pub value: *const c_char,
    }

    #[repr(C)]
    pub struct FormaProbeResult {
        pub duration_secs: c_double,
        pub width: u32,
        pub height: u32,
        pub rotation_degrees: i32,
        pub has_video: i32,
        pub has_audio: i32,
        pub audio_sample_rate: i32,
        pub audio_channels: i32,
        pub video_fps: c_double,
        pub format_name: [c_char; FORMA_CODEC_NAME_LEN],
        pub video_codec: [c_char; FORMA_CODEC_NAME_LEN],
        pub audio_codec: [c_char; FORMA_CODEC_NAME_LEN],
        pub video_pix_fmt: [c_char; FORMA_PIX_FMT_NAME_LEN],
    }

    impl Default for FormaProbeResult {
        fn default() -> Self {
            Self {
                duration_secs: 0.0,
                width: 0,
                height: 0,
                rotation_degrees: 0,
                has_video: 0,
                has_audio: 0,
                audio_sample_rate: 0,
                audio_channels: 0,
                video_fps: 0.0,
                format_name: [0; FORMA_CODEC_NAME_LEN],
                video_codec: [0; FORMA_CODEC_NAME_LEN],
                audio_codec: [0; FORMA_CODEC_NAME_LEN],
                video_pix_fmt: [0; FORMA_PIX_FMT_NAME_LEN],
            }
        }
    }

    #[repr(C)]
    pub struct FormaRemuxSpec {
        pub input_path: *const c_char,
        pub output_path: *const c_char,
        pub output_format_name: *const c_char,
        pub start_secs: c_double,
        pub duration_secs: c_double,
        pub include_audio: i32,
        pub faststart: i32,
        pub muxer_opts: *const FormaKvOption,
        pub muxer_opt_count: usize,
        pub expected_duration_secs: c_double,
        pub progress_cb: FormaProgressCallback,
        pub cancel_cb: FormaCancelCallback,
        pub user_data: *mut c_void,
    }

    #[repr(C)]
    pub struct FormaTranscodeSpec {
        pub input_path: *const c_char,
        pub output_path: *const c_char,
        pub output_format_name: *const c_char,
        pub start_secs: c_double,
        pub duration_secs: c_double,
        pub video_codec: *const c_char,
        pub video_pix_fmt: *const c_char,
        pub video_filtergraph: *const c_char,
        pub video_bitrate: i64,
        pub video_qscale: c_double,
        pub max_video_frames: i64,
        pub disable_autorotate: i32,
        pub video_opts: *const FormaKvOption,
        pub video_opt_count: usize,
        pub audio_codec: *const c_char,
        pub audio_filtergraph: *const c_char,
        pub audio_bitrate: i64,
        pub audio_qscale: c_double,
        pub audio_optional: i32,
        pub audio_opts: *const FormaKvOption,
        pub audio_opt_count: usize,
        pub muxer_opts: *const FormaKvOption,
        pub muxer_opt_count: usize,
        pub expected_duration_secs: c_double,
        pub track_progress: i32,
        pub progress_cb: FormaProgressCallback,
        pub cancel_cb: FormaCancelCallback,
        pub user_data: *mut c_void,
    }

    unsafe extern "C" {
        pub fn forma_media_ffmpeg_version() -> *const c_char;

        pub fn forma_media_probe(
            input_path: *const c_char,
            out_result: *mut FormaProbeResult,
            err_buf: *mut c_char,
            err_buf_len: usize,
        ) -> i32;

        pub fn forma_media_thumbnail(
            input_path: *const c_char,
            seek_secs: c_double,
            width: u32,
            height: u32,
            out_rgba: *mut u8,
            out_rgba_len: usize,
            err_buf: *mut c_char,
            err_buf_len: usize,
        ) -> i32;

        pub fn forma_media_remux_trim(
            spec: *const FormaRemuxSpec,
            err_buf: *mut c_char,
            err_buf_len: usize,
        ) -> i32;

        pub fn forma_media_transcode(
            spec: *const FormaTranscodeSpec,
            err_buf: *mut c_char,
            err_buf_len: usize,
        ) -> i32;
    }
}

/// Structured error returned by the C17 media engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaError {
    Cancelled,
    InvalidArg(String),
    Io(String),
    NoStream(String),
    Unsupported(String),
    Ffmpeg(String),
    OutOfMemory(String),
}

impl MediaError {
    #[allow(dead_code)]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("operation cancelled"),
            Self::InvalidArg(msg)
            | Self::Io(msg)
            | Self::NoStream(msg)
            | Self::Unsupported(msg)
            | Self::Ffmpeg(msg)
            | Self::OutOfMemory(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for MediaError {}

/// Key/value option passed to an FFmpeg encoder or muxer `AVDictionary`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvOption {
    pub key: String,
    pub value: String,
}

impl KvOption {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }
}

/// Metadata extracted by [`probe`].
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeInfo {
    pub duration_secs: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rotation_degrees: i32,
    pub has_video: bool,
    pub has_audio: bool,
    pub audio_sample_rate: Option<u32>,
    pub audio_channels: Option<u32>,
    pub video_fps: Option<f64>,
    pub format_name: String,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub video_pix_fmt: Option<String>,
}

/// Lossless stream-copy trim specification passed to [`remux_trim`].
#[derive(Debug, Clone, PartialEq)]
pub struct RemuxSpec {
    pub output_format_name: Option<String>,
    pub start_secs: Option<f64>,
    pub duration_secs: Option<f64>,
    pub include_audio: bool,
    pub faststart: bool,
    pub muxer_opts: Vec<KvOption>,
    pub expected_duration_secs: Option<f64>,
}

/// Unified transcode specification passed to [`transcode`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TranscodeSpec {
    pub output_format_name: Option<String>,
    pub start_secs: Option<f64>,
    pub duration_secs: Option<f64>,
    pub video_codec: Option<String>,
    pub video_pix_fmt: Option<String>,
    pub video_filtergraph: Option<String>,
    /// `None` uses codec default (`-1`); `Some(0)` sets explicit zero (needed for VP9 CRF);
    /// `Some(bps)` sets target video bitrate in bits/sec.
    pub video_bitrate: Option<i64>,
    pub video_qscale: Option<f64>,
    pub max_video_frames: Option<i64>,
    pub disable_autorotate: bool,
    pub video_opts: Vec<KvOption>,
    pub audio_codec: Option<String>,
    pub audio_filtergraph: Option<String>,
    /// `None` uses codec default (`-1`); `Some(bps)` sets target audio bitrate in bits/sec.
    pub audio_bitrate: Option<i64>,
    pub audio_qscale: Option<f64>,
    pub audio_optional: bool,
    pub audio_opts: Vec<KvOption>,
    pub muxer_opts: Vec<KvOption>,
    pub expected_duration_secs: Option<f64>,
    pub track_progress: bool,
}

/// Returns the statically linked FFmpeg version string (`av_version_info()`).
#[allow(dead_code)]
pub fn ffmpeg_version() -> String {
    // SAFETY: `forma_media_ffmpeg_version` returns a static NUL-terminated string pointer.
    unsafe {
        let ptr = raw::forma_media_ffmpeg_version();
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

/// Inspects container and stream metadata for `input`.
pub fn probe(input: &Path) -> Result<ProbeInfo, MediaError> {
    let input_c = path_to_cstring(input, "input path")?;
    let mut result = raw::FormaProbeResult::default();
    let mut err_buf = [0 as c_char; FORMA_ERR_BUF_SIZE];

    // SAFETY: `input_c`, `result`, and `err_buf` are valid for the duration of the call.
    let status = unsafe {
        raw::forma_media_probe(
            input_c.as_ptr(),
            &mut result,
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    map_status(status, &err_buf)?;

    Ok(ProbeInfo {
        duration_secs: (result.duration_secs.is_finite() && result.duration_secs > 0.0)
            .then_some(result.duration_secs),
        width: (result.width > 0).then_some(result.width),
        height: (result.height > 0).then_some(result.height),
        rotation_degrees: result.rotation_degrees,
        has_video: result.has_video != 0,
        has_audio: result.has_audio != 0,
        audio_sample_rate: (result.audio_sample_rate > 0)
            .then_some(result.audio_sample_rate as u32),
        audio_channels: (result.audio_channels > 0).then_some(result.audio_channels as u32),
        video_fps: (result.video_fps.is_finite() && result.video_fps > 0.0)
            .then_some(result.video_fps),
        format_name: fixed_cstr_to_string(&result.format_name),
        video_codec: fixed_cstr_to_option(&result.video_codec),
        audio_codec: fixed_cstr_to_option(&result.audio_codec),
        video_pix_fmt: fixed_cstr_to_option(&result.video_pix_fmt),
    })
}

/// Extracts a single display-rotated preview frame letterboxed on `#1E1E1E`
/// into tightly packed RGBA bytes (`width * height * 4`).
pub fn thumbnail(
    input: &Path,
    seek_secs: f64,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, MediaError> {
    if width == 0 || height == 0 {
        return Err(MediaError::InvalidArg(
            "thumbnail width and height must be non-zero".to_owned(),
        ));
    }
    let rgba_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| MediaError::InvalidArg("thumbnail buffer size overflow".to_owned()))?;

    let input_c = path_to_cstring(input, "input path")?;
    let safe_seek = if seek_secs.is_finite() && seek_secs > 0.0 {
        seek_secs
    } else {
        0.0
    };
    let mut rgba = vec![0u8; rgba_len];
    let mut err_buf = [0 as c_char; FORMA_ERR_BUF_SIZE];

    // SAFETY: `input_c`, `rgba`, and `err_buf` remain valid and non-overlapping during the call.
    let status = unsafe {
        raw::forma_media_thumbnail(
            input_c.as_ptr(),
            safe_seek,
            width,
            height,
            rgba.as_mut_ptr(),
            rgba.len(),
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    map_status(status, &err_buf)?;
    Ok(rgba)
}

/// Losslessly remuxes and optionally trims `input` into `output`.
pub fn remux_trim<F>(
    input: &Path,
    output: &Path,
    spec: &RemuxSpec,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<(), MediaError>
where
    F: FnMut(Option<f32>, f64),
{
    let input_c = path_to_cstring(input, "input path")?;
    let output_c = path_to_cstring(output, "output path")?;
    let format_c = opt_str_to_cstring(spec.output_format_name.as_deref(), "output_format_name")?;
    let muxer_opts = OwnedKvOptions::from_slice(&spec.muxer_opts, "muxer_opts")?;

    let callback_state = CallbackState {
        cancel,
        panicked: AtomicBool::new(false),
        on_progress: UnsafeCell::new(Some(&mut on_progress as &mut dyn FnMut(Option<f32>, f64))),
    };
    let user_data = (&callback_state as *const CallbackState<'_>) as *mut c_void;

    let raw_spec = raw::FormaRemuxSpec {
        input_path: input_c.as_ptr(),
        output_path: output_c.as_ptr(),
        output_format_name: opt_cstr_ptr(&format_c),
        start_secs: sanitize_non_negative_opt(spec.start_secs),
        duration_secs: sanitize_non_negative_opt(spec.duration_secs),
        include_audio: i32::from(spec.include_audio),
        faststart: i32::from(spec.faststart),
        muxer_opts: muxer_opts.as_ptr(),
        muxer_opt_count: muxer_opts.len(),
        expected_duration_secs: sanitize_non_negative_opt(spec.expected_duration_secs),
        progress_cb: Some(progress_trampoline),
        cancel_cb: cancel.map(|_| cancel_trampoline as unsafe extern "C" fn(*mut c_void) -> c_int),
        user_data,
    };

    let mut err_buf = [0 as c_char; FORMA_ERR_BUF_SIZE];
    // SAFETY: All pointers in `raw_spec` borrow locals living until after the call returns.
    let status =
        unsafe { raw::forma_media_remux_trim(&raw_spec, err_buf.as_mut_ptr(), err_buf.len()) };

    if callback_state.panicked.load(Ordering::Acquire) {
        return Err(MediaError::Ffmpeg(
            "internal progress callback panicked during remux".to_owned(),
        ));
    }
    map_status(status, &err_buf)
}

/// Transcodes `input` into `output` according to `spec`.
pub fn transcode<F>(
    input: &Path,
    output: &Path,
    spec: &TranscodeSpec,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<(), MediaError>
where
    F: FnMut(Option<f32>, f64),
{
    let input_c = path_to_cstring(input, "input path")?;
    let output_c = path_to_cstring(output, "output path")?;
    let format_c = opt_str_to_cstring(spec.output_format_name.as_deref(), "output_format_name")?;
    let video_codec_c = opt_str_to_cstring(spec.video_codec.as_deref(), "video_codec")?;
    let video_pix_fmt_c = opt_str_to_cstring(spec.video_pix_fmt.as_deref(), "video_pix_fmt")?;
    let video_fg_c = opt_str_to_cstring(spec.video_filtergraph.as_deref(), "video_filtergraph")?;
    let audio_codec_c = opt_str_to_cstring(spec.audio_codec.as_deref(), "audio_codec")?;
    let audio_fg_c = opt_str_to_cstring(spec.audio_filtergraph.as_deref(), "audio_filtergraph")?;
    let video_opts = OwnedKvOptions::from_slice(&spec.video_opts, "video_opts")?;
    let audio_opts = OwnedKvOptions::from_slice(&spec.audio_opts, "audio_opts")?;
    let muxer_opts = OwnedKvOptions::from_slice(&spec.muxer_opts, "muxer_opts")?;

    let callback_state = CallbackState {
        cancel,
        panicked: AtomicBool::new(false),
        on_progress: UnsafeCell::new(if spec.track_progress {
            Some(&mut on_progress as &mut dyn FnMut(Option<f32>, f64))
        } else {
            None
        }),
    };
    let user_data = (&callback_state as *const CallbackState<'_>) as *mut c_void;

    let raw_spec = raw::FormaTranscodeSpec {
        input_path: input_c.as_ptr(),
        output_path: output_c.as_ptr(),
        output_format_name: opt_cstr_ptr(&format_c),
        start_secs: sanitize_non_negative_opt(spec.start_secs),
        duration_secs: sanitize_non_negative_opt(spec.duration_secs),
        video_codec: opt_cstr_ptr(&video_codec_c),
        video_pix_fmt: opt_cstr_ptr(&video_pix_fmt_c),
        video_filtergraph: opt_cstr_ptr(&video_fg_c),
        video_bitrate: spec.video_bitrate.unwrap_or(-1),
        video_qscale: sanitize_non_negative_opt(spec.video_qscale),
        max_video_frames: spec.max_video_frames.unwrap_or(0),
        disable_autorotate: i32::from(spec.disable_autorotate),
        video_opts: video_opts.as_ptr(),
        video_opt_count: video_opts.len(),
        audio_codec: opt_cstr_ptr(&audio_codec_c),
        audio_filtergraph: opt_cstr_ptr(&audio_fg_c),
        audio_bitrate: spec.audio_bitrate.unwrap_or(-1),
        audio_qscale: sanitize_non_negative_opt(spec.audio_qscale),
        audio_optional: i32::from(spec.audio_optional),
        audio_opts: audio_opts.as_ptr(),
        audio_opt_count: audio_opts.len(),
        muxer_opts: muxer_opts.as_ptr(),
        muxer_opt_count: muxer_opts.len(),
        expected_duration_secs: sanitize_non_negative_opt(spec.expected_duration_secs),
        track_progress: i32::from(spec.track_progress),
        progress_cb: spec
            .track_progress
            .then_some(progress_trampoline as unsafe extern "C" fn(c_float, c_double, *mut c_void)),
        cancel_cb: cancel.map(|_| cancel_trampoline as unsafe extern "C" fn(*mut c_void) -> c_int),
        user_data,
    };

    let mut err_buf = [0 as c_char; FORMA_ERR_BUF_SIZE];
    // SAFETY: All pointers in `raw_spec` borrow locals living until after the call returns.
    let status =
        unsafe { raw::forma_media_transcode(&raw_spec, err_buf.as_mut_ptr(), err_buf.len()) };

    if callback_state.panicked.load(Ordering::Acquire) {
        return Err(MediaError::Ffmpeg(
            "internal progress callback panicked during transcode".to_owned(),
        ));
    }
    map_status(status, &err_buf)
}

type ProgressCallbackRef<'a> = &'a mut (dyn FnMut(Option<f32>, f64) + 'a);

struct CallbackState<'a> {
    cancel: Option<&'a AtomicBool>,
    panicked: AtomicBool,
    on_progress: UnsafeCell<Option<ProgressCallbackRef<'a>>>,
}

unsafe extern "C" fn cancel_trampoline(user_data: *mut c_void) -> c_int {
    if user_data.is_null() {
        return 0;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `user_data` points to the live `CallbackState` on the stack of the
        // active FFI call; only atomic fields are read here.
        let state = unsafe { &*(user_data as *const CallbackState<'_>) };
        if state.panicked.load(Ordering::Acquire) {
            return 1;
        }
        c_int::from(
            state
                .cancel
                .is_some_and(|flag| flag.load(Ordering::Acquire)),
        )
    }));
    result.unwrap_or(1)
}

unsafe extern "C" fn progress_trampoline(
    progress: c_float,
    out_time_secs: c_double,
    user_data: *mut c_void,
) {
    if user_data.is_null() {
        return;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `user_data` points to the live `CallbackState` on the stack of the
        // synchronous C call, and `progress_cb` is invoked sequentially on that thread.
        let state = unsafe { &*(user_data as *const CallbackState<'_>) };
        if state.panicked.load(Ordering::Acquire) {
            return;
        }
        let normalized = if progress.is_finite() && progress >= 0.0 {
            Some(progress.clamp(0.0, 0.99))
        } else {
            None
        };
        let out_time = if out_time_secs.is_finite() && out_time_secs >= 0.0 {
            out_time_secs
        } else {
            0.0
        };
        let slot = unsafe { &mut *state.on_progress.get() };
        if let Some(cb) = slot.as_deref_mut() {
            cb(normalized, out_time);
        }
    }));
    if result.is_err() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `user_data` is non-null and points to `CallbackState`; setting an
            // atomic flag ensures `cancel_trampoline` halts FFmpeg promptly.
            let state = unsafe { &*(user_data as *const CallbackState<'_>) };
            state.panicked.store(true, Ordering::Release);
        }));
    }
}

struct OwnedKvOptions {
    _backing: Vec<(CString, CString)>,
    raw: Vec<raw::FormaKvOption>,
}

impl OwnedKvOptions {
    fn from_slice(options: &[KvOption], label: &str) -> Result<Self, MediaError> {
        let mut backing = Vec::with_capacity(options.len());
        for opt in options {
            let key = CString::new(opt.key.as_str()).map_err(|_| {
                MediaError::InvalidArg(format!("{label} key contains interior NUL byte"))
            })?;
            let value = CString::new(opt.value.as_str()).map_err(|_| {
                MediaError::InvalidArg(format!("{label} value contains interior NUL byte"))
            })?;
            backing.push((key, value));
        }
        let raw = backing
            .iter()
            .map(|(k, v)| raw::FormaKvOption {
                key: k.as_ptr(),
                value: v.as_ptr(),
            })
            .collect();
        Ok(Self {
            _backing: backing,
            raw,
        })
    }

    fn as_ptr(&self) -> *const raw::FormaKvOption {
        if self.raw.is_empty() {
            ptr::null()
        } else {
            self.raw.as_ptr()
        }
    }

    fn len(&self) -> usize {
        self.raw.len()
    }
}

fn path_to_cstring(path: &Path, label: &str) -> Result<CString, MediaError> {
    let text = path.to_str().ok_or_else(|| {
        MediaError::InvalidArg(format!("{label} is not valid UTF-8: {}", path.display()))
    })?;
    if text.is_empty() {
        return Err(MediaError::InvalidArg(format!("{label} cannot be empty")));
    }
    CString::new(text)
        .map_err(|_| MediaError::InvalidArg(format!("{label} contains an interior NUL byte")))
}

fn opt_str_to_cstring(value: Option<&str>, label: &str) -> Result<Option<CString>, MediaError> {
    match value {
        Some(text) if !text.is_empty() => CString::new(text)
            .map(Some)
            .map_err(|_| MediaError::InvalidArg(format!("{label} contains an interior NUL byte"))),
        _ => Ok(None),
    }
}

fn opt_cstr_ptr(value: &Option<CString>) -> *const c_char {
    value.as_ref().map_or(ptr::null(), |s| s.as_ptr())
}

fn sanitize_non_negative_opt(value: Option<f64>) -> c_double {
    match value {
        Some(v) if v.is_finite() && v > 0.0 => v,
        _ => 0.0,
    }
}

fn fixed_cstr_to_string(buf: &[c_char]) -> String {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    // SAFETY: `c_char` and `u8` have identical size and alignment (1 byte).
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), len) };
    String::from_utf8_lossy(bytes).trim().to_owned()
}

fn fixed_cstr_to_option(buf: &[c_char]) -> Option<String> {
    let s = fixed_cstr_to_string(buf);
    (!s.is_empty()).then_some(s)
}

fn map_status(status: i32, err_buf: &[c_char]) -> Result<(), MediaError> {
    if status == FORMA_OK {
        return Ok(());
    }
    let detail = fixed_cstr_to_string(err_buf);
    let msg = |fallback: &str| {
        if detail.is_empty() {
            fallback.to_owned()
        } else {
            detail.clone()
        }
    };
    Err(match status {
        FORMA_ERR_CANCELLED => MediaError::Cancelled,
        FORMA_ERR_INVALID_ARG => MediaError::InvalidArg(msg("invalid media argument")),
        FORMA_ERR_IO => MediaError::Io(msg("media I/O error")),
        FORMA_ERR_NO_STREAM => MediaError::NoStream(msg("required media stream not found")),
        FORMA_ERR_UNSUPPORTED => MediaError::Unsupported(msg("unsupported media format or codec")),
        FORMA_ERR_OOM => MediaError::OutOfMemory(msg("media engine out of memory")),
        FORMA_ERR_FFMPEG => MediaError::Ffmpeg(msg("FFmpeg processing error")),
        code => MediaError::Ffmpeg(msg(&format!("FFmpeg engine failed with status {code}"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_c_status_codes_and_error_buffers() {
        let empty = [0 as c_char; FORMA_ERR_BUF_SIZE];
        assert!(map_status(FORMA_OK, &empty).is_ok());
        assert_eq!(
            map_status(FORMA_ERR_CANCELLED, &empty),
            Err(MediaError::Cancelled)
        );
        assert!(matches!(
            map_status(FORMA_ERR_INVALID_ARG, &empty),
            Err(MediaError::InvalidArg(_))
        ));
        assert!(matches!(
            map_status(FORMA_ERR_NO_STREAM, &empty),
            Err(MediaError::NoStream(_))
        ));

        let mut buf = [0 as c_char; 64];
        for (i, b) in b"no audio stream".iter().enumerate() {
            buf[i] = *b as c_char;
        }
        assert_eq!(
            map_status(FORMA_ERR_NO_STREAM, &buf),
            Err(MediaError::NoStream("no audio stream".to_owned()))
        );
    }

    #[test]
    fn rejects_interior_nul_in_paths_and_kv_options() {
        let err = opt_str_to_cstring(Some("bad\0codec"), "video_codec").unwrap_err();
        assert!(matches!(err, MediaError::InvalidArg(_)));

        let kv_err = OwnedKvOptions::from_slice(&[KvOption::new("k\0", "v")], "video_opts")
            .err()
            .expect("expected NUL rejection");
        assert!(matches!(kv_err, MediaError::InvalidArg(_)));
    }

    #[test]
    fn callback_trampolines_handle_cancel_progress_and_null_safely() {
        assert_eq!(unsafe { cancel_trampoline(ptr::null_mut()) }, 0);
        unsafe { progress_trampoline(0.5, 1.0, ptr::null_mut()) };

        let cancel = AtomicBool::new(false);
        let mut observed = Vec::new();
        let mut cb = |progress: Option<f32>, out_time: f64| {
            observed.push((progress, out_time));
        };
        let state = CallbackState {
            cancel: Some(&cancel),
            panicked: AtomicBool::new(false),
            on_progress: UnsafeCell::new(Some(&mut cb)),
        };
        let ptr = (&state as *const CallbackState<'_>) as *mut c_void;

        assert_eq!(unsafe { cancel_trampoline(ptr) }, 0);
        unsafe {
            progress_trampoline(-1.0, 0.5, ptr);
            progress_trampoline(0.42, 2.5, ptr);
            progress_trampoline(1.5, 9.0, ptr);
        }
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(unsafe { cancel_trampoline(ptr) }, 1);

        assert_eq!(
            observed,
            vec![(None, 0.5), (Some(0.42), 2.5), (Some(0.99), 9.0)]
        );
    }

    #[test]
    fn progress_trampoline_catches_panics_and_triggers_cancel() {
        let cancel = AtomicBool::new(false);
        let mut panicking_cb = |_progress: Option<f32>, _out_time: f64| {
            panic!("boom inside progress callback");
        };
        let state = CallbackState {
            cancel: Some(&cancel),
            panicked: AtomicBool::new(false),
            on_progress: UnsafeCell::new(Some(&mut panicking_cb)),
        };
        let ptr = (&state as *const CallbackState<'_>) as *mut c_void;

        unsafe { progress_trampoline(0.25, 1.0, ptr) };
        assert!(state.panicked.load(Ordering::Acquire));
        assert_eq!(unsafe { cancel_trampoline(ptr) }, 1);
    }
}
