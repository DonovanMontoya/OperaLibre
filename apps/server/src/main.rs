//! OperaLibre audiobook server.
//!
//! The crate root holds the dependency imports shared across the server's
//! modules, which each pull them in with `use crate::*`. Items are grouped by
//! concern: `config` and `app` for startup and routing, `auth` for accounts and
//! sessions, `library` for scanning and metadata, `media` for streaming,
//! `progress` for playback positions, and `libation` for Audible imports.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests build their fixtures with plain writes"
    )
)]

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path, Query, RawQuery, Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{
            ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE,
            CONTENT_TYPE, COOKIE, ETAG, HOST, IF_NONE_MATCH, ORIGIN, RANGE, REFERER, SET_COOKIE,
        },
    },
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{any, delete, get, post, put},
};
use base64::{Engine as _, engine::general_purpose};
use lofty::{
    file::{AudioFile, TaggedFileExt},
    picture::PictureType,
    prelude::Accessor,
    read_from_path,
    tag::{ItemKey, ItemValue, Tag},
};
use operalibre_alignment as alignment;
use operalibre_audio::{faststart, packet_audio};
#[cfg(test)]
use operalibre_sharing::share_transfer;
use operalibre_sharing::{crypto, share_broker, share_connectivity, share_sender, share_service};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, io,
    io::{Read, Write},
    net::{IpAddr, SocketAddr},
    path::{Path as FsPath, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio::{
    fs,
    process::Command,
    sync::{Mutex, OwnedMutexGuard, OwnedSemaphorePermit, RwLock, Semaphore, watch},
};
use tokio_util::io::ReaderStream;
use tower_http::{
    compression::{CompressionLayer, DefaultPredicate, predicate::Predicate},
    cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer},
    services::{ServeDir, ServeFile},
    timeout::TimeoutLayer,
    trace::TraceLayer,
};
use walkdir::WalkDir;

mod abs;
mod activity;
mod agent;
mod allocator;
mod app;
mod auth;
mod backup;
mod book_zip;
mod catalogue;
mod chapter_notes;
mod clips;
mod cloud_recognition;
mod compact_audio;
mod companions;
mod config;
mod covers;
mod db;
mod error;
mod faststart_jobs;
mod highlights;
#[cfg(test)]
mod http_tests;
mod jobs;
mod libation;
mod libation_download;
mod libation_recovery;
mod libation_setup;
mod library;
mod library_migration;
mod libro;
mod libro_account;
mod listening_signals;
mod loudness;
mod media;
mod metadata_input;
mod migrate;
mod opds;
mod open_connections;
mod progress;
mod provider_response;
mod readalong_export;
mod reading;
mod reading_log;
mod revisions;
mod runtime;
mod scan_input;
mod share;
mod share_alignment;
mod share_cloudflare;
mod share_cover_preview;
mod share_metadata;
#[cfg(test)]
mod share_peer_tests;
mod share_preview_crypto;
mod share_sender_recovery;
mod share_setup;
mod storage;
mod sync;
mod sync_report;
mod sync_schedule;
#[cfg(test)]
mod test_alloc;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod unit_tests;
#[path = "../../shared/update_backups.rs"]
mod update_backups;
mod update_channel;
mod update_manifest;
mod update_trial;
mod updates;
mod upload;
mod util;
mod works;
mod wrapped;

use abs::*;
use activity::*;
use agent::*;
use app::*;
use auth::*;
use backup::*;
use catalogue::*;
use clips::*;
use companions::*;
use config::*;
use covers::*;
use crypto::*;
use db::*;
use error::*;
use faststart_jobs::*;
use highlights::*;
use jobs::*;
use libation::*;
use libation_setup::*;
use library::*;
use libro::*;
use libro_account::*;
use listening_signals::*;
use loudness::*;
use media::*;
use metadata_input::*;
use migrate::*;
use opds::*;
use progress::*;
use reading::*;
use reading_log::*;
use revisions::*;
use scan_input::*;
#[cfg(test)]
use share::*;
use storage::*;
use sync::*;
use update_trial::*;
use upload::*;
use util::*;
use works::*;
use wrapped::*;

