use super::*;

pub(super) const MAX_BOOKS_PAGE: usize = 500;
pub(crate) async fn ensure_startup_scan_finished(state: &AppState) -> Result<(), ApiError> {
    if !state.library.read().await.catalogue_ready {
        return Err(ApiError::service_unavailable(
            "The library is still being scanned.",
        ));
    }
    Ok(())
}

pub(crate) async fn list_books(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Query(query): Query<ListBooksQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    ensure_startup_scan_finished(&state).await?;
    // Every app launch revalidates the whole listing. Answer an unchanged one
    // from stamps alone, before taking a generation slot or reading anyone's
    // progress.
    let etag = catalogue_etag(&state, &auth, &query).await;
    if if_none_match_matches(&headers, &etag) {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(ETAG, etag)
            .header(CACHE_CONTROL, "private, no-cache")
            .body(Body::empty())?);
    }
    let lease = CatalogueLease::acquire(&state, &auth).await?;
    catalogue_books_response(&state, auth, query, etag, lease).await
}

/// A tag for `GET /api/books` built from the stamps of everything the body
/// is made of, so an unchanged listing is recognised without building it:
///
/// - the catalogue (`library.books`: titles, metadata, covers, tracks,
///   chapters, companions, and the order and ids the cursor walks);
/// - the requester's account id, admin flag and book allowlist, which decide
///   what is visible, and the query's page size and cursor;
/// - the listeners whose progress is shared with the requester, by id and
///   name, as the body names them;
/// - saved progress and ratings of the requester and each of those listeners,
///   the requester's volume settings and the restore epoch;
/// - works (which editions share a finish or a rating), completion events,
///   and loudness analyses.
///
/// Stamps are read before any data, so a write landing in between leaves the
/// tag behind the body rather than ahead of it. The `books-` prefix keeps
/// these apart from the content hashes this route used to send.
pub(crate) async fn catalogue_etag(
    state: &AppState,
    auth: &AuthUser,
    query: &ListBooksQuery,
) -> String {
    fn text(digest: &mut Sha1, value: &str) {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    }
    fn number(digest: &mut Sha1, value: u64) {
        digest.update(value.to_le_bytes());
    }

    let sharers = progress_sharers(state, auth).await;
    let listeners = &state.database.listeners;
    let mut digest = Sha1::new();
    number(&mut digest, process_nonce());
    number(&mut digest, listeners.epoch());
    number(&mut digest, listeners.of(&auth.id));
    number(&mut digest, sharers.len() as u64);
    for (user_id, username) in &sharers {
        text(&mut digest, user_id);
        text(&mut digest, username);
        number(&mut digest, listeners.shared_of(user_id));
    }
    number(&mut digest, state.works.stamp());
    number(
        &mut digest,
        state.reading_history.read().await.completions.stamp(),
    );
    number(&mut digest, state.audio_analysis.stamp().await);
    number(&mut digest, state.library.read().await.books.stamp());

    text(&mut digest, &auth.id);
    number(&mut digest, u64::from(auth.is_admin));
    number(&mut digest, u64::from(auth.share_progress));
    match &auth.allowed_book_ids {
        None => number(&mut digest, u64::MAX),
        Some(book_ids) => {
            number(&mut digest, book_ids.len() as u64);
            for book_id in book_ids {
                text(&mut digest, book_id);
            }
        }
    }
    match query.limit {
        None => number(&mut digest, u64::MAX),
        Some(limit) => number(&mut digest, limit as u64),
    }
    match &query.cursor {
        None => number(&mut digest, u64::MAX),
        Some(cursor) => text(&mut digest, cursor),
    }
    format!("\"books-{}\"", hex_digest(digest.finalize()))
}

/// How many times the listing re-reads its page when the catalogue changes
/// while progress loads, before it holds the catalogue across the load.
const CATALOGUE_PAGE_ATTEMPTS: usize = 3;

struct CataloguePage {
    library: tokio::sync::OwnedRwLockReadGuard<LibraryState>,
    positions: Vec<usize>,
    next_cursor: Option<String>,
    enrichment: ProgressEnrichment,
}

