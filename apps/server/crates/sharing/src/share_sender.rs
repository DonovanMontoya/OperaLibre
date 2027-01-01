//! Sender sessions for the opt-in book gift service.
use crate::share_connectivity::ConnectivityConfig;
use crate::share_transfer::encode_chunk;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use webrtc::data_channel::DataChannel;
#[cfg(any(test, feature = "test-fixtures"))]
use webrtc::peer_connection::RTCConfigurationBuilder;
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCIceGatheringState, Registry, register_default_interceptors,
};

const CHUNK: usize = 16 * 1024;
const MAX_OUTSTANDING: usize = 256 * 1024;
/// The peer proof, and every recipient app already installed, accept an offer
/// of at most this many bytes.
const MAX_OFFER_BYTES: usize = 4096;
const GATHER_POLL: std::time::Duration = std::time::Duration::from_millis(100);
/// Long enough for every local address that can reach the configured servers
/// to hear back from them.
const GATHER_SETTLE: std::time::Duration = std::time::Duration::from_secs(1);
const GATHER_LIMIT: std::time::Duration = std::time::Duration::from_secs(8);

async fn cancellable_send<F>(
    operation: F,
    cancelled: &mut tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()>
where
    F: std::future::Future<Output = anyhow::Result<()>>,
{
    anyhow::ensure!(!*cancelled.borrow(), "share cancelled");
    tokio::select! {
        biased;
        result = cancelled.changed() => { result?; anyhow::bail!("share cancelled"); }
        result = operation => result,
    }
}

struct GatherHandler(tokio::sync::mpsc::Sender<()>);

/// The offer once it holds every kind of candidate the configured servers can
/// add, without waiting for gathering to finish. A local address that cannot
/// reach those servers, such as a VPN or container bridge, keeps gathering
/// open for its whole retry schedule (about ten seconds) while the recipient's
/// attempt runs out. `limit` covers servers that never answer at all.
async fn gathered_offer(
    peer: &dyn PeerConnection,
    complete: &mut tokio::sync::mpsc::Receiver<()>,
    expected: &[&str],
    settle: std::time::Duration,
    limit: std::time::Duration,
) -> anyhow::Result<String> {
    let started = tokio::time::Instant::now();
    loop {
        let finished = tokio::select! {
            biased;
            done = complete.recv() => {
                done.ok_or_else(|| anyhow::anyhow!("ICE gathering closed"))?;
                true
            }
            _ = tokio::time::sleep(GATHER_POLL) => false,
        };
        let elapsed = started.elapsed();
        if !finished && elapsed < settle {
            continue;
        }
        let Some(description) = peer.local_description().await else {
            anyhow::ensure!(!finished, "missing offer");
            continue;
        };
        let ready = description.sdp.contains("a=candidate:")
            && expected.iter().all(|kind| {
                description
                    .sdp
                    .lines()
                    .any(|line| candidate_kind(line) == Some(*kind))
            });
        if finished || ready || elapsed >= limit {
            return bounded_offer(&description.sdp);
        }
    }
}

/// Which kinds of route this server finds with the configured servers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CandidateProbe {
    /// A STUN server told this server its public address.
    pub reflexive: bool,
    /// A TURN relay gave this server a relayed address.
    pub relay: bool,
}

/// Gathers candidates the way a gift would and reports what was found. Reads
/// the full local description rather than `gathered_offer`, whose size limit
/// drops relay and reflexive candidates first.
pub async fn probe_candidates(
    connectivity: &ConnectivityConfig,
    limit: std::time::Duration,
) -> anyhow::Result<CandidateProbe> {
    probe_candidates_on(connectivity, limit, "0.0.0.0:0").await
}

pub(crate) async fn probe_candidates_on(
    connectivity: &ConnectivityConfig,
    limit: std::time::Duration,
    bind: &str,
) -> anyhow::Result<CandidateProbe> {
    let (gathered, mut complete) = tokio::sync::mpsc::channel(1);
    let peer = bind_configured_peer(connectivity, Arc::new(GatherHandler(gathered)), bind).await?;
    let mut peer_close = PeerCloseGuard::new(peer.clone());
    let probe = async {
        peer.create_data_channel("operalibre-check", None).await?;
        peer.set_local_description(peer.create_offer(None).await?)
            .await?;
        let expected = connectivity.expected_candidates();
        let started = tokio::time::Instant::now();
        loop {
            let finished = tokio::select! {
                biased;
                _ = complete.recv() => true,
                _ = tokio::time::sleep(GATHER_POLL) => false,
            };
            let sdp = peer
                .local_description()
                .await
                .map(|description| description.sdp)
                .unwrap_or_default();
            let found = |kind: &str| sdp.lines().any(|line| candidate_kind(line) == Some(kind));
            let probe = CandidateProbe {
                reflexive: found("srflx"),
                relay: found("relay"),
            };
            if finished || expected.iter().all(|kind| found(kind)) || started.elapsed() >= limit {
                return anyhow::Ok(probe);
            }
        }
    }
    .await;
    let _ = peer_close.close().await;
    probe
}

fn candidate_kind(line: &str) -> Option<&str> {
    let mut fields = line.strip_prefix("a=candidate:")?.split_ascii_whitespace();
    fields.find(|field| *field == "typ")?;
    fields.next()
}

#[derive(serde::Serialize)]
struct Offer<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    sdp: &'a str,
}

