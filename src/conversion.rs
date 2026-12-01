use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::ChildStdin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use anyhow::{Context as _, Result, anyhow};
use eframe::egui;
use ffmpeg_sidecar::{
    child::FfmpegChild,
    command::FfmpegCommand,
    event::{FfmpegEvent, LogLevel},
    ffmpeg_time_duration::FfmpegTimeDuration,
};

use crate::{
    embedded,
    formats::{
        ConversionOptions, MediaKind, OutputFormat, publish_output_with_suffix,
        temporary_output_path,
    },
    video_edit::{BuiltFfmpegArgs, VideoEditSettings, VideoMetadata},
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
    FfmpegNotFound,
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
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    active_watchdog: Arc<Mutex<Option<Sender<WatchdogCommand>>>>,
    join: Option<JoinHandle<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchdogCommand {
    Cancel,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ProgressUpdate {
    Indeterminate,
    Unchanged,
    Determinate(f32),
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
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    active_watchdog: Arc<Mutex<Option<Sender<WatchdogCommand>>>>,
}

struct FileJob<'a> {
    input: &'a Path,
    format: OutputFormat,
    output_dir: Option<&'a Path>,
    suffix_tag: &'static str,
    pre_input_args: Vec<String>,
    post_input_args: Vec<String>,
    track_progress: bool,
    expected_duration: Option<f64>,
}

struct WorkerContext<'a> {
    ffmpeg_path: &'a Path,
    event_tx: &'a Sender<ConversionEvent>,
    repaint: &'a egui::Context,
    cancel_requested: &'a AtomicBool,
    stdin: &'a Mutex<Option<ChildStdin>>,
    active_watchdog: &'a Mutex<Option<Sender<WatchdogCommand>>>,
}

struct ProgressTracker {
    enabled: bool,
    duration: Option<f64>,
    last_progress: f32,
}

impl ProgressTracker {
    fn new(enabled: bool, expected_duration: Option<f64>) -> Self {
        Self {
            enabled,
            duration: expected_duration.and_then(valid_duration),
            last_progress: 0.0,
        }
    }

    fn observe_duration(&mut self, duration: f64) {
        if self.duration.is_none() {
            self.duration = valid_duration(duration);
        }
    }

