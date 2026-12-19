use std::collections::HashMap;
use std::io::Read;

pub(super) const MAX_EPUB_DOCUMENT_TAGS: usize = 100_000;

#[derive(Debug, Clone)]
pub struct SpineSection {
    pub href: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct TocEntry {
    pub title: String,
    pub spine_index: usize,
}

#[derive(Debug)]
pub struct EpubDocument {
    pub sections: Vec<SpineSection>,
    pub toc: Vec<TocEntry>,
    pub image_count: usize,
    pub language: Option<String>,
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn parse_epub(bytes: &[u8]) -> anyhow::Result<EpubDocument> {
    parse_epub_archive(&mut zip::ZipArchive::new(std::io::Cursor::new(bytes))?)
}

pub const EPUB_TEXT_BYTES: u64 = 64 * 1024 * 1024;

/// Opens an EPUB (or any ZIP) read from disk.
///
/// `ZipArchive::new` first searches for bytes prepended to the archive, and
/// that search reads the whole file in small pieces, on every chapter, image,
/// and stylesheet the reader requests. EPUBs start at byte zero, so try that
/// first and fall back to the full search for any archive that does not.
pub fn open_zip_file(
    file: std::fs::File,
) -> zip::result::ZipResult<zip::ZipArchive<std::fs::File>> {
    let config = zip::read::Config {
        archive_offset: zip::read::ArchiveOffset::Known(0),
    };
    zip::ZipArchive::with_config(config, file.try_clone()?).or_else(|_| zip::ZipArchive::new(file))
}

pub fn parse_epub_file(path: &std::path::Path) -> anyhow::Result<EpubDocument> {
    parse_epub_file_within(path, EPUB_TEXT_BYTES)
}

fn parse_epub_file_within(path: &std::path::Path, text_bytes: u64) -> anyhow::Result<EpubDocument> {
    parse_epub_archive_within(
        &mut open_zip_file(std::fs::File::open(path)?)?,
        text_bytes.min(EPUB_TEXT_BYTES),
    )
}

pub fn parse_epub_archive<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> anyhow::Result<EpubDocument> {
    parse_epub_archive_within(archive, EPUB_TEXT_BYTES)
}

pub fn parse_epub_archive_within<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    mut remaining: u64,
) -> anyhow::Result<EpubDocument> {
    let container = read_zip_text(archive, "META-INF/container.xml", &mut remaining)?
        .ok_or_else(|| anyhow::anyhow!("EPUB is missing META-INF/container.xml"))?;
    let opf_path = find_tags(&container, "rootfile")
        .iter()
        .find_map(|tag| attr_value(tag, "full-path"))
        .ok_or_else(|| anyhow::anyhow!("EPUB container.xml has no rootfile full-path"))?;
    let opf = read_zip_text(archive, &opf_path, &mut remaining)?
        .ok_or_else(|| anyhow::anyhow!("EPUB package document `{opf_path}` was not found"))?;
    let opf_dir = parent_dir(&opf_path);

    struct ManifestItem {
        href: String,
        media_type: String,
        properties: String,
    }
    let mut manifest = HashMap::new();
    for tag in find_tags(&opf, "item") {
        let (Some(id), Some(href)) = (attr_value(&tag, "id"), attr_value(&tag, "href")) else {
            continue;
        };
        manifest.insert(
            id,
            ManifestItem {
                href,
                media_type: attr_value(&tag, "media-type").unwrap_or_default(),
                properties: attr_value(&tag, "properties").unwrap_or_default(),
            },
        );
    }

    let mut sections = Vec::new();
    let mut section_paths = HashMap::new();
    for tag in find_tags(&opf, "itemref") {
        let Some(idref) = attr_value(&tag, "idref") else {
            continue;
        };
        if attr_value(&tag, "linear").as_deref() == Some("no") {
            continue;
        }
        let Some(item) = manifest.get(&idref) else {
            continue;
        };
        if !item.media_type.contains("html") {
            continue;
        }
        let document_path = resolve_href(&opf_dir, &item.href);
        let Some(document) = read_zip_text(archive, &document_path, &mut remaining)? else {
            continue;
        };
        let (text, trailing_images) = extract_html(&document, Some(MAX_EPUB_DOCUMENT_TAGS))?;
        section_paths.insert(document_path, sections.len());
        sections.push(SpineSection {
            href: item.href.clone(),
            text,
        });
        for _ in 0..trailing_images {
            sections.push(SpineSection {
                href: item.href.clone(),
                text: String::new(),
            });
        }
    }

    let mut toc_links = Vec::new();
    let nav_item = manifest
        .values()
        .find(|item| item.properties.split_whitespace().any(|p| p == "nav"));
    if let Some(nav_item) = nav_item {
        let nav_path = resolve_href(&opf_dir, &nav_item.href);
        if let Some(nav_document) = read_zip_text(archive, &nav_path, &mut remaining)? {
            let nav_dir = parent_dir(&nav_path);
            toc_links = parse_nav_links(&nav_document, &nav_dir);
        }
    }
    {
        let ncx_item = manifest
            .values()
            .find(|item| item.media_type == "application/x-dtbncx+xml");
        if let Some(ncx_item) = ncx_item {
            let ncx_path = resolve_href(&opf_dir, &ncx_item.href);
            if let Some(ncx_document) = read_zip_text(archive, &ncx_path, &mut remaining)? {
                let ncx_dir = parent_dir(&ncx_path);
                for link in parse_ncx_links(&ncx_document, &ncx_dir) {
                    if !toc_links.iter().any(|(path, _)| *path == link.0) {
                        toc_links.push(link);
                    }
                }
            }
        }
    }

    let mut toc: Vec<_> = toc_links
        .into_iter()
        .filter_map(|(path, title)| {
            let spine_index = *section_paths.get(&path)?;
            Some(TocEntry { title, spine_index })
        })
        .collect();
    toc.sort_by_key(|entry| entry.spine_index);
    let image_count = manifest
        .values()
        .filter(|item| item.media_type.starts_with("image/"))
        .count();

    let language = element_text(&opf, "dc:language")
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());

