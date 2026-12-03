use super::*;

#[cfg(test)]
pub(crate) fn read_track_metadata(file_path: &FsPath) -> TrackMetadata {
    let Some(root) = file_path.parent().and_then(|path| ScanRoot::new(path).ok()) else {
        return TrackMetadata::default();
    };
    read_track_metadata_in(&root, file_path).unwrap_or_default()
}
pub(super) fn read_track_metadata_in(
    root: &ScanRoot,
    file_path: &FsPath,
) -> anyhow::Result<TrackMetadata> {
    let (file, _) = root.open(file_path)?;
    Ok(read_track_metadata_file(file, file_path))
}
pub(super) fn read_track_metadata_file(file: std::fs::File, file_path: &FsPath) -> TrackMetadata {
    let _parse_guard = METADATA_PARSE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let Ok(mut input) = MetadataInput::new(file) else {
        tracing::warn!(path = %file_path.display(), "Skipping malformed or oversized embedded metadata");
        return TrackMetadata::default();
    };
    let Ok(tagged_file) = read_bounded_tags(&input, file_path) else {
        return TrackMetadata::default();
    };

    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag());
    let mut summary = tag.map(extract_metadata_summary).unwrap_or_default();
    if let Some(vendor_summary) = tag.and_then(extract_vendor_json_summary) {
        summary = merge_two_summaries(summary, vendor_summary);
    }
    let chapters = read_embedded_chapters_from(file_path, &mut input);

    let author = tag
        .and_then(|tag| {
            first_tag_text(
                tag,
                &[
                    ItemKey::TrackArtist,
                    ItemKey::AlbumArtist,
                    ItemKey::Writer,
                    ItemKey::Composer,
                ],
            )
        })
        .or_else(|| tag.and_then(|tag| tag.artist().map(clean_tag_text)));

    TrackMetadata {
        title: tag
            .and_then(|tag| tag.title().map(clean_tag_text))
            .or_else(|| summary.album.clone()),
        narrator: tag
            .and_then(extract_narrator)
            .or_else(|| tag.and_then(extract_vendor_narrator))
            .or_else(|| tag.and_then(|tag| composer_narrator(tag, author.as_deref()))),
        author,
        duration_seconds: Some(tagged_file.properties().duration().as_secs_f64())
            .filter(|duration| *duration > 0.0),
        asin: tag
            .and_then(extract_asin)
            .or_else(|| extract_asin_from_path(file_path)),
        chapters,
        cover_art: tag.and_then(extract_cover_art),
        summary,
    }
}

