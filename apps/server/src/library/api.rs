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
    let lease = CatalogueLease::acquire(&state, &auth).await?;
    catalogue_books_response(&state, auth, query, headers, lease).await
}

pub(super) async fn catalogue_books_response(
    state: &AppState,
    auth: AuthUser,
    query: ListBooksQuery,
    headers: HeaderMap,
    lease: CatalogueLease,
) -> Result<Response, ApiError> {
    ensure_startup_scan_finished(state).await?;
    let library = state.library.clone().read_owned().await;
    let start = query
        .limit
        .and(query.cursor.as_deref())
        .and_then(|cursor| {
            library
                .books
                .iter()
                .position(|book| book.id == cursor && can_access_book(&auth, &book.id))
        })
        .map_or(0, |index| index + 1);
    let limit = query
        .limit
        .map_or(usize::MAX, |limit| limit.clamp(1, MAX_BOOKS_PAGE));
    let mut visible = library.books[start..]
        .iter()
        .filter(|book| can_access_book(&auth, &book.id));
    let selected: Vec<&Book> = visible.by_ref().take(limit).collect();
    let next_cursor = visible
        .next()
        .and_then(|_| selected.last().map(|book| book.id.clone()));
    let enrichment = ProgressEnrichment::load(state, &auth, &selected).await?;
    drop(selected);
    tokio::task::spawn_blocking(move || {
        let mut spool = CatalogueSpool::new(lease)?;
        spool.bytes(b"[")?;
        for (index, book) in library.books[start..]
            .iter()
            .filter(|book| can_access_book(&auth, &book.id))
            .take(limit)
            .enumerate()
        {
            spool.begin_item();
            if index > 0 {
                spool.bytes(b",")?;
            }
            spool.json(&enrichment.apply_catalogue(book)?)?;
            spool.finish_item()?;
        }
        spool.bytes(b"]")?;
        let suffix = next_cursor
            .as_ref()
            .map_or_else(|| "\nend".to_string(), |cursor| format!("\nnext:{cursor}"));
        let etag = spool.etag(suffix.as_bytes());
        if if_none_match_matches(&headers, &etag) {
            return Ok(Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(ETAG, etag)
                .header(CACHE_CONTROL, "private, no-cache")
                .body(Body::empty())?);
        }
        spool.response("application/json", Some(&etag), next_cursor.as_deref())
    })
    .await
    .map_err(|_| ApiError::internal("Catalogue generation was interrupted."))?
}

pub(crate) async fn rescan(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Response, ApiError> {
    let lease = CatalogueLease::acquire(&state, &auth).await?;
    rescan_library(&state).await?;
    catalogue_books_response(
        &state.current_library(),
        auth,
        ListBooksQuery {
            limit: None,
            cursor: None,
        },
        HeaderMap::new(),
        lease,
    )
    .await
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
    state.library.read().await.book(&book_id)?;

    state
        .metadata_overrides
        .mutate(|overrides| {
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
        let book = library
            .books
            .iter_mut()
            .find(|candidate| candidate.id == book_id)
            .ok_or(ApiError::not_found("Book not found"))?;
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
    if let Some(description) = metadata_override.description.as_deref() {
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