fn main() -> anyhow::Result<()> {
    // Before the runtime exists, because building it starts its threads.
    allocator::return_large_frees();
    runtime::build()?.block_on(run_server())
}

async fn run_server() -> anyhow::Result<()> {
    init_tracing();

    let destination = library_migration::destination_arg()?;
    let (_library_lock, config) = library_migration::locked_config(destination.is_some())?;
    if let Some(path) = destination {
        return library_migration::migrate(&config, &path, |_, _| {}).map(|_| ());
    }
    log_startup_configuration(&config);

    create_private_directory(&config.download_temp_dir)?;
    secure_existing_state_files(&config).await?;

    let database_path = config.data_dir.join("operalibre.db");
    let json_layout = JsonLayout::for_config(&config);
    if env::args().any(|argument| argument == "--export-json") {
        return export_json_to_disk(&config, &database_path, &json_layout);
    }

    migrate_if_needed(&database_path, &config.data_dir, &json_layout)?;
    let database = Database::open(&database_path)?;
    let mut snapshot = load_cached_snapshot(&database).await?;
    apply_startup_data_migrations(&database, &mut snapshot).await?;

    let setup_token = mint_setup_token(&config, &snapshot.users);
    let libation_accounts_root =
        prepare_libation_accounts_root(&config, &snapshot.libation_accounts).await?;
    if snapshot.users.users.is_empty() {
        clear_legacy_state_files(&config).await;
    }

    let server_id = load_or_create_server_id(&config.data_dir).await?;
    let state = build_app_state(
        &config,
        database,
        database_path,
        snapshot,
        setup_token,
        libation_accounts_root,
        server_id,
    )?;
    // Derived data: a cache that fails to load only means books are measured
    // again, never that the server stays down.
    if let Err(error) = state.audio_analysis.load().await {
        tracing::warn!("could not load loudness analyses: {}", error.message);
    }

    let app = build_router(
        state.clone(),
        config.web_dist_dir.as_deref(),
        &config.allowed_origins,
    )?;

    let address = SocketAddr::new(config.host, config.port);
    if config.deployment_mode == DeploymentMode::Lan {
        tracing::warn!(
            %address,
            "LAN mode permits plain HTTP and non-Secure browser cookies; use only on a trusted LAN/VPN and never expose this port directly to the Internet"
        );
    } else if config.deployment_mode == DeploymentMode::Proxy {
        tracing::info!(%address, "proxy mode expects a same-machine TLS reverse proxy");
    }
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!("server listening on http://{address}");

    // Only the process holding the port is the server. A second start by
    // mistake fails at the bind above, so nothing below it can overwrite the
    // live server's pid marker or delete the uploads and update download it
    // has in flight.
    //
    // Auto-update eligibility checks compare this marker against the running
    // process, so record it even when the release launcher did not start us
    // (server-only packages start via start.sh / start.cmd).
    // An update trial restores the read-along queue when it is committed,
    // since the queue lives outside the data snapshot a rollback restores.
    if !state.update_trial.is_trial() {
        sync::restore_queue(&state)
            .await
            .map_err(|error| anyhow::anyhow!(error.message))?;
    }
    record_server_pid(&config.data_dir)?;
    // Publish only after binding. The signing key stays in this process.
    write_bytes_atomic(
        &config.data_dir.join(launcher_health::PUBLIC_KEY_FILE),
        state.launcher_key.verifying_key().as_bytes(),
    )
    .await
    .map_err(|error| anyhow::anyhow!(error.message))?;
    sweep_leftover_transfers(&config);

    // The port is open before the library is: a first scan of a large library
    // takes minutes, and a listener that only appears afterwards looks to the
    // launcher, a health check, and the operator like a server that failed to
    // start. The catalogue is empty and `/api/health` reports `scanning`
    // until the scan lands. A scan that fails is logged, not fatal: the task
    // retries it on a backoff, and any other trigger's rescan counts too.
    start_startup_scan(state.clone()).await;
    // The scan writes only the database and library identities, which the
    // update snapshot covers, and derived files any version can discard:
    // covers and parsed tags. Work that persists anywhere else waits until an
    // update trial is committed; without a trial it starts at once.
    let deferred = state.clone();
    tokio::spawn(async move {
        deferred.update_trial.wait_for_commit().await;
        libation_recovery::recover(deferred.clone());
        // Gift recovery follows the owner's experiment switch, like the gift
        // routes: saved broker settings alone never cause egress.
        let gifts_enabled = share_setup::experiment_enabled(&deferred).await;
        share_setup::start_boot_recovery(deferred.clone(), gifts_enabled);
        schedule_automatic_libation_refresh(deferred.clone());
        schedule_libro_imports(deferred.clone());
        schedule_reading_session_sweeper(deferred.clone());
        chapter_notes::schedule::start(deferred.clone());
        sync_schedule::start(deferred);
    });

    let (shutdown_reason_sender, shutdown_reason) = tokio::sync::oneshot::channel();
    let shutdown = state.shutdown.subscribe();
    let shutdown_sender = state.shutdown.clone();
    // Without TCP_NODELAY, a response written in more than one piece (the
    // headers, then a body) can sit in the kernel until the client
    // acknowledges the first piece, which clients delay by up to 40 ms. Every
    // EPUB page, stylesheet, small JSON reply, and error paid that wait.
    let listener = axum::serve::ListenerExt::tap_io(listener, |stream| {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!("could not set TCP_NODELAY on a connection: {error}");
        }
    });
    let connections = open_connections::OpenConnections::default();
    let serve = axum::serve(
        listener,
        tower::util::MapResponse::new(
            app.into_make_service_with_connect_info::<SocketAddr>(),
            connections.recorder(),
        ),
    )
    .with_graceful_shutdown(async move {
        let reason = shutdown_signal(shutdown).await;
        shutdown_sender.send_replace(true);
        let _ = shutdown_reason_sender.send(reason);
    });
    let server = library_migration::LiveServer::new(state);
    serve_until_shutdown(serve, shutdown_reason, &connections).await?;
    let state = server.snapshot();
    finish_publishing(&state).await;
    // Signal shutdown waits for detached restores. Update initiation excludes
    // them before launching the updater, so its exit deadline is not extended.
    let _backup_guard = state.backup_lock.lock().await;
    drain_reading_sessions(&state).await;

    Ok(())
}

