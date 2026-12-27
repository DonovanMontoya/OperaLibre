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
    let first_file = grouped_files.first()?;
    let directory = first_file.parent()?;
    // A loose book is keyed by its own file and shares its folder with every
    // other loose book, so those records are read once for the whole scan. A
    // folder book is the only reader of its folder, so nothing is kept for it.
    if first_file != group_key {
        return LibationSidecars::read(
            root,
            listings.non_audio_files(directory),
            MAX_KEPT_SIDECAR_BYTES,
        )
        .claim(root, group_key, grouped_files);
    }
    if !listings.libation_sidecars.contains_key(directory) {
        let sidecars = LibationSidecars::read(
            root,
            listings.non_audio_files(directory),
            MAX_KEPT_SIDECAR_BYTES,
        );
        listings
            .libation_sidecars
            .insert(directory.to_path_buf(), sidecars);
    }
    listings
        .libation_sidecars
        .get(directory)?
        .claim(root, group_key, grouped_files)
}

/// How much parsed text one folder's sidecars may hold in memory. Records past
/// it keep only their keys and are read again by the book that claims them.
const MAX_KEPT_SIDECAR_BYTES: usize = 16 * 1024 * 1024;

struct LibationSidecar {
    path: PathBuf,
    asin: Option<String>,
    kept: Option<LibationSidecarMetadata>,
}

/// The usable Libation sidecars of one folder in path order, with the first
/// one for each ASIN and file stem.
pub(crate) struct LibationSidecars {
    records: Vec<LibationSidecar>,
    by_asin: HashMap<String, usize>,
    by_stem: HashMap<String, usize>,
}

impl LibationSidecars {
    pub(crate) fn read(root: &ScanRoot, files: &[PathBuf], mut keep_bytes: usize) -> Self {
        let mut candidates = files
            .iter()
            .filter_map(|path| Some((path, libation_sidecar_stem(path)?)))
            .collect::<Vec<_>>();
        candidates.sort();

        let mut sidecars = Self {
            records: Vec::new(),
            by_asin: HashMap::new(),
            by_stem: HashMap::new(),
        };
        for (path, stem) in candidates {
            let Some(metadata) = read_libation_sidecar(root, path) else {
                continue;
            };
            let position = sidecars.records.len();
            if let Some(asin) = &metadata.asin {
                sidecars.by_asin.entry(asin.clone()).or_insert(position);
            }
            sidecars
                .by_stem
                .entry(normalize_match_key(stem))
                .or_insert(position);
            let asin = metadata.asin.clone();
            let remaining = keep_bytes.checked_sub(metadata.text_bytes());
            keep_bytes = remaining.unwrap_or(keep_bytes);
            sidecars.records.push(LibationSidecar {
                path: path.clone(),
                asin,
                kept: remaining.map(|_| metadata),
            });
        }
        sidecars
    }

    /// The first sidecar, in path order, that names this book's ASIN or files.
    pub(crate) fn claim(
        &self,
        root: &ScanRoot,
        group_key: &FsPath,
        grouped_files: &[PathBuf],
    ) -> Option<LibationSidecarMetadata> {
        if self.records.is_empty() {
            return None;
        }
        let known_asins = grouped_files
            .iter()
            .filter_map(|path| extract_asin_from_path(path))
            .collect::<HashSet<_>>();
        let by_asin = known_asins
            .iter()
            .filter_map(|asin| self.by_asin.get(asin))
            .min();
        let by_stem = grouped_files
            .iter()
            .map(PathBuf::as_path)
            .chain([group_key])
            .filter_map(|path| path.file_stem().and_then(|name| name.to_str()))
            .filter_map(|stem| self.by_stem.get(&normalize_match_key(stem)))
            .min();

        // Only a book that owns its folder may claim a sidecar that names neither
        // its ASIN nor its files. Loose files in `library_root` share a directory
        // with every other loose book, so an unrelated record must not win there.
        let position = by_asin
            .into_iter()
            .chain(by_stem)
            .min()
            .copied()
            .or_else(|| (group_key.is_dir() && known_asins.is_empty()).then_some(0))?;
        let record = &self.records[position];
        match &record.kept {
            Some(metadata) => Some(metadata.clone()),
            None => read_libation_sidecar(root, &record.path)
                .filter(|metadata| metadata.asin == record.asin),
        }
    }
}

/// The part of a Libation sidecar's file name that names its book, or `None`
/// for any other file.
fn libation_sidecar_stem(path: &FsPath) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    name.to_ascii_lowercase()
        .ends_with(LIBATION_METADATA_SIDECAR_SUFFIX)
        .then(|| &name[..name.len() - LIBATION_METADATA_SIDECAR_SUFFIX.len()])
}

fn read_libation_sidecar(root: &ScanRoot, path: &FsPath) -> Option<LibationSidecarMetadata> {
    let (file, metadata) = root.open(path).ok()?;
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
    parse_libation_sidecar(&contents)
}

impl LibationSidecarMetadata {
    /// Bytes of text this record holds.
    fn text_bytes(&self) -> usize {
        let summary = &self.summary;
        [
            &self.title,
            &self.subtitle,
            &self.author,
            &self.narrator,
            &self.asin,
            &summary.album,
            &summary.subtitle,
            &summary.publisher,
            &summary.published_date,
            &summary.description,
            &summary.language,
            &summary.series,
            &summary.series_position,
        ]
        .into_iter()
        .flatten()
        .chain(&summary.genres)
        .map(String::len)
        .sum()
    }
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
