//! Administrator-selected cover sidecars. Audio tags are never rewritten.

use crate::*;
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) const MAX_COVER_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_COVER_PIXELS: u64 = 16_000_000;
const MAX_COVER_DIMENSION: u32 = 8192;
const MAX_STORED_COVER_BYTES: u64 = 12 * 1024 * 1024;
const MAX_DECODED_COVER_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DECODER_WORKING_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) async fn upload_cover(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(book_id): Path<String>,
    mut multipart: Multipart,
) -> Result<Json<Book>, ApiError> {
    // Keep decoding serialized even if a client disconnects while the blocking
    // worker is running. Otherwise cancelled uploads can bypass this bound.
    let upload_guard = state.upload_lock.clone().lock_owned().await;
    let state = state.current_library();
    state.library.read().await.book(&book_id)?;
    let limit = state
        .max_upload_bytes
        .unwrap_or(MAX_COVER_UPLOAD_BYTES as u64)
        .min(MAX_COVER_UPLOAD_BYTES as u64) as usize;
    let mut bytes = Vec::new();
    let mut found = false;
    while let Some(mut field) = multipart.next_field().await.map_err(multipart_error)? {
        if found || field.name() != Some("file") || field.file_name().is_none() {
            return Err(ApiError::bad_request("Choose exactly one cover image."));
        }
        found = true;
        // Filename and declared MIME are deliberately not used for storage or
        // validation. Only the decoded bytes determine the accepted format.
        while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
            if bytes.len().saturating_add(chunk.len()) > limit {
                return Err(ApiError::payload_too_large(
                    "Cover images must be 8 MiB or smaller.",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    if !found || bytes.is_empty() {
        return Err(ApiError::bad_request("Choose a non-empty cover image."));
    }
    let (png, upload_guard) =
        tokio::task::spawn_blocking(move || normalize_cover(&bytes).map(|png| (png, upload_guard)))
            .await
            .map_err(|error| ApiError::internal(format!("Cover validation failed: {error}")))??;

    // Once publication starts it runs to completion, including cache adoption,
    // even if the client closes the dialog or the request times out.
    tokio::spawn(async move {
        let _upload_guard = upload_guard;
        let _scan_guard = state.rescan_lock.lock().await;
        let book_path = state
            .library
            .read()
            .await
            .book_paths
            .get(&book_id)
            .cloned()
            .ok_or(ApiError::not_found("Book not found"))?;
        let root = state.library_root.clone();
        let id = book_id.clone();
        let (file_name, cover, published) =
            tokio::task::spawn_blocking(move || publish_cover(&root, &book_path, &id, &png))
                .await
                .map_err(|error| ApiError::internal(format!("Cover storage failed: {error}")))??;
        let previous = state
            .metadata_overrides
            .mutate(|overrides| {
                let entry = overrides.books.entry(book_id.clone()).or_default();
                Ok(entry.cover_file_name.replace(file_name))
            })
            .await?;
        if let Some(published) = published {
            published
                .keep()
                .map_err(|error| ApiError::from(error.error))?;
        }
        let updated = {
            let mut library = state.library.write().await;
            library.cover_art.insert(book_id.clone(), cover.clone());
            let book = library
                .books
                .iter_mut()
                .find(|book| book.id == book_id)
                .ok_or(ApiError::not_found("Book not found"))?;
            set_book_cover(book, Some(&cover), true);
            book.clone()
        };
        remove_previous_cover(&book_id, previous.as_deref(), &cover.path);
        Ok(Json(book_with_progress(&state, &auth, updated).await?))
    })
    .await
    .map_err(|error| ApiError::internal(format!("Cover upload failed: {error}")))?
}

pub(crate) async fn remove_cover_override(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(book_id): Path<String>,
) -> Result<Json<Book>, ApiError> {
    tokio::spawn(async move {
        let _upload_guard = state.upload_lock.lock().await;
        let state = state.current_library();
        let _scan_guard = state.rescan_lock.lock().await;
        state.library.read().await.book(&book_id)?;
        let previous = state
            .metadata_overrides
            .mutate(|overrides| {
                Ok(overrides
                    .books
                    .get_mut(&book_id)
                    .and_then(|entry| entry.cover_file_name.take()))
            })
            .await?;
        let (updated, old_path) = {
            let mut library = state.library.write().await;
            let old_path = library
                .cover_art
                .get(&book_id)
                .map(|cover| cover.path.clone());
            let original = library.embedded_cover_art.get(&book_id).cloned();
            if let Some(cover) = &original {
                library.cover_art.insert(book_id.clone(), cover.clone());
            } else {
                library.cover_art.remove(&book_id);
            }
            let book = library
                .books
                .iter_mut()
                .find(|book| book.id == book_id)
                .ok_or(ApiError::not_found("Book not found"))?;
            set_book_cover(book, original.as_ref(), false);
            (book.clone(), old_path)
        };
        if let (Some(name), Some(path)) = (previous, old_path)
            && valid_cover_name(&book_id, &name)
            && path.file_name().and_then(|name| name.to_str()) == Some(name.as_str())
        {
            let _ = fs::remove_file(path).await;
        }
        Ok(Json(book_with_progress(&state, &auth, updated).await?))
    })
    .await
    .map_err(|error| ApiError::internal(format!("Cover removal failed: {error}")))?
}

fn decode_cover(
    bytes: &[u8],
) -> Result<(image::DynamicImage, image::metadata::Orientation), ApiError> {
    let invalid = || ApiError::bad_request("Choose a readable JPEG, PNG, or WebP image.");
    let format = image::guess_format(bytes).map_err(|_| invalid())?;
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP
    ) {
        return Err(invalid());
    }
    let mut reader = ImageReader::with_format(io::Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_COVER_DIMENSION);
    limits.max_image_height = Some(MAX_COVER_DIMENSION);
    // PNG allocates during construction and cannot lower that internal limit
    // afterwards. Reserve working space separately from the output pixels.
    limits.max_alloc = Some(MAX_DECODER_WORKING_BYTES);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(|_| invalid())?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_COVER_PIXELS {
        return Err(ApiError::bad_request(
            "Cover images must be at most 16 million pixels and 8192 pixels per side.",
        ));
    }
    // from_decoder does not reserve the output buffer like ImageReader::decode.
    // In particular, a 16-bit RGBA PNG costs twice as much as 8-bit RGBA.
    if decoder.total_bytes() > MAX_DECODED_COVER_BYTES {
        return Err(ApiError::bad_request(
            "The decoded cover image is too large.",
        ));
    }
    let mut budget = Limits::default();
    budget.max_alloc = Some(MAX_DECODED_COVER_BYTES + MAX_DECODER_WORKING_BYTES);
    budget
        .reserve(decoder.total_bytes())
        .map_err(|_| invalid())?;
    limits.max_alloc = Some(budget.max_alloc.unwrap_or(0).min(MAX_DECODER_WORKING_BYTES));
    decoder.set_limits(limits).map_err(|_| invalid())?;
    let orientation = decoder.orientation().map_err(|_| invalid())?;
    let decoded = image::DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    Ok((decoded, orientation))
}

/// Scans remember what each embedded picture normalizes to. Raise this when
/// `normalize_cover` starts producing different bytes, or accepting different
/// pictures, so remembered results are dropped.
pub(crate) const COVER_NORMALIZER_VERSION: u32 = 1;

/// The most memory `normalize_cover` can need for a picture, itself included,
/// read from the picture's own header. `None` when that does not tell: a WebP
/// can hold a frame larger than the size it announces, and a damaged or
/// unusual header is not worth trusting.
pub(crate) fn cover_working_bytes(bytes: &[u8]) -> Option<u64> {
    /// Tables, rows in progress and the encoder's own state.
    const FIXED_BYTES: u64 = 16 * 1024 * 1024;
    let raster = match image::guess_format(bytes).ok()? {
        ImageFormat::Jpeg => jpeg_raster(bytes)?,
        ImageFormat::Png => png_raster(bytes)?,
        _ => return None,
    };
    let area = |width: u32, height: u32| u64::from(width) * u64::from(height);
    let decoded = area(raster.width, raster.height) * raster.pixel_bytes;
    let longest = raster.width.max(raster.height).max(1600);
    let side = |side: u32| (u64::from(side) * 1600).div_ceil(u64::from(longest)) as u32;
    let small = area(side(raster.width), side(raster.height));
    // One after the other: the decoder beside its output, the shrunk copy
    // beside the original, then that copy turned or as RGBA beside its PNG.
    let decoding = decoded + raster.decoder_bytes;
    let shrinking = decoded + small * raster.pixel_bytes;
    let encoding = small * (raster.pixel_bytes + raster.pixel_bytes.max(4 + PNG_PIXEL_BYTES));
    // The picture, the copy the decoder makes, and profiles taken from it.
    let input = bytes.len() as u64 * 3;
    Some(input + FIXED_BYTES + decoding.max(shrinking).max(encoding))
}

/// What the finished PNG and its encoder take for each RGBA pixel.
const PNG_PIXEL_BYTES: u64 = 16;

struct Raster {
    width: u32,
    height: u32,
    pixel_bytes: u64,
    /// What the decoder holds beside the decoded pixels.
    decoder_bytes: u64,
}

fn png_raster(bytes: &[u8]) -> Option<Raster> {
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    // A palette can turn into RGBA, and so can RGB with a transparent colour.
    let pixel_bytes = if *bytes.get(24)? == 16 { 8 } else { 4 };
    let image_data = bytes.windows(4).position(|name| name == b"IDAT")?;
    // A colour profile is unpacked, up to the decoder's limit.
    let profile = bytes[..image_data].windows(4).any(|name| name == b"iCCP");
    Some(Raster {
        width: number(16)?,
        height: number(20)?,
        pixel_bytes,
        decoder_bytes: if profile {
            MAX_DECODER_WORKING_BYTES
        } else {
            0
        },
    })
}

/// Reads the one frame header, and stops at the first thing out of place.
fn jpeg_raster(bytes: &[u8]) -> Option<Raster> {
    let short = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let mut raster = None;
    let mut at = 2;
    loop {
        let marker = short(at)?;
        let length = usize::from(short(at + 2)?);
        let segment = bytes.get(at + 4..at + 2 + length.max(2))?;
        match marker {
            0xffda => return raster,
            0xffc0..=0xffc2 if raster.is_none() => raster = Some(jpeg_frame(segment)?),
            // Huffman and quantization tables, restarts, application data and
            // comments.
            0xffc4 | 0xffdb | 0xffdd | 0xffe0..=0xffef | 0xfffe => {}
            _ => return None,
        }
        at += 2 + length;
    }
}

fn jpeg_frame(segment: &[u8]) -> Option<Raster> {
    let &[_, h1, h2, w1, w2, count, ref components @ ..] = segment else {
        return None;
    };
    let (width, height) = (u16::from_be_bytes([w1, w2]), u16::from_be_bytes([h1, h2]));
    if !matches!(count, 1 | 3 | 4) || components.len() != usize::from(count) * 3 {
        return None;
    }
    let sampling = || {
        components
            .as_chunks::<3>()
            .0
            .iter()
            .map(|component| (u64::from(component[1] >> 4), u64::from(component[1] & 15)))
    };
    if sampling().any(|(across, down)| !(1..=4).contains(&across) || !(1..=4).contains(&down)) {
        return None;
    }
    let across = sampling().map(|component| component.0).max()?;
    let down = sampling().map(|component| component.1).max()?;
    // A progressive picture, or one stored a colour at a time, keeps two bytes
    // for every sample of every block until its last scan has been read.
    let units = u64::from(width).div_ceil(across * 8) * u64::from(height).div_ceil(down * 8);
    let blocks = sampling()
        .map(|component| component.0 * component.1)
        .sum::<u64>();
    Some(Raster {
        width: width.into(),
        height: height.into(),
        pixel_bytes: if count == 1 { 1 } else { 3 },
        decoder_bytes: units * blocks * 64 * 2,
    })
}

pub(crate) fn normalize_cover(bytes: &[u8]) -> Result<Vec<u8>, ApiError> {
    let (decoded, orientation) = decode_cover(bytes)?;
    let (width, height) = (decoded.width(), decoded.height());
    // Re-encoding strips metadata, animation, and trailing/polyglot payloads;
    // only raster pixels reach the browser. Bound permanent disk/cache cost.
    let mut resized = if width > 1600 || height > 1600 {
        let thumbnail = decoded.thumbnail(1600, 1600);
        // Release the full-size pixels before rotation, conversion and encoding.
        drop(decoded);
        thumbnail
    } else {
        decoded
    };
    resized.apply_orientation(orientation);
    let resized = resized.to_rgba8();
    let mut output = io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(resized)
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| ApiError::bad_request("Could not encode the cover image."))?;
    Ok(output.into_inner())
}

// Bound misses so opening a large shelf cannot start many raster decoders at
// once. Two workers, not one: a shelf's first view queues a job per book, and
// background thumbnail warming takes at most one of them, so a reader's
// request never waits behind the whole warming pass. Hold admission inside
// the blocking task even after disconnection.
static DISPLAY_COVER_WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

// Variant paths whose original could not be decoded or was too large. The
// path is derived from the original's content tag, so a replaced original
// gets a new path and is tried again. Without this, every cold request for an
// undecodable cover would decode it again only to fail the same way.
const MAX_REMEMBERED_COVER_FAILURES: usize = 4096;
static FAILED_COVER_VARIANTS: LazyLock<std::sync::Mutex<HashSet<PathBuf>>> =
    LazyLock::new(Default::default);

fn cover_variant_failed(path: &FsPath) -> bool {
    FAILED_COVER_VARIANTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(path)
}

fn remember_cover_variant_failure(path: &FsPath) {
    let mut failed = FAILED_COVER_VARIANTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Forgetting everything at the cap costs at most one more decode per
    // broken cover, and keeps the set bounded without tracking order.
    if failed.len() >= MAX_REMEMBERED_COVER_FAILURES {
        failed.clear();
    }
    failed.insert(path.to_path_buf());
}

fn undecodable_cover() -> ApiError {
    ApiError::bad_request("Could not make a resized copy of this cover.")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoverVariant {
    /// Player / hero cover: 960px max side, JPEG quality 82.
    Display,
    /// Shelf / mini-player / CarPlay thumbnail: 360px max side, JPEG quality 78.
    Thumb,
}

impl CoverVariant {
    fn directory(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Thumb => "thumb",
        }
    }

    fn version_prefix(self) -> &'static str {
        match self {
            Self::Display => "display-v1",
            Self::Thumb => "thumb-v1",
        }
    }

    fn max_side(self) -> u32 {
        match self {
            Self::Display => 960,
            Self::Thumb => 360,
        }
    }

    fn jpeg_quality(self) -> u8 {
        match self {
            Self::Display => 82,
            Self::Thumb => 78,
        }
    }
}

#[cfg(test)]
pub(crate) async fn display_cover(
    covers_dir: &FsPath,
    book_id: &str,
    original: &CachedCover,
) -> Result<CachedCover, ApiError> {
    resized_cover(covers_dir, book_id, original, CoverVariant::Display).await
}

#[cfg(test)]
pub(crate) async fn thumb_cover(
    covers_dir: &FsPath,
    book_id: &str,
    original: &CachedCover,
) -> Result<CachedCover, ApiError> {
    resized_cover(covers_dir, book_id, original, CoverVariant::Thumb).await
}

pub(crate) async fn resized_cover(
    covers_dir: &FsPath,
    book_id: &str,
    original: &CachedCover,
    variant: CoverVariant,
) -> Result<CachedCover, ApiError> {
    let directory = covers_dir
        .join(variant.directory())
        .join(hex_digest(Sha256::digest(book_id.as_bytes())));
    let revision = hex_digest(Sha256::digest(
        format!("{}:{}", variant.version_prefix(), original.etag).as_bytes(),
    ));
    let path = directory.join(format!("{revision}.jpg"));
    let etag = format!("\"{revision}\"");
    let cached = || async {
        let metadata = fs::metadata(&path).await.ok()?;
        (metadata.is_file() && metadata.len() > 0).then(|| CachedCover {
            path: path.clone(),
            etag: etag.clone(),
            len: metadata.len(),
            mime_type: "image/jpeg".into(),
        })
    };
    if let Some(cover) = cached().await {
        return Ok(cover);
    }
    if cover_variant_failed(&path) {
        return Err(undecodable_cover());
    }
    let permit = DISPLAY_COVER_WORKERS
        .acquire()
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;
    if let Some(cover) = cached().await {
        return Ok(cover);
    }
    if cover_variant_failed(&path) {
        return Err(undecodable_cover());
    }
    let source = original.path.clone();
    let expected = original.etag.clone();
    // The outer error is a read failure or a changed file, worth trying
    // again; the inner one comes from these exact bytes and never will.
    let (encoded, permit) = tokio::task::spawn_blocking(move || {
        let mut bytes = Vec::new();
        let file = std::fs::File::open(source)?;
        std::io::Read::read_to_end(&mut file.take(MAX_STORED_COVER_BYTES + 1), &mut bytes)?;
        if bytes.len() as u64 > MAX_STORED_COVER_BYTES {
            let too_large = ApiError::bad_request("Cover is too large for a display copy.");
            return Ok((Err(too_large), permit));
        }
        if bytes_etag(&bytes) != expected {
            return Err(ApiError::conflict(
                "Cover changed while making its display copy.",
            ));
        }
        Ok((encode_resized_cover(&bytes, variant), permit))
    })
    .await
    .map_err(|error| ApiError::internal(error.to_string()))??;
    let _permit = permit;
    let bytes = encoded.inspect_err(|_| remember_cover_variant_failure(&path))?;
    create_private_directory(&directory)?;
    write_bytes_atomic(&path, &bytes).await?;
    // Retain only the current variant revision for this book.
    let mut entries = fs::read_dir(&directory).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "jpg")
            && entry.path() != path
        {
            let _ = fs::remove_file(entry.path()).await;
        }
    }
    Ok(CachedCover {
        path,
        etag,
        len: bytes.len() as u64,
        mime_type: "image/jpeg".into(),
    })
}

