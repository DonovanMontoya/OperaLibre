use crate::models::{Book, ProfileStats};
use std::collections::{BTreeMap, HashMap, HashSet};

pub struct Achievement<'a> {
    pub title: &'static str,
    pub category: &'static str,
    pub description: String,
    pub current: f64,
    pub target: u32,
    pub unit: &'static str,
    pub evidence: Option<&'a Book>,
}
impl Achievement<'_> {
    pub fn earned(&self) -> bool {
        self.current >= f64::from(self.target)
    }
}

#[derive(Default)]
struct Groups<'a> {
    counts: HashMap<String, (usize, usize, &'a Book)>,
}
impl<'a> Groups<'a> {
    fn add(&mut self, name: &str, book: &'a Book) {
        let name = name.trim().to_lowercase();
        if name.is_empty() {
            return;
        }
        let index = self.counts.len();
        let entry = self.counts.entry(name).or_insert((0, index, book));
        entry.0 += 1;
        entry.2 = book;
    }
    fn top(&self) -> (f64, Option<&'a Book>) {
        self.counts
            .values()
            .max_by_key(|(n, i, _)| (*n, std::cmp::Reverse(*i)))
            .map_or((0., None), |(n, _, book)| (*n as f64, Some(*book)))
    }
}

pub fn awards<'a>(books: &'a [Book], stats: &ProfileStats) -> Vec<Achievement<'a>> {
    let mut finished = 0;
    let mut longest = None;
    let mut hours = 0.;
    let mut authors = Groups::default();
    let mut narrators = Groups::default();
    let mut series = Groups::default();
    let mut genres = HashSet::new();
    for book in books.iter().filter(|b| b.is_finished()) {
        finished += 1;
        let duration = book.duration_seconds.unwrap_or_default().max(0.) / 3600.;
        if longest.is_none() || duration > hours {
            longest = Some(book);
            hours = duration;
        }
        if let Some(name) = &book.author {
            authors.add(name, book);
        }
        if let Some(name) = &book.narrator {
            narrators.add(name, book);
        }
        if let Some(name) = &book.metadata.series {
            series.add(name, book);
        }
        genres.extend(
            book.genres
                .iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty()),
        );
    }

    let mut items = Vec::with_capacity(18);
    let mut add = |title, category, description, current: f64, target, unit, evidence| {
        items.push(Achievement {
            title,
            category,
            description,
            current: current.max(0.),
            target,
            unit,
            evidence,
        })
    };
    for (target, title) in [
        (1, "The first of many"),
        (10, "Shelf made"),
        (25, "Well read"),
        (100, "Living library"),
    ] {
        let (desc, unit) = if target == 1 {
            ("Finish your first book.".into(), "book")
        } else {
            (format!("Finish {target} books."), "books")
        };
        add(
            title,
            "Milestones",
            desc,
            finished as f64,
            target,
            unit,
            None,
        );
    }
    for (target, title) in [
        (24, "A day in another world"),
        (48, "The long way home"),
        (72, "Epic endurance"),
    ] {
        add(
            title,
            "Milestones",
            format!("Finish a {target}+ hour book at any speed."),
            hours,
            target,
            "hours",
            longest,
        );
    }
    add(
        "Literary passport",
        "Exploration",
        "Finish books by 5 authors.".into(),
        authors.counts.len() as f64,
        5,
        "authors",
        None,
    );
    add(
        "Beyond your borders",
        "Exploration",
        "Finish books spanning 5 genres.".into(),
        genres.len() as f64,
        5,
        "genres",
        None,
    );
    for (title, desc, group) in [
        ("An old friend", "Finish 3 books by one author.", authors),
        (
            "A familiar voice",
            "Finish 3 books with the same narrator.",
            narrators,
        ),
        ("Deep in the saga", "Finish 3 books in one series.", series),
    ] {
        let (n, book) = group.top();
        add(title, "Exploration", desc.into(), n, 3, "books", book);
    }
    for (target, title) in [
        (7, "A week of worlds"),
        (30, "Part of the day"),
        (100, "Unbroken thread"),
    ] {
        add(
            title,
            "Rituals",
            format!("Listen on {target} consecutive days."),
            stats.longest_streak_days as f64,
            target,
            "days",
            None,
        );
    }
    for (target, title) in [
        (24, "Time well spent"),
        (100, "Centurion"),
        (500, "A life in stories"),
    ] {
        add(
            title,
            "Rituals",
            format!("Log {target} hours of measured listening."),
            stats.total_hours_read,
            target,
            "hours",
            None,
        );
    }
    items.sort_by_key(|item| !item.earned());
    items
}

