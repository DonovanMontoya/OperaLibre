//! Minimal, bounded PDF object lexer and parser.

use std::collections::BTreeMap;

pub(crate) type ObjId = (u32, u16);

const MAX_PARSE_DEPTH: usize = 64;
const MAX_ARRAY_ITEMS: usize = 200_000;
const MAX_DICT_ENTRIES: usize = 50_000;
const MAX_NAME_BYTES: usize = 1024;
const MAX_STRING_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Name(Vec<u8>),
    Str(Vec<u8>),
    Array(Vec<Object>),
    Dict(BTreeMap<Vec<u8>, Object>),
    /// A stream's dictionary and the raw byte range `(start, end)` within the
    /// underlying PDF buffer.
    Stream {
        dict: BTreeMap<Vec<u8>, Object>,
        range: (usize, usize),
    },
    Ref(ObjId),
}

impl Object {
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::Real(f) => Some(*f),
            _ => None,
        }
    }

    pub(crate) fn as_name(&self) -> Option<&[u8]> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&[u8]> {
        match self {
            Self::Str(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Object]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_dict(&self) -> Option<&BTreeMap<Vec<u8>, Object>> {
        match self {
            Self::Dict(dict) | Self::Stream { dict, .. } => Some(dict),
            _ => None,
        }
    }

    pub(crate) fn as_ref(&self) -> Option<ObjId> {
        match self {
            Self::Ref(id) => Some(*id),
            _ => None,
        }
    }
}

pub(crate) fn is_whitespace(b: u8) -> bool {
    matches!(b, 0x00 | 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

pub(crate) fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

pub(crate) fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) struct Lexer<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos: pos.min(data.len()),
        }
    }

    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    pub(crate) fn set_pos(&mut self, pos: usize) {
        self.pos = pos.min(self.data.len());
    }

    pub(crate) fn remaining(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub(crate) fn skip_ws_and_comments(&mut self) {
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            if is_whitespace(b) {
                self.pos += 1;
            } else if b == b'%' {
                self.pos += 1;
                while self.pos < self.data.len()
                    && self.data[self.pos] != b'\n'
                    && self.data[self.pos] != b'\r'
                {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    pub(crate) fn read_keyword(&mut self) -> Option<&'a [u8]> {
        self.skip_ws_and_comments();
        let start = self.pos;
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            if is_whitespace(b) || is_delimiter(b) {
                break;
            }
            self.pos += 1;
        }
        (self.pos > start).then_some(&self.data[start..self.pos])
    }

    pub(crate) fn parse_object(&mut self) -> Option<Object> {
        self.parse_object_depth(0)
    }

    fn parse_object_depth(&mut self, depth: usize) -> Option<Object> {
        if depth > MAX_PARSE_DEPTH {
            return None;
        }
        self.skip_ws_and_comments();
        let b = *self.data.get(self.pos)?;
        match b {
            b'/' => self.parse_name().map(Object::Name),
            b'(' => Some(Object::Str(self.parse_literal_string()?)),
            b'<' => {
                if self.data.get(self.pos + 1) == Some(&b'<') {
                    self.parse_dict(depth + 1)
                } else {
                    Some(Object::Str(self.parse_hex_string()?))
                }
            }
            b'[' => self.parse_array(depth + 1),
            b']' | b'>' | b')' => None,
            _ => self.parse_atom_or_ref(),
        }
    }

    fn parse_name(&mut self) -> Option<Vec<u8>> {
        self.pos += 1; // skip '/'
        let mut out = Vec::new();
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            if is_whitespace(b) || is_delimiter(b) {
                break;
            }
            if out.len() >= MAX_NAME_BYTES {
                return None;
            }
            if b == b'#'
                && let (Some(&hi), Some(&lo)) =
                    (self.data.get(self.pos + 1), self.data.get(self.pos + 2))
                && let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo))
            {
                out.push((h << 4) | l);
                self.pos += 3;
                continue;
            }
            out.push(b);
            self.pos += 1;
        }
        Some(out)
    }

    fn parse_literal_string(&mut self) -> Option<Vec<u8>> {
        self.pos += 1; // skip '('
        let mut out = Vec::new();
        let mut nesting = 1usize;
        while self.pos < self.data.len() && nesting > 0 {
            if out.len() > MAX_STRING_BYTES {
                return None;
            }
            let b = self.data[self.pos];
            self.pos += 1;
            match b {
                b'(' => {
                    nesting += 1;
                    out.push(b'(');
                }
                b')' => {
                    nesting -= 1;
                    if nesting > 0 {
                        out.push(b')');
                    }
                }
                b'\r' => {
                    if self.data.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    out.push(b'\n');
                }
                b'\\' => {
                    let next = *self.data.get(self.pos)?;
                    self.pos += 1;
                    match next {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'(' | b')' | b'\\' => out.push(next),
                        b'\r' => {
                            if self.data.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut val = (next - b'0') as u32;
                            for _ in 0..2 {
                                if let Some(&d) = self.data.get(self.pos)
                                    && (b'0'..=b'7').contains(&d)
                                {
                                    val = (val << 3) | (d - b'0') as u32;
                                    self.pos += 1;
                                } else {
                                    break;
                                }
                            }
                            out.push((val & 0xFF) as u8);
                        }
                        other => out.push(other),
                    }
                }
                other => out.push(other),
            }
        }
        Some(out)
    }

    fn parse_hex_string(&mut self) -> Option<Vec<u8>> {
        self.pos += 1; // skip '<'
        let mut out = Vec::new();
        let mut high: Option<u8> = None;
        while self.pos < self.data.len() {
            if out.len() > MAX_STRING_BYTES {
                return None;
            }
            let b = self.data[self.pos];
            self.pos += 1;
            if b == b'>' {
                if let Some(h) = high {
                    out.push(h << 4);
                }
                return Some(out);
            }
            if is_whitespace(b) {
                continue;
            }
            let n = hex_nibble(b)?;
            if let Some(h) = high.take() {
                out.push((h << 4) | n);
            } else {
                high = Some(n);
            }
        }
        if let Some(h) = high {
            out.push(h << 4);
        }
        Some(out)
    }

    fn parse_array(&mut self, depth: usize) -> Option<Object> {
        self.pos += 1; // skip '['
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments();
            if self.pos >= self.data.len() {
                return None;
            }
            if self.data[self.pos] == b']' {
                self.pos += 1;
                return Some(Object::Array(items));
            }
            if items.len() >= MAX_ARRAY_ITEMS {
                return None;
            }
            items.push(self.parse_object_depth(depth)?);
        }
    }

    fn parse_dict(&mut self, depth: usize) -> Option<Object> {
        self.pos += 2; // skip "<<"
        let mut dict = BTreeMap::new();
        loop {
            self.skip_ws_and_comments();
            if self.pos >= self.data.len() {
                return None;
            }
            if self.data[self.pos..].starts_with(b">>") {
                self.pos += 2;
                return Some(Object::Dict(dict));
            }
            if dict.len() >= MAX_DICT_ENTRIES {
                return None;
            }
            let key = match self.parse_object_depth(depth)? {
                Object::Name(name) => name,
                _ => return None,
            };
            let val = self.parse_object_depth(depth)?;
            dict.insert(key, val);
        }
    }

    fn parse_atom_or_ref(&mut self) -> Option<Object> {
        let token = self.read_keyword()?;
        match token {
            b"null" => return Some(Object::Null),
            b"true" => return Some(Object::Bool(true)),
            b"false" => return Some(Object::Bool(false)),
            _ => {}
        }
        let text = std::str::from_utf8(token).ok()?;
        if let Ok(n) = text.parse::<i64>() {
            // Look ahead for indirect reference: `<obj_num> <gen_num> R`.
            if n >= 0 {
                let saved = self.pos;
                if let Some(gen_tok) = self.read_keyword()
                    && let Ok(gen_str) = std::str::from_utf8(gen_tok)
                    && let Ok(gen_num) = gen_str.parse::<u16>()
                    && self.read_keyword() == Some(b"R")
                    && let Ok(obj_num) = u32::try_from(n)
                {
                    return Some(Object::Ref((obj_num, gen_num)));
                }
                self.pos = saved;
            }
            return Some(Object::Int(n));
        }
        if let Ok(f) = text.parse::<f64>()
            && f.is_finite()
        {
            return Some(Object::Real(f));
        }
        None
    }

    /// Parses an indirect object definition `N G obj <value> [stream ... endstream] endobj`,
    /// returning `(ObjId, Object)`. Stream byte range is resolved using `resolve_length`
    /// if `/Length` is an indirect reference, or falls back to scanning for `endstream`.
    pub(crate) fn parse_indirect_object<F>(&mut self, resolve_length: F) -> Option<(ObjId, Object)>
    where
        F: FnOnce(ObjId) -> Option<usize>,
    {
        let obj_num: u32 = std::str::from_utf8(self.read_keyword()?)
            .ok()?
            .parse()
            .ok()?;
        let gen_num: u16 = std::str::from_utf8(self.read_keyword()?)
            .ok()?
            .parse()
            .ok()?;
        if self.read_keyword()? != b"obj" {
            return None;
        }
        let mut obj = self.parse_object()?;
        let saved = self.pos;
        if let Object::Dict(dict) = obj {
            if self.read_keyword() == Some(b"stream") {
                // PDF 1.7 §7.3.8.1: `stream` is followed by CRLF or LF (some producers emit CR).
                if self.data.get(self.pos) == Some(&b'\r') {
                    self.pos += 1;
                    if self.data.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                } else if self.data.get(self.pos) == Some(&b'\n') {
                    self.pos += 1;
                }
                let stream_start = self.pos;
                let declared_len = match dict.get(b"Length".as_slice()) {
                    Some(Object::Int(n)) if *n >= 0 => usize::try_from(*n).ok(),
                    Some(Object::Ref(len_id)) => resolve_length(*len_id),
                    _ => None,
                };
                let stream_end = if let Some(len) = declared_len
                    && let Some(end) = stream_start.checked_add(len)
                    && end <= self.data.len()
                    && looks_like_endstream(&self.data[end..])
                {
                    end
                } else if let Some(rel) = find_bytes(&self.data[stream_start..], b"endstream") {
                    trim_stream_eol(&self.data[stream_start..stream_start + rel])
                        .checked_add(stream_start)?
                } else if let Some(len) = declared_len
                    && let Some(end) = stream_start.checked_add(len)
                    && end <= self.data.len()
                {
                    end
                } else {
                    return None;
                };
                self.pos = stream_end;
                obj = Object::Stream {
                    dict,
                    range: (stream_start, stream_end),
                };
            } else {
                self.pos = saved;
                obj = Object::Dict(dict);
            }
        }
        Some(((obj_num, gen_num), obj))
    }
}

fn looks_like_endstream(tail: &[u8]) -> bool {
    let mut i = 0;
    while i < tail.len() && is_whitespace(tail[i]) {
        i += 1;
    }
    tail[i..].starts_with(b"endstream")
}

fn trim_stream_eol(slice: &[u8]) -> usize {
    if slice.ends_with(b"\r\n") {
        slice.len() - 2
    } else if slice.ends_with(b"\n") || slice.ends_with(b"\r") {
        slice.len() - 1
    } else {
        slice.len()
    }
}

pub(crate) fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn rfind_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

#[test]
fn names_are_bounded_after_decoding() {
    let name = format!("/{}", "x".repeat(MAX_NAME_BYTES + 1));
    assert!(Lexer::new(name.as_bytes(), 0).parse_object().is_none());
}