/// Serialize the offer within `MAX_OFFER_BYTES`. The peer lists every
/// candidate twice, the second time for an RTCP component a data channel never
/// uses, and gathers reflexive and relay candidates from every local address,
/// so a server with several network interfaces would otherwise outgrow the
/// limit and fail every attempt. Leaving a candidate out of the offer does not
/// stop the sender from using it.
fn bounded_offer(sdp: &str) -> anyhow::Result<String> {
    let mut lines: Vec<&str> = sdp
        .split_inclusive('\n')
        .filter(|line| {
            line.strip_prefix("a=candidate:")
                .is_none_or(|candidate| candidate.split_ascii_whitespace().nth(1) == Some("1"))
        })
        .collect();
    loop {
        let offer = serde_json::to_string(&Offer {
            kind: "offer",
            sdp: &lines.concat(),
        })?;
        if offer.len() <= MAX_OFFER_BYTES {
            return Ok(offer);
        }
        // Reflexive candidates from one network repeat a single public address
        // and relay candidates lead to one relay, so those go first. Each host
        // candidate is a different way in.
        let spare = ["srflx", "relay", "host"].into_iter().find_map(|kind| {
            let mut matching = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| candidate_kind(line) == Some(kind))
                .map(|(index, _)| index);
            matching.next()?;
            matching.next_back()
        });
        let Some(spare) = spare else {
            anyhow::bail!("offer exceeds proof limit");
        };
        lines.remove(spare);
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NegotiatedAnswer {
    description: serde_json::Value,
    resume: Option<crate::share_transfer::ResumeRequest>,
}

#[derive(Clone)]
pub struct PeerAuthentication {
    pub gift_id: String,
    pub archive_sha256: String,
    pub signing: crate::crypto::Ed25519SigningKey,
    pub preview_key: [u8; 32],
}

// Initial generation plus the broker's 16 allowed recipient rotations. The
// producer claim itself is retained, not rotated by this supervisor.
const MAX_PEER_ATTEMPTS: usize = 17;
const GENERATION_POLL: std::time::Duration = std::time::Duration::from_millis(250);
const PEER_CLEANUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

// Both the generation watcher and the ready queue contact the Worker. At
// 250 ms each, a single unopened gift could exhaust a free account in hours.
// Keep quick opens and active transfers responsive, then allow up to four
// seconds to notice a recipient within the phone's 30-second setup window.
fn broker_poll_delay(start: tokio::time::Instant, active: bool) -> std::time::Duration {
    if active || start.elapsed() < std::time::Duration::from_secs(20) {
        GENERATION_POLL
    } else {
        std::time::Duration::from_secs(4)
    }
}

/// A single failed lookup during hours of waiting should not strand a gift.
/// Retry only read-only lookups before a peer is active. Never replay a
/// signal, retry a rejected claim, or relax the transfer authorization check.
async fn waiting_lookup<T, F: std::future::Future<Output = anyhow::Result<T>>>(
    mut read: impl FnMut() -> F,
    waiting: impl Fn() -> bool,
) -> anyhow::Result<T> {
    for seconds in [1, 2, 4] {
        match read().await {
            Err(error) if waiting() && temporary_lookup_failure(&error) => {
                tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
            }
            outcome => return outcome,
        }
    }
    read().await
}

fn temporary_lookup_failure(error: &anyhow::Error) -> bool {
    if let Some(http) = error.downcast_ref::<crate::share_broker::BrokerHttpError>() {
        return http.0.is_server_error()
            || http.0 == reqwest::StatusCode::REQUEST_TIMEOUT
            || http.0 == reqwest::StatusCode::TOO_MANY_REQUESTS;
    }
    error.downcast_ref::<reqwest::Error>().is_some_and(|error| {
        error.is_timeout() || error.is_connect() || error.is_body() || error.is_request()
    })
}

/// Own close separately from the transfer future. Aborting a session, including
/// while its file drain or close join is pending, must not drop the only close
/// future: the dependency's general-runtime Drop otherwise detaches its driver.
struct PeerCloseGuard {
    request: Option<tokio::sync::oneshot::Sender<()>>,
    cleanup: Option<tokio::task::JoinHandle<anyhow::Result<()>>>,
}

impl PeerCloseGuard {
    fn new(peer: Arc<dyn PeerConnection>) -> Self {
        Self::with_close(async move { peer.close().await.map_err(Into::into) })
    }

    fn with_close<F>(close: F) -> Self
    where
        F: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let (request, requested) = tokio::sync::oneshot::channel();
        let cleanup = tokio::spawn(async move {
            let _ = requested.await;
            close.await
        });
        Self {
            request: Some(request),
            cleanup: Some(cleanup),
        }
    }

    fn request_close(&mut self) {
        if let Some(request) = self.request.take() {
            let _ = request.send(());
        }
    }

    async fn close(&mut self) -> anyhow::Result<()> {
        self.request_close();
        let Some(cleanup) = self.cleanup.as_mut() else {
            return Ok(());
        };
        let result = tokio::time::timeout(PEER_CLEANUP_TIMEOUT, cleanup)
            .await
            .map_err(|_| anyhow::anyhow!("share peer close timed out"))?;
        self.cleanup.take();
        result?
    }
}

impl Drop for PeerCloseGuard {
    fn drop(&mut self) {
        self.request_close();
        // Dropping a Tokio JoinHandle detaches, not aborts. Cleanup keeps the
        // actual peer alive until close finishes, even if its owner was aborted.
        // A bounded join timeout must never cancel that close operation.
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
/// Retain the trusted archive and pinned authentication only for this process's
/// invitation lifetime. Recipient rotation keeps the producer claim valid, but
/// invalidates its old signaling generation. Never run two archive readers.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the single-attempt peer adapter: broker room, capability, archive, expiry, pinned auth and stop signal"
)]
pub async fn run_authenticated_sender(
    broker: crate::share_broker::BrokerClient,
    room: String,
    capability: crate::share_broker::Capability,
    archive: tokio::fs::File,
    size: u64,
    expires_at: u64,
    auth: PeerAuthentication,
    stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    run_authenticated_sender_with_connectivity(
        broker,
        room,
        capability,
        archive,
        size,
        expires_at,
        auth,
        ConnectivityConfig::default(),
        stop,
    )
    .await
}

/// Explicit opt-in configuration path. The compatibility wrapper remains
/// host-only; callers derive a fresh config for this exact invitation.
#[expect(
    clippy::too_many_arguments,
    reason = "same inputs as run_authenticated_sender plus the per-invitation connectivity config"
)]
pub async fn run_authenticated_sender_with_connectivity(
    broker: crate::share_broker::BrokerClient,
    room: String,
    capability: crate::share_broker::Capability,
    archive: tokio::fs::File,
    size: u64,
    expires_at: u64,
    auth: PeerAuthentication,
    connectivity: ConnectivityConfig,
    stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    connectivity.validate_invitation(
        &auth.gift_id,
        expires_at,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    )?;
    let monitor_broker = broker.clone();
    let monitor_room = room.clone();
    let monitor_capability = capability.clone();
    supervise_sender(
        archive,
        expires_at,
        stop,
        move || {
            let broker = monitor_broker.clone();
            let room = monitor_room.clone();
            let capability = monitor_capability.clone();
            async move { broker.session_generation(&room, &capability).await }
        },
        move |generation, file, stop, activity| {
            run_authenticated_peer_with_connectivity(
                broker.clone(),
                room.clone(),
                capability.clone(),
                generation,
                file,
                size,
                expires_at,
                auth.clone(),
                connectivity.clone(),
                stop,
                Some(activity),
            )
        },
    )
    .await
}