pub(crate) fn extract_asin(tag: &Tag) -> Option<String> {
    if let Some(value) = extract_vendor_json(tag).and_then(|json| {
        ["asin", "audible_product_id", "product_id"]
            .iter()
            .find_map(|key| {
                json.get(*key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
    }) {
        return normalize_asin(&value);
    }

    tag.items().find_map(|item| {
        let key = item_key_label(item.key()).to_lowercase();
        let description = item.description().to_lowercase();
        if !(key.contains("asin") || description.contains("asin")) {
            return None;
        }
        match item.value() {
            ItemValue::Text(value) | ItemValue::Locator(value) => normalize_asin(value),
            ItemValue::Binary(_) => None,
        }
    })
}

pub(crate) fn extract_asin_from_path(path: &FsPath) -> Option<String> {
    let name = path.file_name().and_then(|name| name.to_str())?;
    name.split(|character: char| !character.is_ascii_alphanumeric())
        .find_map(normalize_guessed_asin)
}

pub(crate) fn normalize_asin(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_matches(char::from(0));
    if trimmed.len() != 10
        || !trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return None;
    }
    let normalized = trimmed.to_ascii_uppercase();
    (normalized.starts_with('B') || is_isbn10(&normalized)).then_some(normalized)
}

pub(crate) fn is_isbn10(value: &str) -> bool {
    if value.len() != 10 {
        return false;
    }
    let mut sum = 0u32;
    for (index, character) in value.char_indices() {
        let digit = match character.to_digit(10) {
            Some(digit) => digit,
            None if character == 'X' && index == 9 => 10,
            None => return false,
        };
        sum += (10 - index as u32) * digit;
    }
    sum.is_multiple_of(11)
}

pub(crate) fn normalize_guessed_asin(value: &str) -> Option<String> {
    normalize_asin(value).filter(|asin| asin.starts_with('B'))
}

pub(crate) fn extract_metadata_summary(tag: &Tag) -> MetadataSummary {
    MetadataSummary {
        album: first_tag_text(tag, &[ItemKey::AlbumTitle]),
        subtitle: first_tag_text(tag, &[ItemKey::SetSubtitle, ItemKey::TrackSubtitle]),
        publisher: first_tag_text(tag, &[ItemKey::Publisher, ItemKey::Label]),
        published_date: first_tag_text(
            tag,
            &[
                ItemKey::ReleaseDate,
                ItemKey::RecordingDate,
                ItemKey::Year,
                ItemKey::OriginalReleaseDate,
            ],
        ),
        description: first_tag_text(
            tag,
            &[
                ItemKey::Description,
                ItemKey::PodcastDescription,
                ItemKey::Comment,
                ItemKey::Lyrics,
            ],
        ),
        language: first_tag_text(tag, &[ItemKey::Language]),
        series: None,
        series_position: None,
        genres: collect_genres(tag),
        raw_fields: collect_raw_fields(tag),
    }
}

pub(crate) fn first_tag_text(tag: &Tag, keys: &[ItemKey]) -> Option<String> {
    keys.iter()
        .find_map(|key| tag.get_string(*key))
        .map(clean_tag_text)
        .filter(|value| !value.is_empty())
}

pub(crate) fn collect_genres(tag: &Tag) -> Vec<String> {
    tag.get_strings(ItemKey::Genre)
        .take(100)
        .flat_map(|value| value.split([';', ',']))
        .take(100)
        .map(clean_tag_text)
        .filter(|value| !value.is_empty())
        .collect()
}

pub(crate) fn collect_raw_fields(tag: &Tag) -> Vec<MetadataField> {
    tag.items()
        .take(100)
        .filter_map(|item| {
            let value = match item.value() {
                ItemValue::Text(value) | ItemValue::Locator(value) => {
                    truncate_metadata_value(&clean_tag_text(value))
                }
                ItemValue::Binary(value) => format!("<{} bytes>", value.len()),
            };

            if value.is_empty() {
                return None;
            }

            Some(MetadataField {
                key: item_key_label(item.key()),
                value,
                description: (!item.description().is_empty())
                    .then(|| clean_tag_text(item.description())),
            })
        })
        .collect()
}

pub(crate) fn item_key_label(key: ItemKey) -> String {
    format!("{key:?}")
}

pub(super) fn clean_tag_text(value: impl AsRef<str>) -> String {
    let text = value.as_ref();
    let mut end = text.len().min(16 * 1024);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    clean_metadata_text(&text[..end])
}

pub(crate) fn clean_metadata_text(value: impl AsRef<str>) -> String {
    let mut output = String::new();
    let mut in_tag = false;
    let normalized = value
        .as_ref()
        .replace("<br />", "\n")
        .replace("<br/>", "\n")
        .replace("<br>", "\n");

    for character in normalized.trim_matches(char::from(0)).chars() {
        match character {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => output.push(character),
            _ => {}
        }
    }

    output
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

pub(crate) fn truncate_metadata_value(value: &str) -> String {
    const MAX_FIELD_LEN: usize = 1600;
    if value.chars().count() <= MAX_FIELD_LEN {
        return value.to_string();
    }

    let preview = value.chars().take(MAX_FIELD_LEN).collect::<String>();
    format!("{preview}… [truncated]")
}

pub(crate) fn extract_narrator(tag: &Tag) -> Option<String> {
    first_tag_text(tag, &[ItemKey::Performer, ItemKey::Conductor])
        .or_else(|| find_raw_text_by_name(tag, &["narrator", "narrated by", "reader", "read by"]))
}

pub(crate) fn composer_narrator(tag: &Tag, author: Option<&str>) -> Option<String> {
    let composer = first_tag_text(tag, &[ItemKey::Composer])?;
    let author = author?;
    (!composer.eq_ignore_ascii_case(author)).then_some(composer)
}

pub(crate) fn extract_vendor_narrator(tag: &Tag) -> Option<String> {
    extract_vendor_json(tag).and_then(|value| {
        value
            .get("narrated_by")
            .or_else(|| value.get("narrator"))
            .and_then(serde_json::Value::as_str)
            .map(clean_tag_text)
    })
}

pub(crate) fn extract_vendor_json_summary(tag: &Tag) -> Option<MetadataSummary> {
    let value = extract_vendor_json(tag)?;
    Some(MetadataSummary {
        album: json_string(&value, &["title", "title_short", "filename"]),
        subtitle: json_string(&value, &["subtitle", "series_name"]),
        publisher: json_string(&value, &["publisher"]),
        published_date: json_string(&value, &["release_date", "purchase_date"]),
        description: json_string(&value, &["summary", "description"]),
        language: json_string(&value, &["language"]),
        series: json_string(&value, &["series", "series_name"]),
        series_position: json_string(&value, &["series_position", "series_sequence"]),
        genres: json_string(&value, &["genre"]).into_iter().collect(),
        raw_fields: Vec::new(),
    })
}

pub(crate) fn extract_vendor_json(tag: &Tag) -> Option<serde_json::Value> {
    tag.items().find_map(|item| {
        let text = match item.value() {
            ItemValue::Text(value) | ItemValue::Locator(value) => {
                value.trim_matches(char::from(0)).trim()
            }
            ItemValue::Binary(_) => return None,
        };

        if !looks_like_base64_json(text) {
            return None;
        }

        let decoded = general_purpose::STANDARD.decode(text).ok()?;
        serde_json::from_slice::<serde_json::Value>(&decoded)
            .ok()
            .filter(|value| value.is_object())
    })
}

pub(crate) fn looks_like_base64_json(value: &str) -> bool {
    value.len() > 128
        && value.len().is_multiple_of(4)
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '=')
        })
}

