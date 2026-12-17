use std::collections::HashMap;

use crate::models::{
    AudioAnalysis, AuthUser, Book, BookChapterNotes, BookProgress, BookTag, Chapter, ChapterNote,
    Clip, ClipList, CompanionFile, FinishEvent, FinishFeed, MetadataSummary, ProfileRecentBook,
    ProfileStats, ReadingFile, SharedProgress, StreakDay, SyncFile, SyncQuality, Track,
};

pub fn demo_user() -> AuthUser {
    AuthUser {
        id: "demo-reader".into(),
        username: "clara".into(),
        is_admin: true,
        is_owner: true,
        share_progress: Some(true),
        announce_finishes: Some(true),
        notify_finishes: Some(true),
        avatar: Some("owl".into()),
        created_at: "2025-09-14T18:00:00Z".into(),
    }
}

fn make_chapters(book_id: &str, specs: &[(&str, f64, f64)]) -> Vec<Chapter> {
    specs
        .iter()
        .enumerate()
        .map(|(i, (title, start, end))| Chapter {
            id: format!("{book_id}-ch-{i}"),
            title: (*title).to_owned(),
            track_id: format!("{book_id}-t0"),
            track_index: 0,
            start_seconds: *start,
            end_seconds: Some(*end),
            source: "embedded".into(),
        })
        .collect()
}

fn make_track(book_id: &str, title: &str, dur: f64, chapters: Vec<Chapter>) -> Vec<Track> {
    vec![Track {
        id: format!("{book_id}-t0"),
        title: title.to_owned(),
        file_name: format!("{book_id}.m4b"),
        index: 0,
        duration_seconds: Some(dur),
        stream_url: String::new(),
        download_url: None,
        chapters,
        metadata: MetadataSummary::default(),
    }]
}

