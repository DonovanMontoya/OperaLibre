//! PDF page text extraction and image counting.

use crate::{
    cmap::{FontDecoder, parse_differences_array},
    document::{Document, PageRef},
    filters::decode_stream,
    lexer::{Lexer, ObjId, Object, is_delimiter, is_whitespace},
};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_FORM_DEPTH: usize = 16;
const MAX_CONTENT_STREAMS_PER_PAGE: usize = 1024;
const MAX_XOBJECTS_PER_RESOURCE: usize = 4096;
const MAX_FONTS_PER_RESOURCE: usize = 1024;
const MAX_OPERANDS_STACK: usize = 128;

pub(crate) struct PageStats {
    pub(crate) text_characters: u64,
    pub(crate) image_count: u64,
}

struct PageBudget {
    remaining: usize,
    mapping_budget: usize,
}

impl PageBudget {
    fn new(limit: usize) -> Self {
        Self {
            remaining: limit,
            mapping_budget: limit.min(8 * 1024 * 1024),
        }
    }

    fn decode_stream(
        &mut self,
        doc: &Document<'_>,
        dict: &BTreeMap<Vec<u8>, Object>,
        range: (usize, usize),
    ) -> Option<Vec<u8>> {
        if self.remaining == 0 {
            return None;
        }
        let raw = doc.stream_raw_bytes(range)?;
        // A failed filter may already have consumed the entire allowance.
        let limit = std::mem::take(&mut self.remaining);
        let decoded = decode_stream(raw, dict, limit).ok()?;
        self.remaining = limit.saturating_sub(decoded.len());
        Some(decoded)
    }
}

pub(crate) fn inspect_page(
    doc: &Document<'_>,
    page: &PageRef,
    max_page_decompressed: usize,
) -> PageStats {
    let mut budget = PageBudget::new(max_page_decompressed);
    let resources = page.inherited_resources.as_ref();

    let mut visited_forms_images = HashSet::new();
    let mut image_count = resources
        .map(|res| count_resource_images(doc, res, 0, &mut visited_forms_images))
        .unwrap_or(0);

    let mut extracted = String::new();
    let mut inline_images = 0u64;
    let mut visited_forms_text = HashSet::new();

    if let Some(contents_obj) = page.dict.get(b"Contents".as_slice()) {
        let streams = collect_content_streams(doc, contents_obj, &mut budget);
        if !streams.is_empty() {
            let fonts = resources
                .map(|res| load_resource_fonts(doc, res, &mut budget))
                .unwrap_or_default();
            let xobjects = resources
                .and_then(|res| res.get(b"XObject".as_slice()))
                .and_then(|x| doc.resolve_dict(x));
            for stream_bytes in streams {
                extract_from_content_stream(
                    doc,
                    &stream_bytes,
                    &fonts,
                    xobjects.as_ref(),
                    0,
                    &mut budget,
                    &mut visited_forms_text,
                    &mut extracted,
                    &mut inline_images,
                );
                if extracted.len() < MAX_TEXT_BYTES {
                    extracted.push('\n');
                }
            }
        }
    }

    image_count = image_count.saturating_add(inline_images);
    PageStats {
        text_characters: count_text(&extracted),
        image_count,
    }
}

fn count_resource_images(
    doc: &Document<'_>,
    resources: &BTreeMap<Vec<u8>, Object>,
    depth: usize,
    visited_forms: &mut HashSet<ObjId>,
) -> u64 {
    if depth > MAX_FORM_DEPTH {
        return 0;
    }
    let Some(xobj_obj) = resources.get(b"XObject".as_slice()) else {
        return 0;
    };
    let Some(xobj_dict) = doc.resolve_dict(xobj_obj) else {
        return 0;
    };

    let mut count = 0u64;
    for (_, val) in xobj_dict.iter().take(MAX_XOBJECTS_PER_RESOURCE) {
        let ref_id = val.as_ref();
        let Some(resolved) = doc.resolve(val) else {
            continue;
        };
        let Some(dict) = resolved.as_dict() else {
            continue;
        };
        match dict.get(b"Subtype".as_slice()).and_then(Object::as_name) {
            Some(b"Image") => {
                count = count.saturating_add(1);
            }
            Some(b"Form") => {
                if let Some(id) = ref_id
                    && !visited_forms.insert(id)
                {
                    continue;
                }
                if let Some(form_res) = dict
                    .get(b"Resources".as_slice())
                    .and_then(|r| doc.resolve_dict(r))
                {
                    count = count.saturating_add(count_resource_images(
                        doc,
                        &form_res,
                        depth + 1,
                        visited_forms,
                    ));
                }
            }
            _ => {}
        }
    }
    count
}

