use super::*;

pub(crate) async fn list_libation_books_response(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (books, stale) = read_libation_catalog(&state, &auth).await?;
    let mut response = json_with_etag(&headers, &books)?;
    if stale {
        response
            .headers_mut()
            .insert(LIBATION_STALE_HEADER, HeaderValue::from_static("true"));
    }
    Ok(response)
}

pub(crate) async fn list_libation_books(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<Vec<LibationBook>>, ApiError> {
    let (books, _) = read_libation_catalog(&state, &auth).await?;
    Ok(Json(books))
}

/// The Audible listing as `auth` may see it, and whether any account in it
/// comes from an export that could not be brought up to date just now. Only
/// the rows Libation exported can be old: the accounts, what is on the shelf
/// and what this reader may see are read on every call.
async fn read_libation_catalog(
    state: &AppState,
    auth: &AuthUser,
) -> Result<(Vec<LibationBook>, bool), ApiError> {
    if !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation CLI was not found. Set libation_cli_path in server.config or put libationcli on PATH.",
        ));
    }
    let mut books = Vec::new();
    let mut profile_labels = HashMap::<String, String>::new();
    let mut first_error = None;
    let mut stale = false;
    // Every reader's library view runs through here. Serve a recent export
    // from memory, so repeated loads neither spawn the CLI again nor queue
    // behind a liberate job that holds the lock for hours.
    let mut libation_guard = None;
    let mut profiles = all_libation_profiles(state).await;
    if !all_libation_exports_current(&profiles).await {
        libation_guard = libation_lock_for_listing(state).await;
        // An account may have been removed during the wait.
        profiles = all_libation_profiles(state).await;
    }
    for profile in &profiles {
        // Another listing may have filled this profile's cache while this
        // request waited for the CLI lock. Use that result instead of
        // serializing the same expensive export again.
        let (labels, exported) = if let Some(cached) = current_libation_export(profile).await {
            (cached.labels, Ok(cached.books))
        } else if libation_guard.is_some() {
            export_and_remember_libation_books(profile).await
        } else {
            stale = true;
            match last_libation_export(profile).await {
                Some(last) => (last.labels, Ok(last.books)),
                None => (
                    HashMap::new(),
                    Err(ApiError::service_unavailable(
                        "Libation is busy and has not listed this library since the server started. Try again shortly.",
                    )),
                ),
            }
        };
        profile_labels.extend(labels);
        if profile.managed {
            // A rename shows at once, whatever the export's age.
            profile_labels.insert(profile.id.clone(), profile.name.clone());
        }
        match exported {
            Ok(profile_books) => books.extend(profile_books),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    drop(libation_guard);
    if books.is_empty()
        && let Some(error) = first_error
    {
        return Err(error);
    }
    let legacy_ownership = state
        .libation_refreshes
        .read()
        .await
        .legacy_ownership
        .clone();
    restore_legacy_ownership_books(&mut books, &legacy_ownership, &profile_labels);
    let library = state.library.read().await;
    let local_keys = local_book_keys(&library.books);
    for book in books.iter_mut() {
        if let Some(label) = profile_labels.get(&book.profile_id) {
            book.profile_name =
                if !auth.is_admin && book.account_id.as_deref() == Some(label.as_str()) {
                    "Audible account".to_string()
                } else {
                    label.clone()
                };
        } else if !auth.is_admin && book.account_id.as_deref() == Some(book.profile_name.as_str()) {
            // A legacy profile with no nickname is named by its Audible login
            // email, which a reader has no business seeing.
            book.profile_name = "Audible account".to_string();
        }
        if !auth.is_admin {
            book.account_id = None;
        }
        book.local_book_id = match_local_book(&local_keys, book);
        if !auth.is_admin
            && book
                .local_book_id
                .as_deref()
                .is_some_and(|book_id| !can_access_book(auth, book_id))
        {
            book.local_book_id = None;
        }
        if let Some(local_book_id) = &book.local_book_id
            && library.cover_art.contains_key(local_book_id)
        {
            book.cover_art_url = Some(format!("/api/books/{local_book_id}/cover"));
        }
    }
    Ok((books, stale))
}

/// Rebuild account-specific catalogue rows from the last successful scan of
/// each account. Libation's export contains only the most recent owner of a
/// shared title, so that export supplies metadata while these snapshots
/// supply the additional owners.
pub(crate) fn restore_legacy_ownership_books(
    books: &mut Vec<LibationBook>,
    ownership: &HashMap<String, LegacyLibationOwnership>,
    current_accounts: &HashMap<String, String>,
) {
    let templates = books
        .iter()
        .filter(|book| book.profile_id.starts_with("legacy-"))
        .map(|book| {
            (
                format!(
                    "{}:{}",
                    book.asin.to_ascii_uppercase(),
                    book.locale
                        .as_deref()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                ),
                book.clone(),
            )
        })
        .collect::<HashMap<_, _>>();
    let templates_by_asin = books
        .iter()
        .filter(|book| book.profile_id.starts_with("legacy-"))
        .map(|book| (book.asin.to_ascii_uppercase(), book.clone()))
        .collect::<HashMap<_, _>>();
    let mut present = books
        .iter()
        .map(|book| book.catalog_id.clone())
        .collect::<HashSet<_>>();
    for (profile_id, account) in ownership {
        if !current_accounts.contains_key(profile_id) {
            continue;
        }
        for asin in &account.asins {
            let catalog_id = format!("{profile_id}:{asin}");
            if !present.insert(catalog_id.clone()) {
                continue;
            }
            let key = format!(
                "{}:{}",
                asin.to_ascii_uppercase(),
                account.locale.to_ascii_lowercase()
            );
            if let Some(template) = templates
                .get(&key)
                .or_else(|| templates_by_asin.get(&asin.to_ascii_uppercase()))
            {
                let mut book = template.clone();
                book.catalog_id = catalog_id;
                book.profile_id = profile_id.clone();
                book.profile_name = account.account_id.clone();
                book.account_id = Some(account.account_id.clone());
                book.locale = non_empty_string(&account.locale);
                books.push(book);
            }
        }
    }
}

/// One profile's library export, kept so readers reloading the Libation page
/// do not each spawn the CLI, and have a list while a job holds its lock.
#[derive(Clone)]
pub(crate) struct CachedLibationExport {
    pub(crate) fetched_at: std::time::Instant,
    /// A job has since changed what Libation would report.
    pub(crate) outdated: bool,
    pub(crate) labels: HashMap<String, String>,
    pub(crate) books: Vec<LibationBook>,
}

impl CachedLibationExport {
    fn is_fresh(&self) -> bool {
        !self.outdated
            && self.fetched_at.elapsed() < Duration::from_secs(LIBATION_EXPORT_CACHE_SECONDS)
    }

    /// Whether exporting `profile` again could list anything else. Only this
    /// server writes a linked account's Libation folder, and every job that
    /// does marks its export outdated. The shared profile also belongs to the
    /// Libation app, which can change it at any time.
    fn is_current(&self, profile: &LibationProfile) -> bool {
        self.is_fresh()
            || (profile.managed
                && !self.outdated
                && self.fetched_at.elapsed()
                    < Duration::from_secs(LIBATION_LINKED_EXPORT_CACHE_SECONDS))
    }
}

static LIBATION_EXPORT_CACHE: LazyLock<Mutex<HashMap<String, CachedLibationExport>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The cache key names the CLI and files directory as well as the profile,
/// so two servers in one process (tests) never see each other's exports. It
/// ends with the Audible login, so a profile reconnected as somebody else
/// never lists the previous login's purchases.
pub(super) fn libation_export_cache_key(profile: &LibationProfile) -> String {
    format!(
        "{}{}",
        libation_export_key_prefix(&profile.config, &profile.id),
        profile.account_id.as_deref().unwrap_or_default()
    )
}

fn libation_export_key_prefix(config: &LibationConfig, profile_id: &str) -> String {
    format!(
        "{}{}|{profile_id}|",
        libation_export_key_cli(config),
        path_text(config.libation_files_dir.as_deref()),
    )
}

fn libation_export_key_cli(config: &LibationConfig) -> String {
    format!("{}|", path_text(config.cli_path.as_deref()))
}

fn path_text(path: Option<&FsPath>) -> String {
    path.map(|path| path.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub(crate) async fn cached_libation_export(
    profile: &LibationProfile,
) -> Option<CachedLibationExport> {
    let cache = LIBATION_EXPORT_CACHE.lock().await;
    cache
        .get(&libation_export_cache_key(profile))
        .filter(|cached| cached.is_fresh())
        .cloned()
}

/// The last export of a profile however old it is, for a caller that needs
/// only stable details such as titles and cannot wait for a fresh one.
pub(crate) async fn last_libation_export(
    profile: &LibationProfile,
) -> Option<CachedLibationExport> {
    LIBATION_EXPORT_CACHE
        .lock()
        .await
        .get(&libation_export_cache_key(profile))
        .cloned()
}

/// The export a listing may show as up to date. Granting access to a book
/// asks for a recent one instead ([`cached_libation_export`]).
async fn current_libation_export(profile: &LibationProfile) -> Option<CachedLibationExport> {
    LIBATION_EXPORT_CACHE
        .lock()
        .await
        .get(&libation_export_cache_key(profile))
        .filter(|cached| cached.is_current(profile))
        .cloned()
}

/// Makes every export of `profile` look `age` older.
#[cfg(test)]
pub(crate) async fn age_libation_export(profile: &LibationProfile, age: Duration) {
    let mut cache = LIBATION_EXPORT_CACHE.lock().await;
    let export = cache.get_mut(&libation_export_cache_key(profile)).unwrap();
    export.fetched_at = export.fetched_at.checked_sub(age).unwrap();
}

async fn all_libation_exports_current(profiles: &[LibationProfile]) -> bool {
    let cache = LIBATION_EXPORT_CACHE.lock().await;
    profiles.iter().all(|profile| {
        cache
            .get(&libation_export_cache_key(profile))
            .is_some_and(|export| export.is_current(profile))
    })
}

/// The Libation job lock for a listing that wants a new export, or `None`
/// when the listing should answer with the exports there are. A download or a
/// sign-in can hold the lock for hours, so a listing only waits when that is
/// likely to get it a better answer soon.
async fn libation_lock_for_listing(state: &AppState) -> Option<tokio::sync::MutexGuard<'_, ()>> {
    prune_expired_libation_login_sessions(state).await;
    let started = tokio::time::Instant::now();
    loop {
        if let Ok(guard) = state.libation_job_lock.try_lock() {
            return Some(guard);
        }
        let working = libation_is_working(state).await;
        let profiles = all_libation_profiles(state).await;
        let (missing, outdated) = {
            let cache = LIBATION_EXPORT_CACHE.lock().await;
            let exports = profiles
                .iter()
                .map(|profile| cache.get(&libation_export_cache_key(profile)))
                .collect::<Vec<_>>();
            (
                exports.iter().any(Option::is_none),
                exports.iter().flatten().any(|export| export.outdated),
            )
        };
        let patience = match (working, missing, outdated) {
            // Jobs export what is missing before their long work.
            (true, true, _) => LIBATION_LISTING_JOB_WAIT_SECONDS,
            (true, false, _) | (false, false, false) => 0,
            // Another listing or a status check has the lock for a moment. A
            // job that just finished changed something, so wait to show it.
            (false, _, _) => LIBATION_LISTING_LOCK_WAIT_SECONDS,
        };
        if started.elapsed() >= Duration::from_secs(patience) {
            return None;
        }
        // Look again now and then: a job can fill in the exports while it
        // keeps the lock.
        if let Ok(guard) =
            tokio::time::timeout(Duration::from_millis(100), state.libation_job_lock.lock()).await
        {
            return Some(guard);
        }
    }
}

/// Whether a job or a sign-in, either of which can take hours or minutes, is
/// what keeps the Libation job lock.
async fn libation_is_working(state: &AppState) -> bool {
    if !state.libation_login_sessions.lock().await.is_empty() {
        return true;
    }
    state
        .jobs
        .read()
        .await
        .values()
        .any(|job| job.status == "running" && job.kind.starts_with("libation-"))
}

/// Exports every profile that has no usable export yet, so listings have
/// something to show for as long as the calling job holds the lock. A failure
/// is left for the job's own work to report.
pub(crate) async fn fill_libation_exports(state: &AppState) {
    for profile in all_libation_profiles(state).await {
        if last_libation_export(&profile)
            .await
            .is_none_or(|export| export.outdated)
        {
            let _ = export_and_remember_libation_books(&profile).await;
        }
    }
}

/// Exports one profile's library and caches it with the account labels the
/// listing shows. The caller holds the Libation job lock.
pub(crate) async fn export_and_remember_libation_books(
    profile: &LibationProfile,
) -> (HashMap<String, String>, Result<Vec<LibationBook>, ApiError>) {
    let mut labels = HashMap::new();
    if profile.managed {
        labels.insert(profile.id.clone(), profile.name.clone());
    } else if let Ok(accounts) = list_libation_accounts(&profile.config).await {
        for account in accounts {
            labels.insert(account.id, account.name.unwrap_or(account.account_id));
        }
    }
    let exported = export_libation_books(profile).await;
    if let Ok(books) = &exported {
        remember_libation_export(profile, labels.clone(), books.clone()).await;
    }
    (labels, exported)
}

/// The title the reader's Audible listing shows for `asin` in `profile`, or
/// `None` when that library does not list it. A download request stores
/// this rather than a title the requester supplies, so an approver always
/// sees which book they are approving.
///
/// Request creation holds the account registration lock, which downloads and
/// account removal also take, so this never waits for the Libation job lock:
/// a liberate job or a parked sign-in can hold that for hours. Without a
/// fresh export it exports only when the lock is free, else it uses the last
/// export (approval still confirms ownership with Libation itself).
pub(crate) async fn libation_catalog_title(
    state: &AppState,
    profile: &LibationProfile,
    asin: &str,
) -> Result<Option<String>, ApiError> {
    // Listings export every unmanaged account through the shared legacy
    // profile, whose rows name their account, and cache it under that id.
    let source = if profile.managed {
        profile.clone()
    } else {
        LibationProfile {
            id: "legacy".to_string(),
            name: "Existing Libation accounts".to_string(),
            account_id: None,
            managed: false,
            config: profile.config.clone(),
        }
    };
    let export = match cached_libation_export(&source).await {
        Some(cached) => cached,
        None => {
            prune_expired_libation_login_sessions(state).await;
            match state.libation_job_lock.try_lock() {
                Ok(_libation_guard) => match cached_libation_export(&source).await {
                    Some(cached) => cached,
                    None => {
                        let (labels, books) = export_and_remember_libation_books(&source).await;
                        CachedLibationExport {
                            fetched_at: std::time::Instant::now(),
                            outdated: false,
                            labels,
                            books: books?,
                        }
                    }
                },
                Err(_) => last_libation_export(&source).await.ok_or_else(|| {
                    ApiError::service_unavailable(
                        "Libation is busy. Try requesting this title again after the current operation finishes.",
                    )
                })?,
            }
        }
    };
    let mut books = export.books;
    if !profile.managed {
        // The export names only the latest owner of a shared title; add the
        // other owners the listing shows.
        let refreshes = state.libation_refreshes.read().await;
        restore_legacy_ownership_books(&mut books, &refreshes.legacy_ownership, &export.labels);
    }
    Ok(books
        .into_iter()
        .find(|book| {
            book.asin.eq_ignore_ascii_case(asin)
                && (profile.id == "legacy" || book.profile_id == profile.id)
        })
        .map(|book| book.title))
}

pub(crate) async fn remember_libation_export(
    profile: &LibationProfile,
    labels: HashMap<String, String>,
    books: Vec<LibationBook>,
) {
    LIBATION_EXPORT_CACHE.lock().await.insert(
        libation_export_cache_key(profile),
        CachedLibationExport {
            fetched_at: std::time::Instant::now(),
            outdated: false,
            labels,
            books,
        },
    );
}

/// Marks every cached export as outdated. Called once a job has changed what
/// Libation would report, so the next listing that can run the CLI does. Until
/// then a listing behind a job may still show the last export.
pub(crate) async fn invalidate_libation_export_cache(state: &AppState) {
    let prefix = libation_export_key_cli(&state.libation_config);
    for (key, export) in LIBATION_EXPORT_CACHE.lock().await.iter_mut() {
        if key.starts_with(&prefix) {
            export.outdated = true;
        }
    }
}

/// Drops a linked account's exports altogether, for one that was removed or
/// signed in again: its old rows must not be shown even for a moment.
pub(super) async fn forget_libation_export(state: &AppState, profile_id: &str) {
    let config = state
        .libation_config
        .with_files_dir(state.libation_accounts_root.join(profile_id));
    let prefix = libation_export_key_prefix(&config, profile_id);
    LIBATION_EXPORT_CACHE
        .lock()
        .await
        .retain(|key, _| !key.starts_with(&prefix));
}

pub(crate) fn valid_libation_picture_id(picture_id: &str) -> bool {
    !picture_id.is_empty()
        && picture_id.len() <= 200
        && picture_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

pub(crate) fn libation_cover_art_url(picture_id: Option<&str>) -> Option<String> {
    let picture_id = picture_id?.trim();
    valid_libation_picture_id(picture_id).then(|| format!("/api/libation/covers/{picture_id}"))
}

pub(crate) fn libation_cover_art_url_from_ids(
    picture_large: Option<&str>,
    picture_id: Option<&str>,
) -> Option<String> {
    libation_cover_art_url(picture_large).or_else(|| libation_cover_art_url(picture_id))
}

pub(crate) async fn get_libation_cover_art(
    State(state): State<AppState>,
    Extension(_): Extension<AuthUser>,
    Path(picture_id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if !valid_libation_picture_id(&picture_id) {
        return Err(ApiError::not_found("Libation cover art not found"));
    }

    let prefer_thumb = query
        .as_deref()
        .is_some_and(|query| query.split('&').any(|pair| pair == "size=thumb"));
    let suffixes: [&str; 4] = if prefer_thumb {
        ["_300x300", "_500x500", "Native", "_80x80"]
    } else {
        ["Native", "_500x500", "_300x300", "_80x80"]
    };

    let mut files_dirs = state
        .libation_config
        .libation_files_dir
        .iter()
        .cloned()
        .collect::<Vec<_>>();
    files_dirs.extend(
        state
            .libation_accounts
            .read()
            .await
            .accounts
            .iter()
            .map(|account| state.libation_accounts_root.join(&account.id)),
    );
    for files_dir in files_dirs {
        let images_dir = files_dir.join("Images");
        for suffix in suffixes {
            let path = images_dir.join(format!("{picture_id}{suffix}.jpg"));
            let Ok(metadata) = fs::metadata(&path).await else {
                continue;
            };
            if !metadata.is_file() || metadata.len() == 0 {
                continue;
            }
            if let Some(etag) = file_etag(&metadata) {
                if if_none_match_matches(&headers, &etag) {
                    return Ok(Response::builder()
                        .status(StatusCode::NOT_MODIFIED)
                        .header(ETAG, etag)
                        .header(CACHE_CONTROL, COVER_CACHE_CONTROL)
                        .body(Body::empty())?);
                }
                let Ok(file) = fs::File::open(&path).await else {
                    continue;
                };
                return Ok(Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, "image/jpeg")
                    .header(CONTENT_LENGTH, metadata.len().to_string())
                    .header(ETAG, etag)
                    .header(CACHE_CONTROL, COVER_CACHE_CONTROL)
                    .body(Body::from_stream(ReaderStream::with_capacity(
                        file,
                        64 * 1024,
                    )))?);
            }
            match fs::read(&path).await {
                Ok(data) if !data.is_empty() => {
                    let etag = bytes_etag(&data);
                    if if_none_match_matches(&headers, &etag) {
                        return Ok(Response::builder()
                            .status(StatusCode::NOT_MODIFIED)
                            .header(ETAG, etag)
                            .header(CACHE_CONTROL, COVER_CACHE_CONTROL)
                            .body(Body::empty())?);
                    }
                    return Ok(Response::builder()
                        .status(StatusCode::OK)
                        .header(CONTENT_TYPE, "image/jpeg")
                        .header(CONTENT_LENGTH, data.len().to_string())
                        .header(ETAG, etag)
                        .header(CACHE_CONTROL, COVER_CACHE_CONTROL)
                        .body(Body::from(data))?);
                }
                Ok(_) => continue,
                Err(_) => continue,
            }
        }
    }

    let cdn_url =
        format!("https://images-na.ssl-images-amazon.com/images/I/{picture_id}._SL300_.jpg");
    let mut response = Redirect::temporary(&cdn_url).into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static(COVER_CACHE_CONTROL));
    Ok(response)
}

/// A catalogue book's matching keys, normalized once per listing rather than
/// once per Libation book compared against it.
pub(crate) struct LocalBookKeys {
    id: String,
    asin: Option<String>,
    titles: [String; 2],
}

pub(crate) fn local_book_keys(books: &[Book]) -> Vec<LocalBookKeys> {
    books
        .iter()
        .map(|book| LocalBookKeys {
            id: book.id.clone(),
            asin: book.asin.clone(),
            titles: [
                normalize_match_key(&book.title),
                normalize_match_key(main_title(&book.title)),
            ],
        })
        .collect()
}

/// The local book a Libation title already corresponds to: by ASIN, else by
/// title. Titles match when equal, or when one is the other plus a subtitle
/// or edition note (`Dune: Book One`, `Dune (Unabridged)`). A longer name
/// that merely starts with the other (`Dune Messiah`) is a different book.
pub(crate) fn match_local_book(
    local_books: &[LocalBookKeys],
    libation_book: &LibationBook,
) -> Option<String> {
    let target_asin = normalize_asin(&libation_book.asin);
    if let Some(asin) = target_asin.as_ref()
        && let Some(matched) = local_books
            .iter()
            .find(|book| book.asin.as_deref() == Some(asin.as_str()))
    {
        return Some(matched.id.clone());
    }

    let full_title = normalize_match_key(&libation_book.title);
    let main_title = normalize_match_key(main_title(&libation_book.title));
    if full_title.is_empty() {
        return None;
    }
    let subtitle = libation_book
        .subtitle
        .as_deref()
        .map(normalize_match_key)
        .filter(|subtitle| !subtitle.is_empty());
    let combined_title = subtitle
        .as_ref()
        .map(|subtitle| format!("{full_title} {subtitle}"));

    // Prefer the full title even when a different book with the same main
    // title appears earlier in the local catalogue.
    if let Some(book) = local_books.iter().find(|book| {
        !book.titles[0].is_empty()
            && (book.titles[0] == full_title || combined_title.as_ref() == Some(&book.titles[0]))
    }) {
        return Some(book.id.clone());
    }

    let target_has_suffix = full_title != main_title || subtitle.is_some();

    local_books
        .iter()
        .find(|book| {
            let local_has_suffix = book.titles[0] != book.titles[1];
            !main_title.is_empty()
                && book.titles[1] == main_title
                && local_has_suffix != target_has_suffix
        })
        .map(|book| book.id.clone())
}

/// A title without its subtitle or edition note: the part before the first
/// colon, bracket or spaced dash. Commas are left alone; they belong to
/// titles like `Guns, Germs, and Steel`.
pub(crate) fn main_title(title: &str) -> &str {
    [": ", ":", " (", " [", " - ", " – ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min()
        .map_or(title, |index| &title[..index])
}

pub(crate) fn normalize_match_key(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|character| character.is_alphanumeric() || character.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) async fn sync_libation_library(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<JobCreated>, ApiError> {
    if !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation CLI was not found. Set libation_cli_path in server.config or put libationcli on PATH.",
        ));
    }

    let (job_id, created) = reserve_manual_libation_refresh(&state, &auth).await?;
    if created {
        spawn_libation_sync_job(state.clone(), job_id.clone());
    }
    Ok(Json(JobCreated { job_id }))
}

pub(crate) async fn reserve_manual_libation_refresh(
    state: &AppState,
    auth: &AuthUser,
) -> Result<(String, bool), ApiError> {
    if auth.is_admin {
        return Ok(create_queued_job(state, "libation-sync", None).await);
    }

    // Make the queued job visible before another reader checks the quota. If
    // these operations interleave, duplicate clicks can consume all the slots
    // and one can receive a 429 even though it would only join this job.
    let _reservation_guard = state.libation_refresh_reservation_lock.lock().await;

    if let Some(job_id) = active_libation_sync_job(state).await {
        return Ok((job_id, false));
    }

    let now = unix_now_seconds();
    let refresh_limit = state.libation_config.reader_refreshes_per_hour;
    let refresh_limit_count = usize::try_from(refresh_limit).unwrap_or(usize::MAX);

    // The slot is reserved before the job is created rather than recorded
    // after it. Checking the quota and taking the slot happen in one locked
    // step, so two simultaneous refreshes cannot both pass a quota with room
    // for one. If no job actually starts, the slot is handed back below.
    if refresh_limit > 0 {
        state
            .libation_refreshes
            .mutate(|refreshes| {
                for timestamps in refreshes.manual_refreshes.values_mut() {
                    timestamps.retain(|timestamp| {
                        now.saturating_sub(*timestamp) < LIBATION_READER_REFRESH_WINDOW_SECONDS
                    });
                }
                refreshes
                    .manual_refreshes
                    .retain(|_, timestamps| !timestamps.is_empty());

                let timestamps = refreshes
                    .manual_refreshes
                    .entry(auth.id.clone())
                    .or_default();
                if timestamps.len() >= refresh_limit_count
                    && let Some(first_refresh) = timestamps.first()
                {
                    let elapsed = now.saturating_sub(*first_refresh);
                    let remaining_minutes =
                        (LIBATION_READER_REFRESH_WINDOW_SECONDS - elapsed).div_ceil(60);
                    return Err(ApiError::too_many_requests(format!(
                        "You have used all {refresh_limit} Audible refreshes for this hour. Try again in {remaining_minutes} minute{}.",
                        if remaining_minutes == 1 { "" } else { "s" }
                    )));
                }
                timestamps.push(now);
                Ok(())
            })
            .await?;
    }

    let (job_id, created) = create_queued_job(state, "libation-sync", None).await;
    if !created && refresh_limit > 0 {
        // An existing job was joined instead of a new one starting, so the
        // reservation is released rather than counted against the reader.
        let released = state
            .libation_refreshes
            .mutate(|refreshes| {
                if let Some(timestamps) = refreshes.manual_refreshes.get_mut(&auth.id)
                    && let Some(index) = timestamps.iter().rposition(|timestamp| *timestamp == now)
                {
                    timestamps.remove(index);
                }
                Ok(())
            })
            .await;
        if let Err(error) = released {
            tracing::warn!(
                "failed to release an unused Libation refresh slot: {}",
                error.message
            );
        }
    }
    Ok((job_id, created))
}

pub(crate) async fn active_libation_sync_job(state: &AppState) -> Option<String> {
    active_job_id(&*state.jobs.read().await, "libation-sync")
}

/// One `libationcli scan` run and the account it covered, when it covered
/// only one.
pub(crate) struct LibationScanAttempt {
    pub(crate) account: Option<String>,
    pub(crate) result: anyhow::Result<std::process::Output>,
    pub(crate) ownership: Option<HashMap<String, LegacyLibationOwnership>>,
}

impl LibationScanAttempt {
    #[cfg(test)]
    pub(crate) fn succeeded(&self) -> bool {
        matches!(&self.result, Ok(output) if output.status.success())
    }
}

/// Scans each account in a shared Libation profile separately. Libation keeps
/// one owner for a shared title and a combined scan can stop at an expired
/// login. Capturing each successful account's export before the next scan
/// preserves duplicate ownership and lets healthy accounts keep refreshing.
pub(crate) async fn scan_libation_profile(profile: &LibationProfile) -> Vec<LibationScanAttempt> {
    if profile.managed {
        return vec![LibationScanAttempt {
            account: None,
            result: run_libation(&profile.config, vec!["scan".to_string()]).await,
            ownership: None,
        }];
    }
    let accounts = list_libation_accounts(&profile.config)
        .await
        .unwrap_or_default();
    // `scan <id>` covers every marketplace an account is signed into, while
    // `list-accounts` prints one row per marketplace. Scan each account and
    // capture its export before the next scan reassigns any shared titles.
    let mut seen = HashSet::new();
    let enabled = accounts
        .iter()
        .filter(|account| {
            account.scan_library && seen.insert(account.account_id.to_ascii_lowercase())
        })
        .collect::<Vec<_>>();
    if enabled.is_empty() {
        return vec![LibationScanAttempt {
            account: None,
            result: run_libation(&profile.config, vec!["scan".to_string()]).await,
            ownership: None,
        }];
    }
    let mut attempts = Vec::with_capacity(enabled.len());
    for account in enabled {
        let result = run_libation(
            &profile.config,
            vec!["scan".to_string(), account.account_id.clone()],
        )
        .await;
        let (result, ownership) = match result {
            Ok(output) if output.status.success() => {
                match capture_legacy_ownership(profile, &account.account_id, &accounts).await {
                    Ok(ownership) => (Ok(output), Some(ownership)),
                    Err(error) => (Err(error), None),
                }
            }
            other => (other, None),
        };
        attempts.push(LibationScanAttempt {
            account: Some(
                account
                    .name
                    .clone()
                    .unwrap_or_else(|| account.account_id.clone()),
            ),
            result,
            ownership,
        });
    }
    attempts
}

pub(super) async fn capture_legacy_ownership(
    profile: &LibationProfile,
    account_id: &str,
    accounts: &[LibationAccount],
) -> anyhow::Result<HashMap<String, LegacyLibationOwnership>> {
    let mut ownership = accounts
        .iter()
        .filter(|account| account.account_id.eq_ignore_ascii_case(account_id))
        .map(|account| {
            (
                account.id.clone(),
                LegacyLibationOwnership {
                    account_id: account.account_id.clone(),
                    locale: account.locale.clone(),
                    asins: Vec::new(),
                    purchased_asins: Some(Vec::new()),
                },
            )
        })
        .collect::<HashMap<_, _>>();
    let books = export_libation_books(profile)
        .await
        .map_err(|error| anyhow::anyhow!(error.message))?;
    for book in books {
        if let Some(row) = ownership.get_mut(&book.profile_id)
            && !row
                .asins
                .iter()
                .any(|asin| asin.eq_ignore_ascii_case(&book.asin))
        {
            if is_libation_purchase(&book) {
                row.purchased_asins
                    .get_or_insert_with(Vec::new)
                    .push(book.asin.clone());
            }
            row.asins.push(book.asin);
        }
    }
    Ok(ownership)
}

pub(super) async fn record_legacy_ownership(
    state: &AppState,
    ownership: HashMap<String, LegacyLibationOwnership>,
) -> Result<(), ApiError> {
    state
        .libation_refreshes
        .mutate(|refreshes| {
            refreshes.legacy_ownership.extend(ownership);
            Ok(())
        })
        .await
}

/// On upgrade, save the owners already recorded by Libation before the first
/// account-specific scan can replace them. A broken login cannot be scanned
/// again, but its previously recorded books should remain visible.
pub(super) async fn preserve_unscanned_legacy_ownership(
    state: &AppState,
    profile: &LibationProfile,
) -> Result<(), ApiError> {
    let known = state
        .libation_refreshes
        .read()
        .await
        .legacy_ownership
        .keys()
        .cloned()
        .collect::<HashSet<_>>();
    let mut ownership = HashMap::<String, LegacyLibationOwnership>::new();
    for book in export_libation_books(profile).await? {
        if !book.profile_id.starts_with("legacy-") || known.contains(&book.profile_id) {
            continue;
        }
        let purchased = is_libation_purchase(&book);
        let Some(account_id) = book.account_id else {
            continue;
        };
        let row = ownership
            .entry(book.profile_id)
            .or_insert_with(|| LegacyLibationOwnership {
                account_id,
                locale: book.locale.unwrap_or_default(),
                asins: Vec::new(),
                purchased_asins: Some(Vec::new()),
            });
        if !row
            .asins
            .iter()
            .any(|asin| asin.eq_ignore_ascii_case(&book.asin))
        {
            if purchased {
                row.purchased_asins
                    .get_or_insert_with(Vec::new)
                    .push(book.asin.clone());
            }
            row.asins.push(book.asin);
        }
    }
    if ownership.is_empty() {
        return Ok(());
    }
    record_legacy_ownership(state, ownership).await
}

pub(super) async fn record_selected_legacy_ownership(
    state: &AppState,
    profile: &LibationProfile,
    account_id: &str,
    asin: &str,
) -> anyhow::Result<()> {
    let accounts = match list_libation_accounts(&profile.config).await {
        Ok(accounts) => accounts,
        Err(LibationAccountListError::Run(error)) => return Err(error),
        Err(LibationAccountListError::Failed(_)) => {
            anyhow::bail!("Could not list Audible accounts after scanning.")
        }
    };
    let ownership = capture_legacy_ownership(profile, account_id, &accounts).await?;
    if ownership.is_empty() {
        anyhow::bail!("Could not identify the selected Audible account.");
    }
    if !ownership.get(&profile.id).is_some_and(|row| {
        row.asins
            .iter()
            .any(|owned| owned.eq_ignore_ascii_case(asin))
    }) {
        anyhow::bail!("{asin} was not found in the selected Audible account's library.");
    }
    record_legacy_ownership(state, ownership)
        .await
        .map_err(|error| anyhow::anyhow!(error.message))?;
    invalidate_libation_export_cache(state).await;
    Ok(())
}

pub(crate) fn spawn_libation_sync_job(state: AppState, job_id: String) {
    let shutdown = state.shutdown.subscribe();
    tokio::spawn(run_job(state.clone(), job_id.clone(), async move {
        let _libation_guard = acquire_libation_job_lock(&state).await;
        update_job_running(&state, &job_id).await;
        update_job_output(&state, &job_id, "Starting Libation library scan.\n").await;
        fill_libation_exports(&state).await;
        let profiles = all_libation_profiles(&state).await;
        let mut failures = Vec::new();
        let mut successful_profiles = HashSet::new();
        let mut exit_code = Some(0);
        for profile in profiles {
            update_job_output(&state, &job_id, &format!("\nChecking {}.\n", profile.name)).await;
            if !profile.managed
                && let Err(error) = preserve_unscanned_legacy_ownership(&state, &profile).await
            {
                failures.push(format!(
                    "Could not preserve existing {} ownership: {}",
                    profile.name, error.message
                ));
            }
            for attempt in scan_libation_profile(&profile).await {
                let name = attempt.account.as_deref().unwrap_or(&profile.name);
                if let Some(account) = &attempt.account {
                    update_job_output(&state, &job_id, &format!("Scanning {account}.\n")).await;
                }
                match attempt.result {
                    Ok(output) if output.status.success() => {
                        append_job_command_output(&state, &job_id, &output).await;
                        if profile.managed {
                            successful_profiles.insert(profile.id.clone());
                        }
                        if let Some(ownership) = &attempt.ownership {
                            successful_profiles.extend(ownership.keys().cloned());
                        }
                        if let Some(ownership) = attempt.ownership
                            && let Err(error) = record_legacy_ownership(&state, ownership).await
                        {
                            failures.push(format!(
                                "Could not save {name} ownership: {}",
                                error.message
                            ));
                        }
                        if profile.managed {
                            mark_managed_libation_account_refreshed(&state, &profile.id).await;
                        }
                    }
                    Ok(output) => {
                        exit_code = output.status.code();
                        append_job_command_output(&state, &job_id, &output).await;
                        let message = format!("{name} could not be refreshed.");
                        if profile.managed {
                            mark_managed_libation_account_error(
                                &state,
                                &profile.id,
                                &command_output_text(&output),
                            )
                            .await;
                        }
                        failures.push(message);
                    }
                    Err(error) => {
                        exit_code = None;
                        if profile.managed {
                            mark_managed_libation_account_error(
                                &state,
                                &profile.id,
                                &error.to_string(),
                            )
                            .await;
                        }
                        failures.push(format!("{name}: {error}"));
                    }
                }
            }
        }
        if *shutdown.borrow() {
            return;
        }
        if let Err(error) =
            crate::libation_recovery::queue_new_purchases(&state, &successful_profiles).await
        {
            failures.push(format!("Automatic imports: {}", error.message));
        }
        invalidate_libation_export_cache(&state).await;
        if failures.is_empty() {
            record_successful_libation_scan(&state).await;
            update_job_finished(&state, &job_id, "completed", exit_code, None).await;
        } else {
            update_job_finished(
                &state,
                &job_id,
                "failed",
                exit_code,
                Some(failures.join(" ")),
            )
            .await;
        }
    }));
}

pub(crate) async fn mark_managed_libation_account_refreshed(state: &AppState, profile_id: &str) {
    update_managed_account_logged(state, profile_id, "Libation refresh health", |account| {
        account.authenticated = true;
        account.connection_state = "connected".to_string();
        account.last_successful_refresh = Some(now_unix_string());
        account.last_error = None;
    })
    .await;
}

pub(crate) async fn record_successful_libation_scan(state: &AppState) {
    let stored = state
        .libation_refreshes
        .mutate(|refreshes| {
            refreshes.last_successful_scan = Some(unix_now_seconds());
            Ok(())
        })
        .await;
    if let Err(error) = stored {
        tracing::warn!(
            "failed to persist successful Libation refresh: {}",
            error.message
        );
    }
}

pub(crate) fn schedule_automatic_libation_refresh(state: AppState) {
    let Some(interval_hours) = state.libation_config.auto_refresh_hours else {
        return;
    };
    if !state.libation_config.enabled() {
        return;
    }

    let mut shutdown = state.shutdown.subscribe();
    let server = crate::library_migration::LiveServer::new(state);
    tokio::spawn(async move {
        let interval_seconds = interval_hours.saturating_mul(60 * 60);
        let poll_seconds = interval_seconds.clamp(1, LIBATION_REFRESH_SCHEDULER_POLL_SECONDS);
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(poll_seconds));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        // A refresh that keeps failing (say, an account that needs a fresh
        // sign-in) would otherwise be retried on every poll. Each failure
        // doubles the wait before the next attempt, up to the refresh
        // interval itself; a success resets it.
        let mut consecutive_failures: u32 = 0;
        let mut last_attempt: Option<std::time::Instant> = None;
        loop {
            tokio::select! {
                biased;
                _ = crate::wait_for_shutdown(&mut shutdown) => return,
                _ = timer.tick() => {},
            }
            let state = server.snapshot();
            let due = {
                let refreshes = state.libation_refreshes.read().await;
                refreshes
                    .last_successful_scan
                    .is_none_or(|last| unix_now_seconds().saturating_sub(last) >= interval_seconds)
            };
            if !due {
                continue;
            }
            let backoff_seconds = poll_seconds
                .saturating_mul(1u64 << consecutive_failures.min(20))
                .min(interval_seconds);
            if last_attempt.is_some_and(|attempt| {
                attempt.elapsed() < std::time::Duration::from_secs(backoff_seconds)
            }) {
                continue;
            }

            let (job_id, created) = create_queued_job(&state, "libation-sync", None).await;
            if created {
                tracing::info!(
                    interval_hours,
                    "starting scheduled Libation library refresh"
                );
                last_attempt = Some(std::time::Instant::now());
                spawn_libation_sync_job(state.clone(), job_id.clone());
                let completed = tokio::select! {
                    biased;
                    _ = crate::wait_for_shutdown(&mut shutdown) => return,
                    completed = await_job_outcome(&state, &job_id) => completed,
                };
                if completed {
                    consecutive_failures = 0;
                } else {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                }
            }
        }
    });
}