    fn observe_time(&mut self, time: &str) -> Option<f32> {
        if !self.enabled {
            return None;
        }
        if let ProgressUpdate::Determinate(ratio) =
            calculate_progress(self.duration, time, self.last_progress)
        {
            self.last_progress = ratio;
            Some(ratio)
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
    let stdin = Arc::new(Mutex::new(None));
    let active_watchdog = Arc::new(Mutex::new(None));

    let channels = WorkerChannels {
        event_tx,
        cancel_requested: Arc::clone(&cancel_requested),
        stdin: Arc::clone(&stdin),
        active_watchdog: Arc::clone(&active_watchdog),
    };
    let join = thread::spawn(move || worker(channels));

    ConversionHandle {
        events,
        cancel_requested,
        stdin,
        active_watchdog,
        join: Some(join),
    }
}

pub fn spawn_conversion(
    request: BatchConversionRequest,
    repaint: egui::Context,
) -> ConversionHandle {
    spawn_worker_handle(move |channels| {
        run_worker(
            request,
            channels.event_tx,
            repaint,
            channels.cancel_requested,
            channels.stdin,
            channels.active_watchdog,
        );
    })
}

pub fn spawn_video_edit(request: VideoEditRequest, repaint: egui::Context) -> ConversionHandle {
    spawn_worker_handle(move |channels| {
        run_video_edit_worker(
            request,
            channels.event_tx,
            repaint,
            channels.cancel_requested,
            channels.stdin,
            channels.active_watchdog,
        );
    })
}

impl ConversionHandle {
    pub fn cancel(&self) -> Result<()> {
        if self.cancel_requested.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        let stdin_result = self
            .stdin
            .lock()
            .map_err(|_| anyhow!("FFmpeg stdin lock was poisoned"))
            .and_then(|mut stdin| {
                if let Some(stdin) = stdin.as_mut() {
                    write_quit_to_stdin(stdin)?;
                }
                Ok(())
            });
        let watchdog_result = self
            .active_watchdog
            .lock()
            .map_err(|_| anyhow!("FFmpeg watchdog lock was poisoned"))
            .map(|watchdog| {
                if let Some(watchdog_tx) = watchdog.as_ref() {
                    let _ = watchdog_tx.send(WatchdogCommand::Cancel);
                }
            });

        match (stdin_result, watchdog_result) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(stdin_error), Ok(())) => Err(stdin_error),
            (Ok(()), Err(watchdog_error)) => Err(watchdog_error),
            (Err(stdin_error), Err(watchdog_error)) => {
                Err(anyhow!("{stdin_error:#}; additionally, {watchdog_error:#}"))
            }
        }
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
    repaint: egui::Context,
    cancel_requested: Arc<AtomicBool>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    active_watchdog: Arc<Mutex<Option<Sender<WatchdogCommand>>>>,
) {
    let total = request.items.len();

    if total == 0 {
        send_completed_summary(
            &event_tx,
            &repaint,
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
            &repaint,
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
            &repaint,
            total,
            request.items[0].input.clone(),
            ConversionFailure::Other(format!("{error:#}")),
        );
        return;
    }

    let ffmpeg_path = match embedded::ffmpeg_path() {
        Ok(path) => path,
        Err(error) => {
            send_single_failure(
                &event_tx,
                &repaint,
                total,
                request.items[0].input.clone(),
                ConversionFailure::Other(format!("{error:#}")),
            );
            return;
        }
    };

    let ctx = WorkerContext {
        ffmpeg_path: &ffmpeg_path,
        event_tx: &event_tx,
        repaint: &repaint,
        cancel_requested: &cancel_requested,
        stdin: &stdin,
        active_watchdog: &active_watchdog,
    };

    let jobs = request
        .items
        .iter()
        .map(|item| FileJob {
            input: &item.input,
            format: request.format,
            output_dir: request.options.output_dir.as_deref(),
            suffix_tag: "converted",
            pre_input_args: Vec::new(),
            post_input_args: request
                .format
                .ffmpeg_args(item.input_kind, &request.options),
            track_progress: request.format.tracks_duration_progress(item.input_kind),
            expected_duration: None,
        })
        .collect::<Vec<_>>();

    let summary = execute_jobs(&ctx, &jobs);
    send_completed_summary(&event_tx, &repaint, summary);
}

fn run_video_edit_worker(
    request: VideoEditRequest,
    event_tx: Sender<ConversionEvent>,
    repaint: egui::Context,
    cancel_requested: Arc<AtomicBool>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    active_watchdog: Arc<Mutex<Option<Sender<WatchdogCommand>>>>,
) {
    const TOTAL: usize = 1;

    if cancel_requested.load(Ordering::SeqCst) {
        send_completed_summary(
            &event_tx,
            &repaint,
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
            &repaint,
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
            &repaint,
            TOTAL,
            request.input,
            ConversionFailure::Other(format!("{error:#}")),
        );
        return;
    }

    let ffmpeg_path = match embedded::ffmpeg_path() {
        Ok(path) => path,
        Err(error) => {
            send_single_failure(
                &event_tx,
                &repaint,
                TOTAL,
                request.input,
                ConversionFailure::Other(format!("{error:#}")),
            );
            return;
        }
    };

    let BuiltFfmpegArgs {
        pre_input,
        post_input,
    } = request.settings.build_ffmpeg_args(&request.metadata);
    let expected_duration = Some(request.settings.expected_output_duration(&request.metadata));

    let ctx = WorkerContext {
        ffmpeg_path: &ffmpeg_path,
        event_tx: &event_tx,
        repaint: &repaint,
        cancel_requested: &cancel_requested,
        stdin: &stdin,
        active_watchdog: &active_watchdog,
    };

    let job = FileJob {
        input: &request.input,
        format: request.settings.output_format,
        output_dir: request.settings.output_dir.as_deref(),
        suffix_tag: "edited",
        pre_input_args: pre_input,
        post_input_args: post_input,
        track_progress: true,
        expected_duration,
    };

    let summary = execute_jobs(&ctx, &[job]);
    send_completed_summary(&event_tx, &repaint, summary);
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
            ctx.repaint,
            ConversionEvent::FileStarted {
                index,
                total,
                input: job.input.to_path_buf(),
            },
        );
        send_event(
            ctx.event_tx,
            ctx.repaint,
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
            FileOutcome::Failed(ConversionFailure::FfmpegNotFound) => {
                failed.push((job.input.to_path_buf(), ConversionFailure::FfmpegNotFound));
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
    repaint: &egui::Context,
    summary: BatchSummary,
) {
    send_event(event_tx, repaint, ConversionEvent::Completed(summary));
}

fn send_single_failure(
    event_tx: &Sender<ConversionEvent>,
    repaint: &egui::Context,
    total: usize,
    input: PathBuf,
    failure: ConversionFailure,
) {
    send_completed_summary(
        event_tx,
        repaint,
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

fn build_ffmpeg_command(
    ffmpeg_path: &Path,
    job: &FileJob<'_>,
    temporary_path: &Path,
) -> FfmpegCommand {
    let mut command = FfmpegCommand::new_with_path(ffmpeg_path);
    command
        .arg("-hide_banner")
        .arg("-stats")
        .arg("-n")
        .args(&job.pre_input_args)
        .arg("-i")
        .arg(job.input.as_os_str())
        .args(&job.post_input_args)
        .arg(temporary_path.as_os_str());
    command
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

    let mut command = build_ffmpeg_command(ctx.ffmpeg_path, job, &temporary_path);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let failure = if error.kind() == io::ErrorKind::NotFound {
                ConversionFailure::FfmpegNotFound
            } else {
                ConversionFailure::Other(format!(
                    "{:#}",
                    anyhow::Error::new(error).context("failed to start FFmpeg")
                ))
            };
            remove_temporary_file(&temporary_path);
            return FileOutcome::Failed(failure);
        }
    };

    let process_id = child.as_inner().id();
    let process_handle = match bind_process_handle(process_id) {
        Ok(handle) => handle,
        Err(error) => {
            terminate_and_wait_without_watchdog(&mut child);
            remove_temporary_file(&temporary_path);
            return FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}")));
        }
    };

    let (watchdog_tx, watchdog_rx) = mpsc::channel();
    let watchdog_join = spawn_watchdog(process_handle, watchdog_rx);

    let store_watchdog = match ctx.active_watchdog.lock() {
        Ok(mut active_watchdog) => {
            active_watchdog.replace(watchdog_tx.clone());
            Ok(())
        }
        Err(_) => Err(anyhow!("FFmpeg watchdog lock was poisoned")),
    };

    let outcome = match store_watchdog {
        Ok(()) => run_spawned_conversion(ctx, job, slot, &temporary_path, &mut child, &watchdog_tx),
        Err(error) => {
            fail_spawned_conversion(&mut child, &temporary_path, ctx.stdin, &watchdog_tx, error)
        }
    };

    clear_active_watchdog(ctx.active_watchdog);
    drop_shared_stdin(ctx.stdin);
    let _ = watchdog_tx.send(WatchdogCommand::Finished);
    let watchdog_result = watchdog_join
        .join()
        .map_err(|_| anyhow!("FFmpeg watchdog panicked"));

    match watchdog_result {
        Ok(()) => outcome,
        Err(error) => {
            remove_temporary_file(&temporary_path);
            FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}")))
        }
    }
}

