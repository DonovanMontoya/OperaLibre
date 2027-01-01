use super::*;

#[tokio::test]
async fn an_owner_can_upload_a_matching_epub_to_a_book() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&token).await;
    let response = server
        .upload_ebook(
            &book_id,
            &token,
            "Reading Copy.epub",
            alignment::build_test_epub(),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());

    let books = response.json();
    let book = books
        .as_array()
        .unwrap()
        .iter()
        .find(|book| book["id"].as_str() == Some(book_id.as_str()))
        .unwrap();
    assert_eq!(book["readingFile"]["fileName"], "Reading Copy.epub");
    assert_eq!(book["readingFile"]["extension"], "epub");
    assert!(
        server
            .library_root
            .join("Book 00")
            .join("Reading Copy.epub")
            .is_file()
    );
}

#[tokio::test]
async fn ebook_pairing_preserves_short_text_metadata_and_progress_after_rescan() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, track) = server.first_book_and_track(&owner).await;
    let progress = server.send_json("PUT", &format!("/api/books/{id}/progress"), &owner,
        serde_json::json!({"trackId": track, "positionSeconds": 4.0, "bookPositionSeconds": 4.0})).await;
    assert_eq!(progress.status, StatusCode::OK, "{}", progress.text());
    let before = server.get(&format!("/api/books/{id}"), &owner).await.json();
    let response = server
        .upload_ebook(
            &id,
            &owner,
            "short.epub",
            alignment::build_test_epub_with_text("<p>Hi.</p>", "<p>Bye.</p>"),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let edited = server
        .send_json(
            "PUT",
            &format!("/api/books/{id}/metadata"),
            &owner,
            serde_json::json!({"title": "Changed title", "genres": []}),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    rescan_library(&server.state).await.unwrap();
    let after = server.get(&format!("/api/books/{id}"), &owner).await.json();
    assert_eq!(after["readingFile"]["fileName"], "short.epub");
    assert_eq!(after["title"], "Changed title");
    assert_eq!(after["progress"], before["progress"]);
    assert_eq!(after["tracks"], before["tracks"]);
    let served = server
        .get(&format!("/api/books/{id}/readalong"), &owner)
        .await;
    assert_eq!(served.status, StatusCode::OK);
}

#[tokio::test]
async fn ebook_upload_rejects_bad_files_and_cleans_staging() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    for (name, bytes) in [
        ("empty.epub", vec![]),
        ("wrong.pdf", alignment::build_test_epub()),
        ("broken.epub", b"not a zip".to_vec()),
        ("no-text.epub", alignment::build_test_epub_with_text("", "")),
        (
            "expanded.epub",
            alignment::build_test_epub_with_text(&"x".repeat(8 * 1024 * 1024 + 1), ""),
        ),
        (
            "image-dense.epub",
            alignment::build_test_epub_with_text(
                &format!("Prose.{}", "<img/>".repeat(100_001)),
                "",
            ),
        ),
        (
            "malformed.epub",
            alignment::build_test_epub_with_text(
                &format!("Prose.{}", "<script>".repeat(100_001)),
                "",
            ),
        ),
    ] {
        let response = server.upload_ebook(&id, &owner, name, bytes).await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{name}: {}",
            response.text()
        );
        assert_eq!(
            std::fs::read_dir(server.library_root.join("Book 00"))
                .unwrap()
                .count(),
            2
        );
        assert!(
            !server
                .state
                .metadata_overrides
                .read()
                .await
                .books
                .contains_key(&id)
        );
    }
}

