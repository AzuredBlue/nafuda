//! Finds the AniList entry for a parsed file, including absolute episode numbers across seasons.

mod names;
mod series;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use self::names::{EXACT, Key, SIMILAR, key, letters, similarity, words};
use self::series::{
    Entry, Graph, Relation, SEASON_FORMATS, Start, listed_seasons, locate_episode, main_series,
};
use crate::path::FileInfo;
use crate::pattern::patterns as define;
use crate::release::Format;

mod own {
    super::define! {
        pub TIMES: Search = r"(?i)\bx(?=\d\b)";
        pub HONORIFIC: Search = r"(?i)\b(?P<name>\w{3,}?)(?P<honorific>san|kun|chan|sama)\b";
        pub MOVIE_NUMBER: Search = r"(?i)\bMovie\s+\d+\b";
        pub EPISODE_NAME: Search = r"(?i)(?<![\d.])episode\s*(?P<n>\d+)(?![\d.])";
        /// "JoJos", which AniList writes "JoJo's".
        pub POSSESSIVE: Full = r"[^\W\d_]{3,}s";
    }
}
use own::{EPISODE_NAME, HONORIFIC, MOVIE_NUMBER, POSSESSIVE, TIMES};

#[cfg(test)]
pub(crate) fn patterns() -> Vec<&'static crate::pattern::Pattern> {
    [own::patterns(), names::patterns(), series::patterns()].concat()
}

/// AniList writes "Durarara!!" sequels with it, which a search for "X2" doesn't find.
const TIMES_SIGN: &str = "×";
const DEFAULT_FORMATS: &[Format] = &[
    Format::Tv,
    Format::TvShort,
    Format::Movie,
    Format::Special,
    Format::Ova,
    Format::Ona,
];
const TV_FORMATS: &[Format] = &[Format::Tv, Format::TvShort];
const SINGLE_FORMATS: &[Format] = &[Format::Ova, Format::Special, Format::Movie];
/// AniList files the same kind of extra under any of them.
const EXTRA_FORMATS: &[Format] = &[Format::Ova, Format::Special, Format::Ona];
/// A search shortened to find an entry keeps at least this many letters,
const MIN_LETTERS: usize = 6;
/// and drops at most this many words.
const MAX_DROPPED_WORDS: usize = 3;
/// A title without its first words is searched only when it keeps this many letters
const MIN_TAIL_LETTERS: usize = 10;
/// and this many words.
const MIN_SUBTITLE_WORDS: usize = 3;
/// An episode of a season folder with this number is counted from the show's first.
const LONGER_THAN_A_SEASON: u32 = 100;

/// An AniList entry, with what tells it from others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Media {
    pub id: u32,
    pub romaji: Option<String>,
    pub english: Option<String>,
    pub synonyms: Vec<String>,
    pub format: Option<Format>,
    /// `None` while AniList doesn't know.
    pub episodes: Option<u32>,
    /// Minutes per episode.
    pub duration: Option<u32>,
    /// Whether its status is `RELEASING`.
    pub releasing: bool,
    /// The year it began.
    pub year: Option<u32>,
    /// Whether the user is watching or rewatching it. A title without a season is then taken for
    /// this entry rather than for the first season.
    pub watching: bool,
    /// The IDs of its `PREQUEL` relations.
    pub prequels: Vec<u32>,
    /// The IDs of its `SEQUEL` relations.
    pub sequels: Vec<u32>,
}

/// What a search finds, best matches first.
#[derive(Clone, Debug, Default)]
pub struct SearchResults {
    /// Entries on the user's list, which go before the others; empty without a user.
    pub listed: Vec<Media>,
    pub all: Vec<Media>,
}

/// Access to AniList, or to a copy of it. Each search and entry is asked for once per [`resolve`].
pub trait Catalogue {
    type Error;

    /// Searches entries of the formats by title. With a year, leaves out those that began before it.
    ///
    /// # Errors
    ///
    /// Any error ends [`resolve`]. Finding nothing is no error.
    fn search(
        &self,
        title: &str,
        year: Option<u32>,
        formats: &[Format],
    ) -> Result<SearchResults, Self::Error>;

    /// Runs several searches, which one request can carry; the results are in the same order.
    ///
    /// # Errors
    ///
    /// As for `search`.
    fn search_all(
        &self,
        titles: &[&str],
        year: Option<u32>,
        formats: &[Format],
    ) -> Result<Vec<SearchResults>, Self::Error> {
        titles
            .iter()
            .map(|title| self.search(title, year, formats))
            .collect()
    }

    /// Entries by ID, for the prequels and sequels a search didn't return. Without them a series
    /// ends where the search results do.
    ///
    /// # Errors
    ///
    /// Any error ends [`resolve`], so leave out entries that merely can't be found.
    fn related(&self, ids: &[u32]) -> Result<Vec<Media>, Self::Error> {
        let _ = ids;
        Ok(Vec::new())
    }
}

/// The entry a file belongs to, and the episode's number in that entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub media: Media,
    pub episode: u32,
}

/// Why no entry was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved<E> {
    /// No entry matches the title.
    NotFound,
    /// Entries match the title, but none has such an episode.
    NoSuchEpisode,
    /// The catalogue failed.
    Catalogue(E),
}

impl<E: fmt::Display> fmt::Display for Unresolved<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("no entry matches the title"),
            Self::NoSuchEpisode => f.write_str("no entry with the title has that episode"),
            Self::Catalogue(error) => error.fmt(f),
        }
    }
}

impl<E: std::error::Error> std::error::Error for Unresolved<E> {}

impl<E> From<E> for Unresolved<E> {
    fn from(error: E) -> Self {
        Self::Catalogue(error)
    }
}

/// Finds a file's entry, preferring those on the user's list.
///
/// # Errors
///
/// When no entry fits, or the catalogue fails.
pub fn resolve<C: Catalogue>(
    catalogue: &C,
    file: &FileInfo,
) -> Result<Resolved, Unresolved<C::Error>> {
    let hit = Client::new(catalogue).resolve(file)?;
    Ok(Resolved {
        media: Rc::unwrap_or_clone(hit.entry),
        episode: hit.episode,
    })
}

struct Hit {
    entry: Entry,
    episode: u32,
}

type Outcome<E> = Result<Hit, Unresolved<E>>;
type Maybe<E> = Result<Option<Hit>, E>;

fn hit(entry: &Entry, episode: u32) -> Option<Hit> {
    Some(Hit {
        entry: Rc::clone(entry),
        episode,
    })
}