fn run_spawned_conversion(
    ctx: &WorkerContext<'_>,
    job: &FileJob<'_>,
    slot: BatchSlot,
    temporary_path: &Path,
    child: &mut FfmpegChild,
    watchdog_tx: &Sender<WatchdogCommand>,
) -> FileOutcome {
    if child.take_stdout().is_none() {
        return fail_spawned_conversion(
            child,
            temporary_path,
            ctx.stdin,
            watchdog_tx,
            anyhow!("FFmpeg stdout channel was unavailable"),
        );
    }

    let Some(child_stdin) = child.take_stdin() else {
        return fail_spawned_conversion(
            child,
            temporary_path,
            ctx.stdin,
            watchdog_tx,
            anyhow!("FFmpeg stdin channel was unavailable"),
        );
    };
    match ctx.stdin.lock() {
        Ok(mut stdin) => stdin.replace(child_stdin),
        Err(_) => {
            return fail_spawned_conversion(
                child,
                temporary_path,
                ctx.stdin,
                watchdog_tx,
                anyhow!("FFmpeg stdin lock was poisoned"),
            );
        }
    };

    let mut cancel_dispatched = false;
    request_cancel_if_needed(
        ctx.cancel_requested,
        ctx.stdin,
        watchdog_tx,
        &mut cancel_dispatched,
    );

    let mut iterator = match child.iter() {
        Ok(iterator) => iterator,
        Err(error) => {
            return fail_spawned_conversion(
                child,
                temporary_path,
                ctx.stdin,
                watchdog_tx,
                error.context("failed to read FFmpeg events"),
            );
        }
    };

    let mut progress_tracker = ProgressTracker::new(job.track_progress, job.expected_duration);
    let mut last_diagnostic = None;

    for event in &mut iterator {
        match event {
            FfmpegEvent::ParsedDuration(parsed) => {
                progress_tracker.observe_duration(parsed.duration);
            }
            FfmpegEvent::Progress(progress) => {
                if let Some(ratio) = progress_tracker.observe_time(&progress.time) {
                    send_event(
                        ctx.event_tx,
                        ctx.repaint,
                        ConversionEvent::Progress {
                            index: slot.index,
                            total: slot.total,
                            progress: Some(ratio),
                        },
                    );
                }
            }
            FfmpegEvent::Log(LogLevel::Error | LogLevel::Fatal, diagnostic)
            | FfmpegEvent::Error(diagnostic)
                if !diagnostic.trim().is_empty() =>
            {
                last_diagnostic = Some(diagnostic);
            }
            FfmpegEvent::Log(_, line) => {
                if let Some(time) = extract_stats_time(&line)
                    && let Some(ratio) = progress_tracker.observe_time(time)
                {
                    send_event(
                        ctx.event_tx,
                        ctx.repaint,
                        ConversionEvent::Progress {
                            index: slot.index,
                            total: slot.total,
                            progress: Some(ratio),
                        },
                    );
                }
            }
            _ => {}
        }
        request_cancel_if_needed(
            ctx.cancel_requested,
            ctx.stdin,
            watchdog_tx,
            &mut cancel_dispatched,
        );
    }
    drop(iterator);
    drop_shared_stdin(ctx.stdin);

    if ctx.cancel_requested.load(Ordering::SeqCst) {
        let _ = watchdog_tx.send(WatchdogCommand::Cancel);
    }

    let status = match child.wait().context("failed to wait for FFmpeg") {
        Ok(status) => status,
        Err(error) => {
            remove_temporary_file(temporary_path);
            return FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}")));
        }
    };

    if ctx.cancel_requested.load(Ordering::SeqCst) {
        remove_temporary_file(temporary_path);
        return FileOutcome::Cancelled;
    }

    let output_is_nonempty = std::fs::metadata(temporary_path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0);
    if !status.success() || !output_is_nonempty {
        remove_temporary_file(temporary_path);
        let diagnostic = last_diagnostic.unwrap_or_else(|| {
            if status.success() {
                "FFmpeg completed without producing a non-empty output file".to_owned()
            } else {
                format!("FFmpeg exited with status {status}")
            }
        });
        return FileOutcome::Failed(ConversionFailure::Other(diagnostic));
    }

    match publish_output_with_suffix(
        temporary_path,
        job.input,
        job.format,
        job.output_dir,
        job.suffix_tag,
    ) {
        Ok(output) => FileOutcome::Finished(output),
        Err(error) => {
            remove_temporary_file(temporary_path);
            FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}")))
        }
    }
}

