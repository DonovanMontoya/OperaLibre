//! Sends progress writes one at a time, in the order they were made.
//!
//! Each write used to run on its own background task, so a slow periodic checkpoint could reach
//! the server after a later rewind and put the old position back. Writes now go through one
//! worker thread that runs them first in, first out.

use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send + 'static>;

static QUEUE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

fn sender() -> Sender<Job> {
    QUEUE
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let _ = std::thread::Builder::new()
                .name("operalibre progress writes".into())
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

/// Queues `job` behind every progress write queued before it.
pub fn submit(job: impl FnOnce() + Send + 'static) {
    let job: Job = Box::new(job);
    if let Err(mpsc::SendError(job)) = sender().send(job) {
        // The worker could not start; run in place rather than drop the write.
        job();
    }
}

/// Runs `job` after every progress write queued before it and waits for it to finish. Blocking;
/// call from a background task.
pub fn run<R: Send + 'static>(job: impl FnOnce() -> R + Send + 'static) -> R {
    let (tx, rx) = mpsc::sync_channel(1);
    let job: Job = Box::new(move || {
        let _ = tx.send(job());
    });
    match sender().send(job) {
        Ok(()) => rx.recv().expect("progress write worker stopped"),
        Err(mpsc::SendError(job)) => {
            job();
            rx.recv().expect("progress write ran in place")
        }
    }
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
