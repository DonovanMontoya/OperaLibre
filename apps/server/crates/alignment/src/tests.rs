use super::epub::{MAX_EPUB_DOCUMENT_TAGS, extract_html, read_zip_text};
use super::labels::{parse_roman_numeral, roman_numeral};
use super::recognition::{normalize_word, transcript_words};
use super::*;

#[test]
fn ncx_fills_missing_nav_documents_without_replacing_nav_labels() {
    use std::io::{Read, Write};
    let bytes = build_test_epub();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        if name.ends_with(".opf") {
            text = text.replace("</manifest>", "<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/></manifest>");
        }
        if name == "OEBPS/nav.xhtml" {
            text =
                "<nav epub:type=\"toc\"><a href=\"text/ch1.xhtml\">Chapter 1: Preferred</a></nav>"
                    .into();
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(text.as_bytes()).unwrap();
    }
    output
        .start_file("OEBPS/toc.ncx", zip::write::SimpleFileOptions::default())
        .unwrap();
    output.write_all(br#"<ncx><navMap><navPoint><navLabel><text>Old name</text></navLabel><content src="text/ch1.xhtml"/></navPoint><navPoint><navLabel><text>Chapter 2</text></navLabel><content src="text/ch2.xhtml"/></navPoint></navMap></ncx>"#).unwrap();
    let epub = parse_epub(&output.finish().unwrap().into_inner()).unwrap();
    assert_eq!(epub.toc.len(), 2);
    assert_eq!(epub.toc[0].title, "Chapter 1: Preferred");
    assert_eq!(epub.toc[1].title, "Chapter 2");
    assert_eq!(epub.toc[1].spine_index, 1);
}

#[test]
fn numbered_titles_allow_whitespace_but_not_partial_words() {
    let label = parse_label("16 The Crossing");
    assert_eq!(label.number, Some(16));
    assert_eq!(label.key, "the crossing");
    assert_eq!(parse_label("16th Crossing").number, None);
    assert_eq!(parse_label("Seven Swans").number, None);
}

#[test]
fn split_audio_parts_share_only_an_unsplit_epub_chapter() {
    let titles = [
        "Chapter 1",
        "Chapter 2A",
        "Chapter 2B",
        "Chapter 2C",
        "Chapter 3",
    ]
    .map(str::to_string);
    let toc = ["Chapter 1", "Chapter 2", "Chapter 3"]
        .iter()
        .enumerate()
        .map(|(spine_index, title)| TocEntry {
            title: title.to_string(),
            spine_index,
        })
        .collect::<Vec<_>>();
    let scopes = build_chapter_scopes(&titles, &toc, 3).unwrap();
    assert_eq!(
        scopes
            .iter()
            .map(|s| (
                s.chapter_index,
                s.chapter_end_index,
                s.section_range.clone()
            ))
            .collect::<Vec<_>>(),
        vec![(0, 1, 0..1), (1, 4, 1..2), (4, 5, 2..3)]
    );
    let split_toc = titles
        .iter()
        .enumerate()
        .map(|(spine_index, title)| TocEntry {
            title: title.clone(),
            spine_index,
        })
        .collect::<Vec<_>>();
    let scopes = build_chapter_scopes(&titles, &split_toc, 5).unwrap();
    assert_eq!(scopes.len(), 5);
    assert!(
        scopes
            .iter()
            .all(|s| s.chapter_end_index == s.chapter_index + 1)
    );
    let missing_part = ["Chapter 1", "Chapter 2A", "Chapter 2C", "Chapter 3"].map(str::to_string);
    assert!(build_chapter_scopes(&missing_part, &toc, 3).is_err());
}

#[test]
fn reordered_apparatus_does_not_expand_adjacent_audio_scopes() {
    let titles = [
        "Dedication",
        "Chapter 1",
        "Chapter 2",
        "Acknowledgments",
        "About the Author",
    ]
    .map(str::to_string);
    let toc = [
        "Dedication",
        "Acknowledgments",
        "Chapter 1",
        "Chapter 2",
        "About the Author",
    ]
    .iter()
    .enumerate()
    .map(|(spine_index, title)| TocEntry {
        title: title.to_string(),
        spine_index,
    })
    .collect::<Vec<_>>();
    let scopes = build_chapter_scopes(&titles, &toc, 5).unwrap();
    assert_eq!(scopes[0].section_range, 0..1);
    assert_eq!(scopes.len(), 4);
    assert!(!scopes.iter().any(|s| s.chapter_index == 3));
}

#[test]
fn epub_text_budget_counts_repeated_reads() {
    let bytes = build_test_epub();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut remaining = 512;
    read_zip_text(&mut archive, "OEBPS/text/ch1.xhtml", &mut remaining).unwrap();
    assert!(remaining < 512);
    remaining = 1;
    assert!(read_zip_text(&mut archive, "OEBPS/text/ch1.xhtml", &mut remaining).is_err());
}

#[test]
fn parses_epub_spine_and_toc() {
    let epub = parse_epub(&build_test_epub()).unwrap();
    assert_eq!(epub.sections.len(), 2);
    assert_eq!(epub.sections[0].href, "text/ch1.xhtml");
    assert!(epub.sections[0].text.contains("The meadow was quiet."));
    assert!(!epub.sections[0].text.contains("Ignored"));
    assert!(!epub.sections[0].text.contains("p{}"));
    assert!(epub.sections[1].text.contains("fast & cold"));
    assert_eq!(epub.toc.len(), 2);
    assert_eq!(epub.toc[0].title, "Chapter 1: The Meadow");
    assert_eq!(epub.toc[1].spine_index, 1);
}

#[test]
fn html_to_text_inserts_paragraph_breaks() {
    let text = html_to_text("<body><h1>Title</h1><p>One   two.</p><p>Three.</p></body>");
    assert_eq!(text, "Title\n\nOne two.\n\nThree.");
}

#[test]
fn html_to_text_survives_multibyte_near_bare_ampersand() {
    let text = html_to_text("<body><p>Fish &— chips &“quoted” Ω&Ωμ; end</p></body>");
    assert!(text.contains("Fish"));
    assert!(text.contains("chips"));
    let text = html_to_text("<body><p>&abcdefghij—x</p></body>");
    assert!(text.contains("abcdefghij"));
}

#[test]
fn html_to_text_keeps_offsets_with_unicode_case_folding() {
    let text = html_to_text(
        "<html><head><title>İİİİ</title></head><body><p>İstanbul is old.</p></body></html>",
    );
    assert!(text.contains("İstanbul is old."));
    assert!(!text.contains("İİİİ"));
}

#[test]
fn parse_label_handles_unicode_titles() {
    let label = parse_label("İİİİ Chapter 4: Bosphorus");
    assert_eq!(label.number, Some(4));
    assert_eq!(label.key, "bosphorus");
}

#[test]
fn transcript_maps_offsets_to_sections() {
    let sections = vec![
        SpineSection {
            href: "a.xhtml".into(),
            text: "Hello there.".into(),
        },
        SpineSection {
            href: "b.xhtml".into(),
            text: "General Kenobi.".into(),
        },
    ];
    let transcript = build_transcript(&sections);
    assert_eq!(transcript.text, "Hello there.\n\nGeneral Kenobi.");
    assert_eq!(transcript.href_for_offset(0), Some("a.xhtml"));
    assert_eq!(transcript.href_for_offset(11), Some("a.xhtml"));
    assert_eq!(transcript.href_for_offset(14), Some("b.xhtml"));
    assert_eq!(transcript.href_for_offset(100), None);
}

#[test]
fn image_openings_require_recognized_narration() {
    let prose = "The visitor locked the door. A café🦉 stood nearby.";
    for (speech, expected) in [
        (prose.to_string(), 0),
        (format!("Interlude three A Visitor {prose}"), 1),
        (format!("Chapter forty seven {prose}"), 1),
        (format!("{prose} Interlude three A Visitor"), 0),
        (format!("Interlude three {prose} {prose}"), 0),
        ("Unrelated speech without an opening anchor".to_string(), 0),
    ] {
        let mut transcript = build_transcript(&[SpineSection {
            href: "chapter.xhtml".into(),
            text: prose.into(),
        }]);
        assert_eq!(
            transcript.include_unmapped_leading_narration(&spoken(&speech, 0.0)),
            expected,
            "{speech}"
        );
        let section = transcript.sections.last().unwrap();
        let mapped = transcript.window(section.start_utf16, section.end_utf16);
        assert_eq!(mapped.text, prose);
        assert_eq!(mapped.href_for_offset(0), Some("chapter.xhtml"));
        if expected == 0 {
            assert_eq!(transcript.text, prose);
        }
    }
}

#[test]
fn image_openings_reject_ambiguous_text_and_invalid_clocks() {
    let prose = "The visitor locked the door.";
    for text in [prose.to_string(), format!("{prose} {prose}")] {
        let mut transcript = build_transcript(&[SpineSection {
            href: "chapter.xhtml".into(),
            text: text.clone(),
        }]);
        let mut recognition = spoken(&format!("Chapter three {prose}"), 0.0);
        if text == prose {
            recognition[0].start_time = f64::NAN;
        }
        assert_eq!(
            transcript.include_unmapped_leading_narration(&recognition),
            0
        );
        assert_eq!(transcript.text, text);
    }
}

#[test]
fn abbreviated_image_interludes_use_the_spoken_label() {
    let mut transcript = build_transcript(&[SpineSection {
        href: "interlude.xhtml".into(),
        text: "The visitor locked the door.".into(),
    }]);
    transcript.prepend_unmapped("I-3: A Visitor");
    assert_eq!(
        transcript.text,
        "Interlude 3: A Visitor.\n\nThe visitor locked the door."
    );
    let offset = transcript.sections[1].start_utf16;
    assert_eq!(transcript.href_for_offset(offset - 1), Some(""));
    assert_eq!(transcript.href_for_offset(offset), Some("interlude.xhtml"));
}

#[test]
fn image_headings_consume_audio_without_becoming_text_highlights() {
    let mut transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: "I approach this project with inspiration renewed.".into(),
    }]);
    transcript.prepend_unmapped("47. A Cage Forged of Spirits");
    let first_text = transcript.sections[1].start_utf16;
    let entries = vec![
        TimelineEntry {
            kind: "sentence".into(),
            text: "47. A Cage Forged of Spirits.".into(),
            start_time: 0.5,
            end_time: 5.5,
            start_offset_utf16: Some(0),
            end_offset_utf16: Some(first_text - 2),
            timeline: None,
        },
        TimelineEntry {
            kind: "sentence".into(),
            text: "I approach this project with inspiration renewed.".into(),
            start_time: 6.0,
            end_time: 10.0,
            start_offset_utf16: Some(first_text),
            end_offset_utf16: Some(transcript.len_utf16()),
            timeline: None,
        },
    ];
    let fragments = fragments_from_timeline(&entries, &transcript, 100.0);
    assert_eq!(fragments.len(), 1);
    assert_eq!(fragments[0].href, "chapter.xhtml");
    assert_eq!(fragments[0].start_seconds, 106.0);
    let mut without_offsets = entries;
    for entry in &mut without_offsets {
        entry.start_offset_utf16 = None;
        entry.end_offset_utf16 = None;
    }
    let fallback = fragments_from_timeline(&without_offsets, &transcript, 100.0);
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].text, fragments[0].text);
    assert_eq!(fallback[0].start_seconds, 106.0);
    let window = transcript.window(first_text, transcript.len_utf16());
    assert_eq!(window.href_for_offset(0), Some("chapter.xhtml"));
}

