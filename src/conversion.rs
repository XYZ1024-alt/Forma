use std::{
    io::{self, Write as _},
    path::PathBuf,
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
    formats::{MediaKind, OutputFormat, publish_output, temporary_output_path},
};

#[derive(Debug, Clone)]
pub struct ConversionRequest {
    pub input: PathBuf,
    pub format: OutputFormat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversionFailure {
    FfmpegNotFound,
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConversionEvent {
    Progress(Option<f32>),
    Finished(PathBuf),
    Failed(ConversionFailure),
    Cancelled,
}

pub struct ConversionHandle {
    pub(crate) events: Receiver<ConversionEvent>,
    cancel_requested: Arc<AtomicBool>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    watchdog_tx: Sender<WatchdogCommand>,
    join: Option<JoinHandle<()>>,
}

#[derive(Debug, Clone, Copy)]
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

pub fn spawn_conversion(request: ConversionRequest, repaint: egui::Context) -> ConversionHandle {
    let (event_tx, events) = mpsc::channel();
    let (watchdog_tx, watchdog_rx) = mpsc::channel();
    let cancel_requested = Arc::new(AtomicBool::new(false));
    let stdin = Arc::new(Mutex::new(None));

    let worker_cancel_requested = Arc::clone(&cancel_requested);
    let worker_stdin = Arc::clone(&stdin);
    let worker_watchdog_tx = watchdog_tx.clone();
    let join = thread::spawn(move || {
        run_worker(
            request,
            event_tx,
            repaint,
            worker_cancel_requested,
            worker_stdin,
            worker_watchdog_tx,
            watchdog_rx,
        );
    });

    ConversionHandle {
        events,
        cancel_requested,
        stdin,
        watchdog_tx,
        join: Some(join),
    }
}

impl ConversionHandle {
    pub fn cancel(&self) -> Result<()> {
        if self.cancel_requested.swap(true, Ordering::AcqRel) {
            return Ok(());
        }

        let stdin_result = self
            .stdin
            .lock()
            .map_err(|_| anyhow!("FFmpeg stdin lock was poisoned"))
            .and_then(|mut stdin| {
                if let Some(stdin) = stdin.as_mut() {
                    stdin
                        .write_all(b"q\n")
                        .context("failed to request graceful FFmpeg shutdown")?;
                    stdin
                        .flush()
                        .context("failed to flush the FFmpeg shutdown request")?;
                }
                Ok(())
            });
        let watchdog_result = self
            .watchdog_tx
            .send(WatchdogCommand::Cancel)
            .context("failed to notify the FFmpeg watchdog");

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
    request: ConversionRequest,
    event_tx: Sender<ConversionEvent>,
    repaint: egui::Context,
    cancel_requested: Arc<AtomicBool>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    watchdog_tx: Sender<WatchdogCommand>,
    watchdog_rx: Receiver<WatchdogCommand>,
) {
    let temporary_path = match temporary_output_path(&request.input, request.format) {
        Ok(path) => path,
        Err(error) => {
            send_event(
                &event_tx,
                &repaint,
                ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}"))),
            );
            return;
        }
    };

    let ffmpeg_path = match embedded::ffmpeg_path() {
        Ok(path) => path,
        Err(error) => {
            remove_temporary_file(&temporary_path);
            send_event(
                &event_tx,
                &repaint,
                ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}"))),
            );
            return;
        }
    };

    let mut command = FfmpegCommand::new_with_path(ffmpeg_path);
    command
        .arg("-hide_banner")
        .arg("-stats")
        .arg("-n")
        .arg("-i")
        .arg(request.input.as_os_str())
        .args(request.format.ffmpeg_args())
        .arg(temporary_path.as_os_str());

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
            send_event(&event_tx, &repaint, ConversionEvent::Failed(failure));
            return;
        }
    };

    let process_id = child.as_inner().id();
    let process_handle = match bind_process_handle(process_id) {
        Ok(handle) => handle,
        Err(error) => {
            terminate_and_wait_without_watchdog(&mut child);
            remove_temporary_file(&temporary_path);
            send_event(
                &event_tx,
                &repaint,
                ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}"))),
            );
            return;
        }
    };
    let watchdog_join = spawn_watchdog(process_handle, watchdog_rx);

    let terminal = run_spawned_conversion(
        &request,
        &temporary_path,
        &mut child,
        &event_tx,
        &repaint,
        &cancel_requested,
        &stdin,
        &watchdog_tx,
    );

    let _ = watchdog_tx.send(WatchdogCommand::Finished);
    let watchdog_result = watchdog_join
        .join()
        .map_err(|_| anyhow!("FFmpeg watchdog panicked"));

    let terminal = match watchdog_result {
        Ok(()) => terminal,
        Err(error) => {
            remove_temporary_file(&temporary_path);
            ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}")))
        }
    };
    send_event(&event_tx, &repaint, terminal);
}