fn fail_spawned_conversion(
    child: &mut FfmpegChild,
    temporary_path: &Path,
    stdin: &Mutex<Option<ChildStdin>>,
    watchdog_tx: &Sender<WatchdogCommand>,
    error: anyhow::Error,
) -> FileOutcome {
    drop_shared_stdin(stdin);
    let _ = watchdog_tx.send(WatchdogCommand::Cancel);
    let wait_result = child.wait().context("failed to reap FFmpeg after an error");
    remove_temporary_file(temporary_path);

    match wait_result {
        Ok(_) => FileOutcome::Failed(ConversionFailure::Other(format!("{error:#}"))),
        Err(wait_error) => FileOutcome::Failed(ConversionFailure::Other(format!(
            "{error:#}; additionally, {wait_error:#}"
        ))),
    }
}

fn write_quit_to_stdin(stdin: &mut ChildStdin) -> Result<()> {
    match stdin.write_all(b"q\n") {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
        Err(error) => return Err(error).context("failed to request graceful FFmpeg shutdown"),
    }
    match stdin.flush() {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(error).context("failed to flush the FFmpeg shutdown request"),
    }
}

fn request_cancel_if_needed(
    cancel_requested: &AtomicBool,
    stdin: &Mutex<Option<ChildStdin>>,
    watchdog_tx: &Sender<WatchdogCommand>,
    cancel_dispatched: &mut bool,
) {
    if *cancel_dispatched || !cancel_requested.load(Ordering::SeqCst) {
        return;
    }
    *cancel_dispatched = true;

    if let Ok(mut stdin) = stdin.lock()
        && let Some(stdin) = stdin.as_mut()
    {
        let _ = write_quit_to_stdin(stdin);
    }
    let _ = watchdog_tx.send(WatchdogCommand::Cancel);
}

