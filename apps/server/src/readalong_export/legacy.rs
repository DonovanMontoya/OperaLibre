//! Promote the declarations and metadata used by EPUB 2 to EPUB 3.
use super::*;
use quick_xml::{
    Reader,
    escape::{resolve_html5_entity, resolve_xml_entity},
    events::Event,
};
use std::{fmt::Write as _, ops::Range};

/// Far deeper than any real book. Parsing recurses once per open element, and
/// a stack overflow would end the whole server.
const MAX_XML_DEPTH: usize = 256;

pub(super) fn normalize_xml(mut xml: String) -> anyhow::Result<String> {
    // The reader below skips a byte order mark without counting it, which would
    // shift every offset taken from it.
    if xml.starts_with('\u{feff}') {
        xml.drain(..'\u{feff}'.len_utf8());
    }
    ensure_shallow(&xml)?;
    if !xml.contains("<!DOCTYPE") {
        return Ok(xml);
    }
    // Read markup without loading external DTDs. Resolve the standard XHTML
    // character names locally, leaving comments, CDATA and instructions intact.
    let mut reader = Reader::from_str(&xml);
    let mut out = String::with_capacity(xml.len());
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event()?;
        let raw = &xml[start..reader.buffer_position() as usize];
        match event {
            Event::Eof => break,
            Event::DocType(dtd) => {
                ensure!(!dtd.contains('['), "Custom EPUB DTDs are unsupported.");
            }
            Event::Start(_) | Event::Empty(_) | Event::GeneralRef(_) => {
                append_xhtml_entities(&mut out, raw, |out, value| {
                    out.push_str(&opds::xml_escape(value))
                });
            }
            _ => out.push_str(raw),
        }
    }
    Ok(out)
}

fn ensure_shallow(xml: &str) -> anyhow::Result<()> {
    let mut reader = Reader::from_str(xml);
    let mut depth = 0usize;
    loop {
        match reader.read_event()? {
            Event::Start(_) => {
                depth += 1;
                ensure!(
                    depth <= MAX_XML_DEPTH,
                    "EPUB elements are nested too deeply."
                );
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => return Ok(()),
            _ => (),
        }
    }
}

pub(super) fn append_xhtml_entities(
    out: &mut String,
    raw: &str,
    write_value: impl Fn(&mut String, &str),
) {
    let mut parts = raw.split('&');
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        if let Some((name, rest)) = part.split_once(';')
            && resolve_xml_entity(name).is_none()
            && let Some(value) = resolve_html5_entity(name)
        {
            write_value(out, value);
            out.push_str(rest);
        } else {
            out.push('&');
            out.push_str(part);
        }
    }
}

pub(super) fn metadata(
    metadata: roxmltree::Node<'_, '_>,
    prefix: &str,
    edits: &mut Vec<(Range<usize>, String)>,
    refinements: &mut String,
) -> anyhow::Result<()> {
    for (i, node) in metadata.children().filter(|n| n.is_element()).enumerate() {
        let mut id = node.attribute("id").map(str::to_owned);
        for attr in node
            .attributes()
            .filter(|a| a.namespace() == Some("http://www.idpf.org/2007/opf"))
        {
            edits.push((attr.range(), String::new()));
            let property = attr.name();
            if matches!(property, "role" | "file-as") {
                let id = id.get_or_insert_with(|| {
                    let id = format!("{prefix}-meta-{i}");
                    let pos = attr.range().end;
                    edits.push((pos..pos, format!(r#" id="{id}""#)));
                    id
                });
                write!(
                    refinements,
                    r##"<meta refines="#{}" property="{property}">{}</meta>"##,
                    opds::xml_escape(id),
                    opds::xml_escape(attr.value())
                )?;
            }
        }
    }
    Ok(())
}