fn load_resource_fonts(
    doc: &Document<'_>,
    resources: &BTreeMap<Vec<u8>, Object>,
    budget: &mut PageBudget,
) -> HashMap<Vec<u8>, FontDecoder> {
    let mut map = HashMap::new();
    let Some(font_obj) = resources.get(b"Font".as_slice()) else {
        return map;
    };
    let Some(font_dict) = doc.resolve_dict(font_obj) else {
        return map;
    };
    for (name, val) in font_dict.iter().take(MAX_FONTS_PER_RESOURCE) {
        if budget.mapping_budget == 0 {
            break;
        }
        let Some(fdict) = doc.resolve_dict(val) else {
            continue;
        };
        let is_type0 =
            fdict.get(b"Subtype".as_slice()).and_then(Object::as_name) == Some(b"Type0".as_slice());

        let to_unicode_bytes = fdict
            .get(b"ToUnicode".as_slice())
            .and_then(|tu| doc.resolve(tu))
            .and_then(|obj| match obj {
                Object::Stream { dict, range } => budget.decode_stream(doc, &dict, range),
                _ => None,
            });

        let mut encoding_name: Option<Vec<u8>> = None;
        let mut differences = HashMap::new();
        if let Some(enc_obj) = fdict.get(b"Encoding".as_slice())
            && let Some(resolved) = doc.resolve(enc_obj)
        {
            match resolved {
                Object::Name(n) => encoding_name = Some(n),
                Object::Dict(enc_dict) => {
                    encoding_name = enc_dict
                        .get(b"BaseEncoding".as_slice())
                        .and_then(Object::as_name)
                        .map(|s| s.to_vec());
                    if let Some(diff_obj) = enc_dict.get(b"Differences".as_slice())
                        && let Some(Object::Array(items)) = doc.resolve(diff_obj)
                    {
                        differences = parse_differences_array(&items, &mut budget.mapping_budget);
                    }
                }
                _ => {}
            }
        }

        let decoder = FontDecoder::from_parts(
            to_unicode_bytes.as_deref(),
            encoding_name.as_deref(),
            differences,
            is_type0,
            &mut budget.mapping_budget,
        );
        map.insert(name.clone(), decoder);
    }
    map
}

fn collect_content_streams(
    doc: &Document<'_>,
    contents_obj: &Object,
    budget: &mut PageBudget,
) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let Some(resolved) = doc.resolve(contents_obj) else {
        return out;
    };
    match resolved {
        Object::Stream { dict, range } => {
            if let Some(bytes) = budget.decode_stream(doc, &dict, range) {
                out.push(bytes);
            }
        }
        Object::Array(items) => {
            for item in items.iter().take(MAX_CONTENT_STREAMS_PER_PAGE) {
                if let Some(Object::Stream { dict, range }) = doc.resolve(item)
                    && let Some(bytes) = budget.decode_stream(doc, &dict, range)
                {
                    out.push(bytes);
                }
            }
        }
        _ => {}
    }
    out
}