#[tokio::test]
async fn ebook_upload_enforces_auth_limits_and_existing_pair() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;
    let (id, _) = server.first_book_and_track(&owner).await;
    for (token, expected) in [
        ("invalid", StatusCode::UNAUTHORIZED),
        (reader.as_str(), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            server
                .upload_ebook(&id, token, "book.epub", alignment::build_test_epub())
                .await
                .status,
            expected
        );
    }
    assert_eq!(
        server
            .upload_ebook("missing", &owner, "book.epub", alignment::build_test_epub())
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    server.state.max_upload_bytes = Some(10);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    assert_eq!(
        server
            .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
            .await
            .status,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        std::fs::read_dir(server.library_root.join("Book 00"))
            .unwrap()
            .count(),
        2
    );
    server.state.max_upload_bytes = None;
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    assert_eq!(
        server
            .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        server
            .upload_ebook(&id, &owner, "another.epub", alignment::build_test_epub())
            .await
            .status,
        StatusCode::CONFLICT
    );
    assert!(!server.library_root.join("Book 00/another.epub").exists());
}

#[tokio::test]
async fn ebook_upload_never_overwrites_an_existing_file() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let destination = server.library_root.join("Book 00/book.epub");
    // External importer wrote a file the catalogue has not scanned yet.
    std::fs::write(&destination, b"original").unwrap();
    let response = server
        .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text());
    assert_eq!(std::fs::read(destination).unwrap(), b"original");
    assert_eq!(
        std::fs::read_dir(server.library_root.join("Book 00"))
            .unwrap()
            .count(),
        3
    );
}

#[tokio::test]
async fn ebook_upload_pairs_root_file_without_touching_neighbor() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    std::fs::write(server.library_root.join("First.wav"), fixture_wav()).unwrap();
    let mut second = fixture_wav();
    *second.last_mut().unwrap() = 1;
    std::fs::write(server.library_root.join("Second.wav"), second).unwrap();
    rescan_library(&server.state).await.unwrap();
    let (id, _) = server.first_book_and_track(&owner).await;
    let short = alignment::build_test_epub_with_text("<p>Hi.</p>", "<p>Bye.</p>");
    let response = server
        .upload_ebook(&id, &owner, "arbitrary.EPUB", short)
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let books = response.json();
    let books = books.as_array().unwrap();
    assert_eq!(books[0]["readingFile"]["fileName"], "First.epub");
    assert_eq!(books[0]["companions"].as_array().unwrap().len(), 1);
    assert!(books[1]["readingFile"].is_null());
    assert!(books[1]["companions"].as_array().unwrap().is_empty());

    // After a rename, discovery finds the text file but misses the saved EPUB.
    let root = &server.library_root;
    std::fs::rename(root.join("First.wav"), root.join("Edited.wav")).unwrap();
    std::fs::write(root.join("Edited.txt"), vec![b'a'; 20_000]).unwrap();
    rescan_library(&server.state).await.unwrap();
    let book = server.get(&format!("/api/books/{id}"), &owner).await.json();
    assert_eq!(book["readingFile"], books[0]["readingFile"]);
    assert_eq!(book["companions"][0]["fileName"], "First.epub");
    assert_eq!(book["companions"][1]["fileName"], "Edited.txt");
}

#[tokio::test]
async fn ebook_upload_pairs_a_root_file_with_an_empty_normalized_stem() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    std::fs::write(server.library_root.join("---.wav"), fixture_wav()).unwrap();
    rescan_library(&server.state).await.unwrap();
    let (id, _) = server.first_book_and_track(&owner).await;

    let response = server
        .upload_ebook(&id, &owner, "arbitrary.epub", alignment::build_test_epub())
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()[0]["readingFile"]["fileName"], "---.epub");

    rescan_library(&server.state).await.unwrap();
    let book = server.get(&format!("/api/books/{id}"), &owner).await.json();
    assert_eq!(book["readingFile"]["fileName"], "---.epub");
}

#[tokio::test]
async fn ebook_upload_can_upgrade_a_non_epub_reading_copy() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    // A text companion already supplies readingFile; the new explicit EPUB wins.
    server
        .add_companions_to_first_book(&owner, &[("book.txt", vec![b'a'; 20_000])])
        .await;
    assert_eq!(
        server.get(&format!("/api/books/{id}"), &owner).await.json()["readingFile"]["extension"],
        "txt"
    );
    let response = server
        .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()[0]["readingFile"]["extension"], "epub");
    assert!(server.library_root.join("Book 00/book.txt").is_file());
}

