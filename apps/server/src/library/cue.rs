use super::*;
use anyhow::{Context, ensure};

pub(crate) const MAX_CUE_BYTES: u64 = 1024 * 1024;
pub(super) const CHAPTER_SOURCE: &str = "cue-sheet";

pub(crate) fn is_cue_sheet(path: &FsPath) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cue"))
}

fn timestamp(value: &str) -> Option<f64> {
    let (minutes, rest) = value.split_once(':')?;
    let (seconds, frames) = rest.split_once(':')?;
    let minutes: u32 = minutes.parse().ok()?;
    let seconds: u32 = seconds.parse().ok()?;
    let frames: u32 = frames.parse().ok()?;
    (seconds < 60 && frames < 75)
        .then(|| f64::from(minutes) * 60.0 + f64::from(seconds) + f64::from(frames) / 75.0)
}

fn unquote(value: &str) -> Option<&str> {
    if let Some(quoted) = value.strip_prefix('"') {
        quoted.strip_suffix('"')
    } else {
        Some(value)
    }
}

fn directive(line: &str) -> (&str, &str) {
    let line = line.trim_start_matches('\u{feff}').trim();
    let (key, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (key, value.trim())
}

fn file_operand(value: &str) -> anyhow::Result<&str> {
    let (name, _) = value
        .rsplit_once(char::is_whitespace)
        .context("FILE needs a filename and type")?;
    let name = unquote(name.trim_end()).context("Unclosed FILE name")?;
    ensure!(
        !name.contains(['/', '\\']),
        "FILE must name an audio file in the same folder"
    );
    Ok(name)
}

fn parse_sheet(text: &str) -> anyhow::Result<HashMap<String, Vec<ParsedChapter>>> {
    let mut files = HashMap::<String, Vec<ParsedChapter>>::new();
    let mut file_chapters = None;
    let mut lines = text.lines().map(directive).peekable();
    while let Some((key, value)) = lines.next() {
        if key.eq_ignore_ascii_case("FILE") {
            let name = file_operand(value)?;
            ensure!(
                FsPath::new(name).file_name().and_then(|v| v.to_str()) == Some(name),
                "FILE must name an audio file in the same folder"
            );
            file_chapters = Some(files.entry(name.to_owned()).or_default());
            continue;
        }
        if !key.eq_ignore_ascii_case("TRACK") {
            continue;
        }
        let (number, mode) = value
            .split_once(char::is_whitespace)
            .context("TRACK needs a number and type")?;
        if !mode.trim().eq_ignore_ascii_case("AUDIO") {
            continue;
        }
        let number: u32 = number.parse().context("Invalid TRACK number")?;
        ensure!(number > 0, "TRACK numbers start at 1");
        let mut title = String::new();
        let mut start = None;
        while let Some((key, value)) = lines.next_if(|(key, _)| {
            !key.eq_ignore_ascii_case("FILE") && !key.eq_ignore_ascii_case("TRACK")
        }) {
            if key.eq_ignore_ascii_case("TITLE") {
                title = clean_tag_text(unquote(value).context("Unclosed TRACK title")?);
            } else if key.eq_ignore_ascii_case("INDEX")
                && let Some((index, time)) = value.split_once(char::is_whitespace)
                && index == "01"
            {
                ensure!(start.is_none(), "TRACK {number} repeats INDEX 01");
                start = Some(timestamp(time.trim()).context("Invalid INDEX 01 time")?);
            }
        }
        let start_seconds = start.with_context(|| format!("TRACK {number} has no INDEX 01"))?;
        let chapters = file_chapters
            .as_deref_mut()
            .context("TRACK must follow FILE")?;
        ensure!(
            chapters.len() < 10_000,
            "Too many chapters in one audio file"
        );
        if let Some(previous) = chapters.last_mut() {
            ensure!(
                previous.start_seconds < start_seconds,
                "INDEX 01 times must increase within each file"
            );
            previous.end_seconds = Some(start_seconds);
        }
        chapters.push(ParsedChapter {
            title: if title.is_empty() {
                format!("Chapter {number}")
            } else {
                title
            },
            start_seconds,
            end_seconds: None,
            source: CHAPTER_SOURCE.into(),
        });
    }
    files.retain(|_, chapters| !chapters.is_empty());
    ensure!(!files.is_empty(), "The sheet has no AUDIO tracks");
    Ok(files)
}

fn read_cue_text(root: &ScanRoot, path: &FsPath) -> anyhow::Result<(String, std::fs::Permissions)> {
    let (file, stat) = root.open(path)?;
    ensure!(stat.len() <= MAX_CUE_BYTES, "CUE sheet exceeds 1 MiB");
    let mut text = String::new();
    file.take(MAX_CUE_BYTES + 1)
        .read_to_string(&mut text)
        .context("CUE sheets must be readable UTF-8 text")?;
    ensure!(
        text.len() as u64 <= MAX_CUE_BYTES,
        "CUE sheet exceeds 1 MiB"
    );
    Ok((text, stat.permissions()))
}

fn set_end(chapters: &mut [ParsedChapter], duration: Option<f64>) -> anyhow::Result<()> {
    if let (Some(last), Some(duration)) = (chapters.last_mut(), duration) {
        ensure!(
            last.start_seconds < duration,
            "Chapter starts must be before the end of the audio"
        );
        last.end_seconds = Some(duration);
    }
    Ok(())
}

/// Edit only the filename in FILE directives. Titles, comments, the BOM and line
/// endings belong to the supplied sheet and should survive the upload.
fn remap_uploaded_files(text: &str, renamed: &HashMap<&str, &str>) -> anyhow::Result<String> {
    let mut output = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (key, value) = directive(line);
        if key.eq_ignore_ascii_case("FILE") {
            let name = file_operand(value)?;
            if let Some(saved) = renamed.get(name) {
                output.push_str(&line.replacen(name, saved, 1));
                continue;
            }
        }
        output.push_str(line);
    }
    Ok(output)
}