/// Startup step: remove what an earlier process left behind mid-transfer —
/// archives in the download directory and staging folders in the library —
/// since the guards that would have deleted them died with it.
fn sweep_leftover_transfers(config: &ServerConfig) {
    if let Err(error) = sync::sweep_input_copies(&config.download_temp_dir) {
        tracing::warn!("could not remove leftover sync inputs: {error}");
    }
    match sweep_download_temp_dir(&config.download_temp_dir) {
        Ok(0) => {}
        Ok(removed) => tracing::info!(
            removed,
            "removed leftover download archives from {}",
            config.download_temp_dir.display()
        ),
        Err(error) => tracing::warn!(
            "could not sweep leftover download archives in {}: {error}",
            config.download_temp_dir.display()
        ),
    }
    if let Err(error) = libation_download::sweep_staging(&config.library_root) {
        tracing::warn!("could not clean interrupted Libation staging: {error}");
    }
    match sweep_upload_staging_dirs(&config.library_root) {
        Ok(0) => {}
        Ok(removed) => tracing::info!(
            removed,
            "removed leftover upload staging folders from {}",
            config.library_root.display()
        ),
        Err(error) => tracing::warn!(
            "could not sweep leftover upload staging folders in {}: {error}",
            config.library_root.display()
        ),
    }
}

/// How long the startup scan waits before its first retry, doubling each
/// time up to the ceiling. A library on a drive that mounts after boot, or a
/// scan withheld as suspect, publishes on the retry that finds it whole.
const STARTUP_SCAN_RETRY_INITIAL: Duration = Duration::from_secs(15);
const STARTUP_SCAN_RETRY_CEILING: Duration = Duration::from_secs(10 * 60);