// The injected operations let lifecycle tests exercise cancellation and file
// ownership without relying on ICE timing. The real adapter above uses the
// authenticated broker session endpoint and actual peer implementation.
async fn supervise_sender<G, GF, A, AF>(
    archive: tokio::fs::File,
    expires_at: u64,
    mut stop: tokio::sync::watch::Receiver<bool>,
    mut generation: G,
    mut attempt: A,
) -> anyhow::Result<()>
where
    G: FnMut() -> GF,
    GF: std::future::Future<Output = anyhow::Result<u64>>,
    A: FnMut(
        u64,
        tokio::fs::File,
        tokio::sync::watch::Receiver<bool>,
        tokio::sync::watch::Sender<bool>,
    ) -> AF,
    AF: std::future::Future<Output = anyhow::Result<()>>,
{
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    anyhow::ensure!(now < expires_at, "share expired");
    anyhow::ensure!(
        expires_at <= now.saturating_add(crate::GIFT_MAX_LIFETIME_SECONDS),
        "invalid share lifetime"
    );
    let deadline = tokio::time::Instant::now()
        + std::time::Duration::from_secs(expires_at.saturating_sub(now));
    ensure_sender_active(&stop, expires_at)?;
    let mut current = tokio::select! {
        biased;
        _ = stop.changed() => anyhow::bail!("share cancelled"),
        _ = tokio::time::sleep_until(deadline) => anyhow::bail!("share expired"),
        result = waiting_lookup(&mut generation, || true) => result?,
    };
    crate::share_broker::validate_generation(current)?;
    for _ in 0..MAX_PEER_ATTEMPTS {
        ensure_sender_active(&stop, expires_at)?;
        // try_clone may share its OS cursor with previous clones. The previous
        // attempt has fully stopped before this seek or another reader starts.
        let mut file = archive.try_clone().await?;
        file.seek(std::io::SeekFrom::Start(0)).await?;
        ensure_sender_active(&stop, expires_at)?;
        let (cancel, cancelled) = tokio::sync::watch::channel(false);
        let (activity, mut active) = tokio::sync::watch::channel(false);
        let peer = attempt(current, file, cancelled, activity.clone());
        let monitor_stop = stop.clone();
        let previous = current;
        let next = async {
            let started = tokio::time::Instant::now();
            loop {
                ensure_sender_active(&monitor_stop, expires_at)?;
                let observed = waiting_lookup(&mut generation, || !*active.borrow()).await?;
                crate::share_broker::validate_generation(observed)?;
                anyhow::ensure!(observed >= previous, "signaling generation moved backwards");
                if observed > previous {
                    return Ok::<_, anyhow::Error>(observed);
                }
                let delay = broker_poll_delay(started, *active.borrow_and_update());
                tokio::select! {
                    _ = active.changed() => {},
                    _ = tokio::time::sleep(delay) => {},
                }
            }
        };
        tokio::pin!(peer, next);
        // An error in one attempt is not permission to replay a consumed ready
        // message. Only a strictly newer authenticated generation can retry it.
        let mut completed = false;
        let outcome = loop {
            tokio::select! {
                biased;
                _ = stop.changed() => break Err(anyhow::anyhow!("share cancelled")),
                _ = tokio::time::sleep_until(deadline) => break Err(anyhow::anyhow!("share expired")),
                result = &mut next => break result,
                result = &mut peer, if !completed => {
                    completed = true;
                    if result.is_ok() {
                        return Ok(());
                    }
                    activity.send_replace(false);
                }
            }
        };
        if !completed {
            let _ = cancel.send(true);
            // If cleanup cannot finish, terminate; never reuse a cursor while
            // an old attempt (including blocking prefix hashing) may read it.
            tokio::time::timeout(PEER_CLEANUP_TIMEOUT, &mut peer)
                .await
                .map_err(|_| anyhow::anyhow!("share peer cleanup timed out"))?
                .ok();
        }
        current = outcome?;
    }
    anyhow::bail!("share reconnect attempt limit reached")
}

#[cfg(test)]
#[path = "share_sender_reconnect_tests.rs"]
mod reconnect_tests;

fn ensure_sender_active(
    stop: &tokio::sync::watch::Receiver<bool>,
    expires_at: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        !*stop.borrow() && stop.has_changed().is_ok(),
        "share cancelled"
    );
    anyhow::ensure!(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() < expires_at,
        "share expired"
    );
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    challenge: String,
    resume: Option<crate::share_transfer::ResumeRequest>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AuthenticatedAnswer {
    description_json: String,
    proof: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifiedReceipt {
    #[serde(rename = "type")]
    kind: String,
    size: u64,
    sha256: String,
}

enum ReceiptEvent {
    Message { is_string: bool, data: Vec<u8> },
    Closed,
}

#[async_trait::async_trait]
trait ReceiptChannel: Send + Sync {
    async fn next_event(&self) -> ReceiptEvent;
    async fn send_confirmation(&self, text: &str) -> anyhow::Result<()>;
}

struct PeerReceiptChannel<'a>(&'a dyn DataChannel);

#[async_trait::async_trait]
impl ReceiptChannel for PeerReceiptChannel<'_> {
    async fn next_event(&self) -> ReceiptEvent {
        loop {
            match self.0.poll().await {
                Some(webrtc::data_channel::DataChannelEvent::OnMessage(message)) => {
                    return ReceiptEvent::Message {
                        is_string: message.is_string,
                        data: message.data.to_vec(),
                    };
                }
                Some(webrtc::data_channel::DataChannelEvent::OnClose) | None => {
                    return ReceiptEvent::Closed;
                }
                _ => {}
            }
        }
    }

    async fn send_confirmation(&self, text: &str) -> anyhow::Result<()> {
        self.0.send_text(text).await?;
        Ok(())
    }
}

async fn wait_for_verified_receipt(
    channel: &dyn DataChannel,
    size: u64,
    sha256: &str,
    expires_at: u64,
    cancelled: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    wait_for_verified_receipt_on(
        &PeerReceiptChannel(channel),
        size,
        sha256,
        expires_at,
        cancelled,
    )
    .await
}