pub(crate) fn prepare_uploaded_cues(
    staging: &FsPath,
    sheets: &[String],
    audio_names: &HashMap<String, String>,
) -> Result<(), ApiError> {
    let root = ScanRoot::new(staging)?;
    let saved_names: HashSet<_> = audio_names.values().map(String::as_str).collect();
    let renamed: HashMap<_, _> = audio_names
        .iter()
        .filter(|(original, saved)| original != saved)
        .map(|(original, saved)| (original.as_str(), saved.as_str()))
        .collect();
    let mut durations = HashMap::new();
    for sheet in sheets {
        let invalid = |error| ApiError::bad_request(format!("Could not use '{sheet}': {error}."));
        let path = staging.join(sheet);
        let (text, permissions) = read_cue_text(&root, &path).map_err(invalid)?;
        let remapped = if renamed.is_empty() {
            None
        } else {
            let updated = remap_uploaded_files(&text, &renamed).map_err(invalid)?;
            (updated != text).then_some(updated)
        };
        let files = parse_sheet(remapped.as_deref().unwrap_or(&text)).map_err(invalid)?;
        for (name, mut chapters) in files {
            if !saved_names.contains(name.as_str()) {
                return Err(ApiError::bad_request(format!(
                    "'{sheet}' names '{name}'. Choose the matching audio file or correct the FILE line."
                )));
            }
            let duration = match durations.entry(name) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let duration = read_track_duration_in(&root, &staging.join(entry.key()))?;
                    *entry.insert(duration)
                }
            };
            set_end(&mut chapters, duration).map_err(invalid)?;
        }
        if let Some(remapped) = remapped {
            let mut replacement = tempfile::Builder::new()
                .permissions(permissions)
                .tempfile_in(staging)?;
            replacement.write_all(remapped.as_bytes())?;
            replacement.persist(&path).map_err(|error| error.error)?;
        }
    }
    Ok(())
}

