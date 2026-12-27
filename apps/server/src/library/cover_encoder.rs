//! Encodes the covers a scan has not met before, several at once, while the
//! scan reads on. Each book's cover is written out as it is made, so storing
//! it later takes a rename instead of a second decode.

use super::*;
use std::sync::{Condvar, Mutex as StdMutex, mpsc};

const STAGED_DIRECTORY: &str = "staged";
const MAX_WORKERS: usize = 4;
/// What the pictures being encoded, and the few waiting, may need together.
/// Two 3000-pixel covers fit, or three of a more common size. One that cannot
/// be sized up beforehand counts as all of it, so it is encoded alone.
const MEMORY_BUDGET: u64 = 256 * 1024 * 1024;

pub(super) struct EncodedCover {
    pub(super) picture: String,
    pub(super) cover: Option<NormalizedCover>,
}

struct Job {
    picture: String,
    data: Vec<u8>,
    staged: Option<PathBuf>,
    _share: Share,
}

struct Workers {
    jobs: Option<mpsc::Sender<Job>>,
    encoded: mpsc::Receiver<EncodedCover>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
pub(super) struct CoverEncoder {
    /// Without a directory covers are encoded but not written out.
    directory: Option<PathBuf>,
    stored_lengths: Arc<HashSet<u64>>,
    /// Which book each track belongs to. A book stores one cover, so only one
    /// of its pictures is written out.
    books: HashMap<PathBuf, usize>,
    staged_books: HashSet<usize>,
    budget: Arc<Budget>,
    workers: Option<Workers>,
    encoded: Vec<EncodedCover>,
}

impl CoverEncoder {
    pub(super) fn new(covers_dir: &FsPath, books: HashMap<PathBuf, usize>) -> Self {
        let directory = covers_dir.join(STAGED_DIRECTORY);
        // Left behind by a server that was killed during a scan.
        let _ = std::fs::remove_dir_all(&directory);
        Self {
            directory: Some(directory),
            stored_lengths: Arc::default(),
            books,
            staged_books: HashSet::new(),
            budget: Arc::default(),
            workers: None,
            encoded: Vec::new(),
        }
    }

    /// Waits while the pictures already accepted need the whole budget.
    pub(super) fn encode(&mut self, track: &FsPath, picture: String, data: &[u8]) {
        self.encode_with(
            track,
            picture,
            data,
            parallel_worker_count().min(MAX_WORKERS),
        );
    }

    fn encode_with(&mut self, track: &FsPath, picture: String, data: &[u8], workers: usize) {
        if self.workers.is_none() && self.encoded.is_empty() {
            self.prepare_directory();
        }
        let staged = self
            .directory
            .as_ref()
            .filter(|_| {
                self.books
                    .get(track)
                    .is_some_and(|book| self.staged_books.insert(*book))
            })
            .map(|directory| directory.join(format!("{picture}.png")));
        if workers <= 1 {
            let cover = encode(data, staged, &self.stored_lengths);
            self.encoded.push(EncodedCover { picture, cover });
            return;
        }
        let job = Job {
            picture,
            staged,
            _share: self
                .budget
                .take(cover_working_bytes(data).unwrap_or(MEMORY_BUDGET)),
            data: data.to_vec(),
        };
        let stored_lengths = &self.stored_lengths;
        let pool = self
            .workers
            .get_or_insert_with(|| Workers::start(workers, stored_lengths, encode));
        // Sending fails only once every worker has panicked, which `finish`
        // reports.
        if let Some(jobs) = &pool.jobs {
            let _ = jobs.send(job);
        }
    }

    fn prepare_directory(&mut self) {
        let Some(directory) = &self.directory else {
            return;
        };
        let Some(covers_dir) = directory.parent() else {
            return;
        };
        // Re-encoding a library that already has its covers, as after an
        // update, must not need the space for a second set of them.
        self.stored_lengths = Arc::new(
            std::fs::read_dir(covers_dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|kind| kind == "cover"))
                .filter_map(|entry| entry.metadata().ok())
                .map(|metadata| metadata.len())
                .collect(),
        );
        if let Err(error) =
            create_private_directory(covers_dir).and_then(|()| create_private_directory(directory))
        {
            tracing::warn!("could not create {}: {error}", directory.display());
            self.directory = None;
        }
    }

    /// Everything encoded since the last call, once it is all done.
    pub(super) fn finish(&mut self) -> Vec<EncodedCover> {
        let mut encoded = std::mem::take(&mut self.encoded);
        if let Some(mut workers) = self.workers.take() {
            if let Some(panicked) = workers.join().into_iter().next() {
                std::panic::resume_unwind(panicked);
            }
            encoded.extend(workers.encoded.try_iter());
        }
        encoded
    }
}

