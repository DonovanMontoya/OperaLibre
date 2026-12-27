//! Runs the real server, because the allocator setting belongs to the process.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![expect(
    clippy::disallowed_methods,
    reason = "tests write disposable server fixtures"
)]

use std::{
    env, fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const ACCOUNT: &str = r#"{"username":"owner","password":"owner-password-1234"}"#;
const BOOK_BYTES: u64 = 64 * 1024 * 1024;

struct Server {
    child: Child,
    port: u16,
    _root: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start(allocator_settings: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for folder in ["books/Novel", "home", "bin"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        fs::File::create(root.path().join("books/Novel/track.mp3"))
            .unwrap()
            .set_len(BOOK_BYTES)
            .unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        fs::write(
            root.path().join("server.config"),
            format!(
                "deployment_mode = local\nport = {port}\nlibrary_root = books\ndata_dir = data\ndownload_temp_dir = downloads\nmin_download_free_gib = 0\n"
            ),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_operalibre-server"));
        // The server reads these for settings the file leaves out, which could
        // point it at a real installation.
        for (name, _) in env::vars_os() {
            let text = name.to_string_lossy();
            if ["MALLOC_", "OPERALIBRE_", "LIBATION_"]
                .iter()
                .any(|prefix| text.starts_with(prefix))
            {
                command.env_remove(&name);
            }
        }
        let child = command
            .current_dir(root.path())
            .env_remove("GLIBC_TUNABLES")
            .env_remove("HOST")
            .env("HOME", root.path().join("home"))
            .env("PATH", root.path().join("bin"))
            .env(
                "OPERALIBRE_SERVER_CONFIG",
                root.path().join("server.config"),
            )
            .envs(allocator_settings.iter().copied())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Self {
            child,
            port,
            _root: root,
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(server.child.try_wait().unwrap().is_none(), "server exited");
            assert!(Instant::now() < deadline, "server did not start");
            thread::sleep(Duration::from_millis(20));
        }
        server
    }

    /// Sends one request and returns the status and body. HTTP/1.0, so the
    /// body is never chunked and ends with the connection.
    fn request(&self, method: &str, path: &str, token: &str, body: &str) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        )
        .unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let body = response.split_off(end + 4);
        let status = String::from_utf8_lossy(&response)
            .split(' ')
            .nth(1)
            .and_then(|status| status.parse().ok())
            .unwrap();
        (status, body)
    }

    /// Creates the owner or signs in, and returns the session token.
    fn post_account(&self, path: &str) -> String {
        let (status, body) = self.request("POST", path, "", ACCOUNT);
        assert_eq!(status, 200, "{path}: {}", String::from_utf8_lossy(&body));
        let session: serde_json::Value = serde_json::from_slice(&body).unwrap();
        session["token"].as_str().unwrap().to_owned()
    }

    /// Pages the kernel has had to hand the process so far.
    fn page_faults(&self) -> u64 {
        let stat = fs::read_to_string(format!("/proc/{}/stat", self.child.id())).unwrap();
        let fields = stat.rsplit_once(") ").unwrap().1;
        fields.split(' ').nth(7).unwrap().parse().unwrap()
    }

    /// Memory the process holds that is not backed by a file, in KiB.
    fn anonymous_kib(&self) -> u64 {
        fs::read_to_string(format!("/proc/{}/status", self.child.id()))
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("RssAnon:"))
            .and_then(|value| value.trim().strip_suffix(" kB")?.parse().ok())
            .unwrap()
    }

    /// How much more the server holds after a few sign-ins, each of which
    /// works in a 19 MiB buffer and frees it.
    fn growth_after_logins_kib(&self) -> u64 {
        let before = self.anonymous_kib();
        self.post_account("/api/auth/setup");
        for _ in 0..4 {
            self.post_account("/api/auth/login");
        }
        self.anonymous_kib().saturating_sub(before)
    }
}

#[test]
fn password_buffers_go_back_to_the_system_after_each_login() {
    let growth = Server::start(&[]).growth_after_logins_kib();
    assert!(growth < 12 * 1024, "kept {growth} KiB after signing in");
}

#[test]
fn a_download_reuses_its_chunk_memory() {
    let server = Server::start(&[]);
    let token = server.post_account("/api/auth/setup");
    let deadline = Instant::now() + Duration::from_secs(60);
    let id = loop {
        let (status, body) = server.request("GET", "/api/books", &token, "");
        if status == 200 {
            let books: serde_json::Value = serde_json::from_slice(&body).unwrap();
            if let Some(id) = books[0]["id"].as_str() {
                break id.to_owned();
            }
        }
        assert!(Instant::now() < deadline, "the book never appeared");
        thread::sleep(Duration::from_millis(20));
    };
    let before = server.page_faults();
    let (status, archive) =
        server.request("GET", &format!("/abs/api/items/{id}/download"), &token, "");
    assert_eq!(status, 200);
    assert!(archive.len() as u64 > BOOK_BYTES, "{}", archive.len());
    // About 10,000 when the heap shrinks after each 256 KiB chunk.
    let faults = server.page_faults() - before;
    assert!(faults < 4_000, "{faults} page faults for one download");
}

#[test]
fn an_owners_allocator_setting_wins() {
    let environment = [
        ("MALLOC_MMAP_THRESHOLD_", "33554432"),
        ("MALLOC_TRIM_THRESHOLD_", "67108864"),
    ];
    let tunables = [(
        "GLIBC_TUNABLES",
        "glibc.malloc.mmap_threshold=33554432:glibc.malloc.trim_threshold=67108864",
    )];
    for settings in [&environment[..], &tunables[..]] {
        let growth = Server::start(settings).growth_after_logins_kib();
        assert!(growth > 16 * 1024, "{settings:?} kept only {growth} KiB");
    }
}
