use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{aead, signature};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const INVALID: &str = "This gift is unavailable or could not be verified.";
const EXPIRED: &str = "This gift has expired.";
const MAX_BYTES: u64 = 25 * 1024 * 1024 * 1024;

pub(super) struct Link {
    pub(super) broker: String,
    pub(super) credential: Value,
    pub(super) signing: [u8; 32],
    pub(super) key: [u8; 32],
    pub(super) room: String,
    pub(super) expires_at: i64,
    pub(super) gift_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preview {
    version: u8,
    pub(super) room: String,
    pub(super) gift_id: String,
    pub(super) expires_at: i64,
    pub(super) archive_size: u64,
    pub(super) archive_sha256: String,
    pub(super) connectivity: Option<Value>,
    pub(super) cloudflare_turn: Option<Value>,
    title: String,
    sender: String,
    message: Option<String>,
    cover: Option<super::cover::Thumbnail>,
    #[serde(skip)]
    thumbnail: Option<Vec<u8>>,
    assets: Vec<Entry>,
}

#[derive(Deserialize, Clone, serde::Serialize)]
struct Entry {
    name: String,
    size: u64,
    kind: String,
    sha256: String,
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn id(value: &str) -> bool {
    (16..=128).contains(&value.len()) && opaque(value)
}
fn decode(value: &str, max: usize) -> Result<Vec<u8>, String> {
    if value.len() > max.div_ceil(3) * 4 {
        return Err(INVALID.into());
    }
    B64.decode(value)
        .ok()
        .filter(|bytes| bytes.len() <= max)
        .ok_or_else(|| INVALID.into())
}

impl Link {
    pub(super) fn parse(url: &str) -> Result<Self, String> {
        let (base, fragment) = url.split_once('#').ok_or(INVALID)?;
        if url.len() > 16384
            || fragment.len() > 8192
            || !fragment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_%&=.:/-".contains(&b))
        {
            return Err(INVALID.into());
        }
        let mut params = HashMap::new();
        for pair in fragment.split('&') {
            let (name, value) = pair.split_once('=').ok_or(INVALID)?;
            if !matches!(name, "gift" | "key" | "signing" | "broker" | "id")
                || params
                    .insert(
                        name,
                        urlencoding::decode(value)
                            .map_err(|_| INVALID)?
                            .into_owned(),
                    )
                    .is_some()
            {
                return Err(INVALID.into());
            }
        }
        let broker = params.remove("broker").ok_or(INVALID)?;
        if !origin(&broker) || (base != "operalibre://gift" && base != format!("{broker}/gift")) {
            return Err(INVALID.into());
        }
        let key = |name: &str| -> Result<[u8; 32], String> {
            decode(params.get(name).ok_or(INVALID)?, 32)?
                .try_into()
                .map_err(|_| INVALID.into())
        };
        let (signing, key) = (key("signing")?, key("key")?);
        let gift_id = params.remove("id");
        let token = params.get("gift").ok_or(INVALID)?;
        if !(32..=4096).contains(&token.len()) || gift_id.as_deref().is_some_and(|v| !id(v)) {
            return Err(INVALID.into());
        }
        let raw: Value = serde_json::from_slice(&decode(token, 3072)?).map_err(|_| INVALID)?;
        let payload = raw["payload"].as_str().ok_or(INVALID)?;
        let signature = raw["signature"]
            .as_str()
            .filter(|v| digest(v))
            .ok_or(INVALID)?;
        let claim: Value = serde_json::from_str(payload).map_err(|_| INVALID)?;
        let room = claim["room"]
            .as_str()
            .filter(|v| id(v))
            .ok_or(INVALID)?
            .to_owned();
        let expires_at = claim["expiresAt"].as_i64().ok_or(INVALID)?;
        if claim["role"] != "recipient" {
            return Err(INVALID.into());
        }
        if expires_at <= chrono::Utc::now().timestamp() {
            return Err(EXPIRED.into());
        }
        Ok(Self {
            broker,
            key,
            signing,
            gift_id,
            room,
            expires_at,
            credential: serde_json::json!({"payload":payload,"signature":signature}),
        })
    }
    pub(super) fn preview(&self) -> Result<Preview, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .timeout_global(Some(std::time::Duration::from_secs(20)))
            .build()
            .into();
        let mut response = agent
            .post(format!("{}/preview-read/{}", self.broker, self.room))
            .send_json(&self.credential)
            .map_err(|_| INVALID)?;
        if !response.status().is_success() {
            return Err(INVALID.into());
        }
        let envelope: Value = response
            .body_mut()
            .with_config()
            .limit(180 * 1024)
            .read_json()
            .map_err(|_| INVALID)?;
        self.verify(&envelope)
    }
    fn verify(&self, envelope: &Value) -> Result<Preview, String> {
        const LIMIT: usize = 128 * 1024;
        let mut bytes = decode(envelope["ciphertext"].as_str().ok_or(INVALID)?, LIMIT)?;
        let nonce = decode(envelope["nonce"].as_str().ok_or(INVALID)?, 12)?;
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &self.key).map_err(|_| INVALID)?;
        let plain = aead::LessSafeKey::new(key)
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| INVALID)?,
                aead::Aad::from(b"operalibre-gift-preview-v1"),
                &mut bytes,
            )
            .map_err(|_| INVALID)?;
        let signed: Value = serde_json::from_slice(plain).map_err(|_| INVALID)?;
        let payload = decode(signed["payload"].as_str().ok_or(INVALID)?, LIMIT)?;
        let sig = decode(signed["signature"].as_str().ok_or(INVALID)?, 64)?;
        signature::UnparsedPublicKey::new(&signature::ED25519, self.signing)
            .verify(&payload, &sig)
            .map_err(|_| INVALID)?;
        let mut preview: Preview = serde_json::from_slice(&payload).map_err(|_| INVALID)?;
        if preview.version != 1
            || preview.room != self.room
            || !id(&preview.gift_id)
            || self.gift_id.as_ref().is_some_and(|v| v != &preview.gift_id)
            || preview.expires_at != self.expires_at
            || preview.expires_at <= chrono::Utc::now().timestamp()
            || !digest(&preview.archive_sha256)
            || !(1..=MAX_BYTES).contains(&preview.archive_size)
            || preview.title.trim().is_empty()
            || preview.title.chars().count() > 1024
            || preview.sender.trim().is_empty()
            || preview.sender.chars().count() > 128
            || preview
                .message
                .as_ref()
                .is_some_and(|v| v.chars().count() > 1000)
        {
            return Err(INVALID.into());
        }
        preview.validate_assets()?;
        if let Some(cover) = preview.cover.take() {
            if !preview.assets.iter().any(|v| v.kind == "cover") {
                return Err(INVALID.into());
            }
            preview.thumbnail = Some(cover.bytes().map_err(|_| INVALID)?);
        }
        Ok(preview)
    }
}