impl Drop for CoverEncoder {
    fn drop(&mut self) {
        if let Some(mut workers) = self.workers.take() {
            workers.join();
        }
        if let Some(directory) = &self.directory {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

impl Workers {
    fn start(
        count: usize,
        stored_lengths: &Arc<HashSet<u64>>,
        encode: fn(&[u8], Option<PathBuf>, &HashSet<u64>) -> Option<NormalizedCover>,
    ) -> Self {
        let (jobs, waiting) = mpsc::channel::<Job>();
        let (done, encoded) = mpsc::channel();
        let waiting = Arc::new(StdMutex::new(waiting));
        let threads = (0..count)
            .map(|_| {
                let (waiting, done) = (waiting.clone(), done.clone());
                let stored_lengths = stored_lengths.clone();
                std::thread::spawn(move || {
                    loop {
                        let next = waiting
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .recv();
                        let Ok(job) = next else { break };
                        let cover = encode(&job.data, job.staged, &stored_lengths);
                        let picture = job.picture;
                        let _ = done.send(EncodedCover { picture, cover });
                    }
                })
            })
            .collect();
        Self {
            jobs: Some(jobs),
            encoded,
            threads,
        }
    }

    /// Finish the accepted work and stop. Returns what panicking workers threw.
    fn join(&mut self) -> Vec<Box<dyn std::any::Any + Send>> {
        self.jobs = None;
        self.threads
            .drain(..)
            .filter_map(|thread| thread.join().err())
            .collect()
    }
}

pub(super) fn encode(
    data: &[u8],
    staged: Option<PathBuf>,
    stored_lengths: &HashSet<u64>,
) -> Option<NormalizedCover> {
    let png = normalize_cover(data).ok()?;
    let staged = staged
        .filter(|_| !stored_lengths.contains(&(png.len() as u64)))
        .filter(|path| write_staged(path, &png));
    Some(NormalizedCover {
        picture: String::new(),
        etag: bytes_etag(&png),
        len: png.len() as u64,
        staged,
    })
}

fn write_staged(path: &FsPath, png: &[u8]) -> bool {
    #[expect(
        clippy::disallowed_methods,
        reason = "writes a staged file that write_covers publishes in the same scan"
    )]
    let written = std::fs::write(path, png);
    if let Err(error) = &written {
        // Most likely a full disk. Give the space back and stage no more this
        // scan: covers that are not staged are made again from the audio file
        // when they are stored.
        if let Some(directory) = path.parent().filter(|directory| directory.exists()) {
            tracing::warn!("could not stage {}: {error}", path.display());
            let _ = std::fs::remove_dir_all(directory);
        }
    }
    written.is_ok()
}

/// Holds back pictures that would take the ones in hand over the budget. One
/// that needs more than all of it still gets its turn, alone.
#[derive(Default)]
struct Budget {
    used: StdMutex<u64>,
    freed: Condvar,
}

struct Share {
    budget: Arc<Budget>,
    bytes: u64,
}

impl Budget {
    fn take(self: &Arc<Self>, bytes: u64) -> Share {
        let used = self.used.lock().unwrap_or_else(|error| error.into_inner());
        let mut used = self
            .freed
            .wait_while(used, |used| *used > 0 && *used + bytes > MEMORY_BUDGET)
            .unwrap_or_else(|error| error.into_inner());
        *used += bytes;
        Share {
            budget: self.clone(),
            bytes,
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        *self
            .budget
            .used
            .lock()
            .unwrap_or_else(|error| error.into_inner()) -= self.bytes;
        self.budget.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::covers::jpeg_header;

    fn png(width: u32, seed: u8) -> Vec<u8> {
        let mut bytes = io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, 40, |x, y| {
            image::Rgb([seed, (x * 3) as u8, (y * 5) as u8 ^ seed])
        }))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn covers_encoded_together_match_the_ones_encoded_alone() {
        for workers in [1, 4] {
            let dir = tempfile::tempdir().unwrap();
            let track = |book: usize, track: usize| PathBuf::from(format!("{book}/{track}.mp3"));
            let books = (0..12)
                .flat_map(|book| (0..2).map(move |index| (track(book, index), book)))
                .collect();
            let mut encoder = CoverEncoder::new(dir.path(), books);
            let picture = |book: usize, index: usize| png(1601, (book * 2 + index) as u8);
            for book in 0..12 {
                for index in 0..2 {
                    let name = format!("{book}-{index}");
                    let data = picture(book, index);
                    encoder.encode_with(&track(book, index), name, &data, workers);
                }
            }
            encoder.encode_with(&track(0, 1), "broken".into(), b"not a picture", workers);
            let encoded = encoder.finish();
            assert_eq!(encoded.len(), 25);
            assert_eq!(*encoder.budget.used.lock().unwrap(), 0);
            for EncodedCover {
                picture: name,
                cover,
            } in encoded
            {
                let Some((book, index)) = name.split_once('-') else {
                    assert!(cover.is_none());
                    continue;
                };
                let expected =
                    normalize_cover(&picture(book.parse().unwrap(), index.parse().unwrap()))
                        .unwrap();
                let cover = cover.unwrap();
                assert_eq!(cover.etag, bytes_etag(&expected));
                assert_eq!(cover.len, expected.len() as u64);
                // One picture per book is written out, byte for byte.
                assert_eq!(cover.staged.is_some(), index == "0");
                if let Some(staged) = cover.staged {
                    assert_eq!(std::fs::read(staged).unwrap(), expected);
                }
            }
            let staged = dir.path().join(STAGED_DIRECTORY);
            assert!(staged.exists());
            drop(encoder);
            assert!(!staged.exists());
        }
    }

    #[test]
    fn a_new_cover_is_stored_without_going_back_to_the_audio() {
        let dir = tempfile::tempdir().unwrap();
        let data = png(30, 1);
        let track = dir.path().join("gone.mp3");
        let books = HashMap::from([(track.clone(), 0)]);
        let mut encoder = CoverEncoder::new(dir.path(), books);
        encoder.encode(&track, "picture".into(), &data);
        let cover = encoder.finish().pop().unwrap().cover.unwrap();
        let etag = cover.etag.clone();
        let root = ScanRoot::new(dir.path()).unwrap();
        // The track cannot be read again, so only the staged file can serve,
        // also for a second book with the same picture.
        let scanned = |name: &str| {
            let cover = ScannedCover::new(root.clone(), &track, cover.clone());
            (name.to_string(), cover)
        };
        for books in [vec![scanned("one"), scanned("two")], vec![scanned("three")]] {
            let names = books.iter().map(|book| book.0.clone()).collect::<Vec<_>>();
            let (stored, _) = write_covers(dir.path(), books, &HashMap::new()).unwrap();
            for name in names {
                assert_eq!(stored[&name].etag, etag);
                assert_eq!(
                    std::fs::read(&stored[&name].path).unwrap(),
                    normalize_cover(&data).unwrap()
                );
            }
        }
    }

    #[test]
    fn nothing_is_staged_for_stored_covers_or_without_space() {
        let data = png(30, 1);
        let books = || HashMap::from([(PathBuf::from("book.mp3"), 0)]);
        let encode = |dir: &FsPath, setup: &dyn Fn(&CoverEncoder)| {
            let mut encoder = CoverEncoder::new(dir, books());
            setup(&encoder);
            encoder.encode_with(FsPath::new("book.mp3"), "picture".into(), &data, 2);
            encoder.finish().pop().unwrap().cover.unwrap()
        };
        let stored = tempfile::tempdir().unwrap();
        std::fs::write(
            stored.path().join("book.cover"),
            normalize_cover(&data).unwrap(),
        )
        .unwrap();
        let cover = encode(stored.path(), &|_| ());
        assert!(cover.staged.is_none());

        // A directory in the way stands in for a failing write.
        let blocked = tempfile::tempdir().unwrap();
        let cover = encode(blocked.path(), &|encoder| {
            let directory = encoder.directory.as_ref().unwrap();
            std::fs::create_dir_all(directory.join("picture.png")).unwrap();
        });
        assert!(cover.staged.is_none());
        assert_eq!(cover.etag, bytes_etag(&normalize_cover(&data).unwrap()));

        // Files left by a killed server are cleared before the next scan.
        let left = blocked.path().join(STAGED_DIRECTORY);
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("old.png"), b"old").unwrap();
        CoverEncoder::new(blocked.path(), books());
        assert!(!left.exists());
    }

