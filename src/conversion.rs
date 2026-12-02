use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use anyhow::{Result, anyhow};

use crate::{
    formats::{
        ConversionOptions, MediaKind, OutputFormat, publish_output_with_suffix,
        temporary_output_path,
    },
    media_ffi::{self, MediaError, RemuxSpec, TranscodeSpec},
    notify::UiNotifier,
    video_edit::{VideoEditJobSpec, VideoEditSettings, VideoMetadata},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionItem {
    pub input: PathBuf,
    pub input_kind: MediaKind,
}

#[derive(Debug, Clone)]
pub struct BatchConversionRequest {
    pub items: Vec<ConversionItem>,
    pub format: OutputFormat,
    pub options: ConversionOptions,
}

#[derive(Debug, Clone)]
pub struct VideoEditRequest {
    pub input: PathBuf,
    pub metadata: VideoMetadata,
    pub settings: VideoEditSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversionFailure {
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchSummary {
    pub total: usize,
    pub succeeded: Vec<(PathBuf, PathBuf)>,
    pub failed: Vec<(PathBuf, ConversionFailure)>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConversionEvent {
    FileStarted {
        index: usize,
        total: usize,
        input: PathBuf,
    },
    Progress {
        index: usize,
        total: usize,
        progress: Option<f32>,
    },
    Completed(BatchSummary),
}

pub struct ConversionHandle {
    pub(crate) events: Receiver<ConversionEvent>,
    cancel_requested: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

#[derive(Debug, Clone, Copy)]
struct BatchSlot {
    index: usize,
    total: usize,
}

#[derive(Debug)]
enum FileOutcome {
    Finished(PathBuf),
    Failed(ConversionFailure),
    Cancelled,
}

struct WorkerChannels {
    event_tx: Sender<ConversionEvent>,
    cancel_requested: Arc<AtomicBool>,
}

enum JobOperation {
    Remux(RemuxSpec),
    Transcode(Box<TranscodeSpec>),
}

struct FileJob<'a> {
    input: &'a Path,
    format: OutputFormat,
    output_dir: Option<&'a Path>,
    suffix_tag: &'static str,
    operation: JobOperation,
    track_progress: bool,
    expected_duration: Option<f64>,
}

struct WorkerContext<'a> {
    event_tx: &'a Sender<ConversionEvent>,
    notifier: &'a UiNotifier,
    cancel_requested: &'a AtomicBool,
}

struct ProgressTracker {
    enabled: bool,
    expected_duration: Option<f64>,
    last_progress: f32,
}

impl ProgressTracker {
    fn new(enabled: bool, expected_duration: Option<f64>) -> Self {
        Self {
            enabled,
            expected_duration: expected_duration.and_then(valid_duration),
            last_progress: 0.0,
        }
    }

    fn observe(&mut self, reported_progress: Option<f32>, out_time_secs: f64) -> Option<f32> {
        if !self.enabled {
            return None;
        }
        let raw_ratio = if let Some(duration) = self.expected_duration {
            if out_time_secs.is_finite() && out_time_secs >= 0.0 {
                Some((out_time_secs / duration).clamp(0.0, 0.99) as f32)
            } else {
                reported_progress
                    .filter(|p| p.is_finite() && *p >= 0.0)
                    .map(|p| p.clamp(0.0, 0.99))
            }
        } else {
            reported_progress
                .filter(|p| p.is_finite() && *p >= 0.0)
                .map(|p| p.clamp(0.0, 0.99))
        };

        let ratio = raw_ratio?;
        let next = ratio.max(self.last_progress);
        if next > self.last_progress {
            self.last_progress = next;
            Some(next)
        } else {
            None
        }
    }
}

fn spawn_worker_handle<F>(worker: F) -> ConversionHandle
where
    F: FnOnce(WorkerChannels) + Send + 'static,
{
    let (event_tx, events) = mpsc::channel();
    let cancel_requested = Arc::new(AtomicBool::new(false));

    let channels = WorkerChannels {
        event_tx,
        cancel_requested: Arc::clone(&cancel_requested),
    };
    let join = thread::spawn(move || worker(channels));

    ConversionHandle {
        events,
        cancel_requested,
        join: Some(join),
    }
}

pub fn spawn_conversion(request: BatchConversionRequest, notifier: UiNotifier) -> ConversionHandle {
    spawn_worker_handle(move |channels| {
        run_worker(
            request,
            channels.event_tx,
            notifier,
            channels.cancel_requested,
        );
    })
}

pub fn spawn_video_edit(request: VideoEditRequest, notifier: UiNotifier) -> ConversionHandle {
    spawn_worker_handle(move |channels| {
        run_video_edit_worker(
            request,
            channels.event_tx,
            notifier,
            channels.cancel_requested,
        );
    })
}

impl ConversionHandle {
    pub fn cancel(&self) -> Result<()> {
        self.cancel_requested.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub(crate) fn join(&mut self) -> Result<()> {
        let Some(join) = self.join.take() else {
            return Ok(());
        };
        join.join()
            .map_err(|_| anyhow!("FFmpeg conversion worker panicked"))
    }
}

impl Drop for ConversionHandle {
    fn drop(&mut self) {
        if self.join.is_some() {
            let _ = self.cancel();
            let _ = self.join();
        }
    }
}

fn run_worker(
    request: BatchConversionRequest,
    event_tx: Sender<ConversionEvent>,
    notifier: UiNotifier,
    cancel_requested: Arc<AtomicBool>,
) {
    let total = request.items.len();

    if total == 0 {
        send_completed_summary(
            &event_tx,
            &notifier,
            BatchSummary {
                total,
                succeeded: Vec::new(),
                failed: Vec::new(),
                cancelled: cancel_requested.load(Ordering::SeqCst),
            },
        );
        return;
    }

    if cancel_requested.load(Ordering::SeqCst) {
        send_completed_summary(
            &event_tx,
            &notifier,
            BatchSummary {
                total,
                succeeded: Vec::new(),
                failed: Vec::new(),
                cancelled: true,
            },
        );
        return;
    }

    if let Err(error) = validate_output_dir(request.options.output_dir.as_deref()) {
        send_single_failure(
            &event_tx,
            &notifier,
            total,
            request.items[0].input.clone(),
            ConversionFailure::Other(format!("{error:#}")),
        );
        return;
    }

    let ctx = WorkerContext {
        event_tx: &event_tx,
        notifier: &notifier,
        cancel_requested: &cancel_requested,
    };

    let jobs = request
        .items
        .iter()
        .map(|item| {
            let spec = request
                .format
                .transcode_spec(item.input_kind, &request.options);
            FileJob {
                input: &item.input,
                format: request.format,
                output_dir: request.options.output_dir.as_deref(),
                suffix_tag: "converted",
                track_progress: spec.track_progress,
                operation: JobOperation::Transcode(Box::new(spec)),
                expected_duration: None,
            }
        })
        .collect::<Vec<_>>();

    let summary = execute_jobs(&ctx, &jobs);
    send_completed_summary(&event_tx, &notifier, summary);
}

fn run_video_edit_worker(
    request: VideoEditRequest,
    event_tx: Sender<ConversionEvent>,
    notifier: UiNotifier,
    cancel_requested: Arc<AtomicBool>,
) {
    const TOTAL: usize = 1;

    if cancel_requested.load(Ordering::SeqCst) {
        send_completed_summary(
            &event_tx,
            &notifier,
            BatchSummary {
                total: TOTAL,
                succeeded: Vec::new(),
                failed: Vec::new(),
                cancelled: true,
            },
        );
        return;
    }

    if !request
        .settings
        .is_valid_range(request.metadata.duration_secs)
    {
        send_single_failure(
            &event_tx,
            &notifier,
            TOTAL,
            request.input,
            ConversionFailure::Other(format!(
                "invalid video trim range: start {:.3}s to end {:.3}s (video duration {:.3}s)",
                request.settings.start_secs,
                request.settings.end_secs,
                request.metadata.duration_secs,
            )),
        );
        return;
    }

    if let Err(error) = validate_output_dir(request.settings.output_dir.as_deref()) {
        send_single_failure(
            &event_tx,
            &notifier,
            TOTAL,
            request.input,
            ConversionFailure::Other(format!("{error:#}")),
        );
        return;
    }

    let expected_duration = Some(request.settings.expected_output_duration(&request.metadata));
    let operation = match request.settings.build_job_spec(&request.metadata) {
        VideoEditJobSpec::Remux(spec) => JobOperation::Remux(spec),
        VideoEditJobSpec::Transcode(spec) => JobOperation::Transcode(spec),
    };

    let ctx = WorkerContext {
        event_tx: &event_tx,
        notifier: &notifier,
        cancel_requested: &cancel_requested,
    };

    let job = FileJob {
        input: &request.input,
        format: request.settings.output_format,
        output_dir: request.settings.output_dir.as_deref(),
        suffix_tag: "edited",
        operation,
        track_progress: true,
        expected_duration,
    };

    let summary = execute_jobs(&ctx, &[job]);
    send_completed_summary(&event_tx, &notifier, summary);
}

fn execute_jobs(ctx: &WorkerContext<'_>, jobs: &[FileJob<'_>]) -> BatchSummary {
    let total = jobs.len();
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    for (index, job) in jobs.iter().enumerate() {
        if ctx.cancel_requested.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }

        send_event(
            ctx.event_tx,
            ctx.notifier,
            ConversionEvent::FileStarted {
                index,
                total,
                input: job.input.to_path_buf(),
            },
        );
        send_event(
            ctx.event_tx,
            ctx.notifier,
            ConversionEvent::Progress {
                index,
                total,
                progress: None,
            },
        );

        match run_file(ctx, job, BatchSlot { index, total }) {
            FileOutcome::Finished(output) => {
                succeeded.push((job.input.to_path_buf(), output));
            }
            FileOutcome::Cancelled => {
                cancelled = true;
                break;
            }
            FileOutcome::Failed(failure) => {
                failed.push((job.input.to_path_buf(), failure));
            }
        }
    }

    BatchSummary {
        total,
        succeeded,
        failed,
        cancelled,
    }
}

fn send_completed_summary(
    event_tx: &Sender<ConversionEvent>,
    notifier: &UiNotifier,
    summary: BatchSummary,
) {
    send_event(event_tx, notifier, ConversionEvent::Completed(summary));
}

fn send_single_failure(
    event_tx: &Sender<ConversionEvent>,
    notifier: &UiNotifier,
    total: usize,
    input: PathBuf,
    failure: ConversionFailure,
) {
    send_completed_summary(
        event_tx,
        notifier,
        BatchSummary {
            total,
            succeeded: Vec::new(),
            failed: vec![(input, failure)],
            cancelled: false,
        },
    );
}

fn validate_output_dir(output_dir: Option<&Path>) -> Result<()> {
    let Some(dir) = output_dir else {
        return Ok(());
    };
    if !dir.is_dir() {
        return Err(anyhow!(
            "output directory does not exist or is not a directory: {}",
            dir.display()
        ));
    }
    Ok(())
}

fn run_file(ctx: &WorkerContext<'_>, job: &FileJob<'_>, slot: BatchSlot) -> FileOutcome {
    let temporary_path = match temporary_output_path(job.input, job.format, job.output_dir) {
        Ok(path) => path,
        Err(error) => {
            return FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}")));
        }
    };

    if ctx.cancel_requested.load(Ordering::SeqCst) {
        return FileOutcome::Cancelled;
    }

    let mut progress_tracker = ProgressTracker::new(job.track_progress, job.expected_duration);
    let mut on_progress = |reported: Option<f32>, out_time_secs: f64| {
        if let Some(ratio) = progress_tracker.observe(reported, out_time_secs) {
            send_event(
                ctx.event_tx,
                ctx.notifier,
                ConversionEvent::Progress {
                    index: slot.index,
                    total: slot.total,
                    progress: Some(ratio),
                },
            );
        }
    };

    let result = match &job.operation {
        JobOperation::Remux(spec) => media_ffi::remux_trim(
            job.input,
            &temporary_path,
            spec,
            Some(ctx.cancel_requested),
            &mut on_progress,
        ),
        JobOperation::Transcode(spec) => media_ffi::transcode(
            job.input,
            &temporary_path,
            spec,
            Some(ctx.cancel_requested),
            &mut on_progress,
        ),
    };

    if let Err(error) = result {
        remove_temporary_file(&temporary_path);
        if matches!(error, MediaError::Cancelled) || ctx.cancel_requested.load(Ordering::SeqCst) {
            return FileOutcome::Cancelled;
        }
        return FileOutcome::Failed(ConversionFailure::Other(error.to_string()));
    }

    if ctx.cancel_requested.load(Ordering::SeqCst) {
        remove_temporary_file(&temporary_path);
        return FileOutcome::Cancelled;
    }

    let output_is_nonempty = std::fs::metadata(&temporary_path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0);
    if !output_is_nonempty {
        remove_temporary_file(&temporary_path);
        return FileOutcome::Failed(ConversionFailure::Other(
            "FFmpeg completed without producing a non-empty output file".to_owned(),
        ));
    }

    match publish_output_with_suffix(
        &temporary_path,
        job.input,
        job.format,
        job.output_dir,
        job.suffix_tag,
    ) {
        Ok(output) => FileOutcome::Finished(output),
        Err(error) => {
            remove_temporary_file(&temporary_path);
            FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}")))
        }
    }
}

