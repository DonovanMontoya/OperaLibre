//! What an update waits for when clients are connected, over real sockets.

use super::*;
use crate::open_connections::OpenConnections;
use tokio::{
    net::{TcpSocket, TcpStream},
    sync::oneshot,
    task::JoinHandle,
    time::{sleep, timeout},
};

/// Longer than both ends of a loopback socket can hold.
const TRACK_BYTES: u64 = 64 * 1024 * 1024;
/// Well short of the limit, and long enough for a track handed one more chunk
/// after it was aged to count as unread again.
const PROMPT: Duration = Duration::from_secs(20);

struct Draining {
    server: TestServer,
    token: String,
    address: SocketAddr,
    connections: OpenConnections,
    stop: Option<oneshot::Sender<ShutdownReason>>,
    drained: JoinHandle<anyhow::Result<()>>,
}

impl Draining {
    async fn start() -> Self {
        let server = TestServer::start(1).await;
        let token = server.setup_owner().await;
        for path in server.state.library.read().await.track_paths.values() {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_len(TRACK_BYTES)
                .unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = OpenConnections::default();
        let (stop, asked) = oneshot::channel();
        let (reason_sender, reason) = oneshot::channel();
        let serve = axum::serve(
            listener,
            tower::util::MapResponse::new(
                server
                    .router
                    .clone()
                    .into_make_service_with_connect_info::<SocketAddr>(),
                connections.recorder(),
            ),
        )
        .with_graceful_shutdown(async move {
            let _ = reason_sender.send(asked.await.unwrap());
        });
        let open = connections.clone();
        let drained = tokio::spawn(async move { serve_until_shutdown(serve, reason, &open).await });
        Self {
            server,
            token,
            address,
            connections,
            stop: Some(stop),
            drained,
        }
    }

    /// Send a request from a client with a small buffer, reading nothing yet.
    async fn request(&self, method: &str, path: &str, headers: &str) -> TcpStream {
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(64 * 1024).unwrap();
        let mut stream = socket.connect(self.address).await.unwrap();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\n{headers}\r\n",
            self.address, self.token
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream
    }

    /// Start playing a track, then stop reading, as a player with a full buffer does.
    async fn play_track(&self) -> TcpStream {
        self.open_track("?play=1").await
    }

    /// Open a track, read its first bytes and then stop.
    async fn open_track(&self, query: &str) -> TcpStream {
        let (book, track) = self.server.first_book_and_track(&self.token).await;
        let path = format!("/api/books/{book}/tracks/{track}/stream{query}");
        let mut stream = self.request("GET", &path, "Range: bytes=0-\r\n").await;
        stream.read_exact(&mut [0; 1024]).await.unwrap();
        // Until the socket is full the server is still handing it chunks.
        sleep(Duration::from_millis(500)).await;
        stream
    }

    fn stop(&mut self, reason: ShutdownReason) {
        self.stop.take().unwrap().send(reason).unwrap();
    }

    async fn drains_promptly(self) -> bool {
        timeout(PROMPT, self.drained).await.is_ok()
    }

    async fn is_still_waiting(&self) -> bool {
        sleep(Duration::from_secs(1)).await;
        !self.drained.is_finished()
    }
}

/// The body bytes left in a response, whose client then hangs up.
async fn read_rest(mut stream: TcpStream) -> Vec<u8> {
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).await.unwrap();
    rest
}

#[tokio::test]
async fn an_update_does_not_wait_for_tracks_nobody_is_reading() {
    let mut server = Draining::start().await;
    let _paused = [server.play_track().await, server.play_track().await];
    assert_eq!(server.connections.age_unread_tracks(), 2);
    server.stop(ShutdownReason::Update);
    assert!(server.drains_promptly().await);
}

#[tokio::test]
async fn an_update_lets_a_track_that_is_being_read_finish() {
    let mut server = Draining::start().await;
    let mut track = server.play_track().await;
    server.connections.age_unread_tracks();
    // Taking more of it is what tells this client from a paused one.
    let mut more = vec![0; 16 * 1024 * 1024];
    track.read_exact(&mut more).await.unwrap();
    server.stop(ShutdownReason::Update);
    assert!(server.is_still_waiting().await);
    let rest = read_rest(track).await;
    assert!(1024 + more.len() as u64 + rest.len() as u64 > TRACK_BYTES);
    assert!(server.drains_promptly().await);
}

/// A phone's offline download, a feed reader or any other app: they use the
/// address the player uses, without its mark.
#[tokio::test]
async fn an_update_waits_for_a_stalled_track_that_is_not_marked_as_playback() {
    let mut server = Draining::start().await;
    let _paused = server.play_track().await;
    let download = server.open_track("").await;
    server.connections.age_unread_tracks();
    server.stop(ShutdownReason::Update);
    assert!(server.is_still_waiting().await);
    assert!(read_rest(download).await.len() as u64 > TRACK_BYTES - 1024);
    assert!(server.drains_promptly().await);
}

#[tokio::test]
async fn an_update_waits_for_a_download_beside_an_unread_track() {
    let mut server = Draining::start().await;
    let _paused = server.play_track().await;
    let (book, _) = server.server.first_book_and_track(&server.token).await;
    let mut download = server
        .request("GET", &format!("/api/books/{book}/download"), "")
        .await;
    download.read_exact(&mut [0; 1024]).await.unwrap();
    assert_eq!(server.connections.age_unread_tracks(), 1);
    server.stop(ShutdownReason::Update);
    assert!(server.is_still_waiting().await);
    assert!(read_rest(download).await.len() as u64 > 2 * TRACK_BYTES - 1024);
    assert!(server.drains_promptly().await);
}

#[tokio::test]
async fn an_update_waits_for_a_request_body_beside_an_unread_track() {
    let mut server = Draining::start().await;
    let _paused = server.play_track().await;
    let mut save = server
        .request(
            "POST",
            "/api/auth/login",
            "Content-Type: application/json\r\nContent-Length: 40\r\n",
        )
        .await;
    save.write_all(b"{").await.unwrap();
    sleep(Duration::from_millis(100)).await;
    server.connections.age_unread_tracks();
    server.stop(ShutdownReason::Update);
    assert!(server.is_still_waiting().await);
    save.write_all(&[b' '; 39]).await.unwrap();
    assert!(read_rest(save).await.starts_with(b"HTTP/1.1 4"));
    assert!(server.drains_promptly().await);
}

#[tokio::test]
async fn a_signal_still_waits_for_an_unread_track() {
    let mut server = Draining::start().await;
    let paused = server.play_track().await;
    server.connections.age_unread_tracks();
    server.stop(ShutdownReason::Signal);
    assert!(server.is_still_waiting().await);
    drop(paused);
    assert!(server.drains_promptly().await);
}
