//! The seasons of a series, in the order AniList's relations give them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::names::{SPELLED, words};
use super::{Catalogue, Client, Media};
use crate::pattern::patterns;
use crate::release::Format;

patterns! {
    MARKER: Full = r"season|part|cour|stage|the|\d+(?:st|nd|rd|th)?|[ivx]+";
}

pub type Entry = Rc<Media>;

const MAIN_FORMATS: &[Format] = &[Format::Tv, Format::Ona];
pub const SEASON_FORMATS: &[Format] = &[Format::Tv, Format::Ona, Format::TvShort];
/// Shorter than this is a short, not a main season.
const MIN_DURATION: u32 = 21;
const DEFAULT_SEASON_LENGTH: u32 = 12;

#[derive(Clone, Copy)]
pub enum Relation {
    Prequel,
    Sequel,
}

impl Media {
    pub(super) fn is(&self, formats: &[Format]) -> bool {
        self.format.is_some_and(|own| formats.contains(&own))
    }

    pub(super) fn is_season(&self) -> bool {
        self.is(SEASON_FORMATS)
    }

    fn is_series_start(&self) -> bool {
        self.is(MAIN_FORMATS)
            && self
                .duration
                .map_or(self.releasing, |minutes| minutes > MIN_DURATION)
    }

    /// The formats that count as seasons next to this one: shorts only in a series made of shorts.
    pub(super) fn season_formats(&self) -> &'static [Format] {
        if self.is_series_start() {
            MAIN_FORMATS
        } else {
            SEASON_FORMATS
        }
    }
}

/// Entries by ID: the search results, and what the catalogue adds for the relations they lack.
pub struct Graph<'r, C: Catalogue> {
    client: &'r Client<'r, C>,
    entries: RefCell<HashMap<u32, Entry>>,
}

impl<'r, C: Catalogue> Graph<'r, C> {
    pub fn new<'e>(
        client: &'r Client<'r, C>,
        entries: impl IntoIterator<Item = &'e Entry>,
    ) -> Self {
        let entries = entries
            .into_iter()
            .map(|entry| (entry.id, Rc::clone(entry)))
            .collect();
        Self {
            client,
            entries: RefCell::new(entries),
        }
    }

    pub fn related(&self, media: &Media, relation: Relation) -> Result<Vec<Entry>, C::Error> {
        let ids = match relation {
            Relation::Prequel => &media.prequels,
            Relation::Sequel => &media.sequels,
        };
        let mut entries = self.entries.borrow_mut();
        let missing: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| !entries.contains_key(id))
            .collect();
        if !missing.is_empty() {
            for entry in self.client.related(&missing)? {
                entries.insert(entry.id, entry);
            }
        }
        Ok(ids
            .iter()
            .filter_map(|id| entries.get(id).cloned())
            .collect())
    }

    /// The prequels back from an entry, nearest first, up to where one has none or several.
    pub fn sole_prequels(&self, media: &Media) -> Result<Vec<Entry>, C::Error> {
        let mut seen = HashSet::from([media.id]);
        let mut found: Vec<Entry> = Vec::new();
        loop {
            let from = found.last().map_or(media, |entry| entry);
            let mut earlier = self.related(from, Relation::Prequel)?;
            earlier.retain(|entry| !seen.contains(&entry.id));
            let Ok([only]) = <[Entry; 1]>::try_from(earlier) else {
                return Ok(found);
            };
            seen.insert(only.id);
            found.push(only);
        }
    }

    /// How many main seasons lead to this one, itself included. An OVA or movie between seasons is
    /// crossed, not counted.
    pub fn depth(&self, media: &Media) -> Result<u32, C::Error> {
        let prequels = self.sole_prequels(media)?;
        let seasons = prequels.iter().filter(|entry| entry.is_season()).count();
        Ok(u32::try_from(seasons).unwrap_or(u32::MAX).saturating_add(1))
    }

    /// Whether going back from this season would leave the title's "!!" behind ("K-ON!!" before
    /// "K-ON!").
    pub fn loses_marks(&self, media: &Media, marks: &str) -> Result<bool, C::Error> {
        if marks.is_empty() || !media.has_marks(marks) {
            return Ok(false);
        }
        let prequels = self.related(media, Relation::Prequel)?;
        Ok(!prequels.is_empty() && !prequels.iter().any(|entry| entry.has_marks(marks)))
    }

    /// Walks back to the first season still named like the title; AniList may rank a later one
    /// first.
    ///
    /// A prequel with another name ("Bleach" before "Bleach: Sennen Kessen-hen") or several to
    /// choose from end the walk, and so does an entry that `stop` accepts. A movie or special in
    /// between is crossed.
    pub fn first_season(
        &self,
        entry: &Entry,
        title: &str,
        formats: &[Format],
        stop: impl Fn(&Media) -> Result<bool, C::Error>,
    ) -> Result<Entry, C::Error> {
        let (mut season, mut cursor) = (Rc::clone(entry), Rc::clone(entry));
        let mut visited = HashSet::from([entry.id]);
        while !stop(&season)? {
            let mut prequels = self.related(&cursor, Relation::Prequel)?;
            prequels.retain(|entry| !visited.contains(&entry.id));
            let (seasons, others): (Vec<Entry>, Vec<Entry>) =
                prequels.into_iter().partition(|entry| entry.is(formats));
            let named: Vec<Entry> = seasons
                .into_iter()
                .filter(|entry| entry.is_named(title))
                .collect();
            let step = if named.is_empty() { others } else { named };
            let Ok([only]) = <[Entry; 1]>::try_from(step) else {
                break;
            };
            visited.insert(only.id);
            if only.is(formats) {
                season = Rc::clone(&only);
            }
            cursor = only;
        }
        Ok(season)
    }
}

