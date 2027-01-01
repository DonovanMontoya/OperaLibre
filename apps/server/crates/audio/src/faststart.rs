use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::{FFMPEG_TRACK_INPUT_OPTIONS, find_on_path};

const MP4_EXTENSIONS: &[&str] = &["m4a", "m4b", "mp4"];

pub const TEMP_PREFIX: &str = ".operalibre-faststart-";

pub const MIN_FREE_HEADROOM_BYTES: u64 = 512 * 1024 * 1024;

const MAX_BOXES: usize = 4_096;

const DURATION_TOLERANCE_SECONDS: f64 = 1.0;

const PROBE_TIMEOUT: Duration = Duration::from_secs(120);

const REMUX_BASE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const REMUX_MIN_BYTES_PER_SECOND: u64 = 1024 * 1024;

const CHILD_POLL_INTERVAL: Duration = Duration::from_millis(50);

pub fn is_mp4_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            MP4_EXTENSIONS
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(extension))
        })
}

pub fn is_work_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(TEMP_PREFIX))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Faststart,
    Trailing,
    Unknown,
}

pub fn inspect(path: &Path) -> io::Result<Layout> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    inspect_boxes(&mut file, size)
}

pub fn inspect_boxes<R: Read + Seek>(reader: &mut R, size: u64) -> io::Result<Layout> {
    let mut offset = 0_u64;
    let mut seen_mdat = false;

    for index in 0..MAX_BOXES {
        if offset.saturating_add(8) > size {
            break;
        }
        reader.seek(SeekFrom::Start(offset))?;
        let mut header = [0_u8; 8];
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error),
        }

        let mut header_len = 8_u64;
        let mut box_size = u64::from(u32::from_be_bytes([
            header[0], header[1], header[2], header[3],
        ]));
        let box_type = [header[4], header[5], header[6], header[7]];

        if index == 0 && &box_type != b"ftyp" {
            return Ok(Layout::Unknown);
        }
        if !box_type.iter().all(|byte| byte.is_ascii_graphic()) {
            return Ok(Layout::Unknown);
        }

        if box_size == 1 {
            let mut extended = [0_u8; 8];
            match reader.read_exact(&mut extended) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    return Ok(Layout::Unknown);
                }
                Err(error) => return Err(error),
            }
            box_size = u64::from_be_bytes(extended);
            header_len = 16;
        } else if box_size == 0 {
            box_size = size - offset;
        }

        if box_size < header_len || offset.saturating_add(box_size) > size {
            return Ok(Layout::Unknown);
        }

        match &box_type {
            b"moov" => {
                return Ok(if seen_mdat {
                    Layout::Trailing
                } else {
                    Layout::Faststart
                });
            }
            b"mdat" => seen_mdat = true,
            _ => {}
        }

        offset += box_size;
    }

    Ok(Layout::Unknown)
}

#[derive(Debug, Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
}

pub fn discover_tools(ffmpeg: Option<PathBuf>, ffprobe: Option<PathBuf>) -> Option<Tools> {
    let ffmpeg = ffmpeg
        .filter(|path| path.is_file())
        .or_else(|| find_on_path(&["ffmpeg", "ffmpeg.exe"]))?;
    let ffprobe = ffprobe
        .filter(|path| path.is_file())
        .or_else(|| sibling_tool(&ffmpeg, "ffprobe"))
        .or_else(|| find_on_path(&["ffprobe", "ffprobe.exe"]));
    Some(Tools { ffmpeg, ffprobe })
}

fn sibling_tool(ffmpeg: &Path, name: &str) -> Option<PathBuf> {
    let parent = ffmpeg.parent()?;
    let suffix = if ffmpeg
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        ".exe"
    } else {
        ""
    };
    let path = parent.join(format!("{name}{suffix}"));
    path.is_file().then_some(path)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaSummary {
    pub duration_seconds: Option<f64>,
    pub audio_streams: usize,
    pub video_streams: usize,
    pub chapters: usize,
}

