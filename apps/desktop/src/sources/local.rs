use crate::{
    api,
    models::{Book, BookProgress, Chapter, ReadingFile, Track},
    offline::{self, OfflineManifest},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn probe(path: &Path) -> Result<Value, String> {
    for tool in ["/opt/homebrew/bin/ffprobe", "/usr/local/bin/ffprobe"] {
        if let Ok(output) = Command::new(tool)
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "mov,mp3,flac,ogg,wav,aac,aiff",
                "-show_chapters",
                "-show_format",
                "-of",
                "json",
            ])
            .arg(path)
            .output()
            && output.status.success()
            && let Ok(v) = serde_json::from_slice::<Value>(&output.stdout)
            && v["format"]["duration"].as_str().is_some()
        {
            return Ok(v);
        }
    }
    if let Ok(output) = Command::new("/usr/bin/afinfo").arg(path).output()
        && let Some(duration) = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("estimated duration:")?
                    .split_whitespace()
                    .next()
                    .map(String::from)
            })
    {
        return Ok(json!({"format":{"duration":duration}}));
    }
    Err("Could not read this audio file. Choose playable audio or install ffprobe for additional formats.".into())
}

fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn title(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn file_error(err: std::io::Error) -> String {
    format!("Could not import file. {err}")
}
fn stage(paths: &[PathBuf], dir: &Path, id: &str) -> Result<Book, String> {
    let mut audio = vec![];
    let mut reading = None;
    for path in paths {
        if !path.symlink_metadata().map_err(file_error)?.is_file() {
            return Err("Choose regular files only".into());
        }
        match ext(path).as_str() {
            "epub" | "pdf" | "html" | "htm" | "txt" => {
                if reading.replace(path).is_some() {
                    return Err("Choose one reading file per import".into());
                }
            }
            "mp3" | "m4a" | "m4b" | "aac" | "flac" | "ogg" | "opus" | "wav" | "aif" | "aiff" => {
                audio.push(path)
            }
            _ => return Err("Unsupported file type".into()),
        }
    }
    if audio.is_empty() && reading.is_none() {
        return Err("Select an audiobook or reading file".into());
    }
    audio.sort_by_cached_key(|p| name(p).to_lowercase());
    let mut manifest = OfflineManifest {
        book_id: id.into(),
        track_files: vec![],
        has_reading_file: reading.is_some(),
        has_sync_file: false,
        total_bytes: 0,
    };
    let mut book:Book=serde_json::from_value(json!({"id":id,"title":title(reading.unwrap_or(&paths[0])),"addedAt":api::now_unix_ms().to_string()})).map_err(|e|e.to_string())?;
    let mut offset = 0.;
    for (index, path) in audio.iter().enumerate() {
        let file = format!("track-{index}.{}", ext(path));
        let dest = dir.join(&file);
        manifest.total_bytes += fs::copy(path, &dest).map_err(file_error)?;
        manifest.track_files.push(file);
        let info = probe(&dest)?;
        let tags = &info["format"]["tags"];
        let duration = info["format"]["duration"]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d > 0.)
            .ok_or("Audio duration unavailable")?;
        if index == 0 {
            let tag = |k: &str| tags[k].as_str().filter(|s| !s.is_empty()).map(String::from);
            book.title = tag("album")
                .or_else(|| (audio.len() > 1).then(|| path.parent().map(name)).flatten())
                .or_else(|| tag("title"))
                .unwrap_or(book.title);
            book.author = tag("album_artist").or_else(|| tag("artist"));
            book.narrator = tag("composer");
            book.description = tag("description");
            book.asin = tag("asin").or_else(|| tag("ASIN"));
            book.genres = tag("genre").into_iter().collect();
        }
        let tid = format!("{id}-{index}");
        let track_title = tags["title"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| title(path));
        let mut chapters = vec![];
        let stamp = |v: &Value| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.)
        };
        for c in info["chapters"].as_array().into_iter().flatten() {
            let Some(start) = stamp(&c["start_time"]).filter(|v| *v < duration) else {
                continue;
            };
            let end = stamp(&c["end_time"]).unwrap_or(duration).min(duration);
            if end <= start {
                continue;
            }
            chapters.push(Chapter {
                id: format!("{tid}-{}", chapters.len()),
                title: c["tags"]["title"].as_str().unwrap_or(&track_title).into(),
                track_id: tid.clone(),
                track_index: index,
                start_seconds: offset + start,
                end_seconds: Some(offset + end),
                source: "embedded".into(),
            });
        }
        if chapters.is_empty() {
            chapters.push(Chapter {
                id: tid.clone(),
                title: track_title.clone(),
                track_id: tid.clone(),
                track_index: index,
                start_seconds: offset,
                end_seconds: Some(offset + duration),
                source: "track".into(),
            });
        }
        book.chapters.extend(chapters.iter().cloned());
        book.tracks.push(Track {
            id: tid,
            title: track_title,
            file_name: name(path),
            index,
            duration_seconds: Some(duration),
            stream_url: String::new(),
            download_url: None,
            chapters,
            metadata: Default::default(),
        });
        offset += duration;
    }
    book.duration_seconds = (offset > 0.).then_some(offset);
    book.track_count = book.tracks.len();
    if let Some(path) = reading {
        manifest.total_bytes += fs::copy(path, dir.join("reading.bin")).map_err(file_error)?;
        let extension = ext(path);
        let mime = match extension.as_str() {
            "epub" => "application/epub+zip",
            "pdf" => "application/pdf",
            "txt" => "text/plain",
            _ => "text/html",
        };
        book.reading_file = Some(ReadingFile {
            id: format!("{id}-reading"),
            file_name: name(path),
            extension,
            content_type: mime.into(),
            url: String::new(),
        });
    }
    fs::write(
        dir.join("book.json"),
        serde_json::to_vec(&book).map_err(|e| e.to_string())?,
    )
    .map_err(file_error)?;
    offline::write_manifest(dir, &manifest)?;
    Ok(book)
}

