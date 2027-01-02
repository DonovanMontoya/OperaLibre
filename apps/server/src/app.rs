//! The shared `AppState`, the application router, and the operational
//! endpoints that describe the server itself.

use crate::*;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) deployment_mode: DeploymentMode,
    pub(crate) csrf_allowed_origins: Arc<HashSet<String>>,
    pub(crate) setup_token: Arc<Mutex<Option<SetupToken>>>,
    pub(crate) max_upload_bytes: Option<u64>,
    pub(crate) max_book_download_bytes: Option<u64>,
    pub(crate) download_temp_dir: PathBuf,
    pub(crate) min_download_free_bytes: u64,
    /// Random identity of this installation, reported by the health route so
    /// apps can tell one server's addresses from another server's.
    pub(crate) server_id: Arc<str>,
    pub(crate) launcher_key: Arc<Ed25519SigningKey>,
    pub(crate) launcher_port: u16,
    pub(crate) library_root: PathBuf,
    pub(crate) library_identities_file: PathBuf,
    /// Saved playback positions. The only way to reach a listener's place.
    pub(crate) progress: Arc<ProgressStore>,
    /// Per-listener, per-book playback settings.
    pub(crate) book_settings: Arc<BookSettingsStore>,
    pub(crate) libation_accounts_root: PathBuf,
    pub(crate) libation_config: LibationConfig,
    pub(crate) alignment_config: AlignmentConfig,
    /// ffmpeg/ffprobe, when they were found. `None` disables faststart
    /// conversion and loudness analysis entirely.
    pub(crate) faststart_tools: Option<faststart::Tools>,
    /// Loudness measurements per book, from the background analysis.
    pub(crate) audio_analysis: Arc<AudioAnalysisStore>,
    pub(crate) update_manager: updates::UpdateManager,
    pub(crate) sync_dir: PathBuf,
    pub(crate) parsed_sync_maps: Arc<std::sync::Mutex<sync::ParsedMaps>>,
    pub(crate) sync_schedule_lock: Arc<Mutex<()>>,
    pub(crate) sync_report_backfill: Arc<sync_report::Backfill>,
    /// Where cover art extracted during the scan is kept.
    pub(crate) covers_dir: PathBuf,
    pub(crate) thumb_warming: Arc<covers::ThumbWarming>,
    /// Shared database handle whose state gate quiesces every writer during a
    /// destructive administrative restore.
    pub(crate) database: Database,
    /// Where the database lives, for the metrics route to size.
    pub(crate) database_path: PathBuf,
    pub(crate) library: Arc<RwLock<LibraryState>>,
    /// Administrator metadata edits, cached and mirrored to disk.
    pub(crate) metadata_overrides: Arc<MetadataOverrides>,
    pub(crate) jobs: Arc<RwLock<HashMap<String, JobStatus>>>,
    /// Accounts, cached in memory and mirrored to disk.
    pub(crate) users: Arc<UserStore>,
    /// Live sessions, cached in memory and mirrored to disk.
    pub(crate) sessions: Arc<SessionStore>,
    /// Daily listening totals, cached and mirrored to disk.
    pub(crate) activity: Arc<ActivityLog>,
    /// Durable, per-listener reading sessions and immutable completion events.
    pub(crate) reading_history: Arc<ReadingHistoryStore>,
    /// Coalesces the client's frequent playback checkpoints into substantive
    /// listening sessions before they are persisted.
    pub(crate) open_sessions: Arc<Mutex<OpenSessions>>,
    /// A server-owned stop request, used when an in-process update needs the
    /// same graceful drain path as a signal-driven shutdown. Late subscribers
    /// must see that draining has already started.
    pub(crate) shutdown: watch::Sender<bool>,
    /// Whether this start is an update the updater has not committed yet.
    pub(crate) update_trial: Arc<UpdateTrial>,
    /// The work identity index above individual audio-file editions.
    pub(crate) works: Arc<WorksStore>,
    pub(crate) libation_requests: Arc<LibationRequests>,
    pub(crate) libation_refreshes: Arc<LibationRefreshes>,
    pub(crate) libation_accounts: Arc<LibationAccounts>,
    /// Read-only credentials listeners have created for AI agents.
    pub(crate) agent_tokens: Arc<AgentTokens>,
    pub(crate) libation_login_sessions: Arc<Mutex<HashMap<String, PendingLibationLogin>>>,
    /// Last probed account rows, served while Libation is writing its profile.
    pub(crate) libation_status_accounts: Arc<RwLock<Vec<LibationAccount>>>,
    /// Makes account removal and accepted download/request registration atomic.
    pub(crate) libation_account_registration_lock: Arc<Mutex<()>>,
    /// Library scans read and replace one shared identity snapshot. Serialize
    /// them so overlapping imports, downloads, and manual rescans cannot
    /// publish stale state over a newer scan.
    pub(crate) rescan_lock: Arc<Mutex<()>>,
    /// Libation uses shared account and library files. Run its commands one at
    /// a time so a second title has a real queue state instead of racing the
    /// first download.
    pub(crate) libation_job_lock: Arc<Mutex<()>>,
    /// Serializes the brief quota-reservation and job-creation sequence for a
    /// manual Libation refresh. The queued job is visible before the next
    /// caller checks its quota, so duplicate clicks join it rather than spend
    /// or exhaust refresh slots.
    pub(crate) libation_refresh_reservation_lock: Arc<Mutex<()>>,
    /// Faststart conversion rewrites library files. One job at a time, so two
    /// admins cannot remux the same book from opposite ends.
    pub(crate) faststart_lock: Arc<Mutex<()>>,
    pub(crate) login_attempts: Arc<Mutex<HashMap<String, LoginThrottle>>>,
    /// Serializes credential issuance with password replacement and revocation.
    pub(crate) credential_issuance_lock: Arc<Mutex<()>>,
    pub(crate) password_task_slots: Arc<Semaphore>,
    pub(crate) password_request_slots: Arc<Semaphore>,
    pub(crate) download_task_slots: Arc<Semaphore>,
    pub(crate) download_account_limit: usize,
    pub(crate) download_account_slots: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    /// Waiting gift recipients must not occupy ordinary archive download slots.
    pub(crate) gift_sender_slots: Arc<Semaphore>,
    pub(crate) catalogue_slots: CatalogueSlots,
    pub(crate) catalogue_account_slots: Arc<Mutex<HashMap<String, CatalogueSlots>>>,
    pub(crate) epub_entry_slots: Arc<Semaphore>,
    pub(crate) epub_entry_account_slots: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    pub(crate) upload_lock: Arc<Mutex<()>>,
    pub(crate) libro: Arc<LibroImports>,
    /// Excludes backups and restores from the updater handoff through shutdown.
    pub(crate) relocation: Arc<library_migration::Relocation>,
    pub(crate) backup_lock: Arc<Mutex<BackupLifecycle>>,
}

