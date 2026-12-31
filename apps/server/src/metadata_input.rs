//! Freeze and validate allocation-driving metadata before third-party parsers
//! see it. Audio payloads are sought over, so a large recording is not itself
//! a large metadata allocation. Parsers consume this same checked descriptor.
use crate::*;
use std::io::{Seek, SeekFrom as StdSeekFrom};

// A tag over this budget is skipped whole, title and chapters included, so it
// has to fit full-resolution artwork: a 3000-pixel PNG cover is often 10 MiB.
pub(crate) const TAG_BYTES: u64 = 32 * 1024 * 1024;
const CONTAINER_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ITEMS: usize = 10_000;
/// Shorter sample size tables are read with the rest of the `moov`.
const SKIP_BYTES: usize = 256 * 1024;
pub(crate) const READ_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) static METADATA_PARSE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone)]
struct Snapshot {
    start: u64,
    bytes: Arc<Vec<u8>>,
}
/// A frozen `moov`. Every copy of the input shares its bytes, so filling in a
/// skipped table fixes it for all of them and takes no memory beyond what
/// freezing the whole `moov` would have.
#[derive(Clone)]
struct Movie {
    start: u64,
    len: u64,
    data: Arc<std::sync::Mutex<MovieBytes>>,
}
struct MovieBytes {
    bytes: Vec<u8>,
    /// Tables still on disk, in file order. Their bytes are zero until then.
    skipped: Vec<std::ops::Range<usize>>,
}
impl Movie {
    fn lock(&self) -> std::sync::MutexGuard<'_, MovieBytes> {
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }
    fn contains(&self, pos: u64) -> bool {
        pos >= self.start && pos < self.start + self.len
    }
    /// Nothing in an unchanged file overlaps a skipped table, so other bytes
    /// that do cannot be compared with what was there and count as a conflict.
    fn conflicts(&self, start: u64, bytes: &[u8]) -> bool {
        let data = self.lock();
        data.skipped.iter().any(|table| {
            self.start + (table.start as u64) < start + bytes.len() as u64
                && start < self.start + table.end as u64
        }) || conflicts(self.start, &data.bytes, start, bytes)
    }
}
fn conflicts(start: u64, bytes: &[u8], old_start: u64, old: &[u8]) -> bool {
    let a = start.max(old_start);
    let b = (start + bytes.len() as u64).min(old_start + old.len() as u64);
    a < b
        && bytes[(a - start) as usize..(b - start) as usize]
            != old[(a - old_start) as usize..(b - old_start) as usize]
}
pub(crate) struct MetadataInput {
    file: std::fs::File,
    len: u64,
    pos: u64,
    remaining: u64,
    snapshots: Vec<Snapshot>,
    movies: Vec<Movie>,
    stored: u64,
    chapter_track: Vec<ParsedChapter>,
    chapter_list: Vec<m4b_chapters::Chapter>,
    id3_chapters: Vec<ParsedChapter>,
    /// Set by any copy whose read failed, which a parser may have passed over.
    read_failed: Arc<std::sync::atomic::AtomicBool>,
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Audio metadata exceeds its bounds or is malformed",
    )
}
fn be32(b: &[u8]) -> io::Result<u32> {
    Ok(u32::from_be_bytes(
        b.get(..4).ok_or_else(invalid)?.try_into().unwrap(),
    ))
}
fn le32(b: &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(..4).ok_or_else(invalid)?.try_into().unwrap(),
    ))
}
fn synchsafe(b: &[u8]) -> io::Result<u32> {
    if b.len() < 4 || b[..4].iter().any(|n| n & 128 != 0) {
        return Err(invalid());
    }
    Ok(b[..4].iter().fold(0, |n, v| (n << 7) | u32::from(*v)))
}
impl MetadataInput {
    pub(crate) fn new(file: std::fs::File) -> io::Result<Self> {
        Self::with_skip(file, SKIP_BYTES)
    }
    fn with_skip(file: std::fs::File, skip: usize) -> io::Result<Self> {
        let len = file.metadata()?.len();
        let mut input = Self {
            file,
            len,
            pos: 0,
            remaining: READ_BYTES,
            snapshots: Vec::new(),
            movies: Vec::new(),
            stored: 0,
            chapter_track: Vec::new(),
            chapter_list: Vec::new(),
            id3_chapters: Vec::new(),
            read_failed: Arc::default(),
        };
        let head = input.freeze(0, len.min(32))?;
        let mut offset = 0;
        if head.starts_with(b"ID3") {
            for _ in 0..MAX_ITEMS {
                let h = input.freeze(offset, (len - offset).min(10))?;
                if !h.starts_with(b"ID3") {
                    break;
                }
                if h.len() < 10 {
                    return Err(invalid());
                }
                let size = u64::from(synchsafe(&h[6..])?) + 10;
                if size > TAG_BYTES || offset + size > TAG_BYTES {
                    return Err(invalid());
                }
                let tag = input.freeze(offset, size)?;
                let mut chapters = (offset == 0).then(Vec::new);
                validate_id3(&tag, chapters.as_mut())?;
                if let Some(mut chapters) = chapters {
                    chapters.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
                    input.id3_chapters = chapters;
                }
                offset += size;
                if offset >= len {
                    break;
                }
            }
        }
        let h = input.freeze(offset, (len - offset).min(32))?;
        if h.starts_with(b"fLaC") {
            let mut at = offset + 4;
            let mut total = 0;
            for _ in 0..MAX_ITEMS {
                let header = input.freeze(at, 4)?;
                let size = ((u64::from(header[1]) << 16)
                    | (u64::from(header[2]) << 8)
                    | u64::from(header[3]))
                    + 4;
                total += size;
                if total > TAG_BYTES {
                    return Err(invalid());
                }
                let block = input.freeze(at, size)?;
                if header[0] & 127 == 4 {
                    validate_comments(&block[4..])?;
                }
                at += size;
                if header[0] & 128 != 0 {
                    break;
                }
            }
        } else if h.get(4..8) == Some(b"ftyp") {
            let mut at = offset;
            let mut count = 0;
            let mut movies = Vec::new();
            while at < len {
                count += 1;
                if count > MAX_ITEMS {
                    return Err(invalid());
                }
                let head = input.freeze(at, (len - at).min(16))?;
                let (size, header) = atom_size(&head, len - at)?;
                let kind = &head[4..8];
                if matches!(kind, b"moov" | b"ftyp" | b"meta" | b"udta") {
                    if size > CONTAINER_BYTES {
                        return Err(invalid());
                    }
                    if kind == b"moov" {
                        movies.push((input.freeze_movie(at, size, header, skip)?, header));
                    } else {
                        input.freeze(at, size)?;
                    }
                }
                at += size;
            }
            let mut tracks = Vec::new();
            let mut chapter_ids = Vec::new();
            let mut atom_count = AtomBudget::default();
            let movies: Vec<_> = movies
                .iter()
                .map(|(movie, header)| (movie.lock(), *header))
                .collect();
            for (movie, header) in &movies {
                validate_atoms(
                    &movie.bytes[*header..],
                    0,
                    &mut tracks,
                    &mut chapter_ids,
                    None,
                    false,
                    false,
                    &mut atom_count,
                )?;
            }
            for track in &tracks {
                if chapter_ids.contains(&track.id)
                    && (track.samples > MAX_ITEMS as u64
                        || track.timed_samples > MAX_ITEMS as u64
                        || track.samples_per_chunk > MAX_ITEMS as u64)
                {
                    return Err(invalid());
                }
            }
            if let Some(track) = tracks.iter().find_map(|reference| {
                tracks
                    .iter()
                    .find(|target| reference.chapter_ids.contains(&target.id))
            }) {
                input.chapter_track = read_track_chapters(&mut input, track)?;
            }
            if input.chapter_track.is_empty()
                && let Some(chpl) = atom_count.chpl
                && let Some(entries) = m4b_chapters::chapter_list(chpl, MAX_ITEMS)
            {
                input.chapter_list = entries;
            }
        } else if h.starts_with(b"RIFF") || h.starts_with(b"FORM") {
            let little = h.starts_with(b"RIFF");
            let mut at = offset + 12;
            let mut tags = 0;
            for _ in 0..100_000 {
                if at >= len {
                    break;
                }
                let header = input.freeze(at, 8)?;
                let size = u64::from(if little {
                    le32(&header[4..])?
                } else {
                    be32(&header[4..])?
                });
                if size > len.saturating_sub(at + 8) {
                    return Err(invalid());
                }
                if !matches!(&header[..4], b"data" | b"SSND") {
                    tags += size + 8;
                    if tags > TAG_BYTES {
                        return Err(invalid());
                    }
                    let block = input.freeze(at, size + 8)?;
                    if header[..4].eq_ignore_ascii_case(b"id3 ") {
                        validate_id3(&block[8..], None)?;
                    }
                }
                at += 8 + size + (size % 2);
            }
        } else if h.starts_with(b"OggS") {
            let mut at = offset;
            let mut packet = Vec::new();
            let mut packets = 0;
            while at < len && packets < 3 {
                let header = input.freeze(at, 27)?;
                if !header.starts_with(b"OggS") {
                    return Err(invalid());
                }
                let lacing = input.freeze(at + 27, u64::from(header[26]))?;
                let size: u64 = lacing.iter().map(|v| u64::from(*v)).sum();
                let page = input.freeze(at + 27 + lacing.len() as u64, size)?;
                let mut p = 0;
                for &n in lacing.iter() {
                    if packet.len() + n as usize > TAG_BYTES as usize {
                        return Err(invalid());
                    }
                    packet.extend_from_slice(&page[p..p + n as usize]);
                    p += n as usize;
                    if n < 255 {
                        if packet.starts_with(b"OpusTags") {
                            validate_comments(&packet[8..])?;
                        }
                        if packet.starts_with(b"\x03vorbis") {
                            validate_comments(&packet[7..])?;
                        }
                        packet.clear();
                        packets += 1;
                    }
                }
                at += 27 + u64::from(header[26]) + size;
            }
        } else if h.first().is_none_or(|b| *b != 0xff) && offset == 0 {
            return Err(invalid());
        }
        // Properties probes inspect the first/last frames. These windows also
        // pin ID3v1 and APE footer headers against concurrent rewrites.
        input.freeze(offset, (len - offset).min(16 * 1024))?;
        input.freeze(len.saturating_sub(16 * 1024), len.min(16 * 1024))?;
        let mut ends = vec![len];
        if len >= 128 && input.freeze(len - 128, 3)?.as_slice() == b"TAG" {
            ends.push(len - 128);
        }
        for end in ends {
            if end < 32 {
                continue;
            }
            let tail = input.freeze(end - 32, 32)?;
            if tail.starts_with(b"APETAGEX") {
                let size = u64::from(le32(&tail[12..])?);
                if !(32..=TAG_BYTES).contains(&size) || le32(&tail[16..])? as usize > MAX_ITEMS {
                    return Err(invalid());
                }
                input.freeze(end.checked_sub(size).ok_or_else(invalid)?, size)?;
            }
        }
        input.remaining = READ_BYTES;
        Ok(input)
    }
    // Chapter titles are consumed only by our checked reader. They never go
    // back through a third-party parser, so retain decoded titles rather than
    // two snapshot entries per chapter. Container headers remain frozen.
    fn chapter_bytes(&mut self, start: u64, len: u64) -> io::Result<Vec<u8>> {
        if start > self.len || len > self.len - start || len > TAG_BYTES {
            return Err(invalid());
        }
        let mut bytes = vec![0; len as usize];
        let read = self
            .file
            .seek(StdSeekFrom::Start(start))
            .and_then(|_| self.file.read_exact(&mut bytes));
        self.note_failure(read)?;
        Ok(bytes)
    }
    /// The returned bytes are the snapshot itself. A long book's `moov` is
    /// several megabytes, so a second copy costs more than checking it.
    fn freeze(&mut self, start: u64, len: u64) -> io::Result<Arc<Vec<u8>>> {
        self.check_limits(start, len)?;
        let mut bytes = vec![0; len as usize];
        self.read_at(start, &mut bytes)?;
        if self
            .snapshots
            .iter()
            .any(|old| conflicts(start, &bytes, old.start, &old.bytes))
            || self.movies.iter().any(|old| old.conflicts(start, &bytes))
        {
            return Err(invalid());
        }
        self.stored += len;
        let bytes = Arc::new(bytes);
        self.snapshots.push(Snapshot {
            start,
            bytes: bytes.clone(),
        });
        Ok(bytes)
    }
    /// Freezes a `moov`, but leaves long sample size tables on disk: they are
    /// most of a long book's `moov`. Only a chapter track's sizes are ever
    /// used, and `read_track_chapters` refuses a track with this many samples
    /// before it looks at them.
    fn freeze_movie(
        &mut self,
        start: u64,
        len: u64,
        header: usize,
        skip: usize,
    ) -> io::Result<Movie> {
        self.check_limits(start, len)?;
        let end = len as usize;
        // Tags at the end of the file are read again later and must match.
        let mut tags = self.len.saturating_sub(16 * 1024);
        if end >= skip {
            for end in [self.len, self.len.saturating_sub(128)] {
                let footer = self.chapter_bytes(end.saturating_sub(32), 32)?;
                if footer.starts_with(b"APETAGEX") {
                    tags = tags.min(end.saturating_sub(u64::from(le32(&footer[12..])?)));
                }
            }
        }
        let mut reader = MovieReader {
            input: self,
            start,
            bytes: vec![0; end],
            filled: 0,
            atoms: 0,
            skip,
            keep: tags.saturating_sub(start) as usize,
            skipped: Vec::new(),
        };
        if end >= skip {
            reader.walk(header, end, 0)?;
        }
        reader.fill(end)?;
        let MovieReader { bytes, skipped, .. } = reader;
        let movie = Movie {
            start,
            len,
            data: Arc::new(std::sync::Mutex::new(MovieBytes { bytes, skipped })),
        };
        if self
            .snapshots
            .iter()
            .any(|old| movie.conflicts(old.start, &old.bytes))
        {
            return Err(invalid());
        }
        self.stored += len;
        self.movies.push(movie.clone());
        Ok(movie)
    }
    fn check_limits(&self, start: u64, len: u64) -> io::Result<()> {
        if self.snapshots.len() + self.movies.len() >= 4096
            || start > self.len
            || len > self.len - start
            || len > CONTAINER_BYTES
            || self.stored + len > CONTAINER_BYTES + 2 * TAG_BYTES
        {
            return Err(invalid());
        }
        Ok(())
    }
    fn read_at(&mut self, start: u64, bytes: &mut [u8]) -> io::Result<()> {
        let read = self
            .file
            .seek(StdSeekFrom::Start(start))
            .and_then(|_| self.file.read_exact(bytes));
        self.note_failure(read)
    }
    /// Reads in the skipped table at `pos`, if there is one. After a failed
    /// read the file is not trusted again.
    fn load_table(&mut self, pos: u64) -> io::Result<()> {
        for movie in self.movies.clone() {
            let mut data = movie.lock();
            let MovieBytes { bytes, skipped } = &mut *data;
            let Some(index) = skipped.iter().position(|table| {
                (movie.start + table.start as u64..movie.start + table.end as u64).contains(&pos)
            }) else {
                continue;
            };
            if self.read_failed() {
                return Err(invalid());
            }
            let at = movie.start + skipped[index].start as u64;
            self.read_at(at, &mut bytes[skipped[index].clone()])?;
            skipped.remove(index);
        }
        Ok(())
    }
    pub(crate) fn take_chapter_track(&mut self) -> Vec<ParsedChapter> {
        std::mem::take(&mut self.chapter_track)
    }
    pub(crate) fn take_chapter_list(&mut self) -> Vec<m4b_chapters::Chapter> {
        std::mem::take(&mut self.chapter_list)
    }
    pub(crate) fn take_id3_chapters(&mut self) -> Vec<ParsedChapter> {
        std::mem::take(&mut self.id3_chapters)
    }
    pub(crate) fn fork(&self, limit: u64) -> io::Result<Self> {
        Ok(Self {
            file: self.file.try_clone()?,
            len: self.len,
            pos: 0,
            remaining: limit,
            snapshots: self.snapshots.clone(),
            movies: self.movies.clone(),
            stored: self.stored,
            chapter_track: Vec::new(),
            chapter_list: Vec::new(),
            id3_chapters: Vec::new(),
            read_failed: self.read_failed.clone(),
        })
    }
    pub(crate) fn read_failed(&self) -> bool {
        self.read_failed.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn note_failure<T>(&self, read: io::Result<T>) -> io::Result<T> {
        read.inspect_err(|_| {
            self.read_failed
                .store(true, std::sync::atomic::Ordering::Relaxed)
        })
    }
}
/// Reads a `moov` front to back, jumping over the tables it can do without.
/// `validate_atoms` still checks every byte that was read.
struct MovieReader<'a> {
    input: &'a mut MetadataInput,
    start: u64,
    bytes: Vec<u8>,
    filled: usize,
    atoms: usize,
    skip: usize,
    /// Nothing from here on is skipped.
    keep: usize,
    skipped: Vec<std::ops::Range<usize>>,
}
impl MovieReader<'_> {
    fn fill(&mut self, end: usize) -> io::Result<()> {
        if end > self.filled {
            let end = end.max(self.filled + 16 * 1024).min(self.bytes.len());
            self.input.read_at(
                self.start + self.filled as u64,
                &mut self.bytes[self.filled..end],
            )?;
            self.filled = end;
        }
        Ok(())
    }
    /// Stops at anything malformed. The rest is then read whole, and
    /// `validate_atoms` rejects it.
    fn walk(&mut self, mut at: usize, end: usize, depth: usize) -> io::Result<()> {
        while at < end && depth <= 32 && self.atoms < MAX_ITEMS {
            self.atoms += 1;
            self.fill(end.min(at + 16))?;
            let Ok((size, header)) = atom_size(&self.bytes[at..end], (end - at) as u64) else {
                break;
            };
            let next = at + size as usize;
            let data = at + header;
            match &self.bytes[at + 4..at + 8] {
                b"trak" | b"mdia" | b"minf" | b"stbl" => self.walk(data, next, depth + 1)?,
                b"stsz" if next - data >= self.skip.max(12) => {
                    self.fill(data + 12)?;
                    let from = self.filled.max(data + 12);
                    let to = next.min(self.keep);
                    if be32(&self.bytes[data + 8..])? as usize > MAX_ITEMS
                        && to.saturating_sub(from) >= self.skip
                    {
                        self.skipped.push(from..to);
                        self.filled = to;
                    }
                }
                _ => {}
            }
            at = next;
        }
        Ok(())
    }
}
impl Read for MetadataInput {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.pos >= self.len {
            return Ok(0);
        }
        if self.remaining == 0 {
            return Err(invalid());
        }
        let mut size = out
            .len()
            .min(self.remaining as usize)
            .min((self.len - self.pos) as usize);
        if let Some(part) = self
            .snapshots
            .iter()
            .find(|part| self.pos >= part.start && self.pos < part.start + part.bytes.len() as u64)
        {
            let offset = (self.pos - part.start) as usize;
            size = size.min(part.bytes.len() - offset);
            out[..size].copy_from_slice(&part.bytes[offset..offset + size]);
        } else if let Some(index) = self
            .movies
            .iter()
            .position(|movie| movie.contains(self.pos))
        {
            self.load_table(self.pos)?;
            let movie = &self.movies[index];
            let data = movie.lock();
            let at = (self.pos - movie.start) as usize;
            let next = data
                .skipped
                .iter()
                .map(|table| table.start)
                .find(|start| *start > at);
            size = size.min(next.unwrap_or(data.bytes.len()) - at);
            out[..size].copy_from_slice(&data.bytes[at..at + size]);
        } else {
            if let Some(next) = self
                .snapshots
                .iter()
                .map(|part| part.start)
                .chain(self.movies.iter().map(|movie| movie.start))
                .filter(|start| *start > self.pos)
                .min()
            {
                size = size.min((next - self.pos) as usize);
            }
            let read = self
                .file
                .seek(StdSeekFrom::Start(self.pos))
                .and_then(|_| self.file.read(&mut out[..size]));
            size = self.note_failure(read)?;
        }
        self.pos += size as u64;
        self.remaining -= size as u64;
        Ok(size)
    }
}
impl Seek for MetadataInput {
    fn seek(&mut self, pos: StdSeekFrom) -> io::Result<u64> {
        self.pos = match pos {
            StdSeekFrom::Start(n) => n,
            StdSeekFrom::Current(n) => self.pos.checked_add_signed(n).ok_or_else(invalid)?,
            StdSeekFrom::End(n) => self.len.checked_add_signed(n).ok_or_else(invalid)?,
        };
        Ok(self.pos)
    }
}
fn validate_comments(bytes: &[u8]) -> io::Result<()> {
    let vendor = le32(bytes)? as usize;
    let mut p = 4usize.checked_add(vendor).ok_or_else(invalid)?;
    let count = le32(bytes.get(p..).ok_or_else(invalid)?)? as usize;
    p += 4;
    if count > MAX_ITEMS {
        return Err(invalid());
    }
    for _ in 0..count {
        let len = le32(bytes.get(p..).ok_or_else(invalid)?)? as usize;
        p += 4;
        p = p.checked_add(len).ok_or_else(invalid)?;
        if p > bytes.len() {
            return Err(invalid());
        }
    }
    Ok(())
}
fn deunsynchronise(bytes: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(bytes.len());
    plain.extend(
        bytes
            .iter()
            .enumerate()
            .filter_map(|(i, b)| (!(i > 0 && *b == 0 && bytes[i - 1] == 255)).then_some(*b)),
    );
    plain
}
fn decode_id3_text(body: &[u8]) -> Option<String> {
    let (&encoding, data) = body.split_first()?;
    match encoding {
        0 => {
            let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
            Some(data[..end].iter().map(|&b| char::from(b)).collect())
        }
        1 => {
            let (be, rest) = match data.get(..2) {
                Some([0xfe, 0xff]) => (true, &data[2..]),
                Some([0xff, 0xfe]) => (false, &data[2..]),
                _ => return None,
            };
            let units = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    if be {
                        u16::from_be_bytes(*pair)
                    } else {
                        u16::from_le_bytes(*pair)
                    }
                })
                .take_while(|&unit| unit != 0);
            Some(
                char::decode_utf16(units)
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect(),
            )
        }
        2 => {
            let units = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .take_while(|&unit| unit != 0);
            Some(
                char::decode_utf16(units)
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect(),
            )
        }
        3 => {
            let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
            Some(String::from_utf8_lossy(&data[..end]).into_owned())
        }
        _ => None,
    }
}