/// The hit if there is one; only the catalogue's own failures stay errors.
fn found<E>(outcome: Outcome<E>) -> Maybe<E> {
    match outcome {
        Ok(hit) => Ok(Some(hit)),
        Err(Unresolved::Catalogue(error)) => Err(error),
        Err(_) => Ok(None),
    }
}

/// Tries each step in turn, and returns from the function with the first hit.
macro_rules! first_hit {
    ($($step:expr),* $(,)?) => {
        $(if let Some(hit) = $step {
            return Ok(hit);
        })*
    };
}

/// The entries of a search, by where they came from.
#[derive(Default)]
struct Pools {
    listed: Vec<Entry>,
    all: Vec<Entry>,
}

type Query = (String, Option<u32>, Vec<Format>);

/// The catalogue, asked for each thing once.
struct Client<'c, C: Catalogue> {
    catalogue: &'c C,
    searches: RefCell<HashMap<Query, Rc<Pools>>>,
    entries: RefCell<HashMap<u32, Entry>>,
}

fn formats_of(file: &FileInfo) -> Vec<Format> {
    match file.format {
        Some(Format::Tv) => TV_FORMATS.to_vec(),
        Some(format) => vec![format],
        None => DEFAULT_FORMATS.to_vec(),
    }
}

/// The formats to search for an OVA or a special: AniList files the same kind of extra under any of
/// them.
fn wider(formats: &[Format], file: &FileInfo) -> Vec<Format> {
    let mut formats = formats.to_vec();
    if matches!(file.format, Some(Format::Ova | Format::Special)) {
        let more = EXTRA_FORMATS.iter().filter(|own| !formats.contains(own));
        formats.extend(more.copied().collect::<Vec<_>>());
    }
    formats
}

/// Whether the file names a season; season 0 holds the specials of all.
fn names_season(file: &FileInfo) -> bool {
    file.season.unwrap_or(0) > 0
}

fn later_season(file: &FileInfo) -> bool {
    file.season.unwrap_or(0) > 1
}

fn without_season(file: &FileInfo) -> FileInfo {
    FileInfo {
        season: None,
        part: None,
        folder_season: false,
        ..file.clone()
    }
}

fn titled(file: &FileInfo, title: impl Into<String>) -> FileInfo {
    FileInfo {
        title: title.into(),
        ..file.clone()
    }
}

/// The entry moved to the front, before the others.
fn put_first(entry: &Entry, pool: &[Entry]) -> Vec<Entry> {
    let others = pool.iter().filter(|own| own.id != entry.id);
    std::iter::once(entry).chain(others).cloned().collect()
}

/// The first entry with the highest score for the title.
fn best_named<'p>(pool: &'p [Entry], title: &str) -> Option<(&'p Entry, u8)> {
    pool.iter()
        .map(|entry| (entry, entry.score(title)))
        .reduce(|best, next| if next.1 > best.1 { next } else { best })
}

/// The results to read: the user's list, unless AniList's own results name the title better.
///
/// The list is searched with the same fuzzy match, so a title it doesn't hold can still return
/// another show ("K ON" -> "NHK ni Youkoso!"). The entry named best goes first (an exact title,
/// then an exact synonym such as "Dr.STONE Season 3" for "Dr. STONE: NEW WORLD"), and among equals
/// the one ending in the file's "!!" ("K-ON!!" is not "K-ON!"). For a file that names no format, a
/// TV series naming it goes before a one-off ("Natsume's Book of Friends" is also a crossover ONA's
/// synonym).
fn choose(listed: &[Entry], all: &[Entry], title: &str, series: bool, marks: &str) -> Vec<Entry> {
    let score = |pool| best_named(pool, title).map(|(_, score)| score);
    let pool = if listed.is_empty() || score(all) > score(listed) {
        all
    } else {
        listed
    };
    let Some((mut best, score)) = best_named(pool, title) else {
        return Vec::new();
    };
    if !marks.is_empty() && !best.has_marks(marks) {
        let same = |entry: &&Entry| entry.score(title) == score && entry.has_marks(marks);
        best = pool.iter().find(same).unwrap_or(best);
    }
    if series && !best.is(TV_FORMATS) && score < EXACT {
        let ordered = put_first(best, pool);
        let tv = ordered
            .iter()
            .find(|entry| entry.is(TV_FORMATS) && entry.score(title) > 0);
        return match tv {
            Some(tv) => put_first(tv, &ordered),
            None => ordered,
        };
    }
    put_first(best, pool)
}

/// The best match; a later season goes before its specials, which "Show Season 2" also matches.
fn first_of<'p>(results: &'p [Entry], file: &FileInfo) -> Option<&'p Entry> {
    let season = || results.iter().find(|entry| entry.is_season());
    (later_season(file) && file.part.is_none() && file.format.is_none())
        .then(season)
        .flatten()
        .or(results.first())
}

/// The first word of the title that is no article.
fn first_word(title: &str) -> &str {
    let article = |word: &&str| ["the", "a", "an"].contains(&word.to_lowercase().as_str());
    title
        .split_whitespace()
        .find(|word| !article(word))
        .unwrap_or(title)
}

/// The texts without the file's own query and repeated ones.
fn distinct(texts: Vec<String>, file: &FileInfo) -> Vec<String> {
    let query = file.query();
    let mut kept: Vec<String> = Vec::new();
    for text in texts {
        if text != query && !kept.contains(&text) {
            kept.push(text);
        }
    }
    kept
}

/// Other searches for a title AniList doesn't find as written.
///
/// AniList's search needs every word, so a season or part tacked on ("... BLOOM Season 3", "...
/// Season 1 Part 1") or an English subtitle it lacks ("Grimgar Ashes and Illusions") finds nothing.
fn alternatives(file: &FileInfo) -> Vec<String> {
    let title = &file.title;
    let season = file.season.filter(|&season| season > 1);
    let mut texts = Vec::new();
    if let Some(part) = file.part {
        texts.push(match season {
            Some(season) => format!("{title} Season {season}"),
            None => title.clone(),
        });
        if part > 1 {
            texts.push(format!("{title} Part {part}"));
        }
    }
    texts.push(title.clone());
    if let Some(season) = season {
        let variant = match season {
            2 => Some(("II", "nd")),
            3 => Some(("III", "rd")),
            4 => Some(("IV", "th")),
            _ => None,
        };
        if let Some((roman, suffix)) = variant {
            texts.push(format!("{title} {roman}"));
            texts.push(format!("{title} {season}{suffix} Season"));
        }
        if file.part.is_none() {
            texts.push(format!("{title} S{season}"));
        }
    }
    // AniList spells "Isekai Ojisan" as "Isekai Oji-san"
    texts.push(HONORIFIC.replace(title, |found| {
        let word = |group| found.get(group).unwrap_or_default();
        format!("{} {}", word("name"), word("honorific"))
    }));
    // and "Durarara X2 Ketsu" with a times sign
    texts.push(TIMES.replace_with(title, TIMES_SIGN));
    if let Some(alt) = &file.alt_title {
        if alt.contains(' ') {
            texts.push(alt.clone());
        }
    }
    texts.extend(file.folder_title.clone());
    // "Nekomonogatari (Shiro)": AniList may not name the bracketed word
    if let (Some(alt), None) = (&file.alt_title, file.format) {
        texts.extend(title.strip_suffix(&format!(" {alt}")).map(str::to_owned));
    }
    if file.format.is_some() {
        // "Show Specials" is "Show. Special: Subtitle" on AniList
        let plain = names::FORMAT_WORDS.replace_with(title, " ");
        texts.push(crate::release::single_spaced(&plain));
    }
    distinct(texts, file)
}