pub fn probe(tools: &Tools, path: &Path) -> Option<MediaSummary> {
    let ffprobe = tools.ffprobe.as_ref()?;
    let output = Command::new(ffprobe)
        .arg("-v")
        .arg("error")
        .arg("-of")
        .arg("json")
        .arg("-show_format")
        .arg("-show_streams")
        .arg("-show_chapters")
        .args(FFMPEG_TRACK_INPUT_OPTIONS)
        .arg(path)
        .output_within(PROBE_TIMEOUT)
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let streams = parsed
        .get("streams")
        .and_then(|value| value.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    let duration_seconds = parsed
        .get("format")
        .and_then(|format| format.get("duration"))
        .and_then(|duration| duration.as_str())
        .and_then(|duration| duration.parse::<f64>().ok())
        .filter(|duration| duration.is_finite() && *duration > 0.0);
    let count_of = |wanted: &str| {
        streams
            .iter()
            .filter(|stream| {
                stream
                    .get("codec_type")
                    .and_then(|value| value.as_str())
                    .is_some_and(|value| value == wanted)
            })
            .count()
    };
    Some(MediaSummary {
        duration_seconds,
        audio_streams: count_of("audio"),
        video_streams: count_of("video"),
        chapters: parsed
            .get("chapters")
            .and_then(|value| value.as_array())
            .map(Vec::len)
            .unwrap_or(0),
    })
}

#[derive(Debug)]
pub enum ConversionError {
    NotEnoughSpace {
        needed_bytes: u64,
        available_bytes: u64,
    },
    Remux {
        message: String,
    },
    Verification {
        message: String,
    },
    Io(io::Error),
}

impl std::fmt::Display for ConversionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotEnoughSpace {
                needed_bytes,
                available_bytes,
            } => write!(
                formatter,
                "not enough free space: needs {} MiB with {} MiB available",
                needed_bytes / (1024 * 1024),
                available_bytes / (1024 * 1024)
            ),
            Self::Remux { message } => write!(formatter, "ffmpeg failed: {message}"),
            Self::Verification { message } => {
                write!(formatter, "conversion rejected: {message}")
            }
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl From<io::Error> for ConversionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Converted {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub duration_verified: bool,
}

pub fn convert_in_place(
    tools: &Tools,
    path: &Path,
    min_free_bytes: u64,
) -> Result<Converted, ConversionError> {
    convert_in_place_within(tools, path, min_free_bytes, remux_timeout)
}

fn remux_timeout(bytes: u64) -> Duration {
    REMUX_BASE_TIMEOUT + Duration::from_secs(bytes / REMUX_MIN_BYTES_PER_SECOND)
}

fn convert_in_place_within(
    tools: &Tools,
    path: &Path,
    min_free_bytes: u64,
    remux_timeout: fn(u64) -> Duration,
) -> Result<Converted, ConversionError> {
    let original = Original::of(path)?;
    let before_bytes = original.bytes;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));

    let available_bytes = crate::storage::available_space(parent)?;
    let needed_bytes = before_bytes.saturating_add(min_free_bytes);
    if available_bytes < needed_bytes {
        return Err(ConversionError::NotEnoughSpace {
            needed_bytes,
            available_bytes,
        });
    }

    let before = probe(tools, path);
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("mp4");
    let token = format!(
        "{:016x}",
        getrandom::u64().expect("operating system CSPRNG unavailable")
    );
    let temp_path = parent.join(format!("{TEMP_PREFIX}{token}.{extension}"));
    let backup_path = parent.join(format!("{TEMP_PREFIX}backup-{token}"));

    let result = remux_and_swap(
        tools,
        path,
        &original,
        &temp_path,
        &backup_path,
        before.as_ref(),
        remux_timeout(before_bytes),
    );
    if result.is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
    let _ = std::fs::remove_file(&backup_path);
    result
}

struct Original {
    resolved: PathBuf,
    handle: crate::storage::FileHandle,
    bytes: u64,
}

impl Original {
    fn of(path: &Path) -> io::Result<Self> {
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Ok(Self {
            resolved: std::fs::canonicalize(path)?,
            handle: crate::storage::FileHandle::from_path(path)?,
            bytes: metadata.len(),
        })
    }