fn fraction(status: &str, percent: Option<f64>) -> f64 {
    match status {
        "finished" => 1.,
        "inProgress" => (percent.unwrap_or_default() / 100.).clamp(0., 0.999),
        _ => 0.,
    }
}

pub struct Standing<'a> {
    pub book: &'a Book,
    pub detail: String,
    leading: bool,
    key: String,
}

pub fn standings<'a>(books: &'a [Book], viewer: &str, sharing: bool) -> Vec<Standing<'a>> {
    let mut result = Vec::new();
    if !sharing {
        return result;
    }
    let mut series: BTreeMap<String, Vec<&Book>> = BTreeMap::new();
    for book in books {
        if let Some(name) = book
            .metadata
            .series
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            series.entry(name.to_lowercase()).or_default().push(book);
        }
        let mine = book
            .progress
            .as_ref()
            .map_or(0., |p| fraction(&p.status, p.percent_complete));
        if mine <= 0. {
            continue;
        }
        for peer in &book.shared_progress {
            let theirs = fraction(&peer.status, peer.percent_complete);
            if peer.user_id == viewer || theirs <= 0. || mine == theirs {
                continue;
            }
            let leading = mine > theirs;
            let position = if leading { "Ahead of" } else { "Behind" };
            result.push(Standing {
                book,
                leading,
                key: format!("book-{}-{}", book.id, peer.user_id),
                detail: format!("{position} {} in {}", peer.username, book.title),
            });
        }
    }
    for (series_key, volumes) in series {
        let mine = volumes.iter().filter(|b| b.is_finished()).count();
        if volumes.len() < 2 || mine == 0 {
            continue;
        }
        let mut others = HashMap::new();
        for peer in volumes.iter().flat_map(|b| &b.shared_progress) {
            if peer.user_id == viewer || peer.status == "notStarted" {
                continue;
            }
            others
                .entry(&peer.user_id)
                .or_insert((&peer.username, 0usize))
                .1 += usize::from(peer.status == "finished");
        }
        let book = volumes[0];
        let name = book.metadata.series.as_deref().unwrap_or_default();
        for (id, (user, count)) in others {
            if mine == count {
                continue;
            }
            result.push(Standing {
                book,
                leading: mine > count,
                key: format!("series-{series_key}-{id}"),
                detail: format!("{name} · {mine} finished by you, {count} by {user}"),
            });
        }
    }
    result.sort_by(|a, b| b.leading.cmp(&a.leading).then_with(|| a.key.cmp(&b.key)));
    result.truncate(6);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn books() -> Vec<Book> {
        ["Jane"," JANE ","jane"].into_iter().enumerate().map(|(i,name)|serde_json::from_value(json!({
            "id":format!("{i}"),"title":"Part","author":name,"genres":["fantasy"," Fantasy ",""],"narrator":"N",
            "metadata":{"series":"S"},"durationSeconds":i*86400,"progress":{"status":"finished"},
            "sharedProgress":[{"userId":"me","username":"Me","status":"inProgress","percentComplete":10},{"userId":"b","username":"Bob","status":if i==0 {"finished"}else{"inProgress"},"percentComplete":25}]
        })).unwrap()).collect()
    }
    #[test]
    fn awards_use_finished_editions_normalized_credits_and_measured_hours() {
        let books = books();
        let stats = ProfileStats {
            total_hours_read: 99.99,
            longest_streak_days: 7,
            ..Default::default()
        };
        let list = awards(&books, &stats);
        assert_eq!(list.len(), 18);
        let item = |title: &str| list.iter().find(|x| x.title == title).unwrap();
        assert_eq!(item("Beyond your borders").current, 1.);
        assert!(item("An old friend").earned());
        assert!(item("Deep in the saga").earned());
        assert_eq!(item("The long way home").evidence.unwrap().id, "2");
        assert!(item("The long way home").earned());
        assert!(item("A week of worlds").earned());
        assert!(!item("Centurion").earned());
    }
    #[test]
    fn standings_respect_sharing_and_exclude_ties_and_self() {
        let books = books();
        assert!(standings(&books, "me", false).is_empty());
        let rows = standings(&books, "me", true);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.detail.contains("Bob")));
        assert!(rows[2].detail.contains("3 finished by you"));
    }
}