#[test]
fn timeline_converts_to_fragments() {
    let json = r#"[
        { "type": "segment", "text": "Hello there.", "startTime": 0.0, "endTime": 2.0,
          "timeline": [
            { "type": "sentence", "text": "Hello there.", "startTime": 0.0, "endTime": 2.0,
              "timeline": [
                { "type": "word", "text": "Hello", "startTime": 0.0, "endTime": 1.0,
                  "startOffsetUtf16": 0, "endOffsetUtf16": 5 },
                { "type": "word", "text": "there", "startTime": 1.0, "endTime": 2.0,
                  "startOffsetUtf16": 6, "endOffsetUtf16": 11 }
              ] }
          ] },
        { "type": "segment", "text": "General Kenobi.", "startTime": 2.0, "endTime": 4.0,
          "timeline": [
            { "type": "sentence", "text": "General Kenobi.", "startTime": 2.0, "endTime": 4.0,
              "timeline": [
                { "type": "word", "text": "General", "startTime": 2.0, "endTime": 3.0,
                  "startOffsetUtf16": 14, "endOffsetUtf16": 21 }
              ] }
          ] }
    ]"#;
    let entries = parse_timeline(json).unwrap();
    let sections = vec![
        SpineSection {
            href: "a.xhtml".into(),
            text: "Hello there.".into(),
        },
        SpineSection {
            href: "b.xhtml".into(),
            text: "General Kenobi.".into(),
        },
    ];
    let transcript = build_transcript(&sections);
    let fragments = fragments_from_timeline(&entries, &transcript, 10.0);
    assert_eq!(fragments.len(), 2);
    assert_eq!(fragments[0].href, "a.xhtml");
    assert_eq!(fragments[0].start_seconds, 10.0);
    assert_eq!(fragments[0].text, "Hello there.");
    assert_eq!(fragments[1].href, "b.xhtml");
    assert_eq!(fragments[1].end_seconds, 14.0);
}

#[test]
fn timeline_fallback_uses_text_search() {
    let json = r#"[
        { "type": "sentence", "text": "General Kenobi.", "startTime": 0.0, "endTime": 2.0 }
    ]"#;
    let entries = parse_timeline(json).unwrap();
    let transcript = build_transcript(&[
        SpineSection {
            href: "a.xhtml".into(),
            text: "Hello there.".into(),
        },
        SpineSection {
            href: "b.xhtml".into(),
            text: "General Kenobi.".into(),
        },
    ]);
    let fragments = fragments_from_timeline(&entries, &transcript, 0.0);
    assert_eq!(fragments.len(), 1);
    assert_eq!(fragments[0].href, "b.xhtml");
}

#[test]
fn timeline_fallback_advances_past_repeated_text() {
    let json = r#"[
        { "type": "sentence", "text": "The end.", "startTime": 0.0, "endTime": 1.0 },
        { "type": "sentence", "text": "The end.", "startTime": 1.0, "endTime": 2.0 }
    ]"#;
    let entries = parse_timeline(json).unwrap();
    let transcript = build_transcript(&[
        SpineSection {
            href: "a.xhtml".into(),
            text: "The end.".into(),
        },
        SpineSection {
            href: "b.xhtml".into(),
            text: "The end.".into(),
        },
    ]);
    let fragments = fragments_from_timeline(&entries, &transcript, 0.0);
    assert_eq!(fragments.len(), 2);
    assert_eq!(fragments[0].href, "a.xhtml");
    assert_eq!(fragments[1].href, "b.xhtml");
}

#[test]
fn track_scopes_match_by_chapter_number_and_title() {
    let toc = vec![
        TocEntry {
            title: "Chapter 1: The Meadow".into(),
            spine_index: 1,
        },
        TocEntry {
            title: "Chapter 2: The River".into(),
            spine_index: 2,
        },
    ];
    let titles = vec!["01 - The Meadow".to_string(), "02 - The River".to_string()];
    let scopes = build_track_scopes(&titles, &toc, 4).unwrap();
    assert_eq!(
        scopes,
        vec![
            TrackScope {
                track_index: 0,
                section_range: 1..2
            },
            TrackScope {
                track_index: 1,
                section_range: 2..4
            },
        ]
    );
}

#[test]
fn track_scopes_fail_without_confident_match() {
    let toc = vec![TocEntry {
        title: "Prologue".into(),
        spine_index: 0,
    }];
    let titles = vec!["Part 7".to_string()];
    assert!(build_track_scopes(&titles, &toc, 3).is_err());
}

#[test]
fn chapter_scopes_allow_unmatched_edge_credits() {
    let toc = vec![
        TocEntry {
            title: "Chapter 1: The Meadow".into(),
            spine_index: 1,
        },
        TocEntry {
            title: "Chapter 2: The River".into(),
            spine_index: 2,
        },
    ];
    let titles = vec![
        "Opening Credits".to_string(),
        "01 - The Meadow".to_string(),
        "02 - The River".to_string(),
        "Closing Credits".to_string(),
    ];

    assert_eq!(
        build_chapter_scopes(&titles, &toc, 3).unwrap(),
        vec![
            ChapterScope {
                chapter_index: 1,
                chapter_end_index: 2,
                section_range: 1..2,
            },
            ChapterScope {
                chapter_index: 2,
                chapter_end_index: 3,
                section_range: 2..3,
            },
        ]
    );
}

#[test]
fn embedded_chapters_match_repeated_titles_in_order() {
    let titles = ["Interlude", "Chapter 2", "Interlude", "Chapter 4"]
        .map(str::to_string)
        .to_vec();
    let toc = titles
        .iter()
        .enumerate()
        .map(|(spine_index, title)| TocEntry {
            title: title.clone(),
            spine_index,
        })
        .collect::<Vec<_>>();
    let scopes = build_chapter_scopes(&titles, &toc, 4).unwrap();
    assert_eq!(
        scopes
            .iter()
            .map(|scope| (scope.chapter_index, scope.section_range.clone()))
            .collect::<Vec<_>>(),
        vec![(0, 0..1), (1, 1..2), (2, 2..3), (3, 3..4)]
    );
    let shared = toc
        .into_iter()
        .map(|entry| TocEntry {
            spine_index: 0,
            ..entry
        })
        .collect::<Vec<_>>();
    assert!(build_chapter_scopes(&titles, &shared, 1).is_err());
}

#[test]
fn spelled_interlude_numbers_match_the_lettered_series() {
    let audio = parse_label("Interludes: Interlude 3: A Visitor");
    assert_eq!(
        label_match_score(&audio, &parse_label("I-3. A Visitor")),
        180
    );
    assert_eq!(label_match_score(&audio, &parse_label("Chapter 3")), 0);
    assert_eq!(parse_label("Interlude Three: A Visitor").number, Some(3));
    assert_eq!(parse_label("An Interlude Three Wishes").number, None);
}

#[test]
fn trailing_figures_have_audio_boundaries_without_moving_prose() {
    let epub = parse_epub(&build_test_epub_with_text(
        "<h1>Chapter 1</h1><p>The meadow was quiet.</p><figure><img src='map.png'/></figure>",
        "<h1>Chapter 2</h1><p>The river ran fast.</p>",
    ))
    .unwrap();
    assert_eq!(epub.sections.len(), 3);
    assert_eq!(epub.sections[0].href, epub.sections[1].href);
    assert!(epub.sections[1].text.is_empty());
    assert_eq!(epub.toc[1].spine_index, 2);
    let scopes = build_chapter_scopes_with_sections(
        &[
            "Chapter 1".into(),
            "Illustration: The Meadow".into(),
            "Chapter 2".into(),
        ],
        &epub.toc,
        &epub.sections,
    )
    .unwrap();
    assert_eq!(
        scopes
            .iter()
            .map(|scope| scope.section_range.clone())
            .collect::<Vec<_>>(),
        vec![0..1, 1..2, 2..3]
    );
    assert_eq!(
        build_transcript(&epub.sections).text,
        "Chapter 1\n\nThe meadow was quiet.\n\nChapter 2\n\nThe river ran fast."
    );
    for html in [
        "<body><img src='heading.png'/><p>Spoken prose.</p></body>",
        "<body><img src='only-picture.png'/></body>",
        "<body><p>Before.</p><img src='inline.png'/><p>After.</p></body>",
    ] {
        assert_eq!(extract_html(html, None).unwrap().1, 0);
    }
}

