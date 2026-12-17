//! Resumable gift recipient. Preview keys and archive bytes stay off the broker.
use super::receive::{Link, Preview};
use anyhow::{Context, Result, bail, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use ring::{
    aead, hmac,
    rand::{SecureRandom, SystemRandom},
    signature,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::mpsc,
    time::{sleep, timeout},
};
use webrtc::{
    data_channel::{DataChannel, DataChannelEvent},
    peer_connection::{
        PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfiguration,
        RTCConfigurationBuilder, RTCIceGatheringState, RTCIceServer, RTCIceTransportPolicy,
    },
};

#[cfg(test)]
const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

const RETRY: &str = "Gift transfer interrupted. Reopen the same link to try again.";
const STAGE_PREFIX: &str = ".rune-receive-v1-";
const MAX_STATE: u64 = 16 * 1024;
const MAX_GENERATION: u64 = 9_007_199_254_740_991;

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Capability {
    payload: String,
    signature: String,
}

impl Capability {
    fn nonce(&self, link: &Link, previous: Option<&str>) -> Result<String> {
        ensure!(
            self.payload.len() <= 4096
                && self.signature.len() == 64
                && self
                    .signature
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let claim: Value = serde_json::from_str(&self.payload)?;
        let nonce = claim["nonce"].as_str().context("missing nonce")?;
        ensure!(
            claim["role"] == "recipient"
                && claim["room"] == link.room
                && claim["expiresAt"] == link.expires_at
                && (16..=128).contains(&nonce.len())
                && nonce
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        );
        if let Some(previous) = previous {
            ensure!(claim["previousNonce"] == previous && nonce != previous);
        }
        Ok(nonce.to_owned())
    }
}

#[derive(Deserialize, Serialize)]
struct Pending {
    successor: Capability,
    generation: u64,
}

#[derive(Deserialize, Serialize)]
struct Recovery {
    secret: String,
    current: Capability,
    pending: Option<Pending>,
    gift_id: String,
    size: u64,
    sha256: String,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("randomness unavailable"))?;
    Ok(bytes)
}

impl Recovery {
    fn new(link: &Link, p: &Preview) -> Result<Self> {
        let current: Capability = serde_json::from_value(link.credential.clone())?;
        current.nonce(link, None)?;
        Ok(Self {
            secret: B64.encode(random::<32>()?),
            current,
            pending: None,
            gift_id: p.gift_id.clone(),
            size: p.archive_size,
            sha256: p.archive_sha256.clone(),
        })
    }

    fn authorized(&self, link: &Link, cap: &Capability) -> Link {
        Link {
            broker: link.broker.clone(),
            key: link.key,
            signing: link.signing,
            room: link.room.clone(),
            gift_id: link.gift_id.clone(),
            expires_at: link.expires_at,
            credential: json!({"payload":cap.payload,"signature":cap.signature,"recoverySecret":self.secret}),
        }
    }

    fn preview(&self, link: &Link) -> Result<Preview> {
        // A crash after /resume may leave either credential active.
        for cap in self
            .pending
            .iter()
            .map(|p| &p.successor)
            .chain([&self.current])
        {
            if let Ok(p) = self.authorized(link, cap).preview() {
                ensure!(
                    p.gift_id == self.gift_id
                        && p.archive_size == self.size
                        && p.archive_sha256 == self.sha256
                );
                return Ok(p);
            }
        }
        bail!("preview unavailable")
    }
}

// Hold a per-link OS lock from prefix inspection through promotion. Never store
// the link itself. Its private key protects credentials at rest and its identity
// scopes the record to exactly one broker, invitation, and sender.
struct Storage {
    dir: PathBuf,
    key: aead::LessSafeKey,
}

fn private_file(path: &Path) -> Result<File> {
    let mut options = File::options();
    options.read(true).write(true);
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(meta.is_file());
            #[cfg(unix)]
            ensure!(std::os::unix::fs::MetadataExt::nlink(&meta) == 1);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            options.create_new(true);
        }
        Err(e) => return Err(e.into()),
    }
    Ok(options.open(path)?)
}

impl Storage {
    fn new(root: &Path, link: &Link) -> Result<Self> {
        let identity = serde_json::to_vec(&(
            "operalibre-gift-recovery-v1",
            &link.broker,
            &link.credential,
            &link.signing,
            &link.gift_id,
        ))?;
        let derived = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &link.key), &identity);
        let dir = root.join(format!(
            "{STAGE_PREFIX}{}-{:x}",
            link.expires_at,
            Sha256::digest(derived.as_ref())
        ));
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, derived.as_ref())
            .map_err(|_| anyhow::anyhow!("invalid key"))?;
        Ok(Self {
            dir,
            key: aead::LessSafeKey::new(key),
        })
    }

    fn lock(&self) -> Result<File> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        if let Err(e) = builder.create(&self.dir) {
            ensure!(
                e.kind() == std::io::ErrorKind::AlreadyExists
                    && self.dir.symlink_metadata()?.is_dir()
            );
        }
        let lock = private_file(&self.dir.join("lock"))?;
        lock.try_lock()?;
        Ok(lock)
    }

    fn load(&self, link: &Link) -> Result<Option<Recovery>> {
        let path = self.dir.join("state");
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        ensure!(meta.is_file() && (28..=MAX_STATE).contains(&meta.len()));
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_STATE + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == meta.len());
        let (nonce, body) = bytes.split_at_mut(12);
        let nonce = aead::Nonce::assume_unique_for_key(nonce.try_into()?);
        let plain = self
            .key
            .open_in_place(nonce, aead::Aad::empty(), body)
            .map_err(|_| anyhow::anyhow!("invalid recovery state"))?;
        let state: Recovery = serde_json::from_slice(plain)?;
        ensure!(B64.decode(&state.secret)?.len() == 32);
        let current = state.current.nonce(link, None)?;
        if let Some(pending) = &state.pending {
            ensure!(pending.generation < MAX_GENERATION);
            pending.successor.nonce(link, Some(&current))?;
        }
        Ok(Some(state))
    }

    fn save(&self, state: &Recovery) -> Result<()> {
        let nonce = random::<12>()?;
        let mut bytes = serde_json::to_vec(state)?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut bytes,
            )
            .map_err(|_| anyhow::anyhow!("cannot seal state"))?;
        ensure!(bytes.len() + nonce.len() <= MAX_STATE as usize);
        let mut temp = tempfile::NamedTempFile::new_in(&self.dir)?;
        temp.write_all(&nonce)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(self.dir.join("state"))?;
        #[cfg(unix)]
        File::open(&self.dir)?.sync_all()?;
        Ok(())
    }
}