impl Preview {
    fn validate_assets(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        let mut total = 0u64;
        if !(1..=256).contains(&self.assets.len())
            || !self
                .assets
                .iter()
                .any(|e| matches!(e.kind.as_str(), "audio" | "ebook"))
        {
            return Err(INVALID.into());
        }
        let count = |kind: &str| {
            self.assets
                .iter()
                .filter(|entry| entry.kind == kind)
                .count()
        };
        if ["alignment", "metadata", "ebook", "cover"]
            .iter()
            .any(|kind| count(kind) > 1)
            || (count("alignment") == 1
                && (count("audio") == 0 || count("ebook") != 1 || count("metadata") != 1))
        {
            return Err(INVALID.into());
        }
        for entry in &self.assets {
            if extension(entry).is_err() || entry.size == 0 {
                return Err(INVALID.into());
            }
            total = total.checked_add(entry.size).ok_or(INVALID)?;
            if !matches!(
                entry.kind.as_str(),
                "metadata" | "audio" | "ebook" | "cover" | "alignment"
            ) || total > MAX_BYTES
                || !digest(&entry.sha256)
                || !names.insert(entry.name.to_lowercase())
                || !(1..=255).contains(&entry.name.len())
                || entry.name.contains(['/', '\\', ':'])
                || entry.name.contains(char::is_control)
                || matches!(entry.name.as_str(), "." | "..")
            {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }
}

use crate::{
    models::{Book, Chapter, ReadingFile, Track},
    offline::{self, OfflineManifest},
};
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::Path,
};

#[derive(serde::Serialize, Deserialize)]
struct Receipt {
    gift_id: String,
    title: String,
    size: u64,
    sha256: String,
    assets: Vec<Entry>,
}

fn private_directory(root: &Path) -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".gift-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir_in(root)
}