pub fn demo_books() -> Vec<Book> {
    let b1_chapters = make_chapters(
        "piranesi",
        &[
            ("Part One: The Albatross", 0.0, 2140.0),
            (
                "Entry for the Seventh Day of the Fifth Month",
                2140.0,
                4420.0,
            ),
            ("The Tides of the Vestibules", 4420.0, 7180.0),
            ("The Other and the Sixteenth Person", 7180.0, 10240.0),
            ("Part Two: The Prophet", 10240.0, 13960.0),
            ("The Journals in the Flooded Hall", 13960.0, 17420.0),
            ("Part Three: The Drowned Statues", 17420.0, 21680.0),
            ("Part Four: The House Remembers", 21680.0, 25320.0),
        ],
    );
    let b2_chapters = make_chapters(
        "left-hand",
        &[
            ("I. A Parade in Erhenrang", 0.0, 3210.0),
            ("II. The Place Inside the Blizzard", 3210.0, 6840.0),
            ("III. The Mad King", 6840.0, 10120.0),
            ("IV. The Nineteenth Day", 10120.0, 14200.0),
            ("V. The Domestication of Hunch", 14200.0, 18940.0),
            ("VI. One Way into Orgoreyn", 18940.0, 23800.0),
            ("VII. On the Ice", 23800.0, 31400.0),
            ("VIII. A Fool's Errand", 31400.0, 37620.0),
        ],
    );
    let b3_chapters = make_chapters(
        "shadow-torturer",
        &[
            ("Chapter 1: Resurrection and Death", 0.0, 2560.0),
            ("Chapter 2: The Citadel Gate", 2560.0, 5600.0),
            ("Chapter 3: The Atrium of Time", 5600.0, 9120.0),
            ("Chapter 4: Triskele", 9120.0, 12900.0),
            ("Chapter 5: The House Azure", 12900.0, 17800.0),
            ("Chapter 6: Dr. Talos's Play", 17800.0, 23400.0),
            ("Chapter 7: The Botanical Gardens", 23400.0, 31200.0),
            ("Chapter 8: Beyond the Great Gate", 31200.0, 41200.0),
        ],
    );
    let b4_chapters = make_chapters(
        "count-monte-cristo",
        &[
            ("I. Marseilles — The Arrival", 0.0, 4200.0),
            ("II. Father and Son", 4200.0, 8900.0),
            ("III. The Catalans", 8900.0, 14600.0),
            ("IV. The Château d'If", 14600.0, 24100.0),
            ("V. The Abbé Faria", 24100.0, 38400.0),
            ("VI. The Isle of Monte Cristo", 38400.0, 54000.0),
        ],
    );
    let b5_chapters = make_chapters(
        "earthsea",
        &[
            ("1. Warriors in the Mist", 0.0, 3420.0),
            ("2. The Shadow", 3420.0, 6910.0),
            ("3. The School for Wizards", 6910.0, 10840.0),
            ("4. The Loosing of the Shadow", 10840.0, 15120.0),
            ("5. The Dragon of Pendor", 15120.0, 19860.0),
            ("6. The Open Sea", 19860.0, 26400.0),
        ],
    );
    let b6_chapters = make_chapters(
        "invisible-cities",
        &[
            ("Cities & Memory · Diomira & Isidora", 0.0, 2400.0),
            ("Cities & Desire · Dorothea & Anastasia", 2400.0, 5100.0),
            ("Cities & Signs · Tamara & Zirma", 5100.0, 8200.0),
            ("Thin Cities · Isaura & Zenobia", 8200.0, 11400.0),
            ("Trading Cities · Euphemia & Chloe", 11400.0, 14900.0),
            ("Cities & Eyes · Valdrada & Zemrude", 14900.0, 18600.0),
        ],
    );
    let b7_chapters = make_chapters(
        "dispossessed",
        &[
            ("Chapter 1: Anarres — Urras", 0.0, 4120.0),
            ("Chapter 2: The Wall", 4120.0, 8900.0),
            ("Chapter 3: Abbenay", 8900.0, 14600.0),
            ("Chapter 4: Ieu Eun University", 14600.0, 21200.0),
            ("Chapter 5: The General Temporal Theory", 21200.0, 29400.0),
            ("Chapter 6: Return to the Dry World", 29400.0, 44800.0),
        ],
    );
    let b8_chapters = make_chapters(
        "claw-conciliator",
        &[
            ("Chapter 1: Saltus", 0.0, 3800.0),
            ("Chapter 2: The Cave of the Man-Apes", 3800.0, 8600.0),
            ("Chapter 3: Jonas", 8600.0, 14200.0),
            ("Chapter 4: House Absolute", 14200.0, 23100.0),
            ("Chapter 5: The Antechamber", 23100.0, 34900.0),
        ],
    );

    vec![
        Book {
            id: "piranesi".into(),
            title: "Piranesi".into(),
            author: Some("Susanna Clarke".into()),
            narrator: Some("Chiwetel Ejiofor".into()),
            duration_seconds: Some(25320.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "Piranesi's house is no ordinary building: its rooms are infinite, its corridors endless, its walls are lined with thousands upon thousands of statues, each one different from all the others. Within the labyrinth of halls an ocean is imprisoned; waves thunder up staircases, rooms are flooded in an instant. But Piranesi is not afraid; he understands the tides as he understands the pattern of the labyrinth itself."
                    .into(),
            ),
            genres: vec!["Literary Fantasy".into(), "Mystery".into()],
            tags: vec![BookTag {
                name: "Atmospheric".into(),
                position: None,
            }],
            published_date: Some("2020".into()),
            asin: Some("B08469M18R".into()),
            added_at: "2026-11-28T19:15:00Z".into(),
            reading_file: Some(ReadingFile {
                id: "rf-1".into(),
                file_name: "Piranesi.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: String::new(),
            }),
            companions: vec![CompanionFile {
                id: "rf-1".into(),
                file_name: "Piranesi.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: String::new(),
                kind: "book".into(),
                size_bytes: 1_240_000,
                page_count: Some(272),
            }],
            sync_file: Some(SyncFile {
                file_name: "Piranesi.sync.json".into(),
                source: "generated".into(),
                url: String::new(),
                outdated: Some(false),
                quality: Some(SyncQuality {
                    grade: "good".into(),
                    flagged: 0,
                }),
            }),
            tracks: make_track("piranesi", "Piranesi", 25320.0, b1_chapters.clone()),
            chapters: b1_chapters,
            metadata: MetadataSummary {
                publisher: Some("Bloomsbury Publishing".into()),
                published_date: Some("2020".into()),
                language: Some("en".into()),
                genres: vec!["Literary Fantasy".into(), "Mystery".into()],
                ..MetadataSummary::default()
            },
            progress: Some(BookProgress {
                status: "inProgress".into(),
                finished_override: None,
                book_position_seconds: 15210.0,
                duration_seconds: Some(25320.0),
                remaining_seconds: Some(10110.0),
                percent_complete: Some(60.1),
                updated_at: "2026-12-04T11:42:00Z".into(),
            }),
            shared_progress: vec![SharedProgress {
                user_id: "u-marco".into(),
                username: "marco".into(),
                status: "finished".into(),
                percent_complete: Some(100.0),
                updated_at: "2026-11-18T21:10:00Z".into(),
            }],
            volume_gain: None,
            volume_gain_source: Some("auto".into()),
            auto_volume: Some(true),
            audio_analysis: Some(AudioAnalysis {
                integrated_lufs: -21.4,
                true_peak_dbtp: -1.8,
                track_spread_lu: Some(0.6),
                channel_imbalance_db: Some(0.1),
                louder_channel: None,
                flags: vec![],
                suggested_gain: 1.38,
            }),
        },
        Book {
            id: "left-hand".into(),
            title: "The Left Hand of Darkness".into(),
            author: Some("Ursula K. Le Guin".into()),
            narrator: Some("George Guidall".into()),
            duration_seconds: Some(37620.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "A lone human emissary is sent to Winter, an icy alien world where the inhabitants have no fixed gender. His mission is to facilitate Winter's inclusion in a growing intergalactic civilization, bridging political intrigue and a perilous crossing of the Gobrin Ice."
                    .into(),
            ),
            genres: vec!["Science Fiction".into(), "Classics".into()],
            tags: vec![],
            published_date: Some("1969".into()),
            asin: None,
            added_at: "2026-11-22T15:00:00Z".into(),
            reading_file: Some(ReadingFile {
                id: "rf-2".into(),
                file_name: "LeftHandOfDarkness.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: String::new(),
            }),
            companions: vec![],
            sync_file: Some(SyncFile {
                file_name: "LeftHand.sync.json".into(),
                source: "generated".into(),
                url: String::new(),
                outdated: Some(false),
                quality: Some(SyncQuality {
                    grade: "good".into(),
                    flagged: 0,
                }),
            }),
            tracks: make_track(
                "left-hand",
                "The Left Hand of Darkness",
                37620.0,
                b2_chapters.clone(),
            ),
            chapters: b2_chapters,
            metadata: MetadataSummary {
                publisher: Some("Recorded Books".into()),
                series: Some("Hainish Cycle".into()),
                series_position: Some("4".into()),
                genres: vec!["Science Fiction".into(), "Classics".into()],
                ..MetadataSummary::default()
            },
            progress: Some(BookProgress {
                status: "inProgress".into(),
                finished_override: None,
                book_position_seconds: 11840.0,
                duration_seconds: Some(37620.0),
                remaining_seconds: Some(25780.0),
                percent_complete: Some(31.5),
                updated_at: "2026-12-03T22:18:00Z".into(),
            }),
            shared_progress: vec![SharedProgress {
                user_id: "u-elena".into(),
                username: "elena".into(),
                status: "inProgress".into(),
                percent_complete: Some(74.0),
                updated_at: "2026-12-03T20:00:00Z".into(),
            }],
            volume_gain: Some(1.15),
            volume_gain_source: Some("manual".into()),
            auto_volume: Some(false),
            audio_analysis: Some(AudioAnalysis {
                integrated_lufs: -24.2,
                true_peak_dbtp: -3.1,
                track_spread_lu: None,
                channel_imbalance_db: Some(0.2),
                louder_channel: None,
                flags: vec!["quiet".into()],
                suggested_gain: 1.82,
            }),
        },
        Book {
            id: "shadow-torturer".into(),
            title: "The Shadow of the Torturer".into(),
            author: Some("Gene Wolfe".into()),
            narrator: Some("Jonathan Davis".into()),
            duration_seconds: Some(41200.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "Set on a dying Earth millions of years in the future, Severian—a journeyman of the Guild of Torturers—is exiled from the Citadel after showing mercy to a prisoner, embarking on a strange pilgrimage across the Commonwealth."
                    .into(),
            ),
            genres: vec!["Science Fantasy".into(), "Speculative".into()],
            tags: vec![],
            published_date: Some("1980".into()),
            asin: None,
            added_at: "2026-11-30T10:12:00Z".into(),
            reading_file: None,
            companions: vec![],
            sync_file: None,
            tracks: make_track(
                "shadow-torturer",
                "The Shadow of the Torturer",
                41200.0,
                b3_chapters.clone(),
            ),
            chapters: b3_chapters,
            metadata: MetadataSummary {
                publisher: Some("Audible Studios".into()),
                series: Some("Book of the New Sun".into()),
                series_position: Some("1".into()),
                genres: vec!["Science Fantasy".into(), "Speculative".into()],
                ..MetadataSummary::default()
            },
            progress: Some(BookProgress {
                status: "inProgress".into(),
                finished_override: None,
                book_position_seconds: 6200.0,
                duration_seconds: Some(41200.0),
                remaining_seconds: Some(35000.0),
                percent_complete: Some(15.0),
                updated_at: "2026-12-01T17:04:00Z".into(),
            }),
            shared_progress: vec![],
            volume_gain: None,
            volume_gain_source: Some("default".into()),
            auto_volume: Some(true),
            audio_analysis: None,
        },
        Book {
            id: "claw-conciliator".into(),
            title: "The Claw of the Conciliator".into(),
            author: Some("Gene Wolfe".into()),
            narrator: Some("Jonathan Davis".into()),
            duration_seconds: Some(34900.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "Continuing Severian's journey north toward Thrax, carrying the luminous jewel known as the Claw of the Conciliator through the salt mines of Saltus and into the subterranean splendor of House Absolute."
                    .into(),
            ),
            genres: vec!["Science Fantasy".into(), "Speculative".into()],
            tags: vec![],
            published_date: Some("1981".into()),
            asin: None,
            added_at: "2026-12-02T08:40:00Z".into(),
            reading_file: None,
            companions: vec![],
            sync_file: None,
            tracks: make_track(
                "claw-conciliator",
                "The Claw of the Conciliator",
                34900.0,
                b8_chapters.clone(),
            ),
            chapters: b8_chapters,
            metadata: MetadataSummary {
                publisher: Some("Audible Studios".into()),
                series: Some("Book of the New Sun".into()),
                series_position: Some("2".into()),
                genres: vec!["Science Fantasy".into(), "Speculative".into()],
                ..MetadataSummary::default()
            },
            progress: None,
            shared_progress: vec![],
            volume_gain: None,
            volume_gain_source: None,
            auto_volume: Some(true),
            audio_analysis: None,
        },
        Book {
            id: "dispossessed".into(),
            title: "The Dispossessed".into(),
            author: Some("Ursula K. Le Guin".into()),
            narrator: Some("Don Leslie".into()),
            duration_seconds: Some(44800.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "Shevek, a brilliant physicist from the arid anarchist moon of Anarres, travels to the lush capitalist planet of Urras to tear down walls of hatred that have isolated his world for nearly two centuries."
                    .into(),
            ),
            genres: vec!["Science Fiction".into(), "Philosophy".into()],
            tags: vec![],
            published_date: Some("1974".into()),
            asin: None,
            added_at: "2026-11-10T11:00:00Z".into(),
            reading_file: None,
            companions: vec![],
            sync_file: None,
            tracks: make_track(
                "dispossessed",
                "The Dispossessed",
                44800.0,
                b7_chapters.clone(),
            ),
            chapters: b7_chapters,
            metadata: MetadataSummary {
                publisher: Some("Blackstone Audio".into()),
                series: Some("Hainish Cycle".into()),
                series_position: Some("5".into()),
                genres: vec!["Science Fiction".into(), "Philosophy".into()],
                ..MetadataSummary::default()
            },
            progress: None,
            shared_progress: vec![],
            volume_gain: None,
            volume_gain_source: None,
            auto_volume: Some(true),
            audio_analysis: None,
        },
        Book {
            id: "earthsea".into(),
            title: "A Wizard of Earthsea".into(),
            author: Some("Ursula K. Le Guin".into()),
            narrator: Some("Rob Inglis".into()),
            duration_seconds: Some(26400.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "Ged was the greatest sorcerer in all Earthsea, but once he was called Sparrowhawk, a reckless youth hungry for power and knowledge who loosed a terrible shadow upon the archipelago."
                    .into(),
            ),
            genres: vec!["Fantasy".into(), "Classics".into()],
            tags: vec![],
            published_date: Some("1968".into()),
            asin: None,
            added_at: "2026-10-12T09:00:00Z".into(),
            reading_file: Some(ReadingFile {
                id: "rf-5".into(),
                file_name: "Earthsea.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: String::new(),
            }),
            companions: vec![],
            sync_file: Some(SyncFile {
                file_name: "Earthsea.sync.json".into(),
                source: "sidecar".into(),
                url: String::new(),
                outdated: Some(false),
                quality: Some(SyncQuality {
                    grade: "good".into(),
                    flagged: 0,
                }),
            }),
            tracks: make_track(
                "earthsea",
                "A Wizard of Earthsea",
                26400.0,
                b5_chapters.clone(),
            ),
            chapters: b5_chapters,
            metadata: MetadataSummary {
                publisher: Some("Recorded Books".into()),
                series: Some("Earthsea Cycle".into()),
                series_position: Some("1".into()),
                genres: vec!["Fantasy".into(), "Classics".into()],
                ..MetadataSummary::default()
            },
            progress: Some(BookProgress {
                status: "finished".into(),
                finished_override: Some(true),
                book_position_seconds: 26400.0,
                duration_seconds: Some(26400.0),
                remaining_seconds: Some(0.0),
                percent_complete: Some(100.0),
                updated_at: "2026-11-05T20:15:00Z".into(),
            }),
            shared_progress: vec![],
            volume_gain: None,
            volume_gain_source: Some("default".into()),
            auto_volume: Some(true),
            audio_analysis: None,
        },
        Book {
            id: "invisible-cities".into(),
            title: "Invisible Cities".into(),
            author: Some("Italo Calvino".into()),
            narrator: Some("John Lee".into()),
            duration_seconds: Some(18600.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "In a walled garden of the imperial palace, Marco Polo conjures fifty-five fantastical cities of memory, desire, mirrors, and fragile symmetry for the aging emperor Kublai Khan."
                    .into(),
            ),
            genres: vec!["Literary Fiction".into(), "Essays & Poetics".into()],
            tags: vec![],
            published_date: Some("1972".into()),
            asin: None,
            added_at: "2026-10-02T14:20:00Z".into(),
            reading_file: None,
            companions: vec![],
            sync_file: None,
            tracks: make_track(
                "invisible-cities",
                "Invisible Cities",
                18600.0,
                b6_chapters.clone(),
            ),
            chapters: b6_chapters,
            metadata: MetadataSummary {
                publisher: Some("Harcourt Audio".into()),
                genres: vec!["Literary Fiction".into(), "Essays & Poetics".into()],
                ..MetadataSummary::default()
            },
            progress: Some(BookProgress {
                status: "finished".into(),
                finished_override: Some(true),
                book_position_seconds: 18600.0,
                duration_seconds: Some(18600.0),
                remaining_seconds: Some(0.0),
                percent_complete: Some(100.0),
                updated_at: "2026-10-21T23:02:00Z".into(),
            }),
            shared_progress: vec![],
            volume_gain: None,
            volume_gain_source: Some("default".into()),
            auto_volume: Some(true),
            audio_analysis: None,
        },
        Book {
            id: "count-monte-cristo".into(),
            title: "The Count of Monte Cristo".into(),
            author: Some("Alexandre Dumas".into()),
            narrator: Some("Bill Homewood".into()),
            duration_seconds: Some(54000.0),
            track_count: 1,
            cover_art_url: None,
            cover_art_content_type: None,
            description: Some(
                "Betrayed on the day of his betrothal and imprisoned in the island fortress of the Château d'If, Edmond Dantès escapes after fourteen years to claim a hidden fortune and orchestrate an unforgettable reckoning in Parisian society."
                    .into(),
            ),
            genres: vec!["Historical Adventure".into(), "Classics".into()],
            tags: vec![],
            published_date: Some("1844".into()),
            asin: None,
            added_at: "2026-12-03T16:50:00Z".into(),
            reading_file: None,
            companions: vec![],
            sync_file: None,
            tracks: make_track(
                "count-monte-cristo",
                "The Count of Monte Cristo",
                54000.0,
                b4_chapters.clone(),
            ),
            chapters: b4_chapters,
            metadata: MetadataSummary {
                publisher: Some("Naxos AudioBooks".into()),
                genres: vec!["Historical Adventure".into(), "Classics".into()],
                ..MetadataSummary::default()
            },
            progress: None,
            shared_progress: vec![],
            volume_gain: None,
            volume_gain_source: Some("default".into()),
            auto_volume: Some(true),
            audio_analysis: None,
        },
    ]
}

