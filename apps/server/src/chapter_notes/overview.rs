//! Which books have their chapter notes: what Administration lists, and what
//! the schedule picks its next books from.

use super::*;

/// A saved note, without its text.
pub(super) struct SavedChapter {
    index: usize,
    title: String,
    start_seconds: f64,
    written: bool,
}

/// How much of a book has notes. `missing` is the chapters without a written
/// summary, as first and last index of each run.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Coverage {
    total: usize,
    written: usize,
    /// Chapters whose text is saved, with or without a summary.
    saved: usize,
    missing: Vec<[usize; 2]>,
}

impl Coverage {
    pub(super) fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }
}

pub(super) async fn saved_chapters(
    state: &AppState,
) -> Result<HashMap<String, Vec<SavedChapter>>, ApiError> {
    state
        .database
        .read(|db| {
            let mut query = db.prepare(
                "SELECT documents.name,
                        json_extract(chapter.value, '$.index'),
                        json_extract(chapter.value, '$.title'),
                        json_extract(chapter.value, '$.startSeconds'),
                        json_type(chapter.value, '$.summary') IS 'text'
                 FROM documents, json_each(documents.payload, '$.chapters') AS chapter
                 WHERE documents.name GLOB ?1
                   AND json_type(chapter.value, '$.index') = 'integer'
                   AND json_extract(chapter.value, '$.index') >= 0
                   AND json_type(chapter.value, '$.title') = 'text'
                   AND json_type(chapter.value, '$.startSeconds') IN ('integer', 'real')",
            )?;
            let mut books = HashMap::<String, Vec<SavedChapter>>::new();
            let mut rows = query.query([format!("{NOTES_DOCUMENT_PREFIX}*")])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                books
                    .entry(name.trim_start_matches(NOTES_DOCUMENT_PREFIX).to_string())
                    .or_default()
                    .push(SavedChapter {
                        index: row.get(1)?,
                        title: row.get(2)?,
                        start_seconds: row.get(3)?,
                        written: row.get(4)?,
                    });
            }
            Ok(books)
        })
        .await
}

/// A note counts only for the chapter it was written for, as on the book's
/// page: one left from before the chapters were renamed or moved does not.
pub(super) fn coverage(book: &Book, saved_notes: &HashMap<String, Vec<SavedChapter>>) -> Coverage {
    let chapters = chapter_plans(book, None);
    let mut saved = vec![false; chapters.len()];
    let mut written = vec![false; chapters.len()];
    for note in saved_notes.get(&book.id).into_iter().flatten() {
        // SQLite may read a decimal back a rounding step away from its source.
        if chapters.get(note.index).is_some_and(|chapter| {
            chapter.title == note.title
                && (chapter.start_seconds - note.start_seconds).abs() < 0.001
        }) {
            saved[note.index] = true;
            written[note.index] |= note.written;
        }
    }
    let mut missing: Vec<[usize; 2]> = Vec::new();
    for index in (0..written.len()).filter(|&index| !written[index]) {
        match missing.last_mut() {
            Some(run) if run[1] + 1 == index => run[1] = index,
            _ => missing.push([index, index]),
        }
    }
    Coverage {
        total: chapters.len(),
        written: written.iter().filter(|&&done| done).count(),
        saved: saved.iter().filter(|&&done| done).count(),
        missing,
    }
}

/// Whether the book's words can be had: from its follow-along map, or by
/// transcribing audio whose length is known.
pub(super) fn has_text_source(library: &LibraryState, book: &Book, can_transcribe: bool) -> bool {
    library.sync_paths.contains_key(&book.id)
        || (can_transcribe
            && !book.tracks.is_empty()
            && book.tracks.iter().all(|track| {
                track.duration_seconds.is_some() && library.track_paths.contains_key(&track.id)
            }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookOverview {
    id: String,
    title: String,
    author: Option<String>,
    #[serde(flatten)]
    coverage: Coverage,
    can_make: bool,
    generation: Option<GenerationStatus>,
}

#[derive(Serialize)]
pub(crate) struct NotesOverview {
    books: Vec<BookOverview>,
}

pub(crate) async fn get(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<NotesOverview>, ApiError> {
    require_admin(&auth)?;
    let can_transcribe = transcription_tools(&state).await.is_some();
    // Read before the notes, so a run that just finished is never shown as
    // over with its last chapter still missing.
    let mut generations: HashMap<String, GenerationStatus> = GENERATIONS
        .lock()
        .await
        .iter()
        .map(|(id, generation)| (id.clone(), generation.status.clone()))
        .collect();
    let saved = saved_chapters(&state).await?;
    let library = state.library.read().await;
    let books = library
        .books
        .iter()
        .filter(|book| can_access_book(&auth, &book.id))
        .map(|book| BookOverview {
            id: book.id.clone(),
            title: book.title.clone(),
            author: book.author.clone(),
            coverage: coverage(book, &saved),
            can_make: has_text_source(&library, book, can_transcribe),
            generation: generations.remove(&book.id),
        })
        .collect();
    Ok(Json(NotesOverview { books }))
}
