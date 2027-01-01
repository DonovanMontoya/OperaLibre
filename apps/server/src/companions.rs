//! Companion files beside an audiobook: discovery and classification.
//!
//! Audible-derived libraries often carry a PDF "supplement" — maps,
//! illustrations, recipes, a family tree — that is not the book's text at
//! all. Telling the book apart from the extras is what lets the reader offer
//! read-along for one and a gallery for the other, instead of presenting a
//! twelve-page picture PDF as the book.

use crate::*;

/// Text-bearing document types that can be shown in the reader pane.
pub(crate) const DOCUMENT_EXTENSIONS: &[&str] = &["epub", "html", "htm", "pdf", "txt"];
/// Loose pictures that get grouped into a gallery.
pub(crate) const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif"];
/// Loose art that names itself as the cover is artwork, not a companion.
const COVER_STEMS: &[&str] = &[
    "cover",
    "folder",
    "front",
    "back",
    "thumb",
    "thumbnail",
    "albumart",
    "artwork",
    "poster",
];
/// A narrator reads roughly 150 words a minute; at ~5.6 characters per word
/// including the space, that is about fourteen characters of source text a
/// second. Used to judge whether a document holds enough text to be the
/// book that the audio narrates.
const NARRATED_CHARACTERS_PER_SECOND: f64 = 14.0;
/// Minimum share of the expected narration for the duration-based test.
const BOOK_TEXT_RATIO: f64 = 0.12;
/// Long reflowable texts qualify even when the recording is much longer.
/// PDF track lists and study guides can also exceed this cutoff, so PDFs
/// still need to cover a plausible share of the recording.
const REFLOWABLE_BOOK_CHARACTERS: u64 = 20_000;
/// Without a known audio duration, this is the line between "some captions"
/// and "an actual text".
const BOOK_TEXT_CHARACTERS_WITHOUT_AUDIO: u64 = 3_000;
/// A floor under the ratio test so a two-line note beside a thirty-second
/// clip is not "the book". Scaled down for short audio, since a picture
/// book narrated in four minutes carries little text and all of it.
const MIN_BOOK_TEXT_CHARACTERS: u64 = 1_500;
const MIN_BOOK_TEXT_RATIO: f64 = 0.3;
/// PDF pages sampled for text and image counts. Sampling keeps a
/// thousand-page scan from stalling a library rescan; counts are scaled up
/// by the page ratio afterwards.
const PDF_SAMPLE_PAGES: usize = 24;
const PDF_TEXT_DECOMPRESSION_LIMIT: usize = 8 * 1024 * 1024;
/// What one object or cross-reference stream may inflate to while a PDF
/// loads. Those streams are decoded eagerly and hold only small objects
/// (page and font dictionaries, offsets): writers pack about a hundred per
/// stream, and a million-object xref is under 10 MiB. Four times the page
/// limit leaves wide margin while capping a crafted stream on every worker.
const PDF_LOAD_DECOMPRESSION_LIMIT: usize = 4 * PDF_TEXT_DECOMPRESSION_LIMIT;
const MAX_ANALYZED_DOCUMENT_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CompanionKind {
    /// The text of the book: what read-along follows.
    Book,
    /// Supporting material such as illustrations, maps, recipes, or track lists.
    Supplement,
    /// A loose picture file in the book's folder.
    Image,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompanionFile {
    pub(crate) id: String,
    pub(crate) file_name: String,
    pub(crate) extension: String,
    pub(crate) content_type: String,
    pub(crate) url: String,
    pub(crate) kind: CompanionKind,
    pub(crate) size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) page_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) image_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) text_characters: Option<u64>,
    /// The document could not be opened, so the kind is a guess from its
    /// extension rather than its contents.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) unreadable: bool,
}

/// Raise this whenever the same document could be analyzed differently, so
/// analyses saved by an earlier build are worked out again.
pub(crate) const ANALYSIS_REVISION: u32 = 1;

/// What a document looks like inside, independent of any audiobook.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct DocumentAnalysis {
    pub(crate) text_characters: u64,
    pub(crate) image_count: u32,
    pub(crate) page_count: Option<u32>,
    pub(crate) unreadable: bool,
}

/// An analysis keyed by the file it described, so a rescan re-reads only
/// documents that changed.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct CachedAnalysis {
    pub(crate) len: u64,
    pub(crate) version: Option<FileVersion>,
    /// Just before the document was opened to read it.
    pub(crate) read_at: std::time::SystemTime,
    pub(crate) analysis: DocumentAnalysis,
}

pub(crate) type AnalysisCache = HashMap<PathBuf, CachedAnalysis>;

pub(crate) fn is_document(path: &FsPath) -> bool {
    has_extension_in(path, DOCUMENT_EXTENSIONS)
}

pub(crate) fn is_image(path: &FsPath) -> bool {
    if !has_extension_in(path, IMAGE_EXTENSIONS) {
        return false;
    }
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.to_ascii_lowercase())
        .unwrap_or_default();
    !COVER_STEMS.contains(&stem.as_str())
}

fn has_extension_in(path: &FsPath, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            extensions
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(extension))
        })
        .unwrap_or(false)
}

