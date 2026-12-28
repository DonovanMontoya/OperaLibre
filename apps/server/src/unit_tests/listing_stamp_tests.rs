//! A scan keeps the catalogue's stamp when it finds what is already
//! published, and the listing's tag is built from that stamp. So any change a
//! client can see has to count as a difference.
use super::property_tests::property_config;
use super::*;
use crate::sync_report::{Grade, SyncQuality};
use proptest::prelude::*;
// Named so it wins over the router's `any` from the crate-wide imports.
use proptest::prelude::any;

type Edits<'a> = Vec<Box<dyn FnMut() + 'a>>;

fn change(text: &mut Option<String>) {
    text.get_or_insert_default().push('~');
}

/// One edit for every value in a book. The patterns below have no `..`, so a
/// new field does not compile until it is listed here too.
fn edits(book: &mut Book) -> Edits<'_> {
    fn chapter(chapter: &mut Chapter) -> Edits<'_> {
        let Chapter {
            id,
            title,
            track_id,
            track_index,
            start_seconds,
            end_seconds,
            source,
        } = chapter;
        vec![
            Box::new(|| id.push('~')),
            Box::new(|| title.push('~')),
            Box::new(|| track_id.push('~')),
            Box::new(|| *track_index += 1),
            Box::new(|| *start_seconds += 0.25),
            Box::new(|| *end_seconds = Some(end_seconds.unwrap_or(0.0) + 0.25)),
            Box::new(|| source.push('~')),
        ]
    }
    fn metadata(metadata: &mut MetadataSummary) -> Edits<'_> {
        let MetadataSummary {
            album,
            subtitle,
            publisher,
            published_date,
            description,
            language,
            series,
            series_position,
            genres,
            raw_fields,
        } = metadata;
        let [
            MetadataField {
                key,
                value,
                description: field_description,
            },
            ..,
        ] = raw_fields.as_mut_slice()
        else {
            panic!("the fixture has a raw field")
        };
        vec![
            Box::new(|| change(album)),
            Box::new(|| change(subtitle)),
            Box::new(|| change(publisher)),
            Box::new(|| change(published_date)),
            Box::new(|| change(description)),
            Box::new(|| change(language)),
            Box::new(|| change(series)),
            Box::new(|| change(series_position)),
            Box::new(|| genres.push("~".into())),
            Box::new(|| key.push('~')),
            Box::new(|| value.push('~')),
            Box::new(|| change(field_description)),
        ]
    }

    let Book {
        id,
        title,
        author,
        narrator,
        duration_seconds,
        track_count,
        cover_art_url,
        has_cover_override,
        cover_art_content_type,
        description,
        genres,
        tags,
        published_date,
        asin,
        added_at,
        reading_file,
        companions,
        sync_file,
        chapters,
        metadata: summary,
        tracks,
        progress,
        shared_progress,
        volume_gain,
        volume_gain_source,
        auto_volume,
        audio_analysis,
        audio_fingerprint,
    } = book;
    // Filled in per listener when a response is built, never by a scan.
    let _ = (progress, shared_progress, audio_analysis);
    let Some(ReadingFile {
        id: reading_id,
        file_name: reading_name,
        extension: reading_extension,
        content_type: reading_type,
        url: reading_url,
    }) = reading_file
    else {
        panic!("the fixture has a reading file")
    };
    let Some(SyncFile {
        readalong_export_url,
        outdated,
        file_name: sync_name,
        source: sync_source,
        url: sync_url,
        quality: Some(SyncQuality { grade, flagged }),
        report_current,
    }) = sync_file
    else {
        panic!("the fixture has a graded sync map")
    };
    let [first_companion, second_companion] = companions.as_mut_slice() else {
        panic!("the fixture has two companions")
    };
    let CompanionFile {
        id: companion_id,
        file_name: companion_name,
        extension: companion_extension,
        content_type: companion_type,
        url: companion_url,
        kind,
        size_bytes,
        page_count,
        image_count,
        text_characters,
        unreadable,
    } = first_companion;
    let [first_track, second_track] = tracks.as_mut_slice() else {
        panic!("the fixture has two tracks")
    };
    let Track {
        id: track_id,
        title: track_title,
        file_name: track_name,
        index,
        duration_seconds: track_seconds,
        stream_url,
        chapters: track_chapters,
        metadata: track_metadata,
    } = first_track;
    let mut edits: Edits<'_> = vec![
        Box::new(|| id.push('~')),
        Box::new(|| title.push('~')),
        Box::new(|| change(author)),
        Box::new(|| change(narrator)),
        Box::new(|| *duration_seconds = Some(duration_seconds.unwrap_or(0.0) + 0.25)),
        Box::new(|| *track_count += 1),
        Box::new(|| change(cover_art_url)),
        Box::new(|| *has_cover_override ^= true),
        Box::new(|| change(cover_art_content_type)),
        Box::new(|| change(description)),
        Box::new(|| genres.push("~".into())),
        Box::new(|| {
            tags.push(BookTag {
                name: "~".into(),
                position: None,
            })
        }),
        Box::new(|| change(published_date)),
        Box::new(|| change(asin)),
        Box::new(|| added_at.push('~')),
        Box::new(|| reading_id.push('~')),
        Box::new(|| reading_name.push('~')),
        Box::new(|| reading_extension.push('~')),
        Box::new(|| reading_type.push('~')),
        Box::new(|| reading_url.push('~')),
        Box::new(|| readalong_export_url.push('~')),
        Box::new(|| *outdated ^= true),
        Box::new(|| sync_name.push('~')),
        Box::new(|| sync_source.push('~')),
        Box::new(|| sync_url.push('~')),
        Box::new(|| {
            *grade = match grade {
                Grade::Good => Grade::Poor,
                Grade::Review | Grade::Poor | Grade::Failed => Grade::Good,
            }
        }),
        Box::new(|| *flagged += 1),
        Box::new(|| *report_current ^= true),
        Box::new(|| companion_id.push('~')),
        Box::new(|| companion_name.push('~')),
        Box::new(|| companion_extension.push('~')),
        Box::new(|| companion_type.push('~')),
        Box::new(|| companion_url.push('~')),
        Box::new(|| {
            *kind = match kind {
                CompanionKind::Book => CompanionKind::Supplement,
                CompanionKind::Supplement | CompanionKind::Image => CompanionKind::Book,
            }
        }),
        Box::new(|| *size_bytes += 1),
        Box::new(|| *page_count = Some(page_count.unwrap_or(0) + 1)),
        Box::new(|| *image_count = Some(image_count.unwrap_or(0) + 1)),
        Box::new(|| *text_characters = Some(text_characters.unwrap_or(0) + 1)),
        Box::new(|| *unreadable ^= true),
        Box::new(|| second_companion.id.push('~')),
        Box::new(|| track_id.push('~')),
        Box::new(|| track_title.push('~')),
        Box::new(|| track_name.push('~')),
        Box::new(|| *index += 1),
        Box::new(|| *track_seconds = Some(track_seconds.unwrap_or(0.0) + 0.25)),
        Box::new(|| stream_url.push('~')),
        Box::new(|| second_track.id.push('~')),
        Box::new(|| *volume_gain += 0.25),
        Box::new(|| {
            *volume_gain_source = match volume_gain_source {
                VolumeGainSource::Default => VolumeGainSource::Manual,
                VolumeGainSource::Manual | VolumeGainSource::Auto => VolumeGainSource::Default,
            }
        }),
        Box::new(|| *auto_volume ^= true),
        Box::new(|| audio_fingerprint.push('~')),
    ];
    edits.extend(metadata(summary));
    edits.extend(metadata(track_metadata));
    edits.extend(chapters.iter_mut().flat_map(chapter));
    edits.extend(track_chapters.iter_mut().flat_map(chapter));
    edits
}