    Ok(EpubDocument {
        sections,
        toc,
        language,
        image_count,
    })
}

fn element_text(xml: &str, name: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let start = lower.find(&open)?;
    let body_start = start + lower[start..].find('>')? + 1;
    let body_end = body_start + lower[body_start..].find(&close)?;
    Some(strip_tags(&xml[body_start..body_end]))
}

pub(super) fn read_zip_text<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    path: &str,
    remaining: &mut u64,
) -> anyhow::Result<Option<String>> {
    let Some(index) = archive
        .index_for_name(path)
        .or_else(|| archive.index_for_name(&percent_decode(path)))
    else {
        return Ok(None);
    };
    let file = archive.by_index(index)?;
    let limit = (*remaining).min(8 * 1024 * 1024);
    anyhow::ensure!(file.size() <= limit, "EPUB text exceeds the reading limit.");
    let mut contents = String::new();
    file.take(limit + 1).read_to_string(&mut contents)?;
    anyhow::ensure!(
        contents.len() as u64 <= limit,
        "EPUB text exceeds the reading limit."
    );
    *remaining -= contents.len() as u64;
    Ok(Some(contents))
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[..index].to_string(),
        None => String::new(),
    }
}

fn resolve_href(base_dir: &str, href: &str) -> String {
    let href = href.split(['#', '?']).next().unwrap_or("");
    let href = percent_decode(href);
    let mut segments: Vec<&str> = if base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').collect()
    };
    for segment in href.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn find_tags(xml: &str, name: &str) -> Vec<String> {
    let mut results = Vec::new();
    let lower = xml.to_ascii_lowercase();
    let mut search_from = 0;
    let open = format!("<{name}");
    while let Some(found) = lower[search_from..].find(&open) {
        let start = search_from + found;
        let after = start + open.len();
        let boundary = lower.as_bytes().get(after).copied();
        if !matches!(
            boundary,
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r') | Some(b'/') | Some(b'>')
        ) {
            search_from = after;
            continue;
        }
        let Some(end) = xml[after..].find('>') else {
            break;
        };
        results.push(xml[after..after + end].trim_end_matches('/').to_string());
        search_from = after + end + 1;
    }
    results
}

fn attr_value(tag_body: &str, name: &str) -> Option<String> {
    let lower = tag_body.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(found) = lower[search_from..].find(name) {
        let start = search_from + found;
        let boundary_ok =
            start == 0 || matches!(lower.as_bytes()[start - 1], b' ' | b'\t' | b'\n' | b'\r');
        let rest = tag_body[start + name.len()..].trim_start();
        if boundary_ok && rest.starts_with('=') {
            let rest = rest[1..].trim_start();
            let quote = rest.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &rest[1..];
                let end = inner.find(quote)?;
                return Some(decode_entities(&inner[..end]));
            }
        }
        search_from = start + name.len();
    }
    None
}