/// Every companion candidate beside a book, documents and pictures alike,
/// in natural order.
///
/// A folder holds one book, so everything in it belongs to that book. A
/// single-file book shares `library_root` with every other one, so only
/// documents whose stem matches the audio or the title qualify. A picture
/// named that way is the book's artwork, so a loose book never has one here.
pub(crate) fn discover_candidates(
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    book_title: &str,
    embedded_cover: Option<&ScannedCover>,
    covers: &mut NormalizedCovers,
    listings: &mut DirectoryFiles,
) -> Vec<PathBuf> {
    if !group_key.is_dir() {
        let Some(directory) = group_key.parent() else {
            return Vec::new();
        };
        let mut keys = book_match_keys(group_key, grouped_files, book_title);
        keys.remove("");
        return listings
            .loose_side_files(directory)
            .documents
            .named(&keys)
            .cloned()
            .collect();
    }
    let files = listings.non_audio_files(group_key);
    if files.is_empty() {
        return Vec::new();
    }
    let audio_stems = grouped_files
        .iter()
        .filter_map(|path| path.file_stem().and_then(|name| name.to_str()))
        .map(normalize_match_key)
        .collect::<Vec<_>>();
    let group_stem = group_key
        .file_name()
        .and_then(|name| name.to_str())
        .map(normalize_match_key);
    let title_key = normalize_match_key(book_title);

    let mut candidates = files
        .iter()
        .filter(|path| is_document(path) || is_image(path))
        .filter(|path| {
            let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
                return false;
            };
            let stem_key = normalize_match_key(stem);
            let matches_book = !stem_key.is_empty()
                && (Some(&stem_key) == group_stem.as_ref()
                    || stem_key == title_key
                    || audio_stems.iter().any(|audio_stem| audio_stem == &stem_key));
            // Exporters commonly name the loose cover after the audio or book.
            // Keep identically named documents: those are reading companions.
            !is_image(path) || !(matches_book || duplicates_cover(path, embedded_cover, covers))
        })
        .cloned()
        .collect::<Vec<_>>();
    candidates.sort_by_key(|path| natural_path_key(path));
    candidates
}

/// The normalized names a file may carry to belong to this book.
pub(crate) fn book_match_keys(
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    book_title: &str,
) -> HashSet<String> {
    grouped_files
        .iter()
        .map(PathBuf::as_path)
        .chain([group_key])
        .filter_map(|path| path.file_stem().and_then(|name| name.to_str()))
        .chain([book_title])
        .map(normalize_match_key)
        .collect()
}

/// The side files of a folder that loose books share, so that each book looks
/// its own up by name instead of going through its neighbours' files.
pub(crate) struct LooseSideFiles {
    documents: FilesByName,
    pub(crate) sync_maps: FilesByName,
}

impl LooseSideFiles {
    pub(crate) fn new(files: &[PathBuf]) -> Self {
        Self {
            documents: FilesByName::new(files, |path| {
                is_document(path)
                    .then(|| path.file_stem()?.to_str())
                    .flatten()
            }),
            sync_maps: FilesByName::new(files, sync_sidecar_stem),
        }
    }
}

/// Files by normalized name, each with its place in natural order.
pub(crate) struct FilesByName(HashMap<String, Vec<(usize, PathBuf)>>);

impl FilesByName {
    fn new(files: &[PathBuf], stem: impl Fn(&FsPath) -> Option<&str>) -> Self {
        let mut named = files
            .iter()
            .filter_map(|path| Some((path, normalize_match_key(stem(path)?))))
            .collect::<Vec<_>>();
        named.sort_by_cached_key(|(path, _)| natural_path_key(path));
        let mut by_name = HashMap::<_, Vec<_>>::new();
        for (place, (path, key)) in named.into_iter().enumerate() {
            by_name.entry(key).or_default().push((place, path.clone()));
        }
        Self(by_name)
    }

    /// The files with any of these names, in natural order.
    pub(crate) fn named(&self, keys: &HashSet<String>) -> impl Iterator<Item = &PathBuf> {
        let mut found = keys
            .iter()
            .filter_map(|key| self.0.get(key))
            .flatten()
            .collect::<Vec<_>>();
        found.sort_unstable();
        found.into_iter().map(|(_, path)| path)
    }
}