fn validate_id3(bytes: &[u8], chapters: Option<&mut Vec<ParsedChapter>>) -> io::Result<()> {
    if bytes.len() < 10 || !bytes.starts_with(b"ID3") || !(2..=4).contains(&bytes[3]) {
        return Err(invalid());
    }
    if bytes[3] == 2 && bytes[5] & 0x40 != 0 {
        return Err(invalid());
    }
    let mut payload = &bytes[10..];
    let unsynced;
    if bytes[3] < 4 && bytes[5] & 128 != 0 {
        unsynced = deunsynchronise(payload);
        payload = &unsynced;
    }
    let tag_unsync = bytes[3] == 4 && bytes[5] & 128 != 0;
    let skip = if bytes[5] & 0x40 != 0 && bytes[3] >= 3 {
        let n = if bytes[3] == 4 {
            synchsafe(payload)?
        } else {
            be32(payload)?.checked_add(4).ok_or_else(invalid)?
        };
        n as usize
    } else {
        0
    };
    let mut count = 0;
    validate_frames(
        payload.get(skip..).ok_or_else(invalid)?,
        bytes[3],
        tag_unsync,
        false,
        0,
        &mut count,
        chapters,
        None,
    )
}
#[expect(
    clippy::too_many_arguments,
    reason = "recursive ID3 frame validator tracks unsync state and optional chapter extraction"
)]
fn validate_frames(
    mut bytes: &[u8],
    version: u8,
    tag_unsync: bool,
    already_deunsynced: bool,
    depth: usize,
    count: &mut usize,
    mut chapters: Option<&mut Vec<ParsedChapter>>,
    mut chap_title: Option<&mut Option<String>>,
) -> io::Result<()> {
    if depth > 8 {
        return Err(invalid());
    }
    let header = if version == 2 { 6 } else { 10 };
    while bytes.len() >= header && bytes[0] != 0 {
        *count += 1;
        if *count > MAX_ITEMS {
            return Err(invalid());
        }
        let len = if version == 2 {
            (u32::from(bytes[3]) << 16) | (u32::from(bytes[4]) << 8) | u32::from(bytes[5])
        } else if version == 4 {
            synchsafe(&bytes[4..])?
        } else {
            be32(&bytes[4..])?
        } as usize;
        if version >= 3 && bytes[9] & (if version == 4 { 0x0c } else { 0xc0 }) != 0 {
            return Err(invalid());
        }
        let end = header + len;
        let body = bytes.get(header..end).ok_or_else(invalid)?;
        let unsynced;
        let deunsync_this =
            version == 4 && !already_deunsynced && (tag_unsync || bytes[9] & 2 != 0);
        let mut body = if deunsync_this {
            unsynced = deunsynchronise(body);
            &unsynced[..]
        } else {
            body
        };
        let child_deunsynced = already_deunsynced || deunsync_this;
        if version == 3 && bytes[9] & 0x20 != 0 {
            body = body.get(1..).ok_or_else(invalid)?;
        } else if version == 4 {
            if bytes[9] & 0x40 != 0 {
                body = body.get(1..).ok_or_else(invalid)?;
            }
            if bytes[9] & 0x01 != 0 {
                synchsafe(body)?;
                body = body.get(4..).ok_or_else(invalid)?;
            }
        }
        if version >= 3 && &bytes[..4] == b"CHAP" {
            let nul = body.iter().position(|b| *b == 0).ok_or_else(invalid)?;
            let chapter_header = body.get(nul + 1..nul + 17).ok_or_else(invalid)?;
            let subframes = body.get(nul + 17..).ok_or_else(invalid)?;
            let mut title = None;
            validate_frames(
                subframes,
                version,
                false,
                child_deunsynced,
                depth + 1,
                count,
                None,
                Some(&mut title),
            )?;
            if depth == 0
                && let Some(out) = chapters.as_deref_mut()
            {
                let start_time = be32(&chapter_header[0..4])?;
                let end_time = be32(&chapter_header[4..8])?;
                let title =
                    title.unwrap_or_else(|| body[..nul].iter().map(|&b| char::from(b)).collect());
                out.push(ParsedChapter {
                    title,
                    start_seconds: f64::from(start_time) / 1000.0,
                    end_seconds: (end_time != 0 && end_time != u32::MAX)
                        .then(|| f64::from(end_time) / 1000.0),
                    source: "id3-chap".to_string(),
                });
            }
        } else if version >= 3 && &bytes[..4] == b"TIT2" {
            if let Some(title_slot) = chap_title.as_deref_mut()
                && title_slot.is_none()
            {
                *title_slot = decode_id3_text(body);
            }
        } else if version >= 3 && &bytes[..4] == b"CTOC" {
            let mut p = body.iter().position(|b| *b == 0).ok_or_else(invalid)? + 1;
            let children = *body.get(p + 1).ok_or_else(invalid)?;
            p += 2;
            for _ in 0..children {
                p += body
                    .get(p..)
                    .ok_or_else(invalid)?
                    .iter()
                    .position(|b| *b == 0)
                    .ok_or_else(invalid)?
                    + 1;
            }
            validate_frames(
                body.get(p..).ok_or_else(invalid)?,
                version,
                false,
                child_deunsynced,
                depth + 1,
                count,
                None,
                None,
            )?;
        }
        bytes = &bytes[end..];
    }
    Ok(())
}
fn atom_size(bytes: &[u8], remaining: u64) -> io::Result<(u64, usize)> {
    if bytes.len() < 8 {
        return Err(invalid());
    }
    let small = be32(bytes)?;
    let (size, header) = if small == 1 {
        (
            u64::from_be_bytes(bytes.get(8..16).ok_or_else(invalid)?.try_into().unwrap()),
            16,
        )
    } else if small == 0 {
        (remaining, 8)
    } else {
        (u64::from(small), 8)
    };
    if size < header as u64 || size > remaining {
        return Err(invalid());
    }
    Ok((size, header))
}
/// Tables borrow from the frozen `moov`: the audio track's sample sizes alone
/// are most of it, and only a chapter track's tables are ever read.
#[derive(Default)]
struct Track<'a> {
    id: u32,
    samples: u64,
    timed_samples: u64,
    samples_per_chunk: u64,
    timescale: u32,
    chapter_ids: Vec<u32>,
    tables: HashMap<[u8; 4], &'a [u8]>,
}
#[derive(Default)]
struct AtomBudget<'a> {
    count: usize,
    tag_bytes: usize,
    chpl: Option<&'a [u8]>,
}
#[expect(
    clippy::too_many_arguments,
    reason = "recursive MP4 atom walk carries validation state without heap-allocating a wrapper"
)]
fn validate_atoms<'a>(
    mut bytes: &'a [u8],
    depth: usize,
    tracks: &mut Vec<Track<'a>>,
    chapters: &mut Vec<u32>,
    track: Option<usize>,
    items: bool,
    in_udta: bool,
    count: &mut AtomBudget<'a>,
) -> io::Result<()> {
    if depth > 32 {
        return Err(invalid());
    }
    while !bytes.is_empty() {
        count.count += 1;
        if count.count > MAX_ITEMS {
            return Err(invalid());
        }
        let (size, header) = atom_size(bytes, bytes.len() as u64)?;
        let kind = bytes.get(4..8).ok_or_else(invalid)?;
        let data = &bytes[header..size as usize];
        if kind == b"cmov" {
            return Err(invalid());
        }
        if kind == b"ilst" {
            count.tag_bytes += data.len();
            if count.tag_bytes as u64 > TAG_BYTES {
                return Err(invalid());
            }
        }
        if kind == b"trak" {
            if tracks.len() >= MAX_ITEMS {
                return Err(invalid());
            }
            let id = tracks.len();
            tracks.push(Track::default());
            validate_atoms(
                data,
                depth + 1,
                tracks,
                chapters,
                Some(id),
                false,
                false,
                count,
            )?;
        } else if items
            || matches!(
                kind,
                b"moov" | b"mdia" | b"minf" | b"stbl" | b"udta" | b"tref" | b"meta" | b"ilst"
            )
        {
            let data = if kind == b"meta" {
                data.get(4..).ok_or_else(invalid)?
            } else {
                data
            };
            validate_atoms(
                data,
                depth + 1,
                tracks,
                chapters,
                track,
                kind == b"ilst",
                kind == b"udta",
                count,
            )?;
        } else if depth == 1 && kind == b"chpl" && track.is_none() && in_udta && !items {
            if count.chpl.is_none() && data.len() as u64 <= TAG_BYTES {
                count.chpl = Some(data);
            }
        } else if kind == b"chap" {
            if !data.len().is_multiple_of(4) || chapters.len() + data.len() / 4 > MAX_ITEMS {
                return Err(invalid());
            }
            for id in data.as_chunks::<4>().0 {
                chapters.push(be32(id)?);
            }
            if let Some(i) = track {
                if tracks[i].tables.insert(*b"chap", data).is_some() {
                    return Err(invalid());
                }
                tracks[i].chapter_ids.extend(
                    data.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|id| u32::from_be_bytes(*id)),
                );
            }
        } else if let Some(i) = track {
            if matches!(
                kind,
                b"tkhd" | b"mdhd" | b"stsz" | b"stco" | b"co64" | b"stsc" | b"stts"
            ) {
                let key: [u8; 4] = kind.try_into().unwrap();
                if tracks[i].tables.insert(key, data).is_some() {
                    return Err(invalid());
                }
            }
            if kind == b"mdhd" {
                tracks[i].timescale = be32(
                    data.get(if data.first() == Some(&1) { 20.. } else { 12.. })
                        .ok_or_else(invalid)?,
                )?;
            } else if kind == b"tkhd" {
                tracks[i].id = be32(
                    data.get(if data.first() == Some(&1) { 20.. } else { 12.. })
                        .ok_or_else(invalid)?,
                )?;
            } else if kind == b"stsz" {
                let uniform = be32(data.get(4..).ok_or_else(invalid)?)?;
                let n = u64::from(be32(data.get(8..).ok_or_else(invalid)?)?);
                if uniform == 0 && n * 4 + 12 > data.len() as u64 {
                    return Err(invalid());
                }
                tracks[i].samples = n;
            } else if matches!(
                kind,
                b"stco" | b"co64" | b"stsc" | b"stts" | b"ctts" | b"stss"
            ) {
                let n = u64::from(be32(data.get(4..).ok_or_else(invalid)?)?);
                let width = match kind {
                    b"co64" | b"stts" | b"ctts" => 8,
                    b"stsc" => 12,
                    _ => 4,
                };
                if n * width + 8 > data.len() as u64 {
                    return Err(invalid());
                }
                if kind == b"stts" {
                    for entry in data[8..].as_chunks::<8>().0.iter().take(n as usize) {
                        tracks[i].timed_samples += u64::from(be32(entry)?);
                    }
                }
                if kind == b"stsc" {
                    for entry in data[8..].as_chunks::<12>().0.iter().take(n as usize) {
                        if be32(entry)? == 0 {
                            return Err(invalid());
                        }
                        tracks[i].samples_per_chunk = tracks[i]
                            .samples_per_chunk
                            .max(u64::from(be32(&entry[4..])?));
                    }
                }
            }
        }
        bytes = &bytes[size as usize..];
    }
    Ok(())
}