pub(crate) fn json_string(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(serde_json::Value::as_str)
            .map(clean_tag_text)
            .filter(|value| !value.is_empty())
    })
}

pub(crate) fn find_raw_text_by_name(tag: &Tag, names: &[&str]) -> Option<String> {
    tag.items().find_map(|item| {
        let key = item_key_label(item.key()).to_lowercase();
        let description = item.description().to_lowercase();
        let matches_name = names
            .iter()
            .any(|name| key.contains(name) || description.contains(name));
        if !matches_name {
            return None;
        }

        match item.value() {
            ItemValue::Text(value) | ItemValue::Locator(value) => {
                Some(clean_tag_text(value)).filter(|value| !value.is_empty())
            }
            ItemValue::Binary(_) => None,
        }
    })
}

pub(crate) fn extract_cover_art(tag: &Tag) -> Option<EmbeddedImage> {
    let picture = tag
        .get_picture_type(PictureType::CoverFront)
        .or_else(|| tag.pictures().first())?;
    if picture.data().len() as u64 > TAG_BYTES {
        return None;
    }
    let data = normalize_cover(picture.data()).ok()?;
    Some(EmbeddedImage {
        mime_type: "image/png".into(),
        etag: bytes_etag(&data),
        data,
    })
}

#[cfg(test)]
pub(crate) fn cover_art_content_type(declared: Option<&str>) -> String {
    let declared = declared
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    match declared.as_str() {
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/png" => "image/png",
        "image/gif" => "image/gif",
        "image/webp" => "image/webp",
        "image/bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
    .to_string()
}

pub(super) fn read_track_cover_art_in(
    root: &ScanRoot,
    file_path: &FsPath,
) -> Option<EmbeddedImage> {
    let (file, _) = root.open(file_path).ok()?;
    let _parse_guard = METADATA_PARSE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let input = MetadataInput::new(file).ok()?;
    let tagged_file = read_bounded_tags(&input, file_path).ok()?;
    tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())
        .and_then(extract_cover_art)
}

