//! Browser streaming view of an AAC file: the same packets behind an index of
//! a few kilobytes. Each fragment carries its own packet sizes, so a player
//! downloads one only when it gets there, instead of the whole book's table
//! before the first sound. Built for bounded reads, never written to disk.
use crate::packet_audio::{PacketAudio, atom, atoms, child, u32_at};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};

/// About 12 seconds at 44.1 kHz: small enough to seek into over a slow link,
/// large enough that a 40-hour book is indexed in about 150 KB.
const FRAGMENT_PACKETS: usize = 512;
const MAX_FRAGMENTS: usize = u16::MAX as usize;
const MAX_TIMING_RUNS: usize = 65_536;

/// Packets from `sample` on last `delta` ticks each, starting at `time`.
struct Run {
    sample: usize,
    time: u64,
    delta: u32,
}

pub struct FragmentedAudio {
    header: Vec<u8>,
    pub length: u64,
    track: u32,
    packets: usize,
    runs: Vec<Run>,
    /// Where each fragment starts in the view.
    starts: Vec<u64>,
}

fn u64_at(b: &[u8], p: usize) -> Option<u64> {
    Some(u64::from_be_bytes(
        b.get(p..p.checked_add(8)?)?.try_into().ok()?,
    ))
}

fn full_atom(kind: &[u8], version: u8, flags: u32, fields: &[&[u8]]) -> Option<Vec<u8>> {
    let mut body = ((u32::from(version) << 24) | flags).to_be_bytes().to_vec();
    body.extend(fields.iter().copied().flatten());
    atom(kind, &body)
}

/// Every packet's start time, as runs of equal durations.
fn timing_runs(stts: &[u8], packets: usize) -> Option<(Vec<Run>, u64)> {
    let entries = u32_at(stts, 12)? as usize;
    if u32_at(stts, 8)? != 0
        || entries > MAX_TIMING_RUNS
        || stts.len() != 16usize.checked_add(entries.checked_mul(8)?)?
    {
        return None;
    }
    let mut runs = Vec::with_capacity(entries);
    let (mut sample, mut time) = (0usize, 0u64);
    for entry in 0..entries {
        let count = u32_at(stts, 16 + entry * 8)?;
        let delta = u32_at(stts, 20 + entry * 8)?;
        if count == 0 || delta == 0 {
            return None;
        }
        runs.push(Run {
            sample,
            time,
            delta,
        });
        sample = sample.checked_add(count as usize)?;
        time = time.checked_add(u64::from(count).checked_mul(u64::from(delta))?)?;
    }
    (sample == packets).then_some((runs, time))
}

/// Media time the presentation starts at. Fragmented playback honours one
/// ordinary edit; anything else keeps the plain stream.
fn encoder_delay(track: &[u8]) -> Option<u64> {
    let edits: Vec<_> = atoms(track.get(8..)?)?
        .into_iter()
        .filter(|(kind, _)| *kind == b"edts")
        .collect();
    if edits.is_empty() {
        return Some(0);
    }
    if edits.len() != 1 {
        return None;
    }
    let list = child(edits[0].1, b"elst")?;
    if u32_at(list, 12)? != 1 {
        return None;
    }
    let (time, rate) = match u32_at(list, 8)? {
        0 => (u64::from(u32_at(list, 20)?), u32_at(list, 24)?),
        0x0100_0000 => (u64_at(list, 24)?, u32_at(list, 32)?),
        _ => return None,
    };
    // An empty edit is stored as -1, far past this bound in either width.
    (rate == 0x0001_0000 && time < 1 << 31).then_some(time)
}

/// The packet view's `moov` with its sample tables emptied: they move into the
/// fragments.
fn empty_tables(b: &[u8]) -> Option<Vec<u8>> {
    let kind = b.get(4..8)?;
    match kind {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => {
            let mut body = Vec::new();
            for (_, child) in atoms(b.get(8..)?)? {
                body.extend_from_slice(&empty_tables(child)?);
            }
            atom(kind, &body)
        }
        b"stts" | b"stsc" => full_atom(kind, 0, 0, &[&[0; 4]]),
        b"stsz" => full_atom(kind, 0, 0, &[&[0; 8]]),
        b"stco" | b"co64" => full_atom(b"stco", 0, 0, &[&[0; 4]]),
        b"sgpd" | b"sbgp" | b"sdtp" | b"subs" | b"saiz" => Some(Vec::new()),
        _ => Some(b.to_vec()),
    }
}

