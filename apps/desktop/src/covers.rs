use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{El, Image, ImageCache, SurfaceFit, Waker, col, el, text};

use crate::models::Book;
use crate::state::AppState;
use crate::theme::{jacket_palette_for, srgb, ty};

/// Most decoded covers kept at once. A full-size cover can take over a megabyte decoded, so a
/// large library keeps only the covers shown most recently.
pub const MAX_DECODED_COVERS: usize = 120;

#[derive(Default)]
pub struct CoverStore {
    cache: Option<ImageCache>,
    images: HashMap<String, Image>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    /// When each book's cover last came on screen, for least-recently-shown eviction.
    last_shown: HashMap<String, u64>,
    clock: u64,
}

impl CoverStore {
    pub fn set_waker(&mut self, waker: Waker) {
        self.cache = Some(ImageCache::new(waker));
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.in_flight.clear();
        self.failed.clear();
        self.last_shown.clear();
    }

    /// Clears every cover and returns the books whose covers were loaded, so a rescan can fetch
    /// fresh copies of covers that may still be on screen.
    pub fn take_loaded(&mut self) -> Vec<String> {
        let loaded = self.images.keys().cloned().collect();
        self.clear();
        loaded
    }

    #[cfg(test)]
    pub fn shown_count(&self) -> usize {
        self.last_shown.len()
    }

    /// Records that a book's cover came on screen.
    pub fn note_shown(&mut self, book_id: &str) {
        self.clock += 1;
        self.last_shown.insert(book_id.to_owned(), self.clock);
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

    /// Stores a fetched cover, then evicts the least recently shown covers above
    /// [`MAX_DECODED_COVERS`]. `keep` (the playing book) is never evicted.
    pub fn store_bytes(&mut self, book_id: String, bytes: Vec<u8>, keep: Option<&str>) {
        self.in_flight.remove(&book_id);
        let Some(cache) = &self.cache else {
            return;
        };
        let img = cache.load(Arc::<[u8]>::from(bytes));
        self.insert_image(book_id, img, keep);
    }

    fn insert_image(&mut self, book_id: String, img: Image, keep: Option<&str>) {
        self.images.insert(book_id.clone(), img);
        while self.images.len() > MAX_DECODED_COVERS {
            let protected = [Some(book_id.as_str()), keep];
            let Some(oldest) =
                least_recently_shown(self.images.keys(), &self.last_shown, &protected)
            else {
                break;
            };
            self.images.remove(&oldest);
            self.last_shown.remove(&oldest);
        }
    }

    pub fn mark_failed(&mut self, book_id: String) {
        self.in_flight.remove(&book_id);
        self.failed.insert(book_id);
    }
}

/// The loaded cover shown longest ago, skipping `protected` ids. Covers never shown count as
/// oldest.
fn least_recently_shown<'a>(
    loaded: impl Iterator<Item = &'a String>,
    last_shown: &HashMap<String, u64>,
    protected: &[Option<&str>],
) -> Option<String> {
    loaded
        .filter(|id| !protected.contains(&Some(id.as_str())))
        .min_by_key(|id| last_shown.get(*id).copied().unwrap_or(0))
        .cloned()
}

/// Renders either the decoded server cover artwork or a cloth-bound hardcover book jacket
/// with spine crease, foil rule, and serif typography.
pub fn cover_art(book: &Book, covers: &CoverStore, size: f32, radius: f32) -> El {
    let mut base = el()
        .size(size, size)
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius);
    if book
        .cover_art_url
        .as_deref()
        .is_some_and(|url| !url.trim().is_empty())
    {
        // Covers load when they first come on screen, not for the whole library at once.
        let book_id = book.id.clone();
        base = base.on_visible(move |s: &mut AppState, on, _| {
            if on {
                s.cover_shown(&book_id);
            }
        });
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(ids: &[&str]) -> (Vec<String>, HashMap<String, u64>) {
        let loaded = ids.iter().map(|id| (*id).to_owned()).collect();
        let last_shown = ids
            .iter()
            .enumerate()
            .map(|(i, id)| ((*id).to_owned(), i as u64 + 1))
            .collect();
        (loaded, last_shown)
    }

    #[test]
    fn evicts_the_cover_shown_longest_ago() {
        let (loaded, mut last_shown) = shown(&["a", "b", "c"]);
        last_shown.insert("a".into(), 10);
        assert_eq!(
            least_recently_shown(loaded.iter(), &last_shown, &[Some("c")]),
            Some("b".into())
        );
    }

    #[test]
    fn never_evicts_the_new_or_playing_cover() {
        let (loaded, last_shown) = shown(&["playing", "new"]);
        assert_eq!(
            least_recently_shown(loaded.iter(), &last_shown, &[Some("new"), Some("playing")]),
            None
        );
    }

    #[test]
    fn evicts_covers_that_were_never_shown_first() {
        let (mut loaded, last_shown) = shown(&["a", "b"]);
        loaded.push("rescanned".into());
        assert_eq!(
            least_recently_shown(loaded.iter(), &last_shown, &[]),
            Some("rescanned".into())
        );
    }
}
