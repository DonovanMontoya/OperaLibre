use crate::*;

pub(crate) fn test_config(root: &FsPath) -> ServerConfig {
    let data_dir = root.join("data");
    ServerConfig {
        deployment_mode: DeploymentMode::Local,
        setup_token_required: false,
        host: std::net::Ipv4Addr::LOCALHOST.into(),
        port: 4000,
        max_upload_bytes: Some(DEFAULT_MAX_UPLOAD_GIB * GIBIBYTE_BYTES),
        max_book_download_bytes: Some(DEFAULT_MAX_BOOK_DOWNLOAD_GIB * GIBIBYTE_BYTES),
        max_concurrent_book_downloads: DEFAULT_MAX_CONCURRENT_BOOK_DOWNLOADS,
        download_temp_dir: data_dir.join("download-temp"),
        min_download_free_bytes: DEFAULT_MIN_DOWNLOAD_FREE_GIB * GIBIBYTE_BYTES,
        library_root: root.join("library"),
        data_dir: data_dir.clone(),
        progress_file: data_dir.join("progress.json"),
        users_file: data_dir.join("users.json"),
        sessions_file: data_dir.join("sessions.json"),
        activity_file: data_dir.join("activity.json"),
        metadata_overrides_file: data_dir.join("metadata-overrides.json"),
        libation_requests_file: data_dir.join("libation-requests.json"),
        libation_cli_path: None,
        libation_files_dir: None,
        libation_auto_refresh_hours: 0,
        libation_reader_refreshes_per_hour: DEFAULT_LIBATION_READER_REFRESHES_PER_HOUR,
        alignment_cli_path: None,
        ffmpeg_path: None,
        ffprobe_path: None,
        allowed_origins: Vec::new(),
        web_dist_dir: None,
    }
}

pub(crate) fn test_app_state(config: &ServerConfig, server_id: String) -> AppState {
    let database_path = config.data_dir.join("operalibre.db");
    let database = Database::open(&database_path).unwrap();
    let mut state = build_app_state(
        config,
        database,
        database_path,
        CachedSnapshot::default(),
        None,
        config.data_dir.join("libation-accounts"),
        server_id,
    )
    .unwrap();
    // Fixtures use only explicitly configured executables, regardless of the host's PATH.
    state.libation_config.cli_path = config.libation_cli_path.clone();
    state.alignment_config = AlignmentConfig::Managed;
    state.faststart_tools = None;
    state.update_trial = Arc::new(UpdateTrial::none());
    state
}