fn valid_duration(duration: f64) -> Option<f64> {
    (duration.is_finite() && duration > 0.0).then_some(duration)
}

fn send_event(event_tx: &Sender<ConversionEvent>, notifier: &UiNotifier, event: ConversionEvent) {
    if event_tx.send(event).is_ok() {
        notifier.notify();
    }
}

fn remove_temporary_file(path: &Path) {
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::atomic::AtomicU64};

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let counter = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "forma-conversion-test-{}-{counter}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn progress_tracker_respects_enabled_flag_clamping_and_monotonicity() {
        let mut disabled = ProgressTracker::new(false, None);
        assert_eq!(disabled.observe(Some(0.5), 5.0), None);

        let mut enabled = ProgressTracker::new(true, None);
        assert_eq!(enabled.observe(None, 1.0), None);
        assert_eq!(enabled.observe(Some(-1.0), 1.0), None);
        let half = enabled.observe(Some(0.5), 5.0).expect("midpoint progress");
        assert!((half - 0.5).abs() < 0.0001);
        assert_eq!(enabled.observe(Some(0.4), 4.0), None);
        let clamped = enabled.observe(Some(1.5), 20.0).expect("clamped progress");
        assert!((clamped - 0.99).abs() < 0.0001);
    }

    #[test]
    fn progress_tracker_uses_expected_duration_for_trimmed_and_speed_edits() {
        let mut trimmed = ProgressTracker::new(true, Some(10.0));
        let half = trimmed.observe(Some(0.1), 5.0).expect("trimmed midpoint");
        assert!((half - 0.5).abs() < 0.0001, "{half} != 0.5");
        assert_eq!(trimmed.observe(Some(0.9), 4.0), None);
        let near_end = trimmed.observe(Some(0.9), 10.0).expect("trimmed clamped");
        assert!((near_end - 0.99).abs() < 0.0001, "{near_end} != 0.99");

        // 10s clip at 2x speed => 5s expected output duration.
        let mut sped_up = ProgressTracker::new(true, Some(5.0));
        let half_speed = sped_up.observe(None, 2.5).expect("speed midpoint");
        assert!((half_speed - 0.5).abs() < 0.0001, "{half_speed} != 0.5");
        let end_speed = sped_up.observe(None, 5.0).expect("speed clamped");
        assert!((end_speed - 0.99).abs() < 0.0001, "{end_speed} != 0.99");

        // Non-positive expected duration falls back to reported ratio.
        let mut fallback = ProgressTracker::new(true, Some(0.0));
        let quarter = fallback.observe(Some(0.25), 5.0).expect("fallback ratio");
        assert!((quarter - 0.25).abs() < 0.0001, "{quarter} != 0.25");
    }

    #[test]
    fn validates_optional_output_directory() {
        let directory = TestDirectory::new();
        let file = directory.path().join("not-a-dir.txt");
        fs::write(&file, b"hello").expect("write test file");
        let missing = directory.path().join("missing-dir");

        assert!(validate_output_dir(None).is_ok());
        assert!(validate_output_dir(Some(directory.path())).is_ok());
        assert!(validate_output_dir(Some(&file)).is_err());
        assert!(validate_output_dir(Some(&missing)).is_err());
    }

    #[test]
    fn empty_batch_completes_immediately() {
        let mut handle = spawn_conversion(
            BatchConversionRequest {
                items: Vec::new(),
                format: OutputFormat::Png,
                options: ConversionOptions::default(),
            },
            UiNotifier::noop(),
        );
        handle.join().expect("join empty batch worker");

        let events = handle.events.try_iter().collect::<Vec<_>>();
        assert_eq!(
            events,
            vec![ConversionEvent::Completed(BatchSummary {
                total: 0,
                succeeded: Vec::new(),
                failed: Vec::new(),
                cancelled: false,
            })]
        );
    }

    #[test]
    fn invalid_output_dir_fails_cleanly() {
        let directory = TestDirectory::new();
        let missing = directory.path().join("does-not-exist");
        let first_input = directory.path().join("first.png");
        let second_input = directory.path().join("second.png");

        let mut handle = spawn_conversion(
            BatchConversionRequest {
                items: vec![
                    ConversionItem {
                        input: first_input.clone(),
                        input_kind: MediaKind::Image,
                    },
                    ConversionItem {
                        input: second_input,
                        input_kind: MediaKind::Image,
                    },
                ],
                format: OutputFormat::Jpg,
                options: ConversionOptions {
                    output_dir: Some(missing),
                    ..ConversionOptions::default()
                },
            },
            UiNotifier::noop(),
        );
        handle.join().expect("join worker");

        let events = handle.events.try_iter().collect::<Vec<_>>();
        assert_eq!(events.len(), 1);
        let ConversionEvent::Completed(summary) = &events[0] else {
            panic!("expected terminal Completed event, got {:?}", events[0]);
        };
        assert_eq!(summary.total, 2);
        assert!(summary.succeeded.is_empty());
        assert!(!summary.cancelled);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].0, first_input);
        let ConversionFailure::Other(message) = &summary.failed[0].1;
        assert!(
            message.contains("output directory"),
            "unexpected error message: {message}"
        );
    }

    #[test]
    fn pre_cancelled_batch_skips_all_items() {
        let (event_tx, events) = mpsc::channel();
        let cancel_requested = Arc::new(AtomicBool::new(true));

        run_worker(
            BatchConversionRequest {
                items: vec![
                    ConversionItem {
                        input: PathBuf::from("a.mp4"),
                        input_kind: MediaKind::Video,
                    },
                    ConversionItem {
                        input: PathBuf::from("b.mp4"),
                        input_kind: MediaKind::Video,
                    },
                ],
                format: OutputFormat::Mp3,
                options: ConversionOptions::default(),
            },
            event_tx,
            UiNotifier::noop(),
            cancel_requested,
        );

        let received = events.try_iter().collect::<Vec<_>>();
        assert_eq!(
            received,
            vec![ConversionEvent::Completed(BatchSummary {
                total: 2,
                succeeded: Vec::new(),
                failed: Vec::new(),
                cancelled: true,
            })]
        );
    }

    #[test]
    fn cancel_sets_flag_idempotently() {
        let (_event_tx, events) = mpsc::channel();
        let handle = ConversionHandle {
            events,
            cancel_requested: Arc::new(AtomicBool::new(false)),
            join: None,
        };

        handle.cancel().expect("first cancel succeeds");
        assert!(handle.cancel_requested.load(Ordering::SeqCst));
        handle.cancel().expect("repeat cancel succeeds");
        assert!(handle.cancel_requested.load(Ordering::SeqCst));
    }

    fn sample_video_metadata() -> VideoMetadata {
        VideoMetadata {
            duration_secs: 10.0,
            width: Some(1280),
            height: Some(720),
            has_audio: true,
            source_format: OutputFormat::Mp4,
        }
    }

    #[test]
    fn video_edit_rejects_invalid_trim_range() {
        let directory = TestDirectory::new();
        let input = directory.path().join("clip.mp4");
        let metadata = sample_video_metadata();

        for (start, end) in [(5.0, 5.0), (6.0, 2.0)] {
            let mut settings = VideoEditSettings::for_metadata(&metadata, None);
            settings.start_secs = start;
            settings.end_secs = end;

            let mut handle = spawn_video_edit(
                VideoEditRequest {
                    input: input.clone(),
                    metadata: metadata.clone(),
                    settings,
                },
                UiNotifier::noop(),
            );
            handle.join().expect("join video edit worker");

            let events = handle.events.try_iter().collect::<Vec<_>>();
            assert_eq!(events.len(), 1);
            let ConversionEvent::Completed(summary) = &events[0] else {
                panic!("expected terminal Completed event, got {:?}", events[0]);
            };
            assert_eq!(summary.total, 1);
            assert!(summary.succeeded.is_empty());
            assert!(!summary.cancelled);
            assert_eq!(summary.failed.len(), 1);
            assert_eq!(summary.failed[0].0, input);
            let ConversionFailure::Other(message) = &summary.failed[0].1;
            assert!(
                message.contains("trim range"),
                "unexpected error message: {message}"
            );
        }
    }

    #[test]
    fn video_edit_rejects_invalid_output_dir() {
        let directory = TestDirectory::new();
        let missing = directory.path().join("does-not-exist");
        let input = directory.path().join("clip.mp4");
        let metadata = sample_video_metadata();
        let settings = VideoEditSettings::for_metadata(&metadata, Some(missing));

        let mut handle = spawn_video_edit(
            VideoEditRequest {
                input: input.clone(),
                metadata,
                settings,
            },
            UiNotifier::noop(),
        );
        handle.join().expect("join video edit worker");

        let events = handle.events.try_iter().collect::<Vec<_>>();
        assert_eq!(events.len(), 1);
        let ConversionEvent::Completed(summary) = &events[0] else {
            panic!("expected terminal Completed event, got {:?}", events[0]);
        };
        assert_eq!(summary.total, 1);
        assert!(summary.succeeded.is_empty());
        assert!(!summary.cancelled);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].0, input);
        let ConversionFailure::Other(message) = &summary.failed[0].1;
        assert!(
            message.contains("output directory"),
            "unexpected error message: {message}"
        );
    }

    #[test]
    fn pre_cancelled_video_edit_completes_without_processing() {
        let (event_tx, events) = mpsc::channel();
        let cancel_requested = Arc::new(AtomicBool::new(true));
        let metadata = sample_video_metadata();
        let settings = VideoEditSettings::for_metadata(&metadata, None);

        run_video_edit_worker(
            VideoEditRequest {
                input: PathBuf::from("clip.mp4"),
                metadata,
                settings,
            },
            event_tx,
            UiNotifier::noop(),
            cancel_requested,
        );

        let received = events.try_iter().collect::<Vec<_>>();
        assert_eq!(
            received,
            vec![ConversionEvent::Completed(BatchSummary {
                total: 1,
                succeeded: Vec::new(),
                failed: Vec::new(),
                cancelled: true,
            })]
        );
    }
}

