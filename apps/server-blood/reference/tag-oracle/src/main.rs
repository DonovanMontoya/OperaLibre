use lofty::{file::{AudioFile, TaggedFileExt}, picture::PictureType, tag::ItemValue};
fn describe(path: &str) -> Option<String> {
    lofty::config::apply_global_options(lofty::config::GlobalOptions::new().allocation_limit(32 << 20).preserve_format_specific_items(false));
    // As the server does: the extension decides when the contents do not.
    let reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let probe = match lofty::file::FileType::from_path(path) { Some(kind) => lofty::probe::Probe::with_file_type(reader, kind), None => lofty::probe::Probe::new(reader) };
    let file = probe.guess_file_type().ok()?.read().ok()?;
    let mut out = file.properties().duration().as_millis().to_string();
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        for i in tag.items() {
            let v = match i.value() { ItemValue::Text(v) | ItemValue::Locator(v) => serde_json::to_string(v).unwrap(), ItemValue::Binary(b) => format!("<{}>", b.len()) };
            out += &format!(" {:?}={}/{}", i.key(), v, serde_json::to_string(i.description()).unwrap());
        }
        for p in tag.pictures() { out += &format!(" picture:{}:{}", p.pic_type() == PictureType::CoverFront, p.data().len()); }
    }
    Some(out)
}
fn main() { for line in std::io::stdin().lines() { let line = line.unwrap(); println!("{}", std::panic::catch_unwind(|| describe(&line)).ok().flatten().unwrap_or("none".into())); } }