/// Coalesces thumbnail warming the way the sync report backfill coalesces its
/// passes: scans finish in bursts, and one pass at a time walks every cover.
#[derive(Default)]
pub(crate) struct ThumbWarming {
    requested: AtomicBool,
    running: AtomicBool,
}

/// Makes, in the background, the shelf thumbnails a scan left missing, so
/// the first view of a large shelf does not queue a resize per book. Never
/// blocks the scan that asked for it.
pub(crate) fn schedule_thumb_warming(state: &AppState) {
    let warming = state.thumb_warming.clone();
    warming.requested.store(true, Ordering::SeqCst);
    if warming.running.swap(true, Ordering::SeqCst) {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        // Optional work, so like the other deferred startup work it waits
        // until an update trial is committed and adds no writes to a build
        // that may still be rolled back. Without a trial this returns at once.
        state.update_trial.wait_for_commit().await;
        loop {
            while warming.requested.swap(false, Ordering::SeqCst) {
                let state = state.current_library();
                // Copied out so the library lock is not held while encoding.
                let originals = state
                    .library
                    .read()
                    .await
                    .cover_art
                    .iter()
                    .map(|(book_id, cover)| (book_id.clone(), cover.clone()))
                    .collect::<Vec<_>>();
                warm_thumbs(&state.covers_dir, originals, &state.shutdown.subscribe()).await;
            }
            warming.running.store(false, Ordering::SeqCst);
            // A request landing between the last pass and the store above
            // found the pass still running; pick it up rather than drop it.
            if !warming.requested.load(Ordering::SeqCst)
                || warming.running.swap(true, Ordering::SeqCst)
            {
                return;
            }
        }
    });
}