#[tokio::test]
async fn ebook_upload_rejects_truncated_and_multiple_file_bodies() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let file = alignment::build_test_epub();
    for ending in [b"".as_slice(), b"\r\n--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"second.epub\"\r\n\r\nsecond\r\n--test--\r\n"] {
        let mut bytes = b"--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"book.epub\"\r\n\r\n".to_vec();
        bytes.extend_from_slice(&file);
        bytes.extend_from_slice(ending);
        let response = server.send(Request::builder().method("POST").uri(format!("/api/books/{id}/ebook"))
            .header(header::AUTHORIZATION, format!("Bearer {owner}"))
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=test")
            .body(Body::from(bytes)).unwrap()).await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{}", response.text());
        assert_eq!(std::fs::read_dir(server.library_root.join("Book 00")).unwrap().count(), 2);
    }
}

#[tokio::test]
async fn ebook_upload_refuses_existing_sync_map() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    server
        .state
        .library
        .write()
        .await
        .sync_paths
        .insert(id.clone(), PathBuf::from("existing.sync.json"));
    let response = server
        .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(
        std::fs::read_dir(server.library_root.join("Book 00"))
            .unwrap()
            .count(),
        2
    );
}

#[tokio::test]
async fn ebook_upload_cancellation_removes_staged_bytes() {
    let server = Arc::new(TestServer::start(1).await);
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let scan_guard = server.state.rescan_lock.lock().await;
    let task_server = server.clone();
    let task = tokio::spawn(async move {
        task_server
            .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
            .await
    });
    // The full suite runs hundreds of async tests concurrently on slower CI
    // hosts, so this is a liveness ceiling rather than a scheduling assertion.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if std::fs::read_dir(server.library_root.join("Book 00"))
                .unwrap()
                .count()
                > 2
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(matches!(task.await, Err(error) if error.is_cancelled()));
    drop(scan_guard);
    assert_eq!(
        std::fs::read_dir(server.library_root.join("Book 00"))
            .unwrap()
            .count(),
        2
    );
}

fn audiobook_upload_request(token: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/library/upload")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(
            header::CONTENT_TYPE,
            "multipart/form-data; boundary=operalibre-audiobook-test-boundary",
        )
        .body(body)
        .unwrap()
}

/// The book name part and the start of one audio part, left open.
fn audiobook_upload_head(book_name: &str, audio_name: &str) -> Vec<u8> {
    let boundary = "operalibre-audiobook-test-boundary";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"bookName\"\r\n\r\n{book_name}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{audio_name}\"\r\nContent-Type: audio/wav\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(&fixture_wav());
    body
}

fn upload_staging_dirs(library_root: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(library_root)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(UPLOAD_STAGING_PREFIX)
        })
        .map(|entry| entry.path())
        .collect()
}

#[tokio::test]
async fn audiobook_upload_publishes_the_book_without_leaving_staging() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let mut body = audiobook_upload_head("Uploaded Book", "01 Track.wav");
    body.extend_from_slice(b"\r\n--operalibre-audiobook-test-boundary--\r\n");
    let response = server
        .send(audiobook_upload_request(&owner, Body::from(body)))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(
        std::fs::read(server.library_root.join("Uploaded Book/01 Track.wav")).unwrap(),
        fixture_wav()
    );
    assert!(upload_staging_dirs(&server.library_root).is_empty());
}