#[test]
fn trailing_images_use_decoded_visible_text_and_real_tags() {
    for (html, text, count) in [
        ("<body><p>İstanbul.</p><IMG/><svg/></body>", "İstanbul.", 2),
        ("<body><img/><svg/></body>", "", 1),
        (
            "<body><p>Prose.</p><img/>&nbsp;&#32;&#x2003;\u{2003}</body>",
            "Prose.",
            1,
        ),
        ("<body><p>Prose.</p><img/>&amp;</body>", "Prose.\n\n&", 0),
        ("<body><img/>&unknown;</body>", "&unknown;", 0),
        (
            "<body><img/><svg><text>Caption.</text></svg></body>",
            "Caption.",
            0,
        ),
        (
            "<body><p>Prose.</p><!-- <img/> --><script><img/></script><style><svg/></style><head><img/></head></body>",
            "Prose.",
            0,
        ),
        (
            "<body><p>Prose.</p><div title='<img'></div><img.fake/><svg:name/></body>",
            "Prose.",
            0,
        ),
        ("<p>Prose.</p><img/>", "Prose.", 0),
    ] {
        assert_eq!(
            extract_html(html, None).unwrap(),
            (text.into(), count),
            "{html}"
        );
    }
}

#[test]
fn image_dense_epub_preserves_text_hrefs_and_toc_indices() {
    let images = "<img src='map.png'/><svg/>".repeat(10_000);
    let epub = parse_epub(&build_test_epub_with_text(
        &format!("<p>Before.</p>{images}<p>After.</p>{images}"),
        "<p>Next chapter.</p>",
    ))
    .unwrap();
    assert_eq!(epub.sections.len(), 20_002);
    assert_eq!(epub.sections[0].text, "Before.\n\nAfter.");
    assert!(
        epub.sections[1..20_001]
            .iter()
            .all(|section| { section.text.is_empty() && section.href == epub.sections[0].href })
    );
    assert_eq!(epub.toc[1].spine_index, 20_001);
    assert_eq!(epub.sections[20_001].text, "Next chapter.");
}

#[test]
fn malformed_hidden_containers_keep_text_without_repeated_suffix_searches() {
    for tag in ["script", "style", "head"] {
        for close in [String::new(), format!("</{tag}")] {
            let markup = format!("<body>{}End.{close}", format!("<{tag}>").repeat(20_000));
            assert_eq!(
                extract_html(&markup, Some(MAX_EPUB_DOCUMENT_TAGS)).unwrap(),
                ("End.".into(), 0)
            );
        }
    }
}

#[test]
fn epub_rejects_excessive_valid_and_malformed_markup() {
    let at_limit = format!("Prose.{}", "<img/>".repeat(MAX_EPUB_DOCUMENT_TAGS - 3));
    assert!(parse_epub(&build_test_epub_with_text(&at_limit, "Next.")).is_ok());
    for tag in ["<img/>", "<script>", "<style>", "<head>"] {
        let markup = format!("Prose.{}", tag.repeat(MAX_EPUB_DOCUMENT_TAGS));
        let error = parse_epub(&build_test_epub_with_text(&markup, "Next.")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "EPUB spine document contains too many markup tags."
        );
    }
}

#[test]
#[ignore = "run explicitly to measure EPUB parser scaling"]
fn epub_markup_scaling_is_approximately_linear() {
    use std::time::Instant;
    for tag in ["<img/>", "<script>", "<style>", "<head>"] {
        for count in [4_000, 8_000, 16_000] {
            let smaller =
                build_test_epub_with_text(&format!("Prose.{}", tag.repeat(count)), "Next.");
            let larger =
                build_test_epub_with_text(&format!("Prose.{}", tag.repeat(count * 2)), "Next.");
            let measure = |bytes: &[u8]| {
                let start = Instant::now();
                std::hint::black_box(parse_epub(bytes).unwrap());
                start.elapsed().as_secs_f64()
            };
            measure(&smaller);
            measure(&larger);
            let mut ratios = Vec::new();
            // Pair and alternate measurements to avoid comparing one
            // quiet period with a later period of contention on the host.
            for sample in 0..9 {
                let (small, large) = if sample % 2 == 0 {
                    (measure(&smaller), measure(&larger))
                } else {
                    let large = measure(&larger);
                    (measure(&smaller), large)
                };
                ratios.push(large / small);
            }
            ratios.sort_by(f64::total_cmp);
            let ratio = ratios[ratios.len() / 2];
            eprintln!(
                "{tag}: {count} -> {} tags: {ratio:.2}x median runtime",
                count * 2
            );
            assert!(
                ratio < 3.5,
                "{tag}: doubling tag count grew runtime by {ratio:.2}x"
            );
        }
    }
}

#[test]
fn image_only_documents_allow_combined_or_separate_narration() {
    let epub = parse_epub(&build_test_epub_with_text(
        "<img src='part.png'/><img src='map.png'/>",
        "<p>The river ran fast.</p>",
    ))
    .unwrap();
    assert_eq!(epub.sections.len(), 3);
    let separate = build_chapter_scopes_with_sections(
        &[
            "Chapter 1".into(),
            "Illustration: Map".into(),
            "Chapter 2".into(),
        ],
        &epub.toc,
        &epub.sections,
    )
    .unwrap();
    assert_eq!(separate[0].section_range, 0..1);
    assert_eq!(separate[1].section_range, 1..2);
    let combined = build_chapter_scopes_with_sections(
        &["Chapter 1".into(), "Chapter 2".into()],
        &epub.toc,
        &epub.sections,
    )
    .unwrap();
    assert_eq!(combined[0].section_range, 0..2);
}

#[test]
fn chapter_scopes_reject_an_unmatched_interior_chapter() {
    let toc = vec![
        TocEntry {
            title: "Chapter 1".into(),
            spine_index: 0,
        },
        TocEntry {
            title: "Chapter 2".into(),
            spine_index: 1,
        },
        TocEntry {
            title: "Chapter 3".into(),
            spine_index: 2,
        },
    ];
    let titles = vec![
        "Chapter 1".to_string(),
        "An unrelated interlude".to_string(),
        "Chapter 3".to_string(),
    ];

    assert!(build_chapter_scopes(&titles, &toc, 3).is_err());
}

#[test]
fn explicit_parent_labels_match_short_repeated_leaves_in_order() {
    let titles = ["Winter: Ada", "Winter: Bo", "Summer: Ada", "Summer: Bo"].map(str::to_string);
    let toc = ["Ada", "Bo", "Ada", "Bo"]
        .iter()
        .enumerate()
        .map(|(spine_index, title)| TocEntry {
            title: (*title).into(),
            spine_index,
        })
        .collect::<Vec<_>>();
    let scopes = build_chapter_scopes(&titles, &toc, 4).unwrap();
    assert_eq!(
        scopes
            .iter()
            .map(|s| s.section_range.clone())
            .collect::<Vec<_>>(),
        vec![0..1, 1..2, 2..3, 3..4]
    );
    assert!(
        label_match_score(&parse_label("Remember Ada"), &parse_label("Ada"))
            < LABEL_MATCH_THRESHOLD
    );
    assert_eq!(parse_label("Part II").number, Some(2));
    assert!(
        label_match_score(&parse_label("Part 2"), &parse_label("Chapter II"))
            < LABEL_MATCH_THRESHOLD
    );
    assert!(
        label_match_score(&parse_label("Part 2"), &parse_label("Part II")) >= LABEL_MATCH_THRESHOLD
    );
}

#[test]
fn omitted_headings_require_unique_exact_text_between_known_neighbours() {
    let titles = ["Chapter 1", "A Valley, Winter 1800", "Chapter 2"].map(str::to_string);
    let toc = vec![
        TocEntry {
            title: "Chapter 1".into(),
            spine_index: 0,
        },
        TocEntry {
            title: "Chapter 2".into(),
            spine_index: 3,
        },
    ];
    let mut sections = [
        "First chapter.",
        "A Valley\n\nWinter 1800\n\nThe traveler reached the bridge.",
        "Unrelated prose.",
        "Second chapter.",
    ]
    .iter()
    .enumerate()
    .map(|(i, text)| SpineSection {
        href: format!("{i}.xhtml"),
        text: (*text).into(),
    })
    .collect::<Vec<_>>();
    let scopes = build_chapter_scopes_with_sections(&titles, &toc, &sections).unwrap();
    assert_eq!(scopes.len(), 3);
    assert_eq!(scopes[1].section_range, 1..3);
    sections[2].text = sections[1].text.clone();
    let scopes = build_chapter_scopes_with_sections(&titles, &toc, &sections).unwrap();
    assert_eq!(scopes.len(), 2);
    assert_eq!(scopes[0].section_range, 0..3);
    assert_eq!(scopes[0].chapter_end_index, 2);
}

#[test]
fn uncertain_interior_audio_keeps_local_reset_and_complete_text() {
    let titles = ["Chapter 1", "An extra recollection", "Chapter 2", "Credits"].map(str::to_string);
    let toc = vec![
        TocEntry {
            title: "Chapter 1".into(),
            spine_index: 0,
        },
        TocEntry {
            title: "Chapter 2".into(),
            spine_index: 2,
        },
    ];
    let sections = [
        "Shared opening.",
        "An edition-only paragraph.",
        "Shared ending.",
    ]
    .iter()
    .enumerate()
    .map(|(i, text)| SpineSection {
        href: format!("{i}.xhtml"),
        text: (*text).into(),
    })
    .collect::<Vec<_>>();
    let scopes = build_chapter_scopes_with_sections(&titles, &toc, &sections).unwrap();
    assert_eq!(
        scopes[0],
        ChapterScope {
            chapter_index: 0,
            chapter_end_index: 2,
            section_range: 0..2
        }
    );
    assert_eq!(
        scopes[1],
        ChapterScope {
            chapter_index: 2,
            chapter_end_index: 3,
            section_range: 2..3
        }
    );
}

