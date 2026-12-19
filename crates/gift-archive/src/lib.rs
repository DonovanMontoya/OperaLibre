//! Bounded structural checks shared by the native streaming extractors.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use unicode_general_category::{GeneralCategory, get_general_category};

const MAX_BYTES: u64 = 25 * 1024 * 1024 * 1024;
const MAX_ENTRIES: u64 = 256;
const SHORT: u64 = u16::MAX as u64;
const LONG: u64 = u32::MAX as u64;

fn name_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != b"."
        && name != b".."
        && std::str::from_utf8(name).is_ok_and(|s| {
            s.chars().all(|c| {
                !matches!(c, '/' | '\\')
                    // The server rejects only control characters, so joiners that real
                    // Persian and emoji filenames need must pass here too.
                    && get_general_category(c) != GeneralCategory::Control
            })
        })
}

fn read_at(file: &mut File, offset: u64, count: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0; count];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn number(bytes: &[u8], at: usize, width: usize) -> Option<u64> {
    Some(
        bytes
            .get(at..at + width)?
            .iter()
            .rev()
            .fold(0, |value, b| (value << 8) | u64::from(*b)),
    )
}

fn expanded(extra: &[u8], mut values: [u64; 4]) -> Option<[u64; 4]> {
    let sentinels = [LONG, LONG, LONG, SHORT];
    let required = values
        .iter()
        .zip(sentinels)
        .any(|(value, max)| *value == max);
    let mut found = false;
    let mut rest = extra;
    while !rest.is_empty() {
        let kind = number(rest, 0, 2)?;
        let length = number(rest, 2, 2)? as usize;
        let (mut field, next) = rest.get(4..)?.split_at_checked(length)?;
        rest = next;
        if kind != 1 {
            continue;
        }
        if found {
            return None;
        }
        found = true;
        for (index, value) in values.iter_mut().enumerate() {
            if *value == sentinels[index] {
                let width = if index == 3 { 4 } else { 8 };
                *value = number(field, 0, width)?;
                field = &field[width..];
            }
        }
        if !field.is_empty() {
            return None;
        }
    }
    (found || !required).then_some(values)
}

fn directory(file: &mut File, length: u64, expected: u64) -> Option<(u64, u64)> {
    let tail_size = length.min(22 + SHORT);
    let tail = read_at(file, length - tail_size, tail_size as usize)?;
    let end = (0..=tail.len().checked_sub(22)?).rev().find(|&at| {
        number(&tail, at, 4) == Some(0x06054b50)
            && number(&tail, at + 20, 2) == Some((tail.len() - at - 22) as u64)
    })?;
    let e = &tail[end..];
    if number(e, 4, 4)? != 0 {
        return None;
    }
    let mut values = [
        number(e, 8, 2)?,
        number(e, 10, 2)?,
        number(e, 12, 4)?,
        number(e, 16, 4)?,
    ];
    let sentinels = [SHORT, SHORT, LONG, LONG];
    let end = length - tail_size + end as u64;
    let locator = if end >= 20 {
        read_at(file, end - 20, 20)?
    } else {
        vec![]
    };
    let directory_end = if number(&locator, 0, 4) == Some(0x07064b50) {
        if number(&locator, 4, 4)? != 0 || number(&locator, 16, 4)? != 1 {
            return None;
        }
        let at = number(&locator, 8, 8)?;
        let record_size = end.checked_sub(32)?.checked_sub(at)?;
        if !(44..=65536).contains(&record_size) {
            return None;
        }
        let record = read_at(file, at, 56)?;
        if number(&record, 0, 4)? != 0x06064b50
            || number(&record, 4, 8)? != record_size
            || number(&record, 14, 2)? < 45
            || number(&record, 16, 8)? != 0
        {
            return None;
        }
        for (i, value) in values.iter_mut().enumerate() {
            let wide = number(&record, 24 + 8 * i, 8)?;
            if *value != sentinels[i] && *value != wide {
                return None;
            }
            *value = wide;
        }
        at
    } else {
        if values
            .iter()
            .zip(sentinels)
            .any(|(value, max)| *value == max)
        {
            return None;
        }
        end
    };
    let [disk_count, count, size, offset] = values;
    if disk_count != expected
        || count != expected
        || size < count * 46
        || size > MAX_ENTRIES * (46 + 255 + SHORT * 2)
        || directory_end.checked_sub(offset)? != size
    {
        return None;
    }
    Some((offset, directory_end))
}

