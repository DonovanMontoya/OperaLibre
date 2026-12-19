//! Bounded PDF stream filter decoders.

use crate::lexer::{Object, hex_nibble, is_whitespace};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use std::{collections::BTreeMap, io::Read};

const MAX_FILTER_CHAIN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DecodeError {
    LimitExceeded,
    UnsupportedFilter,
    Malformed,
}

/// Decodes `raw` through the `/Filter` (and optional `/DecodeParms`) chain in `dict`,
/// refusing to produce more than `limit` bytes at any stage.
pub(crate) fn decode_stream(
    raw: &[u8],
    dict: &BTreeMap<Vec<u8>, Object>,
    limit: usize,
) -> Result<Vec<u8>, DecodeError> {
    let filters = extract_filters(dict.get(b"Filter".as_slice()))?;
    if filters.is_empty() {
        if raw.len() > limit {
            return Err(DecodeError::LimitExceeded);
        }
        return Ok(raw.to_vec());
    }
    if filters.len() > MAX_FILTER_CHAIN {
        return Err(DecodeError::UnsupportedFilter);
    }

    let parms_list = extract_decode_parms(dict.get(b"DecodeParms".as_slice()), filters.len());

    let mut current: std::borrow::Cow<'_, [u8]> = std::borrow::Cow::Borrowed(raw);
    for (filter, parms) in filters.into_iter().zip(parms_list) {
        let next = match filter {
            b"FlateDecode" | b"Fl" => {
                let inflated = decode_flate(&current, limit)?;
                apply_predictor(inflated, parms, limit)?
            }
            b"ASCIIHexDecode" | b"AHx" => decode_ascii_hex(&current, limit)?,
            b"ASCII85Decode" | b"A85" => decode_ascii85(&current, limit)?,
            b"LZWDecode" | b"LZW" => {
                let early_change = parms
                    .and_then(|d| d.get(b"EarlyChange".as_slice()))
                    .and_then(Object::as_i64)
                    .unwrap_or(1)
                    != 0;
                let decoded = decode_lzw(&current, early_change, limit)?;
                apply_predictor(decoded, parms, limit)?
            }
            _ => return Err(DecodeError::UnsupportedFilter),
        };
        current = std::borrow::Cow::Owned(next);
    }
    Ok(current.into_owned())
}

fn extract_filters(obj: Option<&Object>) -> Result<Vec<&[u8]>, DecodeError> {
    match obj {
        None | Some(Object::Null) => Ok(Vec::new()),
        Some(Object::Name(name)) => Ok(vec![name.as_slice()]),
        Some(Object::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(item.as_name().ok_or(DecodeError::Malformed)?);
            }
            Ok(out)
        }
        _ => Err(DecodeError::Malformed),
    }
}

fn extract_decode_parms(
    obj: Option<&Object>,
    count: usize,
) -> Vec<Option<&BTreeMap<Vec<u8>, Object>>> {
    match obj {
        Some(Object::Dict(dict)) => {
            let mut out = vec![None; count];
            if !out.is_empty() {
                out[0] = Some(dict);
            }
            out
        }
        Some(Object::Array(items)) => (0..count)
            .map(|i| items.get(i).and_then(Object::as_dict))
            .collect(),
        _ => vec![None; count],
    }
}

fn decode_flate(input: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    match read_bounded(ZlibDecoder::new(input), limit) {
        Ok(out) => Ok(out),
        Err(DecodeError::LimitExceeded) => Err(DecodeError::LimitExceeded),
        Err(_) => {
            // Some legacy producers emit raw deflate or leading whitespace before zlib.
            let trimmed = trim_leading_ws(input);
            if trimmed.len() != input.len()
                && let Ok(out) = read_bounded(ZlibDecoder::new(trimmed), limit)
            {
                return Ok(out);
            }
            read_bounded(DeflateDecoder::new(trimmed), limit)
        }
    }
}

fn trim_leading_ws(mut bytes: &[u8]) -> &[u8] {
    while let Some(&first) = bytes.first() {
        if is_whitespace(first) {
            bytes = &bytes[1..];
        } else {
            break;
        }
    }
    bytes
}

fn read_bounded<R: Read>(reader: R, limit: usize) -> Result<Vec<u8>, DecodeError> {
    let cap = limit.saturating_add(1) as u64;
    let mut out = Vec::new();
    let mut limited = reader.take(cap);
    // Allow truncated zlib trailers if we already decoded bytes cleanly,
    // except when the limit was exceeded.
    let mut buf = [0u8; 8192];
    loop {
        match limited.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len().saturating_add(n) > limit {
                    return Err(DecodeError::LimitExceeded);
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(_) if !out.is_empty() => break,
            Err(_) => return Err(DecodeError::Malformed),
        }
    }
    Ok(out)
}

