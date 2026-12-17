use crate::{
    api::{self, Session},
    progress_queue::SerialQueue,
    state::AppState,
};
use serde::Serialize;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

const SKIP_BURST: Duration = Duration::from_secs(3);
const STOP_SETTLE: Duration = Duration::from_millis(1500);
const EXTEND_WINDOW: Duration = Duration::from_secs(300);
static EVENTS: SerialQueue = SerialQueue::new("operalibre listening events");

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    book_id: String,
    tz_offset_minutes: i32,
    #[serde(flatten)]
    event: Event,
}

#[derive(Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Event {
    SkipForward {
        from_seconds: f64,
        to_seconds: f64,
        source: &'static str,
    },
    SessionEnded {
        reason: &'static str,
    },
    SleepTimerExtended {
        minutes: u32,
    },
}

struct Skip {
    from: f64,
    to: f64,
    source: &'static str,
    deadline: Instant,
}

#[derive(Default)]
pub(super) struct Reporter {
    book: Option<String>,
    playing: bool,
    skip: Option<Skip>,
    stop: Option<Instant>,
    reason: Option<(Instant, &'static str)>,
    slept: Option<Instant>,
    ready: Vec<Report>,
    unsupported: Arc<AtomicBool>,
}

impl Reporter {
    fn emit(&mut self, event: Event) {
        if let Some(book) = &self.book {
            self.ready.push(Report {
                book_id: book.clone(),
                tz_offset_minutes: api::local_tz_offset_minutes(),
                event,
            });
        }
    }

    fn flush_skip(&mut self) {
        if let Some(skip) = self.skip.take()
            && skip.to - skip.from >= 10.0
        {
            self.emit(Event::SkipForward {
                from_seconds: skip.from,
                to_seconds: skip.to,
                source: skip.source,
            });
        }
    }

    fn skip(&mut self, from: f64, to: f64, source: &'static str, now: Instant) {
        if !from.is_finite() || !to.is_finite() || from < 0.0 {
            return;
        }
        let deadline = now + SKIP_BURST;
        if let Some(skip) = &mut self.skip
            && skip.deadline > now
            && (skip.to - from).abs() <= 2.0
            && to > skip.to
        {
            skip.to = to;
            skip.deadline = deadline;
        } else {
            self.flush_skip();
            if to > from {
                self.skip = Some(Skip {
                    from,
                    to,
                    source,
                    deadline,
                });
            }
        }
    }

    fn explain(&mut self, reason: &'static str, now: Instant) {
        self.reason = Some((now, reason));
        if reason == "sleepTimer" {
            self.slept = Some(now);
        }
    }

    fn timer(&mut self, minutes: u32, running: bool, now: Instant) {
        if minutes == 0 {
            return;
        }
        let resumed = self
            .slept
            .take()
            .is_some_and(|at| now.duration_since(at) <= EXTEND_WINDOW);
        if running || resumed {
            self.emit(Event::SleepTimerExtended { minutes });
        }
    }

    fn finish(&mut self, at: Instant, fallback: &'static str) {
        let reason = self
            .reason
            .take()
            .filter(|(time, _)| at.duration_since(*time) <= Duration::from_secs(3))
            .map_or(fallback, |(_, why)| why);
        self.emit(Event::SessionEnded { reason });
        self.stop = None;
    }

    fn update(
        &mut self,
        book: Option<&str>,
        playing: bool,
        now: Instant,
        closing: bool,
    ) -> Option<Duration> {
        let switching = self.book.as_deref() != book || closing;
        if switching || self.skip.as_ref().is_some_and(|s| s.deadline <= now) {
            self.flush_skip();
        }
        if let Some(deadline) = self.stop
            && (switching || deadline <= now)
        {
            self.finish(deadline - STOP_SETTLE, "unknown");
        }
        if switching {
            if self.playing {
                self.finish(now, if closing { "closed" } else { "unknown" });
            }
            self.book = book.map(str::to_owned);
            self.reason = None;
            self.slept = None;
        } else if self.playing && !playing {
            self.stop = Some(now + STOP_SETTLE);
        } else if playing && self.stop.take().is_some() {
            self.reason = None;
        }
        self.playing = playing && self.book.is_some();
        self.stop
            .into_iter()
            .chain(self.skip.as_ref().map(|s| s.deadline))
            .min()
            .map(|due| due.saturating_duration_since(now))
    }

