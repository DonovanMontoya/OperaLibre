//! Bounded PDF cross-reference loader, object resolver, and page-tree walker.

use crate::{
    Error,
    filters::{DecodeError, decode_stream},
    lexer::{Lexer, ObjId, Object, find_bytes, rfind_bytes},
};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_HEADER_SCAN: usize = 1024;
const MAX_TAIL_SCAN: usize = 64 * 1024;
const MAX_XREF_CHAIN: usize = 64;
const MAX_XREF_ENTRIES: usize = 500_000;
const MAX_OBJSTM_OBJECTS: usize = 100_000;
const MAX_PAGES: usize = 200_000;
const MAX_PAGE_TREE_DEPTH: usize = 64;
const MAX_RESOLVE_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy)]
enum XrefEntry {
    Free,
    Uncompressed { offset: usize, generation: u16 },
    Compressed { obj_stm: u32 },
}

#[derive(Debug, Clone)]
pub(crate) struct PageRef {
    pub(crate) dict: BTreeMap<Vec<u8>, Object>,
    pub(crate) inherited_resources: Option<BTreeMap<Vec<u8>, Object>>,
}

pub(crate) struct Document<'a> {
    data: &'a [u8],
    xref: HashMap<u32, XrefEntry>,
    root_ref: Option<ObjId>,
    // Retain disjoint encoded object bodies, never expanded object trees.
    remaining: usize,
    bodies: HashMap<u32, Vec<u8>>,
}

impl<'a> Document<'a> {
    pub(crate) fn load(bytes: &'a [u8], max_load_decompressed: usize) -> Result<Self, Error> {
        let header_window = &bytes[..bytes.len().min(MAX_HEADER_SCAN)];
        let pdf_start = find_bytes(header_window, b"%PDF-").ok_or(Error::InvalidPdf)?;
        let data = &bytes[pdf_start..];

        let tail_start = data.len().saturating_sub(MAX_TAIL_SCAN);
        let tail = &data[tail_start..];
        let startxref_rel = rfind_bytes(tail, b"startxref").ok_or(Error::InvalidPdf)?;
        let mut sx_lex = Lexer::new(data, tail_start + startxref_rel + b"startxref".len());
        let first_offset = sx_lex
            .read_keyword()
            .and_then(|kw| std::str::from_utf8(kw).ok())
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or(Error::InvalidPdf)?;

        let mut xref: HashMap<u32, XrefEntry> = HashMap::new();
        let mut root_ref: Option<ObjId> = None;
        let mut encrypted = false;
        let mut visited_offsets: HashSet<usize> = HashSet::new();
        let mut queue: Vec<usize> = vec![first_offset];
        let mut steps = 0usize;

        while let Some(offset) = queue.pop() {
            if steps >= MAX_XREF_CHAIN {
                return Err(Error::InvalidPdf);
            }
            if !visited_offsets.insert(offset) {
                continue;
            }
            if offset >= data.len() {
                return Err(Error::InvalidPdf);
            }
            steps += 1;

            let mut revision = HashMap::new();
            let trailer = parse_xref_at(data, offset, &mut revision, max_load_decompressed)?;
            // Hybrid files mark compressed objects free in the classic table.
            // Apply this revision's supplemental stream first, without ever
            // replacing entries (including deletions) from a newer revision.
            if let Some(stm) = trailer.get(b"XRefStm".as_slice()).and_then(Object::as_i64) {
                let stm_off = usize::try_from(stm).map_err(|_| Error::InvalidPdf)?;
                if steps >= MAX_XREF_CHAIN
                    || stm_off >= data.len()
                    || !visited_offsets.insert(stm_off)
                {
                    return Err(Error::InvalidPdf);
                }
                steps += 1;
                let supplemental = parse_xref_at(data, stm_off, &mut xref, max_load_decompressed)?;
                encrypted |= supplemental.contains_key(b"Encrypt".as_slice());
            }
            if xref.is_empty() {
                xref = revision;
            } else {
                for (number, entry) in revision {
                    xref.entry(number).or_insert(entry);
                    if xref.len() > MAX_XREF_ENTRIES {
                        return Err(Error::InvalidPdf);
                    }
                }
            }
            if trailer.contains_key(b"Encrypt".as_slice()) {
                encrypted = true;
            }
            if root_ref.is_none()
                && let Some(r) = trailer.get(b"Root".as_slice()).and_then(Object::as_ref)
            {
                root_ref = Some(r);
            }
            if let Some(prev) = trailer.get(b"Prev".as_slice()).and_then(Object::as_i64)
                && let Ok(prev_off) = usize::try_from(prev)
            {
                queue.push(prev_off);
            }
        }

        if encrypted {
            return Err(Error::Encrypted);
        }
        if root_ref.is_none() {
            return Err(Error::InvalidPdf);
        }

        let mut doc = Self {
            data,
            xref,
            root_ref,
            remaining: max_load_decompressed,
            bodies: HashMap::new(),
        };

        // Support PDFs that store `/Type /ObjStm` objects inside a classic xref table
        // without type-2 xref stream pointers to their inner objects.
        if find_bytes(data, b"/ObjStm").is_some()
            || doc
                .xref
                .values()
                .any(|e| matches!(e, XrefEntry::Compressed { .. }))
        {
            doc.load_classic_obj_stms();
        }

        Ok(doc)
    }