/// Startup step: run the first library scan alongside the listener rather
/// than in front of it.
///
/// A scan that fails or is withheld is reported (`/api/health` says
/// `catalogueError`, listings answer 503) and retried on a backoff until one
/// publishes. Before the listener came up ahead of the scan, a failed first
/// scan exited the process and the service manager's restart policy retried
/// it; a process that stays up to serve has to retry for itself.
async fn start_startup_scan(state: AppState) {
    // Flagged before the task is spawned, so a health check racing the
    // scheduler never sees an empty catalogue reported as final.
    {
        let mut library = state.library.write().await;
        library.startup_scan_pending = true;
        library.catalogue_error = false;
    }
    tokio::spawn(async move {
        let mut shutdown = state.shutdown.subscribe();
        let mut delay = STARTUP_SCAN_RETRY_INITIAL;
        loop {
            let state = state.current_library();
            match rescan_library(&state).await {
                Ok(()) => {
                    let library = state.library.read().await;
                    if library.catalogue_ready {
                        tracing::info!(
                            books = library.books.len(),
                            "initial library scan complete"
                        );
                    } else {
                        tracing::warn!(
                            "initial library scan was withheld as suspect; retrying in {}s",
                            delay.as_secs()
                        );
                    }
                }
                Err(error) => tracing::error!(
                    "initial library scan failed; retrying in {}s: {error:#}",
                    delay.as_secs()
                ),
            }
            {
                let mut library = state.library.write().await;
                library.startup_scan_pending = false;
                library.catalogue_error = !library.catalogue_ready;
                if library.catalogue_ready {
                    return;
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = wait_for_shutdown(&mut shutdown) => return,
            }
            // Another trigger (an upload, a job, the rescan route) may have
            // published in the meantime.
            if state.library.read().await.catalogue_ready {
                return;
            }
            delay = (delay * 2).min(STARTUP_SCAN_RETRY_CEILING);
        }
    });
}

/// How long an update-triggered shutdown waits for in-flight requests. The
/// launcher's updater gives this process 45 seconds to exit before it gives
/// up on the update, so the drain has to finish inside that.
const UPDATE_SHUTDOWN_DRAIN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShutdownReason {
    /// SIGINT or SIGTERM: drain for as long as it takes.
    Signal,
    /// An in-process update is waiting on this process to exit.
    Update,
}

/// Serve until the shutdown signal fires, then drain: without limit after a
/// signal, and for at most [`UPDATE_SHUTDOWN_DRAIN`] when an update asked. An
/// update also stops waiting once nothing is left but tracks whose players have
/// stopped reading: they would only be cut when the time is up.
async fn serve_until_shutdown(
    serve: impl std::future::IntoFuture<Output = io::Result<()>>,
    shutdown_reason: tokio::sync::oneshot::Receiver<ShutdownReason>,
    connections: &open_connections::OpenConnections,
) -> anyhow::Result<()> {
    let serve = serve.into_future();
    tokio::pin!(serve);
    let reason = tokio::select! {
        result = &mut serve => return Ok(result?),
        reason = shutdown_reason => reason,
    };
    if matches!(reason, Ok(ShutdownReason::Update)) {
        let only_unread_tracks = async {
            while !connections.only_unread_tracks() {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        };
        let drain = async {
            tokio::select! {
                biased;
                result = &mut serve => result,
                () = only_unread_tracks => {
                    tracing::info!("only tracks nobody is reading are still open; exiting for the update");
                    Ok(())
                }
            }
        };
        match tokio::time::timeout(UPDATE_SHUTDOWN_DRAIN, drain).await {
            Ok(result) => result?,
            Err(_) => tracing::warn!(
                "connections still open {} seconds after the update requested shutdown; exiting without them",
                UPDATE_SHUTDOWN_DRAIN.as_secs()
            ),
        }
        return Ok(());
    }
    Ok(serve.await?)
}

async fn wait_for_shutdown(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stopping| *stopping).await;
}

async fn shutdown_signal(mut shutdown: watch::Receiver<bool>) -> ShutdownReason {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => ShutdownReason::Signal,
            _ = terminate.recv() => ShutdownReason::Signal,
            _ = wait_for_shutdown(&mut shutdown) => ShutdownReason::Update,
        }
    }
    #[cfg(not(unix))]
    tokio::select! {
        _ = tokio::signal::ctrl_c() => ShutdownReason::Signal,
        _ = wait_for_shutdown(&mut shutdown) => ShutdownReason::Update,
    }
}