#[test]
fn chapter_scopes_keep_narrated_images_between_prefixed_audio_chapters() {
    let titles = [
        "Part Three: 46. The Weight of the Tower",
        "Part Three: Annotated Map of the War in Emul",
        "Part Three: 47. A Cage Forged of Spirits",
        "Part Four: A Knowledge",
        "Part Four: A Knowledge: Alethi Glyphs Page 2",
        "Part Four: A Knowledge: 73. Which Master to Follow",
        "Part Four: A Knowledge: 74. A Symbol",
    ]
    .map(str::to_string);
    let toc = [
        ("46. The Weight of the Tower", 0),
        ("47. A Cage Forged of Spirits", 2),
        ("Part Four: A Knowledge", 3),
        ("73. Which Master to Follow", 5),
        ("74. A Symbol", 6),
        ("Alethi Glyphs Page 2", 4),
    ]
    .map(|(title, spine_index)| TocEntry {
        title: title.into(),
        spine_index,
    });
    let sections = (0..7)
        .map(|index| SpineSection {
            href: format!("{index}.xhtml"),
            text: if matches!(index, 1 | 3 | 4) {
                String::new()
            } else {
                "Chapter text.".into()
            },
        })
        .collect::<Vec<_>>();

    let scopes = build_chapter_scopes_with_sections(&titles, &toc, &sections).unwrap();
    assert_eq!(scopes.len(), 7);
    for (index, scope) in scopes.iter().enumerate() {
        assert_eq!(scope.chapter_index, index);
        assert_eq!(scope.section_range, index..index + 1);
    }
}

#[test]
fn chapter_scopes_require_multiple_reset_points() {
    let toc = vec![TocEntry {
        title: "Chapter 1".into(),
        spine_index: 0,
    }];
    let titles = vec!["Chapter 1".to_string()];

    assert!(build_chapter_scopes(&titles, &toc, 1).is_err());
}

#[test]
fn bare_contents_numbers_match_spoken_chapter_labels() {
    let toc = ["Prologue", "1", "2", "3", "Epilogue"]
        .iter()
        .enumerate()
        .map(|(spine_index, title)| TocEntry {
            title: (*title).into(),
            spine_index,
        })
        .collect::<Vec<_>>();
    let titles = [
        "Prologue",
        "Chapter One",
        "Chapter Two",
        "Chapter Three",
        "Epilogue",
    ]
    .map(str::to_string);
    let scopes = build_chapter_scopes(&titles, &toc, 5).unwrap();
    assert_eq!(scopes.len(), 5);
    for (index, scope) in scopes.iter().enumerate() {
        assert_eq!(scope.section_range, index..index + 1);
    }
    for label in ["7", "VII", "Seven"] {
        assert_eq!(parse_label(label).number, Some(7));
    }
    assert!(parse_label("Seven Swans").number.is_none());
}

#[test]
fn parse_label_extracts_numbers() {
    let label = parse_label("Chapter 12: The Long Road");
    assert_eq!(label.number, Some(12));
    assert_eq!(label.key, "the long road");

    let label = parse_label("03 - Owl Post");
    assert_eq!(label.number, Some(3));
    assert_eq!(label.key, "owl post");
}

#[test]
fn the_last_chapter_scope_stops_at_the_next_toc_entry() {
    let toc = vec![
        TocEntry {
            title: "Chapter 1".into(),
            spine_index: 0,
        },
        TocEntry {
            title: "Chapter 2".into(),
            spine_index: 1,
        },
        TocEntry {
            title: "About the Author".into(),
            spine_index: 3,
        },
    ];
    let titles = vec!["Chapter 1".to_string(), "Chapter 2".to_string()];

    let scopes = build_chapter_scopes(&titles, &toc, 5).unwrap();

    assert_eq!(scopes[1].section_range, 1..3);
}

fn spoken(words: &str, start_time: f64) -> Vec<RecognizedWord> {
    words
        .split_whitespace()
        .enumerate()
        .map(|(index, word)| RecognizedWord {
            text: normalize_word(word),
            start_time: start_time + index as f64 * 0.5,
            end_time: start_time + index as f64 * 0.5 + 0.4,
        })
        .collect()
}

#[test]
fn recovery_restarts_at_a_complete_unique_sentence_after_unknown_text() {
    let prefix = "A café🦉 passage is missing from this edition. ";
    let sentence = "A lantern flickered beside the empty railway station.";
    let following = "Several travellers waited quietly for the morning train.";
    let text = format!("{prefix}{sentence} {following}");
    let recognized = spoken(
        &format!("unexpected noises continue {sentence} {following}"),
        2.0,
    );
    let anchor = find_recovery_anchor(&recognized, &text, 0, 30.0).unwrap();
    assert_eq!(
        anchor.text_start_utf16,
        prefix.encode_utf16().count() as u64
    );
    assert_eq!(
        anchor.text_end_utf16,
        format!("{prefix}{sentence}").encode_utf16().count() as u64
    );
    assert_eq!(anchor.start_seconds, 3.5);
    assert!((anchor.end_seconds - 7.4).abs() < 1e-9);
    assert!(find_recovery_anchor(&recognized, &text, anchor.text_end_utf16, 30.0).is_none());
}

#[test]
fn revised_editions_resume_after_changed_wording_without_forcing_it_to_match() {
    let revised = "The revised edition describes the harbor after the great storm. ";
    let shared = "A lantern flickered beside the empty railway station. Several travellers waited quietly for the morning train.";
    let text = format!("{revised}{shared}");
    let recognized = spoken(
        &format!(
            "The older narrator instead describes a completely different inland town. {shared}"
        ),
        0.0,
    );
    let anchor = find_recovery_anchor(&recognized, &text, 0, 60.0).unwrap();
    assert_eq!(
        anchor.text_start_utf16,
        revised.encode_utf16().count() as u64
    );
    assert!(anchor.start_seconds >= 5.0);
    assert!(
        find_recovery_anchor(&spoken(revised, 0.0), &text, anchor.text_end_utf16, 60.0).is_none()
    );
}

#[test]
fn recovery_rechecks_a_word_stretched_across_noise() {
    let text = "A traveler carried the blue lantern across the narrow wooden bridge before dawn.";
    let mut speech = spoken(text, 16.0);
    speech[0].start_time = 0.0;
    assert!(find_recovery_anchor(&speech, text, 0, 30.0).is_none());
    assert!((recovery_clock_retry_start(&speech, text).unwrap() - 14.4).abs() < 1e-6);
    assert!(recovery_clock_retry_start(&spoken(text, 16.0), text).is_none());
    assert!(find_recovery_anchor(&spoken(text, 16.0), text, 0, 30.0).is_some());
}

#[test]
fn recovery_rejects_ambiguous_phrases_and_untrustworthy_clocks() {
    let text = "A lantern flickered beside the empty railway station. Several travellers waited quietly for the morning train.";
    let recognized = spoken(text, 1.0);
    assert!(find_recovery_anchor(&recognized, text, 0, 30.0).is_some());
    assert!(find_recovery_anchor(&recognized, &format!("{text} {text}"), 0, 30.0).is_none());
    assert!(
        find_recovery_anchor(
            &recognized,
            &format!("{text} {text}"),
            text.encode_utf16().count() as u64,
            30.0
        )
        .is_none()
    );
    let repeated = [recognized.clone(), spoken(text, 12.0)].concat();
    assert!(find_recovery_anchor(&repeated, text, 0, 30.0).is_none());
    for invalid in [f64::NAN, -1.0, 100.0] {
        let mut bad = recognized.clone();
        bad[3].end_time = invalid;
        assert!(find_recovery_anchor(&bad, text, 0, 30.0).is_none());
    }
    assert!(find_recovery_anchor(&recognized[..9], text, 0, 30.0).is_none());
}

#[test]
fn unreliable_recognition_requests_a_bounded_retry() {
    let tokens = (0..60)
        .map(|index| format!("word{index}"))
        .collect::<Vec<_>>();
    let text = tokens.join(" ");
    assert!(!recognition_needs_retry(&spoken(&text, 0.0), &text));
    let skipped = tokens[..15]
        .iter()
        .chain(&tokens[45..])
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(recognition_needs_retry(&spoken(&skipped, 0.0), &text));
    assert!(recognition_needs_retry(
        &spoken(&"this phrase keeps repeating ".repeat(6), 0.0),
        &text
    ));
    assert!(recognition_needs_retry(&[], &text));
    let mut names = tokens;
    names[10] = "misspelled".into();
    names[30] = "anothername".into();
    assert!(!recognition_needs_retry(
        &spoken(&names.join(" "), 0.0),
        &text
    ));
    assert!(!recognition_needs_retry(
        &spoken("A short sentence.", 0.0),
        "A short sentence."
    ));
}

/// `count` lines of dialogue, each ending in the same words.
fn dialogue(count: usize, tag: &str) -> String {
    (0..count)
        .map(|n| format!("“Line{n} brings news{n} from town{n} about matter{n},” {tag} "))
        .collect()
}

#[test]
fn phrases_the_book_repeats_are_not_a_stuck_recognizer() {
    let counting = (1..12)
        .map(|n| format!("{n} green bottles hanging on the wall, {n} green bottles. "))
        .collect::<String>();
    let verses = (0..6)
        .map(|n| {
            format!(
                "Dancer{n} whispered softly{n} beside water{n}. Will you, won’t you, \
                 will you, won’t you, will you join the dance? "
            )
        })
        .collect::<String>();
    let litany = (0..8)
        .map(|n| format!("From peril{n} and sorrow{n} and evil{n}, good Lord, deliver us. "))
        .collect::<String>();
    let dashes = (0..6)
        .map(|n| format!("And the moral of that is—‘Lesson{n} teaches pupil{n} about virtue{n}.’ "))
        .collect::<String>();
    for (name, text) in [
        ("dialogue", dialogue(8, "said the Mock Turtle.")),
        ("counting", counting),
        ("poetry", verses),
        ("liturgy", litany),
    ] {
        assert!(
            !recognition_needs_retry(&spoken(&text, 0.0), &text),
            "{name}"
        );
    }
    // The page joins "is" to the next word; the recognizer does not.
    let heard = spoken(&dashes.replace('—', " "), 0.0);
    assert!(!recognition_needs_retry(&heard, &dashes));
    assert!(!recognition_needs_retry(&heard, &dashes.replace('—', "--")));
}