/// Split out of `main` so integration tests can drive the real routing,
/// authentication, and middleware stack instead of calling handlers directly.
pub(crate) fn build_router(
    state: AppState,
    web_dist_dir: Option<&FsPath>,
    allowed_origins: &[String],
) -> anyhow::Result<Router> {
    let deployment_mode = state.deployment_mode;
    let state = library_migration::LiveServer::new(state);
    let public_routes = Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/setup", post(setup_admin))
        .route("/api/auth/login", post(login))
        .route(UPDATE_TRIAL_COMMIT_PATH, post(commit_update_trial))
        // Audiobookshelf clients validate the server before presenting their
        // login form, and ping it again when checking a saved connection.
        .route("/abs/status", get(abs_status))
        .route("/abs/ping", get(abs_ping))
        // Audiobookshelf-compatible sign-in. Mounted under /abs so it cannot
        // collide with the routes above; clients take a base URL with a path.
        .route("/abs/login", post(abs_login))
        // Catch-all so unknown API paths return a JSON 404 instead of
        // falling through to the SPA fallback (or the auth middleware).
        .route("/api/{*path}", any(api_not_found))
        // Bound unauthenticated request lifetimes even if password work or
        // persistence stalls. Admission separately bounds password workers
        // and reserves sign-in throttle counters before verification.
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(REQUEST_TIMEOUT_SECONDS),
        ))
        .layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES));

    #[cfg(test)]
    let public_share_routes = Router::new()
        .route("/api/shares/{token}/preview", get(share_preview))
        .route("/api/shares/{token}/download", get(share_download));
    #[cfg(not(test))]
    let public_share_routes = Router::new();

    let protected_routes = Router::new()
        .route("/api/auth/logout", post(logout))
        // Polled, and fetched on every book open: an unchanged body comes
        // back as an empty 304 (see `conditional_json`).
        .route(
            "/api/auth/me",
            get(me).layer(middleware::from_fn(conditional_json)),
        )
        .route(
            "/api/profile/stats",
            get(profile_stats).layer(middleware::from_fn(conditional_json)),
        )
        .route("/api/profile/wrapped", get(profile_wrapped))
        .route(
            "/api/library/migration",
            get(library_migration::status).post(library_migration::start),
        )
        .route(
            "/api/library/migration/validate",
            post(library_migration::validate),
        )
        .route("/api/metrics", get(metrics))
        // OPDS: the catalogue a third-party reader can browse. Authenticated
        // the same way everything else is, so a reader that only speaks HTTP
        // Basic cannot use it yet.
        .route("/api/opds", get(opds_root))
        .route("/api/opds/books", get(opds_books))
        // The Audiobookshelf-shaped surface those clients actually use.
        .route("/abs/logout", post(logout))
        .route("/abs/api/me", get(abs_me))
        .route("/abs/api/libraries", get(abs_libraries))
        .route(
            "/abs/api/libraries/{library_id}/items",
            get(abs_library_items),
        )
        .route(
            "/abs/api/libraries/{library_id}/filterdata",
            get(abs_filter_data),
        )
        .route("/abs/api/libraries/{library_id}/search", get(abs_search))
        .route(
            "/abs/api/libraries/{library_id}/collections",
            get(abs_collections),
        )
        .route("/abs/api/collections/{collection_id}", get(abs_collection))
        .route("/abs/api/authors/{author_id}", get(abs_author))
        .route("/abs/api/items/{item_id}", get(abs_library_item))
        .route("/abs/api/items/{item_id}/cover", get(abs_cover))
        // Some clients concatenate content URLs with the configured `/abs`
        // base while others resolve their leading slash from the origin. Keep
        // both forms on the same native, access-controlled media handlers.
        .route("/abs/api/books/{book_id}/cover", get(get_cover_art))
        .route(
            "/abs/api/books/{book_id}/tracks/{track_id}/stream",
            get(stream_track),
        )
        .route(
            "/abs/api/books/{book_id}/tracks/{track_id}/packet-stream",
            get(packet_stream_track),
        )
        .route(
            "/abs/api/items/{item_id}/play",
            post(abs_play).get(abs_play),
        )
        .route(
            "/abs/api/me/progress/{item_id}",
            get(abs_get_progress).patch(abs_update_progress),
        )
        .route("/api/profile/sessions", get(reading_log_sessions))
        .route("/api/profile/completions", get(reading_log_completions))
        .route("/api/works", get(list_works))
        .route("/api/works/link", post(link_work_edition))
        .route("/api/works/reject", post(reject_work_suggestion))
        .route("/api/update", get(update_status))
        .route(
            "/api/update/channel",
            get(update_channel_status).put(set_update_channel),
        )
        .route("/api/frontend-update", get(frontend_update_status))
        .route(
            "/api/experimental-features/readalong-sync",
            get(readalong_sync_addon_status).delete(remove_readalong_sync_addon),
        )
        .route(
            "/api/experimental-features/readalong-sync/enabled",
            put(set_readalong_sync_addon_enabled),
        )
        .route(
            "/api/experimental-features/readalong-sync/gpu",
            get(readalong_recognition_gpu_status).put(set_readalong_recognition_gpu),
        )
        .route(
            "/api/experimental-features/readalong-sync/quick",
            get(readalong_quick_alignment_status).put(set_readalong_quick_alignment),
        )
        .route(
            "/api/experimental-features/readalong-sync/cloud-recognition",
            get(crate::cloud_recognition::cloud_recognition_status)
                .put(crate::cloud_recognition::set_cloud_recognition)
                .delete(crate::cloud_recognition::remove_cloud_recognition),
        )
        .route(
            "/api/experimental-features/agent-access",
            get(agent_access_experiment),
        )
        .route(
            "/api/experimental-features/agent-access/enabled",
            put(set_agent_access_enabled),
        )
        .route("/api/users", get(list_users).post(create_user))
        .route("/api/users/{user_id}", delete(delete_user))
        .route("/api/users/{user_id}/password", post(change_password))
        .route("/api/users/{user_id}/book-access", put(update_book_access))
        .route("/api/users/{user_id}/role", put(update_user_role))
        .route(
            "/api/users/{user_id}/libation-access",
            put(update_libation_access),
        )
        .route(
            "/api/users/{user_id}/libation-approval",
            put(update_libation_approval),
        )
        .route("/api/me/progress-sharing", put(update_progress_sharing))
        .route("/api/me/avatar", put(update_avatar))
        .route(
            "/api/me/agent-tokens",
            get(list_agent_tokens).post(create_agent_token),
        )
        .route(
            "/api/me/agent-tokens/{token_id}",
            delete(revoke_agent_token),
        )
        .route("/api/activity/finishes", get(finish_feed_response))
        .route("/api/activity/finishes/seen", post(mark_finish_feed_seen))
        .route("/api/books", get(list_books))
        .route(
            "/api/library/faststart",
            get(faststart_status).post(start_faststart_conversion),
        )
        .route(
            "/api/libation/status",
            get(libation_status).layer(middleware::from_fn(conditional_json)),
        )
        .route("/api/libation/setup", get(libation_setup))
        .route(
            "/api/libation/accounts/{profile_id}/auto-import",
            put(set_libation_auto_import),
        )
        .route("/api/libro", get(libro_status).put(configure_libro))
        .route("/api/libro/scan", post(scan_libro))
        .route(
            "/api/me/libro",
            get(get_libro_account)
                .post(connect_libro_account)
                .patch(rename_libro_account)
                .delete(disconnect_libro_account),
        )
        .route("/api/me/libro/refresh", post(refresh_libro_account))
        .route(
            "/api/me/libro/books/{isbn}/import",
            post(import_libro_purchase),
        )
        .route(
            "/api/libation/accounts/login/start",
            post(start_libation_account_login),
        )
        .route(
            "/api/libation/accounts/login/{session_id}",
            delete(cancel_libation_account_login),
        )
        .route(
            "/api/libation/accounts/{profile_id}",
            put(update_libation_account).delete(delete_libation_account),
        )
        .route("/api/libation/access", get(get_libation_access))
        .route("/api/libation/requests", get(list_libation_requests))
        .route(
            "/api/libation/requests/{asin}",
            post(create_libation_download_request),
        )
        .route(
            "/api/libation/requests/{request_id}/decision",
            put(decide_libation_download_request),
        )
        .route("/api/libation/books", get(list_libation_books_response))
        .route(
            "/api/libation/covers/{picture_id}",
            get(get_libation_cover_art),
        )
        .route("/api/libation/sync", post(sync_libation_library))
        .route(
            "/api/libation/liberate-all",
            post(liberate_all_libation_books),
        )
        .route(
            "/api/libation/books/{asin}/liberate",
            post(liberate_libation_book),
        )
        .route(
            "/api/libation/accounts/{profile_id}/books/{asin}/liberate",
            post(liberate_profile_libation_book),
        )
        .route("/api/jobs", get(list_jobs_response))
        .route("/api/jobs/{job_id}", get(get_job_response))
        .route(
            "/api/sync-jobs/{job_id}",
            delete(remove_sync_job).patch(control_sync_job),
        )
        .route("/api/books/{book_id}", get(get_book))
        .route("/api/books/{book_id}/metadata", put(update_book_metadata))
        .route(
            "/api/books/{book_id}/cover",
            get(get_cover_art)
                .post(upload_cover)
                .delete(remove_cover_override)
                .layer(DefaultBodyLimit::max(MAX_COVER_UPLOAD_BYTES + 64 * 1024)),
        )
        .route("/api/books/{book_id}/readalong", get(get_reading_file))
        .route(
            "/api/books/{book_id}/companions/{companion_id}",
            get(get_companion_file),
        )
        .route(
            "/api/books/{book_id}/companions/{companion_id}/entries/{*entry}",
            get(get_epub_entry),
        )
        // A sync map names every sentence of the book, so a long title runs
        // to several megabytes of JSON that compresses five-to-one under the
        // outer compression layer while preserving range behavior on media.
        .route("/api/books/{book_id}/sync", get(get_sync_map))
        .route("/api/books/{book_id}/sync/index", get(get_sync_index))
        .route(
            "/api/books/{book_id}/sync/generate",
            post(generate_sync_map),
        )
        .route(
            "/api/books/{book_id}/sync/report",
            get(sync_report::get_sync_report),
        )
        .route(
            "/api/books/{book_id}/sync/language",
            put(sync_report::set_sync_language),
        )
        .route(
            "/api/alignment/status",
            get(alignment_status).layer(middleware::from_fn(conditional_json)),
        )
        .route("/api/sync-schedules", get(sync_schedule::list))
        .route(
            "/api/sync-sweep",
            get(sync_schedule::sweep).put(sync_schedule::set_sweep),
        )
        .route("/api/sync-sweep/run", post(sync_schedule::run_sweep_now))
        .route(
            "/api/sync-schedules/{book_id}",
            put(sync_schedule::schedule).delete(sync_schedule::cancel),
        )
        .route(
            "/api/books/{book_id}/progress",
            get(get_progress)
                .put(update_progress)
                .layer(middleware::from_fn(conditional_json)),
        )
        .route("/api/books/{book_id}/progress/resend", put(resend_progress))
        .route(
            "/api/books/{book_id}/completion",
            put(update_book_completion),
        )
        .route("/api/books/{book_id}/volume", put(update_book_volume))
        .route(
            "/api/books/{book_id}/rating",
            get(get_book_rating)
                .put(put_book_rating)
                .layer(middleware::from_fn(conditional_json)),
        )
        .route("/api/me/listening-events", post(post_listening_event))
        .route(
            "/api/books/{book_id}/clips",
            get(list_clips)
                .post(create_clip)
                .layer(middleware::from_fn(conditional_json)),
        )
        .route(
            "/api/books/{book_id}/clips/{clip_id}",
            put(update_clip).delete(delete_clip),
        )
        .route(
            "/api/books/{book_id}/clips/{clip_id}/audio",
            get(clip_audio),
        )
        .route(
            "/api/books/{book_id}/highlights",
            get(list_highlights).layer(middleware::from_fn(conditional_json)),
        )
        .route(
            "/api/books/{book_id}/highlights/{highlight_id}",
            put(put_highlight).delete(delete_highlight),
        )
        .route(
            "/api/books/{book_id}/auto-volume",
            put(update_book_auto_volume),
        )
        .route(
            "/api/books/{book_id}/tracks/{track_id}/stream",
            get(stream_track),
        )
        .route(
            "/api/books/{book_id}/tracks/{track_id}/packet-stream",
            get(packet_stream_track),
        )
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(REQUEST_TIMEOUT_SECONDS),
        ))
        .layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    // Routes that are expected to take a long time, and so are not given the
    // request timeout above.
    //
    // An upload is bounded by `max_upload_bytes` while it streams, and a
    // read-along export builds its archive before the response begins --
    // minutes, for a large book. A timeout here would cut off exactly the transfers that most
    // need to finish, and neither route can hang without an operation behind
    // it hanging first.
    //
    // A rescan walks and fingerprints the whole library synchronously, and
    // completing a Libation sign-in waits up to 90 seconds on the browser flow
    // before running its own scan -- either can legitimately outlast the
    // timeout. The sign-in completion also removes its pending session before
    // waiting, so a 408 here would leave the client unable to retry and the
    // account stuck in `signing_in`.
    //
    // Installing an update downloads the release asset -- allowed ten minutes
    // on its own -- before extracting and installing it, so the request
    // timeout would abandon an install that is still making progress.
    let long_running_routes = Router::new()
        .route(
            "/api/admin/backup",
            get(export_server_backup)
                .post(import_server_backup)
                .layer(DefaultBodyLimit::max(MAX_BACKUP_BODY_BYTES)),
        )
        .route(
            "/api/library/upload",
            post(upload_audiobook).layer(DefaultBodyLimit::disable()),
        )
        .route(
            "/api/books/{book_id}/ebook",
            post(upload_ebook).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/library/rescan", post(rescan))
        .route("/api/update/install", post(install_update))
        .route(
            "/api/frontend-update/install",
            post(install_frontend_update),
        )
        .route(
            "/api/experimental-features/readalong-sync/install",
            post(install_readalong_sync_addon),
        )
        .route(
            "/api/libation/accounts/login/{session_id}/complete",
            post(complete_libation_account_login),
        )
        .route(
            "/api/books/{book_id}/download",
            get(download_book).delete(delete_downloaded_book),
        )
        .route(
            "/api/books/{book_id}/readalong.epub",
            get(readalong_export::download),
        )
        .route("/abs/api/items/{item_id}/download", get(download_book))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    // Agent tokens reach this alone, and session tokens never do: the two
    // middlewares only recognize their own credentials.
    let agent_routes = Router::new()
        .route("/api/agent/mcp", post(mcp_endpoint))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(REQUEST_TIMEOUT_SECONDS),
        ))
        .layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES))
        // A route layer, so unmatched paths keep the 404 the other routers give
        // instead of meeting a credential check they were never meant for.
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            agent_auth_middleware,
        ));

    let origins = OFFICIAL_APP_ORIGINS
        .iter()
        .copied()
        .chain(allowed_origins.iter().map(String::as_str))
        .map(|origin| {
            origin.parse::<HeaderValue>().map_err(|error| {
                anyhow::anyhow!("Invalid allowed_origins entry `{origin}`: {error}")
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    tracing::info!(
        configured_origins = ?allowed_origins,
        "CORS restricted to official app and configured origins"
    );
    let cors = CorsLayer::new().allow_origin(AllowOrigin::list(origins));

    // The book gifts experiment. Its switch is always reachable; everything
    // else answers 404 until the owner turns it on.
    let gift_routes = Router::new()
        .route(
            "/api/books/{book_id}/gift-inventory",
            get(crate::share::gift_inventory),
        )
        .route(
            "/api/shares/selected",
            post(crate::share_setup::create_configured_share),
        )
        .route(
            "/api/shares/sent/{id}",
            delete(crate::share::revoke_pending_gift),
        )
        .route(
            "/api/admin/shares/config",
            get(crate::share_setup::get_configuration)
                .put(crate::share_setup::put_configuration)
                .delete(crate::share_setup::delete_configuration),
        )
        .route(
            "/api/admin/shares/config/cloudflare",
            post(crate::share_setup::install_cloudflare_broker),
        )
        .route(
            "/api/admin/shares/config/check",
            post(crate::share_setup::check_configuration),
        )
        .route(
            "/api/admin/shares/config/cleanup",
            post(crate::share_setup::retry_configured_cleanup),
        )
        .route(
            "/api/admin/shares/config/recover",
            post(crate::share_setup::recover_configured_senders),
        )
        .route(
            "/api/admin/shares/config/abandon",
            post(crate::share_setup::abandon_configured_senders),
        )
        .route("/api/shares/{token}", delete(crate::share::revoke_share));
    // The earlier direct-download prototype, and cleanup against a broker
    // named in the request, stay out of released servers.
    #[cfg(test)]
    let gift_routes = gift_routes.route("/api/shares", post(create_share)).route(
        "/api/admin/shares/revocations/retry",
        post(retry_owner_broker_revocations),
    );
    let protected_share_routes = gift_routes
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::share_setup::require_experiment,
        ))
        .route(
            "/api/experimental-features/book-gifts",
            get(crate::share_setup::book_gifts_experiment),
        )
        .route(
            "/api/experimental-features/book-gifts/enabled",
            put(crate::share_setup::set_book_gifts_enabled),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    // The chapter notes experiment, gated like book gifts.
    let chapter_notes_routes = Router::new()
        .route(
            "/api/books/{book_id}/chapter-notes",
            get(crate::chapter_notes::get_book_chapter_notes)
                .post(crate::chapter_notes::generate_book_chapter_notes)
                .delete(crate::chapter_notes::delete_book_chapter_notes)
                .layer(middleware::from_fn(conditional_json)),
        )
        .route(
            "/api/books/{book_id}/chapter-notes/{mode}",
            post(crate::chapter_notes::generate_with_mode),
        )
        .route(
            "/api/experimental-features/chapter-notes/provider",
            put(crate::chapter_notes::set_chapter_notes_provider)
                .delete(crate::chapter_notes::remove_chapter_notes_provider),
        )
        .route(
            "/api/experimental-features/chapter-notes/books",
            get(chapter_notes::overview::get).layer(middleware::from_fn(conditional_json)),
        )
        .route(
            "/api/experimental-features/chapter-notes/schedule",
            get(chapter_notes::schedule::get).put(chapter_notes::schedule::set),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::chapter_notes::require_experiment,
        ))
        .route(
            "/api/experimental-features/chapter-notes",
            get(crate::chapter_notes::chapter_notes_experiment),
        )
        .route(
            "/api/experimental-features/chapter-notes/enabled",
            put(crate::chapter_notes::set_chapter_notes_enabled),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    // Added before the web app's static files, which stay open during an
    // update trial so a reloaded page can load and wait for the API.
    let mut app = public_routes
        .merge(public_share_routes)
        .merge(protected_share_routes)
        .merge(chapter_notes_routes)
        .merge(protected_routes)
        .merge(long_running_routes)
        .merge(agent_routes)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            update_trial_gate,
        ));
    if let Some(dist_dir) = web_dist_dir {
        if dist_dir.join("index.html").is_file() {
            tracing::info!("serving web app from {}", dist_dir.display());
            // The web build writes Brotli and gzip siblings of its text
            // files, so a supporting client gets those bytes without the
            // compression layer redoing the work on every request. Files
            // without a sibling, and dist folders from builds that write
            // none, are served plain and compressed on the fly as before;
            // the layer leaves anything that already has a Content-Encoding
            // alone. The updater swaps in a whole new folder, so its siblings
            // always match their files; copying a build over an older one by
            // hand can leave a stale sibling behind.
            let static_service = ServeDir::new(dist_dir)
                .precompressed_br()
                .precompressed_gzip()
                .fallback(
                    ServeFile::new(dist_dir.join("index.html"))
                        .precompressed_br()
                        .precompressed_gzip(),
                );
            // Hashed chunks get no SPA fallback: a tab left open across a
            // frontend update must see a missing lazy chunk fail, not receive
            // the app shell as JavaScript.
            let assets = ServeDir::new(dist_dir.join("assets"))
                .precompressed_br()
                .precompressed_gzip();
            let static_router = Router::new()
                .nest_service("/assets", assets)
                .fallback_service(static_service)
                .layer(middleware::from_fn(static_cache_headers));
            app = app.fallback_service(static_router);
        } else {
            tracing::warn!(
                "web_dist_dir {} has no index.html; static file serving disabled",
                dist_dir.display()
            );
        }
    }
    // Compress JSON APIs, sync maps, OPDS XML feeds, EPUB/text companions, and
    // static web assets (JS/CSS/HTML/SVG) with Brotli, Zstd, or gzip. Media is
    // left alone: audio, raster images, WOFF fonts, and archives are already
    // compressed, and range responses rely on an exact `Content-Length`, which
    // an encoding layer would strip.
    let compression_predicate = DefaultPredicate::new().and(
        |status: StatusCode,
         _: axum::http::Version,
         headers: &HeaderMap,
         _: &axum::http::Extensions| {
            status != StatusCode::PARTIAL_CONTENT
                && headers
                    .get(axum::http::header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(is_compressible_content_type)
        },
    );

    Ok(app
        .layer(CompressionLayer::new().compress_when(compression_predicate))
        .layer(
            cors.allow_methods(AllowMethods::mirror_request())
                .allow_headers(AllowHeaders::mirror_request())
                // Browser clients need to read these to walk a paged listing,
                // issue conditional requests, and tell a startup-scan 503
                // (which carries Retry-After) from a proxy's; none is
                // CORS-safelisted.
                .expose_headers([
                    axum::http::header::ETAG,
                    axum::http::header::RETRY_AFTER,
                    axum::http::HeaderName::from_static("x-next-cursor"),
                    axum::http::HeaderName::from_static(LIBATION_STALE_HEADER),
                ])
                .allow_credentials(true)
                // The phone apps are cross-origin and send Authorization, so
                // without this every API call repeats its preflight after the
                // browser's five-second default. WebKit caps the value at 600.
                .max_age(Duration::from_secs(600)),
        )
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<Body>| {
                // Never record the query string: media credentials are
                // deliberately carried in URLs for native media elements.
                tracing::info_span!(
                    "http_request",
                    method = %request.method(),
                    path = %request.uri().path(),
                )
            }),
        )
        .layer(middleware::from_fn_with_state(
            deployment_mode,
            security_headers,
        ))
        .with_state(state))
}