/// Recognize an arbitrarily named, byte-identical export of the embedded art.
/// Bound reads and retain uncertain images as extras instead of hiding them.
fn duplicates_cover(
    path: &FsPath,
    cover: Option<&ScannedCover>,
    covers: &mut NormalizedCovers,
) -> bool {
    let Some(cover) = cover else { return false };
    let Ok((file, metadata)) = cover.root.open(path) else {
        return false;
    };
    if metadata.len() > MAX_COVER_UPLOAD_BYTES as u64 {
        return false;
    }
    covers.file_is_cover(
        path,
        FileVersion::from_file(&file, &metadata),
        std::time::SystemTime::now(),
        &cover.etag,
        || {
            let mut bytes = Vec::new();
            file.take(MAX_COVER_UPLOAD_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            (bytes.len() <= MAX_COVER_UPLOAD_BYTES).then_some(bytes)
        },
    )
}

#[cfg(test)]
pub(crate) fn analyze_document(path: &FsPath, memory_bytes: u64) -> Option<DocumentAnalysis> {
    let root = ScanRoot::new(path.parent()?).ok()?;
    analyze_open_document(path, root.open(path).ok(), memory_bytes)
}

type OpenDocument = (std::fs::File, std::fs::Metadata);

/// Reads a document to find out how much text and how many pictures it
/// holds. Pictures are never opened; their kind is fixed by extension.
///
/// `None` means the document needs more than `memory_bytes` to read, and is
/// worth another attempt with a larger allowance.
fn analyze_open_document(
    path: &FsPath,
    opened: Option<OpenDocument>,
    memory_bytes: u64,
) -> Option<DocumentAnalysis> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let unreadable = DocumentAnalysis {
        unreadable: true,
        ..Default::default()
    };
    let Some((file, metadata)) = opened else {
        return Some(unreadable);
    };
    let len = metadata.len();
    if len > MAX_ANALYZED_DOCUMENT_BYTES {
        return Some(unreadable);
    }
    // An EPUB is read entry by entry from disk, so what it holds is the text
    // it decompresses, however small or large the archive is.
    if extension == "epub" {
        let parsed = open_zip_file(file)
            .map_err(anyhow::Error::from)
            .and_then(|mut archive| {
                alignment::parse_epub_archive_within(&mut archive, memory_bytes)
            });
        if parsed.is_err() && memory_bytes < alignment::EPUB_TEXT_BYTES {
            return None;
        }
        return Some(epub_analysis(parsed));
    }
    if len > memory_bytes {
        return None;
    }
    let mut bytes = Vec::new();
    if file.take(memory_bytes + 1).read_to_end(&mut bytes).is_err()
        || bytes.len() as u64 > memory_bytes
    {
        return Some(unreadable);
    }
    Some(match extension.as_str() {
        "pdf" => analyze_pdf(&bytes),
        "html" | "htm" => DocumentAnalysis {
            text_characters: count_text(&alignment::html_to_text(&String::from_utf8_lossy(&bytes))),
            image_count: count_html_images(&String::from_utf8_lossy(&bytes)),
            page_count: None,
            unreadable: false,
        },
        "txt" => DocumentAnalysis {
            text_characters: count_text(&String::from_utf8_lossy(&bytes)),
            image_count: 0,
            page_count: None,
            unreadable: false,
        },
        _ => unreadable,
    })
}

fn count_text(text: &str) -> u64 {
    text.split_whitespace()
        .map(|word| word.chars().count() as u64 + 1)
        .sum::<u64>()
        .saturating_sub(1)
}

fn count_html_images(document: &str) -> u32 {
    let lower = document.to_ascii_lowercase();
    lower.matches("<img").count() as u32 + lower.matches("<svg").count() as u32
}

fn epub_analysis(parsed: anyhow::Result<alignment::EpubDocument>) -> DocumentAnalysis {
    match parsed {
        Ok(epub) => DocumentAnalysis {
            text_characters: epub
                .sections
                .iter()
                .map(|section| count_text(&section.text))
                .sum(),
            image_count: epub.image_count as u32,
            page_count: None,
            unreadable: false,
        },
        Err(_) => DocumentAnalysis {
            unreadable: true,
            ..Default::default()
        },
    }
}

/// Loads a PDF from the library. A stream over the limit is skipped like any
/// other malformed object, so the rest of the document is still analyzed.
fn load_pdf(bytes: &[u8]) -> Result<pdf_inspect::PdfDocument<'_>, pdf_inspect::Error> {
    pdf_inspect::PdfDocument::load(bytes, PDF_LOAD_DECOMPRESSION_LIMIT)
}

pub(crate) fn analyze_pdf(bytes: &[u8]) -> DocumentAnalysis {
    let Ok(document) = load_pdf(bytes) else {
        return DocumentAnalysis {
            unreadable: true,
            ..Default::default()
        };
    };
    let info = document.inspect(pdf_inspect::Limits {
        max_load_decompressed_bytes: PDF_LOAD_DECOMPRESSION_LIMIT,
        max_page_decompressed_bytes: PDF_TEXT_DECOMPRESSION_LIMIT,
        max_sample_pages: PDF_SAMPLE_PAGES,
    });
    if info.page_count == 0 {
        return DocumentAnalysis {
            text_characters: 0,
            image_count: 0,
            page_count: Some(0),
            unreadable: false,
        };
    }
    if info.sampled_pages == 0 {
        return DocumentAnalysis {
            text_characters: 0,
            image_count: 0,
            page_count: Some(info.page_count),
            unreadable: true,
        };
    }
    DocumentAnalysis {
        text_characters: info.text_characters,
        image_count: info.image_count,
        page_count: Some(info.page_count),
        unreadable: false,
    }
}

