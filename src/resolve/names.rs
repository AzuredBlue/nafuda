//! How an entry's names compare with a title.

use super::Media;
use crate::path::FileInfo;
use crate::pattern::patterns;
use crate::release::{fold_title, is_word};
use crate::similar;

patterns! {
    /// Words that say what an entry is, which a release and AniList put in different places or
    /// leave out.
    pub FORMAT_WORDS: Search = r"(?i)\b(?:(?:the\s+)?movie|gekijouban|ova|oad|oav|ona|specials?|tv)\b|\((?:19|20)\d\d\)";
    /// Words of a title that tell a show's shorts from the show.
    SHORTS_WORDS: Search = r"(?i)\b(?:omake|shorts|mini anime)\b";
    MARKS: Search = r"(?P<marks>[!?]+)\s*$";
    /// A season in an entry's name: "2nd Season", "Second Stage", "Season 2", "S2", or "II" or "2"
    /// at its end.
    SEASON: Search = concat!(
        r"(?i)\b(?:(?:(?P<ordinal>\d+)(?:st|nd|rd|th)|(?P<spelled>first|second|third|fourth|fifth|sixth|seventh|eighth|ninth|tenth))",
        r" (?:Season|Stage)|Season (?P<season>\d+)|S(?P<short>\d+))\b|\s(?:(?P<last>\d+)|(?P<roman>i|ii|iii|iv|v|vi|vii|viii|ix|x))\s*$",
    );
    PART: Search = r"(?i)\bPart (?P<part>\d+)\b";
    NUMBERS: Search = r"\d+|\b(?:ii|iii|iv|vi{0,3}|ix)\b";
    STEM: Search = r"\(?\b(?:19|20)\d\d\b\)?|\((?:TV|OVA|ONA)\)";
}

/// The score of an entry titled exactly like the search.
pub const EXACT: u8 = 3;
/// Two titles spelled at least this alike are the same one,
pub const SIMILAR: f64 = 0.85;
/// and so are two a little less alike, when the entry also names the file's season.
const SIMILAR_SEASON: f64 = 0.8;
/// A title this long may be only the start of AniList's.
const MIN_PREFIX: usize = 8;
/// An other name found by its words alone needs this many, to be no coincidence.
const MIN_WORDS_IN_OTHER_NAME: usize = 3;

pub const SPELLED: [&str; 10] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
];
const ROMAN: [&str; 10] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];

/// The words of the text in lowercase.
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !is_word(c))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// How many letters the text has.
pub fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

/// A title as compared across spellings, and the numbers that must not differ ("Movie 2" is not
/// "Movie 3").
#[derive(PartialEq)]
pub struct Key {
    text: String,
    numbers: Vec<String>,
}

pub fn key(text: &str) -> Key {
    let text = FORMAT_WORDS.replace_with(text, " ").to_lowercase();
    let numbers = NUMBERS.find_all(&text);
    Key {
        numbers: numbers
            .iter()
            .map(|found| found.text().to_owned())
            .collect(),
        text: fold_title(&text),
    }
}

/// How alike two titles are spelled, from 0 to 1; the file's may also be the start of a longer one.
pub fn similarity(wanted: &Key, name: &str) -> f64 {
    let other = key(name);
    // "Show Season 3" is no spelling of "Show"
    if wanted.text.is_empty() || other.text.is_empty() || wanted.numbers != other.numbers {
        return 0.0;
    }
    let length = wanted.text.chars().count();
    if other.text.chars().count() > length && length >= MIN_PREFIX {
        // The whole of a title is a better match than the start of one
        let start: String = other.text.chars().take(length).collect();
        return similar::ratio(&wanted.text, &start) * 0.98;
    }
    similar::ratio(&wanted.text, &other.text)
}

fn marks_of(name: &str) -> Option<String> {
    MARKS
        .find(name)
        .and_then(|found| found.get("marks").map(str::to_owned))
}

impl Media {
    /// The romaji title, or the English one when there is none.
    pub(super) fn title(&self) -> &str {
        self.titles().next().unwrap_or_default()
    }

    pub(super) fn titles(&self) -> impl Iterator<Item = &str> {
        [&self.romaji, &self.english]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .filter(|title| !title.is_empty())
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        let synonyms = self.synonyms.iter().map(String::as_str);
        self.titles()
            .chain(synonyms.filter(|name| !name.is_empty()))
    }

    /// Whether one of its names holds the title.
    pub(super) fn is_named(&self, title: &str) -> bool {
        let folded = fold_title(title);
        self.names().any(|name| fold_title(name).contains(&folded))
    }

    /// 3 for an entry titled exactly that, 2 for one with that synonym, 1 for one naming it, 0 for
    /// neither.
    pub(super) fn score(&self, title: &str) -> u8 {
        let folded = fold_title(title);
        if self.titles().any(|own| fold_title(own) == folded) {
            EXACT
        } else if self.synonyms.iter().any(|own| fold_title(own) == folded) {
            2
        } else {
            self.is_named(title).into()
        }
    }