async fn wait_for_verified_receipt_on(
    channel: &dyn ReceiptChannel,
    size: u64,
    sha256: &str,
    expires_at: u64,
    mut cancelled: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    anyhow::ensure!(now < expires_at, "share expired");
    // Native verification hashes the complete staged archive and can take much
    // longer than 30 seconds on a phone. Do not extend the invitation itself.
    let timeout = std::time::Duration::from_secs(
        expires_at
            .saturating_sub(now)
            .min(crate::GIFT_MAX_LIFETIME_SECONDS),
    );
    cancellable_send(
        async {
            tokio::time::timeout(timeout, async {
                match channel.next_event().await {
                    ReceiptEvent::Message { is_string, data } => {
                        anyhow::ensure!(
                            is_string && data.len() <= 512,
                            "invalid verification receipt"
                        );
                        let receipt: VerifiedReceipt = serde_json::from_slice(&data)?;
                        anyhow::ensure!(
                            receipt.kind == "verified"
                                && receipt.size == size
                                && receipt.sha256 == sha256,
                            "invalid verification receipt"
                        );
                        anyhow::ensure!(
                            SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() < expires_at,
                            "share expired"
                        );
                        let confirmation = serde_json::json!({"type": "receipt-confirmed", "size": size, "sha256": sha256}).to_string();
                        channel.send_confirmation(&confirmation).await?;
                        tokio::time::timeout(std::time::Duration::from_secs(30), async {
                            match channel.next_event().await {
                                ReceiptEvent::Closed => Ok(()),
                                ReceiptEvent::Message { .. } => {
                                    anyhow::bail!("unexpected message after verification")
                                }
                            }
                        })
                        .await
                        .map_err(|_| anyhow::anyhow!("verified channel close timed out"))?
                    }
                    ReceiptEvent::Closed => {
                        anyhow::bail!("data channel closed before verification")
                    }
                }
            })
            .await
            .map_err(|_| anyhow::anyhow!("verification receipt timed out"))?
        },
        &mut cancelled,
    )
    .await
}

fn decode_32(value: &str) -> anyhow::Result<[u8; 32]> {
    anyhow::ensure!(value.len() == 43, "invalid base64url value");
    let decoded = URL_SAFE_NO_PAD.decode(value)?;
    anyhow::ensure!(
        URL_SAFE_NO_PAD.encode(&decoded) == value,
        "noncanonical base64url value"
    );
    decoded
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid base64url length"))
}

// The legacy BrokerClient rejects the new ready signal. Keep this transport
// narrowly scoped until its API can be updated along with the protocol.
struct AuthSignaling {
    client: reqwest::Client,
    base: reqwest::Url,
    room: String,
    capability: crate::share_broker::Capability,
    generation: u64,
}