/// Decides what a document is to the listener.
///
/// The question is not "does this have text" but "is this the text the
/// narrator is reading": a picture PDF still carries captions, and a short
/// children's book carries little text but is still the book, so the test is
/// against how much text the audio's length implies.
pub(crate) fn classify(
    analysis: &DocumentAnalysis,
    extension: &str,
    audio_duration_seconds: Option<f64>,
) -> CompanionKind {
    if IMAGE_EXTENSIONS
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
    {
        return CompanionKind::Image;
    }
    if analysis.unreadable {
        // Not knowing is not evidence of pictures. Offer it as the book and
        // let the reader decide; a wrong "extras" label would hide a book.
        return CompanionKind::Book;
    }
    let characters = analysis.text_characters;
    if !extension.eq_ignore_ascii_case("pdf") && characters >= REFLOWABLE_BOOK_CHARACTERS {
        return CompanionKind::Book;
    }
    match audio_duration_seconds.filter(|duration| duration.is_finite() && *duration > 0.0) {
        Some(duration) => {
            let expected = duration * NARRATED_CHARACTERS_PER_SECOND;
            let ratio = characters as f64 / expected;
            let floor = MIN_BOOK_TEXT_CHARACTERS.min((expected * MIN_BOOK_TEXT_RATIO) as u64);
            if ratio >= BOOK_TEXT_RATIO && characters >= floor {
                CompanionKind::Book
            } else {
                CompanionKind::Supplement
            }
        }
        None => {
            if characters >= BOOK_TEXT_CHARACTERS_WITHOUT_AUDIO {
                CompanionKind::Book
            } else {
                CompanionKind::Supplement
            }
        }
    }
}

/// Looks up or computes analyses for every path, reading only files the
/// cache has not seen in this exact version. Documents are independent, so
/// they fan out across the pool.
#[cfg(test)]
pub(crate) fn analyze_all(paths: &[PathBuf], cache: &AnalysisCache) -> AnalysisCache {
    let Some(root) = paths
        .first()
        .and_then(|path| path.parent())
        .and_then(|path| ScanRoot::new(path).ok())
    else {
        return AnalysisCache::new();
    };
    analyze_all_in(&root, paths, cache)
}
pub(crate) fn analyze_all_in(
    root: &ScanRoot,
    paths: &[PathBuf],
    cache: &AnalysisCache,
) -> AnalysisCache {
    // PDF, HTML, and text are held whole while they are analyzed, and an EPUB
    // holds its text. A document shares the pool only if one of its size on
    // every worker still fits in what a single document may occupy, so a
    // folder of near-limit files costs a small server no more memory than
    // one of them.
    let shared_document_bytes = MAX_ANALYZED_DOCUMENT_BYTES / parallel_worker_count() as u64;
    analyze_all_with_metadata(
        paths,
        cache,
        shared_document_bytes,
        analyze_open_document,
        |path| root.open(path).ok(),
    )
}

/// Documents that need more than `shared_document_bytes` are analyzed one at
/// a time, after the pool has finished with the rest.
#[cfg(test)]
fn analyze_all_with(
    paths: &[PathBuf],
    cache: &AnalysisCache,
    shared_document_bytes: u64,
    analyze: impl Fn(&FsPath, Option<OpenDocument>, u64) -> Option<DocumentAnalysis> + Sync,
) -> AnalysisCache {
    analyze_all_with_metadata(paths, cache, shared_document_bytes, analyze, |path| {
        let file = std::fs::File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        Some((file, metadata))
    })
}
fn analyze_all_with_metadata(
    paths: &[PathBuf],
    cache: &AnalysisCache,
    shared_document_bytes: u64,
    analyze: impl Fn(&FsPath, Option<OpenDocument>, u64) -> Option<DocumentAnalysis> + Sync,
    open: impl Fn(&FsPath) -> Option<OpenDocument> + Sync,
) -> AnalysisCache {
    let candidates: Vec<&PathBuf> = paths
        .iter()
        .filter(|path| is_document(path) || is_image(path))
        .collect();
    parallel_map_slice(&candidates, |&path| {
        let mut read_at = std::time::SystemTime::now();
        let (file, metadata) = open(path)?;
        let len = metadata.len();
        let version = FileVersion::from_file(&file, &metadata);
        let analysis = if is_image(path) {
            Some(DocumentAnalysis::default())
        } else if let Some(cached) = cache.get(path)
            && version.is_some()
            && cached.version == version
        {
            read_at = cached.read_at;
            Some(cached.analysis.clone())
        } else {
            // Read the file we versioned. Refresh its length in case it grew in place.
            let opened = file.metadata().ok().map(|metadata| (file, metadata));
            analyze(path, opened, shared_document_bytes)
        };
        Some((path, len, version, read_at, analysis))
    })
    .into_iter()
    .flatten()
    .map(|(path, len, version, read_at, analysis)| {
        let analysis = analysis
            .or_else(|| analyze(path, open(path), MAX_ANALYZED_DOCUMENT_BYTES))
            .unwrap_or(DocumentAnalysis {
                unreadable: true,
                ..Default::default()
            });
        (
            path.clone(),
            CachedAnalysis {
                len,
                version,
                read_at,
                analysis,
            },
        )
    })
    .collect()
}

