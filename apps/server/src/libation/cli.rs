use super::*;

#[derive(Debug, Clone)]
pub(crate) struct LibationConfig {
    pub(crate) cli_path: Option<PathBuf>,
    pub(crate) libation_files_dir: Option<PathBuf>,
    pub(crate) library_root: PathBuf,
    pub(crate) auto_refresh_hours: Option<u64>,
    pub(crate) reader_refreshes_per_hour: u64,
}

impl LibationConfig {
    pub(crate) fn from_server_config(config: &ServerConfig) -> Self {
        let cli_path = config
            .libation_cli_path
            .clone()
            .filter(|path| path.is_file())
            .or_else(find_libation_cli_on_path);
        let libation_files_dir = config.libation_files_dir.clone();

        Self {
            cli_path,
            libation_files_dir,
            library_root: config.library_root.clone(),
            auto_refresh_hours: (config.libation_auto_refresh_hours > 0)
                .then_some(config.libation_auto_refresh_hours),
            reader_refreshes_per_hour: config.libation_reader_refreshes_per_hour,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.cli_path.is_some()
    }

    pub(crate) fn with_files_dir(&self, libation_files_dir: PathBuf) -> Self {
        Self {
            cli_path: self.cli_path.clone(),
            libation_files_dir: Some(libation_files_dir),
            library_root: self.library_root.clone(),
            auto_refresh_hours: self.auto_refresh_hours,
            reader_refreshes_per_hour: self.reader_refreshes_per_hour,
        }
    }

    pub(crate) fn command_args(&self, args: Vec<String>) -> Vec<String> {
        let mut command_args = args;
        if let Some(libation_files_dir) = &self.libation_files_dir {
            command_args.push("--libationFiles".to_string());
            command_args.push(libation_files_dir.to_string_lossy().to_string());
        }
        command_args
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LibationProfile {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) account_id: Option<String>,
    pub(crate) managed: bool,
    pub(crate) config: LibationConfig,
}

pub(crate) fn managed_libation_profile(
    state: &AppState,
    account: &ManagedLibationAccount,
) -> LibationProfile {
    LibationProfile {
        id: account.id.clone(),
        name: account.label.clone(),
        account_id: Some(account.account_id.clone()),
        managed: true,
        config: state
            .libation_config
            .with_files_dir(state.libation_accounts_root.join(&account.id)),
    }
}

pub(crate) async fn all_libation_profiles(state: &AppState) -> Vec<LibationProfile> {
    let accounts = state.libation_accounts.read().await;
    let mut profiles = accounts
        .accounts
        .iter()
        .map(|account| managed_libation_profile(state, account))
        .collect::<Vec<_>>();
    if state.libation_config.libation_files_dir.is_some() || profiles.is_empty() {
        profiles.insert(
            0,
            LibationProfile {
                id: "legacy".to_string(),
                name: "Existing Libation accounts".to_string(),
                account_id: None,
                managed: false,
                config: state.libation_config.clone(),
            },
        );
    }
    profiles
}

pub(crate) async fn find_libation_profile(
    state: &AppState,
    profile_id: &str,
) -> Option<LibationProfile> {
    if profile_id == "legacy" {
        return state.libation_config.enabled().then(|| LibationProfile {
            id: profile_id.to_string(),
            name: "Existing Libation accounts".to_string(),
            account_id: None,
            managed: false,
            config: state.libation_config.clone(),
        });
    }
    if profile_id.starts_with("legacy-") {
        let account = list_libation_accounts(&state.libation_config)
            .await
            .ok()?
            .into_iter()
            .find(|account| account.id == profile_id)?;
        return Some(LibationProfile {
            id: account.id,
            name: account
                .name
                .unwrap_or_else(|| "Audible account".to_string()),
            account_id: Some(account.account_id),
            managed: false,
            config: state.libation_config.clone(),
        });
    }
    state
        .libation_accounts
        .read()
        .await
        .accounts
        .iter()
        .find(|account| account.id == profile_id)
        .map(|account| managed_libation_profile(state, account))
}

pub(crate) fn find_libation_cli_on_path() -> Option<PathBuf> {
    find_on_path(&["libationcli", "LibationCli", "libationcli.exe"])
}

pub(crate) async fn read_libation_status(state: &AppState, viewer: &AuthUser) -> LibationStatus {
    prune_expired_libation_login_sessions(state).await;
    let config = state.libation_config.clone();
    // All administrators see the signing-in account, but only its starter and
    // owners receive the session details needed to continue or cancel it.
    let (pending_profile_id, pending_login) = {
        let sessions = state.libation_login_sessions.lock().await;
        let pending_profile_id = sessions
            .values()
            .next()
            .map(|pending| pending.profile_id.clone());
        let pending_login = sessions
            .iter()
            .find(|(_, pending)| can_manage_libation_login(viewer, pending))
            .map(|(id, pending)| LibationLoginStarted {
                session_id: id.clone(),
                profile_id: pending.profile_id.clone(),
                login_url: pending.login_url.clone(),
                expires_at: pending.expires_at,
            });
        (pending_profile_id, pending_login)
    };
    let refreshes = state.libation_refreshes.read().await;
    let last_successful_refresh = refreshes.last_successful_scan;
    let auto_import_account_ids = refreshes.auto_imports.keys().cloned().collect::<Vec<_>>();
    drop(refreshes);
    let Some(cli_path) = config.cli_path.as_ref() else {
        return LibationStatus {
            enabled: false,
            cli_path: None,
            libation_files_dir: config
                .libation_files_dir
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()),
            library_root: state.library_root.to_string_lossy().to_string(),
            accounts: Vec::new(),
            authenticated: false,
            message: Some(
                "Libation CLI was not found. Set libation_cli_path in server.config or put libationcli on PATH."
                    .to_string(),
            ),
            auto_refresh_hours: config.auto_refresh_hours,
            manual_refreshes_per_hour: config.reader_refreshes_per_hour,
            last_successful_refresh,
            auto_import_account_ids,
            pending_login,
        };
    };

    let managed_snapshot = state.libation_accounts.read().await.accounts.clone();
    // A pending browser login holds this lock until completion. Serve the last
    // account probe so reopening the app can resume it without reading files
    // while Libation writes credentials or refreshing account health mid-job.
    let guard = state.libation_job_lock.try_lock();
    let mut accounts = if guard.is_ok() {
        probe_managed_accounts(state, &managed_snapshot).await
    } else {
        managed_snapshot
            .iter()
            .map(managed_account_status)
            .collect()
    };
    if guard.is_err() {
        accounts.extend(
            state
                .libation_status_accounts
                .read()
                .await
                .iter()
                .filter(|account| !account.managed)
                .cloned(),
        );
        if let Some(profile_id) = &pending_profile_id {
            for account in &mut accounts {
                if account.id == *profile_id {
                    account.authenticated = false;
                    account.connection_state = "signing_in".to_string();
                    account.last_error = None;
                }
            }
        }
    } else {
        if config.libation_files_dir.is_some() || managed_snapshot.is_empty() {
            match list_libation_accounts(&config).await {
                Ok(listed) => accounts.extend(listed),
                Err(error) if accounts.is_empty() => {
                    accounts.push(legacy_probe_failure(error.to_string()));
                }
                Err(_) => {}
            }
        }

        *state.libation_status_accounts.write().await = accounts.clone();
    }

    let authenticated =
        !accounts.is_empty() && accounts.iter().all(|account| account.authenticated);
    let broken_count = accounts
        .iter()
        .filter(|account| !account.authenticated)
        .count();
    let message = if accounts.is_empty() {
        Some(
            "No Libation accounts are configured. Administrators can add an Audible account here."
                .to_string(),
        )
    } else if broken_count > 0 {
        Some(format!(
            "{broken_count} Audible account{} need{} attention.",
            if broken_count == 1 { "" } else { "s" },
            if broken_count == 1 { "s" } else { "" }
        ))
    } else {
        None
    };
    LibationStatus {
        enabled: true,
        cli_path: Some(cli_path.to_string_lossy().to_string()),
        libation_files_dir: config
            .libation_files_dir
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        library_root: state.library_root.to_string_lossy().to_string(),
        accounts,
        authenticated,
        message,
        auto_refresh_hours: config.auto_refresh_hours,
        manual_refreshes_per_hour: config.reader_refreshes_per_hour,
        last_successful_refresh,
        auto_import_account_ids,
        pending_login,
    }
}

pub(super) fn managed_account_status(managed: &ManagedLibationAccount) -> LibationAccount {
    LibationAccount {
        id: managed.id.clone(),
        account_id: managed.account_id.clone(),
        name: Some(managed.label.clone()),
        locale: managed.locale.clone(),
        scan_library: true,
        authenticated: managed.authenticated,
        managed: true,
        connection_state: managed.connection_state.clone(),
        last_successful_auth: managed.last_successful_auth.clone(),
        last_successful_refresh: managed.last_successful_refresh.clone(),
        last_error: managed.last_error.clone(),
        added_by: Some(managed.added_by.clone()),
        added_at: Some(managed.added_at.clone()),
    }
}

pub(crate) fn is_libation_purchase(book: &LibationBook) -> bool {
    !book.is_audible_plus
        && book
            .content_type
            .as_deref()
            .is_none_or(|kind| kind.eq_ignore_ascii_case("Product"))
}

/// Probes each linked account's sign-in state through the CLI, persisting any
/// health change so the stored state matches what the operator was just shown.
pub(super) async fn probe_managed_accounts(
    state: &AppState,
    managed_snapshot: &[ManagedLibationAccount],
) -> Vec<LibationAccount> {
    let mut accounts = Vec::new();
    let mut changed_health = HashMap::<String, (bool, String, Option<String>)>::new();
    for managed in managed_snapshot {
        let profile = managed_libation_profile(state, managed);
        let (authenticated, connection_state, error) =
            match list_libation_accounts(&profile.config).await {
                Ok(listed) => {
                    let authenticated = listed.iter().any(|account| {
                        account.account_id.eq_ignore_ascii_case(&managed.account_id)
                            && account.locale.eq_ignore_ascii_case(&managed.locale)
                            && account.authenticated
                    });
                    let has_scan_error = authenticated
                        && managed.connection_state == "error"
                        && managed.last_error.is_some();
                    (
                        authenticated && !has_scan_error,
                        if has_scan_error {
                            "error"
                        } else if authenticated {
                            "connected"
                        } else {
                            "needs_sign_in"
                        }
                        .to_string(),
                        if has_scan_error {
                            managed.last_error.clone()
                        } else {
                            (!authenticated).then(|| {
                                "This Audible account needs to be signed in again.".to_string()
                            })
                        },
                    )
                }
                Err(error) => (false, "error".to_string(), Some(error.to_string())),
            };
        // Only a real transition is written back; a status poll that found
        // nothing new must not rewrite the store.
        if authenticated != managed.authenticated
            || connection_state != managed.connection_state
            || error != managed.last_error
        {
            changed_health.insert(
                managed.id.clone(),
                (authenticated, connection_state.clone(), error.clone()),
            );
        }
        accounts.push(LibationAccount {
            authenticated,
            connection_state,
            last_error: error.or_else(|| managed.last_error.clone()),
            ..managed_account_status(managed)
        });
    }
    if !changed_health.is_empty() {
        let stored = state
            .libation_accounts
            .mutate(|store| {
                for account in &mut store.accounts {
                    if let Some((authenticated, connection_state, error)) =
                        changed_health.get(&account.id)
                    {
                        account.authenticated = *authenticated;
                        account.connection_state = connection_state.clone();
                        account.last_error = error.clone();
                    }
                }
                Ok(())
            })
            .await;
        if let Err(error) = stored {
            tracing::warn!(
                "failed to persist Libation account status: {}",
                error.message
            );
        }
    }
    accounts
}

/// The placeholder row shown when a legacy, unmanaged Libation profile could
/// not be listed at all.
pub(super) fn legacy_probe_failure(error: String) -> LibationAccount {
    LibationAccount {
        id: "legacy".to_string(),
        account_id: "Existing Libation profile".to_string(),
        name: Some("Existing Libation profile".to_string()),
        locale: String::new(),
        scan_library: true,
        authenticated: false,
        managed: false,
        connection_state: "error".to_string(),
        last_successful_auth: None,
        last_successful_refresh: None,
        last_error: Some(error),
        added_by: None,
        added_at: None,
    }
}

/// Why `list-accounts` produced no rows: the CLI could not be started, or it
/// exited unsuccessfully with this output. Displays as the message to show.
pub(crate) enum LibationAccountListError {
    Run(anyhow::Error),
    Failed(std::process::Output),
}

impl std::fmt::Display for LibationAccountListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Run(error) => write!(f, "{error}"),
            Self::Failed(output) => f.write_str(&command_output_text(output)),
        }
    }
}