fn full_book(number: usize) -> Book {
    let metadata = MetadataSummary {
        raw_fields: vec![MetadataField {
            key: "TXXX".into(),
            value: "value".into(),
            description: None,
        }],
        ..Default::default()
    };
    let chapters = vec![
        Chapter {
            id: "chapter".into(),
            title: "Chapter".into(),
            track_id: "track-0".into(),
            track_index: 0,
            start_seconds: 0.0,
            end_seconds: None,
            source: "embedded".into(),
        };
        2
    ];
    let companion = CompanionFile {
        id: "companion".into(),
        file_name: "Book.epub".into(),
        extension: "epub".into(),
        content_type: "application/epub+zip".into(),
        url: "/companion".into(),
        kind: CompanionKind::Book,
        size_bytes: 1,
        page_count: None,
        image_count: None,
        text_characters: None,
        unreadable: false,
    };
    let tracks = (0..2)
        .map(|index| Track {
            id: format!("track-{index}"),
            title: "Track".into(),
            file_name: "track.mp3".into(),
            index,
            duration_seconds: Some(60.0),
            stream_url: "/stream".into(),
            chapters: chapters.clone(),
            metadata: metadata.clone(),
        })
        .collect();
    Book {
        id: format!("book-{number}"),
        reading_file: Some(ReadingFile {
            id: "companion".into(),
            file_name: "Book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        }),
        companions: vec![companion; 2],
        sync_file: Some(SyncFile {
            readalong_export_url: "/readalong.epub".into(),
            outdated: false,
            file_name: "book.sync.json".into(),
            source: "sidecar".into(),
            url: "/sync".into(),
            quality: Some(SyncQuality {
                grade: Grade::Good,
                flagged: 0,
            }),
            report_current: true,
        }),
        chapters,
        metadata,
        ..book_with_tracks(Some(120.0), tracks)
    }
}

/// Everything a response can take from the catalogue: the serialized books in
/// order, and the fingerprint that picks progress and loudness rows.
fn visible(books: &[Book]) -> String {
    let fingerprints: Vec<_> = books.iter().map(|book| &book.audio_fingerprint).collect();
    serde_json::to_string(&(books, fingerprints)).unwrap()
}

#[test]
fn every_value_in_a_book_moves_the_catalogue_stamp() {
    let published = vec![full_book(0)];
    let count = edits(&mut full_book(0)).len();
    for edit in 0..count {
        let mut catalogue = Versioned::new(published.clone());
        let before = catalogue.stamp();
        let mut scanned = published.clone();
        edits(&mut scanned[0])[edit]();
        catalogue.replace_if_changed(scanned);
        assert_ne!(catalogue.stamp(), before, "edit {edit} went unnoticed");
    }
}

proptest! {
    #![proptest_config(property_config())]

    #[test]
    fn a_visible_change_always_moves_the_catalogue_stamp(
        count in 1usize..5,
        steps in prop::collection::vec((0usize..4, any::<prop::sample::Index>(), any::<prop::sample::Index>()), 0..4),
    ) {
        let published: Vec<Book> = (0..count).map(full_book).collect();
        let mut scanned = published.clone();
        for (step, book, edit) in steps {
            if scanned.is_empty() {
                break;
            }
            let at = book.index(scanned.len());
            match step {
                0 => { scanned.remove(at); }
                1 => scanned.insert(at, full_book(count)),
                2 => scanned.rotate_left(at),
                _ => {
                    let mut edits = edits(&mut scanned[at]);
                    let edit = edit.index(edits.len());
                    edits[edit]();
                }
            }
        }
        let mut catalogue = Versioned::new(published.clone());
        let before = catalogue.stamp();
        catalogue.replace_if_changed(published.clone());
        prop_assert_eq!(catalogue.stamp(), before, "an identical scan moved the stamp");
        catalogue.replace_if_changed(scanned.clone());
        if visible(&published) != visible(&scanned) {
            prop_assert_ne!(catalogue.stamp(), before);
        }
        prop_assert_eq!(visible(&catalogue), visible(&scanned));
    }
}
