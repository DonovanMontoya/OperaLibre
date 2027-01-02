//! Chapter notes: an experiment the owner turns on that gives each chapter a
//! spoiler-free synopsis, a full summary, and the people and terms in it, so a
//! listener's agent can talk about a book that has no e-book.
//!
//! Notes start from the book's words. A book with a follow-along map already
//! has them; any other chapter is transcribed on this server by the
//! follow-along add-on's speech recognizer. Writing the notes needs a language
//! model, which the owner names here: Anthropic, or any OpenAI-compatible
//! endpoint, including one running on the owner's own network. With no model
//! set up, generation stops at the transcript, and an agent can still read it
//! up to the listener's position and write its own recap.
//!
//! The text leaves the server only for the model the owner chose, and only
//! when an administrator starts a run or the owner schedules one.

use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod overview;
pub(crate) mod schedule;

const SETTINGS_DOCUMENT: &str = "chapter-notes-settings";
const NOTES_DOCUMENT_PREFIX: &str = "chapter-notes:";
const EXPERIMENT_OFF: &str = "Chapter notes are not turned on for this server.";

/// Speech recognition runs on windows this long, so a long chapter shows
/// progress and never holds an hour of audio in the recognizer at once.
const TRANSCRIPTION_WINDOW_SECONDS: f64 = 10.0 * 60.0;

/// Far more than any chapter needs, and well inside every current model's
/// context. A longer chapter is cut and its note says so.
const MAX_CHAPTER_CHARACTERS: usize = 600_000;

/// Summaries of the chapters just before, so names and threads carry over
/// without resending the whole book with every chapter.
const PRIOR_SUMMARIES: usize = 3;

const ANTHROPIC_API: &str = "https://api.anthropic.com/v1/messages";
pub(crate) const DEFAULT_ANTHROPIC_MODEL: &str = "claude-opus-5-5";