/// Builds the companion list for one book from its analyzed candidates.
pub(crate) fn describe(
    book_id: &str,
    candidates: &[PathBuf],
    analyses: &AnalysisCache,
    audio_duration_seconds: Option<f64>,
) -> Vec<(CompanionFile, PathBuf)> {
    candidates
        .iter()
        .filter_map(|path| {
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("")
                .to_lowercase();
            let file_name = path.file_name().and_then(|name| name.to_str())?.to_string();
            let id = stable_id(&path.to_string_lossy());
            let (analysis, len) = match analyses.get(path) {
                Some(cached) => (cached.analysis.clone(), cached.len),
                None => (DocumentAnalysis::default(), 0),
            };
            let kind = classify(&analysis, &extension, audio_duration_seconds);
            let is_document = kind != CompanionKind::Image;
            let content_type = if extension == "epub" {
                "application/epub+zip".to_string()
            } else {
                mime_guess::from_path(path)
                    .first_or_octet_stream()
                    .to_string()
            };
            Some((
                CompanionFile {
                    url: format!("/api/books/{book_id}/companions/{id}"),
                    id,
                    file_name,
                    extension,
                    content_type,
                    kind,
                    size_bytes: len,
                    page_count: analysis.page_count.filter(|_| is_document),
                    image_count: is_document.then_some(analysis.image_count),
                    text_characters: is_document.then_some(analysis.text_characters),
                    unreadable: is_document && analysis.unreadable,
                },
                path.clone(),
            ))
        })
        .collect()
}

/// The companion that read-along follows: the first book-kind document,
/// preferring the format that can be synced. Falls back to an unreadable
/// document rather than a picture supplement.
pub(crate) fn primary_reading_file(companions: &[CompanionFile]) -> Option<&CompanionFile> {
    const PREFERENCE: &[&str] = &["epub", "html", "htm", "txt", "pdf"];
    let mut books = companions
        .iter()
        .filter(|companion| companion.kind == CompanionKind::Book)
        .collect::<Vec<_>>();
    books.sort_by_key(|companion| {
        PREFERENCE
            .iter()
            .position(|extension| *extension == companion.extension)
            .unwrap_or(PREFERENCE.len())
    });
    books.first().copied()
}

/// A page of the test PDF: a line of text, or one picture and nothing else.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum PdfPage {
    Text,
    Image,
}

