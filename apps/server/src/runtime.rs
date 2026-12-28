//! Starts the async runtime with enough workers to keep answering requests
//! while one of them is busy.

use std::{ffi::OsStr, thread::available_parallelism};

/// One large response is compressed in a single uninterrupted step, which
/// takes a few hundred milliseconds for a read-along map. With a worker per
/// core, a machine or container with one CPU answers nothing else until that
/// step ends. Spare workers cost no CPU while idle, and the system shares the
/// core between them while they are busy.
const MIN_WORKER_THREADS: usize = 4;

pub(crate) fn build() -> std::io::Result<tokio::runtime::Runtime> {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all();
    let owner_setting = std::env::var_os("TOKIO_WORKER_THREADS");
    let cores = available_parallelism().map_or(1, |cores| cores.get());
    if let Some(workers) = worker_threads(owner_setting.as_deref(), cores) {
        builder.worker_threads(workers);
    }
    builder.build()
}

/// `None` leaves the count to tokio, which reads the owner's setting itself.
fn worker_threads(owner_setting: Option<&OsStr>, cores: usize) -> Option<usize> {
    owner_setting
        .is_none()
        .then(|| cores.max(MIN_WORKER_THREADS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_machines_get_spare_workers_and_larger_ones_keep_one_per_core() {
        for (cores, workers) in [(1, 4), (2, 4), (4, 4), (12, 12)] {
            assert_eq!(worker_threads(None, cores), Some(workers), "{cores} cores");
        }
        for owner_setting in ["1", "16", ""] {
            assert_eq!(worker_threads(Some(owner_setting.as_ref()), 1), None);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_single_cpu_still_gets_spare_workers() {
        if std::env::var_os("TOKIO_WORKER_THREADS").is_some() {
            return;
        }
        // Only this thread is pinned, so other tests keep every core.
        std::thread::spawn(|| {
            // SAFETY: cpu_set_t is a plain bit set, each call gets its real
            // size, and thread 0 is the caller.
            unsafe {
                let size = size_of::<libc::cpu_set_t>();
                let mut allowed: libc::cpu_set_t = std::mem::zeroed();
                assert_eq!(libc::sched_getaffinity(0, size, &mut allowed), 0);
                let cpu = (0..libc::CPU_SETSIZE as usize)
                    .find(|&cpu| libc::CPU_ISSET(cpu, &allowed))
                    .unwrap();
                let mut one: libc::cpu_set_t = std::mem::zeroed();
                libc::CPU_SET(cpu, &mut one);
                assert_eq!(libc::sched_setaffinity(0, size, &one), 0);
            }
            assert_eq!(available_parallelism().unwrap().get(), 1);
            assert_eq!(build().unwrap().metrics().num_workers(), MIN_WORKER_THREADS);
        })
        .join()
        .unwrap();
    }
}