impl FragmentedAudio {
    pub fn new(audio: &PacketAudio) -> Option<Self> {
        // The packet header is `ftyp`, `moov` and a 16-byte `mdat` heading.
        let boxes = atoms(audio.header.get(..audio.header.len().checked_sub(16)?)?)?;
        let [(b"ftyp", file_type), (b"moov", movie)] = boxes.as_slice() else {
            return None;
        };
        let trak = child(movie, b"trak")?;
        let tkhd = child(trak, b"tkhd")?;
        let mdia = child(trak, b"mdia")?;
        let mdhd = child(mdia, b"mdhd")?;
        let wide = |b: &[u8]| Some(usize::from(*b.get(8)? == 1) * 8);
        let track = u32_at(tkhd, 20 + wide(tkhd)?)?;
        let timescale = u32_at(mdhd, 20 + wide(mdhd)?)?;
        let stbl = child(child(mdia, b"minf")?, b"stbl")?;
        let packets = audio.sizes.len();
        let (runs, total) = timing_runs(child(stbl, b"stts")?, packets)?;
        let delay = encoder_delay(trak)?;
        let fragments = packets.div_ceil(FRAGMENT_PACKETS);
        if track == 0 || timescale == 0 || fragments > MAX_FRAGMENTS || delay >= total {
            return None;
        }

        let mut header = file_type.to_vec();
        let mut body = empty_tables(movie)?.split_off(8);
        let defaults = full_atom(
            b"trex",
            0,
            0,
            &[
                &track.to_be_bytes(),
                &1u32.to_be_bytes(),
                &[0; 8],
                // Every AAC packet can be decoded from.
                &0x0200_0000u32.to_be_bytes(),
            ],
        )?;
        body.extend_from_slice(&atom(b"mvex", &defaults)?);
        header.extend_from_slice(&atom(b"moov", &body)?);

        let mut view = Self {
            header,
            length: 0,
            track,
            packets,
            runs,
            starts: Vec::with_capacity(fragments),
        };
        let mut index = Vec::with_capacity(fragments * 12);
        let mut offset = 0u64;
        for fragment in 0..fragments {
            let (first, end) = view.span(fragment);
            let size = view.fragment_header(audio, fragment)?.len() as u64
                + audio.sizes[first..end]
                    .iter()
                    .map(|n| u64::from(*n))
                    .sum::<u64>();
            // Presentation time, so the index adds up to the playable length.
            let shown = |sample| view.time(sample, total).saturating_sub(delay);
            let duration = u32::try_from(shown(end) - shown(first)).ok()?;
            index.extend_from_slice(&u32::try_from(size).ok()?.to_be_bytes());
            index.extend_from_slice(&duration.to_be_bytes());
            index.extend_from_slice(&0x9000_0000u32.to_be_bytes());
            view.starts.push(offset);
            offset = offset.checked_add(size)?;
        }
        view.header.extend_from_slice(&full_atom(
            b"sidx",
            1,
            0,
            &[
                &track.to_be_bytes(),
                &timescale.to_be_bytes(),
                &[0; 16],
                &(fragments as u32).to_be_bytes(),
                &index,
            ],
        )?);
        let base = view.header.len() as u64;
        view.starts.iter_mut().for_each(|start| *start += base);
        view.length = base.checked_add(offset)?;
        Some(view)
    }

    fn span(&self, fragment: usize) -> (usize, usize) {
        let first = fragment * FRAGMENT_PACKETS;
        (first, (first + FRAGMENT_PACKETS).min(self.packets))
    }

    fn run(&self, sample: usize) -> &Run {
        &self.runs[self.runs.partition_point(|run| run.sample <= sample) - 1]
    }

    fn time(&self, sample: usize, total: u64) -> u64 {
        if sample == self.packets {
            return total;
        }
        let run = self.run(sample);
        run.time + (sample - run.sample) as u64 * u64::from(run.delta)
    }

