#[derive(Debug)]
pub struct ParsedLabel {
    pub(super) number: Option<u32>,
    pub(super) series: String,
    pub(super) key: String,
    pub(super) leaf: Option<String>,
}

pub(super) fn normalize_label_text(value: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = true;
    for ch in value.to_lowercase().chars() {
        if ch == '\u{2019}' || ch == '\'' {
            continue;
        }
        if ch == '&' {
            if !last_was_space {
                out.push(' ');
            }
            out.push_str("and");
            out.push(' ');
            last_was_space = true;
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_was_space = false;
        } else if !last_was_space {
            out.push(' ');
            last_was_space = true;
        }
    }
    out.trim().to_string()
}

fn parse_chapter_number(digits: &str) -> Option<u32> {
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Some(0);
    }
    significant.parse::<u32>().ok()
}

const LABEL_SEPARATORS: [char; 6] = ['.', ':', ')', '-', '–', '—'];

pub fn parse_label(value: &str) -> ParsedLabel {
    let lower = value.to_ascii_lowercase();
    let leaf = value
        .rsplit_once(':')
        .map(|(_, tail)| normalize_label_text(tail));
    let mut number = None;
    let mut remainder = value.to_string();

    if !lower.contains("chapter ")
        && let Some((series, parsed, start, end)) = find_series_number(value)
    {
        let after = value[end..]
            .trim_start()
            .trim_start_matches(LABEL_SEPARATORS)
            .trim_start();
        let before = value[..start]
            .trim_end()
            .trim_end_matches(LABEL_SEPARATORS)
            .trim_end();
        return ParsedLabel {
            number: Some(parsed),
            series,
            key: normalize_label_text(&format!("{before} {after}")),
            leaf,
        };
    }

    if !lower.contains("chapter ")
        && let Some(at) = lower.rfind("interlude ")
        && (at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric())
        && let Some((parsed, consumed)) = parse_number_token(&value[at + 10..])
    {
        let rest = value[at + 10 + consumed..].trim_start();
        if rest.is_empty() || rest.starts_with(LABEL_SEPARATORS) {
            return ParsedLabel {
                number: Some(parsed),
                series: "i".to_string(),
                key: normalize_label_text(rest.trim_start_matches(LABEL_SEPARATORS).trim_start()),
                leaf,
            };
        }
    }

    let prefix = lower
        .find("chapter ")
        .map(|at| (at, "chapter ".len()))
        .or_else(|| {
            ["ch. ", "ch "]
                .iter()
                .find(|prefix| lower.starts_with(*prefix))
                .map(|prefix| (0, prefix.len()))
        });
    if let Some((found, prefix_len)) = prefix {
        let after = &value[found + prefix_len..];
        if let Some((parsed, consumed)) = parse_number_token(after) {
            number = Some(parsed);
            remainder = after[consumed..]
                .trim_start()
                .trim_start_matches(LABEL_SEPARATORS)
                .trim_start()
                .to_string();
        }
    } else {
        let trimmed = value.trim_start();
        if let Some((parsed, consumed)) = parse_number_token(trimmed) {
            let rest = trimmed[consumed..].trim_start();
            if rest.is_empty() {
                number = Some(parsed);
                remainder.clear();
            } else if trimmed.as_bytes()[0].is_ascii_digit()
                && trimmed[consumed..].starts_with(char::is_whitespace)
            {
                number = Some(parsed);
                remainder = rest
                    .trim_start_matches(LABEL_SEPARATORS)
                    .trim_start()
                    .to_string();
            } else if let Some(rest) = rest.strip_prefix(LABEL_SEPARATORS).map(str::trim_start) {
                number = Some(parsed);
                remainder = rest.to_string();
            }
        }
    }

    if number.is_none()
        && let Some((_, tail)) = value.rsplit_once(':')
    {
        let tail = tail.trim_start();
        if let Some((parsed, consumed)) = parse_number_token(tail) {
            let rest = tail[consumed..].trim_start();
            if let Some(rest) = rest.strip_prefix(LABEL_SEPARATORS).map(str::trim_start) {
                number = Some(parsed);
                remainder = rest.to_string();
            }
        }
    }

    let remainder_lower = remainder.to_ascii_lowercase();
    if let Some(after) = remainder_lower
        .strip_prefix("interlude ")
        .or_else(|| remainder_lower.strip_prefix("interlude:"))
    {
        let prefix_bytes = remainder.len() - after.len();
        remainder = remainder[prefix_bytes..].trim_start().to_string();
    }

    let mut series = String::new();
    if number.is_none()
        && lower.starts_with("part ")
        && let after = &value[5..]
        && let Some((parsed, consumed)) = parse_number_token(after)
    {
        let rest = after[consumed..].trim_start();
        if rest.is_empty() || rest.starts_with(LABEL_SEPARATORS) {
            number = Some(parsed);
            series = "part".into();
            remainder = rest
                .trim_start_matches(LABEL_SEPARATORS)
                .trim_start()
                .to_string();
        }
    }
    ParsedLabel {
        number,
        series,
        key: normalize_label_text(&remainder),
        leaf,
    }
}