    /// Scans uncompressed xref entries whose header mentions `/ObjStm`, decoding each
    /// bounded by `max_load_decompressed`. Any over-limit or malformed stream is dropped.
    fn load_classic_obj_stms(&mut self) {
        let referenced: HashSet<_> = self
            .xref
            .values()
            .filter_map(|e| match e {
                XrefEntry::Compressed { obj_stm } => Some(*obj_stm),
                _ => None,
            })
            .collect();
        let mut candidates: Vec<(u32, usize)> = Vec::new();
        for (&obj_num, &entry) in &self.xref {
            if let XrefEntry::Uncompressed { offset, .. } = entry {
                let probe_end = offset.saturating_add(512).min(self.data.len());
                if referenced.contains(&obj_num)
                    || offset < probe_end
                        && find_bytes(&self.data[offset..probe_end], b"/ObjStm").is_some()
                {
                    candidates.push((obj_num, offset));
                }
            }
        }
        // Prefer indexed streams, then the most recent physical revision.
        candidates.sort_unstable_by_key(|&(num, off)| {
            (!referenced.contains(&num), std::cmp::Reverse(off), num)
        });
        for (num, _) in candidates {
            if self.remaining == 0 {
                break;
            }
            self.decode_obj_stm(num);
        }
    }

    pub(crate) fn has_object(&self, id: ObjId) -> bool {
        self.get_object(id).is_some()
    }

    pub(crate) fn get_object(&self, id: ObjId) -> Option<Object> {
        let (obj_num, gen_num) = id;
        match self.xref.get(&obj_num).copied() {
            Some(XrefEntry::Uncompressed { offset, generation }) => {
                if generation != gen_num || offset >= self.data.len() {
                    return None;
                }
                let mut lex = Lexer::new(self.data, offset);
                let (parsed_id, obj) = lex.parse_indirect_object(|len_id| {
                    self.get_uncompressed_int(len_id)
                        .and_then(|v| usize::try_from(v).ok())
                })?;
                (parsed_id.0 == obj_num).then_some(obj)
            }
            Some(XrefEntry::Free) => None,
            Some(XrefEntry::Compressed { .. }) | None if gen_num == 0 => {
                Lexer::new(self.bodies.get(&obj_num)?, 0).parse_object()
            }
            _ => None,
        }
    }

    fn get_uncompressed_int(&self, id: ObjId) -> Option<i64> {
        let (obj_num, gen_num) = id;
        let XrefEntry::Uncompressed { offset, generation } = self.xref.get(&obj_num).copied()?
        else {
            return None;
        };
        if generation != gen_num || offset >= self.data.len() {
            return None;
        }
        let mut lex = Lexer::new(self.data, offset);
        let (_, obj) = lex.parse_indirect_object(|_| None)?;
        obj.as_i64()
    }