fn sweep(root: &Path) {
    let Ok(entries) = root.read_dir() else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((expiry, id)) = name
            .to_str()
            .and_then(|s| s.strip_prefix(STAGE_PREFIX))
            .and_then(|s| s.split_once('-'))
        else {
            continue;
        };
        if id.len() != 64
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || !expiry
                .parse::<i64>()
                .is_ok_and(|t| t < chrono::Utc::now().timestamp() - 60)
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let dir = entry.path();
        if let Ok(lock) = private_file(&dir.join("lock"))
            && lock.try_lock().is_ok()
        {
            let _ = fs::remove_file(dir.join("archive.part"));
            let _ = fs::remove_file(dir.join("state"));
            drop(lock);
            let _ = fs::remove_file(dir.join("lock"));
            let _ = fs::remove_dir(dir);
        }
    }
}

pub(super) fn preview(link: &Link, root: &Path) -> Result<Preview, String> {
    sweep(root);
    let storage = Storage::new(root, link).map_err(|_| RETRY)?;
    if !storage.dir.try_exists().map_err(|_| RETRY)? {
        return link.preview();
    }
    let _lock = storage.lock().map_err(|_| RETRY)?;
    match storage.load(link).map_err(|_| RETRY)? {
        Some(state) => state.preview(link).map_err(|_| RETRY.to_owned()),
        None => link.preview(),
    }
}

/// Called on the import worker. Only confirmed ZIPs are visible to the importer.
pub fn receive(gift_url: &str, output: &Path) -> Result<(), String> {
    let link = Link::parse(gift_url)?;
    let root = crate::offline::offline_root().ok_or("Local storage unavailable.")?;
    let storage = Storage::new(&root, &link).map_err(|_| RETRY)?;
    let lock = storage
        .lock()
        .map_err(|_| "Could not lock the gift download.")?;
    let mut stored = storage.load(&link).map_err(|_| RETRY)?;
    let preview = match &stored {
        Some(s) => s.preview(&link).map_err(|_| RETRY)?,
        None => link.preview()?,
    };
    let config = configuration(&preview).map_err(|_| "Invalid gift connection settings.")?;
    let path = storage.dir.join("archive.part");
    let transfer = || -> Result<()> {
        ensure!(
            output.file_name().is_some()
                && output
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        );
        let mut file = private_file(&path)?;
        if stored.is_none() {
            ensure!(file.metadata()?.len() == 0);
            let state = Recovery::new(&link, &preview)?;
            storage.save(&state)?;
            stored = Some(state);
        }
        let state = stored.as_mut().context("missing state")?;
        let prefix = Prefix::inspect(&mut file, &preview)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(download(
            &link, &preview, config, &mut file, prefix, &storage, state,
        ))?;
        drop(file);
        fs::hard_link(&path, output)?;
        Ok(())
    };
    // Suppress library errors, which may contain credentials or SDP.
    transfer().map_err(|_| {
        if expired(&preview) {
            "This gift has expired."
        } else {
            RETRY
        }
    })?;
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(storage.dir.join("state"));
    drop(lock);
    let _ = fs::remove_file(storage.dir.join("lock"));
    let _ = fs::remove_dir(storage.dir);
    Ok(())
}

struct Prefix {
    offset: u64,
    digest: Sha256,
}

impl Prefix {
    fn inspect(file: &mut File, p: &Preview) -> Result<Self> {
        let offset = file.metadata()?.len();
        ensure!(offset <= p.archive_size);
        file.rewind()?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 65536];
        let mut remaining = offset;
        while remaining > 0 {
            ensure!(!expired(p));
            let len = remaining.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..len])?;
            digest.update(&buffer[..len]);
            remaining -= len as u64;
        }
        Ok(Self { offset, digest })
    }
    fn sha(&self) -> String {
        format!("{:x}", self.digest.clone().finalize())
    }
}

fn expired(preview: &Preview) -> bool {
    chrono::Utc::now().timestamp() >= preview.expires_at
}

struct Broker<'a> {
    client: ureq::Agent,
    link: &'a Link,
    secret: String,
}

trait Requests {
    async fn request(&self, route: &str, cap: &Capability, body: Value) -> Result<(u16, Value)>;

    async fn session(&self, cap: &Capability) -> Result<Option<u64>> {
        let (status, body) = self.request("session", cap, json!({})).await?;
        if status == 403 {
            return Ok(None);
        }
        ensure!(status == 200);
        Ok(Some(
            body["generation"]
                .as_u64()
                .filter(|g| *g < MAX_GENERATION)
                .context("invalid session")?,
        ))
    }
}