pub(super) fn read_embedded_chapters_from(
    file_path: &FsPath,
    input: &mut MetadataInput,
) -> Vec<ParsedChapter> {
    let extension = file_path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();

    let mut chapters = match extension.as_str() {
        "m4a" | "m4b" | "mp4" => read_mp4_chapters(input),
        "mp3" => read_id3_chapters(input),
        _ => Vec::new(),
    };

    chapters.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
    chapters.dedup_by(|a, b| {
        (a.start_seconds - b.start_seconds).abs() < 0.001 && a.title.eq_ignore_ascii_case(&b.title)
    });
    chapters
}

pub(super) fn read_mp4_chapters(input: &mut MetadataInput) -> Vec<ParsedChapter> {
    let chapter_track = input.take_chapter_track();
    if !chapter_track.is_empty() {
        return chapter_track;
    }
    let Ok(mut reader) = input.fork(8 * 1024 * 1024) else {
        return Vec::new();
    };
    let config = mp4ameta::ReadConfig {
        read_meta_items: false,
        read_chapter_track: false,
        read_image_data: false,
        read_audio_info: false,
        ..mp4ameta::ReadConfig::DEFAULT
    };
    let Ok(tag) = mp4ameta::Tag::read_with(&mut reader, &config) else {
        return Vec::new();
    };

    let chapter_track = tag.chapter_track();
    let (chapters, source) = if chapter_track.is_empty() {
        (tag.chapter_list(), "mp4-chapter-list")
    } else {
        (chapter_track, "mp4-chapter-track")
    };

    chapters
        .iter()
        .enumerate()
        .map(|(index, chapter)| ParsedChapter {
            title: if chapter.title.trim().is_empty() {
                format!("Chapter {}", index + 1)
            } else {
                clean_tag_text(&chapter.title)
            },
            start_seconds: chapter.start.as_secs_f64(),
            end_seconds: chapters
                .get(index + 1)
                .map(|next_chapter| next_chapter.start.as_secs_f64()),
            source: source.to_string(),
        })
        .collect()
}

