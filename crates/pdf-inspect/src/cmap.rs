//! PDF font encoding tables and `/ToUnicode` CMap decoding.

use crate::lexer::{Lexer, Object, is_delimiter, is_whitespace};
use std::collections::HashMap;

const MAX_CMAP_ENTRIES: usize = 65_536;

const MAX_CMAP_ENTRY_BYTES: usize = 256;
const MAX_BFRANGE_SPAN: u32 = 4_096;

#[derive(Debug, Clone)]
pub(crate) struct FontDecoder {
    to_unicode: Option<ToUnicodeMap>,
    encoding: SimpleEncoding,
    differences: HashMap<u8, String>,
    is_identity_cid: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum SimpleEncoding {
    WinAnsi,
    MacRoman,
    Standard,
    PdfDoc,
}

#[derive(Debug, Clone)]
struct ToUnicodeMap {
    /// Allowed byte lengths for character codes (from `begincodespacerange`).
    code_lengths: Vec<usize>,
    /// Mapping `(byte_len, code_value) -> decoded Unicode string`.
    map: HashMap<(usize, u32), String>,
}

impl FontDecoder {
    pub(crate) fn fallback() -> Self {
        Self {
            to_unicode: None,
            encoding: SimpleEncoding::WinAnsi,
            differences: HashMap::new(),
            is_identity_cid: false,
        }
    }

    pub(crate) fn from_parts(
        to_unicode_bytes: Option<&[u8]>,
        encoding_name: Option<&[u8]>,
        differences: HashMap<u8, String>,
        is_type0: bool,
        mapping_budget: &mut usize,
    ) -> Self {
        let to_unicode = to_unicode_bytes.map(|b| parse_to_unicode_cmap(b, mapping_budget));
        let is_identity_cid =
            is_type0 && matches!(encoding_name, Some(b"Identity-H" | b"Identity-V") | None);
        let encoding = match encoding_name {
            Some(b"MacRomanEncoding") => SimpleEncoding::MacRoman,
            Some(b"StandardEncoding") => SimpleEncoding::Standard,
            Some(b"PDFDocEncoding") => SimpleEncoding::PdfDoc,
            _ => SimpleEncoding::WinAnsi,
        };
        Self {
            to_unicode,
            encoding,
            differences,
            is_identity_cid,
        }
    }

