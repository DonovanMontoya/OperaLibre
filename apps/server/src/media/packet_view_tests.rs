//! The packet view against generated files. `expected` reads each file with
//! its own small parser, so a view that disagrees with what any MP4 player
//! would find in the stored file fails here.
use super::packet_audio::{PacketAudio, fixture};
use crate::unit_tests::property_tests::property_config;
use proptest::prelude::*;
use std::io::Write as _;

const HEADER_LIMIT: usize = 65_536;
const CONTAINERS: [&[u8]; 8] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"udta", b"meta", b"ilst",
];
/// The placeholder the reader looks for in a finished header.
const CHUNK_TABLE: &[u8] = b"\0\0\0\x18co64\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0";

fn boxed(kind: &[u8], body: &[u8], long: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    if long {
        bytes.extend(1u32.to_be_bytes());
        bytes.extend(kind);
        bytes.extend((body.len() as u64 + 16).to_be_bytes());
    } else {
        bytes.extend((body.len() as u32 + 8).to_be_bytes());
        bytes.extend(kind);
    }
    bytes.extend(body);
    bytes
}

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Where a box, its contents and the next box start.
struct Found<'a> {
    kind: &'a [u8],
    start: usize,
    body: usize,
    end: usize,
}

fn boxes(bytes: &[u8]) -> Option<Vec<Found<'_>>> {
    let (mut found, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let kind = bytes.get(at + 4..at + 8)?;
        let (heading, size) = match number(bytes, at)? {
            0 => (8, bytes.len() - at),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(
                    bytes.get(at + 8..at + 16)?.try_into().ok()?,
                ))
                .ok()?,
            ),
            size => (8, size),
        };
        let end = at.checked_add(size)?;
        if size < heading || end > bytes.len() {
            return None;
        }
        found.push(Found {
            kind,
            start: at,
            body: at + heading,
            end,
        });
        at = end;
    }
    Some(found)
}

fn find<'a>(bytes: &'a [u8], path: &[&[u8]]) -> Option<&'a [u8]> {
    let Some((first, rest)) = path.split_first() else {
        return Some(bytes);
    };
    let found = boxes(bytes)?.into_iter().find(|b| b.kind == *first)?;
    find(&bytes[found.body..found.end], rest)
}

/// `moov` as the view should carry it: constant-size packets in one chunk.
fn compact(kind: &[u8], body: &[u8], padding: bool) -> Option<Vec<u8>> {
    if !CONTAINERS.contains(&kind) {
        return Some(boxed(kind, body, false));
    }
    let lead = if kind == b"meta" { 4 } else { 0 };
    let mut output = body.get(..lead)?.to_vec();
    let body = &body[lead..];
    for Found {
        kind,
        body: start,
        end,
        ..
    } in boxes(body)?
    {
        output.extend(match kind {
            b"free" | b"skip" if !padding => Vec::new(),
            b"stsz" => boxed(kind, &[0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 4], false),
            b"stsc" => boxed(
                kind,
                &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 1],
                false,
            ),
            b"stco" => CHUNK_TABLE.to_vec(),
            _ => compact(kind, &body[start..end], padding)?,
        });
    }
    Some(boxed(kind, &output, false))
}

/// The header and packets a correct view of the fixture's four packets has.
fn expected(file: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let kind = &file[..find(file, &[b"ftyp"])?.len() + 8];
    let movie = find(file, &[b"moov"])?;
    let table = [b"trak", b"mdia", b"minf", b"stbl"].map(|k| k.as_slice());
    let tables = find(movie, &table)?;
    let [sizes, chunks] = [b"stsz", b"stco"].map(|k| find(tables, &[k.as_slice()]));
    let (sizes, chunks) = (sizes?, chunks?);
    let mut packets = Vec::new();
    for chunk in 0..2 {
        let mut at = number(chunks, 8 + chunk * 4)?;
        for packet in chunk * 2..chunk * 2 + 2 {
            let size = number(sizes, 12 + packet * 4)?;
            packets.extend(file.get(at..at + size)?);
            packets.resize((packet + 1) * 5, 0);
            at += size;
        }
    }
    let mut header = Vec::new();
    for padding in [true, false] {
        header = [kind, &compact(b"moov", movie, padding)?].concat();
        header.extend([0, 0, 0, 1]);
        header.extend(b"mdat");
        header.extend((packets.len() as u64 + 16).to_be_bytes());
        if header.len() <= HEADER_LIMIT {
            break;
        }
    }
    let tables: Vec<_> = header
        .windows(CHUNK_TABLE.len())
        .enumerate()
        .filter_map(|(at, bytes)| (bytes == CHUNK_TABLE).then_some(at))
        .collect();
    // Padding that imitates the table leaves no safe answer.
    let ([table], true) = (tables.as_slice(), header.len() <= HEADER_LIMIT) else {
        return None;
    };
    let start = (header.len() as u64).to_be_bytes();
    header[table + 16..table + 24].copy_from_slice(&start);
    Some((header, packets))
}

