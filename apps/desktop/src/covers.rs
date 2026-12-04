use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{El, Image, ImageCache, SurfaceFit, Waker, col, el, text};

use crate::models::Book;
use crate::theme::{jacket_palette_for, srgb, ty};

#[derive(Default)]
pub struct CoverStore {
    cache: Option<ImageCache>,
    images: HashMap<String, Image>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
}

impl CoverStore {
    pub fn set_waker(&mut self, waker: Waker) {
        self.cache = Some(ImageCache::new(waker));
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.in_flight.clear();
        self.failed.clear();
    }

    pub fn get(&self, book_id: &str) -> Option<&Image> {
        self.images
            .get(book_id)
            .filter(|img| img.is_ready() && img.error().is_none())
    }

    pub fn needs_fetch(&self, book: &Book) -> Option<String> {
        let url = book.cover_art_url.as_deref()?.trim();
        if url.is_empty() {
            return None;
        }
        if self.images.contains_key(&book.id)
            || self.in_flight.contains(&book.id)
            || self.failed.contains(&book.id)
        {
            return None;
        }
        Some(url.to_owned())
    }

    pub fn mark_in_flight(&mut self, book_id: String) {
        self.in_flight.insert(book_id);
    }

    pub fn store_bytes(&mut self, book_id: String, bytes: Vec<u8>) {
        self.in_flight.remove(&book_id);
        let Some(cache) = &self.cache else {
            return;
        };
        let img = cache.load(Arc::<[u8]>::from(bytes));
        self.images.insert(book_id, img);
    }

    pub fn mark_failed(&mut self, book_id: String) {
        self.in_flight.remove(&book_id);
        self.failed.insert(book_id);
    }
}

/// Renders either the decoded server cover artwork or a cloth-bound hardcover book jacket
/// with spine crease, foil rule, and serif typography.
pub fn cover_art(book: &Book, covers: &CoverStore, size: f32, radius: f32) -> El {
    let base = el()
        .size(size, size)
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius);

    if let Some(img) = covers.get(&book.id) {
        return base
            .pixels_fit(img.pixels(), SurfaceFit::Fill)
            .border(1.0, srgb(255, 255, 255, 0.08));
    }

    let (top, bottom, foil) = jacket_palette_for(&book.id);
    let compact = size < 72.0;
    let pad = if compact {
        4.0
    } else if size >= 180.0 {
        16.0
    } else {
        12.0
    };

    let spine_w = if compact { 4.0 } else { 8.0 };
    let spine_glint = el()
        .absolute(0.0, 0.0)
        .w(spine_w)
        .h(size)
        .gradient(srgb(255, 255, 255, 0.14), srgb(0, 0, 0, 0.22))
        .a11y_hidden();

    let spine_crease = el()
        .absolute(spine_w, 0.0)
        .w(1.0)
        .h(size)
        .fill(srgb(0, 0, 0, 0.28))
        .a11y_hidden();

    if compact {
        let monogram: String = book
            .title
            .split_whitespace()
            .filter(|w| !matches!(w.to_ascii_lowercase().as_str(), "the" | "a" | "an" | "of"))
            .take(2)
            .filter_map(|w| w.chars().next())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let glyph = if monogram.is_empty() {
            book.title
                .chars()
                .take(1)
                .collect::<String>()
                .to_ascii_uppercase()
        } else {
            monogram
        };
        return base
            .gradient(top, bottom)
            .border(1.0, foil.alpha(0.22))
            .center()
            .child(spine_glint)
            .child(spine_crease)
            .child(text(glyph).font(ty::meta()).color(foil).a11y_hidden());
    }

    let title_style = if size >= 180.0 {
        ty::hero_title()
    } else {
        ty::cover_serif()
    };

    let content = col()
        .w_full()
        .h_full()
        .pt(pad)
        .pr(pad)
        .pb(pad)
        .pl(pad + 8.0)
        .justify_between()
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(el().w(20.0).h(1.5).radius(1.0).fill(foil.alpha(0.7)))
                .child(
                    text(book.title.clone())
                        .font(title_style)
                        .color(foil)
                        .wrap()
                        .max_lines(3),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(el().w_full().h(1.0).fill(foil.alpha(0.16)))
                .child(
                    text(book.display_author().to_owned())
                        .font(ty::meta())
                        .color(foil.alpha(0.82))
                        .truncate(),
                ),
        );

    base.gradient(top, bottom)
        .border(1.0, foil.alpha(0.18))
        .child(spine_glint)
        .child(spine_crease)
        .child(content)
}