#[tokio::test]
async fn cue_upload_errors_leave_the_book_unpublished() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let boundary = "operalibre-audiobook-test-boundary";
    let sheet = |file, time| format!("FILE \"{file}\" WAVE\nTRACK 01 AUDIO\nINDEX 01 {time}");
    for (audio, cue, status) in [
        (
            false,
            sheet("01 Track.wav", "00:00:00"),
            StatusCode::BAD_REQUEST,
        ),
        (
            true,
            sheet("Missing.wav", "00:00:00"),
            StatusCode::BAD_REQUEST,
        ),
        (
            true,
            sheet("01 Track.wav", "00:10:00"),
            StatusCode::BAD_REQUEST,
        ),
        (
            true,
            "x".repeat(MAX_CUE_BYTES as usize + 1),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let mut body = if audio {
            audiobook_upload_head("Disc", "01 Track.wav")
        } else {
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"bookName\"\r\n\r\nDisc")
                .into_bytes()
        };
        body.extend_from_slice(format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"Disc.cue\"\r\n\r\n{cue}\r\n--{boundary}--\r\n").as_bytes());
        let response = server
            .send(audiobook_upload_request(&owner, Body::from(body)))
            .await;
        assert_eq!(response.status, status, "{}", response.text());
        assert!(!server.library_root.join("Disc").exists());
        assert!(upload_staging_dirs(&server.library_root).is_empty());
    }
}

#[tokio::test]
async fn cue_upload_keeps_chapters_when_an_audio_filename_changes_on_disk() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let boundary = "operalibre-audiobook-test-boundary";
    let sheet = |file| {
        format!(
            "\u{feff}file\t\"{file}\"  WAVE\r\n  REM Part: One.wav\r\n  TRACK 01 AUDIO\r\n    TITLE \"Part: One.wav\"\r\n    INDEX 01 00:00:15\r\n"
        )
    };
    let request = |file| {
        let mut body = audiobook_upload_head("Disc", "Part: One.wav");
        body.extend_from_slice(format!(
            "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"Disc.cue\"\r\n\r\n{}\r\n--{boundary}--\r\n", sheet(file)
        ).as_bytes());
        audiobook_upload_request(&owner, Body::from(body))
    };
    // The two original names would sanitize identically. Only the selected one matches.
    let mismatch = server.send(request("Part? One.wav")).await;
    assert_eq!(
        mismatch.status,
        StatusCode::BAD_REQUEST,
        "{}",
        mismatch.text()
    );
    assert!(!server.library_root.join("Disc").exists());

    let uploaded = server.send(request("Part: One.wav")).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{}", uploaded.text());
    let folder = server.library_root.join("Disc");
    assert_eq!(
        std::fs::read(folder.join("Part_ One.wav")).unwrap(),
        fixture_wav()
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("Disc.cue")).unwrap(),
        sheet("Part_ One.wav")
    );
    rescan_library(&server.state).await.unwrap();
    let books = server.get("/api/books", &owner).await.json();
    assert_eq!(books[0]["tracks"][0]["fileName"], "Part_ One.wav");
    assert_eq!(books[0]["chapters"][0]["title"], "Part: One.wav");
    assert_eq!(books[0]["chapters"][0]["startSeconds"], 0.2);
}

#[tokio::test]
async fn audiobook_upload_cancellation_removes_the_staging_folder() {
    let server = Arc::new(TestServer::start(0).await);
    let owner = server.setup_owner().await;
    // The client keeps the body open, as a browser does mid-transfer, and the
    // request is then abandoned the way axum drops a disconnected client's
    // handler.
    let (mut client, body) = tokio::io::duplex(1024 * 1024);
    client
        .write_all(&audiobook_upload_head("Abandoned Book", "01 Track.wav"))
        .await
        .unwrap();
    let task_server = server.clone();
    let task = tokio::spawn(async move {
        task_server
            .send(audiobook_upload_request(
                &owner,
                Body::from_stream(ReaderStream::new(body)),
            ))
            .await
    });
    // A liveness ceiling for slow CI hosts, not a scheduling assertion.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let received = upload_staging_dirs(&server.library_root)
                .iter()
                .filter_map(|dir| std::fs::metadata(dir.join("01 Track.wav")).ok())
                .any(|file| file.len() > 0);
            if received {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(matches!(task.await, Err(error) if error.is_cancelled()));
    assert_eq!(
        upload_staging_dirs(&server.library_root),
        Vec::<std::path::PathBuf>::new()
    );
    assert!(!server.library_root.join("Abandoned Book").exists());
    drop(client);
}

#[cfg(unix)]
#[tokio::test]
async fn ebook_upload_does_not_follow_a_dangling_destination_symlink() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let target = server._root.path().join("outside.epub");
    let destination = server.library_root.join("Book 00/book.epub");
    std::os::unix::fs::symlink(&target, &destination).unwrap();
    let response = server
        .upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub())
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert!(destination.is_symlink());
    assert!(!target.exists());
}