const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "br",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "tr",
    "blockquote",
    "section",
    "article",
    "aside",
    "figure",
    "figcaption",
    "header",
    "footer",
    "hr",
    "table",
    "ul",
    "ol",
    "dd",
    "dt",
    "nav",
    "title",
];

pub fn html_to_text(document: &str) -> String {
    extract_html(document, None)
        .expect("text extraction without a tag limit cannot fail")
        .0
}

pub(super) fn extract_html(
    document: &str,
    tag_limit: Option<usize>,
) -> anyhow::Result<(String, usize)> {
    let lower = document.to_ascii_lowercase();
    let body_start = lower.find("<body");
    let body = &document[body_start.unwrap_or(0)..];
    let lower = &lower[body_start.unwrap_or(0)..];

    let mut out = String::new();
    let mut trailing_images: usize = 0;
    let mut tag_count = 0;
    let mut missing_close = [false; 3];
    let mut pending_break = false;
    let mut pending_space = false;
    let mut chars = body.char_indices().peekable();
    let bytes = body;

    while let Some((index, ch)) = chars.next() {
        if ch != '<' {
            for piece in decode_entity_at(bytes, index, &mut chars, ch).chars() {
                if piece.is_whitespace() {
                    pending_space = true;
                } else {
                    trailing_images = 0;
                    if pending_break && !out.is_empty() {
                        out.push_str("\n\n");
                    } else if pending_space && !out.is_empty() && !out.ends_with('\n') {
                        out.push(' ');
                    }
                    pending_break = false;
                    pending_space = false;
                    out.push(piece);
                }
            }
            continue;
        }

        tag_count += 1;
        anyhow::ensure!(
            tag_limit.is_none_or(|limit| tag_count <= limit),
            "EPUB spine document contains too many markup tags."
        );

        if bytes[index..].starts_with("<!--") {
            if let Some(end) = bytes[index..].find("-->") {
                skip_to(&mut chars, index + end + 3);
                continue;
            }
            break;
        }

        let Some(end) = bytes[index..].find('>') else {
            break;
        };
        let tag = &bytes[index + 1..index + end];
        let tag_name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_lowercase();

        if body_start.is_some()
            && !tag.starts_with('/')
            && matches!(tag_name.as_str(), "img" | "svg")
            && matches!(
                body.as_bytes().get(index + 1 + tag_name.len()),
                Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
            )
        {
            trailing_images += 1;
        }

        if let Some(kind) = ["script", "style", "head"]
            .iter()
            .position(|name| *name == tag_name && !tag.starts_with('/'))
            .filter(|kind| !missing_close[*kind])
        {
            let close = format!("</{tag_name}");
            let search_start = index + end + 1;
            if let Some(close_at) = lower[search_start..].find(&close) {
                let after_close = search_start + close_at;
                if let Some(close_end) = bytes[after_close..].find('>') {
                    skip_to(&mut chars, after_close + close_end + 1);
                    continue;
                }
            }
            missing_close[kind] = true;
        }

        if BLOCK_TAGS.contains(&tag_name.as_str()) {
            pending_break = true;
        }
        skip_to(&mut chars, index + end + 1);
    }

    if out.is_empty() {
        trailing_images = trailing_images.saturating_sub(1);
    }
    Ok((out, trailing_images))
}

fn skip_to(chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>, target: usize) {
    while let Some((index, _)) = chars.peek() {
        if *index >= target {
            break;
        }
        chars.next();
    }
}

fn decode_entity_at(
    bytes: &str,
    index: usize,
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    ch: char,
) -> String {
    if ch != '&' {
        return ch.to_string();
    }
    let rest = &bytes[index..];
    let Some(end) = find_entity_terminator(rest) else {
        return ch.to_string();
    };
    let entity = &rest[..end + 1];
    let decoded = decode_entities(entity);
    if decoded == entity {
        return ch.to_string();
    }
    skip_to(chars, index + end + 1);
    decoded
}

fn find_entity_terminator(value: &str) -> Option<usize> {
    value
        .char_indices()
        .take_while(|(index, _)| *index < 12)
        .find(|(_, ch)| *ch == ';')
        .map(|(index, _)| index)
}

