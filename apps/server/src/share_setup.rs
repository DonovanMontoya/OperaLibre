//! The book gifts experiment: its owner switch and owner-only configuration.
//! Every gift route sits behind the switch, which is off until the owner turns
//! it on. Credentials stay in the private server database (and its backups),
//! never in a settings response, a shared URL, or a recipient preview.
use crate::*;

const DOCUMENT: &str = "share-owner-configuration-v1";
const EXPERIMENT_DOCUMENT: &str = "book-gifts-experiment-v1";
const EXPERIMENT_OFF: &str = "Book gifts are not turned on for this server.";
static SETUP_GATE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[derive(Serialize, Deserialize)]
struct StoredExperiment {
    enabled: bool,
}

/// Off unless the owner has turned the experiment on. An unreadable record
/// counts as off, so a damaged database cannot start sharing.
pub(crate) async fn experiment_enabled(state: &AppState) -> bool {
    state
        .database
        .read(|db| read_document(db, EXPERIMENT_DOCUMENT))
        .await
        .ok()
        .flatten()
        .and_then(|payload| serde_json::from_str::<StoredExperiment>(&payload).ok())
        .is_some_and(|experiment| experiment.enabled)
}

#[cfg(test)]
pub(crate) async fn enable_experiment_for_test(state: &AppState) {
    state
        .database
        .transaction(|db| write_document(db, EXPERIMENT_DOCUMENT, r#"{"enabled":true}"#))
        .await
        .unwrap();
}

/// For work that waited on the setup gate: the owner may have turned gifts
/// off since the request was admitted or the last recovery pass ran.
async fn ensure_experiment(state: &AppState) -> Result<(), ApiError> {
    if experiment_enabled(state).await {
        Ok(())
    } else {
        Err(ApiError::not_found(EXPERIMENT_OFF))
    }
}

/// Guards every gift route. The app hides its gift controls on this 404, as
/// it does for a server that predates gifts.
pub(crate) async fn require_experiment(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    if experiment_enabled(&state).await {
        next.run(request).await
    } else {
        ApiError::not_found(EXPERIMENT_OFF).into_response()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookGiftsStatus {
    enabled: bool,
    /// The owner has saved a broker, so gifts can be created.
    configured: bool,
    /// Whether this account may send: the owner, or a reader the owner allowed.
    can_send: bool,
}

async fn experiment_status(state: &AppState, auth: &AuthUser) -> BookGiftsStatus {
    let enabled = experiment_enabled(state).await;
    let config = if enabled {
        load(state).await.ok().flatten()
    } else {
        None
    };
    BookGiftsStatus {
        enabled,
        configured: config.is_some(),
        can_send: config.is_some_and(|config| auth.is_owner || config.allow_readers),
    }
}

pub(crate) async fn book_gifts_experiment(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Json<BookGiftsStatus> {
    Json(experiment_status(&state.0, &auth).await)
}

pub(crate) async fn set_book_gifts_enabled(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<ExperimentalFeatureEnabled>,
) -> Result<Json<BookGiftsStatus>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    if input.enabled && !cfg!(unix) {
        return Err(ApiError::bad_request(
            "Book gifts are not available on Windows servers yet.",
        ));
    }
    let _gate = SETUP_GATE.lock().await;
    let payload = serde_json::to_string(&StoredExperiment {
        enabled: input.enabled,
    })
    .map_err(|_| ApiError::internal("Cannot save the book gifts setting."))?;
    state
        .database
        .transaction(move |db| write_document(db, EXPERIMENT_DOCUMENT, &payload))
        .await?;
    if !input.enabled {
        // Stop transfers in flight. Links already sent stay revocable and
        // expire on their own; they work again only if this is turned back on.
        crate::share::pause_sender_runtime(&state).await;
    }
    Ok(Json(experiment_status(&state, &auth).await))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredConfiguration {
    version: u8,
    broker_origin: String,
    owner_secret: String,
    allow_readers: bool,
    #[serde(default)]
    retain_sender_state: bool,
    #[serde(default)]
    auto_recover_senders: bool,
    #[serde(default)]
    connectivity: crate::share_connectivity::Connectivity,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ConfigureGiftSharing {
    broker_origin: String,
    /// Omit to retain the existing secret. No masked sentinel is accepted.
    owner_secret: Option<String>,
    #[serde(default)]
    allow_readers: bool,
    retain_sender_state: Option<bool>,
    auto_recover_senders: Option<bool>,
    owner_controls_broker: bool,
    /// Omit to retain owner TURN secrets; GET returns only configured markers.
    connectivity: Option<crate::share_connectivity::Connectivity>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GiftSharingConfiguration {
    configured: bool,
    broker_origin: Option<String>,
    owner_secret_configured: bool,
    allow_readers: bool,
    retain_sender_state: bool,
    auto_recover_senders: bool,
    production_enabled: bool,
    connectivity: serde_json::Value,
}

fn valid_secret(secret: &str) -> bool {
    (32..=1024).contains(&secret.len()) && secret.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

fn snapshot(config: Option<&StoredConfiguration>) -> Result<GiftSharingConfiguration, ApiError> {
    Ok(GiftSharingConfiguration {
        configured: config.is_some(),
        broker_origin: config.map(|config| config.broker_origin.clone()),
        owner_secret_configured: config.is_some(),
        allow_readers: config.is_some_and(|config| config.allow_readers),
        retain_sender_state: config.is_some_and(|config| config.retain_sender_state),
        auto_recover_senders: config.is_some_and(|config| config.auto_recover_senders),
        production_enabled: false,
        connectivity: config
            .map(|config| &config.connectivity)
            .unwrap_or(&crate::share_connectivity::Connectivity::default())
            .redacted()
            .map_err(|_| ApiError::internal("Gift connectivity configuration is invalid."))?,
    })
}

/// Whether the saved setup lets readers (any non-owner) send gifts. `None`
/// when no setup is saved or it cannot be read.
pub(crate) async fn readers_may_send(state: &AppState) -> Option<bool> {
    load(state)
        .await
        .ok()
        .flatten()
        .map(|config| config.allow_readers)
}

pub(crate) async fn relay_configured(state: &AppState) -> Result<Option<bool>, ApiError> {
    Ok(load(state)
        .await?
        .map(|config| config.connectivity.has_relay()))
}

async fn load(state: &AppState) -> Result<Option<StoredConfiguration>, ApiError> {
    let payload = state
        .database
        .read(|db| read_document(db, DOCUMENT))
        .await?;
    let Some(payload) = payload else {
        return Ok(None);
    };
    let config: StoredConfiguration = serde_json::from_str(&payload)
        .map_err(|_| ApiError::internal("Gift configuration is unreadable."))?;
    if config.version != 1
        || !valid_secret(&config.owner_secret)
        || config.connectivity.validate().is_err()
        || configured_broker(&config.broker_origin).is_err()
        || (config.auto_recover_senders && !config.retain_sender_state)
    {
        return Err(ApiError::internal("Gift configuration is invalid."));
    }
    Ok(Some(config))
}

pub(crate) async fn get_configuration(
    // `.0` instead of a `State(state)` pattern keeps CodeQL from treating the
    // data directory as request input; see `install_update`.
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<GiftSharingConfiguration>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let _gate = SETUP_GATE.lock().await;
    Ok(Json(snapshot(load(&state).await?.as_ref())?))
}

/// Secrets are accepted only over HTTPS that ends at a reverse proxy on this
/// machine, so they never cross a network in plain text.
fn require_private_transport(
    state: &AppState,
    peer: &std::net::SocketAddr,
    headers: &HeaderMap,
) -> Result<(), ApiError> {
    if matches!(state.deployment_mode, DeploymentMode::Proxy)
        && peer.ip().is_loopback()
        && headers
            .get("x-forwarded-proto")
            .and_then(|value| value.to_str().ok())
            == Some("https")
    {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "Gift credentials require HTTPS through a trusted loopback reverse proxy in proxy deployment mode.",
        ))
    }
}

pub(crate) async fn put_configuration(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    input: Result<Json<ConfigureGiftSharing>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<GiftSharingConfiguration>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let Json(input) =
        input.map_err(|_| ApiError::bad_request("Invalid gift configuration request."))?;
    require_private_transport(&state, &peer, &headers)?;
    let _gate = SETUP_GATE.lock().await;
    if !input.owner_controls_broker
        || input.broker_origin.len() > 512
        || input
            .broker_origin
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return Err(ApiError::bad_request(
            "Confirm an owner-controlled HTTPS broker origin.",
        ));
    }
    let broker = crate::share_broker::BrokerClient::new(&input.broker_origin).map_err(|_| {
        ApiError::bad_request("The broker must be an HTTPS origin without credentials or a path.")
    })?;
    let broker_origin = broker.origin().origin().ascii_serialization();
    let previous = load(&state).await?;
    let retain_sender_state = input.retain_sender_state.unwrap_or_else(|| {
        previous
            .as_ref()
            .is_some_and(|config| config.retain_sender_state)
    });
    let auto_recover_senders = input.auto_recover_senders.unwrap_or_else(|| {
        previous
            .as_ref()
            .is_some_and(|config| config.auto_recover_senders)
    });
    if auto_recover_senders && !retain_sender_state {
        return Err(ApiError::bad_request(
            "Automatic sender recovery requires private sender retention. Disable automatic recovery before disabling retention.",
        ));
    }
    if input.owner_secret.is_none()
        && previous
            .as_ref()
            .is_some_and(|config| config.broker_origin != broker_origin)
    {
        return Err(ApiError::bad_request(
            "Enter this broker's owner secret when changing its origin. The previous broker's secret is not reused.",
        ));
    }
    let owner_secret = input
        .owner_secret
        .or_else(|| previous.as_ref().map(|config| config.owner_secret.clone()))
        .filter(|secret| valid_secret(secret))
        .ok_or_else(|| {
            ApiError::bad_request(
                "Provide the existing broker owner secret (32–1024 printable ASCII characters).",
            )
        })?;
    crate::share::ensure_no_pending_broker_rooms(&state).await?;
    let connectivity = input
        .connectivity
        .or_else(|| previous.map(|config| config.connectivity))
        .unwrap_or_default();
    connectivity
        .validate()
        .map_err(|_| ApiError::bad_request("Invalid or unsupported gift ICE configuration."))?;
    if connectivity
        .ice_servers
        .iter()
        .any(|server| server.credential.is_some())
    {
        return Err(ApiError::bad_request(
            "Recipient relay requires a private TURN REST shared secret, not static owner credentials.",
        ));
    }
    let config = StoredConfiguration {
        version: 1,
        broker_origin,
        owner_secret,
        allow_readers: input.allow_readers,
        retain_sender_state,
        auto_recover_senders,
        connectivity,
    };
    let response = snapshot(Some(&config))?;
    let payload = serde_json::to_string(&config)
        .map_err(|_| ApiError::internal("Cannot save gift configuration."))?;
    state
        .database
        .transaction(move |db| write_document(db, DOCUMENT, &payload))
        .await?;
    Ok(Json(response))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct InstallCloudflareBroker {
    /// Used for this installation only. It is not stored.
    api_token: String,
    account_id: Option<String>,
    #[serde(default)]
    relay_only: bool,
    #[serde(default)]
    update_only: bool,
}

/// Installs the broker in the owner's Cloudflare account and saves the
/// result, so the owner handles one pasted token and no broker secret.
pub(crate) async fn install_cloudflare_broker(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    input: Result<Json<InstallCloudflareBroker>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<GiftSharingConfiguration>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let Json(input) = input.map_err(|_| ApiError::bad_request("Invalid gift setup request."))?;
    require_private_transport(&state, &peer, &headers)?;
    let token = input.api_token.trim();
    if !(20..=512).contains(&token.len())
        || !token.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
    {
        return Err(ApiError::bad_request(
            "Paste the whole Cloudflare API token.",
        ));
    }
    let account = input
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|account| !account.is_empty());
    let _gate = SETUP_GATE.lock().await;
    ensure_experiment(&state).await?;
    let previous = load(&state).await?;
    if input.update_only {
        if input.relay_only {
            return Err(ApiError::bad_request("Choose one gift setup action."));
        }
        let config =
            previous.ok_or_else(|| ApiError::bad_request("Set up the gift broker first."))?;
        crate::share_cloudflare::update(token, account, &config.broker_origin).await?;
        return Ok(Json(snapshot(Some(&config))?));
    }
    if input.relay_only {
        let mut config = previous.ok_or_else(|| {
            ApiError::bad_request("Set up the gift broker before enabling the relay.")
        })?;
        if config.connectivity.cloudflare_turn.is_some() {
            return Ok(Json(snapshot(Some(&config))?));
        }
        if config
            .connectivity
            .ice_servers
            .iter()
            .any(|server| server.turn_rest_secret.is_some() || server.credential.is_some())
        {
            return Err(ApiError::bad_request(
                "A custom TURN relay is already configured.",
            ));
        }
        config.connectivity.cloudflare_turn =
            Some(crate::share_cloudflare::install_relay(token, account).await?);
        config.connectivity.relay_allowed = true;
        return save_installed_configuration(&state, config).await;
    }
    // A new installation replaces the broker's secrets, which would strand
    // any gift that is still waiting.
    crate::share::ensure_no_pending_broker_rooms(&state).await?;
    let installed = crate::share_cloudflare::install(token, account).await?;
    let connectivity = previous
        .as_ref()
        .map(|config| config.connectivity.clone())
        .filter(|connectivity| {
            !connectivity.ice_servers.is_empty() || connectivity.cloudflare_turn.is_some()
        })
        .unwrap_or_else(|| crate::share_connectivity::Connectivity {
            ice_servers: vec![crate::share_connectivity::IceServer {
                urls: vec![crate::share_cloudflare::DEFAULT_STUN.to_string()],
                username: None,
                credential: None,
                turn_rest_secret: None,
            }],
            relay_allowed: false,
            require_relay: false,
            cloudflare_turn: None,
        });
    let config = StoredConfiguration {
        version: 1,
        broker_origin: installed.origin,
        owner_secret: installed.owner_secret,
        allow_readers: previous.as_ref().is_some_and(|config| config.allow_readers),
        retain_sender_state: previous
            .as_ref()
            .is_some_and(|config| config.retain_sender_state),
        auto_recover_senders: previous
            .as_ref()
            .is_some_and(|config| config.auto_recover_senders),
        connectivity,
    };
    save_installed_configuration(&state, config).await
}

async fn save_installed_configuration(
    state: &AppState,
    config: StoredConfiguration,
) -> Result<Json<GiftSharingConfiguration>, ApiError> {
    let response = snapshot(Some(&config))?;
    let payload = serde_json::to_string(&config)
        .map_err(|_| ApiError::internal("Cannot save gift configuration."))?;
    state
        .database
        .transaction(move |db| write_document(db, DOCUMENT, &payload))
        .await?;
    Ok(Json(response))
}

pub(crate) async fn delete_configuration(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<StatusCode, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let _gate = SETUP_GATE.lock().await;
    crate::share::ensure_no_pending_broker_rooms(&state).await?;
    state
        .database
        .transaction(|db| delete_document(db, DOCUMENT))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn retry_configured_cleanup(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<crate::share::RetryBrokerRevocationsResponse>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let _gate = SETUP_GATE.lock().await;
    ensure_experiment(&state).await?;
    let config = load(&state)
        .await?
        .ok_or_else(|| ApiError::service_unavailable("No gift broker is configured."))?;
    let broker = crate::share_broker::BrokerClient::new(&config.broker_origin)
        .map_err(|_| ApiError::service_unavailable("Gift broker configuration is invalid."))?;
    // This is an explicit owner action. A saved setup alone makes no request.
    let report =
        crate::share::retry_revocations_for_owner(&state, &broker, &config.owner_secret).await?;
    crate::share::prune_confirmed_recovery(&state).await?;
    Ok(Json(report))
}

pub(crate) async fn recover_configured_senders(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<crate::share::SenderRecoveryReport>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let _gate = SETUP_GATE.lock().await;
    ensure_experiment(&state).await?;
    let config = load(&state)
        .await?
        .ok_or_else(|| ApiError::service_unavailable("No gift broker is configured."))?;
    if !config.retain_sender_state {
        return Err(ApiError::conflict(
            "Private sender retention is not enabled.",
        ));
    }
    let broker = configured_broker(&config.broker_origin)
        .map_err(|_| ApiError::service_unavailable("Gift broker configuration is invalid."))?;
    Ok(Json(
        crate::share::recover_saved_senders(
            true,
            &state,
            &broker,
            &config.owner_secret,
            &config.connectivity,
        )
        .await?,
    ))
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RouteCheck {
    /// The server found this route.
    Working,
    /// No server for this route is saved.
    NotConfigured,
    /// The relay provider would not issue credentials.
    Refused,
    /// The server is saved but did not answer in time.
    NoAnswer,
    /// Something else is in the way, so this route was not tried.
    NotChecked,
}

/// What the owner's connection check found. States only: no addresses,
/// credentials or provider messages.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GiftConnectionCheck {
    broker: crate::share_broker::BrokerCheck,
    broker_max_gift_seconds: Option<u64>,
    relay: RouteCheck,
    public_address: RouteCheck,
    checked_at: u64,
}

const CHECK_GATHER_LIMIT: Duration = Duration::from_secs(10);

/// Runs only when the owner asks. Talks to the broker and the connection
/// servers the way a gift would, without creating a gift or a broker room.
pub(crate) async fn check_configuration(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<GiftConnectionCheck>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    // Gift creation waits on this gate, so hold it only to read the setup.
    let config = {
        let _gate = SETUP_GATE.lock().await;
        ensure_experiment(&state).await?;
        load(&state)
            .await?
            .ok_or_else(|| ApiError::conflict("No gift broker is configured."))?
    };
    let broker = configured_broker(&config.broker_origin)
        .map_err(|_| ApiError::service_unavailable("Gift broker configuration is invalid."))?;
    let routes = async {
        let now = unix_now_seconds();
        let servers = match config.connectivity.check_configuration(now).await {
            Ok(servers) => servers,
            Err(error) if error.is::<crate::share_cloudflare::RelayKeyRejected>() => {
                return (RouteCheck::Refused, RouteCheck::NotChecked);
            }
            Err(_) => return (RouteCheck::NoAnswer, RouteCheck::NotChecked),
        };
        let expected = servers.expected_candidates();
        let probe = crate::share_sender::probe_candidates(&servers, CHECK_GATHER_LIMIT).await;
        let route =
            |kind: &str, found: fn(&crate::share_sender::CandidateProbe) -> bool| match &probe {
                _ if !expected.contains(&kind) => RouteCheck::NotConfigured,
                Ok(probe) if found(probe) => RouteCheck::Working,
                Ok(_) => RouteCheck::NoAnswer,
                Err(_) => RouteCheck::NotChecked,
            };
        (
            route("relay", |probe| probe.relay),
            route("srflx", |probe| probe.reflexive),
        )
    };
    let ((broker, broker_max_gift_seconds), (relay, public_address)) =
        tokio::join!(broker.check_owner(&config.owner_secret), routes);
    Ok(Json(GiftConnectionCheck {
        broker,
        broker_max_gift_seconds,
        relay,
        public_address,
        checked_at: unix_now_seconds(),
    }))
}

fn configured_broker(origin: &str) -> anyhow::Result<crate::share_broker::BrokerClient> {
    // A local HTTP adapter is available only in the test executable. Released
    // server binaries still require the exact owner-configured HTTPS origin.
    #[cfg(test)]
    if let Ok(url) = reqwest::Url::parse(origin)
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.origin().ascii_serialization() == origin
    {
        return crate::share_broker::BrokerClient::local(origin);
    }
    crate::share_broker::BrokerClient::new(origin)
}

#[path = "share_boot.rs"]
mod boot;
#[cfg(test)]
pub(crate) use boot::observe_boot_recovery;
pub(crate) use boot::start_boot_recovery;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AbandonRetainedGifts {
    confirm_abandon: bool,
}

pub(crate) async fn abandon_configured_senders(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    input: Result<Json<AbandonRetainedGifts>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    let Json(input) = input.map_err(|_| {
        ApiError::bad_request("Explicit retained-gift abandonment confirmation is required.")
    })?;
    if !input.confirm_abandon {
        return Err(ApiError::bad_request(
            "Explicit retained-gift abandonment confirmation is required.",
        ));
    }
    let _gate = SETUP_GATE.lock().await;
    ensure_experiment(&state).await?;
    let config = load(&state)
        .await?
        .ok_or_else(|| ApiError::service_unavailable("No gift broker is configured."))?;
    let broker = crate::share_broker::BrokerClient::new(&config.broker_origin)
        .map_err(|_| ApiError::service_unavailable("Gift broker configuration is invalid."))?;
    let abandoned = crate::share::abandon_retained_senders(&state, &broker).await?;
    let cleanup =
        crate::share::retry_revocations_for_owner(&state, &broker, &config.owner_secret).await?;
    crate::share::prune_confirmed_recovery(&state).await?;
    Ok(Json(
        serde_json::json!({"abandoned":abandoned,"completed":cleanup.completed,"pending":cleanup.pending}),
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreatedGift {
    gift_url: String,
    expires_at: i64,
    relay_configured: bool,
    /// Returned only to the authenticated sender, never placed in the gift
    /// fragment. Revocation still requires that sender's server session.
    management_token: String,
}

struct RequestLifetime(Option<tokio::sync::watch::Sender<bool>>);
impl Drop for RequestLifetime {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            let _ = stop.send(true);
        }
    }
}

/// Own the invitation until the HTTP handler observes its completed worker.
/// A completed-but-unobserved JoinHandle result must also roll back, not just a
/// worker which happened to observe the request's cancellation flag in time.
struct GiftHandoff {
    gift: Option<CreatedGift>,
    rollback: Option<(AppState, AuthUser)>,
}
impl GiftHandoff {
    fn commit(mut self) -> CreatedGift {
        drop(self.rollback.take());
        self.gift.take().expect("owned prepared gift")
    }
}
impl Drop for GiftHandoff {
    fn drop(&mut self) {
        if let (Some((state, auth)), Some(gift)) = (self.rollback.take(), self.gift.take())
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = crate::share::revoke_share(
                    State(state),
                    Extension(auth),
                    Path(gift.management_token),
                )
                .await;
            });
        }
    }
}

#[cfg(test)]
pub(crate) fn abandon_handoff_for_test(state: AppState, auth: AuthUser, management_token: String) {
    drop(GiftHandoff {
        gift: Some(CreatedGift {
            gift_url: String::new(),
            expires_at: 0,
            relay_configured: false,
            management_token,
        }),
        rollback: Some((state, auth)),
    });
}

/// Dropping an awaiter cannot undo a blocking database write. Keep creation
/// owned until persistence is observed and a cancelled request is revoked.
async fn own_creation<T, F, Fut>(work: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(tokio::sync::watch::Receiver<bool>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, ApiError>> + Send + 'static,
{
    let (stop, cancelled) = tokio::sync::watch::channel(false);
    let mut lifetime = RequestLifetime(Some(stop));
    let result = tokio::spawn(work(cancelled))
        .await
        .map_err(|_| ApiError::internal("Gift preparation worker failed."))?;
    drop(lifetime.0.take());
    result
}

/// A reader can use owner-configured infrastructure only after an explicit
/// owner opt-in. Setup mutation and sender registration share a gate so that
/// changing credentials cannot orphan a concurrent room reservation.
pub(crate) async fn create_configured_share(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<crate::share::CreateSelectedShareRequest>,
) -> Result<Json<CreatedGift>, ApiError> {
    let state = state.0;
    // Waiters are still cancellable HTTP requests. Admit only one owned
    // background creation instead of detaching an unbounded queue of payloads.
    let gate: tokio::sync::MutexGuard<'static, ()> = SETUP_GATE.lock().await;
    let handoff =
        own_creation(move |cancelled| create_owned(state, auth, input, cancelled, gate)).await?;
    Ok(Json(handoff.commit()))
}

async fn create_owned(
    state: AppState,
    auth: AuthUser,
    mut input: crate::share::CreateSelectedShareRequest,
    cancelled: tokio::sync::watch::Receiver<bool>,
    _gate: tokio::sync::MutexGuard<'static, ()>,
) -> Result<GiftHandoff, ApiError> {
    if *cancelled.borrow() {
        return Err(ApiError::conflict("Gift preparation was cancelled."));
    }
    ensure_experiment(&state).await?;
    require_book_access(&auth, &input.book_id)?;
    let config = load(&state).await?.ok_or_else(|| {
        ApiError::service_unavailable("The owner has not configured a gift broker.")
    })?;
    if !auth.is_owner && !config.allow_readers {
        return Err(ApiError::forbidden(
            "The owner has not enabled gifts for readers.",
        ));
    }
    let broker = configured_broker(&config.broker_origin)
        .map_err(|_| ApiError::service_unavailable("Gift broker configuration is invalid."))?;
    crate::share::reclaim_sender_slot(&state, &broker, &config.owner_secret, &auth.id).await?;
    if config.retain_sender_state {
        crate::share::prune_confirmed_recovery(&state).await?;
    }
    input.expires_in_seconds = Some(
        input
            .expires_in_seconds
            .unwrap_or(900)
            .clamp(60, crate::share::GIFT_MAX_LIFETIME_SECONDS as i64),
    );
    let Json(invitation) = crate::share::create_selected_share(
        State(state.clone()),
        Extension(auth.clone()),
        Json(input),
    )
    .await?;
    if *cancelled.borrow() {
        let _ =
            crate::share::revoke_share(State(state), Extension(auth), Path(invitation.token)).await;
        return Err(ApiError::conflict("Gift preparation was cancelled."));
    }
    let session = match crate::share::start_invitation_sender_with_recovery(
        true,
        &state,
        &auth,
        &invitation.token,
        &broker,
        &config.owner_secret,
        &config.connectivity,
        config.retain_sender_state,
    )
    .await
    {
        Ok(session) => session,
        Err(error) => {
            // No unusable live invitation is left behind without its bearer
            // token. Revocation persists first; failed broker cleanup remains
            // in the durable owner recovery queue.
            let _ = crate::share::revoke_share(
                State(state.clone()),
                Extension(auth.clone()),
                Path(invitation.token),
            )
            .await;
            return Err(error);
        }
    };
    if *cancelled.borrow() {
        let _ =
            crate::share::revoke_share(State(state), Extension(auth), Path(invitation.token)).await;
        drop(session);
        return Err(ApiError::conflict("Gift preparation was cancelled."));
    }
    let gift_url = session.gift_url.clone();
    let expires_at = session.expires_at as i64;
    session.observe_delivery(&state, &invitation.token);
    Ok(GiftHandoff {
        gift: Some(CreatedGift {
            gift_url,
            expires_at,
            relay_configured: config.connectivity.has_relay(),
            management_token: invitation.token,
        }),
        rollback: Some((state, auth)),
    })
}

#[cfg(test)]
mod ownership_tests {
    use super::*;

    #[tokio::test]
    async fn cancelled_http_waiter_keeps_worker_alive_to_observe_persistence() {
        let (entered, active) = tokio::sync::oneshot::channel();
        let (finished, done) = tokio::sync::oneshot::channel();
        let request = tokio::spawn(own_creation(move |mut cancelled| async move {
            let _ = entered.send(());
            cancelled.changed().await.unwrap();
            assert!(*cancelled.borrow());
            let _ = finished.send(());
            Err::<(), _>(ApiError::conflict("cancelled"))
        }));
        active.await.unwrap();
        request.abort();
        let _ = request.await;
        tokio::time::timeout(Duration::from_secs(1), done)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn observed_success_does_not_cancel_the_completed_worker() {
        assert_eq!(
            own_creation(|cancelled| async move {
                assert!(!*cancelled.borrow());
                Ok(42)
            })
            .await
            .unwrap(),
            42
        );
    }
}