#[cfg(test)]
mod e2e_tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU64, Ordering},
            mpsc,
        },
        time::Duration,
    };

    use image::{ImageBuffer, Rgb};

    use crate::{
        formats::{
            AUDIO_FORMATS, ConversionOptions, IMAGE_FORMATS, ImageScalePreset, MediaKind,
            OutputFormat, QualityPreset, QualitySetting, VIDEO_FORMATS, VideoResolutionPreset,
        },
        media_ffi::{self, MediaError},
        notify::UiNotifier,
        video_edit::{
            CropRatio, ProbeEvent, Rotation, SpeedPreset, THUMBNAIL_HEIGHT, THUMBNAIL_WIDTH,
            ThumbnailSlot, VideoEditSettings, VideoMetadata, spawn_thumbnail_extract,
            spawn_video_probe,
        },
    };

    use super::{
        BatchConversionRequest, BatchSummary, ConversionEvent, ConversionItem, VideoEditRequest,
        spawn_conversion, spawn_video_edit,
    };

    static E2E_DIR_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct E2eDir(PathBuf);

    impl E2eDir {
        fn new(label: &str) -> Self {
            let id = E2E_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("forma-e2e-{label}-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).expect("create e2e temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn subdir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).expect("create e2e subdir");
            path
        }
    }

    impl Drop for E2eDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_synthetic_png(path: &Path, width: u32, height: u32) {
        let img = ImageBuffer::from_fn(width, height, |x, y| {
            let r = ((x * 255) / width.max(1)) as u8;
            let g = ((y * 255) / height.max(1)) as u8;
            let b = (((x + y) * 127) / (width + height).max(1)) as u8;
            Rgb([r, g, b])
        });
        img.save(path).expect("write synthetic PNG");
    }

    fn write_synthetic_wav(path: &Path, duration_secs: f64, sample_rate: u32) {
        let channels: u16 = 2;
        let bits_per_sample: u16 = 16;
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let num_samples = (duration_secs * f64::from(sample_rate)).round() as u32;
        let data_bytes = num_samples * u32::from(block_align);

        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16_u32.to_le_bytes());
        buf.extend_from_slice(&1_u16.to_le_bytes()); // PCM
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&byte_rate.to_le_bytes());
        buf.extend_from_slice(&block_align.to_le_bytes());
        buf.extend_from_slice(&bits_per_sample.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());

        for i in 0..num_samples {
            let t = f64::from(i) / f64::from(sample_rate);
            let left = ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 14_000.0) as i16;
            let right = ((2.0 * std::f64::consts::PI * 660.0 * t).sin() * 14_000.0) as i16;
            buf.extend_from_slice(&left.to_le_bytes());
            buf.extend_from_slice(&right.to_le_bytes());
        }

        fs::write(path, &buf).expect("write synthetic WAV");
    }

    fn append_riff_chunk(out: &mut Vec<u8>, fourcc: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(fourcc);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
    }

    fn make_riff_list(list_type: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + body.len() + 1);
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(list_type);
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    /// Writes a spec-compliant RIFF AVI 1.0 file with uncompressed BI_RGB BGR24 video
    /// and optional 48kHz stereo PCM_S16LE audio + `idx1` seek index.
    fn write_synthetic_avi(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        num_frames: u32,
        with_audio: bool,
    ) {
        let row_stride = ((width * 3) + 3) & !3;
        let frame_bytes = row_stride * height;

        let sample_rate: u32 = 48_000;
        let audio_block_align: u32 = 4; // 2 ch * 16-bit
        let samples_per_frame = sample_rate / fps;
        let audio_chunk_bytes = samples_per_frame * audio_block_align;
        let total_audio_samples = samples_per_frame * num_frames;

        // avih (56 bytes)
        let mut avih = Vec::with_capacity(56);
        avih.extend_from_slice(&(1_000_000_u32 / fps).to_le_bytes()); // dwMicroSecPerFrame
        avih.extend_from_slice(&(frame_bytes * fps).to_le_bytes()); // dwMaxBytesPerSec
        avih.extend_from_slice(&0_u32.to_le_bytes()); // dwPaddingGranularity
        avih.extend_from_slice(&0x10_u32.to_le_bytes()); // dwFlags (AVIF_HASINDEX)
        avih.extend_from_slice(&num_frames.to_le_bytes()); // dwTotalFrames
        avih.extend_from_slice(&0_u32.to_le_bytes()); // dwInitialFrames
        avih.extend_from_slice(&(if with_audio { 2_u32 } else { 1_u32 }).to_le_bytes());
        avih.extend_from_slice(&frame_bytes.to_le_bytes()); // dwSuggestedBufferSize
        avih.extend_from_slice(&width.to_le_bytes());
        avih.extend_from_slice(&height.to_le_bytes());
        avih.extend_from_slice(&[0_u8; 16]); // dwReserved[4]

        // Video strl
        let mut v_strh = Vec::with_capacity(56);
        v_strh.extend_from_slice(b"vids");
        v_strh.extend_from_slice(b"DIB ");
        v_strh.extend_from_slice(&0_u32.to_le_bytes()); // dwFlags
        v_strh.extend_from_slice(&0_u32.to_le_bytes()); // wPriority + wLanguage
        v_strh.extend_from_slice(&0_u32.to_le_bytes()); // dwInitialFrames
        v_strh.extend_from_slice(&1_u32.to_le_bytes()); // dwScale
        v_strh.extend_from_slice(&fps.to_le_bytes()); // dwRate
        v_strh.extend_from_slice(&0_u32.to_le_bytes()); // dwStart
        v_strh.extend_from_slice(&num_frames.to_le_bytes()); // dwLength
        v_strh.extend_from_slice(&frame_bytes.to_le_bytes());
        v_strh.extend_from_slice(&0xFFFF_FFFF_u32.to_le_bytes()); // dwQuality
        v_strh.extend_from_slice(&0_u32.to_le_bytes()); // dwSampleSize
        v_strh.extend_from_slice(&0_i16.to_le_bytes());
        v_strh.extend_from_slice(&0_i16.to_le_bytes());
        v_strh.extend_from_slice(&(width as i16).to_le_bytes());
        v_strh.extend_from_slice(&(height as i16).to_le_bytes());

        let mut v_strf = Vec::with_capacity(40);
        v_strf.extend_from_slice(&40_u32.to_le_bytes()); // biSize
        v_strf.extend_from_slice(&(width as i32).to_le_bytes());
        v_strf.extend_from_slice(&(height as i32).to_le_bytes());
        v_strf.extend_from_slice(&1_u16.to_le_bytes()); // biPlanes
        v_strf.extend_from_slice(&24_u16.to_le_bytes()); // biBitCount
        v_strf.extend_from_slice(&0_u32.to_le_bytes()); // BI_RGB
        v_strf.extend_from_slice(&frame_bytes.to_le_bytes());
        v_strf.extend_from_slice(&0_i32.to_le_bytes());
        v_strf.extend_from_slice(&0_i32.to_le_bytes());
        v_strf.extend_from_slice(&0_u32.to_le_bytes());
        v_strf.extend_from_slice(&0_u32.to_le_bytes());

        let mut v_strl_body = Vec::new();
        append_riff_chunk(&mut v_strl_body, b"strh", &v_strh);
        append_riff_chunk(&mut v_strl_body, b"strf", &v_strf);
        let v_strl = make_riff_list(b"strl", &v_strl_body);

        let mut hdrl_body = Vec::new();
        append_riff_chunk(&mut hdrl_body, b"avih", &avih);
        hdrl_body.extend_from_slice(&v_strl);

        if with_audio {
            let byte_rate = sample_rate * audio_block_align;
            let mut a_strh = Vec::with_capacity(56);
            a_strh.extend_from_slice(b"auds");
            a_strh.extend_from_slice(&[0_u8; 4]);
            a_strh.extend_from_slice(&0_u32.to_le_bytes());
            a_strh.extend_from_slice(&0_u32.to_le_bytes());
            a_strh.extend_from_slice(&0_u32.to_le_bytes());
            a_strh.extend_from_slice(&audio_block_align.to_le_bytes()); // dwScale
            a_strh.extend_from_slice(&byte_rate.to_le_bytes()); // dwRate
            a_strh.extend_from_slice(&0_u32.to_le_bytes()); // dwStart
            a_strh.extend_from_slice(&total_audio_samples.to_le_bytes()); // dwLength
            a_strh.extend_from_slice(&audio_chunk_bytes.to_le_bytes());
            a_strh.extend_from_slice(&0xFFFF_FFFF_u32.to_le_bytes());
            a_strh.extend_from_slice(&audio_block_align.to_le_bytes());
            a_strh.extend_from_slice(&[0_u8; 8]);

            let mut a_strf = Vec::with_capacity(18);
            a_strf.extend_from_slice(&1_u16.to_le_bytes()); // WAVE_FORMAT_PCM
            a_strf.extend_from_slice(&2_u16.to_le_bytes()); // stereo
            a_strf.extend_from_slice(&sample_rate.to_le_bytes());
            a_strf.extend_from_slice(&byte_rate.to_le_bytes());
            a_strf.extend_from_slice(&(audio_block_align as u16).to_le_bytes());
            a_strf.extend_from_slice(&16_u16.to_le_bytes());
            a_strf.extend_from_slice(&0_u16.to_le_bytes()); // cbSize

            let mut a_strl_body = Vec::new();
            append_riff_chunk(&mut a_strl_body, b"strh", &a_strh);
            append_riff_chunk(&mut a_strl_body, b"strf", &a_strf);
            hdrl_body.extend_from_slice(&make_riff_list(b"strl", &a_strl_body));
        }

        let hdrl = make_riff_list(b"hdrl", &hdrl_body);

        // movi + idx1
        let mut movi_body = Vec::new();
        let mut idx1_payload = Vec::new();
        let mut frame_buf = vec![0_u8; frame_bytes as usize];
        let mut audio_buf = Vec::with_capacity(audio_chunk_bytes as usize);
        let mut sample_cursor: u32 = 0;

        for f in 0..num_frames {
            // Distinct moving color bar pattern per frame so thumbnails & transforms are verifiable.
            for y in 0..height {
                let row_offset = (y * row_stride) as usize;
                for x in 0..width {
                    let px = row_offset + (x * 3) as usize;
                    let b = (((x + f * 7) * 4) & 0xFF) as u8;
                    let g = (((y + f * 5) * 4) & 0xFF) as u8;
                    let r = ((f * 13 + x * 2) & 0xFF) as u8;
                    frame_buf[px] = b;
                    frame_buf[px + 1] = g;
                    frame_buf[px + 2] = r;
                }
            }
            let v_offset = 4 + movi_body.len() as u32;
            append_riff_chunk(&mut movi_body, b"00db", &frame_buf);
            idx1_payload.extend_from_slice(b"00db");
            idx1_payload.extend_from_slice(&0x10_u32.to_le_bytes()); // AVIIF_KEYFRAME
            idx1_payload.extend_from_slice(&v_offset.to_le_bytes());
            idx1_payload.extend_from_slice(&(frame_buf.len() as u32).to_le_bytes());

            if with_audio {
                audio_buf.clear();
                for _ in 0..samples_per_frame {
                    let t = f64::from(sample_cursor) / f64::from(sample_rate);
                    let left = ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 12_000.0) as i16;
                    let right = ((2.0 * std::f64::consts::PI * 554.0 * t).sin() * 12_000.0) as i16;
                    audio_buf.extend_from_slice(&left.to_le_bytes());
                    audio_buf.extend_from_slice(&right.to_le_bytes());
                    sample_cursor += 1;
                }
                let a_offset = 4 + movi_body.len() as u32;
                append_riff_chunk(&mut movi_body, b"01wb", &audio_buf);
                idx1_payload.extend_from_slice(b"01wb");
                idx1_payload.extend_from_slice(&0x10_u32.to_le_bytes());
                idx1_payload.extend_from_slice(&a_offset.to_le_bytes());
                idx1_payload.extend_from_slice(&(audio_buf.len() as u32).to_le_bytes());
            }
        }

        let movi = make_riff_list(b"movi", &movi_body);
        let mut idx1 = Vec::new();
        append_riff_chunk(&mut idx1, b"idx1", &idx1_payload);

        let riff_payload_len = (4 + hdrl.len() + movi.len() + idx1.len()) as u32;
        let mut file = Vec::with_capacity(8 + riff_payload_len as usize);
        file.extend_from_slice(b"RIFF");
        file.extend_from_slice(&riff_payload_len.to_le_bytes());
        file.extend_from_slice(b"AVI ");
        file.extend_from_slice(&hdrl);
        file.extend_from_slice(&movi);
        file.extend_from_slice(&idx1);
        fs::write(path, &file).expect("write synthetic AVI");
    }

    fn run_conversion_sync(
        items: Vec<ConversionItem>,
        format: OutputFormat,
        options: ConversionOptions,
    ) -> BatchSummary {
        let mut handle = spawn_conversion(
            BatchConversionRequest {
                items,
                format,
                options,
            },
            UiNotifier::noop(),
        );
        handle.join().expect("conversion worker should not panic");
        let events: Vec<_> = handle.events.try_iter().collect();
        events
            .into_iter()
            .find_map(|ev| match ev {
                ConversionEvent::Completed(summary) => Some(summary),
                _ => None,
            })
            .expect("conversion must emit Completed summary")
    }

    fn run_video_edit_sync(
        input: PathBuf,
        metadata: VideoMetadata,
        settings: VideoEditSettings,
    ) -> BatchSummary {
        let mut handle = spawn_video_edit(
            VideoEditRequest {
                input,
                metadata,
                settings,
            },
            UiNotifier::noop(),
        );
        handle.join().expect("video edit worker should not panic");
        let events: Vec<_> = handle.events.try_iter().collect();
        events
            .into_iter()
            .find_map(|ev| match ev {
                ConversionEvent::Completed(summary) => Some(summary),
                _ => None,
            })
            .expect("video edit must emit Completed summary")
    }

    fn assert_no_temp_files(dir: &Path) {
        let leftovers: Vec<_> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".forma-part-"))
            .map(|entry| entry.path())
            .collect();
        assert!(
            leftovers.is_empty(),
            "found leftover temporary files: {leftovers:?}"
        );
    }

    #[test]
    fn e2e_ffmpeg_version_probe_and_thumbnails() {
        let version = media_ffi::ffmpeg_version();
        assert!(
            version.contains("7.1"),
            "expected statically linked FFmpeg 7.1.x, got {version:?}"
        );

        let dir = E2eDir::new("probe-thumb");
        let avi_path = dir.path().join("source.avi");
        write_synthetic_avi(&avi_path, 128, 96, 10, 20, true); // 2.0s

        // Transcode synthetic AVI -> MP4 first to test real H.264/AAC probe & thumbnails.
        let summary = run_conversion_sync(
            vec![ConversionItem {
                input: avi_path,
                input_kind: MediaKind::Video,
            }],
            OutputFormat::Mp4,
            ConversionOptions::default(),
        );
        assert!(
            summary.failed.is_empty(),
            "MP4 encode failed: {:?}",
            summary.failed
        );
        let mp4_path = summary.succeeded[0].1.clone();

        // Direct FFI probe
        let info = media_ffi::probe(&mp4_path).expect("probe MP4");
        assert!(info.has_video);
        assert!(info.has_audio);
        assert_eq!(info.width, Some(128));
        assert_eq!(info.height, Some(96));
        let duration = info.duration_secs.expect("MP4 duration");
        assert!(
            (duration - 2.0).abs() < 0.35,
            "expected ~2.0s duration, got {duration}"
        );

        // Async spawn_video_probe worker
        let (probe_tx, probe_rx) = mpsc::channel();
        spawn_video_probe(42, mp4_path.clone(), probe_tx, UiNotifier::noop());
        let ProbeEvent::Finished { request_id, result } = probe_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("receive probe event");
        assert_eq!(request_id, 42);
        let meta = result.expect("spawn_video_probe metadata");
        assert_eq!(meta.width, Some(128));
        assert_eq!(meta.height, Some(96));
        assert!(meta.has_audio);
        assert_eq!(meta.source_format, OutputFormat::Mp4);

        // Thumbnails at start, mid, and EOF boundary
        for (slot, ts) in [
            (ThumbnailSlot::Start, 0.0),
            (ThumbnailSlot::Start, 1.0),
            (ThumbnailSlot::End, meta.duration_secs),
        ] {
            let (tx, rx) = mpsc::channel();
            spawn_thumbnail_extract(
                7,
                slot,
                mp4_path.clone(),
                ts,
                meta.duration_secs,
                tx,
                UiNotifier::noop(),
            );
            let ev = rx
                .recv_timeout(Duration::from_secs(10))
                .expect("receive thumbnail event");
            let frame = ev.result.expect("thumbnail should succeed");
            assert_eq!(frame.width, THUMBNAIL_WIDTH);
            assert_eq!(frame.height, THUMBNAIL_HEIGHT);
            assert_eq!(frame.rgba.len(), THUMBNAIL_WIDTH * THUMBNAIL_HEIGHT * 4);
            // Verify non-uniform decoded image (not all #1E1E1E background or all zeros).
            let has_non_bg = frame
                .rgba
                .chunks_exact(4)
                .any(|px| px[0] != 0x1E || px[1] != 0x1E || px[2] != 0x1E);
            assert!(
                has_non_bg,
                "thumbnail at {ts}s should contain decoded video pixels"
            );
        }

        // Nonexistent / corrupt probe errors cleanly
        assert!(media_ffi::probe(&dir.path().join("missing.mp4")).is_err());
        let corrupt = dir.path().join("corrupt.mp4");
        fs::write(&corrupt, b"not a valid media file").expect("write corrupt file");
        assert!(media_ffi::probe(&corrupt).is_err());
    }

    #[test]
    fn e2e_all_image_formats_and_resize() {
        let dir = E2eDir::new("images");
        let input = dir.path().join("sample.png");
        write_synthetic_png(&input, 64, 48);

        for &format in IMAGE_FORMATS {
            let out_dir = dir.subdir(&format!("out_{}", format.extension()));
            let summary = run_conversion_sync(
                vec![ConversionItem {
                    input: input.clone(),
                    input_kind: MediaKind::Image,
                }],
                format,
                ConversionOptions {
                    output_dir: Some(out_dir.clone()),
                    ..ConversionOptions::default()
                },
            );
            assert!(
                summary.failed.is_empty(),
                "Image -> {} failed: {:?}",
                format.label(),
                summary.failed
            );
            assert_eq!(summary.succeeded.len(), 1);
            let output = &summary.succeeded[0].1;
            let probed = media_ffi::probe(output)
                .unwrap_or_else(|e| panic!("probe {} failed: {e}", format.label()));
            assert!(
                probed.has_video,
                "{} should have video/image stream",
                format.label()
            );
            assert_eq!(probed.width, Some(64), "{} width", format.label());
            assert_eq!(probed.height, Some(48), "{} height", format.label());
            assert_no_temp_files(&out_dir);
        }

        // Image 50% resize -> 32x24
        let resize_dir = dir.subdir("resize_50");
        let summary = run_conversion_sync(
            vec![ConversionItem {
                input: input.clone(),
                input_kind: MediaKind::Image,
            }],
            OutputFormat::Png,
            ConversionOptions {
                image_scale: ImageScalePreset::P50,
                output_dir: Some(resize_dir.clone()),
                ..ConversionOptions::default()
            },
        );
        assert!(
            summary.failed.is_empty(),
            "Image resize failed: {:?}",
            summary.failed
        );
        let resized = media_ffi::probe(&summary.succeeded[0].1).expect("probe resized PNG");
        assert_eq!(resized.width, Some(32));
        assert_eq!(resized.height, Some(24));

        // Custom quality JPG & WebP
        for format in [OutputFormat::Jpg, OutputFormat::Webp] {
            let custom_dir = dir.subdir(&format!("custom_{}", format.extension()));
            let summary = run_conversion_sync(
                vec![ConversionItem {
                    input: input.clone(),
                    input_kind: MediaKind::Image,
                }],
                format,
                ConversionOptions {
                    quality: QualitySetting::custom(82),
                    output_dir: Some(custom_dir),
                    ..ConversionOptions::default()
                },
            );
            assert!(
                summary.failed.is_empty(),
                "Custom quality {} failed: {:?}",
                format.label(),
                summary.failed
            );
        }
    }

    #[test]
    fn e2e_all_audio_formats() {
        let dir = E2eDir::new("audio");
        let input = dir.path().join("tone.wav");
        write_synthetic_wav(&input, 1.0, 48_000);

        for &format in AUDIO_FORMATS {
            let out_dir = dir.subdir(&format!("out_{}", format.extension()));
            let summary = run_conversion_sync(
                vec![ConversionItem {
                    input: input.clone(),
                    input_kind: MediaKind::Audio,
                }],
                format,
                ConversionOptions {
                    output_dir: Some(out_dir.clone()),
                    ..ConversionOptions::default()
                },
            );
            assert!(
                summary.failed.is_empty(),
                "Audio -> {} failed: {:?}",
                format.label(),
                summary.failed
            );
            assert_eq!(summary.succeeded.len(), 1);
            let output = &summary.succeeded[0].1;
            let probed = media_ffi::probe(output)
                .unwrap_or_else(|e| panic!("probe {} failed: {e}", format.label()));
            assert!(
                probed.has_audio,
                "{} should have audio stream",
                format.label()
            );
            assert!(
                !probed.has_video,
                "{} should not have video stream",
                format.label()
            );
            assert_no_temp_files(&out_dir);
        }
    }

    #[test]
    fn e2e_all_video_formats_gif_resolution_and_audio_extract() {
        let dir = E2eDir::new("video");
        let input_avi = dir.path().join("clip.avi");
        write_synthetic_avi(&input_avi, 64, 48, 10, 15, true); // 1.5s

        // All 5 video formats
        for &format in VIDEO_FORMATS {
            let out_dir = dir.subdir(&format!("vid_{}", format.extension()));
            let summary = run_conversion_sync(
                vec![ConversionItem {
                    input: input_avi.clone(),
                    input_kind: MediaKind::Video,
                }],
                format,
                ConversionOptions {
                    quality: QualitySetting::Preset(QualityPreset::Compact),
                    output_dir: Some(out_dir.clone()),
                    ..ConversionOptions::default()
                },
            );
            assert!(
                summary.failed.is_empty(),
                "Video -> {} failed: {:?}",
                format.label(),
                summary.failed
            );
            assert_eq!(summary.succeeded.len(), 1);
            let probed = media_ffi::probe(&summary.succeeded[0].1)
                .unwrap_or_else(|e| panic!("probe {} failed: {e}", format.label()));
            assert!(probed.has_video, "{} missing video", format.label());
            assert!(probed.has_audio, "{} missing audio", format.label());
            assert_no_temp_files(&out_dir);
        }

        // Video -> Animated GIF (palettegen + paletteuse DAG)
        let gif_dir = dir.subdir("vid_gif");
        let gif_summary = run_conversion_sync(
            vec![ConversionItem {
                input: input_avi.clone(),
                input_kind: MediaKind::Video,
            }],
            OutputFormat::Gif,
            ConversionOptions {
                quality: QualitySetting::Preset(QualityPreset::Compact),
                output_dir: Some(gif_dir.clone()),
                ..ConversionOptions::default()
            },
        );
        assert!(
            gif_summary.failed.is_empty(),
            "Video -> GIF failed: {:?}",
            gif_summary.failed
        );
        let gif_probed = media_ffi::probe(&gif_summary.succeeded[0].1).expect("probe animated GIF");
        assert!(gif_probed.has_video);
        assert!(!gif_probed.has_audio);
        assert_no_temp_files(&gif_dir);

        // Video -> Audio extraction
        for format in [
            OutputFormat::Mp3,
            OutputFormat::Wav,
            OutputFormat::M4a,
            OutputFormat::Opus,
        ] {
            let aud_dir = dir.subdir(&format!("vid_to_{}", format.extension()));
            let summary = run_conversion_sync(
                vec![ConversionItem {
                    input: input_avi.clone(),
                    input_kind: MediaKind::Video,
                }],
                format,
                ConversionOptions {
                    output_dir: Some(aud_dir.clone()),
                    ..ConversionOptions::default()
                },
            );
            assert!(
                summary.failed.is_empty(),
                "Video -> {} failed: {:?}",
                format.label(),
                summary.failed
            );
            let probed = media_ffi::probe(&summary.succeeded[0].1).expect("probe extracted audio");
            assert!(probed.has_audio);
            assert!(!probed.has_video);
            assert_no_temp_files(&aud_dir);
        }

        // Video resolution downscale (640x520 -> short edge 480, even dims)
        let hi_res = dir.path().join("hires.avi");
        write_synthetic_avi(&hi_res, 640, 520, 10, 5, false);
        let res_dir = dir.subdir("vid_480p");
        let res_summary = run_conversion_sync(
            vec![ConversionItem {
                input: hi_res,
                input_kind: MediaKind::Video,
            }],
            OutputFormat::Mp4,
            ConversionOptions {
                video_resolution: VideoResolutionPreset::P480,
                output_dir: Some(res_dir.clone()),
                ..ConversionOptions::default()
            },
        );
        assert!(
            res_summary.failed.is_empty(),
            "Video 480p downscale failed: {:?}",
            res_summary.failed
        );
        let res_probed = media_ffi::probe(&res_summary.succeeded[0].1).expect("probe 480p video");
        assert_eq!(res_probed.height, Some(480));
        assert!(res_probed.width.expect("width").is_multiple_of(2));
        assert!(!res_probed.has_audio);

        // Silent video -> Audio extraction must fail cleanly without leftover temp files
        let silent_avi = dir.path().join("silent.avi");
        write_synthetic_avi(&silent_avi, 64, 48, 10, 5, false);
        let fail_dir = dir.subdir("silent_to_mp3");
        let fail_summary = run_conversion_sync(
            vec![ConversionItem {
                input: silent_avi,
                input_kind: MediaKind::Video,
            }],
            OutputFormat::Mp3,
            ConversionOptions {
                output_dir: Some(fail_dir.clone()),
                ..ConversionOptions::default()
            },
        );
        assert!(fail_summary.succeeded.is_empty());
        assert_eq!(fail_summary.failed.len(), 1);
        assert_no_temp_files(&fail_dir);
    }

    #[test]
    fn e2e_video_edit_lossless_trim_transforms_mute_and_odd_dims() {
        let dir = E2eDir::new("video-edit");
        let raw_avi = dir.path().join("edit_source.avi");
        write_synthetic_avi(&raw_avi, 128, 96, 10, 30, true); // 3.0s

        let mp4_setup = run_conversion_sync(
            vec![ConversionItem {
                input: raw_avi,
                input_kind: MediaKind::Video,
            }],
            OutputFormat::Mp4,
            ConversionOptions::default(),
        );
        assert!(
            mp4_setup.failed.is_empty(),
            "setup MP4 failed: {:?}",
            mp4_setup.failed
        );
        let mp4_path = mp4_setup.succeeded[0].1.clone();
        let info = media_ffi::probe(&mp4_path).expect("probe setup MP4");
        let meta = VideoMetadata {
            duration_secs: info.duration_secs.expect("duration"),
            width: info.width,
            height: info.height,
            has_audio: info.has_audio,
            source_format: OutputFormat::Mp4,
        };

        // 1. Fast lossless trim (remux)
        let trim_dir = dir.subdir("lossless_trim");
        let mut trim_settings = VideoEditSettings::for_metadata(&meta, Some(trim_dir.clone()));
        trim_settings.start_secs = 0.5;
        trim_settings.end_secs = 2.0;
        assert!(trim_settings.uses_stream_copy(&meta));
        let trim_summary = run_video_edit_sync(mp4_path.clone(), meta.clone(), trim_settings);
        assert!(
            trim_summary.failed.is_empty(),
            "lossless trim failed: {:?}",
            trim_summary.failed
        );
        let trimmed_out = &trim_summary.succeeded[0].1;
        assert!(
            trimmed_out
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("_edited")
        );
        let trimmed_info = media_ffi::probe(trimmed_out).expect("probe lossless trimmed MP4");
        assert!(trimmed_info.has_video);
        assert!(trimmed_info.has_audio);
        assert!(
            trimmed_info.duration_secs.expect("trimmed duration") < meta.duration_secs,
            "trimmed clip should be shorter than source"
        );
        assert_no_temp_files(&trim_dir);

        // 2. Full re-encode: trim + rotate 90 + flip H/V + 1:1 crop + 2x speed + 150% volume
        let xform_dir = dir.subdir("transform");
        let mut xform = VideoEditSettings::for_metadata(&meta, Some(xform_dir.clone()));
        xform.start_secs = 0.0;
        xform.end_secs = 2.0;
        xform.rotation = Rotation::Cw90;
        xform.flip_horizontal = true;
        xform.flip_vertical = true;
        xform.crop = CropRatio::Ratio1x1;
        xform.speed = SpeedPreset::X2;
        xform.volume_percent = 150;
        let xform_summary = run_video_edit_sync(mp4_path.clone(), meta.clone(), xform);
        assert!(
            xform_summary.failed.is_empty(),
            "transform edit failed: {:?}",
            xform_summary.failed
        );
        let xform_info =
            media_ffi::probe(&xform_summary.succeeded[0].1).expect("probe transformed");
        assert!(xform_info.has_video);
        assert!(xform_info.has_audio);
        assert_eq!(
            xform_info.width, xform_info.height,
            "1:1 crop must be square"
        );
        assert!(
            xform_info.width.expect("w").is_multiple_of(2),
            "width must be even"
        );
        let xform_dur = xform_info.duration_secs.expect("xform duration");
        assert!(
            (xform_dur - 1.0).abs() < 0.45,
            "2.0s at 2x speed should be ~1.0s, got {xform_dur}"
        );
        assert_no_temp_files(&xform_dir);

        // 3. Muted export drops audio
        let mute_dir = dir.subdir("muted");
        let mut muted = VideoEditSettings::for_metadata(&meta, Some(mute_dir.clone()));
        muted.muted = true;
        let mute_summary = run_video_edit_sync(mp4_path, meta, muted);
        assert!(
            mute_summary.failed.is_empty(),
            "muted edit failed: {:?}",
            mute_summary.failed
        );
        let mute_info = media_ffi::probe(&mute_summary.succeeded[0].1).expect("probe muted");
        assert!(mute_info.has_video);
        assert!(!mute_info.has_audio);
        assert_no_temp_files(&mute_dir);

        // 4. Odd source dimensions (65x49) automatically guard to even dimensions for H.264
        let odd_avi = dir.path().join("odd.avi");
        write_synthetic_avi(&odd_avi, 65, 49, 10, 10, false);
        let odd_probe = media_ffi::probe(&odd_avi).expect("probe odd AVI");
        let odd_meta = VideoMetadata {
            duration_secs: odd_probe.duration_secs.expect("odd duration"),
            width: odd_probe.width,
            height: odd_probe.height,
            has_audio: false,
            source_format: OutputFormat::Avi,
        };
        let odd_dir = dir.subdir("odd_out");
        let mut odd_settings = VideoEditSettings::for_metadata(&odd_meta, Some(odd_dir.clone()));
        odd_settings.output_format = OutputFormat::Mp4;
        let odd_summary = run_video_edit_sync(odd_avi, odd_meta, odd_settings);
        assert!(
            odd_summary.failed.is_empty(),
            "odd edit failed: {:?}",
            odd_summary.failed
        );
        let odd_out_info = media_ffi::probe(&odd_summary.succeeded[0].1).expect("probe odd out");
        assert!(odd_out_info.width.expect("even w").is_multiple_of(2));
        assert!(odd_out_info.height.expect("even h").is_multiple_of(2));
        assert_no_temp_files(&odd_dir);
    }

    #[test]
    fn e2e_mid_job_cancel_aborts_cleanly_and_removes_temp_files() {
        let dir = E2eDir::new("cancel");
        let avi_path = dir.path().join("long.avi");
        write_synthetic_avi(&avi_path, 160, 120, 15, 60, true); // 4.0s

        // Part A: Deterministic mid-job cancel at the media_ffi layer inside progress callback
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let spec =
            OutputFormat::Mp4.transcode_spec(MediaKind::Video, &ConversionOptions::default());
        let direct_out = dir.path().join("cancelled_direct.mp4");
        let cancel_in_cb = Arc::clone(&cancel_flag);
        let result = media_ffi::transcode(
            &avi_path,
            &direct_out,
            &spec,
            Some(&cancel_flag),
            |_progress, _out_time| {
                cancel_in_cb.store(true, Ordering::SeqCst);
            },
        );
        assert_eq!(
            result,
            Err(MediaError::Cancelled),
            "expected deterministic MediaError::Cancelled when cancel flag flips mid-transcode"
        );

        // Part B: Mid-job cancel via spawn_conversion cleans up temp files and marks cancelled
        let out_dir = dir.subdir("worker_cancel");
        let mut handle = spawn_conversion(
            BatchConversionRequest {
                items: vec![
                    ConversionItem {
                        input: avi_path.clone(),
                        input_kind: MediaKind::Video,
                    },
                    ConversionItem {
                        input: avi_path,
                        input_kind: MediaKind::Video,
                    },
                ],
                format: OutputFormat::Webm,
                options: ConversionOptions {
                    output_dir: Some(out_dir.clone()),
                    ..ConversionOptions::default()
                },
            },
            UiNotifier::noop(),
        );

        let mut cancelled_sent = false;
        let summary = loop {
            let ev = handle
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("wait for conversion event");
            match ev {
                ConversionEvent::FileStarted { .. } | ConversionEvent::Progress { .. }
                    if !cancelled_sent =>
                {
                    handle.cancel().expect("request cancel");
                    cancelled_sent = true;
                }
                ConversionEvent::Completed(done) => break done,
                _ => {}
            }
        };
        handle.join().expect("join cancelled worker");
        assert!(
            summary.cancelled,
            "expected cancelled summary, got {summary:?}"
        );
        assert_no_temp_files(&out_dir);
    }

    #[test]
    fn e2e_unicode_and_percent_filenames_work_end_to_end() {
        let dir = E2eDir::new("unicode-pct");
        let img_path = dir.path().join("测试图片_100%_样本.png");
        write_synthetic_png(&img_path, 48, 36);

        let img_summary = run_conversion_sync(
            vec![ConversionItem {
                input: img_path,
                input_kind: MediaKind::Image,
            }],
            OutputFormat::Jpg,
            ConversionOptions::default(),
        );
        assert!(
            img_summary.failed.is_empty(),
            "Unicode+% JPG failed: {:?}",
            img_summary.failed
        );
        let jpg_out = &img_summary.succeeded[0].1;
        let jpg_info = media_ffi::probe(jpg_out).expect("probe Unicode+% JPG");
        assert_eq!(jpg_info.width, Some(48));
        assert_eq!(jpg_info.height, Some(36));

        let vid_path = dir.path().join("测试视频_100%.avi");
        write_synthetic_avi(&vid_path, 64, 48, 10, 10, true);
        let vid_summary = run_conversion_sync(
            vec![ConversionItem {
                input: vid_path,
                input_kind: MediaKind::Video,
            }],
            OutputFormat::Mp4,
            ConversionOptions::default(),
        );
        assert!(
            vid_summary.failed.is_empty(),
            "Unicode+% MP4 failed: {:?}",
            vid_summary.failed
        );
        let mp4_info = media_ffi::probe(&vid_summary.succeeded[0].1).expect("probe Unicode+% MP4");
        assert!(mp4_info.has_video);
        assert!(mp4_info.has_audio);
        assert_no_temp_files(dir.path());
    }
}
