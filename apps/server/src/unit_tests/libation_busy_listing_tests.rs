//! The Audible listing while a job, a sign-in or another listing has the
//! Libation job lock. The fake CLI blocks on a `libation-hold-<command>` file
//! and leaves `libation-held-<command>` once it does.

use super::*;
use std::path::Path;
use std::time::Duration;

const ACCOUNTS: &str = "marge@example.com\tMarge\tus\tyes\tyes\n";

fn write_export(root: &Path, asins: &[&str]) {
    let rows = asins
        .iter()
        .map(|asin| {
            serde_json::json!({
                "Account": "marge@example.com",
                "Locale": "us",
                "Audible Product Id": asin,
                "Title": format!("Title {asin}"),
            })
        })
        .collect::<Vec<_>>();
    std::fs::write(
        root.join("libation-export.json"),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
}

fn shared_profile(root: &Path, asins: &[&str]) -> super::AppState {
    let (state, _) = fake_libation_state(root);
    std::fs::write(root.join("libation-accounts.tsv"), ACCOUNTS).unwrap();
    write_export(root, asins);
    state
}

fn hold(root: &Path, command: &str) {
    std::fs::write(root.join(format!("libation-hold-{command}")), "").unwrap();
}

fn release(root: &Path, command: &str) {
    std::fs::remove_file(root.join(format!("libation-hold-{command}"))).unwrap();
}

async fn wait_until_held(root: &Path, command: &str) {
    let held = root.join(format!("libation-held-{command}"));
    tokio::time::timeout(Duration::from_secs(10), async {
        while !held.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the CLI never reached {command}"));
}

struct Listing {
    books: Vec<serde_json::Value>,
    stale: bool,
}

impl Listing {
    fn asins(&self) -> Vec<&str> {
        self.books
            .iter()
            .map(|book| book["asin"].as_str().unwrap())
            .collect()
    }

    fn book(&self, asin: &str) -> &serde_json::Value {
        self.books.iter().find(|book| book["asin"] == asin).unwrap()
    }
}

async fn list(state: &super::AppState, user: super::AuthUser) -> Result<Listing, super::ApiError> {
    let response = super::list_libation_books_response(
        super::State(state.clone()),
        super::Extension(user),
        super::HeaderMap::new(),
    )
    .await?;
    let stale = response
        .headers()
        .contains_key(super::LIBATION_STALE_HEADER);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Ok(Listing {
        books: serde_json::from_slice(&body).unwrap(),
        stale,
    })
}

/// A listing that must not wait for the lock.
async fn list_now(state: &super::AppState, user: super::AuthUser) -> Listing {
    tokio::time::timeout(Duration::from_secs(5), list(state, user))
        .await
        .expect("the listing waited for the running job")
        .unwrap()
}

async fn many_listings(state: &super::AppState, count: usize) -> Vec<Listing> {
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..count {
        let state = state.clone();
        tasks.spawn(async move { list_now(&state, admin_user()).await });
    }
    tasks.join_all().await
}

async fn download(state: &super::AppState, asin: &str) -> String {
    super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path(asin.to_string()),
    )
    .await
    .unwrap()
    .0
    .job_id
}

fn export_runs(root: &Path) -> usize {
    std::fs::read_to_string(root.join("libation.log"))
        .unwrap()
        .lines()
        .filter(|line| *line == "start export")
        .count()
}

async fn running_job(state: &super::AppState) -> String {
    super::create_job_with_state(state, "libation-liberate", None, "running", false)
        .await
        .0
}

async fn add_managed_account(state: &super::AppState, id: &str, label: &str, account_id: &str) {
    let account = super::ManagedLibationAccount {
        id: id.to_string(),
        label: label.to_string(),
        account_id: account_id.to_string(),
        locale: "us".to_string(),
        added_by: "admin".to_string(),
        added_at: super::now_unix_string(),
        connection_state: "connected".to_string(),
        authenticated: true,
        last_successful_auth: None,
        last_successful_refresh: None,
        last_error: None,
    };
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts.push(account);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_download_leaves_the_audible_listing_and_requests_working() {
    let root = tempfile::tempdir().unwrap();
    let asins = ["B000BUSY01", "B000BUSY02", "B000BUSY03"];
    let state = shared_profile(root.path(), &asins);
    let fresh = list(&state, admin_user()).await.unwrap();
    assert!(!fresh.stale);

    let first = download(&state, asins[0]).await;
    let first = wait_for_finished_job(&state, &first).await;
    assert_eq!(first.status, "completed", "{:?}", first.error);
    hold(root.path(), "liberate");
    let second = download(&state, asins[1]).await;
    wait_until_held(root.path(), "liberate").await;
    let exports = export_runs(root.path());

    // Many clients at once neither queue for the lock nor run the CLI.
    let listings = many_listings(&state, 50).await;
    for listing in &listings {
        assert!(listing.stale, "an old list must say so");
        assert_eq!(listing.asins(), asins);
        // The first download finished after the export was made.
        assert!(listing.book(asins[0])["localBookId"].is_string());
        assert!(listing.book(asins[1])["localBookId"].is_null());
        assert_eq!(listing.book(asins[0])["accountId"], "marge@example.com");
    }

    // A reader sees exactly what a fresh list would show them.
    let mut reader = approval_reader();
    let listing = list_now(&state, reader.clone()).await;
    assert!(listing.book(asins[0])["localBookId"].is_string());
    assert!(listing.books.iter().all(|book| book["accountId"].is_null()));
    assert!(
        !serde_json::to_string(&listing.books)
            .unwrap()
            .contains("marge@example.com")
    );
    reader.allowed_book_ids = Some(Vec::new());
    let listing = list_now(&state, reader.clone()).await;
    assert!(listing.book(asins[0])["localBookId"].is_null());

    // And can ask for a book without being told that Libation is busy.
    let profile_id = listing.book(asins[2])["profileId"].as_str().unwrap();
    let request = |asin: &str| {
        super::create_libation_download_request(
            super::State(state.clone()),
            super::Extension(reader.clone()),
            super::Path(asin.to_string()),
            super::Json(super::CreateLibationDownloadRequest {
                profile_id: Some(profile_id.to_string()),
            }),
        )
    };
    let requested = request(asins[2]).await.unwrap().0;
    assert_eq!(requested.status, "pending");
    assert_eq!(requested.title, "Title B000BUSY03");
    let unknown = request("B000NOTOWN").await.unwrap_err();
    assert_eq!(unknown.status, super::StatusCode::NOT_FOUND);
    assert_eq!(export_runs(root.path()), exports);

    release(root.path(), "liberate");
    let second = wait_for_finished_job(&state, &second).await;
    assert_eq!(second.status, "completed", "{:?}", second.error);
    let fresh = list(&state, admin_user()).await.unwrap();
    assert!(!fresh.stale);
    assert!(fresh.book(asins[1])["localBookId"].is_string());
    assert!(export_runs(root.path()) > exports);
}

#[tokio::test]
async fn a_job_that_starts_before_any_listing_still_leaves_one_to_show() {
    // A restart resumes interrupted downloads before anyone opens Get books.
    for held in ["liberate", "scan"] {
        let root = tempfile::tempdir().unwrap();
        let state = shared_profile(root.path(), &["B000COLD01"]);
        hold(root.path(), held);
        let job_id = if held == "liberate" {
            download(&state, "B000COLD01").await
        } else {
            super::sync_libation_library(
                super::State(state.clone()),
                super::Extension(admin_user()),
            )
            .await
            .unwrap()
            .0
            .job_id
        };
        let listings = many_listings(&state, 20).await;
        for listing in &listings {
            assert_eq!(listing.asins(), ["B000COLD01"], "during {held}");
        }
        wait_until_held(root.path(), held).await;
        assert_eq!(
            list_now(&state, approval_reader()).await.asins(),
            ["B000COLD01"]
        );
        release(root.path(), held);
        let job = wait_for_finished_job(&state, &job_id).await;
        assert_eq!(job.status, "completed", "{:?}", job.error);
    }
}

#[tokio::test]
async fn a_listing_with_nothing_to_show_says_libation_is_busy_before_clients_give_up() {
    let root = tempfile::tempdir().unwrap();
    let state = shared_profile(root.path(), &["B000COLD01"]);
    running_job(&state).await;
    let _lock = state.libation_job_lock.lock().await;
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let Err(error) = list(&state, admin_user()).await else {
        panic!("an unknown library must not be listed as an empty one");
    };
    assert_eq!(error.status, super::StatusCode::SERVICE_UNAVAILABLE);
    assert!(error.message.contains("busy"));
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[tokio::test]
async fn an_old_list_follows_account_changes_at_once() {
    let root = tempfile::tempdir().unwrap();
    let state = shared_profile(root.path(), &["B000ACCT01"]);
    add_managed_account(&state, "profile-a", "Ann", "ann@example.com").await;
    add_managed_account(&state, "profile-b", "Bob", "bob@example.com").await;
    let profiles = |listing: &Listing| {
        listing
            .books
            .iter()
            .map(|book| {
                (
                    book["profileId"].as_str().unwrap().to_string(),
                    book["profileName"].as_str().unwrap().to_string(),
                )
            })
            .collect::<Vec<_>>()
    };
    let row = |id: &str, name: &str| (id.to_string(), name.to_string());
    let listing = list(&state, admin_user()).await.unwrap();
    assert_eq!(
        profiles(&listing),
        [row("profile-a", "Ann"), row("profile-b", "Bob")]
    );

    let remove = |id: &str| {
        super::delete_libation_account(
            super::State(state.clone()),
            super::OwnerUser,
            super::Path(id.to_string()),
        )
    };
    let lock = state.libation_job_lock.lock().await;
    running_job(&state).await;
    // Libation is using the accounts, so removing one is refused as before.
    let refused = remove("profile-a").await.unwrap_err();
    assert_eq!(refused.status, super::StatusCode::CONFLICT);
    let _ = super::update_libation_account(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
        super::Path("profile-b".to_string()),
        super::Json(super::UpdateLibationAccountRequest {
            label: "Robert".to_string(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        profiles(&list_now(&state, approval_reader()).await),
        [row("profile-a", "Ann"), row("profile-b", "Robert")]
    );

    drop(lock);
    remove("profile-a").await.unwrap();
    let _lock = state.libation_job_lock.lock().await;
    assert_eq!(
        profiles(&list_now(&state, approval_reader()).await),
        [row("profile-b", "Robert")]
    );

    // Reconnecting the entry as another Audible login must not show the
    // purchases of the one before it.
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts[0].account_id = "carol@example.com".to_string();
            Ok(())
        })
        .await
        .unwrap();
    tokio::time::pause();
    let Err(error) = list(&state, approval_reader()).await else {
        panic!("the previous login's purchases were listed");
    };
    assert_eq!(error.status, super::StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn a_failed_export_during_a_job_keeps_the_last_good_list() {
    let root = tempfile::tempdir().unwrap();
    let state = shared_profile(root.path(), &["B000GOOD01"]);
    list(&state, admin_user()).await.unwrap();
    super::invalidate_libation_export_cache(&state).await;
    std::fs::write(root.path().join("libation-export.json"), "not JSON").unwrap();
    let lock = state.libation_job_lock.lock().await;
    let job_id = running_job(&state).await;
    super::fill_libation_exports(&state).await;
    let listing = list_now(&state, admin_user()).await;
    assert!(listing.stale);
    assert_eq!(listing.asins(), ["B000GOOD01"]);

    // Once Libation is free, its failure is reported rather than hidden.
    super::update_job_finished(&state, &job_id, "completed", None, None).await;
    drop(lock);
    assert!(list(&state, admin_user()).await.is_err());
}

#[tokio::test]
async fn a_listing_after_a_finished_job_waits_for_the_new_export() {
    let root = tempfile::tempdir().unwrap();
    let state = shared_profile(root.path(), &["B000PREV01"]);
    list(&state, admin_user()).await.unwrap();
    super::invalidate_libation_export_cache(&state).await;
    write_export(root.path(), &["B000PREV01", "B000NEXT01"]);

    // A status check or another listing has the CLI, not a job.
    let lock = state.libation_job_lock.lock().await;
    let waiting = tokio::spawn({
        let state = state.clone();
        async move { list(&state, admin_user()).await.unwrap() }
    });
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(!waiting.is_finished(), "new purchases were left out");
    drop(lock);
    let listing = waiting.await.unwrap();
    assert!(!listing.stale);
    assert_eq!(listing.asins(), ["B000PREV01", "B000NEXT01"]);
}

#[tokio::test]
async fn a_cli_that_hangs_holds_up_only_the_listing_that_started_it() {
    for listed_before in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let state = shared_profile(root.path(), &["B000HANG01"]);
        if listed_before {
            list(&state, admin_user()).await.unwrap();
            super::invalidate_libation_export_cache(&state).await;
        }
        hold(root.path(), "export");
        let hung = tokio::spawn({
            let state = state.clone();
            async move { list(&state, admin_user()).await.map(|_| ()) }
        });
        wait_until_held(root.path(), "export").await;

        // Clients give up after 30 seconds, so the others hear back before.
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        let answer = list(&state, admin_user()).await;
        assert!(started.elapsed() < Duration::from_secs(25));
        tokio::time::resume();
        if listed_before {
            let listing = answer.unwrap();
            assert!(listing.stale);
            assert_eq!(listing.asins(), ["B000HANG01"]);
        } else {
            let Err(error) = answer else {
                panic!("an unknown library must not be listed as an empty one");
            };
            assert_eq!(error.status, super::StatusCode::SERVICE_UNAVAILABLE);
        }

        // Its client leaving stops the CLI and frees the lock for the next.
        hung.abort();
        assert!(hung.await.unwrap_err().is_cancelled());
        release(root.path(), "export");
        assert!(!list(&state, admin_user()).await.unwrap().stale);
    }
}

#[tokio::test]
async fn a_linked_accounts_list_is_reused_until_a_job_changes_it() {
    let root = tempfile::tempdir().unwrap();
    let state = shared_profile(root.path(), &["B000LINK01"]);
    add_managed_account(&state, "profile-a", "Ann", "ann@example.com").await;
    let profile = super::all_libation_profiles(&state).await.remove(0);
    assert!(profile.managed);
    list(&state, admin_user()).await.unwrap();
    assert_eq!(export_runs(root.path()), 1);

    super::age_libation_export(&profile, Duration::from_secs(120)).await;
    let listing = list(&state, admin_user()).await.unwrap();
    assert!(!listing.stale);
    assert_eq!(listing.asins(), ["B000LINK01"]);
    assert_eq!(export_runs(root.path()), 1);

    // Granting a reader access still asks Libation again.
    assert!(
        super::profile_owns_asin(&state, &profile, "B000LINK01")
            .await
            .unwrap()
    );
    assert_eq!(export_runs(root.path()), 2);

    write_export(root.path(), &["B000LINK01", "B000LINK02"]);
    let created =
        super::sync_libation_library(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    wait_for_finished_job(&state, &created.job_id).await;
    let listing = list(&state, admin_user()).await.unwrap();
    assert!(!listing.stale);
    assert_eq!(listing.asins(), ["B000LINK01", "B000LINK02"]);
}

#[tokio::test]
async fn the_shared_profiles_list_is_still_exported_again_after_a_minute() {
    let root = tempfile::tempdir().unwrap();
    let state = shared_profile(root.path(), &["B000SHRD01"]);
    let profile = super::all_libation_profiles(&state).await.remove(0);
    list(&state, admin_user()).await.unwrap();
    super::age_libation_export(&profile, Duration::from_secs(120)).await;

    // Nothing is known to have changed, so a status check using the CLI is
    // not worth waiting for.
    let lock = state.libation_job_lock.lock().await;
    let listing = list_now(&state, admin_user()).await;
    assert!(listing.stale);
    assert_eq!(listing.asins(), ["B000SHRD01"]);
    drop(lock);

    // The Libation app removed the account's books in the meantime.
    write_export(root.path(), &[]);
    let listing = list(&state, admin_user()).await.unwrap();
    assert!(!listing.stale);
    assert!(listing.asins().is_empty());
}
