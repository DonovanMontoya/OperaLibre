//! Small shared helpers: timestamps, hashing and ids, filename sanitising,
//! HTTP range parsing, and the outbound HTTP client.

use crate::*;

pub(crate) fn human_bytes(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= 1024 * MIB {
        format!("{:.1} GiB", bytes as f64 / (1024.0 * MIB as f64))
    } else if bytes >= MIB {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    } else {
        format!("{} KiB", bytes.div_ceil(1024))
    }
}

pub(crate) fn sanitize_filename(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            other if other.is_control() => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "audiobook".to_string()
    } else {
        trimmed
    }
}

/// Percent-encode a filename for an RFC 8187 `filename*=UTF-8''...` parameter.
/// Only the RFC's `attr-char` set passes through unencoded.
pub(crate) fn rfc8187_encode(value: &str) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        let plain = byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte);
        if plain {
            encoded.push(byte as char);
        } else {
            write!(encoded, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    encoded
}

pub(crate) fn sanitize_zip_entry(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|character| match character {
            '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            other if other.is_control() => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim_start_matches('/').to_string();
    if trimmed.is_empty() {
        "track".to_string()
    } else {
        trimmed
    }
}

/// Opens an EPUB (or any ZIP) read from disk.
///
/// `ZipArchive::new` first searches for bytes prepended to the archive, and
/// that search reads the whole file in small pieces, on every chapter, image,
/// and stylesheet the reader requests. EPUBs start at byte zero, so try that
/// first and fall back to the full search for any archive that does not.
pub(crate) fn open_zip_file(
    file: std::fs::File,
) -> zip::result::ZipResult<zip::ZipArchive<std::fs::File>> {
    let config = zip::read::Config {
        archive_offset: zip::read::ArchiveOffset::Known(0),
    };
    zip::ZipArchive::with_config(config, file.try_clone()?).or_else(|_| zip::ZipArchive::new(file))
}

pub(crate) fn bytes_etag(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(data);
    format!("\"{}\"", hex_digest(hasher.finalize()))
}

pub(crate) fn json_with_etag(
    headers: &HeaderMap,
    value: &impl Serialize,
) -> Result<Response, ApiError> {
    let body = serde_json::to_vec(value)
        .map_err(|_| ApiError::internal("Could not serialize response."))?;
    let etag = bytes_etag(&body);
    if if_none_match_matches(headers, &etag) {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(ETAG, etag)
            .header(CACHE_CONTROL, "private, no-cache")
            .body(Body::empty())?);
    }
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, body.len())
        .header(ETAG, etag)
        .header(CACHE_CONTROL, "private, no-cache")
        .body(Body::from(body))?)
}

/// `json_with_etag` for a handler that returns plain JSON: tags a successful
/// GET with a hash of its body and answers a matching `If-None-Match` with an
/// empty 304. For routes the app polls or refetches on every book open,
/// whose bodies are small and only change when the account's data does.
/// Their bodies are already in memory, so collecting one costs no extra
/// read. The tag is of the exact bytes, so it is only ever confirmed to a
/// client holding that same body, whichever account it was fetched for.
pub(crate) async fn conditional_json(request: Request, next: Next) -> Response {
    if request.method() != Method::GET {
        return next.run(request).await;
    }
    let mut conditions = HeaderMap::new();
    for value in request.headers().get_all(IF_NONE_MATCH) {
        conditions.append(IF_NONE_MATCH, value.clone());
    }
    let response = next.run(request).await;
    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    if response.status() != StatusCode::OK || !is_json || response.headers().contains_key(ETAG) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
        return ApiError::internal("Could not read response.").into_response();
    };
    let etag = bytes_etag(&body);
    let cache_control = HeaderValue::from_static("private, no-cache");
    if if_none_match_matches(&conditions, &etag) {
        let mut not_modified = Response::new(Body::empty());
        *not_modified.status_mut() = StatusCode::NOT_MODIFIED;
        if let Ok(value) = HeaderValue::from_str(&etag) {
            not_modified.headers_mut().insert(ETAG, value);
        }
        not_modified
            .headers_mut()
            .insert(CACHE_CONTROL, cache_control);
        return not_modified;
    }
    if let Ok(value) = HeaderValue::from_str(&etag) {
        parts.headers.insert(ETAG, value);
    }
    parts.headers.entry(CACHE_CONTROL).or_insert(cache_control);
    Response::from_parts(parts, Body::from(body))
}

