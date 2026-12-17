//! Fixed pages use a book's declared viewport. Never open a URL from a stylesheet.
use super::edition::VisiblePicture;
use rune::{Color, El, TextStyle, el, text};

pub struct Page {
    width: f32,
    height: f32,
    blocks: Vec<Block>,
}
struct Block {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    size: f32,
    bold: bool,
    italic: bool,
    ink: Color,
    content: Content,
}
enum Content {
    Text(String),
    Image(usize),
}

fn length(input: &str, base: f32) -> Option<f32> {
    let input = input.trim().trim_end_matches("!important").trim();
    let v = if let Some(percent) = input.strip_suffix('%') {
        percent.parse::<f32>().ok()? * base / 100.
    } else {
        input.trim_end_matches("px").parse::<f32>().ok()?
    };
    (v.is_finite() && (0.0..=32768.).contains(&v)).then_some(v)
}
fn ink(input: &str) -> Option<Color> {
    let raw = input.trim().strip_prefix('#')?;
    let value = match raw.len() {
        3 => raw.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => raw.to_owned(),
        _ => return None,
    };
    let rgb = u32::from_str_radix(&value, 16).ok()?;
    Some(crate::theme::srgb(
        (rgb >> 16) as u8,
        (rgb >> 8) as u8,
        rgb as u8,
        1.,
    ))
}
pub fn parse(
    path: &str,
    html: &str,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Option<Page> {
    let doc = dom_query::Document::fragment(html);
    let viewport = doc.select("meta[name=viewport]").attr("content")?;
    let dimension = |key| {
        viewport.split([',', ';']).find_map(|v| {
            let (name, value) = v.trim().split_once('=')?;
            if name.trim() != key {
                return None;
            }
            length(value, 0.).filter(|n| *n >= 1.)
        })
    };
    let width = dimension("width")?;
    let height = dimension("height")?;
    if !(0.08..=12.).contains(&(width / height)) {
        return None;
    }
    let mut css = String::new();
    for item in doc.select("style, link[rel=stylesheet]").iter().take(8) {
        if let Some(href) = item.attr("href") {
            let Some(member) = super::edition::member(path, &href) else {
                continue;
            };
            if !member.to_ascii_lowercase().ends_with(".css") {
                continue;
            }
            if let Some(data) = read(&member)
                && data.len() <= 262144
            {
                css.push_str(std::str::from_utf8(&data).ok()?);
            }
        } else {
            css.push_str(&item.text());
        }
        if css.len() > 524288 {
            return None;
        }
    }
    let mut rules = Vec::new();
    for entry in css.split('}').take(1024) {
        let Some((selectors, values)) = entry.split_once('{') else {
            continue;
        };
        for selector in selectors.split(',').map(str::trim).take(16) {
            if selector.is_empty()
                || selector.len() > 128
                || !selector
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"#._-".contains(&b))
            {
                continue;
            }
            if let Ok(matcher) = dom_query::Matcher::new(selector) {
                rules.push((matcher, values));
            }
            if rules.len() > 1024 {
                return None;
            }
        }
    }
    let mut blocks = vec![];
    let mut picture = 0;
    let candidates = doc.select("p,h1,h2,h3,h4,h5,h6,figcaption,img,image,div,span");
    if candidates.length() > 2048 {
        return None;
    }
    for item in candidates.iter() {
        let image = item.is("img, image");
        if !image
            && (item.text().trim().is_empty()
                || item.select("p,h1,h2,h3,h4,h5,h6,div,img,image").exists())
        {
            continue;
        }
        if blocks.len() >= 512 {
            return None;
        }
        let mut style = std::collections::HashMap::new();
        let inline = item.attr("style").unwrap_or_default();
        for decl in rules
            .iter()
            .filter_map(|(m, v)| item.is_matcher(m).then_some(*v))
            .chain([inline.as_ref()])
        {
            for prop in decl.split(';') {
                if let Some((k, v)) = prop.split_once(':') {
                    style.insert(k.trim(), v.trim());
                }
            }
        }
        let value = |key: &str| style.get(key).copied().unwrap_or("");
        if item.is("span") && value("position") != "absolute" {
            continue;
        }
        let x = length(value("left"), width);
        let y = length(value("top"), height);
        if !image && (x.is_none() || y.is_none()) {
            if item.select("span[style],span[class]").exists() {
                continue;
            }
            return None;
        }
        let x = x.unwrap_or(0.);
        let y = y.unwrap_or(0.);
        if x >= width || y >= height {
            return None;
        }
        let w = length(value("width"), width)
            .or_else(|| length(&item.attr("width")?, width))
            .unwrap_or(width - x);
        let h = length(value("height"), height)
            .or_else(|| length(&item.attr("height")?, height))
            .unwrap_or(height - y);
        let content = if image {
            picture += 1;
            Content::Image(picture - 1)
        } else {
            Content::Text(item.text().trim().to_owned())
        };
        blocks.push(Block {
            x,
            y,
            w,
            h,
            content,
            size: length(value("font-size"), height)
                .unwrap_or(height / 40.)
                .max(1.),
            ink: ink(value("color")).unwrap_or(Color::BLACK),
            bold: matches!(value("font-weight"), "bold" | "600" | "700" | "800" | "900")
                || item.is("h1,h2,h3"),
            italic: value("font-style") == "italic",
        });
    }
    (!blocks.is_empty()).then_some(Page {
        width,
        height,
        blocks,
    })
}
impl Page {
    pub fn draw(
        &self,
        available: f32,
        pictures: &[VisiblePicture],
        style: TextStyle,
    ) -> Option<El> {
        if self
            .blocks
            .iter()
            .filter(|b| matches!(b.content, Content::Image(_)))
            .count()
            != pictures.len()
        {
            return None;
        }
        let scale = available / self.width;
        let mut sheet = el()
            .key("publisher-page")
            .size(available, self.height * scale)
            .fill(Color::WHITE)
            .clip_rounded(0.);
        for block in &self.blocks {
            let child = match &block.content {
                Content::Image(i) => {
                    let pic = pictures.get(*i)?;
                    el().h(block.h * scale)
                        .label(pic.alt.clone())
                        .pixels_fit(pic.image.pixels(), rune::SurfaceFit::Fit)
                }
                Content::Text(label) => {
                    let size = (block.size * scale).clamp(4., 180.);
                    text(label.clone())
                        .font(TextStyle {
                            size,
                            line_height: size * 1.2,
                            weight: if block.bold { 700. } else { 400. },
                            italic: block.italic,
                            ..style
                        })
                        .color(block.ink)
                        .wrap()
                }
            };
            sheet = sheet.child(
                child
                    .absolute(block.x * scale, block.y * scale)
                    .w(block.w * scale),
            );
        }
        Some(sheet)
    }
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
    #[test]
    fn publisher_coordinates_scale_with_the_viewport_and_ignore_external_styles() {
        let html = r#"<meta name="viewport" content="width=800, height=1000"><link rel="stylesheet" href="../page.css"><link rel="stylesheet" href="https://other.invalid/page.css"><img src="picture.png"/><p class="label" style="top:70%">A caption</p>"#;
        let page = parse("book/one.xhtml", html, |file| {
            assert_eq!(file, "page.css");
            Some(b".label {left: 10%; top: 200px; font-weight: bold; font-size: 26px}".to_vec())
        })
        .unwrap();
        assert_eq!(page.blocks.len(), 2);
        let caption = &page.blocks[1];
        assert_eq!((caption.x, caption.y, caption.size), (80., 700., 26.));
        assert!(caption.bold);
        assert!(parse("book.xhtml", "<p>Text</p>", |_| None).is_none());
        assert!(length("NaN", 10.).is_none());
    }
}
