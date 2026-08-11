use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context as _, Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Jpg,
    Png,
    Webp,
    Bmp,
    Tiff,
    Gif,
    Mp4,
    Mkv,
    Webm,
    Mov,
    Avi,
}

pub const IMAGE_FORMATS: &[OutputFormat] = &[
    OutputFormat::Jpg,
    OutputFormat::Png,
    OutputFormat::Webp,
    OutputFormat::Bmp,
    OutputFormat::Tiff,
    OutputFormat::Gif,
];

pub const VIDEO_FORMATS: &[OutputFormat] = &[
    OutputFormat::Mp4,
    OutputFormat::Mkv,
    OutputFormat::Webm,
    OutputFormat::Mov,
    OutputFormat::Avi,
];

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "gif", "mp4", "mkv", "webm", "mov", "avi",
];

static TEMPORARY_FILE_COUNTER: AtomicU64 = AtomicU64::new(1);

impl OutputFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Gif => "gif",
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mov => "mov",
            Self::Avi => "avi",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Jpg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WEBP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Gif => "GIF",
            Self::Mp4 => "MP4",
            Self::Mkv => "MKV",
            Self::Webm => "WEBM",
            Self::Mov => "MOV",
            Self::Avi => "AVI",
        }
    }

    pub const fn kind(self) -> MediaKind {
        match self {
            Self::Jpg | Self::Png | Self::Webp | Self::Bmp | Self::Tiff | Self::Gif => {
                MediaKind::Image
            }
            Self::Mp4 | Self::Mkv | Self::Webm | Self::Mov | Self::Avi => MediaKind::Video,
        }
    }

    pub const fn ffmpeg_args(self) -> &'static [&'static str] {
        match self {
            Self::Jpg => &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "mjpeg"],
            Self::Png => &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "png"],
            Self::Webp => &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "libwebp"],
            Self::Bmp => &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "bmp"],
            Self::Tiff => &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "tiff"],
            Self::Gif => &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "gif"],
            Self::Mp4 | Self::Mov => &[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-movflags",
                "+faststart",
            ],
            Self::Mkv => &[
                "-map", "0:v:0", "-map", "0:a?", "-c:v", "libx264", "-preset", "veryfast", "-crf",
                "23", "-c:a", "aac",
            ],
            Self::Webm => &[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "32",
                "-b:v",
                "0",
                "-c:a",
                "libopus",
            ],
            Self::Avi => &[
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "mpeg4",
                "-q:v",
                "5",
                "-c:a",
                "libmp3lame",
            ],
        }
    }
}

pub fn detect_media_kind(path: &Path) -> Option<MediaKind> {
    if !path.is_file() {
        return None;
    }

    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "tif" | "tiff" | "gif" => Some(MediaKind::Image),
        "mp4" | "mkv" | "webm" | "mov" | "avi" => Some(MediaKind::Video),
        _ => None,
    }
}

pub fn output_path(input: &Path, format: OutputFormat) -> Result<PathBuf> {
    let parent = input
        .parent()
        .context("input path has no parent directory")?;
    let stem = input
        .file_stem()
        .context("input path has no file name stem")?;

    for suffix in 1_u64.. {
        let mut file_name = OsString::from(stem);
        if suffix == 1 {
            file_name.push("_converted");
        } else {
            file_name.push(format!("_converted_{suffix}"));
        }

        let mut candidate = parent.join(file_name);
        candidate.set_extension(format.extension());
        if !candidate.exists() {
            return Ok(candidate);
        }
    }

    bail!("exhausted output file name space")
}