fn drop_shared_stdin(stdin: &Mutex<Option<ChildStdin>>) {
    if let Ok(mut stdin) = stdin.lock() {
        stdin.take();
    }
}

fn clear_active_watchdog(active_watchdog: &Mutex<Option<Sender<WatchdogCommand>>>) {
    if let Ok(mut watchdog) = active_watchdog.lock() {
        watchdog.take();
    }
}

fn extract_stats_time(line: &str) -> Option<&str> {
    if !line.contains("size=") || !line.contains("bitrate=") {
        return None;
    }
    let rest = line.split_once("time=")?.1.trim_start();
    let time = rest.split_whitespace().next()?;
    (!time.is_empty()).then_some(time)
}

fn valid_duration(duration: f64) -> Option<f64> {
    (duration.is_finite() && duration > 0.0).then_some(duration)
}

fn calculate_progress(duration: Option<f64>, time: &str, last_progress: f32) -> ProgressUpdate {
    let Some(duration) = duration.and_then(valid_duration) else {
        return ProgressUpdate::Indeterminate;
    };
    let Ok(time) = FfmpegTimeDuration::try_from(time) else {
        return ProgressUpdate::Indeterminate;
    };

    let ratio = (time.as_seconds() / duration).clamp(0.0, 0.99) as f32;
    let ratio = ratio.max(last_progress);
    if ratio > last_progress {
        ProgressUpdate::Determinate(ratio)
    } else {
        ProgressUpdate::Unchanged
    }
}

fn send_event(event_tx: &Sender<ConversionEvent>, repaint: &egui::Context, event: ConversionEvent) {
    if event_tx.send(event).is_ok() {
        repaint.request_repaint();
    }
}

fn remove_temporary_file(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn terminate_and_wait_without_watchdog(child: &mut FfmpegChild) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
fn bind_process_handle(process_id: u32) -> Result<isize> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    let handle = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
            false.into(),
            process_id,
        )
    };
    if handle.is_null() {
        Err(io::Error::last_os_error()).context("failed to bind the FFmpeg process handle")
    } else {
        Ok(handle as isize)
    }
}

#[cfg(not(windows))]
fn bind_process_handle(_process_id: u32) -> Result<isize> {
    Ok(0)
}

