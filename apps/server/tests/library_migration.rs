#![expect(
    clippy::disallowed_methods,
    reason = "tests write disposable library fixtures"
)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const CONFIG: &str = "# Home server\r\nAudioBook-Library = books\r\nData-Dir = state\r\n";

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("books/Novel")).unwrap();
    fs::write(root.path().join("server.config"), CONFIG).unwrap();
    fs::write(root.path().join("books/Novel/track.mp3"), [7; 131073]).unwrap();
    root
}

fn migrate(root: &Path, dest: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_operalibre-server"))
        .current_dir(root)
        .env("OPERALIBRE_SERVER_CONFIG", root.join("server.config"))
        .arg("--migrate-library")
        .arg(dest)
        .output()
        .unwrap()
}

#[test]
fn migration_resumes_a_verified_copy_and_switches_only_the_library_root() {
    let install = fixture();
    let root = install.path();
    let dest = root.join("New Drive");
    fs::create_dir_all(dest.join("Novel")).unwrap();
    fs::copy(
        root.join("books/Novel/track.mp3"),
        dest.join("Novel/track.mp3"),
    )
    .unwrap();
    fs::write(root.join("books/Novel/.cover.png"), b"cover").unwrap();
    fs::create_dir(root.join("books/Empty")).unwrap();
    let out = migrate(root, &dest);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("server.config")).unwrap(),
        format!(
            "# Home server\r\nlibrary_root = {}\r\nData-Dir = state\r\n",
            dest.canonicalize().unwrap().display()
        )
    );
    for path in ["Novel/track.mp3", "Novel/.cover.png"] {
        assert_eq!(
            fs::read(dest.join(path)).unwrap(),
            fs::read(root.join("books").join(path)).unwrap()
        );
    }
    assert!(dest.join("Empty").is_dir());
}

#[test]
fn conflicts_and_overlapping_paths_leave_the_original_configuration_active() {
    let install = fixture();
    let root = install.path();
    let dest = root.join("copy");
    fs::create_dir_all(dest.join("Novel")).unwrap();
    let conflict = dest.join("Novel/track.mp3");
    fs::write(&conflict, [9; 131073]).unwrap();
    for path in [
        &dest,
        root,
        &root.join("books/nested"),
        &root.join("state/books"),
    ] {
        assert!(!migrate(root, path).status.success());
        assert_eq!(
            fs::read_to_string(root.join("server.config")).unwrap(),
            CONFIG
        );
    }
    assert_eq!(fs::read(&conflict).unwrap(), vec![9; 131073]);
    assert!(!root.join("books/nested").exists());
}

#[cfg(unix)]
#[test]
fn copied_entries_keep_ordinary_unix_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let install = fixture();
    let root = install.path();
    fs::set_permissions(root.join("books/Novel"), fs::Permissions::from_mode(0o750)).unwrap();
    fs::set_permissions(
        root.join("books/Novel/track.mp3"),
        fs::Permissions::from_mode(0o640),
    )
    .unwrap();
    let dest = root.join("copy");
    assert!(migrate(root, &dest).status.success());
    assert_eq!(
        fs::metadata(dest.join("Novel"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o750
    );
    assert_eq!(
        fs::metadata(dest.join("Novel/track.mp3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
}

#[test]
fn publicly_served_folders_cannot_become_the_library() {
    let install = fixture();
    let root = install.path();
    let config = format!("{CONFIG}web_dist_dir = web\r\n");
    fs::write(root.join("server.config"), &config).unwrap();
    assert!(!migrate(root, &root.join("web")).status.success());
    assert!(!root.join("web").exists());
    fs::create_dir(root.join("web")).unwrap();
    let dest = root.join("web/books");
    let out = migrate(root, &dest);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("web files"));
    assert!(!dest.exists());
    assert_eq!(
        fs::read_to_string(root.join("server.config")).unwrap(),
        config
    );
}

#[test]
fn environment_only_install_gets_a_config_after_the_copy_succeeds() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let dest = root.path().join("destination");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("Book.m4b"), b"audio").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_operalibre-server"))
        .current_dir(root.path())
        .env_remove("OPERALIBRE_SERVER_CONFIG")
        .env("OPERALIBRE_LIBRARY", &source)
        .env("OPERALIBRE_DATA_DIR", root.path().join("state"))
        .args(["--migrate-library", "destination"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read(dest.join("Book.m4b")).unwrap(), b"audio");
    assert_eq!(
        fs::read_to_string(root.path().join("server.config")).unwrap(),
        format!(
            "library_root = {}\n",
            dest.canonicalize().unwrap().display()
        )
    );
}

#[cfg(unix)]
#[test]
fn migration_does_not_follow_links_out_of_the_library() {
    let install = fixture();
    let root = install.path();
    std::os::unix::fs::symlink(root.join("server.config"), root.join("books/link")).unwrap();
    let dest = root.join("copy");
    assert!(!migrate(root, &dest).status.success());
    assert!(!dest.join("link").exists());
    assert_eq!(
        fs::read_to_string(root.join("server.config")).unwrap(),
        CONFIG
    );
}