pub fn demo_clips() -> HashMap<String, ClipList> {
    let mut map = HashMap::new();
    map.insert(
        "piranesi".into(),
        ClipList {
            clips: vec![
                Clip {
                    id: "clip-1".into(),
                    book_id: "piranesi".into(),
                    start_seconds: 1214.0,
                    end_seconds: 1262.0,
                    title: Some("The Beauty of the House".into()),
                    note: Some(
                        "“The Beauty of the House is immeasurable; its Kindness infinite.”".into(),
                    ),
                    created_at: "2026-11-30T21:10:00Z".into(),
                    updated_at: "2026-11-30T21:10:00Z".into(),
                },
                Clip {
                    id: "clip-2".into(),
                    book_id: "piranesi".into(),
                    start_seconds: 7820.0,
                    end_seconds: 7880.0,
                    title: Some("Meeting the Other in the Eighth Hall".into()),
                    note: Some("First clue about the missing journal pages.".into()),
                    created_at: "2026-12-02T19:45:00Z".into(),
                    updated_at: "2026-12-02T19:45:00Z".into(),
                },
            ],
            can_export_audio: false,
        },
    );
    map
}

pub fn demo_chapter_notes() -> HashMap<String, BookChapterNotes> {
    let mut map = HashMap::new();
    map.insert(
        "piranesi".into(),
        BookChapterNotes {
            book_id: "piranesi".into(),
            updated_at: Some("2026-11-29T04:00:00Z".into()),
            chapters: vec![
                ChapterNote {
                    index: 0,
                    title: "Part One: The Albatross".into(),
                    start_seconds: 0.0,
                    end_seconds: Some(2140.0),
                    source: "ebook".into(),
                    synopsis: Some("Piranesi documents the nesting albatrosses and the rhythmic tides of the lower halls.".into()),
                    summary: Some("Introduces the protagonist's reverent routine inside the labyrinthine House, his careful indexing of tides and statues, and the bones of the thirteen dead he tends with offerings.".into()),
                    people: vec!["Piranesi".into(), "The Other".into()],
                    terms: vec!["The House".into(), "Albatross".into(), "Drowned Halls".into()],
                    model: Some("claude-sonnet".into()),
                },
                ChapterNote {
                    index: 1,
                    title: "Entry for the Seventh Day of the Fifth Month".into(),
                    start_seconds: 2140.0,
                    end_seconds: Some(4420.0),
                    source: "ebook".into(),
                    synopsis: Some("Twice-weekly meetings with the Other reveal a search for a Great and Secret Knowledge.".into()),
                    summary: Some("Piranesi records his scientific collaboration with the Other, who dresses neatly and carries strange polished tools, while hinting at fragments of memory that don't quite fit his index.".into()),
                    people: vec!["Piranesi".into(), "The Other".into()],
                    terms: vec!["Great and Secret Knowledge".into(), "The Index".into()],
                    model: Some("claude-sonnet".into()),
                },
                ChapterNote {
                    index: 5,
                    title: "The Journals in the Flooded Hall".into(),
                    start_seconds: 13960.0,
                    end_seconds: Some(17420.0),
                    source: "ebook".into(),
                    synopsis: Some("Shredded pages recovered from the surf challenge Piranesi's entire understanding of his past.".into()),
                    summary: Some("Piecing together waterlogged diary strips, Piranesi uncovers handwriting identical to his own describing a world outside the House and a scholar named Laurence Arne-Sayles.".into()),
                    people: vec!["Laurence Arne-Sayles".into(), "Matthew Rose Sorensen".into()],
                    terms: vec!["Sixteenth Person".into(), "Shredded Journals".into()],
                    model: Some("claude-sonnet".into()),
                },
                ChapterNote {
                    index: 7,
                    title: "Part Four: The House Remembers".into(),
                    start_seconds: 21680.0,
                    end_seconds: Some(25320.0),
                    source: "ebook".into(),
                    synopsis: Some("A rising confluence of tides brings the confrontation in the House to its quiet resolution.".into()),
                    summary: Some("Spoiler: Raphael helps Piranesi step back into the outside world while keeping the solace and stillness of the statues alive inside him.".into()),
                    people: vec!["Raphael".into(), "Piranesi".into()],
                    terms: vec!["The Confluence".into()],
                    model: Some("claude-sonnet".into()),
                },
            ],
        },
    );
    map
}