/// The visible page and its progress. The catalogue is released while the
/// progress queries run, so a slow database does not hold scans and the
/// streams queued behind them; if the catalogue changed meanwhile, the page
/// is read again so the progress always matches the books it is sent with.
async fn catalogue_page(
    state: &AppState,
    auth: &AuthUser,
    query: &ListBooksQuery,
) -> Result<CataloguePage, ApiError> {
    let limit = query
        .limit
        .map_or(usize::MAX, |limit| limit.clamp(1, MAX_BOOKS_PAGE));
    let allowed = auth.book_access();
    let mut attempt = 0;
    loop {
        attempt += 1;
        let library = state.library.clone().read_owned().await;
        let stamp = library.books.stamp();
        let start = query
            .limit
            .and(query.cursor.as_deref())
            .filter(|cursor| allowed(cursor))
            .and_then(|cursor| library.book_index(cursor))
            .map_or(0, |index| index + 1);
        let mut visible = library
            .books
            .iter()
            .enumerate()
            .skip(start)
            .filter(|(_, book)| allowed(&book.id));
        // The stamp check below also validates the selected positions, so
        // serialization need not walk the library or check access a second time.
        let mut positions = Vec::new();
        let mut keys = Vec::new();
        for (position, book) in visible.by_ref().take(limit) {
            positions.push(position);
            keys.push((book.id.clone(), book.audio_fingerprint.clone()));
        }
        let next_cursor = visible
            .next()
            .and_then(|_| keys.last().map(|(book_id, _)| book_id.clone()));
        let keep_catalogue = attempt >= CATALOGUE_PAGE_ATTEMPTS;
        let library = if keep_catalogue {
            Some(library)
        } else {
            drop(library);
            None
        };
        let borrowed: Vec<(&str, &str)> = keys
            .iter()
            .map(|(book_id, fingerprint)| (book_id.as_str(), fingerprint.as_str()))
            .collect();
        let enrichment = ProgressEnrichment::load_for(state, auth, &borrowed).await?;
        let library = match library {
            Some(library) => library,
            None => state.library.clone().read_owned().await,
        };
        if library.books.stamp() == stamp {
            return Ok(CataloguePage {
                library,
                positions,
                next_cursor,
                enrichment,
            });
        }
    }
}

pub(super) async fn catalogue_books_response(
    state: &AppState,
    auth: AuthUser,
    query: ListBooksQuery,
    etag: String,
    lease: CatalogueLease,
) -> Result<Response, ApiError> {
    ensure_startup_scan_finished(state).await?;
    let CataloguePage {
        library,
        positions,
        next_cursor,
        enrichment,
    } = catalogue_page(state, &auth, &query).await?;
    tokio::task::spawn_blocking(move || {
        let mut spool = CatalogueSpool::new(lease)?;
        spool.bytes(b"[")?;
        for (index, position) in positions.into_iter().enumerate() {
            let book = &library.books[position];
            spool.begin_item();
            if index > 0 {
                spool.bytes(b",")?;
            }
            spool.json(&enrichment.catalogue_view(book))?;
            spool.finish_item()?;
        }
        spool.bytes(b"]")?;
        // Nothing below reads the catalogue; let scans in while a slow
        // client drains the body.
        drop(library);
        spool.response("application/json", Some(&etag), next_cursor.as_deref())
    })
    .await
    .map_err(|_| ApiError::internal("Catalogue generation was interrupted."))?
}

