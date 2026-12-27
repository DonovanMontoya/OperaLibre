use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};

use super::recognition::{RecognizedWord, normalize_word};

const RUN: usize = 4;
const NAME_LETTERS: usize = 4;
const NAME_MENTIONS: usize = 3;

/// What a book's whole text can be recognized by in a few seconds of speech.
pub struct BookWords {
    hasher: RandomState,
    /// Four-word runs by their hash: a long book has close to a million.
    runs: HashSet<u64>,
    names: HashSet<String>,
}

impl BookWords {
    pub fn new<'a>(sections: impl IntoIterator<Item = &'a str>) -> Self {
        let mut words = Vec::new();
        let mut names = HashMap::<String, usize>::new();
        let mut ordinary = HashSet::new();
        let mut mid_sentence = false;
        // A dash joins two words only on the page.
        for word in sections
            .into_iter()
            .flat_map(str::split_whitespace)
            .flat_map(|word| word.split(['—', '–']))
        {
            let known = normalize_word(word);
            let Some(first) = word.chars().find(|ch| ch.is_alphabetic()) else {
                if !known.is_empty() {
                    words.push(known);
                }
                continue;
            };
            if first.is_lowercase() {
                ordinary.insert(known.clone());
            } else if mid_sentence
                && known.chars().count() >= NAME_LETTERS
                && word.chars().any(char::is_lowercase)
            {
                *names.entry(known.clone()).or_default() += 1;
            }
            mid_sentence = word.ends_with(char::is_alphabetic);
            words.push(known);
        }
        let hasher = RandomState::new();
        Self {
            runs: words.windows(RUN).map(|run| hasher.hash_one(run)).collect(),
            names: names
                .into_iter()
                .filter(|(name, count)| *count >= NAME_MENTIONS && !ordinary.contains(name))
                .map(|(name, _)| name)
                .collect(),
            hasher,
        }
    }

    /// Share of the four-word runs in `recognized` that the book has.
    pub fn share_of_runs(&self, recognized: &[RecognizedWord]) -> f64 {
        let words: Vec<&str> = recognized.iter().map(|word| word.text.as_str()).collect();
        let total = words.len().saturating_sub(RUN - 1);
        let found = words
            .windows(RUN)
            .filter(|run| self.runs.contains(&self.hasher.hash_one(run)))
            .count();
        found as f64 / total.max(1) as f64
    }

    /// The names of people and places in the book that `recognized` has too.
    pub fn names_in(&self, recognized: &[RecognizedWord]) -> impl Iterator<Item = &str> {
        recognized
            .iter()
            .filter_map(|word| self.names.get(&word.text).map(String::as_str))
    }
}