/// One cover at a time, so warming holds at most one resize worker and a
/// reader's own request always has the other.
pub(crate) async fn warm_thumbs(
    covers_dir: &FsPath,
    originals: Vec<(String, CachedCover)>,
    shutdown: &tokio::sync::watch::Receiver<bool>,
) {
    for (book_id, original) in originals {
        if *shutdown.borrow() {
            return;
        }
        // A cover that cannot be resized is remembered by `resized_cover`,
        // and its request serves the original instead.
        let _ = resized_cover(covers_dir, &book_id, &original, CoverVariant::Thumb).await;
    }
}

fn encode_resized_cover(bytes: &[u8], variant: CoverVariant) -> Result<Vec<u8>, ApiError> {
    let (decoded, orientation) = decode_cover(bytes)?;
    let max_side = variant.max_side();
    let mut small = if decoded.width() > max_side || decoded.height() > max_side {
        let small = decoded.thumbnail(max_side, max_side);
        drop(decoded);
        small
    } else {
        decoded
    };
    small.apply_orientation(orientation);
    let rgba = small.to_rgba8();
    drop(small);
    let rgb = image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let pixel = rgba.get_pixel(x, y);
        let alpha = u32::from(pixel[3]);
        image::Rgb([0, 1, 2].map(|channel| {
            ((u32::from(pixel[channel]) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
        }))
    });
    let mut output = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, variant.jpeg_quality())
        .encode_image(&image::DynamicImage::ImageRgb8(rgb))
        .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(output)
}