pub(crate) async fn rescan(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Response, ApiError> {
    reread_library(&state).await?;
    // Only now: a scan can take minutes, and the account's other devices
    // could not load their shelf while this held its slot.
    let lease = CatalogueLease::acquire(&state, &auth).await?;
    let state = state.current_library();
    let query = ListBooksQuery {
        limit: None,
        cursor: None,
    };
    let etag = catalogue_etag(&state, &auth, &query).await;
    catalogue_books_response(&state, auth, query, etag, lease).await
}

pub(crate) async fn get_book(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Json<Book>, ApiError> {
    require_book_access(&auth, &book_id)?;
    let book = state.library.read().await.book(&book_id)?.clone();
    Ok(Json(book_with_progress(&state, &auth, book).await?))
}

pub(crate) async fn update_book_metadata(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(book_id): Path<String>,
    Json(payload): Json<BookMetadataUpdate>,
) -> Result<Json<Book>, ApiError> {
    let _lease = state.relocation.writers.read().await;
    let state = state.current_library();
    let mut metadata_override = metadata_override_from_update(payload)?;
    let served = state.library.read().await.book(&book_id)?.clone();

    state
        .metadata_overrides
        .mutate(|overrides| {
            keep_changed_fields(
                &mut metadata_override,
                &served,
                overrides.books.get(&book_id),
            );
            metadata_override.cover_file_name = overrides
                .books
                .get(&book_id)
                .and_then(|existing| existing.cover_file_name.clone());
            metadata_override.ebook_file_name = overrides
                .books
                .get(&book_id)
                .and_then(|existing| existing.ebook_file_name.clone());
            metadata_override.sync_language = overrides
                .books
                .get(&book_id)
                .and_then(|existing| existing.sync_language.clone());
            if metadata_override.tags.is_none() {
                metadata_override.tags = overrides
                    .books
                    .get(&book_id)
                    .and_then(|existing| existing.tags.clone());
            }
            overrides
                .books
                .insert(book_id.clone(), metadata_override.clone());
            Ok(())
        })
        .await?;

    let updated_book = {
        let mut library = state.library.write().await;
        let book = library.book_mut(&book_id)?;
        apply_book_metadata_override(book, &metadata_override);
        book.clone()
    };

    Ok(Json(book_with_progress(&state, &auth, updated_book).await?))
}

pub(crate) fn clean_imported_title(value: &str) -> String {
    let trimmed = value.trim();
    let Some((open, close)) = trailing_bracket_pair(trimmed) else {
        return trimmed.to_string();
    };
    let candidate = trimmed[open + 1..close].trim();
    if normalize_guessed_asin(candidate).is_none() {
        return trimmed.to_string();
    }
    let cleaned = trimmed[..open].trim_end_matches([' ', '-', '_']).trim();
    if cleaned.is_empty() {
        trimmed.to_string()
    } else {
        cleaned.to_string()
    }
}

pub(crate) fn trailing_bracket_pair(value: &str) -> Option<(usize, usize)> {
    let close = value.trim_end().char_indices().next_back()?;
    let expected_open = match close.1 {
        ']' => '[',
        ')' => '(',
        _ => return None,
    };
    value[..close.0]
        .char_indices()
        .rev()
        .find(|(_, character)| *character == expected_open)
        .map(|(open, _)| (open, close.0))
}

pub(crate) fn metadata_override_from_update(
    update: BookMetadataUpdate,
) -> Result<BookMetadataOverride, ApiError> {
    let title = clean_metadata_text(&update.title);
    if title.is_empty() {
        return Err(ApiError::bad_request("Title is required."));
    }

    let asin = match update.asin {
        Some(value) if clean_metadata_text(&value).is_empty() => Some(String::new()),
        Some(value) => Some(
            normalize_asin(&value)
                .ok_or_else(|| ApiError::bad_request("ASIN must be a 10-character Audible id."))?,
        ),
        None => None,
    };

    Ok(BookMetadataOverride {
        ebook_file_name: None,
        cover_file_name: None,
        title: Some(title),
        author: update.author.map(|value| clean_metadata_text(&value)),
        narrator: update.narrator.map(|value| clean_metadata_text(&value)),
        description: update.description.map(|value| clean_metadata_text(&value)),
        genres: Some(clean_genre_list(update.genres)),
        published_date: update
            .published_date
            .map(|value| clean_metadata_text(&value)),
        publisher: update.publisher.map(|value| clean_metadata_text(&value)),
        series: update.series.map(|value| clean_metadata_text(&value)),
        series_position: update
            .series_position
            .map(|value| clean_metadata_text(&value)),
        tags: update.tags.map(clean_book_tags),
        asin,
        sync_language: None,
    })
}

/// The editor submits every field, so a value the book already shows is not an
/// edit. Storing it would hide later changes to the book's files for good.
fn keep_changed_fields(
    update: &mut BookMetadataOverride,
    served: &Book,
    stored: Option<&BookMetadataOverride>,
) {
    type TextField = fn(&mut BookMetadataOverride) -> &mut Option<String>;
    let mut stored = stored.cloned().unwrap_or_default();
    let metadata = &served.metadata;
    let text_fields: [(TextField, Option<&str>); 9] = [
        (|entry| &mut entry.title, Some(&served.title)),
        (|entry| &mut entry.author, served.author.as_deref()),
        (|entry| &mut entry.narrator, served.narrator.as_deref()),
        (
            |entry| &mut entry.description,
            served.description.as_deref(),
        ),
        (
            |entry| &mut entry.published_date,
            served.published_date.as_deref(),
        ),
        (|entry| &mut entry.publisher, metadata.publisher.as_deref()),
        (|entry| &mut entry.series, metadata.series.as_deref()),
        (
            |entry| &mut entry.series_position,
            metadata.series_position.as_deref(),
        ),
        (|entry| &mut entry.asin, served.asin.as_deref()),
    ];
    for (field, shown) in text_fields {
        let submitted = field(update);
        if submitted
            .as_deref()
            .is_some_and(|value| value == clean_metadata_text(shown.unwrap_or_default()))
        {
            *submitted = field(&mut stored).take();
        }
    }
    if update.genres.as_ref() == Some(&clean_genre_list(served.genres.clone())) {
        update.genres = stored.genres;
    }
}

pub(crate) fn clean_genre_list(genres: Vec<String>) -> Vec<String> {
    unique_strings(
        genres
            .into_iter()
            .flat_map(|value| {
                value
                    .split([';', ','])
                    .map(clean_metadata_text)
                    .collect::<Vec<_>>()
            })
            .filter(|value| !value.is_empty())
            .collect(),
    )
}

pub(crate) fn clean_book_tags(tags: Vec<BookTag>) -> Vec<BookTag> {
    let mut seen = HashSet::new();
    tags.into_iter()
        .filter_map(|tag| {
            let name = clean_metadata_text(&tag.name);
            if name.is_empty() || !seen.insert(name.to_lowercase()) {
                return None;
            }
            Some(BookTag {
                name,
                position: tag.position.as_deref().and_then(optional_override_value),
            })
        })
        .collect()
}

pub(crate) fn optional_override_value(value: &str) -> Option<String> {
    let cleaned = clean_metadata_text(value);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn names_a_chapter(book: &Book, description: &str) -> bool {
    let description = description.trim().to_lowercase();
    !description.is_empty()
        && book
            .chapters
            .iter()
            .map(|chapter| &chapter.title)
            .chain(book.tracks.iter().map(|track| &track.title))
            .any(|title| title.trim().to_lowercase() == description)
}

pub(crate) fn apply_book_metadata_override(
    book: &mut Book,
    metadata_override: &BookMetadataOverride,
) {
    if let Some(title) = metadata_override
        .title
        .as_deref()
        .and_then(optional_override_value)
    {
        book.title = title;
    }
    if let Some(author) = metadata_override.author.as_deref() {
        book.author = optional_override_value(author);
    }
    if let Some(narrator) = metadata_override.narrator.as_deref() {
        book.narrator = optional_override_value(narrator);
    }
    // Some files store a chapter name as their comment. Older versions saved
    // that with any edit, where it hid the book's real description.
    if let Some(description) = metadata_override
        .description
        .as_deref()
        .filter(|description| !names_a_chapter(book, description))
    {
        book.description = optional_override_value(description);
        book.metadata.description = book.description.clone();
    }
    if let Some(genres) = metadata_override.genres.as_ref() {
        book.genres = clean_genre_list(genres.clone());
        book.metadata.genres = book.genres.clone();
    }
    if let Some(published_date) = metadata_override.published_date.as_deref() {
        book.published_date = optional_override_value(published_date);
        book.metadata.published_date = book.published_date.clone();
    }
    if let Some(publisher) = metadata_override.publisher.as_deref() {
        book.metadata.publisher = optional_override_value(publisher);
    }
    if let Some(series) = metadata_override.series.as_deref() {
        book.metadata.series = optional_override_value(series);
    }
    if let Some(series_position) = metadata_override.series_position.as_deref() {
        book.metadata.series_position = optional_override_value(series_position);
    }
    if let Some(tags) = metadata_override.tags.as_ref() {
        book.tags = clean_book_tags(tags.clone());
    }
    if let Some(asin) = metadata_override.asin.as_deref() {
        book.asin = optional_override_value(asin);
    }
}
