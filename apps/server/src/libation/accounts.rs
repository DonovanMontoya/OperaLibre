use super::*;

pub(crate) async fn start_libation_account_login(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(payload): Json<StartLibationLoginRequest>,
) -> Result<Json<LibationLoginStarted>, ApiError> {
    if !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation CLI was not found. Configure libation_cli_path before adding an Audible account.",
        ));
    }
    let label = payload.label.trim();
    let account_id = payload.account_id.trim();
    let locale = payload.locale.trim().to_ascii_lowercase();
    if label.is_empty() || label.chars().count() > MAX_LIBATION_ACCOUNT_LABEL_CHARS {
        return Err(ApiError::bad_request(format!(
            "Account label must be between 1 and {MAX_LIBATION_ACCOUNT_LABEL_CHARS} characters."
        )));
    }
    // The id is passed to the Libation CLI as its own argument, so a leading
    // dash or embedded whitespace could be parsed as another option.
    if account_id.is_empty()
        || account_id.chars().count() > MAX_LIBATION_ACCOUNT_ID_CHARS
        || account_id.starts_with('-')
        || account_id
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(ApiError::bad_request(
            "Enter a valid Audible account email or login id.",
        ));
    }
    if !valid_libation_locale(&locale) {
        return Err(ApiError::bad_request(
            "Choose a supported Audible marketplace: us, uk, ca, de, fr, au, jp, in, or es.",
        ));
    }

    prune_expired_libation_login_sessions(&state).await;
    let job_guard = tokio::time::timeout(
        Duration::from_secs(LIBATION_LOGIN_LOCK_WAIT_SECONDS),
        state.libation_job_lock.clone().lock_owned(),
    )
    .await
    .map_err(|_| {
        ApiError::conflict("Libation is busy. Try signing in after the current operation finishes.")
    })?;
    let existing_profile = if let Some(id) = payload
        .profile_id
        .as_deref()
        .filter(|id| id.starts_with("legacy-"))
    {
        let profile = find_libation_profile(&state, id)
            .await
            .ok_or(ApiError::not_found("Audible account not found."))?;
        let accounts = match list_libation_accounts(&profile.config).await {
            Ok(accounts) => accounts,
            Err(LibationAccountListError::Run(error)) => return Err(ApiError::from(error)),
            Err(error) => return Err(ApiError::bad_gateway(error.to_string())),
        };
        if !accounts.iter().any(|account| {
            account.id == id
                && account.account_id.eq_ignore_ascii_case(account_id)
                && account.locale == locale
        }) {
            return Err(ApiError::bad_request(
                "Reconnect the existing account with its original login and marketplace.",
            ));
        }
        *state.libation_status_accounts.write().await = accounts;
        Some(profile)
    } else {
        None
    };
    if payload.profile_id.is_none()
        && let Ok(accounts) = list_libation_accounts(&state.libation_config).await
        && accounts.iter().any(|account| {
            account.account_id.eq_ignore_ascii_case(account_id) && account.locale == locale
        })
    {
        return Err(ApiError::conflict(
            "That account is already connected in Libation. Use Reconnect on its existing entry.",
        ));
    }
    let created_account = payload.profile_id.is_none();
    if let Some(id) = payload
        .profile_id
        .as_deref()
        .filter(|id| !id.starts_with("legacy-"))
    {
        forget_libation_export(&state, id).await;
    }
    let added_by = auth.username.clone();
    let stored_locale = locale.clone();
    let profile_id = if let Some(profile) = &existing_profile {
        profile.id.clone()
    } else {
        state
        .libation_accounts
        .mutate(move |store| {
            let locale = stored_locale;
            if let Some(requested_id) = payload.profile_id.as_deref() {
                if store.accounts.iter().any(|account| {
                    account.id != requested_id
                        && account.account_id.eq_ignore_ascii_case(account_id)
                        && account.locale == locale
                }) {
                    return Err(ApiError::conflict(
                        "That Audible account and marketplace are already configured.",
                    ));
                }
                let account = store
                    .accounts
                    .iter_mut()
                    .find(|account| account.id == requested_id)
                    .ok_or(ApiError::not_found("Audible account not found."))?;
                account.label = label.to_string();
                account.account_id = account_id.to_string();
                account.locale = locale.clone();
                account.authenticated = false;
                account.connection_state = "signing_in".to_string();
                account.last_error = None;
                Ok(account.id.clone())
            } else {
                if store.accounts.iter().any(|account| {
                    account.account_id.eq_ignore_ascii_case(account_id) && account.locale == locale
                }) {
                    return Err(ApiError::conflict(
                        "That Audible account and marketplace are already configured. Use Reconnect on the existing account.",
                    ));
                }
                let id = stable_id(&format!(
                    "libation-account:{}:{}:{}",
                    account_id,
                    locale,
                    generate_session_token()
                ));
                store.accounts.push(ManagedLibationAccount {
                    id: id.clone(),
                    label: label.to_string(),
                    account_id: account_id.to_string(),
                    locale: locale.clone(),
                    added_by,
                    added_at: now_unix_string(),
                    connection_state: "signing_in".to_string(),
                    authenticated: false,
                    last_successful_auth: None,
                    last_successful_refresh: None,
                    last_error: None,
                });
                Ok(id)
            }
        })
        .await?
    };
    let profile_config = if let Some(profile) = existing_profile {
        profile.config
    } else {
        let profile_dir = state.libation_accounts_root.join(&profile_id);
        if let Err(error) =
            initialize_managed_libation_profile(&profile_dir, &state.library_root).await
        {
            mark_managed_libation_account_error(&state, &profile_id, &error.message).await;
            return Err(error);
        }
        state.libation_config.with_files_dir(profile_dir)
    };
    let job_guard = Arc::new(job_guard);
    let login = match start_interactive_libation_login(
        profile_config,
        account_id.to_string(),
        locale,
        job_guard.clone(),
    ) {
        Ok(login) => login,
        Err(error) => {
            mark_managed_libation_account_error(&state, &profile_id, &error.to_string()).await;
            return Err(ApiError::from(error));
        }
    };
    let login_url = match tokio::time::timeout(
        Duration::from_secs(LIBATION_LOGIN_START_TIMEOUT_SECONDS + 5),
        login.started,
    )
    .await
    {
        Ok(Ok(Ok(url))) => url,
        Ok(Ok(Err(message))) => {
            mark_managed_libation_account_error(&state, &profile_id, &message).await;
            return Err(ApiError::bad_gateway(message));
        }
        Ok(Err(_)) => {
            let message = "Libation login stopped before returning a sign-in URL.".to_string();
            mark_managed_libation_account_error(&state, &profile_id, &message).await;
            return Err(ApiError::bad_gateway(message));
        }
        Err(_) => {
            let message = "Libation did not return a sign-in URL in time.".to_string();
            mark_managed_libation_account_error(&state, &profile_id, &message).await;
            return Err(ApiError::bad_gateway(message));
        }
    };
    let session_id = generate_session_token();
    let expires_at = unix_now_seconds().saturating_add(LIBATION_LOGIN_SESSION_SECONDS);
    state.libation_login_sessions.lock().await.insert(
        session_id.clone(),
        PendingLibationLogin {
            profile_id: profile_id.clone(),
            started_by: auth.id.clone(),
            created_account,
            login_url: login_url.clone(),
            expires_at,
            response_sender: login.response_sender,
            completion: login.completion,
            _job_guard: job_guard,
        },
    );
    // The entry parks the job lock. Nothing else touches the map once the
    // administrator walks away from the browser flow, so reap it ourselves
    // when the session expires rather than leaving every later Libation job
    // queued behind an abandoned sign-in.
    schedule_libation_login_session_expiry(state.clone(), session_id.clone(), expires_at);
    Ok(Json(LibationLoginStarted {
        session_id,
        profile_id,
        login_url,
        expires_at,
    }))
}