fn validate(path: &Path, expected: u64) -> Option<()> {
    if !(1..=MAX_ENTRIES).contains(&expected) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    if !(22..=MAX_BYTES).contains(&length) {
        return None;
    }
    let (start, end) = directory(&mut file, length, expected)?;
    let mut cursor = start;
    let mut total = 0;
    let mut buf = Vec::new();
    let mut h = [0u8; 46];
    let mut name_buf = [0u8; 255];
    let mut local = [0u8; 30];
    for _ in 0..expected {
        if end.checked_sub(cursor)? < 46 {
            return None;
        }
        file.seek(SeekFrom::Start(cursor)).ok()?;
        file.read_exact(&mut h).ok()?;
        let name_len = number(&h, 28, 2)?;
        let extra_len = number(&h, 30, 2)?;
        let next = cursor + 46 + name_len + extra_len + number(&h, 32, 2)?;
        if number(&h, 0, 4)? != 0x02014b50 || !(1..=255).contains(&name_len) || next > end {
            return None;
        }
        let name_size = name_len as usize;
        let name_slice = &mut name_buf[..name_size];
        file.read_exact(name_slice).ok()?;
        if !name_valid(name_slice) {
            return None;
        }
        buf.resize(extra_len as usize, 0);
        file.read_exact(&mut buf).ok()?;
        let [size, compressed, offset, disk] = expanded(
            &buf,
            [
                number(&h, 24, 4)?,
                number(&h, 20, 4)?,
                number(&h, 42, 4)?,
                number(&h, 34, 2)?,
            ],
        )?;
        if size > MAX_BYTES - total
            || compressed > MAX_BYTES
            || disk != 0
            || start.checked_sub(offset)? < 30
        {
            return None;
        }
        total += size;
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut local).ok()?;
        let local_extra = number(&local, 28, 2)?;
        let data = offset + 30 + name_len + local_extra;
        if number(&local, 0, 4)? != 0x04034b50
            || number(&local, 26, 2)? != name_len
            || compressed > start.checked_sub(data)?
            || local[6..10] != h[8..12]
        {
            return None;
        }
        buf.resize(name_size, 0);
        file.read_exact(&mut buf).ok()?;
        if buf.as_slice() != name_slice {
            return None;
        }
        buf.resize(local_extra as usize, 0);
        file.read_exact(&mut buf).ok()?;
        let local_sizes = expanded(&buf, [number(&local, 22, 4)?, number(&local, 18, 4)?, 0, 0])?;
        if local[6] & 8 == 0
            && (local_sizes[..2] != [size, compressed] || local[14..18] != h[16..20])
        {
            return None;
        }
        cursor = next;
    }
    (cursor == end).then_some(())
}

// SAFETY: the native caller borrows this buffer for the duration of the call.
#[unsafe(no_mangle)]
unsafe extern "C" fn ol_gift_name(bytes: *const u8, length: usize) -> bool {
    !bytes.is_null()
        && length <= 255
        && name_valid(unsafe { std::slice::from_raw_parts(bytes, length) })
}
#[cfg(unix)]
#[unsafe(no_mangle)]
unsafe extern "C" fn ol_gift_directory(path: *const std::ffi::c_char, count: u32) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if path.is_null() {
        return false;
    }
    let path = std::ffi::OsStr::from_bytes(unsafe { std::ffi::CStr::from_ptr(path) }.to_bytes());
    validate(Path::new(path), u64::from(count)).is_some()
}

#[cfg(feature = "android-jni")]
mod android {
    use super::*;
    use jni::{
        JNIEnv,
        objects::{JClass, JString},
        sys::{jboolean, jint},
    };
    #[unsafe(no_mangle)]
    extern "system" fn Java_com_operalibre_mobile_GiftArchiveExtractor_validName(
        mut env: JNIEnv,
        _: JClass,
        value: JString,
    ) -> jboolean {
        let Ok(value) = env.get_string(&value) else {
            return 0;
        };
        let name: String = value.into();
        name_valid(name.as_bytes()) as jboolean
    }
    #[unsafe(no_mangle)]
    extern "system" fn Java_com_operalibre_mobile_GiftArchiveExtractor_validDirectory(
        mut env: JNIEnv,
        _: JClass,
        path: JString,
        count: jint,
    ) -> jboolean {
        let Ok(path) = env.get_string(&path) else {
            return 0;
        };
        let path: String = path.into();
        validate(Path::new(&path), count as u64).is_some() as jboolean
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_names_are_limited_in_utf8_bytes() {
        assert!(name_valid("é".repeat(127).as_bytes()));
        assert!(!name_valid("é".repeat(128).as_bytes()));
        assert!(!name_valid("x\u{85}".as_bytes()));
        assert!(!name_valid("x\u{7f}".as_bytes()));
    }

    #[test]
    fn names_the_server_accepts_are_accepted() {
        // Zero width non-joiner in Persian, zero width joiner in an emoji sequence.
        assert!(name_valid("می\u{200c}خواهم.mp3".as_bytes()));
        assert!(name_valid("\u{1f469}\u{200d}\u{1f4bb}.m4b".as_bytes()));
    }
}
