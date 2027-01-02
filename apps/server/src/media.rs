//! Serving the audio: track streaming with range support, readalong
//! companions, cover art, and whole-book archive downloads.

use crate::*;
use axum::body::Bytes;
use open_connections::ClientConnection;

// ReaderStream otherwise reads in very small chunks. A larger media chunk
// keeps browser buffers supplied through brief scheduler or network jitter,
// which matters more as playback speed increases.
pub(crate) const MEDIA_STREAM_BUFFER_CAPACITY: usize = 256 * 1024;

/// A cover requested without the current revision, or under a revision
/// that has since been replaced, is checked with the server before use.
pub(crate) const COVER_CACHE_CONTROL: &str = "private, no-cache";

/// A cover URL carrying the current `?v=` revision names those exact bytes:
/// a replaced cover gets a new revision and so a new URL. The client may keep
/// it without asking again, so reopening the app shows covers from its cache
/// even before the server answers.
pub(crate) const VERSIONED_COVER_CACHE_CONTROL: &str = "private, max-age=31536000, immutable";

/// Whether the request's `v` query parameter names the cover being served.
fn requests_current_cover(query: Option<&str>, etag: &str) -> bool {
    let current = etag.trim_matches('"');
    !current.is_empty()
        && query.is_some_and(|query| {
            query
                .split('&')
                .any(|pair| pair.strip_prefix("v=") == Some(current))
        })
}

/// Track streams and downloads carry the listener's media token in the URL,
/// so a shared cache must never hold one.
pub(crate) const MEDIA_CACHE_CONTROL: &str = "private";

/// Companion documents and sync maps are held by the browser and checked
/// against the file before use, so reopening a book costs a small
/// conditional request rather than the whole ebook again.
pub(crate) const COMPANION_CACHE_CONTROL: &str = "private, no-cache";

/// Whether a served file may be kept by the client between requests.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileCaching {
    /// Streamed media: never stored, never revalidated.
    Private,
    /// Native audio can request a compact MP4 sample index. Unsupported files
    /// retain their ordinary byte representation.
    CompactAudio,
    /// Kept and revalidated with a content `ETag`.
    Revalidated,
}

/// Distinguishes two EPUB archives inside an entry's validator. The entry
/// CRC already changes with that member's bytes; length and mtime only
/// separate archives that share one. They are not a validator for a whole
/// file — a same-sized rewrite can land in the timestamp tick the file
/// already has — so those responses use [`content_etag`].
pub(crate) fn file_etag(metadata: &std::fs::Metadata) -> Option<String> {
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "\"{:x}-{:x}\"",
        metadata.len(),
        modified.as_nanos()
    ))
}

/// Validator for resuming a download of a file too large to hash, sent so a
/// client can ask for the rest with `If-Range`. Length and mtime miss a
/// same-sized rewrite inside one timestamp tick; rewrites here (faststart, a
/// replaced track) finish far later than the tick the file already had.
/// `removed` separates the compact view of an MP4 from the file as stored,
/// since the same file is served as either byte stream.
fn resume_etag(metadata: &std::fs::Metadata, removed: u64) -> Option<String> {
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "\"{:x}-{:x}-{:x}\"",
        metadata.len(),
        modified.as_nanos(),
        removed
    ))
}

/// `If-Range` allows the range only for the exact strong validator this
/// response carries. A date, a weak tag or a file with no validator never
/// matches, so the client gets the whole current file.
fn if_range_allows_range(headers: &HeaderMap, validator: Option<&str>) -> bool {
    let Some(value) = headers.get(axum::http::header::IF_RANGE) else {
        return true;
    };
    match (value.to_str(), validator) {
        (Ok(value), Some(validator)) => !validator.starts_with("W/") && value.trim() == validator,
        _ => false,
    }
}

const MAX_ETAG_BYTES: u64 = 32 * 1024 * 1024;
static ETAG_SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

/// ETag for a file a client is allowed to revalidate.
///
/// The tag is a hash of the bytes this response will send. Length and
/// modification time stay put when a same-sized replacement is written
/// during the timestamp tick already recorded on the file, which is several
/// milliseconds on ordinary disks, and a client offering the old tag would
/// then be told its copy was still current.
fn content_etag(file: &std::fs::File) -> io::Result<Option<String>> {
    // Large companions remain streamable without conditional validation.
    if file.metadata()?.len() > MAX_ETAG_BYTES {
        return Ok(None);
    }
    let mut source = file.try_clone()?;
    std::io::Seek::seek(&mut source, std::io::SeekFrom::Start(0))?;
    let mut source = std::io::Read::take(source, MAX_ETAG_BYTES + 1);
    let mut total = 0;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let amount = std::io::Read::read(&mut source, &mut buffer)?;
        if amount == 0 {
            break;
        }
        total += amount as u64;
        if total > MAX_ETAG_BYTES {
            return Ok(None);
        }
        hasher.update(&buffer[..amount]);
    }
    Ok(Some(format!("\"{}\"", hex_digest(hasher.finalize()))))
}

pub(crate) async fn get_cover_art(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let library = state.library.read().await;
    let cover = library
        .cover_art
        .get(&book_id)
        .ok_or(ApiError::not_found("Cover art not found"))?;
    let cache_control = if requests_current_cover(query.as_deref(), &cover.etag) {
        VERSIONED_COVER_CACHE_CONTROL
    } else {
        COVER_CACHE_CONTROL
    };
    let original = cover.clone();
    drop(library);
    let resized = if let Some(variant) = requested_cover_variant(query.as_deref()) {
        // Unsupported originals remain available rather than breaking artwork
        // that the browser can display but our bounded raster decoder cannot.
        covers::resized_cover(
            &state.covers_dir,
            &state.library_root,
            &book_id,
            &original,
            variant,
        )
        .await
        .ok()
    } else {
        None
    };
    let (cover, bytes) = match resized {
        Some((cover, bytes)) => (cover, Some(bytes)),
        None => (original, None),
    };

    if if_none_match_matches(&headers, &cover.etag) {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(ETAG, cover.etag.clone())
            .header(CACHE_CONTROL, cache_control)
            .body(Body::empty())?);
    }

    let response = Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, &cover.mime_type)
        .header(CONTENT_LENGTH, cover.len.to_string())
        .header(ETAG, &cover.etag)
        .header(CACHE_CONTROL, cache_control);
    let bytes = match bytes {
        Some(bytes) => bytes,
        None => {
            let roots = [state.covers_dir.clone(), state.library_root.clone()];
            tokio::task::spawn_blocking(move || covers::read_original_cover(&cover, &roots))
                .await
                .map_err(|error| ApiError::internal(error.to_string()))??
        }
    };
    Ok(response.body(Body::from(bytes))?)
}

