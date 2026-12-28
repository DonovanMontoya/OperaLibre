use super::*;

pub(crate) async fn liberate_libation_book(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(asin): Path<String>,
) -> Result<Json<JobCreated>, ApiError> {
    liberate_book_directly(&state, auth, None, &asin).await
}

pub(crate) async fn liberate_profile_libation_book(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((profile_id, asin)): Path<(String, String)>,
) -> Result<Json<JobCreated>, ApiError> {
    liberate_book_directly(&state, auth, Some(profile_id), &asin).await
}

pub(super) async fn liberate_book_directly(
    state: &AppState,
    auth: AuthUser,
    profile_id: Option<String>,
    asin: &str,
) -> Result<Json<JobCreated>, ApiError> {
    let asin =
        normalize_asin(asin).ok_or_else(|| ApiError::bad_request("Invalid Audible product id."))?;
    if auth.libation_access != LibationAccess::Direct {
        return Err(ApiError::forbidden(
            "This account must request approval for Libation downloads.",
        ));
    }
    let grant_to_user = (!auth.is_admin).then_some(auth.id.clone());
    start_libation_download(state, profile_id, asin, grant_to_user, Some(auth.id)).await
}

/// The catalogue book carrying `asin`, compared case-insensitively.
pub(crate) fn find_book_id_by_asin(books: &[Book], asin: &str) -> Option<String> {
    books
        .iter()
        .find(|book| {
            book.asin
                .as_deref()
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(asin))
        })
        .map(|book| book.id.clone())
}

/// The older ASIN-only API has no account choice. Resolve it only when one
/// login exists; otherwise require the account-scoped route so Libation
/// cannot silently use whichever owner its shared database recorded last.
pub(super) async fn resolve_legacy_download_profile(
    state: &AppState,
    profile: LibationProfile,
    asin: &str,
) -> Result<LibationProfile, ApiError> {
    if profile.id != "legacy" {
        return Ok(profile);
    }
    let accounts = list_libation_accounts(&profile.config)
        .await
        .map_err(|error| ApiError::bad_gateway(error.to_string()))?;
    let Some(first) = accounts.first() else {
        return Ok(profile);
    };
    if accounts
        .iter()
        .any(|account| !account.account_id.eq_ignore_ascii_case(&first.account_id))
    {
        return Err(ApiError::bad_request(
            "Choose an Audible account to download this title.",
        ));
    }
    // One login can have several marketplace rows. Use the row Libation
    // currently associates with this ASIN so the profile's locale matches.
    let selected = if accounts.len() == 1 {
        first
    } else {
        let books = export_libation_books(&profile).await?;
        accounts
            .iter()
            .find(|account| {
                books.iter().any(|book| {
                    book.asin.eq_ignore_ascii_case(asin) && book.profile_id == account.id
                })
            })
            .unwrap_or(first)
    };
    Ok(LibationProfile {
        id: selected.id.clone(),
        name: selected
            .name
            .clone()
            .unwrap_or_else(|| "Audible account".to_string()),
        account_id: Some(selected.account_id.clone()),
        managed: false,
        config: state.libation_config.clone(),
    })
}

pub(crate) async fn start_libation_download(
    state: &AppState,
    profile_id: Option<String>,
    asin: String,
    grant_to_user: Option<String>,
    initiated_by: Option<String>,
) -> Result<Json<JobCreated>, ApiError> {
    crate::libation_recovery::start(state, profile_id, asin, grant_to_user, initiated_by).await
}

