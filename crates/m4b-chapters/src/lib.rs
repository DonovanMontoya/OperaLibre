//! QuickTime chapter sample locations. The caller owns the file and its read budget.
#[derive(Clone, Copy)]
pub struct Sample {
    pub offset: u64,
    pub size: u32,
    pub ticks: u64,
}

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn rows<const N: usize>(table: &[u8]) -> Option<&[[u8; N]]> {
    let count = word(table, 4)? as usize;
    let rows = table.get(8..)?.as_chunks::<N>().0;
    Some(&rows[..count.min(rows.len())])
}

/// The scanner rejects inconsistent tables. A device preview can still show
/// the prefix of a damaged table within its smaller display budget.
#[derive(Clone, Copy)]
pub enum ReadMode {
    Scan(usize),
    Preview(usize),
}

pub fn samples(
    sizes: &[u8],
    runs: &[u8],
    times: &[u8],
    offsets: &[u8],
    wide: bool,
    mode: ReadMode,
) -> Option<Vec<Sample>> {
    let (limit, strict) = match mode {
        ReadMode::Scan(limit) => (limit, true),
        ReadMode::Preview(limit) => (limit, false),
    };
    let uniform = word(sizes, 4)?;
    let mut count = (word(sizes, 8)? as usize).min(limit);
    if uniform == 0 {
        count = count.min(sizes.get(12..)?.len() / 4);
    }
    let runs = rows::<12>(runs)?;
    let mut durations = rows::<8>(times)?.iter().flat_map(|row| {
        std::iter::repeat_n(
            u32::from_be_bytes(row[4..].try_into().unwrap()),
            u32::from_be_bytes(row[..4].try_into().unwrap()) as usize,
        )
    });
    let width = if wide { 8 } else { 4 };
    let chunks = offsets
        .get(8..)?
        .chunks_exact(width)
        .take(word(offsets, 4)? as usize);
    if strict && (chunks.len() > limit || runs.first().and_then(|row| word(row, 0)) != Some(1)) {
        return None;
    }
    let mut previous = 0;
    for row in runs {
        let first = word(row, 0)? as usize;
        if first <= previous || first > chunks.len() {
            return None;
        }
        previous = first;
    }
    let mut result = Vec::with_capacity(count);
    let mut run = 0;
    let mut ticks = 0u64;
    for (index, chunk) in chunks.enumerate() {
        if !strict && result.len() == count {
            break;
        }
        if run + 1 < runs.len() && word(&runs[run + 1], 0)? as usize == index + 1 {
            run += 1;
        }
        let mut offset = if wide {
            u64::from_be_bytes(chunk.try_into().ok()?)
        } else {
            u64::from(word(chunk, 0)?)
        };
        let per_chunk = runs
            .get(run)
            .filter(|row| word(*row, 0).is_some_and(|first| first as usize <= index + 1))
            .and_then(|row| word(row, 4))
            .unwrap_or(1);
        for _ in 0..per_chunk {
            if result.len() == count {
                if strict {
                    return None;
                }
                break;
            }
            let size = if uniform != 0 {
                uniform
            } else {
                word(sizes, 12 + result.len() * 4)?
            };
            result.push(Sample {
                offset,
                size,
                ticks,
            });
            let duration = match durations.next() {
                Some(duration) => duration,
                None if !strict => 0,
                None => return None,
            };
            ticks = ticks.checked_add(u64::from(duration))?;
            offset = offset.checked_add(u64::from(size))?;
        }
    }
    (result.len() == count).then_some(result)
}

pub fn title(text: &[u8]) -> Option<String> {
    match text.get(..2) {
        Some([0xfe, 0xff] | [0xff, 0xfe]) => {
            let (pairs, tail) = text[2..].as_chunks::<2>();
            if !tail.is_empty() {
                return None;
            }
            let units = pairs.iter().map(|pair| {
                if text[0] == 0xfe {
                    u16::from_be_bytes(*pair)
                } else {
                    u16::from_le_bytes(*pair)
                }
            });
            Some(
                char::decode_utf16(units)
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect(),
            )
        }
        _ => String::from_utf8(text.to_vec()).ok(),
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::RefCell;
    thread_local! { static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }

    #[unsafe(no_mangle)]
    pub extern "C" fn reserve(len: usize) -> *mut u8 {
        BUFFER.with_borrow_mut(|bytes| {
            bytes.resize(len, 0);
            bytes.as_mut_ptr()
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn data() -> *const u8 {
        BUFFER.with_borrow(|bytes| bytes.as_ptr())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn plan(
        sizes_len: usize,
        runs_len: usize,
        times_len: usize,
        wide: bool,
        limit: usize,
    ) -> i32 {
        BUFFER.with_borrow_mut(|buf| {
            let (sizes, rest) = buf.split_at(sizes_len);
            let (runs, rest) = rest.split_at(runs_len);
            let (times, offsets) = rest.split_at(times_len);
            let Some(samples) = super::samples(
                sizes,
                runs,
                times,
                offsets,
                wide,
                super::ReadMode::Preview(limit),
            ) else {
                return -1;
            };
            buf.clear();
            for sample in &samples {
                buf.extend(sample.offset.to_le_bytes());
                buf.extend(sample.ticks.to_le_bytes());
                buf.extend(sample.size.to_le_bytes());
            }
            samples.len() as i32
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn decode_title() -> i32 {
        BUFFER.with_borrow_mut(|buf| {
            let Some(title) = super::title(buf) else {
                return -1;
            };
            *buf = title.into_bytes();
            buf.len() as i32
        })
    }
}
