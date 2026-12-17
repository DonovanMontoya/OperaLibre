//! Paint publisher pages off the UI thread. The document has no script runtime
//! and its only resource provider is the current EPUB's archive reader.
use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::{
    net::{Bytes, NetHandler, NetProvider, Request, Url},
    shell::{ColorScheme, Viewport},
};
use rune::{El, Pixels, el};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
};

const MAX_MEMBERS: usize = 64;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_PIXELS: u32 = 8_000_000;
const ORIGIN: &str = "https://epub.invalid/";

pub struct Page {
    pixels: Pixels,
    aspect: f32,
}

impl Page {
    #[cfg(test)]
    pub(crate) fn rgba(&self) -> (u32, u32, Vec<u8>) {
        self.pixels.to_rgba().unwrap()
    }
    pub fn draw(&self, available: f32) -> El {
        el().key("publisher-page")
            .size(available, available / self.aspect)
            .pixels_fit(&self.pixels, rune::SurfaceFit::Fit)
    }
}

// NetProvider callbacks can request further sheets, images and fonts. Drain
// outside the lock so imports resolve relative to the sheet that declared them.
type Pending = (Url, Box<dyn NetHandler>);
#[derive(Default)]
struct Archive(Mutex<Vec<Pending>>);
impl NetProvider for Archive {
    fn fetch(&self, _: usize, req: Request, handler: Box<dyn NetHandler>) {
        let mut pending = self.0.lock().unwrap();
        if pending.len() < MAX_MEMBERS {
            pending.push((req.url, handler));
        } else {
            drop(pending);
            handler.error(req.url.to_string(), "Too many resources".into());
        }
    }
}
fn asset(url: &Url) -> Option<String> {
    if !url.as_str().starts_with(ORIGIN) {
        return None;
    }
    let path = super::edition::member("", url.path().strip_prefix('/')?)?;
    match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "css" | "woff" | "woff2" | "ttf" | "otf" | "jpg" | "jpeg" | "png" | "webp" | "gif"
        | "svg" | "avif" => Some(path),
        _ => None,
    }
}
fn inline_asset(url: &Url) -> Option<Vec<u8>> {
    let data = data_url::DataUrl::process(url.as_str()).ok()?;
    let mime = data.mime_type();
    match (mime.type_.as_str(), mime.subtype.as_str()) {
        ("image", "png" | "jpeg" | "webp" | "gif" | "svg+xml" | "avif")
        | ("font", "woff" | "woff2" | "ttf" | "otf") => Some(data.decode_to_vec().ok()?.0),
        _ => None,
    }
}

fn safe_size(data: &[u8]) -> bool {
    if data.starts_with(b"wOF2") || data.starts_with(b"wOFF") {
        return data
            .get(16..20)
            .is_some_and(|s| u32::from_be_bytes(s.try_into().unwrap()) <= 16 * 1024 * 1024);
    }
    if let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format()
        && reader.format().is_some()
    {
        return reader
            .into_dimensions()
            .is_ok_and(|(w, h)| w.saturating_mul(h) <= 16_000_000);
    }
    !data.starts_with(&[0x1f, 0x8b])
}

fn viewport(html: &str) -> Option<(f32, Option<f32>)> {
    let d = dom_query::Document::fragment(html);
    let elements = d.select("*");
    if d.select("iframe,object,embed,base").exists()
        || elements.length() > 8192
        || elements
            .nodes()
            .iter()
            .any(|node| node.ancestors_it(None).nth(96).is_some())
    {
        return None;
    }
    let Some(viewport) = d.select("meta[name=viewport]").attr("content") else {
        return d
            .select("style,link[rel=stylesheet],[style],svg")
            .exists()
            .then_some((760., None));
    };
    let dimension = |key| {
        viewport.split([',', ';']).find_map(|v| {
            let (name, value) = v.trim().split_once('=')?;
            if name.trim() != key {
                return None;
            }
            value
                .trim()
                .trim_end_matches("px")
                .parse::<f32>()
                .ok()
                .filter(|n| (1.0..=32768.).contains(n))
        })
    };
    if viewport.contains("device-width") {
        return Some((760., None));
    }
    let width = dimension("width")?;
    let height = dimension("height")?;
    (0.08..=12.)
        .contains(&(width / height))
        .then_some((width, Some(height)))
}

