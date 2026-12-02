use super::*;

#[cfg(test)]
pub(crate) fn libation_sidecar_for_group(
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    listings: &mut DirectoryFiles,
) -> Option<LibationSidecarMetadata> {
    let root = ScanRoot::new(grouped_files.first()?.parent()?).ok()?;
    libation_sidecar_for_group_in(&root, group_key, grouped_files, listings)
}
pub(crate) fn libation_sidecar_for_group_in(
    root: &ScanRoot,
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    listings: &mut DirectoryFiles,
) -> Option<LibationSidecarMetadata> {
    let directory = grouped_files.first()?.parent()?;
    let mut candidates = listings
        .non_audio_files(directory)
        .iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.to_ascii_lowercase()
                        .ends_with(LIBATION_METADATA_SIDECAR_SUFFIX)
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort();

    let known_asins = grouped_files
        .iter()
        .filter_map(|path| extract_asin_from_path(path))
        .collect::<HashSet<_>>();
    let audio_stems = grouped_files
        .iter()
        .filter_map(|path| path.file_stem().and_then(|name| name.to_str()))
        .map(normalize_match_key)
        .collect::<Vec<_>>();
    let group_stem = group_key
        .file_stem()
        .and_then(|name| name.to_str())
        .map(normalize_match_key);

    let mut parsed = candidates
        .into_iter()
        .filter_map(|path| {
            let (file, metadata) = root.open(&path).ok()?;
            if metadata.len() > MAX_LIBATION_METADATA_BYTES {
                return None;
            }
            let mut contents = String::new();
            file.take(MAX_LIBATION_METADATA_BYTES + 1)
                .read_to_string(&mut contents)
                .ok()?;
            if contents.len() as u64 > MAX_LIBATION_METADATA_BYTES {
                return None;
            }
            Some((path, parse_libation_sidecar(&contents)?))
        })
        .collect::<Vec<_>>();

    let owns_sidecar = |path: &FsPath, sidecar: &LibationSidecarMetadata| {
        if sidecar
            .asin
            .as_ref()
            .is_some_and(|asin| known_asins.contains(asin))
        {
            return true;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        let stem_key =
            normalize_match_key(&name[..name.len() - LIBATION_METADATA_SIDECAR_SUFFIX.len()]);
        Some(&stem_key) == group_stem.as_ref() || audio_stems.iter().any(|stem| stem == &stem_key)
    };

    // Only a book that owns its folder may claim a sidecar that names neither
    // its ASIN nor its files. Loose files in `library_root` share a directory
    // with every other loose book, so an unrelated record must not win there.
    let selected = parsed
        .iter()
        .position(|(path, sidecar)| owns_sidecar(path, sidecar))
        .or_else(|| {
            (group_key.is_dir() && known_asins.is_empty() && !parsed.is_empty()).then_some(0)
        })?;
    Some(parsed.swap_remove(selected).1)
}

pub(crate) fn parse_libation_sidecar(contents: &str) -> Option<LibationSidecarMetadata> {
    let value: serde_json::Value = serde_json::from_str(contents).ok()?;
    let title = sidecar_string(&value, &["title", "title_name"]);
    let asin = sidecar_string(&value, &["asin", "audible_product_id", "product_id"])
        .and_then(|value| normalize_asin(&value));
    let series = sidecar_series(&value);
    let genres = sidecar_strings(
        &value,
        &["genres", "genre", "category_ladders", "categories"],
    );
    let metadata = MetadataSummary {
        album: title.clone(),
        subtitle: sidecar_string(&value, &["subtitle"]),
        publisher: sidecar_string(&value, &["publisher_name", "publisher"]),
        published_date: sidecar_string(
            &value,
            &["publication_date", "release_date", "published_date"],
        ),
        description: sidecar_string(&value, &["publisher_summary", "summary", "description"]),
        language: sidecar_string(&value, &["language"]),
        series: series.as_ref().map(|(name, _)| name.clone()),
        series_position: series.and_then(|(_, position)| position),
        genres: unique_strings(genres),
        raw_fields: Vec::new(),
    };
    let result = LibationSidecarMetadata {
        title,
        subtitle: metadata.subtitle.clone(),
        author: sidecar_people(&value, &["authors", "author"]),
        narrator: sidecar_people(&value, &["narrators", "narrator"]),
        asin,
        summary: metadata,
    };
    (result.title.is_some() || result.asin.is_some() || result.summary.series.is_some())
        .then_some(result)
}

/// Whether two JSON keys name the same field once case and punctuation are
/// ignored (`AuthorNames`, `author_names`). Compared byte by byte because a
/// sidecar walk runs it for every key against every name, on every rescan.
pub(crate) fn json_keys_match(key: &str, name: &str) -> bool {
    fn folded(text: &str) -> impl Iterator<Item = u8> + '_ {
        text.bytes()
            .filter(u8::is_ascii_alphanumeric)
            .map(|byte| byte.to_ascii_lowercase())
    }
    folded(key).eq(folded(name))
}