    pub(crate) fn decode_bytes(&self, bytes: &[u8], out: &mut String, max_out_bytes: usize) {
        if out.len() >= max_out_bytes {
            return;
        }
        if let Some(ref cmap) = self.to_unicode {
            cmap.decode(bytes, out, max_out_bytes);
            return;
        }
        if self.is_identity_cid {
            // Two-byte CID codes without ToUnicode: decode valid non-control UTF-16BE units.
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            for ch in char::decode_utf16(units).flatten() {
                if out.len() >= max_out_bytes {
                    break;
                }
                if !ch.is_control() || ch.is_whitespace() {
                    if ch.len_utf8() <= max_out_bytes - out.len() {
                        out.push(ch);
                    } else {
                        break;
                    }
                }
            }
            return;
        }
        for &b in bytes {
            if out.len() >= max_out_bytes {
                break;
            }
            if let Some(mapped) = self.differences.get(&b) {
                if out.len().saturating_add(mapped.len()) > max_out_bytes {
                    break;
                }
                out.push_str(mapped);
                continue;
            }
            if let Some(ch) = decode_single_byte(self.encoding, b) {
                if ch.len_utf8() <= max_out_bytes - out.len() {
                    out.push(ch);
                } else {
                    break;
                }
            }
        }
    }
}

pub(crate) fn parse_differences_array(
    items: &[Object],
    remaining: &mut usize,
) -> HashMap<u8, String> {
    let mut map = HashMap::new();
    let mut code: Option<u32> = None;
    for item in items {
        if *remaining == 0 {
            break;
        }
        match item {
            Object::Int(n) if (0..=255).contains(n) => {
                code = Some(*n as u32);
            }
            Object::Name(name) => {
                if let Some(c) = code {
                    // Charge aliases and duplicate codes before decoding glyphs.
                    let cost = 96 + name.len();
                    let available = *remaining;
                    *remaining = available.saturating_sub(cost);
                    if cost <= available
                        && name.len() <= MAX_CMAP_ENTRY_BYTES
                        && c <= 255
                        && let Some(text) = glyph_name_to_unicode(name)
                    {
                        map.insert(c as u8, text);
                    }
                    code = Some(c.saturating_add(1));
                }
            }
            _ => {}
        }
    }
    map
}

impl ToUnicodeMap {
    fn decode(&self, bytes: &[u8], out: &mut String, max_out_bytes: usize) {
        let mut i = 0;
        while i < bytes.len() && out.len() < max_out_bytes {
            let mut matched = false;
            for &len in &self.code_lengths {
                if len == 0 || i + len > bytes.len() {
                    continue;
                }
                let code = bytes_to_u32(&bytes[i..i + len]);
                if let Some(text) = self.map.get(&(len, code)) {
                    if out.len().saturating_add(text.len()) > max_out_bytes {
                        return;
                    }
                    out.push_str(text);
                    i += len;
                    matched = true;
                    break;
                }
            }
            if !matched {
                // Advance by the shortest known code length (or 1 byte).
                let step = self.code_lengths.first().copied().unwrap_or(1).max(1);
                if step == 1 && bytes[i] >= 0x20 && bytes[i] < 0x7F {
                    out.push(bytes[i] as char);
                } else if step == 2 && i + 1 < bytes.len() {
                    let u = u16::from_be_bytes([bytes[i], bytes[i + 1]]);
                    if u == 0x0020 {
                        out.push(' ');
                    }
                }
                i += step.min(bytes.len() - i);
            }
        }
    }
}

fn parse_to_unicode_cmap(bytes: &[u8], remaining: &mut usize) -> ToUnicodeMap {
    let mut map = HashMap::new();

    let mut lengths = Vec::new();
    let mut lexer = Lexer::new(bytes, 0);

    #[derive(Clone, Copy)]
    enum Mode {
        None,
        Codespace,
        BfChar,
        BfRange,
    }

    let mut mode = Mode::None;
    let mut pending: Vec<Object> = Vec::new();

    while lexer.pos() < bytes.len() {
        lexer.skip_ws_and_comments();
        if lexer.pos() >= bytes.len() {
            break;
        }
        let b = bytes[lexer.pos()];
        if matches!(b, b'<' | b'[' | b'(' | b'/') {
            if let Some(obj) = lexer.parse_object() {
                match mode {
                    Mode::Codespace => {
                        pending.push(obj);
                        if pending.len() == 2 {
                            if let Some(lo) = pending[0].as_str()
                                && (1..=4).contains(&lo.len())
                                && !lengths.contains(&lo.len())
                            {
                                lengths.push(lo.len());
                            }
                            pending.clear();
                        }
                    }
                    Mode::BfChar => {
                        pending.push(obj);
                        if pending.len() == 2 {
                            if map.len() < MAX_CMAP_ENTRIES
                                && *remaining > 0
                                && let (Some(src), Some(dst)) =
                                    (pending[0].as_str(), pending[1].as_str())
                                && (1..=4).contains(&src.len())
                                && dst.len() <= MAX_CMAP_ENTRY_BYTES * 2
                                && let Some(decoded) = decode_mapping(dst, remaining)
                            {
                                map.insert((src.len(), bytes_to_u32(src)), decoded);
                            }
                            pending.clear();
                        }
                    }
                    Mode::BfRange => {
                        pending.push(obj);
                        if pending.len() == 3 {
                            apply_bfrange(
                                &pending[0],
                                &pending[1],
                                &pending[2],
                                &mut map,
                                remaining,
                            );
                            pending.clear();
                        }
                    }
                    Mode::None => {}
                }
            } else {
                lexer.set_pos(lexer.pos() + 1);
            }
        } else if is_delimiter(b) {
            lexer.set_pos(lexer.pos() + 1);
        } else if let Some(kw) = lexer.read_keyword() {
            match kw {
                b"begincodespacerange" => {
                    mode = Mode::Codespace;
                    pending.clear();
                }
                b"endcodespacerange" | b"endbfchar" | b"endbfrange" => {
                    mode = Mode::None;
                    pending.clear();
                }
                b"beginbfchar" => {
                    mode = Mode::BfChar;
                    pending.clear();
                }
                b"beginbfrange" => {
                    mode = Mode::BfRange;
                    pending.clear();
                }
                _ => {}
            }
        } else {
            break;
        }
    }

    // Some simple fonts declare a two-byte codespace but supply one-byte
    // mappings. Include the widths used by actual bfchar and bfrange keys.
    for &(len, _) in map.keys() {
        if !lengths.contains(&len) {
            lengths.push(len);
        }
    }
    lengths.sort_unstable();
    ToUnicodeMap {
        code_lengths: lengths,
        map,
    }
}

// Charge every attempted expansion, including invalid and duplicate mappings.
fn decode_mapping(bytes: &[u8], remaining: &mut usize) -> Option<String> {
    let cost = 96 + bytes.len() * 2;
    let available = *remaining;
    *remaining = available.saturating_sub(cost);
    if cost > available {
        return None;
    }
    let decoded = decode_utf16be(bytes);
    (!decoded.is_empty() && decoded.len() <= MAX_CMAP_ENTRY_BYTES).then_some(decoded)
}

fn apply_bfrange(
    start_obj: &Object,
    end_obj: &Object,
    target_obj: &Object,
    map: &mut HashMap<(usize, u32), String>,
    remaining: &mut usize,
) {
    let (Some(start_bytes), Some(end_bytes)) = (start_obj.as_str(), end_obj.as_str()) else {
        return;
    };
    if start_bytes.is_empty() || start_bytes.len() > 4 || start_bytes.len() != end_bytes.len() {
        return;
    }
    let len = start_bytes.len();
    let start = bytes_to_u32(start_bytes);
    let end = bytes_to_u32(end_bytes);
    if end < start {
        return;
    }
    let count = end.saturating_sub(start).min(MAX_BFRANGE_SPAN);

    match target_obj {
        Object::Str(dst) => {
            if dst.len() < 2 || dst.len() % 2 != 0 || dst.len() > MAX_CMAP_ENTRY_BYTES * 2 {
                return;
            }
            let mut base = dst.clone();
            let last_idx = base.len() - 2;
            let base_last = u16::from_be_bytes([base[last_idx], base[last_idx + 1]]);
            for offset in 0..=count {
                if map.len() >= MAX_CMAP_ENTRIES || *remaining == 0 {
                    break;
                }
                let Ok(next_unit) = u16::try_from(u32::from(base_last) + offset) else {
                    break;
                };
                let [hi, lo] = next_unit.to_be_bytes();
                base[last_idx] = hi;
                base[last_idx + 1] = lo;
                if let Some(decoded) = decode_mapping(&base, remaining) {
                    map.insert((len, start + offset), decoded);
                }
            }
        }
        Object::Array(items) => {
            for (offset, item) in items.iter().enumerate() {
                if offset as u32 > count || map.len() >= MAX_CMAP_ENTRIES || *remaining == 0 {
                    break;
                }
                if let Some(dst) = item.as_str()
                    && dst.len() <= MAX_CMAP_ENTRY_BYTES * 2
                    && let Some(decoded) = decode_mapping(dst, remaining)
                {
                    map.insert((len, start + offset as u32), decoded);
                }
            }
        }
        _ => {}
    }
}

fn bytes_to_u32(bytes: &[u8]) -> u32 {
    let mut val = 0u32;
    for &b in bytes {
        val = (val << 8) | u32::from(b);
    }
    val
}

fn decode_utf16be(bytes: &[u8]) -> String {
    if bytes.len() == 1 {
        return (bytes[0] as char).to_string();
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes(*pair))
        .collect();
    char::decode_utf16(units).flatten().collect()
}

fn decode_single_byte(encoding: SimpleEncoding, b: u8) -> Option<char> {
    if b < 0x20 {
        return is_whitespace(b).then_some(' ');
    }
    if b < 0x7F {
        return Some(b as char);
    }
    match encoding {
        SimpleEncoding::WinAnsi => WIN_ANSI_HIGH[(b - 0x80) as usize],
        SimpleEncoding::MacRoman => MAC_ROMAN_HIGH[(b - 0x80) as usize],
        SimpleEncoding::Standard | SimpleEncoding::PdfDoc => Some(b as char),
    }
}

fn glyph_name_to_unicode(name: &[u8]) -> Option<String> {
    if name.len() == 1 && name[0].is_ascii_graphic() {
        return Some((name[0] as char).to_string());
    }
    // Adobe `uniXXXX` / `uXXXX` convention.
    if let Some(hex) = name.strip_prefix(b"uni")
        && hex.len() >= 4
        && hex.len() % 4 == 0
        && let Ok(s) = std::str::from_utf8(hex)
    {
        let mut units = Vec::with_capacity(hex.len() / 4);
        let mut ok = true;
        for chunk in s.as_bytes().as_chunks::<4>().0 {
            if let Ok(part) = std::str::from_utf8(chunk)
                && let Ok(u) = u16::from_str_radix(part, 16)
            {
                units.push(u);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            let text: String = char::decode_utf16(units).flatten().collect();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    let mapped = match name {
        b"space" | b"nbspace" => " ",
        b"exclam" => "!",
        b"quotedbl" => "\"",
        b"numbersign" => "#",
        b"dollar" => "$",
        b"percent" => "%",
        b"ampersand" => "&",
        b"quotesingle" => "'",
        b"parenleft" => "(",
        b"parenright" => ")",
        b"asterisk" => "*",
        b"plus" => "+",
        b"comma" => ",",
        b"hyphen" | b"minus" | b"sfthyphen" => "-",
        b"period" => ".",
        b"slash" => "/",
        b"zero" => "0",
        b"one" => "1",
        b"two" => "2",
        b"three" => "3",
        b"four" => "4",
        b"five" => "5",
        b"six" => "6",
        b"seven" => "7",
        b"eight" => "8",
        b"nine" => "9",
        b"colon" => ":",
        b"semicolon" => ";",
        b"less" => "<",
        b"equal" => "=",
        b"greater" => ">",
        b"question" => "?",
        b"at" => "@",
        b"bracketleft" => "[",
        b"backslash" => "\\",
        b"bracketright" => "]",
        b"asciicircum" => "^",
        b"underscore" => "_",
        b"grave" => "`",
        b"braceleft" => "{",
        b"bar" => "|",
        b"braceright" => "}",
        b"asciitilde" => "~",
        b"quoteleft" => "\u{2018}",
        b"quoteright" => "\u{2019}",
        b"quotedblleft" => "\u{201C}",
        b"quotedblright" => "\u{201D}",
        b"endash" => "\u{2013}",
        b"emdash" => "\u{2014}",
        b"ellipsis" => "\u{2026}",
        b"bullet" => "\u{2022}",
        b"fi" => "fi",
        b"fl" => "fl",
        b"ff" => "ff",
        b"ffi" => "ffi",
        b"ffl" => "ffl",
        b"AE" => "\u{00C6}",
        b"ae" => "\u{00E6}",
        b"OE" => "\u{0152}",
        b"oe" => "\u{0153}",
        b"eacute" => "\u{00E9}",
        b"egrave" => "\u{00E8}",
        b"aacute" => "\u{00E1}",
        b"agrave" => "\u{00E0}",
        b"ntilde" => "\u{00F1}",
        b"ccedilla" => "\u{00E7}",
        b"udieresis" => "\u{00FC}",
        b"odieresis" => "\u{00F6}",
        b"adieresis" => "\u{00E4}",
        b"germandbls" => "\u{00DF}",
        b"copyright" => "\u{00A9}",
        b"registered" => "\u{00AE}",
        b"trademark" => "\u{2122}",
        b"Euro" => "\u{20AC}",
        b"sterling" => "\u{00A3}",
        b"section" => "\u{00A7}",
        b"degree" => "\u{00B0}",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Windows-1252 / PDF WinAnsiEncoding for bytes 0x80..=0xFF.
const WIN_ANSI_HIGH: [Option<char>; 128] = [
    Some('\u{20AC}'),
    None,
    Some('\u{201A}'),
    Some('\u{0192}'),
    Some('\u{201E}'),
    Some('\u{2026}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{02C6}'),
    Some('\u{2030}'),
    Some('\u{0160}'),
    Some('\u{2039}'),
    Some('\u{0152}'),
    None,
    Some('\u{017D}'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2022}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{02DC}'),
    Some('\u{2122}'),
    Some('\u{0161}'),
    Some('\u{203A}'),
    Some('\u{0153}'),
    None,
    Some('\u{017E}'),
    Some('\u{0178}'),
    Some('\u{00A0}'),
    Some('\u{00A1}'),
    Some('\u{00A2}'),
    Some('\u{00A3}'),
    Some('\u{00A4}'),
    Some('\u{00A5}'),
    Some('\u{00A6}'),
    Some('\u{00A7}'),
    Some('\u{00A8}'),
    Some('\u{00A9}'),
    Some('\u{00AA}'),
    Some('\u{00AB}'),
    Some('\u{00AC}'),
    Some('\u{00AD}'),
    Some('\u{00AE}'),
    Some('\u{00AF}'),
    Some('\u{00B0}'),
    Some('\u{00B1}'),
    Some('\u{00B2}'),
    Some('\u{00B3}'),
    Some('\u{00B4}'),
    Some('\u{00B5}'),
    Some('\u{00B6}'),
    Some('\u{00B7}'),
    Some('\u{00B8}'),
    Some('\u{00B9}'),
    Some('\u{00BA}'),
    Some('\u{00BB}'),
    Some('\u{00BC}'),
    Some('\u{00BD}'),
    Some('\u{00BE}'),
    Some('\u{00BF}'),
    Some('\u{00C0}'),
    Some('\u{00C1}'),
    Some('\u{00C2}'),
    Some('\u{00C3}'),
    Some('\u{00C4}'),
    Some('\u{00C5}'),
    Some('\u{00C6}'),
    Some('\u{00C7}'),
    Some('\u{00C8}'),
    Some('\u{00C9}'),
    Some('\u{00CA}'),
    Some('\u{00CB}'),
    Some('\u{00CC}'),
    Some('\u{00CD}'),
    Some('\u{00CE}'),
    Some('\u{00CF}'),
    Some('\u{00D0}'),
    Some('\u{00D1}'),
    Some('\u{00D2}'),
    Some('\u{00D3}'),
    Some('\u{00D4}'),
    Some('\u{00D5}'),
    Some('\u{00D6}'),
    Some('\u{00D7}'),
    Some('\u{00D8}'),
    Some('\u{00D9}'),
    Some('\u{00DA}'),
    Some('\u{00DB}'),
    Some('\u{00DC}'),
    Some('\u{00DD}'),
    Some('\u{00DE}'),
    Some('\u{00DF}'),
    Some('\u{00E0}'),
    Some('\u{00E1}'),
    Some('\u{00E2}'),
    Some('\u{00E3}'),
    Some('\u{00E4}'),
    Some('\u{00E5}'),
    Some('\u{00E6}'),
    Some('\u{00E7}'),
    Some('\u{00E8}'),
    Some('\u{00E9}'),
    Some('\u{00EA}'),
    Some('\u{00EB}'),
    Some('\u{00EC}'),
    Some('\u{00ED}'),
    Some('\u{00EE}'),
    Some('\u{00EF}'),
    Some('\u{00F0}'),
    Some('\u{00F1}'),
    Some('\u{00F2}'),
    Some('\u{00F3}'),
    Some('\u{00F4}'),
    Some('\u{00F5}'),
    Some('\u{00F6}'),
    Some('\u{00F7}'),
    Some('\u{00F8}'),
    Some('\u{00F9}'),
    Some('\u{00FA}'),
    Some('\u{00FB}'),
    Some('\u{00FC}'),
    Some('\u{00FD}'),
    Some('\u{00FE}'),
    Some('\u{00FF}'),
];

/// Mac OS Roman encoding for bytes 0x80..=0xFF.
const MAC_ROMAN_HIGH: [Option<char>; 128] = [
    Some('\u{00C4}'),
    Some('\u{00C5}'),
    Some('\u{00C7}'),
    Some('\u{00C9}'),
    Some('\u{00D1}'),
    Some('\u{00D6}'),
    Some('\u{00DC}'),
    Some('\u{00E1}'),
    Some('\u{00E0}'),
    Some('\u{00E2}'),
    Some('\u{00E4}'),
    Some('\u{00E3}'),
    Some('\u{00E5}'),
    Some('\u{00E7}'),
    Some('\u{00E9}'),
    Some('\u{00E8}'),
    Some('\u{00EA}'),
    Some('\u{00EB}'),
    Some('\u{00ED}'),
    Some('\u{00EC}'),
    Some('\u{00EE}'),
    Some('\u{00EF}'),
    Some('\u{00F1}'),
    Some('\u{00F3}'),
    Some('\u{00F2}'),
    Some('\u{00F4}'),
    Some('\u{00F6}'),
    Some('\u{00F5}'),
    Some('\u{00FA}'),
    Some('\u{00F9}'),
    Some('\u{00FB}'),
    Some('\u{00FC}'),
    Some('\u{2020}'),
    Some('\u{00B0}'),
    Some('\u{00A2}'),
    Some('\u{00A3}'),
    Some('\u{00A7}'),
    Some('\u{2022}'),
    Some('\u{00B6}'),
    Some('\u{00DF}'),
    Some('\u{00AE}'),
    Some('\u{00A9}'),
    Some('\u{2122}'),
    Some('\u{00B4}'),
    Some('\u{00A8}'),
    Some('\u{2260}'),
    Some('\u{00C6}'),
    Some('\u{00D8}'),
    Some('\u{221E}'),
    Some('\u{00B1}'),
    Some('\u{2264}'),
    Some('\u{2265}'),
    Some('\u{00A5}'),
    Some('\u{00B5}'),
    Some('\u{2202}'),
    Some('\u{2211}'),
    Some('\u{220F}'),
    Some('\u{03C0}'),
    Some('\u{222B}'),
    Some('\u{00AA}'),
    Some('\u{00BA}'),
    Some('\u{03A9}'),
    Some('\u{00E6}'),
    Some('\u{00F8}'),
    Some('\u{00BF}'),
    Some('\u{00A1}'),
    Some('\u{00AC}'),
    Some('\u{221A}'),
    Some('\u{0192}'),
    Some('\u{2248}'),
    Some('\u{2206}'),
    Some('\u{00AB}'),
    Some('\u{00BB}'),
    Some('\u{2026}'),
    Some('\u{00A0}'),
    Some('\u{00C0}'),
    Some('\u{00C3}'),
    Some('\u{00D5}'),
    Some('\u{0152}'),
    Some('\u{0153}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{00F7}'),
    Some('\u{25CA}'),
    Some('\u{00FF}'),
    Some('\u{0178}'),
    Some('\u{2044}'),
    Some('\u{20AC}'),
    Some('\u{2039}'),
    Some('\u{203A}'),
    Some('\u{FB01}'),
    Some('\u{FB02}'),
    Some('\u{2021}'),
    Some('\u{00B7}'),
    Some('\u{201A}'),
    Some('\u{201E}'),
    Some('\u{2030}'),
    Some('\u{00C2}'),
    Some('\u{00CA}'),
    Some('\u{00C1}'),
    Some('\u{00CB}'),
    Some('\u{00C8}'),
    Some('\u{00CD}'),
    Some('\u{00CE}'),
    Some('\u{00CF}'),
    Some('\u{00CC}'),
    Some('\u{00D3}'),
    Some('\u{00D4}'),
    None,
    Some('\u{00D2}'),
    Some('\u{00DA}'),
    Some('\u{00DB}'),
    Some('\u{00D9}'),
    Some('\u{0131}'),
    Some('\u{02C6}'),
    Some('\u{02DC}'),
    Some('\u{00AF}'),
    Some('\u{02D8}'),
    Some('\u{02D9}'),
    Some('\u{02DA}'),
    Some('\u{00B8}'),
    Some('\u{02DD}'),
    Some('\u{02DB}'),
    Some('\u{02C7}'),
];

#[test]
fn mapping_expansion_and_output_share_limits() {
    let mut remaining = 210;
    let cmap = parse_to_unicode_cmap(
        b"beginbfrange <0000> <0fff> <00410041> endbfrange",
        &mut remaining,
    );
    assert_eq!(cmap.map.len(), 2);
    assert_eq!(remaining, 0);
    let mut text = String::new();
    cmap.decode(&[0; 100], &mut text, 5);
    assert_eq!(text, "AAAA");
}

#[test]
fn simple_font_mappings_override_an_inconsistent_codespace() {
    let mut budget = 4096;
    let cmap = parse_to_unicode_cmap(
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange
          1 beginbfchar <01> <0041> endbfchar
          1 beginbfrange <02> <03> <0042> endbfrange",
        &mut budget,
    );
    let mut text = String::new();
    cmap.decode(&[1, 2, 3], &mut text, 3);
    assert_eq!(text, "ABC");
}

#[test]
fn font_differences_share_the_page_mapping_allowance() {
    let items = [Object::Int(65), Object::Name(b"uni0041".to_vec())];
    let mut budget = 103;
    assert_eq!(parse_differences_array(&items, &mut budget)[&65], "A");
    assert!(parse_differences_array(&items, &mut budget).is_empty());
}