#[test]
fn a_recognizer_stuck_on_a_phrase_is_still_caught() {
    let tag = "said the Mock Turtle.";
    let text = dialogue(12, tag);
    let words = text.split_whitespace().collect::<Vec<_>>();
    let stuck = |from: usize, times: usize| {
        let phrase = format!("{tag} ").repeat(times);
        let after = (from + times * 4).min(words.len());
        spoken(
            &format!(
                "{} {phrase}{}",
                words[..from].join(" "),
                words[after..].join(" ")
            ),
            0.0,
        )
    };
    // More often than the text says it.
    assert!(recognition_needs_retry(&stuck(32, 20), &text));
    // Less often than the text says it, but back to back.
    let start = words[..32].join(" ");
    let hidden = spoken(&format!("{start} {}", format!("{tag} ").repeat(3)), 0.0);
    let said = hidden.windows(4).filter(|run| {
        run.iter()
            .map(|word| word.text.as_str())
            .eq(["said", "the", "mock", "turtle"])
    });
    assert!((4..12).contains(&said.count()));
    assert!(recognition_needs_retry(&hidden, &text));

    // A refrain that does repeat back to back, said far too often.
    let refrain = format!(
        "{} {} {}",
        dialogue(3, "said Alice."),
        "will you join the dance? ".repeat(4),
        dialogue(3, "said Bill.")
    );
    assert!(!recognition_needs_retry(&spoken(&refrain, 0.0), &refrain));
    let looped = refrain.replacen(
        "will you",
        &"will you join the dance? will you".repeat(9),
        1,
    );
    assert!(recognition_needs_retry(&spoken(&looped, 0.0), &refrain));

    // The wrong text, repeats of its own or not.
    let other = dialogue(12, "cried the old man.");
    assert!(recognition_needs_retry(&spoken(&text, 0.0), &other));
}

#[test]
fn interruptions_split_only_whole_unsupported_sentences_between_unique_speech() {
    let left = "A silver heron watched the quiet river beside the wooden bridge.";
    let missing = "The older passage describes a distant tower beyond the northern mountains.";
    let right = "Under the old clock a musician practiced a melody before the morning market.";
    let text = format!("{left} {missing} {right}");
    let transcript = build_transcript(&[SpineSection {
        href: "one.xhtml".into(),
        text: text.clone(),
    }]);
    let mut recognition = spoken(left, 0.0);
    recognition.extend(spoken(right, 18.0));
    let gaps = interrupted_passages(&transcript, &recognition);
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        transcript
            .window(gaps[0].text_start_utf16, gaps[0].text_end_utf16)
            .text
            .trim(),
        missing
    );
    assert!(gaps[0].start_seconds < 8.0 && gaps[0].end_seconds > 17.0);
    assert!(interrupted_passages(&transcript, &spoken(&text, 0.0)).is_empty());
    assert!(interrupted_passages(&transcript, &spoken(&format!("{left} {right}"), 0.0)).is_empty());
    let mut repeated = recognition.clone();
    repeated.extend(recognition.clone());
    assert!(interrupted_passages(&transcript, &repeated).is_empty());
    let at = spoken(left, 0.0).len();
    recognition[at].start_time = 7.0;
    let gaps = interrupted_passages(&transcript, &recognition);
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0].end_seconds >= 18.0);
}

#[test]
fn interruption_ends_where_a_shorter_recognition_hears_the_next_opening() {
    let missing = "Beyond the northern mountains an observatory recorded a different \
        constellation every winter night. The gardener carried a basket of yellow \
        flowers through the narrow passage behind the kitchen.";
    let text = format!(
        "A silver heron landed beside the wooden bridge and watched the river in silence. \
        {missing} Under the old clock tower a musician practiced the melody that her \
        grandmother remembered. Warm sunlight reached the workshop where a carpenter \
        repaired the broken wheel of a wagon."
    );
    let transcript = build_transcript(&[SpineSection {
        href: "one.xhtml".into(),
        text,
    }]);
    let heard = |words: &[(&str, f64, f64)]| {
        words
            .iter()
            .map(|&(text, start_time, end_time)| RecognizedWord {
                text: text.into(),
                start_time,
                end_time,
            })
            .collect::<Vec<_>>()
    };
    let window = heard(&[
        ("a", 5.83, 5.87),
        ("silver", 5.87, 6.21),
        ("heron", 6.21, 6.69),
        ("landed", 6.69, 6.85),
        ("beside", 6.85, 7.41),
        ("the", 7.41, 7.77),
        ("wooden", 7.77, 7.95),
        ("bridge", 7.95, 8.33),
        ("and", 8.33, 8.79),
        ("watched", 8.79, 9.17),
        ("the", 9.17, 9.51),
        ("river", 9.51, 9.75),
        ("in", 9.75, 9.97),
        ("silence", 9.97, 10.31),
        ("s", 23.07, 23.07),
        ("that", 26.39, 26.51),
        ("her", 26.51, 26.65),
        ("grandmother", 26.65, 27.03),
        ("remembered", 27.03, 27.73),
        ("warm", 28.4, 28.78),
        ("sunlight", 28.78, 29.18),
        ("reached", 29.18, 29.52),
        ("the", 29.52, 29.9),
        ("workshop", 29.9, 30.34),
    ]);
    assert!(interrupted_passages(&transcript, &window).is_empty());
    let unheard = unheard_interruption_endings(&transcript, &window);
    assert_eq!(unheard, [(10.31, 26.39)]);
    let (start, end) = unheard[0];
    let clips = [
        heard(&[
            ("under", 12.44, 12.46),
            ("the", 12.46, 12.82),
            ("old", 12.82, 13.04),
            ("clock", 13.04, 13.4),
            ("tower", 13.4, 13.86),
            ("a", 13.86, 14.1),
            ("musician", 14.1, 14.44),
            ("practiced", 14.44, 15.1),
            ("the", 15.1, 15.5),
            ("melody", 15.5, 15.76),
            ("now", 15.76, 16.04),
        ]),
        heard(&[
            ("under", 12.44, 12.46),
            ("the", 12.46, 12.82),
            ("old", 12.82, 13.04),
            ("clock", 13.04, 13.4),
            ("our", 13.4, 13.86),
            ("musician", 13.86, 14.36),
            ("practiced", 14.36, 15.08),
            ("the", 15.08, 15.5),
            ("melody", 15.5, 15.76),
        ]),
    ];
    for clip in clips {
        let gaps =
            interrupted_passages(&transcript, &splice_recognition(&window, start, end, &clip));
        assert_eq!(gaps.len(), 1);
        assert_eq!(
            transcript
                .window(gaps[0].text_start_utf16, gaps[0].text_end_utf16)
                .text
                .split_whitespace()
                .collect::<Vec<_>>(),
            missing.split_whitespace().collect::<Vec<_>>()
        );
        assert!(gaps[0].start_seconds < 11.0);
        assert!((22.0..22.75).contains(&gaps[0].end_seconds));
    }
    for clip in [
        heard(&[("the", 0.0, 0.34)]),
        spoken("Beyond the northern mountains an observatory recorded", 1.0),
    ] {
        let spliced = splice_recognition(&window, start, end, &clip);
        assert!(interrupted_passages(&transcript, &spliced).is_empty());
    }
}

#[test]
fn a_word_stretched_over_noise_does_not_move_the_interruption_end() {
    let transcript = build_transcript(&[SpineSection {
        href: "one.xhtml".into(),
        text: "The librarian found a folded letter between the final pages of an \
            unfamiliar travel journal. Along the southern coast the fishing boats \
            returned with bright flags fluttering above their sails. An engineer \
            carefully measured the distance between the water channel and the \
            foundations of the mill. The baker left a fresh loaf near the window \
            while the market slowly filled with visitors."
            .into(),
    }]);
    let mut recognition = spoken(
        "The librarian found a folded letter between the final pages of an \
        unfamiliar travel journal.",
        40.48,
    );
    recognition.push(RecognizedWord {
        text: "the".into(),
        start_time: 56.66,
        end_time: 58.58,
    });
    recognition.extend(spoken("maker left a fresh loaf near the window", 58.58));
    let gaps = interrupted_passages(&transcript, &recognition);
    assert_eq!(gaps.len(), 1);
    assert!((58.0..58.58).contains(&gaps[0].end_seconds));
}