    fn decode_obj_stm(&mut self, obj_stm_num: u32) -> Option<()> {
        let XrefEntry::Uncompressed { offset, .. } = self.xref.get(&obj_stm_num).copied()? else {
            return None;
        };
        if offset >= self.data.len() {
            return None;
        }
        let mut lex = Lexer::new(self.data, offset);
        let (id, obj) = lex.parse_indirect_object(|len_id| {
            self.get_uncompressed_int(len_id)
                .and_then(|v| usize::try_from(v).ok())
        })?;
        let Object::Stream { dict, range } = obj else {
            return None;
        };
        if dict.get(b"Type".as_slice()).and_then(Object::as_name) != Some(b"ObjStm".as_slice()) {
            return None;
        }
        let n = usize::try_from(dict.get(b"N".as_slice()).and_then(Object::as_i64)?).ok()?;
        let first =
            usize::try_from(dict.get(b"First".as_slice()).and_then(Object::as_i64)?).ok()?;
        if id.0 != obj_stm_num || n > MAX_OBJSTM_OBJECTS {
            return None;
        }
        let raw = self.stream_raw_bytes(range)?;
        // Account for the index as well as all decoded bytes, including discarded entries.
        let limit = self.remaining.checked_sub(n.checked_mul(96)?)?;
        let Ok(decoded) = decode_stream(raw, &dict, limit) else {
            self.remaining = 0;
            return None;
        };
        self.remaining = limit.checked_sub(decoded.len())?;
        if first > decoded.len() {
            return None;
        }
        let mut header_lex = Lexer::new(&decoded[..first], 0);
        let mut pairs = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            let Some(Object::Int(num)) = header_lex.parse_object() else {
                break;
            };
            let Some(Object::Int(rel_off)) = header_lex.parse_object() else {
                break;
            };
            if let (Ok(num_u32), Ok(off_usize)) = (u32::try_from(num), usize::try_from(rel_off)) {
                pairs.push((num_u32, off_usize));
            }
        }
        if pairs.len() != n
            || pairs.windows(2).any(|w| w[0].1 >= w[1].1)
            || pairs.last().is_some_and(|p| p.1 >= decoded.len() - first)
        {
            return None;
        }
        let body = &decoded[first..];
        for (i, &(num, start)) in pairs.iter().enumerate() {
            match self.xref.get(&num) {
                Some(XrefEntry::Compressed { obj_stm }) if *obj_stm == obj_stm_num => (),
                None => (),
                _ => continue,
            }
            let end = pairs.get(i + 1).map_or(body.len(), |p| p.1);
            self.bodies
                .entry(num)
                .or_insert_with(|| body[start..end].to_vec());
        }
        Some(())
    }

    pub(crate) fn stream_raw_bytes(&self, range: (usize, usize)) -> Option<&[u8]> {
        self.data.get(range.0..range.1)
    }

    pub(crate) fn resolve(&self, obj: &Object) -> Option<Object> {
        let mut current = obj.clone();
        for _ in 0..MAX_RESOLVE_DEPTH {
            match current {
                Object::Ref(id) => {
                    current = self.get_object(id)?;
                }
                other => return Some(other),
            }
        }
        None
    }

    pub(crate) fn resolve_dict(&self, obj: &Object) -> Option<BTreeMap<Vec<u8>, Object>> {
        match self.resolve(obj)? {
            Object::Dict(dict) | Object::Stream { dict, .. } => Some(dict),
            _ => None,
        }
    }

    pub(crate) fn collect_pages(&self) -> Vec<(ObjId, Option<ObjId>)> {
        let Some(root_id) = self.root_ref else {
            return Vec::new();
        };
        let Some(catalog) = self.get_object(root_id).and_then(|o| self.resolve_dict(&o)) else {
            return Vec::new();
        };
        let Some(pages_obj) = catalog.get(b"Pages".as_slice()) else {
            return Vec::new();
        };
        let mut pages = Vec::new();
        let mut visited = HashSet::new();
        self.walk_pages(pages_obj, None, 0, &mut visited, &mut pages);
        pages
    }

    fn walk_pages(
        &self,
        node_obj: &Object,
        inherited_resources: Option<ObjId>,
        depth: usize,
        visited: &mut HashSet<ObjId>,
        out: &mut Vec<(ObjId, Option<ObjId>)>,
    ) {
        if depth > MAX_PAGE_TREE_DEPTH || out.len() >= MAX_PAGES {
            return;
        }
        // PDF page tree Kids must be indirect references. Keep only IDs until sampling.
        let Some(id) = node_obj.as_ref() else { return };
        if !visited.insert(id) {
            return;
        }
        let Some(dict) = self.resolve_dict(node_obj) else {
            return;
        };
        let owner = if dict.contains_key(b"Resources".as_slice()) {
            Some(id)
        } else {
            inherited_resources
        };

        let node_type = dict.get(b"Type".as_slice()).and_then(Object::as_name);
        if node_type == Some(b"Pages".as_slice()) || dict.contains_key(b"Kids".as_slice()) {
            if let Some(kids_obj) = dict.get(b"Kids".as_slice())
                && let Some(Object::Array(kids)) = self.resolve(kids_obj)
            {
                for kid in kids {
                    if out.len() >= MAX_PAGES {
                        break;
                    }
                    self.walk_pages(&kid, owner, depth + 1, visited, out);
                }
            }
        } else if node_type == Some(b"Page".as_slice())
            || dict.contains_key(b"Contents".as_slice())
            || dict.contains_key(b"MediaBox".as_slice())
        {
            out.push((id, owner));
        }
    }

    pub(crate) fn sample_page(&self, (id, owner): (ObjId, Option<ObjId>)) -> Option<PageRef> {
        let dict = self.resolve_dict(&Object::Ref(id))?;
        let inherited_resources = owner.and_then(|owner| {
            let parent;
            let source = if owner == id {
                &dict
            } else {
                parent = self.resolve_dict(&Object::Ref(owner))?;
                &parent
            };
            self.resolve_dict(source.get(b"Resources".as_slice())?)
        });
        Some(PageRef {
            dict,
            inherited_resources,
        })
    }
}