/// The title without its last or first words, searched when nothing is spelled like the whole of it.
fn shortened(file: &FileInfo) -> Vec<String> {
    let words: Vec<&str> = file.title.split_whitespace().collect();
    let mut texts = Vec::new();
    // A shortened search finds the show's first entry or one of its extras, so it is no guess for a
    // file that says which, nor for one without a number, a film or a one-off whose last words are
    // all that tell it from the others
    let named_film = file.format.is_some()
        || file.unused_season
        || file.unnumbered
        || MOVIE_NUMBER.is_match(&file.title);
    if !named_film {
        for dropped in 1..=MAX_DROPPED_WORDS.min(words.len().saturating_sub(2)) {
            let text = words[..words.len() - dropped].join(" ");
            if letters(&text) >= MIN_LETTERS {
                texts.push(text);
            }
        }
    }
    // "Gintama 3 nen Z gumi Ginpachi sensei" is only "3-nen Z-gumi Ginpachi-sensei" on AniList, and
    // "Uma Musume Pretty Derby BNW no Chikai" only "Uma Musume: BNW no Chikai"; `variants` checks
    // the first word
    for dropped in 1..=words.len().saturating_sub(MIN_SUBTITLE_WORDS) {
        let text = words[dropped..].join(" ");
        if letters(&text) >= MIN_TAIL_LETTERS {
            texts.push(text);
        }
    }
    distinct(texts, file)
}

/// How AniList writes what releases leave out: the apostrophe of "JoJo's Bizarre Adventure".
fn with_apostrophe(title: &str) -> Option<String> {
    // Only the name that opens the title: "The Apothecary Diaries" has no possessive in it
    let (first, rest) = title.split_once(' ')?;
    (!title.contains('\'') && !rest.is_empty() && POSSESSIVE.is_match(first))
        .then(|| format!("{}'s {rest}", &first[..first.len() - 1]))
}

/// Whether the file's year names `season`, which began that year, and not the earlier `first`
/// season.
///
/// Only for a file that doesn't name a season and whose episode fits the season, so a year that
/// merely repeats the show's first year, or an absolute number, finds the first season as before.
fn pinned_by_year(season: &Media, first: &Media, file: &FileInfo) -> bool {
    file.year.is_some_and(|year| {
        season.id != first.id
            && season.year == Some(year)
            && first.year.is_some_and(|first| first < year)
            && season.count().is_none_or(|count| file.episode <= count)
    })
}

fn has_episode(media: &Media, episode: u32) -> bool {
    media.count().is_some_and(|count| count >= episode)
}

/// An entry with the same name and format that is long enough ("Show (2006)" has 14 episodes, "Show
/// (2009)" 28), or the series named like a one-off the search ranks first ("Show", a special,
/// before "Show (TV)").
fn longer_match(results: &[Entry], first: &Entry, file: &FileInfo) -> Option<Entry> {
    // Two arcs can share an exact season alias ("Link Click Season 3"), but only one has episode 12
    let query = file.query();
    if later_season(file)
        && file.part.is_none()
        && file.format.is_none()
        && first.score(&query) == 2
    {
        let mut matches = results.iter().filter(|entry| {
            entry.format == first.format
                && has_episode(entry, file.episode)
                && entry.score(&query) >= 2
        });
        if let (Some(only), None) = (matches.next(), matches.next()) {
            return Some(Rc::clone(only));
        }
    }
    let one_off = !first.is_season() || first.count() == Some(1);
    let stems = first.stems();
    results
        .iter()
        .find(|entry| {
            entry.id != first.id
                && (entry.format == first.format || (one_off && entry.is_season()))
                && entry.stems().iter().any(|stem| stems.contains(stem))
                && has_episode(entry, file.episode)
        })
        .cloned()
}

/// The one-episode OVA or special that AniList names after the number ("... Episode 13") of a file
/// past the series.
fn numbered_extra(results: &[Entry], file: &FileInfo) -> Option<Hit> {
    let named = |name: &str| {
        EPISODE_NAME
            .find_all(name)
            .iter()
            .any(|found| found.number("n") == Some(file.episode))
    };
    let entry = results.iter().find(|entry| {
        entry.is(SINGLE_FORMATS) && entry.count() == Some(1) && entry.names().any(named)
    })?;
    hit(entry, 1)
}

/// Whether "Side Story - Part 2" is the second episode of a short OVA or film, which AniList does
/// not split.
fn part_as_episode(first: &Media, file: &FileInfo) -> Option<u32> {
    let part = file.part?;
    (file.episode == 1
        && !names_season(file)
        && !first.is_season()
        && has_episode(first, part)
        && !first.has_phrase(&format!("Part {part}")))
    .then_some(part)
}

/// The entry AniList names as a season where the file says "Part 2", alone or in a folder of that
/// season, when no entry is called that part.
fn part_called_season<'e>(
    entries: impl Iterator<Item = &'e Entry> + Clone,
    file: &FileInfo,
) -> Option<Hit> {
    let part = file.part.filter(|&part| part > 1)?;
    let of_the_folder = file.folder_season && file.season == Some(part);
    if file.format.is_some() || !(file.season.is_none() || of_the_folder) {
        return None;
    }
    if entries.clone().any(|own| own.names_part(&file.title, part)) {
        return None;
    }
    let named = |own: &&Entry| own.is_season() && own.names_season(&file.title, part);
    let season = entries.into_iter().find(named)?;
    let fits = season.count().is_none_or(|count| file.episode <= count);
    fits.then(|| hit(season, file.episode)).flatten()
}