fn requested_cover_variant(query: Option<&str>) -> Option<covers::CoverVariant> {
    let query = query?;
    for pair in query.split('&') {
        if pair == "size=thumb" {
            return Some(covers::CoverVariant::Thumb);
        }
        if pair == "size=display" {
            return Some(covers::CoverVariant::Display);
        }
        if let Some(raw_width) = pair.strip_prefix("width=")
            && let Ok(width) = raw_width.parse::<u32>()
            && width > 0
        {
            return Some(if width <= 400 {
                covers::CoverVariant::Thumb
            } else {
                covers::CoverVariant::Display
            });
        }
    }
    None
}

pub(crate) fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|candidate| candidate.trim())
        .any(|candidate| candidate == "*" || candidate.trim_start_matches("W/") == etag)
}

pub(crate) async fn get_reading_file(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let file_path = {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        let reading_file = book
            .reading_file
            .as_ref()
            .ok_or(ApiError::not_found("Readalong file not found"))?;
        library
            .reading_paths
            .get(&reading_file.id)
            .cloned()
            .ok_or(ApiError::not_found("Readalong path not found"))?
    };
    serve_companion_document(&state, &file_path, headers).await
}

/// Any companion beside the book — the text, a picture supplement, or a
/// loose image — by the id the book response gave it.
pub(crate) async fn get_companion_file(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, companion_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let file_path = {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        book.companions
            .iter()
            .find(|companion| companion.id == companion_id)
            .ok_or(ApiError::not_found("Companion file not found"))?;
        library
            .reading_paths
            .get(&companion_id)
            .cloned()
            .ok_or(ApiError::not_found("Companion path not found"))?
    };
    serve_companion_document(&state, &file_path, headers).await
}

/// How many EPUB members may be open and decompressing at once. A slot costs
/// one blocking worker and a few chunks of expanded data, so the total stays
/// small on modest hardware however many requests arrive together.
pub(crate) const EPUB_ENTRY_CONCURRENCY: usize = 8;

/// How many of those slots one account may hold. A reader who takes a chapter
/// a chunk at a time keeps a slot for as long as they like, so no account may
/// have them all: the rest stay free for everyone else.
pub(crate) const EPUB_ENTRY_ACCOUNT_CONCURRENCY: usize = 4;

pub(crate) const EPUB_ENTRY_CHUNK_BYTES: usize = 64 * 1024;

/// How long a reader may leave a chunk untaken before its slot is reclaimed.
/// A phone that sleeps mid-chapter keeps its connection open for minutes; it
/// must not keep the other readers waiting that long.
pub(crate) const EPUB_ENTRY_STALL: Duration = Duration::from_secs(30);

/// Read just one ZIP member. No extraction directory or whole-book allocation:
/// even a large illustrated EPUB sends only the requested chapter or image,
/// and that is decompressed a chunk at a time as the client takes it.
pub(crate) async fn get_epub_entry(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, companion_id, entry_path)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    if entry_path.is_empty()
        || entry_path.starts_with('/')
        || entry_path.contains('\\')
        || entry_path.split('/').any(|part| part == "..")
    {
        return Err(ApiError::bad_request("Invalid EPUB entry path"));
    }
    let path = {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        book.companions
            .iter()
            .find(|file| file.id == companion_id && file.extension.eq_ignore_ascii_case("epub"))
            .ok_or(ApiError::not_found("EPUB companion not found"))?;
        library
            .reading_paths
            .get(&companion_id)
            .cloned()
            .ok_or(ApiError::not_found("EPUB path not found"))?
    };
    // Requests beyond either limit queue here, before any blocking work or
    // allocation exists for them. The account's own limit comes first, so a
    // request waiting on it holds none of the server's slots. The permits
    // then travel with that work rather than with this future, so a request
    // abandoned mid-read still counts until its archive is closed.
    let unavailable = |_| ApiError::internal("EPUB entry workers are unavailable.");
    let permit = (
        account_slots(
            &state.epub_entry_account_slots,
            &auth.id,
            EPUB_ENTRY_ACCOUNT_CONCURRENCY,
        )
        .await
        .acquire_owned()
        .await
        .map_err(unavailable)?,
        state
            .epub_entry_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(unavailable)?,
    );
    let root = state.library_root.clone();
    let (response, member) = tokio::task::spawn_blocking(move || {
        let (file, metadata) = open_contained_file(&path, &[root])
            .map_err(|_| ApiError::not_found("EPUB not found"))?;
        let mut archive =
            open_zip_file(file).map_err(|_| ApiError::bad_request("Invalid EPUB archive"))?;
        let index = archive
            .index_for_name(&entry_path)
            .ok_or(ApiError::not_found("EPUB entry not found"))?;
        let (size, crc32) = {
            let entry = archive
                .by_index(index)
                .map_err(|_| ApiError::not_found("EPUB entry not found"))?;
            const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
            if entry.is_dir() || entry.size() > MAX_ENTRY_BYTES {
                return Err(ApiError::bad_request(
                    "EPUB entry is too large or is a directory",
                ));
            }
            (entry.size(), entry.crc32())
        };
        let etag = file_etag(&metadata)
            .map(|value| format!("\"{}-{:x}-{:x}\"", value.trim_matches('"'), crc32, size));
        let mut response = Response::builder()
            .header(CACHE_CONTROL, COMPANION_CACHE_CONTROL)
            .header("x-content-type-options", "nosniff")
            .header("referrer-policy", "no-referrer")
            // An entry opened directly must never run library-provided scripts.
            .header(
                "content-security-policy",
                "sandbox; default-src 'none'; style-src 'unsafe-inline'",
            );
        if let Some(etag) = etag.as_deref() {
            response = response.header(ETAG, etag);
            if if_none_match_matches(&headers, etag) {
                return Ok((response.status(StatusCode::NOT_MODIFIED), None));
            }
        }
        let content_type = mime_guess::from_path(&entry_path)
            .first_or_octet_stream()
            .to_string();
        Ok((
            response
                .header(CONTENT_TYPE, content_type)
                .header(CONTENT_LENGTH, size),
            Some((archive, index, size, permit)),
        ))
    })
    .await
    .map_err(|error| ApiError::internal(format!("Could not read EPUB entry: {error}")))??;
    let Some((mut archive, index, size, permit)) = member else {
        return Ok(response.body(Body::empty())?);
    };

    // One chunk waits in the channel while the next is decompressed; the
    // worker goes no further until the client has taken it.
    let (chunks, receiver) = tokio::sync::mpsc::channel(1);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut send = |chunk| {
            runtime
                .block_on(chunks.send_timeout(chunk, EPUB_ENTRY_STALL))
                .is_ok()
        };
        // Whatever stops the worker early, it says nothing to the client: the
        // response then ends short of its declared size, and its reader turns
        // that into an error.
        if let Err(error) = read_epub_entry(&mut archive, index, size, &mut send) {
            tracing::warn!("could not read EPUB entry: {error}");
        }
    });
    Ok(response.body(Body::from_stream(ReaderStream::with_capacity(
        ChunkReader {
            chunks: receiver,
            chunk: Bytes::new(),
            remaining: size,
        },
        EPUB_ENTRY_CHUNK_BYTES,
    )))?)
}

