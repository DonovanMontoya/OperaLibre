use super::epub::{SpineSection, TocEntry};
use super::labels::{ParsedLabel, label_match_score, normalize_label_text, parse_label};

#[derive(Debug, PartialEq)]
pub struct TrackScope {
    pub track_index: usize,
    pub section_range: std::ops::Range<usize>,
}

#[derive(Debug, PartialEq)]
pub struct ChapterScope {
    pub chapter_index: usize,
    pub chapter_end_index: usize,
    pub section_range: std::ops::Range<usize>,
}

pub const LABEL_MATCH_THRESHOLD: u32 = 70;

pub fn build_track_scopes(
    track_titles: &[String],
    toc: &[TocEntry],
    section_count: usize,
) -> Result<Vec<TrackScope>, String> {
    if toc.is_empty() {
        return Err(
            "The EPUB has no usable table of contents to match audio tracks against.".to_string(),
        );
    }
    let targets = track_titles
        .iter()
        .map(|title| parse_label(title))
        .collect::<Vec<_>>();
    let items = toc
        .iter()
        .map(|entry| parse_label(&entry.title))
        .collect::<Vec<_>>();
    let starts = anchor_pairs(&match_in_order(&targets, &items), toc);
    if starts.is_empty() {
        return Err(
            "Could not match any audio track to a chapter in the EPUB's table of contents."
                .to_string(),
        );
    }

    Ok(starts
        .iter()
        .enumerate()
        .map(|(position, (track_index, start))| TrackScope {
            track_index: *track_index,
            section_range: *start
                ..starts
                    .get(position + 1)
                    .map(|(_, next_start)| *next_start)
                    .unwrap_or(section_count),
        })
        .collect())
}

pub fn anchor_pairs(matched: &[Option<usize>], toc: &[TocEntry]) -> Vec<(usize, usize)> {
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (target_index, item) in matched.iter().enumerate() {
        let Some(item_index) = item else {
            continue;
        };
        let spine_index = toc[*item_index].spine_index;
        if pairs
            .last()
            .is_some_and(|(_, previous)| spine_index <= *previous)
        {
            continue;
        }
        pairs.push((target_index, spine_index));
    }
    pairs
}

fn is_apparatus(label: &ParsedLabel) -> bool {
    const APPARATUS: &[&str] = &[
        "cover",
        "title page",
        "title",
        "copyright",
        "copyright page",
        "dedication",
        "contents",
        "table of contents",
        "epigraph",
        "opening credits",
        "end credits",
        "credits",
        "about the author",
        "also by",
        "also by the author",
        "acknowledgments",
        "acknowledgements",
        "half title",
        "frontispiece",
        "maps",
        "map",
    ];
    label.number.is_none() && APPARATUS.contains(&label.key.as_str())
}

pub fn match_in_order(targets: &[ParsedLabel], items: &[ParsedLabel]) -> Vec<Option<usize>> {
    let matched = align_labels(targets, items, LABEL_MATCH_THRESHOLD);
    let matched_count = matched.iter().flatten().count();
    if matched_count > 0 || targets.len() < 2 {
        return matched;
    }
    let target_chapters = targets
        .iter()
        .enumerate()
        .filter(|(_, label)| !is_apparatus(label))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let item_chapters = items
        .iter()
        .enumerate()
        .filter(|(_, label)| !is_apparatus(label))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if target_chapters.len() >= 2 && target_chapters.len() == item_chapters.len() {
        let mut ordinal = vec![None; targets.len()];
        for (target_index, item_index) in target_chapters.into_iter().zip(item_chapters) {
            ordinal[target_index] = Some(item_index);
        }
        return ordinal;
    }
    matched
}

pub fn align_labels(
    targets: &[ParsedLabel],
    items: &[ParsedLabel],
    min_score: u32,
) -> Vec<Option<usize>> {
    let rows = targets.len();
    let columns = items.len();
    let mut best = vec![vec![0u32; columns + 1]; rows + 1];
    let mut choice = vec![vec![0u8; columns + 1]; rows + 1];
    for row in 1..=rows {
        for column in 1..=columns {
            let mut score = best[row - 1][column];
            let mut how = 0u8;
            if best[row][column - 1] > score {
                score = best[row][column - 1];
                how = 1;
            }
            let pair = label_match_score(&targets[row - 1], &items[column - 1]);
            if pair >= min_score && best[row - 1][column - 1] + pair > score {
                score = best[row - 1][column - 1] + pair;
                how = 2;
            }
            best[row][column] = score;
            choice[row][column] = how;
        }
    }
    let mut matched = vec![None; rows];
    let (mut row, mut column) = (rows, columns);
    while row > 0 && column > 0 {
        match choice[row][column] {
            2 => {
                matched[row - 1] = Some(column - 1);
                row -= 1;
                column -= 1;
            }
            1 => column -= 1,
            _ => row -= 1,
        }
    }
    matched
}