static GENERATIONS: LazyLock<Mutex<HashMap<String, Generation>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// One book at a time: transcription is the heaviest thing a home server
/// does, and a model provider's rate limit is per key.
static RUN_PERMIT: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(1));

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProviderKind {
    Anthropic,
    OpenAiCompatible,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Provider {
    kind: ProviderKind,
    model: String,
    /// Required for an OpenAI-compatible endpoint, such as
    /// `http://192.168.1.20:11434/v1` for Ollama. Unused for Anthropic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    /// Never sent back to a client once saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    api_key: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSettings {
    #[serde(default)]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<Provider>,
}

async fn load_settings(state: &AppState) -> StoredSettings {
    state
        .database
        .read(|db| read_document(db, SETTINGS_DOCUMENT))
        .await
        .ok()
        .flatten()
        .and_then(|payload| serde_json::from_str(&payload).ok())
        .unwrap_or_default()
}

async fn save_settings(state: &AppState, settings: &StoredSettings) -> Result<(), ApiError> {
    let payload = serde_json::to_string(settings)
        .map_err(|_| ApiError::internal("Cannot save the chapter notes settings."))?;
    state
        .database
        .transaction(move |db| write_document(db, SETTINGS_DOCUMENT, &payload))
        .await
}

pub(crate) async fn experiment_enabled(state: &AppState) -> bool {
    load_settings(state).await.enabled
}

/// Guards every per-book route. The app hides chapter notes on this 404, as
/// it does for a server that predates them.
pub(crate) async fn require_experiment(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    if experiment_enabled(&state).await {
        next.run(request).await
    } else {
        ApiError::not_found(EXPERIMENT_OFF).into_response()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderSummary {
    kind: ProviderKind,
    model: String,
    base_url: Option<String>,
    has_api_key: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterNotesStatus {
    enabled: bool,
    /// Administrators only: which model writes the notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<ProviderSummary>,
    /// Whether this server can transcribe a chapter without an e-book.
    transcription_available: bool,
    can_generate: bool,
}

async fn status_for(state: &AppState, auth: &AuthUser) -> ChapterNotesStatus {
    let settings = load_settings(state).await;
    let admin = auth.is_admin || auth.is_owner;
    ChapterNotesStatus {
        enabled: settings.enabled,
        provider: settings
            .provider
            .filter(|_| admin)
            .map(|provider| ProviderSummary {
                kind: provider.kind,
                model: provider.model,
                base_url: provider.base_url,
                has_api_key: provider.api_key.is_some(),
            }),
        transcription_available: settings.enabled && transcription_tools(state).await.is_some(),
        can_generate: settings.enabled && admin,
    }
}

pub(crate) async fn chapter_notes_experiment(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Json<ChapterNotesStatus> {
    Json(status_for(&state, &auth).await)
}

pub(crate) async fn set_chapter_notes_enabled(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<ExperimentalFeatureEnabled>,
) -> Result<Json<ChapterNotesStatus>, ApiError> {
    require_owner(&auth)?;
    let mut settings = load_settings(&state).await;
    settings.enabled = input.enabled;
    save_settings(&state, &settings).await?;
    if !input.enabled {
        // Work in flight stops at its next chapter. Saved notes are kept for
        // when the experiment comes back.
        for generation in GENERATIONS.lock().await.values() {
            generation.cancel.store(true, Ordering::Relaxed);
        }
    }
    Ok(Json(status_for(&state, &auth).await))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ProviderInput {
    kind: ProviderKind,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    /// Left out keeps the saved key; an empty string removes it.
    #[serde(default)]
    api_key: Option<String>,
}

pub(crate) async fn set_chapter_notes_provider(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<ProviderInput>,
) -> Result<Json<ChapterNotesStatus>, ApiError> {
    require_owner(&auth)?;
    let mut settings = load_settings(&state).await;
    if !settings.enabled {
        return Err(ApiError::not_found(EXPERIMENT_OFF));
    }
    let previous = settings
        .provider
        .take()
        .filter(|provider| provider.kind == input.kind);
    let model = input
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_string);
    let model = match (input.kind, model) {
        (_, Some(model)) => model,
        (ProviderKind::Anthropic, None) => DEFAULT_ANTHROPIC_MODEL.to_string(),
        (ProviderKind::OpenAiCompatible, None) => {
            return Err(ApiError::bad_request("Name the model to use."));
        }
    };
    if model.chars().count() > 200 || model.chars().any(char::is_control) {
        return Err(ApiError::bad_request("That model name is not valid."));
    }
    let base_url = match input.kind {
        ProviderKind::Anthropic => None,
        ProviderKind::OpenAiCompatible => {
            let raw = input
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .ok_or_else(|| ApiError::bad_request("Give the endpoint's address."))?;
            let parsed = reqwest::Url::parse(raw)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
                .ok_or_else(|| {
                    ApiError::bad_request("The endpoint must be an http:// or https:// address.")
                })?;
            Some(parsed.as_str().trim_end_matches('/').to_string())
        }
    };
    let api_key = match input.api_key.as_deref().map(str::trim) {
        Some("") => None,
        Some(key) => {
            if key.chars().any(char::is_control) || key.len() > 1_000 {
                return Err(ApiError::bad_request("That API key is not valid."));
            }
            Some(key.to_string())
        }
        None => {
            // A saved key goes only to the server it was entered for. A new
            // path on the same origin keeps it; a new scheme, host or port
            // needs the key entered again.
            let origin = |url: Option<&str>| {
                url.and_then(|url| reqwest::Url::parse(url).ok())
                    .map(|url| url.origin())
            };
            match previous {
                Some(provider)
                    if provider.api_key.is_some()
                        && origin(provider.base_url.as_deref()) != origin(base_url.as_deref()) =>
                {
                    return Err(ApiError::bad_request(
                        "Enter the API key again when changing the endpoint's address. The previous endpoint's key is not sent to a new address.",
                    ));
                }
                previous => previous.and_then(|provider| provider.api_key),
            }
        }
    };
    if input.kind == ProviderKind::Anthropic && api_key.is_none() {
        return Err(ApiError::bad_request("Paste an Anthropic API key."));
    }
    settings.provider = Some(Provider {
        kind: input.kind,
        model,
        base_url,
        api_key,
    });
    save_settings(&state, &settings).await?;
    Ok(Json(status_for(&state, &auth).await))
}

pub(crate) async fn remove_chapter_notes_provider(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<ChapterNotesStatus>, ApiError> {
    require_owner(&auth)?;
    let mut settings = load_settings(&state).await;
    settings.provider = None;
    save_settings(&state, &settings).await?;
    Ok(Json(status_for(&state, &auth).await))
}

// ---------------------------------------------------------------------------
// Stored notes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TextSource {
    /// The book's own text, through its follow-along map.
    Ebook,
    Transcript,
}

/// What a word or name means at two points of its chapter, so a listener who
/// looks it up is told no more than they have heard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DictionaryEntry {
    name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    person: bool,
    /// Safe where the word first comes up in the chapter; empty when nothing is.
    #[serde(default, deserialize_with = "null_as_default")]
    intro: String,
    /// Everything known of it once the chapter is over.
    #[serde(default, deserialize_with = "null_as_default")]
    known: String,
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChapterNote {
    pub(crate) index: usize,
    pub(crate) title: String,
    pub(crate) start_seconds: f64,
    pub(crate) end_seconds: Option<f64>,
    pub(crate) source: TextSource,
    pub(crate) characters_of_text: usize,
    /// Of the text the notes were written from, so a rerun skips chapters
    /// whose words have not changed.
    #[serde(default, skip_serializing)]
    text_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) synopsis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) people: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) terms: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dictionary: Vec<DictionaryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) text_truncated: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookNotes {
    pub(crate) chapters: Vec<ChapterNote>,
    #[serde(default)]
    pub(crate) updated_at: String,
}

/// The text_hash is kept in storage but not shown to clients, so storage
/// goes through this rather than `BookNotes`' own serialization.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredNote {
    #[serde(flatten)]
    note: ChapterNote,
    #[serde(default)]
    stored_text_hash: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredBookNotes {
    chapters: Vec<StoredNote>,
    #[serde(default)]
    updated_at: String,
}

fn notes_document(book_id: &str) -> String {
    format!("{NOTES_DOCUMENT_PREFIX}{book_id}")
}

pub(crate) async fn load_notes(database: &Database, book_id: &str) -> Option<BookNotes> {
    read_saved_notes(database, book_id).await.ok().flatten()
}

async fn read_saved_notes(
    database: &Database,
    book_id: &str,
) -> Result<Option<BookNotes>, ApiError> {
    let name = notes_document(book_id);
    let Some(payload) = database.read(move |db| read_document(db, &name)).await? else {
        return Ok(None);
    };
    let stored: StoredBookNotes = serde_json::from_str(&payload)
        .map_err(|_| ApiError::internal("Could not read saved chapter notes."))?;
    Ok(Some(BookNotes {
        chapters: stored
            .chapters
            .into_iter()
            .map(|stored| ChapterNote {
                text_hash: stored.stored_text_hash,
                ..stored.note
            })
            .collect(),
        updated_at: stored.updated_at,
    }))
}

async fn save_notes(state: &AppState, book_id: &str, notes: &BookNotes) -> Result<(), ApiError> {
    let stored = StoredBookNotes {
        chapters: notes
            .chapters
            .iter()
            .cloned()
            .map(|note| StoredNote {
                stored_text_hash: note.text_hash.clone(),
                note,
            })
            .collect(),
        updated_at: notes.updated_at.clone(),
    };
    let payload = serde_json::to_string(&stored)
        .map_err(|_| ApiError::internal("Cannot save chapter notes."))?;
    let name = notes_document(book_id);
    state
        .database
        .transaction(move |db| write_document(db, &name, &payload))
        .await
}

async fn delete_notes(state: &AppState, book_id: &str) -> Result<(), ApiError> {
    let name = notes_document(book_id);
    state
        .database
        .transaction(move |db| delete_document(db, &name))
        .await?;
    let directory = transcripts_dir(state).join(transcript_dir_name(book_id));
    match fs::remove_dir_all(&directory).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(ApiError::internal(format!(
            "Could not remove saved transcripts: {error}"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Transcripts
// ---------------------------------------------------------------------------

/// A stretch of recognized speech, on the book's timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranscriptSpan {
    pub(crate) start_seconds: f64,
    pub(crate) end_seconds: f64,
    pub(crate) text: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedTranscript {
    start_seconds: f64,
    end_seconds: f64,
    spans: Vec<TranscriptSpan>,
}

fn transcripts_dir(state: &AppState) -> PathBuf {
    state.database_path.with_file_name("chapter-transcripts")
}

/// Book ids are already path-safe, but they come from a URL.
fn transcript_dir_name(book_id: &str) -> String {
    hex_digest(Sha256::digest(book_id.as_bytes()))
}

fn transcript_path(state: &AppState, book_id: &str, index: usize) -> PathBuf {
    transcripts_dir(state)
        .join(transcript_dir_name(book_id))
        .join(format!("{index}.json"))
}

async fn read_transcript(path: &FsPath) -> Option<SavedTranscript> {
    serde_json::from_slice(&fs::read(path).await.ok()?).ok()
}

/// A book's saved transcripts, in book order, for the chapters that start
/// before `heard_through`. Empty when the book was never transcribed.
pub(crate) async fn transcript_spans(
    state: &AppState,
    book_id: &str,
    heard_through: f64,
) -> Vec<TranscriptSpan> {
    let Some(notes) = load_notes(&state.database, book_id).await else {
        return Vec::new();
    };
    let mut spans = Vec::new();
    for note in notes
        .chapters
        .iter()
        .filter(|note| note.source == TextSource::Transcript && note.start_seconds < heard_through)
    {
        if let Some(saved) = read_transcript(&transcript_path(state, book_id, note.index)).await {
            spans.extend(saved.spans);
        }
    }
    spans.sort_by(|left, right| left.start_seconds.total_cmp(&right.start_seconds));
    spans
}

struct TranscriptionTools {
    runtime: updates::SyncAddonRuntime,
    ffmpeg: PathBuf,
}

async fn transcription_tools(state: &AppState) -> Option<TranscriptionTools> {
    let runtime = state
        .update_manager
        .sync_addon_runtime(&state.alignment_config)
        .await?;
    let ffmpeg = runtime.ffmpeg_path.clone().or_else(|| {
        state
            .faststart_tools
            .as_ref()
            .map(|tools| tools.ffmpeg.clone())
    })?;
    Some(TranscriptionTools { runtime, ffmpeg })
}

/// One piece of a chapter's audio inside one file.
#[derive(Debug, Clone, PartialEq)]
struct AudioPiece {
    path: PathBuf,
    /// Within the file.
    start_seconds: f64,
    end_seconds: f64,
    /// Where `start_seconds` falls on the book's timeline.
    book_offset: f64,
}

/// The audio a stretch of the book's timeline covers, cut into windows the
/// recognizer handles comfortably. A chapter may run across files.
fn audio_pieces(
    tracks: &[(PathBuf, f64)],
    start_seconds: f64,
    end_seconds: f64,
    window_seconds: f64,
) -> Vec<AudioPiece> {
    let mut pieces = Vec::new();
    let mut track_start = 0.0;
    for (path, duration) in tracks {
        let track_end = track_start + duration;
        let from = start_seconds.max(track_start);
        let to = end_seconds.min(track_end);
        let mut cursor = from;
        while to - cursor > 0.5 {
            let window_end = (cursor + window_seconds).min(to);
            pieces.push(AudioPiece {
                path: path.clone(),
                start_seconds: cursor - track_start,
                end_seconds: window_end - track_start,
                book_offset: cursor,
            });
            cursor = window_end;
        }
        track_start = track_end;
    }
    pieces
}

/// Recognized sentences, or segments when the recognizer gave none, with
/// times moved onto the book's timeline.
fn transcript_spans_from_timeline(
    entries: &[alignment::TimelineEntry],
    book_offset: f64,
) -> Vec<TranscriptSpan> {
    fn collect<'a>(
        entries: &'a [alignment::TimelineEntry],
        kind: &str,
        out: &mut Vec<&'a alignment::TimelineEntry>,
    ) {
        for entry in entries {
            if entry.kind == kind {
                out.push(entry);
            } else if let Some(children) = &entry.timeline {
                collect(children, kind, out);
            }
        }
    }
    let mut found = Vec::new();
    for kind in ["sentence", "segment"] {
        collect(entries, kind, &mut found);
        if !found.is_empty() {
            break;
        }
    }
    if found.is_empty() {
        // A bare word list: one span holding all of it.
        let words = alignment::recognized_words(entries);
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return Vec::new();
        };
        let mut all = Vec::new();
        collect(entries, "word", &mut all);
        let text = all
            .iter()
            .map(|word| word.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        return vec![TranscriptSpan {
            start_seconds: book_offset + first.start_time,
            end_seconds: book_offset + last.end_time,
            text,
        }];
    }
    found
        .into_iter()
        .filter_map(|entry| {
            let text = entry.text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!text.is_empty()).then_some(TranscriptSpan {
                start_seconds: book_offset + entry.start_time,
                end_seconds: book_offset + entry.end_time,
                text,
            })
        })
        .collect()
}

fn recognizer_model(language: Option<&str>) -> (&'static str, Option<String>) {
    let code = language
        .map(sync_report::two_letter_language)
        .filter(|value| !value.is_empty());
    // A step up from the tiny model alignment anchors with: these words are
    // read, not only matched.
    if code.as_deref() == Some("en") {
        ("base.en", code)
    } else {
        ("base", code)
    }
}

async fn transcribe_piece(
    tools: &TranscriptionTools,
    temp_dir: &FsPath,
    piece: &AudioPiece,
    number: usize,
    model: &str,
    language: Option<&str>,
) -> anyhow::Result<Vec<TranscriptSpan>> {
    let audio = temp_dir.join(format!("piece-{number}.wav"));
    sync::extract_alignment_audio(
        &tools.ffmpeg,
        &piece.path,
        &audio,
        piece.start_seconds,
        piece.end_seconds,
    )
    .await?;
    let output = temp_dir.join(format!("piece-{number}.json"));
    let mut args: Vec<std::ffi::OsString> = vec![
        "transcribe".into(),
        audio.as_os_str().into(),
        output.as_os_str().into(),
        "--engine=whisper".into(),
        format!("--whisper.model={model}").into(),
    ];
    if let Some(language) = language {
        args.push(format!("--language={language}").into());
    }
    sync::run_alignment_cli(
        &tools.runtime.cli_path,
        &tools.runtime.cli_args,
        Some(&tools.ffmpeg),
        &args,
        "Speech recognition",
    )
    .await?;
    let timeline = sync::read_cli_output(&output, "Speech recognition").await?;
    let _ = fs::remove_file(&audio).await;
    let _ = fs::remove_file(&output).await;
    Ok(transcript_spans_from_timeline(
        &alignment::parse_timeline(&timeline)?,
        piece.book_offset,
    ))
}

// ---------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GenerationStatus {
    state: &'static str,
    step: String,
    completed: usize,
    total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

struct Generation {
    status: GenerationStatus,
    cancel: Arc<AtomicBool>,
    /// Held by the run until it has stopped writing.
    running: Arc<tokio::sync::Mutex<()>>,
    /// Set once the run has its turn, so a removal knows whether to wait.
    started: Arc<AtomicBool>,
}

async fn set_status(book_id: &str, change: impl FnOnce(&mut GenerationStatus)) {
    if let Some(generation) = GENERATIONS.lock().await.get_mut(book_id) {
        change(&mut generation.status);
    }
}

/// A chapter as generation sees it: where it is, and its words once found.
struct ChapterPlan {
    index: usize,
    title: String,
    start_seconds: f64,
    end_seconds: Option<f64>,
    ebook_text: Option<String>,
}

fn chapter_plans(book: &Book, map: Option<&alignment::SyncMap>) -> Vec<ChapterPlan> {
    let mut plans: Vec<ChapterPlan> = if book.chapters.is_empty() {
        vec![ChapterPlan {
            index: 0,
            title: book.title.clone(),
            start_seconds: 0.0,
            end_seconds: book.duration_seconds,
            ebook_text: None,
        }]
    } else {
        book.chapters
            .iter()
            .enumerate()
            .map(|(index, chapter)| ChapterPlan {
                index,
                title: chapter.title.clone(),
                start_seconds: chapter.start_seconds,
                end_seconds: agent::chapter_end(book, index),
                ebook_text: None,
            })
            .collect()
    };
    if let Some(map) = map {
        let mut fragments: Vec<&alignment::SyncFragment> = map.fragments.iter().collect();
        fragments.sort_by(|left, right| left.start_seconds.total_cmp(&right.start_seconds));
        for chapter in agent::group_heard_text(book, &fragments, f64::INFINITY) {
            if let Some(plan) = plans.iter_mut().find(|plan| plan.index == chapter.index)
                && !chapter.text.trim().is_empty()
            {
                plan.ebook_text = Some(chapter.text);
            }
        }
    }
    plans
}

fn text_hash(text: &str) -> String {
    hex_digest(Sha256::digest(text.as_bytes()))
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum GenerationMode {
    Missing,
    Regenerate,
    #[serde(skip)]
    Refresh,
    #[serde(skip)]
    Scheduled,
}

async fn run_generation(
    state: AppState,
    book_id: String,
    cancel: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    _running: tokio::sync::OwnedMutexGuard<()>,
    mode: GenerationMode,
) {
    let _permit = RUN_PERMIT.acquire().await;
    started.store(true, Ordering::SeqCst);
    let outcome = generate(&state, &book_id, &cancel, mode).await;
    let mut generations = GENERATIONS.lock().await;
    // The entry may since belong to a newer run, after a removal.
    let Some(generation) = generations
        .get_mut(&book_id)
        .filter(|generation| Arc::ptr_eq(&generation.cancel, &cancel))
    else {
        return;
    };
    match outcome {
        Ok(Some(message)) => {
            generation.status.state = "partial";
            generation.status.error = Some(message);
        }
        Ok(None) | Err(GenerateError::Stopped) => {
            generations.remove(&book_id);
        }
        Err(GenerateError::Failed(message)) => {
            generation.status.state = "failed";
            generation.status.error = Some(message);
        }
    }
}

enum GenerateError {
    Stopped,
    Failed(String),
}

impl From<ApiError> for GenerateError {
    fn from(error: ApiError) -> Self {
        GenerateError::Failed(error.message)
    }
}

async fn generate(
    state: &AppState,
    book_id: &str,
    cancel: &AtomicBool,
    mode: GenerationMode,
) -> Result<Option<String>, GenerateError> {
    let stop_check = || {
        if cancel.load(Ordering::Relaxed) {
            Err(GenerateError::Stopped)
        } else {
            Ok(())
        }
    };
    stop_check()?;
    let settings = load_settings(state).await;
    if !settings.enabled || (mode == GenerationMode::Scheduled && settings.provider.is_none()) {
        return Err(GenerateError::Stopped);
    }
    let provider = settings.provider;
    let (book, sync_path, tracks) = {
        let library = state.library.read().await;
        let book = library.book(book_id)?.clone();
        let sync_path = library.sync_paths.get(book_id).cloned();
        let tracks = book
            .tracks
            .iter()
            .map(|track| {
                let path = library.track_paths.get(&track.id).cloned()?;
                Some((path, track.duration_seconds?))
            })
            .collect::<Option<Vec<_>>>();
        (book, sync_path, tracks)
    };
    let map = match sync_path {
        Some(path) => sync_report::read_sync_map(path)
            .await
            .ok()
            .filter(alignment::SyncMap::is_sentence_precise),
        None => None,
    };
    let plans = chapter_plans(&book, map.as_ref());
    // One client for the whole run, so chapters reuse the connection.
    let client = http_client_builder()
        .timeout(Duration::from_secs(10 * 60))
        .build()
        .map_err(|_| {
            GenerateError::Failed("Could not prepare a connection to the model provider.".into())
        })?;
    let mut notes = read_saved_notes(&state.database, book_id)
        .await?
        .unwrap_or_default();
    // Notes for chapters the book no longer has would mislead.
    notes.chapters.retain(|note| {
        plans.iter().any(|plan| {
            plan.index == note.index
                && plan.title == note.title
                && plan.start_seconds == note.start_seconds
        })
    });

    // Keep saved summaries even if the provider or source text changed.
    let preserved: std::collections::HashSet<_> = notes
        .chapters
        .iter()
        .filter(|note| {
            note.summary.is_some()
                && (matches!(mode, GenerationMode::Scheduled | GenerationMode::Missing)
                    || provider.is_none())
        })
        .map(|note| note.index)
        .collect();
    let needs_transcript = plans
        .iter()
        .any(|plan| plan.ebook_text.is_none() && !preserved.contains(&plan.index));
    let tools = if needs_transcript {
        transcription_tools(state).await
    } else {
        None
    };
    if needs_transcript && tools.is_none() && plans.iter().all(|plan| plan.ebook_text.is_none()) {
        return Err(GenerateError::Failed(
            "This book has no follow-along map, and transcribing it needs the follow-along add-on. An owner can install it under Administration → Experiments.".into(),
        ));
    }
    let tracks = tracks.unwrap_or_default();
    let (model, language) = recognizer_model(
        sync_report::language_override(state, book_id)
            .await
            .as_deref()
            .or(book.metadata.language.as_deref()),
    );
    let temp_dir = tempfile::tempdir().map_err(|error| {
        GenerateError::Failed(format!("Could not create a work folder: {error}"))
    })?;
    let total = plans.len();
    let mut skipped = 0;
    let mut first_failure = String::new();
    let mut prior_summaries: Vec<(String, String)> = Vec::new();

    for (position, plan) in plans.iter().enumerate() {
        stop_check()?;
        if position > 0 {
            let previous = &plans[position - 1];
            if let Some(summary) = notes
                .chapters
                .iter()
                .find(|note| note.index == previous.index)
                .and_then(|note| note.summary.clone())
            {
                prior_summaries.push((previous.title.clone(), summary));
                if prior_summaries.len() > PRIOR_SUMMARIES {
                    prior_summaries.remove(0);
                }
            }
        }
        if preserved.contains(&plan.index) {
            set_status(book_id, |status| status.completed = position + 1).await;
            continue;
        }
        let label = format!("Chapter {} of {total}: {}", position + 1, plan.title);
        let (text, source) = match &plan.ebook_text {
            Some(text) => (text.clone(), TextSource::Ebook),
            None => {
                let Some(tools) = &tools else {
                    continue;
                };
                let Some(end) = plan.end_seconds else {
                    continue;
                };
                let path = transcript_path(state, book_id, plan.index);
                let saved = read_transcript(&path).await.filter(|saved| {
                    saved.start_seconds == plan.start_seconds && saved.end_seconds == end
                });
                let spans = match saved {
                    Some(saved) => saved.spans,
                    None => {
                        let pieces = audio_pieces(
                            &tracks,
                            plan.start_seconds,
                            end,
                            TRANSCRIPTION_WINDOW_SECONDS,
                        );
                        let mut spans = Vec::new();
                        for (number, piece) in pieces.iter().enumerate() {
                            stop_check()?;
                            set_status(book_id, |status| {
                                status.step = if pieces.len() > 1 {
                                    format!(
                                        "Transcribing {label} (part {} of {})",
                                        number + 1,
                                        pieces.len()
                                    )
                                } else {
                                    format!("Transcribing {label}")
                                };
                            })
                            .await;
                            spans.extend(
                                transcribe_piece(
                                    tools,
                                    temp_dir.path(),
                                    piece,
                                    number,
                                    model,
                                    language.as_deref(),
                                )
                                .await
                                .map_err(|error| {
                                    GenerateError::Failed(format!(
                                        "Could not transcribe {}: {error}",
                                        plan.title
                                    ))
                                })?,
                            );
                        }
                        let saved = SavedTranscript {
                            start_seconds: plan.start_seconds,
                            end_seconds: end,
                            spans,
                        };
                        // Written before the notes that rely on it, so a
                        // saved note never points at a torn transcript.
                        write_json_atomic(&path, &saved).await?;
                        saved.spans
                    }
                };
                let text = spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                (text, TextSource::Transcript)
            }
        };
        if text.trim().is_empty() {
            continue;
        }
        let hash = text_hash(&text);
        let existing = notes
            .chapters
            .iter()
            .position(|note| note.index == plan.index);
        let up_to_date = existing.is_some_and(|at| {
            let note = &notes.chapters[at];
            note.text_hash == hash
                && match &provider {
                    None => true,
                    Some(provider) => {
                        note.summary.is_some()
                            && note.model.as_deref() == Some(provider.model.as_str())
                    }
                }
        });
        if !up_to_date || mode == GenerationMode::Regenerate {
            let mut note = ChapterNote {
                index: plan.index,
                title: plan.title.clone(),
                start_seconds: plan.start_seconds,
                end_seconds: plan.end_seconds,
                source,
                characters_of_text: text.chars().count(),
                text_hash: hash,
                synopsis: None,
                summary: None,
                people: Vec::new(),
                terms: Vec::new(),
                dictionary: Vec::new(),
                model: None,
                text_truncated: false,
            };
            if let Some(provider) = &provider {
                stop_check()?;
                set_status(book_id, |status| {
                    status.step = format!("Writing notes for {label}")
                })
                .await;
                let (chapter_text, truncated) = head_characters(&text, MAX_CHAPTER_CHARACTERS);
                let earlier = earlier_definitions(&notes.chapters, plan, chapter_text);
                let mut request = NoteRequest {
                    book_title: &book.title,
                    author: book.author.as_deref(),
                    chapter_title: &plan.title,
                    chapter_number: position + 1,
                    chapter_count: total,
                    source,
                    text: chapter_text,
                    prior: &prior_summaries,
                    earlier: &earlier,
                    retry: false,
                    dictionary: true,
                };
                let mut result = write_note(&client, provider, &request).await;
                if matches!(result, Err(NoteError::Invalid(_))) {
                    stop_check()?;
                    set_status(book_id, |status| {
                        status.step = format!("Retrying notes for {label}")
                    })
                    .await;
                    request.prior = &[];
                    request.retry = true;
                    // The dictionary is the longest part, and the one a
                    // chapter's note can do without.
                    request.dictionary = result != Err(TRUNCATED);
                    result = write_note(&client, provider, &request).await;
                }
                let written = match result {
                    Ok(written) => written,
                    Err(NoteError::Provider(message)) => {
                        return Err(GenerateError::Failed(message));
                    }
                    Err(NoteError::Invalid(reason) | NoteError::Refused(reason)) => {
                        if skipped == 0 {
                            first_failure = format!("Chapter {}: {reason}", position + 1);
                        }
                        skipped += 1;
                        continue;
                    }
                };
                note.synopsis = Some(written.synopsis);
                note.summary = Some(written.summary);
                note.people = written.people;
                note.terms = written.terms;
                note.dictionary = written.dictionary;
                note.model = Some(provider.model.clone());
                note.text_truncated = truncated;
            }
            match existing {
                Some(at) => notes.chapters[at] = note,
                None => notes.chapters.push(note),
            }
            notes.chapters.sort_by_key(|note| note.index);
            notes.updated_at = rfc3339_utc(unix_now_seconds());
            // Saved chapter by chapter, so a restart or a failure keeps what
            // was already paid for.
            save_notes(state, book_id, &notes).await?;
        }
        set_status(book_id, |status| status.completed = position + 1).await;
    }
    if skipped > 0 {
        if skipped > 1 {
            first_failure.push_str(&format!(" Skipped {skipped} chapters in total."));
        }
        return Ok(Some(first_failure));
    }
    Ok(None)
}

fn head_characters(text: &str, max: usize) -> (&str, bool) {
    match text.char_indices().nth(max) {
        Some((offset, _)) => (&text[..offset], true),
        None => (text, false),
    }
}

// ---------------------------------------------------------------------------
// Writing a note
// ---------------------------------------------------------------------------

struct NoteRequest<'a> {
    book_title: &'a str,
    author: Option<&'a str>,
    chapter_title: &'a str,
    chapter_number: usize,
    chapter_count: usize,
    source: TextSource,
    text: &'a str,
    prior: &'a [(String, String)],
    /// What earlier chapters' notes say about the words in this one.
    earlier: &'a [(String, String)],
    retry: bool,
    /// Whether to ask for the dictionary.
    dictionary: bool,
}

const MAX_EARLIER_DEFINITION_BYTES: usize = 12 * 1024;

/// Lowercase words with a space around each, so a name is only found whole.
fn spaced_words(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len() + 2);
    spaced.push(' ');
    for word in text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        spaced.extend(word.chars().flat_map(char::to_lowercase));
        spaced.push(' ');
    }
    spaced
}

/// The latest meaning that chapters before this one gave each name in its
/// text, the most recent chapters' first. A person is also found by any one of
/// their names.
fn earlier_definitions(
    chapters: &[ChapterNote],
    plan: &ChapterPlan,
    text: &str,
) -> Vec<(String, String)> {
    let mut before: Vec<&ChapterNote> = chapters
        .iter()
        .filter(|note| note.index < plan.index && note.start_seconds < plan.start_seconds)
        .collect();
    before.sort_by_key(|note| std::cmp::Reverse(note.index));
    if before.iter().all(|note| note.dictionary.is_empty()) {
        return Vec::new();
    }
    let words = spaced_words(text);
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0;
    let mut found = Vec::new();
    for entry in before.iter().flat_map(|note| &note.dictionary) {
        let name = spaced_words(&entry.name);
        if entry.known.is_empty() || name.trim().is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        let mentioned = words.contains(&name)
            || words.contains(&format!("{}s ", name.trim_end()))
            // Scripts that put no spaces between words.
            || (!entry.name.is_ascii() && text.contains(&entry.name))
            || (entry.person
                && name
                    .split_whitespace()
                    .filter(|part| part.chars().count() > 2)
                    .any(|part| words.contains(&format!(" {part} "))));
        let size = entry.name.len() + entry.known.len();
        if mentioned && bytes + size <= MAX_EARLIER_DEFINITION_BYTES {
            bytes += size;
            found.push((entry.name.clone(), entry.known.clone()));
        }
    }
    found
}

#[derive(Debug, Deserialize, PartialEq)]
struct WrittenNote {
    synopsis: String,
    summary: String,
    #[serde(default)]
    people: Vec<String>,
    #[serde(default)]
    terms: Vec<String>,
    /// Read leniently: a model that gets this part wrong still wrote a note.
    #[serde(default, deserialize_with = "dictionary_entries")]
    dictionary: Vec<DictionaryEntry>,
}

const MAX_DICTIONARY_ENTRIES: usize = 25;
const MAX_DEFINITION_BYTES: usize = 4096;

fn dictionary_entries<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<DictionaryEntry>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| DictionaryEntry::deserialize(item).ok())
        .map(|entry| DictionaryEntry {
            name: entry.name.trim().to_string(),
            person: entry.person,
            intro: entry.intro.trim().to_string(),
            known: entry.known.trim().to_string(),
        })
        .filter(|entry| {
            !entry.name.is_empty()
                && !(entry.intro.is_empty() && entry.known.is_empty())
                && [&entry.name, &entry.intro, &entry.known]
                    .iter()
                    .all(|text| text.len() <= MAX_DEFINITION_BYTES)
        })
        .take(MAX_DICTIONARY_ENTRIES)
        .collect())
}

