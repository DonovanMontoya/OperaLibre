use super::*;

pub(crate) async fn libation_status(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<LibationStatus>, ApiError> {
    Ok(Json(read_libation_status(&state, &auth).await))
}

pub(crate) async fn get_libation_access(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Json<LibationAccessResponse> {
    Json(LibationAccessResponse {
        enabled: state.libation_config.enabled(),
        libation_access: if auth.is_owner {
            LibationAccess::Direct
        } else {
            auth.libation_access
        },
        auto_refresh_hours: state.libation_config.auto_refresh_hours,
        manual_refreshes_per_hour: state.libation_config.reader_refreshes_per_hour,
    })
}

pub(crate) async fn list_libation_requests(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Json<Vec<LibationDownloadRequest>> {
    let requests = state.libation_requests.read().await;
    let mut visible = requests
        .requests
        .iter()
        .filter(|request| auth.can_approve_libation_requests || request.user_id == auth.id)
        .cloned()
        .collect::<Vec<_>>();
    visible.sort_by_key(|request| {
        (
            request.status != "pending",
            std::cmp::Reverse(request.requested_at.clone()),
        )
    });
    Json(visible)
}

pub(crate) async fn create_libation_download_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(asin): Path<String>,
    Json(payload): Json<CreateLibationDownloadRequest>,
) -> Result<Json<LibationDownloadRequest>, ApiError> {
    if auth.libation_access != LibationAccess::Approval {
        return Err(ApiError::bad_request(
            "This account can start Libation downloads without an approval request.",
        ));
    }
    if !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation is not configured on this server.",
        ));
    }
    let asin = normalize_asin(&asin)
        .ok_or_else(|| ApiError::bad_request("Invalid Audible product id."))?;
    let registration_guard = state.libation_account_registration_lock.lock().await;
    let profile_id = payload.profile_id.as_deref().unwrap_or("legacy");
    let profile = find_libation_profile(&state, profile_id)
        .await
        .ok_or(ApiError::not_found("Audible account not found."))?;
    let profile = resolve_legacy_download_profile(&state, profile, &asin).await?;
    let catalog_id = format!("{}:{asin}", profile.id);
    // The approver decides from this title, so it comes from the account's
    // Audible library rather than from the requester. A reader who could
    // name it could ask for a book hidden from them under a harmless title.
    let title = libation_catalog_title(&state, &profile, &asin)
        .await?
        .ok_or(ApiError::not_found(
            "This title is not in the selected Audible library.",
        ))?;

    let user_id = auth.id.clone();
    let username = auth.username.clone();
    let (request, created) = state
        .libation_requests
        .mutate(move |requests| {
            // Deduplication, the quota check, and the insert all happen inside
            // the lock so two simultaneous requests cannot both pass.
            if let Some(existing) = requests.requests.iter_mut().rev().find(|request| {
                request.user_id == user_id
                    && request.asin == asin
                    && request.profile_id.as_deref().unwrap_or("legacy") == profile.id
                    && (matches!(request.status.as_str(), "pending" | "approved")
                        || (request.status == "failed" && request.decided_by.is_some()))
            }) {
                if existing.status == "failed" {
                    existing.status = "approved".to_string();
                    existing.job_id = None;
                }
                return Ok((existing.clone(), false));
            }
            if requests
                .requests
                .iter()
                .filter(|request| request.user_id == user_id && request.status == "pending")
                .count()
                >= MAX_PENDING_LIBATION_REQUESTS_PER_USER
            {
                return Err(ApiError::too_many_requests(
                    "This reader has too many pending Libation requests.",
                ));
            }
            while requests.requests.len() >= MAX_TRACKED_LIBATION_REQUESTS {
                let Some(index) = requests
                    .requests
                    .iter()
                    .enumerate()
                    .filter(|(_, request)| {
                        !matches!(request.status.as_str(), "pending" | "approved")
                    })
                    .min_by_key(|(_, request)| &request.requested_at)
                    .map(|(index, _)| index)
                else {
                    return Err(ApiError::too_many_requests(
                        "The Libation request queue is full.",
                    ));
                };
                requests.requests.remove(index);
            }
            let request = LibationDownloadRequest {
                id: stable_id(&format!(
                    "libation-request:{}:{}:{}:{}",
                    user_id,
                    profile.id,
                    asin,
                    now_unix_string()
                )),
                user_id,
                username,
                asin,
                profile_id: Some(profile.id),
                profile_name: Some(profile.name),
                catalog_id: Some(catalog_id),
                title,
                status: "pending".to_string(),
                requested_at: now_unix_string(),
                decided_at: None,
                decided_by: None,
                job_id: None,
            };
            requests.requests.push(request.clone());
            Ok((request, true))
        })
        .await?;
    drop(registration_guard);
    // Only a new request is a new wish; a repeat returns the existing one.
    if created {
        note_listening_event(
            &state,
            &auth.id,
            None,
            ListeningEventDetail::BookRequested {
                asin: request.asin.clone(),
                title: request.title.clone(),
            },
        )
        .await;
    }
    if request.status == "approved" && request.job_id.is_none() {
        return attach_approved_libation_download(&state, request).await;
    }
    Ok(Json(request))
}