/// Only accounts with a request waiting or being served are kept.
async fn account_slots(
    accounts: &Mutex<HashMap<String, Arc<Semaphore>>>,
    user_id: &str,
    limit: usize,
) -> Arc<Semaphore> {
    let mut accounts = accounts.lock().await;
    // Every permit and every waiting request holds a reference of its own.
    accounts.retain(|_, slots| Arc::strong_count(slots) > 1);
    accounts
        .entry(user_id.to_string())
        .or_insert_with(|| Arc::new(Semaphore::new(limit)))
        .clone()
}

/// Decompress one member in chunks, handing each to `send` before reading the
/// next. Stops early, without an error, once `send` reports the client gone
/// or no longer reading.
fn read_epub_entry(
    archive: &mut zip::ZipArchive<std::fs::File>,
    index: usize,
    size: u64,
    send: &mut impl FnMut(Bytes) -> bool,
) -> io::Result<()> {
    let mut entry = archive.by_index(index).map_err(io::Error::other)?;
    let mut sent = 0_u64;
    loop {
        let mut chunk = Vec::with_capacity(EPUB_ENTRY_CHUNK_BYTES);
        let read = Read::by_ref(&mut entry)
            .take(EPUB_ENTRY_CHUNK_BYTES as u64)
            .read_to_end(&mut chunk)?;
        sent += read as u64;
        // The header's size was checked against the limit and promised as the
        // Content-Length; a member that expands past it is not to be trusted.
        // One that fills its last chunk exactly has not reached its end yet,
        // which is where the checksum is compared, so look one byte further
        // before sending what would complete the response.
        if sent > size || (sent == size && entry.read(&mut [0])? != 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "EPUB entry is larger than its header declares",
            ));
        }
        if read == 0 || !send(chunk.into()) {
            return Ok(());
        }
    }
}

/// The client's end of a response that a worker of its own reads ahead, one
/// chunk at a time: an EPUB member being decompressed, or a book archive.
struct ChunkReader {
    chunks: tokio::sync::mpsc::Receiver<Bytes>,
    chunk: Bytes,
    /// How much of the declared size has yet to be handed to the client.
    remaining: u64,
}

impl tokio::io::AsyncRead for ChunkReader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        if self.chunk.is_empty() {
            match std::task::ready!(self.chunks.poll_recv(context)) {
                Some(chunk) => self.chunk = chunk,
                // The worker stopped on damaged data or gave up on a reader
                // who had stalled. Compressed, a response that merely ended
                // here would pass for a complete one.
                None if self.remaining > 0 => {
                    return std::task::Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "response ended before its declared size",
                    )));
                }
                None => return std::task::Poll::Ready(Ok(())),
            }
        }
        let length = self.chunk.len().min(buffer.remaining());
        buffer.put_slice(&self.chunk.split_to(length));
        self.remaining -= length as u64;
        std::task::Poll::Ready(Ok(()))
    }
}

async fn serve_companion_document(
    state: &AppState,
    file_path: &FsPath,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let isolate_html = file_path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
        });
    let mut response = serve_file_response(
        file_path,
        &[&state.library_root],
        headers,
        None,
        FileCaching::Revalidated,
    )
    .await?;
    // Companion files come from the audiobook library, not the application
    // bundle, so no readalong type may be re-interpreted as active content —
    // a .txt sniffed as HTML is exactly what this prevents.
    response.headers_mut().insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    if isolate_html {
        // Keep markup inert even when a listener chooses "Open" and views the
        // document outside the sandboxed inline frame.
        response.headers_mut().insert(
            "content-security-policy",
            HeaderValue::from_static(
                "sandbox; default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:",
            ),
        );
    }
    Ok(response)
}

pub(crate) async fn stream_track(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, track_id)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    connection: Option<Extension<Arc<ClientConnection>>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let file_path = {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        book.tracks
            .iter()
            .find(|candidate| candidate.id == track_id)
            .ok_or(ApiError::not_found("Track not found"))?;
        library
            .track_paths
            .get(&track_id)
            .cloned()
            .ok_or(ApiError::not_found("Track path not found"))?
    };

    let asks_for = |flag: &str| {
        query
            .as_deref()
            .is_some_and(|query| query.split('&').any(|part| part == flag))
    };
    let response = serve_file_response(
        &file_path,
        &[&state.library_root],
        headers,
        None,
        if asks_for("compact=1") {
            FileCaching::CompactAudio
        } else {
            FileCaching::Private
        },
    )
    .await?;
    // Downloads and other apps use this route too, and may only have stalled.
    // Only the web player says that it is playing.
    Ok(match connection {
        Some(Extension(connection)) if asks_for("play=1") => connection.watch_playback(response),
        _ => response,
    })
}

