// Reads one JSON case a line and prints what the Rust server's alignment code makes of it.
use operalibre_alignment::*;
use serde_json::{Value, json};
use std::io::BufRead;
fn words(v: &Value) -> Vec<RecognizedWord> { v.as_array().unwrap().iter().map(|w| RecognizedWord { text: w[0].as_str().unwrap().into(), start_time: w[1].as_f64().unwrap(), end_time: w[2].as_f64().unwrap() }).collect() }
fn heard(v: &[RecognizedWord]) -> Value { v.iter().map(|w| json!([w.text, w.start_time, w.end_time])).collect() }
fn script(t: &Transcript) -> Value { json!([t.text, t.sections.iter().map(|s| json!([s.href, s.start_utf16, s.end_utf16])).collect::<Vec<_>>()]) }
fn tree(v: &[TimelineEntry]) -> Value { v.iter().map(|e| json!([e.kind, e.text, e.start_time, e.end_time, e.start_offset_utf16, e.end_offset_utf16, tree(e.timeline.as_deref().unwrap_or(&[]))])).collect() }
fn anchor(a: &interrupt::A) -> Value { json!([a.text_start_utf16, a.text_end_utf16, a.start_seconds, a.end_seconds]) }
mod interrupt { pub struct A { pub text_start_utf16: u64, pub text_end_utf16: u64, pub start_seconds: f64, pub end_seconds: f64 } }
fn main() {
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for line in std::io::stdin().lock().lines() {
        let c: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let sections: Vec<SpineSection> = c["sections"].as_array().unwrap().iter().map(|s| SpineSection { href: s[0].as_str().unwrap().into(), text: s[1].as_str().unwrap().into() }).collect();
        let mut o = serde_json::Map::new();
        let mut put = |k: &str, v: Value| { o.insert(k.into(), v); };
        if let Some(titles) = c.get("titles") {
            let titles: Vec<String> = titles.as_array().unwrap().iter().map(|t| t.as_str().unwrap().into()).collect();
            let toc: Vec<TocEntry> = c["toc"].as_array().unwrap().iter().map(|t| TocEntry { title: t[0].as_str().unwrap().into(), spine_index: t[1].as_u64().unwrap() as usize }).collect();
            put("labels", titles.iter().chain(toc.iter().map(|t| &t.title)).map(|t| json!(format!("{:?}", parse_label(t)))).collect());
            put("tracks", match build_track_scopes(&titles, &toc, sections.len()) { Ok(s) => s.iter().map(|s| json!([s.track_index, s.section_range.start, s.section_range.end])).collect(), Err(e) => json!(e) });
            put("chapters", match build_chapter_scopes_with_sections(&titles, &toc, &sections) { Ok(s) => s.iter().map(|s| json!([s.chapter_index, s.chapter_end_index, s.section_range.start, s.section_range.end])).collect(), Err(e) => json!(e) });
        } else {
            let w = words(&c["heard"]); let clip = words(&c["clip"]);
            let (a, b, x, y) = (c["a"].as_u64().unwrap(), c["b"].as_u64().unwrap(), c["x"].as_f64().unwrap(), c["y"].as_f64().unwrap());
            let t = build_transcript(&sections); put("script", script(&t));
            let mut n = build_transcript(&sections); n.prepend_unmapped(c["heading"].as_str().unwrap()); put("headed", script(&n));
            let mut n = build_transcript(&sections); let k = n.include_unmapped_leading_narration(&w); put("leading", json!([k, script(&n)]));
            let mut n = build_transcript(&sections); let k = n.include_unmapped_narration(&w); let q = n.include_unmapped_trailing_narration(&w); put("extra", json!([k, q, script(&n)]));
            let mut n = build_transcript(&sections); let k = n.mask_unspoken_sentences(&w); put("masked", json!([k, script(&n)]));
            put("window", script(&t.window(a, b))); put("ends", json!(t.narrated_text_end(&w))); put("href", json!([t.href_for_offset(a), t.href_for_offset(b)])); put("skip", json!([skip_whitespace_utf16(&t.text, a), utf16_to_byte_index(&t.text, b)]));
            put("retry", json!([recognition_needs_retry(&w, &t.text), recognition_anchor_count(&w, &t.text), recognition_misses_opening(&w, &t.text), recognition_misses_ending(&w, &t.text), recovery_clock_retry_start(&w, &t.text), recognized_runs_in_text(&w, &t.text)]));
            put("gaps", interrupted_passages(&t, &w).iter().map(|a| anchor(&interrupt::A { text_start_utf16: a.text_start_utf16, text_end_utf16: a.text_end_utf16, start_seconds: a.start_seconds, end_seconds: a.end_seconds })).collect());
            put("unheard", json!(unheard_interruption_endings(&t, &w))); put("splice", heard(&splice_recognition(&w, x, y, &clip)));
            put("recover", json!(find_recovery_anchor(&w, &t.text, a, y).map(|a| json!([a.text_start_utf16, a.text_end_utf16, a.start_seconds, a.end_seconds]))));
            let f = find_window_anchor(&w, &t.text, a, b, y); put("anchor", json!([f.lead_in_seconds, f.end.map(|e| json!([e.seconds, e.text_end_utf16]))]));
            match parse_timeline(c["timeline"].as_str().unwrap()) {
                Err(_) => put("timeline", json!("bad")),
                Ok(mut e) => {
                    put("words", heard(&recognized_words(&e))); put("raw", json!(fragments_from_timeline(&e, &t, x)));
                    recover_zero_duration_sentences(&mut e, &t.text, &w); put("zero", tree(&e));
                    reconcile_sentence_starts(&mut e, &t.text, &w); put("starts", tree(&e));
                    reconcile_word_clocks(&mut e, &t.text, &w); put("clocks", tree(&e)); put("fragments", json!(fragments_from_timeline(&e, &t, x)));
                }
            }
        }
        use std::io::Write; writeln!(out, "{}", Value::Object(o)).unwrap();
    }
}