#[test]
fn word_clock_repair_requires_unique_nearby_ordered_speech() {
    let text = "A traveler carried the lantern across the bridge.";
    let words = transcript_words(text, 0, u64::MAX);
    let children = words
        .iter()
        .enumerate()
        .map(|(i, word)| {
            serde_json::json!({
                "type": "word", "text": word.text, "startTime": i as f64 * 0.5 + 0.8,
                "endTime": i as f64 * 0.5 + 1.2, "startOffsetUtf16": word.start_utf16,
                "endOffsetUtf16": word.end_utf16,
            })
        })
        .collect::<Vec<_>>();
    let original = serde_json::json!([{"type":"sentence", "text":text,
        "startTime":0.8,"endTime":4.7,"timeline":children}])
    .to_string();
    let speech = spoken(text, 0.0);
    let mut timeline = parse_timeline(&original).unwrap();
    reconcile_word_clocks(&mut timeline, text, &speech);
    assert_eq!(timeline[0].start_time, 0.0);
    assert_eq!(timeline[0].end_time, 3.9);
    let children = timeline[0].timeline.as_ref().unwrap();
    assert!(
        children
            .windows(2)
            .all(|p| p[0].end_time <= p[1].start_time)
    );
    let mut partial = spoken(text, 1.1);
    partial.last_mut().unwrap().text = "misheard".into();
    let mut timeline = parse_timeline(&original).unwrap();
    reconcile_word_clocks(&mut timeline, text, &partial);
    let children = timeline[0].timeline.as_ref().unwrap();
    assert_eq!(children[0].start_time, 1.1);
    assert_eq!(children[6].end_time, children[7].start_time);
    for rejected in [spoken(text, 20.0), spoken(&format!("{text} {text}"), 0.0)] {
        let mut timeline = parse_timeline(&original).unwrap();
        reconcile_word_clocks(&mut timeline, text, &rejected);
        assert_eq!(timeline[0].start_time, 0.8);
        assert_eq!(timeline[0].end_time, 4.7);
    }
    let mut timeline = parse_timeline(&original).unwrap();
    timeline[0].timeline.as_mut().unwrap()[0].start_offset_utf16 = None;
    reconcile_word_clocks(&mut timeline, text, &speech);
    let children = timeline[0].timeline.as_ref().unwrap();
    assert!(
        children
            .windows(2)
            .all(|p| p[0].end_time <= p[1].start_time)
    );
}

#[test]
fn local_short_speech_with_misheard_name_is_not_deleted() {
    let before = "A silver heron watched the quiet river beside the wooden bridge.";
    let middle = "I recall, she whispered in Mariana's voice.";
    let after = "Under the old clock a musician practiced a melody before the morning market.";
    let transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: format!("{before} {middle} {after}"),
    }]);
    let mut recognition = spoken(before, 0.0);
    recognition.extend(spoken("Recall, she whispered in Maryann's voice.", 8.0));
    recognition.extend(spoken(after, 15.0));
    assert!(interrupted_passages(&transcript, &recognition).is_empty());
    let mut absent = spoken("She whispered in the courtyard.", 0.0);
    absent.extend(spoken(before, 4.0));
    absent.extend(spoken(after, 22.0));
    assert_eq!(interrupted_passages(&transcript, &absent).len(), 1);
}

#[test]
fn recognized_short_sentences_with_collapsed_word_clocks_are_not_interruptions() {
    let before = "A silver heron watched the quiet river beside the wooden bridge.";
    let middle = "Please stay here. Watch the river.";
    let after = "Under the old clock a musician practiced a melody before the morning market.";
    let transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: format!("{before} {middle} {after}"),
    }]);
    let mut recognition = spoken(before, 0.0);
    let mut short = spoken(middle, 8.0);
    for index in [0, 3] {
        short[index].end_time = short[index].start_time;
    }
    recognition.extend(short);
    let mut following = spoken(after, 13.0);
    following[0].text = "anothername".into();
    following[1].text = "misspelled".into();
    recognition.extend(following);
    assert!(interrupted_passages(&transcript, &recognition).is_empty());
}

#[test]
fn late_sentence_start_needs_unique_nearby_speech_and_never_overlaps_previous() {
    let text = "The river was quiet. They include several visitors from the eastern village.";
    let offset = text.find("They").unwrap();
    let json = format!(
        r#"[{{"type":"sentence","text":"The river was quiet.","startTime":0,"endTime":1.9}},{{"type":"sentence","text":"They include several visitors from the eastern village.","startTime":2.6,"endTime":6,"startOffsetUtf16":{offset},"timeline":[{{"type":"word","text":"They","startTime":2.6,"endTime":2.8}},{{"type":"word","text":"include","startTime":3.2,"endTime":3.5}}]}}]"#
    );
    let speech = spoken(text, 0.0);
    let mut timeline = parse_timeline(&json).unwrap();
    reconcile_sentence_starts(&mut timeline, text, &speech);
    assert_eq!(timeline[1].start_time, 2.0);
    assert_eq!(timeline[1].timeline.as_ref().unwrap()[0].start_time, 2.0);
    assert_eq!(timeline[1].timeline.as_ref().unwrap()[0].end_time, 2.4);
    assert_eq!(timeline[1].timeline.as_ref().unwrap()[1].start_time, 2.5);
    timeline = parse_timeline(&json).unwrap();
    timeline[0].end_time = 2.3;
    reconcile_sentence_starts(&mut timeline, text, &speech);
    assert_eq!(timeline[1].start_time, 2.3);
    for speech in [spoken(text, 20.0), spoken(&format!("{text} {text}"), 0.0)] {
        let mut timeline = parse_timeline(&json).unwrap();
        reconcile_sentence_starts(&mut timeline, text, &speech);
        assert_eq!(timeline[1].start_time, 2.6);
    }
}

#[test]
fn zero_duration_interjection_requires_unique_nearby_spoken_context() {
    let text = "Someone reached the open door. But— Another visitor crossed the courtyard.";
    let offset = text.find("But").unwrap() as u64;
    let json = format!(
        r#"[{{"type":"sentence","text":"But—","startTime":2.7,"endTime":2.7,"startOffsetUtf16":{offset}}}]"#
    );
    let mut timeline = parse_timeline(&json).unwrap();
    let recognized = spoken(text, 0.0);
    recover_zero_duration_sentences(&mut timeline, text, &recognized);
    assert_eq!((timeline[0].start_time, timeline[0].end_time), (2.5, 2.9));
    for speech in [
        spoken(&text.replace("But— ", ""), 0.0),
        spoken(text, 30.0),
        spoken(&format!("{text} {text}"), 0.0),
    ] {
        let mut timeline = parse_timeline(&json).unwrap();
        recover_zero_duration_sentences(&mut timeline, text, &speech);
        assert_eq!(timeline[0].start_time, timeline[0].end_time);
    }
}

#[test]
fn trailing_description_keeps_prose_and_unicode_offsets_unchanged() {
    let text = "The café🦉 was quiet. Then we returned to the river.";
    let extra = "an illustration shows a wooden bridge crossing a wide river beside tall trees";
    let mut transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: text.into(),
    }]);
    let recognition = spoken(&format!("{text} {extra}"), 0.0);
    assert_eq!(
        transcript.include_unmapped_trailing_narration(&recognition),
        1
    );
    let mapped = &transcript.sections[0];
    assert_eq!(mapped.start_utf16, 0);
    assert_eq!(mapped.end_utf16, text.encode_utf16().count() as u64);
    assert_eq!(&transcript.text[..text.len()], text);
    assert_eq!(transcript.href_for_offset(mapped.end_utf16 + 2), Some(""));
    assert_eq!(
        transcript.include_unmapped_trailing_narration(&recognition),
        0
    );
    let mut without_punctuation = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: "They returned to the café. THE END".into(),
    }]);
    assert_eq!(
        without_punctuation.include_unmapped_trailing_narration(&spoken(
            &format!("They returned to the café. THE END {extra}"),
            0.0
        )),
        1
    );
    for speech in [
        format!("{text} a brief noise"),
        format!("{text} {extra} Then we returned to the river."),
        format!("The café was quiet. Then we returned somewhere else. {extra}"),
    ] {
        let mut transcript = build_transcript(&[SpineSection {
            href: "chapter.xhtml".into(),
            text: text.into(),
        }]);
        assert_eq!(
            transcript.include_unmapped_trailing_narration(&spoken(&speech, 0.0)),
            0
        );
        assert_eq!(transcript.text, text);
    }
}

#[test]
fn additional_narration_is_unmapped_and_preserves_unicode_text_locations() {
    let before = "The café doors stood open.";
    let after = "We walked into the quiet courtyard.";
    let extra = "this picture shows a river winding around the valley";
    let mut transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: format!("{before} {after}"),
    }]);
    let recognized = spoken(&format!("{before} {extra} {after}"), 0.0);
    assert_eq!(transcript.include_unmapped_narration(&recognized), 1);
    let unmapped = &transcript.sections[1];
    assert_eq!(transcript.href_for_offset(unmapped.start_utf16), Some(""));
    let after_offset = transcript.text[..transcript.text.find(after).unwrap()]
        .encode_utf16()
        .count() as u64;
    assert_eq!(
        transcript.href_for_offset(after_offset),
        Some("chapter.xhtml")
    );
    assert_eq!(
        &transcript.text[utf16_to_byte_index(&transcript.text, after_offset)..],
        after
    );
    assert_eq!(transcript.include_unmapped_narration(&recognized), 0);
}

#[test]
fn isolated_recognition_errors_preserve_all_scripted_text() {
    let text = (0..16).map(|index| format!(
        "Visitor{index} reached the café🦉 before sunrise. The quiet room held parcel{index} beside the window."
    )).collect::<Vec<_>>().join("\n\n");
    let full = spoken(&text, 0.0);
    for index in 0..full.len() {
        for substitute in [false, true] {
            let mut recognized = full.clone();
            if substitute {
                recognized[index].text = "misheard".into();
            } else {
                recognized.remove(index);
            }
            let mut transcript = build_transcript(&[SpineSection {
                href: "chapter.xhtml".into(),
                text: text.clone(),
            }]);
            assert_eq!(
                transcript.mask_unspoken_sentences(&recognized),
                0,
                "word {index}, substitute {substitute}"
            );
            assert_eq!(
                transcript.include_unmapped_narration(&recognized),
                0,
                "word {index}, substitute {substitute}"
            );
            assert_eq!(transcript.text, text);
        }
    }
}