    fn still_at(&self, path: &Path) -> io::Result<bool> {
        Ok(std::fs::symlink_metadata(path)?.is_file()
            && std::fs::canonicalize(path)? == self.resolved
            && crate::storage::FileHandle::from_path(path)? == self.handle)
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "swaps the remuxed audio over the original and restores the hard-linked backup"
)]
fn remux_and_swap(
    tools: &Tools,
    path: &Path,
    original: &Original,
    temp_path: &Path,
    backup_path: &Path,
    before: Option<&MediaSummary>,
    remux_timeout: Duration,
) -> Result<Converted, ConversionError> {
    let before_bytes = original.bytes;
    let output = Command::new(&tools.ffmpeg)
        .arg("-nostdin")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-y")
        .args(FFMPEG_TRACK_INPUT_OPTIONS)
        .arg("-i")
        .arg(path)
        .arg("-map")
        .arg("0:a")
        .arg("-map")
        .arg("0:v?")
        .arg("-map_metadata")
        .arg("0")
        .arg("-map_chapters")
        .arg("0")
        .arg("-c")
        .arg("copy")
        .arg("-movflags")
        .arg("+faststart")
        .arg(temp_path)
        .output_within(remux_timeout)?;
    if !output.status.success() {
        return Err(ConversionError::Remux {
            message: command_message(&output),
        });
    }

    let after_bytes = std::fs::metadata(temp_path)?.len();
    match inspect(temp_path)? {
        Layout::Faststart => {}
        layout => {
            return Err(ConversionError::Verification {
                message: format!("the converted file is not faststart ({layout:?})"),
            });
        }
    }
    let after = probe(tools, temp_path);
    verify(before_bytes, after_bytes, before, after.as_ref())?;
    // The original is deleted once this file has its name, so it has to be on
    // the disk by then. That can take a while, so look for a replaced original
    // only afterwards.
    flush(temp_path)?;
    if !original.still_at(path)? {
        return Err(ConversionError::Verification {
            message: "the file was replaced while it was being converted".to_string(),
        });
    }

    if let Ok(metadata) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(temp_path, metadata.permissions());
    }

    let linked = std::fs::hard_link(path, backup_path).is_ok();
    if let Err(error) = std::fs::rename(temp_path, path) {
        if linked && !path.exists() {
            let _ = std::fs::rename(backup_path, path);
        }
        return Err(ConversionError::Io(error));
    }

    Ok(Converted {
        before_bytes,
        after_bytes,
        duration_verified: before
            .and_then(|summary| summary.duration_seconds)
            .is_some()
            && after.and_then(|summary| summary.duration_seconds).is_some(),
    })
}

fn flush(path: &Path) -> io::Result<()> {
    // Windows only flushes a file opened for writing.
    let flushed = std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .sync_all();
    match flushed {
        // Some network shares have no way to do this, above all on a Mac.
        #[cfg(unix)]
        Err(error) if error.raw_os_error() == Some(libc::ENOTSUP) => Ok(()),
        flushed => flushed,
    }
}

fn verify(
    before_bytes: u64,
    after_bytes: u64,
    before: Option<&MediaSummary>,
    after: Option<&MediaSummary>,
) -> Result<(), ConversionError> {
    let reject = |message: String| Err(ConversionError::Verification { message });

    if after_bytes == 0 {
        return reject("the converted file was empty".to_string());
    }
    if after_bytes < before_bytes / 2 {
        return reject(format!(
            "the converted file is {after_bytes} bytes against {before_bytes} in the original"
        ));
    }

    let (Some(before), Some(after)) = (before, after) else {
        return Ok(());
    };

    if after.audio_streams != before.audio_streams {
        return reject(format!(
            "audio stream count changed from {} to {}",
            before.audio_streams, after.audio_streams
        ));
    }
    if after.video_streams < before.video_streams {
        return reject(format!(
            "cover art or video streams dropped from {} to {}",
            before.video_streams, after.video_streams
        ));
    }
    if after.chapters < before.chapters {
        return reject(format!(
            "chapter count dropped from {} to {}",
            before.chapters, after.chapters
        ));
    }
    if let (Some(before_duration), Some(after_duration)) =
        (before.duration_seconds, after.duration_seconds)
    {
        let tolerance = DURATION_TOLERANCE_SECONDS.max(before_duration * 0.005);
        if (before_duration - after_duration).abs() > tolerance {
            return reject(format!(
                "duration changed from {before_duration:.1}s to {after_duration:.1}s"
            ));
        }
    } else if before.duration_seconds.is_some() {
        return reject("the converted file reported no duration".to_string());
    }

    Ok(())
}

fn command_message(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = stderr.trim();
    if text.is_empty() {
        format!("exit status {}", output.status)
    } else {
        text.lines().last().unwrap_or(text).to_string()
    }
}

