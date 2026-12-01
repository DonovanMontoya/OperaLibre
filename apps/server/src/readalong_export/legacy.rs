//! Promote the declarations and metadata used by EPUB 2 to EPUB 3.
use super::*;
use quick_xml::{
    Reader,
    escape::{resolve_html5_entity, resolve_xml_entity},
    events::Event,
};
use std::{fmt::Write as _, ops::Range};

pub(super) fn normalize_xml(xml: String) -> anyhow::Result<String> {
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
                ensure!(!dtd.contains(&b'['), "Custom EPUB DTDs are unsupported.");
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
