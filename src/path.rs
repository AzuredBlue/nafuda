//! Reads a media path: the file name first, then its folders for what it leaves out.

use std::fmt;

use crate::pattern::patterns;
use crate::release::{
    Format, Release, Skip, fold_title, is_extra_folder, is_word, parse_folder, parse_release,
    without_extension,
};

patterns! {
    /// "Studio Ghibli - Movie 00 - Nausicaa": the film's own title comes after the number, and so
    /// does an OVA's or a special's: "Show OVA - Brother, Sister, Lover", "Show SP4 - At Work".
    MOVIE_SUBTITLE: Search = concat!(
        r"(?i)\b(?:Movie\s*(?:-\s*)?#?\d{1,2}|(?:OVA|OAD|ONA|Specials?|SP)\s*\d{0,2})(?:\s*\(\d{4}\))?\s*-\s*",
        r"(?P<subtitle>(?!S\d+E\d)[^\W\d_][^\[\(]+)",
    );
    PACK_WORDS: Search = r"(?i)\b(?:complete|collection|batch|final|season|series|bd|bluray|dub|dual)\b";
    /// A folder that only sorts the files ("Show/Series/" next to "Show/OVA/"), never the show's
    /// name; nor is a numbered arc ("Show/04. Some Arc (Filler)/").
    GENERIC_FOLDER: Full = r"(?i)Series|TV|Anime|Episodes?|Videos?|\d{1,2}\.\s.*\bArc(?:\s*\([^)]*\))?";
    ARC_FOLDER: Full = r"(?i)Season\s*\d{1,2}\s*(?:\(Part[^)]*\))?\s*-?\s*(?P<arc>[^\W\d_][^\[\(]*)";
    /// "Show/1/", which is the season's number.
    NUMBER_FOLDER: Full = r"\d|0\d";
    ENDS_IN_FIRST_SEASON: Search = r"(?i)\bSeason 1$";
    FOLDER_INDEX: Search = r"^\d{1,2}\s+(?=[^\W\d])";
    THREE_LETTERS: Search = r"[^\W\d_]{3}";
}

/// What a path says about the media.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    pub title: String,
    /// The episode; 1 when the file name gives none, as `unnumbered` tells.
    pub episode: u32,
    pub season: Option<u32>,
    pub part: Option<u32>,
    pub year: Option<u32>,
    pub format: Option<Format>,
    /// The season or part came from a folder, so it may not fit the episode ("Show S3/Show - 38"
    /// is absolute).
    pub folder_season: bool,
    /// The number across all seasons, when the name gives it next to the episode's own.
    pub absolute: Option<u32>,
    /// Another name the file gives, to search when the title finds nothing.
    pub alt_title: Option<String>,
    /// The parent folder's title when it extends the file's ("Initial D Fifth Stage").
    pub folder_title: Option<String>,
    /// The "!" or "!!" the title ends with, to tell "K-ON!" from "K-ON!!".
    pub marks: String,
    /// The arc a season folder names ("Season 02 (Part 03) - Stardust Crusaders").
    pub arc: Option<String>,
    /// A season folder of the show was left out, as the file names more ("Show - Finale 1").
    pub unused_season: bool,
    /// The file name names no title ("E12 - Welcome"); it comes from a folder.
    pub untitled: bool,
    /// The file name gives no episode.
    pub unnumbered: bool,
}

impl FileInfo {
    pub fn new(title: impl Into<String>, episode: u32) -> Self {
        Self {
            title: title.into(),
            episode,
            ..Self::default()
        }
    }

    /// The title as AniList names it: with the season and part, when they tell it apart.
    pub fn query(&self) -> String {
        let mut query = self.title.clone();
        // AniList names the first part of a season like the whole season, but "Kizumonogatari Part
        // 1" keeps its part
        let part = self
            .part
            .filter(|&part| part > 1 || (part == 1 && self.season.is_none()));
        if let Some(season) = self.season {
            if season > 1 || part.is_some() {
                query.push_str(&format!(" Season {season}"));
            }
        }
        if let Some(part) = part {
            query.push_str(&format!(" Part {part}"));
        }
        query
    }
}