fn is_subtitle(text: &str) -> bool {
    text.contains(' ') || text.chars().count() >= MIN_LETTERS
}

/// An entry titled "Title (Other)" after the file's own name and bracketed one goes first
/// ("Nekomonogatari (Black)").
fn with_alt_title(results: Vec<Entry>, file: &FileInfo) -> Vec<Entry> {
    let Some(alt) = &file.alt_title else {
        return results;
    };
    let whole = format!("{} {alt}", file.title);
    let named = results
        .iter()
        .find(|entry| entry.score(&whole) == EXACT)
        .or_else(|| {
            // "Show Movie 01 - Subtitle", "Show OVA - Subtitle": the film or OVA that carries the
            // subtitle
            // "Reboot - The Lost Tower" is "Show Reboot the Movie: The Lost Tower" on AniList
            let phrase = || results.iter().find(|entry| entry.has_phrase(alt));
            let spread = || results.iter().find(|entry| entry.has_words(alt));
            (file.format.is_some() && is_subtitle(alt))
                .then(|| phrase().or_else(spread))
                .flatten()
        });
    named.map_or_else(|| results.clone(), |entry| put_first(entry, &results))
}

/// The film or OVA named like the show and nothing more goes first ("Show the Movie" before "Show:
/// Reboot").
fn plainly_named(results: Vec<Entry>, file: &FileInfo) -> Vec<Entry> {
    if file.format.is_none() {
        return results;
    }
    let wanted = key(&file.title);
    let plain = |entry: &&Entry| entry.names().any(|name| key(name) == wanted);
    results
        .iter()
        .find(plain)
        .map_or_else(|| results.clone(), |entry| put_first(entry, &results))
}

/// The entry named like the title that began in the file's year, when the best result began in
/// another.
///
/// "Black Rock Shooter (2010)" is the OVA of 2010, though the series of 2012 is named the same.
fn of_that_year(results: &[Entry], first: &Media, file: &FileInfo) -> Option<Entry> {
    let year = file.year?;
    if later_season(file) || file.part.is_some() || first.year == Some(year) {
        return None;
    }
    // "Show Movie 04 (2003)": a film or an OVA is dated by its own release
    let dated: Vec<&Entry> = results
        .iter()
        .filter(|entry| entry.year == Some(year))
        .collect();
    if let ([only], Some(format)) = (dated.as_slice(), file.format) {
        if SINGLE_FORMATS.contains(&format) {
            return Some(Rc::clone(only));
        }
    }
    let title = crate::release::fold_title(&file.title);
    dated
        .into_iter()
        .find(|entry| {
            entry.stems().contains(&title)
                && entry.count().is_none_or(|count| file.episode <= count)
        })
        .cloned()
}

impl<'c, C: Catalogue> Client<'c, C> {
    fn new(catalogue: &'c C) -> Self {
        Self {
            catalogue,
            searches: RefCell::default(),
            entries: RefCell::default(),
        }
    }