impl Requests for Broker<'_> {
    async fn request(
        &self,
        route: &str,
        cap: &Capability,
        mut body: Value,
    ) -> Result<(u16, Value)> {
        ensure!(self.link.expires_at > chrono::Utc::now().timestamp());
        let client = self.client.clone();
        let url = format!("{}/{route}/{}", self.link.broker, self.link.room);
        body["payload"] = json!(cap.payload);
        body["signature"] = json!(cap.signature);
        body["recoverySecret"] = json!(self.secret);
        let body = serde_json::to_vec(&body)?;
        ensure!(body.len() <= 8192);
        tokio::task::spawn_blocking(move || {
            let mut response = client
                .post(url)
                .header("Content-Type", "application/json")
                .send(&body)?;
            let status = response.status().as_u16();
            ensure!(matches!(status, 200 | 204 | 403));
            let value = if status == 200 {
                response
                    .body_mut()
                    .with_config()
                    .limit(160 * 1024)
                    .read_json()?
            } else {
                Value::Null
            };
            Ok((status, value))
        })
        .await?
    }
}

async fn rotate(
    api: &impl Requests,
    link: &Link,
    storage: &Storage,
    state: &mut Recovery,
) -> Result<u64> {
    if state.pending.is_none()
        && state.current.payload == link.credential["payload"]
        && state.current.signature == link.credential["signature"]
    {
        ensure!(
            api.request("recovery-claim", &state.current, json!({}))
                .await?
                .0
                == 204
        );
    }
    let active = match &state.pending {
        Some(p) => api.session(&p.successor).await?,
        None => None,
    };
    let generation = if let Some(g) = active {
        g
    } else {
        let base = api
            .session(&state.current)
            .await?
            .context("claim unavailable")?;
        let successor = if let Some(p) = &state.pending {
            ensure!(base >= p.generation);
            p.successor.clone()
        } else {
            let (status, value) = api
                .request("recovery-successor", &state.current, json!({}))
                .await?;
            ensure!(status == 200);
            let successor: Capability = serde_json::from_value(value)?;
            successor.nonce(link, Some(&state.current.nonce(link, None)?))?;
            successor
        };
        state.pending = Some(Pending {
            successor: successor.clone(),
            generation: base,
        });
        storage.save(state)?;
        // Even a lost response can mean rotation committed. Only /session decides.
        let _ = api
            .request(
                "resume",
                &state.current,
                json!({"generation":base,
            "nextPayload":successor.payload,"nextSignature":successor.signature}),
            )
            .await;
        api.session(&successor)
            .await?
            .context("rotation not confirmed")?
    };
    let pending = state.pending.take().context("missing successor")?;
    ensure!(generation > pending.generation);
    state.current = pending.successor;
    storage.save(state)?;
    Ok(generation)
}

struct Session<'a> {
    broker: &'a Broker<'a>,
    active: &'a Capability,
    generation: u64,
}

impl Session<'_> {
    async fn signal(&self, sequence: u8, kind: &str, message: Value) -> Result<()> {
        let (status, _) = self
            .broker
            .request(
                "send",
                self.active,
                json!({"generation":self.generation,
            "sequence":sequence,"kind":kind,"message":message.to_string()}),
            )
            .await?;
        ensure!(status == 204);
        Ok(())
    }

    async fn offer(&self, attempt: &Attempt<'_>) -> Result<String> {
        self.signal(
            1,
            "ready",
            json!({"challenge":attempt.challenge,"resume":{
            "offset":attempt.offset,"prefixSha256":attempt.prefix_sha}}),
        )
        .await?;
        loop {
            let (status, signals) = self
                .broker
                .request(
                    "poll",
                    self.active,
                    json!({"generation":self.generation,"after":0}),
                )
                .await?;
            ensure!(status == 200);
            match signals.as_array().context("invalid signals")?.as_slice() {
                [] => sleep(Duration::from_millis(250)).await,
                [item] if item["kind"] == "offer" && item["sequence"] == 1 => {
                    let message = item["message"].as_str().context("missing offer")?;
                    ensure!(message.len() <= 7168);
                    return attempt.verify_offer(message, &self.broker.link.signing);
                }
                _ => bail!("unexpected signaling message"),
            }
        }
    }

    async fn check(&self) -> Result<()> {
        ensure!(self.broker.session(self.active).await? == Some(self.generation));
        Ok(())
    }

    async fn monitor(&self) -> Result<()> {
        loop {
            sleep(Duration::from_secs(1)).await;
            self.check().await?;
        }
    }
}

#[derive(Deserialize)]
struct SignedOffer {
    payload: String,
    signature: String,
}

struct Attempt<'a> {
    preview: &'a Preview,
    generation: u64,
    challenge: String,
    offset: u64,
    prefix_sha: String,
}

