pub use epub_text::{
    EPUB_TEXT_BYTES, EpubDocument, SpineSection, TocEntry, html_to_text, parse_epub_archive,
    parse_epub_archive_within,
};

#[cfg(test)]
pub fn parse_epub(bytes: &[u8]) -> anyhow::Result<EpubDocument> {
    parse_epub_archive(&mut zip::ZipArchive::new(std::io::Cursor::new(bytes))?)
}

pub fn parse_epub_file(path: &std::path::Path) -> anyhow::Result<EpubDocument> {
    parse_epub_file_within(path, EPUB_TEXT_BYTES)
}

pub(crate) fn parse_epub_file_within(
    path: &std::path::Path,
    text_bytes: u64,
) -> anyhow::Result<EpubDocument> {
    parse_epub_archive_within(
        &mut crate::util::open_zip_file(std::fs::File::open(path)?)?,
        text_bytes.min(EPUB_TEXT_BYTES),
    )
}

#[cfg(test)]
pub(crate) fn build_test_epub() -> Vec<u8> {
    build_test_epub_with_text(
        "<h1>Chapter 1</h1><p>The meadow was quiet. Bees drifted between flowers.</p>",
        "<h1>Chapter 2</h1><p>The river ran fast &amp; cold.</p>",
    )
}

#[cfg(test)]
pub(crate) fn build_test_epub_with_text(chapter_one: &str, chapter_two: &str) -> Vec<u8> {
    build_test_epub_with_chapters(&[
        ("Chapter 1: The Meadow", chapter_one),
        ("Chapter 2: The River", chapter_two),
    ])
}

#[cfg(test)]
pub(crate) fn build_test_epub_with_chapters(chapters: &[(&str, &str)]) -> Vec<u8> {
    build_test_epub_in_language(chapters, None)
}

#[cfg(test)]
pub(crate) fn build_test_epub_in_language(
    chapters: &[(&str, &str)],
    language: Option<&str>,
) -> Vec<u8> {
    use std::io::Write;
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options: zip::write::SimpleFileOptions = Default::default();
        writer.start_file("mimetype", options).unwrap();
        writer.write_all(b"application/epub+zip").unwrap();
        writer
            .start_file("META-INF/container.xml", options)
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?><container><rootfiles>
                <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
                </rootfiles></container>"#,
            )
            .unwrap();
        let items = (1..=chapters.len())
            .map(|n| format!(r#"<item id="c{n}" href="text/ch{n}.xhtml" media-type="application/xhtml+xml"/>"#))
            .collect::<String>();
        let spine = (1..=chapters.len())
            .map(|n| format!(r#"<itemref idref="c{n}"/>"#))
            .collect::<String>();
        let metadata = language
            .map(|language| format!("<metadata><dc:language>{language}</dc:language></metadata>"))
            .unwrap_or_default();
        writer.start_file("OEBPS/content.opf", options).unwrap();
        writer
            .write_all(
                format!(
                    r#"<?xml version="1.0"?><package>{metadata}<manifest>
                <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
                {items}
                <item id="css" href="style.css" media-type="text/css"/>
                <item id="map" href="images/map.png" media-type="image/png"/>
                </manifest><spine>{spine}</spine></package>"#
                )
                .as_bytes(),
            )
            .unwrap();
        let toc = chapters
            .iter()
            .enumerate()
            .map(|(index, (title, _))| {
                format!(
                    r#"<li><a href="text/ch{}.xhtml">{title}</a></li>"#,
                    index + 1
                )
            })
            .collect::<String>();
        writer.start_file("OEBPS/nav.xhtml", options).unwrap();
        writer
            .write_all(
                format!(r#"<html><body><nav epub:type="toc"><ol>{toc}</ol></nav></body></html>"#)
                    .as_bytes(),
            )
            .unwrap();
        for (index, (_, body)) in chapters.iter().enumerate() {
            let head = if index == 0 {
                "<head><title>Ignored</title><style>p{}</style></head>"
            } else {
                ""
            };
            writer
                .start_file(format!("OEBPS/text/ch{}.xhtml", index + 1), options)
                .unwrap();
            writer
                .write_all(format!("<html>{head}<body>{body}</body></html>").as_bytes())
                .unwrap();
        }
        writer.finish().unwrap();
    }
    buffer.into_inner()
}