    fn fragment_header(&self, audio: &PacketAudio, fragment: usize) -> Option<Vec<u8>> {
        let (first, end) = self.span(fragment);
        let run = self.run(first);
        let uniform = std::ptr::eq(run, self.run(end - 1));
        let mut table = Vec::with_capacity((end - first) * 8);
        let sizes = &audio.sizes[first..end];
        for (sample, size) in (first..).zip(sizes) {
            if !uniform {
                table.extend_from_slice(&self.run(sample).delta.to_be_bytes());
            }
            table.extend_from_slice(&u32::from(*size).to_be_bytes());
        }
        let payload: u32 = sizes.iter().map(|n| u32::from(*n)).sum();
        let sequence = full_atom(b"mfhd", 0, 0, &[&(fragment as u32 + 1).to_be_bytes()])?;
        // Offsets count from this `moof`; the packet duration is the default.
        let track = full_atom(
            b"tfhd",
            0,
            0x02_0008,
            &[&self.track.to_be_bytes(), &run.delta.to_be_bytes()],
        )?;
        let time = full_atom(b"tfdt", 1, 0, &[&self.time(first, 0).to_be_bytes()])?;
        // `moof` and `traf` headings, then `trun`'s fixed 20 bytes and table.
        let size = 16 + sequence.len() + track.len() + time.len() + 20 + table.len();
        let packets = full_atom(
            b"trun",
            0,
            if uniform { 0x201 } else { 0x301 },
            &[
                &((end - first) as u32).to_be_bytes(),
                &(size as u32 + 8).to_be_bytes(),
                &table,
            ],
        )?;
        let traf = atom(b"traf", &[track, time, packets].concat())?;
        let mut bytes = atom(b"moof", &[sequence, traf].concat())?;
        bytes.extend_from_slice(&(payload + 8).to_be_bytes());
        bytes.extend_from_slice(b"mdat");
        Some(bytes)
    }

