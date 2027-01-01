//! Build a self-contained EPUB Media Overlay download for KOReader.
use crate::*;
use anyhow::{Context, ensure};
use std::fs::File;
use std::io::BufReader;
use zip::write::SimpleFileOptions;

mod anchors;
mod legacy;
mod package;

struct AudioTrack {
    path: PathBuf,
    start_ms: u64,
    end_ms: u64,
    format: AudioFormat,
}

enum AudioFormat {
    Mp3,
    Mp4,
    EncodeMp3,
}

impl AudioTrack {
    fn href(&self, index: usize) -> String {
        let ext = if matches!(self.format, AudioFormat::Mp4) {
            "m4a"
        } else {
            "mp3"
        };
        format!("audio-{index}.{ext}")
    }

    fn media_type(&self) -> &'static str {
        if matches!(self.format, AudioFormat::Mp4) {
            "audio/mp4"
        } else {
            "audio/mpeg"
        }
    }

    fn size_bound(&self, len: u64) -> u64 {
        if matches!(self.format, AudioFormat::EncodeMp3) {
            // Fixed 128 kb/s MP3, including encoder delay and ID3 headers.
            (self.end_ms - self.start_ms)
                .saturating_mul(16)
                .saturating_add(64 * 1024)
        } else {
            len
        }
    }

    fn write(
        &self,
        file: File,
        ffmpeg: Option<&FsPath>,
        limit: u64,
        out: &mut impl Write,
    ) -> anyhow::Result<()> {
        if !matches!(self.format, AudioFormat::EncodeMp3) {
            ensure!(
                io::copy(&mut file.take(limit.saturating_add(1)), out)? == limit,
                "Audio changed during export."
            );
            return Ok(());
        }
        let mut child = std::process::Command::new(
            ffmpeg.context("Install ffmpeg to export this audio format.")?,
        )
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "pipe",
            "-format_whitelist",
            FFMPEG_TRACK_INPUT_OPTIONS[3],
            "-i",
            "pipe:0",
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
            "-f",
            "mp3",
            "pipe:1",
        ])
        .stdin(file)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()?;
        let pipe = child
            .stdout
            .take()
            .context("Missing audio encoder output.")?;
        let copied = io::copy(&mut pipe.take(limit.saturating_add(1)), out);
        if !matches!(copied, Ok(n) if n <= limit) {
            let _ = child.kill();
        }
        let status = child.wait()?;
        ensure!(
            copied? <= limit && status.success(),
            "Could not convert this audiobook track to MP3."
        );
        Ok(())
    }
}

pub(crate) async fn download(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &id)?;
    let permit = download_slot(&state, &auth.id).await?;
    let (title, ebook, map, tracks) = {
        let library = state.library.read().await;
        let book = library.book(&id)?;
        let ebook = book
            .reading_file
            .as_ref()
            .filter(|f| f.extension.eq_ignore_ascii_case("epub"))
            .and_then(|f| library.reading_paths.get(&f.id))
            .cloned()
            .ok_or_else(|| ApiError::not_found("This book needs a paired EPUB."))?;
        let map = library
            .sync_paths
            .get(&id)
            .cloned()
            .filter(|_| book.sync_file.is_some())
            .ok_or_else(|| ApiError::not_found("This book needs a sync map."))?;
        let mut elapsed = 0.0;
        let mut tracks = Vec::new();
        for track in &book.tracks {
            let path = library
                .track_paths
                .get(&track.id)
                .cloned()
                .ok_or_else(|| ApiError::not_found("An audio track is missing."))?;
            let duration = track
                .duration_seconds
                .filter(|d| d.is_finite() && *d > 0.0)
                .ok_or_else(|| {
                    ApiError::bad_request(
                        "Every track needs a known duration to export its timing.",
                    )
                })?;
            let format = match path
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "mp3" => AudioFormat::Mp3,
                "m4a" | "m4b" | "mp4" => AudioFormat::Mp4,
                _ if state.faststart_tools.is_some() => AudioFormat::EncodeMp3,
                _ => {
                    return Err(ApiError::bad_request(
                        "Install ffmpeg on the server to export this audio format.",
                    ));
                }
            };
            let start_ms = (elapsed * 1000.0_f64).round() as u64;
            elapsed += duration;
            tracks.push(AudioTrack {
                path,
                start_ms,
                end_ms: (elapsed * 1000.0).round() as u64,
                format,
            });
        }
        (book.title.clone(), ebook, map, tracks)
    };
    let (path, permit) = tokio::task::spawn_blocking(move || -> Result<_, ApiError> {
        let roots = std::slice::from_ref(&state.library_root);
        let (ebook, ebook_stat) = open_contained_file(&ebook, roots)?;
        let (map, map_stat) =
            open_contained_file(&map, &[state.library_root.clone(), state.sync_dir.clone()])?;
        let mut bytes = ebook_stat.len().saturating_add(map_stat.len());
        let mut limits = Vec::new();
        for track in &tracks {
            let (_, stat) = open_contained_file(&track.path, roots)?;
            let limit = track.size_bound(stat.len());
            bytes = bytes.saturating_add(limit.max(stat.len()));
            limits.push(limit);
        }
        check_download_capacity(&state, bytes)?;
        let map_limit = crate::sync_report::MAX_SYNC_MAP_BYTES;
        if map_stat.len() > map_limit {
            return Err(ApiError::payload_too_large(
                "The sync map exceeds the 64 MiB export limit.",
            ));
        }
        let map = serde_json::from_reader(BufReader::new(map.take(map_limit + 1)))
            .map_err(|_| ApiError::bad_request("Could not read the sentence sync map."))?;
        let (file, path) = tempfile::Builder::new()
            .prefix(DOWNLOAD_TEMP_PREFIX)
            .suffix(DOWNLOAD_TEMP_SUFFIX)
            .tempfile_in(&state.download_temp_dir)?
            .into_parts();
        let mut writer = zip::ZipWriter::new(file);
        let folder = package::write(ebook, &map, &tracks, &mut writer)
            .map_err(|e| ApiError::bad_request(format!("Could not export read-along EPUB: {e}")))?;
        for (index, (track, limit)) in tracks.iter().zip(limits).enumerate() {
            let (source, _) = open_contained_file(&track.path, roots)?;
            writer
                .start_file(
                    format!("{folder}{}", track.href(index)),
                    SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored)
                        .large_file(limit >= u64::from(u32::MAX)),
                )
                .map_err(anyhow::Error::from)?;
            track.write(
                source,
                state.faststart_tools.as_ref().map(|t| t.ffmpeg.as_path()),
                limit,
                &mut writer,
            )?;
        }
        writer.finish().map_err(anyhow::Error::from)?;
        Ok((path, permit))
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))??;
    archive_response(path, permit, &title, "epub", "application/epub+zip").await
}