#[cfg(test)]
pub fn build_chapter_scopes(
    chapter_titles: &[String],
    toc: &[TocEntry],
    section_count: usize,
) -> Result<Vec<ChapterScope>, String> {
    build_grouped_chapter_scopes(chapter_titles, toc, section_count, None)
}

pub fn build_chapter_scopes_with_sections(
    chapter_titles: &[String],
    toc: &[TocEntry],
    sections: &[SpineSection],
) -> Result<Vec<ChapterScope>, String> {
    build_grouped_chapter_scopes(chapter_titles, toc, sections.len(), Some(sections))
}

fn build_grouped_chapter_scopes(
    chapter_titles: &[String],
    toc: &[TocEntry],
    section_count: usize,
    sections: Option<&[SpineSection]>,
) -> Result<Vec<ChapterScope>, String> {
    let labels = chapter_titles
        .iter()
        .map(|title| parse_label(title))
        .collect::<Vec<_>>();
    let items = toc
        .iter()
        .map(|entry| parse_label(&entry.title))
        .collect::<Vec<_>>();
    let mut titles = Vec::new();
    let mut groups = Vec::new();
    let mut index = 0;
    while index < labels.len() {
        let label = &labels[index];
        let mut end = index + 1;
        if label.number.is_some()
            && label.series.is_empty()
            && label.key == "a"
            && items.iter().any(|item| {
                item.number == label.number && item.series.is_empty() && item.key.is_empty()
            })
            && !items.iter().any(|item| {
                item.number == label.number
                    && item.series.is_empty()
                    && item.key.len() == 1
                    && item.key.as_bytes()[0].is_ascii_alphabetic()
            })
        {
            while end < labels.len() && end - index < 26 {
                let next = &labels[end];
                let suffix = char::from(b'a' + (end - index) as u8).to_string();
                if next.number != label.number || !next.series.is_empty() || next.key != suffix {
                    break;
                }
                end += 1;
            }
        }
        titles.push(if end > index + 1 {
            format!("Chapter {}", label.number.unwrap())
        } else {
            chapter_titles[index].clone()
        });
        groups.push(index..end);
        index = end;
    }
    let mut scopes = build_chapter_scopes_inner(&titles, toc, section_count, sections)?;
    for scope in &mut scopes {
        let start = groups[scope.chapter_index].start;
        scope.chapter_end_index = groups[scope.chapter_end_index - 1].end;
        scope.chapter_index = start;
    }
    Ok(scopes)
}