    /// `count` bytes of the view from `offset`.
    pub fn read(
        &self,
        audio: &PacketAudio,
        file: &mut File,
        offset: u64,
        count: usize,
    ) -> Result<Vec<u8>> {
        let invalid = || Error::new(ErrorKind::InvalidInput, "Invalid fragmented audio range");
        let end = offset
            .checked_add(count as u64)
            .filter(|end| *end <= self.length)
            .ok_or_else(invalid)?;
        let mut output = Vec::with_capacity(count);
        let mut cursor = offset;
        if cursor < self.header.len() as u64 {
            let stop = end.min(self.header.len() as u64) as usize;
            output.extend_from_slice(&self.header[cursor as usize..stop]);
            cursor = stop as u64;
        }
        while cursor < end {
            let fragment = self.starts.partition_point(|start| *start <= cursor) - 1;
            let heading = self.fragment_header(audio, fragment).ok_or_else(invalid)?;
            let mut skip = (cursor - self.starts[fragment]) as usize;
            let mut wanted = (end - cursor) as usize;
            if skip < heading.len() {
                let n = wanted.min(heading.len() - skip);
                output.extend_from_slice(&heading[skip..skip + n]);
                skip = heading.len();
                wanted -= n;
            }
            skip -= heading.len();
            let (first, last) = self.span(fragment);
            for (position, size) in audio.extents(first, last) {
                if wanted == 0 {
                    break;
                }
                if skip >= size {
                    skip -= size;
                    continue;
                }
                let n = wanted.min(size - skip);
                file.seek(SeekFrom::Start(position + skip as u64))?;
                let written = output.len();
                output.resize(written + n, 0);
                file.read_exact(&mut output[written..])?;
                wanted -= n;
                skip = 0;
            }
            cursor = offset + output.len() as u64;
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet_audio::{fixture, fixture_of};

    fn open(bytes: &[u8]) -> (File, PacketAudio) {
        let mut file = tempfile::tempfile().unwrap();
        std::io::Write::write_all(&mut file, bytes).unwrap();
        let audio = PacketAudio::open(&mut file).unwrap();
        (file, audio)
    }

    fn packets(count: usize) -> Vec<Vec<u8>> {
        (0..count)
            .map(|i| (0..1 + i * 7 % 23).map(|b| (i * 31 + b) as u8).collect())
            .collect()
    }

    fn whole(view: &FragmentedAudio, audio: &PacketAudio, file: &mut File) -> Vec<u8> {
        view.read(audio, file, 0, view.length as usize).unwrap()
    }

    /// Walks the view as a player would and returns (start, duration, packet).
    fn demux(view: &[u8]) -> Vec<(u64, u32, Vec<u8>)> {
        let boxes = atoms(view).unwrap();
        let start_of = |b: &[u8]| b.as_ptr() as usize - view.as_ptr() as usize;
        let kinds: Vec<_> = boxes.iter().take(3).map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [&b"ftyp"[..], b"moov", b"sidx"]);
        let index = boxes[2].1;
        let mut indexed = start_of(index) + index.len();
        let mut result = Vec::new();
        for (i, pair) in boxes[3..].chunks(2).enumerate() {
            let (moof, mdat) = (pair[0].1, pair[1].1);
            assert_eq!((pair[0].0, pair[1].0), (&b"moof"[..], &b"mdat"[..]));
            assert_eq!(start_of(moof), indexed);
            indexed += u32_at(index, 40 + i * 12).unwrap() as usize;
            assert_eq!(indexed, start_of(mdat) + mdat.len());
            assert_eq!(
                u32_at(child(moof, b"mfhd").unwrap(), 12),
                Some(i as u32 + 1)
            );
            let traf = child(moof, b"traf").unwrap();
            let default = u32_at(child(traf, b"tfhd").unwrap(), 16).unwrap();
            let mut time = u64_at(child(traf, b"tfdt").unwrap(), 12).unwrap();
            let trun = child(traf, b"trun").unwrap();
            let timed = u32_at(trun, 8).unwrap() & 0x100 != 0;
            let mut data = start_of(moof) + u32_at(trun, 16).unwrap() as usize;
            assert_eq!(data, start_of(mdat) + 8);
            let mut p = 20;
            let mut next = || {
                p += 4;
                u32_at(trun, p - 4).unwrap()
            };
            for _ in 0..u32_at(trun, 12).unwrap() {
                let duration = if timed { next() } else { default };
                let size = next() as usize;
                result.push((time, duration, view[data..data + size].to_vec()));
                time += u64::from(duration);
                data += size;
            }
            assert_eq!(data, indexed);
        }
        assert_eq!(indexed, view.len());
        result
    }

    #[test]
    fn every_packet_keeps_its_bytes_and_time() {
        for (count, timing) in [
            (4, vec![(4, 1024)]),
            (512, vec![(512, 1024)]),
            (1301, vec![(1300, 1024), (1, 500)]),
            (1301, vec![(700, 1024), (1, 77), (600, 1024)]),
        ] {
            let source = packets(count);
            let (mut file, audio) = open(&fixture_of(&source, &timing, &[1024]));
            let view = FragmentedAudio::new(&audio).unwrap();
            let bytes = whole(&view, &audio, &mut file);
            let mut time = 0;
            let mut expected = Vec::new();
            for duration in timing.iter().flat_map(|(n, d)| vec![*d; *n as usize]) {
                expected.push((time, duration, source[expected.len()].clone()));
                time += u64::from(duration);
            }
            assert_eq!(demux(&bytes), expected);
        }
    }

    #[test]
    fn any_range_matches_the_whole_view() {
        let (mut file, audio) = open(&fixture_of(&packets(1100), &[(1100, 1024)], &[]));
        let view = FragmentedAudio::new(&audio).unwrap();
        let full = whole(&view, &audio, &mut file);
        for start in (0..full.len()).step_by(37) {
            for count in [0, 1, 61, 9000] {
                let count = count.min(full.len() - start);
                assert_eq!(
                    view.read(&audio, &mut file, start as u64, count).unwrap(),
                    full[start..start + count]
                );
            }
        }
        assert!(view.read(&audio, &mut file, view.length, 1).is_err());
        assert!(view.read(&audio, &mut file, u64::MAX, 2).is_err());
    }

    #[test]
    fn the_index_adds_up_to_the_playable_length() {
        let (_, audio) = open(&fixture_of(&packets(1301), &[(1301, 1024)], &[1024]));
        let view = FragmentedAudio::new(&audio).unwrap();
        let boxes = atoms(&view.header).unwrap();
        let index = boxes[2].1;
        let fragments = u32_at(index, 36).unwrap() as usize;
        let total: u32 = (0..fragments)
            .map(|i| u32_at(index, 44 + i * 12).unwrap())
            .sum();
        assert_eq!((fragments, total), (3, 1300 * 1024));
    }

    #[test]
    fn timing_a_fragment_cannot_carry_keeps_the_ordinary_stream() {
        let source = packets(4);
        assert!(FragmentedAudio::new(&open(&fixture()).1).is_some());
        for (timing, edits) in [
            (vec![(3, 1024)], vec![]),
            (vec![(4, 0)], vec![]),
            (vec![(4, 1024)], vec![-1]),
            (vec![(4, 1024)], vec![0, 1024]),
            (vec![(4, 1024)], vec![4096]),
        ] {
            let (_, audio) = open(&fixture_of(&source, &timing, &edits));
            assert!(
                FragmentedAudio::new(&audio).is_none(),
                "{timing:?} {edits:?}"
            );
        }
    }
}