const NOTE_INSTRUCTIONS: &str = "You write chapter notes for someone listening to an audiobook. They read them to remember where they are, or to decide whether to revisit a chapter, so accuracy matters more than style.

Write five things about the chapter you are given:
- synopsis: one or two sentences a listener could read before hearing the chapter without anything being spoiled. Say what the chapter sets up or who it follows. Never reveal outcomes, deaths, twists, reveals, or how a conflict resolves.
- summary: a full account of what happens in the chapter, in the order it happens, in one to three paragraphs. Spoilers for this chapter are expected here, but say nothing about later chapters.
- people: the characters who appear or matter in this chapter, each as \"Name: who they are and what they do here\".
- terms: places, objects, organizations, or invented words the chapter introduces or relies on, each as \"Term: what it is\". Leave it empty when there are none.
- dictionary: up to 25 names and invented words from this chapter that someone might look up while listening, people included. Leave out ordinary words. Spell each the way the chapter does, and the same way every time. For each give:
  - name: the word or name alone. Never put another name for it here if the link between the two is a secret or a discovery.
  - person: true for a character, false for anything else.
  - intro: one sentence for a listener at the word's first mention in this chapter. Use only what earlier chapters told and what is plain at that mention. Nothing that happens or comes out later in this chapter, not even as a hint. Leave it empty if nothing can be said safely.
  - known: one to three sentences for a listener who has just finished this chapter: what the word means or who the person is, given everything told so far. It replaces the word's earlier definition, so when one is given, keep what still holds and add what this chapter tells.