fn decode_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(end) = find_entity_terminator(rest) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let replacement = match name {
            "amp" => Some("&".to_string()),
            "lt" => Some("<".to_string()),
            "gt" => Some(">".to_string()),
            "quot" => Some("\"".to_string()),
            "apos" => Some("'".to_string()),
            "nbsp" => Some(" ".to_string()),
            "hellip" => Some("…".to_string()),
            "mdash" => Some("—".to_string()),
            "ndash" => Some("–".to_string()),
            "lsquo" => Some("‘".to_string()),
            "rsquo" => Some("’".to_string()),
            "ldquo" => Some("“".to_string()),
            "rdquo" => Some("”".to_string()),
            _ => name
                .strip_prefix('#')
                .and_then(|digits| {
                    if let Some(hex) = digits.strip_prefix('x').or(digits.strip_prefix('X')) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        digits.parse::<u32>().ok()
                    }
                })
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
        };
        match replacement {
            Some(replacement) => {
                out.push_str(&replacement);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_nav_links(document: &str, base_dir: &str) -> Vec<(String, String)> {
    let lower = document.to_ascii_lowercase();
    let scope = lower
        .find("epub:type=\"toc\"")
        .or_else(|| lower.find("epub:type='toc'"))
        .and_then(|marker| {
            let nav_start = lower[..marker].rfind("<nav")?;
            let nav_end = lower[marker..].find("</nav")? + marker;
            Some(&document[nav_start..nav_end])
        })
        .unwrap_or(document);

    let mut links = Vec::new();
    let scope_lower = scope.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(found) = scope_lower[search_from..].find("<a") {
        let start = search_from + found;
        let boundary = scope_lower.as_bytes().get(start + 2).copied();
        if !matches!(
            boundary,
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r') | Some(b'>')
        ) {
            search_from = start + 2;
            continue;
        }
        let Some(open_end) = scope[start..].find('>') else {
            break;
        };
        let tag_body = &scope[start + 2..start + open_end];
        let Some(close) = scope_lower[start + open_end..].find("</a") else {
            break;
        };
        let label = strip_tags(&scope[start + open_end + 1..start + open_end + close]);
        if let Some(href) = attr_value(tag_body, "href")
            && !label.is_empty()
        {
            links.push((resolve_href(base_dir, &href), label));
        }
        search_from = start + open_end + close;
    }
    links
}

fn parse_ncx_links(document: &str, base_dir: &str) -> Vec<(String, String)> {
    let mut links = Vec::new();
    let lower = document.to_ascii_lowercase();
    let mut last_label = String::new();
    let mut index = 0;
    while let Some(found) = lower[index..].find('<') {
        let start = index + found;
        if lower[start..].starts_with("<text") {
            let Some(open_end) = document[start..].find('>') else {
                break;
            };
            let content_start = start + open_end + 1;
            let Some(close) = lower[content_start..].find("</text") else {
                break;
            };
            last_label = strip_tags(&document[content_start..content_start + close]);
            index = content_start + close;
        } else if lower[start..].starts_with("<content") {
            let Some(open_end) = document[start..].find('>') else {
                break;
            };
            let tag_body = &document[start + 8..start + open_end];
            if let Some(src) = attr_value(tag_body, "src")
                && !last_label.is_empty()
            {
                links.push((resolve_href(base_dir, &src), last_label.clone()));
            }
            index = start + open_end;
        } else {
            index = start + 1;
        }
    }
    links
}

fn strip_tags(value: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in value.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    decode_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn build_test_epub() -> Vec<u8> {
    build_test_epub_with_text(
        "<h1>Chapter 1</h1><p>The meadow was quiet. Bees drifted between flowers.</p>",
        "<h1>Chapter 2</h1><p>The river ran fast &amp; cold.</p>",
    )
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn build_test_epub_with_text(chapter_one: &str, chapter_two: &str) -> Vec<u8> {
    build_test_epub_with_chapters(&[
        ("Chapter 1: The Meadow", chapter_one),
        ("Chapter 2: The River", chapter_two),
    ])
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn build_test_epub_with_chapters(chapters: &[(&str, &str)]) -> Vec<u8> {
    build_test_epub_in_language(chapters, None)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn build_test_epub_in_language(chapters: &[(&str, &str)], language: Option<&str>) -> Vec<u8> {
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