    fn dispatch(&mut self, session: &Session) {
        for report in self.ready.drain(..) {
            let session = session.clone();
            let unsupported = self.unsupported.clone();
            EVENTS.submit(move || {
                if unsupported.load(Ordering::Relaxed) {
                    return;
                }
                let client: ureq::Agent = ureq::Agent::config_builder()
                    .max_redirects(0)
                    .http_status_as_error(false)
                    .timeout_global(Some(Duration::from_secs(10)))
                    .build()
                    .into();
                let result = client
                    .post(format!(
                        "{}/api/me/listening-events",
                        session.normalized_base()
                    ))
                    .header("Authorization", format!("Bearer {}", session.token))
                    .send_json(&report);
                if let Ok(mut response) = result
                    && response.status().as_u16() == 404
                {
                    let missing_book = response
                        .body_mut()
                        .read_json::<serde_json::Value>()
                        .is_ok_and(|body| {
                            body["message"] == "Book not found" || body["error"] == "Book not found"
                        });
                    if !missing_book {
                        unsupported.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    }
}

impl AppState {
    pub fn track_listening(&mut self) -> Option<Duration> {
        let session = self.session.as_ref().filter(|_| !self.demo_mode)?;
        let reporter = &mut self.history.reporter;
        let delay = reporter.update(
            self.audio.active_book_id.as_deref(),
            self.audio.is_playing(),
            Instant::now(),
            false,
        );
        reporter.dispatch(session);
        delay
    }

    pub fn listening_skip(&mut self, from: f64, to: f64, source: &'static str) {
        if self.session.is_none() || self.demo_mode {
            return;
        }
        self.track_listening();
        self.history.reporter.skip(from, to, source, Instant::now());
    }

    pub fn listening_timer(&mut self, minutes: u32) {
        if self.session.is_none() || self.demo_mode {
            return;
        }
        self.track_listening();
        self.history
            .reporter
            .timer(minutes, self.audio.sleep_timer.is_active(), Instant::now());
    }

    pub fn listening_stop(&mut self, reason: &'static str) {
        self.history.reporter.explain(reason, Instant::now());
    }

    pub fn close_listening(&mut self) {
        if let Some(session) = &self.session
            && !self.demo_mode
        {
            self.history
                .reporter
                .update(None, false, Instant::now(), true);
            self.history.reporter.dispatch(session);
            // Give the last POST a chance to leave before the process exits.
            let (done, received) = std::sync::mpsc::channel();
            EVENTS.submit(move || {
                let _ = done.send(());
            });
            let _ = received.recv_timeout(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn skip_bursts_ignore_nudges_and_keep_the_first_source() {
        let mut r = Reporter::default();
        let now = Instant::now();
        r.update(Some("a"), true, now, false);
        r.skip(0., 6., "button", now);
        r.skip(7., 15., "scrub", now);
        r.skip(15., 10., "chapter", now);
        r.skip(10., 19., "button", now);
        r.update(Some("a"), true, now + SKIP_BURST, false);
        assert_eq!(r.ready.len(), 1);
        assert_eq!(
            serde_json::to_value(&r.ready[0]).unwrap(),
            json!({"bookId":"a","tzOffsetMinutes":api::local_tz_offset_minutes(),"kind":"skipForward","fromSeconds":0.0,"toSeconds":15.0,"source":"button"})
        );
    }

    #[test]
    fn stops_settle_before_reporting_and_timer_extensions_expire() {
        let mut r = Reporter::default();
        let now = Instant::now();
        r.update(Some("a"), true, now, false);
        r.timer(10, false, now);
        r.explain("paused", now);
        assert_eq!(r.update(Some("a"), false, now, false), Some(STOP_SETTLE));
        r.update(Some("a"), true, now + Duration::from_secs(1), false);
        assert!(r.ready.is_empty());
        let now = now + Duration::from_secs(2);
        r.explain("sleepTimer", now);
        r.update(Some("a"), false, now, false);
        r.update(Some("a"), false, now + STOP_SETTLE, false);
        r.timer(15, false, now + EXTEND_WINDOW);
        r.timer(15, false, now + EXTEND_WINDOW);
        assert_eq!(r.ready.len(), 2);
        assert!(matches!(
            r.ready[0].event,
            Event::SessionEnded {
                reason: "sleepTimer"
            }
        ));
        assert!(matches!(
            r.ready[1].event,
            Event::SleepTimerExtended { minutes: 15 }
        ));
        r.explain("sleepTimer", now);
        r.timer(10, false, now + EXTEND_WINDOW + Duration::from_secs(1));
        assert_eq!(r.ready.len(), 2);
    }

    #[test]
    fn switching_books_and_quitting_flush_the_right_session() {
        let mut r = Reporter::default();
        let now = Instant::now();
        r.update(Some("a"), true, now, false);
        r.skip(1., 12., "chapter", now);
        r.explain("bookEnd", now);
        r.update(Some("b"), true, now, false);
        r.update(None, false, now, true);
        assert_eq!(r.ready.len(), 3);
        assert_eq!(r.ready[1].book_id, "a");
        assert!(matches!(
            r.ready[1].event,
            Event::SessionEnded { reason: "bookEnd" }
        ));
        assert_eq!(r.ready[2].book_id, "b");
        assert!(matches!(
            r.ready[2].event,
            Event::SessionEnded { reason: "closed" }
        ));
    }

    #[test]
    fn event_requests_are_authenticated_and_disable_only_for_missing_routes() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let session = Session {
            server_url: format!("http://{}", listener.local_addr().unwrap()),
            token: "scratch".into(),
            media_token: None,
        };
        let mut r = Reporter::default();
        r.update(Some("story"), true, Instant::now(), false);
        for (status, body, disabled) in [
            ("204 No Content", "", false),
            ("404 Not Found", r#"{"message":"Book not found"}"#, false),
            ("404 Not Found", "", true),
        ] {
            r.timer(5, true, Instant::now());
            r.dispatch(&session);
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
            }
            let headers = headers.to_lowercase();
            assert!(headers.starts_with("post /api/me/listening-events "));
            assert!(headers.contains("authorization: bearer scratch"));
            let len = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(data["kind"], "sleepTimerExtended");
            assert_eq!(data["bookId"], "story");
            write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            EVENTS.run(|| ());
            assert_eq!(r.unsupported.load(Ordering::Relaxed), disabled);
        }
    }
}