impl Attempt<'_> {
    fn verify_offer(&self, envelope: &str, signing: &[u8; 32]) -> Result<String> {
        let signed: SignedOffer = serde_json::from_str(envelope)?;
        let bytes = B64.decode(signed.payload)?;
        let mut message = b"operalibre-gift-peer-offer-v1\0".to_vec();
        message.extend_from_slice(&bytes);
        signature::UnparsedPublicKey::new(&signature::ED25519, signing)
            .verify(&message, &B64.decode(signed.signature)?)
            .map_err(|_| anyhow::anyhow!("invalid sender signature"))?;
        let offer: Value = serde_json::from_slice(&bytes)?;
        let p = self.preview;
        ensure!(
            !expired(p)
                && offer["version"] == 1
                && offer["room"] == p.room
                && offer["giftId"] == p.gift_id
                && offer["expiresAt"] == p.expires_at
                && offer["archiveSize"] == p.archive_size
                && offer["archiveSha256"] == p.archive_sha256
                && offer["generation"] == self.generation
                && offer["challenge"] == self.challenge
                && offer["offset"] == self.offset
                && offer["prefixSha256"] == self.prefix_sha
        );
        let description = offer["offer"].as_str().context("missing description")?;
        ensure!((1..=4096).contains(&description.len()));
        Ok(description.to_owned())
    }

    fn proof(&self, key: &[u8; 32], offer: &str, answer: &str) -> String {
        let p = self.preview;
        let transcript = format!(
            "operalibre-peer-proof-v1\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{:x}\n{:x}",
            p.room,
            p.gift_id,
            p.expires_at,
            self.generation,
            p.archive_size,
            p.archive_sha256,
            self.offset,
            self.prefix_sha,
            self.challenge,
            Sha256::digest(offer),
            Sha256::digest(answer)
        );
        let derived = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, key),
            b"operalibre-peer-proof-key-v1",
        );
        B64.encode(hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref()),
            transcript.as_bytes(),
        ))
    }
}

struct Recipient {
    gathered: mpsc::Sender<()>,
    channels: mpsc::Sender<Arc<dyn DataChannel>>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Recipient {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.gathered.try_send(());
        }
    }
    async fn on_data_channel(&self, channel: Arc<dyn DataChannel>) {
        let _ = self.channels.try_send(channel);
    }
}

async fn download(
    link: &Link,
    preview: &Preview,
    config: RTCConfiguration,
    file: &mut File,
    prefix: Prefix,
    storage: &Storage,
    state: &mut Recovery,
) -> Result<()> {
    let broker = Broker {
        client: ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into(),
        link,
        secret: state.secret.clone(),
    };
    let (gathered, mut gather) = mpsc::channel(1);
    let (channels, mut incoming) = mpsc::channel(1);
    let peer = PeerConnectionBuilder::new()
        .with_configuration(config)
        .with_handler(Arc::new(Recipient { gathered, channels }))
        .with_udp_addrs(vec!["0.0.0.0:0".to_owned()])
        .with_data_channel_send_buffer_limit(256 * 1024)
        .build()
        .await?;
    let remaining = (preview.expires_at - chrono::Utc::now().timestamp()).clamp(0, 86400);
    let transfer = async {
        let negotiate = async {
            ensure!(!expired(preview));
            let generation = rotate(&broker, link, storage, state).await?;
            let session = Session {
                broker: &broker,
                active: &state.current,
                generation,
            };
            let attempt = Attempt {
                preview,
                generation,
                challenge: B64.encode(random::<32>()?),
                offset: prefix.offset,
                prefix_sha: prefix.sha(),
            };
            let offer = session.offer(&attempt).await?;
            let answer = create_answer(&peer, &mut gather, &offer).await?;
            let proof = attempt.proof(&link.key, &offer, &answer);
            session
                .signal(2, "answer", json!({"descriptionJson":answer,"proof":proof}))
                .await?;
            Ok::<_, anyhow::Error>(generation)
        };
        let generation = timeout(Duration::from_secs(30), negotiate).await??;
        let session = Session {
            broker: &broker,
            active: &state.current,
            generation,
        };
        tokio::select! {
            result = session.monitor() => result,
            result = async {
                let channel = timeout(Duration::from_secs(30), incoming.recv()).await?.context("no channel")?;
                tokio::select! {
                    result=receive_archive(&*channel,preview,file,prefix,session.check())=>result,
                    _=incoming.recv()=>bail!("unexpected second channel"),
                }
            } => result,
        }
    };
    let outcome = timeout(Duration::from_secs(remaining as u64), transfer).await;
    let _ = timeout(Duration::from_secs(5), peer.close()).await;
    outcome?
}

async fn create_answer(
    peer: &dyn PeerConnection,
    gather: &mut mpsc::Receiver<()>,
    offer: &str,
) -> Result<String> {
    peer.set_remote_description(serde_json::from_str(offer)?)
        .await?;
    peer.set_local_description(peer.create_answer(None).await?)
        .await?;
    gather.recv().await.context("gathering closed")?;
    let description = peer.local_description().await.context("missing answer")?;
    // Data channels use only component 1. Bound the exact bytes covered by the proof.
    let mut lines: Vec<_> = description
        .sdp
        .split_inclusive('\n')
        .filter(|line| {
            line.strip_prefix("a=candidate:")
                .is_none_or(|c| c.split_ascii_whitespace().nth(1) == Some("1"))
        })
        .collect();
    loop {
        let answer = json!({"type":"answer","sdp":lines.concat()}).to_string();
        if answer.len() <= 4096 {
            return Ok(answer);
        }
        let spare = ["srflx", "relay", "host"]
            .into_iter()
            .find_map(|kind| {
                let mut matches = lines.iter().enumerate().filter(|(_, line)| {
                    let mut fields = line.split_ascii_whitespace();
                    line.starts_with("a=candidate:")
                        && fields.any(|f| f == "typ")
                        && fields.next() == Some(kind)
                });
                matches.next()?;
                matches.next_back().map(|(i, _)| i)
            })
            .context("oversized answer")?;
        lines.remove(spare);
    }
}

