use super::*;

fn paperback() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (path, xml) in [
        (
            "META-INF/container.xml",
            r#"<!DOCTYPE container><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path='OPS/book.opf' media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "OPS/book.opf",
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="book">
        <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf"><dc:creator opf:role="aut" opf:file-as="Author, Example">Example Author</dc:creator><dc:title>Test</dc:title><dc:identifier id="book" opf:scheme="local">test</dc:identifier><dc:language>en</dc:language></metadata>
        <manifest><item id='ch' media-type='application/xhtml+xml' href='./text/Part%20%231/ch%26one.xhtml'></item><item id='afterword' media-type='application/xhtml+xml' href='text/afterword.xhtml'/></manifest><spine><itemref idref='ch'/><itemref idref='afterword'/></spine></package>"#,
        ),
        (
            "OPS/text/Part #1/ch&one.xhtml",
            r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd"><html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title></head><body><p>F<![CDATA[ir]]>st. <em id="italic">H&eacute;llo &amp; welcome.</em> Again &amp;eacute;. <![CDATA[Again]]> &amp;eacute;.</p></body></html>"#,
        ),
        (
            "OPS/text/afterword.xhtml",
            r#"<!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml"><head><title>About</title></head><body><p title="A&nbsp;B">A&nbsp;B</p><!-- &nbsp; --></body></html>"#,
        ),
    ] {
        writer
            .start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        let xml = xml.replace(
            "</body>",
            &format!("<p>{}</p></body>", "Unmapped text. ".repeat(180)),
        );
        writer.write_all(xml.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[tokio::test]
async fn readalong_export_splits_track_clocks_and_keeps_original_text_and_audio() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let folder = server.library_root.join("Book 00");
    std::fs::create_dir(&folder).unwrap();
    let demo_audio =
        FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../web/public/demo/alice/alice-demo.mp3");
    for name in ["01.mp3", "02.mp3"] {
        std::fs::copy(&demo_audio, folder.join(name)).unwrap();
    }
    server
        .add_companions_to_first_book(&owner, &[("Book 00.epub", paperback())])
        .await;
    let books = server.get("/api/books", &owner).await.json();
    let id = books[0]["id"].as_str().unwrap();
    let endpoint = format!("/api/books/{id}/readalong.epub");
    assert_eq!(
        server.get(&endpoint, &owner).await.status,
        StatusCode::NOT_FOUND
    );
    let boundary = books[0]["tracks"][0]["durationSeconds"].as_f64().unwrap();
    let mut map = serde_json::json!({"version":1, "fragments":[
        {"href":"./text/Part%20%231/ch%26one.xhtml","text":"First. H&eacute;llo & welcome.","startSeconds":boundary - 2.0,"endSeconds":boundary+1.5},
        {"href":"./text/Part%20%231/ch%26one.xhtml","text":"Again &eacute;.","startSeconds":boundary+2.0,"endSeconds":boundary+3.0},
        {"href":"./text/Part%20%231/ch%26one.xhtml","text":"Again &eacute;.","startSeconds":boundary+4.0,"endSeconds":boundary+5.0}
    ], "recoveryGaps":[{"startSeconds":boundary+2.5,"endSeconds":boundary+2.75}]});
    server
        .add_companions_to_first_book(
            &owner,
            &[("Book 00.sync.json", map.to_string().into_bytes())],
        )
        .await;
    let reader = server.add_reader(&owner, "listener").await;
    let shelf = server.get("/api/books", &reader).await.json();
    assert_eq!(shelf[0]["syncFile"]["readalongExportUrl"], endpoint);
    let response = server
        .send(
            Request::builder()
                .uri(format!(
                    "{endpoint}?token={}",
                    media_token_for_session(&reader)
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(
        response.header(header::CONTENT_TYPE),
        "application/epub+zip"
    );
    assert!(
        response
            .header(header::CONTENT_DISPOSITION)
            .ends_with(".epub")
    );
    let mut zip = zip::ZipArchive::new(io::Cursor::new(response.body)).unwrap();
    assert_eq!(zip.by_index(0).unwrap().name().unwrap(), "mimetype");
    let audio = std::fs::read(&demo_audio).unwrap();
    for track in [0, 1] {
        let mut bytes = Vec::new();
        zip.by_name(&format!("OPS/ol-readalong-1/audio-{track}.mp3"))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes.len(), audio.len());
        assert!(bytes == audio);
    }
    let mut read = |path: &str| {
        let mut xml = String::new();
        zip.by_name(path).unwrap().read_to_string(&mut xml).unwrap();
        xml
    };
    let chapter = read("OPS/text/Part #1/ch&one.xhtml");
    let doc = roxmltree::Document::parse(&chapter).unwrap();
    let texts: Vec<String> = doc
        .descendants()
        .filter(|n| n.has_tag_name("span") && n.has_children())
        .map(|n| {
            n.descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect()
        })
        .collect();
    assert_eq!(
        texts,
        [
            "First. Héllo & welcome.",
            "Again &eacute;.",
            "Again &eacute;."
        ]
    );
    assert_eq!(
        doc.descendants()
            .filter(|n| n.attribute("id") == Some("italic"))
            .count(),
        1
    );
    let paragraph = doc.descendants().find(|n| n.has_tag_name("p")).unwrap();
    let paragraph_text: String = paragraph
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(
        paragraph_text,
        "First. Héllo & welcome. Again &eacute;. Again &eacute;."
    );
    let smil = read("OPS/ol-readalong-1/0.smil");
    let smil = roxmltree::Document::parse(&smil).unwrap();
    let mut mapped = Vec::new();
    let mut last_clip = ("audio-0.mp3", "00:00:00.000");
    for par in smil.descendants().filter(|n| n.has_tag_name("par")) {
        let audio = par.children().find(|n| n.has_tag_name("audio")).unwrap();
        let text = par.children().find(|n| n.has_tag_name("text")).unwrap();
        let src = audio.attribute("src").unwrap();
        let start = audio.attribute("clipBegin").unwrap();
        let end = audio.attribute("clipEnd").unwrap();
        if last_clip.0 != src {
            assert_eq!(
                (last_clip.0, src, start),
                ("audio-0.mp3", "audio-1.mp3", "00:00:00.000")
            );
        } else {
            assert_eq!(start, last_clip.1);
        }
        last_clip = (src, end);
        let (document, target) = text.attribute("src").unwrap().split_once('#').unwrap();
        assert_eq!(document, "../text/Part%20%231/ch%26one.xhtml");
        assert!(doc.descendants().any(|n| n.attribute("id") == Some(target)));
        if target.contains("-sentence-") {
            mapped.push((src, start, end));
        }
    }
    assert_eq!(mapped.len(), 5);
    assert_eq!(mapped[1], ("audio-1.mp3", "00:00:00.000", "00:00:01.500"));
    assert_eq!(mapped[2].2, "00:00:02.500");
    assert_eq!(mapped[3].1, "00:00:02.750");
    let afterword = read("OPS/text/afterword.xhtml");
    assert!(afterword.contains("<!-- &nbsp; -->"));
    let afterword = roxmltree::Document::parse(&afterword).unwrap();
    assert!(
        afterword
            .descendants()
            .any(|n| n.attribute("title") == Some("A\u{a0}B") && n.text() == Some("A\u{a0}B"))
    );
    let opf = read("OPS/book.opf");
    let opf = roxmltree::Document::parse(&opf).unwrap();
    let author = opf
        .descendants()
        .find(|n| n.has_tag_name("creator"))
        .unwrap();
    assert_eq!(author.text(), Some("Example Author"));
    let target = format!("#{}", author.attribute("id").unwrap());
    for (property, value) in [("role", "aut"), ("file-as", "Author, Example")] {
        assert!(
            opf.descendants()
                .any(|n| n.attribute("refines") == Some(target.as_str())
                    && n.attribute("property") == Some(property)
                    && n.text() == Some(value))
        );
    }
    assert!(
        opf.descendants()
            .any(|n| n.attribute("properties") == Some("nav"))
    );
    assert!(
        opf.descendants()
            .any(|n| n.attribute("media-overlay") == Some("ol-readalong-1-s0"))
    );
    let reader_id = server.get("/api/auth/me", &reader).await.json();
    let reader_id = reader_id["id"].as_str().unwrap();
    assert_eq!(
        server
            .send_json(
                "PUT",
                &format!("/api/users/{reader_id}/book-access"),
                &owner,
                serde_json::json!({"allowedBookIds":[]})
            )
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        server.get(&endpoint, &reader).await.status,
        StatusCode::NOT_FOUND
    );
    map["fragments"][0]["text"] = "Different edition".into();
    std::fs::write(folder.join("Book 00.sync.json"), map.to_string()).unwrap();
    assert_eq!(
        server.get(&endpoint, &owner).await.status,
        StatusCode::BAD_REQUEST
    );
}

/// A server with one book to export, and the address of its export: an archive
/// of several download chunks.
async fn server_with_export() -> (TestServer, String, String) {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let folder = server.library_root.join("Book 00");
    std::fs::create_dir(&folder).unwrap();
    let demo_audio =
        FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../web/public/demo/alice/alice-demo.mp3");
    for name in ["01.mp3", "02.mp3"] {
        std::fs::copy(&demo_audio, folder.join(name)).unwrap();
    }
    server
        .add_companions_to_first_book(&owner, &[("Book 00.epub", paperback())])
        .await;
    let map = serde_json::json!({"version":1, "fragments":[
        {"href":"./text/Part%20%231/ch%26one.xhtml","text":"First. H&eacute;llo & welcome.","startSeconds":1.0,"endSeconds":2.0}
    ]});
    server
        .add_companions_to_first_book(
            &owner,
            &[("Book 00.sync.json", map.to_string().into_bytes())],
        )
        .await;
    let books = server.get("/api/books", &owner).await.json();
    let id = books[0]["id"].as_str().unwrap();
    let uri = format!("/api/books/{id}/readalong.epub");
    (server, owner, uri)
}

/// The export holds the same download slot, and an archive as large as the
/// book, as a book download, so a client that stops taking it must not keep
/// either.
#[tokio::test]
async fn a_readalong_export_has_a_total_time_limit() {
    let (server, owner, uri) = server_with_export().await;
    super::catalogue_and_security::occasional_chunks_do_not_renew_an_archive(&server, &uri, &owner)
        .await;
}

#[tokio::test]
async fn a_stalled_readalong_export_gives_up_its_slot_and_archive() {
    let (server, owner, uri) = server_with_export().await;
    super::catalogue_and_security::a_stalled_download_lets_go(&server, &uri, &owner).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_readalong_export_releases_its_slot_before_the_last_bytes_arrive() {
    let (server, owner, uri) = server_with_export().await;
    super::catalogue_and_security::a_finished_download_has_freed_its_slot(&server, &uri, &owner)
        .await;
}

/// Exports a one-chapter book whose map has one sentence, and answers with the chapter as it was written.
async fn exported_chapter(chapter: &str, sentence: &str) -> Result<String, String> {
    let options = || {
        // What the `zip` program adds to every file: its owner and times.
        let mut options = zip::write::FullFileOptions::default();
        options
            .add_extra_field(0x7875, vec![1, 4, 232, 3, 0, 0, 4, 232, 3, 0, 0], false)
            .unwrap();
        options
    };
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (path, xml) in [
        (
            "META-INF/container.xml",
            r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "book.opf",
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Test</dc:title><dc:identifier id="book">test</dc:identifier><dc:language>en</dc:language></metadata><manifest><item id="ch" media-type="application/xhtml+xml" href="one.xhtml"/><item id="css" media-type="text/css" href="book.css"/></manifest><spine><itemref idref="ch"/></spine></package>"#,
        ),
        ("one.xhtml", chapter),
        ("book.css", "p { margin: 0 }"),
    ] {
        writer.start_file(path, options()).unwrap();
        writer.write_all(xml.as_bytes()).unwrap();
    }
    let epub = writer.finish().unwrap().into_inner();

    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let folder = server.library_root.join("Book 00");
    std::fs::create_dir(&folder).unwrap();
    std::fs::copy(
        FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../web/public/demo/alice/alice-demo.mp3"),
        folder.join("01.mp3"),
    )
    .unwrap();
    let map = serde_json::json!({"version":1, "fragments":[
        {"href":"one.xhtml","text":sentence,"startSeconds":1.0,"endSeconds":2.0}
    ]});
    server
        .add_companions_to_first_book(
            &owner,
            &[
                ("Book 00.epub", epub),
                ("Book 00.sync.json", map.to_string().into_bytes()),
            ],
        )
        .await;
    let books = server.get("/api/books", &owner).await.json();
    let id = books[0]["id"].as_str().unwrap();
    let response = server
        .get(&format!("/api/books/{id}/readalong.epub"), &owner)
        .await;
    if response.status != StatusCode::OK {
        return Err(response.text());
    }
    let mut zip = zip::ZipArchive::new(io::Cursor::new(response.body)).unwrap();
    assert!(zip.by_name("book.css").is_ok());
    let mut xml = String::new();
    zip.by_name("one.xhtml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    Ok(xml)
}

#[tokio::test]
async fn a_readalong_export_keeps_named_characters_after_a_byte_order_mark() {
    let filler = "Unmapped text. ".repeat(180);
    let chapter = format!(
        "\u{feff}<?xml version=\"1.0\"?>\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\"><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>One</title></head><body><p>The &oelig;uvre of &Omega;.</p><p>{filler}</p></body></html>"
    );
    let written = exported_chapter(&chapter, "The œuvre of Ω.").await.unwrap();
    let doc = roxmltree::Document::parse(&written).unwrap();
    let sentence = doc
        .descendants()
        .find(|n| n.has_tag_name("span") && n.has_children())
        .unwrap();
    assert_eq!(sentence.text(), Some("The œuvre of Ω."));
    assert!(written.ends_with("</body></html>"));
}

#[tokio::test]
async fn a_readalong_export_refuses_elements_nested_without_end() {
    let filler = "Unmapped text. ".repeat(180);
    let nested = |depth: usize| {
        format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>One</title></head><body>{}<p>First.</p>{}<p>{filler}</p></body></html>",
            "<div>".repeat(depth),
            "</div>".repeat(depth)
        )
    };
    assert!(exported_chapter(&nested(250), "First.").await.is_ok());
    let error = exported_chapter(&nested(20_000), "First.")
        .await
        .unwrap_err();
    assert!(error.contains("nested too deeply"), "{error}");
}