pub(crate) async fn start_libation_download_inner(
    state: &AppState,
    profile_id: Option<String>,
    asin: String,
    grant_to_user: Option<String>,
) -> Result<(Json<JobCreated>, String), ApiError> {
    if !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation CLI was not found. Set libation_cli_path in server.config or put libationcli on PATH.",
        ));
    }
    let worker_shutdown = state.shutdown.subscribe();
    let _registration_guard = state.libation_account_registration_lock.lock().await;

    let profile = if let Some(profile_id) = profile_id.as_deref() {
        find_libation_profile(state, profile_id)
            .await
            .ok_or(ApiError::not_found("Audible account not found."))?
    } else {
        all_libation_profiles(state)
            .await
            .into_iter()
            .next()
            .ok_or(ApiError::bad_request("No Audible accounts are configured."))?
    };
    let profile = resolve_legacy_download_profile(state, profile, &asin).await?;
    let catalog_id = format!("{}:{asin}", profile.id);

    if let Some(user_id) = grant_to_user.as_deref() {
        let local_book_id = {
            let library = state.library.read().await;
            library
                .catalogue_ready
                .then(|| find_book_id_by_asin(&library.books, &asin))
                .flatten()
        };
        if let Some(book_id) = local_book_id {
            let (job_id, _) = create_job_with_state(
                state,
                "libation-access-grant",
                Some(catalog_id),
                "running",
                false,
            )
            .await;
            // Confirming ownership can wait on the Libation lock, which a
            // liberate job may hold for a long time, so it runs as the job.
            let state = state.clone();
            let user_id = user_id.to_string();
            let grant_job_id = job_id.clone();
            tokio::spawn(async move {
                let outcome = match profile_owns_asin(&state, &profile, &asin).await {
                    Ok(true) => grant_user_book_access(&state, &user_id, &book_id)
                        .await
                        .map_err(|error| error.message),
                    Ok(false) => Err(not_in_profile_message(&profile, &asin)),
                    Err(error) => Err(error.message),
                };
                match outcome {
                    Ok(()) => {
                        update_job_finished(&state, &grant_job_id, "completed", None, None).await;
                    }
                    Err(message) => {
                        update_job_finished(&state, &grant_job_id, "failed", None, Some(message))
                            .await;
                    }
                }
            });
            return Ok((
                Json(JobCreated {
                    job_id: job_id.clone(),
                }),
                job_id,
            ));
        }
    }

    let (job_id, created) =
        create_queued_job(state, "libation-liberate", Some(catalog_id.clone())).await;
    let reported_job_id = if let Some(user_id) = grant_to_user {
        schedule_libation_access_grant(
            state.clone(),
            job_id.clone(),
            catalog_id,
            profile.clone(),
            asin.clone(),
            user_id,
        )
        .await
    } else {
        job_id.clone()
    };
    if created {
        tokio::spawn(run_job(
            state.clone(),
            job_id.clone(),
            run_libation_liberate_job(
                state.clone(),
                job_id.clone(),
                profile,
                asin,
                worker_shutdown,
            ),
        ));
    }
    Ok((
        Json(JobCreated {
            job_id: reported_job_id,
        }),
        job_id,
    ))
}

/// One liberation run: download the book through the profile's Libation
/// config, rescan the library, and confirm the catalogue actually gained the
/// title before the job may report success.
pub(super) async fn run_libation_liberate_job(
    state: AppState,
    job_id: String,
    profile: LibationProfile,
    asin: String,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    if !crate::libation_recovery::wait_for_library(&state, shutdown).await {
        return;
    }
    let _libation_guard = acquire_libation_job_lock(&state).await;
    update_job_running(&state, &job_id).await;
    // Discover owners before an attempt changes the shared Libation export.
    let mut profiles = vec![profile];
    let mut owner_ids = Vec::new();
    for source in all_libation_profiles(&state).await {
        // Remembered, so listings have a list to show during the download.
        if let (_, Ok(books)) = export_and_remember_libation_books(&source).await {
            for book in books {
                if book.asin.eq_ignore_ascii_case(&asin) {
                    owner_ids.push(book.profile_id);
                }
            }
        }
    }
    for (id, ownership) in &state.libation_refreshes.read().await.legacy_ownership {
        if ownership
            .asins
            .iter()
            .any(|owned| owned.eq_ignore_ascii_case(&asin))
        {
            owner_ids.push(id.clone());
        }
    }
    owner_ids.sort();
    owner_ids.dedup();
    // Account-scoped requests must actually name an owner before they may
    // fall back. An arbitrary unrelated account must not acquire this title.
    let shared_owner = owner_ids.contains(&profiles[0].id);
    for id in owner_ids.into_iter().filter(|_| shared_owner) {
        if profiles.iter().any(|candidate| candidate.id == id) {
            continue;
        }
        if let Some(candidate) = find_libation_profile(&state, &id).await {
            profiles.push(candidate);
        }
    }
    let mut failures = Vec::new();
    let mut exit_code = None;
    for profile in profiles {
        update_job_output(
            &state,
            &job_id,
            &format!(
                "Trying Libation liberation for {asin} from {}.\n",
                profile.name
            ),
        )
        .await;
        match try_libation_liberate(&state, &job_id, &profile, &asin).await {
            Ok(code) => {
                update_job_finished(&state, &job_id, "completed", code, None).await;
                return;
            }
            Err((code, message)) => {
                let failure = format!("{}: {message}", profile.name);
                update_job_output(&state, &job_id, &format!("{failure}\n")).await;
                failures.push(failure);
                exit_code = code;
            }
        }
    }
    update_job_finished(
        &state,
        &job_id,
        "failed",
        exit_code,
        Some(failures.join("\n")),
    )
    .await;
}