fn decode_ascii_hex(input: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::new();
    let mut high: Option<u8> = None;
    for &b in input {
        if b == b'>' {
            break;
        }
        if is_whitespace(b) {
            continue;
        }
        let n = hex_nibble(b).ok_or(DecodeError::Malformed)?;
        if let Some(h) = high.take() {
            if out.len() >= limit {
                return Err(DecodeError::LimitExceeded);
            }
            out.push((h << 4) | n);
        } else {
            high = Some(n);
        }
    }
    if let Some(h) = high {
        if out.len() >= limit {
            return Err(DecodeError::LimitExceeded);
        }
        out.push(h << 4);
    }
    Ok(out)
}

fn decode_ascii85(input: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::new();
    let mut group = [0u32; 5];
    let mut count = 0usize;
    let mut i = 0;
    while i < input.len() {
        let b = input[i];
        i += 1;
        if is_whitespace(b) {
            continue;
        }
        if b == b'~' {
            break;
        }
        if b == b'z' && count == 0 {
            if out.len().saturating_add(4) > limit {
                return Err(DecodeError::LimitExceeded);
            }
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        if !(b'!'..=b'u').contains(&b) {
            return Err(DecodeError::Malformed);
        }
        group[count] = (b - b'!') as u32;
        count += 1;
        if count == 5 {
            let val = decode_a85_group(&group)?;
            if out.len().saturating_add(4) > limit {
                return Err(DecodeError::LimitExceeded);
            }
            out.extend_from_slice(&val.to_be_bytes());
            count = 0;
        }
    }
    if count >= 2 {
        for slot in &mut group[count..5] {
            *slot = 84; // 'u' - '!'
        }
        let val = decode_a85_group(&group)?;
        let emit = count - 1;
        if out.len().saturating_add(emit) > limit {
            return Err(DecodeError::LimitExceeded);
        }
        out.extend_from_slice(&val.to_be_bytes()[..emit]);
    }
    Ok(out)
}

fn decode_a85_group(g: &[u32; 5]) -> Result<u32, DecodeError> {
    let mut acc: u64 = 0;
    for &d in g {
        acc = acc * 85 + u64::from(d);
    }
    u32::try_from(acc).map_err(|_| DecodeError::Malformed)
}

fn decode_lzw(input: &[u8], early_change: bool, limit: usize) -> Result<Vec<u8>, DecodeError> {
    const CLEAR: u16 = 256;
    const EOD: u16 = 257;
    const MAX_TABLE: usize = 4096;

    let mut out = Vec::new();
    let mut bit_pos: usize = 0;
    let total_bits = input.len().saturating_mul(8);

    let read_code = |bit_pos: &mut usize, width: usize| -> Option<u16> {
        if bit_pos.checked_add(width)? > total_bits {
            return None;
        }
        let mut val: u32 = 0;
        for _ in 0..width {
            let byte = input[*bit_pos / 8];
            let bit = (byte >> (7 - (*bit_pos % 8))) & 1;
            val = (val << 1) | u32::from(bit);
            *bit_pos += 1;
        }
        Some(val as u16)
    };

    let mut table: Vec<Vec<u8>> = Vec::with_capacity(MAX_TABLE);
    let reset = |table: &mut Vec<Vec<u8>>| {
        table.clear();
        for b in 0..=255u8 {
            table.push(vec![b]);
        }
        table.push(Vec::new()); // 256 CLEAR
        table.push(Vec::new()); // 257 EOD
    };
    reset(&mut table);
    let mut code_width: usize = 9;
    let mut prev: Option<Vec<u8>> = None;

    while let Some(code) = read_code(&mut bit_pos, code_width) {
        if code == EOD {
            break;
        }
        if code == CLEAR {
            reset(&mut table);
            code_width = 9;
            prev = None;
            continue;
        }
        let entry = if (code as usize) < table.len() {
            table[code as usize].clone()
        } else if (code as usize) == table.len()
            && let Some(ref p) = prev
            && let Some(&first) = p.first()
        {
            let mut next = p.clone();
            next.push(first);
            next
        } else {
            return Err(DecodeError::Malformed);
        };
        if out.len().saturating_add(entry.len()) > limit {
            return Err(DecodeError::LimitExceeded);
        }
        out.extend_from_slice(&entry);

        if let Some(ref p) = prev
            && table.len() < MAX_TABLE
            && let Some(&first) = entry.first()
        {
            let mut combined = p.clone();
            combined.push(first);
            table.push(combined);
            let next_threshold = (1usize << code_width) - usize::from(early_change);
            if table.len() >= next_threshold && code_width < 12 {
                code_width += 1;
            }
        }
        prev = Some(entry);
    }

    Ok(out)
}

fn apply_predictor(
    data: Vec<u8>,
    parms: Option<&BTreeMap<Vec<u8>, Object>>,
    limit: usize,
) -> Result<Vec<u8>, DecodeError> {
    let Some(parms) = parms else {
        return Ok(data);
    };
    let predictor = parms
        .get(b"Predictor".as_slice())
        .and_then(Object::as_i64)
        .unwrap_or(1);
    if predictor <= 1 {
        return Ok(data);
    }
    let colors = usize::try_from(
        parms
            .get(b"Colors".as_slice())
            .and_then(Object::as_i64)
            .unwrap_or(1),
    )
    .map_err(|_| DecodeError::Malformed)?;
    let bpc = usize::try_from(
        parms
            .get(b"BitsPerComponent".as_slice())
            .and_then(Object::as_i64)
            .unwrap_or(8),
    )
    .map_err(|_| DecodeError::Malformed)?;
    let columns = usize::try_from(
        parms
            .get(b"Columns".as_slice())
            .and_then(Object::as_i64)
            .unwrap_or(1),
    )
    .map_err(|_| DecodeError::Malformed)?;

    if colors == 0 || colors > 16 || !matches!(bpc, 1 | 2 | 4 | 8 | 16) || columns == 0 {
        return Err(DecodeError::Malformed);
    }
    let row_bits = columns
        .checked_mul(colors)
        .and_then(|v| v.checked_mul(bpc))
        .ok_or(DecodeError::Malformed)?;
    let row_bytes = row_bits.div_ceil(8);
    let bpp = (colors.saturating_mul(bpc)).div_ceil(8).max(1);
    if row_bytes == 0 || row_bytes > limit {
        return Err(DecodeError::LimitExceeded);
    }

    if predictor == 2 {
        // TIFF Predictor 2 (horizontal differencing, 8-bit components).
        if bpc != 8 {
            return Err(DecodeError::UnsupportedFilter);
        }
        let mut out = data;
        for row in out.chunks_mut(row_bytes) {
            for i in bpp..row.len() {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        return Ok(out);
    }

    if !(10..=15).contains(&predictor) {
        return Err(DecodeError::UnsupportedFilter);
    }

    // PNG predictors: each row has a 1-byte filter type prefix.
    let stride = row_bytes.checked_add(1).ok_or(DecodeError::Malformed)?;
    let row_count = data.len() / stride;
    let out_len = row_count
        .checked_mul(row_bytes)
        .ok_or(DecodeError::LimitExceeded)?;
    if out_len > limit {
        return Err(DecodeError::LimitExceeded);
    }
    let mut out = Vec::with_capacity(out_len);
    let mut prev = vec![0u8; row_bytes];
    for chunk in data.chunks_exact(stride) {
        let filter = chunk[0];
        let src = &chunk[1..];
        let mut cur = vec![0u8; row_bytes];
        match filter {
            0 => cur.copy_from_slice(src),
            1 => {
                for i in 0..row_bytes {
                    let left = if i >= bpp { cur[i - bpp] } else { 0 };
                    cur[i] = src[i].wrapping_add(left);
                }
            }
            2 => {
                for i in 0..row_bytes {
                    cur[i] = src[i].wrapping_add(prev[i]);
                }
            }
            3 => {
                for i in 0..row_bytes {
                    let left = if i >= bpp { cur[i - bpp] } else { 0 };
                    let avg = ((u16::from(left) + u16::from(prev[i])) / 2) as u8;
                    cur[i] = src[i].wrapping_add(avg);
                }
            }
            4 => {
                for i in 0..row_bytes {
                    let a = if i >= bpp { cur[i - bpp] } else { 0 };
                    let b = prev[i];
                    let c = if i >= bpp { prev[i - bpp] } else { 0 };
                    cur[i] = src[i].wrapping_add(paeth(a, b, c));
                }
            }
            _ => return Err(DecodeError::Malformed),
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a_i = i32::from(a);
    let b_i = i32::from(b);
    let c_i = i32::from(c);
    let p = a_i + b_i - c_i;
    let pa = (p - a_i).abs();
    let pb = (p - b_i).abs();
    let pc = (p - c_i).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}
