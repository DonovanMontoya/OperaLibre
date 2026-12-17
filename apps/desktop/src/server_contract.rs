use crate::{admin_api as admin, api};
use std::{
    fs,
    net::TcpListener,
    process::Command,
    time::{Duration, Instant},
};

struct Server(std::process::Child, std::path::PathBuf);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = fs::remove_dir_all(&self.1);
    }
}

fn silent_wav(seconds: usize) -> Vec<u8> {
    // 16_000 bytes per second at this format.
    let samples = vec![0u8; 16_000 * seconds];
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(&samples);
    wav
}

pub(crate) fn temporary_password() -> String {
    use base64::Engine;
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0; 32];
    SystemRandom::new().fill(&mut bytes).unwrap();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

#[test]
#[ignore = "requires the server binary built by the desktop CI job"]
fn desktop_uses_current_server_contracts() -> Result<(), String> {
    let root = std::env::temp_dir().join(format!(
        "operalibre-contract-{}-{}",
        std::process::id(),
        api::now_unix_ms()
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("books")).unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = root.join("server.config");
    fs::write(
        &config,
        format!(
            "deployment_mode = local\nhost = 127.0.0.1\nport = {port}\n\
             library_root = {0}/books\ndata_dir = {0}/data\nweb_dist_dir =\n\
             libation_auto_refresh_hours = 0\n",
            root.display()
        ),
    )
    .unwrap();
    let mut server = Server(
        Command::new(
            env!("CARGO_MANIFEST_DIR").to_owned() + "/../server/target/debug/operalibre-server",
        )
        .env_clear()
        .env("OPERALIBRE_SERVER_CONFIG", config)
        .current_dir(&root)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("build apps/server first"),
        root,
    );
    let url = format!("http://127.0.0.1:{port}");
    let start = Instant::now();
    while api::check_health(&url).is_err() {
        assert!(
            server.0.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(20),
            "scratch server did not start"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let password = temporary_password();
    assert!(api::auth_status(&url, None)?.setup_required);
    let owner = api::setup_admin(&url, "owner", &password, None)?;
    assert!(owner.user.is_owner);
    let session = api::Session {
        server_url: url.clone(),
        token: owner.token,
        media_token: owner.media_token,
    };
    assert!(api::get_books(&session)?.is_empty());
    assert_eq!(admin::get_metrics(&session)?.users, 1);
    api::get_profile_stats(&session)?;
    api::get_finish_feed(&session)?;
    admin::list_jobs(&session)?;
    admin::list_libation_requests(&session)?;
    admin::set_agent_access_enabled(&session, true)?;
    let token = admin::create_agent_token(&session, "Test", &["library".into()])?;
    assert!(!token.token.is_empty());
    assert_eq!(
        admin::list_agent_tokens(&session)?[0].id,
        token.agent_token.id
    );
    admin::delete_agent_token(&session, &token.agent_token.id)?;
    assert!(admin::list_agent_tokens(&session)?.is_empty());
    admin::get_faststart_status(&session)?;
    admin::get_sync_sweep(&session)?;
    admin::get_library_migration(&session)?;
    admin::get_libro_account(&session)?;
    admin::get_book_gifts(&session)?;
    admin::get_chapter_notes_experiment(&session)?;
    let audio = server.1.join("Track.wav");
    fs::write(&audio, silent_wav(10)).unwrap();
    let uploaded = admin::upload_audiobook(&session, "Fixture", &[audio])?;
    let book = &uploaded[0];
    crate::admin_actions::tools::verify_contract(&session, &book.id)?;
    assert_eq!(api::get_books(&session)?[0].id, book.id);
    use crate::listening::{export_file, fetch_resume, rating, update_clip};
    let id = &book.id;
    assert!(fetch_resume(&session, id)?.is_none());
    let account = crate::account_cache::Account {
        server_url: url.clone(),
        username: owner.user.username.clone(),
    };
    let out = server.1.join("offline").join("track.wav");
    let download =
        || crate::downloads::track(&session, &account, id, &book.tracks[0], &out, || false);
    let bytes = download()?;
    let expected = fs::read(&out).unwrap();
    assert_eq!(bytes, expected.len() as u64);
    assert!(out.with_extension("checkpoint").exists());
    fs::rename(&out, out.with_extension("partial")).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(out.with_extension("partial"))
        .unwrap()
        .set_len(2000)
        .unwrap();
    assert_eq!(download()?, bytes);
    assert_eq!(fs::read(&out).unwrap(), expected);
    assert_eq!(download()?, bytes);
    assert_eq!(fs::read(&out).unwrap(), expected);
    assert!(rating(&session, id, None)?.is_none());
    for value in ["loved", "liked", "fine"] {
        assert_eq!(
            rating(&session, id, Some(Some(value)))?.as_deref(),
            Some(value)
        );
        assert_eq!(rating(&session, id, None)?.as_deref(), Some(value));
    }
    assert!(rating(&session, id, Some(None))?.is_none());
    let path = server.1.join("audio.zip");
    export_file(&session, &format!("{url}/api/books/{id}/download"), &path)?;
    let archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    assert_eq!(archive.len(), 1);
    let mut clip = api::create_clip(&session, &book.id, 1.0, 4.0, Some("Test".into()), None)?;
    assert_eq!(api::list_clips(&session, &book.id)?.clips[0].id, clip.id);
    clip.title = Some("Revised".into());
    clip.end_seconds = 6.;
    let revised = update_clip(&session, &clip)?;
    assert_eq!(revised.end_seconds, 6.);
    assert_eq!(revised.title, clip.title);
    api::delete_clip(&session, &book.id, &clip.id)?;
    assert!(api::list_clips(&session, &book.id)?.clips.is_empty());
    let path = server.1.join("Reading.epub");
    let epub = crate::reader::document::tests::epub();
    fs::write(&path, &epub).unwrap();
    let paired = admin::upload_ebook(&session, &book.id, &path)?;
    let edition = crate::reader::edition::Edition {
        id: paired[0].reading_file.as_ref().unwrap().id.clone(),
        format: crate::reader::document::Format::Epub,
        primary: true,
        local: None,
    };
    let section =
        crate::reader::edition::load(Some(&session), &book.id, book.title.clone(), &edition, 0)
            .map_err(|e| e.to_string())?;
    assert!(section.streamed);
    assert_eq!(
        section.doc.chapters[0].paragraphs.last().unwrap(),
        "The lantern went out."
    );
    assert_eq!(api::get_reader_file(&session, &book.id, false)?, epub);
    let reader = admin::create_user(&session, "reader", &password, false)?;
    let login = api::login(&url, "reader", &password)?;
    let other = api::Session {
        server_url: url.clone(),
        token: login.token,
        media_token: login.media_token,
    };
    admin::update_progress_sharing(&session, true, true, true)?;
    admin::update_progress_sharing(&other, true, true, true)?;
    let completion = crate::models::CompletionWritePayload {
        finished: true,
        track_id: Some(book.tracks[0].id.clone()),
        position_seconds: Some(10.),
        book_position_seconds: Some(10.),
        duration_seconds: Some(10.),
        tz_offset_minutes: Some(0),
    };
    api::set_completion(&other, id, &completion).map_err(|_| "finish book")?;
    let feed = api::get_finish_feed(&session)?;
    assert_eq!(feed.unseen_count, 1);
    assert_eq!(
        crate::listening::mark_seen(&session, &feed.entries[0].id)?.unseen_count,
        0
    );
    assert_eq!(admin::list_users(&session)?.len(), 2);
    assert!(admin::set_user_role(&session, &reader.id, true)?.is_admin);
    assert!(!admin::set_user_role(&session, &reader.id, false)?.is_admin);
    assert_eq!(
        admin::set_user_libation_access(&session, &reader.id, "approval")?.libation_access,
        "approval"
    );
    assert_eq!(
        admin::update_user_book_access(&session, &reader.id, Some(&[]))?.allowed_book_ids,
        Some(vec![])
    );
    let new_password = temporary_password();
    admin::reset_user_password(&session, &reader.id, &new_password)?;
    assert_eq!(
        api::login(&url, "reader", &new_password)?.user.id,
        reader.id
    );
    // Removing the last book triggers the server's empty-library safeguard.
    // Keep a second book and verify that only the selected files disappear.
    let second = server.1.join("Second.wav");
    fs::write(&second, silent_wav(12)).unwrap();
    assert_eq!(
        admin::upload_audiobook(&session, "Second", &[second])?.len(),
        2
    );
    crate::listening::remove_from_server(&session, &book.id)?;
    let remaining = api::get_books(&session)?;
    assert_eq!(remaining.len(), 1);
    assert!(
        !remaining.iter().any(|b| b.id == book.id),
        "Still present: {:?}",
        remaining
            .iter()
            .map(|b| (&b.title, &b.id))
            .collect::<Vec<_>>()
    );
    admin::delete_user(&session, &reader.id)?;
    assert_eq!(admin::list_users(&session)?.len(), 1);
    crate::admin_actions::tools::verify_kobo_transfer(&session, &server.1)?;
    Ok(())
}