Front and back matter, such as credits, a dedication, or acknowledgements, gets a one-line synopsis and summary saying what it is, and empty lists.

Use only what the chapter text and the earlier summaries and definitions say; do not draw on outside knowledge of the book, which could spoil later chapters.";

const TRANSCRIPT_CAVEAT: &str = "The chapter text is an automatic transcript of the narration, so it has no paragraphing and may misspell names. Spell each name the way the earlier summaries do, or else the most plausible way.";

fn note_prompt(request: &NoteRequest<'_>) -> String {
    let mut prompt = format!(
        "Book: {}{}\nChapter {} of {}: {}\n",
        request.book_title,
        request
            .author
            .map(|author| format!(" by {author}"))
            .unwrap_or_default(),
        request.chapter_number,
        request.chapter_count,
        request.chapter_title,
    );
    if request.source == TextSource::Transcript {
        prompt.push('\n');
        prompt.push_str(TRANSCRIPT_CAVEAT);
        prompt.push('\n');
    }
    if !request.prior.is_empty() {
        prompt.push_str("\n<earlier_summaries>\n");
        for (title, summary) in request.prior {
            prompt.push_str(&format!(
                "<chapter title=\"{title}\">\n{summary}\n</chapter>\n"
            ));
        }
        prompt.push_str("</earlier_summaries>\n");
    }
    if request.dictionary && !request.earlier.is_empty() {
        prompt.push_str("\n<earlier_definitions>\n");
        for (name, known) in request.earlier {
            prompt.push_str(&format!("{name}: {known}\n"));
        }
        prompt.push_str("</earlier_definitions>\n");
    }
    prompt.push_str("\n<chapter_text>\n");
    prompt.push_str(request.text);
    prompt.push_str("\n</chapter_text>\n\nWrite the notes for this chapter as JSON.");
    if request.retry {
        prompt.push_str("\nReturn only one JSON object for the chapter above. Use nonempty strings for synopsis and summary, arrays of strings for people and terms, and an array of objects for dictionary. Use [] for empty lists. Keep the notes concise.");
    }
    if !request.dictionary {
        prompt.push_str("\nSkip the dictionary this time: return [] for it.");
    }
    prompt
}