pub(super) fn apply_cue_sheets(
    root: &ScanRoot,
    sheets: &[PathBuf],
    metadata: &mut HashMap<PathBuf, TrackMetadata>,
    budget: &mut MetadataCounter,
) -> anyhow::Result<()> {
    for path in sheets {
        let Some(parent) = path.parent() else {
            continue;
        };
        let files = match read_cue_text(root, path).and_then(|(text, _)| parse_sheet(&text)) {
            Ok(files) => files,
            Err(error) => {
                tracing::warn!(path = %path.display(), "Skipping CUE sheet: {error}");
                continue;
            }
        };
        for (name, mut chapters) in files {
            // Resolve FILE against the audio tracks already scanned in this directory.
            let Some(track) = metadata.get_mut(&parent.join(&name)) else {
                tracing::warn!(path = %path.display(), file = %name,
                    "CUE sheet names a missing audio file. Check the FILE line against the filename in this folder.");
                continue;
            };
            if !track.chapters.is_empty() {
                continue;
            }
            if let Err(error) = set_end(&mut chapters, track.duration_seconds) {
                tracing::warn!(path = %path.display(), "Skipping CUE times for {name}: {error}");
                continue;
            }
            serde_json::to_writer(&mut *budget, &chapters)?;
            track.chapters = chapters;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uploaded_cues_allow_unknown_durations_but_require_the_audio_to_open() {
        let staging = tempfile::tempdir().unwrap();
        let sheets = ["Disc.cue".to_string()];
        let names = HashMap::from([("Disc.wav".to_string(), "Disc.wav".to_string())]);
        std::fs::write(
            staging.path().join("Disc.cue"),
            "FILE Disc.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:10:00",
        )
        .unwrap();
        let prepare = || prepare_uploaded_cues(staging.path(), &sheets, &names);
        assert_eq!(
            prepare().unwrap_err().status,
            StatusCode::INTERNAL_SERVER_ERROR
        );

        // The file now opens, but either the preflight or the tag reader can fail.
        for header in [b"ID3".as_slice(), b"RIFF"] {
            std::fs::write(staging.path().join("Disc.wav"), header).unwrap();
            prepare().unwrap();
        }
    }

    #[test]
    fn cue_tracks_use_program_starts_and_reset_the_clock_for_each_file() {
        let sheet = "\u{feff}TITLE \"Disc title\"\r\n\
            FILE \"One & Two.wav\" WAVE\r\n\
            TRACK 01 AUDIO\r\n TITLE \"L’arrivée\"\r\n INDEX 00 00:00:00\r\n INDEX 01 00:00:15\r\n\
            TRACK 02 AUDIO\r\n INDEX 01 71:59:74\r\n INDEX 02 72:00:00\r\n\
            file three.mp3 MP3\r\n track 03 audio\r\n index 01 00:00:00\r\n\
            FILE data.bin BINARY\r\n TRACK 04 MODE1/2352\r\n INDEX 01 00:00:00";
        let files = parse_sheet(sheet).unwrap();
        let first = &files["One & Two.wav"];
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].title, "L’arrivée");
        assert_eq!(first[0].start_seconds, 0.2);
        assert_eq!(first[0].end_seconds, Some(first[1].start_seconds));
        assert_eq!(first[1].title, "Chapter 2");
        assert_eq!(first[1].start_seconds, 4319.0 + 74.0 / 75.0);
        assert_eq!(files["three.mp3"][0].start_seconds, 0.0);
        assert!(!files.contains_key("data.bin"));
    }

    #[test]
    fn cue_tracks_require_ordered_program_times_and_sibling_files() {
        for indices in [
            "INDEX 00 00:00:00",
            "INDEX 01 00:60:00",
            "INDEX 01 00:01:75",
            "INDEX 01 -1:00:00",
            "INDEX 01 00:01",
            "INDEX 01 00:00:00\nINDEX 01 00:01:00",
            "INDEX 01 00:02:00\nTRACK 02 AUDIO\nINDEX 01 00:01:00",
        ] {
            assert!(
                parse_sheet(&format!("FILE disc.wav WAVE\nTRACK 01 AUDIO\n{indices}")).is_err()
            );
        }
        for name in ["../other.wav", "/other.wav", "sub\\other.wav"] {
            assert!(
                parse_sheet(&format!(
                    "FILE {name} WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn cue_sheets_respect_existing_chapters_and_the_audio_duration() {
        let dir = tempfile::tempdir().unwrap();
        let root = ScanRoot::new(dir.path()).unwrap();
        let path = dir.path().join("disc.cue");
        std::fs::write(
            &path,
            "FILE a.mp3 MP3\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n\
            FILE b.wav WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\nTRACK 03 AUDIO\nINDEX 01 00:05:00",
        )
        .unwrap();
        let a = dir.path().join("a.mp3");
        let b = dir.path().join("b.wav");
        let mut metadata = HashMap::from([
            (
                a.clone(),
                TrackMetadata {
                    chapters: vec![ParsedChapter {
                        title: "Embedded".into(),
                        source: "id3-chap".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ),
            (
                b.clone(),
                TrackMetadata {
                    duration_seconds: Some(5.0),
                    ..Default::default()
                },
            ),
        ]);
        apply_cue_sheets(
            &root,
            &[path],
            &mut metadata,
            &mut MetadataCounter { remaining: 0 },
        )
        .unwrap();
        assert_eq!(metadata[&a].chapters[0].title, "Embedded");
        assert!(metadata[&b].chapters.is_empty());

        let track_metadata = [metadata.remove(&a).unwrap(), metadata.remove(&b).unwrap()];
        let tracks = build_tracks("book", &[a, b], &["a".into(), "b".into()], &track_metadata);
        let chapters = build_book_chapters(&tracks);
        assert_eq!(
            chapters.len(),
            1,
            "The second file continues the embedded chapter"
        );
        assert_eq!(chapters[0].title, "Embedded");
    }
}