pub(super) fn read_id3_chapters(input: &MetadataInput) -> Vec<ParsedChapter> {
    let Ok(reader) = input.fork(TAG_BYTES) else {
        return Vec::new();
    };
    let Ok(tag) = id3::Tag::read_from2(reader) else {
        return Vec::new();
    };

    let mut chapters = tag
        .frames()
        .filter_map(|frame| match frame.content() {
            Id3Content::Chapter(chapter) => {
                let title = chapter
                    .frames
                    .iter()
                    .find_map(|frame| {
                        (frame.id() == "TIT2")
                            .then(|| frame.content().text())
                            .flatten()
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| chapter.element_id.clone());

                Some(ParsedChapter {
                    title,
                    start_seconds: f64::from(chapter.start_time) / 1000.0,
                    end_seconds: (chapter.end_time != 0 && chapter.end_time != u32::MAX)
                        .then(|| f64::from(chapter.end_time) / 1000.0),
                    source: "id3-chap".to_string(),
                })
            }
            _ => None,
        })
        .collect::<Vec<_>>();

    chapters.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
    chapters
}

pub(crate) fn merge_metadata_summary(metadata: &[TrackMetadata]) -> MetadataSummary {
    let mut raw_fields = Vec::new();
    for track in metadata {
        raw_fields.extend(track.summary.raw_fields.clone());
    }

    MetadataSummary {
        album: metadata
            .iter()
            .find_map(|track| track.summary.album.clone())
            .or_else(|| metadata.iter().find_map(|track| track.title.clone())),
        subtitle: metadata
            .iter()
            .find_map(|track| track.summary.subtitle.clone()),
        publisher: metadata
            .iter()
            .find_map(|track| track.summary.publisher.clone()),
        published_date: metadata
            .iter()
            .find_map(|track| track.summary.published_date.clone()),
        description: metadata
            .iter()
            .find_map(|track| track.summary.description.clone()),
        language: metadata
            .iter()
            .find_map(|track| track.summary.language.clone()),
        series: metadata
            .iter()
            .find_map(|track| track.summary.series.clone()),
        series_position: metadata
            .iter()
            .find_map(|track| track.summary.series_position.clone()),
        genres: unique_strings(
            metadata
                .iter()
                .flat_map(|track| track.summary.genres.clone())
                .collect(),
        ),
        raw_fields: unique_metadata_fields(raw_fields),
    }
}

pub(crate) fn merge_two_summaries(
    primary: MetadataSummary,
    fallback: MetadataSummary,
) -> MetadataSummary {
    MetadataSummary {
        album: primary.album.or(fallback.album),
        subtitle: primary.subtitle.or(fallback.subtitle),
        publisher: primary.publisher.or(fallback.publisher),
        published_date: primary.published_date.or(fallback.published_date),
        description: primary.description.or(fallback.description),
        language: primary.language.or(fallback.language),
        series: primary.series.or(fallback.series),
        series_position: primary.series_position.or(fallback.series_position),
        genres: unique_strings([primary.genres, fallback.genres].concat()),
        raw_fields: unique_metadata_fields([primary.raw_fields, fallback.raw_fields].concat()),
    }
}

pub(crate) fn build_book_chapters(tracks: &[Track]) -> Vec<Chapter> {
    let mut offset = 0.0;
    let mut chapters = Vec::new();
    // In books with embedded chapters, an unmarked file can continue the previous chapter.
    let use_track_boundaries = tracks.len() > 1
        && tracks
            .iter()
            .flat_map(|track| &track.chapters)
            .all(|chapter| chapter.source == cue::CHAPTER_SOURCE);

    for track in tracks {
        if use_track_boundaries && track.chapters.is_empty() {
            chapters.push(Chapter {
                id: stable_id(&format!("{}:{offset}", track.id)),
                title: track.title.clone(),
                track_id: track.id.clone(),
                track_index: track.index,
                start_seconds: offset,
                end_seconds: track.duration_seconds.map(|duration| offset + duration),
                source: "track-boundary".to_string(),
            });
        }
        for chapter in &track.chapters {
            let mut book_chapter = chapter.clone();
            book_chapter.start_seconds += offset;
            book_chapter.end_seconds = book_chapter.end_seconds.map(|end| end + offset);
            chapters.push(book_chapter);
        }
        offset += track.duration_seconds.unwrap_or(0.0);
    }

    chapters.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
    chapters
}

pub(crate) fn unique_strings(values: Vec<String>) -> Vec<String> {
    let mut output = Vec::new();
    for value in values {
        if !output
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&value))
        {
            output.push(value);
        }
    }
    output
}

pub(crate) fn unique_metadata_fields(fields: Vec<MetadataField>) -> Vec<MetadataField> {
    let mut output = Vec::new();
    for field in fields {
        let exists = output.iter().any(|existing: &MetadataField| {
            existing.key == field.key
                && existing.value == field.value
                && existing.description == field.description
        });
        if !exists {
            output.push(field);
        }
    }
    output
}

pub(crate) struct ScannedCover {
    pub(crate) mime_type: String,
    pub(crate) etag: String,
    pub(crate) len: u64,
    pub(crate) source: PathBuf,
    pub(crate) root: ScanRoot,
}

