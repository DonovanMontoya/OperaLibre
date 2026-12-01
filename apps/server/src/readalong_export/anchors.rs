//! Insert addressable sentence spans in the original XHTML. Keep offsets into
//! decoded text nodes so entities and multibyte characters survive the edit.
use super::*;
use roxmltree::Node;

struct TextRun<'a> {
    node: Node<'a, 'a>,
    insertions: Vec<(usize, String)>,
}

pub(super) fn annotate(
    xml: &str,
    cues: &[alignment::SyncFragment],
    prefix: &str,
) -> anyhow::Result<String> {
    let document = package::parse(xml)?;
    let body = document
        .descendants()
        .find(|n| n.has_tag_name("body"))
        .context("Chapter has no body.")?;
    let mut runs = Vec::new();
    let mut locations = Vec::new();
    let mut searchable = String::new();
    for node in body.descendants().filter(|n| n.is_text()) {
        if node
            .ancestors()
            .any(|n| n.has_tag_name("style") || n.has_tag_name("script"))
        {
            continue;
        }
        for (offset, ch) in node
            .text()
            .unwrap_or_default()
            .char_indices()
            .filter(|(_, ch)| !ch.is_whitespace())
        {
            searchable.push(ch);
            // Indexed by UTF-8 byte in the search string, including the last
            // byte of a match ending in a multibyte character.
            locations.extend(std::iter::repeat_n(
                (runs.len() as u32, offset as u32),
                ch.len_utf8(),
            ));
        }
        runs.push(TextRun {
            node,
            insertions: vec![],
        });
    }

    let mut cursor = 0;
    for (index, cue) in cues.iter().enumerate() {
        let find = |text: &str| {
            let needle: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            if needle.is_empty() {
                return None;
            }
            let start = cursor + searchable[cursor..].find(&needle)?;
            Some(start..start + needle.len())
        };
        let hit = find(&cue.text)
            .or_else(|| {
                // Older generated maps retain some named XHTML entities verbatim.
                // Prefer the literal cue, including books that print entity names.
                if !cue.text.contains('&') {
                    return None;
                }
                let mut decoded = String::new();
                legacy::append_xhtml_entities(&mut decoded, &cue.text, String::push_str);
                find(&decoded)
            })
            .context("A mapped sentence does not match the paired EPUB in reading order.")?;
        let start = hit.start;
        cursor = hit.end;
        let (a, start_byte) = locations[start];
        let (b, end_byte) = locations[cursor - 1];
        let first = runs[a as usize].node;
        let last = runs[b as usize].node;
        let common = first
            .ancestors()
            .skip(1)
            .find(|n| last.ancestors().any(|m| m == *n))
            .context("Sentence has no common parent.")?;
        let open = format!(
            r#"<span id="{prefix}-gap-{index}"></span><span id="{prefix}-sentence-{index}">"#
        );
        let close = "</span>";
        let end = end_byte as usize + searchable[hit].chars().next_back().unwrap().len_utf8();
        if let (Some(before), Some(after)) = (
            boundary(xml, first, common, &open),
            boundary(xml, last, common, close),
        ) {
            runs[a as usize]
                .insertions
                .push((start_byte as usize, before));
            runs[b as usize].insertions.push((end, after));
        } else {
            // A sentence can cross paragraphs. An inline span cannot contain
            // block elements, so anchor playback at its first text run.
            runs[a as usize]
                .insertions
                .push((start_byte as usize, open));
            runs[a as usize]
                .insertions
                .push((first.text().unwrap_or_default().len(), close.into()));
        }
    }

    let mut output = String::with_capacity(xml.len());
    let mut cursor = 0;
    for run in runs.into_iter().filter(|r| !r.insertions.is_empty()) {
        let range = run.node.range();
        output.push_str(&xml[cursor..range.start]);
        let text = run.node.text().unwrap_or_default();
        let mut start = 0;
        for (end, markup) in run.insertions {
            output.push_str(&opds::xml_escape(&text[start..end]));
            output.push_str(&markup);
            start = end;
        }
        output.push_str(&opds::xml_escape(&text[start..]));
        // roxmltree merges adjacent text and CDATA, but its source range ends
        // at the first token. Replace everything up to the next XML node.
        cursor = if let Some(sibling) = run.node.next_sibling() {
            sibling.range().start
        } else {
            let parent = run.node.parent_element().context("Missing text parent.")?;
            range.end
                + xml[range.end..parent.range().end]
                    .rfind("</")
                    .context("Missing chapter closing tag.")?
        };
    }
    output.push_str(&xml[cursor..]);
    Ok(output)
}

// Split inline styling where a sentence starts inside one element and ends
// outside it. Keep IDs on their original elements so existing links survive.
fn boundary(xml: &str, text: Node<'_, '_>, common: Node<'_, '_>, marker: &str) -> Option<String> {
    let mut closes = String::new();
    let mut opens = Vec::new();
    for ancestor in text.ancestors().skip(1).take_while(|n| *n != common) {
        if !matches!(
            ancestor.tag_name().name(),
            "a" | "b"
                | "big"
                | "cite"
                | "code"
                | "em"
                | "i"
                | "q"
                | "s"
                | "small"
                | "span"
                | "strong"
                | "sub"
                | "sup"
                | "u"
        ) {
            return None;
        }
        let start = ancestor.range().start;
        let child = ancestor.first_child()?;
        let mut opening = xml[start..child.range().start].to_owned();
        for attr in ancestor
            .attributes()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .filter(|a| a.name() == "id")
        {
            opening.replace_range(attr.range().start - start..attr.range().end - start, "");
        }
        let name = opening[1..]
            .split(|c: char| c.is_whitespace() || c == '>')
            .next()?;
        closes.push_str(&format!("</{name}>"));
        opens.push(opening);
    }
    closes.push_str(marker);
    for opening in opens.iter().rev() {
        closes.push_str(opening);
    }
    Some(closes)
}
