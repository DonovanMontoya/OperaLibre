//! Unit tests for server domain logic, grouped by subsystem.

use crate::*;

mod database_and_migration_tests;
#[cfg(unix)]
mod libation_busy_listing_tests;
mod libation_imports_tests;
mod libation_workflows_tests;
mod library_identity_tests;
mod listing_stamp_tests;
mod loose_companion_tests;
mod metadata_and_media_tests;
mod progress_decisions_tests;
pub(crate) mod property_tests;
mod sidecars_and_sync_tests;

use database_and_migration_tests::{abs_decision_book, legacy_data_dir};
#[cfg(unix)]
use libation_workflows_tests::wait_for_finished_job;
use library_identity_tests::{IdentityFixture, book_aliases, resolve_scan, write_book};
use progress_decisions_tests::{decided_position, decision_book, decision_update, stored_at};

fn track_with_duration(id: &str, index: usize, duration_seconds: Option<f64>) -> super::Track {
    super::Track {
        id: id.to_string(),
        title: id.to_string(),
        file_name: format!("{id}.mp3"),
        index,
        duration_seconds,
        stream_url: String::new(),
        chapters: Vec::new(),
        metadata: Default::default(),
    }
}

fn book_with_tracks(duration_seconds: Option<f64>, tracks: Vec<super::Track>) -> super::Book {
    super::Book {
        id: "book".to_string(),
        title: "Book".to_string(),
        author: None,
        narrator: None,
        duration_seconds,
        track_count: tracks.len(),
        cover_art_url: None,
        has_cover_override: false,
        cover_art_content_type: None,
        description: None,
        genres: Vec::new(),
        tags: Vec::new(),
        published_date: None,
        asin: None,
        added_at: "1970-01-01T00:00:00Z".to_string(),
        reading_file: None,
        companions: Vec::new(),
        sync_file: None,
        chapters: Vec::new(),
        metadata: Default::default(),
        tracks,
        progress: None,
        shared_progress: Vec::new(),
        volume_gain: super::BOOK_VOLUME_GAIN_DEFAULT,
        volume_gain_source: super::VolumeGainSource::Default,
        auto_volume: true,
        audio_analysis: None,
        audio_fingerprint: String::new(),
    }
}

#[cfg(unix)]
fn write_fake_libation_cli(path: &std::path::Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;

    // Open the script for writing in a separate process. A concurrent fork
    // from the test process could otherwise inherit the writer and make exec
    // fail with ETXTBSY even after the test closes its descriptor.
    let status = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            r#"printf '%s' "$1" > "$2""#,
            "write-libation-fixture",
            script,
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "could not write {}", path.display());
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
pub(crate) fn fake_libation_state(root: &std::path::Path) -> (super::AppState, std::path::PathBuf) {
    let library_root = root.join("library");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&library_root).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    let audio_template = root.join("template.wav");
    let sample_data = vec![0u8; 160];
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + sample_data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(sample_data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&sample_data);
    std::fs::write(&audio_template, wav).unwrap();
    assert!(
        super::read_track_metadata(&audio_template)
            .duration_seconds
            .is_some(),
        "test WAV must be readable by the library scanner"
    );
    let log_path = root.join("libation.log");
    let cli_path = root.join("fake-libation.sh");
    let script = format!(
        r#"#!/bin/sh
if [ "${{DOTNET_SYSTEM_GLOBALIZATION_INVARIANT-}}" != "0" ]; then
  printf 'full globalization was not enabled for Libation\n' >&2
  exit 91
fi
command="$1"
shift
if [ -f '{hold}'"$command" ]; then
  : > '{held}'"$command"
  while [ -f '{hold}'"$command" ]; do sleep 0.02; done
fi
if [ "$command" = "export" ]; then
  export_path=""
  while [ "$#" -gt 0 ]; do
if [ "$1" = "--path" ]; then
  export_path="$2"
  shift 2
else
  shift
fi
  done
  printf 'start export\n' >> '{log}'
  sleep 0.02
  if [ -f '{export}' ]; then
    cp '{export}' "$export_path"
  else
    printf '[]' > "$export_path"
  fi
  printf 'end export\n' >> '{log}'
  exit 0
fi
if [ "$command" = "list-accounts" ]; then
  if [ -f '{accounts}' ]; then
    cat '{accounts}'
  fi
  exit 0
fi
if [ "$command" = "scan" ]; then
  printf 'scan %s\n' "${{1-all}}" >> '{scans}'
  if [ -f '{broken}' ] && {{ [ "$#" -eq 0 ] || [ "$1" = "$(cat '{broken}')" ]; }}; then
    printf 'Authentication failed\n' >&2
    exit 1
  fi
  if [ -f '{shared}' ] && [ "$#" -gt 0 ]; then
    printf '[' > '{export}'
    separator=''
    while IFS= read -r asin || [ -n "$asin" ]; do
      printf '%s{{"Account":"%s","Locale":"us","Audible Product Id":"%s","Title":"Shared title"}}' "$separator" "$1" "$asin" >> '{export}'
      separator=','
    done < '{shared}'
    printf ']' >> '{export}'
  fi
  exit 0
fi
if [ "$command" != "liberate" ]; then
  exit 0
fi
asins=""
books=""
while [ "$#" -gt 0 ]; do
  case "$1" in
--id)
  asins="$asins $2"
  shift 2
  ;;