/// `mime_guess` types the MPEG-4 audio extensions in ways no client acts on:
/// `.m4b` and `.m4a` map to the unregistered `audio/m4b` and `audio/m4a`, and
/// `.mp4` maps to `video/mp4`. The track stream route carries no file extension
/// either, so a player that trusts `Content-Type` — iOS AVFoundation most of
/// all — is left with no usable hint about what it is being handed. Serve the
/// registered container type for all three and let every other extension keep
/// the guess, which is already correct for `mp3`, `flac`, `ogg`, and the rest.
pub(crate) fn media_content_type(file_path: &FsPath) -> String {
    let extension = file_path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();
    match extension.as_str() {
        "m4a" | "m4b" | "mp4" => "audio/mp4".to_string(),
        _ => mime_guess::from_path(file_path)
            .first_or_octet_stream()
            .to_string(),
    }
}

pub(crate) async fn serve_file_response(
    file_path: &FsPath,
    allowed_roots: &[&FsPath],
    headers: HeaderMap,
    content_disposition: Option<String>,
    caching: FileCaching,
) -> Result<Response, ApiError> {
    let file_path = file_path.to_path_buf();
    let path_for_open = file_path.clone();
    let allowed_roots = allowed_roots
        .iter()
        .map(|root| root.to_path_buf())
        .collect::<Vec<_>>();
    let revalidated = caching == FileCaching::Revalidated;
    // Waits rather than refusing: a reader opening a book fetches its sync
    // map and companions together, and the route's request timeout already
    // bounds how long a queued request can sit here.
    let hash_permit = if revalidated {
        Some(
            ETAG_SLOTS
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| ApiError::internal("Companion validation is unavailable"))?,
        )
    } else {
        None
    };
    let (file, metadata, etag, compact) =
        tokio::task::spawn_blocking(move || -> Result<_, ApiError> {
            // The blocking hash retains its slot if the request is cancelled.
            let _permit = hash_permit;
            let (mut file, metadata) = open_contained_file(&path_for_open, &allowed_roots)
                .map_err(|_| ApiError::not_found("Media file not found"))?;
            // Hashed on this blocking thread: a long sync map or ebook must not
            // stall the runtime, and the hash has to be known before the status
            // line so a matching tag can answer 304 without the body.
            let etag = if revalidated {
                content_etag(&file).map_err(|error| {
                    ApiError::internal(format!("Could not read media file: {error}"))
                })?
            } else {
                None
            };
            let compact =
                if caching == FileCaching::CompactAudio && faststart::is_mp4_file(&path_for_open) {
                    compact_audio::cached_header(&mut file, &metadata)?
                } else {
                    None
                };
            Ok((file, metadata, etag, compact))
        })
        .await
        .map_err(|error| ApiError::internal(format!("Could not open media file: {error}")))??;
    let removed = compact.as_ref().map_or(0, |header| header.removed);
    let file_size = metadata.len() - removed;
    // Companions keep their content hash (or none when too large to hash);
    // audio gets a cheaper validator so an interrupted download can resume.
    let validator = if revalidated {
        etag.clone()
    } else {
        resume_etag(&metadata, removed)
    };
    let content_type = media_content_type(&file_path);
    let cache_control = match caching {
        FileCaching::Private | FileCaching::CompactAudio => MEDIA_CACHE_CONTROL,
        FileCaching::Revalidated => COMPANION_CACHE_CONTROL,
    };
    // The client already holds this exact file; a range of it is moot.
    if let Some(etag) = etag.as_deref()
        && if_none_match_matches(&headers, etag)
    {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(ETAG, etag)
            .header(CACHE_CONTROL, cache_control)
            .body(Body::empty())?);
    }
    // A range this server cannot serve (another unit, several ranges, a
    // malformed spec) is ignored and the whole file goes out, as RFC 9110
    // allows; only a well-formed byte range outside the file earns a 416.
    // Checked before the range itself: a changed file answers 200 with the
    // whole body, not a 416 for a range of the old one.
    let range_header = if if_range_allows_range(&headers, validator.as_deref()) {
        headers.get(RANGE)
    } else {
        None
    };
    let requested_range = match range_header {
        None => None,
        Some(value) => match value
            .to_str()
            .map(|value| parse_byte_range(value, file_size))
        {
            Ok(ByteRange::Satisfiable(start, end)) => Some((start, end)),
            Ok(ByteRange::Unsatisfiable) => return range_not_satisfiable_response(file_size),
            Ok(ByteRange::Unsupported) | Err(_) => None,
        },
    };
    if file_size == 0 {
        let mut response = Response::builder()
            .status(StatusCode::OK)
            .header(ACCEPT_RANGES, "bytes")
            .header(CONTENT_TYPE, content_type)
            .header(CONTENT_LENGTH, "0")
            .header(CACHE_CONTROL, cache_control);
        if let Some(content_disposition) = content_disposition {
            response =
                response.header(axum::http::header::CONTENT_DISPOSITION, content_disposition);
        }
        return Ok(response.body(Body::empty())?);
    }

    let (status, start, end) = match requested_range {
        Some(range) => (StatusCode::PARTIAL_CONTENT, range.0, range.1),
        None => (StatusCode::OK, 0, file_size - 1),
    };

    let mut file = fs::File::from_std(file);
    let prefix = compact
        .as_ref()
        .filter(|header| start < header.bytes.len() as u64)
        .map(|header| {
            let stop = (end + 1).min(header.bytes.len() as u64) as usize;
            header.bytes.slice(start as usize..stop)
        })
        .unwrap_or_default();
    let disk_length = end - start + 1 - prefix.len() as u64;
    if disk_length > 0 {
        file.seek(SeekFrom::Start(start + prefix.len() as u64 + removed))
            .await?;
    }
    let reader =
        tokio::io::AsyncReadExt::chain(std::io::Cursor::new(prefix), file.take(disk_length));
    let stream = ReaderStream::with_capacity(reader, MEDIA_STREAM_BUFFER_CAPACITY);
    let body = Body::from_stream(stream);

    let mut response = Response::builder()
        .status(status)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_TYPE, content_type)
        .header(CONTENT_LENGTH, (end - start + 1).to_string())
        .header(CACHE_CONTROL, cache_control);
    if let Some(validator) = validator {
        response = response.header(ETAG, validator);
    }

    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {start}-{end}/{file_size}"));
    }
    if let Some(content_disposition) = content_disposition {
        response = response.header(axum::http::header::CONTENT_DISPOSITION, content_disposition);
    }

    Ok(response.body(body)?)
}