pub fn import(paths: &[PathBuf]) -> Result<Book, String> {
    let id = format!("local-{}-{}", std::process::id(), api::next_write_ms());
    let dir = offline::book_dir(&id).ok_or("Local storage unavailable")?;
    let staging = dir.with_extension("import");
    fs::create_dir_all(dir.parent().ok_or("Missing library directory")?).map_err(file_error)?;
    fs::create_dir(&staging).map_err(file_error)?;
    let result = stage(paths, &staging, &id).and_then(|book| {
        if dir.exists() {
            return Err("Another import already saved this book".into());
        }
        fs::rename(&staging, &dir).map_err(file_error)?;
        Ok(book)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

pub fn books() -> Vec<Book> {
    let mut books = vec![];
    for id in offline::OfflineStore::scan_disk().downloaded_ids {
        if id.starts_with("local-")
            && let Some(dir) = offline::book_dir(&id)
            && let Ok(bytes) = fs::read(dir.join("book.json"))
            && let Ok(mut book) = serde_json::from_slice::<Book>(&bytes)
            && book.id == id
        {
            book.progress = fs::read(dir.join("progress.json"))
                .ok()
                .and_then(|raw| serde_json::from_slice(&raw).ok());
            books.push(book);
        }
    }
    books.sort_by_key(|b| std::cmp::Reverse(b.added_at.clone()));
    books
}
pub fn save_progress(id: &str, progress: &BookProgress) -> Result<(), String> {
    let dir = offline::book_dir(id).ok_or("Local storage unavailable")?;
    let dest = dir.join("progress.json");
    let temp = dir.join("progress.tmp");
    let bytes = serde_json::to_vec(progress).map_err(|e| e.to_string())?;
    fs::write(&temp, bytes)
        .and_then(|_| fs::rename(temp, dest))
        .map_err(|e| format!("Could not save progress. {e}"))
}

fn normal(value: &str) -> String {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn duration_match(a: Option<f64>, b: Option<f64>) -> bool {
    a.zip(b)
        .is_some_and(|(a, b)| (a - b).abs() <= 2f64.max(0.005 * a.max(b)))
}
fn edition(a: &Book, b: &Book) -> bool {
    if a.tracks.len() != b.tracks.len() || a.tracks.is_empty() {
        return false;
    }
    if let Some((x, y)) = a
        .asin
        .as_deref()
        .zip(b.asin.as_deref())
        .filter(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty())
    {
        return x.trim().eq_ignore_ascii_case(y.trim());
    }
    normal(&a.title) == normal(&b.title)
        && duration_match(a.duration_seconds, b.duration_seconds)
        && a.tracks.iter().zip(&b.tracks).all(|(x, y)| {
            normal(&title(Path::new(&x.file_name))) == normal(&title(Path::new(&y.file_name)))
                && duration_match(x.duration_seconds, y.duration_seconds)
        })
}
pub fn editions(remote: &mut [Book], local: &[Book]) -> HashMap<String, String> {
    let mut matches = HashMap::new();
    for i in 0..remote.len() {
        let mut candidates = local.iter().filter(|copy| edition(copy, &remote[i]));
        let Some(copy) = candidates.next() else {
            continue;
        };
        if candidates.next().is_some() || remote.iter().filter(|b| edition(copy, b)).count() != 1 {
            continue;
        }
        let server = &mut remote[i];
        if let Some(file) = &copy.reading_file
            && !server.companions.iter().any(|f| f.id == file.id)
        {
            server.companions.push(crate::models::CompanionFile {
                id: file.id.clone(),
                file_name: file.file_name.clone(),
                extension: file.extension.clone(),
                content_type: file.content_type.clone(),
                url: String::new(),
                kind: "ebook".into(),
                size_bytes: 0,
                page_count: None,
            });
        }
        if copy.progress_updated_ms() > server.progress_updated_ms() {
            server.progress = copy.progress.clone();
        }
        matches.insert(server.id.clone(), copy.id.clone());
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_reading_copy_survives_reload_and_failed_import() {
        let root = std::env::temp_dir().join(format!(
            "local-library-{}-{}",
            std::process::id(),
            api::next_write_ms()
        ));
        fs::create_dir_all(&root).unwrap();
        offline::TEST_ROOT.with(|r| r.replace(Some(root.clone())));
        let path = root.join("Book.txt");
        fs::write(&path, b"First page").unwrap();
        let book = import(std::slice::from_ref(&path)).unwrap();
        assert!(import(&[path.clone(), path.clone()]).is_err());
        fs::remove_file(path).unwrap();
        assert_eq!(books().len(), 1);
        assert_eq!(
            offline::local_reading_bytes(&book.id, false).unwrap(),
            b"First page"
        );
        offline::TEST_ROOT.with(|r| r.replace(None));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn edition_pairing_requires_unique_tracks_and_preserves_newer_position() {
        let mut b = crate::demo::demo_books().remove(0);
        b.asin = None;
        b.duration_seconds = Some(360.);
        b.tracks.truncate(1);
        b.tracks[0].duration_seconds = Some(360.);
        b.progress = None;
        let mut copy = b.clone();
        copy.id = "local-id".into();
        copy.reading_file = Some(ReadingFile {
            id: "local-id-reading".into(),
            file_name: "Book.txt".into(),
            extension: "txt".into(),
            content_type: "text/plain".into(),
            url: String::new(),
        });
        copy.progress = Some(copy.local_progress(100., None, 1000));
        assert!(editions(&mut [b.clone(), b.clone()], std::slice::from_ref(&copy)).is_empty());
        let mut remote = [b.clone()];
        assert_eq!(
            editions(&mut remote, std::slice::from_ref(&copy))[&b.id],
            copy.id
        );
        assert_eq!(remote[0].position_seconds(), 100.);
        editions(&mut remote, std::slice::from_ref(&copy));
        assert_eq!(
            remote[0]
                .companions
                .iter()
                .filter(|f| f.id == "local-id-reading" && f.url.is_empty())
                .count(),
            1
        );
        copy.tracks[0].duration_seconds = Some(120.);
        assert!(editions(&mut remote, &[copy]).is_empty());
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn local_wav_and_text_import_preserves_files_and_position() {
    let root = std::env::temp_dir().join(format!(
        "native-audio-{}-{}",
        std::process::id(),
        api::next_write_ms()
    ));
    fs::create_dir(&root).unwrap();
    offline::TEST_ROOT.with(|r| r.replace(Some(root.clone())));
    let wav = root.join("Audio.wav");
    let reading = root.join("Reading.txt");
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(16036u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(16000u32.to_le_bytes());
    bytes.resize(16044, 0);
    fs::write(&wav, &bytes).unwrap();
    fs::write(&reading, "One line").unwrap();
    let book = import(&[wav.clone(), reading.clone()]).unwrap();
    assert_eq!(book.duration_seconds, Some(1.0));
    assert_eq!(book.tracks.len(), 1);
    assert!(
        offline::local_track_file_url(&book.id, 0)
            .unwrap()
            .ends_with(".wav")
    );
    assert_eq!(
        offline::local_reading_bytes(&book.id, false).unwrap(),
        b"One line"
    );
    save_progress(
        &book.id,
        &book.local_progress(0.5, Some(false), api::next_write_ms()),
    )
    .unwrap();
    assert_eq!(books()[0].position_seconds(), 0.5);
    offline::remove_offline_book(&book.id).unwrap();
    assert_eq!(fs::read(wav).unwrap(), bytes);
    assert!(reading.is_file());
    offline::TEST_ROOT.with(|r| r.replace(None));
    fs::remove_dir_all(root).unwrap();
}