fn parse_xref_at(
    data: &[u8],
    offset: usize,
    xref: &mut HashMap<u32, XrefEntry>,
    max_load_decompressed: usize,
) -> Result<BTreeMap<Vec<u8>, Object>, Error> {
    let mut lex = Lexer::new(data, offset);
    lex.skip_ws_and_comments();
    if lex.remaining().starts_with(b"xref")
        && lex
            .remaining()
            .get(4)
            .is_some_and(|b| crate::lexer::is_whitespace(*b))
    {
        lex.read_keyword(); // consume "xref"
        parse_classic_xref(&mut lex, xref)?;
        let trailer_kw = lex.read_keyword().ok_or(Error::InvalidPdf)?;
        if trailer_kw != b"trailer" {
            return Err(Error::InvalidPdf);
        }
        let Some(Object::Dict(trailer)) = lex.parse_object() else {
            return Err(Error::InvalidPdf);
        };
        Ok(trailer)
    } else {
        // Cross-reference stream object (PDF 1.5+).
        let (_, obj) = lex
            .parse_indirect_object(|_| None)
            .ok_or(Error::InvalidPdf)?;
        let Object::Stream { dict, range } = obj else {
            return Err(Error::InvalidPdf);
        };
        if dict.get(b"Type".as_slice()).and_then(Object::as_name) != Some(b"XRef".as_slice()) {
            return Err(Error::InvalidPdf);
        }
        let raw = data.get(range.0..range.1).ok_or(Error::InvalidPdf)?;
        let decoded = decode_stream(raw, &dict, max_load_decompressed).map_err(|e| match e {
            DecodeError::LimitExceeded => Error::DecompressionLimitExceeded,
            _ => Error::InvalidPdf,
        })?;
        parse_xref_stream(&dict, &decoded, xref)?;
        Ok(dict)
    }
}

fn parse_classic_xref(
    lex: &mut Lexer<'_>,
    xref: &mut HashMap<u32, XrefEntry>,
) -> Result<(), Error> {
    loop {
        lex.skip_ws_and_comments();
        if lex.remaining().starts_with(b"trailer") {
            return Ok(());
        }
        let first_tok = lex.read_keyword().ok_or(Error::InvalidPdf)?;
        let count_tok = lex.read_keyword().ok_or(Error::InvalidPdf)?;
        let first: u32 = std::str::from_utf8(first_tok)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(Error::InvalidPdf)?;
        let count: usize = std::str::from_utf8(count_tok)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(Error::InvalidPdf)?;
        if count > MAX_XREF_ENTRIES || xref.len().saturating_add(count) > MAX_XREF_ENTRIES * 2 {
            return Err(Error::InvalidPdf);
        }
        for i in 0..count {
            let off_tok = lex.read_keyword().ok_or(Error::InvalidPdf)?;
            let gen_tok = lex.read_keyword().ok_or(Error::InvalidPdf)?;
            let flag_tok = lex.read_keyword().ok_or(Error::InvalidPdf)?;
            let obj_offset: usize = std::str::from_utf8(off_tok)
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or(Error::InvalidPdf)?;
            let generation: u16 = std::str::from_utf8(gen_tok)
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or(Error::InvalidPdf)?;
            let obj_num = first
                .checked_add(u32::try_from(i).map_err(|_| Error::InvalidPdf)?)
                .ok_or(Error::InvalidPdf)?;
            let entry = match flag_tok {
                b"n" => XrefEntry::Uncompressed {
                    offset: obj_offset,
                    generation,
                },
                b"f" => XrefEntry::Free,
                _ => return Err(Error::InvalidPdf),
            };
            xref.entry(obj_num).or_insert(entry);
            if xref.len() > MAX_XREF_ENTRIES {
                return Err(Error::InvalidPdf);
            }
        }
    }
}