pub(crate) async fn complete_libation_account_login(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(session_id): Path<String>,
    Json(payload): Json<CompleteLibationLoginRequest>,
) -> Result<Json<LibationStatus>, ApiError> {
    let response_url = validate_libation_response_url(&payload.response_url)?;
    let pending = take_own_libation_login(&state, &auth, &session_id)
        .await?
        .ok_or(ApiError::not_found(
            "Audible sign-in session not found or expired.",
        ))?;
    // Closing the client request must not release the CLI lock while login is
    // still writing credentials. The bounded completion task owns the session.
    tokio::spawn(finish_libation_account_login(
        state,
        auth,
        pending,
        response_url,
    ))
    .await
    .map_err(|error| ApiError::internal(error.to_string()))?
}

/// Removes a pending sign-in, refusing anyone but its starter or an owner.
pub(super) async fn take_own_libation_login(
    state: &AppState,
    auth: &AuthUser,
    session_id: &str,
) -> Result<Option<PendingLibationLogin>, ApiError> {
    let mut sessions = state.libation_login_sessions.lock().await;
    match sessions.get(session_id) {
        None => Ok(None),
        Some(pending) if !can_manage_libation_login(auth, pending) => Err(ApiError::forbidden(
            "Only the administrator who started this Audible sign-in, or an owner, can finish or cancel it.",
        )),
        Some(_) => Ok(sessions.remove(session_id)),
    }
}