    /// Runs the searches not made yet, together.
    fn prefetch(
        &self,
        titles: &[&str],
        year: Option<u32>,
        formats: &[Format],
    ) -> Result<(), C::Error> {
        let query = |title: &str| (title.to_owned(), year, formats.to_vec());
        let mut wanted: Vec<&str> = Vec::new();
        for title in titles {
            if !wanted.contains(title) && !self.searches.borrow().contains_key(&query(title)) {
                wanted.push(title);
            }
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let results = self.catalogue.search_all(&wanted, year, formats)?;
        for (title, results) in wanted.into_iter().zip(results) {
            let known = |media: Media| {
                let entry = Rc::new(media);
                self.entries
                    .borrow_mut()
                    .entry(entry.id)
                    .or_insert_with(|| Rc::clone(&entry));
                entry
            };
            let pools = Pools {
                listed: results.listed.into_iter().map(known).collect(),
                all: results.all.into_iter().map(known).collect(),
            };
            self.searches
                .borrow_mut()
                .insert(query(title), Rc::new(pools));
        }
        Ok(())
    }

    fn search(
        &self,
        title: &str,
        year: Option<u32>,
        formats: &[Format],
    ) -> Result<Rc<Pools>, C::Error> {
        self.prefetch(&[title], year, formats)?;
        let query = (title.to_owned(), year, formats.to_vec());
        Ok(self
            .searches
            .borrow()
            .get(&query)
            .cloned()
            .unwrap_or_default())
    }

    /// Entries by ID, from those already seen or the catalogue.
    fn related(&self, ids: &[u32]) -> Result<Vec<Entry>, C::Error> {
        let missing: Vec<u32> = {
            let entries = self.entries.borrow();
            let unknown = ids.iter().filter(|id| !entries.contains_key(id));
            unknown.copied().collect()
        };
        if !missing.is_empty() {
            for media in self.catalogue.related(&missing)? {
                self.entries.borrow_mut().insert(media.id, Rc::new(media));
            }
        }
        let entries = self.entries.borrow();
        Ok(ids
            .iter()
            .filter_map(|id| entries.get(id).cloned())
            .collect())
    }

    fn resolve(&self, file: &FileInfo) -> Outcome<C::Error> {
        let mut file = file.clone();
        // A part past a later season is the story arc ("JoJo's Bizarre Adventure Part 7: Steel Ball
        // Run S06E05")
        if later_season(&file) && file.season < file.part {
            file.part = None;
        }
        let file = &file;
        let formats = &formats_of(file);
        first_hit!(
            self.by_absolute(file, formats)?,
            self.by_arc(file, formats)?
        );
        // "Show S2/Show - 13" counted from the first season lands in a later one; else it is the
        // folder's own number. A file without a title ("Show Part 2/E12 - Welcome") is numbered
        // within its folder.
        if !file.untitled {
            first_hit!(self.absolute_from_base(file)?);
        }
        self.resolve_title(file, formats)
    }

    /// Places the number across all seasons that the name gives beside the episode's own ("S02E12
    /// (063)").
    fn by_absolute(&self, file: &FileInfo, formats: &[Format]) -> Maybe<C::Error> {
        let Some(absolute) = file.absolute.filter(|&absolute| absolute != file.episode) else {
            return Ok(None);
        };
        let found = self.search(&file.title, file.year, formats)?;
        let mut pools = vec![choose(&found.listed, &found.all, &file.title, false, "")];
        if !found.listed.is_empty() {
            pools.push(found.all.clone());
        }
        for pool in &pools {
            let series = main_series(self, pool, Start::Named(&file.title))?;
            if let Some((season, episode)) = locate_episode(&series, absolute) {
                return Ok(hit(season, episode));
            }
        }
        Ok(None)
    }

    /// Resolves "Show Arc" for a file in "Season 2 - Arc/", whose numbering goes on into the arc's
    /// later entries.
    ///
    /// The season of the folder is dropped, and an entry that doesn't name the arc is no answer.
    fn by_arc(&self, file: &FileInfo, formats: &[Format]) -> Maybe<C::Error> {
        let Some(arc) = &file.arc else {
            return Ok(None);
        };
        let arced = FileInfo {
            title: format!("{} {arc}", file.title),
            season: None,
            part: None,
            arc: None,
            ..file.clone()
        };
        let hit = found(self.resolve_title(&arced, formats))?;
        Ok(hit.filter(|hit| hit.entry.is_named(arc)))
    }

    /// Counts from the first season when a folder's season doesn't fit the episode ("Show S3/Show -
    /// 38").
    ///
    /// An episode that fits the first season could belong to any season, so only a remapped one is
    /// taken.
    fn absolute_from_base(&self, file: &FileInfo) -> Maybe<C::Error> {
        if !file.folder_season || file.query() == file.title || file.format.is_some() {
            return Ok(None);
        }
        let hit = found(self.resolve(&without_season(file)))?;
        Ok(hit.filter(|hit| hit.episode != file.episode))
    }

    /// The whole show, for a season folder AniList has no entry for ("Rurouni Kenshin S02/" holds
    /// all 94 episodes).
    fn without_folder_season(&self, file: &FileInfo) -> Maybe<C::Error> {
        if !file.folder_season {
            return Ok(None);
        }
        found(self.resolve(&without_season(file)))
    }

    /// Searches again without the year, which a folder gives for one cour ("Bleach (Cour 3)
    /// (2023)/Bleach - 38").
    fn without_year(&self, file: &FileInfo) -> Maybe<C::Error> {
        if file.year.is_none() {
            return Ok(None);
        }
        found(self.resolve(&FileInfo {
            year: None,
            ..file.clone()
        }))
    }

    /// Finds "Mob Psycho 100" for a title read as "Mob Psycho" episode 100; only an entry naming the
    /// number counts.
    fn number_in_title(&self, file: &FileInfo) -> Maybe<C::Error> {
        if file.season.is_some() || file.part.is_some() {
            return Ok(None);
        }
        let number = file.episode.to_string();
        let query = format!("{} {number}", file.title);
        let pools = self.search(&query, file.year, &formats_of(file))?;
        let named = |entry: &&Entry| entry.titles().any(|title| words(title).contains(&number));
        let entry = pools.listed.iter().chain(&pools.all).find(named);
        Ok(entry.and_then(|entry| hit(entry, 1)))
    }

    /// Finds "Title Season N" by counting sequels, for seasons AniList names differently ("Clannad:
    /// After Story"). `found` says a search for the season has found something else already.
    fn nth_season(&self, file: &FileInfo, formats: &[Format], found: bool) -> Maybe<C::Error> {
        let Some(number) = file.season.filter(|&n| n > 1 && file.part.is_none()) else {
            return Ok(None);
        };
        let index = number as usize - 1;
        let pools = self.search(&file.title, file.year, formats)?;
        for pool in [&pools.listed, &pools.all] {
            // A title that is the exact name of a later season ("Show Arc" S03) needs no counting,
            // but one the search found numbers its own seasons ("Bleach: Thousand-Year Blood War"
            // S02)
            let graph = Graph::new(self, pool);
            let mut named = None;
            for entry in pool.iter().filter(|own| own.score(&file.title) == EXACT) {
                let depth = graph.depth(entry)?;
                if depth > 1 {
                    named = Some((entry, depth));
                    break;
                }
            }
            if let Some((entry, depth)) = named {
                if entry.count().is_none_or(|count| file.episode <= count) {
                    // "The Prince of Tennis II" goes on into other entries, so it is no S05; "One
                    // Piece" holds all its seasons
                    let earlier = !found && depth < number;
                    if !(earlier && main_series(self, pool, Start::At(entry))?.len() > 1) {
                        return Ok((!found).then(|| hit(entry, file.episode)).flatten());
                    }
                }
            }
            // Counted from the first season named like the title, whichever one the search ranks
            // first
            let seasons = main_series(self, pool, Start::Named(&file.title))?;
            if seasons.is_empty() {
                continue;
            }
            let listed = listed_seasons(&seasons);
            // Some count every entry ("Mushishi Zoku Shou 2" as S03)
            let group: &[Entry] = match (listed.get(index), seasons.get(index)) {
                (Some(group), _) => group,
                (None, Some(entry)) => std::slice::from_ref(entry),
                (None, None) => &[],
            };
            // AniList splits some seasons in two, so one named "4th Season" is the fourth whatever
            // its place
            let named = seasons.iter().find(|entry| entry.says_season(number));
            if named.is_none_or(|named| group.iter().any(|entry| entry.id == named.id)) {
                // A season split in two is numbered on from its first entry ("Stone Ocean Part 2"
                // is S05E13 and on)
                if let Some((season, episode)) = locate_episode(group, file.episode) {
                    return Ok(hit(season, episode));
                }
                // or from the first season, as long as that lands in this one ("[HorribleSubs]
                // Shingeki no Kyojin S3 - 38")
                let earlier = listed.get(..index).filter(|_| listed.len() > index);
                let before = earlier.unwrap_or_default().iter().flatten();
                let before: u32 = before.filter_map(|entry| entry.count()).sum();
                if before > 0 && before < file.episode {
                    if let Some((season, episode)) = locate_episode(group, file.episode - before) {
                        return Ok(hit(season, episode));
                    }
                }
            }
            if let Some(named) = named {
                if named.count().is_none_or(|count| file.episode <= count) {
                    return Ok(hit(named, file.episode));
                }
            }
        }
        Ok(None)
    }

    /// Counts the seasons of the show the title ends with ("Steel Ball Run: JoJo no Kimyou na Bouken
    /// - S06E05").
    fn tail_season(&self, file: &FileInfo, formats: &[Format]) -> Maybe<C::Error> {
        if !later_season(file) || file.part.is_some() {
            return Ok(None);
        }
        let first = file.title.split_whitespace().next().unwrap_or_default();
        let first = crate::release::fold_title(first);
        for text in shortened(file) {
            if !file.title.ends_with(&format!(" {text}")) {
                continue;
            }
            if let Some(hit) = self.nth_season(&titled(file, text), formats, false)? {
                // the entry still names the words before
                if crate::release::fold_title(hit.entry.title()).contains(&first) {
                    return Ok(Some(hit));
                }
            }
        }
        Ok(None)
    }

    /// Resolves again under the spelling AniList uses, for a title nothing else found.
    fn respelled(&self, file: &FileInfo, formats: &[Format]) -> Maybe<C::Error> {
        if let Some(title) = with_apostrophe(&file.title) {
            // "Tennis II" is AniList's own spelling: "Tenni's II" would only be respelled back to
            // it, forever
            let pools = self.search(&file.title, file.year, &wider(formats, file))?;
            let mut entries = pools.listed.iter().chain(&pools.all);
            if !entries.any(|entry| entry.names().any(|name| name == file.title)) {
                let hit = found(self.resolve(&titled(file, title)))?;
                if hit.is_some() {
                    return Ok(hit);
                }
            }
        }
        match self.closest(file, formats)? {
            Some(closest) => found(self.resolve(&closest)),
            None => Ok(None),
        }
    }

    /// The file under the AniList title spelled almost like its own, among the results for parts of
    /// the title.
    ///
    /// AniList's search needs every word as it spells it, so "Hai Settei" never finds "Haisettei",
    /// nor "Kyoujin" "Kyojin". A number that ends the title of a file without one is its episode
    /// ("Another Day 2").
    fn closest(&self, file: &FileInfo, formats: &[Format]) -> Result<Option<FileInfo>, C::Error> {
        let words: Vec<&str> = file.title.split_whitespace().collect();
        let count = words.len();
        let drops = 1..=MAX_DROPPED_WORDS.min(count.saturating_sub(1));
        let mut parts: Vec<String> = Vec::new();
        let starts = drops.clone().map(|dropped| &words[..count - dropped]);
        let ends = drops.map(|dropped| &words[dropped..]);
        // a long title can be misspelled in the middle
        let both = [&words[..count.min(2)], &words[count.saturating_sub(2)..]];
        for part in starts.chain(ends).chain(both) {
            let part = part.join(" ");
            if letters(&part) >= MIN_LETTERS && !parts.contains(&part) {
                parts.push(part);
            }
        }

        let mut wanted: Vec<(Key, Option<u32>)> = vec![(key(&file.title), None)];
        if let (true, Some((last, [_, ..]))) = (file.unnumbered, words.split_last()) {
            if last.len() <= 2 && last.bytes().all(|b| b.is_ascii_digit()) {
                wanted.push((key(&words[..count - 1].join(" ")), last.parse().ok()));
            }
        }
        let formats = wider(formats, file);
        let mut best_score = (SIMILAR, true);
        let mut best: Option<(String, Option<u32>)> = None;
        let mut seasons: Vec<(u32, String)> = Vec::new();
        for parts in parts.chunks(3) {
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            self.prefetch(&parts, file.year, &formats)?;
            for part in parts {
                let pools = self.search(part, file.year, &formats)?;
                for entry in pools.listed.iter().chain(&pools.all) {
                    if !entry.has_shorts_words_of(&file.title) {
                        continue;
                    }
                    for (key, episode) in &wanted {
                        if episode.is_some_and(|episode| !has_episode(entry, episode)) {
                            continue;
                        }
                        for name in entry.names() {
                            // Of two spelled as alike, the one of the file's format
                            let score = (similarity(key, name), entry.format == file.format);
                            if score > best_score {
                                best_score = score;
                                best = Some((name.to_owned(), *episode));
                            }
                        }
                    }
                    if let Some(base) = entry.spelled_as_season(file) {
                        seasons.retain(|(id, _)| *id != entry.id);
                        seasons.push((entry.id, base));
                    }
                }
            }
        }
        let closest = best.or_else(|| match seasons.as_slice() {
            [(_, base)] => Some((base.clone(), None)),
            _ => None,
        });
        Ok(closest
            .filter(|(name, _)| *name != file.title)
            .map(|(name, episode)| FileInfo {
                title: name,
                episode: episode.unwrap_or(file.episode),
                unnumbered: file.unnumbered && episode.is_none(),
                ..file.clone()
            }))
    }

    /// The results of the first other search that finds an entry naming it, one at a time.
    fn variants(
        &self,
        file: &FileInfo,
        formats: &[Format],
        texts: &[String],
    ) -> Result<Vec<Entry>, C::Error> {
        let first = first_word(&file.title);
        let formats = wider(formats, file);
        for text in texts {
            let pools = self.search(text, file.year, &formats)?;
            let shorts = |pool: &[Entry]| -> Vec<Entry> {
                let carries = |entry: &&Entry| entry.has_shorts_words_of(&file.title);
                pool.iter().filter(carries).cloned().collect()
            };
            let (listed, all) = (shorts(&pools.listed), shorts(&pools.all));
            let other_name = file.alt_title.as_ref() == Some(text);
            let from_folder = file.folder_title.as_ref() == Some(text);
            // A tail of the title must be whole words of the entry's title, which must still carry
            // the first word
            let tail = *text != file.title
                && !other_name
                && !from_folder
                && file.title.ends_with(&format!(" {text}"));
            let mut pool = choose(&listed, &all, text, false, "");
            pool.retain(|entry| {
                (entry.score(text) > 0 || (other_name && entry.has_words(text)))
                    && (!tail || (entry.is_named(first) && entry.has_phrase(text)))
            });
            if file.format.is_none() {
                pool.sort_by_key(|entry| !entry.is_season());
            }
            let Some(best) = pool.first() else {
                continue;
            };
            // A search without the season finds some season of the show, so count the seasons that
            // lead there
            let season = file.season.filter(|&season| season > 1);
            if let Some(season) = season.filter(|_| file.part.is_none() && !from_folder) {
                let explicit = *text != file.title && best.names_season(&file.title, season);
                let graph = Graph::new(self, listed.iter().chain(&all));
                if !explicit && graph.depth(best)? != season {
                    continue;
                }
            }
            return Ok(pool);
        }
        Ok(Vec::new())
    }

    /// The episode of a part whose files number on from the season's earlier parts ("S02E14" in
    /// "Part 2").
    fn after_earlier_parts(
        &self,
        first: &Entry,
        file: &FileInfo,
        graph: &Graph<'_, C>,
    ) -> Result<Option<u32>, C::Error> {
        let (mut offset, mut cursor) = (0, Rc::clone(first));
        for _ in 1..file.part.unwrap_or(1) {
            let mut earlier = graph.related(&cursor, Relation::Prequel)?;
            earlier.retain(|entry| entry.is(SEASON_FORMATS));
            let Ok([only]) = <[Entry; 1]>::try_from(earlier) else {
                return Ok(None);
            };
            offset += only.count().unwrap_or(0);
            cursor = only;
        }
        Ok((offset > 0 && file.episode > offset).then(|| file.episode - offset))
    }

    /// The entry named by the title when the file's numbering goes on from its prequels ("Ketsu
    /// [28]" is episode 4).
    fn continued(&self, first: &Entry, file: &FileInfo, graph: &Graph<'_, C>) -> Maybe<C::Error> {
        let mut offset = 0;
        for prequel in graph.sole_prequels(first)? {
            if !prequel.is_season() {
                continue;
            }
            let Some(count) = prequel.count() else {
                return Ok(None);
            };
            offset += count;
            if file.episode > offset && has_episode(first, file.episode - offset) {
                return Ok(hit(first, file.episode - offset));
            }
        }
        Ok(None)
    }

    /// Resolves "Show X2 Ketsu" again as "Show ×2 Ketsu", when the first search found only a
    /// one-off.
    fn times_sign(&self, file: &FileInfo, formats: &[Format]) -> Maybe<C::Error> {
        if !TIMES.is_match(&file.title) {
            return Ok(None);
        }
        let title = TIMES.replace_with(&file.title, TIMES_SIGN);
        found(self.resolve_title(&titled(file, title), formats))
    }

    /// The Nth film of a series of one-episode films numbered like episodes ("Heaven's Feel - 02" is
    /// the second).
    fn movie_series(
        &self,
        first: &Entry,
        file: &FileInfo,
        graph: &Graph<'_, C>,
    ) -> Maybe<C::Error> {
        let is_film = |entry: &Entry| entry.format == Some(Format::Movie);
        // "Kizumonogatari II - Nekketsu-hen" names its film, so its default episode 1 is no count
        let numbered = !(file.unnumbered || names_season(file) || file.part.is_some());
        if !is_film(first) || first.count() != Some(1) || !numbered {
            return Ok(None);
        }
        let named = file
            .alt_title
            .as_ref()
            .is_some_and(|alt| first.is_named(alt));
        if named || (file.episode == 1 && first.score(&file.title) == EXACT) {
            return Ok(None);
        }
        let mut films = graph.sole_prequels(first)?;
        films.truncate(films.iter().take_while(|entry| is_film(entry)).count());
        films.reverse();
        // The search may rank an earlier film first, so the later ones are followed too
        let mut last = Rc::clone(first);
        let mut seen = vec![first.id];
        films.push(Rc::clone(first));
        let Some(index) = (file.episode as usize).checked_sub(1) else {
            return Ok(None);
        };
        while films.len() <= index {
            let mut later = graph.related(&last, Relation::Sequel)?;
            later.retain(|entry| is_film(entry) && !seen.contains(&entry.id));
            let Ok([only]) = <[Entry; 1]>::try_from(later) else {
                break;
            };
            seen.push(only.id);
            films.push(Rc::clone(&only));
            last = only;
        }
        Ok(films.get(index).and_then(|film| hit(film, 1)))
    }

    /// The entry for the file when its episode fits the best result, a remake of it or its part.
    fn fit(
        &self,
        results: &[Entry],
        first: &Entry,
        file: &FileInfo,
        graph: &Graph<'_, C>,
    ) -> Maybe<C::Error> {
        if matches!(file.format, None | Some(Format::Movie)) {
            let film = self.movie_series(first, file, graph)?;
            if film.is_some() {
                return Ok(film);
            }
        }
        let single = file.format.is_some_and(|own| SINGLE_FORMATS.contains(&own));
        if single && first.count() == Some(1) {
            // "Show - 14 (Special)" is its only one, unless another entry of the show has that many:
            // "Show SP4" is the fourth of "Show Specials", and "Show SP1" the first of them when
            // they are named like the show and nothing more
            let wanted = key(&file.title);
            let longer = results.iter().find(|entry| {
                !file.unnumbered
                    && has_episode(entry, file.episode.max(2))
                    && if file.episode > 1 {
                        entry.score(&file.title) > 0
                    } else {
                        entry.names().any(|name| key(name) == wanted)
                    }
            });
            return Ok(match longer {
                Some(longer) => hit(longer, file.episode),
                None => hit(first, 1),
            });
        }
        if let Some(part) = part_as_episode(first, file) {
            return Ok(hit(first, part));
        }
        let Some(count) = first.count().filter(|&count| file.episode > count) else {
            return Ok(hit(first, file.episode));
        };
        if let Some(longer) = longer_match(results, first, file) {
            return Ok(hit(&longer, file.episode));
        }
        if file.part.is_none() {
            return Ok(None);
        }
        let relative = self.after_earlier_parts(first, file, graph)?;
        Ok(relative
            .filter(|&relative| relative <= count)
            .and_then(|relative| hit(first, relative)))
    }

    /// Searches the subtitle of a film, OVA or special on its own when no result for the show
    /// carries it.
    fn by_subtitle(
        &self,
        file: &FileInfo,
        results: Vec<Entry>,
        formats: &[Format],
    ) -> Result<Vec<Entry>, C::Error> {
        let alt = file.alt_title.as_ref().filter(|alt| is_subtitle(alt));
        let (Some(alt), Some(_)) = (alt, file.format) else {
            return Ok(results);
        };
        if results.iter().any(|entry| entry.has_phrase(alt)) {
            return Ok(results);
        }
        let first = first_word(&file.title);
        let pools = self.search(alt, file.year, formats)?;
        let named = |entry: &&Entry| {
            (entry.has_phrase(alt) || entry.has_words(alt)) && entry.is_named(first)
        };
        let mut found: Vec<Entry> = pools.all.iter().filter(named).cloned().collect();
        found.extend(results);
        Ok(found)
    }

    /// The show named by the title's first words, when the results only resemble the title and hold
    /// no such episode.
    ///
    /// "Air Gear Trick 12" finds only "Air Gear: Special Trick", a one-off.
    fn shorter_title(
        &self,
        file: &FileInfo,
        formats: &[Format],
        results: &[Entry],
    ) -> Maybe<C::Error> {
        if file.format.is_some() || results.iter().any(|entry| entry.score(&file.title) > 0) {
            return Ok(None);
        }
        let words: Vec<&str> = file.title.split_whitespace().collect();
        for dropped in 1..=MAX_DROPPED_WORDS.min(words.len().saturating_sub(1)) {
            let text = words[..words.len() - dropped].join(" ");
            if letters(&text) < MIN_LETTERS {
                break;
            }
            if let Some(hit) = found(self.resolve_title(&titled(file, text), formats))? {
                // Fewer words and another number as well would be two guesses
                return Ok(Some(hit).filter(|hit| hit.episode == file.episode));
            }
        }
        Ok(None)
    }

    /// What the search for the title and its other spellings finds, best first.
    fn results(
        &self,
        file: &FileInfo,
        formats: &[Format],
    ) -> Result<Result<Vec<Entry>, Hit>, C::Error> {
        let query = file.query();
        let pools = self.search(&query, file.year, formats)?;
        let series = file.format.is_none();
        let results = choose(&pools.listed, &pools.all, &query, series, &file.marks);
        let results = self.by_subtitle(file, plainly_named(results, file), formats)?;
        let mut results = with_alt_title(results, file);
        if results.is_empty() {
            let mut others = wider(formats, file);
            others.retain(|own| !formats.contains(own));
            if !others.is_empty() {
                let pools = self.search(&query, file.year, &others)?;
                results = choose(&pools.listed, &pools.all, &query, false, "");
                results.retain(|entry| entry.score(&query) > 0);
            }
        }
        let season = file
            .season
            .filter(|&n| n > 1 && file.part.is_none() && file.format.is_none());
        if let Some(season) = season {
            // "Show Season 2" can match only the specials of the second season
            let counted = !results.iter().any(|entry| entry.is_season());
            // AniList's search ignores "Season", so "JoJo Season 6" finds the story arc "JoJo Part
            // 6": count the seasons
            let title = &file.title;
            let named = |entry: &Entry| entry.names_season(title, season);
            let parts = !results.iter().any(named)
                && results.iter().any(|entry| entry.names_part(title, season));
            if counted || parts {
                if let Some(hit) = self.nth_season(file, formats, !counted)? {
                    return Ok(Err(hit));
                }
            }
            // "Ranma 1/2 (2024) 3rd Season": the year identifies the remake, not the season's air
            // date.
            if let Some(year) = file.year.filter(|_| results.is_empty()) {
                let pools = self.search(&query, None, formats)?;
                results = choose(&pools.listed, &pools.all, &query, true, "");
                results.retain(|entry| {
                    entry.is_season()
                        && entry.year.is_none_or(|began| began >= year)
                        && entry.names_season(title, season)
                });
            }
        }
        if results.is_empty() {
            results = self.variants(file, formats, &alternatives(file))?;
        }
        if results.is_empty() {
            // A title spelled almost like the file's goes before one that only shares its first or
            // last words
            if let Some(hit) = self.respelled(file, formats)? {
                return Ok(Err(hit));
            }
            results = self.variants(file, formats, &shortened(file))?;
        }
        Ok(Ok(results))
    }

    fn resolve_title(&self, file: &FileInfo, formats: &[Format]) -> Outcome<C::Error> {
        let results = match self.results(file, formats)? {
            Ok(results) => results,
            Err(hit) => return Ok(hit),
        };
        let Some(best) = first_of(&results, file) else {
            first_hit!(
                self.absolute_from_base(file)?,
                self.tail_season(file, formats)?,
            );
            // "Season 17/Show - 372": no season is that long, so the number is the whole show's
            if file.episode >= LONGER_THAN_A_SEASON {
                first_hit!(self.without_folder_season(file)?);
            }
            return Err(Unresolved::NotFound);
        };

        let query = file.query();
        let all = &self.search(&query, file.year, formats)?.all;
        first_hit!(part_called_season(results.iter().chain(all), file));
        let names_entry = later_season(file) || file.part.is_some();
        // "Fairy Tail (2018)" is how AniList names that series, not a later season of "Fairy Tail"
        let dated = file.year.filter(|_| !names_entry).and_then(|year| {
            let title = format!("{} ({year})", file.title);
            results
                .iter()
                .find(|entry| entry.score(&title) == EXACT)
                .cloned()
        });
        let dated = dated.or_else(|| of_that_year(&results, best, file));
        let mut first = Rc::clone(dated.as_ref().unwrap_or(best));
        let graph = Graph::new(self, all.iter().chain(&results));
        let season_formats = first.season_formats();
        if dated.is_none() && !names_entry && first.is(season_formats) {
            // AniList may rank a later season first; the user's list can lack the ones between
            let earliest = graph.first_season(&first, &file.title, season_formats, |entry| {
                Ok(entry.watching || graph.loses_marks(entry, &file.marks)?)
            })?;
            // "One Punch Man (2025) - 05" is the season that began in 2025, not the first season of
            // the show
            if !pinned_by_year(&first, &earliest, file) {
                first = earliest;
            }
        }
        first_hit!(
            self.fit(&results, &first, file, &graph)?,
            self.absolute_from_base(file)?,
        );
        if later_season(file) && file.part.is_none() && file.format.is_none() {
            first_hit!(self.nth_season(file, formats, true)?);
        }

        // The episode exceeds the season, so it is probably absolute. The user's list may lack some
        // seasons.
        let mut pools = [results.clone(), all.clone()];
        if file.year.is_some() {
            // A year drops the earlier seasons of the chain, which the walk back needs
            let undated = self.search(&query, None, formats)?;
            for pool in &mut pools {
                for entry in &undated.all {
                    if !pool.iter().any(|own| own.id == entry.id) {
                        pool.push(Rc::clone(entry));
                    }
                }
            }
        }
        // With a season or part the numbering goes on from that entry, not from the first season
        let titled = !names_season(file) && file.part.is_none();
        for pool in &pools {
            let start = if titled {
                Start::Named(&file.title)
            } else {
                Start::At(&first)
            };
            let series = main_series(self, pool, start)?;
            if let Some((season, episode)) = locate_episode(&series, file.episode) {
                // A title that names one season doesn't count on into the next, nor does a season's
                // own numbering go on into a differently named entry
                let same = names_season(file) && season.id == first.id;
                let by_part_only = !titled && !names_season(file);
                if same || by_part_only || season.is_named(&file.title) {
                    first_hit!(hit(season, episode));
                }
            }
        }
        first_hit!(
            self.continued(&first, file, &graph)?,
            self.movie_series(&first, file, &graph)?,
            numbered_extra(&results, file),
            self.times_sign(file, formats)?,
            self.without_year(file)?,
            self.number_in_title(file)?,
            self.without_folder_season(file)?,
            self.shorter_title(file, formats, &results)?,
        );
        Err(Unresolved::NoSuchEpisode)
    }
}