fn build_chapter_scopes_inner(
    chapter_titles: &[String],
    toc: &[TocEntry],
    section_count: usize,
    sections: Option<&[SpineSection]>,
) -> Result<Vec<ChapterScope>, String> {
    if toc.is_empty() {
        return Err(
            "The EPUB has no usable table of contents to match audio chapters against.".to_string(),
        );
    }

    let targets = chapter_titles
        .iter()
        .map(|title| parse_label(title))
        .collect::<Vec<_>>();
    let mut ordered_toc = toc.iter().collect::<Vec<_>>();
    ordered_toc.sort_by_key(|entry| entry.spine_index);
    let items = ordered_toc
        .iter()
        .map(|entry| parse_label(&entry.title))
        .collect::<Vec<_>>();
    let mut matched = match_in_order(&targets, &items)
        .into_iter()
        .map(|index| index.map(|index| ordered_toc[index].spine_index))
        .collect::<Vec<_>>();

    if let Some(sections) = sections {
        for index in 0..matched.len() {
            if matched[index].is_some() {
                continue;
            }
            let before = matched[..index].iter().rev().find_map(|s| *s);
            let after = matched[index + 1..].iter().find_map(|s| *s);
            let (Some(before), Some(after)) = (before, after) else {
                continue;
            };
            let full = normalize_label_text(&chapter_titles[index]);
            let leaf = targets[index].leaf.as_deref().unwrap_or(&full);
            let candidates = (before + 1..after)
                .filter(|spine| {
                    let mut heading = String::new();
                    for paragraph in sections[*spine].text.split("\n\n").take(3) {
                        if paragraph.split_whitespace().count() > 16 {
                            break;
                        }
                        if !heading.is_empty() {
                            heading.push(' ');
                        }
                        heading.push_str(paragraph);
                        let normalized = normalize_label_text(&heading);
                        if !normalized.is_empty() && (normalized == full || normalized == leaf) {
                            return true;
                        }
                    }
                    false
                })
                .collect::<Vec<_>>();
            if let [spine] = candidates.as_slice() {
                matched[index] = Some(*spine);
            }
        }
    }

    if let Some(sections) = sections {
        let known = matched
            .iter()
            .enumerate()
            .filter_map(|(index, spine)| spine.map(|spine| (index, spine)))
            .collect::<Vec<_>>();
        for pair in known.windows(2) {
            let (before_chapter, before_spine) = pair[0];
            let (after_chapter, after_spine) = pair[1];
            if after_chapter <= before_chapter + 1 || after_spine <= before_spine + 1 {
                continue;
            }
            let missing = (before_chapter + 1..after_chapter).collect::<Vec<_>>();
            if !missing.iter().all(|index| {
                parse_label(&chapter_titles[*index])
                    .key
                    .split(' ')
                    .any(|word| {
                        matches!(
                            word,
                            "map" | "sketchbook" | "folio" | "glyphs" | "illustration" | "notebook"
                        )
                    })
            }) {
                continue;
            }
            let image_sections = (before_spine + 1..after_spine)
                .filter(|index| {
                    sections
                        .get(*index)
                        .is_some_and(|section| section.text.trim().is_empty())
                })
                .collect::<Vec<_>>();
            let trailing = image_sections
                .iter()
                .copied()
                .filter(|index| sections[*index].href == sections[before_spine].href)
                .collect::<Vec<_>>();
            let mut pictures = if trailing.len() == missing.len() {
                trailing
            } else {
                image_sections
            };
            if pictures.len() != missing.len() {
                pictures.dedup_by(|right, left| sections[*right].href == sections[*left].href);
            }
            if pictures.len() == missing.len() {
                for (chapter, spine) in missing.into_iter().zip(pictures) {
                    matched[chapter] = Some(spine);
                }
            }
        }
    }

    let matched_indices = matched
        .iter()
        .enumerate()
        .filter_map(|(index, spine)| spine.map(|spine| (index, spine)))
        .collect::<Vec<_>>();
    if matched_indices.len() < 2 {
        return Err("Fewer than two embedded audio chapters matched the EPUB.".to_string());
    }
    if matched_indices
        .windows(2)
        .any(|pair| pair[0].1 >= pair[1].1)
    {
        return Err(
            "Embedded chapters share or reverse EPUB documents; use whole-track alignment."
                .to_string(),
        );
    }

    let first = matched_indices.first().expect("checked above").0;
    let last = matched_indices.last().expect("checked above").0;
    if sections.is_none()
        && let Some((index, _)) = matched.iter().enumerate().find(|(index, spine)| {
            *index > first
                && *index < last
                && spine.is_none()
                && !(targets[*index].number.is_none()
                    && matches!(
                        targets[*index].key.as_str(),
                        "acknowledgments"
                            | "acknowledgements"
                            | "about the author"
                            | "credits"
                            | "opening credits"
                            | "closing credits"
                            | "end credits"
                    ))
        })
    {
        return Err(format!(
            "Embedded audio chapter `{}` could not be matched between two matched chapters.",
            chapter_titles[index]
        ));
    }

    let last_spine = matched_indices.last().expect("checked above").1;
    let trailing_end = toc
        .iter()
        .map(|entry| entry.spine_index)
        .filter(|spine_index| *spine_index > last_spine)
        .min()
        .unwrap_or(section_count)
        .min(section_count);

    Ok(matched_indices
        .iter()
        .enumerate()
        .map(|(position, (chapter_index, start))| {
            let next_start = matched_indices
                .get(position + 1)
                .map(|(_, next_start)| *next_start)
                .unwrap_or(trailing_end);
            let end = toc
                .iter()
                .filter(|entry| {
                    let label = parse_label(&entry.title);
                    entry.spine_index > *start
                        && entry.spine_index < next_start
                        && label.number.is_none()
                        && matches!(
                            label.key.as_str(),
                            "acknowledgments"
                                | "acknowledgements"
                                | "about the author"
                                | "copyright"
                                | "copyright page"
                                | "table of contents"
                                | "contents"
                        )
                })
                .map(|entry| entry.spine_index)
                .min()
                .unwrap_or(next_start);
            ChapterScope {
                chapter_index: *chapter_index,
                chapter_end_index: matched_indices
                    .get(position + 1)
                    .map(|(next, _)| *next)
                    .filter(|next| {
                        sections.is_some()
                            && (*chapter_index + 1..*next).any(|i| !is_apparatus(&targets[i]))
                    })
                    .unwrap_or(*chapter_index + 1),
                section_range: *start..end,
            }
        })
        .collect())
}
