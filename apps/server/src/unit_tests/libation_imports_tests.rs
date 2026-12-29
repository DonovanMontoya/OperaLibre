use super::*;

/// Hands out at most one byte per call, like a network mount under load.
struct TrickleReader<'a>(&'a [u8]);

impl std::io::Read for TrickleReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let Some((first, rest)) = self.0.split_first() else {
            return Ok(0);
        };
        let Some(slot) = buffer.first_mut() else {
            return Ok(0);
        };
        *slot = *first;
        self.0 = rest;
        Ok(1)
    }
}

#[test]
fn fingerprint_samples_are_filled_across_short_reads() {
    let data = (0..=255u8).cycle().take(1_000).collect::<Vec<_>>();
    let mut sample = [0_u8; 600];
    let filled = super::read_sample(&mut TrickleReader(&data), &mut sample).unwrap();
    assert_eq!(filled, 600);
    assert_eq!(&sample[..], &data[..600]);

    // A file shorter than the sample stops at its end.
    let mut sample = [0_u8; 600];
    let filled = super::read_sample(&mut TrickleReader(&data[..10]), &mut sample).unwrap();
    assert_eq!(filled, 10);
}

fn libation(title: &str, subtitle: Option<&str>) -> super::LibationBook {
    super::LibationBook {
        catalog_id: String::new(),
        profile_id: String::new(),
        profile_name: String::new(),
        account_id: None,
        asin: "not-an-asin".to_string(),
        title: title.to_string(),
        subtitle: subtitle.map(str::to_string),
        authors: None,
        narrators: None,
        length_minutes: None,
        description: None,
        publisher: None,
        book_status: None,
        pdf_status: None,
        content_type: None,
        locale: None,
        last_downloaded: None,
        is_audible_plus: false,
        cover_art_url: None,
        local_book_id: None,
    }
}

#[test]
fn legacy_templates_use_the_last_locale_match_or_last_legacy_export() {
    let export = |profile: &str, locale: &str, title: &str| {
        let mut book = libation(title, None);
        book.asin = "B123".into();
        book.catalog_id = format!("{profile}:B123");
        book.profile_id = profile.into();
        book.locale = Some(locale.into());
        book
    };
    let mut books = vec![
        export("managed", "us", "Managed"),
        export("legacy-one", "us", "First US"),
        export("legacy-two", "US", "Last US"),
        export("legacy-three", "uk", "UK"),
        export("other-managed", "us", "Other managed"),
    ];
    // Indexing must not copy this superseded description.
    books[1].description = Some("x".repeat(128 * 1024));
    let accounts = HashMap::from([("legacy-reader".into(), "Reader".into())]);
    let empty = HashMap::new();
    let (_, bytes) = crate::test_alloc::allocated_bytes(|| {
        restore_legacy_ownership_books(&mut books, &empty, &accounts)
    });
    assert_eq!(bytes, 0);
    for (locale, title) in [("us", "Last US"), ("ca", "UK")] {
        let ownership = HashMap::from([(
            "legacy-reader".into(),
            LegacyLibationOwnership {
                account_id: "reader@example.com".into(),
                locale: locale.into(),
                asins: vec!["b123".into()],
                purchased_asins: None,
            },
        )]);
        let mut rows = books.clone();
        let (_, bytes) = crate::test_alloc::allocated_bytes(|| {
            restore_legacy_ownership_books(&mut rows, &ownership, &accounts)
        });
        assert!(bytes < 128 * 1024, "restoration allocated {bytes} bytes");
        assert_eq!(rows.len(), books.len() + 1);
        let restored = rows.last().unwrap();
        assert_eq!(restored.title, title);
        assert_eq!(restored.catalog_id, "legacy-reader:b123");
        assert_eq!(restored.locale.as_deref(), Some(locale));
    }
}