const AUDIOBOOK_UPLOAD_END: &[u8] = b"\r\n--operalibre-audiobook-test-boundary--\r\n";

/// An upload whose client has sent the book name and some audio and then gone
/// quiet, as a phone on a poor connection does.
struct StalledUpload {
    client: tokio::io::DuplexStream,
    response: tokio::task::JoinHandle<TestResponse>,
}

impl StalledUpload {
    /// Returns once the server has audio from this client on disk.
    async fn start(server: &Arc<TestServer>, owner: &str, book_name: &str, audio: &str) -> Self {
        let (mut client, body) = tokio::io::duplex(1024 * 1024);
        client
            .write_all(&audiobook_upload_head(book_name, audio))
            .await
            .unwrap();
        let request = audiobook_upload_request(owner, Body::from_stream(ReaderStream::new(body)));
        let task_server = server.clone();
        let response = tokio::spawn(async move { task_server.send(request).await });
        within_limit(async {
            while !upload_staging_dirs(&server.library_root)
                .iter()
                .any(|dir| std::fs::metadata(dir.join(audio)).is_ok_and(|file| file.len() > 0))
            {
                tokio::task::yield_now().await;
            }
        })
        .await;
        Self { client, response }
    }

    async fn send_rest(&mut self) {
        self.client.write_all(AUDIOBOOK_UPLOAD_END).await.unwrap();
        self.client.shutdown().await.unwrap();
    }

    async fn finish(mut self) -> TestResponse {
        self.send_rest().await;
        within_limit(self.response).await.unwrap()
    }
}

/// A liveness ceiling for slow CI hosts, not a scheduling assertion.
async fn within_limit<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .expect("held up by something that should not block it")
}

fn complete_audiobook_upload(owner: &str, book_name: &str) -> Request<Body> {
    let mut body = audiobook_upload_head(book_name, "01 Track.wav");
    body.extend_from_slice(AUDIOBOOK_UPLOAD_END);
    audiobook_upload_request(owner, Body::from(body))
}

#[tokio::test]
async fn a_stalled_audiobook_upload_does_not_hold_up_other_library_changes() {
    let server = Arc::new(TestServer::start(3).await);
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let slow = StalledUpload::start(&server, &owner, "Slow Book", "01 Track.wav").await;

    let paired =
        within_limit(server.upload_ebook(&id, &owner, "book.epub", alignment::build_test_epub()))
            .await;
    assert_eq!(paired.status, StatusCode::OK, "{}", paired.text());
    for uri in [
        format!("/api/books/{id}/cover"),
        format!("/api/books/{id}/download"),
    ] {
        let changed =
            within_limit(server.send_json("DELETE", &uri, &owner, serde_json::json!({}))).await;
        assert_eq!(changed.status, StatusCode::OK, "{uri}: {}", changed.text());
    }
    assert!(!server.library_root.join("Book 00").exists());
    // The scans above met the unfinished book and left it alone.
    let books = server.get("/api/books", &owner).await.json();
    let books = books.as_array().unwrap();
    assert_eq!(books.len(), 2);
    assert!(books.iter().all(|book| book["id"] != id.as_str()));

    let slow = slow.finish().await;
    assert_eq!(slow.status, StatusCode::OK, "{}", slow.text());
    assert_eq!(
        std::fs::read(server.library_root.join("Slow Book/01 Track.wav")).unwrap(),
        fixture_wav()
    );
    assert!(upload_staging_dirs(&server.library_root).is_empty());
}