/// Why a path could not be read as an episode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// It names something else.
    Skipped(Skip),
    /// Neither the file name nor its folders have a title.
    NoTitle,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Skipped(reason) => write!(f, "the file is {reason}"),
            Self::NoTitle => f.write_str("neither the file name nor its folders have a title"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Splits on separators, but not inside brackets ("[720p/MKV]") or spaced out ("Title / Other
/// title").
fn split_path(path: &str) -> Vec<&str> {
    let (mut parts, mut start, mut in_bracket) = (Vec::new(), 0, false);
    for (at, c) in path.char_indices() {
        match c {
            '[' | '(' | '{' => in_bracket = true,
            ']' | ')' | '}' => in_bracket = false,
            '/' | '\\' if !in_bracket => {
                let (before, after) = (&path[..at], &path[at + 1..]);
                let spaced_out =
                    before.ends_with(char::is_whitespace) && after.starts_with(char::is_whitespace);
                // A fraction in a stream title ("Ranma 1/2 - 03"), not a numeric directory
                let fraction = c == '/'
                    && before.ends_with(" 1")
                    && after.starts_with("2 ")
                    && !ENDS_IN_FIRST_SEASON.is_match(&path[start..at]);
                if !spaced_out && !fraction {
                    parts.push(&path[start..at]);
                    start = at + 1;
                }
            }
            _ => {}
        }
    }
    parts.push(&path[start..]);
    parts
}

/// Season, part, year and format, filled from the file name first and the folders after.
#[derive(Clone, Copy)]
struct Details {
    season: Option<u32>,
    part: Option<u32>,
    year: Option<u32>,
    format: Option<Format>,
}

impl Details {
    fn of(release: &Release) -> Self {
        Self {
            season: release.season,
            part: release.part,
            year: release.year,
            format: release.format,
        }
    }

    fn fill_from(&mut self, release: &Release) {
        self.season = self.season.or(release.season);
        self.part = self.part.or(release.part);
        self.year = self.year.or(release.year);
        self.format = self.format.or(release.format);
    }
}

/// Looks for the title in the parent folder, then the grandparent, then above ("Show/S04/OVA/").
fn title_from_folders(mut folders: &[&str], details: &mut Details) -> Option<String> {
    // "Show/1/" is the season's number, unless it is all there is or the file says another ("86/")
    let mut number: Option<&str> = None;
    // The title when no folder above names the show
    let mut generic: Option<Release> = None;
    // "/home/me/": a user's home folder is no title, nor is anything above it
    let home = |folder: &&str| ["home", "users"].contains(&folder.trim().to_lowercase().as_str());
    if let Some(at) = folders.iter().position(home) {
        folders = folders.get(at + 2..).unwrap_or(folders);
    }
    for folder in folders.iter().rev().take(3) {
        let name = folder.trim();
        if NUMBER_FOLDER.is_match(name)
            && details
                .season
                .is_none_or(|season| Some(season) == name.parse().ok())
        {
            number = number.or(Some(name));
            continue;
        }
        let release = parse_folder(folder);
        if GENERIC_FOLDER.is_match(name) {
            generic = generic.or(Some(release));
            continue;
        }
        details.fill_from(&release);
        if release.title.is_some() {
            details.season = details.season.or(number.and_then(|own| own.parse().ok()));
            return release.title;
        }
    }
    if let Some(generic) = &generic {
        details.fill_from(generic);
    }
    generic
        .and_then(|generic| generic.title)
        .or(number.map(str::to_owned))
}

/// Why the file isn't an episode, from its name or from a parent folder like "Extras" or "Season
/// 00".
fn skip_reason(release: &Release, parent: Option<&Release>, parts: &[&str]) -> Option<Skip> {
    let Some(parent) = parent.filter(|_| release.skip.is_none()) else {
        return release.skip;
    };
    if parent.skip.is_some() {
        return parent.skip;
    }
    let folder = |above: usize| parts.len().checked_sub(above + 1).map(|at| parts[at]);
    // "SPs/[Group] Show [Mini Anime 01]": beside the numbered specials, a file with no number or
    // format is a bonus
    let among_specials = folder(1).is_some_and(|name| name.trim().eq_ignore_ascii_case("SPs"));
    if among_specials && release.episode.is_none() && release.format.is_none() {
        return Some(Skip::Extra);
    }
    // "Extras/Eyecatches/"
    if folder(2).is_some_and(is_extra_folder) {
        return Some(Skip::Extra);
    }
    let special = release.format.or(parent.format).is_some();
    (parent.season == Some(0) && parent.title.is_none() && !special).then_some(Skip::SeasonZero)
}

fn words(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split(|c: char| !is_word(c) && c != '\'')
        .filter(|word| !word.is_empty())
        .collect();
    let words = words.join(" ");
    let words = words.trim_matches([' ', '\'']);
    (!words.is_empty()).then(|| words.to_owned())
}

/// The other name of the show in the file: a bracketed one, or the title after "Movie 01 -".
fn alt_title(name: &str, release: &Release, format: Option<Format>) -> Option<String> {
    let name = name.replace('_', " ");
    let subtitle = MOVIE_SUBTITLE.find(without_extension(&name));
    // "Show Movies/11 - Its Subtitle.mkv": the folder names the show, and the file only the film
    let film = release
        .episode_title
        .as_deref()
        .filter(|_| release.title.is_none() && format == Some(Format::Movie));
    let alt = match subtitle
        .as_ref()
        .and_then(|found| found.get("subtitle"))
        .or(film)
    {
        Some(subtitle) => subtitle,
        None => release
            .alt_titles
            .iter()
            .find(|alt| THREE_LETTERS.is_match(alt))?,
    };
    words(&alt.replace('`', "'"))
}

/// The parent folder's title when it goes on from the file's own ("Initial D Fifth Stage/Initial D
/// - S05E07").
fn folder_title(parent: Option<&Release>, release: &Release) -> Option<String> {
    let folder = parent?.title.as_ref()?;
    let own = release.title.as_ref()?;
    let has_letters = |title: &str| title.contains(|c: char| c.is_ascii_alphabetic());
    if !has_letters(own) && has_letters(folder) {
        return Some(folder.clone()); // "Yoru wa Neko/夜夜猫歌 - 01": the romanised name
    }
    // "09 - Initial D Fifth Stage": the index orders folders
    let title = FOLDER_INDEX.replace_with(folder, "");
    title
        .to_lowercase()
        .starts_with(&format!("{} ", own.to_lowercase()))
        .then_some(title)
}

/// The special of "Show - S00E01" inside "Show - Subtitle/": the folder names it, and AniList lists
/// it on its own.
fn named_special(release: &Release, parent: Option<&Release>) -> Option<Release> {
    let folder = parent
        .filter(|parent| parent.season.unwrap_or(0) == 0)?
        .title
        .as_ref()?;
    let own = fold_title(release.title.as_ref()?);
    let folded = fold_title(folder);
    let named = release.season == Some(0)
        && release.skip.is_some()
        && folded != own
        && folded.starts_with(&own)
        && !PACK_WORDS.is_match(folder);
    named.then(|| Release {
        title: Some(folder.clone()),
        season: None,
        format: Some(Format::Special),
        skip: None,
        ..release.clone()
    })
}

/// Reads the path of a video, or the title of a stream.
///
/// # Errors
///
/// When the file is no episode, or has no title to go by.
pub fn parse_path(path: &str) -> Result<FileInfo, ParseError> {
    let parts = split_path(path);
    let folders = &parts[..parts.len() - 1];
    let name = parts[parts.len() - 1];
    let release = parse_release(name);
    let parent = folders.last().map(|folder| parse_folder(folder));
    let parent = parent.as_ref();
    let release = named_special(&release, parent).unwrap_or(release);
    if let Some(reason) = skip_reason(&release, parent, &parts) {
        return Err(ParseError::Skipped(reason));
    }

    let mut details = Details::of(&release);
    let mut grandparent = None;
    if let Some(parent) = parent.filter(|parent| parent.title.is_none()) {
        // "OVA/", "Specials/"
        details.format = details.format.or(parent.format);
        if release.title.is_some() && folders.len() > 1 {
            grandparent = Some(parse_folder(folders[folders.len() - 2]));
        }
    }
    let mut unused_season = false;
    if let (Some(parent), Some(own)) = (parent, &release.title) {
        // The folder that names the show: the parent, or the one above a bare "Season 2/"
        let show = grandparent.as_ref().unwrap_or(parent);
        let own = fold_title(own);
        let show = fold_title(show.title.as_deref().unwrap_or_default());
        // A folder for another show, or for an arc the file names itself, says nothing about it
        if own == show {
            details.fill_from(parent);
        } else {
            unused_season =
                parent.season.unwrap_or(0) > 1 && !show.is_empty() && own.starts_with(&show);
        }
    }
    // An episode or season first ("E12 - Welcome") means the file name has no title of its own
    let title = release
        .title
        .clone()
        .or_else(|| title_from_folders(folders, &mut details))
        .or_else(|| release.episode_title.clone())
        .ok_or(ParseError::NoTitle)?;
    let arc = folders
        .last()
        .filter(|_| release.title.is_some())
        .and_then(|folder| ARC_FOLDER.find(folder.trim()))
        .and_then(|found| words(found.get("arc")?));

    Ok(FileInfo {
        title,
        episode: release.episode.unwrap_or(1),
        season: details.season,
        part: details.part,
        year: details.year,
        format: details.format,
        folder_season: (details.season, details.part) != (release.season, release.part),
        absolute: release.absolute,
        alt_title: alt_title(name, &release, details.format),
        folder_title: folder_title(parent, &release),
        marks: release.marks.clone(),
        arc,
        unused_season,
        untitled: release.title.is_none(),
        unnumbered: release.episode.is_none(),
    })
}
