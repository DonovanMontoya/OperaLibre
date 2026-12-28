use super::*;

#[cfg(unix)]
fn random_test_password() -> String {
    general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<12>())
}

#[cfg(unix)]
#[tokio::test]
async fn concurrent_first_run_setup_creates_only_one_owner() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let first = super::setup_admin(
        super::State(state.clone()),
        super::ConnectInfo("127.0.0.1:41001".parse().unwrap()),
        super::HeaderMap::new(),
        super::Json(super::SetupRequest {
            username: "first-owner".to_string(),
            password: random_test_password(),
            setup_token: None,
        }),
    );
    let second = super::setup_admin(
        super::State(state.clone()),
        super::ConnectInfo("127.0.0.1:41002".parse().unwrap()),
        super::HeaderMap::new(),
        super::Json(super::SetupRequest {
            username: "second-owner".to_string(),
            password: random_test_password(),
            setup_token: None,
        }),
    );

    let (first_result, second_result) = tokio::join!(first, second);
    assert_ne!(first_result.is_ok(), second_result.is_ok());
    let users = state.users.read().await;
    assert_eq!(users.users.len(), 1);
    assert!(users.users[0].is_owner);
    assert!(users.users[0].is_admin);
}

/// Calls setup_admin as a forwarded remote client (loopback peer plus
/// `x-forwarded-for`), the scaffold shared by the per-mode setup tests below.
#[cfg(unix)]
async fn attempt_forwarded_setup(
    state: &super::AppState,
    forwarded_for: &str,
    username: &str,
    setup_token: Option<&str>,
) -> Result<(), super::ApiError> {
    let mut headers = super::HeaderMap::new();
    headers.insert("x-forwarded-for", forwarded_for.parse().unwrap());
    super::setup_admin(
        super::State(state.clone()),
        super::ConnectInfo("127.0.0.1:41001".parse().unwrap()),
        headers,
        super::Json(super::SetupRequest {
            username: username.to_string(),
            password: random_test_password(),
            setup_token: setup_token.map(str::to_string),
        }),
    )
    .await
    .map(|_| ())
}

#[cfg(unix)]
#[tokio::test]
async fn first_run_setup_rejects_remote_clients() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let result = attempt_forwarded_setup(&state, "203.0.113.9", "remote-owner", None).await;
    let error = match result {
        Ok(_) => panic!("remote setup unexpectedly succeeded"),
        Err(error) => error,
    };
    assert_eq!(error.status, super::StatusCode::FORBIDDEN);
    assert!(state.users.read().await.users.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn remote_first_run_setup_requires_the_bootstrap_token() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = fake_libation_state(root.path());
    state.deployment_mode = super::DeploymentMode::Proxy;
    *state.setup_token.lock().await = Some(super::SetupToken::new(
        "one-time-secret",
        super::unix_now_seconds(),
    ));

    let result = attempt_forwarded_setup(
        &state,
        "203.0.113.9",
        "remote-owner",
        Some("one-time-secret"),
    )
    .await;

    assert!(result.is_ok());
    assert!(state.setup_token.lock().await.is_none());
    assert!(state.users.read().await.users[0].is_owner);
}

#[cfg(unix)]
#[tokio::test]
async fn lan_remote_first_run_setup_needs_no_token() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = fake_libation_state(root.path());
    state.deployment_mode = super::DeploymentMode::Lan;

    let result = attempt_forwarded_setup(&state, "192.168.1.20", "lan-owner", None).await;

    assert!(result.is_ok());
    assert!(state.users.read().await.users[0].is_owner);
}