fn cover_prefix(book_id: &str) -> String {
    format!(
        ".operalibre-cover-{}-",
        hex_digest(Sha256::digest(book_id.as_bytes()))
    )
}

fn valid_cover_name(book_id: &str, name: &str) -> bool {
    name.strip_prefix(&cover_prefix(book_id))
        .and_then(|tail| tail.strip_suffix(".png"))
        .is_some_and(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

fn cover_directory(root: &FsPath, book_path: &FsPath) -> Result<PathBuf, ApiError> {
    let root = std::fs::canonicalize(root)?;
    let book = std::fs::canonicalize(book_path)?;
    if book == root || !book.starts_with(&root) {
        return Err(ApiError::forbidden(
            "The book path is outside the managed library.",
        ));
    }
    if book.is_dir() {
        Ok(book)
    } else if book.is_file() {
        Ok(book
            .parent()
            .ok_or_else(|| ApiError::bad_request("The book has no folder."))?
            .to_path_buf())
    } else {
        Err(ApiError::bad_request(
            "The book is not a regular file or folder.",
        ))
    }
}

fn publish_cover(
    root: &FsPath,
    book_path: &FsPath,
    book_id: &str,
    png: &[u8],
) -> Result<(String, CachedCover, Option<tempfile::TempPath>), ApiError> {
    let directory = cover_directory(root, book_path)?;
    let name = format!(
        "{}{}.png",
        cover_prefix(book_id),
        hex_digest(Sha256::digest(png))
    );
    let path = directory.join(&name);
    if std::fs::symlink_metadata(&path).is_ok() {
        // Identical uploads reuse their own immutable file. Never overwrite a
        // symlink or an unrelated file that happened to occupy this name.
        let cover = read_cover_override(root, book_path, book_id, &name).ok_or_else(|| {
            ApiError::conflict("The cover destination is occupied by an invalid file.")
        })?;
        return Ok((name, cover, None));
    }
    let mut staged = tempfile::Builder::new()
        .prefix(".operalibre-cover-upload-")
        .tempfile_in(&directory)?;
    std::io::Write::write_all(&mut staged, png)?;
    staged.as_file().sync_all()?;
    staged
        .persist_noclobber(&path)
        .map_err(|error| ApiError::from(error.error))?;
    let published = tempfile::TempPath::try_from_path(&path)?;
    #[cfg(unix)]
    std::fs::File::open(&directory)?.sync_all()?;
    Ok((
        name,
        CachedCover {
            mime_type: "image/png".into(),
            etag: bytes_etag(png),
            path,
            len: png.len() as u64,
        },
        Some(published),
    ))
}

pub(crate) fn read_cover_override(
    root: &FsPath,
    book_path: &FsPath,
    book_id: &str,
    name: &str,
) -> Option<CachedCover> {
    if !valid_cover_name(book_id, name) {
        return None;
    }
    let input_root = ScanRoot::new(root).ok()?;
    let path = cover_directory(root, book_path).ok()?.join(name);
    let (file, metadata) = input_root.open(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_STORED_COVER_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file.take(MAX_STORED_COVER_BYTES + 1), &mut bytes).ok()?;
    if bytes.len() as u64 > MAX_STORED_COVER_BYTES
        || image::guess_format(&bytes).ok()? != ImageFormat::Png
        || name
            != format!(
                "{}{}.png",
                cover_prefix(book_id),
                hex_digest(Sha256::digest(&bytes))
            )
    {
        return None;
    }
    Some(CachedCover {
        mime_type: "image/png".into(),
        etag: bytes_etag(&bytes),
        path,
        len: bytes.len() as u64,
    })
}

fn remove_previous_cover(book_id: &str, previous: Option<&str>, current: &FsPath) {
    if let Some(name) = previous
        && valid_cover_name(book_id, name)
        && current.file_name().and_then(|name| name.to_str()) != Some(name)
        && let Some(parent) = current.parent()
    {
        let _ = std::fs::remove_file(parent.join(name));
    }
}

pub(crate) fn set_book_cover(book: &mut Book, cover: Option<&CachedCover>, overridden: bool) {
    book.cover_art_url = cover.map(|cover| {
        format!(
            "/api/books/{}/cover?v={}",
            book.id,
            cover.etag.trim_matches('"')
        )
    });
    book.has_cover_override = overridden;
    book.cover_art_content_type = cover.map(|cover| cover.mime_type.clone());
}

/// A JPEG up to its first scan: a progressive frame with the given sampling.
#[cfg(test)]
pub(crate) fn jpeg_header(width: u16, height: u16, sampling: &[u8]) -> Vec<u8> {
    let count = sampling.len() as u8;
    let mut bytes = vec![
        0xff,
        0xd8,
        0xff,
        0xe0,
        0,
        4,
        1,
        2,
        0xff,
        0xc2,
        0,
        8 + 3 * count,
        8,
    ];
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.push(count);
    for (id, sampling) in (1..).zip(sampling) {
        bytes.extend([id, *sampling, 0]);
    }
    bytes.extend([0xff, 0xda, 0, 2]);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Peaks measured with a counting allocator, less two copies of the picture.
    /// Measure again after updating the image crates.
    #[test]
    fn working_bytes_cover_the_measured_peaks() {
        let png = |side: u32, depth: u8, extra: &[u8]| {
            let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            bytes.extend(side.to_be_bytes());
            bytes.extend(side.to_be_bytes());
            bytes.extend([depth, 6, 0, 0, 0]);
            bytes.extend(extra);
            bytes.extend(b"IDAT");
            bytes
        };
        let progressive = |side: u16, sampling: &[u8]| jpeg_header(side, side, sampling);
        for (picture, peak) in [
            (progressive(3000, &[0x22, 0x11, 0x11]), 57_000_000),
            (progressive(4000, &[0x22, 0x11, 0x11]), 100_000_000),
            (progressive(3000, &[0x11; 3]), 85_000_000),
            (progressive(4000, &[0x11; 3]), 151_000_000),
            (progressive(4000, &[0x11; 4]), 185_000_000),
            (progressive(4000, &[0x11]), 51_000_000),
            (png(1600, 8, b""), 62_000_000),
            (png(1600, 16, b""), 72_000_000),
            (png(2828, 16, b""), 85_000_000),
            (png(3000, 8, b"iCCP"), 62_000_000),
        ] {
            let estimate = cover_working_bytes(&picture).unwrap();
            assert!(estimate >= peak, "{estimate} is under {peak}");
            assert!(estimate < peak * 2, "{estimate} is far over {peak}");
        }
    }

    #[test]
    fn pictures_that_cannot_be_sized_up_are_told_apart() {
        let jpeg = jpeg_header(1000, 1000, &[0x22, 0x11, 0x11]);
        assert!(cover_working_bytes(&jpeg).is_some());
        for end in 0..jpeg.len() - 1 {
            assert_eq!(cover_working_bytes(&jpeg[..end]), None);
        }
        let mut two_frames = jpeg.clone();
        two_frames.splice(2..2, jpeg[8..jpeg.len() - 4].iter().copied());
        assert_eq!(cover_working_bytes(&two_frames), None);
        let webp = b"RIFF\0\0\0\0WEBPVP8X";
        for other in [&b""[..], b"not a picture", webp, b"\x89PNG\r\n\x1a\n"] {
            assert_eq!(cover_working_bytes(other), None);
        }
    }

    fn encoded(format: ImageFormat, width: u32, height: u32) -> Vec<u8> {
        let mut bytes = io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            width,
            height,
            image::Rgb([1, 2, 3]),
        ))
        .write_to(&mut bytes, format)
        .unwrap();
        bytes.into_inner()
    }

    #[tokio::test]
    async fn display_copy_is_smaller_preserves_proportions_and_is_reused() {
        let root = tempfile::tempdir().unwrap();
        let image = image::RgbImage::from_fn(1600, 1200, |x, y| {
            let value = x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663);
            image::Rgb(value.to_le_bytes()[..3].try_into().unwrap())
        });
        let mut original = io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut original, ImageFormat::Png)
            .unwrap();
        let bytes = original.into_inner();
        let source = root.path().join("source.png");
        std::fs::write(&source, &bytes).unwrap();
        let original = CachedCover {
            path: source.clone(),
            etag: bytes_etag(&bytes),
            len: bytes.len() as u64,
            mime_type: "image/png".into(),
        };
        let display = display_cover(root.path(), "book", &original).await.unwrap();
        let copy = std::fs::read(&display.path).unwrap();
        let decoded = image::load_from_memory(&copy).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (960, 720));
        assert_eq!(display.mime_type, "image/jpeg");
        assert_ne!(display.etag, original.etag);
        assert!(
            display.len < original.len / 4,
            "display {} original {}",
            display.len,
            original.len
        );
        assert_eq!(
            std::fs::read(&source).unwrap(),
            bytes,
            "original artwork stays intact"
        );
        // A hit must not need the source or another decode.
        std::fs::remove_file(source).unwrap();
        let again = display_cover(root.path(), "book", &original).await.unwrap();
        assert_eq!(again.path, display.path);
        assert_eq!(again.etag, display.etag);
    }

    #[test]
    fn display_transparency_is_composited_on_white_and_small_covers_are_not_enlarged() {
        let transparent = image::DynamicImage::ImageRgba8(image::RgbaImage::new(23, 17));
        let mut bytes = io::Cursor::new(Vec::new());
        transparent.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let display = image::load_from_memory(
            &encode_resized_cover(bytes.get_ref(), CoverVariant::Display).unwrap(),
        )
        .unwrap()
        .to_rgb8();
        assert_eq!(display.dimensions(), (23, 17));
        assert!(
            display
                .pixels()
                .all(|pixel| pixel.0.iter().all(|channel| *channel >= 250))
        );
    }

    #[test]
    fn supported_rasters_are_reencoded_and_active_trailing_bytes_are_discarded() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let mut bytes = encoded(format, 17, 23);
            bytes.extend_from_slice(b"<html><script>alert('polyglot')</script></html>");
            let safe = normalize_cover(&bytes).unwrap();
            assert_eq!(image::guess_format(&safe).unwrap(), ImageFormat::Png);
            assert!(!safe.windows(7).any(|bytes| bytes == b"<script"));
            let decoded = image::load_from_memory(&safe).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (17, 23));
        }
    }

    /// An encoder or resizer upgrade that changes the output is caught here:
    /// raise `COVER_NORMALIZER_VERSION` along with these tags.
    #[test]
    fn normalized_output_is_pinned_to_the_normalizer_version() {
        let etag = |width, height| {
            let mut bytes = io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
                image::Rgb([(x * 7) as u8, (y * 5) as u8, (x ^ y) as u8])
            }))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
            bytes_etag(&normalize_cover(bytes.get_ref()).unwrap()).replace('"', "")
        };
        assert_eq!(COVER_NORMALIZER_VERSION, 1);
        assert_eq!(
            [etag(64, 48), etag(1700, 20)],
            [
                "7f51fa6d865f670ac34141dc319eb19ce60e5227",
                "2d012c0e5d3504347717a55c13626df9afa41fd0"
            ]
        );
    }

    #[test]
    fn invalid_truncated_and_decompression_bomb_images_are_rejected() {
        for bytes in [
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
            b"<html/>".to_vec(),
            vec![],
            encoded(ImageFormat::Png, 30, 30)[..25].to_vec(),
        ] {
            assert!(normalize_cover(&bytes).is_err());
        }
        // Tiny compressed files must not bypass decoded-size limits.
        assert!(normalize_cover(&encoded(ImageFormat::Png, 4001, 4000)).is_err());
        assert!(normalize_cover(&encoded(ImageFormat::Png, 8193, 1)).is_err());
        let resized = normalize_cover(&encoded(ImageFormat::Png, 2000, 1000)).unwrap();
        let resized = image::load_from_memory(&resized).unwrap();
        assert_eq!((resized.width(), resized.height()), (1600, 800));
    }

    #[test]
    fn sixteen_bit_rgba_cannot_bypass_the_decoded_buffer_budget() {
        let image = image::DynamicImage::ImageRgba16(image::ImageBuffer::from_pixel(
            4000,
            4000,
            image::Rgba([0u16, 0, 0, 65535]),
        ));
        let mut encoded = io::Cursor::new(Vec::new());
        image.write_to(&mut encoded, ImageFormat::Png).unwrap();
        drop(image);
        assert!(encoded.get_ref().len() < MAX_COVER_UPLOAD_BYTES);
        let error = normalize_cover(encoded.get_ref()).unwrap_err();
        assert!(error.message.contains("decoded cover image is too large"));
    }

    #[test]
    fn jpeg_orientation_is_applied_before_metadata_is_stripped() {
        let jpeg = encoded(ImageFormat::Jpeg, 17, 23);
        for orientation in [6u8, 8] {
            // A little-endian TIFF IFD containing only the EXIF Orientation tag.
            let mut exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
            exif.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
            let mut oriented = jpeg[..2].to_vec();
            oriented.extend_from_slice(&[0xff, 0xe1]);
            oriented.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
            oriented.extend_from_slice(&exif);
            oriented.extend_from_slice(&jpeg[2..]);
            let safe = normalize_cover(&oriented).unwrap();
            let result = image::load_from_memory(&safe).unwrap();
            assert_eq!((result.width(), result.height()), (23, 17));
            assert!(!safe.windows(4).any(|bytes| bytes == b"Exif"));
        }
    }

    #[test]
    fn sidecar_publication_is_atomic_and_rolls_back_before_metadata_commit() {
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book");
        std::fs::create_dir(&book).unwrap();
        let png = normalize_cover(&encoded(ImageFormat::Png, 12, 13)).unwrap();
        let (name, cover, staged) = publish_cover(root.path(), &book, "book", &png).unwrap();
        assert!(read_cover_override(root.path(), &book, "book", &name).is_some());
        drop(staged);
        assert!(!cover.path.exists());
        assert!(std::fs::read_dir(book).unwrap().next().is_none());
        let outside = tempfile::tempdir().unwrap();
        assert_eq!(
            publish_cover(root.path(), outside.path(), "book", &png)
                .unwrap_err()
                .status,
            StatusCode::FORBIDDEN
        );
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_publication_never_follows_destination_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let book = root.path().join("book");
        std::fs::create_dir(&book).unwrap();
        let png = normalize_cover(&encoded(ImageFormat::Png, 12, 13)).unwrap();
        let name = format!(
            "{}{}.png",
            cover_prefix("book"),
            hex_digest(Sha256::digest(&png))
        );
        let outside = root.path().join("outside.png");
        std::fs::write(&outside, &png).unwrap();
        std::os::unix::fs::symlink(&outside, book.join(&name)).unwrap();
        assert!(read_cover_override(root.path(), &book, "book", &name).is_none());
        assert_eq!(
            publish_cover(root.path(), &book, "book", &png)
                .unwrap_err()
                .status,
            StatusCode::CONFLICT
        );
        assert_eq!(std::fs::read(outside).unwrap(), png);
    }

    #[test]
    fn sidecar_names_cannot_traverse_or_cross_books() {
        let good = format!("{}{}.png", cover_prefix("book"), "a".repeat(64));
        assert!(valid_cover_name("book", &good));
        assert!(!valid_cover_name("other", &good));
        for name in [
            "../../outside.png",
            "/tmp/cover.png",
            "cover.svg",
            ".operalibre-cover-../bad.png",
        ] {
            assert!(!valid_cover_name("book", name));
        }
    }

    #[tokio::test]
    async fn thumb_copy_is_bounded_smaller_than_display_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let raw = encoded(ImageFormat::Png, 1200, 900);
        let path = dir.path().join("orig.png");
        std::fs::write(&path, &raw).unwrap();
        let original = CachedCover {
            mime_type: "image/png".into(),
            etag: bytes_etag(&raw),
            path,
            len: raw.len() as u64,
        };
        let display = display_cover(dir.path(), "book-1", &original)
            .await
            .unwrap();
        let thumb = thumb_cover(dir.path(), "book-1", &original).await.unwrap();
        assert_ne!(thumb.etag, display.etag);
        assert!(thumb.len <= display.len);
        let decoded = image::open(&thumb.path).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (360, 270));
        let cached_again = thumb_cover(dir.path(), "book-1", &original).await.unwrap();
        assert_eq!(cached_again.path, thumb.path);
        assert_eq!(cached_again.etag, thumb.etag);
    }

    fn cover_file(dir: &FsPath, name: &str, bytes: &[u8]) -> CachedCover {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        CachedCover {
            mime_type: "image/png".into(),
            etag: bytes_etag(bytes),
            path,
            len: bytes.len() as u64,
        }
    }

    #[tokio::test]
    async fn an_undecodable_cover_is_not_decoded_again_until_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let broken = cover_file(dir.path(), "broken.png", b"not an image at all");
        assert!(thumb_cover(dir.path(), "book", &broken).await.is_err());

        // With every worker taken, only a remembered failure can answer.
        let held = DISPLAY_COVER_WORKERS.acquire_many(2).await.unwrap();
        let again = tokio::time::timeout(
            Duration::from_secs(5),
            thumb_cover(dir.path(), "book", &broken),
        )
        .await
        .expect("a known failure waited for a worker");
        assert!(again.is_err());

        // A replaced original has a new tag, so it is tried again.
        let replaced = cover_file(dir.path(), "broken.png", b"still not an image");
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                thumb_cover(dir.path(), "book", &replaced),
            )
            .await
            .is_err(),
            "a changed original was refused without being tried"
        );
        drop(held);
        assert!(thumb_cover(dir.path(), "book", &replaced).await.is_err());
    }

    #[tokio::test]
    async fn warming_makes_missing_thumbs_and_stops_on_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let originals = vec![
            (
                "good".to_string(),
                cover_file(dir.path(), "good.png", &encoded(ImageFormat::Png, 800, 600)),
            ),
            (
                "broken".to_string(),
                cover_file(dir.path(), "broken.png", b"not an image"),
            ),
        ];
        let thumb_dir = |book_id: &str| {
            dir.path()
                .join("thumb")
                .join(hex_digest(Sha256::digest(book_id.as_bytes())))
        };

        let (stop, stopped) = tokio::sync::watch::channel(true);
        warm_thumbs(dir.path(), originals.clone(), &stopped).await;
        assert!(!thumb_dir("good").exists(), "warming ran after shutdown");

        stop.send_replace(false);
        warm_thumbs(dir.path(), originals.clone(), &stopped).await;
        let warmed = std::fs::read_dir(thumb_dir("good")).unwrap().count();
        assert_eq!(warmed, 1);
        // The request path now finds the copy warming made.
        let thumb = thumb_cover(dir.path(), "good", &originals[0].1)
            .await
            .unwrap();
        assert_eq!(thumb.path.parent().unwrap(), thumb_dir("good"));
        assert!(
            thumb_cover(dir.path(), "broken", &originals[1].1)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn scheduled_warming_writes_nothing_during_an_update_trial() {
        let root = tempfile::tempdir().unwrap();
        let config = crate::test_support::test_config(root.path());
        std::fs::create_dir_all(&config.data_dir).unwrap();
        let mut state = crate::test_support::test_app_state(&config, "warming".into());
        let original = cover_file(
            root.path(),
            "cover.png",
            &encoded(ImageFormat::Png, 640, 480),
        );
        state
            .library
            .write()
            .await
            .cover_art
            .insert("book".into(), original);
        let thumbs = state.covers_dir.join("thumb");

        state.update_trial = Arc::new(crate::update_trial::UpdateTrial::with_token(Some(
            "trial".into(),
        )));
        schedule_thumb_warming(&state);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!thumbs.exists(), "warming wrote during an update trial");

        let mut state = state;
        state.update_trial = Arc::new(crate::update_trial::UpdateTrial::none());
        state.thumb_warming = Arc::default();
        schedule_thumb_warming(&state);
        tokio::time::timeout(Duration::from_secs(10), async {
            while !thumbs.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("warming never made the thumbnail");
    }
}