fn copy_checked(
    mut source: impl Read,
    mut target: impl Write,
    size: u64,
    hash: &str,
) -> anyhow::Result<()> {
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut total = 0;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total <= size);
        digest.update(&buffer[..n]);
        target.write_all(&buffer[..n])?;
    }
    ensure!(total == size && format!("{:x}", digest.finalize()) == hash);
    Ok(())
}

fn extension(entry: &Entry) -> anyhow::Result<String> {
    let ext = entry
        .name
        .rsplit_once('.')
        .context("Missing extension")?
        .1
        .to_ascii_lowercase();
    ensure!(match entry.kind.as_str() {
        "ebook" => matches!(ext.as_str(), "epub" | "txt" | "html" | "htm"),
        "audio" => matches!(
            ext.as_str(),
            "mp3"
                | "mp4"
                | "m4a"
                | "m4b"
                | "flac"
                | "ogg"
                | "opus"
                | "wav"
                | "aac"
                | "aiff"
                | "aif"
        ),
        "metadata" => ext == "json" && entry.size <= 256 * 1024,
        "alignment" => ext == "json" && entry.size <= 16 * 1024 * 1024,
        "cover" =>
            entry.size <= 16 * 1024 * 1024
                && matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp"),
        _ => false,
    });
    Ok(ext)
}