/// A failed account attempt must not finish the shared job before fallback runs.
pub(super) async fn try_libation_liberate(
    state: &AppState,
    job_id: &str,
    profile: &LibationProfile,
    asin: &str,
) -> Result<Option<i32>, (Option<i32>, String)> {
    if let Some(account_id) = profile.account_id.as_deref().filter(|_| !profile.managed) {
        if let Err(error) = preserve_unscanned_legacy_ownership(state, profile).await {
            return Err((
                None,
                format!(
                    "Could not preserve existing Audible ownership: {}",
                    error.message
                ),
            ));
        }
        let selected_account_owns_record =
            export_libation_books(profile)
                .await
                .ok()
                .is_some_and(|books| {
                    books.iter().any(|book| {
                        book.asin.eq_ignore_ascii_case(asin) && book.profile_id == profile.id
                    })
                });
        if !selected_account_owns_record {
            update_job_output(
                state,
                job_id,
                &format!("Scanning {} before downloading {asin}.\n", profile.name),
            )
            .await;
            match run_libation(
                &profile.config,
                vec!["scan".to_string(), account_id.to_string()],
            )
            .await
            {
                Ok(output) if output.status.success() => {
                    append_job_command_output(state, job_id, &output).await;
                }
                Ok(output) => {
                    append_job_command_output(state, job_id, &output).await;
                    return Err((
                        output.status.code(),
                        format!("Could not scan {} before downloading {asin}.", profile.name),
                    ));
                }
                Err(error) => {
                    return Err((
                        None,
                        format!(
                            "Could not scan {} before downloading {asin}: {error}",
                            profile.name
                        ),
                    ));
                }
            }
        }
        if let Err(error) = record_selected_legacy_ownership(state, profile, account_id, asin).await
        {
            return Err((
                None,
                format!("Could not confirm {} owns {asin}: {error}", profile.name),
            ));
        }
    }

    let result = crate::libation_download::download_title(state, &profile.config, asin).await;
    invalidate_libation_export_cache(state).await;

    match result {
        Ok(output) if output.status.success() => {
            append_job_command_output(state, job_id, &output).await;
            if let Err(error) = rescan_library(state).await {
                return Err((
                    output.status.code(),
                    format!("Download completed, but local rescan failed: {error}"),
                ));
            }
            let downloaded_book_found =
                find_book_id_by_asin(&state.current_library().library.read().await.books, asin)
                    .is_some();
            if !downloaded_book_found {
                return Err((
                    output.status.code(),
                    missing_libation_book_error(&output, asin),
                ));
            }
            if profile.managed {
                mark_managed_libation_account_refreshed(state, &profile.id).await;
            }
            Ok(output.status.code())
        }
        Ok(output) => {
            append_job_command_output(state, job_id, &output).await;
            if profile.managed {
                mark_managed_libation_account_scan_error(
                    state,
                    &profile.id,
                    &command_output_text(&output),
                )
                .await;
            }
            Err((
                output.status.code(),
                "Libation liberation failed.".to_string(),
            ))
        }
        Err(error) => {
            if profile.managed {
                mark_managed_libation_account_scan_error(state, &profile.id, &error.to_string())
                    .await;
            }
            Err((None, error.to_string()))
        }
    }
}