pub(crate) fn sidecar_values<'a>(
    value: &'a serde_json::Value,
    names: &[&str],
    output: &mut Vec<&'a serde_json::Value>,
) {
    match value {
        serde_json::Value::Object(object) => {
            for (key, nested) in object {
                if names.iter().any(|name| json_keys_match(key, name)) {
                    output.push(nested);
                }
                sidecar_values(nested, names, output);
            }
        }
        serde_json::Value::Array(values) => {
            for nested in values {
                sidecar_values(nested, names, output);
            }
        }
        _ => {}
    }
}

pub(crate) fn sidecar_string(value: &serde_json::Value, names: &[&str]) -> Option<String> {
    // Prefer fields on the current record before descending. Otherwise a
    // nested series title can win over the audiobook title merely because
    // JSON object keys are stored in sorted order.
    if let serde_json::Value::Object(object) = value
        && let Some(value) = object.iter().find_map(|(key, value)| {
            names
                .iter()
                .any(|name| json_keys_match(key, name))
                .then_some(value)
        })
        && let Some(value) = value
            .as_str()
            .map(clean_metadata_text)
            .filter(|value| !value.is_empty())
    {
        return Some(value);
    }
    match value {
        serde_json::Value::Object(object) => object
            .values()
            .find_map(|nested| sidecar_string(nested, names)),
        serde_json::Value::Array(values) => values
            .iter()
            .find_map(|nested| sidecar_string(nested, names)),
        _ => None,
    }
}

pub(crate) fn sidecar_strings(value: &serde_json::Value, names: &[&str]) -> Vec<String> {
    let mut values = Vec::new();
    sidecar_values(value, names, &mut values);
    values
        .into_iter()
        .flat_map(|value| match value {
            serde_json::Value::String(value) => vec![clean_metadata_text(value)],
            serde_json::Value::Array(values) => values
                .iter()
                .flat_map(|entry| {
                    entry
                        .as_str()
                        .map(clean_metadata_text)
                        .or_else(|| sidecar_string(entry, &["name", "title"]))
                })
                .collect(),
            serde_json::Value::Object(_) => sidecar_string(value, &["name", "title"])
                .into_iter()
                .collect(),
            _ => Vec::new(),
        })
        .filter(|value| !value.is_empty())
        .collect()
}

pub(crate) fn sidecar_people(value: &serde_json::Value, names: &[&str]) -> Option<String> {
    let people = sidecar_strings(value, names);
    (!people.is_empty()).then(|| unique_strings(people).join(", "))
}

pub(crate) fn sidecar_series(value: &serde_json::Value) -> Option<(String, Option<String>)> {
    let mut series = Vec::new();
    sidecar_values(value, &["series"], &mut series);
    series
        .into_iter()
        .find_map(|value| match value {
            serde_json::Value::String(name) => Some((clean_metadata_text(name), None)),
            serde_json::Value::Array(entries) => entries.iter().find_map(|entry| {
                let name = sidecar_string(entry, &["title", "name", "series_title"])?;
                Some((
                    name,
                    sidecar_string(entry, &["sequence", "position", "series_sequence"]),
                ))
            }),
            serde_json::Value::Object(_) => {
                let name = sidecar_string(value, &["title", "name", "series_title"])?;
                Some((
                    name,
                    sidecar_string(value, &["sequence", "position", "series_sequence"]),
                ))
            }
            _ => None,
        })
        .filter(|(name, _)| !name.is_empty())
}