#[test]
fn libation_titles_match_subtitles_but_not_sequels() {
    let local = |id: &str, title: &str| {
        let mut book = book_with_tracks(None, Vec::new());
        book.id = id.to_string();
        book.title = title.to_string();
        book.asin = None;
        book
    };
    let books = vec![
        local("messiah", "Dune Messiah"),
        local("dune", "Dune: Book One"),
    ];
    let keys = super::local_book_keys(&books);

    assert_eq!(
        super::match_local_book(&keys, &libation("Dune", None)).as_deref(),
        Some("dune")
    );
    assert_eq!(
        super::match_local_book(&keys, &libation("Dune", Some("Book One"))).as_deref(),
        Some("dune")
    );
    assert_eq!(
        super::match_local_book(&keys, &libation("Dune Messiah (Unabridged)", None)).as_deref(),
        Some("messiah")
    );
    let only_sequel = super::local_book_keys(&books[..1]);
    assert_eq!(
        super::match_local_book(&only_sequel, &libation("Dune", None)),
        None
    );
    let books = vec![
        local("new-hope", "Star Wars: A New Hope"),
        local("empire", "Star Wars: The Empire Strikes Back"),
    ];
    let keys = super::local_book_keys(&books);
    assert_eq!(
        super::match_local_book(&keys, &libation("Star Wars: The Empire Strikes Back", None))
            .as_deref(),
        Some("empire")
    );
    assert_eq!(
        super::match_local_book(
            &keys[..1],
            &libation("Star Wars: The Empire Strikes Back", None)
        ),
        None
    );
    assert_eq!(
        super::match_local_book(
            &keys[..1],
            &libation("Star Wars", Some("The Empire Strikes Back"))
        ),
        None
    );
    let unsuffixed = super::local_book_keys(&[local("star-wars", "Star Wars")]);
    assert_eq!(
        super::match_local_book(&unsuffixed, &libation("Star Wars: A New Hope", None)).as_deref(),
        Some("star-wars")
    );
    assert_eq!(
        super::main_title("Guns, Germs, and Steel"),
        "Guns, Germs, and Steel"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn shared_audible_download_falls_back_without_finishing_the_job_early() {
    // Nonzero exit, silent license denial, all owners failing, and a healthy
    // first owner: each account is attempted at most once, stopping on success.
    for (first_exit, fail_all) in [
        (Some(1), false),
        (Some(0), false),
        (Some(1), true),
        (None, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (state, _) = fake_libation_state(root.path());
        let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\nunrelated@example.com\tOther\tus\tyes\tyes\n";
        std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
        std::fs::write(root.path().join("libation-shared-asin"), "B000SHAR00\n").unwrap();
        std::fs::write(root.path().join("libation-export.json"),
            r#"[{"Account":"marge@example.com","Locale":"us","Audible Product Id":"B000SHAR00","Title":"Shared title"}]"#).unwrap();
        let parsed = super::parse_libation_accounts(accounts);
        let dad_id = parsed[1].id.clone();
        state
            .libation_refreshes
            .mutate(|store| {
                store.legacy_ownership.insert(
                    dad_id,
                    super::LegacyLibationOwnership {
                        account_id: "dad@example.com".to_string(),
                        locale: "us".to_string(),
                        purchased_asins: None,
                        asins: vec!["B000SHAR00".to_string()],
                    },
                );
                Ok(())
            })
            .await
            .unwrap();
        let cli = state.libation_config.cli_path.as_ref().unwrap();
        let script = std::fs::read_to_string(cli).unwrap();
        let failure_condition = if fail_all {
            "true".to_string()
        } else {
            format!(
                "grep -q 'marge@example.com' '{}'",
                root.path().join("libation-export.json").display()
            )
        };
        let failure = first_exit.map(|code| format!(
            "if {failure_condition}; then\n  printf 'Content license denied\\n' >&2\n  exit {code}\nfi\n"
        )).unwrap_or_default();
        let hook = format!(
            "if [ \"$command\" = \"liberate\" ]; then\n  cat '{}' >> '{}'\n  {failure}fi\n",
            root.path().join("libation-export.json").display(),
            root.path().join("attempts.log").display()
        );
        write_fake_libation_cli(
            cli,
            &script.replace("asins=\"\"", &format!("{hook}asins=\"\"")),
        );
        let created = super::liberate_profile_libation_book(
            super::State(state.clone()),
            super::Extension(admin_user()),
            super::Path((parsed[0].id.clone(), "B000SHAR00".to_string())),
        )
        .await
        .unwrap()
        .0;
        let job = wait_for_finished_job(&state, &created.job_id).await;
        assert_eq!(
            job.status,
            if fail_all { "failed" } else { "completed" },
            "{:?}; {}",
            job.error,
            job.output
        );
        let attempts = std::fs::read_to_string(root.path().join("attempts.log")).unwrap();
        assert_eq!(attempts.matches("marge@example.com").count(), 1);
        assert_eq!(
            attempts.matches("dad@example.com").count(),
            usize::from(first_exit.is_some())
        );
        assert!(!attempts.contains("unrelated@example.com"));
        if fail_all {
            let error = job.error.unwrap();
            assert!(error.contains("Marge:"));
            assert!(error.contains("Dad:"));
        } else {
            assert!(
                super::find_book_id_by_asin(&state.library.read().await.books, "B000SHAR00")
                    .is_some()
            );
            // Download fallback succeeds independently of reader authorization:
            // a broken original login cannot authorize from a saved snapshot.
            let profile = super::find_libation_profile(&state, &parsed[0].id)
                .await
                .unwrap();
            std::fs::write(
                root.path().join("libation-broken-account"),
                "marge@example.com",
            )
            .unwrap();
            assert!(
                super::profile_owns_asin(&state, &profile, "B000SHAR00")
                    .await
                    .is_err()
            );
            std::fs::remove_file(root.path().join("libation-broken-account")).unwrap();
            assert!(
                super::profile_owns_asin(&state, &profile, "B000SHAR00")
                    .await
                    .unwrap()
            );
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn persisted_audible_ownership_requires_revalidation_for_reader_grants() {
    for approval in [false, true] {
        for export_owner in ["marge@example.com", "dad@example.com"] {
            for current_ownership in ["expired", "unavailable", "owned"] {
                let root = tempfile::tempdir().unwrap();
                let (state, _) = fake_libation_state(root.path());
                let asin = "B000SHAR00";
                let accounts =
                    "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
                std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
                let profile_id = super::parse_libation_accounts(accounts)[0].id.clone();
                state
                    .libation_refreshes
                    .mutate(|store| {
                        store.legacy_ownership.insert(
                            profile_id.clone(),
                            super::LegacyLibationOwnership {
                                account_id: "marge@example.com".to_string(),
                                locale: "us".to_string(),
                                purchased_asins: None,
                                asins: vec![asin.to_string()],
                            },
                        );
                        Ok(())
                    })
                    .await
                    .unwrap();
                // The book is already local, and the shared export may still
                // name the old owner or may have switched to the other owner.
                std::fs::write(root.path().join("libation-export.json"), format!(
                    r#"[{{"Account":"{export_owner}","Locale":"us","Audible Product Id":"{asin}","Title":"Shared title"}}]"#
                )).unwrap();
                let folder = state.library_root.join(format!("Test [{asin}]"));
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::copy(
                    root.path().join("template.wav"),
                    folder.join(format!("Test [{asin}].wav")),
                )
                .unwrap();
                super::rescan_library(&state).await.unwrap();
                std::fs::write(
                    root.path().join("libation-shared-asin"),
                    if current_ownership == "owned" {
                        asin
                    } else {
                        ""
                    },
                )
                .unwrap();
                if current_ownership == "unavailable" {
                    std::fs::write(
                        root.path().join("libation-broken-account"),
                        "marge@example.com",
                    )
                    .unwrap();
                }
                let mut auth = approval_reader();
                auth.allowed_book_ids = Some(Vec::new());
                if !approval {
                    auth.libation_access = super::LibationAccess::Direct;
                }
                let mut reader = stored_user(&auth.id, false, false);
                reader.allowed_book_ids = Some(Vec::new());
                reader.libation_access = auth.libation_access;
                state
                    .users
                    .mutate(|users| {
                        users.users = vec![reader];
                        Ok(())
                    })
                    .await
                    .unwrap();
                let job_id = if approval {
                    let request = super::create_libation_download_request(
                        super::State(state.clone()),
                        super::Extension(auth.clone()),
                        super::Path(asin.to_string()),
                        super::Json(super::CreateLibationDownloadRequest {
                            profile_id: Some(profile_id.clone()),
                        }),
                    )
                    .await
                    .unwrap()
                    .0;
                    super::decide_libation_download_request(
                        super::State(state.clone()),
                        super::LibationApprover(admin_user()),
                        super::Path(request.id),
                        super::Json(super::DecideLibationDownloadRequest { approved: true }),
                    )
                    .await
                    .unwrap()
                    .0
                    .job_id
                    .unwrap()
                } else {
                    super::liberate_profile_libation_book(
                        super::State(state.clone()),
                        super::Extension(auth.clone()),
                        super::Path((profile_id, asin.to_string())),
                    )
                    .await
                    .unwrap()
                    .0
                    .job_id
                };
                let job = wait_for_finished_job(&state, &job_id).await;
                assert_eq!(
                    job.status,
                    if current_ownership == "owned" {
                        "completed"
                    } else {
                        "failed"
                    },
                    "approval={approval}, export={export_owner}, ownership={current_ownership}: {:?}",
                    job.error
                );
                let granted = state.users.read().await.users[0]
                    .allowed_book_ids
                    .clone()
                    .unwrap();
                if current_ownership == "owned" {
                    let book_id =
                        super::find_book_id_by_asin(&state.library.read().await.books, asin)
                            .unwrap();
                    assert_eq!(granted, vec![book_id]);
                } else {
                    assert!(
                        granted.is_empty(),
                        "unverified ownership must not grant access"
                    );
                }
                let scans =
                    std::fs::read_to_string(root.path().join("libation-scans.log")).unwrap();
                assert_eq!(scans.trim(), "scan marge@example.com");
            }
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn libation_download_budget_failure_is_reported_without_publishing() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = fake_libation_state(root.path());
    state.max_upload_bytes = Some(100);
    let mut reader = admin_user();
    reader.id = "reader".to_string();
    reader.is_admin = false;
    reader.is_owner = false;
    let created = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(reader),
        super::Path("B000TEST00".to_string()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "failed");
    assert!(job.error.unwrap().contains("max_upload_gib"));
    assert!(state.library.read().await.books.is_empty());
    assert_eq!(std::fs::read_dir(&state.library_root).unwrap().count(), 0);
}

#[cfg(unix)]
fn libation_browser_fixture(root: &std::path::Path) -> super::AppState {
    libation_browser_fixture_printing(
        root,
        r"printf 'Open https://www.amazon.com/ap/signin?fixture=true\n'",
    )
}

/// A Libation whose sign-in runs the shell command `print_address` before it
/// waits for the reply.
#[cfg(unix)]
fn libation_browser_fixture_printing(
    root: &std::path::Path,
    print_address: &str,
) -> super::AppState {
    let (state, _) = fake_libation_state(root);
    let cli = state.libation_config.cli_path.as_ref().unwrap();
    let source = std::fs::read_to_string(cli).unwrap();
    let login = format!(
        r#"
if [ "$command" = "--help" ]; then
  printf 'login-external list-accounts scan export liberate\n'
  exit 0
fi
if [ "$command" = "login-external" ]; then
  {print_address}
  IFS= read -r response
  printf 'fixture@example.test\tPersonal\tus\tyes\tyes\n' > '{}'
  exit 0
fi
"#,
        root.join("libation-accounts.tsv").display()
    );
    write_fake_libation_cli(
        cli,
        &source.replace(
            "command=\"$1\"\nshift\n",
            &format!("command=\"$1\"\nshift\n{login}"),
        ),
    );
    state
}

#[cfg(unix)]
fn browser_login_request(profile_id: Option<String>) -> super::StartLibationLoginRequest {
    super::StartLibationLoginRequest {
        profile_id,
        label: "Personal".to_string(),
        account_id: "fixture@example.test".to_string(),
        locale: "us".to_string(),
    }
}

#[cfg(unix)]
async fn browser_login_address(print_address: &str) -> String {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture_printing(root.path(), print_address);
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(None)),
    )
    .await
    .unwrap()
    .0;
    super::cancel_libation_account_login(
        super::State(state),
        super::AdminUser(admin_user()),
        super::Path(started.session_id),
    )
    .await
    .unwrap();
    started.login_url
}

/// .NET prints to a console in blocks of 256 characters and the address is
/// several times that long, so its start can be read before the rest is there.
#[cfg(unix)]
#[tokio::test]
async fn libation_browser_sign_in_waits_for_the_whole_address() {
    let address = format!(
        "https://www.amazon.com/ap/signin?fixture={}",
        "a".repeat(1_400)
    );
    let (start, rest) = address.split_at(256);
    let (middle, end) = rest.split_at(256);
    let shown = browser_login_address(&format!(
        r"printf '{start}'; sleep 0.2; printf '{middle}'; sleep 0.2; printf '{end}\nPaste URL: '"
    ))
    .await;
    assert_eq!(shown.len(), address.len());
    assert_eq!(shown, address);
}

#[cfg(unix)]
#[tokio::test]
async fn libation_browser_sign_in_takes_an_address_that_nothing_follows() {
    let started = std::time::Instant::now();
    let shown =
        browser_login_address("printf 'Open https://www.amazon.com/ap/signin?fixture=true'").await;
    assert_eq!(shown, "https://www.amazon.com/ap/signin?fixture=true");
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[cfg(unix)]
#[tokio::test]
async fn libation_browser_sign_in_belongs_to_its_starter_and_owners() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(None)),
    )
    .await
    .unwrap()
    .0;
    let other_admin = super::AuthUser {
        id: "other-admin".to_string(),
        username: "other-admin".to_string(),
        ..admin_user()
    };
    let owner = super::AuthUser {
        id: "owner".to_string(),
        username: "owner".to_string(),
        is_owner: true,
        ..admin_user()
    };

    let seen_by_other = super::read_libation_status(&state, &other_admin).await;
    assert!(seen_by_other.pending_login.is_none());
    assert_eq!(seen_by_other.accounts[0].connection_state, "signing_in");
    let completed = super::complete_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(other_admin.clone()),
        super::Path(started.session_id.clone()),
        super::Json(super::CompleteLibationLoginRequest {
            response_url: "https://www.amazon.com/ap/maplanding?openid.oa2.authorization_code=x"
                .to_string(),
        }),
    )
    .await;
    assert_eq!(
        completed.err().unwrap().status,
        axum::http::StatusCode::FORBIDDEN
    );
    let cancelled = super::cancel_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(other_admin),
        super::Path(started.session_id.clone()),
    )
    .await;
    assert_eq!(
        cancelled.err().unwrap().status,
        axum::http::StatusCode::FORBIDDEN
    );

    // Refusals leave the sign-in in place for its starter, and an owner can
    // still clear one an administrator abandoned.
    let seen_by_starter = super::read_libation_status(&state, &admin_user()).await;
    assert_eq!(
        seen_by_starter.pending_login.unwrap().session_id,
        started.session_id
    );
    let seen_by_owner = super::read_libation_status(&state, &owner).await;
    assert!(seen_by_owner.pending_login.is_some());
    super::cancel_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(owner),
        super::Path(started.session_id),
    )
    .await
    .unwrap();
    assert!(state.libation_login_sessions.lock().await.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_browser_sign_in_rejects_account_ids_shaped_like_options() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    for account_id in [
        "--libationFiles",
        "-x",
        "me@example.test --locale",
        "me\u{0}@x",
    ] {
        let mut request = browser_login_request(None);
        request.account_id = account_id.to_string();
        let error = super::start_libation_account_login(
            super::State(state.clone()),
            super::AdminUser(admin_user()),
            super::Json(request),
        )
        .await
        .err()
        .unwrap_or_else(|| panic!("invalid Libation account id must be rejected"));
        assert_eq!(error.status, axum::http::StatusCode::BAD_REQUEST);
    }
    assert!(state.libation_login_sessions.lock().await.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_browser_sign_in_preserves_pending_state_and_rejects_invalid_completion() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(None)),
    )
    .await
    .unwrap()
    .0;
    let status = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        super::libation_status(super::State(state.clone()), super::AdminUser(admin_user())),
    )
    .await
    .expect("status must remain available during sign-in")
    .unwrap()
    .0;
    assert_eq!(status.pending_login.unwrap().session_id, started.session_id);
    assert_eq!(status.accounts[0].connection_state, "signing_in");
    assert!(state.libation_job_lock.try_lock().is_err());
    let invalid = super::complete_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(started.session_id.clone()),
        super::Json(super::CompleteLibationLoginRequest {
            response_url: "https://amazon.com.attacker.test/".to_string(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(invalid.status, super::StatusCode::BAD_REQUEST);
    assert_eq!(state.libation_login_sessions.lock().await.len(), 1);
    let connected = super::complete_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(started.session_id),
        super::Json(super::CompleteLibationLoginRequest {
            response_url: "https://www.amazon.com/ap/maplanding?code=secret-fixture".to_string(),
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(
        connected
            .accounts
            .iter()
            .any(|account| account.id == started.profile_id && account.authenticated)
    );
    assert!(connected.pending_login.is_none());
    let job_id = super::active_libation_sync_job(&state)
        .await
        .unwrap_or_else(|| {
            state
                .jobs
                .try_read()
                .unwrap()
                .values()
                .find(|job| job.kind == "libation-sync")
                .unwrap()
                .id
                .clone()
        });
    assert_eq!(
        wait_for_finished_job(&state, &job_id).await.status,
        "completed"
    );
    assert!(state.libation_job_lock.try_lock().is_ok());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_cancel_stops_the_login_before_releasing_the_job_lock() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(None)),
    )
    .await
    .unwrap()
    .0;
    super::cancel_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(started.session_id),
    )
    .await
    .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while state.libation_job_lock.try_lock().is_err() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("cancelled CLI must stop and release the lock");
    assert!(state.libation_login_sessions.lock().await.is_empty());
    assert!(state.libation_accounts.read().await.accounts.is_empty());
    assert!(
        !state
            .libation_accounts_root
            .join(&started.profile_id)
            .exists()
    );
    assert!(!root.path().join("libation-accounts.tsv").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_a_reconnect_keeps_the_existing_account() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts.push(super::ManagedLibationAccount {
                id: "profile-1".to_string(),
                label: "Personal".to_string(),
                account_id: "fixture@example.test".to_string(),
                locale: "us".to_string(),
                added_by: "admin".to_string(),
                added_at: super::now_unix_string(),
                connection_state: "connected".to_string(),
                authenticated: true,
                last_successful_auth: Some(super::now_unix_string()),
                last_successful_refresh: None,
                last_error: None,
            });
            Ok(())
        })
        .await
        .unwrap();
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(Some("profile-1".to_string()))),
    )
    .await
    .unwrap()
    .0;
    super::cancel_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(started.session_id),
    )
    .await
    .unwrap();
    let accounts = state.libation_accounts.read().await;
    assert_eq!(accounts.accounts.len(), 1);
    assert_eq!(accounts.accounts[0].connection_state, "needs_sign_in");
}