/// Send an upload behind another one, and check that it waits for its turn
/// without a folder of its own.
async fn waiting_upload(
    server: &Arc<TestServer>,
    request: Request<Body>,
) -> tokio::task::JoinHandle<TestResponse> {
    let task_server = server.clone();
    let mut response = tokio::spawn(async move { task_server.send(request).await });
    let early = tokio::time::timeout(Duration::from_millis(200), &mut response).await;
    assert!(early.is_err(), "answered before its turn");
    assert_eq!(upload_staging_dirs(&server.library_root).len(), 1);
    response
}

#[tokio::test]
async fn a_second_audiobook_upload_waits_for_the_first() {
    let server = Arc::new(TestServer::start(0).await);
    let owner = server.setup_owner().await;
    let first = StalledUpload::start(&server, &owner, "First Book", "01 Track.wav").await;
    let second = waiting_upload(&server, complete_audiobook_upload(&owner, "Second Book")).await;
    let same_name = waiting_upload(&server, complete_audiobook_upload(&owner, "First Book")).await;

    assert_eq!(first.finish().await.status, StatusCode::OK);
    let second = within_limit(second).await.unwrap();
    assert_eq!(second.status, StatusCode::OK, "{}", second.text());
    assert_eq!(second.json().as_array().unwrap().len(), 2);
    let lost = within_limit(same_name).await.unwrap();
    assert_eq!(lost.status, StatusCode::CONFLICT, "{}", lost.text());
    assert!(
        lost.text()
            .contains("A library folder named 'First Book' already exists"),
        "{}",
        lost.text()
    );
    assert!(upload_staging_dirs(&server.library_root).is_empty());
}

#[tokio::test]
async fn a_waiting_upload_whose_client_left_does_not_block_the_next() {
    let server = Arc::new(TestServer::start(0).await);
    let owner = server.setup_owner().await;
    let first = StalledUpload::start(&server, &owner, "First Book", "01 Track.wav").await;
    let dropped = waiting_upload(&server, complete_audiobook_upload(&owner, "Dropped")).await;
    // Nobody reads this body yet, so nobody notices that it was cut short.
    let cut_short = audiobook_upload_head("Cut Short", "01 Track.wav");
    let cut_short = audiobook_upload_request(&owner, Body::from(cut_short));
    let cut_short = waiting_upload(&server, cut_short).await;
    let next = waiting_upload(&server, complete_audiobook_upload(&owner, "Next Book")).await;
    dropped.abort();
    assert!(matches!(dropped.await, Err(error) if error.is_cancelled()));

    assert_eq!(first.finish().await.status, StatusCode::OK);
    let cut_short = within_limit(cut_short).await.unwrap();
    assert_eq!(cut_short.status, StatusCode::BAD_REQUEST);
    let next = within_limit(next).await.unwrap();
    assert_eq!(next.status, StatusCode::OK, "{}", next.text());
    assert_eq!(next.json().as_array().unwrap().len(), 2);
    assert!(upload_staging_dirs(&server.library_root).is_empty());
}