trait OutputWithin {
    fn output_within(&mut self, timeout: Duration) -> io::Result<Output>;
}

impl OutputWithin for Command {
    fn output_within(&mut self, timeout: Duration) -> io::Result<Output> {
        let mut child = self
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());

        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(CHILD_POLL_INTERVAL),
                waited => {
                    let _ = child.kill();
                    let _ = child.wait();
                    waited?;
                    let program = Path::new(self.get_program());
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!(
                            "{} did not finish within {} minutes",
                            program.file_name().unwrap_or_default().to_string_lossy(),
                            timeout.as_secs().div_ceil(60)
                        ),
                    ));
                }
            }
        };
        Ok(Output {
            status,
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
        })
    }
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    })
}

pub fn sweep_work_files(directory: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_file() && is_work_file(&path) && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "tests write temporary fixtures")]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn box_bytes(kind: &[u8; 4], payload_len: usize) -> Vec<u8> {
        let size = (8 + payload_len) as u32;
        let mut bytes = size.to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.extend(std::iter::repeat_n(0_u8, payload_len));
        bytes
    }

    fn layout_of(bytes: Vec<u8>) -> Layout {
        let size = bytes.len() as u64;
        inspect_boxes(&mut Cursor::new(bytes), size).expect("inspection should not fail")
    }

    #[test]
    fn moov_before_mdat_is_faststart() {
        let mut bytes = box_bytes(b"ftyp", 16);
        bytes.extend(box_bytes(b"moov", 32));
        bytes.extend(box_bytes(b"mdat", 64));
        assert_eq!(layout_of(bytes), Layout::Faststart);
    }

    #[test]
    fn moov_after_mdat_needs_conversion() {
        let mut bytes = box_bytes(b"ftyp", 16);
        bytes.extend(box_bytes(b"free", 8));
        bytes.extend(box_bytes(b"mdat", 64));
        bytes.extend(box_bytes(b"moov", 32));
        assert_eq!(layout_of(bytes), Layout::Trailing);
    }

    #[test]
    fn sixty_four_bit_mdat_size_is_followed() {
        let mut bytes = box_bytes(b"ftyp", 16);
        bytes.extend(1_u32.to_be_bytes());
        bytes.extend_from_slice(b"mdat");
        bytes.extend((16_u64 + 40).to_be_bytes());
        bytes.extend(std::iter::repeat_n(0_u8, 40));
        bytes.extend(box_bytes(b"moov", 24));
        assert_eq!(layout_of(bytes), Layout::Trailing);
    }

    #[test]
    fn a_file_without_moov_is_left_alone() {
        let mut bytes = box_bytes(b"ftyp", 16);
        bytes.extend(box_bytes(b"mdat", 64));
        assert_eq!(layout_of(bytes), Layout::Unknown);
    }

    #[test]
    fn non_mp4_bytes_are_left_alone() {
        let bytes = b"ID3\x04\x00\x00\x00\x00\x00\x00some mp3 payload".to_vec();
        assert_eq!(layout_of(bytes), Layout::Unknown);
    }

    #[test]
    fn a_truncated_box_is_left_alone() {
        let mut bytes = box_bytes(b"ftyp", 16);
        bytes.extend(4096_u32.to_be_bytes());
        bytes.extend_from_slice(b"mdat");
        bytes.extend(std::iter::repeat_n(0_u8, 16));
        assert_eq!(layout_of(bytes), Layout::Unknown);
    }

    #[test]
    fn a_zero_sized_box_runs_to_the_end() {
        let mut bytes = box_bytes(b"ftyp", 16);
        bytes.extend(0_u32.to_be_bytes());
        bytes.extend_from_slice(b"mdat");
        bytes.extend(std::iter::repeat_n(0_u8, 32));
        assert_eq!(layout_of(bytes), Layout::Unknown);
    }

    #[test]
    fn only_mp4_family_extensions_are_candidates() {
        assert!(is_mp4_file(Path::new("/books/one.m4b")));
        assert!(is_mp4_file(Path::new("/books/one.M4A")));
        assert!(is_mp4_file(Path::new("/books/one.mp4")));
        assert!(!is_mp4_file(Path::new("/books/one.mp3")));
        assert!(!is_mp4_file(Path::new("/books/one.flac")));
    }

    #[test]
    fn work_files_are_recognised() {
        assert!(is_work_file(Path::new(&format!(
            "/books/{TEMP_PREFIX}abc.m4b"
        ))));
        assert!(is_work_file(Path::new(&format!(
            "/books/{TEMP_PREFIX}backup-abc"
        ))));
        assert!(!is_work_file(Path::new("/books/real.m4b")));
    }

    #[test]
    fn verification_rejects_a_truncated_result() {
        let error = verify(1_000_000, 10_000, None, None).expect_err("should reject");
        assert!(matches!(error, ConversionError::Verification { .. }));
    }

    #[test]
    fn verification_rejects_lost_chapters() {
        let before = MediaSummary {
            duration_seconds: Some(3600.0),
            audio_streams: 1,
            video_streams: 1,
            chapters: 24,
        };
        let after = MediaSummary {
            chapters: 0,
            ..before
        };
        let error =
            verify(1_000_000, 990_000, Some(&before), Some(&after)).expect_err("should reject");
        assert!(matches!(error, ConversionError::Verification { .. }));
    }

    #[test]
    fn verification_rejects_a_changed_duration() {
        let before = MediaSummary {
            duration_seconds: Some(3600.0),
            audio_streams: 1,
            video_streams: 0,
            chapters: 0,
        };
        let after = MediaSummary {
            duration_seconds: Some(3400.0),
            ..before
        };
        let error =
            verify(1_000_000, 990_000, Some(&before), Some(&after)).expect_err("should reject");
        assert!(matches!(error, ConversionError::Verification { .. }));
    }

    #[test]
    fn verification_accepts_an_identical_remux() {
        let before = MediaSummary {
            duration_seconds: Some(3600.0),
            audio_streams: 1,
            video_streams: 1,
            chapters: 24,
        };
        let after = MediaSummary {
            duration_seconds: Some(3600.2),
            ..before
        };
        verify(1_000_000, 1_000_120, Some(&before), Some(&after)).expect("should accept");
    }

    fn write_audiobook_fixture(tools: &Tools, path: &Path) {
        let metadata_path = path.with_extension("ffmetadata");
        std::fs::write(
            &metadata_path,
            ";FFMETADATA1\ntitle=Test Book\n\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=3000\ntitle=One\n\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=3000\nEND=6000\ntitle=Two\n",
        )
        .unwrap();
        let created = Command::new(&tools.ffmpeg)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=6",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=64x64:d=1",
                "-i",
            ])
            .arg(&metadata_path)
            .args([
                "-map",
                "0:a",
                "-map",
                "1:v",
                "-map_metadata",
                "2",
                "-c:a",
                "aac",
                "-c:v",
                "mjpeg",
                "-frames:v",
                "1",
                "-disposition:v",
                "attached_pic",
            ])
            .arg(path)
            .status()
            .expect("ffmpeg should run");
        assert!(created.success());
        std::fs::remove_file(metadata_path).unwrap();
    }

    #[test]
    fn a_book_with_a_chapter_text_track_and_cover_art_converts() {
        let Some(tools) = discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book.m4b");
        write_audiobook_fixture(&tools, &book);

        let before = probe(&tools, &book).expect("ffprobe should describe the fixture");
        assert_eq!(before.chapters, 2);
        assert_eq!(before.video_streams, 1);
        assert_eq!(inspect(&book).unwrap(), Layout::Trailing);

        convert_in_place(&tools, &book, 0).expect("conversion should succeed");
        assert_eq!(inspect(&book).unwrap(), Layout::Faststart);

        let after = probe(&tools, &book).expect("ffprobe should describe the result");
        assert_eq!(after.chapters, before.chapters);
        assert_eq!(after.audio_streams, before.audio_streams);
        assert_eq!(after.video_streams, before.video_streams);
    }

    #[test]
    fn a_real_file_is_converted_in_place_and_keeps_its_audio() {
        let Some(tools) = discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book.m4b");
        let created = Command::new(&tools.ffmpeg)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=3",
                "-c:a",
                "aac",
            ])
            .arg(&book)
            .status()
            .expect("ffmpeg should run");
        assert!(created.success());

        assert_eq!(inspect(&book).unwrap(), Layout::Trailing);
        let before = probe(&tools, &book);

        let converted = convert_in_place(&tools, &book, 0).expect("conversion should succeed");
        assert!(converted.after_bytes > 0);
        assert_eq!(inspect(&book).unwrap(), Layout::Faststart);

        if let (Some(before), Some(after)) = (before, probe(&tools, &book)) {
            assert!(converted.duration_verified);
            let (Some(before_duration), Some(after_duration)) =
                (before.duration_seconds, after.duration_seconds)
            else {
                panic!("both files should report a duration");
            };
            assert!((before_duration - after_duration).abs() < 0.1);
            assert_eq!(before.audio_streams, after.audio_streams);
        }

        let leftovers = std::fs::read_dir(root.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| is_work_file(&entry.path()))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[cfg(unix)]
    fn stand_in_ffmpeg(directory: &Path, script: &str) -> Tools {
        use std::os::unix::fs::PermissionsExt;
        let source = directory.join("ffmpeg.source");
        let path = directory.join("ffmpeg");
        std::fs::write(&source, script).unwrap();
        let copied = Command::new("cp").arg(&source).arg(&path).status().unwrap();
        assert!(copied.success());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Tools {
            ffmpeg: path,
            ffprobe: None,
        }
    }

    fn work_files_in(directory: &Path) -> usize {
        std::fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| is_work_file(&entry.path()))
            .count()
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_remux_is_stopped_and_leaves_the_book_untouched() {
        let tools_dir = tempfile::tempdir().unwrap();
        let tools = stand_in_ffmpeg(
            tools_dir.path(),
            "#!/bin/sh\nfor last; do :; done\nprintf partial > \"$last\"\nexec sleep 600\n",
        );
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book.m4b");
        std::fs::write(&book, b"pretend audiobook").unwrap();

        let started = Instant::now();
        let error = convert_in_place_within(&tools, &book, 0, |_| Duration::from_millis(25))
            .expect_err("a hung ffmpeg should fail the conversion");
        assert!(
            matches!(&error, ConversionError::Io(error) if error.kind() == io::ErrorKind::TimedOut),
            "unexpected error: {error}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(std::fs::read(&book).unwrap(), b"pretend audiobook");
        assert_eq!(work_files_in(root.path()), 0);
    }

    #[test]
    fn the_remux_deadline_grows_with_the_book() {
        let four_gib = 4 * 1024 * 1024 * 1024;
        assert!(remux_timeout(four_gib) > Duration::from_secs(60 * 60));
        assert!(remux_timeout(0) >= REMUX_BASE_TIMEOUT);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_replaced_during_the_remux_is_not_swapped() {
        let Some(real) = discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book.m4b");
        let created = Command::new(&real.ffmpeg)
            .args(["-nostdin", "-loglevel", "error", "-y", "-f", "lavfi"])
            .args(["-i", "sine=frequency=440:duration=3", "-c:a", "aac"])
            .arg(&book)
            .status()
            .unwrap();
        assert!(created.success());

        let tools_dir = tempfile::tempdir().unwrap();
        let tools = stand_in_ffmpeg(
            tools_dir.path(),
            &format!(
                "#!/bin/sh\nprev=\nfor arg; do [ \"$prev\" = -i ] && input=$arg; prev=$arg; done\n\
                 mv \"$input\" \"$input.elsewhere\" && ln -s \"$input.elsewhere\" \"$input\"\n\
                 exec '{}' \"$@\"\n",
                real.ffmpeg.display()
            ),
        );
        let elsewhere = root.path().join("book.m4b.elsewhere");

        let error = convert_in_place(&tools, &book, 0).expect_err("the swap should be refused");
        assert!(
            matches!(error, ConversionError::Verification { .. }),
            "unexpected error: {error}"
        );
        assert!(std::fs::symlink_metadata(&book).unwrap().is_symlink());
        assert_eq!(inspect(&elsewhere).unwrap(), Layout::Trailing);
        assert_eq!(work_files_in(root.path()), 0);
    }

    #[test]
    fn a_full_volume_is_refused_before_anything_is_written() {
        let tools = Tools {
            ffmpeg: PathBuf::from("nonexistent-ffmpeg-must-not-be-spawned"),
            ffprobe: None,
        };
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book.m4b");
        std::fs::write(&book, b"pretend audiobook").unwrap();

        let error = convert_in_place(&tools, &book, u64::MAX / 2).expect_err("should refuse");
        assert!(matches!(error, ConversionError::NotEnoughSpace { .. }));
        assert_eq!(std::fs::read(&book).unwrap(), b"pretend audiobook");
    }
}