pub(crate) fn is_compressible_content_type(content_type: &str) -> bool {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        mime.as_str(),
        "application/json"
            | "application/javascript"
            | "application/xml"
            | "application/xhtml+xml"
            | "application/atom+xml"
            | "application/manifest+json"
            | "application/wasm"
            | "image/svg+xml"
            // Uncompressed font formats, such as fonts embedded in EPUBs.
            // WOFF and WOFF2 are already compressed, so they stay out.
            | "font/ttf"
            | "font/otf"
    ) || mime.starts_with("text/")
        || mime.ends_with("+json")
        || mime.ends_with("+xml")
}

async fn static_cache_headers(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    // The compressed siblings are only ever a representation of the file
    // they sit next to. Fetched by name they would arrive as opaque bytes
    // with no Content-Encoding, so they are not addressable.
    // Checked as ServeDir will resolve it: decoded, and without regard to
    // case, which a case-insensitive volume ignores.
    let resolved = percent_encoding::percent_decode_str(&path)
        .decode_utf8_lossy()
        .to_ascii_lowercase();
    let is_sibling = resolved.ends_with(".br") || resolved.ends_with(".gz");
    let mut response = if is_sibling {
        StatusCode::NOT_FOUND.into_response()
    } else {
        next.run(request).await
    };
    if response.headers().contains_key(CACHE_CONTROL) {
        return response;
    }
    let is_immutable_asset = path.starts_with("/assets/");
    // A 404 is heuristically cacheable, and the chunk may be about to appear
    // once the frontend update finishes installing.
    if is_immutable_asset && response.status() == StatusCode::NOT_FOUND {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    }
    if response.status() != StatusCode::OK {
        return response;
    }
    // Vite content-hashes everything under /assets/, so those URLs never change.
    // Fonts in /fonts/ keep fixed names, so a replaced font must be picked up
    // within a week rather than stay cached for a year.
    let is_font = path.starts_with("/fonts/");
    let is_html = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/html"))
        });
    if is_immutable_asset && !is_html {
        response.headers_mut().insert(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    } else if is_font && !is_html {
        response.headers_mut().insert(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=604800"),
        );
    } else {
        // HTML and the other unhashed files (fonts.css, the appearance boot
        // script, the manifest, icons) keep fixed names, so heuristic caching
        // could run a stale boot script after an update. ServeDir's
        // Last-Modified keeps the revalidation cheap.
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    response
}

pub(crate) async fn api_not_found() -> ApiError {
    ApiError::not_found("Unknown API route")
}

pub(crate) async fn security_headers(
    State(deployment_mode): State<DeploymentMode>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // HSTS is only meaningful behind the TLS proxy. A LAN listener is plain
    // HTTP by design, and pinning it would strand every browser that had
    // seen the header on a hostname it can no longer reach over HTTPS. The
    // policy covers this host alone: what else lives under the domain is not
    // this server's to decide.
    if deployment_mode == DeploymentMode::Proxy
        && !headers.contains_key("strict-transport-security")
    {
        headers.insert(
            "strict-transport-security",
            HeaderValue::from_static("max-age=63072000"),
        );
    }
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "SAMEORIGIN"),
        ("referrer-policy", "no-referrer"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
        ),
    ] {
        if !headers.contains_key(name) {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    if !headers.contains_key("content-security-policy") {
        headers.insert(
            "content-security-policy",
            HeaderValue::from_static(
                "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' data: blob: https:; media-src 'self' data: blob: http: https:; connect-src 'self' http: https:; frame-src 'self' data: blob:; worker-src 'self' blob:; form-action 'self'",
            ),
        );
    }
    response
}

/// Liveness, plus whether the catalogue is still being built: the listener
/// is up before the first scan finishes, and a scan may be running at any
/// time after that. `serverId` lets an app notice that a saved address
/// reaches some other server before it treats the two as one library.
pub(crate) async fn health(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Json<launcher_health::Health> {
    let library = state.library.read().await;
    let startup_scan_pending = library.startup_scan_pending;
    let catalogue_ready = library.catalogue_ready;
    let catalogue_error = library.catalogue_error;
    drop(library);
    // The lock is held for exactly the length of a scan, so failing to take
    // it is the signal; the guard is released again at once.
    let scan_running = state.rescan_lock.try_lock().is_err();
    let mut health = launcher_health::Health {
        ok: true,
        server_id: state.server_id.to_string(),
        scanning: startup_scan_pending || scan_running,
        ready: catalogue_ready,
        catalogue_error,
        launcher_proof: None,
    };
    if peer.ip().to_canonical().is_loopback()
        && let Some(challenge) = headers
            .get(launcher_health::CHALLENGE)
            .and_then(|h| h.to_str().ok())
        && challenge.len() == 64
        && challenge.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        let message = health.message(
            challenge,
            std::process::id(),
            state.launcher_port,
            peer.port(),
        );
        health.launcher_proof = Some(state.launcher_key.sign(message.as_bytes()).to_vec());
    }
    Json(health)
}

#[derive(Deserialize)]
pub(crate) struct UpdateStatusQuery {
    #[serde(default)]
    pub(crate) refresh: bool,
    #[serde(default, rename = "currentVersion")]
    pub(crate) current_version: Option<String>,
}

pub(crate) async fn update_status(
    State(state): State<AppState>,
    _: AdminUser,
    Query(query): Query<UpdateStatusQuery>,
) -> Result<Json<updates::UpdateStatus>, ApiError> {
    state
        .update_manager
        .check(query.refresh)
        .await
        .map(Json)
        .map_err(|error| ApiError::bad_gateway(format!("Could not check for updates: {error}")))
}

pub(crate) async fn update_channel_status(
    State(state): State<AppState>,
    _: AdminUser,
) -> Result<Json<updates::ChannelStatus>, ApiError> {
    let channel = state
        .update_manager
        .channel()
        .await
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(Json(updates::ChannelStatus {
        channel,
        current_version: updates::current_version(),
    }))
}

pub(crate) async fn set_update_channel(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(settings): Json<updates::ChannelSettings>,
) -> Result<Json<updates::ChannelSettings>, ApiError> {
    state
        .update_manager
        .set_channel(settings.channel)
        .await
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(Json(settings))
}

pub(crate) async fn install_update(
    // Read through `.0` rather than a `State(state)` pattern: CodeQL's Axum
    // model treats handler arguments as request input and only stops at the
    // field read, so the pattern reported the startup data directory as
    // user-controlled (github/codeql#22466).
    state: State<AppState>,
    _: OwnerUser,
    request: Option<Json<updates::UpdateInstallRequest>>,
) -> Result<Json<updates::UpdateInstallStarted>, ApiError> {
    let state = state.0;
    let started = prepare_update_handoff(&state.backup_lock, async {
        state
            .update_manager
            .install(
                request.map(|Json(request)| request).unwrap_or_default(),
                &state,
            )
            .await
            .map_err(|error| {
                ApiError::bad_request(format!("Could not install the update: {error}"))
            })
    })
    .await?;
    // The updater waits for this process, so let `main` own the exit. That
    // runs the reading-session drain after this response has been accepted.
    state.shutdown.send_replace(true);
    Ok(Json(started))
}

async fn prepare_update_handoff(
    backup_lock: &Mutex<BackupLifecycle>,
    install: impl std::future::Future<Output = Result<updates::UpdateInstallStarted, ApiError>>,
) -> Result<updates::UpdateInstallStarted, ApiError> {
    let mut backup = backup_lock.try_lock().map_err(|_| {
        ApiError::conflict(
            "A backup or restore is in progress. Wait for it to finish before updating.",
        )
    })?;
    backup.ensure_available()?;
    // Hold exclusion throughout preparation, before the updater is launched.
    // Failed or cancelled preparations release it; a successful launch prevents
    // queued/new backups from starting during the bounded shutdown drain.
    let started = install.await?;
    backup.update_started = true;
    Ok(started)
}

pub(crate) async fn frontend_update_status(
    State(state): State<AppState>,
    _: AdminUser,
    Query(query): Query<UpdateStatusQuery>,
) -> Result<Json<updates::FrontendUpdateStatus>, ApiError> {
    state
        .update_manager
        .check_frontend(query.refresh, query.current_version.as_deref())
        .await
        .map(Json)
        .map_err(|error| {
            ApiError::bad_gateway(format!("Could not check for frontend updates: {error}"))
        })
}

pub(crate) async fn install_frontend_update(
    State(state): State<AppState>,
    _: OwnerUser,
) -> Result<Json<updates::UpdateInstallStarted>, ApiError> {
    state
        .update_manager
        .install_frontend()
        .await
        .map(Json)
        .map_err(|error| {
            ApiError::bad_request(format!("Could not install the frontend update: {error}"))
        })
}

pub(crate) async fn readalong_sync_addon_status(
    State(state): State<AppState>,
    _: AdminUser,
    Query(query): Query<UpdateStatusQuery>,
) -> Result<Json<updates::SyncAddonStatus>, ApiError> {
    state
        .update_manager
        .check_sync_addon(query.refresh, &state.alignment_config)
        .await
        .map(Json)
        .map_err(|error| ApiError::bad_gateway(format!("Could not check the sync add-on: {error}")))
}

pub(crate) async fn install_readalong_sync_addon(
    State(state): State<AppState>,
    _: OwnerUser,
) -> Result<Json<updates::SyncAddonStatus>, ApiError> {
    state
        .update_manager
        .install_sync_addon()
        .await
        .map(Json)
        .map_err(|error| {
            ApiError::bad_request(format!("Could not install the sync add-on: {error}"))
        })
}

#[derive(Deserialize)]
pub(crate) struct ExperimentalFeatureEnabled {
    pub(crate) enabled: bool,
}

pub(crate) async fn set_readalong_sync_addon_enabled(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(input): Json<ExperimentalFeatureEnabled>,
) -> Result<Json<updates::SyncAddonStatus>, ApiError> {
    state
        .update_manager
        .set_sync_addon_enabled(input.enabled, &state.alignment_config)
        .await
        .map(Json)
        .map_err(|error| {
            ApiError::bad_request(format!("Could not change the sync add-on: {error}"))
        })
}

pub(crate) async fn readalong_recognition_gpu_status(
    State(state): State<AppState>,
    _: AdminUser,
) -> Json<updates::RecognitionGpuStatus> {
    Json(
        state
            .update_manager
            .recognition_gpu_status(&state.alignment_config)
            .await,
    )
}

pub(crate) async fn set_readalong_recognition_gpu(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(input): Json<ExperimentalFeatureEnabled>,
) -> Result<Json<updates::RecognitionGpuStatus>, ApiError> {
    state
        .update_manager
        .set_recognition_gpu(input.enabled, &state.alignment_config)
        .await
        .map(Json)
        .map_err(|error| ApiError::bad_request(error.to_string()))
}

pub(crate) async fn readalong_quick_alignment_status(
    State(state): State<AppState>,
    _: AdminUser,
) -> Json<updates::QuickAlignmentStatus> {
    Json(
        state
            .update_manager
            .quick_alignment_status(&state.alignment_config)
            .await,
    )
}

pub(crate) async fn set_readalong_quick_alignment(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(input): Json<ExperimentalFeatureEnabled>,
) -> Result<Json<updates::QuickAlignmentStatus>, ApiError> {
    state
        .update_manager
        .set_quick_alignment(input.enabled, &state.alignment_config)
        .await
        .map(Json)
        .map_err(|error| ApiError::bad_request(error.to_string()))
}

pub(crate) async fn remove_readalong_sync_addon(
    State(state): State<AppState>,
    _: OwnerUser,
) -> Result<Json<updates::SyncAddonStatus>, ApiError> {
    let has_active_sync = state.jobs.read().await.values().any(|job| {
        job.kind == SYNC_GENERATE_JOB_KIND && matches!(job.status.as_str(), "queued" | "running")
    });
    if has_active_sync {
        return Err(ApiError::conflict(
            "A follow-along sync job is running. Wait for it to finish before removing the add-on.",
        ));
    }
    state
        .update_manager
        .remove_sync_addon()
        .await
        .map(Json)
        .map_err(|error| {
            ApiError::bad_request(format!("Could not remove the sync add-on: {error}"))
        })
}

/// How long a request may take before it is abandoned.
///
/// Generous on purpose. Starting a Libation sign-in waits on an external
/// browser flow for half a minute by design, so this is not a latency budget —
/// it is the point past which a handler is assumed to be stuck.
pub(crate) const REQUEST_TIMEOUT_SECONDS: u64 = 90;

/// The largest JSON body any route accepts. Uploads opt out; nothing else here
/// takes more than a small object.
pub(crate) const MAX_JSON_BODY_BYTES: usize = 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerMetrics {
    version: String,
    deployment_mode: String,
    books: usize,
    tracks: usize,
    users: usize,
    active_sessions: usize,
    /// Listeners whose position moved in the last five minutes: how many
    /// people are actually listening right now.
    listening_now: usize,
    running_jobs: usize,
    database_bytes: u64,
    covers_bytes: u64,
    library_root: String,
}

/// Owner-only operational numbers, as plain JSON.
///
/// Deliberately not a Prometheus exposition: nothing here scrapes it yet, and
/// a JSON object is what the Administration screen and a curious owner with
/// `curl` can both read.
pub(crate) async fn metrics(
    State(state): State<AppState>,
    _: OwnerUser,
) -> Result<Json<ServerMetrics>, ApiError> {
    let (books, tracks) = {
        let library = state.library.read().await;
        (
            library.books.len(),
            library.books.iter().map(|book| book.tracks.len()).sum(),
        )
    };
    let now_seconds = unix_now_seconds();
    let active_sessions = state
        .sessions
        .read()
        .await
        .values()
        .filter(|session| !session.is_expired(now_seconds))
        .count();
    let running_jobs = state
        .jobs
        .read()
        .await
        .values()
        .filter(|job| is_active_job(job))
        .count();
    let listening_now = state
        .progress
        .listener_ids_active_within(5 * 60 * 1_000)
        .await?
        .len();
    // Sizing the database and the cover directory is synchronous disk work,
    // and the covers directory holds one file per book.
    let database_path = state.database_path.clone();
    let covers_dir = state.covers_dir.clone();
    let (database_bytes, covers_bytes) = tokio::task::spawn_blocking(move || {
        (database_bytes(&database_path), directory_size(&covers_dir))
    })
    .await
    .map_err(|error| ApiError::internal(format!("Could not size server storage: {error}")))?;

    Ok(Json(ServerMetrics {
        version: updates::current_version(),
        deployment_mode: state.deployment_mode.as_str().to_string(),
        books,
        tracks,
        users: state.users.read().await.users.len(),
        active_sessions,
        listening_now,
        running_jobs,
        database_bytes,
        covers_bytes,
        library_root: state.library_root.display().to_string(),
    }))
}

/// The database file's size, plus its write-ahead log if it has one.
fn database_bytes(path: &FsPath) -> u64 {
    sqlite_related_paths(path)
        .filter_map(|candidate| std::fs::metadata(candidate).ok())
        .map(|metadata| metadata.len())
        .sum()
}

fn directory_size(path: &FsPath) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum()
}