pub(crate) fn read_bounded_tags(
    input: &MetadataInput,
    path: &FsPath,
) -> anyhow::Result<lofty::file::TaggedFile> {
    // Lofty's options are thread-local and its allocation cap is per item.
    // The frozen aggregate preflight is the primary bound.
    lofty::config::apply_global_options(
        lofty::config::GlobalOptions::new()
            .allocation_limit(TAG_BYTES as usize)
            .preserve_format_specific_items(false),
    );
    let reader = std::io::BufReader::new(input.fork(READ_BYTES)?);
    let probe = if let Some(kind) = lofty::file::FileType::from_path(path) {
        lofty::probe::Probe::with_file_type(reader, kind)
    } else {
        lofty::probe::Probe::new(reader)
    };
    Ok(probe.guess_file_type()?.read()?)
}

pub(crate) struct MetadataCounter {
    pub(crate) remaining: u64,
}
impl Write for MetadataCounter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(invalid());
        }
        self.remaining -= bytes.len() as u64;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(bytes: &[u8]) -> io::Result<MetadataInput> {
        let mut file = tempfile::tempfile()?;
        file.write_all(bytes)?;
        MetadataInput::new(file)
    }
    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = ((data.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out
    }
    #[test]
    fn metadata_rejects_declared_allocation_bombs_and_compressed_id3() {
        assert!(input(b"ID3\x04\0\0\x7f\x7f\x7f\x7f").is_err());
        let mut id3 = b"ID3\x03\0\0\0\0\0\x0eTIT2\0\0\0\x04\0\x80\x7f\xff\xff\xff".to_vec();
        id3.extend_from_slice(&[0xff, 0xfb, 0x90, 0]);
        assert!(input(&id3).is_err());
        let mut mp4 = atom(b"ftyp", b"M4B \0\0\0\0M4B ");
        let mut sizes = vec![0u8; 12];
        sizes[8..].copy_from_slice(&u32::MAX.to_be_bytes());
        let moov = atom(
            b"moov",
            &atom(
                b"trak",
                &atom(
                    b"mdia",
                    &atom(b"minf", &atom(b"stbl", &atom(b"stsz", &sizes))),
                ),
            ),
        );
        mp4.extend(moov);
        assert!(input(&mp4).is_err());
        assert!(input(&[&atom(b"ftyp", b"M4B ")[..], &[0, 0, 0, 8][..]].concat()).is_err());
    }
    #[test]
    fn metadata_skips_large_audio_and_pins_checked_headers() {
        let mut file = tempfile::tempfile().unwrap();
        let data_size = 2_000_000_000u32;
        file.write_all(b"RIFF").unwrap();
        file.write_all(&(data_size + 36).to_le_bytes()).unwrap();
        file.write_all(b"WAVEfmt ").unwrap();
        file.write_all(&16u32.to_le_bytes()).unwrap();
        file.write_all(&[1, 0, 1, 0, 0x44, 0xac, 0, 0, 0x88, 0x58, 1, 0, 2, 0, 16, 0])
            .unwrap();
        file.write_all(b"data").unwrap();
        file.write_all(&data_size.to_le_bytes()).unwrap();
        file.set_len(u64::from(data_size) + 44).unwrap();
        let mut writer = file.try_clone().unwrap();
        let checked = MetadataInput::new(file).unwrap();
        writer.seek(StdSeekFrom::Start(0)).unwrap();
        writer.write_all(b"EVIL").unwrap();
        let mut reader = checked.fork(READ_BYTES).unwrap();
        let mut header = [0u8; 4];
        reader.read_exact(&mut header).unwrap();
        assert_eq!(&header, b"RIFF");
        let tag = read_bounded_tags(&checked, FsPath::new("book.wav")).unwrap();
        assert!(tag.properties().duration().as_secs() > 20_000);
    }
    #[test]
    fn metadata_aggregate_budget_rejects_before_write() {
        let mut count = MetadataCounter { remaining: 12 };
        count.write_all(b"1234567").unwrap();
        assert!(count.write_all(b"123456").is_err());
        assert_eq!(count.remaining, 5);
    }
    #[test]
    fn metadata_normalizes_embedded_raster_and_omits_invalid_art() {
        use lofty::picture::{MimeType, Picture};
        let mut encoded = io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(12, 13)
            .write_to(&mut encoded, image::ImageFormat::Jpeg)
            .unwrap();
        let mut tag = Tag::new(lofty::tag::TagType::Id3v2);
        tag.push_picture(
            Picture::unchecked(encoded.into_inner())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Jpeg)
                .build(),
        );
        let cover = extract_cover_art(&tag).unwrap();
        assert_eq!(cover.mime_type, "image/png");
        assert_eq!(image::load_from_memory(&cover.data).unwrap().width(), 12);
        let mut invalid = Tag::new(lofty::tag::TagType::Id3v2);
        invalid.push_picture(
            Picture::unchecked(b"not pixels".to_vec())
                .pic_type(PictureType::CoverFront)
                .build(),
        );
        assert!(extract_cover_art(&invalid).is_none());
        let mut oversized = Tag::new(lofty::tag::TagType::Id3v2);
        oversized.push_picture(
            Picture::unchecked(vec![0; TAG_BYTES as usize + 1])
                .pic_type(PictureType::CoverFront)
                .build(),
        );
        assert!(extract_cover_art(&oversized).is_none());
    }
}