/// Startup step: install the tracing subscriber, defaulting to a filter that
/// keeps the server's own logs and request tracing at `info`.
fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "operalibre_server=info,tower_http=info".into()),
        )
        .init();
}

/// Startup step: report the settings an operator most often needs to confirm,
/// and warn when a transfer limit has been turned off entirely.
fn log_startup_configuration(config: &ServerConfig) {
    tracing::info!(
        deployment_mode = config.deployment_mode.as_str(),
        max_upload_gib = config.max_upload_bytes.map(|bytes| bytes / GIBIBYTE_BYTES).unwrap_or(0),
        max_book_download_gib = config.max_book_download_bytes.map(|bytes| bytes / GIBIBYTE_BYTES).unwrap_or(0),
        max_concurrent_book_downloads = config.max_concurrent_book_downloads,
        download_temp_dir = %config.download_temp_dir.display(),
        min_download_free_gib = config.min_download_free_bytes / GIBIBYTE_BYTES,
        library_root = %config.library_root.display(),
        data_dir = %config.data_dir.display(),
        "server configuration loaded"
    );
    if config.max_upload_bytes.is_none() || config.max_book_download_bytes.is_none() {
        tracing::warn!(
            "one or more transfer size limits are disabled; ensure storage exhaustion is controlled externally"
        );
    }
}

/// Handles `--export-json`: writes the database back out as the JSON files it
/// was migrated from, then exits without starting the server.
fn export_json_to_disk(
    config: &ServerConfig,
    database_path: &FsPath,
    layout: &JsonLayout,
) -> anyhow::Result<()> {
    let connection = db::open_existing(database_path)?;
    let written = export_json(&connection, layout)?;
    println!(
        "Exported {written} records from {} back to JSON in {}.",
        database_path.display(),
        config.data_dir.display()
    );
    Ok(())
}