/// What the reader serves, read in windows that straddle every boundary.
fn served(bytes: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    let audio = PacketAudio::open(&mut file)?;
    let mut whole = Vec::new();
    while (whole.len() as u64) < audio.length {
        let count = (audio.length - whole.len() as u64).min(60_001) as usize;
        whole.extend(audio.read(&mut file, whole.len() as u64, count).unwrap());
    }
    let packets = whole.split_off(audio.header.len());
    assert_eq!(whole, audio.header);
    Some((whole, packets))
}

#[derive(Clone, Debug)]
struct Padding {
    container: usize,
    position: usize,
    kind: &'static [u8],
    body: Vec<u8>,
    long: bool,
}

fn padding(long: impl Strategy<Value = bool>) -> impl Strategy<Value = Padding> {
    let size = prop_oneof![
        3 => 0..64usize,
        2 => 1_000..20_000usize,
        2 => 64_000..66_000usize,
        1 => 200_000..700_000usize,
    ];
    let body = (
        size,
        prop_oneof![9 => Just(None), 1 => Just(Some(()))],
        any::<u8>(),
    )
        .prop_map(|(size, imitates, fill)| match imitates {
            Some(()) => CHUNK_TABLE.repeat(1 + size / 500),
            None => vec![fill; size],
        });
    (
        0..9usize,
        0..6usize,
        prop_oneof![Just(&b"free"[..]), Just(&b"skip"[..])],
        body,
        long,
    )
        .prop_map(|(container, position, kind, body, long)| Padding {
            container,
            position,
            kind,
            body,
            long,
        })
}

/// Copy `bytes`, adding each padding box to the container it names: 0 to 7 in
/// `CONTAINERS`, 8 the file itself, where nothing may come before `ftyp`.
fn insert(bytes: &[u8], container: usize, paddings: &[Padding]) -> Vec<u8> {
    let children = boxes(bytes).unwrap();
    let mut output = Vec::new();
    for slot in 0..=children.len() {
        for item in paddings.iter().filter(|p| p.container == container) {
            let first = usize::from(container == 8);
            if first + item.position % (children.len() + 1 - first) == slot {
                output.extend(boxed(item.kind, &item.body, item.long));
            }
        }
        let Some(Found {
            kind,
            start,
            body,
            end,
        }) = children.get(slot)
        else {
            break;
        };
        match CONTAINERS.iter().position(|k| k == kind) {
            Some(inner) => {
                let lead = if *kind == b"meta" { 4 } else { 0 };
                let mut inside = bytes[*body..body + lead].to_vec();
                inside.extend(insert(&bytes[body + lead..*end], inner, paddings));
                output.extend(boxed(kind, &inside, false));
            }
            None => output.extend(&bytes[*start..*end]),
        }
    }
    output
}