impl AuthSignaling {
    fn new(
        broker: &crate::share_broker::BrokerClient,
        room: String,
        capability: crate::share_broker::Capability,
        generation: u64,
    ) -> anyhow::Result<Self> {
        crate::share_broker::validate_generation(generation)?;
        anyhow::ensure!(
            (16..=128).contains(&room.len())
                && room
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
            "invalid room"
        );
        Ok(Self {
            client: crate::http_client_builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(15))
                .build()?,
            base: broker.origin().clone(),
            room,
            capability,
            generation,
        })
    }
    async fn post(&self, action: &str, mut body: serde_json::Value) -> anyhow::Result<Vec<u8>> {
        body["payload"] = self.capability.payload.clone().into();
        body["signature"] = self.capability.signature.clone().into();
        if self.generation != 0 {
            body["generation"] = self.generation.into();
        }
        let mut response = self
            .client
            .post(self.base.join(&format!("/{action}/{}", self.room))?)
            .json(&body)
            .send()
            .await?;
        anyhow::ensure!(
            response.status().is_success(),
            crate::share_broker::BrokerHttpError(response.status())
        );
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(
                data.len().saturating_add(chunk.len()) <= 160 * 1024,
                "broker response exceeds limit"
            );
            data.extend_from_slice(&chunk);
        }
        Ok(data)
    }
    async fn poll(&self, after: u32) -> anyhow::Result<Vec<crate::share_broker::Signal>> {
        anyhow::ensure!(after <= 32, "invalid signal cursor");
        let signals: Vec<crate::share_broker::Signal> = serde_json::from_slice(
            &self
                .post("poll", serde_json::json!({"after": after}))
                .await?,
        )?;
        anyhow::ensure!(signals.len() <= 32, "too many signals");
        let mut cursor = after;
        for signal in &signals {
            anyhow::ensure!(
                signal.sequence > cursor
                    && signal.sequence <= 32
                    && signal.message.len() <= 7168
                    && matches!(signal.kind.as_str(), "ready" | "answer" | "ice"),
                "invalid broker signal"
            );
            cursor = signal.sequence;
        }
        Ok(signals)
    }
    async fn wait_for(&self, after: u32, sequence: u32, kind: &str) -> anyhow::Result<String> {
        let started = tokio::time::Instant::now();
        loop {
            let signals = waiting_lookup(|| self.poll(after), || kind == "ready").await?;
            if let Some(signal) = signals.into_iter().next() {
                anyhow::ensure!(
                    signal.sequence == sequence && signal.kind == kind,
                    "unexpected signal"
                );
                return Ok(signal.message);
            }
            tokio::time::sleep(broker_poll_delay(started, kind != "ready")).await;
        }
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
/// Authenticated exchange over an already authorized signaling generation.
#[expect(
    clippy::too_many_arguments,
    reason = "explicit pinned protocol and session inputs at this peer boundary"
)]
pub async fn run_authenticated_peer(
    broker: crate::share_broker::BrokerClient,
    room: String,
    capability: crate::share_broker::Capability,
    generation: u64,
    file: tokio::fs::File,
    size: u64,
    expires_at: u64,
    auth: PeerAuthentication,
    stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    run_authenticated_peer_with_connectivity(
        broker,
        room,
        capability,
        generation,
        file,
        size,
        expires_at,
        auth,
        ConnectivityConfig::default(),
        stop,
        None,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "same inputs as run_authenticated_peer plus the per-invitation connectivity config"
)]
async fn run_authenticated_peer_with_connectivity(
    broker: crate::share_broker::BrokerClient,
    room: String,
    capability: crate::share_broker::Capability,
    generation: u64,
    file: tokio::fs::File,
    size: u64,
    expires_at: u64,
    auth: PeerAuthentication,
    connectivity: ConnectivityConfig,
    mut stop: tokio::sync::watch::Receiver<bool>,
    activity: Option<tokio::sync::watch::Sender<bool>>,
) -> anyhow::Result<()> {
    anyhow::ensure!(!*stop.borrow(), "share cancelled");
    connectivity.validate_invitation(
        &auth.gift_id,
        expires_at,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    )?;
    let signaling = AuthSignaling::new(&broker, room.clone(), capability, generation)?;
    let ready_message = tokio::select! {
        result = signaling.wait_for(0, 1, "ready") => result?,
        changed = stop.changed() => { changed?; anyhow::bail!("share cancelled"); }
    };
    let ready: Ready = serde_json::from_str(&ready_message)?;
    decode_32(&ready.challenge)?;
    if let Some(activity) = activity {
        activity.send_replace(true);
    }
    let (mut file, offset, prefix) = if let Some(request) = ready.resume {
        anyhow::ensure!(generation > 0, "resume requires a rotated generation");
        let file = file.into_std().await;
        let stopped = stop.clone();
        tokio::task::spawn_blocking(move || {
            let mut file = file;
            let offset = crate::share_transfer::verify_resume_request_checked(
                &mut file,
                size,
                &request,
                || {
                    anyhow::ensure!(
                        !*stopped.borrow() && stopped.has_changed().is_ok(),
                        "share cancelled"
                    );
                    anyhow::ensure!(
                        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() < expires_at,
                        "share expired"
                    );
                    Ok(())
                },
            )?;
            Ok::<_, anyhow::Error>((
                tokio::fs::File::from_std(file),
                offset,
                request.prefix_sha256,
            ))
        })
        .await??
    } else {
        (
            file,
            0,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string(),
        )
    };
    let (gathered, mut gather_rx) = tokio::sync::mpsc::channel(1);
    let peer = create_configured_peer(&connectivity, Arc::new(GatherHandler(gathered))).await?;
    let mut peer_close = PeerCloseGuard::new(peer.clone());
    let result = {
        let outcome = async {
            let channel = peer.create_data_channel("operalibre-share", None).await?;
            peer.set_local_description(peer.create_offer(None).await?)
                .await?;
            let offer = gathered_offer(
                &*peer,
                &mut gather_rx,
                &connectivity.expected_candidates(),
                GATHER_SETTLE,
                GATHER_LIMIT,
            )
            .await?;
            let binding = crate::share_peer_proof::PeerProofBinding {
                room: room.clone(),
                gift_id: auth.gift_id.clone(),
                expires_at,
                generation,
                archive_size: size,
                archive_sha256: auth.archive_sha256.clone(),
                offset,
                prefix_sha256: prefix.clone(),
                challenge: ready.challenge.clone(),
            };
            let signed = crate::peer_offer::sign_peer_offer(
                &crate::peer_offer::PeerOffer {
                    version: 1,
                    gift_id: &auth.gift_id,
                    room: &room,
                    expires_at,
                    archive_size: size,
                    archive_sha256: &auth.archive_sha256,
                    generation,
                    offset,
                    prefix_sha256: &prefix,
                    challenge: &ready.challenge,
                    offer: &offer,
                },
                &auth.signing,
            )?;
            let message = serde_json::to_string(&signed)?;
            anyhow::ensure!(message.len() <= 7168, "signed offer too large");
            signaling
                .post(
                    "send",
                    serde_json::json!({"sequence": 1, "kind": "offer", "message": message}),
                )
                .await?;
            let answer: AuthenticatedAnswer =
                serde_json::from_str(&signaling.wait_for(1, 2, "answer").await?)?;
            let proof = decode_32(&answer.proof)?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            crate::share_peer_proof::verify_peer_proof(
                &auth.preview_key,
                &binding,
                &offer,
                &answer.description_json,
                now,
                &proof,
            )?;
            peer.set_remote_description(serde_json::from_str(&answer.description_json)?)
                .await?;
            loop {
                match channel.poll().await {
                    Some(webrtc::data_channel::DataChannelEvent::OnOpen) => break,
                    Some(webrtc::data_channel::DataChannelEvent::OnClose) | None => {
                        anyhow::bail!("data channel closed")
                    }
                    _ => {}
                }
            }
            signaling.poll(2).await?;
            let (cancel, cancelled) = tokio::sync::watch::channel(false);
            let monitor = async {
                loop {
                    if signaling.poll(2).await.is_err() {
                        let _ = cancel.send(true);
                        return;
                    }
                    tokio::select! { _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}, _ = cancel.closed() => return }
                }
            };
            let sender = async {
                send_acknowledged_archive(
                    &*channel,
                    &mut file,
                    "archive",
                    size,
                    offset,
                    expires_at,
                    cancelled.clone(),
                )
                .await?;
                wait_for_verified_receipt(
                    &*channel,
                    size,
                    &auth.archive_sha256,
                    expires_at,
                    cancelled,
                )
                .await
            };
            tokio::pin!(monitor, sender);
            tokio::select! { result = &mut sender => result, _ = &mut monitor => sender.await }
        };
        tokio::pin!(outcome);
        tokio::select! {
            result = &mut outcome => result,
            _ = stop.changed() => Err(anyhow::anyhow!("share cancelled"))
        }
    };
    // Dropping a Tokio read future does not cancel its blocking I/O. Keep the
    // handle outside the cancelled outcome and drain before the supervisor can
    // clone/seek the shared OS cursor for another generation.
    drop(file.into_std().await);
    peer_close.close().await?;
    result
}

/// Shared by the authenticated sender and its actual peer integration tests.
/// Preserve the existing bind, media/interceptor and bounded-channel defaults.
pub async fn create_configured_peer(
    connectivity: &ConnectivityConfig,
    handler: Arc<dyn PeerConnectionEventHandler>,
) -> anyhow::Result<Arc<dyn PeerConnection>> {
    bind_configured_peer(connectivity, handler, "0.0.0.0:0").await
}

/// A local recipient for same-host recovery tests. The sender still uses
/// the normal interface set, including any configured relay.
#[cfg(any(test, feature = "test-fixtures"))]
pub async fn create_loopback_recipient(
    handler: Arc<dyn PeerConnectionEventHandler>,
) -> anyhow::Result<Arc<dyn PeerConnection>> {
    bind_configured_peer(&ConnectivityConfig::default(), handler, "127.0.0.1:0").await
}

async fn bind_configured_peer(
    connectivity: &ConnectivityConfig,
    handler: Arc<dyn PeerConnectionEventHandler>,
    bind: &str,
) -> anyhow::Result<Arc<dyn PeerConnection>> {
    Ok(Arc::new(
        configured_peer_builder(connectivity, handler)?
            .with_udp_addrs(vec![bind.to_owned()])
            .build()
            .await?,
    ))
}

pub(crate) fn configured_peer_builder(
    connectivity: &ConnectivityConfig,
    handler: Arc<dyn PeerConnectionEventHandler>,
) -> anyhow::Result<PeerConnectionBuilder<String>> {
    let runtime = webrtc::runtime::default_runtime()
        .ok_or_else(|| anyhow::anyhow!("WebRTC runtime unavailable"))?;
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    Ok(PeerConnectionBuilder::new()
        .with_configuration(connectivity.rtc_configuration())
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .with_runtime(runtime)
        .with_handler(handler)
        .with_data_channel_send_buffer_limit(MAX_OUTSTANDING))
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for GatherHandler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.0.try_send(());
        }
    }
}