pub(crate) fn stable_id(input: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    hex_digest(hasher.finalize())[..16].to_string()
}

pub(crate) fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write as _;

    bytes
        .as_ref()
        .iter()
        .fold(String::new(), |mut output, byte| {
            write!(output, "{byte:02x}").expect("writing to a String cannot fail");
            output
        })
}

/// The first of `candidates` found in a `PATH` directory, searched in order.
pub(crate) fn find_on_path(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for candidate in candidates {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Start every outbound HTTP client here. Certificates are checked against the
/// bundled Mozilla roots rather than the host's store, which minimal NAS and
/// container installs often lack.
pub(crate) fn http_client_builder() -> reqwest::ClientBuilder {
    static TLS: LazyLock<rustls::ClientConfig> = LazyLock::new(outbound_tls_config);
    reqwest::Client::builder().tls_backend_preconfigured(TLS.clone())
}

/// rustls runs on aws-lc-rs, whose defaults offer the hybrid X25519MLKEM768
/// key exchange first, so recorded traffic stays private even against a
/// future quantum computer. Servers without it fall back to X25519.
fn outbound_tls_config() -> rustls::ClientConfig {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("aws-lc-rs supports the default TLS versions")
    .with_root_certificates(roots)
    .with_no_client_auth()
}

/// Number of CPU worker threads available for parallel scan/metadata passes.
pub(crate) fn parallel_worker_count() -> usize {
    std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
}

/// Maps `f` over every element of `items` in parallel across bounded OS threads,
/// preserving the original slice order.
pub(crate) fn parallel_map_slice<T: Sync, R: Send>(
    items: &[T],
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let workers = parallel_worker_count().min(items.len());
    if workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        break;
                    };
                    local.push((index, f(item)));
                }
                local
            }));
        }
        let mut merged = Vec::with_capacity(items.len());
        for handle in handles {
            match handle.join() {
                Ok(part) => merged.extend(part),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        }
        merged
    });
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, value)| value).collect()
}

/// Maps `f` over an owned `Vec<T>` in parallel across bounded OS threads,
/// preserving the original element order.
pub(crate) fn parallel_map_vec<T: Send, R: Send>(
    items: Vec<T>,
    f: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let len = items.len();
    let workers = parallel_worker_count().min(len);
    if workers <= 1 {
        return items.into_iter().map(f).collect();
    }
    let queue = std::sync::Mutex::new(items.into_iter().enumerate());
    let mut results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let next = queue
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .next();
                    let Some((index, item)) = next else {
                        break;
                    };
                    local.push((index, f(item)));
                }
                local
            }));
        }
        let mut merged = Vec::with_capacity(len);
        for handle in handles {
            match handle.join() {
                Ok(part) => merged.extend(part),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        }
        merged
    });
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, value)| value).collect()
}

/// A random 16-character hex identifier for jobs and scratch work.
pub(crate) fn random_hex_id() -> String {
    format!("{:016x}", random_u64())
}

pub(crate) fn progress_key(user_id: &str, book_id: &str) -> String {
    format!("user:{user_id}:book:{book_id}")
}

/// How a `Range` request header should be answered.
///
/// RFC 9110 separates the two failure cases: a range the server does not
/// understand (another unit, several ranges, a malformed spec) is ignored and
/// the full body is sent with 200, whereas a well-formed byte range that lies
/// outside the file is refused with 416.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteRange {
    /// A single satisfiable byte range, as an inclusive `(start, end)` pair.
    Satisfiable(u64, u64),
    /// A well-formed byte range that no part of the file can satisfy.
    Unsatisfiable,
    /// Not a single byte range this server serves; the header is ignored.
    Unsupported,
}