pub(super) fn can_manage_libation_login(auth: &AuthUser, pending: &PendingLibationLogin) -> bool {
    auth.is_owner || pending.started_by == auth.id
}

pub(super) async fn finish_libation_account_login(
    state: AppState,
    auth: AuthUser,
    pending: PendingLibationLogin,
    response_url: String,
) -> Result<Json<LibationStatus>, ApiError> {
    if unix_now_seconds() > pending.expires_at {
        mark_managed_libation_account_error(
            &state,
            &pending.profile_id,
            "The Audible sign-in session expired.",
        )
        .await;
        return Err(ApiError::bad_request(
            "The Audible sign-in session expired.",
        ));
    }
    pending
        .response_sender
        .send(response_url)
        .map_err(|_| ApiError::bad_gateway("Libation stopped waiting for the Audible response."))?;
    let profile_id = pending.profile_id.clone();
    match tokio::time::timeout(Duration::from_secs(90), pending.completion).await {
        Ok(Ok(Ok(_))) => {
            if !profile_id.starts_with("legacy-") {
                secure_managed_libation_profile(&state.libation_accounts_root.join(&profile_id))
                    .await?;
                mark_managed_libation_account_authenticated(&state, &profile_id).await?;
            } else if let Some(account) = state
                .libation_status_accounts
                .write()
                .await
                .iter_mut()
                .find(|account| account.id == profile_id)
            {
                account.authenticated = true;
                account.connection_state = "connected".to_string();
                account.last_error = None;
            }
            invalidate_libation_export_cache(&state).await;
            forget_libation_export(&state, &profile_id).await;
        }
        Ok(Ok(Err(message))) => {
            mark_managed_libation_account_error(&state, &profile_id, &message).await;
            return Err(ApiError::bad_gateway(message));
        }
        Ok(Err(_)) => {
            let message = "Libation login ended unexpectedly.";
            mark_managed_libation_account_error(&state, &profile_id, message).await;
            return Err(ApiError::bad_gateway(message));
        }
        Err(_) => {
            let message = "Libation did not finish the Audible sign-in in time.";
            mark_managed_libation_account_error(&state, &profile_id, message).await;
            return Err(ApiError::bad_gateway(message));
        }
    }
    drop(pending._job_guard);
    let (job_id, created) = create_queued_job(&state, "libation-sync", None).await;
    if created {
        spawn_libation_sync_job(state.clone(), job_id);
    }
    Ok(Json(read_libation_status(&state, &auth).await))
}