pub fn demo_stats() -> ProfileStats {
    let mut calendar = Vec::with_capacity(140);
    let pattern = [
        0.0, 22.0, 48.0, 35.0, 0.0, 64.0, 82.0, 18.0, 42.0, 55.0, 0.0, 28.0, 91.0, 44.0, 36.0,
        15.0, 0.0, 52.0, 74.0,
    ];
    for i in 0..140 {
        let day_offset = 139 - i;
        let mins: f64 = pattern[(i * 5 + 3) % pattern.len()];
        calendar.push(StreakDay {
            date: format!("Day -{day_offset}"),
            minutes: if i >= 130 { mins.max(24.0) } else { mins },
        });
    }
    ProfileStats {
        total_hours_read: 142.6,
        books_finished: 14,
        total_tracks_completed: 68,
        current_streak_days: 10,
        longest_streak_days: 23,
        avg_daily_minutes: 46.0,
        last_listened_at: Some("Today, 11:42 AM".into()),
        favorite_narrator: Some("Chiwetel Ejiofor".into()),
        favorite_genre: Some("Science Fiction".into()),
        days_active: 98,
        member_since: "September 2025".into(),
        streak_calendar: calendar,
        recent_books: vec![
            ProfileRecentBook {
                id: "piranesi".into(),
                title: "Piranesi".into(),
                cover_art_url: None,
                hours_read: 4.2,
                finished: false,
                updated_at: "Today".into(),
            },
            ProfileRecentBook {
                id: "left-hand".into(),
                title: "The Left Hand of Darkness".into(),
                cover_art_url: None,
                hours_read: 3.3,
                finished: false,
                updated_at: "Yesterday".into(),
            },
            ProfileRecentBook {
                id: "earthsea".into(),
                title: "A Wizard of Earthsea".into(),
                cover_art_url: None,
                hours_read: 7.3,
                finished: true,
                updated_at: "Nov 5".into(),
            },
            ProfileRecentBook {
                id: "invisible-cities".into(),
                title: "Invisible Cities".into(),
                cover_art_url: None,
                hours_read: 5.2,
                finished: true,
                updated_at: "Oct 21".into(),
            },
        ],
        measuring_since: Some("2025-09-14".into()),
    }
}

pub fn demo_finish_feed() -> FinishFeed {
    FinishFeed {
        entries: vec![
            FinishEvent {
                id: "fe-1".into(),
                user_id: "u-marco".into(),
                username: "marco".into(),
                book_id: "piranesi".into(),
                book_title: "Piranesi".into(),
                finished_at: "2 days ago".into(),
                unseen: true,
            },
            FinishEvent {
                id: "fe-2".into(),
                user_id: "u-elena".into(),
                username: "elena".into(),
                book_id: "earthsea".into(),
                book_title: "A Wizard of Earthsea".into(),
                finished_at: "Last week".into(),
                unseen: false,
            },
        ],
        unseen_count: 1,
        latest_id: Some("fe-1".into()),
    }
}
