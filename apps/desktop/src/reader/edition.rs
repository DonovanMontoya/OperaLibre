use super::{
    Load, Reader,
    document::{Chapter, Document, Format},
};
use crate::api::Session;
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    sync::Arc,
};
use urlencoding::encode;

#[derive(Clone)]
pub struct Edition {
    pub id: String,
    pub format: Format,
    pub primary: bool,
    pub local: Option<String>,
}

pub(super) fn member(source: &str, href: &str) -> Option<String> {
    let path = urlencoding::decode(href.split(['#', '?']).next()?).ok()?;
    if path.contains([':', '\\', '\0']) || path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<_> = source.split('/').collect();
    parts.pop();
    for item in path.split('/') {
        match item {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn fetch(session: &Session, path: &str, limit: u64) -> Result<Vec<u8>> {
    let client: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    Ok(client
        .get(format!("{}{path}", session.normalized_base()))
        .header("Authorization", format!("Bearer {}", session.token))
        .call()
        .map_err(|_| anyhow::anyhow!("Could not load this reading file."))?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?)
}

fn vector_picture(bytes: &[u8]) -> Option<(Vec<u8>, (u32, u32))> {
    use resvg::{tiny_skia, usvg};
    if bytes.len() > 1024 * 1024 {
        return None;
    }
    let source = std::str::from_utf8(bytes).ok()?;
    // Never let an untrusted illustration open local paths or nested documents.
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(source, &options).ok()?;
    let size = tree.size();
    let scale = 1200. / size.width().max(size.height());
    if !scale.is_finite() {
        return None;
    }
    let w = (scale * size.width()).round().clamp(1., 1200.) as u32;
    let h = (scale * size.height()).round().clamp(1., 1200.) as u32;
    let mut surface = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut surface.as_mut(),
    );
    let mut rgba = surface.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for channel in &mut px[..3] {
                *channel = ((*channel as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some((rgba, (w, h)))
}

fn illustrations(
    path: &str,
    html: &str,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<Picture> {
    let doc = dom_query::Document::fragment(html);
    let mut paragraph = 0;
    let mut result = Vec::new();
    let mut remaining = 24 * 1024 * 1024;
    for el in doc.select("p, h1, h2, h3, h4, h5, h6, img, image").iter() {
        let Some(src) = el
            .attr("src")
            .or_else(|| el.attr("href"))
            .or_else(|| el.attr("xlink:href"))
        else {
            if !el.text().trim().is_empty() {
                paragraph += 1;
            }
            continue;
        };
        let Some(name) = member(path, &src) else {
            continue;
        };
        if !matches!(
            name.rsplit('.')
                .next()
                .unwrap_or("")
                .to_lowercase()
                .as_str(),
            "svg" | "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif"
        ) {
            continue;
        }
        if let Some(bytes) = read(&name) {
            if bytes.len() > remaining {
                break;
            }
            let (bytes, size) = if name.to_ascii_lowercase().ends_with(".svg") {
                let Some((data, dimensions)) = vector_picture(&bytes) else {
                    continue;
                };
                if data.len() > remaining {
                    break;
                }
                (data, Some(dimensions))
            } else {
                (bytes, None)
            };
            remaining -= bytes.len();
            result.push(Picture {
                paragraph,
                alt: el.attr("alt").unwrap_or_default().to_string(),
                bytes: Arc::from(bytes),
                size,
            });
            if result.len() == 16 {
                break;
            }
        }
    }
    result
}

pub struct Picture {
    pub paragraph: usize,
    pub alt: String,
    pub bytes: Arc<[u8]>,
    pub size: Option<(u32, u32)>,
}
pub struct VisiblePicture {
    pub paragraph: usize,
    pub alt: String,
    pub image: rune::Image,
}
#[derive(Default)]
pub struct Media {
    pictures: Vec<Picture>,
    pub(crate) layout: Option<super::layout::Page>,
}
fn media(path: &str, html: &str, mut read: impl FnMut(&str) -> Option<Vec<u8>>) -> Media {
    // Both presentation modes use the same authenticated chapter assets.
    let mut cache = HashMap::new();
    let mut remaining = 24 * 1024 * 1024usize;
    let pictures = illustrations(path, html, |name| {
        if let Some(data) = cache.get(name) {
            return Some(Vec::clone(data));
        }
        let data = read(name)?;
        if let Some(left) = remaining.checked_sub(data.len()) {
            cache.insert(name.to_owned(), data.clone());
            remaining = left;
        }
        Some(data)
    });
    let layout = super::layout::parse(path, html, |name| cache.remove(name).or_else(|| read(name)));
    Media { pictures, layout }
}
pub struct Section {
    pub doc: Document,
    pub media: Media,
    pub streamed: bool,
    pub archive: Option<Arc<[u8]>>,
}

fn package(container: &str) -> Result<String> {
    let path = dom_query::Document::fragment(container)
        .select("rootfile")
        .attr("full-path")
        .context("Missing package")?;
    member("", &path).context("Invalid package path")
}

fn stream(chapter: usize, mut read: impl FnMut(&str) -> Result<Vec<u8>>) -> Result<Section> {
    let opf = package(&String::from_utf8(read("META-INF/container.xml")?)?)?;
    let package = dom_query::Document::fragment(String::from_utf8(read(&opf)?)?);
    let mut items = HashMap::new();
    for item in package.select("item").iter() {
        if item
            .attr("media-type")
            .is_some_and(|mime| mime.contains("html"))
            && let (Some(id), Some(href)) = (item.attr("id"), item.attr("href"))
        {
            items.insert(id.to_string(), href.to_string());
        }
    }
    let mut chapters = Vec::new();
    for item in package.select("itemref").iter() {
        if item.attr("linear").as_deref() == Some("no") {
            continue;
        }
        if let Some(id) = item.attr("idref")
            && let Some(href) = items.get(id.as_ref())
        {
            chapters.push(Chapter {
                href: href.clone(),
                title: format!("Section {}", chapters.len() + 1),
                paragraphs: vec![],
            });
        }
    }
    let index = chapter.min(chapters.len().saturating_sub(1));
    let current = chapters.get_mut(index).context("No readable chapters")?;
    let path = member(&opf, &current.href).context("Invalid chapter path")?;
    let html = String::from_utf8(read(&path)?)?;
    let (plain, _) = epub_text::extract_html(&html, Some(epub_text::MAX_EPUB_DOCUMENT_TAGS))?;
    current.paragraphs = super::document::paragraphs(&plain);
    let title = dom_query::Document::fragment(html.as_str())
        .select_single("h1,h2,title")
        .text();
    if !title.trim().is_empty() {
        current.title = title.trim().to_owned();
    }
    let media = media(&path, &html, |name| read(name).ok());
    ensure!(
        !current.paragraphs.is_empty() || !media.pictures.is_empty() || media.layout.is_some(),
        "Empty chapter"
    );
    for chapter in &mut chapters {
        chapter.href = member(&opf, &chapter.href).context("Invalid chapter path")?;
    }
    Ok(Section {
        doc: Document { chapters },
        media,
        streamed: true,
        archive: None,
    })
}

pub fn local_pictures(bytes: &[u8], href: &str) -> Result<Media> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut remaining = 12 * 1024 * 1024;
    let opf = package(
        &epub_text::read_zip_text(&mut archive, "META-INF/container.xml", &mut remaining)?
            .context("Missing container")?,
    )?;
    let path = member(&opf, href).context("Invalid section")?;
    let html = epub_text::read_zip_text(&mut archive, &path, &mut remaining)?
        .context("Missing chapter")?;
    Ok(media(&path, &html, |name| {
        let mut data = Vec::new();
        archive
            .by_name(name)
            .ok()?
            .take(12 * 1024 * 1024 + 1)
            .read_to_end(&mut data)
            .ok()?;
        (data.len() <= 12 * 1024 * 1024).then_some(data)
    }))
}

pub fn load(
    session: Option<&Session>,
    id: &str,
    title: String,
    edition: &Edition,
    chapter: usize,
) -> Result<Section> {
    let local = if let Some(key) = &edition.local {
        Some(
            crate::offline::local_reading_bytes(key, false)
                .context("Local edition is no longer available")?,
        )
    } else {
        edition
            .primary
            .then(|| crate::offline::local_reading_bytes(id, false))
            .flatten()
    };
    let path = format!(
        "/api/books/{}/companions/{}",
        encode(id),
        encode(&edition.id)
    );
    if local.is_none()
        && edition.format == Format::Epub
        && let Some(session) = session
        && let Ok(section) = stream(chapter, |name| {
            let name = name.split('/').map(encode).collect::<Vec<_>>().join("/");
            fetch(session, &format!("{path}/entries/{name}"), 12 * 1024 * 1024)
        })
    {
        return Ok(section);
    }
    let bytes = if let Some(local) = local {
        local
    } else {
        let session = session.context("Reading file is unavailable offline")?;
        if edition.primary {
            crate::api::get_reader_file(session, id, false).map_err(anyhow::Error::msg)?
        } else {
            fetch(session, &path, 128 * 1024 * 1024)?
        }
    };
    #[cfg(target_os = "macos")]
    if edition.format == Format::Pdf {
        let page = super::pdf::render(&bytes, chapter)?;
        let chapters = (0..page.count)
            .map(|i| Chapter {
                href: format!("pdf:{}", i + 1),
                title: format!("Page {}", i + 1),
                paragraphs: vec![],
            })
            .collect();
        return Ok(Section {
            doc: Document { chapters },
            media: Media {
                pictures: vec![pdf_picture(page)],
                layout: None,
            },
            archive: Some(Arc::from(bytes)),
            streamed: false,
        });
    }
    let doc = Document::decode(edition.format, title, &bytes)?;
    if edition.format == Format::Image {
        return Ok(Section {
            doc,
            media: Media {
                pictures: vec![Picture {
                    bytes: Arc::from(bytes),
                    size: None,
                    paragraph: 0,
                    alt: "Illustration".into(),
                }],
                layout: None,
            },
            streamed: false,
            archive: None,
        });
    }
    let media = if edition.format == Format::Epub {
        local_pictures(
            &bytes,
            &doc.chapters[chapter.min(doc.chapters.len() - 1)].href,
        )
        .unwrap_or_default()
    } else {
        Media::default()
    };
    Ok(Section {
        doc,
        media,
        streamed: false,
        archive: (edition.format == Format::Epub).then(|| Arc::from(bytes)),
    })
}

#[cfg(target_os = "macos")]
fn pdf_picture(page: super::pdf::Page) -> Picture {
    Picture {
        bytes: Arc::from(page.pixels),
        size: Some((page.width, page.height)),
        paragraph: 0,
        alt: "PDF page".into(),
    }
}
pub fn pictures(bytes: &[u8], href: &str, _index: usize) -> Result<Media> {
    #[cfg(target_os = "macos")]
    if href.starts_with("pdf:") {
        return Ok(Media {
            pictures: vec![pdf_picture(super::pdf::render(bytes, _index)?)],
            layout: None,
        });
    }
    local_pictures(bytes, href)
}
impl Reader {
    pub fn install(&mut self, section: Section, waker: Option<rune::Waker>) {
        self.streamed = section.streamed;
        self.archive = section.archive;
        self.picture_chapter = self.chapter.min(section.doc.chapters.len() - 1);
        self.display_pictures(section.media, waker);
        self.chapter = self.picture_chapter;
        self.document = Load::Ready(Arc::new(section.doc));
    }
    pub fn display_pictures(&mut self, media: Media, waker: Option<rune::Waker>) {
        self.layout = media.layout;
        self.pictures.clear();
        if let Some(waker) = waker {
            let cache = rune::ImageCache::new(waker);
            for pic in media.pictures {
                self.pictures.push(VisiblePicture {
                    paragraph: pic.paragraph,
                    alt: pic.alt,
                    image: match pic.size {
                        Some((w, h)) => cache.rgba(w, h, pic.bytes),
                        None => cache.load_scaled(pic.bytes, 800., 1.),
                    },
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vector_illustrations_limit_raster_size_and_ignore_external_images() {
        let svg=br#"<svg xmlns="http://www.w3.org/2000/svg" width="8000" height="4000"><rect width="4000" height="4000" fill="red"/><image href="file:///not-an-asset.png" width="8000" height="4000"/></svg>"#;
        let pics = illustrations("book/chapter.xhtml", r#"<img src="cover.svg">"#, |_| {
            Some(svg.to_vec())
        });
        assert_eq!(pics[0].size, Some((1200, 600)));
        assert_eq!(&pics[0].bytes[..4], &[255, 0, 0, 255]);
        assert_eq!(pics[0].bytes.last(), Some(&0));
    }
    #[test]
    fn chapter_stream_requests_only_current_text_and_local_images() {
        let mut requests = Vec::new();
        let section=stream(1,|name|{
            requests.push(name.to_owned());
            Ok(match name{
                "META-INF/container.xml"=>r#"<container><rootfiles><rootfile full-path="Books/package.opf"/></rootfiles></container>"#,
                "Books/package.opf"=>r#"<package><manifest><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/><item id="two" href="parts/two.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/></spine></package>"#,
                "Books/parts/two.xhtml"=>r#"<p>The landing</p><img src="../a%20picture.png" alt="The ship"><img src="https://bad.example/tracker.png"><img src="../../../outside.jpg">"#,
                "Books/a picture.png"=>"picture bytes",
                _=>panic!("unexpected request {name}")
            }.as_bytes().to_vec())
        }).unwrap();
        assert!(section.streamed);
        assert_eq!(requests.len(), 4);
        assert_eq!(section.doc.chapters.len(), 2);
        assert!(section.doc.chapters[0].paragraphs.is_empty());
        assert_eq!(section.doc.chapters[1].paragraphs, ["The landing"]);
        assert_eq!(section.media.pictures.len(), 1);
        assert_eq!(section.media.pictures[0].paragraph, 1);
        assert_eq!(section.media.pictures[0].alt, "The ship");
        assert!(member("a.xhtml", "%2e%2e/b.jpg").is_none());
    }
}