--override)
  books="${{2#Books=}}"
  shift 2
  ;;
*)
  shift
  ;;
  esac
done
for asin in $asins; do
  printf 'start %s\n' "$asin" >> '{log}'
  sleep 0.08
  if [ "$asin" = "B000THROT0" ]; then
    printf 'Content license denied: CustomerThrottled\n' >&2
  elif [ "$asin" != "B000FAIL00" ]; then
    mkdir -p "$books/Test [$asin]"
    cp '{audio}' "$books/Test [$asin]/Test [$asin].wav"
  fi
  printf 'end %s\n' "$asin" >> '{log}'
done
exit 0
"#,
        log = log_path.display(),
        audio = audio_template.display(),
        export = root.join("libation-export.json").display(),
        accounts = root.join("libation-accounts.tsv").display(),
        scans = root.join("libation-scans.log").display(),
        broken = root.join("libation-broken-account").display(),
        shared = root.join("libation-shared-asin").display(),
        hold = root.join("libation-hold-").display(),
        held = root.join("libation-held-").display()
    );
    write_fake_libation_cli(&cli_path, &script);

    let mut config = crate::test_support::test_config(root);
    config.libation_cli_path = Some(cli_path);
    config.libation_auto_refresh_hours = DEFAULT_LIBATION_AUTO_REFRESH_HOURS;
    let mut state = crate::test_support::test_app_state(&config, "test-server-identity".into());
    state.library = Arc::new(RwLock::new(LibraryState {
        catalogue_ready: true,
        ..LibraryState::default()
    }));
    (state, log_path)
}

#[cfg(unix)]
fn admin_user() -> super::AuthUser {
    super::AuthUser {
        id: "admin".to_string(),
        username: "admin".to_string(),
        is_admin: true,
        is_owner: false,
        can_approve_libation_requests: true,
        allowed_book_ids: None,
        libation_access: super::LibationAccess::Direct,
        share_progress: true,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
    }
}

fn stored_user(id: &str, is_admin: bool, is_owner: bool) -> super::User {
    super::User {
        id: id.to_string(),
        username: id.to_string(),
        password_hash: "unused".to_string(),
        is_admin: is_admin || is_owner,
        is_owner,
        can_approve_libation_requests: is_owner,
        allowed_book_ids: None,
        libation_access: if is_owner {
            super::LibationAccess::Direct
        } else {
            super::LibationAccess::Approval
        },
        share_progress: true,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
        created_at: "0".to_string(),
    }
}

#[cfg(unix)]
fn approval_reader() -> super::AuthUser {
    super::AuthUser {
        id: "reader".to_string(),
        username: "reader".to_string(),
        is_admin: false,
        is_owner: false,
        can_approve_libation_requests: false,
        allowed_book_ids: None,
        libation_access: super::LibationAccess::Approval,
        share_progress: true,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
    }
}
