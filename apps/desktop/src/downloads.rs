use crate::{account_cache::Account, api::Session};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

fn key(account: &Account, id: &str, resource: &str) -> String {
    let bytes = serde_json::to_vec(&(
        account.server_url.trim_end_matches('/'),
        &account.username,
        id,
        resource,
    ))
    .unwrap();
    format!("{:x}", Sha256::digest(bytes))
}
pub fn cover_path(account: &Account, id: &str, url: &str) -> Option<PathBuf> {
    Some(
        crate::offline::offline_root()?
            .join("covers")
            .join(key(account, id, url)),
    )
}

pub fn cover(
    cache: Option<&Path>,
    offline: bool,
    fetch: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let stored = cache.and_then(|path| {
        let file = fs::File::open(path).ok()?;
        let n = file.metadata().ok()?.len();
        if !(1..=12 * 1024 * 1024).contains(&n) {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(n).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 == n).then_some(bytes)
    });
    if offline {
        return stored.ok_or("Cover unavailable offline".into());
    }
    match fetch() {
        Ok(bytes) if !bytes.is_empty() => {
            if let Some(path) = cache
                && let Some(dir) = path.parent()
                && stored.as_ref() != Some(&bytes)
                && fs::create_dir_all(dir).is_ok()
                && let Ok(mut tmp) = tempfile::NamedTempFile::new_in(dir)
                && tmp.write_all(&bytes).is_ok()
            {
                let _ = tmp.persist(path);
            }
            Ok(bytes)
        }
        Ok(_) => stored.ok_or("Cover is empty".into()),
        Err(e) => stored.ok_or(e),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Checkpoint {
    key: String,
    etag: String,
    size: u64,
}

fn resume(part: &Path, meta: &Path, key: &str) -> Option<(Checkpoint, u64)> {
    let info: Checkpoint = serde_json::from_slice(&fs::read(meta).ok()?).ok()?;
    let file = part.symlink_metadata().ok()?;
    let pos = file.len();
    (file.is_file() && pos > 0 && pos <= info.size && info.key == key && strong(&info.etag))
        .then_some((info, pos))
}
fn strong(tag: &str) -> bool {
    tag.starts_with('"')
        && tag.ends_with('"')
        && tag.len() >= 2
        && tag.len() < 512
        && tag.bytes().all(|c| c.is_ascii_graphic())
}

/// Completed tracks are revalidated by asking for their last byte. If the
/// validator changed the server returns a new full track, even on a retry.
pub fn track(
    sess: &Session,
    account: &Account,
    id: &str,
    track: &crate::models::Track,
    dest: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<u64, String> {
    let url = sess
        .resolve_media_url(&track.stream_url)
        .ok_or("Track belongs to another server")?;
    let dir = dest.parent().ok_or("Missing offline folder")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dest.with_extension("partial");
    let meta = dest.with_extension("checkpoint");
    let key = key(account, id, &track.id);
    let previous = resume(&part, &meta, &key).or_else(|| {
        let prev = resume(dest, &meta, &key)?;
        fs::rename(dest, &part).ok()?;
        Some(prev)
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(900)))
        .build()
        .into();
    let mut request = agent
        .get(&url)
        .header("Authorization", format!("Bearer {}", sess.token))
        .header("Accept-Encoding", "identity");
    let offset = if let Some((info, have)) = &previous {
        let offset = (*have).min(info.size - 1);
        request = request
            .header("Range", format!("bytes={offset}-"))
            .header("If-Range", info.etag.as_str());
        offset
    } else {
        0
    };
    let mut response = request
        .call()
        .map_err(|e| format!("Download failed. {e}"))?;
    let header = |name: &str| response.headers().get(name).and_then(|h| h.to_str().ok());
    let tag = header("etag").unwrap_or("").to_owned();
    let size = header("content-length").and_then(|s| s.parse::<u64>().ok());
    let mut file = match (response.status().as_u16(), previous) {
        (206, Some((info, _)))
            if tag == info.etag
                && size == Some(info.size - offset)
                && header("content-range")
                    == Some(format!("bytes {offset}-{}/{}", info.size - 1, info.size).as_str()) =>
        {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .open(&part)
                .map_err(|e| e.to_string())?;
            use std::io::{Seek, SeekFrom};
            f.set_len(offset)
                .and_then(|_| f.seek(SeekFrom::Start(offset)))
                .map_err(|e| e.to_string())?;
            f
        }
        (200, _) => {
            for old in [&meta, &part] {
                if let Err(e) = fs::remove_file(old)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(e.to_string());
                }
            }
            let file = fs::File::create_new(&part).map_err(|e| e.to_string())?;
            if strong(&tag)
                && let Some(size) = size
            {
                let info = Checkpoint {
                    key,
                    etag: tag,
                    size,
                };
                let mut out = fs::File::create_new(&meta).map_err(|e| e.to_string())?;
                serde_json::to_writer(&mut out, &info).map_err(|e| e.to_string())?;
            }
            file
        }
        (status, _) => return Err(format!("Could not verify track download (HTTP {status}).")),
    };
    let mut reader = response.body_mut().as_reader();
    let mut buffer = vec![0; 128 * 1024];
    let mut received = 0;
    loop {
        if cancelled() {
            return Err("Download cancelled".into());
        }
        let n = reader
            .read(&mut buffer)
            .map_err(|_| "Download interrupted. Retry to resume.")?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        received += n as u64;
    }
    if received == 0 || size.is_some_and(|size| size != received) {
        return Err("Download incomplete. Retry to resume.".into());
    }
    let total = file.metadata().map_err(|e| e.to_string())?.len();
    fs::rename(&part, dest).map_err(|e| e.to_string())?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn account(name: &str) -> Account {
        Account {
            server_url: "https://library.example".into(),
            username: name.into(),
        }
    }
    #[test]
    fn disconnected_covers_respect_account_book_and_revision() {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name, id, url| tmp.path().join(key(&account(name), id, url));
        let file = path("reader", "book", "v1");
        cover(Some(&file), false, || Ok(vec![4, 5])).unwrap();
        let get = |path: &Path| {
            cover(Some(path), true, || {
                panic!("offline must not request network data")
            })
        };
        assert_eq!(get(&file).unwrap(), vec![4, 5]);
        assert!(get(&path("other", "book", "v1")).is_err());
        assert!(get(&path("reader", "other", "v1")).is_err());
        assert!(get(&path("reader", "book", "v2")).is_err());
    }
    #[test]
    fn resume_rejects_another_accounts_bytes_and_weak_validators() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("partial");
        let meta = tmp.path().join("checkpoint");
        let id = key(&account("alice"), "book", "track");
        fs::write(&part, b"abcd").unwrap();
        let set = |etag: &str| {
            fs::write(
                &meta,
                serde_json::to_vec(&Checkpoint {
                    key: id.clone(),
                    size: 8,
                    etag: etag.into(),
                })
                .unwrap(),
            )
            .unwrap()
        };
        set("W/\"abc\"");
        assert!(resume(&part, &meta, &id).is_none());
        set("\"abc\"");
        assert_eq!(resume(&part, &meta, &id).unwrap().1, 4);
        assert!(resume(&part, &meta, &key(&account("bob"), "book", "track")).is_none());
        fs::write(&part, b"123456789").unwrap();
        assert!(resume(&part, &meta, &id).is_none());
    }
}