fn import(root: &Path, pending: &Path) -> anyhow::Result<()> {
    let receipt = pending.join("receipt.json");
    ensure!(receipt.symlink_metadata()?.is_file() && receipt.metadata()?.len() <= 512 * 1024);
    let receipt: Receipt = serde_json::from_slice(&fs::read(receipt)?)?;
    ensure!(
        id(&receipt.gift_id)
            && (1..=256).contains(&receipt.assets.len())
            && (1..=MAX_BYTES).contains(&receipt.size)
    );
    let book_id = format!("local-gift-{}", receipt.gift_id);
    let destination = root.join(&book_id);
    ensure!(!destination.try_exists()?);
    let archive = pending.join("gift.zip");
    ensure!(archive.symlink_metadata()?.is_file());
    let mut file = fs::File::open(archive)?;
    copy_checked(&mut file, std::io::sink(), receipt.size, &receipt.sha256)?;
    file.rewind()?;
    let mut zip = zip::ZipArchive::new(file)?;
    ensure!(zip.len() == receipt.assets.len());
    let staging = private_directory(root)?;
    let mut manifest = OfflineManifest {
        book_id: book_id.clone(),
        track_files: vec![],
        has_reading_file: false,
        has_sync_file: false,
        total_bytes: 0,
    };
    let mut names = HashSet::new();
    let mut metadata = Value::Null;
    let mut tracks = HashMap::new();
    let mut book: Book = serde_json::from_value(
        serde_json::json!({"id":book_id,"title":receipt.title,"addedAt":crate::api::now_unix_ms().to_string()}),
    )?;
    for (i, asset) in receipt.assets.iter().enumerate() {
        let ext = extension(asset)?;
        ensure!(names.insert(asset.name.to_lowercase()) && asset.size > 0);
        let entry = zip.by_name(&asset.name)?;
        ensure!(
            entry.is_file()
                && !entry.is_symlink()
                && entry.size() == asset.size
                && entry.compression() == zip::CompressionMethod::Stored
        );
        let dest = match asset.kind.as_str() {
            "metadata" => {
                ensure!(metadata.is_null());
                let mut bytes = Vec::new();
                copy_checked(entry, &mut bytes, asset.size, &asset.sha256)?;
                metadata = serde_json::from_slice(&bytes)?;
                ensure!(metadata["title"] == book.title);
                book.author = metadata["author"].as_str().map(String::from);
                book.narrator = metadata["narrator"].as_str().map(String::from);
                book.description = metadata["description"].as_str().map(String::from);
                continue;
            }
            "audio" => {
                let name = format!("track-{i}.{ext}");
                tracks.insert(asset.name.clone(), name.clone());
                name
            }
            "ebook" => {
                ensure!(book.reading_file.is_none());
                let mime = match ext.as_str() {
                    "epub" => "application/epub+zip",
                    "txt" => "text/plain",
                    _ => "text/html",
                };
                book.reading_file = Some(ReadingFile {
                    id: format!("{book_id}-reading"),
                    file_name: asset.name.clone(),
                    extension: ext,
                    content_type: mime.into(),
                    url: String::new(),
                });
                manifest.has_reading_file = true;
                "reading.bin".into()
            }
            "cover" => {
                ensure!(book.cover_art_url.is_none());
                let mut bytes = Vec::new();
                copy_checked(entry, &mut bytes, asset.size, &asset.sha256)?;
                if let Ok(png) = super::cover::local(&bytes) {
                    fs::write(staging.path().join("cover.bin"), png)?;
                    book.cover_art_url = Some("gift:cover".into());
                    book.cover_art_content_type = Some("image/png".into());
                }
                continue;
            }
            "alignment" => {
                manifest.has_sync_file = true;
                "sync.json".into()
            }
            _ => anyhow::bail!("Unknown asset"),
        };
        manifest.total_bytes = manifest
            .total_bytes
            .checked_add(asset.size)
            .filter(|v| *v <= MAX_BYTES)
            .context("Oversized gift")?;
        copy_checked(
            entry,
            fs::File::create_new(staging.path().join(dest))?,
            asset.size,
            &asset.sha256,
        )?;
    }
    let mut offset = 0.;
    for (index, track) in metadata["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let file = track["fileName"].as_str().context("Track name")?;
        manifest
            .track_files
            .push(tracks.remove(file).context("Missing audio")?);
        let duration = track["durationSeconds"]
            .as_f64()
            .filter(|value| *value > 0. && *value <= 31_536_000.)
            .context("Track duration")?;
        let title = track["title"].as_str().unwrap_or(file).to_owned();
        let tid = format!("{book_id}-{index}");
        let mut chapters = Vec::new();
        for c in track["chapters"].as_array().into_iter().flatten() {
            let start = c["startSeconds"].as_f64().context("Chapter start")?;
            let end = c["endSeconds"].as_f64().unwrap_or(duration);
            ensure!(start >= 0. && start <= end && end <= duration && chapters.len() < 4096);
            chapters.push(Chapter {
                id: format!("{tid}-{}", chapters.len()),
                title: c["title"].as_str().unwrap_or(&title).into(),
                track_id: tid.clone(),
                track_index: index,
                start_seconds: offset + start,
                end_seconds: Some(offset + end),
                source: "gift".into(),
            });
        }
        if chapters.is_empty() {
            chapters.push(Chapter {
                id: tid.clone(),
                title: title.clone(),
                track_id: tid.clone(),
                track_index: index,
                start_seconds: offset,
                end_seconds: Some(offset + duration),
                source: "track".into(),
            })
        }
        book.chapters.extend(chapters.iter().cloned());
        book.tracks.push(Track {
            id: tid,
            title,
            file_name: file.into(),
            index,
            duration_seconds: Some(duration),
            stream_url: String::new(),
            download_url: None,
            chapters,
            metadata: Default::default(),
        });
        offset += duration;
    }
    ensure!(tracks.is_empty());
    book.track_count = book.tracks.len();
    book.duration_seconds = (offset > 0.).then_some(offset);
    if let Some(asset) = receipt.assets.iter().find(|v| v.kind == "alignment") {
        super::alignment::bind(&mut book, staging.path(), &metadata, &asset.name)?;
    } else {
        ensure!(metadata.get("alignment").is_none())
    }
    fs::write(staging.path().join("book.json"), serde_json::to_vec(&book)?)?;
    offline::write_manifest(staging.path(), &manifest).map_err(anyhow::Error::msg)?;
    fs::rename(staging.path(), destination)?;
    Ok(())
}