/// Run one peer using an already active capability and signaling generation.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "test-only peer runner taking the signaling generation and bounded archive inputs directly"
)]
pub async fn run_peer_generation(
    broker: crate::share_broker::BrokerClient,
    room: String,
    capability: crate::share_broker::Capability,
    generation: u64,
    file: tokio::fs::File,
    size: u64,
    offset: u64,
    expires_at: u64,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    crate::share_broker::validate_generation(generation)?;
    anyhow::ensure!(!*stop.borrow(), "share cancelled");
    anyhow::ensure!(
        offset == 0,
        "resume requires an authenticated recipient request"
    );
    let runtime = webrtc::runtime::default_runtime()
        .ok_or_else(|| anyhow::anyhow!("WebRTC runtime unavailable"))?;
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let (gathered, mut gather_rx) = tokio::sync::mpsc::channel(1);
    let peer = PeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().build())
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .with_runtime(runtime)
        .with_handler(Arc::new(GatherHandler(gathered)))
        .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
        .with_data_channel_send_buffer_limit(MAX_OUTSTANDING)
        .build()
        .await?;
    let peer: Arc<dyn PeerConnection> = Arc::new(peer);
    let mut peer_close = PeerCloseGuard::new(peer.clone());
    let outcome = async {
        let channel = peer.create_data_channel("operalibre-share", None).await?;
        peer.set_local_description(peer.create_offer(None).await?)
            .await?;
        gather_rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("ICE gathering closed"))?;
        let offer = serde_json::to_string(
            &peer
                .local_description()
                .await
                .ok_or_else(|| anyhow::anyhow!("missing offer"))?,
        )?;
        broker
            .send_generation(&room, &capability, generation, 1, "offer", &offer)
            .await?;
        let mut cursor = 0;
        let mut resume = None;
        loop {
            let signals = broker
                .poll_generation(&room, &capability, generation, cursor)
                .await?;
            let mut answer = None;
            for signal in signals {
                anyhow::ensure!(signal.sequence > cursor, "broker signal replay");
                cursor = signal.sequence;
                if signal.kind == "answer" {
                    answer = Some(signal.message);
                    break;
                }
            }
            if let Some(answer) = answer {
                let value: serde_json::Value = serde_json::from_str(&answer)?;
                let description = if value.get("description").is_some() {
                    let negotiated: NegotiatedAnswer = serde_json::from_value(value)?;
                    resume = negotiated.resume;
                    negotiated.description
                } else {
                    value
                };
                peer.set_remote_description(serde_json::from_value(description)?)
                    .await?;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        loop {
            match channel.poll().await {
                Some(webrtc::data_channel::DataChannelEvent::OnOpen) => break,
                Some(webrtc::data_channel::DataChannelEvent::OnClose) | None => {
                    anyhow::bail!("data channel closed")
                }
                _ => {}
            }
        }
        let (file, offset) = if let Some(request) = resume {
            let file = file.into_std().await;
            let (file, offset) = tokio::task::spawn_blocking(move || {
                let mut file = file;
                let offset =
                    crate::share_transfer::verify_resume_request(&mut file, size, &request)?;
                Ok::<_, anyhow::Error>((file, offset))
            })
            .await??;
            (tokio::fs::File::from_std(file), offset)
        } else {
            (file, 0)
        };
        send_with_broker_watch_generation(
            &broker,
            &room,
            &capability,
            generation,
            &*channel,
            file,
            "archive",
            size,
            offset,
            expires_at,
            std::time::Duration::from_secs(1),
        )
        .await
    };
    tokio::pin!(outcome);
    let result = tokio::select! {
        result = &mut outcome => result,
        changed = stop.changed() => { changed?; Err(anyhow::anyhow!("share cancelled")) },
    };
    peer_close.close().await?;
    result
}

#[cfg(any(test, feature = "test-fixtures"))]
/// Monitor broker authorization while transferring. Poll failures fail closed.
/// This is not started by production routes.
#[expect(
    clippy::too_many_arguments,
    reason = "explicit channel, archive and revocation-poll inputs at this protocol boundary"
)]
pub async fn send_with_broker_watch(
    broker: &crate::share_broker::BrokerClient,
    room: &str,
    capability: &crate::share_broker::Capability,
    channel: &dyn DataChannel,
    file: tokio::fs::File,
    asset_id: &str,
    size: u64,
    offset: u64,
    expires_at: u64,
    interval: std::time::Duration,
) -> anyhow::Result<()> {
    send_with_broker_watch_generation(
        broker, room, capability, 0, channel, file, asset_id, size, offset, expires_at, interval,
    )
    .await
}