pub(crate) fn open_contained_file(
    file_path: &FsPath,
    allowed_roots: &[PathBuf],
) -> anyhow::Result<(std::fs::File, std::fs::Metadata)> {
    if std::fs::symlink_metadata(file_path)?
        .file_type()
        .is_symlink()
    {
        anyhow::bail!("symbolic links are not valid media files");
    }

    let canonical_path = std::fs::canonicalize(file_path)?;
    // A root that does not exist yet (the sync directory on a server that has
    // never aligned a book) drops out rather than failing every lookup. This
    // only ever shrinks the allowed set.
    let canonical_roots = allowed_roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .collect::<Vec<_>>();
    if !canonical_roots
        .iter()
        .any(|root| canonical_path != *root && canonical_path.starts_with(root))
    {
        anyhow::bail!("media file is outside an approved root");
    }

    let file = std::fs::File::open(&canonical_path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        anyhow::bail!("media path is not a regular file");
    }

    // Re-resolve and compare an independently opened handle after opening the
    // file. This rejects a pathname that was exchanged between validation and
    // use, while callers continue streaming from the already validated handle.
    let resolved_after_open = std::fs::canonicalize(file_path)?;
    if resolved_after_open != canonical_path
        || !canonical_roots
            .iter()
            .any(|root| resolved_after_open != *root && resolved_after_open.starts_with(root))
    {
        anyhow::bail!("media path changed during validation");
    }
    let opened_handle = FileHandle::from_file(file.try_clone()?)?;
    let current_handle = FileHandle::from_path(&resolved_after_open)?;
    if opened_handle != current_handle {
        anyhow::bail!("media file changed during validation");
    }

    Ok((file, metadata))
}

pub(crate) fn range_not_satisfiable_response(file_size: u64) -> Result<Response, ApiError> {
    Ok(Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(CONTENT_RANGE, format!("bytes */{file_size}"))
        .header(CONTENT_LENGTH, "0")
        .body(Body::empty())?)
}

/// Whether the download volume can hold `source` bytes of archive while
/// keeping `reserve` bytes free.
pub(crate) fn download_volume_has_capacity(available: u64, source: u64, reserve: u64) -> bool {
    source
        .checked_add(reserve)
        .is_some_and(|required| available >= required)
}