    #[test]
    fn a_panicking_decoder_is_reported_and_holds_nothing_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut encoder = CoverEncoder::new(dir.path(), HashMap::new());
        encoder.workers = Some(Workers::start(2, &Arc::default(), |_, _, _| {
            panic!("a decoder bug")
        }));
        // Each of these needs the whole budget, so one that never gave its
        // share back would leave the next waiting for good.
        for index in 0..6 {
            encoder.encode_with(FsPath::new("a.mp3"), index.to_string(), b"unknown", 2);
        }
        let budget = encoder.budget.clone();
        let finished = std::panic::AssertUnwindSafe(|| encoder.finish().len());
        assert!(std::panic::catch_unwind(finished).is_err());
        assert_eq!(*budget.used.lock().unwrap(), 0);
        assert!(!dir.path().join(STAGED_DIRECTORY).exists());
    }

    #[test]
    fn the_budget_admits_two_large_covers_and_one_of_any_size() {
        let budget = Arc::new(Budget::default());
        let large = cover_working_bytes(&jpeg_header(3000, 3000, &[0x11; 3])).unwrap();
        assert!(2 * large <= MEMORY_BUDGET && 3 * large > MEMORY_BUDGET);
        let first = budget.take(large);
        let second = budget.take(large);
        let waiting = {
            let budget = budget.clone();
            std::thread::spawn(move || drop(budget.take(MEMORY_BUDGET)))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        drop(first);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        drop(second);
        waiting.join().unwrap();
        assert_eq!(*budget.used.lock().unwrap(), 0);
    }
}