pub(super) fn find_series_number(value: &str) -> Option<(String, u32, usize, usize)> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_alphabetic() {
            index += 1;
            continue;
        }
        let letters_start = index;
        while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
            index += 1;
        }
        let letters = index - letters_start;
        let at_boundary = letters_start == 0 || !bytes[letters_start - 1].is_ascii_alphanumeric();
        if (1..=3).contains(&letters) && at_boundary && index < bytes.len() && bytes[index] == b'-'
        {
            let digits_start = index + 1;
            let mut digits_end = digits_start;
            while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
                digits_end += 1;
            }
            let ends_cleanly =
                digits_end == bytes.len() || !bytes[digits_end].is_ascii_alphanumeric();
            if digits_end > digits_start
                && ends_cleanly
                && let Some(number) = parse_chapter_number(&value[digits_start..digits_end])
            {
                return Some((
                    value[letters_start..index].to_ascii_lowercase(),
                    number,
                    letters_start,
                    digits_end,
                ));
            }
        }
        while index < bytes.len() && bytes[index].is_ascii_alphanumeric() {
            index += 1;
        }
    }
    None
}

fn parse_number_token(value: &str) -> Option<(u32, usize)> {
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        return parse_chapter_number(&digits).map(|number| (number, digits.len()));
    }
    let word_end = value
        .char_indices()
        .find(|(_, c)| !(c.is_alphabetic() || *c == '-'))
        .map(|(index, _)| index)
        .unwrap_or(value.len());
    let token = &value[..word_end];
    if token.is_empty() {
        return None;
    }
    if let Some(number) = parse_roman_numeral(token) {
        return Some((number, token.len()));
    }
    let lower = token.to_ascii_lowercase();
    let rest = &value[word_end..];
    if let Some(rest) = rest.strip_prefix(' ') {
        let second_end = rest
            .char_indices()
            .find(|(_, c)| !c.is_alphabetic())
            .map(|(index, _)| index)
            .unwrap_or(rest.len());
        let second = rest[..second_end].to_ascii_lowercase();
        if !second.is_empty()
            && let Some(number) = parse_number_words(&format!("{lower}-{second}"))
        {
            return Some((number, word_end + 1 + second_end));
        }
    }
    parse_number_words(&lower).map(|number| (number, token.len()))
}

pub(super) fn parse_roman_numeral(token: &str) -> Option<u32> {
    if token.is_empty() || !token.chars().all(|c| "IVXLCDM".contains(c)) {
        return None;
    }
    let value_of = |c: char| match c {
        'I' => 1,
        'V' => 5,
        'X' => 10,
        'L' => 50,
        'C' => 100,
        'D' => 500,
        _ => 1000,
    };
    let chars: Vec<char> = token.chars().collect();
    let mut total = 0i64;
    for (index, c) in chars.iter().enumerate() {
        let value = value_of(*c);
        let next = chars.get(index + 1).map(|c| value_of(*c)).unwrap_or(0);
        if value < next {
            total = total.checked_sub(value)?;
        } else {
            total = total.checked_add(value)?;
        }
    }
    let total = u32::try_from(total).ok()?;
    (total > 0 && total <= 200 && roman_numeral(total) == token).then_some(total)
}

pub(super) fn roman_numeral(mut value: u32) -> String {
    const TABLE: &[(u32, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (amount, letters) in TABLE {
        while value >= *amount {
            out.push_str(letters);
            value -= amount;
        }
    }
    out
}

fn parse_number_words(token: &str) -> Option<u32> {
    const UNITS: &[&str] = &[
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: &[(&str, u32)] = &[
        ("twenty", 20),
        ("thirty", 30),
        ("forty", 40),
        ("fifty", 50),
        ("sixty", 60),
        ("seventy", 70),
        ("eighty", 80),
        ("ninety", 90),
    ];
    if let Some(position) = UNITS.iter().position(|unit| *unit == token) {
        return Some(position as u32);
    }
    let (tens, unit) = match token.split_once('-') {
        Some((tens, unit)) => (tens, Some(unit)),
        None => (token, None),
    };
    let tens_value = TENS
        .iter()
        .find(|(word, _)| *word == tens)
        .map(|(_, value)| *value)?;
    match unit {
        None => Some(tens_value),
        Some(unit) => UNITS[1..10]
            .iter()
            .position(|word| *word == unit)
            .map(|position| tens_value + position as u32 + 1),
    }
}

pub fn label_match_score(target: &ParsedLabel, item: &ParsedLabel) -> u32 {
    let mut score = 0;
    if let (Some(target_number), Some(item_number)) = (target.number, item.number)
        && target_number == item_number
        && target.series == item.series
    {
        score += 100;
    }
    if !target.key.is_empty() && !item.key.is_empty() {
        if target.key == item.key
            || target
                .leaf
                .as_ref()
                .is_some_and(|leaf| !leaf.is_empty() && leaf == &item.key)
            || item
                .leaf
                .as_ref()
                .is_some_and(|leaf| !leaf.is_empty() && leaf == &target.key)
            || (target.key.ends_with(&format!(" {}", item.key)) && item.key.len() >= 8)
        {
            score += 80;
        } else if target.key.contains(&item.key) || item.key.contains(&target.key) {
            score += 45;
        } else {
            let target_words: std::collections::HashSet<&str> = target
                .key
                .split(' ')
                .filter(|word| word.len() > 3)
                .collect();
            let shared = item
                .key
                .split(' ')
                .filter(|word| word.len() > 3 && target_words.contains(word))
                .count() as u32;
            score += (shared * 10).min(35);
        }
    }
    score
}
