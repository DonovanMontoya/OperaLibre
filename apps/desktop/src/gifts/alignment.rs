use crate::models::{Book, SyncFile};
use crate::reader::document::{Alignment, Document, Format};
use anyhow::{Context, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, path::Path};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Map {
    version: u8,
    precision: Option<String>,
    fragments: Vec<Fragment>,
    #[serde(default)]
    recovery_gaps: Vec<Span>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Span {
    start_seconds: f64,
    end_seconds: f64,
}

#[derive(Deserialize)]
struct Fragment {
    #[serde(flatten)]
    time: Span,
    href: String,
    text: String,
    #[serde(default)]
    words: Vec<(f64, f64, usize, usize)>,
}

impl Span {
    fn valid(&self, duration: f64) -> bool {
        self.start_seconds >= 0.
            && self.end_seconds > self.start_seconds
            && self.end_seconds <= duration + 0.05
    }
}

fn validate(bytes: &[u8], duration: f64) -> anyhow::Result<()> {
    let map: Map = serde_json::from_slice(bytes)?;
    ensure!(
        matches!(map.version, 1 | 2)
            && (map.precision.as_deref() == Some("sentence")
                || (map.version == 1 && map.precision.is_none()))
    );
    ensure!(
        (1..=100000).contains(&map.fragments.len())
            && map.recovery_gaps.len() <= 100000
            && map.recovery_gaps.iter().all(|gap| gap.valid(duration))
    );
    let mut previous = 0.;
    let mut count = 0;
    for f in map.fragments {
        ensure!(f.time.valid(duration) && f.time.start_seconds >= previous);
        previous = f.time.start_seconds;
        ensure!(!f.text.trim().is_empty() && f.text.len() <= 65536 && !f.text.contains('\0'));
        let path = urlencoding::decode(f.href.split('#').next().context("Invalid chapter")?)?;
        ensure!(
            f.href.len() <= 2048
                && !f.href.contains(['?', ':', '\\'])
                && !f.href.contains(char::is_whitespace)
                && !path.contains(['\\', ':'])
                && path.split('/').all(|v| !matches!(v, "" | "." | ".."))
        );
        count += f.words.len();
        ensure!(count <= 1000000);
        if f.words.is_empty() {
            continue;
        }
        let units: Vec<_> = f.text.encode_utf16().collect();
        let boundary = |pos: usize| {
            pos <= units.len()
                && !units
                    .get(pos)
                    .is_some_and(|u| (0xdc00..=0xdfff).contains(u))
        };
        let mut offset = 0;
        let mut prev = (previous - 0.05).max(0.);
        for (start, end, index, len) in f.words {
            ensure!(
                start >= prev
                    && end > start
                    && end <= f.time.end_seconds + 0.05
                    && index >= offset
                    && len > 0
            );
            offset = index.checked_add(len).context("Word length")?;
            ensure!(boundary(index) && boundary(offset));
            prev = start;
        }
    }
    Ok(())
}

pub(super) fn bind(
    book: &mut Book,
    dir: &Path,
    metadata: &Value,
    asset: &str,
) -> anyhow::Result<()> {
    let alignment = &metadata["alignment"];
    let reading = book.reading_file.as_ref().context("Missing EPUB")?;
    let names: Vec<_> = book.tracks.iter().map(|t| &t.file_name).collect();
    ensure!(
        metadata["version"] == 1
            && alignment["timeline"] == "book"
            && alignment["precision"] == "sentence"
            && alignment["assetName"] == asset
    );
    ensure!(
        reading.extension == "epub"
            && alignment["ebookAssetName"] == reading.file_name
            && !names.is_empty()
            && alignment["audioAssetNames"] == serde_json::json!(names)
    );
    let duration = book.duration_seconds.context("Missing duration")?;
    ensure!(duration > 0. && duration <= 31_622_400.);
    let bytes = fs::read(dir.join("sync.json"))?;
    validate(&bytes, duration)?;
    ensure!(dir.join("reading.bin").metadata()?.len() <= 64 * 1024 * 1024);
    let document = Document::decode(
        Format::Epub,
        book.title.clone(),
        &fs::read(dir.join("reading.bin"))?,
    )?;
    Alignment::locate(&document, serde_json::from_slice(&bytes)?)?;
    book.sync_file = Some(SyncFile {
        file_name: asset.into(),
        source: "gift".into(),
        url: String::new(),
        outdated: Some(false),
        quality: None,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_require_bounded_clocks_and_utf16_word_boundaries() {
        let mut map = serde_json::json!({"version":2,"precision":"sentence","fragments":[{"startSeconds":0,"endSeconds":2,"href":"text/01.xhtml","text":"😀 day","words":[[0,1,0,2],[1,2,3,3]]}]});
        let check = |map: &Value| validate(map.to_string().as_bytes(), 2.).is_ok();
        assert!(check(&map));
        for (key, value) in [
            ("href", serde_json::json!("%2e%2e/other")),
            ("endSeconds", serde_json::json!(3)),
            ("words", serde_json::json!([[0, 1, 0, 1]])),
        ] {
            let old = map["fragments"][0][key].take();
            map["fragments"][0][key] = value;
            assert!(!check(&map));
            map["fragments"][0][key] = old;
        }
    }
}