/// The fixture with tags, padded, and its chunk offsets put right.
fn padded(paddings: &[Padding], long_media: bool, index_last: bool) -> Vec<u8> {
    let plain = fixture();
    let mut file = Vec::new();
    for Found {
        kind,
        start,
        body,
        end,
    } in boxes(&plain).unwrap()
    {
        if kind == b"moov" {
            let name = boxed(
                b"\xa9nam",
                &boxed(b"data", b"\0\0\0\x01\0\0\0\0Title", false),
                false,
            );
            let tags = [&[0; 4][..], &boxed(b"ilst", &name, false)].concat();
            let chapters = boxed(b"chpl", b"\x01\0\0\0\0\0\0\0\0", false);
            let user = [boxed(b"meta", &tags, false), chapters].concat();
            let movie = [&plain[body..end], &boxed(b"udta", &user, false)].concat();
            file.extend(boxed(kind, &movie, false));
        } else if kind == b"mdat" {
            file.extend(boxed(kind, &plain[body..end], long_media));
        } else {
            file.extend(&plain[start..end]);
        }
    }
    if index_last {
        let index = find(&file, &[b"ftyp"]).unwrap().len() + 8;
        let media = find(&file, &[b"moov"]).unwrap().len() + 8;
        file[index..].rotate_left(media);
    }
    let mut file = insert(&file, 8, paddings);
    let media = find(&file, &[b"mdat"]).unwrap().as_ptr() as usize - file.as_ptr() as usize;
    let path = [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stco"].map(|k| k.as_slice());
    let table = find(&file, &path).unwrap().as_ptr() as usize - file.as_ptr() as usize;
    file[table + 8..table + 12].copy_from_slice(&(media as u32).to_be_bytes());
    file[table + 12..table + 16].copy_from_slice(&(media as u32 + 9).to_be_bytes());
    file
}

proptest! {
    #![proptest_config(property_config())]

    #[test]
    fn padding_anywhere_leaves_packets_and_tags_as_stored(
        paddings in prop::collection::vec(padding(Just(false)), 0..6),
        long_media: bool,
        index_last: bool,
    ) {
        let imitates = paddings.iter().any(|p| p.body.starts_with(CHUNK_TABLE));
        let file = padded(&paddings, long_media, index_last);
        let view = served(&file);
        prop_assert!(view.is_some() || imitates, "an ordinary padded file was refused");
        prop_assert!(view == expected(&file), "the view differs from the stored file");
        if let Some((header, packets)) = view {
            prop_assert_eq!(packets, b"ab\0\0\0cde\0\0fghi\0jklmn");
            // A header that always fitted still has every byte it had.
            let inside: usize = paddings.iter().filter(|p| p.container < 8).map(|p| p.body.len() + 8).sum();
            let bare = served(&padded(&[], false, false)).unwrap().0;
            prop_assert_eq!(header.len(), bare.len() + if bare.len() + inside <= HEADER_LIMIT { inside } else { 0 });
        }
    }

    #[test]
    fn long_boxes_are_followed_at_the_top_and_refused_inside(
        paddings in prop::collection::vec(padding(any::<bool>()), 1..6),
        long_media: bool,
        index_last: bool,
    ) {
        let file = padded(&paddings, long_media, index_last);
        let view = served(&file);
        if paddings.iter().any(|p| p.long && p.container < 8) {
            prop_assert!(view.is_none());
        } else {
            prop_assert!(view == expected(&file));
        }
    }

    #[test]
    fn a_wrong_size_or_a_cut_file_is_refused_or_read_as_any_player_would(
        paddings in prop::collection::vec(padding(any::<bool>()), 1..5),
        long_media: bool,
        index_last: bool,
        target in any::<prop::sample::Index>(),
        lie in prop_oneof![
            (-64i64..64).prop_map(Ok),
            prop_oneof![0..16u32, any::<u32>()].prop_map(Err),
        ],
        cut in any::<prop::sample::Index>(),
    ) {
        let file = padded(&paddings, long_media, index_last);
        prop_assert!(served(&file[..cut.index(file.len())]).is_none(), "a cut file was accepted");
        // Every box heading in the file, found by its kind.
        let kinds = [&b"free"[..], b"skip", b"moov", b"trak", b"stbl", b"stsz", b"stco", b"udta", b"meta", b"ilst", b"mdat"];
        let mut headings = Vec::new();
        for at in 0..file.len() - 8 {
            if kinds.contains(&&file[at + 4..at + 8]) {
                headings.push(at);
            }
        }
        let at = *target.get(&headings);
        let honest = number(&file, at).unwrap() as u32;
        let size = lie.map_or_else(|size| size, |delta| (i64::from(honest) + delta) as u32);
        let mut lying = file.clone();
        lying[at..at + 4].copy_from_slice(&size.to_be_bytes());
        if let Some(view) = served(&lying) {
            prop_assert!(Some(view) == expected(&lying), "a misread file was served");
        }
    }
}