#[cfg(test)]
mod compression_tests {
    use super::is_compressible_content_type;

    #[test]
    fn uncompressed_fonts_are_compressible_but_woff_is_not() {
        assert!(is_compressible_content_type("font/ttf"));
        assert!(is_compressible_content_type("font/otf"));
        assert!(!is_compressible_content_type("font/woff"));
        assert!(!is_compressible_content_type("font/woff2"));
    }
}

#[cfg(test)]
mod update_handoff_tests {
    use super::*;

    #[tokio::test]
    async fn active_restore_refuses_update_before_launching_the_updater() {
        let lock = Mutex::new(BackupLifecycle::default());
        let _restore = lock.lock().await;
        let error = prepare_update_handoff(&lock, async {
            panic!("must not start the updater while a restore owns the lock")
        })
        .await
        .unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn failed_or_cancelled_update_preparation_allows_backups_again() {
        let lock = Arc::new(Mutex::new(BackupLifecycle::default()));
        assert!(
            prepare_update_handoff(&lock, async {
                Err(ApiError::bad_request("package preparation failed"))
            })
            .await
            .is_err()
        );
        assert!(lock.lock().await.ensure_available().is_ok());

        let (entered, preparing) = tokio::sync::oneshot::channel();
        let task_lock = lock.clone();
        let task = tokio::spawn(async move {
            prepare_update_handoff(&task_lock, async {
                entered.send(()).unwrap();
                std::future::pending().await
            })
            .await
        });
        preparing.await.unwrap();
        assert!(lock.try_lock().is_err());
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(lock.lock().await.ensure_available().is_ok());
    }

    #[tokio::test]
    async fn successful_update_rejects_backups_waiting_during_preparation() {
        let lock = Arc::new(Mutex::new(BackupLifecycle::default()));
        let (entered, preparing) = tokio::sync::oneshot::channel();
        let (launch, ready_to_launch) = tokio::sync::oneshot::channel();
        let task_lock = lock.clone();
        let task = tokio::spawn(async move {
            prepare_update_handoff(&task_lock, async {
                entered.send(()).unwrap();
                ready_to_launch.await.unwrap();
                Ok(updates::UpdateInstallStarted {
                    version: "1.2.3".into(),
                    restarting: true,
                })
            })
            .await
        });
        preparing.await.unwrap();
        let backup = lock.lock();
        tokio::pin!(backup);
        tokio::select! {
            biased;
            _ = &mut backup => panic!("backup acquired exclusion during preparation"),
            _ = std::future::ready(()) => {}
        }
        launch.send(()).unwrap();
        assert!(task.await.unwrap().unwrap().restarting);
        let error = backup.await.ensure_available().unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
        // Shutdown can acquire the lock immediately; no restore is active.
        assert!(lock.try_lock().is_ok());
    }
}