#[allow(clippy::too_many_arguments)]
fn run_spawned_conversion(
    request: &ConversionRequest,
    temporary_path: &PathBuf,
    child: &mut FfmpegChild,
    event_tx: &Sender<ConversionEvent>,
    repaint: &egui::Context,
    cancel_requested: &AtomicBool,
    stdin: &Mutex<Option<ChildStdin>>,
    watchdog_tx: &Sender<WatchdogCommand>,
) -> ConversionEvent {
    if child.take_stdout().is_none() {
        return fail_spawned_conversion(
            child,
            temporary_path,
            stdin,
            watchdog_tx,
            anyhow!("FFmpeg stdout channel was unavailable"),
        );
    }

    let Some(child_stdin) = child.take_stdin() else {
        return fail_spawned_conversion(
            child,
            temporary_path,
            stdin,
            watchdog_tx,
            anyhow!("FFmpeg stdin channel was unavailable"),
        );
    };
    match stdin.lock() {
        Ok(mut stdin) => stdin.replace(child_stdin),
        Err(_) => {
            return fail_spawned_conversion(
                child,
                temporary_path,
                stdin,
                watchdog_tx,
                anyhow!("FFmpeg stdin lock was poisoned"),
            );
        }
    };

    send_event(event_tx, repaint, ConversionEvent::Progress(None));
    request_cancel_if_needed(cancel_requested, stdin, watchdog_tx);

    let mut iterator = match child.iter() {
        Ok(iterator) => iterator,
        Err(error) => {
            return fail_spawned_conversion(
                child,
                temporary_path,
                stdin,
                watchdog_tx,
                error.context("failed to read FFmpeg events"),
            );
        }
    };

    let mut duration = None;
    let mut last_progress = 0.0_f32;
    let mut last_diagnostic = None;

    for event in &mut iterator {
        match event {
            FfmpegEvent::ParsedDuration(parsed)
                if duration.is_none()
                    && parsed.duration.is_finite()
                    && parsed.duration.is_sign_positive() =>
            {
                duration = Some(parsed.duration);
            }
            FfmpegEvent::Progress(progress) if request.format.kind() == MediaKind::Video => {
                if let ProgressUpdate::Determinate(ratio) =
                    calculate_progress(duration, &progress.time, last_progress)
                {
                    last_progress = ratio;
                    send_event(event_tx, repaint, ConversionEvent::Progress(Some(ratio)));
                }
            }
            FfmpegEvent::Log(LogLevel::Error | LogLevel::Fatal, diagnostic)
            | FfmpegEvent::Error(diagnostic)
                if !diagnostic.trim().is_empty() =>
            {
                last_diagnostic = Some(diagnostic);
            }
            _ => {}
        }
        request_cancel_if_needed(cancel_requested, stdin, watchdog_tx);
    }
    drop(iterator);
    drop_shared_stdin(stdin);

    if cancel_requested.load(Ordering::Acquire) {
        let _ = watchdog_tx.send(WatchdogCommand::Cancel);
    }

    let status = match child.wait().context("failed to wait for FFmpeg") {
        Ok(status) => status,
        Err(error) => {
            remove_temporary_file(temporary_path);
            return ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}")));
        }
    };

    if cancel_requested.load(Ordering::Acquire) {
        remove_temporary_file(temporary_path);
        return ConversionEvent::Cancelled;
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
        return ConversionEvent::Failed(ConversionFailure::Other(diagnostic));
    }

    match publish_output(temporary_path, &request.input, request.format) {
        Ok(output) => ConversionEvent::Finished(output),
        Err(error) => {
            remove_temporary_file(temporary_path);
            ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}")))
        }
    }
}

fn fail_spawned_conversion(
    child: &mut FfmpegChild,
    temporary_path: &PathBuf,
    stdin: &Mutex<Option<ChildStdin>>,
    watchdog_tx: &Sender<WatchdogCommand>,
    error: anyhow::Error,
) -> ConversionEvent {
    drop_shared_stdin(stdin);
    let _ = watchdog_tx.send(WatchdogCommand::Cancel);
    let wait_result = child.wait().context("failed to reap FFmpeg after an error");
    remove_temporary_file(temporary_path);

    match wait_result {
        Ok(_) => ConversionEvent::Failed(ConversionFailure::Other(format!("{error:#}"))),
        Err(wait_error) => ConversionEvent::Failed(ConversionFailure::Other(format!(
            "{error:#}; additionally, {wait_error:#}"
        ))),
    }
}

fn request_cancel_if_needed(
    cancel_requested: &AtomicBool,
    stdin: &Mutex<Option<ChildStdin>>,
    watchdog_tx: &Sender<WatchdogCommand>,
) {
    if !cancel_requested.load(Ordering::Acquire) {
        return;
    }

    if let Ok(mut stdin) = stdin.lock()
        && let Some(stdin) = stdin.as_mut()
    {
        let _ = stdin.write_all(b"q\n");
        let _ = stdin.flush();
    }
    let _ = watchdog_tx.send(WatchdogCommand::Cancel);
}

fn drop_shared_stdin(stdin: &Mutex<Option<ChildStdin>>) {
    if let Ok(mut stdin) = stdin.lock() {
        stdin.take();
    }
}

fn calculate_progress(duration: Option<f64>, time: &str, last_progress: f32) -> ProgressUpdate {
    let Some(duration) = duration.filter(|duration| duration.is_finite() && *duration > 0.0) else {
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

fn remove_temporary_file(path: &PathBuf) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => {}
    }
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
    use super::*;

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
}
