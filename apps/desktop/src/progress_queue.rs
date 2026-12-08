//! Sends progress writes one at a time, in the order they were made.
//!
//! Each write used to run on its own background task, so a slow periodic checkpoint could reach
//! the server after a later rewind and put the old position back. Writes now go through one
//! worker thread that runs them first in, first out.

use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send + 'static>;

/// One worker thread that runs the jobs given to it first in, first out.
pub struct SerialQueue {
    name: &'static str,
    sender: OnceLock<Mutex<Sender<Job>>>,
}

static PROGRESS: SerialQueue = SerialQueue::new("operalibre progress writes");

/// Preference writes that replace a stored value (sharing switches, emblem, a book's volume and
/// auto volume), sent one at a time in the order they were made so the last choice is the one
/// the server keeps. Separate from progress writes, so a slow settings request doesn't hold up
/// checkpoints.
pub static SETTINGS: SerialQueue = SerialQueue::new("operalibre settings writes");

impl SerialQueue {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            sender: OnceLock::new(),
        }
    }

    fn sender(&self) -> Sender<Job> {
        self.sender
            .get_or_init(|| {
                let (tx, rx) = mpsc::channel::<Job>();
                let _ = std::thread::Builder::new()
                    .name(self.name.into())
                    .spawn(move || {
                        for job in rx {
                            job();
                        }
                    });
                Mutex::new(tx)
            })
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Queues `job` behind every job queued before it.
    pub fn submit(&self, job: impl FnOnce() + Send + 'static) {
        let job: Job = Box::new(job);
        if let Err(mpsc::SendError(job)) = self.sender().send(job) {
            // The worker could not start; run in place rather than drop the write.
            job();
        }
    }

    /// Runs `job` after every job queued before it and waits for it to finish. Blocking; call
    /// from a background task.
    pub fn run<R: Send + 'static>(&self, job: impl FnOnce() -> R + Send + 'static) -> R {
        let (tx, rx) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            let _ = tx.send(job());
        });
        match self.sender().send(job) {
            Ok(()) => rx.recv().expect("serial queue worker stopped"),
            Err(mpsc::SendError(job)) => {
                job();
                rx.recv().expect("serial queue job ran in place")
            }
        }
    }
}

/// Queues `job` behind every progress write queued before it.
pub fn submit(job: impl FnOnce() + Send + 'static) {
    PROGRESS.submit(job);
}

/// Runs `job` after every progress write queued before it and waits for it to finish. Blocking;
/// call from a background task.
pub fn run<R: Send + 'static>(job: impl FnOnce() -> R + Send + 'static) -> R {
    PROGRESS.run(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn runs_writes_in_the_order_they_were_queued() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        for i in 0..20 {
            let seen = Arc::clone(&seen);
            submit(move || {
                // Earlier writes take longer, so a pool would finish them out of order.
                std::thread::sleep(std::time::Duration::from_millis(20 - i));
                seen.lock().unwrap().push(i);
            });
        }
        run(|| ());
        assert_eq!(*seen.lock().unwrap(), (0..20).collect::<Vec<_>>());
    }
}