pub fn temporary_output_path(input: &Path, format: OutputFormat) -> Result<PathBuf> {
    let parent = input
        .parent()
        .context("input path has no parent directory")?;
    let stem = input
        .file_stem()
        .context("input path has no file name stem")?;
    let process_id = std::process::id();

    loop {
        let counter = TEMPORARY_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut file_name = OsString::from(".");
        file_name.push(stem);
        file_name.push(format!(
            ".forma-part-{process_id}-{counter}.{}",
            format.extension()
        ));

        let candidate = parent.join(file_name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
}

pub(crate) fn publish_output(
    temporary_path: &Path,
    input: &Path,
    format: OutputFormat,
) -> Result<PathBuf> {
    loop {
        let candidate = output_path(input, format)?;
        match rename_without_replacement(temporary_path, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(_error) if candidate.exists() => continue,
            Err(error) => {
                return Err(error).with_context(|| {
                    format!(
                        "failed to publish converted output from {} to {}",
                        temporary_path.display(),
                        candidate.display()
                    )
                });
            }
        }
    }
}

#[cfg(windows)]
fn rename_without_replacement(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            existing_file_name: *const u16,
            new_file_name: *const u16,
            flags: u32,
        ) -> i32;
    }

    let source = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();

    // No MOVEFILE_REPLACE_EXISTING flag: publishing fails atomically if another
    // process already claimed the candidate name.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn rename_without_replacement(source: &Path, destination: &Path) -> io::Result<()> {
    std::fs::hard_link(source, destination)?;
    std::fs::remove_file(source)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
        thread,
    };

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let counter = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "forma-formats-test-{}-{counter}",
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

    fn create_file(directory: &Path, name: &str, contents: &[u8]) -> PathBuf {
        let path = directory.join(name);
        fs::write(&path, contents).expect("write test file");
        path
    }

    #[test]
    fn detects_supported_extensions_case_insensitively() {
        let directory = TestDirectory::new();
        for extension in ["JPG", "jPeG", "PNG", "WEBP", "BMP", "TIF", "TIFF", "GIF"] {
            let path = create_file(directory.path(), &format!("image.{extension}"), b"image");
            assert_eq!(detect_media_kind(&path), Some(MediaKind::Image));
        }
        for extension in ["MP4", "mKv", "WEBM", "MOV", "AVI"] {
            let path = create_file(directory.path(), &format!("video.{extension}"), b"video");
            assert_eq!(detect_media_kind(&path), Some(MediaKind::Video));
        }
    }

    #[test]
    fn rejects_directories_missing_extensions_and_unsupported_extensions() {
        let directory = TestDirectory::new();
        let no_extension = create_file(directory.path(), "media", b"media");
        let unsupported = create_file(directory.path(), "media.txt", b"media");

        assert_eq!(detect_media_kind(directory.path()), None);
        assert_eq!(detect_media_kind(&no_extension), None);
        assert_eq!(detect_media_kind(&unsupported), None);
    }

    #[test]
    fn creates_converted_output_name() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        assert_eq!(
            output_path(&input, OutputFormat::Png).expect("output path"),
            directory.path().join("photo_converted.png")
        );
    }

    #[test]
    fn increments_output_suffix_when_name_exists() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        create_file(directory.path(), "photo_converted.png", b"existing");

        assert_eq!(
            output_path(&input, OutputFormat::Png).expect("output path"),
            directory.path().join("photo_converted_2.png")
        );
    }

    #[test]
    fn concurrent_publishers_do_not_clobber_each_other() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        let first_temporary = create_file(directory.path(), ".first.part.png", b"first");
        let second_temporary = create_file(directory.path(), ".second.part.png", b"second");

        let first_input = input.clone();
        let first = thread::spawn(move || {
            publish_output(&first_temporary, &first_input, OutputFormat::Png)
                .expect("publish first output")
        });
        let second_input = input.clone();
        let second = thread::spawn(move || {
            publish_output(&second_temporary, &second_input, OutputFormat::Png)
                .expect("publish second output")
        });

        let first_output = first.join().expect("join first publisher");
        let second_output = second.join().expect("join second publisher");
        assert_ne!(first_output, second_output);
        assert!(
            !fs::read(&first_output)
                .expect("read first output")
                .is_empty()
        );
        assert!(
            !fs::read(&second_output)
                .expect("read second output")
                .is_empty()
        );
    }

    #[test]
    fn temporary_output_contains_process_counter_and_extension() {
        let directory = TestDirectory::new();
        let input = directory.path().join("photo.jpg");
        let temporary = temporary_output_path(&input, OutputFormat::Webp).expect("temporary path");
        let name = temporary
            .file_name()
            .expect("temporary file name")
            .to_string_lossy();

        assert!(name.starts_with(".photo.forma-part-"));
        assert!(name.contains(&std::process::id().to_string()));
        assert_eq!(
            temporary.extension().and_then(|value| value.to_str()),
            Some("webp")
        );
    }

    #[test]
    fn output_formats_expose_fixed_ffmpeg_arguments() {
        let cases: &[(OutputFormat, &[&str])] = &[
            (
                OutputFormat::Jpg,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "mjpeg"],
            ),
            (
                OutputFormat::Png,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "png"],
            ),
            (
                OutputFormat::Webp,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "libwebp"],
            ),
            (
                OutputFormat::Bmp,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "bmp"],
            ),
            (
                OutputFormat::Tiff,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "tiff"],
            ),
            (
                OutputFormat::Gif,
                &["-map", "0:v:0", "-frames:v", "1", "-an", "-c:v", "gif"],
            ),
            (
                OutputFormat::Mp4,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "23",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-movflags",
                    "+faststart",
                ],
            ),
            (
                OutputFormat::Mkv,
                &[
                    "-map", "0:v:0", "-map", "0:a?", "-c:v", "libx264", "-preset", "veryfast",
                    "-crf", "23", "-c:a", "aac",
                ],
            ),
            (
                OutputFormat::Webm,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libvpx-vp9",
                    "-crf",
                    "32",
                    "-b:v",
                    "0",
                    "-c:a",
                    "libopus",
                ],
            ),
            (
                OutputFormat::Mov,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "23",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-movflags",
                    "+faststart",
                ],
            ),
            (
                OutputFormat::Avi,
                &[
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "mpeg4",
                    "-q:v",
                    "5",
                    "-c:a",
                    "libmp3lame",
                ],
            ),
        ];

        for (format, expected) in cases {
            assert_eq!(
                format.ffmpeg_args(),
                *expected,
                "{} arguments",
                format.label()
            );
        }
    }
}