#[cfg(windows)]
fn spawn_watchdog(process_handle: isize, commands: Receiver<WatchdogCommand>) -> JoinHandle<()> {
    thread::spawn(move || {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, WAIT_TIMEOUT},
            System::Threading::{TerminateProcess, WaitForSingleObject},
        };

        let process_handle = process_handle as windows_sys::Win32::Foundation::HANDLE;
        match commands.recv() {
            Ok(WatchdogCommand::Cancel) => {
                if unsafe { WaitForSingleObject(process_handle, 2_000) } == WAIT_TIMEOUT {
                    unsafe {
                        TerminateProcess(process_handle, 1);
                        WaitForSingleObject(process_handle, u32::MAX);
                    }
                }
            }
            Ok(WatchdogCommand::Finished) | Err(_) => {}
        }
        unsafe {
            CloseHandle(process_handle);
        }
    })
}

#[cfg(not(windows))]
fn spawn_watchdog(_process_handle: isize, commands: Receiver<WatchdogCommand>) -> JoinHandle<()> {
    thread::spawn(move || {
        let _ = commands.recv();
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::{atomic::AtomicU64, mpsc::TryRecvError},
    };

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

    fn assert_ratio(actual: ProgressUpdate, expected: f32) {
        let ProgressUpdate::Determinate(actual) = actual else {
            panic!("expected determinate progress, got {actual:?}");
        };
        assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
    }

    #[test]
    fn calculates_normal_progress_ratio() {
        assert_ratio(calculate_progress(Some(10.0), "00:00:05.000", 0.0), 0.5);
    }

    #[test]
    fn clamps_progress_to_supported_bounds() {
        assert_eq!(
            calculate_progress(Some(10.0), "-00:00:01.000", 0.0),
            ProgressUpdate::Unchanged
        );
        assert_ratio(calculate_progress(Some(10.0), "00:00:20.000", 0.0), 0.99);
    }

    #[test]
    fn uses_indeterminate_progress_without_valid_duration_or_time() {
        assert_eq!(
            calculate_progress(None, "00:00:01.000", 0.0),
            ProgressUpdate::Indeterminate
        );
        assert_eq!(
            calculate_progress(Some(0.0), "00:00:01.000", 0.0),
            ProgressUpdate::Indeterminate
        );
        assert_eq!(
            calculate_progress(Some(10.0), "not-a-time", 0.0),
            ProgressUpdate::Indeterminate
        );
    }

    #[test]
    fn never_reports_progress_regression() {
        assert_eq!(
            calculate_progress(Some(10.0), "00:00:04.000", 0.5),
            ProgressUpdate::Unchanged
        );
        assert_ratio(calculate_progress(Some(10.0), "00:00:06.000", 0.5), 0.6);
    }

    #[test]
    fn extracts_time_from_audio_stats_lines() {
        assert_eq!(
            extract_stats_time(
                "size=     256KiB time=00:00:16.21 bitrate= 129.4kbits/s speed=32.4x"
            ),
            Some("00:00:16.21")
        );
        assert_eq!(
            extract_stats_time("size=       0KiB time=N/A bitrate=N/A speed=N/A"),
            Some("N/A")
        );
        assert_eq!(
            extract_stats_time("Duration: 00:01:00.00, start: 0.000000, bitrate: 128 kb/s"),
            None
        );
    }

    #[test]
    fn progress_tracker_respects_enabled_flag_and_monotonic_updates() {
        let mut disabled = ProgressTracker::new(false, None);
        disabled.observe_duration(10.0);
        assert_eq!(disabled.observe_time("00:00:05.000"), None);

        let mut enabled = ProgressTracker::new(true, None);
        enabled.observe_duration(f64::NAN);
        enabled.observe_duration(10.0);
        enabled.observe_duration(20.0); // first valid duration wins
        let first = enabled
            .observe_time("00:00:05.000")
            .expect("determinate progress");
        assert!((first - 0.5).abs() < 0.0001);
        assert_eq!(enabled.observe_time("00:00:04.000"), None);
    }

    #[test]
    fn progress_tracker_preserves_expected_duration_across_parsed_duration() {
        // 10s trimmed clip from a 1-hour video: raw input duration must not overwrite expected duration.
        let mut trimmed = ProgressTracker::new(true, Some(10.0));
        trimmed.observe_duration(3600.0);
        let half = trimmed
            .observe_time("00:00:05.000")
            .expect("trimmed midpoint progress");
        assert!((half - 0.5).abs() < 0.0001, "{half} != 0.5");
        assert_eq!(trimmed.observe_time("00:00:04.000"), None);
        let near_end = trimmed
            .observe_time("00:00:10.000")
            .expect("trimmed clamped progress");
        assert!((near_end - 0.99).abs() < 0.0001, "{near_end} != 0.99");

        // 10s trimmed clip at 2x speed => 5s expected output duration.
        let mut sped_up = ProgressTracker::new(true, Some(5.0));
        sped_up.observe_duration(3600.0);
        let half_speed = sped_up
            .observe_time("00:00:02.500")
            .expect("speed-adjusted midpoint progress");
        assert!((half_speed - 0.5).abs() < 0.0001, "{half_speed} != 0.5");
        let end_speed = sped_up
            .observe_time("00:00:05.000")
            .expect("speed-adjusted clamped progress");
        assert!((end_speed - 0.99).abs() < 0.0001, "{end_speed} != 0.99");

        // Non-positive or non-finite expected duration falls back to observed duration.
        let mut fallback = ProgressTracker::new(true, Some(0.0));
        fallback.observe_duration(20.0);
        let quarter = fallback
            .observe_time("00:00:05.000")
            .expect("fallback duration progress");
        assert!((quarter - 0.25).abs() < 0.0001, "{quarter} != 0.25");

        let mut disabled = ProgressTracker::new(false, Some(10.0));
        disabled.observe_duration(3600.0);
        assert_eq!(disabled.observe_time("00:00:05.000"), None);
    }

    #[test]
    fn build_ffmpeg_command_places_pre_and_post_input_args_in_order() {
        let input = Path::new("clip.mp4");
        let temp_output = Path::new(".clip.forma-part-1-1.mp4");
        let job = FileJob {
            input,
            format: OutputFormat::Mp4,
            output_dir: None,
            suffix_tag: "edited",
            pre_input_args: vec![
                "-ss".to_owned(),
                "2.000".to_owned(),
                "-t".to_owned(),
                "4.000".to_owned(),
            ],
            post_input_args: vec![
                "-map".to_owned(),
                "0:v:0".to_owned(),
                "-c".to_owned(),
                "copy".to_owned(),
            ],
            track_progress: true,
            expected_duration: Some(4.0),
        };

        let command = build_ffmpeg_command(Path::new("ffmpeg"), &job, temp_output);
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let arg_refs = args.iter().map(String::as_str).collect::<Vec<_>>();
        let expected_tail = [
            "-hide_banner",
            "-stats",
            "-n",
            "-ss",
            "2.000",
            "-t",
            "4.000",
            "-i",
            "clip.mp4",
            "-map",
            "0:v:0",
            "-c",
            "copy",
            ".clip.forma-part-1-1.mp4",
        ];
        assert!(
            arg_refs.ends_with(&expected_tail),
            "unexpected command args: {args:?}"
        );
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
    fn empty_batch_completes_immediately_without_spawning_ffmpeg() {
        let mut handle = spawn_conversion(
            BatchConversionRequest {
                items: Vec::new(),
                format: OutputFormat::Png,
                options: ConversionOptions::default(),
            },
            egui::Context::default(),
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
    fn invalid_output_dir_fails_cleanly_without_spawning_ffmpeg() {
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
            egui::Context::default(),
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
        match &summary.failed[0].1 {
            ConversionFailure::Other(message) => {
                assert!(
                    message.contains("output directory"),
                    "unexpected error message: {message}"
                );
            }
            other => panic!("expected Other failure, got {other:?}"),
        }
    }

    #[test]
    fn pre_cancelled_batch_skips_all_items() {
        let (event_tx, events) = mpsc::channel();
        let cancel_requested = Arc::new(AtomicBool::new(true));
        let stdin = Arc::new(Mutex::new(None));
        let active_watchdog = Arc::new(Mutex::new(None));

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
            egui::Context::default(),
            cancel_requested,
            stdin,
            active_watchdog,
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
    fn cancel_is_idempotent_and_notifies_active_watchdog_once() {
        let (_event_tx, events) = mpsc::channel();
        let (watchdog_tx, watchdog_rx) = mpsc::channel();
        let handle = ConversionHandle {
            events,
            cancel_requested: Arc::new(AtomicBool::new(false)),
            stdin: Arc::new(Mutex::new(None)),
            active_watchdog: Arc::new(Mutex::new(Some(watchdog_tx))),
            join: None,
        };

        handle.cancel().expect("first cancel succeeds");
        assert_eq!(watchdog_rx.try_recv(), Ok(WatchdogCommand::Cancel));

        handle.cancel().expect("second cancel is idempotent");
        assert_eq!(watchdog_rx.try_recv(), Err(TryRecvError::Empty));
        assert!(handle.cancel_requested.load(Ordering::SeqCst));
    }

    #[test]
    fn cancel_without_active_watchdog_still_sets_flag_idempotently() {
        let (_event_tx, events) = mpsc::channel();
        let handle = ConversionHandle {
            events,
            cancel_requested: Arc::new(AtomicBool::new(false)),
            stdin: Arc::new(Mutex::new(None)),
            active_watchdog: Arc::new(Mutex::new(None)),
            join: None,
        };

        handle.cancel().expect("cancel between files succeeds");
        assert!(handle.cancel_requested.load(Ordering::SeqCst));
        handle.cancel().expect("repeat cancel succeeds");
    }

    #[test]
    fn request_cancel_if_needed_dispatches_at_most_once() {
        let cancel_requested = AtomicBool::new(false);
        let stdin = Mutex::new(None);
        let (watchdog_tx, watchdog_rx) = mpsc::channel();
        let mut cancel_dispatched = false;

        request_cancel_if_needed(
            &cancel_requested,
            &stdin,
            &watchdog_tx,
            &mut cancel_dispatched,
        );
        assert!(!cancel_dispatched);
        assert_eq!(watchdog_rx.try_recv(), Err(TryRecvError::Empty));

        cancel_requested.store(true, Ordering::SeqCst);
        request_cancel_if_needed(
            &cancel_requested,
            &stdin,
            &watchdog_tx,
            &mut cancel_dispatched,
        );
        assert!(cancel_dispatched);
        assert_eq!(watchdog_rx.try_recv(), Ok(WatchdogCommand::Cancel));

        request_cancel_if_needed(
            &cancel_requested,
            &stdin,
            &watchdog_tx,
            &mut cancel_dispatched,
        );
        assert_eq!(watchdog_rx.try_recv(), Err(TryRecvError::Empty));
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
    fn video_edit_rejects_invalid_trim_range_without_spawning_ffmpeg() {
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
                egui::Context::default(),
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
            match &summary.failed[0].1 {
                ConversionFailure::Other(message) => {
                    assert!(
                        message.contains("trim range"),
                        "unexpected error message: {message}"
                    );
                }
                other => panic!("expected Other failure, got {other:?}"),
            }
        }
    }

    #[test]
    fn video_edit_rejects_invalid_output_dir_without_spawning_ffmpeg() {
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
            egui::Context::default(),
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
        match &summary.failed[0].1 {
            ConversionFailure::Other(message) => {
                assert!(
                    message.contains("output directory"),
                    "unexpected error message: {message}"
                );
            }
            other => panic!("expected Other failure, got {other:?}"),
        }
    }

    #[test]
    fn pre_cancelled_video_edit_completes_without_spawning_ffmpeg() {
        let (event_tx, events) = mpsc::channel();
        let cancel_requested = Arc::new(AtomicBool::new(true));
        let stdin = Arc::new(Mutex::new(None));
        let active_watchdog = Arc::new(Mutex::new(None));
        let metadata = sample_video_metadata();
        let settings = VideoEditSettings::for_metadata(&metadata, None);

        run_video_edit_worker(
            VideoEditRequest {
                input: PathBuf::from("clip.mp4"),
                metadata,
                settings,
            },
            event_tx,
            egui::Context::default(),
            cancel_requested,
            stdin,
            active_watchdog,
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