/// A tiny valid PDF written directly for companion classification tests.
#[cfg(test)]
pub(crate) fn build_test_pdf(pages: &[PdfPage]) -> Vec<u8> {
    let stream = |extra_dict: &str, data: &[u8]| -> Vec<u8> {
        let mut body = format!("<<{extra_dict} /Length {}>>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        body
    };
    // Object 1: Catalog, Object 2: Pages, Object 3: Font, Object 4: Image XObject.
    let mut objects: Vec<Vec<u8>> = vec![
        b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
        Vec::new(), // placeholder for Pages dict (object 2)
        b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>".to_vec(),
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[0u8, 255, 255, 0],
        ),
    ];
    let mut kid_refs = Vec::with_capacity(pages.len());
    for page in pages {
        let (resources, content) = match page {
            PdfPage::Text => (
                "<</Font <</F1 3 0 R>>>>",
                "BT /F1 12 Tf 72 700 Td (The meadow was quiet in the early morning light) Tj ET",
            ),
            PdfPage::Image => (
                "<</XObject <</Im1 4 0 R>>>>",
                "q 200 0 0 200 100 500 cm /Im1 Do Q",
            ),
        };
        let content_id = objects.len() + 1;
        objects.push(stream("", content.as_bytes()));
        let page_id = objects.len() + 1;
        objects.push(
            format!(
                "<</Type /Page /Parent 2 0 R /Contents {content_id} 0 R /Resources {resources} /MediaBox [0 0 612 792]>>"
            )
            .into_bytes(),
        );
        kid_refs.push(format!("{page_id} 0 R"));
    }
    objects[1] = format!(
        "<</Type /Pages /Kids [{}] /Count {}>>",
        kid_refs.join(" "),
        pages.len()
    )
    .into_bytes();

    let mut bytes = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, body) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref = bytes.len();
    let size = objects.len() + 1;
    bytes.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<</Size {size} /Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis(text_characters: u64, image_count: u32) -> DocumentAnalysis {
        DocumentAnalysis {
            text_characters,
            image_count,
            page_count: Some(12),
            unreadable: false,
        }
    }

    /// A twelve-page PDF of maps with captions must not become "the book" just
    /// because it holds some words.
    #[test]
    fn a_captioned_picture_pdf_beside_a_long_audiobook_is_a_supplement() {
        let ten_hours = Some(10.0 * 3600.0);
        assert_eq!(
            classify(&analysis(2_400, 18), "pdf", ten_hours),
            CompanionKind::Supplement
        );
        assert_eq!(
            classify(&analysis(0, 12), "pdf", ten_hours),
            CompanionKind::Supplement
        );
    }

    #[test]
    fn a_long_pdf_track_list_is_still_a_supplement_for_a_fifty_hour_book() {
        let booklet = analysis(40_531, 18);
        let long_audio = Some(189_688.0);
        assert_eq!(
            classify(&booklet, "pdf", long_audio),
            CompanionKind::Supplement
        );
        assert_eq!(classify(&booklet, "EPUB", long_audio), CompanionKind::Book);
        assert_eq!(classify(&booklet, "pdf", Some(3600.0)), CompanionKind::Book);
        for unknown in [None, Some(0.0), Some(f64::INFINITY)] {
            assert_eq!(classify(&booklet, "pdf", unknown), CompanionKind::Book);
        }
    }

    #[test]
    fn pdf_coverage_includes_the_boundary_and_short_picture_books() {
        let hour = Some(3600.0);
        assert_eq!(
            classify(&analysis(6_047, 0), "pdf", hour),
            CompanionKind::Supplement
        );
        assert_eq!(
            classify(&analysis(6_048, 0), "pdf", hour),
            CompanionKind::Book
        );
        assert_eq!(
            classify(&analysis(1_200, 14), "pdf", Some(240.0)),
            CompanionKind::Book
        );
    }

    #[test]
    fn a_full_text_is_a_book_whatever_the_format() {
        let ten_hours = Some(10.0 * 3600.0);
        assert_eq!(
            classify(&analysis(480_000, 3), "epub", ten_hours),
            CompanionKind::Book
        );
        assert_eq!(
            classify(&analysis(480_000, 0), "pdf", ten_hours),
            CompanionKind::Book
        );
        assert_eq!(
            classify(&analysis(25_000, 0), "txt", None),
            CompanionKind::Book
        );
    }

    /// A picture book narrated in four minutes carries little text, and that
    /// little text is still the whole book.
    #[test]
    fn a_short_book_is_judged_against_its_short_audio() {
        let four_minutes = Some(240.0);
        assert_eq!(
            classify(&analysis(1_200, 14), "epub", four_minutes),
            CompanionKind::Book
        );
        assert_eq!(
            classify(&analysis(1_200, 14), "epub", Some(10.0 * 3600.0)),
            CompanionKind::Supplement
        );
    }

    #[test]
    fn pictures_are_pictures_and_unreadable_documents_stay_offered_as_books() {
        assert_eq!(classify(&analysis(0, 0), "jpg", None), CompanionKind::Image);
        let unreadable = DocumentAnalysis {
            unreadable: true,
            ..Default::default()
        };
        assert_eq!(
            classify(&unreadable, "pdf", Some(3600.0)),
            CompanionKind::Book
        );
    }

    #[test]
    fn loose_cover_art_is_not_a_companion() {
        assert!(!is_image(FsPath::new("/lib/Book/cover.jpg")));
        assert!(!is_image(FsPath::new("/lib/Book/Folder.JPG")));
        assert!(is_image(FsPath::new("/lib/Book/map-of-the-north.png")));
        assert!(is_document(FsPath::new("/lib/Book/Book.EPUB")));
        assert!(!is_document(FsPath::new("/lib/Book/Book.metadata.json")));
    }

    #[test]
    fn discovery_skips_book_named_images_and_exact_cover_copies() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Folder. Name");
        std::fs::create_dir(&folder).unwrap();
        let art = b"embedded cover bytes";
        let cover = ScannedCover {
            root: ScanRoot::new(dir.path()).unwrap(),
            mime_type: "image/jpeg".into(),
            etag: bytes_etag(art),
            len: art.len() as u64,
            picture: String::new(),
            source: folder.join("Audio Name.m4b"),
        };
        for name in [
            "Folder. Name.png",
            "Audio Name.JPG",
            "Book Title.webp",
            "cover.jpg",
            "Book Title.epub",
            "Book Title.pdf",
            "map.png",
        ] {
            std::fs::write(folder.join(name), b"other content").unwrap();
        }
        std::fs::write(folder.join("exported-art.jpeg"), art).unwrap();
        // Equal size alone must not hide a genuine illustration.
        std::fs::write(folder.join("illustration.jpg"), vec![b'x'; art.len()]).unwrap();
        let audio = vec![cover.source.clone()];
        let names = discover_candidates(
            &folder,
            &audio,
            "Book Title",
            Some(&cover),
            &mut NormalizedCovers::default(),
            &mut DirectoryFiles::default(),
        )
        .into_iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "Book Title.epub",
                "Book Title.pdf",
                "illustration.jpg",
                "map.png"
            ]
        );
        assert!(
            discover_candidates(
                &folder,
                &audio,
                "Book Title",
                None,
                &mut NormalizedCovers::default(),
                &mut DirectoryFiles::default(),
            )
            .contains(&folder.join("exported-art.jpeg"))
        );
        // At the shared library root, same-stem documents still belong to this
        // book, but its same-stem image is artwork and unrelated files stay out.
        let names = discover_candidates(
            &audio[0],
            &audio,
            "Book Title",
            None,
            &mut NormalizedCovers::default(),
            &mut DirectoryFiles::default(),
        )
        .into_iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
        assert_eq!(names, ["Book Title.epub", "Book Title.pdf"]);
    }

    #[test]
    fn the_primary_reading_file_prefers_a_syncable_book_over_a_supplement() {
        let make = |extension: &str, kind: CompanionKind| CompanionFile {
            id: extension.to_string(),
            file_name: format!("book.{extension}"),
            extension: extension.to_string(),
            content_type: String::new(),
            url: String::new(),
            kind,
            size_bytes: 0,
            page_count: None,
            image_count: None,
            text_characters: None,
            unreadable: false,
        };
        let companions = vec![
            make("pdf", CompanionKind::Supplement),
            make("pdf", CompanionKind::Book),
            make("epub", CompanionKind::Book),
        ];
        assert_eq!(primary_reading_file(&companions).unwrap().extension, "epub");
        let only_extras = vec![
            make("pdf", CompanionKind::Supplement),
            make("jpg", CompanionKind::Image),
        ];
        assert!(primary_reading_file(&only_extras).is_none());
    }

    #[test]
    fn a_pdf_of_pictures_reads_as_pictures_and_a_pdf_of_text_reads_as_text() {
        let picture_pdf = build_test_pdf(&[PdfPage::Image; 6]);
        let analysis = analyze_pdf(&picture_pdf);
        assert!(!analysis.unreadable);
        assert_eq!(analysis.page_count, Some(6));
        assert_eq!(analysis.image_count, 6);
        assert_eq!(analysis.text_characters, 0);

        let text_pdf = build_test_pdf(&[PdfPage::Text; 3]);
        let analysis = analyze_pdf(&text_pdf);
        assert_eq!(analysis.page_count, Some(3));
        assert_eq!(analysis.image_count, 0);
        assert!(analysis.text_characters > 60, "{analysis:?}");
    }

    /// A one-page text PDF that also carries an object stream inflating to
    /// `inflated_bytes`. Object streams are decoded while the file loads,
    /// whether or not anything refers to them.
    fn pdf_with_object_stream(inflated_bytes: usize) -> (Vec<u8>, (u32, u16)) {
        use flate2::{Compression, write::ZlibEncoder};
        let inner_id = (7, 0);
        let header = format!("{} 0 ", inner_id.0);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(header.as_bytes()).unwrap();
        encoder.write_all(b"(").unwrap();
        let chunk = [b'a'; 64 * 1024];
        let mut remaining = inflated_bytes;
        while remaining > 0 {
            let take = remaining.min(chunk.len());
            encoder.write_all(&chunk[..take]).unwrap();
            remaining -= take;
        }
        encoder.write_all(b")").unwrap();
        let compressed = encoder.finish().unwrap();

        let stream = |dictionary: String, data: &[u8]| {
            let mut body =
                format!("<<{dictionary} /Length {}>>\nstream\n", data.len()).into_bytes();
            body.extend_from_slice(data);
            body.extend_from_slice(b"\nendstream");
            body
        };
        let objects = [
            b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
            b"<</Type /Pages /Kids [3 0 R] /Count 1>>".to_vec(),
            b"<</Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
              /Resources <</Font <</F1 4 0 R>>>> /Contents 5 0 R>>"
                .to_vec(),
            b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>".to_vec(),
            stream(
                String::new(),
                b"BT /F1 12 Tf 72 700 Td (The meadow was quiet in the early morning light) Tj ET",
            ),
            stream(
                format!(
                    "/Type /ObjStm /N 1 /First {} /Filter /FlateDecode",
                    header.len()
                ),
                &compressed,
            ),
        ];
        let mut bytes = b"%PDF-1.5\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let xref = bytes.len();
        let size = objects.len() + 1;
        bytes.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
        for offset in offsets {
            bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<</Size {size} /Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        (bytes, inner_id)
    }

    #[test]
    fn an_object_stream_that_inflates_past_the_load_limit_is_dropped() {
        let (ordinary, inner_id) = pdf_with_object_stream(64 * 1024);
        assert!(load_pdf(&ordinary).unwrap().has_object(inner_id));

        let (bomb, inner_id) = pdf_with_object_stream(PDF_LOAD_DECOMPRESSION_LIMIT + 1);
        assert!(bomb.len() < 1024 * 1024, "{} bytes", bomb.len());
        let document = load_pdf(&bomb).unwrap();
        assert!(!document.has_object(inner_id));
        // The rest of the file is still analyzed.
        let analysis = analyze_pdf(&bomb);
        assert!(!analysis.unreadable);
        assert_eq!(analysis.page_count, Some(1));
        assert!(analysis.text_characters > 20, "{analysis:?}");
    }

    /// A folder of large companions must not be held in memory all at once.
    #[test]
    fn documents_too_large_to_share_the_pool_are_analyzed_one_at_a_time() {
        use std::sync::atomic::{AtomicU64, Ordering};
        const SHARED: u64 = 64;
        const LARGE: u64 = 4096;
        let dir = tempfile::tempdir().unwrap();
        let paths = [LARGE; 6]
            .into_iter()
            .chain([8; 6])
            .enumerate()
            .map(|(index, len)| {
                let path = dir.path().join(format!("{index}.txt"));
                std::fs::write(&path, vec![b'a'; len as usize]).unwrap();
                path
            })
            .collect::<Vec<_>>();
        let held = AtomicU64::new(0);
        let peak = AtomicU64::new(0);
        let analyses = analyze_all_with(&paths, &AnalysisCache::new(), SHARED, |_, file, max| {
            let len = file.unwrap().1.len();
            if len > max {
                return None;
            }
            peak.fetch_max(
                held.fetch_add(len, Ordering::SeqCst) + len,
                Ordering::SeqCst,
            );
            // Let the pool start its other queued documents while this one is
            // held, so documents that share the pool overlap every run.
            std::thread::yield_now();
            held.fetch_sub(len, Ordering::SeqCst);
            Some(DocumentAnalysis::default())
        });
        assert_eq!(analyses.len(), paths.len());
        assert_eq!(peak.load(Ordering::SeqCst), LARGE);
    }

    #[test]
    fn an_oversized_document_is_unreadable_and_the_rest_are_still_analyzed() {
        let dir = tempfile::tempdir().unwrap();
        let oversized = dir.path().join("oversized.txt");
        // Sparse: the length is all the scan looks at before refusing it.
        std::fs::File::create(&oversized)
            .unwrap()
            .set_len(MAX_ANALYZED_DOCUMENT_BYTES + 1)
            .unwrap();
        let book = dir.path().join("book.txt");
        std::fs::write(&book, "call me ishmael").unwrap();
        let analyses = analyze_all(&[oversized.clone(), book.clone()], &AnalysisCache::new());
        assert!(analyses[&oversized].analysis.unreadable);
        assert!(!analyses[&book].analysis.unreadable);
        assert_eq!(analyses[&book].analysis.text_characters, 15);
    }

    /// These limits decide what a long or large document yields, and analyses
    /// outlive the build that made them. Raise `ANALYSIS_REVISION` along with
    /// any of them.
    #[test]
    fn analysis_limits_are_pinned() {
        assert_eq!(ANALYSIS_REVISION, 1);
        assert_eq!(PDF_SAMPLE_PAGES, 24);
        assert_eq!(PDF_TEXT_DECOMPRESSION_LIMIT, 8 * 1024 * 1024);
        assert_eq!(PDF_LOAD_DECOMPRESSION_LIMIT, 32 * 1024 * 1024);
        assert_eq!(MAX_ANALYZED_DOCUMENT_BYTES, 256 * 1024 * 1024);
    }

    /// A small archive can expand into far more text than its size on disk,
    /// so an EPUB is admitted to the pool by its text, not its file length.
    #[test]
    fn an_epub_with_more_text_than_the_pool_allows_is_analyzed_alone() {
        let dir = tempfile::tempdir().unwrap();
        let epub = dir.path().join("book.epub");
        let chapter = format!("<p>{}</p>", "meadow ".repeat(4096));
        std::fs::write(&epub, alignment::build_test_epub_with_text(&chapter, "")).unwrap();
        let shared = std::fs::metadata(&epub).unwrap().len();
        assert!(shared < chapter.len() as u64);
        assert_eq!(analyze_document(&epub, shared), None);

        let analyses = analyze_all_with(
            std::slice::from_ref(&epub),
            &AnalysisCache::new(),
            shared,
            analyze_open_document,
        );
        assert!(!analyses[&epub].analysis.unreadable);
        assert!(analyses[&epub].analysis.text_characters >= 4096 * 7 - 1);
    }
}