impl ScannedCover {
    pub(super) fn from_image_in(root: ScanRoot, source: &FsPath, image: &EmbeddedImage) -> Self {
        Self {
            root,
            mime_type: image.mime_type.clone(),
            etag: image.etag.clone(),
            len: image.data.len() as u64,
            source: source.to_path_buf(),
        }
    }
}

pub(crate) trait CoverSource {
    fn mime_type(&self) -> &str;
    fn etag(&self) -> &str;
    fn len(&self) -> u64;
    fn into_image(self) -> Option<EmbeddedImage>;
}

#[cfg(test)]
impl CoverSource for EmbeddedImage {
    fn mime_type(&self) -> &str {
        &self.mime_type
    }

    fn etag(&self) -> &str {
        &self.etag
    }

    fn len(&self) -> u64 {
        self.data.len() as u64
    }

    fn into_image(self) -> Option<EmbeddedImage> {
        Some(self)
    }
}

impl CoverSource for ScannedCover {
    fn mime_type(&self) -> &str {
        &self.mime_type
    }

    fn etag(&self) -> &str {
        &self.etag
    }

    fn len(&self) -> u64 {
        self.len
    }

    fn into_image(self) -> Option<EmbeddedImage> {
        read_track_cover_art_in(&self.root, &self.source)
    }
}

pub(crate) fn write_covers<T: CoverSource + Send>(
    covers_dir: &FsPath,
    extracted: Vec<(String, T)>,
    published: &HashMap<String, CachedCover>,
) -> anyhow::Result<(HashMap<String, CachedCover>, Vec<PathBuf>)> {
    use rayon::prelude::*;

    create_private_directory(covers_dir)?;

    let written = extracted
        .into_par_iter()
        .map(|(book_id, input)| -> anyhow::Result<Option<(String, String, CachedCover)>> {
            let file_name = format!("{}.cover", sanitize_filename(&book_id));
            let path = covers_dir.join(&file_name);

            let known = published.get(&book_id).is_some_and(|cover| {
                cover.path == path && cover.etag == input.etag() && cover.len == input.len()
            });
            let unchanged = std::fs::metadata(&path)
                .ok()
                .is_some_and(|metadata| metadata.len() == input.len())
                && (known
                    || std::fs::read(&path)
                        .ok()
                        .is_some_and(|existing| bytes_etag(&existing) == input.etag()));
            let (mime_type, etag, len) = if unchanged {
                (
                    input.mime_type().to_string(),
                    input.etag().to_string(),
                    input.len(),
                )
            } else {
                let Some(image) = input.into_image() else {
                    tracing::warn!(book_id = %book_id, "cover art disappeared before it could be cached");
                    return Ok(None);
                };
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|since_epoch| since_epoch.as_nanos())
                    .unwrap_or(0);
                let temp_path = covers_dir.join(format!(".{file_name}.{nanos}.tmp"));
                #[expect(clippy::disallowed_methods, reason = "writes a temp file that replace_file_blocking publishes")]
                std::fs::write(&temp_path, &image.data)?;
                replace_file_blocking(&temp_path, &path).map_err(|error| {
                    anyhow::anyhow!("could not publish cover {file_name}: {error}")
                })?;
                (image.mime_type, image.etag, image.data.len() as u64)
            };
            Ok(Some((
                book_id,
                file_name,
                CachedCover {
                    mime_type,
                    etag,
                    len,
                    path,
                },
            )))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    let mut cached = HashMap::new();
    let mut keep = HashSet::new();
    for (book_id, file_name, cover) in written.into_iter().flatten() {
        keep.insert(file_name);
        cached.insert(book_id, cover);
    }

    let mut stale = Vec::new();
    if let Ok(entries) = std::fs::read_dir(covers_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".cover") && !keep.contains(&name) {
                stale.push(entry.path());
            }
        }
    }
    Ok((cached, stale))
}

pub(crate) fn remove_stale_covers(stale: &[PathBuf]) {
    for path in stale {
        let _ = std::fs::remove_file(path);
    }
}