/// Libation can exit successfully after a per-book license failure. Prefer
/// the failure it reported over suggesting that the local rescan lost a file.
pub(super) fn missing_libation_book_error(output: &std::process::Output, asin: &str) -> String {
    let text = command_output_text(output).to_ascii_lowercase();
    if text.contains("customerthrottled") || text.contains("being throttled") {
        format!(
            "Audible is throttling the account and denied the content license for {asin}. Check the Libation job output and wait before retrying."
        )
    } else if text.contains("content license denied") || text.contains("content license was denied")
    {
        format!(
            "Audible denied the content license for {asin}. Check the Libation job output for the reason and verify that the selected account can access this title."
        )
    } else {
        format!(
            "Libation finished, but {asin} was not found in the OperaLibre library after rescanning. Check the Libation job output for a failed or skipped download."
        )
    }
}

pub(crate) async fn schedule_libation_access_grant(
    state: AppState,
    download_job_id: String,
    catalog_id: String,
    profile: LibationProfile,
    asin: String,
    user_id: String,
) -> String {
    // A download may be shared by several readers. Each needs an independent
    // outcome so an approved request cannot complete before its grant does.
    let (grant_job_id, _) = create_job_with_state(
        &state,
        "libation-access-grant",
        Some(catalog_id),
        "queued",
        false,
    )
    .await;
    let task_job_id = grant_job_id.clone();
    tokio::spawn(run_job(state.clone(), grant_job_id.clone(), async move {
        if !await_job_outcome(&state, &download_job_id).await {
            let error = state
                .jobs
                .read()
                .await
                .get(&download_job_id)
                .and_then(|job| job.error.clone())
                .unwrap_or_else(|| {
                    "Libation download failed before access could be granted.".to_string()
                });
            update_job_finished(&state, &task_job_id, "failed", None, Some(error)).await;
            return;
        }
        update_job_running(&state, &task_job_id).await;

        let state = state.current_library();
        let outcome = match find_book_id_by_asin(&state.library.read().await.books, &asin) {
            Some(book_id) => {
                // Liberation may succeed without downloading anything; an
                // existing catalogue match alone cannot establish ownership.
                match profile_owns_asin(&state, &profile, &asin).await {
                    Ok(true) => grant_user_book_access(&state, &user_id, &book_id)
                        .await
                        .map_err(|error| error.message),
                    Ok(false) => Err(not_in_profile_message(&profile, &asin)),
                    Err(error) => Err(error.message),
                }
            }
            None => Err(format!("{asin} was not found in the OperaLibre library.")),
        };
        match outcome {
            Ok(()) => update_job_finished(&state, &task_job_id, "completed", None, None).await,
            Err(message) => {
                update_job_finished(&state, &task_job_id, "failed", None, Some(message)).await
            }
        }
    }));
    grant_job_id
}