/// Startup step: read every in-memory store back out of the database.
///
/// The JSON files are left where they are as the rollback path, and are never
/// read again after the migration above.
async fn load_cached_snapshot(database: &Database) -> anyhow::Result<CachedSnapshot> {
    database
        .call(|connection| {
            read_cached_snapshot(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .map_err(|error| anyhow::anyhow!(error.message))
}

/// Startup step: run the two data migrations that used to happen as a side
/// effect of reading their JSON file, and persist whatever they changed.
async fn apply_startup_data_migrations(
    database: &Database,
    snapshot: &mut CachedSnapshot,
) -> anyhow::Result<()> {
    let promoted = migrate_users_permissions(&mut snapshot.users);
    let recovered = recover_interrupted_libation_requests(&mut snapshot.libation_requests);
    if !promoted && !recovered {
        return Ok(());
    }
    let users_payload = serde_json::to_string(&snapshot.users)?;
    let requests_payload = serde_json::to_string(&snapshot.libation_requests)?;
    database
        .transaction(move |transaction| {
            if promoted {
                write_users_rows(transaction, &users_payload)?;
            }
            if recovered {
                db::write_document(transaction, LIBATION_REQUESTS_DOCUMENT, &requests_payload)?;
            }
            Ok(())
        })
        .await
        .map_err(|error| anyhow::anyhow!(error.message))?;
    Ok(())
}

/// Startup step: on a server with no accounts yet, mint the one-time token that
/// authorises the first-run setup form, and log it for the operator to copy.
/// Modes that need no token still warn that the server sits unclaimed, since
/// setup stays open to the network until an owner account exists.
fn mint_setup_token(config: &ServerConfig, users: &UsersStore) -> Option<SetupToken> {
    if !users.users.is_empty() {
        return None;
    }
    if !config.setup_token_required {
        if config.deployment_mode.allows_remote_setup() {
            tracing::warn!(
                "no accounts exist yet; first-run setup is open to the network until an owner is created"
            );
        }
        return None;
    }
    let token = generate_session_token();
    tracing::warn!(
        bootstrap_token = %token,
        valid_for_minutes = SETUP_TOKEN_LIFETIME_SECONDS / 60,
        "first-run setup is enabled; enter this one-time token in the setup form"
    );
    Some(SetupToken::new(&token, unix_now_seconds()))
}

/// Startup step: create the directory holding one Libation profile per linked
/// Audible account, and make sure each configured account has its profile.
async fn prepare_libation_accounts_root(
    config: &ServerConfig,
    accounts: &ManagedLibationAccountStore,
) -> anyhow::Result<PathBuf> {
    let root = config.data_dir.join("libation-accounts");
    create_private_directory(&root)?;
    for account in &accounts.accounts {
        initialize_managed_libation_profile(&root.join(&account.id), &config.library_root)
            .await
            .map_err(|error| anyhow::anyhow!(error.message))?;
    }
    Ok(root)
}

/// Startup step: on a server with no accounts yet, discard progress and
/// activity left behind by an earlier install, so a fresh setup starts clean.
async fn clear_legacy_state_files(config: &ServerConfig) {
    match fs::remove_file(&config.progress_file).await {
        Ok(_) => tracing::info!(
            "no users configured yet; cleared legacy progress at {}",
            config.progress_file.display()
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(
            "failed to clear legacy progress file {}: {error}",
            config.progress_file.display()
        ),
    }
    let _ = fs::remove_file(&config.activity_file).await;
}

/// Startup step: assemble the shared state every handler sees, wiring each
/// cached store from the snapshot to the database it persists through.
fn build_app_state(
    config: &ServerConfig,
    database: Database,
    database_path: PathBuf,
    snapshot: CachedSnapshot,
    setup_token: Option<SetupToken>,
    libation_accounts_root: PathBuf,
    server_id: String,
) -> anyhow::Result<AppState> {
    let (shutdown, _) = watch::channel(false);
    Ok(AppState {
        deployment_mode: config.deployment_mode,
        csrf_allowed_origins: Arc::new(build_csrf_allowed_origins(&config.allowed_origins)),
        setup_token: Arc::new(Mutex::new(setup_token)),
        max_upload_bytes: config.max_upload_bytes,
        max_book_download_bytes: config.max_book_download_bytes,
        download_temp_dir: config.download_temp_dir.clone(),
        min_download_free_bytes: config.min_download_free_bytes,
        server_id: Arc::from(server_id),
        launcher_key: Arc::new(Ed25519SigningKey::from_bytes(&random_bytes())),
        launcher_port: config.port,
        library_root: config.library_root.clone(),
        library_identities_file: config.data_dir.join("library-identities.json"),
        progress: Arc::new(ProgressStore::new(database.clone())),
        book_settings: Arc::new(BookSettingsStore::new(database.clone())),
        libation_accounts_root,
        libation_config: LibationConfig::from_server_config(config),
        alignment_config: AlignmentConfig::from_server_config(config),
        faststart_tools: faststart::discover_tools(
            config.ffmpeg_path.clone(),
            config.ffprobe_path.clone(),
        ),
        audio_analysis: Arc::new(AudioAnalysisStore::new(database.clone())),
        update_manager: updates::UpdateManager::new(
            config.data_dir.clone(),
            config.web_dist_dir.clone(),
            config.port,
        )?,
        sync_dir: config.data_dir.join("sync"),
        parsed_sync_maps: Default::default(),
        sync_schedule_lock: Arc::new(Mutex::new(())),
        sync_report_backfill: Arc::default(),
        covers_dir: config.data_dir.join("covers"),
        thumb_warming: Arc::default(),
        database: database.clone(),
        database_path,
        library: Arc::new(RwLock::new(LibraryState::default())),
        metadata_overrides: Arc::new(MetadataOverrides::new(
            database.clone(),
            StoreShape::Document(METADATA_OVERRIDES_DOCUMENT),
            snapshot.metadata_overrides,
        )),
        jobs: Arc::new(RwLock::new(HashMap::new())),
        users: Arc::new(UserStore::new(
            database.clone(),
            StoreShape::Users,
            snapshot.users,
        )),
        sessions: Arc::new(SessionStore::new(
            database.clone(),
            StoreShape::Sessions,
            snapshot.sessions,
        )),
        activity: Arc::new(ActivityLog::new(
            database.clone(),
            StoreShape::Activity,
            snapshot.activity,
        )),
        reading_history: Arc::new(ReadingHistoryStore::new(
            database.clone(),
            StoreShape::PaddedDocument(READING_HISTORY_DOCUMENT),
            snapshot.reading_history,
        )),
        open_sessions: Arc::new(Mutex::new(OpenSessions::default())),
        shutdown,
        update_trial: Arc::new(UpdateTrial::from_env()),
        works: Arc::new(WorksStore::new(
            database.clone(),
            StoreShape::Document(WORKS_DOCUMENT),
            snapshot.works,
        )),
        libation_requests: Arc::new(LibationRequests::new(
            database.clone(),
            StoreShape::Document(LIBATION_REQUESTS_DOCUMENT),
            snapshot.libation_requests,
        )),
        libation_refreshes: Arc::new(LibationRefreshes::new(
            database.clone(),
            StoreShape::Document(LIBATION_REFRESHES_DOCUMENT),
            snapshot.libation_refreshes,
        )),
        libation_accounts: Arc::new(LibationAccounts::new(
            database.clone(),
            StoreShape::Document(LIBATION_ACCOUNTS_DOCUMENT),
            snapshot.libation_accounts,
        )),
        agent_tokens: Arc::new(AgentTokens::new(
            database.clone(),
            StoreShape::Document(AGENT_TOKENS_DOCUMENT),
            snapshot.agent_tokens,
        )),
        libation_login_sessions: Arc::new(Mutex::new(HashMap::new())),
        libation_status_accounts: Arc::new(RwLock::new(Vec::new())),
        libation_account_registration_lock: Arc::new(Mutex::new(())),
        rescan_lock: Arc::new(Mutex::new(())),
        libation_job_lock: Arc::new(Mutex::new(())),
        libation_refresh_reservation_lock: Arc::new(Mutex::new(())),
        faststart_lock: Arc::new(Mutex::new(())),
        login_attempts: Arc::new(Mutex::new(HashMap::new())),
        credential_issuance_lock: Arc::new(Mutex::new(())),
        password_request_slots: Arc::new(Semaphore::new(PASSWORD_REQUEST_CAPACITY)),
        password_task_slots: Arc::new(Semaphore::new(PASSWORD_TASK_CONCURRENCY)),
        download_task_slots: Arc::new(Semaphore::new(config.max_concurrent_book_downloads)),
        download_account_limit: config.max_concurrent_book_downloads.div_ceil(2),
        download_account_slots: Arc::new(Mutex::new(HashMap::new())),
        gift_sender_slots: Arc::new(Semaphore::new(config.max_concurrent_book_downloads)),
        catalogue_slots: CatalogueSlots::server(),
        catalogue_account_slots: Arc::new(Mutex::new(HashMap::new())),
        epub_entry_slots: Arc::new(Semaphore::new(EPUB_ENTRY_CONCURRENCY)),
        epub_entry_account_slots: Arc::new(Mutex::new(HashMap::new())),
        upload_lock: Arc::new(Mutex::new(())),
        libro: Arc::new(LibroImports::default()),
        relocation: Default::default(),
        backup_lock: Arc::new(Mutex::new(BackupLifecycle::default())),
    })
}