pub(crate) async fn list_libation_accounts(
    config: &LibationConfig,
) -> Result<Vec<LibationAccount>, LibationAccountListError> {
    let output = run_libation(
        config,
        vec!["list-accounts".to_string(), "--bare".to_string()],
    )
    .await
    .map_err(LibationAccountListError::Run)?;
    if !output.status.success() {
        return Err(LibationAccountListError::Failed(output));
    }
    Ok(parse_libation_accounts(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

pub(crate) fn parse_libation_accounts(output: &str) -> Vec<LibationAccount> {
    output
        .lines()
        .filter_map(|line| {
            let columns = line.split('\t').collect::<Vec<_>>();
            if columns.len() < 5 {
                return None;
            }
            Some(LibationAccount {
                id: format!(
                    "legacy-{}",
                    stable_id(&format!("{}:{}", columns[0].trim(), columns[2].trim()))
                ),
                account_id: columns[0].trim().to_string(),
                name: non_empty_string(columns[1]),
                locale: columns[2].trim().to_string(),
                scan_library: yes_no(columns[3]),
                authenticated: yes_no(columns[4]),
                managed: false,
                connection_state: if yes_no(columns[4]) {
                    "connected".to_string()
                } else {
                    "needs_sign_in".to_string()
                },
                last_successful_auth: None,
                last_successful_refresh: None,
                last_error: None,
                added_by: None,
                added_at: None,
            })
        })
        .collect()
}

pub(crate) fn yes_no(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("yes") || value.trim().eq_ignore_ascii_case("true")
}

pub(crate) async fn export_libation_books(
    profile: &LibationProfile,
) -> Result<Vec<LibationBook>, ApiError> {
    // An unpredictable owner-only temp file, so no other local user can
    // pre-create, read, or symlink the export path in a shared temp dir.
    let export_file = tempfile::Builder::new()
        .prefix("operalibre-libation-export-")
        .suffix(".json")
        .tempfile()
        .map_err(ApiError::from)?;
    let export_path = export_file.path().to_path_buf();
    let output = run_libation(
        &profile.config,
        vec![
            "export".to_string(),
            "--path".to_string(),
            export_path.to_string_lossy().to_string(),
            "--json".to_string(),
        ],
    )
    .await?;

    if !output.status.success() {
        return Err(ApiError::bad_gateway(command_output_text(&output)));
    }

    let contents = fs::read_to_string(&export_path).await;
    // Libation has finished writing by now, so remove the export explicitly
    // rather than trusting the guard's unlink alone.
    let _ = fs::remove_file(&export_path).await;
    drop(export_file);
    let contents = contents?;
    let records = serde_json::from_str::<Vec<LibationExportRecord>>(&contents)?;
    Ok(records
        .into_iter()
        .filter_map(|record| {
            let asin = non_empty_string(record.audible_product_id?)?;
            let locale = non_empty_string(record.locale.unwrap_or_default());
            let record_account = record.account.as_deref().and_then(non_empty_string);
            let account_id = if profile.managed {
                profile.account_id.clone().or(record_account)
            } else {
                record_account
            };
            let profile_id = if profile.managed {
                profile.id.clone()
            } else if let Some(account_id) = account_id.as_deref() {
                format!(
                    "legacy-{}",
                    stable_id(&format!(
                        "{}:{}",
                        account_id,
                        locale.as_deref().unwrap_or_default()
                    ))
                )
            } else {
                profile.id.clone()
            };
            let profile_name = if profile.managed {
                profile.name.clone()
            } else {
                account_id.clone().unwrap_or_else(|| profile.name.clone())
            };
            let cover_art_url = libation_cover_art_url_from_ids(
                record.picture_large.as_deref(),
                record.picture_id.as_deref(),
            );
            Some(LibationBook {
                catalog_id: format!("{profile_id}:{asin}"),
                profile_id,
                profile_name,
                account_id,
                asin,
                title: record.title.unwrap_or_else(|| "Untitled".to_string()),
                subtitle: non_empty_string(record.subtitle.unwrap_or_default()),
                authors: non_empty_string(record.author_names.unwrap_or_default()),
                narrators: non_empty_string(record.narrator_names.unwrap_or_default()),
                length_minutes: record.length_in_minutes,
                description: non_empty_string(record.description.unwrap_or_default()),
                publisher: non_empty_string(record.publisher.unwrap_or_default()),
                book_status: non_empty_string(record.book_status.unwrap_or_default()),
                pdf_status: non_empty_string(record.pdf_status.unwrap_or_default()),
                content_type: non_empty_string(record.content_type.unwrap_or_default()),
                locale,
                last_downloaded: non_empty_string(record.last_downloaded.unwrap_or_default()),
                is_audible_plus: record.is_audible_plus.unwrap_or(false),
                cover_art_url,
                local_book_id: None,
            })
        })
        .collect())
}

pub(crate) fn non_empty_string(value: impl AsRef<str>) -> Option<String> {
    let value = value.as_ref().trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

pub(crate) async fn run_libation(
    config: &LibationConfig,
    args: Vec<String>,
) -> anyhow::Result<std::process::Output> {
    let cli_path = config
        .cli_path
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Libation CLI is not configured"))?;
    // A caller dropped mid-run (a request timeout, say) must take the CLI
    // with it, or an export keeps writing to a path we have already removed.
    // Do not force .NET invariant globalization here. Libation needs ICU-backed
    // region data while it builds download options.
    Ok(Command::new(cli_path)
        .args(config.command_args(args))
        .env(DOTNET_GLOBALIZATION_INVARIANT, "0")
        .kill_on_drop(true)
        .output()
        .await?)
}

pub(super) const DOTNET_GLOBALIZATION_INVARIANT: &str = "DOTNET_SYSTEM_GLOBALIZATION_INVARIANT";
pub(crate) fn start_interactive_libation_login(
    config: LibationConfig,
    account_id: String,
    locale: String,
    job_guard: Arc<OwnedMutexGuard<()>>,
) -> anyhow::Result<InteractiveLibationLogin> {
    let cli_path = config
        .cli_path
        .clone()
        .ok_or_else(|| anyhow::anyhow!("Libation CLI is not configured"))?;
    let args = config.command_args(vec![
        "login-external".to_string(),
        "--account".to_string(),
        account_id,
        "--locale".to_string(),
        locale,
    ]);
    let (started_sender, started_receiver) = tokio::sync::oneshot::channel();
    let (response_sender, response_receiver) = std::sync::mpsc::channel();
    let (completion_sender, completion_receiver) = tokio::sync::oneshot::channel();

    std::thread::Builder::new()
        .name("libation-login".to_string())
        .spawn(move || {
            // Cancellation releases the lock only after the captured process
            // has stopped writing its profile.
            let _job_guard = job_guard;
            let result =
                run_interactive_libation_login(&cli_path, &args, started_sender, response_receiver);
            let _ = completion_sender.send(result);
        })?;

    Ok(InteractiveLibationLogin {
        started: started_receiver,
        response_sender,
        completion: completion_receiver,
    })
}

pub(super) struct LibationLoginChild(Box<dyn portable_pty::Child + Send + Sync>);
impl Drop for LibationLoginChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(crate) fn run_interactive_libation_login(
    cli_path: &FsPath,
    args: &[String],
    started_sender: tokio::sync::oneshot::Sender<Result<String, String>>,
    response_receiver: std::sync::mpsc::Receiver<String>,
) -> Result<String, String> {
    let pty_system = native_pty_system();
    let pair = match pty_system.openpty(PtySize {
        rows: 24,
        cols: 160,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(pair) => pair,
        Err(error) => {
            let message = format!("Could not open a terminal for Libation login: {error}");
            let _ = started_sender.send(Err(message.clone()));
            return Err(message);
        }
    };
    let mut command = CommandBuilder::new(cli_path);
    command.args(args);
    command.env(DOTNET_GLOBALIZATION_INVARIANT, "0");
    // As above, Libation login must use the host's normal globalization mode.
    let child = match pair.slave.spawn_command(command) {
        Ok(child) => child,
        Err(error) => {
            let message = format!("Could not start Libation login: {error}");
            let _ = started_sender.send(Err(message.clone()));
            return Err(message);
        }
    };
    let mut child = LibationLoginChild(child);
    drop(pair.slave);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| format!("Could not read Libation login output: {error}"))?;
    let mut writer = pair
        .master
        .take_writer()
        .map_err(|error| format!("Could not write to Libation login: {error}"))?;
    let (output_sender, output_receiver) = std::sync::mpsc::channel::<Vec<u8>>();
    let reader_thread = std::thread::spawn(move || {
        let mut buffer = [0u8; 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if output_sender.send(buffer[..count].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let deadline =
        std::time::Instant::now() + Duration::from_secs(LIBATION_LOGIN_START_TIMEOUT_SECONDS);
    let mut output = String::new();
    let login_url = loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            let _ = child.0.kill();
            let _ = child.0.wait();
            let message = "Libation did not provide an Audible sign-in URL in time.".to_string();
            let _ = started_sender.send(Err(message.clone()));
            return Err(message);
        }
        match output_receiver.recv_timeout(remaining.min(LIBATION_LOGIN_OUTPUT_QUIET)) {
            Ok(chunk) => {
                output.push_str(&String::from_utf8_lossy(&chunk));
                if output.len() > 128 * 1024 {
                    output = text_tail(&output, 128 * 1024);
                }
                // The last word may be an address that is still being printed.
                let whole_words = output.trim_end_matches(|c: char| !c.is_whitespace());
                if let Some(url) = extract_libation_login_url(whole_words) {
                    break url;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if let Some(url) = extract_libation_login_url(&output) {
                    break url;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let status = child.0.try_wait().ok().flatten();
                let message = format!(
                    "Libation exited before providing a sign-in URL{}: {}",
                    status
                        .map(|value| format!(" ({value})"))
                        .unwrap_or_default(),
                    sanitize_libation_login_output(&output)
                );
                let _ = started_sender.send(Err(message.clone()));
                return Err(message);
            }
        }
    };
    let login_url = match validate_libation_response_url(&login_url) {
        Ok(url) => url,
        Err(_) => {
            let message = "Libation returned an unsupported sign-in address.".to_string();
            let _ = started_sender.send(Err(message.clone()));
            return Err(message);
        }
    };
    if started_sender.send(Ok(login_url)).is_err() {
        let _ = child.0.kill();
        let _ = child.0.wait();
        return Err("The Libation login request was cancelled.".to_string());
    }

    let response_url =
        match response_receiver.recv_timeout(Duration::from_secs(LIBATION_LOGIN_SESSION_SECONDS)) {
            Ok(response_url) => response_url,
            Err(_) => {
                let _ = child.0.kill();
                let _ = child.0.wait();
                return Err("The Libation login session expired or was cancelled.".to_string());
            }
        };
    writer
        .write_all(response_url.as_bytes())
        .and_then(|_| writer.write_all(b"\r\n"))
        .and_then(|_| writer.flush())
        .map_err(|error| format!("Could not submit the Audible response to Libation: {error}"))?;
    drop(writer);

    let deadline = std::time::Instant::now() + Duration::from_secs(85);
    let status = loop {
        while let Ok(chunk) = output_receiver.try_recv() {
            output.push_str(&String::from_utf8_lossy(&chunk));
            if output.len() > 128 * 1024 {
                output = text_tail(&output, 128 * 1024);
            }
        }
        if let Some(status) = child
            .0
            .try_wait()
            .map_err(|error| format!("Could not wait for Libation login: {error}"))?
        {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            return Err("Libation did not finish sign-in. Try again or connect this account in Libation on the server.".to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // An inherited terminal descriptor must not make completion wait forever.
    drop(reader_thread);
    let safe_output = sanitize_libation_login_output(&output);
    if status.success() {
        Ok(safe_output)
    } else if safe_output.is_empty() {
        Err(format!("Libation login exited with status {status}."))
    } else {
        Err(safe_output)
    }
}

pub(crate) fn extract_libation_login_url(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .map(|token| {
            token.trim_matches(|character: char| {
                matches!(character, '\'' | '"' | '(' | ')' | '<' | '>' | ',')
            })
        })
        .find(|token| {
            reqwest::Url::parse(token).is_ok_and(|url| {
                url.scheme() == "https"
                    && url
                        .host_str()
                        .is_some_and(|host| is_amazon_or_audible_host(&host.to_ascii_lowercase()))
            })
        })
        .map(ToString::to_string)
}

pub(crate) fn sanitize_libation_login_output(output: &str) -> String {
    output
        .lines()
        .filter(|line| !line.contains("https://") && !line.starts_with("Paste URL:"))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

pub(crate) fn command_output_text(output: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = format!("{}{}", stdout, stderr);
    if text.trim().is_empty() {
        format!("Libation exited with status {}", output.status)
    } else {
        text.trim().to_string()
    }
}