pub fn parse(path: &str, html: &str, read: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Page> {
    if html.len() > 2 * 1024 * 1024 {
        return None;
    }
    let (width, height) = viewport(html)?;
    // A malformed page must not prevent the normal text reader from opening.
    catch_unwind(AssertUnwindSafe(|| paint(path, html, width, height, read)))
        .ok()
        .flatten()
}

fn paint(
    path: &str,
    html: &str,
    width: f32,
    height: Option<f32>,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Option<Page> {
    let mut base = Url::parse(ORIGIN).ok()?;
    base.path_segments_mut().ok()?.extend(path.split('/'));
    let archive = Arc::new(Archive::default());
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            base_url: Some(base.into()),
            viewport: Some(Viewport::new(
                width.round() as u32,
                height.unwrap_or(1000.).round() as u32,
                1.,
                ColorScheme::Light,
            )),
            net_provider: Some(archive.clone()),
            ..Default::default()
        },
    );
    let mut budget = MAX_BYTES;
    let mut loaded = HashMap::<String, Bytes>::new();
    let mut count = 0;
    loop {
        doc.resolve_at_time_origin();
        let pending = std::mem::take(&mut *archive.0.lock().unwrap());
        if pending.is_empty() {
            break;
        }
        count += pending.len();
        if count > MAX_MEMBERS {
            return None;
        }
        for (url, handler) in pending {
            let data = (|| {
                let inline = url.scheme() == "data";
                let name = if inline {
                    url.to_string()
                } else {
                    asset(&url)?
                };
                if let Some(bytes) = loaded.get(&name) {
                    return Some(bytes.clone());
                }
                if budget == 0 {
                    return None;
                }
                let bytes = if inline {
                    inline_asset(&url)?
                } else {
                    read(&name)?
                };
                if bytes.len() > budget {
                    budget = 0;
                    return None;
                }
                budget -= bytes.len();
                if !safe_size(&bytes) {
                    return None;
                }
                let bytes = Bytes::from(bytes);
                loaded.insert(name, bytes.clone());
                Some(bytes)
            })();
            match data {
                Some(bytes) => handler.bytes(url.into(), bytes),
                None => handler.error(url.into(), "Unavailable EPUB member".into()),
            }
        }
    }
    if doc.has_pending_critical_resources() {
        return None;
    }
    let height = height.unwrap_or_else(|| doc.root_element().scroll_height().max(1000.));
    if !height.is_finite() || height > 16384. {
        return None;
    }
    let scale = (1536. / width)
        .min(4.)
        .min((MAX_PIXELS as f32 / (width * height)).sqrt())
        .min(8192. / height);
    let (w, h) = (
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    );
    if w < 1 || h < 1 {
        return None;
    }
    let mut rgba = vec![];
    VelloCpuImageRenderer::new(w, h).render_to_vec(
        |scene| {
            blitz_paint::paint_scene(scene, &mut doc, scale.into(), w, h, 0, 0);
        },
        &mut rgba,
    );
    // Vello supplies premultiplied color. Composite on paper before handing
    // the opaque page to Rune so a dark app theme cannot obscure black type.
    for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
        let white = 255 - *a;
        *r = r.saturating_add(white);
        *g = g.saturating_add(white);
        *b = b.saturating_add(white);
        *a = 255;
    }
    Some(Page {
        pixels: Pixels::from_rgba(w, h, rgba),
        aspect: width / height,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn publisher_page_switches_back_to_accessible_reflow() {
        let mut state = crate::state::AppState::default();
        state.enter_demo_mode();
        state.open_reader("piranesi", false);
        let html = r#"<meta name="viewport" content="width=600,height=800"><p style="left:5%;top:10%;font-size:30px">Book title</p>"#;
        state.reader.as_mut().unwrap().layout = parse("page.xhtml", html, |_| None);
        let mut rt = rune::Runtime::new(
            state,
            crate::views::root_view,
            (1280., 820.),
            rune::Env::new(true, 2.),
        );
        rt.frame(0.);
        for (time, visible) in [(0.1, true), (0.2, false)] {
            let (x, y) = rt.find("reader-publisher-layout").expect("layout control");
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(time);
            assert_eq!(rt.find("publisher-page").is_some(), visible);
        }
    }
    fn pixel(page: &Page, x: f32, y: f32) -> [u8; 4] {
        page.pixels
            .with_rgba(|w, h, rgba| {
                let i = ((h as f32 * y) as usize * w as usize + (w as f32 * x) as usize) * 4;
                rgba[i..i + 4].try_into().unwrap()
            })
            .unwrap()
    }
    #[test]
    fn publisher_coordinates_scale_with_the_viewport_and_ignore_external_styles() {
        let html = r#"<meta name="viewport" content="width=800, height=1000"><link rel="stylesheet" href="../page.css"><link rel="stylesheet" href="https://other.invalid/page.css"><section><div class="label" style="top:70%">A caption</div></section>"#;
        let mut calls = vec![];
        let css = br#"
            body {margin:0}
            section {position:absolute;inset:10%;background:#00ff00}
            section > .label {
                position:absolute; left:10%; top:0; width:50%; height:20%; background:#ff0000;
            }"#;
        let page = parse("book/one.xhtml", html, |file| {
            calls.push(file.to_owned());
            Some(css.to_vec())
        })
        .unwrap();
        assert_eq!(calls, ["page.css"]);
        assert_eq!(page.aspect, 0.8);
        assert_eq!(pixel(&page, 0.05, 0.05), [255, 255, 255, 255]);
        assert_eq!(pixel(&page, 0.4, 0.2), [0, 255, 0, 255]);
        assert_eq!(pixel(&page, 0.4, 0.75), [255, 0, 0, 255]);
        assert_eq!(pixel(&page, 0.6, 0.75), [0, 255, 0, 255]);
        assert!(parse("book.xhtml", "<p>Text</p>", |_| None).is_none());
    }
    #[test]
    fn publisher_font_is_resolved_relative_to_its_sheet_and_scoped_to_one_book() {
        let html = r#"<meta name="viewport" content="width=400,height=200"><link rel="stylesheet" href="../styles/theme.css"><p>Paperback WWW 0123</p>"#;
        let render = |font: Option<&[u8]>| {
            let mut requested = Vec::new();
            let css = br#"
                @font-face {
                    font-family: ArchiveFont;
                    src: url('../fonts/Book%20Face.woff2') format('woff2');
                }
                p {font: 30px ArchiveFont, sans-serif;}"#;
            let page = parse("Book/text/one.xhtml", html, |file| {
                requested.push(file.to_owned());
                match file {
                    "Book/styles/theme.css" => Some(css.to_vec()),
                    "Book/fonts/Book Face.woff2" => font.map(|b| b.to_vec()),
                    _ => None,
                }
            })
            .unwrap();
            assert_eq!(
                requested,
                ["Book/styles/theme.css", "Book/fonts/Book Face.woff2"]
            );
            page.pixels.to_rgba().unwrap().2
        };
        let fallback = render(None);
        let serif = render(Some(include_bytes!(
            "../../../web/public/fonts/instrument-serif-latin-400-normal.woff2"
        )));
        let mono = render(Some(include_bytes!(
            "../../../web/public/fonts/jetbrains-mono-latin-wght-normal.woff2"
        )));
        assert!(serif != fallback && mono != fallback && serif != mono);
        assert!(fallback == render(None));
    }
    #[test]
    fn nested_imports_resolve_images_without_a_declared_viewport() {
        let html = r#"<html><head><style>@import "styles/page.css";</style></head><body><section><aside></aside></section></body></html>"#;
        let mut image = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([23, 120, 255, 255]))
            .write_to(&mut image, image::ImageFormat::Png)
            .unwrap();
        let mut requested = Vec::new();
        let css = br#"
            body {margin:0}
            section {display:flex; justify-content:center; height:500px}
            section > aside {
                width:50%; background:url('../art/test.png') center/cover no-repeat;
            }"#;
        let page = parse("root/one.xhtml", html, |path| {
            requested.push(path.to_owned());
            match path {
                "root/styles/page.css" => Some(css.to_vec()),
                "root/art/test.png" => Some(image.get_ref().clone()),
                _ => None,
            }
        })
        .unwrap();
        assert!(
            requested.iter().any(|name| name == "root/art/test.png"),
            "{requested:?}"
        );
        assert_eq!(pixel(&page, 0.50, 0.25), [23, 120, 255, 255]);
        assert_eq!(pixel(&page, 0.05, 0.25), [255, 255, 255, 255]);
    }

    #[test]
    fn inline_image_below_the_first_screen_is_visible() {
        use base64::Engine;
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([50, 200, 150, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let html = format!(
            r#"<meta name="viewport" content="width=device-width">
            <body style="margin:0"><div style="height:1200px"></div>
            <img style="display:block;width:100%;height:200px" src="data:image/png;base64,{encoded}"></body>"#
        );
        let page = parse("page.xhtml", &html, |_| {
            panic!("inline image requested from archive")
        })
        .unwrap();
        assert_eq!(pixel(&page, 0.5, 0.95), [50, 200, 150, 255]);
    }

    #[test]
    fn publisher_assets_cannot_escape_the_archive() {
        for url in [
            "file:///tmp/image.png",
            "https://epub.invalid.example/image.png",
            "https://epub.invalid@other.invalid/x.woff",
            "https://epub.invalid/%2e%2e%2fimage.png",
            "https://epub.invalid/%5cfoo.jpg",
            "https://epub.invalid/script.js",
            "data:text/css,body{}",
        ] {
            assert!(asset(&Url::parse(url).unwrap()).is_none());
        }
        assert!(viewport(r#"<meta name="viewport" content="width=NaN,height=123">"#).is_none());
        assert!(!safe_size(b"wOF2"));
        assert!(viewport(&format!("<style></style>{}", "<div>".repeat(100))).is_none());
    }
}