/// The sequel to follow: a real season over a movie or special that also continues the story.
///
/// Several seasons are told apart by the title; if that doesn't, the chain ends rather than guess.
fn next_sequel(sequels: Vec<Entry>, title: Option<&str>, formats: &[Format]) -> Option<Entry> {
    let (mut seasons, others): (Vec<Entry>, Vec<Entry>) =
        sequels.into_iter().partition(|entry| entry.is(formats));
    if seasons.is_empty() {
        return others.into_iter().next();
    }
    if let Some(title) = title.filter(|_| seasons.len() > 1) {
        let named = |entry: &Entry| entry.is_named(title);
        if seasons.iter().any(named) {
            seasons.retain(named);
        }
    }
    let [only] = <[Entry; 1]>::try_from(seasons).ok()?;
    Some(only)
}

/// Where the seasons of `main_series` start.
#[derive(Clone, Copy)]
pub enum Start<'s> {
    /// At the first season named like the title, not at the best result.
    Named(&'s str),
    /// At the entry that the file's season or part names.
    At(&'s Entry),
    /// At the best result.
    #[cfg(test)]
    Best,
}

/// The main seasons, following the sequels from the first main TV series or ONA of the results; a
/// sequel missing from them is fetched, or ends the chain.
///
/// Empty if there is no main series among them. Without a full-length one, a series of shorts makes
/// the chain.
pub fn main_series<C: Catalogue>(
    client: &Client<'_, C>,
    candidates: &[Entry],
    start: Start<'_>,
) -> Result<Vec<Entry>, C::Error> {
    let graph = Graph::new(client, candidates);
    let best = || {
        candidates
            .iter()
            .find(|entry| entry.is_series_start())
            .or_else(|| candidates.iter().find(|entry| entry.is_season()))
    };
    let first = match start {
        Start::At(entry) => Some(entry),
        _ => best(),
    };
    let Some(first) = first else {
        return Ok(Vec::new());
    };
    let formats = first.season_formats();
    let (first, title) = match start {
        Start::Named(title) if !title.is_empty() => (
            graph.first_season(first, title, formats, |_| Ok(false))?,
            Some(title),
        ),
        _ => (Rc::clone(first), None),
    };

    let mut visited = HashSet::from([first.id]);
    let mut cursor = Rc::clone(&first);
    let mut series = vec![first];
    loop {
        let sequels = graph.related(&cursor, Relation::Sequel)?;
        match next_sequel(sequels, title, formats) {
            Some(sequel) if visited.insert(sequel.id) => {
                if sequel.is(formats) {
                    series.push(Rc::clone(&sequel));
                }
                cursor = sequel;
            }
            _ => return Ok(series),
        }
    }
}

/// The season holding an episode numbered across all of them, and its number in that season; `None`
/// if it is past the end.
pub fn locate_episode(series: &[Entry], absolute: u32) -> Option<(&Entry, u32)> {
    let mut passed = 0;
    for (index, season) in series.iter().enumerate() {
        let length = season.count().unwrap_or(DEFAULT_SEASON_LENGTH);
        // A still-airing last season has no episode count; the episode must belong to it.
        let open_ended = season.count().is_none() && index == series.len() - 1;
        if open_ended || passed + length >= absolute {
            return Some((season, absolute.checked_sub(passed)?));
        }
        passed += length;
    }
    None
}

/// How many words the names start with in common.
fn common(names: &[&Vec<String>]) -> usize {
    let shortest = names.iter().map(|name| name.len()).min().unwrap_or(0);
    (0..shortest)
        .find(|&at| names.iter().any(|name| name[at] != names[0][at]))
        .unwrap_or(shortest)
}

fn is_ordinal(word: &str) -> bool {
    SPELLED[1..].contains(&word)
        || matches!(word, "2nd" | "3rd")
        || word
            .strip_suffix("th")
            .and_then(|number| number.parse().ok())
            .is_some_and(|number: u32| (4..=10).contains(&number))
}

/// The seasons as TV listings count them: an entry going on with the one before is the same season.
///
/// "Stardust Crusaders - Egypt-hen", "Stone Ocean Part 2" and "Steel Ball Run - 2nd & 3rd STAGE"
/// share more of their name with the entry before than the series does, or add a part ("2nd Season
/// Part 2").
pub fn listed_seasons(series: &[Entry]) -> Vec<Vec<Entry>> {
    let names: Vec<Vec<String>> = series.iter().map(|entry| words(entry.title())).collect();
    // The series' name, from the entries that start like the first one (a sequel named otherwise
    // has none of it)
    let alike: Vec<&Vec<String>> = names
        .iter()
        .filter(|name| name.first() == names[0].first())
        .collect();
    let shared = common(&alike);
    let mut seasons: Vec<Vec<Entry>> = Vec::new();
    for (index, entry) in series.iter().enumerate() {
        let same = index
            .checked_sub(1)
            .map_or(0, |before| common(&[&names[before], &names[index]]));
        let rest = &names[index][same..];
        // "act II: Second Season" is the season after "act II"
        let new_season = rest.len() > 1 && rest[1] == "season" && is_ordinal(&rest[0]);
        let named_on = names[index]
            .get(shared..same)
            .is_some_and(|words| words.iter().any(|word| !MARKER.is_match(word)));
        let adds_part = rest
            .first()
            .is_some_and(|word| word == "part" || word == "cour");
        match seasons.last_mut() {
            Some(season) if !rest.is_empty() && ((named_on && !new_season) || adds_part) => {
                season.push(Rc::clone(entry));
            }
            _ => seasons.push(vec![Rc::clone(entry)]),
        }
    }
    seasons
}