#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "authorized signaling generation plus bounded file transfer inputs"
)]
async fn send_with_broker_watch_generation(
    broker: &crate::share_broker::BrokerClient,
    room: &str,
    capability: &crate::share_broker::Capability,
    generation: u64,
    channel: &dyn DataChannel,
    file: tokio::fs::File,
    asset_id: &str,
    size: u64,
    offset: u64,
    expires_at: u64,
    interval: std::time::Duration,
) -> anyhow::Result<()> {
    crate::share_broker::validate_generation(generation)?;
    // Do not begin sending until the broker confirms this claim and generation.
    // Subsequent revocation is still subject to polling and queued bytes.
    broker
        .poll_generation(room, capability, generation, 0)
        .await?;
    let (cancel, cancelled) = tokio::sync::watch::channel(false);
    let monitor =
        broker.monitor_transfer_generation(room, capability, generation, interval, cancel);
    let sender = send_archive(channel, file, asset_id, size, offset, expires_at, cancelled);
    tokio::pin!(monitor, sender);
    tokio::select! {
        result = &mut sender => result,
        _ = &mut monitor => sender.await,
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
/// Send from an already authorized, immutable archive handle. The receiver
/// must verify the final digest before publishing anything to its library.
/// The caller must configure a bounded WebRTC send buffer on its peer builder.
async fn send_archive(
    channel: &dyn DataChannel,
    mut file: tokio::fs::File,
    asset_id: &str,
    size: u64,
    offset: u64,
    expires_at: u64,
    cancelled: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    send_archive_reader(
        channel, &mut file, asset_id, size, offset, expires_at, cancelled,
    )
    .await
}

#[cfg(any(test, feature = "test-fixtures"))]
async fn send_archive_reader(
    channel: &dyn DataChannel,
    file: &mut tokio::fs::File,
    asset_id: &str,
    size: u64,
    offset: u64,
    expires_at: u64,
    mut cancelled: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        offset <= size && file.metadata().await?.len() == size,
        "archive size changed"
    );
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    let mut position = offset;
    let mut buffer = vec![0_u8; CHUNK];
    while position < size {
        anyhow::ensure!(!*cancelled.borrow(), "share cancelled");
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        anyhow::ensure!(now < expires_at, "share expired");
        while channel.outstanding_bytes().await? > MAX_OUTSTANDING {
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(20)) => {},
                result = cancelled.changed() => { result?; anyhow::ensure!(!*cancelled.borrow(), "share cancelled"); }
            }
            anyhow::ensure!(
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() < expires_at,
                "share expired"
            );
        }
        let wanted = ((size - position) as usize).min(CHUNK);
        file.read_exact(&mut buffer[..wanted]).await?;
        let frame = encode_chunk(asset_id, position, false, &buffer[..wanted])?;
        cancellable_send(
            async {
                channel
                    .send(bytes::BytesMut::from(frame.as_slice()))
                    .await
                    .map_err(Into::into)
            },
            &mut cancelled,
        )
        .await?;
        position += wanted as u64;
    }
    anyhow::ensure!(
        !*cancelled.borrow()
            && SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() < expires_at,
        "share expired or cancelled"
    );
    let frame = encode_chunk(asset_id, position, true, &[])?;
    cancellable_send(
        async {
            channel
                .send(bytes::BytesMut::from(frame.as_slice()))
                .await
                .map_err(Into::into)
        },
        &mut cancelled,
    )
    .await?;
    Ok(())
}

const PERSISTED_WINDOW: usize = 8;

#[async_trait::async_trait]
trait PersistedChannel: Send + Sync {
    async fn send_frame(&self, frame: Vec<u8>) -> anyhow::Result<()>;
    async fn next_ack(&self) -> anyhow::Result<(bool, Vec<u8>)>;
}

struct PeerPersistedChannel<'a>(&'a dyn DataChannel);