/// The move reads the server's configuration file, so this test runs again in
/// a process of its own that has one.
#[tokio::test]
async fn a_library_move_waits_for_uploads_but_does_not_stop_them_while_it_waits_for_jobs() {
    const CHILD: &str = "OPERALIBRE_TEST_LIBRARY_MOVE";
    let Some(config) = std::env::var_os(CHILD) else {
        let folder = tempfile::tempdir().unwrap();
        let config = folder.path().join("server.config");
        let result = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "http_tests::uploads::a_library_move_waits_for_uploads_but_does_not_stop_them_while_it_waits_for_jobs",
                "--nocapture",
            ])
            .env_remove("OPERALIBRE_WEB_DIST_DIR")
            .env("OPERALIBRE_SERVER_CONFIG", &config)
            .env(CHILD, &config)
            .output()
            .await
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    };
    let server = Arc::new(TestServer::start(0).await);
    let owner = server.setup_owner().await;
    std::fs::write(
        &config,
        format!(
            "library_root = {}\ndata_dir = {}\n",
            server.library_root.display(),
            server.state.database_path.parent().unwrap().display()
        ),
    )
    .unwrap();
    let relocation = &server.state.relocation;
    let moved_to = server._root.path().join("moved");
    let move_status = async || server.get("/api/library/migration", &owner).await.json();

    // A job that can run for hours, and a move queued behind it.
    let job = relocation.writers.read().await;
    let started = server
        .send_json(
            "POST",
            "/api/library/migration",
            &owner,
            serde_json::json!({"destination": moved_to, "confirmed": true}),
        )
        .await;
    assert_eq!(started.status, StatusCode::ACCEPTED, "{}", started.text());
    within_limit(async {
        while relocation.writers.try_read().is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    let uploaded = within_limit(server.send(complete_audiobook_upload(&owner, "Meanwhile"))).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{}", uploaded.text());

    // Without the job, the move is next in line behind an upload in progress,
    // and a later upload is behind the move. A move that did not wait would be
    // done well before the first one is.
    let slow = StalledUpload::start(&server, &owner, "Slow Book", "01 Track.wav").await;
    drop(job);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let later = waiting_upload(&server, complete_audiobook_upload(&owner, "Later Book")).await;
    assert_eq!(move_status().await["state"], "moving");
    assert!(!moved_to.exists());
    let slow = slow.finish().await;
    assert_eq!(slow.status, StatusCode::OK, "{}", slow.text());
    let later = within_limit(later).await.unwrap();
    assert_eq!(later.status, StatusCode::OK, "{}", later.text());

    within_limit(async {
        while move_status().await["state"] == "moving" {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(move_status().await["state"], "complete");
    for book in ["Meanwhile", "Slow Book", "Later Book"] {
        assert_eq!(
            std::fs::read(moved_to.join(book).join("01 Track.wav")).unwrap(),
            fixture_wav()
        );
    }
    assert!(upload_staging_dirs(&moved_to).is_empty());
    let books = server.get("/api/books", &owner).await.json();
    assert_eq!(books.as_array().unwrap().len(), 3);
}

/// Send the rest of an upload while something else holds the upload lock, and
/// let its client leave once the server has all of it and waits for that lock.
async fn arrive_and_leave(server: &Arc<TestServer>, mut upload: StalledUpload) {
    let users_of_the_lock = Arc::strong_count(&server.state.upload_lock);
    upload.send_rest().await;
    within_limit(async {
        while Arc::strong_count(&server.state.upload_lock) == users_of_the_lock {
            tokio::task::yield_now().await;
        }
    })
    .await;
    upload.response.abort();
    assert!(matches!(upload.response.await, Err(error) if error.is_cancelled()));
}

#[tokio::test]
async fn an_audiobook_that_arrived_is_published_after_its_client_left() {
    let server = Arc::new(TestServer::start(1).await);
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    for (kind, file) in [
        ("ebook", alignment::build_test_epub()),
        ("cover", updates_and_covers::cover_fixture([2, 3, 4])),
    ] {
        let slow = StalledUpload::start(&server, &owner, kind, "01 Track.wav").await;
        // An EPUB or cover that started later stalls with the upload lock held.
        let (mut client, body) = tokio::io::duplex(1024 * 1024);
        let head = "--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"book.epub\"\r\n\r\n";
        client.write_all(head.as_bytes()).await.unwrap();
        let request = Request::builder()
            .method("POST")
            .uri(format!("/api/books/{id}/{kind}"))
            .header(header::AUTHORIZATION, format!("Bearer {owner}"))
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=test")
            .body(Body::from_stream(ReaderStream::new(body)))
            .unwrap();
        let task_server = server.clone();
        let stalled = tokio::spawn(async move { task_server.send(request).await });
        within_limit(async {
            while server.state.upload_lock.try_lock().is_ok() {
                tokio::task::yield_now().await;
            }
        })
        .await;

        arrive_and_leave(&server, slow).await;
        assert!(!server.library_root.join(kind).exists());
        // The next upload and a library move still wait for this one.
        assert!(server.state.relocation.uploads.try_lock().is_err());
        client.write_all(&file).await.unwrap();
        client.write_all(b"\r\n--test--\r\n").await.unwrap();
        client.shutdown().await.unwrap();
        let stalled = within_limit(stalled).await.unwrap();
        assert_eq!(stalled.status, StatusCode::OK, "{}", stalled.text());

        // The owner saw no answer and sends the book again.
        let again = within_limit(server.send(complete_audiobook_upload(&owner, kind))).await;
        assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text());
        assert_eq!(
            std::fs::read(server.library_root.join(kind).join("01 Track.wav")).unwrap(),
            fixture_wav()
        );
        assert!(upload_staging_dirs(&server.library_root).is_empty());
    }
    let books = server.get("/api/books", &owner).await.json();
    assert_eq!(books.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn a_stop_waits_briefly_for_an_arrived_upload_and_for_nothing_else() {
    let server = Arc::new(TestServer::start(0).await);
    let owner = server.setup_owner().await;
    let stop_wait = async || {
        // The clock jumps to the next timer once nothing else can run.
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        finish_publishing(&server.state).await;
        tokio::time::resume();
        started.elapsed()
    };
    // Still being received. A library move holds the same lock.
    let upload = StalledUpload::start(&server, &owner, "Arrived", "01 Track.wav").await;
    assert!(server.state.relocation.uploads.try_lock().is_err());
    assert!(stop_wait().await < Duration::from_secs(1));

    let other_change = within_limit(server.state.upload_lock.lock()).await;
    arrive_and_leave(&server, upload).await;
    let waited = stop_wait().await;
    assert!(waited >= Duration::from_secs(5) && waited < Duration::from_secs(6));
    assert!(!server.library_root.join("Arrived").exists());

    drop(other_change);
    within_limit(finish_publishing(&server.state)).await;
    assert!(server.library_root.join("Arrived/01 Track.wav").is_file());
    assert!(upload_staging_dirs(&server.library_root).is_empty());
    assert_eq!(server.state.library.read().await.books.len(), 1);
}

#[tokio::test]
async fn an_upload_that_fails_after_its_client_left_leaves_nothing() {
    let server = Arc::new(TestServer::start(0).await);
    let owner = server.setup_owner().await;
    let upload = StalledUpload::start(&server, &owner, "Taken Name", "01 Track.wav").await;
    let other_change = within_limit(server.state.upload_lock.lock()).await;
    arrive_and_leave(&server, upload).await;
    std::fs::create_dir(server.library_root.join("Taken Name")).unwrap();
    drop(other_change);
    drop(within_limit(server.state.relocation.uploads.lock()).await);
    drop(within_limit(server.state.upload_lock.lock()).await);
    assert!(upload_staging_dirs(&server.library_root).is_empty());
    let kept = std::fs::read_dir(server.library_root.join("Taken Name")).unwrap();
    assert_eq!(kept.count(), 0);
}

#[tokio::test]
async fn an_audiobook_upload_past_the_size_limit_leaves_nothing() {
    let mut server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    server.state.max_upload_bytes = Some(fixture_wav().len() as u64 - 1);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let response = server
        .send(complete_audiobook_upload(&owner, "Too Big"))
        .await;
    assert_eq!(
        response.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        response.text()
    );
    assert!(!server.library_root.join("Too Big").exists());
    assert!(upload_staging_dirs(&server.library_root).is_empty());
}