fn chunk(frame: &[u8], offset: u64, size: u64) -> Result<Option<&[u8]>> {
    let header = frame
        .strip_prefix(b"\x07archive")
        .context("invalid asset")?;
    ensure!(header.len() >= 13 && u64::from_be_bytes(header[..8].try_into()?) == offset);
    let bytes = &header[13..];
    ensure!(u32::from_be_bytes(header[9..13].try_into()?) as usize == bytes.len());
    match header[8] {
        0 if (1..=65536).contains(&bytes.len())
            && offset
                .checked_add(bytes.len() as u64)
                .is_some_and(|end| end <= size) =>
        {
            Ok(Some(bytes))
        }
        1 if bytes.is_empty() && offset == size => Ok(None),
        _ => bail!("invalid archive chunk"),
    }
}

async fn receive_archive(
    channel: &dyn DataChannel,
    preview: &Preview,
    file: &mut File,
    prefix: Prefix,
    check: impl std::future::Future<Output = Result<()>>,
) -> Result<()> {
    ensure!(
        channel.label().await? == "operalibre-share"
            && channel.ordered().await?
            && channel.max_retransmits().await?.is_none()
            && channel.max_packet_life_time().await?.is_none()
            && !channel.negotiated().await?
            && channel.protocol().await?.is_empty()
    );
    let Prefix {
        mut offset,
        mut digest,
    } = prefix;
    tokio::pin!(check);
    let mut verified = false;
    loop {
        let message = match timeout(Duration::from_secs(60), channel.poll()).await? {
            Some(DataChannelEvent::OnMessage(m)) => m,
            Some(DataChannelEvent::OnClose | DataChannelEvent::OnError) | None => {
                bail!("gift channel closed")
            }
            _ => continue,
        };
        ensure!(!expired(preview));
        if verified {
            ensure!(message.is_string && message.data.len() <= 512);
            let receipt: Value = serde_json::from_slice(&message.data)?;
            ensure!(
                receipt
                    == json!({"type":"receipt-confirmed","size":preview.archive_size,"sha256":preview.archive_sha256})
            );
            // The sender waits for the SCTP close before retiring the one-time gift.
            channel.close().await?;
            return Ok(());
        }
        ensure!(!message.is_string);
        let ack = match chunk(&message.data, offset, preview.archive_size)? {
            Some(bytes) => {
                file.write_all(bytes)?;
                digest.update(bytes);
                offset += bytes.len() as u64;
                json!({"type":"persisted","offset":offset})
            }
            None => {
                if format!("{:x}", digest.finalize_reset()) != preview.archive_sha256 {
                    // Never offer a known-bad prefix on the next rotation.
                    file.set_len(0)?;
                    bail!("invalid gift digest");
                }
                file.sync_all()?;
                check.as_mut().await?;
                ensure!(!expired(preview));
                verified = true;
                json!({"type":"verified","size":offset,"sha256":preview.archive_sha256})
            }
        };
        channel.send_text(&ack.to_string()).await?;
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Connectivity {
    gift_id: String,
    expires_at: i64,
    ice_transport_policy: String,
    ice_servers: Vec<IceServer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IceServer {
    urls: Vec<String>,
    username: Option<String>,
    credential: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Relay {
    username: String,
    credential: String,
}

fn printable(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic())
}

pub(super) fn is_turn(url: &str) -> Result<bool> {
    ensure!(printable(url, 512) && !url.contains(['@', '#', '/', '\\', '%']));
    let (scheme, rest) = url.split_once(':').context("invalid ICE URL")?;
    ensure!(matches!(scheme, "stun" | "turn"));
    let turn = scheme == "turn";
    let authority = if turn {
        rest.strip_suffix("?transport=udp").unwrap_or(rest)
    } else {
        rest
    };
    let port = if let Some(ip) = authority.strip_prefix('[') {
        let (ip, suffix) = ip.split_once(']').context("invalid IPv6 host")?;
        ip.parse::<std::net::Ipv6Addr>()?;
        if suffix.is_empty() {
            None
        } else {
            Some(suffix.strip_prefix(':').context("invalid port")?)
        }
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(h, p)| (h, Some(p)));
        ensure!(
            host.len() <= 253
                && host
                    .strip_suffix('.')
                    .unwrap_or(host)
                    .split('.')
                    .all(|label| (1..=63).contains(&label.len())
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        );
        port
    };
    if let Some(port) = port {
        ensure!(
            port.len() <= 5 && port.bytes().all(|c| c.is_ascii_digit()) && port.parse::<u16>()? > 0
        );
    }
    Ok(turn)
}

fn configuration(p: &Preview) -> Result<RTCConfiguration> {
    let mut servers = Vec::new();
    let mut policy = RTCIceTransportPolicy::All;
    if let Some(value) = &p.connectivity {
        let config: Connectivity = serde_json::from_value(value.clone())?;
        ensure!(
            config.gift_id == p.gift_id
                && config.expires_at == p.expires_at
                && config.ice_servers.len() <= 4
        );
        let mut seen = HashSet::new();
        let mut has_turn = false;
        for entry in config.ice_servers {
            ensure!((1..=4).contains(&entry.urls.len()));
            let turn = is_turn(&entry.urls[0])?;
            for url in &entry.urls {
                ensure!(is_turn(url)? == turn && seen.insert(url.clone()) && seen.len() <= 8);
            }
            if turn {
                let prefix = format!("{}:operalibre:{}:recipient:", p.expires_at, p.gift_id);
                ensure!(
                    entry
                        .username
                        .as_ref()
                        .is_some_and(|u| printable(u, 256) && u.starts_with(&prefix))
                );
                ensure!(
                    entry
                        .credential
                        .as_ref()
                        .is_some_and(|c| STANDARD.decode(c).is_ok_and(|b| b.len() == 20))
                );
                has_turn = true;
            } else {
                ensure!(entry.username.is_none() && entry.credential.is_none());
            }
            let server = RTCIceServer {
                urls: entry.urls,
                username: entry.username.unwrap_or_default(),
                credential: entry.credential.unwrap_or_default(),
            };
            server.urls()?;
            servers.push(server);
        }
        policy = match config.ice_transport_policy.as_str() {
            "all" => RTCIceTransportPolicy::All,
            "relay" if has_turn => RTCIceTransportPolicy::Relay,
            _ => bail!("invalid ICE policy"),
        };
    }
    if let Some(value) = &p.cloudflare_turn {
        let relay: Relay = serde_json::from_value(value.clone())?;
        ensure!(printable(&relay.username, 512) && printable(&relay.credential, 512));
        servers.push(RTCIceServer {
            urls: vec!["turn:turn.cloudflare.com:3478?transport=udp".into()],
            username: relay.username,
            credential: relay.credential,
        });
    }
    Ok(RTCConfigurationBuilder::new()
        .with_ice_servers(servers)
        .with_ice_transport_policy(policy)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    fn preview() -> Preview {
        serde_json::from_value(json!({
            "version":1,"giftId":"gift____________","room":"room____________",
            "expiresAt":chrono::Utc::now().timestamp()+600,
            "archiveSize":3,"archiveSha256":format!("{:x}",Sha256::digest(b"abc")),
            "sender":"Fixture","title":"Sample","assets":[]
        }))
        .unwrap()
    }

    #[test]
    fn signed_offer_binds_preview_generation_and_fresh_challenge() {
        let key = signature::Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
        let pin = key.public_key().as_ref().try_into().unwrap();
        let p = preview();
        let attempt = Attempt {
            preview: &p,
            generation: 2,
            challenge: B64.encode([3; 32]),
            offset: 0,
            prefix_sha: EMPTY_SHA.into(),
        };
        let binding = json!({"version":1,"giftId":p.gift_id,"room":p.room,
            "expiresAt":p.expires_at,"generation":2,"archiveSize":3,"archiveSha256":p.archive_sha256,
            "offset":0,"prefixSha256":EMPTY_SHA,"challenge":attempt.challenge,"offer":"offer"});
        let sign = |value: &Value| {
            let bytes = value.to_string();
            let mut message = b"operalibre-gift-peer-offer-v1\0".to_vec();
            message.extend_from_slice(bytes.as_bytes());
            json!({"payload":B64.encode(bytes),"signature":B64.encode(key.sign(&message))})
                .to_string()
        };
        let signed = sign(&binding);
        assert_eq!(attempt.verify_offer(&signed, &pin).unwrap(), "offer");
        assert!(attempt.verify_offer(&signed, &[1; 32]).is_err());
        for field in binding.as_object().unwrap().keys() {
            let mut changed = binding.clone();
            changed[field] = Value::Null;
            assert!(
                attempt.verify_offer(&sign(&changed), &pin).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn answer_proof_matches_hmac_vector() {
        let mut p = preview();
        p.expires_at = 2_000_000_000;
        let attempt = Attempt {
            preview: &p,
            generation: 2,
            challenge: B64.encode([3; 32]),
            offset: 0,
            prefix_sha: EMPTY_SHA.into(),
        };
        assert_eq!(
            attempt.proof(&[7; 32], "offer", "answer"),
            "1AfRvtro202CoCHN9h0PeMEYSqtZBEXdtAn6zXMG2Rw"
        );
    }

    #[test]
    fn only_invitation_scoped_udp_relays_are_accepted() -> Result<()> {
        let mut p = preview();
        assert!(configuration(&p)?.ice_servers().is_empty());
        p.connectivity = Some(
            json!({"giftId":p.gift_id,"expiresAt":p.expires_at,"iceTransportPolicy":"relay",
            "iceServers":[{"urls":["turn:relay.invalid:3478?transport=udp"],
                "username":format!("{}:operalibre:{}:recipient:nonce",p.expires_at,p.gift_id),
                "credential":STANDARD.encode([1;20])}]}),
        );
        p.cloudflare_turn = Some(json!({"username":"temporary","credential":"example"}));
        let config = configuration(&p)?;
        assert_eq!(config.ice_servers().len(), 2);
        assert_eq!(config.ice_transport_policy(), RTCIceTransportPolicy::Relay);
        p.connectivity.as_mut().unwrap()["iceServers"][0]["username"] = json!("another gift");
        assert!(configuration(&p).is_err());
        for url in [
            "stun:relay.invalid?transport=udp",
            "turn:relay.invalid?transport=tcp",
            "turn:foo@host",
            "turn:a..b",
            "turn:[bad]:3478",
            "turn:relay.invalid:0",
            "turns:relay.invalid",
        ] {
            assert!(is_turn(url).is_err(), "{url}");
        }
        Ok(())
    }

    fn frame(offset: u64, marker: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = b"\x07archive".to_vec();
        bytes.extend_from_slice(&offset.to_be_bytes());
        bytes.push(marker);
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn rejects_misordered_truncated_and_oversized_archive_frames() {
        let good = frame(0, 0, b"abc");
        assert_eq!(chunk(&good, 0, 3).unwrap(), Some(&b"abc"[..]));
        for len in 0..good.len() {
            assert!(chunk(&good[..len], 0, 3).is_err());
        }
        let mut wrong = good.clone();
        wrong[1] = b'x';
        for bad in [
            wrong,
            frame(1, 0, b"abc"),
            frame(0, 1, b""),
            frame(0, 1, b"abc"),
            frame(0, 2, b"abc"),
            frame(0, 0, b""),
            frame(0, 0, b"abcd"),
        ] {
            assert!(chunk(&bad, 0, 3).is_err());
        }
        assert!(chunk(&frame(0, 0, &vec![0; 65537]), 0, 65537).is_err());
        assert_eq!(chunk(&frame(3, 1, b""), 3, 3).unwrap(), None);
    }

    fn fixture_link(p: &Preview) -> Link {
        let claim = json!({"role":"recipient","room":p.room,"nonce":"initial_________","expiresAt":p.expires_at});
        Link {
            broker: "https://gift.invalid".into(),
            key: [7; 32],
            signing: [9; 32],
            expires_at: p.expires_at,
            room: p.room.clone(),
            gift_id: Some(p.gift_id.clone()),
            credential: json!({"payload":claim.to_string(),"signature":"a".repeat(64)}),
        }
    }

    struct TestBroker<'a> {
        storage: &'a Storage,
        link: &'a Link,
        next: Capability,
        generation: std::cell::Cell<u64>,
        lost: std::cell::Cell<bool>,
        dropped_request: std::cell::Cell<bool>,
        resumed: std::cell::Cell<bool>,
    }

    impl Requests for TestBroker<'_> {
        async fn request(
            &self,
            route: &str,
            cap: &Capability,
            body: Value,
        ) -> Result<(u16, Value)> {
            let state = self.storage.load(self.link)?.unwrap();
            match route {
                "recovery-claim" => {
                    assert!(!self.resumed.get());
                    assert!(state.current == *cap && state.pending.is_none());
                    Ok((204, Value::Null))
                }
                "session" => {
                    ensure!(!self.lost.get());
                    if (cap == &self.next) == (self.generation.get() > 0) {
                        Ok((200, json!({"generation":self.generation.get()})))
                    } else {
                        Ok((403, Value::Null))
                    }
                }
                "recovery-successor" => {
                    assert!(!self.resumed.get());
                    Ok((200, serde_json::to_value(&self.next)?))
                }
                "resume" => {
                    let pending = state.pending.unwrap();
                    assert!(pending.successor == self.next);
                    assert_eq!(body["nextPayload"], self.next.payload);
                    assert_eq!(body["nextSignature"], self.next.signature);
                    assert_eq!(body["generation"], self.generation.get());
                    let first = !self.resumed.replace(true);
                    self.lost.set(first);
                    if !self.dropped_request.replace(false) {
                        self.generation.set(self.generation.get() + 1);
                    }
                    ensure!(!first);
                    Ok((204, Value::Null))
                }
                _ => bail!("unexpected route"),
            }
        }
    }

    async fn interrupted_rotation(dropped_request: bool) -> Result<()> {
        let p = preview();
        let link = fixture_link(&p);
        let root = tempfile::tempdir()?;
        let storage = Storage::new(root.path(), &link)?;
        let lock = storage.lock()?;
        let mut state = Recovery::new(&link, &p)?;
        storage.save(&state)?;
        let mut claim: Value = serde_json::from_str(&state.current.payload)?;
        claim["previousNonce"] = claim["nonce"].take();
        claim["nonce"] = json!("successor_______");
        let api = TestBroker {
            storage: &storage,
            link: &link,
            next: Capability {
                payload: claim.to_string(),
                signature: "b".repeat(64),
            },
            generation: 0.into(),
            lost: false.into(),
            resumed: false.into(),
            dropped_request: dropped_request.into(),
        };
        assert!(rotate(&api, &link, &storage, &mut state).await.is_err());
        drop(lock);
        let _lock = storage.lock()?;
        let mut persisted = storage.load(&link)?.unwrap();
        assert_eq!(persisted.secret, state.secret);
        assert!(persisted.pending.is_some());
        assert_eq!(api.generation.get(), u64::from(!dropped_request));
        api.lost.set(false);
        assert_eq!(rotate(&api, &link, &storage, &mut persisted).await?, 1);
        let saved = storage.load(&link)?.unwrap();
        assert!(saved.current == api.next && saved.pending.is_none());
        assert_eq!(
            saved.authorized(&link, &saved.current).credential["recoverySecret"],
            state.secret
        );
        Ok(())
    }

    #[tokio::test]
    async fn lost_rotation_response_recovers_only_the_persisted_successor() -> Result<()> {
        interrupted_rotation(false).await
    }

    #[tokio::test]
    async fn interrupted_rotation_reuses_pending_successor_when_current_still_active() -> Result<()>
    {
        interrupted_rotation(true).await
    }

    #[test]
    fn private_recovery_rejects_competing_writers_tampering_and_wrong_scope() -> Result<()> {
        let p = preview();
        let mut link = fixture_link(&p);
        let root = tempfile::tempdir()?;
        let storage = Storage::new(root.path(), &link)?;
        let _lock = storage.lock()?;
        assert!(storage.lock().is_err());
        let state = Recovery::new(&link, &p)?;
        storage.save(&state)?;
        let path = storage.dir.join("state");
        let mut bytes = fs::read(&path)?;
        assert!(!String::from_utf8_lossy(&bytes).contains(&state.secret));
        bytes[15] ^= 1;
        fs::write(path, bytes)?;
        assert!(storage.load(&link).is_err());
        assert!(
            state
                .current
                .nonce(&link, Some("not_the_previous_nonce"))
                .is_err()
        );
        link.broker = "https://another.invalid".into();
        assert_ne!(Storage::new(root.path(), &link)?.dir, storage.dir);
        Ok(())
    }

    #[test]
    fn expired_staging_is_swept_only_after_unlock() -> Result<()> {
        let mut p = preview();
        p.expires_at = chrono::Utc::now().timestamp() - 120;
        let link = fixture_link(&p);
        let root = tempfile::tempdir()?;
        let storage = Storage::new(root.path(), &link)?;
        let lock = storage.lock()?;
        let path = storage.dir.join("archive.part");
        fs::write(&path, b"partial")?;
        sweep(root.path());
        assert!(path.exists());
        drop(lock);
        sweep(root.path());
        assert!(!storage.dir.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_staging_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let original = root.path().join("original");
        fs::write(&original, b"existing")?;
        let link = root.path().join("symlink");
        std::os::unix::fs::symlink(&original, &link)?;
        assert!(private_file(&link).is_err());
        let alias = root.path().join("hardlink");
        fs::hard_link(&original, &alias)?;
        assert!(private_file(&alias).is_err());
        assert_eq!(fs::read(original)?, b"existing");
        Ok(())
    }

    async fn next_text(channel: &dyn DataChannel) -> Result<Value> {
        loop {
            match channel.poll().await {
                Some(DataChannelEvent::OnMessage(m)) if m.is_string => {
                    return Ok(serde_json::from_slice(&m.data)?);
                }
                Some(DataChannelEvent::OnClose | DataChannelEvent::OnError) | None => {
                    bail!("closed")
                }
                _ => {}
            }
        }
    }

    #[derive(PartialEq)]
    enum Transfer {
        Complete,
        Resume,
        Revoked,
        Corrupt,
        WrongReceipt,
    }

    async fn loopback(case: Transfer) -> Result<()> {
        let (gathered, mut gather) = mpsc::channel(1);
        let (channels, mut incoming) = mpsc::channel(1);
        let builder = || {
            PeerConnectionBuilder::new()
                .with_handler(Arc::new(Recipient {
                    gathered: gathered.clone(),
                    channels: channels.clone(),
                }))
                .with_udp_addrs(vec!["127.0.0.1:0"])
        };
        let sender = builder().build().await?;
        let recipient = builder().build().await?;
        let result = timeout(Duration::from_secs(15), async {
            let channel = sender.create_data_channel("operalibre-share", None).await?;
            sender
                .set_local_description(sender.create_offer(None).await?)
                .await?;
            gather.recv().await.context("gather failed")?;
            let offer =
                serde_json::to_string(&sender.local_description().await.context("no offer")?)?;
            let answer = create_answer(&recipient, &mut gather, &offer).await?;
            sender
                .set_remote_description(serde_json::from_str(&answer)?)
                .await?;
            let p = preview();
            let mut stage = tempfile::NamedTempFile::new()?;
            if case == Transfer::Resume {
                stage.write_all(b"a")?;
            }
            let receive = async {
                let channel = incoming.recv().await.context("no channel")?;
                let prefix = Prefix::inspect(stage.as_file_mut(), &p)?;
                let result = receive_archive(&*channel, &p, stage.as_file_mut(), prefix, async {
                    ensure!(case != Transfer::Revoked);
                    Ok(())
                })
                .await;
                recipient.close().await?;
                result
            };
            let send = async {
                loop {
                    match channel.poll().await {
                        Some(DataChannelEvent::OnOpen) => break,
                        Some(DataChannelEvent::OnClose | DataChannelEvent::OnError) | None => {
                            bail!("failed to open")
                        }
                        _ => {}
                    }
                }
                let data = if case == Transfer::Corrupt {
                    b"abd"
                } else {
                    b"abc"
                };
                let start = usize::from(case == Transfer::Resume);
                channel
                    .send(frame(start as u64, 0, &data[start..]).as_slice().into())
                    .await?;
                assert_eq!(
                    next_text(&*channel).await?,
                    json!({"type":"persisted","offset":3})
                );
                channel.send(frame(3, 1, b"").as_slice().into()).await?;
                if matches!(case, Transfer::Corrupt | Transfer::Revoked) {
                    return Ok(());
                }
                assert_eq!(
                    next_text(&*channel).await?,
                    json!({"type":"verified","size":3,"sha256":p.archive_sha256})
                );
                let size = if case == Transfer::WrongReceipt { 4 } else { 3 };
                let confirmation =
                    json!({"type":"receipt-confirmed","size":size,"sha256":p.archive_sha256});
                channel.send_text(&confirmation.to_string()).await?;
                if matches!(case, Transfer::Complete | Transfer::Resume) {
                    loop {
                        match channel.poll().await {
                            Some(DataChannelEvent::OnClose) => break,
                            Some(DataChannelEvent::OnError | DataChannelEvent::OnMessage(_))
                            | None => bail!("expected channel close"),
                            _ => {}
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            };
            let (sent, received) = tokio::join!(send, receive);
            sent?;
            if matches!(case, Transfer::Complete | Transfer::Resume) {
                received?;
                assert_eq!(std::fs::read(stage.path())?, b"abc");
            } else {
                assert!(received.is_err());
                if case == Transfer::Corrupt {
                    assert_eq!(stage.as_file().metadata()?.len(), 0);
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await;
        sender.close().await?;
        result?
    }

    #[tokio::test]
    async fn loopback_webrtc_persists_verifies_and_confirms_receipt() -> Result<()> {
        loopback(Transfer::Complete).await
    }

    #[tokio::test]
    async fn loopback_webrtc_resumes_prefix_and_checks_session_before_receipt() -> Result<()> {
        loopback(Transfer::Resume).await?;
        loopback(Transfer::Revoked).await
    }

    #[tokio::test]
    async fn loopback_webrtc_rejects_corruption_and_mismatched_confirmation() -> Result<()> {
        loopback(Transfer::Corrupt).await?;
        loopback(Transfer::WrongReceipt).await
    }
}