// Decode checked QuickTime chapter tables directly via `m4b-chapters`.
fn read_track_chapters(
    input: &mut MetadataInput,
    track: &Track<'_>,
) -> io::Result<Vec<ParsedChapter>> {
    if track.timescale == 0
        || track.samples > MAX_ITEMS as u64
        || track.timed_samples > MAX_ITEMS as u64
        || track.samples_per_chunk > MAX_ITEMS as u64
    {
        return Err(invalid());
    }
    let table = |key: &[u8; 4]| track.tables.get(key).copied().ok_or_else(invalid);
    let wide = track.tables.contains_key(b"co64");
    let samples = m4b_chapters::samples(
        table(b"stsz")?,
        table(b"stsc")?,
        table(b"stts")?,
        table(if wide { b"co64" } else { b"stco" })?,
        wide,
        m4b_chapters::ReadMode::Scan(MAX_ITEMS),
    )
    .ok_or_else(invalid)?;
    let mut retained = 0;
    let mut chapters = Vec::with_capacity(samples.len());
    for sample in samples {
        let header = input.chapter_bytes(sample.offset, 2)?;
        let len = u64::from(u16::from_be_bytes(header[..2].try_into().unwrap()));
        if len + 2 > u64::from(sample.size) || retained + len > TAG_BYTES {
            return Err(invalid());
        }
        let text = input.chapter_bytes(sample.offset.checked_add(2).ok_or_else(invalid)?, len)?;
        retained += len;
        chapters.push(ParsedChapter {
            title: m4b_chapters::title(&text).ok_or_else(invalid)?,
            start_seconds: sample.ticks as f64 / f64::from(track.timescale),
            end_seconds: None,
            source: "mp4-chapter-track".into(),
        });
    }
    for i in 0..chapters.len().saturating_sub(1) {
        chapters[i].end_seconds = Some(chapters[i + 1].start_seconds);
    }
    Ok(chapters)
}