fn unique_download_entry_name(file_name: &str, used: &mut HashSet<String>) -> String {
    let name = sanitize_zip_entry(file_name);
    if used.insert(name.clone()) {
        return name;
    }
    let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    for suffix in 2.. {
        let candidate = if extension.is_empty() {
            format!("{stem} ({suffix})")
        } else {
            format!("{stem} ({suffix}).{extension}")
        };
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

pub(crate) async fn download_book(
    State(state): State<AppState>,
    method: Method,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let download_permit = download_slot(&state, &auth.id).await?;
    let (book_title, tracks) = {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        let tracks: Vec<(String, PathBuf)> = book
            .tracks
            .iter()
            .filter_map(|track| {
                library
                    .track_paths
                    .get(&track.id)
                    .cloned()
                    .map(|path| (track.file_name.clone(), path))
            })
            .collect();
        (book.title.clone(), tracks)
    };

    if tracks.is_empty() {
        return Err(ApiError::not_found("No tracks available for download"));
    }

    let library_root = state.library_root.clone();
    let sizing_root = library_root.clone();
    let (tracks, source_bytes) = tokio::task::spawn_blocking(move || {
        let mut source_bytes = 0_u64;
        let mut sized = Vec::with_capacity(tracks.len());
        for (file_name, path) in tracks {
            // Size the archive without keeping a handle per track: a book with
            // hundreds of chapter files would otherwise exhaust the process
            // descriptor limit. Each is opened and checked again when its turn
            // to be sent comes.
            let (file, metadata) = open_contained_file(&path, std::slice::from_ref(&sizing_root))?;
            source_bytes = source_bytes
                .checked_add(metadata.len())
                .ok_or_else(|| anyhow::anyhow!("The book is too large to archive."))?;
            sized.push((
                file_name,
                book_zip::TrackSource::new(path, &file, metadata)?,
            ));
        }
        Ok::<_, anyhow::Error>((sized, source_bytes))
    })
    .await
    .map_err(|error| ApiError::internal(error.to_string()))??;
    check_download_size(&state, source_bytes)?;

    let safe_filename = sanitize_filename(&book_title);
    let mut entry_names = HashSet::new();
    let mut paths = Vec::with_capacity(tracks.len());
    let mut files = Vec::with_capacity(tracks.len());
    for (file_name, source) in tracks {
        // Distinct source names can become identical after sanitizing.
        files.push((
            unique_download_entry_name(&file_name, &mut entry_names),
            source.size(),
        ));
        paths.push(source);
    }
    let zip = book_zip::StoredZip::new(files)?;
    let size = zip.size();
    // Nobody will read a body, so read no audio and keep no slot for one.
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        let (chunks, receiver) = tokio::sync::mpsc::channel(1);
        spawn_download(size, async move {
            let chunks = chunks;
            let permit = download_permit;
            match book_zip::send_stored_zip(zip, paths, library_root, &chunks).await {
                Ok(Some(last)) => send_last_chunk(&chunks, permit, last).await,
                Ok(None) => {}
                Err(error) => tracing::warn!("book download ended early: {error:#}"),
            }
        });
        download_body(receiver, size)
    };
    attachment_response(body, size, &safe_filename, "zip", "application/zip")
}

pub(crate) struct DownloadPermit {
    account: OwnedSemaphorePermit,
    global: OwnedSemaphorePermit,
}

pub(crate) async fn download_slot(
    state: &AppState,
    user_id: &str,
) -> Result<DownloadPermit, ApiError> {
    // An account may use half the slots, rounded up. Check it first so
    // repeated requests cannot fill the server's FIFO wait queue either.
    let account = account_slots(
        &state.download_account_slots,
        user_id,
        state.download_account_limit,
    )
    .await
    .try_acquire_owned()
    .map_err(|_| {
        ApiError::too_many_requests(
            "Your account already has the maximum number of archive downloads in progress.",
        )
    })?;
    // Give another reader a turn even on the default single-slot server.
    // Bound the wait so a busy server still responds promptly with Retry-After.
    let global = tokio::time::timeout(
        Duration::from_secs(RETRY_AFTER_SECONDS),
        state.download_task_slots.clone().acquire_owned(),
    ).await.map_err(|_| ApiError::too_many_requests(
        "The configured number of book archives are already being prepared or downloaded. Try again shortly.",
    ))?.map_err(|_| ApiError::service_unavailable("Downloads are shutting down."))?;
    Ok(DownloadPermit { account, global })
}

/// Whether the owner's limit allows a download of `source_bytes`.
fn check_download_size(state: &AppState, source_bytes: u64) -> Result<(), ApiError> {
    if let Some(limit) = state.max_book_download_bytes
        && source_bytes > limit
    {
        return Err(ApiError {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            message: format!(
                "Book downloads are limited to {} GiB.",
                limit / GIBIBYTE_BYTES
            ),
            retry_after_seconds: RETRY_AFTER_SECONDS,
        });
    }
    Ok(())
}

/// Whether a download that is built on disk first is allowed and has room.
pub(crate) fn check_download_capacity(state: &AppState, source_bytes: u64) -> Result<(), ApiError> {
    check_download_size(state, source_bytes)?;
    let available_bytes = available_space(&state.download_temp_dir)?;
    if !download_volume_has_capacity(available_bytes, source_bytes, state.min_download_free_bytes) {
        return Err(ApiError {
            status: StatusCode::INSUFFICIENT_STORAGE,
            message: format!(
                "Not enough archive space: this download needs {} GiB while preserving the configured {} GiB free-space reserve.",
                source_bytes.div_ceil(GIBIBYTE_BYTES),
                state.min_download_free_bytes / GIBIBYTE_BYTES
            ),
            retry_after_seconds: RETRY_AFTER_SECONDS,
        });
    }

    Ok(())
}

pub(crate) async fn archive_response(
    zip_path: tempfile::TempPath,
    download_permit: DownloadPermit,
    book_title: &str,
    extension: &str,
    content_type: &str,
) -> Result<Response, ApiError> {
    let file = fs::File::open(&zip_path).await?;
    let metadata = file.metadata().await?;
    let file_size = metadata.len();

    let safe_filename = sanitize_filename(book_title);
    let body = stall_limited_download(
        RemoveOnDropFile::guarded(file, zip_path, download_permit.global),
        download_permit.account,
        file_size,
    );
    attachment_response(body, file_size, &safe_filename, extension, content_type)
}

fn attachment_response(
    body: Body,
    size: u64,
    safe_filename: &str,
    extension: &str,
    content_type: &str,
) -> Result<Response, ApiError> {
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(CONTENT_LENGTH, size.to_string())
        .header(CACHE_CONTROL, MEDIA_CACHE_CONTROL)
        .header(
            axum::http::header::CONTENT_DISPOSITION,
            download_content_disposition(safe_filename, extension),
        )
        .body(body)?)
}

/// Grace for a phone switching networks, and the longest wait for one chunk.
pub(crate) const DOWNLOAD_STALL: Duration = Duration::from_secs(5 * 60);

/// The producer owns both permits even when the client stops polling the
/// response body. Allow one network handoff plus 64 KiB/s for the full
/// archive, capped at a day even when the download size limit is disabled.
fn spawn_download(size: u64, produce: impl Future<Output = ()> + Send + 'static) {
    let budget = DOWNLOAD_STALL + Duration::from_secs(size.div_ceil(64 * 1024));
    let lease = budget.min(Duration::from_secs(24 * 60 * 60));
    tokio::spawn(async move {
        let _ = tokio::time::timeout(lease, produce).await;
    });
}

/// Serve an archive so that it lets go of its slot and file once the client
/// stops taking it. The response body cannot do that itself: a client that
/// stops reading stops polling the body too. So, as with an EPUB member, a
/// task of its own owns the archive and reads it a chunk ahead, and gives up
/// when either a chunk stalls or the total transfer time runs out.
fn stall_limited_download(
    archive: RemoveOnDropFile,
    account: OwnedSemaphorePermit,
    size: u64,
) -> Body {
    let (chunks, receiver) = tokio::sync::mpsc::channel(1);
    spawn_download(size, async move {
        // Declared in this order so a transfer that ends early lets go of the
        // archive, and with it the slot, before the client is told it is over.
        let chunks = chunks;
        let mut archive = archive;
        let mut remaining = size;
        loop {
            // A whole book is hundreds of megabytes; small reads would cost
            // far more syscalls and wakeups than the audio streams' chunk.
            let mut chunk = Vec::with_capacity(MEDIA_STREAM_BUFFER_CAPACITY);
            match (&mut archive)
                .take(MEDIA_STREAM_BUFFER_CAPACITY as u64)
                .read_to_end(&mut chunk)
                .await
            {
                Ok(0) => return,
                Ok(read) => remaining = remaining.saturating_sub(read as u64),
                // The response then ends short of its declared size, and its
                // reader turns that into an error.
                Err(error) => {
                    tracing::warn!("could not read download archive: {error}");
                    return;
                }
            }
            if remaining == 0 {
                return send_last_chunk(&chunks, (archive, account), chunk.into()).await;
            }
            // Gone or stalled: returning drops the archive, which removes
            // the file and frees the slot.
            if chunks
                .send_timeout(Bytes::from(chunk), DOWNLOAD_STALL)
                .await
                .is_err()
            {
                return;
            }
        }
    });
    download_body(receiver, size)
}

