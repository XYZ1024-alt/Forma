//! Runtime extraction of the FFmpeg binary embedded at build time.
//!
//! When the build is configured with `FORMA_FFMPEG_PATH` (the packaging
//! script does this), the FFmpeg executable is embedded into Forma.exe so the
//! portable package stays a single file. On first use it is extracted to a
//! per-user cache directory and reused afterwards, keyed by the SHA-256 of
//! the embedded bytes. Development builds embed nothing and fall back to the
//! classic sidecar / PATH lookup.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};

/// FFmpeg executable embedded at build time; empty when not configured.
pub const FFMPEG_BYTES: &[u8] = include_bytes!(env!("FORMA_FFMPEG_BYTES"));

/// SHA-256 (hex) of [`FFMPEG_BYTES`], used to detect stale extractions.
pub const FFMPEG_SHA256: &str = env!("FORMA_FFMPEG_SHA256");

#[cfg(windows)]
const FFMPEG_FILE_NAME: &str = "ffmpeg.exe";
#[cfg(not(windows))]
const FFMPEG_FILE_NAME: &str = "ffmpeg";

/// Resolves the FFmpeg executable used for conversions.
///
/// With an embedded binary, extracts it on first use and returns the cached
/// path. Without one (development builds), behaves exactly like
/// `ffmpeg_sidecar::paths::ffmpeg_path`: an executable next to Forma.exe,
/// then `ffmpeg` on PATH.
pub fn ffmpeg_path() -> Result<PathBuf> {
    if FFMPEG_BYTES.is_empty() {
        return Ok(ffmpeg_sidecar::paths::ffmpeg_path());
    }
    ensure_extracted().context("failed to extract the embedded FFmpeg binary")
}

fn ensure_extracted() -> Result<PathBuf> {
    let directory = cache_directory();
    let executable = directory.join(FFMPEG_FILE_NAME);
    let marker = directory.join(format!("{FFMPEG_FILE_NAME}.sha256"));

    if extracted_is_current(&executable, &marker) {
        return Ok(executable);
    }

    fs::create_dir_all(&directory)
        .with_context(|| format!("failed to create {}", directory.display()))?;

    // Write through a unique temporary sibling and rename so a crash never
    // leaves a partial executable that would pass the next launch's check.
    let temporary = directory.join(format!("{FFMPEG_FILE_NAME}.tmp-{}", std::process::id()));
    fs::write(&temporary, FFMPEG_BYTES)
        .with_context(|| format!("failed to write {}", temporary.display()))?;
    replace_file(&temporary, &executable)?;

    let marker_temporary = directory.join(format!(
        "{FFMPEG_FILE_NAME}.sha256.tmp-{}",
        std::process::id()
    ));
    fs::write(&marker_temporary, FFMPEG_SHA256)
        .with_context(|| format!("failed to write {}", marker_temporary.display()))?;
    replace_file(&marker_temporary, &marker)?;

    Ok(executable)
}

fn extracted_is_current(executable: &Path, marker: &Path) -> bool {
    if !executable.is_file() {
        return false;
    }
    match fs::read_to_string(marker) {
        Ok(stored) => stored.trim() == FFMPEG_SHA256,
        Err(_) => false,
    }
}

/// Moves `temporary` over `destination`, tolerating a stale destination that
/// `std::fs::rename` cannot replace on Windows.
fn replace_file(temporary: &Path, destination: &Path) -> Result<()> {
    match fs::remove_file(destination) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error)
                .with_context(|| format!("failed to remove {}", destination.display()));
        }
    }
    fs::rename(temporary, destination).with_context(|| {
        format!(
            "failed to move {} over {}",
            temporary.display(),
            destination.display()
        )
    })
}

/// A per-user cache directory: extracting next to a portable Forma.exe would
/// defeat the single-file packaging.
fn cache_directory() -> PathBuf {
    for variable in ["LOCALAPPDATA", "XDG_CACHE_HOME"] {
        if let Some(base) = env::var_os(variable) {
            return PathBuf::from(base).join("Forma").join("bin");
        }
    }
    if let Some(home) = env::var_os("HOME") {
        return PathBuf::from(home).join(".cache").join("forma").join("bin");
    }
    env::temp_dir().join("forma").join("bin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracted_ffmpeg_runs_version_check() {
        if FFMPEG_BYTES.is_empty() {
            // Development build without an embedded FFmpeg; nothing to verify.
            return;
        }

        // Extract twice: the second call must take the cached fast path and
        // still resolve to a working executable.
        let first = ffmpeg_path().expect("first extraction should succeed");
        let second = ffmpeg_path().expect("cached extraction should succeed");
        assert_eq!(first, second, "both resolutions must agree on the path");

        let output = std::process::Command::new(&first)
            .arg("-version")
            .output()
            .expect("extracted FFmpeg should execute");
        assert!(
            output.status.success(),
            "ffmpeg -version failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.starts_with("ffmpeg version"),
            "unexpected ffmpeg banner: {stdout}"
        );
    }
}