#[cfg(test)]
mod chapter_tests {
    use super::*;
    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = ((data.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(data);
        out
    }
    fn numbers(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }
    fn moov(offset: u32, size: u32, count: u32) -> Vec<u8> {
        let audio = atom(
            b"trak",
            &[
                atom(b"tkhd", &numbers(&[0, 0, 0, 1])),
                atom(b"tref", &atom(b"chap", &numbers(&[2]))),
            ]
            .concat(),
        );
        let tables = [
            atom(b"stsz", &numbers(&[0, size, count])),
            atom(b"stsc", &numbers(&[0, 1, 1, count, 1])),
            atom(b"stts", &numbers(&[0, 1, count, 1000])),
            atom(b"stco", &numbers(&[0, 1, offset])),
        ]
        .concat();
        let chapter = atom(
            b"trak",
            &[
                atom(b"tkhd", &numbers(&[0, 0, 0, 2])),
                atom(
                    b"mdia",
                    &[
                        atom(b"mdhd", &numbers(&[0, 0, 0, 1000])),
                        atom(b"minf", &atom(b"stbl", &tables)),
                    ]
                    .concat(),
                ),
            ]
            .concat(),
        );
        atom(b"moov", &[audio, chapter].concat())
    }
    fn parse(payload: &[u8], size: u32) -> io::Result<MetadataInput> {
        let ftyp = atom(b"ftyp", b"M4B ");
        let count = payload.len() as u32 / size;
        let headers = moov(0, size, count);
        let offset = (ftyp.len() + headers.len() + 8) as u32;
        let mut file = tempfile::tempfile()?;
        file.write_all(&[ftyp, moov(offset, size, count), atom(b"mdat", payload)].concat())?;
        MetadataInput::new(file)
    }
    #[test]
    fn chapter_track_beyond_four_gib_matches_device_import() {
        let mut file = tempfile::tempfile().unwrap();
        for line in include_str!("../../../script/fixtures/quicktime-chapters.hex")
            .lines()
            .filter(|line| !line.starts_with('#'))
        {
            let (offset, hex) = line.split_once(' ').unwrap();
            let bytes: Vec<_> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            file.seek(StdSeekFrom::Start(offset.parse().unwrap()))
                .unwrap();
            file.write_all(&bytes).unwrap();
        }
        let chapters = MetadataInput::new(file).unwrap().take_chapter_track();
        assert_eq!(
            chapters
                .iter()
                .map(|c| (c.title.as_str(), c.start_seconds))
                .collect::<Vec<_>>(),
            [("雪", 0.0), ("Résumé", 3.125)]
        );
    }

    #[test]
    fn metadata_chapter_tracks_keep_titles_timing_and_order() {
        let mut input = parse(b"\0\x03One\0\x03Two", 5).unwrap();
        let chapters = input.take_chapter_track();
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "One");
        assert_eq!(chapters[1].title, "Two");
        assert_eq!(chapters[0].end_seconds, Some(1.0));
        assert_eq!(chapters[1].start_seconds, 1.0);
    }
    #[test]
    fn metadata_large_tables_are_checked_in_place() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&atom(b"ftyp", b"M4B ")).unwrap();
        let mut input = MetadataInput::new(file).unwrap();
        let bytes = input.freeze(0, 8).unwrap();
        assert!(Arc::ptr_eq(&bytes, &input.snapshots.last().unwrap().bytes));

        let headers = moov(0, 5, 2);
        let mut tracks = Vec::new();
        let mut budget = AtomBudget::default();
        validate_atoms(
            &headers[8..],
            0,
            &mut tracks,
            &mut Vec::new(),
            None,
            false,
            false,
            &mut budget,
        )
        .unwrap();
        let tables: Vec<_> = tracks.iter().flat_map(|t| t.tables.values()).collect();
        assert_eq!(tables.len(), 8);
        assert!(
            tables
                .iter()
                .all(|table| headers.as_ptr_range().contains(&table.as_ptr()))
        );
    }
    #[test]
    fn metadata_checks_every_movie_header() {
        let read = |parts: &[Vec<u8>]| {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(&parts.concat()).unwrap();
            MetadataInput::new(file)
        };
        let ftyp = atom(b"ftyp", b"M4B ");
        let empty = atom(b"moov", &[]);
        let broken = atom(b"moov", &atom(b"trak", &atom(b"cmov", &[])));
        assert!(read(&[ftyp.clone(), empty.clone(), empty.clone()]).is_ok());
        assert!(read(&[ftyp.clone(), broken.clone(), empty.clone()]).is_err());
        assert!(read(&[ftyp.clone(), empty, broken]).is_err());

        // The chapter track may sit in a later header than the reference to it.
        let payload = b"\0\x03One\0\x03Two";
        let split = |offset| {
            let whole = moov(offset, 5, 2);
            let audio = be32(&whole[8..]).unwrap() as usize;
            let (audio, chapter) = whole[8..].split_at(audio);
            [atom(b"moov", audio), atom(b"moov", chapter)].concat()
        };
        let offset = ftyp.len() + split(0).len() + 8;
        let mut input = read(&[ftyp, split(offset as u32), atom(b"mdat", payload)]).unwrap();
        let titles: Vec<_> = input
            .take_chapter_track()
            .into_iter()
            .map(|chapter| chapter.title)
            .collect();
        assert_eq!(titles, ["One", "Two"]);
    }
    /// A book whose audio track lists `sizes`, with a chapter track unless the
    /// audio track is its own. The `moov` goes first or last.
    fn long_book(sizes: &[u8], own_chapters: bool, movie_first: bool) -> Vec<u8> {
        let ftyp = atom(b"ftyp", b"M4B ");
        let build = |offset| {
            let small = moov(offset, 5, 2);
            let audio = be32(&small[8..]).unwrap() as usize;
            let chapter = &small[8 + audio..];
            let mut table = numbers(&[0, 0, sizes.len() as u32 / 4]);
            table.extend(sizes);
            let audio = atom(
                b"trak",
                &[
                    atom(b"tkhd", &numbers(&[0, 0, 0, 1])),
                    atom(
                        b"tref",
                        &atom(b"chap", &numbers(&[if own_chapters { 1 } else { 2 }])),
                    ),
                    atom(
                        b"mdia",
                        &[
                            atom(b"mdhd", &numbers(&[0, 0, 0, 1000])),
                            atom(b"minf", &atom(b"stbl", &atom(b"stsz", &table))),
                        ]
                        .concat(),
                    ),
                ]
                .concat(),
            );
            // The long table is the last thing in the file when the moov is.
            if movie_first {
                atom(b"moov", &[&audio, chapter].concat())
            } else {
                atom(b"moov", &[chapter, &audio].concat())
            }
        };
        let payload = atom(b"mdat", b"\0\x03One\0\x03Two");
        if movie_first {
            let offset = ftyp.len() + build(0).len() + 8;
            [ftyp, build(offset as u32), payload].concat()
        } else {
            let offset = ftyp.len() + 8;
            [ftyp, payload, build(offset as u32)].concat()
        }
    }
    fn open(bytes: &[u8]) -> (std::fs::File, io::Result<MetadataInput>) {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        (file.try_clone().unwrap(), MetadataInput::new(file))
    }
    fn left_on_disk(input: &MetadataInput) -> usize {
        let left = |movie: &Movie| movie.lock().skipped.iter().map(|r| r.len()).sum::<usize>();
        input.movies.iter().map(left).sum()
    }
    #[test]
    fn metadata_leaves_long_sample_tables_on_disk() {
        let len = 4 * SKIP_BYTES;
        for movie_first in [true, false] {
            // Whatever the sizes are, the answer is the same.
            for fill in [
                vec![0; len],
                vec![0xff; len],
                atom(b"cmov", b"TAG+APETAGEX").repeat(len / 20),
            ] {
                let mut fill = fill;
                fill.truncate(fill.len() / 4 * 4);
                let book = long_book(&fill, false, movie_first);
                let mut input = open(&book).1.unwrap();
                assert!(left_on_disk(&input) > len - 48 * 1024);
                let titles: Vec<_> = input
                    .take_chapter_track()
                    .into_iter()
                    .map(|chapter| chapter.title)
                    .collect();
                assert_eq!(titles, ["One", "Two"]);
            }
        }
        // A table short enough for a chapter track is read whole.
        let input = open(&long_book(&vec![0; 4 * MAX_ITEMS], false, true));
        assert_eq!(left_on_disk(&input.1.unwrap()), 0);
        // A chapter track this long is refused, as it was when it was read.
        assert!(open(&long_book(&vec![0; len], true, true)).1.is_err());
        // So is a count that does not fit its table.
        let mut lying = long_book(&vec![0; len], false, true);
        let count = lying.windows(4).position(|w| w == b"stsz").unwrap() + 12;
        lying[count..count + 4].copy_from_slice(&(len as u32).to_be_bytes());
        assert!(open(&lying).1.is_err());
    }
    /// Everything a scan takes from a file, and every byte a parser could read.
    fn everything(file: &std::fs::File, skip: usize) -> (bool, Option<String>) {
        let Ok(mut input) = MetadataInput::with_skip(file.try_clone().unwrap(), skip) else {
            return (false, None);
        };
        // Before anything reads the skipped tables, as in a scan.
        let tags = read_bounded_tags(&input, FsPath::new("book.m4b"));
        let tags = tags.map(|tags| {
            let contents = |tag: &Tag| {
                let items: Vec<_> = tag.items().cloned().collect();
                (tag.tag_type(), items, tag.pictures().to_vec())
            };
            let all: Vec<_> = tags.tags().iter().map(contents).collect();
            (tags.properties().clone(), all)
        });
        let skipped = left_on_disk(&input) > 0;
        let mut bytes = Vec::new();
        let read = input.fork(u64::MAX).unwrap().read_to_end(&mut bytes);
        let titles = |chapters: Vec<ParsedChapter>| {
            chapters
                .into_iter()
                .map(|c| (c.title, c.start_seconds, c.end_seconds, c.source))
                .collect::<Vec<_>>()
        };
        let answer = format!(
            "{:?} {:?} {:?} {:?} {}",
            titles(input.take_chapter_track()),
            input.take_chapter_list(),
            tags.ok(),
            read.is_ok(),
            hex_digest(Sha256::digest(&bytes)),
        );
        (skipped, Some(answer))
    }
    #[test]
    fn metadata_skipping_tables_never_changes_the_answer() {
        let mut seed = 0x9e37_79b9_u32;
        let mut pick = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize % n
        };
        let text = |kind: &[u8; 4], format: u32, value: &[u8]| {
            atom(
                kind,
                &atom(b"data", &[&numbers(&[format, 0]), value].concat()),
            )
        };
        let items = [
            text(b"\xa9nam", 1, b"A Title"),
            text(b"\xa9ART", 1, b"An Author"),
            text(b"covr", 13, b"\xff\xd8\xffcover"),
        ]
        .concat();
        let details = atom(
            b"udta",
            &atom(b"meta", &[&[0; 4][..], &atom(b"ilst", &items)].concat()),
        );
        let (mut skips, mut accepted, mut refused) = (0, 0, 0);
        let (mut long_skips, mut titled) = (0, 0);
        for round in 0..1500 {
            // Every fifth book has tables long enough for the real limit.
            let skip = if round % 5 == 0 { SKIP_BYTES } else { 4096 };
            let entries = if skip == SKIP_BYTES {
                [65_000, 66_000, 70_000, 75_000, 90_000][pick(5)]
            } else {
                [9_999, 10_000, 10_001, 15_000, 20_000][pick(5)]
            };
            let count = match pick(8) {
                0 => entries + 1,
                1 => entries - 1,
                2 => 10_000,
                _ => entries,
            } as u32;
            let uniform = if pick(8) == 0 { 300 } else { 0 };
            let mut table = numbers(&[0, uniform, count]);
            table.extend(match pick(3) {
                0 => vec![0; entries * 4],
                1 => (0..entries * 4).map(|n| (n / 5) as u8).collect(),
                _ => atom(b"trak", b"").repeat(entries / 2 + 1)[..entries * 4].to_vec(),
            });
            let last = table.len();
            match pick(4) {
                0 => table[last - 128..last - 125].copy_from_slice(b"TAG"),
                1 => table[last - 32..last - 24].copy_from_slice(b"APETAGEX"),
                2 => {
                    table[last - 128..last - 125].copy_from_slice(b"TAG");
                    let size = [64, 25_000, 40_000][pick(3)] as u32;
                    let version = [0xd0, 7, 0, 0];
                    let footer = [
                        b"APETAGEX",
                        &version[..],
                        &size.to_le_bytes(),
                        &[1, 0, 0, 0],
                    ];
                    table[last - 160..last - 140].copy_from_slice(&footer.concat());
                }
                _ => {}
            }
            let kind = if pick(12) == 0 { b"stz2" } else { b"stsz" };
            let mut sizes = if pick(6) == 0 {
                // The 64-bit way to write a box length.
                let mut long = numbers(&[1]);
                long.extend(kind);
                long.extend((table.len() as u64 + 16).to_be_bytes());
                long.extend(&table);
                long
            } else {
                atom(kind, &table)
            };
            if pick(12) == 0 {
                sizes = sizes.repeat(2);
            }
            let head = [
                atom(b"mdhd", &numbers(&[0, 0, 0, 1000, 90_000])),
                atom(b"hdlr", &[&[0; 8][..], b"soun", &[0; 12]].concat()),
            ]
            .concat();
            let normal = atom(b"minf", &atom(b"stbl", &sizes));
            let inner = match pick(12) {
                0 => atom(b"udta", &sizes),
                1 => atom(b"meta", &[&[0; 4][..], &sizes].concat()),
                2 => atom(b"ilst", &sizes),
                3 => atom(b"trak", &atom(b"mdia", &normal)),
                4 => atom(b"minf", &sizes),
                _ => normal,
            };
            let reference = 1 + u32::from(pick(8) != 0);
            let audio = atom(
                b"trak",
                &[
                    atom(b"tkhd", &numbers(&[0, 0, 0, 1])),
                    atom(b"tref", &atom(b"chap", &numbers(&[reference]))),
                    atom(b"mdia", &[head, inner].concat()),
                ]
                .concat(),
            );
            let tracks = match pick(10) {
                0 => sizes.clone(),
                1 => audio.repeat(2),
                _ => audio,
            };
            let (wide, movie_first, split) = (pick(2) == 0, pick(2) == 0, pick(6) == 0);
            let build = |offset: u32| {
                let place = if wide {
                    atom(b"co64", &numbers(&[0, 1, 0, offset]))
                } else {
                    atom(b"stco", &numbers(&[0, 1, offset]))
                };
                let tables = [
                    atom(b"stsz", &numbers(&[0, 5, 2])),
                    atom(b"stsc", &numbers(&[0, 1, 1, 2, 1])),
                    atom(b"stts", &numbers(&[0, 1, 2, 1000])),
                    place,
                ]
                .concat();
                let chapter = atom(
                    b"trak",
                    &[
                        atom(b"tkhd", &numbers(&[0, 0, 0, 2])),
                        atom(
                            b"mdia",
                            &[
                                atom(b"mdhd", &numbers(&[0, 0, 0, 1000])),
                                atom(b"minf", &atom(b"stbl", &tables)),
                            ]
                            .concat(),
                        ),
                    ]
                    .concat(),
                );
                if split {
                    let first = [chapter, details.clone()].concat();
                    [atom(b"moov", &first), atom(b"moov", &tracks)].concat()
                } else {
                    atom(
                        b"moov",
                        &[chapter, details.clone(), tracks.clone()].concat(),
                    )
                }
            };
            let ftyp = atom(b"ftyp", b"M4B ");
            let payload = atom(b"mdat", b"\0\x03One\0\x03Two");
            let mut book = if movie_first {
                let offset = ftyp.len() + build(0).len() + 8;
                [ftyp, build(offset as u32), payload].concat()
            } else {
                let offset = ftyp.len() + 8;
                [ftyp, payload, build(offset as u32)].concat()
            };
            for _ in 0..[0, 0, 1, 3][pick(4)] {
                let near = pick(700).min(book.len() - 1);
                let at = if pick(3) == 0 {
                    book.len() - 1 - near
                } else {
                    near
                };
                book[at] = [0, 1, 0xff, pick(256) as u8][pick(4)];
            }
            if pick(20) == 0 {
                book.truncate(pick(book.len()));
            }
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(&book).unwrap();
            let (_, whole) = everything(&file, usize::MAX);
            let (skipped, stepped) = everything(&file, skip);
            assert_eq!(whole, stepped);
            skips += usize::from(skipped);
            long_skips += usize::from(skipped && skip == SKIP_BYTES);
            let title =
                |answer: &String| answer.contains("A Title") && answer.contains("An Author");
            titled += usize::from(skipped && whole.as_ref().is_some_and(title));
            accepted += usize::from(whole.is_some());
            refused += usize::from(whole.is_none());
        }
        // The comparison means nothing unless every kind of file came up.
        assert!(
            skips > 200 && long_skips > 30 && titled > 100 && accepted > 400 && refused > 200,
            "{skips} {long_skips} {titled} {accepted} {refused}"
        );
    }
    /// A long book, its audio track's table, and where that table starts.
    fn book_with_table(movie_first: bool) -> (Vec<u8>, Vec<u8>, u64) {
        let sizes: Vec<u8> = (0..4 * SKIP_BYTES).map(|n| (n / 7) as u8).collect();
        let book = long_book(&sizes, false, movie_first);
        let mut boxes = book.windows(4);
        let table = if movie_first {
            boxes.position(|w| w == b"stsz")
        } else {
            boxes.rposition(|w| w == b"stsz")
        };
        let table = table.unwrap() as u64 + 16;
        (book, sizes, table)
    }
    fn write_at(file: &mut std::fs::File, at: u64, bytes: &[u8]) {
        file.seek(StdSeekFrom::Start(at)).unwrap();
        file.write_all(bytes).unwrap();
    }
    #[test]
    fn metadata_every_copy_sees_the_first_read_of_a_skipped_table() {
        for movie_first in [true, false] {
            let (book, sizes, table) = book_with_table(movie_first);
            let (mut file, input) = open(&book);
            let input = input.unwrap();
            let mut first = input.fork(READ_BYTES).unwrap();
            let mut second = input.fork(READ_BYTES).unwrap();
            let mut seen = Vec::new();
            first.read_to_end(&mut seen).unwrap();
            assert!(seen == book);
            // Only the middle, which no other read of the file covers.
            let middle = vec![1; sizes.len() - 128 * 1024];
            write_at(&mut file, table + 64 * 1024, &middle);
            let mut late = input.fork(READ_BYTES).unwrap();
            for reader in [&mut first, &mut second, &mut late] {
                let mut again = vec![0; sizes.len()];
                reader.seek(StdSeekFrom::Start(table)).unwrap();
                reader.read_exact(&mut again).unwrap();
                assert!(again == sizes);
            }
        }
    }
    fn read_table(input: &MetadataInput, sizes: &[u8], table: u64) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; sizes.len()];
        let mut reader = input.fork(READ_BYTES)?;
        reader.seek(StdSeekFrom::Start(table))?;
        reader.read_exact(&mut bytes).map(|()| bytes)
    }
    #[test]
    fn metadata_a_failed_read_of_a_skipped_table_is_not_kept() {
        let (book, sizes, table) = book_with_table(false);
        let (mut file, input) = open(&book);
        let input = input.unwrap();
        file.set_len(table + 100_000).unwrap();
        assert!(read_table(&input, &sizes, table).is_err() && input.read_failed());
        assert!(left_on_disk(&input) > 0);
        // One failure is enough: a parser cannot make the server try again.
        write_at(&mut file, 0, &book);
        assert!(read_table(&input, &sizes, table).is_err());
    }
    /// The input as it is once the `moov` was read and before the tags at the
    /// end of the file are.
    fn after_movie(book: &[u8]) -> (std::fs::File, MetadataInput) {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(book).unwrap();
        let mut input = MetadataInput {
            file: file.try_clone().unwrap(),
            len: book.len() as u64,
            pos: 0,
            remaining: READ_BYTES,
            snapshots: Vec::new(),
            movies: Vec::new(),
            stored: 0,
            chapter_track: Vec::new(),
            chapter_list: Vec::new(),
            id3_chapters: Vec::new(),
            read_failed: Arc::default(),
        };
        let start = book.windows(4).position(|w| w == b"moov").unwrap() as u64 - 4;
        let len = input.len - start;
        input.freeze_movie(start, len, 8, SKIP_BYTES).unwrap();
        assert!(left_on_disk(&input) > SKIP_BYTES);
        (file, input)
    }
    #[test]
    fn metadata_tags_written_over_a_table_after_it_was_checked_are_refused() {
        let (book, _, _) = book_with_table(false);
        let len = book.len() as u64;
        let mut id3v1 = b"TAG".to_vec();
        id3v1.resize(128, b'x');
        let mut ape = b"APETAGEX".to_vec();
        ape.extend([0xd0, 7, 0, 0, 0, 0, 8, 0, 1, 0, 0, 0]);
        ape.resize(32, 0);
        let refused = [id3v1, ape].map(|tag| {
            let (mut file, mut input) = after_movie(&book);
            write_at(&mut file, len - tag.len() as u64, &tag);
            input.freeze(len - 16 * 1024, 16 * 1024).is_err()
        });
        assert_eq!(refused, [true, true]);
    }
    #[test]
    fn metadata_a_tag_body_rewritten_after_the_table_was_checked_is_refused() {
        let body = 512 * 1024;
        for id3v1 in [false, true] {
            let (mut book, _, _) = book_with_table(false);
            let mut end = book.len();
            if id3v1 {
                end -= 128;
                book[end..end + 3].copy_from_slice(b"TAG");
            }
            let mut footer = b"APETAGEX".to_vec();
            footer.extend(numbers(&[2000]).iter().rev());
            footer.extend((body as u32).to_le_bytes());
            footer.extend([1, 0, 0, 0]);
            book[end - 32..end - 12].copy_from_slice(&footer);
            let (_, mut input) = after_movie(&book);
            let start = (end - body) as u64;
            assert!(input.freeze(start, body as u64).is_ok());
            let (mut changed, mut late) = after_movie(&book);
            write_at(&mut changed, start + 1000, &[1; 64]);
            assert!(late.freeze(start, body as u64).is_err());

            // Unchanged, the file is accepted, and only the part of the table
            // before the tag stays on disk.
            let left = left_on_disk(&open(&book).1.unwrap());
            assert!(left > SKIP_BYTES && left < 4 * SKIP_BYTES - body);

            // A tag that grew since is refused, not compared with new bytes.
            assert!(input.freeze(start - 100_000, 100_000).is_err());
        }
    }
    #[test]
    fn metadata_chapter_tracks_accept_the_documented_count_without_snapshot_growth() {
        let mut input = parse(&b"\0\x03One".repeat(MAX_ITEMS), 5).unwrap();
        assert!(input.snapshots.len() < 32);
        let chapters = input.take_chapter_track();
        assert_eq!(chapters.len(), MAX_ITEMS);
        assert_eq!(
            chapters.last().unwrap().start_seconds,
            (MAX_ITEMS - 1) as f64
        );
        assert_eq!(chapters.last().unwrap().title, "One");
        assert!(parse(&b"\0\x03One".repeat(MAX_ITEMS + 1), 5).is_err());
    }
    #[test]
    fn metadata_chapter_tracks_reject_short_utf16_lengths_before_allocation() {
        assert!(parse(&[0, 1, 0xfe, 0xff, 0, 1, 0xfe, 0xff], 4).is_err());
    }

    fn encode_chpl(version: u8, entries: &[(u64, &str)]) -> Vec<u8> {
        let mut out = vec![version, 0, 0, 0];
        if version == 1 {
            out.extend_from_slice(&0u32.to_be_bytes());
        }
        out.push(entries.len() as u8);
        for (start, title) in entries {
            out.extend_from_slice(&start.to_be_bytes());
            out.push(title.len() as u8);
            out.extend_from_slice(title.as_bytes());
        }
        out
    }

    #[test]
    fn metadata_reads_nero_chpl_chapters_and_ignores_malformed_or_track_level_chpl() {
        let chpl = encode_chpl(
            1,
            &[(20_000_000, "   "), (0, "Opening"), (50_000_000, "Finale")],
        );
        let mp4 = [
            atom(b"ftyp", b"M4B "),
            atom(b"moov", &atom(b"udta", &atom(b"chpl", &chpl))),
        ]
        .concat();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&mp4).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        let chapters = crate::library::read_mp4_chapters(&mut checked);
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].title, "Opening");
        assert_eq!(chapters[0].start_seconds, 0.0);
        assert_eq!(chapters[0].end_seconds, Some(2.0));
        assert_eq!(chapters[0].source, "mp4-chapter-list");
        assert_eq!(chapters[1].title, "Chapter 2");
        assert_eq!(chapters[1].start_seconds, 2.0);
        assert_eq!(chapters[1].end_seconds, Some(5.0));
        assert_eq!(chapters[2].title, "Finale");
        assert_eq!(chapters[2].start_seconds, 5.0);
        assert_eq!(chapters[2].end_seconds, None);

        // Malformed chpl must not fail metadata validation of the whole file.
        let bad_mp4 = [
            atom(b"ftyp", b"M4B "),
            atom(b"moov", &atom(b"udta", &atom(b"chpl", &[9, 0, 0, 0, 1]))),
        ]
        .concat();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&bad_mp4).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        assert!(checked.take_chapter_list().is_empty());

        // Track-level udta/chpl is ignored.
        let trak_mp4 = [
            atom(b"ftyp", b"M4B "),
            atom(
                b"moov",
                &atom(b"trak", &atom(b"udta", &atom(b"chpl", &chpl))),
            ),
        ]
        .concat();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&trak_mp4).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        assert!(checked.take_chapter_list().is_empty());

        // Deeper non-movie udta/chpl (e.g. moov/meta/udta/chpl) must not shadow moov/udta/chpl.
        let decoy = encode_chpl(1, &[(0, "Decoy")]);
        let mut meta_payload = vec![0, 0, 0, 0];
        meta_payload.extend(atom(b"udta", &atom(b"chpl", &decoy)));
        let nested_mp4 = [
            atom(b"ftyp", b"M4B "),
            atom(
                b"moov",
                &[
                    atom(b"meta", &meta_payload),
                    atom(b"udta", &atom(b"chpl", &chpl)),
                ]
                .concat(),
            ),
        ]
        .concat();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&nested_mp4).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        let chapters = crate::library::read_mp4_chapters(&mut checked);
        assert_eq!(chapters[0].title, "Opening");
    }

    fn encode_synchsafe(value: u32) -> [u8; 4] {
        [
            ((value >> 21) & 0x7f) as u8,
            ((value >> 14) & 0x7f) as u8,
            ((value >> 7) & 0x7f) as u8,
            (value & 0x7f) as u8,
        ]
    }

    fn id3_frame(version: u8, id: &[u8; 4], flags: [u8; 2], body: &[u8]) -> Vec<u8> {
        let size = if version == 4 {
            encode_synchsafe(body.len() as u32)
        } else {
            (body.len() as u32).to_be_bytes()
        };
        let mut out = Vec::with_capacity(10 + body.len());
        out.extend_from_slice(id);
        out.extend_from_slice(&size);
        out.extend_from_slice(&flags);
        out.extend_from_slice(body);
        out
    }

    fn id3_chap_body(element_id: &str, start_ms: u32, end_ms: u32, subframes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(element_id.as_bytes());
        out.push(0);
        out.extend_from_slice(&start_ms.to_be_bytes());
        out.extend_from_slice(&end_ms.to_be_bytes());
        out.extend_from_slice(&u32::MAX.to_be_bytes());
        out.extend_from_slice(&u32::MAX.to_be_bytes());
        out.extend_from_slice(subframes);
        out
    }

    #[test]
    fn metadata_reads_id3_v23_and_v24_chapters_across_text_encodings() {
        // ID3v2.3 with Latin-1, UTF-16LE with BOM, UTF-16BE without BOM, and element_id fallback.
        let latin1_tit2 = id3_frame(3, b"TIT2", [0, 0], b"\x00Caf\xe9\x00");
        let mut utf16_le = vec![1, 0xff, 0xfe];
        for unit in "雪".encode_utf16() {
            utf16_le.extend_from_slice(&unit.to_le_bytes());
        }
        let utf16_le_tit2 = id3_frame(3, b"TIT2", [0, 0], &utf16_le);

        let mut frames = Vec::new();
        frames.extend(id3_frame(
            3,
            b"CHAP",
            [0, 0],
            &id3_chap_body("ch2", 2500, u32::MAX, &utf16_le_tit2),
        ));
        frames.extend(id3_frame(
            3,
            b"CHAP",
            [0, 0],
            &id3_chap_body("ch1", 0, 2500, &latin1_tit2),
        ));
        frames.extend(id3_frame(
            3,
            b"CHAP",
            [0, 0],
            &id3_chap_body("fallback-id", 5000, 0, &[]),
        ));
        let mut mp3 = b"ID3\x03\x00\x00".to_vec();
        mp3.extend_from_slice(&encode_synchsafe(frames.len() as u32));
        mp3.extend_from_slice(&frames);
        mp3.extend_from_slice(&[0xff, 0xfb, 0x90, 0]);

        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&mp3).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        let chapters = checked.take_id3_chapters();
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].title, "Café");
        assert_eq!(chapters[0].start_seconds, 0.0);
        assert_eq!(chapters[0].end_seconds, Some(2.5));
        assert_eq!(chapters[0].source, "id3-chap");
        assert_eq!(chapters[1].title, "雪");
        assert_eq!(chapters[1].start_seconds, 2.5);
        assert_eq!(chapters[1].end_seconds, None);
        assert_eq!(chapters[2].title, "fallback-id");
        assert_eq!(chapters[2].start_seconds, 5.0);
        assert_eq!(chapters[2].end_seconds, None);

        // ID3v2.4 with UTF-8 + data-length-indicator flag (0x01) + UTF-16BE (encoding 2).
        let mut utf8_body = encode_synchsafe(8).to_vec();
        utf8_body.extend_from_slice(b"\x03R\xc3\xa9sum\xc3\xa9");
        let utf8_tit2 = id3_frame(4, b"TIT2", [0, 0x01], &utf8_body);
        let mut utf16_be = vec![2];
        for unit in "End".encode_utf16() {
            utf16_be.extend_from_slice(&unit.to_be_bytes());
        }
        let utf16_be_tit2 = id3_frame(4, b"TIT2", [0, 0], &utf16_be);

        let mut v4_frames = Vec::new();
        v4_frames.extend(id3_frame(
            4,
            b"CHAP",
            [0, 0],
            &id3_chap_body("a", 1000, 3000, &utf8_tit2),
        ));
        v4_frames.extend(id3_frame(
            4,
            b"CHAP",
            [0, 0],
            &id3_chap_body("b", 3000, 6000, &utf16_be_tit2),
        ));
        let mut mp3_v4 = b"ID3\x04\x00\x00".to_vec();
        mp3_v4.extend_from_slice(&encode_synchsafe(v4_frames.len() as u32));
        mp3_v4.extend_from_slice(&v4_frames);
        mp3_v4.extend_from_slice(&[0xff, 0xfb, 0x90, 0]);

        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&mp3_v4).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        let chapters = checked.take_id3_chapters();
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "Résumé");
        assert_eq!(chapters[0].start_seconds, 1.0);
        assert_eq!(chapters[0].end_seconds, Some(3.0));
        assert_eq!(chapters[1].title, "End");
        assert_eq!(chapters[1].start_seconds, 3.0);
        assert_eq!(chapters[1].end_seconds, Some(6.0));
    }

    fn unsynchronise(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        for (i, &b) in bytes.iter().enumerate() {
            out.push(b);
            if b == 0xff
                && bytes
                    .get(i + 1)
                    .is_some_and(|&next| next == 0x00 || next & 0xe0 == 0xe0)
            {
                out.push(0x00);
            }
        }
        out
    }

    #[test]
    fn metadata_id3_v23_tag_unsync_restores_frames_before_checking_them() {
        // Frame sizes count the restored bytes, so reading the stored ones
        // would misplace every frame after the first FF 00 pair.
        let title = id3_frame(3, b"TIT2", [0, 0], &[1, 0xff, 0xfe, 0xff, 0, b'A', 0]);
        let chapter = id3_frame(3, b"CHAP", [0, 0], &id3_chap_body("one", 0, 1000, &title));
        let wire = unsynchronise(&[chapter.clone(), chapter].concat());
        let mut mp3 = b"ID3\x03\x00\x80".to_vec();
        mp3.extend_from_slice(&encode_synchsafe(wire.len() as u32));
        mp3.extend_from_slice(&wire);
        mp3.extend_from_slice(&[0xff, 0xfb, 0x90, 0]);

        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&mp3).unwrap();
        let chapters = MetadataInput::new(file).unwrap().take_id3_chapters();
        assert_eq!(chapters.len(), 2);
        assert!(chapters.iter().all(|c| c.title == "\u{ff}A"));
    }

    #[test]
    fn metadata_id3_v24_tag_unsync_does_not_double_deunsync_chap_subframes() {
        // UTF-16LE "ÿ" (U+00FF) contains a literal `FF 00` pair right after BOM `FF FE`.
        // Wire unsynchronisation turns `FF FE FF 00` into `FF 00 FE FF 00 00`.
        // Deunsynchronising twice would collapse `FF 00 00` -> `FF 00` -> `FF` and corrupt the title.
        let utf16_tit2 = id3_frame(4, b"TIT2", [0, 0x02], &[1, 0xff, 0xfe, 0xff, 0x00]);
        let chap_plain = id3_chap_body("ch1", 0, 1000, &utf16_tit2);
        let chap_wire = unsynchronise(&chap_plain);
        let chap_frame = id3_frame(4, b"CHAP", [0, 0x02], &chap_wire);

        // Tag-level unsynchronisation bit (0x80) set on the ID3v2.4 header.
        let mut mp3 = b"ID3\x04\x00\x80".to_vec();
        mp3.extend_from_slice(&encode_synchsafe(chap_frame.len() as u32));
        mp3.extend_from_slice(&chap_frame);
        mp3.extend_from_slice(&[0xff, 0xfb, 0x90, 0]);

        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&mp3).unwrap();
        let mut checked = MetadataInput::new(file).unwrap();
        let chapters = checked.take_id3_chapters();
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].title, "\u{00ff}");
        assert_eq!(chapters[0].start_seconds, 0.0);
        assert_eq!(chapters[0].end_seconds, Some(1.0));
    }
}