/// Send the last chunk of a download, letting go of what it `held` first: a
/// client that knows the size can start another download as soon as it has this
/// chunk, and must not be turned away for the one it just finished.
async fn send_last_chunk<T>(chunks: &tokio::sync::mpsc::Sender<Bytes>, held: T, chunk: Bytes) {
    if let Ok(Ok(send)) = tokio::time::timeout(DOWNLOAD_STALL, chunks.reserve()).await {
        drop(held);
        send.send(chunk);
    }
}

/// The client's side of a download of `size` bytes that a task is sending.
fn download_body(receiver: tokio::sync::mpsc::Receiver<Bytes>, size: u64) -> Body {
    Body::from_stream(ReaderStream::with_capacity(
        ChunkReader {
            chunks: receiver,
            chunk: Bytes::new(),
            remaining: size,
        },
        MEDIA_STREAM_BUFFER_CAPACITY,
    ))
}

/// `attachment` with the plain ASCII name every client understands and the
/// RFC 8187 form that carries the title's real characters.
pub(crate) fn download_content_disposition(safe_filename: &str, extension: &str) -> String {
    let ascii_fallback: String = safe_filename
        .chars()
        .map(|character| {
            if character.is_ascii() && character != '"' {
                character
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "attachment; filename=\"{ascii_fallback}.{extension}\"; filename*=UTF-8''{}.{extension}",
        rfc8187_encode(safe_filename)
    )
}

pub(crate) const DOWNLOAD_TEMP_PREFIX: &str = "operalibre-";

pub(crate) const DOWNLOAD_TEMP_SUFFIX: &str = ".zip";
/// A clip export's working file, which shares the download prefix so the
/// startup sweep also clears one left by a crash.
pub(crate) const CLIP_EXPORT_TEMP_SUFFIX: &str = ".m4a";

/// Remove archives left in the download directory by an earlier process: a
/// crash or a hard stop mid-download loses the guard that would have deleted
/// them. Returns how many were removed.
pub(crate) fn sweep_download_temp_dir(download_temp_dir: &FsPath) -> io::Result<usize> {
    let mut removed = 0;
    for entry in std::fs::read_dir(download_temp_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !(name.starts_with(DOWNLOAD_TEMP_PREFIX)
            && (name.ends_with(DOWNLOAD_TEMP_SUFFIX) || name.ends_with(CLIP_EXPORT_TEMP_SUFFIX))
            && entry.file_type()?.is_file())
        {
            continue;
        }
        match std::fs::remove_file(entry.path()) {
            Ok(()) => removed += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(
                    path = %entry.path().display(),
                    "failed to remove leftover download archive: {error}"
                );
            }
        }
    }
    Ok(removed)
}

pub(crate) struct RemoveOnDropFile {
    pub(crate) file: Option<fs::File>,
    /// Deletes the archive when dropped, after the handle below is closed.
    pub(crate) path: Option<tempfile::TempPath>,
    pub(crate) _download_permit: OwnedSemaphorePermit,
}

impl RemoveOnDropFile {
    #[cfg(test)]
    pub(crate) fn new(
        file: fs::File,
        path: PathBuf,
        download_permit: OwnedSemaphorePermit,
    ) -> Self {
        let path = tempfile::TempPath::try_from_path(path).expect("an absolute archive path");
        Self::guarded(file, path, download_permit)
    }

    /// Take over an archive that is still under its creation guard, so there
    /// is no moment between building and serving it when nothing owns it.
    pub(crate) fn guarded(
        file: fs::File,
        path: tempfile::TempPath,
        download_permit: OwnedSemaphorePermit,
    ) -> Self {
        Self {
            file: Some(file),
            path: Some(path),
            _download_permit: download_permit,
        }
    }
}

impl tokio::io::AsyncRead for RemoveOnDropFile {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        let file = self.file.as_mut().expect("file is present until drop");
        std::pin::Pin::new(file).poll_read(context, buffer)
    }
}

impl Drop for RemoveOnDropFile {
    fn drop(&mut self) {
        // Windows cannot unlink an open file. Close the handle before cleanup
        // so completed and cancelled downloads both remove their temporary ZIP.
        drop(self.file.take());
        if let Some(path) = self.path.take()
            && let Err(error) = path.close()
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("failed to remove temporary download: {error}");
        }
    }
}