#[expect(
    clippy::too_many_arguments,
    reason = "Recursive Form XObject traversal shares page budget, font table, and output buffers."
)]
fn extract_from_content_stream(
    doc: &Document<'_>,
    stream: &[u8],
    fonts: &HashMap<Vec<u8>, FontDecoder>,
    xobjects: Option<&BTreeMap<Vec<u8>, Object>>,
    form_depth: usize,
    budget: &mut PageBudget,
    visited_forms: &mut HashSet<ObjId>,
    out: &mut String,
    inline_images: &mut u64,
) {
    let fallback_font = FontDecoder::fallback();
    let mut current_font: Option<Vec<u8>> = None;
    let mut operands: Vec<Object> = Vec::with_capacity(16);
    let mut lex = Lexer::new(stream, 0);

    while lex.pos() < stream.len() {
        lex.skip_ws_and_comments();
        if lex.pos() >= stream.len() {
            break;
        }
        let b = stream[lex.pos()];
        if matches!(b, b'/' | b'(' | b'<' | b'[')
            || b.is_ascii_digit()
            || matches!(b, b'+' | b'-' | b'.')
        {
            if let Some(obj) = lex.parse_object() {
                if operands.len() >= MAX_OPERANDS_STACK {
                    operands.clear();
                }
                operands.push(obj);
            } else {
                lex.set_pos(lex.pos() + 1);
            }
            continue;
        }
        if is_delimiter(b) {
            lex.set_pos(lex.pos() + 1);
            continue;
        }
        let Some(op) = lex.read_keyword() else {
            break;
        };
        match op {
            b"BT" | b"ET" | b"T*" => {
                push_space(out);
            }
            b"Td" | b"TD" | b"Tm" => {
                push_space(out);
            }
            b"Tf" => {
                if operands.len() >= 2
                    && let Some(name) = operands[operands.len() - 2].as_name()
                {
                    current_font = Some(name.to_vec());
                }
            }
            b"Tj" => {
                if let Some(bytes) = operands.last().and_then(Object::as_str) {
                    let decoder = current_font
                        .as_deref()
                        .and_then(|n| fonts.get(n))
                        .unwrap_or(&fallback_font);
                    decoder.decode_bytes(bytes, out, MAX_TEXT_BYTES);
                }
            }
            b"'" => {
                push_space(out);
                if let Some(bytes) = operands.last().and_then(Object::as_str) {
                    let decoder = current_font
                        .as_deref()
                        .and_then(|n| fonts.get(n))
                        .unwrap_or(&fallback_font);
                    decoder.decode_bytes(bytes, out, MAX_TEXT_BYTES);
                }
            }
            b"\"" => {
                push_space(out);
                if let Some(bytes) = operands.last().and_then(Object::as_str) {
                    let decoder = current_font
                        .as_deref()
                        .and_then(|n| fonts.get(n))
                        .unwrap_or(&fallback_font);
                    decoder.decode_bytes(bytes, out, MAX_TEXT_BYTES);
                }
            }
            b"TJ" => {
                if let Some(items) = operands.last().and_then(Object::as_array) {
                    let decoder = current_font
                        .as_deref()
                        .and_then(|n| fonts.get(n))
                        .unwrap_or(&fallback_font);
                    for item in items {
                        match item {
                            Object::Str(bytes) => decoder.decode_bytes(bytes, out, MAX_TEXT_BYTES),
                            other => {
                                // Large negative kerning displacement indicates a word space.
                                if let Some(adj) = other.as_f64()
                                    && adj <= -150.0
                                {
                                    push_space(out);
                                }
                            }
                        }
                    }
                }
            }
            b"Do" => {
                if form_depth < MAX_FORM_DEPTH
                    && let Some(xobj_name) = operands.last().and_then(Object::as_name)
                    && let Some(xobj_ref) = xobjects.and_then(|m| m.get(xobj_name))
                {
                    let ref_id = xobj_ref.as_ref();
                    let can_visit = ref_id.is_none_or(|id| visited_forms.insert(id));
                    if can_visit
                        && let Some(Object::Stream { dict, range }) = doc.resolve(xobj_ref)
                        && dict.get(b"Subtype".as_slice()).and_then(Object::as_name)
                            == Some(b"Form".as_slice())
                        && let Some(form_bytes) = budget.decode_stream(doc, &dict, range)
                    {
                        let form_res = dict
                            .get(b"Resources".as_slice())
                            .and_then(|r| doc.resolve_dict(r));
                        let form_fonts = form_res
                            .as_ref()
                            .map(|r| load_resource_fonts(doc, r, budget));
                        let form_xobjs = form_res
                            .as_ref()
                            .and_then(|r| r.get(b"XObject".as_slice()))
                            .and_then(|x| doc.resolve_dict(x));
                        push_space(out);
                        extract_from_content_stream(
                            doc,
                            &form_bytes,
                            form_fonts.as_ref().unwrap_or(fonts),
                            form_xobjs.as_ref().or(xobjects),
                            form_depth + 1,
                            budget,
                            visited_forms,
                            out,
                            inline_images,
                        );
                        push_space(out);
                    }
                }
            }
            b"BI" => {
                *inline_images = inline_images.saturating_add(1);
                skip_inline_image(&mut lex, stream);
            }
            _ => {}
        }
        operands.clear();
    }
}

fn push_space(out: &mut String) {
    if out.len() < MAX_TEXT_BYTES && !out.is_empty() && !out.ends_with(|c: char| c.is_whitespace())
    {
        out.push(' ');
    }
}

fn skip_inline_image(lex: &mut Lexer<'_>, stream: &[u8]) {
    // Advance past inline image key/value pairs until the `ID` operator.
    while lex.pos() < stream.len() {
        lex.skip_ws_and_comments();
        if lex.pos() >= stream.len() {
            return;
        }
        let b = stream[lex.pos()];
        if matches!(b, b'/' | b'(' | b'<' | b'[') {
            if lex.parse_object().is_none() {
                lex.set_pos(lex.pos() + 1);
            }
        } else if is_delimiter(b) {
            lex.set_pos(lex.pos() + 1);
        } else if let Some(kw) = lex.read_keyword() {
            if kw == b"ID" {
                // Single whitespace byte precedes raw inline image data.
                if lex.pos() < stream.len() && is_whitespace(stream[lex.pos()]) {
                    lex.set_pos(lex.pos() + 1);
                }
                break;
            }
        } else {
            return;
        }
    }
    // Scan for `EI` bounded by whitespace/delimiters.
    let mut pos = lex.pos();
    while pos + 2 <= stream.len() {
        if &stream[pos..pos + 2] == b"EI" {
            let before_ok = pos == 0 || is_whitespace(stream[pos - 1]);
            let after_ok = pos + 2 == stream.len()
                || is_whitespace(stream[pos + 2])
                || is_delimiter(stream[pos + 2]);
            if before_ok && after_ok {
                lex.set_pos(pos + 2);
                return;
            }
        }
        pos += 1;
    }
    lex.set_pos(stream.len());
}

/// Counts whitespace-normalized text characters (single spaces between words).
pub fn count_text(text: &str) -> u64 {
    let mut count = 0u64;
    for word in text.split_whitespace() {
        count += word.chars().count() as u64 + 1;
    }
    count.saturating_sub(1)
}