#[cfg(test)]
mod footer_tests {
    use super::*;
    #[test]
    fn metadata_ape_limit_also_applies_before_id3v1() {
        let mut bytes = vec![0xff, 0xfb, 0x90, 0];
        bytes.resize(64, 0);
        let mut footer = b"APETAGEX".to_vec();
        footer.extend(2000u32.to_le_bytes());
        footer.extend(u32::MAX.to_le_bytes());
        footer.extend(1u32.to_le_bytes());
        footer.resize(32, 0);
        bytes.extend(footer);
        let mut v1 = b"TAG".to_vec();
        v1.resize(128, 0);
        bytes.extend(v1);
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&bytes).unwrap();
        assert!(MetadataInput::new(file).is_err());
    }
}

#[cfg(test)]
mod format_compatibility_tests {
    use super::*;

    #[test]
    fn bounded_metadata_preserves_supported_format_tags_and_durations() {
        let Some(tools) = faststart::discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        for (extension, codec) in [
            ("mp3", "libmp3lame"),
            ("m4a", "aac"),
            ("m4b", "aac"),
            ("mp4", "aac"),
            ("aac", "aac"),
            ("flac", "flac"),
            ("ogg", "vorbis"),
            ("opus", "opus"),
            ("wav", "pcm_s16le"),
            ("aiff", "pcm_s16be"),
        ] {
            let path = root.path().join(format!("book.{extension}"));
            let generated = std::process::Command::new(&tools.ffmpeg)
                .args([
                    "-nostdin",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=1",
                    "-ac",
                    "2",
                    "-strict",
                    "experimental",
                    "-c:a",
                    codec,
                    "-metadata",
                    "title=A small tagged book",
                    "-metadata",
                    "artist=Known Author",
                ])
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                generated.status.success(),
                "{extension}: {}",
                String::from_utf8_lossy(&generated.stderr)
            );
            let baseline = lofty::read_from_path(&path).unwrap();
            let tag = baseline.primary_tag().or_else(|| baseline.first_tag());
            let expected_title = tag.and_then(|tag| tag.title().map(|title| title.into_owned()));
            let expected_author =
                tag.and_then(|tag| tag.artist().map(|artist| artist.into_owned()));
            let metadata = read_track_metadata(&path);
            assert_eq!(metadata.title, expected_title, "{extension} title");
            assert_eq!(metadata.author, expected_author, "{extension} author");
            assert_eq!(
                metadata.duration_seconds,
                Some(baseline.properties().duration().as_secs_f64())
                    .filter(|duration| *duration > 0.0),
                "{extension} duration"
            );
        }
    }
}