#[cfg(unix)]
#[tokio::test]
async fn libation_reconnect_keeps_existing_accounts_in_the_shared_profile() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "fixture@example.test\tPersonal\tus\tyes\tno\n",
    )
    .unwrap();
    let status = super::read_libation_status(&state, &admin_user()).await;
    let id = status.accounts[0].id.clone();
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(Some(id.clone()))),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(started.profile_id, id);
    assert!(state.libation_accounts.read().await.accounts.is_empty());
    let connected = super::complete_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(started.session_id),
        super::Json(super::CompleteLibationLoginRequest {
            response_url: "https://www.amazon.com/ap/maplanding?code=fixture".to_string(),
        }),
    )
    .await
    .unwrap()
    .0;
    assert!(
        connected
            .accounts
            .iter()
            .any(|account| account.id == id && account.authenticated && !account.managed)
    );
    assert!(state.libation_accounts.read().await.accounts.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_auto_import_only_adds_future_purchases_and_respects_revoked_permission() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    state
        .users
        .mutate(|store| {
            store.users = vec![stored_user("admin", true, true)];
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "fixture@example.test\tPersonal\tus\tyes\tyes\n",
    )
    .unwrap();
    let export = |asins: &[(&str, bool)]| {
        serde_json::Value::Array(asins.iter().map(|(asin, plus)| serde_json::json!({ "Account": "fixture@example.test", "Locale": "us", "Audible Product Id": asin, "Title": asin, "Is Audible Plus?": plus })).collect()).to_string()
    };
    std::fs::write(
        root.path().join("libation-export.json"),
        export(&[("B000OLD001", false)]),
    )
    .unwrap();
    let id = super::read_libation_status(&state, &admin_user())
        .await
        .accounts[0]
        .id
        .clone();
    let _ = super::set_libation_auto_import(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(id.clone()),
        super::Json(super::LibationAutoImportRequest { enabled: true }),
    )
    .await
    .unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        export(&[
            ("B000OLD001", false),
            ("B000NEW001", false),
            ("B000PLUS01", true),
        ]),
    )
    .unwrap();
    let (job_id, _) = super::create_queued_job(&state, "libation-sync", None).await;
    super::spawn_libation_sync_job(state.clone(), job_id.clone());
    assert_eq!(
        wait_for_finished_job(&state, &job_id).await.status,
        "completed"
    );
    let downloads = state
        .jobs
        .read()
        .await
        .values()
        .filter(|job| job.kind == "libation-liberate")
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(downloads.len(), 1);
    assert!(
        downloads[0]
            .target_id
            .as_ref()
            .unwrap()
            .ends_with(":B000NEW001")
    );
    assert_eq!(
        wait_for_finished_job(&state, &downloads[0].id).await.status,
        "completed"
    );
    assert!(super::find_book_id_by_asin(&state.library.read().await.books, "B000OLD001").is_none());
    assert!(super::find_book_id_by_asin(&state.library.read().await.books, "B000PLUS01").is_none());
    // A Plus title becoming a purchase is new acquisition, even though the
    // ASIN was already in the borrowed catalog.
    std::fs::write(
        root.path().join("libation-export.json"),
        export(&[
            ("B000OLD001", false),
            ("B000NEW001", false),
            ("B000PLUS01", false),
        ]),
    )
    .unwrap();
    let (job_id, _) = super::create_queued_job(&state, "libation-sync", None).await;
    super::spawn_libation_sync_job(state.clone(), job_id.clone());
    assert_eq!(
        wait_for_finished_job(&state, &job_id).await.status,
        "completed"
    );
    let purchased_plus = state
        .jobs
        .read()
        .await
        .values()
        .find(|job| {
            job.kind == "libation-liberate"
                && job
                    .target_id
                    .as_ref()
                    .is_some_and(|target| target.ends_with(":B000PLUS01"))
        })
        .unwrap()
        .id
        .clone();
    assert_eq!(
        wait_for_finished_job(&state, &purchased_plus).await.status,
        "completed"
    );
    state
        .users
        .mutate(|store| {
            store.users[0].libation_access = super::LibationAccess::Approval;
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        export(&[("B000NEW002", false)]),
    )
    .unwrap();
    let (job_id, _) = super::create_queued_job(&state, "libation-sync", None).await;
    super::spawn_libation_sync_job(state.clone(), job_id.clone());
    assert_eq!(
        wait_for_finished_job(&state, &job_id).await.status,
        "completed"
    );
    assert_eq!(
        state
            .jobs
            .read()
            .await
            .values()
            .filter(|job| job.kind == "libation-liberate")
            .count(),
        2
    );
    state
        .users
        .mutate(|store| {
            store.users[0].libation_access = super::LibationAccess::Direct;
            store.users[0].is_admin = false;
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        export(&[("B000NEW003", false)]),
    )
    .unwrap();
    let (job_id, _) = super::create_queued_job(&state, "libation-sync", None).await;
    super::spawn_libation_sync_job(state.clone(), job_id.clone());
    assert_eq!(
        wait_for_finished_job(&state, &job_id).await.status,
        "completed"
    );
    assert_eq!(
        state
            .jobs
            .read()
            .await
            .values()
            .filter(|job| job.kind == "libation-liberate")
            .count(),
        2
    );
    state
        .users
        .mutate(|store| {
            store.users[0].is_admin = true;
            Ok(())
        })
        .await
        .unwrap();
    let _ = super::set_libation_auto_import(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(id),
        super::Json(super::LibationAutoImportRequest { enabled: false }),
    )
    .await
    .unwrap();
    assert!(
        state
            .libation_refreshes
            .read()
            .await
            .auto_imports
            .is_empty()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn libation_restart_recovers_approved_and_direct_downloads_with_restricted_access() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state
        .users
        .mutate(|store| {
            let mut reader = stored_user("reader", false, false);
            reader.allowed_book_ids = Some(Vec::new());
            store.users = vec![stored_user("owner", true, true), reader];
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(root.path().join("libation-export.json"), r#"[{"Audible Product Id":"B000RECOV1","Title":"Recovered"},{"Audible Product Id":"B000RECOV2","Title":"Direct"}]"#).unwrap();
    state
        .libation_requests
        .mutate(|store| {
            store.requests.push(super::LibationDownloadRequest {
                id: "saved-request".to_string(),
                user_id: "reader".to_string(),
                username: "reader".to_string(),
                asin: "B000RECOV1".to_string(),
                profile_id: Some("legacy".to_string()),
                profile_name: None,
                catalog_id: None,
                title: "Recovered".to_string(),
                status: "approved".to_string(),
                requested_at: "1".to_string(),
                decided_at: Some("2".to_string()),
                decided_by: Some("owner".to_string()),
                job_id: Some("old-job".to_string()),
            });
            Ok(())
        })
        .await
        .unwrap();
    state
        .libation_refreshes
        .mutate(|store| {
            store
                .pending_downloads
                .push(super::PendingLibationDownload {
                    id: "saved-direct".to_string(),
                    initiated_by: None,
                    job_id: None,
                    profile_id: Some("legacy".to_string()),
                    asin: "B000RECOV2".to_string(),
                    grant_to_user: None,
                });
            Ok(())
        })
        .await
        .unwrap();
    let snapshot = super::load_cached_snapshot(&state.database).await.unwrap();
    let (restarted, _) = fake_libation_state(root.path());
    restarted.users.adopt_restored(snapshot.users).await;
    restarted
        .libation_refreshes
        .adopt_restored(snapshot.libation_refreshes)
        .await;
    let mut requests = snapshot.libation_requests;
    assert!(super::recover_interrupted_libation_requests(&mut requests));
    restarted.libation_requests.adopt_restored(requests).await;
    super::rescan_library(&restarted).await.unwrap();
    super::libation_recovery::recover(restarted.clone());
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let request = restarted.libation_requests.read().await.requests[0].clone();
            if request.status == "completed"
                && restarted
                    .libation_refreshes
                    .read()
                    .await
                    .pending_downloads
                    .is_empty()
            {
                break;
            }
            assert_ne!(
                request.status, "pending",
                "restart must not require a second approval"
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let request = restarted.libation_requests.read().await.requests[0].clone();
    assert_eq!(request.decided_by.as_deref(), Some("owner"));
    assert_eq!(request.decided_at.as_deref(), Some("2"));
    let library = restarted.library.read().await;
    let recovered = super::find_book_id_by_asin(&library.books, "B000RECOV1").unwrap();
    let direct = super::find_book_id_by_asin(&library.books, "B000RECOV2").unwrap();
    let access = restarted.users.read().await.users[1]
        .allowed_book_ids
        .clone()
        .unwrap();
    assert!(access.contains(&recovered));
    assert!(!access.contains(&direct));
    assert_eq!(library.books.len(), 2);
}

#[cfg(unix)]
#[test]
fn libation_staging_cleanup_preserves_published_books_and_symlinks() {
    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join(".operalibre-libation-interrupted");
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("unfinished.wav"), b"partial").unwrap();
    let published = root.path().join("Audible [B000RECOV1]");
    std::fs::create_dir(&published).unwrap();
    std::os::unix::fs::symlink(&published, root.path().join(".operalibre-libation-link")).unwrap();
    assert_eq!(
        super::libation_download::sweep_staging(root.path()).unwrap(),
        1
    );
    assert!(published.is_dir());
    assert!(
        root.path()
            .join(".operalibre-libation-link")
            .symlink_metadata()
            .is_ok()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn libation_reconnect_reports_a_failed_account_listing() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "fixture@example.test\tPersonal\tus\tyes\tyes\n",
    )
    .unwrap();
    let initial =
        super::libation_status(super::State(state.clone()), super::AdminUser(admin_user()))
            .await
            .unwrap()
            .0;
    let id = initial.accounts[0].id.clone();
    // Finding the profile lists accounts once; the reconnect check lists them
    // again, and that second listing fails.
    let cli = state.libation_config.cli_path.as_ref().unwrap();
    let source = std::fs::read_to_string(cli).unwrap();
    let listed_once = root.path().join("listed-once");
    write_fake_libation_cli(
        cli,
        &source.replace(
            "if [ \"$command\" = \"list-accounts\" ]; then",
            &format!(
                "if [ \"$command\" = \"list-accounts\" ]; then\n  if [ -f '{marker}' ]; then\n    printf 'Account settings are locked\\n' >&2\n    exit 1\n  fi\n  : > '{marker}'",
                marker = listed_once.display()
            ),
        ),
    );
    let error = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(Some(id))),
    )
    .await
    .expect_err("a failed listing must not start a reconnect");
    assert_eq!(error.status, axum::http::StatusCode::BAD_GATEWAY);
    assert_eq!(error.message, "Account settings are locked");
    assert!(state.libation_login_sessions.lock().await.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_status_preserves_legacy_accounts_without_probing_during_sign_in() {
    let root = tempfile::tempdir().unwrap();
    let state = libation_browser_fixture(root.path());
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "fixture@example.test\tPersonal\tus\tyes\tyes\nother@example.test\tFamily\tus\tyes\tyes\n",
    )
    .unwrap();
    let initial =
        super::libation_status(super::State(state.clone()), super::AdminUser(admin_user()))
            .await
            .unwrap()
            .0;
    let id = initial.accounts[0].id.clone();
    let started = super::start_libation_account_login(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Json(browser_login_request(Some(id.clone()))),
    )
    .await
    .unwrap()
    .0;
    let cli = state.libation_config.cli_path.as_ref().unwrap();
    let source = std::fs::read_to_string(cli).unwrap();
    let probe_log = root.path().join("unexpected-probes.log");
    write_fake_libation_cli(
        cli,
        &source.replace(
            "if [ \"$command\" = \"list-accounts\" ]; then",
            &format!(
                "if [ \"$command\" = \"list-accounts\" ]; then\n  printf 'probe\\n' >> '{}'",
                probe_log.display()
            ),
        ),
    );
    let status = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        super::libation_status(super::State(state.clone()), super::AdminUser(admin_user())),
    )
    .await
    .expect("pending sign-in must not block status")
    .unwrap()
    .0;
    assert_eq!(status.pending_login.unwrap().session_id, started.session_id);
    assert_eq!(status.accounts.len(), 2);
    assert_eq!(
        status
            .accounts
            .iter()
            .find(|account| account.id == id)
            .unwrap()
            .connection_state,
        "signing_in"
    );
    let other_admin = super::AuthUser {
        id: "other-admin".to_string(),
        username: "other-admin".to_string(),
        ..admin_user()
    };
    let status = super::read_libation_status(&state, &other_admin).await;
    assert!(status.pending_login.is_none());
    let reconnecting = status
        .accounts
        .iter()
        .find(|account| account.id == id)
        .unwrap();
    assert_eq!(reconnecting.connection_state, "signing_in");
    assert!(!reconnecting.authenticated);
    let other_account = status
        .accounts
        .iter()
        .find(|account| account.id != id)
        .unwrap();
    assert_eq!(other_account.connection_state, "connected");
    assert!(other_account.authenticated);
    assert!(
        !probe_log.exists(),
        "status must not start another CLI while sign-in writes its profile"
    );
    super::cancel_libation_account_login(
        super::State(state),
        super::AdminUser(admin_user()),
        super::Path(started.session_id),
    )
    .await
    .unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn libation_auto_import_uses_each_shared_accounts_purchase_status() {
    for selected in [0, 1] {
        let root = tempfile::tempdir().unwrap();
        let (state, _) = fake_libation_state(root.path());
        state
            .users
            .mutate(|store| {
                store.users = vec![stored_user("admin", true, true)];
                Ok(())
            })
            .await
            .unwrap();
        let accounts =
            "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
        std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
        let parsed = super::parse_libation_accounts(accounts);
        let account_id = &parsed[selected].account_id;
        let id = parsed[selected].id.clone();
        let exports = root.path().join("account-exports");
        std::fs::create_dir(&exports).unwrap();
        let cli = state.libation_config.cli_path.as_ref().unwrap();
        let source = std::fs::read_to_string(cli).unwrap();
        let hook = format!(
            "  if [ -f '{}/'$1.json ]; then\n    cp '{}/'$1.json '{}'\n    exit 0\n  fi\n",
            exports.display(),
            exports.display(),
            root.path().join("libation-export.json").display()
        );
        let shared_condition = format!(
            "  if [ -f '{}' ]",
            root.path().join("libation-shared-asin").display()
        );
        write_fake_libation_cli(
            cli,
            &source.replace(&shared_condition, &(hook + &shared_condition)),
        );
        let write_export = |account: &str, titles: &[(&str, bool)]| {
            let records = titles
                .iter()
                .map(|(asin, plus)| {
                    serde_json::json!({
                        "Account": account, "Locale": "us", "Audible Product Id": asin,
                        "Title": asin, "Is Audible Plus?": plus,
                    "Content Type": if *asin == "B000OTHER1" { "Podcast" } else { "Product" },
                    })
                })
                .collect::<Vec<_>>();
            std::fs::write(
                exports.join(format!("{account}.json")),
                serde_json::to_vec(&records).unwrap(),
            )
            .unwrap();
        };
        for account in &parsed {
            write_export(
                &account.account_id,
                &[
                    ("B000OLD001", false),
                    ("B000PLUS01", account.account_id == *account_id),
                ],
            );
        }
        let (sync, _) = super::create_queued_job(&state, "libation-sync", None).await;
        super::spawn_libation_sync_job(state.clone(), sync.clone());
        assert_eq!(
            wait_for_finished_job(&state, &sync).await.status,
            "completed"
        );
        let _ = super::set_libation_auto_import(
            super::State(state.clone()),
            super::AdminUser(admin_user()),
            super::Path(id.clone()),
            super::Json(super::LibationAutoImportRequest { enabled: true }),
        )
        .await
        .unwrap();
        let baseline = state.libation_refreshes.read().await.auto_imports[&id]
            .seen_asins
            .clone();
        assert!(baseline.contains("B000OLD001"));
        assert!(
            !baseline.contains("B000PLUS01"),
            "another account's purchase must not baseline a Plus loan"
        );
        for account in &parsed {
            let selected_account = account.account_id == *account_id;
            write_export(
                &account.account_id,
                &[
                    ("B000OLD001", false),
                    ("B000PLUS01", !selected_account),
                    ("B000NEW001", !selected_account),
                    ("B000BORR01", selected_account),
                    ("B000OTHER1", false),
                ],
            );
        }
        let (sync, _) = super::create_queued_job(&state, "libation-sync", None).await;
        super::spawn_libation_sync_job(state.clone(), sync.clone());
        assert_eq!(
            wait_for_finished_job(&state, &sync).await.status,
            "completed"
        );
        let downloads = state
            .jobs
            .read()
            .await
            .values()
            .filter(|job| job.kind == "libation-liberate")
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(
            downloads.len(),
            2,
            "only new selected-account purchases should be acquired"
        );
        for download in downloads {
            assert_eq!(
                wait_for_finished_job(&state, &download.id).await.status,
                "completed"
            );
        }
        let library = state.library.read().await;
        assert!(super::find_book_id_by_asin(&library.books, "B000NEW001").is_some());
        assert!(super::find_book_id_by_asin(&library.books, "B000PLUS01").is_some());
        assert!(super::find_book_id_by_asin(&library.books, "B000OLD001").is_none());
        assert!(super::find_book_id_by_asin(&library.books, "B000BORR01").is_none());
        assert!(super::find_book_id_by_asin(&library.books, "B000OTHER1").is_none());
        drop(library);
        // A failed selected-account scan must not start new work from the other
        // account's successful scan or the selected account's saved snapshot.
        std::fs::write(root.path().join("libation-broken-account"), account_id).unwrap();
        write_export(account_id, &[("B000NEW002", false)]);
        let (sync, _) = super::create_queued_job(&state, "libation-sync", None).await;
        super::spawn_libation_sync_job(state.clone(), sync.clone());
        assert_eq!(wait_for_finished_job(&state, &sync).await.status, "failed");
        assert_eq!(
            state
                .jobs
                .read()
                .await
                .values()
                .filter(|job| job.kind == "libation-liberate")
                .count(),
            2
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn libation_auto_import_baselines_shared_purchases_from_older_ownership_snapshots() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    let id = super::parse_libation_accounts(accounts)[0].id.clone();
    let ownership: super::LegacyLibationOwnership = serde_json::from_str(
        r#"{"accountId":"marge@example.com","locale":"us","asins":["B000OLD001","B000PLUS01"]}"#,
    )
    .unwrap();
    state
        .libation_refreshes
        .mutate(|store| {
            store.legacy_ownership.insert(id.clone(), ownership);
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(root.path().join("libation-export.json"),
        r#"[{"Account":"dad@example.com","Locale":"us","Audible Product Id":"B000OLD001","Title":"Old shared purchase"},{"Account":"marge@example.com","Locale":"us","Audible Product Id":"B000PLUS01","Title":"Known Plus loan","Is Audible Plus?":true}]"#).unwrap();
    let _ = super::set_libation_auto_import(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path(id.clone()),
        super::Json(super::LibationAutoImportRequest { enabled: true }),
    )
    .await
    .unwrap();
    assert!(
        state.libation_refreshes.read().await.auto_imports[&id]
            .seen_asins
            .contains("B000OLD001")
    );
    assert!(
        !state.libation_refreshes.read().await.auto_imports[&id]
            .seen_asins
            .contains("B000PLUS01")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn libation_bulk_download_persists_intent_before_starting_and_retries_save_failures() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "fixture@example.test\tPersonal\tus\tyes\tyes\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"fixture@example.test","Locale":"us","Audible Product Id":"B000BULK01","Title":"Bulk purchase"}]"#,
    )
    .unwrap();
    state
        .database
        .call(|connection| connection.execute_batch("PRAGMA query_only=ON"))
        .await
        .unwrap();
    assert!(
        super::start_all_libation_downloads(state.clone())
            .await
            .is_err()
    );
    assert!(
        state
            .jobs
            .read()
            .await
            .values()
            .all(|job| !super::is_active_job(job)),
        "a failed intent write must not leave an unstarted job that blocks retries"
    );
    state
        .database
        .call(|connection| connection.execute_batch("PRAGMA query_only=OFF"))
        .await
        .unwrap();
    let guard = state.libation_job_lock.lock().await;
    let created = super::start_all_libation_downloads(state.clone())
        .await
        .unwrap()
        .0;
    let snapshot = super::load_cached_snapshot(&state.database).await.unwrap();
    assert!(snapshot.libation_refreshes.bulk_download_pending);
    assert_eq!(
        snapshot.libation_refreshes.bulk_download_job_id.as_deref(),
        Some(created.job_id.as_str())
    );
    drop(guard);
    assert_eq!(
        wait_for_finished_job(&state, &created.job_id).await.status,
        "completed"
    );
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if !state.libation_refreshes.read().await.bulk_download_pending {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("completed bulk work must clear persisted intent");
    assert!(
        state
            .libation_refreshes
            .read()
            .await
            .bulk_download_job_id
            .is_none()
    );
    assert!(super::find_book_id_by_asin(&state.library.read().await.books, "B000BULK01").is_some());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_account_removal_cannot_accept_a_download_for_a_deleted_profile() {
    use std::future::Future;
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let profile_id = "managed-account".to_string();
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts.push(super::ManagedLibationAccount {
                id: profile_id.clone(),
                label: "Personal".to_string(),
                account_id: "fixture@example.test".to_string(),
                locale: "us".to_string(),
                added_by: "admin".to_string(),
                added_at: super::now_unix_string(),
                connection_state: "connected".to_string(),
                authenticated: true,
                last_successful_auth: None,
                last_successful_refresh: None,
                last_error: None,
            });
            Ok(())
        })
        .await
        .unwrap();
    let profile_dir = state.libation_accounts_root.join(&profile_id);
    super::initialize_managed_libation_profile(&profile_dir, &state.library_root)
        .await
        .unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Audible Product Id":"B000RACE01","Title":"Concurrent download"}]"#,
    )
    .unwrap();
    let jobs_guard = state.jobs.write().await;
    let mut deleting = Box::pin(super::delete_libation_account(
        super::State(state.clone()),
        super::OwnerUser,
        super::Path(profile_id.clone()),
    ));
    // Advance removal past its pending-intent check, into the blocked job read.
    assert!(
        deleting
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            .is_pending()
    );
    let starting_state = state.clone();
    let starting = tokio::spawn(async move {
        super::start_libation_download(
            &starting_state,
            Some(profile_id),
            "B000RACE01".to_string(),
            None,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if !state
                .libation_refreshes
                .read()
                .await
                .pending_downloads
                .is_empty()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("download intent must be registered while removal waits on the job table");
    drop(jobs_guard);
    assert_eq!(deleting.await.unwrap(), super::StatusCode::NO_CONTENT);
    assert!(
        starting.await.unwrap().is_err(),
        "a removed profile must not be captured by an accepted download"
    );
    assert!(state.libation_accounts.read().await.accounts.is_empty());
    assert!(
        state
            .libation_refreshes
            .read()
            .await
            .pending_downloads
            .is_empty()
    );
    assert!(
        state
            .jobs
            .read()
            .await
            .values()
            .all(|job| !super::is_active_job(job))
    );
    assert!(!profile_dir.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_startup_imports_wait_for_the_catalogue_and_reuse_manually_named_books() {
    let root = tempfile::tempdir().unwrap();
    let (state, log) = fake_libation_state(root.path());
    state.library.write().await.catalogue_ready = false;
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "fixture@example.test\tPersonal\tus\tyes\tyes\n",
    )
    .unwrap();
    std::fs::write(root.path().join("libation-export.json"),
        r#"[{"Account":"fixture@example.test","Locale":"us","Audible Product Id":"B000LOCAL1","Title":"Already present"}]"#).unwrap();
    let book = state.library_root.join("Already present [B000LOCAL1]");
    std::fs::create_dir(&book).unwrap();
    std::fs::copy(
        root.path().join("template.wav"),
        book.join("Already present [B000LOCAL1].wav"),
    )
    .unwrap();
    let direct = super::start_libation_download(&state, None, "B000LOCAL1".to_string(), None, None)
        .await
        .unwrap()
        .0;
    let bulk = super::start_all_libation_downloads(state.clone())
        .await
        .unwrap()
        .0;
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state.shutdown.receiver_count() < 4 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("both workers and completion observers must reach their waits");
    for job in [&direct.job_id, &bulk.job_id] {
        assert_eq!(state.jobs.read().await[job].status, "queued");
    }
    assert!(
        state.libation_job_lock.try_lock().is_ok(),
        "startup waits must not park the CLI lock"
    );
    assert!(
        !std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("start B000LOCAL1")
    );
    super::rescan_library(&state).await.unwrap();
    assert!(super::find_book_id_by_asin(&state.library.read().await.books, "B000LOCAL1").is_some());
    for job in [&direct.job_id, &bulk.job_id] {
        assert_eq!(wait_for_finished_job(&state, job).await.status, "completed");
    }
    assert_eq!(state.library.read().await.books.len(), 1);
    assert_eq!(std::fs::read_dir(&state.library_root).unwrap().count(), 1);
    assert!(
        !std::fs::read_to_string(log)
            .unwrap()
            .contains("start B000LOCAL1"),
        "catalogue reuse must prevent an external download into a second folder"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn libation_shutdown_preserves_a_download_queued_behind_the_startup_catalogue() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state.library.write().await.catalogue_ready = false;
    let created =
        super::start_libation_download(&state, None, "B000QUEUE1".to_string(), None, None)
            .await
            .unwrap()
            .0;
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state.shutdown.receiver_count() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("worker and durable-intent observer must subscribe before shutdown");
    state.shutdown.send_replace(true);
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state.shutdown.receiver_count() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("startup and completion waits must stop at shutdown");
    let _ = wait_for_finished_job(&state, &created.job_id).await;
    let snapshot = super::load_cached_snapshot(&state.database).await.unwrap();
    assert_eq!(
        snapshot.libation_refreshes.pending_downloads.len(),
        1,
        "shutdown must leave queued work available for restart recovery"
    );
    assert_eq!(
        snapshot.libation_refreshes.pending_downloads[0].asin,
        "B000QUEUE1"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn libation_shutdown_preserves_intent_when_the_observer_starts_after_the_signal() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state.library.write().await.catalogue_ready = false;
    let _main_shutdown = state.shutdown.subscribe();
    let registration_guard = state.libation_account_registration_lock.lock().await;
    let starting_state = state.clone();
    let starting = tokio::spawn(async move {
        super::start_libation_download(&starting_state, None, "B000LATE01".to_string(), None, None)
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state
            .libation_refreshes
            .read()
            .await
            .pending_downloads
            .is_empty()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("dispatch must save intent before account registration");
    assert!(
        state.jobs.read().await.is_empty(),
        "the worker and observer have not been spawned yet"
    );
    state.shutdown.send_replace(true);
    drop(registration_guard);
    let created = starting.await.unwrap().unwrap().0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(
        job.status, "failed",
        "the worker must honor a signal received before it started"
    );
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state.shutdown.receiver_count() > 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the late completion observer must consume its buffered shutdown signal");
    let snapshot = super::load_cached_snapshot(&state.database).await.unwrap();
    assert_eq!(snapshot.libation_refreshes.pending_downloads.len(), 1);
    assert_eq!(
        snapshot.libation_refreshes.pending_downloads[0].asin,
        "B000LATE01"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn libation_shutdown_during_a_scan_does_not_start_automatic_imports() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state
        .users
        .mutate(|store| {
            store.users = vec![stored_user("admin", true, true)];
            Ok(())
        })
        .await
        .unwrap();
    let accounts = "fixture@example.test\tPersonal\tus\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    std::fs::write(root.path().join("libation-export.json"),
        r#"[{"Account":"fixture@example.test","Locale":"us","Audible Product Id":"B000NEW001","Title":"New purchase"}]"#).unwrap();
    let id = super::parse_libation_accounts(accounts)[0].id.clone();
    state
        .libation_refreshes
        .mutate(|store| {
            store.legacy_ownership.insert(
                id.clone(),
                super::LegacyLibationOwnership {
                    account_id: "fixture@example.test".to_string(),
                    locale: "us".to_string(),
                    asins: Vec::new(),
                    purchased_asins: Some(Vec::new()),
                },
            );
            store.auto_imports.insert(
                id.clone(),
                super::LibationAutoImport {
                    enabled_by: "admin".to_string(),
                    seen_asins: std::collections::HashSet::new(),
                },
            );
            Ok(())
        })
        .await
        .unwrap();
    // The account scan may finish, but recording its ownership cannot finish
    // until this read is released. Deliver shutdown before acquisition starts.
    let refresh_guard = state.libation_refreshes.read().await;
    let (job_id, _) = super::create_queued_job(&state, "libation-sync", None).await;
    super::spawn_libation_sync_job(state.clone(), job_id.clone());
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while !root.path().join("libation-scans.log").exists() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the account scan must start before shutdown");
    state.shutdown.send_replace(true);
    drop(refresh_guard);
    assert_eq!(
        wait_for_finished_job(&state, &job_id).await.status,
        "failed"
    );
    assert!(
        state
            .jobs
            .read()
            .await
            .values()
            .all(|job| job.kind != "libation-liberate")
    );
    let snapshot = super::load_cached_snapshot(&state.database).await.unwrap();
    assert!(snapshot.libation_refreshes.pending_downloads.is_empty());
    assert!(
        snapshot.libation_refreshes.auto_imports[&id]
            .seen_asins
            .is_empty()
    );
    assert!(snapshot.libation_refreshes.last_successful_scan.is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_refresh_scheduler_honors_shutdown_before_its_task_starts() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let _main_shutdown = state.shutdown.subscribe();
    super::schedule_automatic_libation_refresh(state.clone());
    state.shutdown.send_replace(true);
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while state.shutdown.receiver_count() > 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the scheduler must stop on its buffered shutdown event");
    assert!(state.jobs.read().await.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn libation_catalogue_wait_honors_shutdown_while_readiness_is_blocked() {
    use std::future::Future;
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let mut library = state.library.write().await;
    let mut waiting = Box::pin(super::libation_recovery::wait_for_library(
        &state,
        state.shutdown.subscribe(),
    ));
    assert!(
        waiting
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            .is_pending()
    );
    state.shutdown.send_replace(true);
    library.catalogue_ready = true;
    drop(library);
    assert!(
        !waiting.await,
        "readiness must not override buffered shutdown"
    );
    assert!(
        !super::libation_recovery::wait_for_library(&state, state.shutdown.subscribe()).await,
        "workers admitted after shutdown must observe it too"
    );
}

#[test]
fn a_clip_is_split_across_the_tracks_it_touches() {
    let book = book_with_tracks(
        None,
        vec![
            track_with_duration("one", 0, Some(100.0)),
            track_with_duration("two", 1, Some(50.0)),
            track_with_duration("three", 2, Some(80.0)),
        ],
    );
    let segment = |track_id: &str, offset_seconds: f64, duration_seconds: f64| super::ClipSegment {
        track_id: track_id.to_string(),
        offset_seconds,
        duration_seconds,
    };

    assert_eq!(
        super::clip_segments(&book, 20.0, 60.0),
        vec![segment("one", 20.0, 40.0)]
    );
    assert_eq!(
        super::clip_segments(&book, 90.0, 160.0),
        vec![
            segment("one", 90.0, 10.0),
            segment("two", 0.0, 50.0),
            segment("three", 0.0, 10.0)
        ]
    );
    // Ending exactly on a boundary must not add an empty piece of the next
    // track, which ffmpeg would refuse.
    assert_eq!(
        super::clip_segments(&book, 70.0, 100.0),
        vec![segment("one", 70.0, 30.0)]
    );
    assert_eq!(
        super::clip_segments(&book, 100.0, 130.0),
        vec![segment("two", 0.0, 30.0)]
    );
}

#[test]
fn a_clip_in_a_track_of_unknown_length_is_taken_from_that_track() {
    let book = book_with_tracks(
        None,
        vec![
            track_with_duration("one", 0, Some(100.0)),
            track_with_duration("two", 1, None),
            track_with_duration("three", 2, Some(80.0)),
        ],
    );
    assert_eq!(
        super::clip_segments(&book, 130.0, 170.0),
        vec![super::ClipSegment {
            track_id: "two".to_string(),
            offset_seconds: 30.0,
            duration_seconds: 40.0,
        }]
    );
}

#[test]
fn a_clip_longer_than_five_minutes_is_refused() {
    let book = book_with_tracks(
        Some(3_600.0),
        vec![track_with_duration("one", 0, Some(3_600.0))],
    );
    assert_eq!(
        super::clip_range(&book, 100.0, 400.0).unwrap(),
        (100.0, 400.0)
    );
    assert!(super::clip_range(&book, 100.0, 400.5).is_err());
    assert!(super::clip_range(&book, f64::NAN, 10.0).is_err());
}