fn note_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "synopsis": { "type": "string" },
            "summary": { "type": "string" },
            "people": { "type": "array", "items": { "type": "string" } },
            "terms": { "type": "array", "items": { "type": "string" } },
            "dictionary": { "type": "array", "items": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "person": { "type": "boolean" },
                    "intro": { "type": "string" },
                    "known": { "type": "string" },
                },
                "required": ["name", "person", "intro", "known"],
                "additionalProperties": false,
            } },
        },
        "required": ["synopsis", "summary", "people", "terms", "dictionary"],
        "additionalProperties": false,
    })
}

/// Models that take Anthropic's server-side fallback when a safety
/// classifier declines a request; a long novel can trip one by accident.
fn takes_server_fallback(model: &str) -> bool {
    matches!(
        model,
        "claude-fable-5-2"
            | "claude-fable-5-1"
            | "claude-opus-5-5"
            | "claude-opus-5"
            | "claude-sonnet-5-5"
    )
}

fn anthropic_body(model: &str, request: &NoteRequest<'_>) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model,
        "max_tokens": 16_000,
        "system": NOTE_INSTRUCTIONS,
        "messages": [{ "role": "user", "content": note_prompt(request) }],
        "output_config": { "format": { "type": "json_schema", "schema": note_schema() } },
    });
    if takes_server_fallback(model) {
        body["fallbacks"] = "default".into();
    }
    body
}