/// Whether `asin` is in the profile's Audible library. A reader's download
/// grants them the matching local book, so only a book the account actually
/// owns may do that; naming any ASIN in the catalogue must not.
pub(crate) async fn profile_owns_asin(
    state: &AppState,
    profile: &LibationProfile,
    asin: &str,
) -> Result<bool, ApiError> {
    let owns = |books: &[LibationBook]| {
        books.iter().any(|book| {
            book.asin.eq_ignore_ascii_case(asin)
                && (profile.id == "legacy" || book.profile_id == profile.id)
        })
    };
    if let Some(account_id) = profile.account_id.as_deref().filter(|_| !profile.managed) {
        let _libation_guard = acquire_libation_job_lock(state).await;
        preserve_unscanned_legacy_ownership(state, profile).await?;
        // Ownership snapshots and the shared export can outlive a returned
        // purchase or an expired Plus loan. Keep them for catalogue recovery,
        // but scan the selected account before using ownership to grant access.
        let output = run_libation(
            &profile.config,
            vec!["scan".to_string(), account_id.to_string()],
        )
        .await
        .map_err(|error| ApiError::bad_gateway(error.to_string()))?;
        if !output.status.success() {
            return Err(ApiError::bad_gateway(command_output_text(&output)));
        }
        invalidate_libation_export_cache(state).await;
        if !owns(&export_libation_books(profile).await?) {
            return Ok(false);
        }
        record_selected_legacy_ownership(state, profile, account_id, asin)
            .await
            .map_err(|error| ApiError::bad_gateway(error.to_string()))?;
        return Ok(true);
    }
    if let Some(cached) = cached_libation_export(profile).await {
        return Ok(owns(&cached.books));
    }
    let _libation_guard = acquire_libation_job_lock(state).await;
    if let Some(cached) = cached_libation_export(profile).await {
        return Ok(owns(&cached.books));
    }
    // Not cached: the listing's cache also carries account labels, which
    // this export does not look up.
    Ok(owns(&export_libation_books(profile).await?))
}

pub(super) fn not_in_profile_message(profile: &LibationProfile, asin: &str) -> String {
    format!("{asin} is not in the {} Audible library.", profile.name)
}

pub(crate) async fn grant_user_book_access(
    state: &AppState,
    user_id: &str,
    book_id: &str,
) -> Result<(), ApiError> {
    state
        .users
        .mutate(|users| {
            let user = users
                .users
                .iter_mut()
                .find(|user| user.id == user_id)
                .ok_or(ApiError::not_found("User not found."))?;
            let Some(allowed_book_ids) = user.allowed_book_ids.as_mut() else {
                return Ok(());
            };
            if allowed_book_ids
                .iter()
                .any(|candidate| candidate == book_id)
            {
                return Ok(());
            }
            allowed_book_ids.push(book_id.to_string());
            Ok(())
        })
        .await
}