#[cfg(test)]
mod chapter_container_compatibility_tests {
    use super::*;
    #[test]
    fn bounded_metadata_keeps_real_m4b_chapter_tracks() {
        let Some(tools) = faststart::discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let metadata = root.path().join("chapters.ffmetadata");
        std::fs::write(&metadata, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=500\nEND=1000\ntitle=Two\n").unwrap();
        let path = root.path().join("book.m4b");
        let generated = std::process::Command::new(&tools.ffmpeg)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-f",
                "ffmetadata",
                "-i",
            ])
            .arg(&metadata)
            .args(["-map_metadata", "1", "-map_chapters", "1", "-c:a", "aac"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            generated.status.success(),
            "{}",
            String::from_utf8_lossy(&generated.stderr)
        );
        let parsed = read_track_metadata(&path);
        assert!(parsed.duration_seconds.is_some());
        assert_eq!(parsed.chapters.len(), 2);
        assert_eq!(parsed.chapters[0].title, "One");
        assert_eq!(parsed.chapters[1].title, "Two");
        assert_eq!(parsed.chapters[0].start_seconds, 0.0);
        assert_eq!(parsed.chapters[0].end_seconds, Some(0.5));
        assert_eq!(parsed.chapters[1].start_seconds, 0.5);
        assert_eq!(parsed.chapters[0].source, "mp4-chapter-track");
    }