fn openai_body(model: &str, request: &NoteRequest<'_>) -> serde_json::Value {
    serde_json::json!({
        "model": model,
        "messages": [
            { "role": "system", "content": format!("{NOTE_INSTRUCTIONS}\n\nReply with a JSON object with exactly these keys: synopsis (string), summary (string), people (array of strings), terms (array of strings), dictionary (array of objects with name, person, intro, and known).") },
            { "role": "user", "content": note_prompt(request) },
        ],
        "response_format": { "type": "json_object" },
    })
}

#[derive(Debug, PartialEq)]
enum NoteError {
    Provider(String),
    Invalid(&'static str),
    Refused(&'static str),
}

impl From<String> for NoteError {
    fn from(message: String) -> Self {
        Self::Provider(message)
    }
}

const REFUSAL: NoteError =
    NoteError::Refused("The model declined to write notes for this chapter.");
const TRUNCATED: NoteError = NoteError::Invalid("The model's notes for this chapter were cut off.");

/// The note in a reply, or why there is none, as the administrator should
/// read it.
fn anthropic_note(reply: &serde_json::Value) -> Result<WrittenNote, NoteError> {
    match reply.get("stop_reason").and_then(|reason| reason.as_str()) {
        Some("refusal") => {
            return Err(REFUSAL);
        }
        Some("max_tokens") => {
            return Err(TRUNCATED);
        }
        _ => {}
    }
    let text = reply
        .get("content")
        .and_then(|content| content.as_array())
        .into_iter()
        .flatten()
        .filter(|block| block.get("type").and_then(|kind| kind.as_str()) == Some("text"))
        .filter_map(|block| block.get("text").and_then(|text| text.as_str()))
        .collect::<String>();
    parse_note(&text)
}

fn openai_note(reply: &serde_json::Value) -> Result<WrittenNote, NoteError> {
    let choice = &reply["choices"][0];
    if choice["finish_reason"] == "content_filter"
        || choice["message"]["refusal"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty())
    {
        return Err(REFUSAL);
    }
    if choice["finish_reason"] == "length" {
        return Err(TRUNCATED);
    }
    let text = choice["message"]["content"]
        .as_str()
        .ok_or(NoteError::Invalid("The model's reply had no notes in it."))?;
    parse_note(text)
}

fn parse_note(text: &str) -> Result<WrittenNote, NoteError> {
    // Local models sometimes wrap JSON in a code fence despite being asked not to.
    let trimmed = text.trim();
    let body = trimmed
        .find('{')
        .zip(trimmed.rfind('}'))
        .filter(|(start, end)| start < end)
        .map_or(trimmed, |(start, end)| &trimmed[start..=end]);
    let note: WrittenNote = serde_json::from_str(body)
        .map_err(|_| NoteError::Invalid("The model's reply was not the notes it was asked for."))?;
    if note.synopsis.len() > 16 * 1024
        || note.summary.len() > 128 * 1024
        || note.people.len() > 60
        || note.terms.len() > 60
        || note
            .people
            .iter()
            .chain(&note.terms)
            .any(|item| item.len() > 4096)
    {
        return Err(NoteError::Invalid(
            "The model returned notes exceeding the size limits.",
        ));
    }
    if note.summary.trim().is_empty() {
        return Err(NoteError::Invalid("The model wrote an empty summary."));
    }
    Ok(WrittenNote {
        synopsis: note.synopsis.trim().to_string(),
        summary: note.summary.trim().to_string(),
        people: tidy_list(note.people),
        terms: tidy_list(note.terms),
        dictionary: note.dictionary,
    })
}

fn tidy_list(items: Vec<String>) -> Vec<String> {
    items
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .take(60)
        .collect()
}

fn provider_error(status: reqwest::StatusCode, body: &str) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .and_then(|message| message.as_str())
                .map(str::to_string)
        });
    let lead = match status.as_u16() {
        401 | 403 => "The model provider did not accept the API key.",
        404 => "The model provider does not know that model or address.",
        429 => "The model provider is rate limiting this key. Try again later.",
        code if code >= 500 => "The model provider had a problem. Try again later.",
        _ => "The model provider refused the request.",
    };
    match detail {
        Some(detail) => format!("{lead} ({detail})"),
        None => lead.to_string(),
    }
}

async fn write_note(
    client: &reqwest::Client,
    provider: &Provider,
    request: &NoteRequest<'_>,
) -> Result<WrittenNote, NoteError> {
    type Parse = fn(&serde_json::Value) -> Result<WrittenNote, NoteError>;
    let (http_request, parse): (_, Parse) = match provider.kind {
        ProviderKind::Anthropic => {
            let mut builder = client
                .post(ANTHROPIC_API)
                .header("x-api-key", provider.api_key.as_deref().unwrap_or_default())
                .header("anthropic-version", "2026-10-21")
                .json(&anthropic_body(&provider.model, request));
            if takes_server_fallback(&provider.model) {
                builder = builder.header("anthropic-beta", "server-side-fallback-2026-07-01");
            }
            (builder, anthropic_note)
        }
        ProviderKind::OpenAiCompatible => {
            let base = provider.base_url.as_deref().unwrap_or_default();
            let mut builder = client
                .post(format!("{base}/chat/completions"))
                .json(&openai_body(&provider.model, request));
            if let Some(key) = &provider.api_key {
                builder = builder.bearer_auth(key);
            }
            (builder, openai_note)
        }
    };
    let response = http_request
        .send()
        .await
        .map_err(|_| "Could not reach the model provider.".to_string())?;
    let status = response.status();
    let bytes = provider_response::read(response, 2 * 1024 * 1024)
        .await
        .map_err(|_| "The model provider reply was too large or interrupted.".to_string())?;
    let body = String::from_utf8(bytes)
        .map_err(|_| "The model provider reply was not UTF-8.".to_string())?;
    if !status.is_success() {
        return Err(NoteError::Provider(provider_error(status, &body)));
    }
    let reply: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| NoteError::Invalid("The model provider's reply was not JSON."))?;
    if !reply["error"].is_null() {
        return Err(NoteError::Provider(provider_error(status, &body)));
    }
    parse(&reply)
}