    /// Whether one name of the entry has every word of a longer text, in any order ("Legend of
    /// Raoh: Chapter of Death").
    pub(super) fn has_words(&self, text: &str) -> bool {
        let mut wanted = words(text);
        wanted.sort_unstable();
        wanted.dedup();
        wanted.len() >= MIN_WORDS_IN_OTHER_NAME
            && self.names().any(|name| {
                let own = words(name);
                wanted.iter().all(|word| own.contains(word))
            })
    }

    /// Whether the text is a run of whole words of one name of the entry ("of the Ring" is not in
    /// "of the Rings").
    pub(super) fn has_phrase(&self, text: &str) -> bool {
        let wanted = words(text);
        self.names().any(|name| {
            wanted.is_empty()
                || words(name)
                    .windows(wanted.len())
                    .any(|own| own == wanted.as_slice())
        })
    }

    pub(super) fn has_marks(&self, marks: &str) -> bool {
        self.titles()
            .any(|title| marks_of(title).as_deref() == Some(marks))
    }

    /// Whether the entry also carries the title's "Omake Shorts", so that a show's shorts never
    /// count as the show.
    pub(super) fn has_shorts_words_of(&self, title: &str) -> bool {
        SHORTS_WORDS
            .find_all(title)
            .iter()
            .all(|word| self.has_phrase(word.text()))
    }

    /// The entry's names without that season ("Show" for "Show 2nd Season" or "Show II"), of those
    /// that name it.
    fn season_bases(&self, number: u32) -> Vec<String> {
        let mut bases = Vec::new();
        for name in self.names() {
            let mut names_it = false;
            let base = SEASON.replace(name, |found| {
                let digits = ["ordinal", "season", "short", "last"]
                    .iter()
                    .find_map(|group| found.number(group));
                let spelled = |group, list: &[&str]| {
                    let word = found.get(group)?;
                    let index = list.iter().position(|own| own.eq_ignore_ascii_case(word))?;
                    u32::try_from(index + 1).ok()
                };
                let season = digits
                    .or_else(|| spelled("spelled", &SPELLED))
                    .or_else(|| spelled("roman", &ROMAN));
                if season == Some(number) {
                    names_it = true;
                    return String::new();
                }
                found.text().to_owned()
            });
            if names_it {
                bases.push(base);
            }
        }
        bases
    }

    /// Whether the entry is named as that season of the title ("Show 2nd Season", "Show II"), not
    /// "Show Part 2".
    pub(super) fn names_season(&self, title: &str, number: u32) -> bool {
        let title = fold_title(title);
        self.season_bases(number)
            .iter()
            .any(|base| fold_title(base) == title)
    }

    /// Whether a name of the entry says "4th Season" or "Season 4".
    pub(super) fn says_season(&self, number: u32) -> bool {
        self.names().any(|name| {
            SEASON.find_all(name).iter().any(|found| {
                let ordinal = found
                    .number("ordinal")
                    .filter(|_| found.text().to_lowercase().ends_with("season"));
                ordinal.or_else(|| found.number("season")) == Some(number)
            })
        })
    }

    /// Whether the entry is named as that part of the title ("JoJo's Bizarre Adventure Part 6"), a
    /// story arc.
    pub(super) fn names_part(&self, title: &str, number: u32) -> bool {
        let title = fold_title(title);
        self.names().any(|name| {
            fold_title(name).starts_with(&title)
                && PART
                    .find_all(name)
                    .iter()
                    .any(|found| found.number("part") == Some(number))
        })
    }

    /// The title of an entry that is the file's season, spelled almost like the file's ("P-chan" is
    /// "Pii-chan").
    pub(super) fn spelled_as_season(&self, file: &FileInfo) -> Option<String> {
        let number = file.season.filter(|&season| season > 1)?;
        if file.part.is_some() || self.count().is_some_and(|count| file.episode > count) {
            return None;
        }
        let (title, query) = (key(&file.title), key(&file.query()));
        self.season_bases(number)
            .iter()
            .map(|base| crate::release::single_spaced(base))
            .map(|base| base.trim_end_matches([' ', ':', '-']).to_owned())
            .find(|base| {
                similarity(&title, base) >= SIMILAR_SEASON
                    && similarity(&query, &format!("{base} Season {number}")) > SIMILAR
            })
    }

    /// Its titles without the year and format that tell it from another entry.
    pub(super) fn stems(&self) -> Vec<String> {
        self.titles()
            .map(|title| fold_title(&STEM.replace_with(title, "")))
            .collect()
    }

    /// How many episodes it has, when AniList knows.
    pub(super) fn count(&self) -> Option<u32> {
        self.episodes.filter(|&episodes| episodes > 0)
    }
}