#[async_trait::async_trait]
impl PersistedChannel for PeerPersistedChannel<'_> {
    async fn send_frame(&self, frame: Vec<u8>) -> anyhow::Result<()> {
        self.0.send(bytes::BytesMut::from(frame.as_slice())).await?;
        Ok(())
    }
    async fn next_ack(&self) -> anyhow::Result<(bool, Vec<u8>)> {
        use webrtc::data_channel::DataChannelEvent;
        loop {
            match self.0.poll().await {
                Some(DataChannelEvent::OnMessage(message)) => {
                    anyhow::ensure!(message.data.len() <= 128, "persisted ACK exceeds limit");
                    return Ok((message.is_string, message.data.to_vec()));
                }
                Some(
                    DataChannelEvent::OnClose
                    | DataChannelEvent::OnClosing
                    | DataChannelEvent::OnError,
                )
                | None => anyhow::bail!("data channel closed before persistence"),
                _ => {}
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedAck {
    #[serde(rename = "type")]
    kind: String,
    offset: u64,
}

fn accept_persisted_ack(
    message: (bool, Vec<u8>),
    pending: &mut std::collections::VecDeque<u64>,
    sent: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(message.0 && message.1.len() <= 128, "invalid persisted ACK");
    let ack: PersistedAck = serde_json::from_slice(&message.1)?;
    let expected = pending
        .pop_front()
        .ok_or_else(|| anyhow::anyhow!("unsolicited persisted ACK"))?;
    anyhow::ensure!(
        ack.kind == "persisted" && ack.offset == expected && ack.offset <= sent,
        "invalid persisted ACK offset or type"
    );
    Ok(())
}

/// Application-level flow control bounds native queued writes independently of
/// SCTP's network buffer. Only authenticated peers use this protocol. The one
/// poll consumer drains all persisted ACKs before handing off to receipt polling.
async fn send_acknowledged_archive(
    channel: &dyn DataChannel,
    file: &mut tokio::fs::File,
    asset_id: &str,
    size: u64,
    offset: u64,
    expires_at: u64,
    cancelled: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    send_persisted_archive(
        &PeerPersistedChannel(channel),
        file,
        asset_id,
        size,
        offset,
        expires_at,
        cancelled,
    )
    .await
}

async fn send_persisted_archive<C: PersistedChannel>(
    channel: &C,
    file: &mut tokio::fs::File,
    asset_id: &str,
    size: u64,
    offset: u64,
    expires_at: u64,
    mut cancelled: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    anyhow::ensure!(now < expires_at, "share expired");
    let remaining = std::time::Duration::from_secs(
        expires_at
            .saturating_sub(now)
            .min(crate::GIFT_MAX_LIFETIME_SECONDS),
    );
    cancellable_send(async {
        tokio::time::timeout(remaining, async {
            anyhow::ensure!(offset <= size && file.metadata().await?.len()==size,"archive size changed");
            file.seek(std::io::SeekFrom::Start(offset)).await?;
            let mut position=offset;
            let mut pending=std::collections::VecDeque::with_capacity(PERSISTED_WINDOW);
            let mut buffer=vec![0;CHUNK];
            // Refuse messages already queued before any archive data was sent.
            tokio::select! {
                biased;
                message=channel.next_ack()=>accept_persisted_ack(message?,&mut pending,position)?,
                _=std::future::ready(())=>{}
            }
            while position < size || !pending.is_empty() {
                anyhow::ensure!(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()<expires_at,"share expired");
                while position < size && pending.len() < PERSISTED_WINDOW {
                    let wanted=(size-position).min(CHUNK as u64) as usize;
                    file.read_exact(&mut buffer[..wanted]).await?;
                    channel.send_frame(encode_chunk(asset_id,position,false,&buffer[..wanted])?).await?;
                    position+=wanted as u64;
                    pending.push_back(position);
                }
                accept_persisted_ack(channel.next_ack().await?,&mut pending,position)?;
            }
            // A duplicate/premature receipt queued after the last ACK must not
            // become a valid receipt just because this loop has finished.
            tokio::select! {
                biased;
                message=channel.next_ack()=>accept_persisted_ack(message?,&mut pending,position)?,
                _=std::future::ready(())=>{}
            }
            anyhow::ensure!(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()<expires_at,"share expired");
            channel.send_frame(encode_chunk(asset_id,position,true,&[])?).await?;
            Ok(())
        }).await.map_err(|_|anyhow::anyhow!("archive persistence expired"))?
    }, &mut cancelled).await
}

#[cfg(test)]
#[path = "share_sender_ack_tests.rs"]
mod ack_tests;

#[cfg(test)]
#[path = "share_sender_peer_cleanup_tests.rs"]
mod peer_cleanup_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn invalid_resume_prefix_is_rejected_before_offer() -> anyhow::Result<()> {
        use axum::{
            Json, Router, extract::Path, http::StatusCode, response::IntoResponse, routing::post,
        };
        use std::io::Write;
        let app = Router::new().route("/{action}/{room}", post(|Path((action, _)): Path<(String, String)>| async move {
            if action != "poll" { panic!("an invalid prefix must not produce signaling"); }
            (StatusCode::OK, Json(serde_json::json!([{"sequence":1,"kind":"ready","message":serde_json::json!({"challenge":URL_SAFE_NO_PAD.encode([1_u8;32]),"resume":{"offset":1,"prefixSha256":"0".repeat(64)}}).to_string()}]))).into_response()
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let task = tokio::spawn(async move { axum::serve(listener, app).await });
        let broker = crate::share_broker::BrokerClient::local(&format!("http://{address}/"))?;
        let mut file = tempfile::tempfile()?;
        file.write_all(b"x")?;
        let (_cancel, stopped) = tokio::sync::watch::channel(false);
        let result = run_authenticated_peer(
            broker,
            "room____________".into(),
            crate::share_broker::Capability {
                payload: "p".into(),
                signature: "s".into(),
            },
            1,
            tokio::fs::File::from_std(file),
            1,
            u64::MAX,
            PeerAuthentication {
                gift_id: "gift____________".into(),
                archive_sha256: "a".repeat(64),
                signing: crate::crypto::Ed25519SigningKey::from_bytes(&[1; 32]),
                preview_key: [2; 32],
            },
            stopped,
        )
        .await;
        task.abort();
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("resume prefix mismatch")
        );
        Ok(())
    }

    fn candidate(component: u8, address: &str, kind: &str) -> String {
        let related = if kind == "host" {
            ""
        } else {
            " raddr 192.168.0.238 rport 50000"
        };
        format!(
            "a=candidate:1234567890 {component} udp 2130706431 {address} 50000 typ {kind}{related}\r\n"
        )
    }

    fn offer_sdp(addresses: usize) -> String {
        let mut sdp = String::from("v=0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n");
        for kind in ["host", "srflx", "relay"] {
            for index in 0..addresses {
                let address = match kind {
                    "host" => format!("172.{}.0.1", 16 + index),
                    "srflx" => "203.0.113.200".to_owned(),
                    _ => "198.51.100.200".to_owned(),
                };
                sdp += &candidate(1, &address, kind);
                sdp += &candidate(2, &address, kind);
            }
        }
        sdp + "a=end-of-candidates\r\n"
    }

    fn offered(offer: &str) -> String {
        let value: serde_json::Value = serde_json::from_str(offer).unwrap();
        assert_eq!(value["type"], "offer");
        value["sdp"].as_str().unwrap().to_owned()
    }

    #[test]
    fn offer_lists_each_candidate_once() {
        let sdp = offered(&bounded_offer(&offer_sdp(2)).unwrap());
        let expected: String = offer_sdp(2)
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("a=candidate:1234567890 2 "))
            .collect();
        assert_eq!(sdp, expected);
    }

    #[test]
    fn offer_from_many_interfaces_fits_the_proof_limit() {
        // Thirty addresses is a server with a few dozen container networks.
        let offer = bounded_offer(&offer_sdp(30)).unwrap();
        assert!(offer.len() <= 4096);
        let sdp = offered(&offer);
        let count = |kind| {
            sdp.lines()
                .filter(|line| candidate_kind(line) == Some(kind))
                .count()
        };
        // Every distinct local address survives before any duplicate route does.
        assert_eq!(count("host"), 30);
        assert!(count("srflx") >= 1 && count("relay") >= 1);
        assert!(sdp.ends_with("a=end-of-candidates\r\n"));
        // Trimming keeps the first candidates, from the interfaces listed first.
        assert!(sdp.contains(" 172.16.0.1 "));
    }

    #[test]
    fn offer_that_cannot_fit_is_refused() {
        let sdp = format!("v=0\r\na=fingerprint:{}\r\n", "A".repeat(4096));
        assert!(bounded_offer(&sdp).is_err());
    }

    #[tokio::test]
    async fn unanswered_stun_does_not_hold_the_offer_until_gathering_ends() -> anyhow::Result<()> {
        // Bound but never answered: its retries keep gathering open for seconds.
        let silent = std::net::UdpSocket::bind("127.0.0.1:0")?;
        let owner: crate::share_connectivity::Connectivity = serde_json::from_value(
            serde_json::json!({"iceServers": [{"urls": [format!("stun:{}", silent.local_addr()?)]}]}),
        )?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let connectivity = owner.for_invitation("gift_gather_wait_1", now + 60, now)?;
        assert_eq!(connectivity.expected_candidates(), ["srflx"]);
        let (gathered, mut gather_rx) = tokio::sync::mpsc::channel(1);
        let peer = configured_peer_builder(&connectivity, Arc::new(GatherHandler(gathered)))?
            .with_udp_addrs(vec!["127.0.0.1:0".to_owned()])
            .build()
            .await?;
        let _channel = peer.create_data_channel("operalibre-share", None).await?;
        peer.set_local_description(peer.create_offer(None).await?)
            .await?;
        let offer = gathered_offer(
            &peer,
            &mut gather_rx,
            &connectivity.expected_candidates(),
            std::time::Duration::from_millis(10),
            std::time::Duration::from_millis(40),
        )
        .await;
        let still_gathering = gather_rx.try_recv().is_err();
        tokio::time::timeout(PEER_CLEANUP_TIMEOUT, peer.close()).await??;
        let sdp = offered(&offer?);
        assert!(still_gathering, "the STUN retries had already ended");
        assert!(sdp.lines().any(|line| candidate_kind(line) == Some("host")));
        Ok(())
    }

    #[tokio::test]
    async fn cancellation_interrupts_a_blocked_final_send() {
        let (sender, mut receiver) = tokio::sync::watch::channel(false);
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let blocked = tokio::spawn(async move {
            cancellable_send(
                async move {
                    let _ = entered.send(());
                    std::future::pending::<anyhow::Result<()>>().await
                },
                &mut receiver,
            )
            .await
        });
        waiting.await.unwrap();
        sender.send(true).unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), blocked)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
    }
}