// ---------------------------------------------------------------------------
// Book routes
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookChapterNotes {
    book_id: String,
    chapters: Vec<ChapterNote>,
    updated_at: Option<String>,
    generation: Option<GenerationStatus>,
}

async fn book_notes_response(database: &Database, book_id: &str) -> BookChapterNotes {
    // A successful run clears its status after saving the final chapter.
    // Read status first so a completed run cannot return an older chapter list.
    let generation = GENERATIONS
        .lock()
        .await
        .get(book_id)
        .map(|generation| generation.status.clone());
    let notes = load_notes(database, book_id).await;
    BookChapterNotes {
        book_id: book_id.to_string(),
        updated_at: notes.as_ref().map(|notes| notes.updated_at.clone()),
        chapters: notes.map(|notes| notes.chapters).unwrap_or_default(),
        generation,
    }
}

async fn ensure_book(state: &AppState, auth: &AuthUser, book_id: &str) -> Result<(), ApiError> {
    require_book_access(auth, book_id)?;
    state.library.read().await.book(book_id).map(|_| ())
}

/// Every note, spoilers included: the app keeps unheard chapters hidden
/// until the listener asks to see them.
pub(crate) async fn get_book_chapter_notes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Json<BookChapterNotes>, ApiError> {
    ensure_book(&state, &auth, &book_id).await?;
    Ok(Json(book_notes_response(&state.database, &book_id).await))
}

pub(crate) async fn generate_book_chapter_notes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Json<BookChapterNotes>, ApiError> {
    start_generation(state, auth, book_id, GenerationMode::Refresh).await
}

pub(crate) async fn generate_with_mode(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, mode)): Path<(String, GenerationMode)>,
) -> Result<Json<BookChapterNotes>, ApiError> {
    start_generation(state, auth, book_id, mode).await
}

async fn start_generation(
    state: AppState,
    auth: AuthUser,
    book_id: String,
    mode: GenerationMode,
) -> Result<Json<BookChapterNotes>, ApiError> {
    require_admin(&auth)?;
    ensure_book(&state, &auth, &book_id).await?;
    let total = state
        .library
        .read()
        .await
        .book(&book_id)?
        .chapters
        .len()
        .max(1);
    {
        let mut generations = GENERATIONS.lock().await;
        if generation_active(&generations, &book_id) {
            return Err(ApiError::conflict(
                "Notes for this book are already being made.",
            ));
        }
        queue_generation(&state, &mut generations, book_id.clone(), total, mode);
    }
    Ok(Json(book_notes_response(&state.database, &book_id).await))
}

fn generation_active(generations: &HashMap<String, Generation>, book_id: &str) -> bool {
    generations
        .get(book_id)
        .is_some_and(|generation| generation.status.state == "running")
}

fn queue_generation(
    state: &AppState,
    generations: &mut HashMap<String, Generation>,
    book_id: String,
    total: usize,
    mode: GenerationMode,
) {
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let running = Arc::new(tokio::sync::Mutex::new(()));
    let guard = running
        .clone()
        .try_lock_owned()
        .expect("a new lock is free");
    generations.insert(
        book_id.clone(),
        Generation {
            status: GenerationStatus {
                state: "running",
                step: "Waiting for other books to finish".into(),
                completed: 0,
                total,
                error: None,
            },
            cancel: cancel.clone(),
            running,
            started: started.clone(),
        },
    );
    tokio::spawn(run_generation(
        state.clone(),
        book_id,
        cancel,
        started,
        guard,
        mode,
    ));
}

/// Stops generation and forgets the book's notes and transcripts.
pub(crate) async fn delete_book_chapter_notes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&auth)?;
    ensure_book(&state, &auth, &book_id).await?;
    let removed = GENERATIONS.lock().await.remove(&book_id);
    if let Some(generation) = removed {
        generation.cancel.store(true, Ordering::SeqCst);
        // A run mid-chapter may write once more; wait for it to stop. One
        // still waiting for its turn stops as soon as it gets it.
        if generation.started.load(Ordering::SeqCst) {
            let _stopped = generation.running.lock().await;
        }
    }
    delete_notes(&state, &book_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_generation_shows_the_final_chapter() {
        tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()
            .unwrap()
            .block_on(async {
                let dir = tempfile::tempdir().unwrap();
                let database = Database::open(&dir.path().join("notes.db")).unwrap();
                let book_id = mint_identity_id();
                let mut generations = GENERATIONS.lock().await;
                generations.insert(
                    book_id.clone(),
                    Generation {
                        status: GenerationStatus {
                            state: "running",
                            step: "Writing the final chapter".into(),
                            completed: 0,
                            total: 1,
                            error: None,
                        },
                        cancel: Arc::default(),
                        running: Arc::default(),
                        started: Arc::new(AtomicBool::new(true)),
                    },
                );
                let mut response = std::pin::pin!(book_notes_response(&database, &book_id));

                // Start the response before the final write. With one blocking
                // worker, this query drains any read already queued by it.
                let first_poll =
                    std::future::poll_fn(|cx| std::task::Poll::Ready(response.as_mut().poll(cx)))
                        .await;
                assert!(first_poll.is_pending());
                database.call(|_| Ok(())).await.unwrap();

                let document = notes_document(&book_id);
                let stored = serde_json::json!({
                    "chapters": [{
                        "index": 0,
                        "title": "Final chapter",
                        "startSeconds": 0.0,
                        "endSeconds": 60.0,
                        "source": "ebook",
                        "charactersOfText": 21,
                        "summary": "The end."
                    }]
                });
                database
                    .transaction(move |db| write_document(db, &document, &stored.to_string()))
                    .await
                    .unwrap();
                generations.remove(&book_id);
                drop(generations);

                let response = response.await;
                assert!(response.generation.is_none());
                assert_eq!(response.chapters.len(), 1);
                assert_eq!(response.chapters[0].summary.as_deref(), Some("The end."));
            });
    }

    #[test]
    fn audio_pieces_follow_a_chapter_across_files_in_windows() {
        let tracks = vec![
            (PathBuf::from("a.m4b"), 100.0),
            (PathBuf::from("b.m4b"), 100.0),
        ];
        let pieces = audio_pieces(&tracks, 80.0, 150.0, 30.0);
        let spans: Vec<(&str, f64, f64, f64)> = pieces
            .iter()
            .map(|piece| {
                (
                    piece.path.to_str().unwrap(),
                    piece.start_seconds,
                    piece.end_seconds,
                    piece.book_offset,
                )
            })
            .collect();
        assert_eq!(
            spans,
            vec![
                ("a.m4b", 80.0, 100.0, 80.0),
                ("b.m4b", 0.0, 30.0, 100.0),
                ("b.m4b", 30.0, 50.0, 130.0),
            ]
        );
    }

    #[test]
    fn transcript_spans_prefer_sentences_and_move_onto_the_book_timeline() {
        let timeline = r#"[{"type":"segment","text":"It was late. She ran.","startTime":0,"endTime":4,"timeline":[
            {"type":"sentence","text":"It was late.","startTime":0.5,"endTime":2,"timeline":[]},
            {"type":"sentence","text":" She  ran. ","startTime":2,"endTime":4,"timeline":[]}]}]"#;
        let entries = alignment::parse_timeline(timeline).unwrap();
        assert_eq!(
            transcript_spans_from_timeline(&entries, 600.0),
            vec![
                TranscriptSpan {
                    start_seconds: 600.5,
                    end_seconds: 602.0,
                    text: "It was late.".into()
                },
                TranscriptSpan {
                    start_seconds: 602.0,
                    end_seconds: 604.0,
                    text: "She ran.".into()
                },
            ]
        );
    }

    #[test]
    fn notes_parse_from_fenced_replies_and_refusals_are_reported() {
        let note = parse_note("```json\n{\"synopsis\":\" Setup. \",\"summary\":\"All of it.\",\"people\":[\" Ana: a pilot \",\"\"],\"terms\":[]}\n```").unwrap();
        assert_eq!(
            note,
            WrittenNote {
                synopsis: "Setup.".into(),
                summary: "All of it.".into(),
                people: vec!["Ana: a pilot".into()],
                terms: vec![],
                dictionary: vec![],
            }
        );
        assert!(parse_note("{\"synopsis\":\"x\",\"summary\":\" \"}").is_err());
        let refused = serde_json::json!({ "stop_reason": "refusal", "content": [] });
        assert_eq!(anthropic_note(&refused), Err(REFUSAL));
        assert_eq!(
            openai_note(&serde_json::json!({"choices":[{"message":{"refusal":"declined"}}]})),
            Err(REFUSAL)
        );
        assert!(matches!(
            parse_note("} broken {"),
            Err(NoteError::Invalid(_))
        ));
        let reply = serde_json::json!({
            "stop_reason": "end_turn",
            "content": [{ "type": "text", "text": "{\"synopsis\":\"s\",\"summary\":\"t\",\"people\":[],\"terms\":[]}" }],
        });
        assert_eq!(anthropic_note(&reply).unwrap().summary, "t");
    }

    #[test]
    fn transcript_prompts_warn_about_recognition_and_carry_earlier_summaries() {
        let prior = vec![("One".to_string(), "Ana lands.".to_string())];
        let request = NoteRequest {
            book_title: "Skyfall",
            author: Some("R. Lee"),
            chapter_title: "Two",
            chapter_number: 2,
            chapter_count: 9,
            source: TextSource::Transcript,
            text: "words",
            prior: &prior,
            earlier: &[],
            retry: false,
            dictionary: true,
        };
        let prompt = note_prompt(&request);
        assert!(prompt.starts_with("Book: Skyfall by R. Lee\nChapter 2 of 9: Two\n"));
        assert!(prompt.contains(TRANSCRIPT_CAVEAT));
        assert!(prompt.contains("<chapter title=\"One\">\nAna lands.\n</chapter>"));
        let body = anthropic_body(DEFAULT_ANTHROPIC_MODEL, &request);
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["output_config"]["format"]["type"], "json_schema");
        assert!(
            anthropic_body("claude-haiku-5-5", &request)
                .get("fallbacks")
                .is_none()
        );
    }
}