pub(crate) async fn decide_libation_download_request(
    State(state): State<AppState>,
    LibationApprover(auth): LibationApprover,
    Path(request_id): Path<String>,
    Json(payload): Json<DecideLibationDownloadRequest>,
) -> Result<Json<LibationDownloadRequest>, ApiError> {
    if payload.approved && !state.libation_config.enabled() {
        return Err(ApiError::bad_request(
            "Libation is not configured on this server.",
        ));
    }

    let decider_id = auth.id.clone();
    let decider_name = auth.username.clone();
    let request = state
        .libation_requests
        .mutate(move |requests| {
            let request = requests
                .requests
                .iter_mut()
                .find(|request| request.id == request_id)
                .ok_or(ApiError::not_found("Download request not found."))?;
            if request.user_id == decider_id {
                return Err(ApiError::forbidden(
                    "A requester cannot decide their own Libation request.",
                ));
            }
            if request.status != "pending" {
                return Err(ApiError::conflict(
                    "This download request has already been decided.",
                ));
            }
            request.status = if payload.approved {
                "approved"
            } else {
                "rejected"
            }
            .to_string();
            request.decided_at = Some(now_unix_string());
            request.decided_by = Some(decider_name);
            Ok(request.clone())
        })
        .await?;

    if !payload.approved {
        return Ok(Json(request));
    }

    attach_approved_libation_download(&state, request).await
}

pub(crate) async fn attach_approved_libation_download(
    state: &AppState,
    request: LibationDownloadRequest,
) -> Result<Json<LibationDownloadRequest>, ApiError> {
    let shutdown = state.shutdown.subscribe();
    let created = match start_libation_download_inner(
        state,
        request.profile_id.clone(),
        request.asin.clone(),
        Some(request.user_id.clone()),
    )
    .await
    {
        Ok((created, _)) => created.0,
        Err(error) => {
            state
                .libation_requests
                .mutate(|store| {
                    if let Some(stored) = store
                        .requests
                        .iter_mut()
                        .find(|stored| stored.id == request.id)
                    {
                        stored.status = "failed".to_string();
                        stored.job_id = None;
                    }
                    Ok(())
                })
                .await?;
            return Err(error);
        }
    };
    let response = state
        .libation_requests
        .mutate(|requests| {
            let stored = requests
                .requests
                .iter_mut()
                .find(|item| item.id == request.id)
                .ok_or(ApiError::not_found("Download request not found."))?;
            stored.job_id = Some(created.job_id);
            Ok(stored.clone())
        })
        .await?;
    schedule_libation_request_completion(
        state.clone(),
        response.id.clone(),
        response.job_id.clone().unwrap_or_default(),
        shutdown,
    );
    Ok(Json(response))
}

pub(crate) fn schedule_libation_request_completion(
    state: AppState,
    request_id: String,
    job_id: String,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        if !crate::libation_recovery::wait_for_terminal(&state, &job_id, shutdown).await {
            return;
        }
        let final_status = if state
            .jobs
            .read()
            .await
            .get(&job_id)
            .is_some_and(|job| job.status == "completed")
        {
            "completed"
        } else {
            "failed"
        };
        let stored = state
            .libation_requests
            .mutate(|requests| {
                let Some(request) = requests.requests.iter_mut().find(|request| {
                    request.id == request_id
                        && request.status == "approved"
                        && request.job_id.as_deref() == Some(&job_id)
                }) else {
                    return Ok(false);
                };
                request.status = final_status.to_string();
                Ok(true)
            })
            .await;
        if let Err(error) = stored {
            tracing::warn!(
                "failed to persist Libation request completion: {}",
                error.message
            );
        }
    });
}

pub(crate) fn recover_interrupted_libation_requests(store: &mut LibationRequestStore) -> bool {
    let mut changed = false;
    for request in &mut store.requests {
        if request.status == "approved" {
            changed |= request.job_id.take().is_some();
        }
    }
    changed
}

pub(crate) async fn update_libation_access(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(user_id): Path<String>,
    Json(payload): Json<UpdateLibationAccessRequest>,
) -> Result<Json<UserPublic>, ApiError> {
    let public = state
        .users
        .mutate(|users| {
            let user = users
                .users
                .iter_mut()
                .find(|user| user.id == user_id)
                .ok_or(ApiError::not_found("User not found."))?;
            if user.is_owner {
                return Err(ApiError::bad_request(
                    "Owners always have direct Libation access.",
                ));
            }
            if user.is_admin && !auth.is_owner {
                return Err(ApiError::forbidden(
                    "Only an owner can change an administrator's Libation access.",
                ));
            }
            // Direct access lets an account download from Audible without
            // approval. An administrator held to approval could otherwise
            // grant it to a reader they control and sign in as that reader,
            // so handing it out stays an owner decision (create_user applies
            // the same rule).
            if !auth.is_owner && payload.libation_access == LibationAccess::Direct {
                return Err(ApiError::forbidden(
                    "Only an owner can grant direct Libation access.",
                ));
            }
            user.libation_access = payload.libation_access;
            Ok(UserPublic::from(&*user))
        })
        .await?;
    Ok(Json(public))
}

pub(crate) async fn update_libation_approval(
    State(state): State<AppState>,
    _: OwnerUser,
    Path(user_id): Path<String>,
    Json(payload): Json<UpdateLibationApprovalRequest>,
) -> Result<Json<UserPublic>, ApiError> {
    let public = state
        .users
        .mutate(|users| {
            let user = users
                .users
                .iter_mut()
                .find(|user| user.id == user_id)
                .ok_or(ApiError::not_found("User not found."))?;
            if !user.is_admin && !user.is_owner {
                return Err(ApiError::bad_request(
                    "Only administrators can approve Libation requests.",
                ));
            }
            if user.is_owner && !payload.can_approve_libation_requests {
                return Err(ApiError::bad_request(
                    "Owners always have permission to approve Libation requests.",
                ));
            }
            user.can_approve_libation_requests = payload.can_approve_libation_requests;
            Ok(UserPublic::from(&*user))
        })
        .await?;
    Ok(Json(public))
}