/// With `require_setup_token` on, a LAN server minted a token at startup, and
/// setup without it is refused wherever the caller is.
#[cfg(unix)]
#[tokio::test]
async fn lan_first_run_setup_requires_the_token_when_the_operator_asks_for_one() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = fake_libation_state(root.path());
    state.deployment_mode = super::DeploymentMode::Lan;
    *state.setup_token.lock().await = Some(super::SetupToken::new(
        "one-time-secret",
        super::unix_now_seconds(),
    ));

    for token in [None, Some("a-guess")] {
        let error = attempt_forwarded_setup(&state, "192.168.1.20", "stranger", token)
            .await
            .expect_err("setup succeeded without the token");
        assert_eq!(error.status, super::StatusCode::FORBIDDEN);
    }
    assert!(state.users.read().await.users.is_empty());

    attempt_forwarded_setup(&state, "203.0.113.9", "owner", Some("one-time-secret"))
        .await
        .expect("the token holder could not claim the server");
    assert!(state.setup_token.lock().await.is_none());
    assert!(state.users.read().await.users[0].is_owner);
}

#[cfg(unix)]
#[tokio::test]
async fn only_owners_can_manage_admin_roles_and_permissions() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state
        .users
        .mutate(|users| {
            users.users = vec![
                stored_user("owner", true, true),
                stored_user("admin", true, false),
                stored_user("reader", false, false),
            ];
            Ok(())
        })
        .await
        .unwrap();

    let promoted = super::update_user_role(
        super::State(state.clone()),
        super::OwnerUser,
        super::Path("reader".to_string()),
        super::Json(super::UpdateUserRoleRequest {
            is_admin: true,
            is_owner: false,
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(promoted.is_admin);
    assert!(!promoted.is_owner);

    let access_denied = super::update_libation_access(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path("reader".to_string()),
        super::Json(super::UpdateLibationAccessRequest {
            libation_access: super::LibationAccess::Direct,
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(access_denied.status, super::StatusCode::FORBIDDEN);

    let approver = super::update_libation_approval(
        super::State(state.clone()),
        super::OwnerUser,
        super::Path("reader".to_string()),
        super::Json(super::UpdateLibationApprovalRequest {
            can_approve_libation_requests: true,
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(approver.can_approve_libation_requests);

    let final_owner = super::update_user_role(
        super::State(state),
        super::OwnerUser,
        super::Path("owner".to_string()),
        super::Json(super::UpdateUserRoleRequest {
            is_admin: true,
            is_owner: false,
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(final_owner.status, super::StatusCode::CONFLICT);
}

#[cfg(unix)]
#[tokio::test]
async fn approval_requests_are_deduplicated_and_can_be_declined() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let asin = "B000TEST10".to_string();
    std::fs::write(
        root.path().join("libation-export.json"),
        format!(r#"[{{"Audible Product Id":"{asin}","Title":"Requested title"}}]"#),
    )
    .unwrap();
    let create = || {
        super::create_libation_download_request(
            super::State(state.clone()),
            super::Extension(approval_reader()),
            super::Path(asin.clone()),
            super::Json(super::CreateLibationDownloadRequest { profile_id: None }),
        )
    };
    let first = create().await.unwrap().0;
    let second = create().await.unwrap().0;
    assert_eq!(first.id, second.id);
    assert_eq!(state.libation_requests.read().await.requests.len(), 1);

    let declined = super::decide_libation_download_request(
        super::State(state.clone()),
        super::LibationApprover(admin_user()),
        super::Path(first.id),
        super::Json(super::DecideLibationDownloadRequest { approved: false }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(declined.status, "rejected");
}

#[cfg(unix)]
#[tokio::test]
async fn readers_get_three_libation_refreshes_per_hour_while_admins_are_unlimited() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());

    for _ in 0..super::DEFAULT_LIBATION_READER_REFRESHES_PER_HOUR {
        let created = super::sync_libation_library(
            super::State(state.clone()),
            super::Extension(approval_reader()),
        )
        .await
        .unwrap()
        .0;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let status = state
                .jobs
                .read()
                .await
                .get(&created.job_id)
                .map(|job| job.status.clone());
            if status.as_deref() == Some("completed") {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "reader refresh did not complete"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    let limited = super::sync_libation_library(
        super::State(state.clone()),
        super::Extension(approval_reader()),
    )
    .await
    .unwrap_err();
    assert_eq!(limited.status, super::StatusCode::TOO_MANY_REQUESTS);

    // The slot is reserved before the job is created, so a refused refresh
    // must be rejected before anything is recorded. A refusal that still
    // banked a timestamp would push the reader further past the quota on
    // every retry.
    let reader_id = approval_reader().id;
    let recorded = state
        .libation_refreshes
        .read()
        .await
        .manual_refreshes
        .get(&reader_id)
        .map(|timestamps| timestamps.len())
        .unwrap_or(0);
    assert_eq!(
        recorded as u64,
        super::DEFAULT_LIBATION_READER_REFRESHES_PER_HOUR,
        "a refused refresh consumed a slot"
    );

    let admin_first =
        super::sync_libation_library(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    let admin_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let status = state
            .jobs
            .read()
            .await
            .get(&admin_first.job_id)
            .map(|job| job.status.clone());
        if status.as_deref() == Some("completed") {
            break;
        }
        assert!(
            tokio::time::Instant::now() < admin_deadline,
            "administrator refresh did not complete"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let admin_second =
        super::sync_libation_library(super::State(state), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    assert_ne!(admin_first.job_id, admin_second.job_id);
}

#[cfg(unix)]
#[tokio::test]
async fn simultaneous_reader_refreshes_join_before_spending_the_quota() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = fake_libation_state(root.path());
    state.libation_config.reader_refreshes_per_hour = 1;

    // Start both calls together. The reservation lock makes the first publish
    // its queued job before the second checks the one-refresh quota.
    let gate = state.libation_refresh_reservation_lock.lock().await;
    let first_state = state.clone();
    let second_state = state.clone();
    let first = tokio::spawn(async move {
        super::sync_libation_library(
            super::State(first_state),
            super::Extension(approval_reader()),
        )
        .await
    });
    let second = tokio::spawn(async move {
        super::sync_libation_library(
            super::State(second_state),
            super::Extension(approval_reader()),
        )
        .await
    });
    drop(gate);

    let first = first.await.unwrap().unwrap().0;
    let second = second.await.unwrap().unwrap().0;
    assert_eq!(first.job_id, second.job_id);
    assert_eq!(
        state
            .libation_refreshes
            .read()
            .await
            .manual_refreshes
            .get(&approval_reader().id)
            .map(Vec::len),
        Some(1),
    );
}

#[cfg(unix)]
#[tokio::test]
async fn four_libation_downloads_are_serialized_and_keep_their_targets() {
    let root = tempfile::tempdir().unwrap();
    let (state, log_path) = fake_libation_state(root.path());
    let asins = ["B000TEST01", "B000TEST02", "B000TEST03", "B000TEST04"];

    for asin in asins {
        let _ = super::liberate_libation_book(
            super::State(state.clone()),
            super::Extension(admin_user()),
            super::Path(asin.to_string()),
        )
        .await
        .unwrap();
    }

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let jobs = state.jobs.read().await;
        let running = jobs.values().filter(|job| job.status == "running").count();
        let queued = jobs.values().filter(|job| job.status == "queued").count();
        assert!(
            running <= 1,
            "Libation jobs overlapped: {running} were running"
        );
        if running == 1 && queued >= 3 {
            break;
        }
        drop(jobs);
        assert!(
            tokio::time::Instant::now() < deadline,
            "jobs never entered the expected queue"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    let state_for_export = state.clone();
    let export_task = tokio::spawn(async move {
        let _ = super::list_libation_books(
            super::State(state_for_export),
            super::Extension(admin_user()),
        )
        .await
        .unwrap();
    });

    loop {
        let jobs = state.jobs.read().await;
        let running = jobs.values().filter(|job| job.status == "running").count();
        let finished = jobs
            .values()
            .filter(|job| matches!(job.status.as_str(), "completed" | "failed"))
            .count();
        assert!(
            running <= 1,
            "Libation jobs overlapped: {running} were running"
        );
        if finished == asins.len() {
            break;
        }
        drop(jobs);
        assert!(
            tokio::time::Instant::now() < deadline,
            "four-download queue timed out"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    export_task.await.unwrap();

    let jobs = state.jobs.read().await;
    assert_eq!(jobs.len(), asins.len());
    for asin in asins {
        let job = jobs
            .values()
            .find(|job| {
                job.target_id
                    .as_deref()
                    .is_some_and(|target| target == asin || target.ends_with(&format!(":{asin}")))
            })
            .unwrap();
        assert_eq!(
            job.status, "completed",
            "{asin} ended with {:?}; output: {}",
            job.error, job.output
        );
    }
    drop(jobs);

    let lines = std::fs::read_to_string(log_path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    // Each download now exports ownership before trying any account, and the
    // concurrent listing answers from the first of those exports instead of
    // waiting to run its own. Every command stays serialized.
    assert_eq!(lines.len(), asins.len() * 4);
    for pair in lines.as_chunks::<2>().0 {
        assert!(pair[0].starts_with("start "));
        assert_eq!(pair[1], pair[0].replacen("start ", "end ", 1));
    }

    let library = state.library.read().await;
    for asin in asins {
        assert!(
            library
                .books
                .iter()
                .any(|book| book.asin.as_deref() == Some(asin)),
            "{asin} was not present after the queued downloads finished"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn successful_libation_exit_without_a_decrypted_book_is_failed() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let asin = "B000FAIL00";
    let created = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path(asin.to_string()),
    )
    .await
    .unwrap()
    .0;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let jobs = state.jobs.read().await;
        let job = jobs.get(&created.job_id).unwrap();
        if job.status == "failed" {
            assert!(
                job.error
                    .as_deref()
                    .unwrap_or_default()
                    .contains("was not found")
            );
            break;
        }
        drop(jobs);
        assert!(
            tokio::time::Instant::now() < deadline,
            "failed decrypt was never reported"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn libation_throttle_is_reported_instead_of_a_misleading_rescan_error() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let created = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path("B000THROT0".to_string()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "failed");
    assert!(job.error.unwrap().contains("Audible is throttling"));
}

#[cfg(unix)]
pub(super) async fn wait_for_finished_job(
    state: &super::AppState,
    job_id: &str,
) -> super::JobStatus {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let job = state.jobs.read().await.get(job_id).cloned().unwrap();
        if job.status == "completed" || job.status == "failed" {
            return job;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "job {job_id} never finished"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_reader_download_grants_only_books_the_audible_account_owns() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let owned = "B000OWNED1";
    let elsewhere = "B000ELSE01";
    for asin in [owned, elsewhere] {
        let folder = state
            .libation_config
            .library_root
            .join(format!("Test [{asin}]"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(
            root.path().join("template.wav"),
            folder.join(format!("Test [{asin}].wav")),
        )
        .unwrap();
    }
    super::rescan_library(&state).await.unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        format!(r#"[{{"Audible Product Id":"{owned}","Title":"Owned"}}]"#),
    )
    .unwrap();

    let mut reader = stored_user("reader", false, false);
    reader.allowed_book_ids = Some(Vec::new());
    reader.libation_access = super::LibationAccess::Direct;
    state
        .users
        .mutate(move |users| {
            users.users = vec![stored_user("owner", true, true), reader];
            Ok(())
        })
        .await
        .unwrap();
    let auth = super::AuthUser {
        id: "reader".to_string(),
        username: "reader".to_string(),
        is_admin: false,
        is_owner: false,
        can_approve_libation_requests: false,
        allowed_book_ids: Some(Vec::new()),
        libation_access: super::LibationAccess::Direct,
        share_progress: true,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
    };
    let granted = || async {
        state.users.read().await.users[1]
            .allowed_book_ids
            .clone()
            .unwrap_or_default()
    };

    // A book already in the catalogue, but not in the Audible account: naming
    // its ASIN must not hand it over.
    let refused = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(auth.clone()),
        super::Path(elsewhere.to_string()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &refused.job_id).await;
    assert_eq!(job.status, "failed");
    assert!(granted().await.is_empty());

    let accepted = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(auth),
        super::Path(owned.to_string()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &accepted.job_id).await;
    assert_eq!(job.status, "completed");
    let owned_book_id =
        super::find_book_id_by_asin(&state.library.read().await.books, owned).unwrap();
    assert_eq!(granted().await, vec![owned_book_id]);
}

#[cfg(unix)]
#[tokio::test]
async fn approved_download_reports_grant_outcome_after_liberation() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let mut reader = stored_user("reader", false, false);
    reader.allowed_book_ids = Some(Vec::new());
    state
        .users
        .mutate(move |users| {
            users.users = vec![stored_user("owner", true, true), reader];
            Ok(())
        })
        .await
        .unwrap();

    for (asin, export, expected_status) in [
        ("B000GRANT1", "not valid JSON".to_string(), "failed"),
        (
            "B000GRANT2",
            r#"[{"Audible Product Id":"B000GRANT2","Title":"Owned"}]"#.to_string(),
            "completed",
        ),
    ] {
        // The request needs the title in the library; the export read when
        // the grant confirms ownership is the one under test.
        std::fs::write(
            root.path().join("libation-export.json"),
            format!(r#"[{{"Audible Product Id":"{asin}","Title":"Owned"}}]"#),
        )
        .unwrap();
        let request = super::create_libation_download_request(
            super::State(state.clone()),
            super::Extension(approval_reader()),
            super::Path(asin.to_string()),
            super::Json(super::CreateLibationDownloadRequest { profile_id: None }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(request.title, "Owned");
        std::fs::write(root.path().join("libation-export.json"), export).unwrap();
        super::invalidate_libation_export_cache(&state).await;
        let approved = super::decide_libation_download_request(
            super::State(state.clone()),
            super::LibationApprover(admin_user()),
            super::Path(request.id.clone()),
            super::Json(super::DecideLibationDownloadRequest { approved: true }),
        )
        .await
        .unwrap()
        .0;
        let job_id = approved.job_id.unwrap();
        let job = wait_for_finished_job(&state, &job_id).await;
        assert_eq!(job.kind, "libation-access-grant");
        assert_eq!(job.status, expected_status);
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let status = state
                .libation_requests
                .read()
                .await
                .requests
                .iter()
                .find(|item| item.id == request.id)
                .unwrap()
                .status
                .clone();
            if status == expected_status {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "request never finished"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let book_id = super::find_book_id_by_asin(&state.library.read().await.books, asin).unwrap();
        let granted = state.users.read().await.users[1]
            .allowed_book_ids
            .clone()
            .unwrap();
        assert_eq!(granted.contains(&book_id), expected_status == "completed");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn duplicate_download_requests_share_the_active_job() {
    let root = tempfile::tempdir().unwrap();
    let (state, log_path) = fake_libation_state(root.path());
    let asin = "B000TEST09";
    let first = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path(asin.to_string()),
    )
    .await
    .unwrap()
    .0;
    let second = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path(asin.to_string()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(first.job_id, second.job_id);

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let jobs = state.jobs.read().await;
        let job = jobs.get(&first.job_id).unwrap();
        if job.status == "completed" {
            assert_eq!(jobs.len(), 1);
            break;
        }
        drop(jobs);
        assert!(
            tokio::time::Instant::now() < deadline,
            "deduplicated download timed out"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let starts = std::fs::read_to_string(log_path)
        .unwrap()
        .lines()
        .filter(|line| *line == format!("start {asin}"))
        .count();
    assert_eq!(starts, 1, "the same title was decrypted more than once");
}

#[test]
fn prune_finished_jobs_keeps_active_and_newest() {
    let mut jobs = std::collections::HashMap::new();
    for index in 0..(super::MAX_TRACKED_JOBS + 10) {
        let id = format!("job-{index}");
        jobs.insert(
            id.clone(),
            super::JobStatus {
                resume_pending: false,
                queue_position: None,
                pause_requested: false,
                id,
                kind: "test".to_string(),
                target_id: None,
                status: match index {
                    0 => "running",
                    1 => "queued",
                    _ => "completed",
                }
                .to_string(),
                started_at: index.to_string(),
                running_at: None,
                finished_at: None,
                exit_code: None,
                output: String::new(),
                error: None,
                progress: None,
                chapters: Vec::new(),
                failed_chapters: Vec::new(),
                cause: None,
                heard_language: None,
            },
        );
    }
    super::prune_finished_jobs(&mut jobs);
    assert_eq!(jobs.len(), super::MAX_TRACKED_JOBS);
    // Active jobs survive even though they are the oldest.
    assert!(jobs.contains_key("job-0"));
    assert!(jobs.contains_key("job-1"));
    // The oldest finished jobs are the ones dropped.
    assert!(!jobs.contains_key("job-2"));
    assert!(jobs.contains_key(&format!("job-{}", super::MAX_TRACKED_JOBS + 9)));
}

#[test]
fn job_list_summaries_bound_output_without_breaking_unicode() {
    // Both cutoffs fall inside a multibyte character. Use different tails
    // and populate the optional metadata to catch dropped or swapped fields.
    let tail = |suffix: &str| {
        let padding = "x".repeat(super::JOB_LIST_OUTPUT_BYTES - 1 - suffix.len());
        format!("{padding}{suffix}")
    };
    let output_tail = tail("résumé ");
    let error_tail = tail("échec");
    let chapter = super::JobChapter {
        index: 2,
        label: "Résumé".into(),
        cause: None,
    };
    let cause = Some(super::sync_report::Cause::LanguageMismatch);
    let job = super::JobStatus {
        resume_pending: true,
        queue_position: Some(3),
        pause_requested: true,
        id: "job-output".to_string(),
        kind: "test".to_string(),
        target_id: Some("book".into()),
        status: "failed".to_string(),
        started_at: "1".to_string(),
        running_at: Some("2".to_string()),
        finished_at: Some("3".to_string()),
        exit_code: Some(1),
        output: format!("previous output 🎧{output_tail}"),
        error: Some(format!("previous error é{error_tail}")),
        progress: Some(super::JobProgress::new("Aligning").steps(1, 3)),
        chapters: vec![chapter.clone()],
        failed_chapters: vec![super::JobChapter { cause, ..chapter }],
        cause,
        heard_language: Some("fr".into()),
    };

    let summary = super::job_for_list(&job);
    let expected = super::JobStatus {
        output: output_tail,
        error: Some(error_tail),
        ..job
    };
    assert_eq!(summary.resume_pending, expected.resume_pending);
    assert_eq!(
        serde_json::to_value(summary).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

#[test]
fn job_timestamps_advance_when_the_clock_value_is_already_used() {
    let mut jobs = std::collections::HashMap::new();
    let latest = super::unix_now_millis().saturating_add(10_000);
    jobs.insert(
        "latest".to_string(),
        super::JobStatus {
            resume_pending: false,
            queue_position: None,
            pause_requested: false,
            id: "latest".to_string(),
            kind: "test".to_string(),
            target_id: None,
            status: "running".to_string(),
            started_at: latest.to_string(),
            running_at: Some(latest.to_string()),
            finished_at: None,
            exit_code: None,
            output: String::new(),
            error: None,
            progress: None,
            chapters: Vec::new(),
            failed_chapters: Vec::new(),
            cause: None,
            heard_language: None,
        },
    );

    assert_eq!(super::next_job_timestamp(&jobs), latest + 1);
}

#[cfg(unix)]
#[tokio::test]
async fn queued_jobs_record_when_they_begin_running() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let (job_id, created) = super::create_queued_job(&state, "test", None).await;
    assert!(created);
    assert!(state.jobs.read().await[&job_id].running_at.is_none());

    super::update_job_running(&state, &job_id).await;

    let jobs = state.jobs.read().await;
    let job = &jobs[&job_id];
    assert_eq!(job.status, "running");
    assert!(job.running_at.is_some());
}

#[test]
fn sessions_expire_after_max_age() {
    let session = Session {
        user_id: "user".to_string(),
        created_at: 1_000,
        media_token_hash: String::new(),
    };
    assert!(!session.is_expired(1_000 + super::SESSION_COOKIE_MAX_AGE_SECONDS));
    assert!(session.is_expired(1_001 + super::SESSION_COOKIE_MAX_AGE_SECONDS));
}

#[test]
fn new_sessions_prune_oldest_sessions_for_the_user() {
    let mut sessions = (0..super::MAX_SESSIONS_PER_USER)
        .map(|index| {
            (
                format!("token-{index}"),
                Session {
                    user_id: "reader".to_string(),
                    created_at: 1_000 + index as u64,
                    media_token_hash: String::new(),
                },
            )
        })
        .collect::<std::collections::HashMap<_, _>>();
    super::prune_sessions_for_new_session(&mut sessions, "reader", 2_000);
    assert_eq!(sessions.len(), super::MAX_SESSIONS_PER_USER - 1);
    assert!(!sessions.contains_key("token-0"));
    assert!(sessions.contains_key(&format!("token-{}", super::MAX_SESSIONS_PER_USER - 1)));
}

#[test]
fn password_changes_revoke_other_sessions() {
    let mut sessions = std::collections::HashMap::from([
        (
            "current".to_string(),
            Session {
                user_id: "reader".to_string(),
                created_at: 1,
                media_token_hash: String::new(),
            },
        ),
        (
            "stolen".to_string(),
            Session {
                user_id: "reader".to_string(),
                created_at: 2,
                media_token_hash: String::new(),
            },
        ),
        (
            "other-user".to_string(),
            Session {
                user_id: "other".to_string(),
                created_at: 3,
                media_token_hash: String::new(),
            },
        ),
    ]);

    super::revoke_password_change_sessions(&mut sessions, "reader", Some("current"));
    assert!(sessions.contains_key("current"));
    assert!(!sessions.contains_key("stolen"));
    assert!(sessions.contains_key("other-user"));

    super::revoke_password_change_sessions(&mut sessions, "reader", None);
    assert!(!sessions.contains_key("current"));
    assert!(sessions.contains_key("other-user"));
}

#[tokio::test]
async fn temporary_download_is_removed_after_stream_file_closes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("download.zip");
    std::fs::write(&path, b"zip bytes").unwrap();
    let file = super::fs::File::open(&path).await.unwrap();
    let permit = super::Arc::new(super::Semaphore::new(1))
        .acquire_owned()
        .await
        .unwrap();

    drop(super::RemoveOnDropFile::new(file, path.clone(), permit));

    assert!(!path.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn atomic_state_files_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sessions.json");
    super::write_json_atomic(&path, &serde_json::json!({ "token": "secret" }))
        .await
        .unwrap();
    assert_eq!(
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[tokio::test]
async fn atomic_write_leaves_no_temp_files_and_round_trips() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("nested").join("progress.json");
    let stored = serde_json::json!({ "user::book": { "positionSeconds": 1234.5 } });

    super::write_json_atomic(&path, &stored).await.unwrap();

    let reread: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(reread, stored);

    // The temporary file is renamed, never left behind, so a later scan of
    // the data directory cannot mistake a partial write for a real store.
    let strays = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .count();
    assert_eq!(strays, 0);
}

#[tokio::test]
async fn atomic_write_replaces_existing_store_without_truncating() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("progress.json");

    super::write_json_atomic(&path, &serde_json::json!({ "a": 1, "b": 2 }))
        .await
        .unwrap();
    // A shorter payload must fully replace the longer one rather than
    // overwriting its prefix and leaving trailing bytes behind.
    super::write_json_atomic(&path, &serde_json::json!({ "a": 1 }))
        .await
        .unwrap();

    let reread: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(reread, serde_json::json!({ "a": 1 }));
}
