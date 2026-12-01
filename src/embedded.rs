//! Runtime extraction of the FFmpeg binary embedded at build time.
//!
//! When the build is configured with `FORMA_FFMPEG_PATH` (the packaging
//! script does this), the FFmpeg executable is embedded into Forma.exe so the
//! portable package stays a single file. On first use it is extracted to a
//! per-user cache directory and reused afterwards, keyed by the SHA-256 of
//! the embedded bytes. Development builds embed nothing and fall back in
//! order: a sidecar executable next to Forma.exe, an executable on `PATH`,
//! then any cached executable in Forma's per-user cache directory.

use std::{
    env,
    ffi::OsStr,
    fs, io,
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
/// path. Without one (development builds), resolves in order:
/// 1. A sidecar executable next to Forma.exe (`ffmpeg_sidecar::paths::ffmpeg_path`).
/// 2. An executable on `PATH`.
/// 3. A cached executable in Forma's per-user cache directory.
///
/// If none exist, returns the bare `ffmpeg_sidecar::paths::ffmpeg_path` value
/// so spawning still surfaces `ErrorKind::NotFound`.
pub fn ffmpeg_path() -> Result<PathBuf> {
    if FFMPEG_BYTES.is_empty() {
        return Ok(resolve_unembedded_ffmpeg_path());
    }
    ensure_extracted().context("failed to extract the embedded FFmpeg binary")
}

fn resolve_unembedded_ffmpeg_path() -> PathBuf {
    let path_env = env::var_os("PATH");
    let cache_dir = cache_directory();
    resolve_unembedded_ffmpeg_path_from(
        ffmpeg_sidecar::paths::ffmpeg_path(),
        path_env.as_deref(),
        &cache_dir,
    )
}

fn resolve_unembedded_ffmpeg_path_from(
    sidecar: PathBuf,
    path_env: Option<&OsStr>,
    cache_dir: &Path,
) -> PathBuf {
    if sidecar.is_absolute() && sidecar.is_file() {
        return sidecar;
    }

    if let Some(path_env) = path_env {
        for directory in env::split_paths(path_env) {
            if directory.as_os_str().is_empty() {
                continue;
            }
            let candidate = directory.join(FFMPEG_FILE_NAME);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    let cached = cache_dir.join(FFMPEG_FILE_NAME);
    if cached.is_file() {
        return cached;
    }

    sidecar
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
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let counter = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "forma-embedded-test-{}-{counter}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }

        fn subdir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).expect("create test subdirectory");
            path
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn create_dummy_ffmpeg(directory: &Path) -> PathBuf {
        let path = directory.join(FFMPEG_FILE_NAME);
        fs::write(&path, b"ffmpeg").expect("write dummy ffmpeg");
        path
    }

    #[test]
    fn unembedded_lookup_prefers_sidecar_over_path_and_cache() {
        let root = TestDirectory::new();
        let sidecar_dir = root.subdir("sidecar");
        let path_dir = root.subdir("path");
        let cache_dir = root.subdir("cache");

        let sidecar = create_dummy_ffmpeg(&sidecar_dir);
        let _path_exe = create_dummy_ffmpeg(&path_dir);
        let _cache_exe = create_dummy_ffmpeg(&cache_dir);
        let path_env = env::join_paths([&path_dir]).expect("join PATH");

        let resolved =
            resolve_unembedded_ffmpeg_path_from(sidecar.clone(), Some(&path_env), &cache_dir);
        assert_eq!(resolved, sidecar);
    }

    #[test]
    fn unembedded_lookup_prefers_path_over_cache() {
        let root = TestDirectory::new();
        let empty_path_dir = root.subdir("empty-path");
        let path_dir = root.subdir("path");
        let cache_dir = root.subdir("cache");

        let path_exe = create_dummy_ffmpeg(&path_dir);
        let _cache_exe = create_dummy_ffmpeg(&cache_dir);
        let path_env = env::join_paths([&empty_path_dir, &path_dir]).expect("join PATH");

        let resolved = resolve_unembedded_ffmpeg_path_from(
            PathBuf::from("ffmpeg"),
            Some(&path_env),
            &cache_dir,
        );
        assert_eq!(resolved, path_exe);
    }

    #[test]
    fn unembedded_lookup_uses_cache_when_sidecar_and_path_absent() {
        let root = TestDirectory::new();
        let empty_path_dir = root.subdir("empty-path");
        let cache_dir = root.subdir("cache");

        let cache_exe = create_dummy_ffmpeg(&cache_dir);
        let path_env = env::join_paths([&empty_path_dir]).expect("join PATH");

        let resolved_with_empty_path = resolve_unembedded_ffmpeg_path_from(
            PathBuf::from("ffmpeg"),
            Some(&path_env),
            &cache_dir,
        );
        assert_eq!(resolved_with_empty_path, cache_exe);

        let resolved_without_path =
            resolve_unembedded_ffmpeg_path_from(PathBuf::from("ffmpeg"), None, &cache_dir);
        assert_eq!(resolved_without_path, cache_exe);

        let missing_sidecar = root.subdir("missing-sidecar").join(FFMPEG_FILE_NAME);
        let resolved_with_missing_sidecar =
            resolve_unembedded_ffmpeg_path_from(missing_sidecar, Some(&path_env), &cache_dir);
        assert_eq!(resolved_with_missing_sidecar, cache_exe);
    }

    #[test]
    fn unembedded_lookup_falls_back_to_sidecar_when_none_exist() {
        let root = TestDirectory::new();
        let path_dir = root.subdir("path");
        let cache_dir = root.subdir("cache");

        // A directory with the executable's name must not be treated as a binary.
        fs::create_dir_all(path_dir.join(FFMPEG_FILE_NAME)).expect("create directory collision");
        let path_env = env::join_paths([&path_dir]).expect("join PATH");

        let sidecar = PathBuf::from("ffmpeg");
        let resolved =
            resolve_unembedded_ffmpeg_path_from(sidecar.clone(), Some(&path_env), &cache_dir);
        assert_eq!(resolved, sidecar);
    }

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
