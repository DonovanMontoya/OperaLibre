//! Promote the declarations and metadata used by EPUB 2 to EPUB 3.
use super::*;
use std::{fmt::Write as _, ops::Range};

#[path = "xhtml_entities.rs"]
mod xhtml_entities;

fn resolve_xhtml_entity(name: &str) -> Option<&'static str> {
    if matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") {
        return None;
    }
    xhtml_entities::HTML5_ENTITIES
        .binary_search_by_key(&name, |(entity, _)| *entity)
        .ok()
        .map(|index| xhtml_entities::HTML5_ENTITIES[index].1)
}

fn scan_tag_end(bytes: &[u8], start: usize, reject_internal_dtd: bool) -> anyhow::Result<usize> {
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
        } else {
            match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'[' if reject_internal_dtd => {
                    anyhow::bail!("Custom EPUB DTDs are unsupported.");
                }
                b'>' => return Ok(i + 1),
                _ => {}
            }
        }
        i += 1;
    }
    anyhow::bail!("Unterminated XML declaration or tag.");
}

pub(super) fn normalize_xml(xml: String) -> anyhow::Result<String> {
    if !xml.contains("<!DOCTYPE") {
        return Ok(xml);
    }
    // Read markup without loading external DTDs. Resolve the standard XHTML
    // character names locally, leaving comments, CDATA and instructions intact.
    let bytes = xml.as_bytes();
    let mut out = String::with_capacity(xml.len());
    let mut pos = 0;
    while pos < bytes.len() {
        let rest = &bytes[pos..];
        if rest.starts_with(b"<!--") {
            let len = xml[pos + 4..]
                .find("-->")
                .context("Unterminated XML comment.")?
                + 7;
            out.push_str(&xml[pos..pos + len]);
            pos += len;
        } else if rest.starts_with(b"<![CDATA[") {
            let len = xml[pos + 9..]
                .find("]]>")
                .context("Unterminated XML CDATA section.")?
                + 12;
            out.push_str(&xml[pos..pos + len]);
            pos += len;
        } else if rest.starts_with(b"<?") {
            let len = xml[pos + 2..]
                .find("?>")
                .context("Unterminated XML processing instruction.")?
                + 4;
            out.push_str(&xml[pos..pos + len]);
            pos += len;
        } else if rest.starts_with(b"<!DOCTYPE")
            && rest
                .get(9)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            pos = scan_tag_end(bytes, pos + 9, true)?;
        } else if rest[0] == b'<' {
            let end = scan_tag_end(bytes, pos + 1, false)?;
            append_xhtml_entities(&mut out, &xml[pos..end], |out, value| {
                out.push_str(&opds::xml_escape(value))
            });
            pos = end;
        } else {
            let end = xml[pos..].find('<').map_or(bytes.len(), |off| pos + off);
            append_xhtml_entities(&mut out, &xml[pos..end], |out, value| {
                out.push_str(&opds::xml_escape(value))
            });
            pos = end;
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
            && let Some(value) = resolve_xhtml_entity(name)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xhtml_entity_table_is_sorted_and_resolves_standard_entities() {
        for pair in xhtml_entities::HTML5_ENTITIES.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "unsorted entity table: {} >= {}",
                pair[0].0,
                pair[1].0
            );
        }
        assert_eq!(resolve_xhtml_entity("nbsp"), Some("\u{00a0}"));
        assert_eq!(resolve_xhtml_entity("NonBreakingSpace"), Some("\u{00a0}"));
        assert_eq!(resolve_xhtml_entity("eacute"), Some("é"));
        assert_eq!(resolve_xhtml_entity("mdash"), Some("—"));
        assert_eq!(resolve_xhtml_entity("amp"), None);
        assert_eq!(resolve_xhtml_entity("lt"), None);
        assert_eq!(resolve_xhtml_entity("gt"), None);
        assert_eq!(resolve_xhtml_entity("quot"), None);
        assert_eq!(resolve_xhtml_entity("apos"), None);
    }

    #[test]
    fn normalize_xml_strips_doctype_resolves_entities_and_preserves_comments_and_cdata() {
        let input = r#"<?xml version="1.0"?><!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd"><html title="A&nbsp;B"><!-- &nbsp; --><![CDATA[&eacute;]]><p>H&eacute;llo &amp; &mdash;</p></html>"#;
        let out = normalize_xml(input.to_string()).unwrap();
        assert!(!out.contains("<!DOCTYPE"));
        assert!(out.starts_with(r#"<?xml version="1.0"?>"#));
        assert!(out.contains("<!-- &nbsp; -->"));
        assert!(out.contains("<![CDATA[&eacute;]]>"));
        assert!(out.contains("title=\"A\u{00a0}B\""));
        assert!(out.contains("<p>Héllo &amp; —</p>"));
    }

    #[test]
    fn normalize_xml_rejects_custom_internal_dtd_subsets() {
        let custom = r#"<!DOCTYPE html [<!ENTITY x "hello">]><html>&x;</html>"#;
        assert!(normalize_xml(custom.to_string()).is_err());
    }
}