pub(crate) async fn liberate_all_libation_books(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<JobCreated>, ApiError> {
    if auth.libation_access != LibationAccess::Direct {
        return Err(ApiError::forbidden(
            "This administrator must request approval for Libation downloads.",
        ));
    }
    start_all_libation_downloads(state).await
}

pub(crate) async fn start_all_libation_downloads(
    state: AppState,
) -> Result<Json<JobCreated>, ApiError> {
    if !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation CLI was not found. Set libation_cli_path in server.config or put libationcli on PATH.",
        ));
    }

    let worker_shutdown = state.shutdown.subscribe();
    let completion_shutdown = state.shutdown.subscribe();
    let (job_id, created) = create_queued_job(&state, "libation-liberate-all", None).await;
    if !created {
        return Ok(Json(JobCreated { job_id }));
    }
    let stored = state
        .libation_refreshes
        .mutate(|store| {
            store.bulk_download_pending = true;
            store.bulk_download_job_id = Some(job_id.clone());
            Ok(())
        })
        .await;
    if let Err(error) = stored {
        update_job_finished(&state, &job_id, "failed", None, Some(error.message.clone())).await;
        return Err(error);
    }
    let state_for_job = state.clone();
    let job_id_for_task = job_id.clone();
    tokio::spawn(run_job(state.clone(), job_id.clone(), async move {
        if !crate::libation_recovery::wait_for_library(&state_for_job, worker_shutdown).await {
            return;
        }
        let _libation_guard = acquire_libation_job_lock(&state_for_job).await;
        update_job_running(&state_for_job, &job_id_for_task).await;
        update_job_output(
            &state_for_job,
            &job_id_for_task,
            "Starting Libation library scan before downloading all books.\n",
        )
        .await;
        fill_libation_exports(&state_for_job).await;

        let profiles = all_libation_profiles(&state_for_job).await;
        let mut failures = Vec::new();
        let mut exit_code = Some(0);
        for profile in profiles {
            update_job_output(
                &state_for_job,
                &job_id_for_task,
                &format!("\nScanning {}.\n", profile.name),
            )
            .await;
            if !profile.managed {
                if let Err(error) =
                    preserve_unscanned_legacy_ownership(&state_for_job, &profile).await
                {
                    failures.push(format!(
                        "Could not preserve existing {} ownership: {}",
                        profile.name, error.message
                    ));
                }
                // Libation has no account selector for `liberate`. In a shared
                // database, scan and download each account's ASINs before
                // scanning the next account changes their recorded owner.
                let accounts = match list_libation_accounts(&profile.config).await {
                    Ok(accounts) => accounts,
                    Err(LibationAccountListError::Failed(output)) => {
                        exit_code = output.status.code();
                        append_job_command_output(&state_for_job, &job_id_for_task, &output).await;
                        failures.push(format!("Could not list {} accounts", profile.name));
                        continue;
                    }
                    Err(LibationAccountListError::Run(error)) => {
                        exit_code = None;
                        failures.push(format!("Could not list {} accounts: {error}", profile.name));
                        continue;
                    }
                };
                let mut seen = HashSet::new();
                let enabled = accounts
                    .iter()
                    .filter(|account| {
                        account.scan_library && seen.insert(account.account_id.to_ascii_lowercase())
                    })
                    .collect::<Vec<_>>();
                if enabled.is_empty() {
                    failures.push(format!("No enabled Audible accounts in {}", profile.name));
                    continue;
                }
                for account in enabled {
                    let name = account.name.as_deref().unwrap_or(&account.account_id);
                    update_job_output(
                        &state_for_job,
                        &job_id_for_task,
                        &format!("Scanning {name}.\n"),
                    )
                    .await;
                    let scanned = run_libation(
                        &profile.config,
                        vec!["scan".to_string(), account.account_id.clone()],
                    )
                    .await;
                    match scanned {
                        Ok(output) if output.status.success() => {
                            append_job_command_output(&state_for_job, &job_id_for_task, &output)
                                .await;
                        }
                        Ok(output) => {
                            exit_code = output.status.code();
                            append_job_command_output(&state_for_job, &job_id_for_task, &output)
                                .await;
                            failures.push(format!("{name} scan failed"));
                            continue;
                        }
                        Err(error) => {
                            exit_code = None;
                            failures.push(format!("{name} scan failed: {error}"));
                            continue;
                        }
                    }
                    let ownership =
                        match capture_legacy_ownership(&profile, &account.account_id, &accounts)
                            .await
                        {
                            Ok(ownership) => ownership,
                            Err(error) => {
                                failures.push(format!("Could not read {name} library: {error}"));
                                continue;
                            }
                        };
                    let mut asins = ownership
                        .values()
                        .flat_map(|row| row.asins.iter())
                        .filter_map(|asin| normalize_asin(asin))
                        .collect::<Vec<_>>();
                    asins.sort_unstable();
                    asins.dedup();
                    if let Err(error) = record_legacy_ownership(&state_for_job, ownership).await {
                        failures.push(format!(
                            "Could not save {name} ownership: {}",
                            error.message
                        ));
                        continue;
                    }
                    update_job_output(
                        &state_for_job,
                        &job_id_for_task,
                        &format!("Downloading remaining books from {name}.\n"),
                    )
                    .await;
                    for asin in &asins {
                        match crate::libation_download::download_title(
                            &state_for_job,
                            &profile.config,
                            asin,
                        )
                        .await
                        {
                            Ok(output) if output.status.success() => {
                                append_job_command_output(
                                    &state_for_job,
                                    &job_id_for_task,
                                    &output,
                                )
                                .await;
                            }
                            Ok(output) => {
                                exit_code = output.status.code();
                                append_job_command_output(
                                    &state_for_job,
                                    &job_id_for_task,
                                    &output,
                                )
                                .await;
                                failures.push(format!("{name} download failed"));
                            }
                            Err(error) => {
                                exit_code = None;
                                failures.push(format!("{name} download failed: {error}"));
                            }
                        }
                    }
                }
                continue;
            }
            let mut scanned_any = false;
            for attempt in scan_libation_profile(&profile).await {
                let name = attempt.account.as_deref().unwrap_or(&profile.name);
                if let Some(account) = &attempt.account {
                    update_job_output(
                        &state_for_job,
                        &job_id_for_task,
                        &format!("Scanning {account}.\n"),
                    )
                    .await;
                }
                match attempt.result {
                    Ok(output) if output.status.success() => {
                        scanned_any = true;
                        append_job_command_output(&state_for_job, &job_id_for_task, &output).await;
                        if let Some(ownership) = attempt.ownership
                            && let Err(error) =
                                record_legacy_ownership(&state_for_job, ownership).await
                        {
                            failures.push(format!(
                                "Could not save {name} ownership: {}",
                                error.message
                            ));
                        }
                        if profile.managed {
                            mark_managed_libation_account_refreshed(&state_for_job, &profile.id)
                                .await;
                        }
                    }
                    Ok(output) => {
                        exit_code = output.status.code();
                        append_job_command_output(&state_for_job, &job_id_for_task, &output).await;
                        failures.push(format!("{name} scan failed"));
                    }
                    Err(error) => {
                        exit_code = None;
                        failures.push(format!("{name} scan failed: {error}"));
                    }
                }
            }
            if !scanned_any {
                continue;
            }

            update_job_output(
                &state_for_job,
                &job_id_for_task,
                &format!("Downloading remaining books from {}.\n", profile.name),
            )
            .await;
            let books = match export_libation_books(&profile).await {
                Ok(books) => books,
                Err(error) => {
                    failures.push(format!(
                        "Could not read {} library: {}",
                        profile.name, error.message
                    ));
                    continue;
                }
            };
            for book in books {
                match crate::libation_download::download_title(
                    &state_for_job,
                    &profile.config,
                    &book.asin,
                )
                .await
                {
                    Ok(output) if output.status.success() => {
                        append_job_command_output(&state_for_job, &job_id_for_task, &output).await;
                    }
                    Ok(output) => {
                        exit_code = output.status.code();
                        append_job_command_output(&state_for_job, &job_id_for_task, &output).await;
                        failures.push(format!("{} download failed", profile.name));
                    }
                    Err(error) => {
                        exit_code = None;
                        failures.push(format!("{} download failed: {error}", profile.name));
                    }
                }
            }
        }
        invalidate_libation_export_cache(&state_for_job).await;
        if let Err(error) = rescan_library(&state_for_job).await {
            failures.push(format!("Local library rescan failed: {error}"));
        }
        if failures.is_empty() {
            record_successful_libation_scan(&state_for_job).await;
            update_job_finished(
                &state_for_job,
                &job_id_for_task,
                "completed",
                exit_code,
                None,
            )
            .await;
        } else {
            update_job_finished(
                &state_for_job,
                &job_id_for_task,
                "failed",
                exit_code,
                Some(failures.join(". ")),
            )
            .await;
        }
    }));

    let completion_state = state.clone();
    let completion_job = job_id.clone();
    tokio::spawn(async move {
        if !crate::libation_recovery::wait_for_terminal(
            &completion_state,
            &completion_job,
            completion_shutdown,
        )
        .await
        {
            return;
        }
        if let Err(error) = completion_state
            .libation_refreshes
            .mutate(|store| {
                if store.bulk_download_job_id.as_deref() == Some(&completion_job) {
                    store.bulk_download_pending = false;
                    store.bulk_download_job_id = None;
                }
                Ok(())
            })
            .await
        {
            tracing::warn!("could not save bulk Libation completion: {}", error.message);
        }
    });
    Ok(Json(JobCreated { job_id }))
}