#[test]
fn multiple_narrated_insertions_preserve_every_mapped_character() {
    let text = "The café🦉 doors stood open. We walked into the quiet courtyard. The stairway ended beside the tower. A visitor greeted us from the balcony.";
    let speech = "The café🦉 doors stood open. this diagram shows a river curving around the distant valley We walked into the quiet courtyard. The stairway ended beside the tower. another illustration shows the narrow stairs rising beside a stone wall A visitor greeted us from the balcony.";
    let mut transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: text.into(),
    }]);
    let recognition = spoken(speech, 0.0);
    assert_eq!(transcript.include_unmapped_narration(&recognition), 2);
    let mapped = transcript
        .sections
        .iter()
        .filter(|section| !section.href.is_empty())
        .map(|section| {
            &transcript.text[utf16_to_byte_index(&transcript.text, section.start_utf16)
                ..utf16_to_byte_index(&transcript.text, section.end_utf16)]
        })
        .collect::<String>();
    assert_eq!(mapped, text);
    assert_eq!(transcript.include_unmapped_narration(&recognition), 0);
    assert_eq!(transcript.mask_unspoken_sentences(&recognition), 0);
}

#[test]
fn extra_speech_requires_unique_phrases_and_a_sentence_boundary() {
    for (text, speech) in [
        (
            "The first door stood open. We went inside together.",
            "The first door stood open. briefly then We went inside together.",
        ),
        (
            "The first door stood open and we went inside together.",
            "The first door stood open this picture shows a river winding around the valley and we went inside together.",
        ),
        (
            "The first door stood open. We went inside together. We went inside together.",
            "The first door stood open. this picture shows a river winding around the valley We went inside together. We went inside together.",
        ),
        (
            "The tower stood above the mountain. Something’s wrong with my powers she whispered softly.",
            "The tower stood above the mountain. some things wrong with my powers she whispered softly and could not understand it somethings wrong with my powers she whispered softly.",
        ),
    ] {
        let mut transcript = build_transcript(&[SpineSection {
            href: "chapter.xhtml".into(),
            text: text.into(),
        }]);
        assert_eq!(
            transcript.include_unmapped_narration(&spoken(speech, 0.0)),
            0
        );
        assert_eq!(transcript.text, text);
    }
    let mut transcript = build_transcript(&[
        SpineSection {
            href: "before.xhtml".into(),
            text: "The first door stood open.".into(),
        },
        SpineSection {
            href: "after.xhtml".into(),
            text: "We went inside together.".into(),
        },
    ]);
    assert_eq!(transcript.include_unmapped_narration(&spoken("The first door stood open. this picture shows a river winding around the valley We went inside together.", 0.0)), 0);
}

#[test]
fn unspoken_sentences_keep_offsets_and_following_text() {
    let before = "The river reached the old bridge.";
    let absent =
        "An older edition added this entire explanation. Another unspoken line mentions café🦉.";
    let after = "Tomorrow we cross into the forest.";
    let mut transcript = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: format!("{before} {absent} {after}"),
    }]);
    let length = transcript.len_utf16();
    let after_offset = transcript.text.find(after).unwrap();
    let after_utf16 = transcript.text[..after_offset].encode_utf16().count() as u64;
    let recognition = spoken(&format!("{before} {after}"), 0.0);
    assert_eq!(transcript.mask_unspoken_sentences(&recognition), 1);
    assert_eq!(transcript.len_utf16(), length);
    assert_eq!(
        transcript.href_for_offset(after_utf16),
        Some("chapter.xhtml")
    );
    assert_eq!(
        transcript
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        format!("{before} {after}")
    );
    assert_eq!(transcript.window(after_utf16, length).text, after);
}

#[test]
fn uncertain_recognition_does_not_remove_spoken_text() {
    let text = "The river reached the old bridge. An older edition added this entire explanation. Tomorrow we cross into the forest.";
    let original = || {
        build_transcript(&[SpineSection {
            href: "chapter.xhtml".into(),
            text: text.into(),
        }])
    };
    let mut full = original();
    assert_eq!(full.mask_unspoken_sentences(&spoken(text, 0.0)), 0);
    let mut missing = spoken(
        "The river reached the old bridge. Tomorrow we cross into the forest.",
        0.0,
    );
    for word in &mut missing[6..] {
        word.start_time += 5.0;
        word.end_time += 5.0;
    }
    let mut gap = original();
    assert_eq!(gap.mask_unspoken_sentences(&missing), 0);
    assert_eq!(gap.text, text);
    missing[6].start_time -= 5.0;
    assert_eq!(gap.mask_unspoken_sentences(&missing), 0);
    assert_eq!(gap.text, text);
    let mut repeated = original();
    let repeated_audio = spoken(
        "The river reached the old bridge. Tomorrow we cross into the forest. Tomorrow we cross into the forest.",
        0.0,
    );
    assert_eq!(repeated.mask_unspoken_sentences(&repeated_audio), 0);
    let mut partial = build_transcript(&[SpineSection {
        href: "chapter.xhtml".into(),
        text: text.replace("bridge.", "bridge,"),
    }]);
    assert_eq!(
        partial.mask_unspoken_sentences(&spoken(
            "The river reached the old bridge. Tomorrow we cross into the forest.",
            0.0
        )),
        0
    );
}

#[test]
fn omissions_do_not_cross_documents_or_unmapped_headings() {
    let mut transcript = build_transcript(&[
        SpineSection {
            href: "a.xhtml".into(),
            text: "The river reached the old bridge. An older edition added".into(),
        },
        SpineSection {
            href: "b.xhtml".into(),
            text: "this entire explanation. Tomorrow we cross into the forest.".into(),
        },
    ]);
    let recognition = spoken(
        "The river reached the old bridge. Tomorrow we cross into the forest.",
        0.0,
    );
    assert_eq!(transcript.mask_unspoken_sentences(&recognition), 0);
    let mut heading = build_transcript(&[SpineSection {
        href: "b.xhtml".into(),
        text: "Tomorrow we cross into the forest.".into(),
    }]);
    heading.prepend_unmapped(
        "The river reached the old bridge. An older edition added this entire explanation",
    );
    assert_eq!(heading.mask_unspoken_sentences(&recognition), 0);
}

fn utf16_end_of(needle: &str) -> u64 {
    let end = WINDOW_TEXT.find(needle).unwrap() + needle.len();
    WINDOW_TEXT[..end].encode_utf16().count() as u64
}

const WINDOW_TEXT: &str = "The cat sat on the mat and looked at the dog. \
The dog barked loudly at the cat! “Go away,” said the cat.\n\n\
Then it rained for the rest of the day and everyone went inside.";

#[test]
fn window_anchor_skips_a_narrated_heading_and_ends_at_a_sentence() {
    let recognized = spoken(
        "A rough map of the battle annotated by the general. \
The cat sat on the mat and looked at the dog. The dog barked loudly at the cat. \
Go away said the cat. Then it rained for the rest of the day",
        0.0,
    );

    let anchor = find_window_anchor(&recognized, WINDOW_TEXT, 0, 1000, 100.0);

    assert!((anchor.lead_in_seconds - 5.0).abs() < 1e-9);
    let end = anchor.end.unwrap();
    assert_eq!(end.text_end_utf16, utf16_end_of("said the cat."));
    assert!((end.seconds - 16.4).abs() < 1e-9);
}

#[test]
fn window_anchor_skips_an_image_heading_when_a_name_is_misrecognized() {
    let transcript = "EIGHT YEARS AGO\n\nGavilar was starting to look worn. \
Dalinar stood at the back of the room.";
    let recognized = spoken(
        "Part four names chapter voices eight years ago Gavallar was starting \
to look worn Dalinar stood at the back of the room",
        0.0,
    );

    let anchor = find_window_anchor(&recognized, transcript, 0, 1000, 100.0);

    assert!((anchor.lead_in_seconds - 2.5).abs() < 1e-9);
    assert!(anchor.end.is_some());
}

#[test]
fn window_anchor_respects_the_latest_time_and_needs_a_sentence_end() {
    let recognized = spoken(
        "The cat sat on the mat and looked at the dog. \
The dog barked loudly at the cat. Go away said the cat.",
        0.0,
    );

    let anchor = find_window_anchor(&recognized, WINDOW_TEXT, 0, 1000, 6.0);
    let end = anchor.end.unwrap();
    assert_eq!(end.text_end_utf16, utf16_end_of("dog."));

    assert!(
        find_window_anchor(&recognized, WINDOW_TEXT, 0, 1000, 3.0)
            .end
            .is_none()
    );
}

#[test]
fn window_anchor_ignores_unrelated_speech() {
    let recognized = spoken("music plays and a narrator hums a tune for a while", 0.0);
    let anchor = find_window_anchor(&recognized, WINDOW_TEXT, 0, 1000, 100.0);
    assert_eq!(anchor.lead_in_seconds, 0.0);
    assert!(anchor.end.is_none());
}

#[test]
fn window_anchor_starts_from_the_text_cursor() {
    let cursor = utf16_end_of("said the cat.\n\n");
    let recognized = spoken(
        "then it rained for the rest of the day and everyone went inside",
        2.0,
    );

    let anchor = find_window_anchor(&recognized, WINDOW_TEXT, cursor, 1000, 100.0);

    assert!((anchor.lead_in_seconds - 2.0).abs() < 1e-9);
    assert_eq!(
        anchor.end.unwrap().text_end_utf16,
        WINDOW_TEXT.encode_utf16().count() as u64
    );
}

#[test]
fn transcript_window_rebases_section_offsets() {
    let sections = vec![
        SpineSection {
            href: "a.html".into(),
            text: "Alpha beta.".into(),
        },
        SpineSection {
            href: "b.html".into(),
            text: "Gamma délta.".into(),
        },
    ];
    let transcript = build_transcript(&sections);
    let start = "Alpha ".encode_utf16().count() as u64;
    let end = "Alpha beta.\n\nGamma dél".encode_utf16().count() as u64;

    let window = transcript.window(start, end);

    assert_eq!(window.text, "beta.\n\nGamma dél");
    assert_eq!(window.href_for_offset(0), Some("a.html"));
    assert_eq!(window.href_for_offset(4), Some("a.html"));
    assert_eq!(window.href_for_offset(5), None);
    assert_eq!(window.href_for_offset(7), Some("b.html"));
    assert_eq!(window.href_for_offset(15), Some("b.html"));
    assert_eq!(window.href_for_offset(16), None);
    assert_eq!(skip_whitespace_utf16(&transcript.text, 11), 13);
}

