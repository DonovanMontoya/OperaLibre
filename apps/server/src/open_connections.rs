//! The connections an update waits for before the server restarts.
//!
//! A player asks for the rest of a file, fills its buffer and then stops
//! reading, so a paused listener keeps a response open that never ends. Each
//! connection records whether that is all it is doing, so that an update can
//! tell it from an upload, a download or a save that is still moving.

use crate::*;
use axum::{
    body::{BodyDataStream, Bytes},
    middleware::AddExtension,
};
use futures_core::Stream;
use std::{
    pin::Pin,
    sync::{PoisonError, Weak},
    task::{Context, Poll},
};
use tokio::time::Instant;
use tower::Layer;

/// How long a track may go unread before an update stops waiting for it. A
/// slow link also leaves long gaps between chunks: the next one is asked for
/// once a good part of the socket's buffer has drained. With gaps this long
/// that buffer holds more than the client can take before the update's limit,
/// so waiting would not have let such a download finish.
const UNREAD_TRACK: Duration = Duration::from_secs(10);

/// What answers the requests of one connection.
type AppService = AddExtension<Router, ConnectInfo<SocketAddr>>;
type RecordedService = AddExtension<AppService, Arc<ClientConnection>>;

#[derive(Clone, Default)]
pub(crate) struct OpenConnections(Arc<std::sync::Mutex<Vec<Weak<ClientConnection>>>>);

/// Held by one connection's service, and so for as long as it is open.
#[derive(Default)]
pub(crate) struct ClientConnection {
    /// When the client was handed the latest chunk of a track, while it has
    /// not come back for the next one. `None` for everything else.
    unread_since: std::sync::Mutex<Option<Instant>>,
}

impl OpenConnections {
    /// Records the connection that `service` is about to answer.
    pub(crate) fn recorder(&self) -> impl Fn(AppService) -> RecordedService + Clone + use<> {
        let connections = self.clone();
        move |service| Extension(connections.open()).layer(service)
    }

    fn open(&self) -> Arc<ClientConnection> {
        let connection = Arc::new(ClientConnection::default());
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|connection| connection.strong_count() > 0);
        open.push(Arc::downgrade(&connection));
        connection
    }

    /// Whether connections are open and every one of them is a track its
    /// client has stopped reading. A connection doing anything else, or that
    /// has not said what it is for, makes this false.
    pub(crate) fn only_unread_tracks(&self) -> bool {
        let open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut open = open.iter().filter_map(Weak::upgrade).peekable();
        open.peek().is_some()
            && open.all(|connection| {
                connection
                    .unread_since
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_some_and(|since| since.elapsed() >= UNREAD_TRACK)
            })
    }

    /// Make every track now waiting on its client look `UNREAD_TRACK` older,
    /// and say how many there were.
    #[cfg(test)]
    pub(crate) fn age_unread_tracks(&self) -> usize {
        let open = self.0.lock().unwrap();
        open.iter()
            .filter_map(Weak::upgrade)
            .filter(|connection| {
                let mut since = connection.unread_since.lock().unwrap();
                *since = since.and_then(|since| since.checked_sub(UNREAD_TRACK));
                since.is_some()
            })
            .count()
    }
}

impl ClientConnection {
    fn set_unread_since(&self, since: Option<Instant>) {
        *self
            .unread_since
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = since;
    }

    /// Note on this connection how `response`, a track, is being read. The
    /// body is asked for a chunk only once the client has made room for it.
    pub(crate) fn watch_track(self: Arc<Self>, response: Response) -> Response {
        response.map(|body| {
            Body::from_stream(TrackBody {
                chunks: body.into_data_stream(),
                connection: self,
            })
        })
    }
}

struct TrackBody {
    chunks: BodyDataStream,
    connection: Arc<ClientConnection>,
}

impl Stream for TrackBody {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let next = Pin::new(&mut self.chunks).poll_next(context);
        // Waiting on a slow disk is the server's doing, not the client's.
        let handed_over = matches!(next, Poll::Ready(Some(Ok(_))));
        self.connection
            .set_unread_since(handed_over.then(Instant::now));
        next
    }
}

impl Drop for TrackBody {
    fn drop(&mut self) {
        self.connection.set_unread_since(None);
    }
}