pub(crate) async fn cancel_libation_account_login(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(session_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pending = take_own_libation_login(&state, &auth, &session_id).await?;
    if let Some(pending) = pending {
        let PendingLibationLogin {
            profile_id,
            created_account,
            response_sender,
            completion,
            _job_guard,
            ..
        } = pending;
        drop(response_sender);
        let _ = tokio::time::timeout(Duration::from_secs(5), completion).await;
        if created_account {
            discard_unconnected_libation_account(&state, &profile_id).await?;
        } else {
            mark_managed_libation_account_error(&state, &profile_id, "Sign-in was cancelled.")
                .await;
        }
        drop(_job_guard);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Removes an account whose first sign-in was cancelled, with the profile
/// folder the login had started filling. The caller holds the job lock and the
/// login process has already stopped.
pub(super) async fn discard_unconnected_libation_account(
    state: &AppState,
    profile_id: &str,
) -> Result<(), ApiError> {
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts.retain(|account| account.id != profile_id);
            Ok(())
        })
        .await?;
    let profile_dir = state.libation_accounts_root.join(profile_id);
    match fs::remove_dir_all(&profile_dir).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn update_libation_account(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(profile_id): Path<String>,
    Json(payload): Json<UpdateLibationAccountRequest>,
) -> Result<Json<LibationStatus>, ApiError> {
    let label = payload.label.trim();
    if label.is_empty() || label.chars().count() > MAX_LIBATION_ACCOUNT_LABEL_CHARS {
        return Err(ApiError::bad_request(format!(
            "Account label must be between 1 and {MAX_LIBATION_ACCOUNT_LABEL_CHARS} characters."
        )));
    }
    state
        .libation_accounts
        .mutate(|store| {
            let account = store
                .accounts
                .iter_mut()
                .find(|account| account.id == profile_id)
                .ok_or(ApiError::not_found("Audible account not found."))?;
            account.label = label.to_string();
            Ok(())
        })
        .await?;
    invalidate_libation_export_cache(&state).await;
    Ok(Json(read_libation_status(&state, &auth).await))
}

pub(crate) async fn delete_libation_account(
    State(state): State<AppState>,
    _: OwnerUser,
    Path(profile_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let _registration_guard = state.libation_account_registration_lock.lock().await;
    // An expired browser flow still parks the global Libation job lock until
    // it is removed. Clear those before deciding that a sign-in blocks this
    // deletion, rather than waiting for the scheduled cleanup task to run.
    prune_expired_libation_login_sessions(&state).await;
    {
        let sessions = state.libation_login_sessions.lock().await;
        if sessions
            .values()
            .any(|session| session.profile_id == profile_id)
        {
            return Err(ApiError::conflict(
                "Cancel or finish this account's sign-in before removing it.",
            ));
        }
    }
    if state
        .libation_requests
        .read()
        .await
        .requests
        .iter()
        .any(|request| {
            request.profile_id.as_deref() == Some(profile_id.as_str())
                && matches!(request.status.as_str(), "pending" | "approved")
        })
    {
        return Err(ApiError::conflict(
            "Resolve pending download requests for this Audible account before removing it.",
        ));
    }
    if state
        .libation_refreshes
        .read()
        .await
        .pending_downloads
        .iter()
        .any(|pending| pending.profile_id.as_deref() == Some(&profile_id))
        || state.jobs.read().await.values().any(|job| {
            is_active_job(job)
                && job
                    .target_id
                    .as_deref()
                    .is_some_and(|target| target.starts_with(&format!("{profile_id}:")))
        })
    {
        return Err(ApiError::conflict(
            "Finish this account's queued downloads before disconnecting it.",
        ));
    }
    let _libation_guard = state.libation_job_lock.try_lock().map_err(|_| {
        ApiError::conflict("Libation is busy. Disconnect after the current operation finishes.")
    })?;
    state
        .libation_refreshes
        .mutate(|store| {
            store.auto_imports.remove(&profile_id);
            Ok(())
        })
        .await?;
    state
        .libation_accounts
        .mutate(|store| {
            let before = store.accounts.len();
            store.accounts.retain(|account| account.id != profile_id);
            if store.accounts.len() == before {
                return Err(ApiError::not_found("Audible account not found."));
            }
            Ok(())
        })
        .await?;
    forget_libation_export(&state, &profile_id).await;
    // `starts_with` alone would accept `..` components; only a plain token is
    // guaranteed to name a folder inside the accounts directory.
    if is_plain_file_token(&profile_id) {
        let profile_dir = state.libation_accounts_root.join(&profile_id);
        match fs::remove_dir_all(&profile_dir).await {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn valid_libation_locale(locale: &str) -> bool {
    matches!(
        locale,
        "us" | "uk" | "ca" | "de" | "fr" | "au" | "jp" | "in" | "es"
    )
}

pub(crate) fn validate_libation_response_url(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > MAX_LIBATION_RESPONSE_URL_CHARS {
        return Err(ApiError::bad_request(
            "Paste the complete final Audible sign-in URL.",
        ));
    }
    // The value is typed straight into Libation's terminal. A newline or
    // escape sequence in it would become extra keystrokes there.
    if value.chars().any(char::is_control) {
        return Err(ApiError::bad_request(
            "The Audible response must be a valid URL.",
        ));
    }
    let parsed = reqwest::Url::parse(value)
        .map_err(|_| ApiError::bad_request("The Audible response must be a valid URL."))?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if parsed.scheme() != "https" || !is_amazon_or_audible_host(&host) {
        return Err(ApiError::bad_request(
            "The response URL must be an HTTPS Amazon or Audible address.",
        ));
    }
    Ok(parsed.to_string())
}

pub(crate) fn is_amazon_or_audible_host(host: &str) -> bool {
    let host = host.strip_prefix("www.").unwrap_or(host);
    const MARKETPLACE_SUFFIXES: &[&str] = &[
        "com", "co.uk", "ca", "de", "fr", "com.au", "co.jp", "in", "es",
    ];
    ["amazon", "audible"].iter().any(|brand| {
        MARKETPLACE_SUFFIXES
            .iter()
            .any(|suffix| host == format!("{brand}.{suffix}"))
    })
}

/// Drops every expired sign-in session, releasing the job lock each one
/// parked, and marks its account as needing a fresh sign-in.
pub(crate) async fn prune_expired_libation_login_sessions(state: &AppState) {
    let now = unix_now_seconds();
    let expired = {
        let mut sessions = state.libation_login_sessions.lock().await;
        let expired = sessions
            .iter()
            .filter(|(_, session)| session.expires_at < now)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        expired
            .into_iter()
            .filter_map(|id| sessions.remove(&id))
            .map(|session| session.profile_id)
            .collect::<Vec<_>>()
    };
    for profile_id in expired {
        mark_managed_libation_account_error(
            state,
            &profile_id,
            "The Audible sign-in session expired.",
        )
        .await;
    }
}

/// Takes the global Libation job lock, first releasing any expired sign-in
/// that still parks it. The expiry task frees it within about a second of
/// the deadline on its own; this closes the gap before that task runs, so a
/// job never waits behind a sign-in the listener abandoned.
pub(crate) async fn acquire_libation_job_lock(state: &AppState) -> tokio::sync::MutexGuard<'_, ()> {
    prune_expired_libation_login_sessions(state).await;
    state.libation_job_lock.lock().await
}

/// Removes one sign-in session once its deadline passes, if the browser flow
/// never completed or cancelled it first.
pub(crate) fn schedule_libation_login_session_expiry(
    state: AppState,
    session_id: String,
    expires_at: u64,
) {
    tokio::spawn(async move {
        let wait = expires_at
            .saturating_sub(unix_now_seconds())
            .saturating_add(1);
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let expired = state
            .libation_login_sessions
            .lock()
            .await
            .remove(&session_id);
        if let Some(session) = expired {
            mark_managed_libation_account_error(
                &state,
                &session.profile_id,
                "The Audible sign-in session expired.",
            )
            .await;
        }
    });
}

/// Applies one health transition to a linked account and persists the store.
pub(super) async fn update_managed_account(
    state: &AppState,
    profile_id: &str,
    apply: impl FnOnce(&mut ManagedLibationAccount),
) -> Result<(), ApiError> {
    state
        .libation_accounts
        .mutate(|store| {
            if let Some(account) = store
                .accounts
                .iter_mut()
                .find(|account| account.id == profile_id)
            {
                apply(account);
            }
            Ok(())
        })
        .await
}

/// Like [`update_managed_account`], for callers on paths where a failed health
/// write must not fail the operation itself: it is logged and swallowed.
pub(super) async fn update_managed_account_logged(
    state: &AppState,
    profile_id: &str,
    warn_context: &str,
    apply: impl FnOnce(&mut ManagedLibationAccount),
) {
    if let Err(error) = update_managed_account(state, profile_id, apply).await {
        tracing::warn!("failed to persist {warn_context}: {}", error.message);
    }
}

pub(crate) async fn mark_managed_libation_account_authenticated(
    state: &AppState,
    profile_id: &str,
) -> Result<(), ApiError> {
    update_managed_account(state, profile_id, |account| {
        account.authenticated = true;
        account.connection_state = "connected".to_string();
        account.last_successful_auth = Some(now_unix_string());
        account.last_error = None;
    })
    .await
}

pub(crate) async fn mark_managed_libation_account_error(
    state: &AppState,
    profile_id: &str,
    message: &str,
) {
    update_managed_account_logged(state, profile_id, "Libation account health", |account| {
        account.authenticated = false;
        account.connection_state = "needs_sign_in".to_string();
        account.last_error = Some(sanitize_libation_login_output(message));
    })
    .await;
}

pub(crate) async fn mark_managed_libation_account_scan_error(
    state: &AppState,
    profile_id: &str,
    message: &str,
) {
    update_managed_account_logged(
        state,
        profile_id,
        "Libation account scan error",
        |account| {
            account.connection_state = "error".to_string();
            account.last_error = Some(sanitize_libation_login_output(message));
        },
    )
    .await;
}

#[cfg(unix)]
pub(crate) async fn secure_managed_libation_profile(path: &FsPath) -> Result<(), ApiError> {
    use std::os::unix::fs::PermissionsExt;
    if !fs::try_exists(path).await? {
        return Ok(());
    }
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> io::Result<()> {
        for entry in WalkDir::new(path).follow_links(false) {
            let entry = entry?;
            let mode = if entry.file_type().is_dir() {
                0o700
            } else {
                0o600
            };
            std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    })
    .await
    .map_err(|error| {
        ApiError::internal(format!("Could not secure Libation account files: {error}"))
    })??;
    Ok(())
}

#[cfg(not(unix))]
pub(crate) async fn secure_managed_libation_profile(_path: &FsPath) -> Result<(), ApiError> {
    Ok(())
}

pub(crate) async fn initialize_managed_libation_profile(
    profile_dir: &FsPath,
    library_root: &FsPath,
) -> Result<(), ApiError> {
    create_private_directory(profile_dir).map_err(ApiError::from)?;
    let in_progress_dir = profile_dir.join("InProgress");
    create_private_directory(&in_progress_dir).map_err(ApiError::from)?;

    let settings_path = profile_dir.join("Settings.json");
    let mut settings = match fs::read_to_string(&settings_path).await {
        Ok(contents) => serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
            &contents,
        )
        .map_err(|error| {
            ApiError::internal(format!(
                "The managed Libation Settings.json is invalid: {error}"
            ))
        })?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(error) => return Err(error.into()),
    };

    let books_path = library_root.to_string_lossy().to_string();
    let in_progress_path = in_progress_dir.to_string_lossy().to_string();
    let mut changed = false;
    if settings
        .get("Books")
        .and_then(serde_json::Value::as_str)
        .is_none_or(|value| value.trim().is_empty())
    {
        settings.insert("Books".to_string(), serde_json::Value::String(books_path));
        changed = true;
    }
    if settings
        .get("InProgress")
        .and_then(serde_json::Value::as_str)
        .is_none_or(|value| value.trim().is_empty())
    {
        settings.insert(
            "InProgress".to_string(),
            serde_json::Value::String(in_progress_path),
        );
        changed = true;
    }
    if changed {
        write_json_atomic(&settings_path, &settings).await?;
    }
    secure_managed_libation_profile(profile_dir).await
}
