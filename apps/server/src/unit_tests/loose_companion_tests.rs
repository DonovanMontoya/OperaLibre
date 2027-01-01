use super::property_tests::property_config;
use crate::*;
use proptest::prelude::*;

/// The rule for a loose book, checked file by file: every file of one kind
/// whose name matches the audio or the title, in natural order.
fn matching_files(
    files: &[PathBuf],
    book: &FsPath,
    title: &str,
    unnamed: bool,
    stem: impl Fn(&FsPath) -> Option<&str>,
) -> Vec<PathBuf> {
    let audio = book
        .file_stem()
        .and_then(|name| name.to_str())
        .map(normalize_match_key);
    let title = normalize_match_key(title);
    let mut found = files
        .iter()
        .filter(|path| {
            stem(path).map(normalize_match_key).is_some_and(|key| {
                (unnamed || !key.is_empty()) && (Some(&key) == audio.as_ref() || key == title)
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    found.sort_by_key(|path| natural_path_key(path));
    found
}

fn document_stem(path: &FsPath) -> Option<&str> {
    is_document(path)
        .then(|| path.file_stem()?.to_str())
        .flatten()
}

fn map_stem(path: &FsPath) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    name.to_ascii_lowercase()
        .ends_with(SYNC_SIDECAR_SUFFIX)
        .then(|| &name[..name.len() - SYNC_SIDECAR_SUFFIX.len()])
        .filter(|stem| !stem.is_empty())
}

/// Every loose book finds what the rule says, with one listing for them all.
fn check(root: &FsPath, books: &[(PathBuf, String)]) {
    let mut shared = DirectoryFiles::default();
    let files = shared.non_audio_files(root).to_vec();
    for (book, title) in books {
        let audio = std::slice::from_ref(book);
        assert_eq!(
            discover_candidates(
                book,
                audio,
                title,
                None,
                &mut NormalizedCovers::default(),
                &mut shared,
            ),
            matching_files(&files, book, title, false, document_stem),
            "documents of {book:?} titled {title:?} among {files:?}"
        );
        assert_eq!(
            find_sync_sidecar(book, audio, title, &mut shared),
            matching_files(&files, book, title, true, map_stem)
                .into_iter()
                .next(),
            "map of {book:?} titled {title:?} among {files:?}"
        );
    }
}

/// Short names that often fold to the same key, or to nothing.
fn stem() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "[aAbB .,_!-]{1,4}",
        1 => "[aAßſΣσςİıéÉ ]{1,3}",
        1 => "(cover|Folder|A)( b|\\.sync|\\.metadata)?",
    ]
}

proptest! {
    #![proptest_config(property_config())]

    #[test]
    fn loose_books_find_exactly_the_files_named_for_them(
        side_files in prop::collection::vec(
            (stem(), prop_oneof![
                "(epub|EPUB|pdf|txt|html|jpg|PNG|xyz)".prop_map(|ext| format!(".{ext}")),
                "\\.(sync|SYNC)\\.(json|JSON)",
            ]),
            0..24,
        ),
        books in prop::collection::vec((stem(), prop_oneof![stem(), Just(String::new())]), 1..8),
    ) {
        let root = tempfile::tempdir().unwrap();
        for (stem, ending) in side_files {
            // Some systems refuse names such as "a .epub"; the rest still count.
            let _ = std::fs::write(root.path().join(stem + &ending), b"x");
        }
        let books = books
            .into_iter()
            .map(|(stem, title)| (root.path().join(stem + ".mp3"), title))
            .collect::<Vec<_>>();
        check(root.path(), &books);
    }
}

#[test]
fn loose_books_share_files_and_keep_their_order() {
    let root = tempfile::tempdir().unwrap();
    for name in [
        "Tag Title.pdf",
        "book one.epub",
        "Book, One.EPUB",
        "BOOK ONE.epub",
        "Book One.jpg",
        "Book One.sync.json",
        "a Tag Title.epub",
        "Tag-- Title.epub",
        "...!.epub",
        "...!.sync.json",
    ] {
        std::fs::write(root.path().join(name), b"x").unwrap();
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        for name in [&b"Book One\xff.epub"[..], b"Book One\xff.mp3"] {
            let name = std::ffi::OsStr::from_bytes(name);
            std::fs::write(root.path().join(name), b"x").unwrap();
        }
    }
    let books = vec![
        (root.path().join("Book One.mp3"), "Tag Title".to_string()),
        (root.path().join("Book One.m4b"), "Book One".to_string()),
        // Nothing of this title is left to match by.
        (root.path().join("Other.mp3"), "???".to_string()),
    ];
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"Book One\xff.mp3");
        check(
            root.path(),
            &[(root.path().join(name), "Tag Title".to_string())],
        );
    }
    check(root.path(), &books);

    let found = discover_candidates(
        &books[0].0,
        std::slice::from_ref(&books[0].0),
        &books[0].1,
        None,
        &mut NormalizedCovers::default(),
        &mut DirectoryFiles::default(),
    );
    assert!(found.contains(&root.path().join("Tag Title.pdf")));
    assert!(found.contains(&root.path().join("book one.epub")));
    assert!(!found.contains(&root.path().join("Book One.jpg")));
    assert!(!found.contains(&root.path().join("...!.epub")));
}

#[test]
fn a_loose_book_does_not_go_through_its_neighbours_files() {
    let root = tempfile::tempdir().unwrap();
    for index in 0..500 {
        for ending in ["jpg", "epub", "sync.json"] {
            let name = format!("Some Book {index}.{ending}");
            std::fs::write(root.path().join(name), b"x").unwrap();
        }
    }
    let mut listings = DirectoryFiles::default();
    let mut find = |index: usize| {
        let book = root.path().join(format!("Some Book {index}.mp3"));
        let audio = std::slice::from_ref(&book);
        let title = format!("Some Book {index}");
        let documents = discover_candidates(
            &book,
            audio,
            &title,
            None,
            &mut NormalizedCovers::default(),
            &mut listings,
        );
        let map = find_sync_sidecar(&book, audio, &title, &mut listings);
        (documents.len(), map.is_some())
    };
    // The first book lists the folder for all of them.
    assert_eq!(find(0), (1, true));
    let (found, allocated) = crate::test_alloc::allocated_bytes(|| find(1));
    assert_eq!(found, (1, true));
    assert!(
        allocated < 16 * 1024,
        "one more book among 500 allocated {allocated} bytes"
    );
}