#[cfg(test)]
mod earlier_definition_tests {
    use super::*;

    fn note(index: usize, entries: &[(&str, bool, &str)]) -> ChapterNote {
        serde_json::from_value(serde_json::json!({
            "index": index, "title": format!("Chapter {index}"),
            "startSeconds": index as f64 * 60.0, "endSeconds": (index + 1) as f64 * 60.0,
            "source": "ebook", "charactersOfText": 1,
            "dictionary": entries.iter().map(|(name, person, known)| serde_json::json!({
                "name": name, "person": person, "intro": "", "known": known,
            })).collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    fn plan(index: usize) -> ChapterPlan {
        ChapterPlan {
            index,
            title: "Now".into(),
            start_seconds: index as f64 * 60.0,
            end_seconds: None,
            ebook_text: None,
        }
    }

    #[test]
    fn only_the_latest_earlier_meaning_of_a_mentioned_name_is_given() {
        let chapters = [
            note(
                0,
                &[
                    ("Velkarn", false, "First."),
                    ("Tomas Ostrel", true, "A miller."),
                ],
            ),
            note(
                1,
                &[
                    ("Velkarn", false, "Second."),
                    ("Ash'Kel", false, "A rite."),
                    ("Tarn", false, "A river."),
                ],
            ),
            note(
                2,
                &[("Velkarn", false, ""), ("Warden", false, "A gatekeeper.")],
            ),
            note(3, &[("Velkarn", false, "This chapter's own old note.")]),
            note(
                4,
                &[("Velkarn", false, "Later."), ("Ostrel", true, "Later.")],
            ),
        ];
        let text = "Two wardens left VELKARN’S gate. Ostrel spoke of Ash’Kel and a tarnished cup.";
        let found = earlier_definitions(&chapters, &plan(3), text);
        let found: Vec<_> = found
            .iter()
            .map(|(name, known)| (&**name, &**known))
            .collect();
        assert_eq!(
            found,
            [
                ("Warden", "A gatekeeper."),
                ("Velkarn", "Second."),
                ("Ash'Kel", "A rite."),
                ("Tomas Ostrel", "A miller."),
            ]
        );
        assert!(earlier_definitions(&chapters, &plan(0), text).is_empty());
    }

    #[test]
    fn earlier_meanings_stay_within_their_budget() {
        let long = "x".repeat(4_000);
        let names: Vec<String> = (0..9).map(|at| format!("Name{at}")).collect();
        let entries: Vec<_> = names
            .iter()
            .map(|name| (name.as_str(), false, long.as_str()))
            .collect();
        let found = earlier_definitions(&[note(0, &entries)], &plan(1), &names.join(" "));
        assert_eq!(found.len(), 3);
    }
}

#[cfg(test)]
mod response_budget_tests {
    #[test]
    fn rejects_oversized_note_fields_before_persisting() {
        let mut note =
            serde_json::json!({"synopsis":"Brief", "summary":"Summary", "people":[], "terms":[]});
        assert!(super::parse_note(&note.to_string()).is_ok());
        for field in ["synopsis", "summary"] {
            let old = note[field].clone();
            note[field] = "x".repeat(128 * 1024 + 1).into();
            assert!(super::parse_note(&note.to_string()).is_err());
            note[field] = old;
        }
        note["people"] = serde_json::json!(["x".repeat(4097)]);
        assert!(super::parse_note(&note.to_string()).is_err());
        note["people"] = serde_json::json!([]);
        note["terms"] = serde_json::json!(vec!["term"; 61]);
        assert!(super::parse_note(&note.to_string()).is_err());
    }

    #[test]
    fn keeps_a_note_whose_dictionary_is_partly_unusable() {
        let entry = |name: &str, known: &str| serde_json::json!({"name": name, "person": false, "intro": "", "known": known});
        let mut note = serde_json::json!({"synopsis":"Brief", "summary":"Summary", "people":[], "terms":[],
            "dictionary": [entry(" Velkarn ", "A walled harbor."), "Velkarn: loose text", entry("Empty", " "), entry("Long", &"x".repeat(4097))]});
        let parsed = super::parse_note(&note.to_string()).unwrap();
        assert_eq!(parsed.dictionary.len(), 1);
        assert_eq!(parsed.dictionary[0].name, "Velkarn");
        note["dictionary"] = "none".into();
        assert!(
            super::parse_note(&note.to_string())
                .unwrap()
                .dictionary
                .is_empty()
        );
        note["dictionary"] = serde_json::json!(vec![entry("Velkarn", "A walled harbor."); 80]);
        assert_eq!(
            super::parse_note(&note.to_string())
                .unwrap()
                .dictionary
                .len(),
            super::MAX_DICTIONARY_ENTRIES
        );
        note["dictionary"] = serde_json::json!([
            {"name": "Ostrel", "person": null, "intro": "A ferry.", "known": null},
            {"name": "Tarn", "known": "A river."},
            {"name": "Nothing", "intro": null},
            {"intro": "No name.", "known": "No name."},
        ]);
        let parsed = super::parse_note(&note.to_string()).unwrap().dictionary;
        let parts: Vec<_> = parsed
            .iter()
            .map(|entry| (&*entry.name, &*entry.intro, &*entry.known))
            .collect();
        assert_eq!(
            parts,
            [("Ostrel", "A ferry.", ""), ("Tarn", "", "A river.")]
        );
    }
}