    #[test]
    fn bounded_metadata_keeps_real_mp3_id3_chapters() {
        let Some(tools) = faststart::discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let metadata = root.path().join("chapters.ffmetadata");
        std::fs::write(&metadata, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\ntitle=Intro\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=500\nEND=1000\ntitle=Next\n").unwrap();
        let path = root.path().join("book.mp3");
        let generated = std::process::Command::new(&tools.ffmpeg)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-f",
                "ffmetadata",
                "-i",
            ])
            .arg(&metadata)
            .args([
                "-map_metadata",
                "1",
                "-map_chapters",
                "1",
                "-c:a",
                "libmp3lame",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            generated.status.success(),
            "{}",
            String::from_utf8_lossy(&generated.stderr)
        );
        let parsed = read_track_metadata(&path);
        assert_eq!(parsed.chapters.len(), 2);
        assert_eq!(parsed.chapters[0].title, "Intro");
        assert_eq!(parsed.chapters[1].title, "Next");
        assert_eq!(parsed.chapters[0].start_seconds, 0.0);
        assert_eq!(parsed.chapters[0].end_seconds, Some(0.5));
        assert_eq!(parsed.chapters[1].start_seconds, 0.5);
        assert_eq!(parsed.chapters[1].end_seconds, Some(1.0));
        assert_eq!(parsed.chapters[0].source, "id3-chap");
    }

    #[test]
    fn bounded_metadata_keeps_tags_beside_full_resolution_m4b_art() {
        let Some(tools) = faststart::discover_tools(None, None) else {
            eprintln!("skipping: ffmpeg is not installed");
            return;
        };
        let root = tempfile::tempdir().unwrap();
        // Noise barely compresses, so this PNG is about 12 MiB: past the old
        // 8 MiB tag budget, like a real 3000-pixel cover.
        let mut seed = 0x9e37_79b9_u32;
        let art = image::RgbImage::from_fn(2000, 2000, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [r, g, b, _] = seed.to_le_bytes();
            image::Rgb([r, g, b])
        });
        let cover = root.path().join("cover.png");
        art.save(&cover).unwrap();
        assert!(std::fs::metadata(&cover).unwrap().len() > 8 * 1024 * 1024);
        let metadata = root.path().join("chapters.ffmetadata");
        std::fs::write(&metadata, ";FFMETADATA1\ntitle=Large Art\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=500\nEND=1000\ntitle=Two\n").unwrap();
        let path = root.path().join("book.m4b");
        let generated = std::process::Command::new(&tools.ffmpeg)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-f",
                "ffmetadata",
                "-i",
            ])
            .arg(&metadata)
            .arg("-i")
            .arg(&cover)
            .args([
                "-map",
                "0:a",
                "-map",
                "2:v",
                "-map_metadata",
                "1",
                "-map_chapters",
                "1",
                "-c:a",
                "aac",
                "-c:v",
                "copy",
                "-disposition:v",
                "attached_pic",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            generated.status.success(),
            "{}",
            String::from_utf8_lossy(&generated.stderr)
        );
        let parsed = read_track_metadata(&path);
        assert_eq!(parsed.title.as_deref(), Some("Large Art"));
        assert_eq!(parsed.chapters.len(), 2);
        let cover = parsed.cover_art.expect("embedded cover");
        let root = ScanRoot::new(path.parent().unwrap()).unwrap();
        let stored = read_track_cover_art_in(&root, &path).unwrap();
        assert_eq!(cover.etag, stored.etag);
        assert_eq!(stored.mime_type, "image/png");
        assert_eq!(image::load_from_memory(&stored.data).unwrap().width(), 1600);
    }
}