pub(crate) fn parse_byte_range(range: &str, file_size: u64) -> ByteRange {
    let Some(range) = range.strip_prefix("bytes=") else {
        return ByteRange::Unsupported;
    };
    // Multiple ranges would need a multipart/byteranges body, which nothing
    // here produces. Falling back to the full body is what the RFC permits.
    if range.contains(',') {
        return ByteRange::Unsupported;
    }
    let Some((start, end)) = range.split_once('-') else {
        return ByteRange::Unsupported;
    };

    if start.is_empty() {
        let Ok(suffix_length) = end.parse::<u64>() else {
            return ByteRange::Unsupported;
        };
        // An empty file has no last byte for any suffix to end on.
        let Some(last) = file_size.checked_sub(1) else {
            return ByteRange::Unsatisfiable;
        };
        if suffix_length == 0 {
            return ByteRange::Unsatisfiable;
        }
        return ByteRange::Satisfiable(file_size.saturating_sub(suffix_length), last);
    }

    let Ok(start) = start.parse::<u64>() else {
        return ByteRange::Unsupported;
    };
    let end = if end.is_empty() {
        None
    } else {
        match end.parse::<u64>() {
            Ok(end) => Some(end),
            Err(_) => return ByteRange::Unsupported,
        }
    };
    if end.is_some_and(|end| end < start) {
        return ByteRange::Unsupported;
    }

    let Some(last) = file_size.checked_sub(1) else {
        return ByteRange::Unsatisfiable;
    };
    if start > last {
        return ByteRange::Unsatisfiable;
    }
    ByteRange::Satisfiable(start, end.map_or(last, |end| end.min(last)))
}

pub(crate) fn natural_path_key(path: &FsPath) -> String {
    path.to_string_lossy().to_lowercase()
}

pub(crate) fn unix_now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(crate) fn unix_now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Unix seconds as a string: it is what the stores have always written, and
/// their timestamps are compared, not displayed. Anything that has to hand a
/// timestamp to another program wants [`rfc3339_utc`] instead.
pub(crate) fn now_unix_string() -> String {
    unix_now_seconds().to_string()
}

/// A real RFC 3339 instant in UTC, for formats that specify one.
///
/// Atom requires this for `<updated>`, and a strict reader rejects a feed that
/// carries a bare unix timestamp there.
pub(crate) fn rfc3339_utc(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let seconds_today = unix_seconds % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        days_to_ymd(days),
        seconds_today / 3_600,
        (seconds_today % 3_600) / 60,
        seconds_today % 60
    )
}

pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (left, right) in left.iter().zip(right) {
        difference |= left ^ right;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbound_tls_offers_hybrid_post_quantum_key_exchange_first() {
        let config = outbound_tls_config();
        let groups: Vec<_> = config
            .crypto_provider()
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect();
        assert_eq!(
            groups.first(),
            Some(&rustls::NamedGroup::X25519MLKEM768),
            "{groups:?}"
        );
        assert!(groups.contains(&rustls::NamedGroup::X25519), "{groups:?}");
    }

    #[test]
    fn parallel_map_helpers_preserve_input_order() {
        let input: Vec<usize> = (0..64).collect();
        let doubled = parallel_map_slice(&input, |v| v * 2);
        assert_eq!(doubled, input.iter().map(|v| v * 2).collect::<Vec<_>>());
        let owned = parallel_map_vec(input.clone(), |v| v + 1);
        assert_eq!(owned, input.iter().map(|v| v + 1).collect::<Vec<_>>());
        assert!(parallel_map_slice::<usize, usize>(&[], |v| *v).is_empty());
        assert_eq!(parallel_map_vec(vec![42usize], |v| v + 1), vec![43]);
    }
}