fn accept(root: &Path, url: &str, preview: &Preview) -> Result<(), String> {
    let storage = "Could not prepare private gift storage.";
    if preview.expires_at <= chrono::Utc::now().timestamp() {
        return Err(EXPIRED.into());
    }
    if root
        .join(format!("local-gift-{}", preview.gift_id))
        .exists()
    {
        return Err("Already in your local library.".into());
    }
    fs::create_dir_all(root).map_err(|_| storage)?;
    let pending = private_directory(root).map_err(|_| storage)?;
    let receipt = Receipt {
        gift_id: preview.gift_id.clone(),
        title: preview.title.clone(),
        size: preview.archive_size,
        sha256: preview.archive_sha256.clone(),
        assets: preview.assets.clone(),
    };
    fs::write(
        pending.path().join("receipt.json"),
        serde_json::to_vec(&receipt).map_err(|_| storage)?,
    )
    .map_err(|_| storage)?;
    super::transport::receive(url, &pending.path().join("gift.zip"))?;
    let directory = pending.keep();
    finish(root, &directory)
}

fn finish(root: &Path, directory: &Path) -> Result<(), String> {
    import(root, directory)
        .map_err(|_| "The gift could not be imported. The staged files were kept for recovery.")?;
    let _ = fs::remove_dir_all(directory);
    Ok(())
}

fn recover(root: &Path) -> Result<(), String> {
    let missing = "No completed gift is waiting for import.";
    let mut result = Err(missing.into());
    for entry in fs::read_dir(root).map_err(|_| missing)?.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && entry.file_name().to_string_lossy().starts_with(".gift-")
            && entry.path().join("gift.zip").is_file()
        {
            result = finish(root, &entry.path());
            if result.is_ok() {
                break;
            }
        }
    }
    result
}

#[derive(Default)]
pub(super) struct Receiving {
    url: TextEdit,
    verified: Option<(String, Preview)>,
    art: Option<rune::Image>,
    busy: bool,
    result: String,
}

pub(crate) fn open_url(s: &mut AppState, url: &str) {
    if !url.starts_with("operalibre://gift#") || s.incoming_gift.is_some() || s.gifts.receive.busy {
        return;
    }
    match Link::parse(url) {
        Ok(_) => s.incoming_gift = Some(url.to_owned()),
        Err(message) => s.show_toast(message, true),
    }
}