#[cfg(all(test, unix))]
mod scan_boundary_tests {
    use super::*;

    #[test]
    fn analysis_reads_the_file_it_versioned() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("book.txt");
        let replacement = root.path().join("replacement");
        std::fs::write(&path, "inside text").unwrap();
        std::fs::write(&replacement, "a different document").unwrap();
        let scan = ScanRoot::new(root.path()).unwrap();
        let paths = std::slice::from_ref(&path);
        let first = analyze_all_with_metadata(
            paths,
            &AnalysisCache::new(),
            MAX_ANALYZED_DOCUMENT_BYTES,
            analyze_open_document,
            |path| {
                let opened = scan.open(path).unwrap();
                std::fs::rename(&replacement, path).unwrap();
                Some(opened)
            },
        );
        assert_eq!(first[&path].len, 11);
        assert_eq!(first[&path].analysis.text_characters, 11);
        let next = analyze_all_in(&scan, paths, &first);
        assert_eq!(next[&path].len, 20);
        assert_eq!(next[&path].analysis.text_characters, 20);
    }

    #[test]
    fn replaced_document_is_not_analyzed_even_when_enumerated_or_cached() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let path = root.path().join("book.txt");
        std::fs::write(&path, "inside text").unwrap();
        let scan = ScanRoot::new(root.path()).unwrap();
        let initial = analyze_all_in(&scan, std::slice::from_ref(&path), &AnalysisCache::new());
        assert!(!initial[&path].analysis.unreadable);
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, "outside private text".repeat(500)).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        assert!(
            analyze_open_document(&path, scan.open(&path).ok(), MAX_ANALYZED_DOCUMENT_BYTES)
                .unwrap()
                .unreadable
        );
        assert!(analyze_all_in(&scan, std::slice::from_ref(&path), &initial).is_empty());
    }
}