fn parse_xref_stream(
    dict: &BTreeMap<Vec<u8>, Object>,
    decoded: &[u8],
    xref: &mut HashMap<u32, XrefEntry>,
) -> Result<(), Error> {
    let w_arr = dict
        .get(b"W".as_slice())
        .and_then(Object::as_array)
        .ok_or(Error::InvalidPdf)?;
    if w_arr.len() != 3 {
        return Err(Error::InvalidPdf);
    }
    let w0 = usize::try_from(w_arr[0].as_i64().ok_or(Error::InvalidPdf)?)
        .map_err(|_| Error::InvalidPdf)?;
    let w1 = usize::try_from(w_arr[1].as_i64().ok_or(Error::InvalidPdf)?)
        .map_err(|_| Error::InvalidPdf)?;
    let w2 = usize::try_from(w_arr[2].as_i64().ok_or(Error::InvalidPdf)?)
        .map_err(|_| Error::InvalidPdf)?;
    if w0 > 8 || w1 > 8 || w2 > 8 {
        return Err(Error::InvalidPdf);
    }
    let entry_size = w0 + w1 + w2;
    if entry_size == 0 {
        return Err(Error::InvalidPdf);
    }

    let size = usize::try_from(
        dict.get(b"Size".as_slice())
            .and_then(Object::as_i64)
            .ok_or(Error::InvalidPdf)?,
    )
    .map_err(|_| Error::InvalidPdf)?;

    let subsections: Vec<(u32, usize)> =
        if let Some(index_arr) = dict.get(b"Index".as_slice()).and_then(Object::as_array) {
            if index_arr.len() % 2 != 0 {
                return Err(Error::InvalidPdf);
            }
            let mut out = Vec::with_capacity(index_arr.len() / 2);
            for pair in index_arr.as_chunks::<2>().0 {
                let first = u32::try_from(pair[0].as_i64().ok_or(Error::InvalidPdf)?)
                    .map_err(|_| Error::InvalidPdf)?;
                let count = usize::try_from(pair[1].as_i64().ok_or(Error::InvalidPdf)?)
                    .map_err(|_| Error::InvalidPdf)?;
                out.push((first, count));
            }
            out
        } else {
            vec![(0, size)]
        };

    let mut cursor = 0usize;
    let mut total_parsed = 0usize;
    for (first, count) in subsections {
        if count > MAX_XREF_ENTRIES || total_parsed.saturating_add(count) > MAX_XREF_ENTRIES {
            return Err(Error::InvalidPdf);
        }
        for i in 0..count {
            let end = cursor.checked_add(entry_size).ok_or(Error::InvalidPdf)?;
            if end > decoded.len() {
                return Ok(());
            }
            let row = &decoded[cursor..end];
            cursor = end;
            total_parsed += 1;

            let entry_type = if w0 == 0 { 1 } else { read_be_u64(&row[..w0]) };
            let f1 = read_be_u64(&row[w0..w0 + w1]);
            let f2 = read_be_u64(&row[w0 + w1..entry_size]);
            let obj_num = first
                .checked_add(u32::try_from(i).map_err(|_| Error::InvalidPdf)?)
                .ok_or(Error::InvalidPdf)?;

            let entry = match entry_type {
                0 => XrefEntry::Free,
                1 => {
                    let Ok(offset) = usize::try_from(f1) else {
                        continue;
                    };
                    let generation = u16::try_from(f2).unwrap_or(0);
                    XrefEntry::Uncompressed { offset, generation }
                }
                2 => {
                    let Ok(obj_stm) = u32::try_from(f1) else {
                        continue;
                    };
                    XrefEntry::Compressed { obj_stm }
                }
                _ => continue,
            };
            xref.entry(obj_num).or_insert(entry);
            if xref.len() > MAX_XREF_ENTRIES {
                return Err(Error::InvalidPdf);
            }
        }
    }
    Ok(())
}

fn read_be_u64(bytes: &[u8]) -> u64 {
    let mut val = 0u64;
    for &b in bytes {
        val = (val << 8) | u64::from(b);
    }
    val
}