pub(crate) fn incoming(s: &AppState, p: &Palette) -> Option<El> {
    let url = s.incoming_gift.as_deref()?;
    let broker = Link::parse(url)
        .map(|link| link.broker)
        .unwrap_or_else(|_| "expired link".into());
    let local = !s.is_authenticated() || s.demo_mode;
    let mut dialog = col()
        .key("incoming-gift")
        .w_full()
        .h_full()
        .fill(p.stage_bg)
        .padding(56.)
        .gap(14.)
        .child(
            text("Open a book gift?")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(hint(
            format!("Previewing contacts {broker}. You can review the files before accepting."),
            p,
        ));
    if local {
        dialog = dialog.child(hint("This opens your On this Mac library.", p));
    }
    if !s.restoring_session {
        dialog = dialog.child(primary_button(
            "incoming-preview",
            "Preview gift",
            None,
            p,
            |s| {
                let Some(url) = s.incoming_gift.take() else {
                    return;
                };
                if !s.is_authenticated() || s.demo_mode {
                    s.open_local();
                }
                s.window_modes.desk = false;
                s.navigate(crate::state::Screen::Settings);
                s.gifts.receive = Receiving {
                    url: TextEdit::new(url),
                    ..Default::default()
                };
                start(s, Step::Preview);
            },
        ));
    }
    Some(dialog.child(secondary_button(
        "incoming-cancel",
        "Cancel",
        None,
        false,
        p,
        |s| s.incoming_gift = None,
    )))
}

enum Step {
    Preview,
    Accept,
    Recover,
}
fn start(s: &mut AppState, step: Step) {
    let state = &mut s.gifts.receive;
    if s.demo_mode || state.busy {
        return;
    }
    let Some(handle) = s.handle.clone() else {
        return;
    };
    let epoch = s.auth_epoch;
    let url = std::mem::take(&mut state.url).text.clone();
    let ready = state.verified.take();
    state.art = None;
    let retry = ready.as_ref().map(|(url, _)| url.clone());
    state.busy = true;
    std::thread::spawn(move || {
        let root =
            || offline::offline_root().ok_or_else(|| "Local storage is unavailable.".to_owned());
        let result = (|| -> Result<Option<(String, Preview)>, String> {
            match step {
                Step::Preview => {
                    let link = Link::parse(url.trim())?;
                    return Ok(Some((
                        url.trim().to_owned(),
                        super::transport::preview(&link, &root()?)?,
                    )));
                }
                Step::Accept => {
                    let (url, preview) = ready.ok_or(INVALID)?;
                    accept(&root()?, &url, &preview)?
                }
                Step::Recover => recover(&root()?)?,
            }
            Ok(None)
        })();
        handle.update(move |s, _| {
            if s.auth_epoch != epoch {
                return;
            }
            let state = &mut s.gifts.receive;
            state.busy = false;
            match result {
                Ok(Some(mut verified)) => {
                    if let Some(bytes) = verified.1.thumbnail.take() {
                        s.covers.store_bytes(
                            format!("gift-preview-{}", verified.1.gift_id),
                            bytes,
                            s.audio.active_book_id.as_deref(),
                        );
                        state.art = s
                            .covers
                            .get(&format!("gift-preview-{}", verified.1.gift_id))
                            .cloned();
                    } else {
                        state.art = None
                    }
                    state.verified = Some(verified);
                    state.result.clear()
                }
                Ok(None) => {
                    state.result = "Saved to your local library.".into();
                    if s.session.is_none() {
                        s.refresh_library()
                    }
                }
                Err(message) => {
                    state.result = message;
                    if let Some(url) = retry {
                        state.url = TextEdit::new(url)
                    }
                }
            }
        });
    });
}

pub(super) fn settings(s: &AppState, p: &Palette) -> El {
    let state = &s.gifts.receive;
    let mut panel = col().w_full().gap(8.);
    if state.busy {
        return panel.child(hint("Checking gift…", p));
    }
    if let Some((_, preview)) = &state.verified {
        if let Some(art) = &state.art {
            panel = panel.child(
                el().size(112., 112.)
                    .clip_rounded(8.)
                    .pixels_fit(art.pixels(), rune::SurfaceFit::Fill),
            )
        }
        return panel
            .child(hint(
                format!(
                    "{} from {} · {} files · {}",
                    preview.title,
                    preview.sender,
                    preview.assets.len(),
                    format_bytes(preview.archive_size)
                ),
                p,
            ))
            .child(hint(preview.message.as_deref().unwrap_or_default(), p))
            .child(
                row()
                    .gap(8.)
                    .child(primary_button(
                        "gift-accept",
                        "Accept into local library",
                        None,
                        p,
                        |s| start(s, Step::Accept),
                    ))
                    .child(secondary_button(
                        "gift-dismiss",
                        "Decline",
                        None,
                        false,
                        p,
                        |s| s.gifts.receive = Receiving::default(),
                    )),
            );
    }
    if !state.result.is_empty() {
        panel = panel.child(hint(&state.result, p))
    }
    panel
        .child(field(
            "gift-receive",
            "Paste a private gift link",
            &state.url,
            true,
            p,
            |s| &mut s.gifts.receive.url,
        ))
        .child(
            row()
                .flex_wrap()
                .gap(8.)
                .child(primary_button(
                    "gift-preview",
                    "Preview gift",
                    None,
                    p,
                    |s| start(s, Step::Preview),
                ))
                .child(secondary_button(
                    "gift-recover-import",
                    "Recover import",
                    None,
                    false,
                    p,
                    |s| start(s, Step::Recover),
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;
    use serde_json::json;

    fn hash(data: &[u8]) -> String {
        format!("{:x}", Sha256::digest(data))
    }

    #[test]
    fn encrypted_preview_is_bound_to_the_link() {
        let keys = signature::Ed25519KeyPair::from_seed_unchecked(&[4; 32]).unwrap();
        let expiry = chrono::Utc::now().timestamp() + 300;
        let claim = json!({"role":"recipient","room":"abcdefghijklmnop","expiresAt":expiry});
        let credential = json!({"payload":claim.to_string(),"signature":"a".repeat(64)});
        let url = format!(
            "https://fixture.invalid/gift#broker=https%3A%2F%2Ffixture.invalid&gift={}&signing={}&key={}&id=1234567890123456",
            B64.encode(credential.to_string()),
            B64.encode(keys.public_key()),
            B64.encode([2; 32])
        );
        let mut state = AppState::default();
        let incoming_url = url.replace("https://fixture.invalid/gift", "operalibre://gift");
        open_url(&mut state, &url);
        assert!(state.incoming_gift.is_none());
        open_url(&mut state, &incoming_url);
        assert_eq!(state.incoming_gift.as_ref(), Some(&incoming_url));
        assert!(!state.gifts.receive.busy && state.gifts.receive.verified.is_none());
        let mut link = Link::parse(&url).unwrap();
        for suffix in ["&broker=bad", "&gift=extra", "&recoverySecret=bad"] {
            assert!(Link::parse(&format!("{url}{suffix}")).is_err())
        }
        let payload=json!({"version":1,"giftId":"1234567890123456","room":"abcdefghijklmnop","expiresAt":expiry,"archiveSize":100,"archiveSha256":hash(b"zip"),"title":"Example","sender":"Reader","assets":[{"name":"book.epub","size":4,"kind":"ebook","sha256":hash(b"book")}]}).to_string();
        let mut bytes=json!({"payload":B64.encode(&payload),"signature":B64.encode(keys.sign(payload.as_bytes()))}).to_string().into_bytes();
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &link.key).unwrap();
        aead::LessSafeKey::new(key)
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key([3; 12]),
                aead::Aad::from(b"operalibre-gift-preview-v1"),
                &mut bytes,
            )
            .unwrap();
        let envelope = json!({"nonce":B64.encode([3;12]),"ciphertext":B64.encode(bytes)});
        assert_eq!(link.verify(&envelope).unwrap().title, "Example");
        link.room.push('x');
        assert!(link.verify(&envelope).is_err());
        link.room.pop();
        link.signing[0] ^= 1;
        assert!(link.verify(&envelope).is_err());
    }

    #[test]
    fn covered_read_along_import_binds_the_epub_and_audio_order() {
        let root = tempfile::tempdir().unwrap();
        let pending = private_directory(root.path()).unwrap();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let map = json!({"version":2,"precision":"sentence","fragments":[{"href":"text/first.xhtml","text":"Élan returned.","startSeconds":0,"endSeconds":2}]});
        let metadata = json!({"version":1,"title":"Example","tracks":[{"index":0,"fileName":"01.mp3","title":"Opening","durationSeconds":3,"chapters":[]}],
            "alignment":{"assetName":"alignment.sync.json","ebookAssetName":"book.epub","audioAssetNames":["01.mp3"],"timeline":"book","precision":"sentence"}});
        let mut cover = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 4)
            .write_to(&mut cover, image::ImageFormat::Png)
            .unwrap();
        let mut assets = Vec::new();
        for (kind, name, data) in [
            ("audio", "01.mp3", vec![1, 2, 3]),
            ("ebook", "book.epub", crate::reader::document::tests::epub()),
            (
                "metadata",
                "metadata.json",
                metadata.to_string().into_bytes(),
            ),
            (
                "alignment",
                "alignment.sync.json",
                map.to_string().into_bytes(),
            ),
            ("cover", "cover.png", cover.into_inner()),
        ] {
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .large_file(true)
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(&data).unwrap();
            assets.push(Entry {
                name: name.into(),
                size: data.len() as u64,
                kind: kind.into(),
                sha256: hash(&data),
            });
        }
        let bytes = zip.finish().unwrap().into_inner();
        let receipt = Receipt {
            gift_id: "1234567890123456".into(),
            title: "Example".into(),
            size: bytes.len() as u64,
            sha256: hash(&bytes),
            assets,
        };
        fs::write(pending.path().join("gift.zip"), bytes).unwrap();
        fs::write(
            pending.path().join("receipt.json"),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        import(root.path(), pending.path()).unwrap();
        let dir = root.path().join("local-gift-1234567890123456");
        let mut book: Book =
            serde_json::from_slice(&fs::read(dir.join("book.json")).unwrap()).unwrap();
        assert!(book.sync_file.is_some() && dir.join("sync.json").exists());
        assert_eq!(book.cover_art_url.as_deref(), Some("gift:cover"));
        assert!(dir.join("cover.bin").exists());
        let mut wrong = metadata;
        wrong["alignment"]["audioAssetNames"][0] = "other.mp3".into();
        assert!(
            super::super::alignment::bind(&mut book, &dir, &wrong, "alignment.sync.json").is_err()
        );
    }

    #[test]
    fn recovery_verifies_each_file_before_atomic_local_import() {
        let root = tempfile::tempdir().unwrap();
        let pending = private_directory(root.path()).unwrap();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let data = b"Chapter one";
        zip.start_file(
            "book.txt",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(data).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        fs::write(pending.path().join("gift.zip"), &bytes).unwrap();
        let mut receipt = Receipt {
            gift_id: "1234567890123456".into(),
            title: "Example".into(),
            size: bytes.len() as u64,
            sha256: hash(&bytes),
            assets: vec![Entry {
                kind: "ebook".into(),
                name: "book.txt".into(),
                size: data.len() as u64,
                sha256: hash(b"wrong"),
            }],
        };
        let write = |r: &Receipt| {
            fs::write(
                pending.path().join("receipt.json"),
                serde_json::to_vec(r).unwrap(),
            )
            .unwrap()
        };
        write(&receipt);
        let final_path = root.path().join("local-gift-1234567890123456");
        assert!(recover(root.path()).is_err());
        assert!(!final_path.exists());
        receipt.assets[0].sha256 = hash(data);
        write(&receipt);
        recover(root.path()).unwrap();
        assert_eq!(fs::read(final_path.join("reading.bin")).unwrap(), data);
        assert!(final_path.join("manifest.json").exists());
        assert!(recover(root.path()).is_err());
    }
}