pub(crate) async fn delete_downloaded_book(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(book_id): Path<String>,
) -> Result<Json<Vec<Book>>, ApiError> {
    let _upload_guard = state.upload_lock.lock().await;
    let state = state.current_library();

    let (book_path, contains_other_books) = {
        let library = state.library.read().await;
        let book_path = library
            .book_paths
            .get(&book_id)
            .cloned()
            .ok_or(ApiError::not_found("Book not found"))?;
        // A folder book is grouped from the audio directly inside it, so a
        // stray track beside nested book folders makes the parent a book too.
        // Removing that folder would take every nested book with it.
        let contains_other_books = library
            .book_paths
            .iter()
            .any(|(id, path)| id != &book_id && path != &book_path && path.starts_with(&book_path));
        (book_path, contains_other_books)
    };
    if contains_other_books {
        return Err(ApiError::conflict(
            "This book's folder also holds other books. Move them out before deleting it.",
        ));
    }

    let library_root = fs::canonicalize(&state.library_root).await?;
    let canonical_book_path = fs::canonicalize(&book_path).await?;
    if canonical_book_path == library_root || !canonical_book_path.starts_with(&library_root) {
        return Err(ApiError::forbidden(
            "The book path is outside the managed library.",
        ));
    }
    // A scan never follows links, so one on the way was put there since, and
    // following it would delete whatever it points at: maybe another book.
    let scanned_path = book_path
        .strip_prefix(&state.library_root)
        .map(|relative| library_root.join(relative));
    if scanned_path.is_ok_and(|scanned| scanned != canonical_book_path) {
        return Err(ApiError::conflict(
            "This book's folder now links to another place. Rescan the library first.",
        ));
    }

    let metadata = fs::metadata(&canonical_book_path).await?;
    let removal = if metadata.is_dir() {
        fs::remove_dir_all(&canonical_book_path).await
    } else if metadata.is_file() {
        fs::remove_file(&canonical_book_path).await
    } else {
        return Err(ApiError::bad_request(
            "The downloaded book is not a regular file or folder.",
        ));
    };

    // Progress, metadata overrides, access grants, and Libation's catalog are
    // intentionally retained. If Libation downloads the same ASIN again, the
    // stable book id reconnects all of that state to the new local copy.
    //
    // The rescan runs even when the removal failed part-way: a folder that
    // lost some of its tracks must stop being advertised as whole.
    let rescan = rescan_library(&state).await;
    removal?;
    rescan?;
    Ok(Json(books_with_progress(&state, &auth).await?))
}

#[cfg(test)]
mod packet_view_tests;
#[cfg(test)]
mod property_tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PacketStreamQuery {
    op: String,
    offset: Option<u64>,
    count: Option<usize>,
    revision: Option<String>,
    // Media tokens are authenticated by middleware before this handler.
    token: Option<String>,
}

pub(crate) async fn packet_stream_track(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, track_id)): Path<(String, String)>,
    Query(query): Query<PacketStreamQuery>,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let _ = &query.token;
    if query.revision.as_ref().is_some_and(|v| v.len() > 128)
        || !matches!(query.op.as_str(), "bootstrap" | "range")
        || (query.op == "range"
            && (query.offset.is_none()
                || query.count.is_none_or(|n| n == 0 || n > 65536)
                || query.revision.is_none()))
    {
        return Err(ApiError::bad_request("Invalid packet audio request"));
    }
    let (path, revisions) = {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        if !book.tracks.iter().any(|t| t.id == track_id) {
            return Err(ApiError::not_found("Track not found"));
        }
        let path = library
            .track_paths
            .get(&track_id)
            .cloned()
            .ok_or(ApiError::not_found("Track path not found"))?;
        (path, library.packet_revisions.clone())
    };
    let root = state.library_root.clone();
    let (body, content_type) = tokio::task::spawn_blocking(move || -> Result<_, ApiError> {
        let (mut file, _) = open_contained_file(&path, &[root])
            .map_err(|_| ApiError::not_found("Media file not found"))?;
        let plan = packet_audio::cached(&mut file).ok_or(ApiError::not_found(
            "Packet audio is unavailable for this track",
        ))?;
        let revision = format!(
            "{:016x}",
            revisions.get(&plan.revision).unwrap_or(&plan.revision)
        );
        let audio = &plan.audio;
        let (bytes, content_type) = if query.op == "bootstrap" {
            let prefix = audio
                .read(&mut file, 0, audio.length.min(16384) as usize)
                .map_err(|_| ApiError::internal("Could not read audio"))?;
            let data = serde_json::to_vec(&serde_json::json!({
                "length": audio.length,
                "revision": revision,
                "data": general_purpose::STANDARD.encode(prefix)
            }))
            .map_err(|_| ApiError::internal("Could not prepare audio"))?;
            (data, "application/json")
        } else {
            if query.revision.as_deref() != Some(revision.as_str()) {
                return Err(ApiError::conflict("Audio source changed"));
            }
            let bytes = audio
                .read(
                    &mut file,
                    query.offset.unwrap_or(0),
                    query.count.unwrap_or(0),
                )
                .map_err(|_| ApiError::bad_request("Invalid audio range"))?;
            (bytes, "application/octet-stream")
        };
        if !plan.unchanged(&file) {
            return Err(ApiError::conflict("Audio source changed"));
        }
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(&bytes)
            .map_err(|_| ApiError::internal("Could not prepare audio"))?;
        let body = gzip
            .finish()
            .map_err(|_| ApiError::internal("Could not prepare audio"))?;
        Ok((body, content_type))
    })
    .await
    .map_err(|_| ApiError::internal("Could not prepare audio"))??;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, content_type),
            (axum::http::header::CONTENT_ENCODING, "gzip"),
            (axum::http::header::CACHE_CONTROL, "private, no-store"),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod etag_budget_tests {
    use super::*;

    #[tokio::test]
    async fn large_companions_skip_hashing_without_losing_stream_access() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("large.pdf");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_ETAG_BYTES + 1).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, "bytes=0-0".parse().unwrap());
        headers.insert(IF_NONE_MATCH, "\"old\"".parse().unwrap());
        let response = serve_file_response(
            &path,
            &[root.path()],
            headers,
            None,
            FileCaching::Revalidated,
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert!(response.headers().get(ETAG).is_none());
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 1)
                .await
                .unwrap()
                .len(),
            1
        );
        file.set_len(3).unwrap();
        assert!(
            content_etag(&std::fs::File::open(path).unwrap())
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_companion_request_waits_for_a_hash_slot_instead_of_failing() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("book.txt");
        std::fs::write(&path, "chapter one").unwrap();
        let held = ETAG_SLOTS.clone().acquire_many_owned(2).await.unwrap();

        let request = tokio::spawn({
            let path = path.clone();
            let root = root.path().to_path_buf();
            async move {
                serve_file_response(
                    &path,
                    &[root.as_path()],
                    HeaderMap::new(),
                    None,
                    FileCaching::Revalidated,
                )
                .await
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!request.is_finished(), "a busy slot must queue the request");

        drop(held);
        let response = tokio::time::timeout(Duration::from_secs(5), request)
            .await
            .expect("the queued request never got a slot")
            .unwrap()
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get(ETAG).is_some());
    }
}
