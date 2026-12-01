use super::*;
use roxmltree::{Document, Node};
use std::fmt::Write as _;
use std::ops::Range;
use zip::{ZipArchive, ZipWriter};

pub(super) fn parse(xml: &str) -> anyhow::Result<Document<'_>> {
    Ok(Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )?)
}

fn child<'a>(parent: Node<'a, 'a>, name: &str) -> anyhow::Result<Node<'a, 'a>> {
    parent
        .children()
        .find(|n| n.has_tag_name(name))
        .with_context(|| format!("EPUB is missing {name}."))
}

fn text(archive: &mut ZipArchive<File>, name: &str, budget: &mut u64) -> anyhow::Result<String> {
    let member = archive
        .by_name(name)
        .with_context(|| format!("Missing EPUB member {name}."))?;
    let limit = (*budget).min(8 * 1024 * 1024);
    ensure!(
        member.size() <= limit,
        "EPUB text exceeds the reading limit."
    );
    let mut xml = String::new();
    member.take(limit + 1).read_to_string(&mut xml)?;
    ensure!(
        xml.len() as u64 <= limit,
        "EPUB text exceeds the reading limit."
    );
    *budget -= xml.len() as u64;
    legacy::normalize_xml(xml)
}

fn member_path(base: &str, href: &str) -> anyhow::Result<String> {
    let decoded = percent_encoding::percent_decode_str(href).decode_utf8()?;
    ensure!(
        !decoded.starts_with('/') && !decoded.contains(['\\', ':', '\0']),
        "Invalid EPUB resource path."
    );
    let mut parts: Vec<_> = base.split('/').filter(|s| !s.is_empty()).collect();
    for part in decoded.split('/') {
        match part {
            "." | "" => (),
            ".." => {
                parts.pop().context("Resource outside EPUB.")?;
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

fn add_text(writer: &mut ZipWriter<File>, path: &str, contents: &str) -> anyhow::Result<()> {
    writer.start_file(
        path,
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
    )?;
    writer.write_all(contents.as_bytes())?;
    Ok(())
}

fn duration(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn edited(xml: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|e| e.0.start);
    let mut result = String::new();
    let mut pos = 0;
    for (range, replacement) in edits {
        result.push_str(&xml[pos..range.start]);
        result.push_str(&replacement);
        pos = range.end;
    }
    result.push_str(&xml[pos..]);
    result
}

// The KOReader plugin recognizes double-quoted attributes and self-closing
// manifest items. EPUB permits both quotation styles and explicit end tags.
fn reader_markup(xml: &str) -> anyhow::Result<String> {
    let doc = parse(xml)?;
    let mut edits = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "rootfile" | "item" | "itemref"))
    {
        for attr in node.attributes() {
            let range = attr.range_value();
            let range = range.start - 1..range.end + 1;
            if xml.as_bytes()[range.start] == b'\'' {
                edits.push((range, format!("\"{}\"", opds::xml_escape(attr.value()))));
            }
        }
        if node.has_tag_name("item") {
            let range = node.range();
            if let Some(close) = xml[range.clone()].rfind("</") {
                let open_end = xml[range.start..range.start + close]
                    .rfind('>')
                    .context("Invalid manifest item.")?;
                edits.push((range.start + open_end..range.end, "/>".into()));
            }
        }
    }
    Ok(edited(xml, edits))
}

fn insert_before_end(
    node: Node<'_, '_>,
    xml: &str,
    value: String,
) -> anyhow::Result<(Range<usize>, String)> {
    let range = node.range();
    let pos = range.start
        + xml[range.clone()]
            .rfind("</")
            .context("Empty EPUB package section.")?;
    Ok((pos..pos, value))
}

fn millis(seconds: f64) -> u64 {
    (seconds * 1000.0).round() as u64
}

// The plugin looks up ZIP members directly. Resolve dot segments before
// emitting the relative URI, and encode punctuation that belongs to the name.
fn relative_member_href(directory: &str, member: &str) -> String {
    const ENCODE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    let mut parts = member.split('/').peekable();
    let levels_up = directory
        .split_terminator('/')
        .skip_while(|dir| parts.next_if_eq(dir).is_some())
        .count();
    let path = parts.collect::<Vec<_>>().join("/");
    format!(
        "{}{}",
        "../".repeat(levels_up),
        percent_encoding::utf8_percent_encode(&path, ENCODE)
    )
}

fn overlay(
    href: &str,
    cues: &[alignment::SyncFragment],
    chapter: Range<u64>,
    tracks: &[AudioTrack],
    prefix: &str,
    gaps: &[(u64, u64)],
) -> anyhow::Result<String> {
    let mut smil = format!(
        r#"<smil xmlns="http://www.w3.org/ns/SMIL" xmlns:epub="http://www.idpf.org/2007/ops" version="3.0"><body><seq epub:textref="{href}">"#
    );
    // Play the complete recording, including introductions and unaligned
    // passages. Only the mapped parts address a visible sentence.
    let mut pos = chapter.start;
    for (i, cue) in cues.iter().enumerate() {
        let next = cues
            .get(i + 1)
            .map_or(chapter.end, |cue| millis(cue.start_seconds));
        let begin = millis(cue.start_seconds);
        let end = millis(cue.end_seconds);
        while pos < next {
            let track_idx = tracks.partition_point(|t| t.end_ms <= pos);
            let track = &tracks[track_idx];
            let mut stop = next.min(track.end_ms);
            let mut mapped = pos >= begin && pos < end;
            if pos < begin {
                stop = stop.min(begin);
            }
            if mapped {
                stop = stop.min(end);
            }
            if let Some(&(start, end)) = gaps.get(gaps.partition_point(|g| g.1 <= pos)) {
                if start <= pos {
                    mapped = false;
                    stop = stop.min(end);
                } else {
                    stop = stop.min(start);
                }
            }
            let target = if mapped { "sentence" } else { "gap" };
            write!(
                smil,
                r#"<par><text src="{href}#{prefix}-{target}-{i}"/><audio src="{}" clipBegin="{}" clipEnd="{}"/></par>"#,
                track.href(track_idx),
                duration(pos - track.start_ms),
                duration(stop - track.start_ms)
            )?;
            pos = stop;
        }
    }
    smil.push_str("</seq></body></smil>");
    Ok(smil)
}

pub(super) fn write(
    ebook: File,
    map: &alignment::SyncMap,
    tracks: &[AudioTrack],
    writer: &mut ZipWriter<File>,
) -> anyhow::Result<String> {
    let mut archive = util::open_zip_file(ebook)?;
    ensure!(
        !archive.has_overlapping_entries()?,
        "EPUB archive entries overlap."
    );
    let mut budget = alignment::EPUB_TEXT_BYTES;
    let container = text(&mut archive, "META-INF/container.xml", &mut budget)?;
    let doc = parse(&container)?;
    let opf_path = doc
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .context("No EPUB package document.")?;
    let base = opf_path.rsplit_once('/').map_or("", |(p, _)| p);
    let opf = text(&mut archive, opf_path, &mut budget)?;
    let doc = parse(&opf)?;
    let package = doc.root_element();
    let version = package
        .attribute_node("version")
        .context("Missing EPUB version.")?;
    let legacy = version.value().starts_with("2.");
    let manifest = child(package, "manifest")?;
    let metadata = child(package, "metadata")?;
    let spine = child(package, "spine")?;
    let entries: HashMap<_, _> = manifest
        .children()
        .filter(|n| n.has_tag_name("item"))
        .filter_map(|n| Some((n.attribute("id")?, n)))
        .collect();
    ensure!(
        !entries.values().any(|n| n.has_attribute("media-overlay")),
        "This EPUB already contains media overlays."
    );
    let ids: HashSet<_> = doc
        .descendants()
        .filter_map(|n| n.attribute("id"))
        .collect();
    let folder = (1..)
        .map(|n| format!("ol-readalong-{n}"))
        .find(|f| {
            let dir = if base.is_empty() {
                format!("{f}/")
            } else {
                format!("{base}/{f}/")
            };
            !archive
                .file_names()
                .flatten()
                .any(|name| name.starts_with(&dir))
                && !ids.iter().any(|id| id.starts_with(f))
        })
        .unwrap();
    let dir = member_path(base, &folder)? + "/";

    let book_end = tracks.last().context("This book has no audio.")?.end_ms;
    ensure!(
        (1..=alignment::SYNC_MAP_VERSION).contains(&map.version)
            && map.is_sentence_precise()
            && !map.fragments.is_empty(),
        "A sentence sync map is required."
    );
    let mut groups = HashMap::new();
    let mut offset = 0;
    for section in map.fragments.chunk_by(|a, b| a.href == b.href) {
        let range = offset..offset + section.len();
        offset = range.end;
        ensure!(
            groups.insert(section[0].href.as_str(), range).is_none(),
            "The sync map revisits an earlier EPUB chapter."
        );
    }
    let mut previous = 0.0;
    for cue in &map.fragments {
        ensure!(
            cue.start_seconds >= previous
                && cue.end_seconds > cue.start_seconds
                && millis(cue.start_seconds) < book_end
                && cue.end_seconds * 1000.0 <= book_end as f64 + 100.0,
            "Sync map times do not match this audiobook."
        );
        previous = cue.start_seconds;
    }
    let mut gaps = Vec::new();
    for gap in &map.recovery_gaps {
        ensure!(
            gap.start_seconds >= 0.0 && gap.end_seconds >= gap.start_seconds,
            "Invalid recovery gap."
        );
        gaps.push((
            (gap.start_seconds * 1000.0).round() as u64,
            (gap.end_seconds * 1000.0).round() as u64,
        ));
    }
    gaps.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in gaps {
        if let Some(last) = merged.last_mut().filter(|g| g.1 >= start) {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }

    writer.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )?;
    writer.write_all(b"application/epub+zip")?;
    add_text(
        writer,
        "META-INF/container.xml",
        &reader_markup(&container)?,
    )?;
    let mut replaced = HashSet::from([
        opf_path.to_owned(),
        "mimetype".into(),
        "META-INF/container.xml".into(),
    ]);
    let mut items = String::new();
    for (i, track) in tracks.iter().enumerate() {
        write!(
            items,
            r#"<item id="{folder}-a{i}" href="{folder}/{}" media-type="{}"/>"#,
            track.href(i),
            track.media_type()
        )?;
    }
    let mut edits = Vec::new();
    let mut durations = String::new();
    let mut nav = String::new();
    let mut total = 0;
    let mut next_cue = 0;
    for (i, reference) in spine
        .children()
        .filter(|n| n.has_tag_name("itemref"))
        .enumerate()
    {
        let item = entries
            .get(reference.attribute("idref").unwrap_or(""))
            .context("Unknown EPUB spine item.")?;
        let href = item.attribute("href").context("Missing chapter href.")?;
        write!(
            nav,
            r#"<li><a href="../{}">Section {}</a></li>"#,
            opds::xml_escape(href),
            i + 1
        )?;
        let Some(range) = groups.remove(href) else {
            continue;
        };
        ensure!(
            range.start == next_cue,
            "The sync map and EPUB chapter order differ."
        );
        next_cue = range.end;
        let end = map
            .fragments
            .get(range.end)
            .map_or(book_end, |cue| millis(cue.start_seconds));
        let start = if range.start == 0 {
            0
        } else {
            millis(map.fragments[range.start].start_seconds)
        };
        let cues = &map.fragments[range];
        let path = member_path(base, href)?;
        let chapter = text(&mut archive, &path, &mut budget)?;
        let prefix = (1..)
            .map(|n| format!("ol-cue-{n}"))
            .find(|p| !chapter.contains(p))
            .unwrap();
        let length = end - start;
        let smil = overlay(
            &relative_member_href(&dir, &path),
            cues,
            start..end,
            tracks,
            &prefix,
            &merged,
        )?;
        let marked = anchors::annotate(&chapter, cues, &prefix)?;
        ensure!(
            replaced.insert(path.clone()),
            "Two spine items use the same chapter."
        );
        add_text(writer, &path, &marked)?;
        add_text(writer, &format!("{dir}{i}.smil"), &smil)?;
        write!(
            items,
            r#"<item id="{folder}-s{i}" href="{folder}/{i}.smil" media-type="application/smil+xml"/>"#
        )?;
        let id = item.attribute_node("id").context("Missing chapter ID.")?;
        let pos = id.range().end;
        edits.push((pos..pos, format!(r#" media-overlay="{folder}-s{i}""#)));
        write!(
            durations,
            r##"<meta property="media:duration" refines="#{folder}-s{i}">{}</meta>"##,
            duration(length)
        )?;
        total += length;
    }
    ensure!(
        groups.is_empty() && total > 0,
        "The sync map does not point to playable text in this EPUB."
    );
    write!(
        durations,
        r#"<meta property="media:duration">{}</meta>"#,
        duration(total)
    )?;
    if !entries.values().any(|n| {
        n.attribute("properties")
            .is_some_and(|v| v.split_whitespace().any(|p| p == "nav"))
    }) {
        let contents = format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><h1>Contents</h1><ol>{nav}</ol></nav></body></html>"#
        );
        add_text(writer, &format!("{dir}contents.xhtml"), &contents)?;
        write!(
            items,
            r#"<item id="{folder}-nav" href="{folder}/contents.xhtml" properties="nav" media-type="application/xhtml+xml"/>"#
        )?;
    }
    if legacy {
        legacy::metadata(metadata, &folder, &mut edits, &mut durations)?;
        for item in entries
            .values()
            .filter(|item| item.attribute("media-type") == Some("application/xhtml+xml"))
        {
            let href = item
                .attribute("href")
                .context("Missing XHTML resource href.")?;
            let path = member_path(base, href)?;
            if replaced.insert(path.clone()) {
                let xml = text(&mut archive, &path, &mut budget)?;
                add_text(writer, &path, &xml)?;
            }
        }
    }
    edits.push((version.range_value(), "3.0".into()));
    let modified = rfc3339_utc(unix_now_seconds());
    if let Some(m) = metadata
        .children()
        .find(|n| n.attribute("property") == Some("dcterms:modified"))
    {
        edits.push((
            m.range(),
            format!(r#"<meta property="dcterms:modified">{modified}</meta>"#),
        ));
    } else {
        write!(
            durations,
            r#"<meta property="dcterms:modified">{modified}</meta>"#
        )?;
    }
    edits.push(insert_before_end(manifest, &opf, items)?);
    edits.push(insert_before_end(metadata, &opf, durations)?);
    add_text(writer, opf_path, &reader_markup(&edited(&opf, edits))?)?;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if replaced.contains(entry.name()?.as_ref()) {
            continue;
        }
        ensure!(
            entry.enclosed_name().is_some() && !entry.is_symlink(),
            "Invalid EPUB archive entry."
        );
        writer.raw_copy_file(entry)?;
    }
    Ok(dir)
}