#[test]
fn sync_map_round_trips() {
    let map = SyncMap {
        version: SYNC_MAP_VERSION,
        mapping_revision: MAPPING_REVISION,
        generator: Some("echogarden".into()),
        generated_at: None,
        precision: Some(PRECISION_SENTENCE.into()),
        recovery_gaps: vec![RecoveryGap {
            start_seconds: 3.25,
            end_seconds: 12.0,
        }],
        fragments: vec![SyncFragment {
            start_seconds: 1.5,
            end_seconds: 3.25,
            href: "text/ch1.xhtml".into(),
            text: "Hello.".into(),
            words: vec![WordTiming(1.5, 3.25, 0, 5)],
        }],
    };
    let json = serde_json::to_string(&map).unwrap();
    let parsed: SyncMap = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.fragments[0].href, "text/ch1.xhtml");
    assert_eq!(parsed.fragments[0].words, vec![WordTiming(1.5, 3.25, 0, 5)]);
    assert_eq!(parsed.recovery_gaps, map.recovery_gaps);
    assert!(json.contains("startSeconds"));
    assert!(json.contains("\"words\":[[1.5,3.25,0,5]]"));
}

#[test]
fn a_version_one_sync_map_still_reads() {
    let json = r#"{"version":1,"generator":"echogarden","fragments":[
        {"startSeconds":1.0,"endSeconds":2.0,"href":"a.xhtml","text":"Hi."}]}"#;
    let parsed: SyncMap = serde_json::from_str(json).unwrap();
    assert_eq!(parsed.fragments.len(), 1);
    assert!(parsed.fragments[0].words.is_empty());
    assert!(parsed.precision.is_none());
    assert!(!serde_json::to_string(&parsed).unwrap().contains("words"));
}

#[test]
fn word_timings_are_placed_inside_the_sentence() {
    let json = r#"[
        { "type": "sentence", "text": "The end, the end.", "startTime": 0.0, "endTime": 2.0,
          "timeline": [
            { "type": "word", "text": "The", "startTime": 0.0, "endTime": 0.4 },
            { "type": "word", "text": "end", "startTime": 0.4, "endTime": 0.9 },
            { "type": "word", "text": "the", "startTime": 1.0, "endTime": 1.3 },
            { "type": "word", "text": "end", "startTime": 1.3, "endTime": 2.0 },
            { "type": "word", "text": "missing", "startTime": 2.0, "endTime": 2.5 }
          ] }
    ]"#;
    let entries = parse_timeline(json).unwrap();
    let transcript = build_transcript(&[SpineSection {
        href: "a.xhtml".into(),
        text: "The end, the end.".into(),
    }]);
    let fragments = fragments_from_timeline(&entries, &transcript, 100.0);
    assert_eq!(
        fragments[0].words,
        vec![
            WordTiming(100.0, 100.4, 0, 3),
            WordTiming(100.4, 100.9, 4, 3),
            WordTiming(101.0, 101.3, 9, 3),
            WordTiming(101.3, 102.0, 13, 3),
        ]
    );
}

#[test]
fn subtractive_roman_chapters_round_trip() {
    for number in 1..=200 {
        let roman = roman_numeral(number);
        assert_eq!(parse_roman_numeral(&roman), Some(number), "{roman}");
    }
    for invalid in ["IIII", "VX", "IC", "Mix", "CCI"] {
        assert_eq!(parse_roman_numeral(invalid), None, "{invalid}");
    }
}

#[test]
fn parse_label_reads_spelled_out_and_roman_numbers() {
    assert_eq!(
        parse_label("Chapter Twelve: The Long Road").number,
        Some(12)
    );
    assert_eq!(parse_label("Chapter twenty-two").number, Some(22));
    assert_eq!(parse_label("Chapter Twenty Two - Owls").number, Some(22));
    assert_eq!(parse_label("Chapter Twenty Two - Owls").key, "owls");
    assert_eq!(parse_label("Chapter XII").number, Some(12));
    assert_eq!(parse_label("XIV. The River").number, Some(14));
    assert_eq!(parse_label("XIV. The River").key, "the river");
    assert_eq!(parse_label("Seven: Nightfall").number, Some(7));
    assert_eq!(parse_label("Ch. 3 - Owl Post").number, Some(3));
    assert_eq!(parse_label("Ch. 3 - Owl Post").key, "owl post");
    assert_eq!(parse_label("Chapter Ivory").number, None);
    assert_eq!(parse_label("Chapter Mix").number, None);
    assert_eq!(parse_label("I Am Legend").number, None);
    assert_eq!(parse_label("Which 12 Days").number, None);
    assert_eq!(parse_label("Chapter IIII").number, None);
    let prefixed = parse_label("Part Four: A Knowledge: 74. A Symbol");
    assert_eq!(prefixed.number, Some(74));
    assert_eq!(prefixed.key, "a symbol");
}

#[test]
fn parse_label_reads_lettered_series_numbers() {
    let spoken = parse_label("Interlude I-3: The Rhythm of the Lost");
    assert_eq!(spoken.number, Some(3));
    assert_eq!(spoken.series, "i");
    assert_eq!(spoken.key, "interlude the rhythm of the lost");
    let written = parse_label("I-3. The Rhythm of the Lost");
    assert_eq!(written.number, Some(3));
    assert_eq!(written.series, "i");
    assert_eq!(written.key, "the rhythm of the lost");
    assert!(label_match_score(&spoken, &written) >= LABEL_MATCH_THRESHOLD);
    let chapter_three = parse_label("3. Momentum");
    assert_eq!(chapter_three.series, "");
    assert_eq!(label_match_score(&spoken, &chapter_three), 0);
    assert_eq!(
        parse_label("Part 1: United - Chapter 003: Momentum").number,
        Some(3)
    );
    assert_eq!(parse_label("Track-01").number, None);
}

#[test]
fn labels_align_in_order_across_repeated_titles() {
    let targets = [
        "Interlude",
        "Chapter 2",
        "Interlude",
        "Chapter 4",
        "Interlude",
    ]
    .iter()
    .map(|title| parse_label(title))
    .collect::<Vec<_>>();
    let items = [
        "Title Page",
        "Interlude",
        "Chapter 2",
        "Interlude",
        "Chapter 4",
        "Interlude",
    ]
    .iter()
    .map(|title| parse_label(title))
    .collect::<Vec<_>>();
    assert_eq!(
        align_labels(&targets, &items, LABEL_MATCH_THRESHOLD),
        vec![Some(1), Some(2), Some(3), Some(4), Some(5)]
    );
}

#[test]
fn unnamed_tracks_fall_back_to_matching_by_position() {
    let targets = [
        "Opening Credits",
        "Track 01",
        "Track 02",
        "Track 03",
        "End Credits",
    ]
    .iter()
    .map(|title| parse_label(title))
    .collect::<Vec<_>>();
    let items = ["Cover", "Copyright", "The Meadow", "The River", "The Sea"]
        .iter()
        .map(|title| parse_label(title))
        .collect::<Vec<_>>();
    assert_eq!(
        match_in_order(&targets, &items),
        vec![None, Some(2), Some(3), Some(4), None]
    );
    let fewer = ["Track 01", "Track 02"]
        .iter()
        .map(|title| parse_label(title))
        .collect::<Vec<_>>();
    assert_eq!(match_in_order(&fewer, &items), vec![None, None]);
}

#[test]
fn track_scopes_skip_a_track_that_matches_nothing() {
    let toc = vec![
        TocEntry {
            title: "Chapter 1: The Meadow".into(),
            spine_index: 1,
        },
        TocEntry {
            title: "Chapter 2: The River".into(),
            spine_index: 2,
        },
    ];
    let titles = vec![
        "Opening Credits".to_string(),
        "01 - The Meadow".to_string(),
        "02 - The River".to_string(),
        "End Credits".to_string(),
    ];
    let scopes = build_track_scopes(&titles, &toc, 4).unwrap();
    assert_eq!(
        scopes,
        vec![
            TrackScope {
                track_index: 1,
                section_range: 1..2
            },
            TrackScope {
                track_index: 2,
                section_range: 2..4
            },
        ]
    );
}

#[test]
fn recognized_runs_are_counted_against_the_text_in_any_order() {
    let text = "“Kaladin,” she said. The storm broke over the plateau at dawn.";
    let heard = spoken("the storm broke over the plateau kaladin she said", 0.0);
    assert_eq!(recognized_runs_in_text(&heard, text), (7, 5));
    assert_eq!(
        recognized_runs_in_text(&spoken("one two", 0.0), text),
        (0, 0)
    );
    assert_eq!(
        recognized_runs_in_text(&spoken("de het een van de", 0.0), text),
        (3, 0)
    );
}

#[test]
fn source_fingerprint_covers_every_alignment_production_module() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut production_files = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let is_rust =
                path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("rs");
            let is_test = path.file_name().and_then(|name| name.to_str()) == Some("tests.rs");
            (is_rust && !is_test).then_some(path)
        })
        .collect::<Vec<_>>();
    production_files.sort();
    assert_eq!(
        SOURCE_FINGERPRINT_PARTS.len(),
        production_files.len(),
        "every non-test file under src/ must be included in SOURCE_FINGERPRINT_PARTS: {production_files:?}"
    );
    for path in &production_files {
        let source = std::fs::read_to_string(path).unwrap();
        assert!(
            SOURCE_FINGERPRINT_PARTS.contains(&source.as_str()),
            "missing {} from alignment::SOURCE_FINGERPRINT_PARTS",
            path.display()
        );
    }
}
