//! Reads one release name: title, episode, season, part, year and format.
//!
//! Fansub and scene names follow a few conventions, and every rule here is a pattern seen in them.
//! The release group and bracketed tags are set aside, the text before the first technical token
//! is searched for an episode marker, and the title is whatever precedes the earliest marker.
//! Nothing after the episode marker is interpreted, because that is the episode's own title (only
//! extra tags such as NCOP are still read there).

use std::fmt;

use unicode_normalization::UnicodeNormalization;

use crate::pattern::{Found, Pattern, patterns};

/// File extensions a name is read without.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "webm", "m2ts", "ts", "wmv", "flv", "mov", "ogm", "mpg", "mpeg", "m4v",
    "rmvb",
];

/// AniList's kinds of anime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Tv,
    TvShort,
    Movie,
    Special,
    Ova,
    Ona,
    Music,
}

impl Format {
    /// The name AniList's API uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tv => "TV",
            Self::TvShort => "TV_SHORT",
            Self::Movie => "MOVIE",
            Self::Special => "SPECIAL",
            Self::Ova => "OVA",
            Self::Ona => "ONA",
            Self::Music => "MUSIC",
        }
    }

    /// The format AniList's API gives that name.
    pub fn from_anilist(name: &str) -> Option<Self> {
        [
            Self::Tv,
            Self::TvShort,
            Self::Movie,
            Self::Special,
            Self::Ova,
            Self::Ona,
            Self::Music,
        ]
        .into_iter()
        .find(|format| format.as_str() == name)
    }

    /// The format a release name writes as "OAD", "SP" and the like.
    fn written(name: &str) -> Self {
        match name.to_uppercase().as_str() {
            "OVA" | "OAV" | "OAD" => Self::Ova,
            "ONA" => Self::Ona,
            _ => Self::Special,
        }
    }
}

/// Why a name is no episode of an AniList entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Skip {
    /// An opening, trailer, menu or other bonus.
    Extra,
    /// "05.5": a recap or special between two episodes.
    BetweenEpisodes,
    /// "S00E01", without saying it is an OVA or a special.
    SeasonZero,
    /// "- 00".
    EpisodeZero,
}

impl fmt::Display for Skip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Extra => "an extra, not an episode",
            Self::BetweenEpisodes => "a special between episodes",
            Self::SeasonZero => "a season 0 special",
            Self::EpisodeZero => "a prologue, episode 0",
        })
    }
}

/// What a release name says; a field is `None` when the name is silent about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    /// The show's name, without its season and with punctuation as spaces.
    pub title: Option<String>,
    /// The show's name as written, with its season and year ("Ranma 1-2 (2024) 2nd Season").
    pub name: Option<String>,
    /// The episode, or the last one of a range.
    pub episode: Option<u32>,
    /// The first episode of a range ("01-12", "S01E01-E12").
    pub first_episode: Option<u32>,
    pub season: Option<u32>,
    pub part: Option<u32>,
    pub year: Option<u32>,
    pub format: Option<Format>,
    /// The number across all seasons, when the name gives it next to the episode's own.
    pub absolute: Option<u32>,
    /// Why the name must not be taken for an episode.
    pub skip: Option<Skip>,
    pub group: Option<String>,
    pub crc: Option<String>,
    /// The 2 of "05v2" or "[v2]"; a REPACK or PROPER is 2 as well, and "REPACK2" is 3.
    pub version: Option<u32>,
    /// It holds a whole run of episodes: it says so ("Batch"), or names more than two.
    pub batch: bool,
    pub resolution: Option<String>,
    pub source: Option<String>,
    /// Release notes in brackets ("Dual Audio").
    pub tags: Vec<String>,
    /// Other bracketed words, often another name of the show.
    pub alt_titles: Vec<String>,
    /// The episode's own title, as a last resort for a name that starts with its episode.
    pub episode_title: Option<String>,
    /// The "!!" of "K-ON!!", which tells it from "K-ON!".
    pub marks: String,
}

/// Stands in for a bracketed group in the free text.
const GAP: char = '\0';

macro_rules! tail_words {
    () => {
        r"(?:END|RAW|FINAL|VOSTFR|VF|FHD|HD|SD|FS|AVI|FIX(?:ED)?|REMASTER|FANSUB|SUBBED|PS VITA)"
    };
}
macro_rules! season_words {
    () => {
        r"(?:(?:Seasons?|Temporada|Saison|Staffel)\s*|S)"
    };
}
/// Several seasons: "Season 1-4", "Season 1 to 23", "Seasons 1, 2 & 3", "S1-S2", "S1+S2+S3". In
/// "Season 2-05" and "Season 2-12" the second number is an episode.
macro_rules! several_seasons {
    () => {
        concat!(
            r"(?:Seasons?\s*(?!\d[-~]0|[2-9][-~]\d\d)|S(?=\d{1,2}(?:\s*[-~+&,]\s*S|\+)\d))\d{1,2}",
            r"(?:(?:[-~+]|\s*[,&]\s*|\s*[-+]\s*(?=S|\d\s*(?:\+|$))|\s+(?:to|and)\s+)(?:Season\s*|S)?(?P<last>\d{1,2}))+(?!\w|\.\d)",
        )
    };
}
/// " - 05", " - 05v2", " - 111c", " - 152", " - 01-02", " - 01+02", " - 01 ~ 26": a dash with
/// spaces, so "07-Ghost" and "K-On" never match.
macro_rules! dash_head {
    () => {
        r"(?i)(?:(?<=\s)|^)[-~]\s+(?P<ep>\d{1,4})[a-c]?(?:\s?v(?P<ver>\d+))?"
    };
}
macro_rules! extra_token {
    () => {
        concat!(
            r"\b(?:NC(?:OP|ED)\d*(?:v\d+)?[a-z]?|(?:OP|ED)\d+(?:v\d+)?[a-z]?|(?:OP|ED)v\d+|Creditless",
            r"|Clean\s+(?:Opening|Ending|Closing)|(?:Opening|Ending)\s+Clean)\b|ノンクレジット|ノンテロップ",
        )
    };
}
/// Phrases an episode's own title can hold: "Making of a Legend", "Play All Night".
macro_rules! extra_phrase {
    () => {
        r"\b(?:Play All|Making\s+of|Extra\s+\d{1,2}|CM Collection)\b"
    };
}

macro_rules! language {
    () => {
        r"(?:eng(?:lish)?|spa(?:nish)?|esp(?:a[nñ]ol)?|ita(?:lian)?|fre(?:nch)?|ger(?:man)?|jap(?:anese)?|rus)"
    };
}

patterns! {
    BRACKET: Search = r"\[[^\[\]]*\]|\([^()]*\)|\{[^{}]*\}";
    ALTERNATIVES: Search = r"\s+[|/]\s+";
    /// "中文配": a dub's language, not a title word.
    DUB_TAG: Search = r"(?:^|\s)[一-鿿]*配(?=\s|$)";
    TRAILING: Search = r"(?i)(?:\s+(?:v\d+|subbed|dubbed|raws?|vostfr|f?hd|remaster(?:ed)?|dual audio|(?:the )?complete (?:version|edition|series|collection|batch)))+$";
    /// "Batch 1-13", "COMPLETE (001-153)".
    COMPLETE_TAIL: Search = r"(?i)(?:\s+-)?\s+(?:Complete|Batch)$";
    /// A trailing "TV" or "Movie" tells the format, as AniList's "School Days (TV)" does.
    FORMAT_TAIL: Search = r"(?i)\s+(?:(?P<tv>TV)|(?:the\s+)?Movies?)$";
    PREFIX: Search = r"(?i)^(?:REPACK|PROPER)\s+";
    /// "01. Season 1", "3.Show Movies", but not a scene name like "07.Ghost.S01".
    INDEXED: Search = r"^(?:\d{1,2}\.\s+(?=\D)|0?\d\.(?=[^\W\d][^.]*$))";
    PACK_SUFFIX: Search = r"(?i)\s+Complete Series\s*\+\s*Specials?$";
    /// "Ren'ai" separates syllables; AniList spells it "Renai" and finds nothing with the
    /// apostrophe.
    SYLLABLE_BREAK: Search = r"(?<=[nN])'(?=[aeiouyAEIOUY])";
    TITLE_MARKS: Search = r"(?P<marks>[!?]+)\s*$";

    /// " - Movie" after a title only confuses the search ("Hyakuemu - Movie"), so it is dropped and
    /// becomes the format.
    MOVIE: Search = r"(?i)\s-\s+Movie\b";
    /// "Haikyuu!! The Movie - Battle of the Garbage Dump": a film with a name of its own.
    NAMED_MOVIE: Search = r"(?i)\S\s+the\s+Movie\b";
    /// "Ketsu + OVA", "S01-S02+OVA+SP": what else the pack holds, not this file's format.
    PACK: Search = r"(?i)\+\s*(?=(?:OVA|ONA|OAD|SP|Specials?|Movies?|Extras?)\b)";
    /// Everything from the first technical token on is the release's encoding, never title or
    /// episode.
    TECH: Search = concat!(
        r"(?i)\b(?:\d{3,4}[pi]|\d{3,4}x\d{3,4}|4K|[xh][. ]?26[45]|HEVC|AVC|AV1|10[- ]?bits?|Hi10P?|Blu-?Ray|BDRip|BDRemux",
        r"|BD|BDMV|WEB-?DL|WEB-?Rip|HDTV|DVD(?:Rip|Remux)?|Remux|XviD|DivX|DTS(?:-HD)?|TrueHD|LPCM|DDP?\+?\s?\d\.\d)\b",
    );
    /// "Show 163 HQ SUB ITA", "Show 124 English Dub", "Movie - Spanish Sub": the language, when it
    /// is the last thing the name says.
    LANGUAGE_NOTE: Search = concat!(
        r"(?i)(?<=\s)(?:[HS][QD]\s+)?(?:", language!(), r"[\s-]+(?:fan|hard|soft)?(?:sub|dub)(?:s|bed|titles)?",
        r"|(?:fan|hard|soft)?(?:sub|dub)(?:s|bed)?[\s-]+", language!(), r")\b[^\d]*(?:v\d+\s*)?$",
    );
    EXTRA_TOKEN: Search = concat!("(?i)", extra_token!());
    EXTRA_PHRASE: Search = concat!("(?i)", extra_phrase!());
    /// "Show S01 Menu", "Show - OP".
    EXTRA_TAIL: Search = r"(?i)(?:\bEyecatch(?:es)?|(?<=S\d\d\s)Menu|\bPV|-\s*(?:OP|ED)(?:\s*-\s*\d+)?|\bOP & END)[\s\x00]*$";
    EXTRA: Search = concat!("(?i)", extra_token!(), "|", extra_phrase!());
    /// "Show Season 3 Trailer", "Show (2019) - Trailer 2", but not the pack "Show + Trailer".
    TRAILER_TAIL: Search = r"(?i)\S.*(?<!\+\s)\b(?:Trailers?|Teasers?|PV)(?:\s*\d+)?[\s\x00]*$";
    /// The extras a pack holds next to its episodes: "[01-12+OVA+NCOP]", "Show + NCOP & NCED".
    EXTRAS_TOO: Search = concat!(r"(?i)(?<=[\w\s\x00\])])\+\s*(?=", extra_token!(), ")");
    /// Bracketed extras of a BD release: "[Menu01]", "[CM02]", "[PV]".
    EXTRA_GROUP: Full = concat!(
        r"(?i)(?:Menu|CM|PV|IV|Preview|Trailer|Making|Interview|Audio Drama|Drama CD|Behind the Scenes|Commentary)",
        r"\s*\d*(?:\.\d+)?",
    );
    /// Words inside a bracket that make the file a bonus: "(BD Menu 01)", "(PV Collection)",
    /// "[ED Lyric Video]".
    EXTRA_GROUP_WORD: Search = r"(?i)\b(?:Menu|PV|CM|MV|Trailers?|Previews?|Announcement|Lyric Video|Animatics|Audio Guide)\b";
    EXTRA_FOLDER: Full = concat!(
        r"(?i)(?:[\w.]+\s)*Extras?|Bonus|Featurettes|Trailers?|Scans|Soundtracks?|CDs?|Menus?|Creditless",
        r"|NC|NCED|NCOP|BDMV|STREAM|BD Menus?|OP and ED|CM&PV|Promos?|映像特典|特典映像|特典",
    );
    /// "Show/Film/": the folder names the format of the files in it.
    MOVIE_FOLDER: Full = r"(?i)Movies?|Films?";
    /// Extras named for what they are: "Shiki OP", "Jetix Opening", "Series Menu - 01".
    EXTRA_TITLE: Search = r"(?i)\b(?:OP|ED|PV|CM|Menu|Opening|Ending|Trailer|Teaser|Storyboards?|Preview|Recap)(?:\s*\d+(?:v\d+)?[a-z]?)?$";
    SAMPLE: Full = r"(?i)\s*sample\s*(?:[(\[].*)?";
    BRACKETED_DECIMAL: Search = r"\[\d{2,3}\.5(?:v\d+)?\]";

    // Episode markers, in the order `MARKERS` lists them. `last` is the end of a range ("E01-E03",
    // "02-03") and `ver` the "v2" of a revised release.
    /// "Episode 5.5", "- 06.5": recaps and specials between episodes, which AniList has no number
    /// for ("2.0" is audio, "- 3.33 You Can (Not) Redo" a film's number). Also "Magikarte 02.5",
    /// "OVA3.5", and "- 04.1" after a zero-padded number.
    DECIMAL_EPISODE: Search = concat!(
        r"(?i)(?:\b(?:S(?P<season>\d{1,2}) ?)?E(?:P|pisode)?\.?\s*|\s-\s|\bOVA\s?|(?<=\s)(?=0\d{1,2}\.)",
        // "Title 12.5 [1080p]": nothing but the technical words after it
        r"|(?<=[^\s.\d][\s.])(?=\d{1,3}\.5(?:v\d+)?[\s.]*(?:$|[\[(\x00]|\d{3,4}p)))",
        r"(?P<ep>\d+)\.(?P<dec>5|(?<=0\d\.)[1-9])(?:v(?P<ver>\d+))?(?=[\s(\[\x00]|\.(?!\d\b)|$)",
    );
    /// "S01E05", "S01E05v2", "S01E01E02", "S01E01-03".
    SEASON_EPISODE: Search = r"(?i)(?:\b|(?<=[a-z]))S(?P<season>\d{1,2}) ?E(?P<ep>\d{1,4})(?:\s?v(?P<ver>\d+))?(?:(?:E|[-~]E?)(?P<last>\d{1,4}))*(?!\w)";
    /// "s01ova02".
    SEASON_OVA: Search = r"(?i)\bS(?P<season>\d{1,2})(?P<format>OVA|OAD|SP)(?P<ep>\d{1,3})(?!\w)";
    /// "2x05": season, then episode.
    SEASON_X_EPISODE: Search = r"(?i)\b(?P<season>\d{1,2})x(?P<ep>\d{2,3})(?:v(?P<ver>\d+))?(?!\w)";
    /// "S2 02", "S2 - 02", "Season 2 - 02": the number after a season is the episode.
    SEASON_NUMBER: Search = r"(?i)\b(?:Season\s*|S)(?P<season>\d{1,2})(?:\s+|\s*-\s*)(?P<ep>\d{1,4})(?:\s?v(?P<ver>\d+))?(?:(?:\s*~\s*|-)(?P<last>\d{1,4}))?(?!\w)";
    /// "E05", "EP05v2", "Episode 5", "Episodes 121-125", "Eps. 9 & 10", "Episodio 009",
    /// "Episode - 07".
    EPISODE_WORD: Search = concat!(
        r"(?i)\b(?!(?<=\d-)E\s)(?:(?:E|EPs?)\.?\s*|(?:Episodes?|Episodio|Episódio|Épisode|Folge|Cap[ií]tulo)\.?\s*(?:-\s*)?)(?P<ep>\d{1,4})",
        r"(?:v(?P<ver>\d+))?",
        // "Episode 79 - 92 [1080p]", but not "Episode 5 - 100 Years" or "Life: Episode 0 - 01"
        r"(?:(?:[-~]|\s+(?:&|to)\s+|(?<!\s0)\s+-\s+(?=\d{1,4}\s*(?:\x00|$)))(?:E(?:P|pisode)?\.?\s*)?(?P<last>\d{1,4}))?(?!\w)",
    );
    /// "第05话", "#05", "#01v2", "#1-4"; "Show #1 05" is episode 5 of "Show #1".
    EPISODE_MARK: Search = r"(?:第\s*|#\s*)(?!\d+\s+0\d)(?P<ep>\d{1,4})(?:v(?P<ver>\d+))?(?:[-~](?P<last>\d{1,4}))?(?:\s*[话話集回]|(?!\w))";
    /// "Vol 2 06 Title": the number after a disc is the episode.
    VOLUME_EPISODE: Search = r"(?i)\bVol(?:ume)?\.?\s*\d+\s+(?P<ep>0\d|[1-9]\d)(?!\w)";
    DASH_EPISODE: Search = concat!(dash_head!(), r"(?:\s*[-~+&]\s*(?P<last>\d{1,4})(?:[a-c]|v\d+)?)?(?![\w.])");
    DASH_SINGLE: Search = concat!(dash_head!(), r"(?![\w.])");
    /// "Title  -011 - Subtitle", "Title-01", "Title-0704": the dash is glued to a zero-padded number,
    /// which keeps "-2000" and "-1" out.
    GLUED_DASH_EPISODE: Search = r"(?<=[\sA-Za-z])[-~](?P<ep>0\d{1,3})(?=\s|$)";
    /// "Ep.22", "E08", "Episode 23" or "Ep.26.Sp.02.END" at the very end of what follows the
    /// technical words.
    LATE_EPISODE: Search = r"(?i)(?<!\w)(?:E|EP|Episode)\.?\s?(?P<ep>\d{1,3})(?:\s+(?:END|FIN|FINAL|SP\.?\s?\d{1,2}))*\s*$";

    // Without a marker: a bracketed "[05]" or "[01-12]"; a bare number after a bracket
    // ("(2023) 153 (1080p)"); a zero-padded number ending the title ("Title 05"); a leading
    // "01 - Title".
    /// "[05]", "[01-12]", "[Ep.24]", "[20 of 25]", "[24(END)]", and "[02(14)]", the season's own
    /// number with the absolute one in parentheses.
    BRACKETED_EPISODE: Full = concat!(
        r"(?i)(?:E(?:p|pisode)?\.?\s*)?(?P<ep>\d{1,4})(?:v\d+)?(?:\s*[-~]\s*(?P<last>\d{1,4}))?(?:\s+of\s+\d+)?",
        r"(?:\s*\(?(?:END|FIN|FINAL)\)?)?(?:\((?:(?P<absolute>\d{1,4})|(?P<kind>OVA|OAD|SP))\))?",
    );
    /// "[01-24TV全集+SP]", "(Episodes 001-750, Movies 1-12)": a range and what else the pack holds.
    GROUP_RANGE: Start = r"(?i)(?:E(?:p(?:isode)?s?)?\.?\s*)?(?P<ep>\d{1,4})\s*[-~]\s*(?P<last>\d{1,4})(?=\s*(?:[+,&]|TV|[全话話集]))";
    /// "[第05话]", "[第1223集 its title]".
    GROUP_MARK: Start = r"第\s*(?P<ep>\d{1,4})(?:[-~](?P<last>\d{1,4}))?\s*[话話集回]";
    /// "(S4-24)": a season's own number next to the absolute one; and "[04x01]".
    GROUP_SEASON_EPISODE: Full = r"(?i)(?:S(?P<season>\d{1,2})\s*[-x]|(?P<other>\d{1,2})x)\s*(?P<ep>\d{1,4})";
    GROUP_FULL_EPISODE: Full = r"(?i)S(?P<season>\d{1,2})E(?P<ep>\d{1,4})";
    AFTER_GAP: Search = r"(?i)\x00\s*(?P<ep>\d{1,4})(?:v\d+)?(?:\s*[-~]\s*(?P<last>\d{1,4}))?(?=\s*(?:\x00|\+|$))";
    /// "Title 05", "Title 225", "Title 111c", "Title 13-15", "Title 603 VOSTFR HD", "Title 05 - 1080p".
    PADDED_EPISODE: Search = concat!(
        r"(?i)(?:(?<=\s)|(?<=[A-Za-z]\.))(?P<ep>0\d{1,3}|[1-9]\d{0,3})[a-c]?(?:\s?v(?:er)?\d+)?(?:[-~](?P<last>\d{1,4}))?",
        r"(?P<more>(?:\s*&\s*\d{1,4}(?:[-~]\d{1,4})?)*)(?:\s+", tail_words!(), r"|-END)*(?:\s?v\d+)?\s*(?:\s-\s*)?(?=\x00|\+\s|$)",
    );
    /// "Detective Conan Movie 26" is part of the title.
    NUMBERED_WORD: Search = r"(?i)\b(?:Movies?|Film|Part|Pt|Vol|Volume|No|Cour)\.?\s*$|&\s*$";
    /// "Frieren 05 - 1000 Years Later": the padded number before a dash.
    PADDED_END: Search = r"(?i)(?<=\S\s)(?P<ep>0\d{1,2})(?:\s?v(?P<ver>\d+))?\s*$";
    LEADING_EPISODE: Start = r"(?i)\s*(?P<ep>0\d{1,3}|[1-9]\d{1,2}|[1-9](?=\s+-\s+))(?:v\d+)?(?:\s+-\s+|\.\s+|(?<=\b0\d)\s+)(?=\S)";
    EPISODE_INDEX: Start = r"\s*\d{3}\.\s";
    /// "Monster 34 - At the End of Darkness", "The Animatrix 08 A Detective Story".
    /// "Mob Psycho 100 - S03" goes on with a season, so the number is the title's.
    TITLE_NUMBER_DASH: Search = r"(?<=\S\s)(?P<ep>0\d{1,2}|[1-9]\d{1,3})(?:v\d+)?\s+-\s+(?=[^\W\d])(?!S(?:eason\s*)?\d)";
    QUOTED_EPISODE: Search = r#"(?<=\S\s)(?P<ep>0\d{1,2}|[1-9]\d{1,2})\s+['\"“](?P<title>.+?)['\"”](?:\s*(?:$|\x00))"#;
    PADDED_WORDS: Search = r"(?<=\S\s)(?P<ep>0\d{1,2})\s+(?=[A-Z])";
    LONE_NUMBER: Full = r"(?i)(?P<ep>\d{1,4})(?:v\d+)?";

    SEASONS: Search = concat!(r"(?i)(?<![0-9](?:st|nd|rd|th)\s)\b", several_seasons!());
    /// Not after an ordinal: "2nd Season 13" is the second season's thirteenth episode. "s01s02" is
    /// the last season of a pack.
    SEASON: Search = concat!(
        r"(?i)(?<![0-9](?:st|nd|rd|th)\s)\b", season_words!(), r"(?P<n>\d{1,2})(?:S(?P<last>\d{1,2}))?",
        r"(?:P(?P<p>\d{1,2})|v\d)?\b(?!\.\d)",
    );
    ENDS_IN_SEASON: Search = r"(?i)(?<!\d(?:st|nd|rd|th)\s)\bSeasons?\s*$";
    SEASON_ORDINAL: Search = r"(?i)\b(?P<n>\d{1,2})(?:st|nd|rd|th)\s+Season\b(?!:\s*\w)";
    SEASON_CJK: Search = r"第\s*(?P<n>[一二三四五六七八九十\d]+)\s*[季期]|(?P<k>\d+)\s*[期기]";
    SEASON_ROMAN: Search = r"(?<!\bLupin)(?<!\bAct)(?<!\bPart)(?<!\bPt)(?<!\bPart\.)(?<!\bPt\.)(?:\s+|-)(?P<roman>II|III|IV)\s*$";
    PART: Search = r"(?i)\b(?:Part|Pt)\.?\s*(?P<n>\d{1,2}|[IVX]{1,4})\b";
    /// A disc's number, never part of the title.
    VOLUME: Search = r"(?i)\b(?:Vol(?:ume)?|Dis[ck])\.?\s*\d+(?:v\d+)?\b";
    /// "Seasons 1-4 + OVA + Junior High" lists more releases, "Norn9 - Norn + Nonetto" is one title.
    PLUS: Search = r"\s\+\s(?=\d|S\d|OVA|ONA|OAD|Special|Movie|Part|NC(?:OP|ED))";
    YEAR: Search = r"(?<=\s)(?P<year>(?:19[5-9]|20[0-3])\d)(?:\s*-\s*(?:19|20)\d\d)?(?![\w%-])";
    /// "OVA 2", "OVA 11v2", "OVA 01-19".
    FORMAT: Search = r"\b(?P<format>(?i:OVA|OAV|OAD|ONA))(?:\s?(?P<n>\d{1,2})(?:v\d+)?(?:\s?[-~]\s?(?P<last>\d{1,3}))?)?\b";
    /// "- Special 3", "SP05", and "Title Special 1" or "Title SP4" when a number follows.
    SPECIAL: Search = concat!(
        r"(?:(?:^|-|\x00)\s*|(?<=\s)(?=Specials?\s?\d|Special\s+-\s|SP\d{1,3}(?!\d)))(?P<format>Specials?(?!\s+[A-Za-z])|(?i:SPE?)|EX)",
        r"(?:\s?(?P<n>\d{1,3})(?:v\d+)?(?:\s?[-~]\s?(?P<last>\d{1,3}))?)?(?!\w)",
    );

    // Whole bracketed groups that say something about the show.
    /// "(Season 2)", "[S01v3]", "(S2 Part 1)", "(Season 1 | Part 02)".
    GROUP_SEASON: Full = concat!("(?i)", season_words!(), r"(?P<season>\d{1,2})(?:v\d)?(?:\s*\|?\s*(?:Pt|Part)\.?\s*(?P<part>\d{1,2}))?");
    /// "(Season 1-4 + Kanketsu-hen + OVA)", "(Season 1 - 3)": a pack, the last season counts.
    GROUP_SEASONS: Start = concat!("(?i)", several_seasons!());
    GROUP_SPACED_SEASONS: Start = r"(?i)(?:Season|Temporada|Saison|Staffel)\s*\d{1,2}\s*-\s*S?(?P<last>\d{1,2})\b";
    /// "[Season 1 + Specials]", "(S1 Complete)": one season and what comes with it.
    GROUP_SEASON_PACK: Start = concat!("(?i)", season_words!(), r"(?P<season>\d{1,2})(?=\s*(?:[+(\[]|Complete\b))");
    GROUP_YEAR: Full = r"(?P<year>(?:19[5-9]|20[0-3])\d)(?:\s*-\s*(?:19|20)\d\d)?";
    GROUP_FORMAT: Full = r"(?P<format>OVA|OAV|OAD|ONA|TVSP|SP|Specials?)\s*(?P<n>\d{0,2})(?:v\d+)?";
    GROUP_MOVIE: Full = r"(?i)(?:the\s+)?Movie";
    /// Bracketed tags that can't be the title of an all-bracket name.
    TAG: Full = r"(?i)GB|BIG5|CHT|CHS|MP4|MKV|PGS|ASS|AAC|FLAC|OPUS|Multi[- ]?Subs?|Dual[- ]?Audio";

    // What the release itself is made of: checksum, resolution, source, codecs, scene group.
    CRC: Full = r"(?i)[0-9A-F]{8}";
    GLUED_PREFIX: Start = r"[^\s\[\]()]+?[.\s]*(?=\[(?P<group>[^\]]+)\][\s.-]*[A-Za-z])";
    ENCODED: Search = r"(?i)\bencoded\b|\bripped\b|\bsubbed\b";
    RESOLUTION: Search = r"(?i)\b(?:\d{3,4}[pi]|\d{3,4}x\d{3,4}|4K)\b";
    SOURCE: Search = r"(?i)\b(?:UHD|Blu-?Ray|BDRip|BDRemux|BD|WEB-?DL|WEB-?Rip|WEB|HDTV|DVD(?:Rip|Remux)?|Remux|CAM)\b";
    CODEC: Search = r"(?i)\b(?:AAC|FLAC|Opus|AC-?3|DDP?\d?|DTS|TrueHD|PCM|MP3|Vorbis|AV1|VP9|Xvid|JOC)\b|\b\d\.\d\b";
    /// Release notes in brackets; any other bracketed words are an alternative title: "(From the
    /// New World)".
    TAG_WORDS: Search = concat!(
        r"(?i)Dual|Multi(?:ple)?|Audio|Subtitles?|Subbed|Subs?|Japanese|END|Netflix|Eng(?:lish)?|Dub(?:bed|s)?|Batch|Weekly",
        r"|Uncensored|Remaster(?:ed)?|P\d+|Raws?|REPACK\d*|HDR(?:10\+?)?",
        r"|(?:Taiwanese\s+)?Mandarin|Cantonese|Chinese|(?:Matching\s+)?Soft(?=[- ]?Subs?\b)",
        r"|\bv\d+\b|[HS]ardsub|MSubs?|OmeU|OmU|OV|DF|Synchro|VOSTFR|JPN|ENG|ESP|simple|CHT|CHS|BIG5|GB|Baha|MP4|MKV",
    );
    /// "(CA)", "[ES-EN]": the languages of the release.
    LANGUAGES: Full = r"(?:JA|JP|EN|ES|CA|PT|FR|DE|IT|RU|ZH|KO|AR)(?:\s*[-+/,&]\s*(?:JA|JP|EN|ES|CA|PT|FR|DE|IT|RU|ZH|KO|AR))*";
    /// "[国语]", "[中文配音]", "[简繁内封]", "[繁日雙語MP4]": its dub or subtitles; and "[国漫]", a
    /// Chinese show.
    NATIVE_TAG: Full = concat!(
        r"[国國]漫|(?:[国國粤粵台][语語配]|中文|中配)[版配音]*|[简簡繁中日双雙体體]*(?:[内內][封嵌]|外挂|字幕)版?",
        r"|[简簡繁中日英双雙多语語]+(?:MP4|MKV)",
    );
    /// "[BDMV]", "[DVD-RIP JAP HardSub-ITA]", "[RAW]", "[COMPLETE]": what the release is, not who
    /// made it.
    RELEASE_NOTE: Full = concat!(
        r"(?i)(?:(?:BDMV|(?:BD|DVD)[-_ ]?(?:ISO|Rip|Remux|\d{0,2})|(?:SAT|TV|VHS)[-_ ]?Rip|HDTV|VHS|WEB(?:M|-?DL|-?Rip)?",
        r"|Blu-?Ray(?:Rip)?|\d{3,4}p|MKV|MP4|ISO|RAWS?|BATCH|COMPLETE|Official|v\d|(?:Hard|Soft)?Sub(?:s|bed|titles)?|",
        language!(), r")(?:[\s+/_-]+|$))+",
    );
    SCENE_GROUP: Full = r"[A-Za-z][\w-]*";
    TRAILING_GROUP: Search = r"\[(?P<group>[^\[\]]+)\]\s*(?:\[[0-9A-Fa-f]{8}\]\s*)?$";
    /// The right side of "WEB-DL", "Blu-ray", "Dual-Audio", "MSubs-Group" and the like is no group.
    NOT_A_GROUP: Full = r"(?i)DL|Ray|Rip|Audio|Subs?|bits?|AC-?3|JOC|Dual|Multi|Raws?";

    // How a name is prepared and taken apart.
    WRAPPED: Full = r"\s*\[(?P<inner>[^\[\]]+)\]\s*";
    HYPHENS_FOR_SPACES: Search = r"-\d{1,4}-";
    WORD: Search = r"\S+";
    /// Not "NieR:Automata Ver1.1a", but "Show.S01.v2.1080p".
    VERSION: Search = r"(?i)(?:\b|(?<=\d))(?:v|ver\.?\s*|version\s*)(?P<n>\d{1,2})\b(?!\.\d{1,2}(?!\d))";
    REPACK: Search = r"\b(?:(?i:REPACK)(?P<n>\d*)|PROPER)\b";
    /// "Collection" only counts in brackets: titles have the word ("Kantai Collection").
    BATCH: Search = r"(?i)\b(?:batch|complete\s+(?:series|season))\b|[\[(]\s*collection\s*[\])]";
    /// "S02 [2025] COMPLETE", "2nd Season Complete", "[Complete]": a pack. Without a season or year
    /// before it the word is the title's ("Advent Children Complete").
    COMPLETE: Search = concat!(
        r"(?i)(?:\b", season_words!(), r"\d{1,2}(?:\s*-\s*S?\d{1,2})?|\d(?:st|nd|rd|th)\s+Season|\b(?:19[5-9]|20[0-3])\d)",
        r"[\])]?(?:\s*[\[(](?:19|20)\d\d[\])])?(?P<word>\s+Complete)\b(?!\s+(?:Edition|Version))|[\[(]\s*Complete\s*[\])]",
    );
    /// "Movie 01 of 03", "Ep. 03 of 12": the number counts within a set, and the total is never the
    /// episode.
    OF_TOTAL: Search = r"(?i)\b(?P<count>(?:Movie|Film|Ep|Episode|Part)\.?\s*\d{1,3})\s+of\s+\d{1,3}\b";
    /// "[Mites[ Title": a "[" followed by a space is a typo for "]".
    FIRST_GROUP: Start = r"\[(?P<group>[^\[\]]+)(?:\]|\[(?=\s))";
    NOTE_BEFORE_GROUP: Start = r"(?i)\[(?P<note>[^\[\]]+)\](?=\[[^\[\]]*(?:Raws|Subs|字幕[组組])\])";
    FIRST_GROUP_WITH_BRACKET: Start = r"\[(?P<group>[^\]]*)\]";
    UNOPENED_GROUP: Start = r"\s*\]?(?P<group>[^\[\]]+)\]";
    NAME_GOES_ON: Start = r"\s*-\s+[^\W\d_]";
    /// "Season - 02/" and "11.Season.05/" both name a season, not the show.
    SEASON_FOLDER: Search = r"(?i)^\s*(?:\d{1,2}\.)?(?P<season>Season)(?:\s+-\s+|\.)(?=\d)";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkerKind {
    Decimal,
    SeasonEpisode,
    SeasonOva,
    SeasonNumber,
    EpisodeWord,
    Dash,
    Other,
}

/// The earliest one in the text wins, the first listed on a tie.
static MARKERS: [(MarkerKind, &Pattern); 10] = [
    (MarkerKind::Decimal, &DECIMAL_EPISODE),
    (MarkerKind::SeasonEpisode, &SEASON_EPISODE),
    (MarkerKind::SeasonOva, &SEASON_OVA),
    (MarkerKind::Other, &SEASON_X_EPISODE),
    (MarkerKind::SeasonNumber, &SEASON_NUMBER),
    (MarkerKind::EpisodeWord, &EPISODE_WORD),
    (MarkerKind::Other, &EPISODE_MARK),
    (MarkerKind::Other, &VOLUME_EPISODE),
    (MarkerKind::Dash, &DASH_EPISODE),
    (MarkerKind::Other, &GLUED_DASH_EPISODE),
];

struct Marker {
    kind: MarkerKind,
    text: String,
    start: usize,
    end: usize,
    /// None for a decimal episode.
    episode: Option<u32>,
    first: Option<u32>,
    season: Option<u32>,
    /// Where the season of "S2 - 05" ends, which the name keeps.
    season_end: Option<usize>,
    version: Option<u32>,
}

/// One alternative of the name ("Title / Other title - 05") with what was read from it.
#[derive(Default)]
struct Segment {
    title: String,
    /// The title as written, see `Release::name`.
    name: String,
    episode: Option<u32>,
    /// The first episode, when there are several.
    first: Option<u32>,
    /// The episode came from a marker in the text, not a fallback.
    marked: bool,
    version: Option<u32>,
    season: Option<u32>,
    part: Option<u32>,
    year: Option<u32>,
    format: Option<Format>,
    absolute: Option<u32>,
    /// It names more than one season, as a pack does.
    several_seasons: bool,
    extra: bool,
    /// The text after a leading "01 - ", when the name has no title of its own.
    episode_title: String,
    marks: String,
    groups: Vec<String>,
}

/// What a bracketed group is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Crc,
    /// A season, year, format or episode.
    Number,
    Tech,
    Tag,
    Title,
}

/// A title as compared across spellings: no punctuation, spacing or case.
pub(crate) fn fold_title(title: &str) -> String {
    title
        .chars()
        .filter(|&c| is_word(c))
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words of the text with one space between them.
pub(crate) fn single_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_latin(c: char) -> bool {
    matches!(c, 'A'..='Z' | 'a'..='z' | 'À'..='ɏ')
}

fn has_latin(text: &str) -> bool {
    text.contains(is_latin)
}

/// Kana, Chinese characters, Hangul and Arabic.
fn is_native(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{600}'..='\u{6ff}')
}

fn is_hangul(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7af}')
}

/// What can lead up to a title or a marker without being part of it.
fn is_leading(c: char) -> bool {
    matches!(c, ' ' | GAP | '-' | '~' | ':')
}

fn is_noise(c: char) -> bool {
    r#"\/:!*?"<>|._-~[](){}"#.contains(c) || "\0。、・「」『』《》".contains(c)
}

/// Whether anything is left once release notes ("Dual Audio") are taken out.
fn says_more_than_tags(text: &str) -> bool {
    let text = text.trim();
    TAG_WORDS
        .replace_with(text, "")
        .contains(char::is_alphanumeric)
        && !LANGUAGES.is_match(text)
        && !NATIVE_TAG.is_match(text)
        && !RELEASE_NOTE.is_match(text)
}

/// The name and the release notes after it: "Other Name, Dual-Audio, Multi-Subs".
fn split_notes(group: &str) -> (&str, Option<&str>) {
    let mut name = group;
    while let Some((before, _)) = name
        .rsplit_once(", ")
        .filter(|(_, note)| !says_more_than_tags(note))
    {
        name = before;
    }
    let notes = group[name.len()..].trim_start_matches([',', ' ']);
    (name, (!notes.is_empty()).then_some(notes))
}

/// Drops a format word not in capitals that is the title's own word ("Ona - 01", "Sample Show ova
/// no hon").
fn format_word<'t>(found: Option<Found<'t>>, text: &str) -> Option<Found<'t>> {
    let found = found?;
    let format = found.get("format").unwrap_or_default();
    let upper = !format.contains(char::is_lowercase);
    if upper || format.to_lowercase().starts_with("special") {
        return Some(found);
    }
    if text[..found.start()].trim_matches(is_leading).is_empty() {
        return None;
    }
    let rest = text[found.end()..].trim_start();
    let goes_on = found.get("n").is_none()
        && rest.starts_with(|c: char| c.is_ascii_alphabetic())
        && EXTRA.find(rest).is_none_or(|extra| extra.start() > 0);
    (!goes_on).then_some(found)
}

fn roman(numeral: &str) -> Option<u32> {
    let numerals = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
    let index = numerals
        .iter()
        .position(|own| own.eq_ignore_ascii_case(numeral))?;
    u32::try_from(index + 1).ok()
}

fn number(value: &str) -> Option<u32> {
    value.parse().ok().or_else(|| roman(value))
}

fn has_video_extension(name: &str) -> Option<&str> {
    let (stem, extension) = name.rsplit_once('.')?;
    VIDEO_EXTENSIONS
        .iter()
        .any(|own| own.eq_ignore_ascii_case(extension))
        .then_some(stem)
}

/// The name without a known video extension.
pub(crate) fn without_extension(name: &str) -> &str {
    has_video_extension(name).unwrap_or(name)
}

/// The name in one spelling: plain brackets, quotes, dashes, digits and spaces, and no extension.
fn prepare(name: &str) -> String {
    let name: String = if name.is_ascii() {
        name.replace('`', "'")
    } else {
        let spell = |c| match c {
            '\u{3010}' => '[',
            '\u{3011}' => ']',
            '\u{2019}' | '\u{2018}' | '`' | '\u{b4}' => '\'',
            '\u{301c}' => '~',
            '\u{2044}' => ' ',
            '\u{a789}' | '\u{2236}' => ':',
            '\u{2010}'..='\u{2014}' | '\u{2212}' => '-',
            other => other,
        };
        // "∬" is the season in "Go-toubun no Hanayome ∬", and no two "∫"
        let parts = name
            .split('∬')
            .map(|part| part.chars().map(spell).nfkc().map(spell).collect());
        parts.collect::<Vec<String>>().join("∬")
    };
    let mut name = without_extension(&name);
    // "[Group Show Name 05 1080p]": the whole name in one bracket
    let wrapped = WRAPPED.find(name);
    if let Some(inner) = wrapped.as_ref().and_then(|found| found.get("inner")) {
        name = inner;
    }
    // "toradora!-03-your-song": hyphens for spaces
    if !name.contains([' ', '[']) && HYPHENS_FOR_SPACES.is_match(name) {
        return name.replace('-', " - ").replace('_', " ");
    }
    spaced(name)
}

/// The name with underscores as spaces, but for one that belongs to the title: the only one
/// outside brackets, between words that spaces separate ("SAC_2045 - 05", "Ranma 1_2 (2024)").
fn spaced(name: &str) -> String {
    if !name.contains('_') {
        return name.to_owned();
    }
    let (mut outside, mut marks, mut depth) = (String::new(), Vec::new(), 0u32);
    for (at, c) in name.char_indices() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            _ => {
                outside.push(c);
                if c == '_' {
                    marks.push(at);
                }
            }
        }
    }
    let own = match marks.as_slice() {
        &[at] if outside.trim().contains(char::is_whitespace) => {
            let glued = name[..at].ends_with(char::is_alphanumeric)
                && name[at + 1..].starts_with(char::is_alphanumeric);
            glued.then_some(at)
        }
        _ => None,
    };
    // A group keeps its own spelling: "[A_B]_Show_-_05"
    let group = if name.starts_with('[') {
        name.find(']').unwrap_or(0)
    } else {
        0
    };
    let kept = |at: usize| at < group || Some(at) == own;
    name.char_indices()
        .map(|(at, c)| if c == '_' && !kept(at) { ' ' } else { c })
        .collect()
}

/// The version of a release that doesn't give it with the episode.
fn release_version(text: &str) -> Option<u32> {
    if let Some(found) = VERSION.find(text) {
        return found.number("n");
    }
    let repack = REPACK.find(text)?;
    let again = repack.get("n").and_then(|digits| digits.parse().ok());
    Some(again.map_or(2, |n: u32| n.saturating_add(1)))
}

/// Dots separate words in scene names ("Clannad.2007.S01E01"), but not in "Dr. Stone".
fn unscene(text: &str) -> String {
    let dots = |text: &str| text.matches('.').count();
    if dots(text) < 2 {
        return text.to_owned();
    }
    WORD.replace(text, |word| {
        let word = word.text();
        if dots(word) < 2 {
            return word.to_owned();
        }
        // "Title.12.5.1080p" keeps the dot of its episode
        let decimal = DECIMAL_EPISODE
            .find(word)
            .and_then(|found| found.span("dec"))
            .map(|(digit, _)| digit - 1);
        word.char_indices()
            .map(|(at, c)| {
                if c == '.' && Some(at) != decimal {
                    ' '
                } else {
                    c
                }
            })
            .collect()
    })
}

/// Takes the release group, then swaps every bracketed group for a gap and returns their contents.
fn extract_groups(text: &str) -> (String, Vec<String>, Option<String>) {
    let mut text = text.trim();
    let mut release_group = None;
    let some = |group: &str| (!group.trim().is_empty()).then(|| group.trim().to_owned());
    // "EvoBot.[Group] Title", "37 [Group] Title": something glued before the group is no part of
    // the name
    if let Some(glued) = GLUED_PREFIX.find(text) {
        if kind_of(glued.get("group").unwrap_or_default()) == Kind::Title {
            text = &text[glued.end()..];
        }
    }
    // "[1080P][DBD-Raws][Title]"
    if let Some(note) = NOTE_BEFORE_GROUP.find(text) {
        if RELEASE_NOTE.is_match(note.get("note").unwrap_or_default()) {
            text = &text[note.end()..];
        }
    }
    if text.starts_with('[') {
        if let Some(found) = FIRST_GROUP
            .find(text)
            .or_else(|| FIRST_GROUP_WITH_BRACKET.find(text))
        {
            let first = found.get("group").unwrap_or_default().trim();
            let others = [&BRACKETED_EPISODE, &GROUP_SEASON_EPISODE, &RELEASE_NOTE];
            if !others.iter().any(|pattern| pattern.is_match(first)) {
                release_group = some(first);
                text = &text[found.end()..];
            }
        }
    } else if let Some(broken) = UNOPENED_GROUP.find(text) {
        // "]group] Title"
        release_group = broken.get("group").and_then(some);
        text = &text[broken.end()..];
    }
    let mut groups: Vec<String> = Vec::new();
    let mut text = text.to_owned();
    while BRACKET.is_match(&text) {
        // Brackets of one kind inside each other, "(Show (2024) 2nd Season)", go from the inside
        // out: what the last round took from a bracket goes back into it
        let (mut taken, mut outer, mut read) = (groups.into_iter(), Vec::new(), 0);
        let filled = BRACKET.replace(&text, |found| {
            let before = text[read..found.start()].matches(GAP).count();
            outer.extend(taken.by_ref().take(before));
            read = found.end();
            let whole = found.text();
            let mut group = String::new();
            for c in whole[1..whole.len() - 1].chars() {
                match (c == GAP).then(|| taken.next()).flatten() {
                    Some(inner) => group.extend(["(", inner.as_str(), ")"]),
                    None => group.push(c),
                }
            }
            outer.push(group);
            GAP.to_string()
        });
        outer.extend(taken);
        (text, groups) = (filled, outer);
    }
    (text, groups, release_group)
}

/// The " - 05" that ends the title.
///
/// A number followed by words belongs to the title when another one follows ("Fairy Tail - 100
/// Years Quest - 05"), and a spaced range must end the text ("Naruto - 116 - 360 Degrees" is
/// episode 116).
fn dash_match(text: &str) -> Option<Found<'_>> {
    let (mut settled, mut first) = (None, None);
    let ends_text = |found: &Found<'_>| {
        let rest = text[found.end()..].trim_start();
        rest.is_empty() || rest.starts_with([GAP, '+'])
    };
    let mut from = 0;
    while let Some(mut found) = DASH_EPISODE.find_from(text, from) {
        from = found.end();
        if let (Some((last, _)), Some((_, episode))) = (found.span("last"), found.span("ep")) {
            let between = &text[episode..last];
            // "Title - 2 - 05", "Title - 2024 - 05": the first number is the title's
            if ends_text(&found) && between == " - " && !is_padded(&found) {
                from = episode;
                continue;
            }
            if !ends_text(&found) && between.contains(char::is_whitespace) {
                let start = found.start();
                found = DASH_SINGLE
                    .find_from(text, start)
                    .filter(|single| single.start() == start)
                    .unwrap_or(found);
            }
        }
        // "- 3-nen Z-gumi - 02": a hyphen glued to a word goes on with the title
        let mut rest = text[found.end()..].trim_start().chars();
        let title_ends =
            matches!(rest.next(), Some('-' | '~')) && !rest.next().is_some_and(char::is_alphabetic);
        // "Show - 100 - The Movie - 05", "Ranma - 1-2 - 05": unless padded, a number that ends the
        // text outranks it
        if ends_text(&found) || (title_ends && is_padded(&found)) {
            return Some(found);
        }
        if title_ends {
            settled = settled.or(Some(found));
        } else {
            first = first.or(Some(found));
        }
    }
    settled.or(first)
}

/// "05", and not "5" or "100".
fn is_padded(found: &Found<'_>) -> bool {
    found.get("ep").is_some_and(|ep| ep.starts_with('0'))
}

/// The "S2 - 05" of the text, and not the seasons of "Season 1-4" or the year of "Season 1 2026".
fn season_number(text: &str) -> Option<Found<'_>> {
    let several = |found: &Found<'_>| {
        SEASONS
            .find_from(text, found.start())
            .is_some_and(|seasons| seasons.start() == found.start())
    };
    let dated = |found: &Found<'_>| {
        found.get("ep").is_some_and(|digits| digits.len() == 4)
            && found.number("ep").is_some_and(is_year_like)
    };
    SEASON_NUMBER
        .find_all(text)
        .into_iter()
        .find(|found| !several(found) && !dated(found))
}

fn find_marker(text: &str) -> Option<Marker> {
    let mut best: Option<(MarkerKind, Found<'_>)> = None;
    for &(kind, pattern) in &MARKERS {
        let found = match kind {
            MarkerKind::Dash => dash_match(text),
            MarkerKind::SeasonNumber => season_number(text),
            _ => pattern.find(text),
        };
        if let Some(found) = found {
            if best
                .as_ref()
                .is_none_or(|(_, best)| found.start() < best.start())
            {
                best = Some((kind, found));
            }
        }
    }
    let (mut kind, mut found) = best?;
    // "Ordinary Life: Episode 0 - 01": the title's own number
    if kind == MarkerKind::EpisodeWord && found.number("ep") == Some(0) {
        let later = [
            (MarkerKind::SeasonNumber, &SEASON_NUMBER),
            (MarkerKind::Dash, &DASH_EPISODE),
        ];
        let later = later
            .iter()
            .find_map(|&(kind, pattern)| Some((kind, pattern.find_from(text, found.end())?)));
        if let Some(later) = later {
            (kind, found) = later;
        }
    }
    if kind == MarkerKind::Dash {
        let rest = text[found.end()..].trim_start();
        let words = rest.starts_with(char::is_alphabetic);
        let later = |pattern: &'static Pattern| pattern.find_from(text, found.end());
        let ends = |later: &Found<'_>| text[later.end()..].trim_matches([' ', GAP]).is_empty();
        let better = if let Some(later) = later(&SEASON_EPISODE).filter(|_| words) {
            // "Fairy Tail - 100 Years Quest - S01E01": a number followed by words is part of the
            // title when a real marker follows
            Some((MarkerKind::SeasonEpisode, later))
        } else if words {
            // "Frieren 05 - 1000 Years Later"
            PADDED_END
                .find(&text[..found.start()])
                .map(|number| (MarkerKind::Other, number))
        } else {
            // "Show - 2 - Arc E05"
            later(&EPISODE_WORD)
                .filter(|later| !is_padded(&found) && ends(later))
                .map(|later| (MarkerKind::EpisodeWord, later))
        };
        if let Some(better) = better {
            (kind, found) = better;
        }
    }
    Some(Marker {
        kind,
        text: found.text().trim().to_owned(),
        start: found.start(),
        end: found.end(),
        episode: match kind {
            MarkerKind::Decimal => None,
            _ => found.number("last").or_else(|| found.number("ep")),
        },
        first: first_of_range(&found),
        season: found.number("season"),
        season_end: found
            .span("season")
            .filter(|_| kind == MarkerKind::SeasonNumber)
            .map(|(_, end)| end),
        version: found.number("ver"),
    })
}

/// "(Season 1-4 + OVA)", "[S1 Complete]": a bracket that lists what a pack holds.
fn is_season_pack(group: &str) -> bool {
    seasons_of_pack(group).is_some() || GROUP_SEASON_PACK.is_match(group)
}

/// The last season of "(Season 1-4 + OVA)".
fn seasons_of_pack(group: &str) -> Option<u32> {
    GROUP_SEASONS
        .find(group)
        .or_else(|| GROUP_SPACED_SEASONS.find(group))?
        .number("last")
}

fn kind_of(group: &str) -> Kind {
    let group = group.trim();
    let whole = [
        &GROUP_YEAR,
        &GROUP_SEASON,
        &GROUP_FORMAT,
        &GROUP_MOVIE,
        &BRACKETED_EPISODE,
        &GROUP_RANGE,
        &GROUP_MARK,
        &GROUP_SEASON_EPISODE,
    ];
    if CRC.is_match(group) {
        Kind::Crc
    } else if is_season_pack(group) || whole.iter().any(|pattern| pattern.is_match(group)) {
        Kind::Number
    } else if [&TECH, &RESOLUTION, &SOURCE, &CODEC]
        .iter()
        .any(|pattern| pattern.is_match(group))
    {
        Kind::Tech
    } else if says_more_than_tags(group) {
        Kind::Title
    } else {
        Kind::Tag
    }
}

/// The group of a scene name, after the last dash of the technical tail: "H.264-GRP".
fn scene_group(free: &str) -> Option<String> {
    let tail = &free[TECH.find(free)?.start()..];
    let end = ALTERNATIVES
        .find(tail)
        .map_or(tail.len(), |found| found.start())
        .min(tail.find(GAP).unwrap_or(tail.len()));
    let (_, mut group) = tail[..end].split_whitespace().last()?.split_once('-')?;
    // "WEB-DL-GRP"
    while let Some((_, rest)) = group
        .split_once('-')
        .filter(|(word, _)| NOT_A_GROUP.is_match(word))
    {
        group = rest;
    }
    (SCENE_GROUP.is_match(group)
        && !NOT_A_GROUP.is_match(group)
        && !TECH.find(group).is_some_and(|tech| tech.text() == group))
    .then(|| group.to_owned())
}

/// The group in the last brackets: "Show E05 1080p [GRP]".
fn trailing_group(text: &str) -> Option<String> {
    if text.trim_start().starts_with('[') {
        return None;
    }
    let found = TRAILING_GROUP.find(text)?;
    let group = found.get("group")?.trim();
    (kind_of(group) == Kind::Title && has_latin(group)).then(|| group.to_owned())
}

fn is_resolution(value: u32) -> bool {
    matches!(value, 360 | 480 | 540 | 576 | 720 | 1080 | 1440 | 2160)
}

/// A year, or the one a title is set in: "SAC_2045", "Yamato 2202".
fn is_year_like(value: u32) -> bool {
    (1950..=2299).contains(&value)
}

/// The episode of a number on its own, unless it is more likely a resolution or a year. The last of
/// a range is no resolution ("1-720"), unless the first is one too.
fn bare_episode(found: &Found<'_>) -> Option<u32> {
    let value = found.number("last").or_else(|| found.number("ep"))?;
    let four_digits = found.get("ep").is_some_and(|digits| digits.len() == 4);
    let resolution = is_resolution(value) && first_of_range(found).is_none_or(is_resolution);
    (!resolution && !(four_digits && is_year_like(value))).then_some(value)
}

/// The first number of a range that goes up.
fn first_of_range(found: &Found<'_>) -> Option<u32> {
    let first = found.number("ep")?;
    (found.number("last")? > first && first > 0).then_some(first)
}

/// The last episode and the first of the first group that holds a number.
fn group_episode(groups: &[String]) -> Option<(u32, Option<u32>)> {
    groups.iter().find_map(|group| {
        let group = group.trim();
        let found = BRACKETED_EPISODE
            .find(group)
            .or_else(|| GROUP_RANGE.find(group))
            .or_else(|| GROUP_MARK.find(group))?;
        Some((bare_episode(&found)?, first_of_range(&found)))
    })
}

fn last_season(found: &Found<'_>) -> Option<u32> {
    found.number("last").or_else(|| found.number("n"))
}

fn cjk_season(found: &Found<'_>) -> Option<u32> {
    let value = found.get("n").or_else(|| found.get("k"))?;
    value.parse().ok().or_else(|| {
        let index = "一二三四五六七八九十"
            .chars()
            .position(|digit| value.chars().eq([digit]))?;
        u32::try_from(index + 1).ok()
    })
}

/// Flattens punctuation the way AniList's search expects and keeps Latin words over CJK ones.
///
/// Keeps a single Latin title ("Title 标题") or a repeated one. "Re ゼロから始める異世界生活 2nd
/// season" is one native title, and without its Japanese words it finds another show.
fn clean_title(text: &str) -> String {
    let title = SYLLABLE_BREAK.replace_with(text.trim(), "");
    let title = PREFIX.replace_with(&title, "").replace(is_noise, " ");
    let title = single_spaced(&title);
    let mut title = single_spaced(&DUB_TAG.replace_with(title.trim_matches([' ', ',']), " "));
    if !title.contains(is_word) {
        return String::new(); // "★"
    }
    if title.contains(is_native) && !title.contains(is_hangul) {
        let words: Vec<&str> = title.split(' ').collect();
        let latin: Vec<usize> = (0..words.len())
            .filter(|&i| !words[i].contains(is_native))
            .collect();
        if let (Some(&start), Some(&end)) = (latin.first(), latin.last()) {
            // "BanG Dream 梦想妄想世界 BanG Dream YUME∞MITA": the second spelling repeats the prefix.
            if start == 0 && end == words.len() - 1 {
                let first = words.iter().position(|word| word.contains(is_native));
                let second = latin.iter().copied().find(|&i| Some(i) > first);
                if let (Some(first), Some(second)) = (first, second) {
                    let suffix = words[second..].join(" ");
                    if first >= 2
                        && words[second..].starts_with(&words[..first])
                        && !suffix.contains(is_native)
                    {
                        return TRAILING.replace_with(&suffix, "");
                    }
                }
            }
            // "Re" alone is not a title: the Japanese words make it one
            let kept = words[start..=end].join(" ");
            if end - start + 1 == latin.len() && kept.chars().filter(|&c| is_latin(c)).count() > 2 {
                title = kept;
            }
        }
    }
    TRAILING.replace_with(&title, "")
}

/// The first of a show's names around its native one: "Renegade Immortal - 仙逆 - Xian Ni".
fn first_spelling(words: &str) -> &str {
    let mut names = words.split(" - ");
    let first = names.next().unwrap_or_default();
    let native = names.next().unwrap_or_default();
    let spelled = |name: &str| has_latin(name) && !name.contains(is_native);
    let several = spelled(first)
        && native.contains(is_native)
        && !has_latin(native)
        && names.next().is_some_and(spelled);
    if several { first } else { words }
}

/// The name without what set it apart from the rest.
fn clean_name(name: &str) -> String {
    let mut name = TRAILING.replace_with(&single_spaced(name), "");
    let complete = COMPLETE.find(&name).and_then(|found| found.span("word"));
    if let Some((at, _)) = complete {
        name.truncate(at);
    }
    let name =
        name.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '~' | '#' | '_' | ':'));
    name.to_owned()
}

/// Where the gaps are in the text.
fn gaps(text: &str) -> Vec<usize> {
    text.match_indices(GAP).map(|(at, _)| at).collect()
}

/// The brackets that belong to the title: attached to a word ("Mezzo(DSA)") or followed by more of
/// it.
fn kept_groups(region: &str, groups: &[String]) -> Vec<usize> {
    let positions = gaps(region);
    let belongs = |index: usize| {
        let position = positions[index];
        let end = positions.get(index + 1).copied().unwrap_or(region.len());
        let after = region[position + 1..end].trim_matches(is_leading);
        // "Nekomonogatari (Kuro) 01": a lone word before the episode tells two shows apart
        let lone_word = || {
            let word = groups[index].trim();
            let digits = after.chars().take_while(char::is_ascii_digit).count();
            !word.is_empty()
                && word.chars().all(|c| c.is_ascii_alphabetic())
                && (1..=4).contains(&digits)
                && !after[digits..].starts_with(is_word)
        };
        let title_goes_on = || {
            after.starts_with(is_latin)
                && says_more_than_tags(after)
                && !GROUP_FORMAT.is_match(after.trim())
        };
        region[..position].ends_with(char::is_alphanumeric) || title_goes_on() || lone_word()
    };
    (0..positions.len().min(groups.len()))
        .filter(|&index| kind_of(&groups[index]) == Kind::Title && belongs(index))
        .collect()
}

/// Reads one alternative: where the title ends, and the markers before and after it.
fn analyse(part: &str, groups: &[String], folder: bool) -> Segment {
    let mut segment = Segment {
        groups: groups.to_vec(),
        ..Segment::default()
    };
    let head = TECH.find(part).map_or(part.len(), |tech| tech.start());
    let (head, tail) = part.split_at(head);
    let head = &head[..LANGUAGE_NOTE
        .find(head)
        .map_or(head.len(), |note| note.start())];
    let movie = MOVIE.find(head).map(|movie| movie.start());
    let text = MOVIE.replace_with(head, " ");
    let text = text.as_str();

    let marker = find_marker(text);
    let region = marker.as_ref().map_or(text, |marker| &text[..marker.start]);
    // "Show + NCOP", "(Movies + NCOP & NCED)": extras that come with the rest
    let own = |text: &str| {
        EXTRAS_TOO
            .find(text)
            .map_or(text.len(), |extras| extras.start())
    };
    segment.extra = EXTRA_TOKEN.is_match(&text[..own(text)])
        || EXTRA_TAIL.is_match(text)
        || EXTRA_PHRASE.is_match(region)
        || (marker.is_none() && TRAILER_TAIL.is_match(text))
        || groups.iter().any(|group| {
            let group = &group[..own(group)];
            // The checksum "[ED075920]" is no ending
            !CRC.is_match(group.trim())
                && (EXTRA.is_match(group)
                    || EXTRA_GROUP.is_match(group.trim())
                    || EXTRA_GROUP_WORD.is_match(group))
        });
    if let Some(marker) = &marker {
        segment.marked = true;
        segment.episode = marker.episode;
        segment.first = marker.first;
        segment.season = marker.season;
        segment.version = marker.version;
        if marker.kind == MarkerKind::SeasonOva {
            segment.format = SEASON_OVA
                .find(&marker.text)
                .and_then(|found| found.get("format").map(Format::written));
        }
    }

    // Where the title stops: the earliest marker, season, part, year, format or bracketed group
    let start = region.len() - region.trim_start_matches(is_leading).len();
    let kept = kept_groups(region, groups);
    let gaps = gaps(region);
    let gap_after = |from: usize| {
        gaps.iter()
            .enumerate()
            .find(|(index, at)| **at >= from && !kept.contains(index))
            .map(|(index, &at)| (index, at))
    };
    let gap = gap_after(start);
    let mut bracket_stop = gap.map(|(_, at)| at);
    let plus_stop = PLUS.find(region).map(|found| found.start());
    let extra_stop = EXTRA.find(region).map(|found| found.start());
    let (mut season_stop, mut roman_at) = (None, None);
    // "S01+02 - Other Title Season 1 & 2": the first one, or both where they start together
    let season = SEASON.find(region);
    let several = SEASONS.find(region).filter(|several| {
        let start = season.as_ref().map(Found::start);
        start.is_none_or(|start| several.start() <= start)
    });
    segment.several_seasons = several.is_some();
    if let Some(found) = SEASON_ORDINAL.find(region).or(several).or(season) {
        segment.season = segment.season.or_else(|| last_season(&found));
        // "S01P02"
        segment.part = found.number("p");
        season_stop = Some(found.start());
    } else if let Some(found) = SEASON_CJK.find(region) {
        segment.season = segment.season.or_else(|| cjk_season(&found));
        season_stop = Some(found.start());
    } else if let Some(found) = SEASON_ROMAN.find(region) {
        // "Show II S05E09": a numeral that isn't the marker's season is the title's
        let numeral = found.get("roman").and_then(roman);
        if segment.season.is_none() || segment.season == numeral {
            segment.season = numeral;
            season_stop = Some(found.start());
            roman_at = season_stop;
        }
    }
    let mut part_stop = None;
    if let Some(found) = PART.find(region) {
        segment.part = found.get("n").and_then(number);
        part_stop = Some(found.start());
    }
    let volume_stop = VOLUME.find(region).map(|found| found.start());
    let mut year_stop = None;
    if let Some(found) = YEAR.find(region) {
        if !region[..found.start()].trim().is_empty() {
            segment.year = found.number("year");
            year_stop = Some(found.start());
        }
    }
    let pack = PACK.find(text).map(|found| found.start());
    let named = &text[..pack.unwrap_or(text.len())];
    let named_region = &region[..pack.unwrap_or(region.len()).min(region.len())];
    // Looks past the region's end, for the dash of "Special - 01"
    let special = SPECIAL
        .find(named)
        .filter(|found| found.start() < named_region.len());
    let mut format_stop = None;
    let mut format_found = format_word(FORMAT.find(named), named);
    if let Some(found) = &format_found {
        segment.format = found.get("format").map(Format::written);
        format_stop = Some(found.start()).filter(|&at| at < region.len());
    } else if let Some(found) = format_word(special, named_region) {
        // "Magic Should Be Special 2023 S02E04": a season's episode is no special, so the word is
        // the title's
        let of_a_season = marker
            .as_ref()
            .is_some_and(|marker| marker.season.is_some_and(|season| season > 0));
        if !(of_a_season && found.get("n").is_none() && found.start() > start) {
            segment.format = found.get("format").map(Format::written);
            format_stop = Some(found.start());
        }
        format_found = Some(found);
    }
    let marker_after = |at: usize| {
        marker
            .as_ref()
            .is_none_or(|marker| marker.episode.is_none() || marker.start >= at)
    };
    if segment.format.is_none() && movie.is_some_and(marker_after) {
        segment.format = Some(Format::Movie);
    }

    let mut fallback_stop = None;
    if !segment.marked && !folder {
        fallback_stop = fall_back(&mut segment, text, region, format_found.as_ref());
    }
    if let Some(title_end) = fallback_stop {
        // "Show 01 - Hitagi Crab, Part 1": a part after the episode belongs to the episode's title
        if part_stop.is_some_and(|at| at > title_end) {
            segment.part = None;
            part_stop = None;
        }
        // "Show 02 - East Side Showdown II": and so does a Roman numeral
        if roman_at.is_some_and(|at| at > title_end) {
            segment.season = None;
            season_stop = None;
        }
        // "Show 01v2 - Death Race 2010": and so does a year
        if year_stop.is_some_and(|at| at > title_end) && title_end > start {
            segment.year = None;
            year_stop = None;
        }
        // "Show (1999) - Greed Island Final 08": the name goes on after its year
        if let Some((index, at)) = gap.filter(|&(_, at)| at < title_end) {
            let year = groups
                .get(index)
                .is_some_and(|group| GROUP_YEAR.is_match(group.trim()));
            if year && NAME_GOES_ON.is_match(&region[at + 1..]) {
                bracket_stop = gap_after(at + 1).map(|(_, later)| later);
            }
        }
    }

    // "Show.S01.BDRip.Group.Ep.22": the episode written after the technical words, which the search
    // above never reads
    if segment.episode.is_none() && !folder {
        segment.episode = LATE_EPISODE.find(tail).and_then(|late| late.number("ep"));
    }

    let stops = [
        bracket_stop,
        plus_stop,
        extra_stop,
        season_stop,
        part_stop,
        volume_stop,
        year_stop,
        format_stop,
        fallback_stop,
    ];
    let cut = stops
        .into_iter()
        .flatten()
        .fold(region.len(), usize::min)
        .max(start);
    let mut words = String::new();
    for (at, c) in region[start..cut].char_indices() {
        let index = gaps.iter().position(|&gap| gap == start + at);
        match index.filter(|index| c == GAP && kept.contains(index)) {
            Some(index) => words.extend([" ", groups[index].as_str(), " "]),
            None => words.push(c),
        }
    }
    let written = |index: usize| {
        let year = |group: &String| group.len() == 4 && GROUP_YEAR.is_match(group);
        kept.contains(&index) || groups.get(index).is_some_and(year)
    };
    let mut name_end = [plus_stop, extra_stop, format_stop, fallback_stop]
        .into_iter()
        .flatten()
        .min()
        .or(marker.as_ref().and_then(|marker| marker.season_end))
        .unwrap_or(region.len())
        .max(start);
    let mut name = String::new();
    for (index, &at) in gaps.iter().enumerate() {
        if (start..name_end).contains(&at) && !written(index) {
            name_end = at;
        }
    }
    for (at, c) in text[start..name_end].char_indices() {
        match gaps.iter().position(|&gap| gap == start + at) {
            Some(index) => name.extend([" (", groups[index].trim(), ") "]),
            None => name.push(c),
        }
    }
    // "Title.S01E01": the dot belongs to neither
    if name_end == region.len() && marker.is_some() {
        name.truncate(name.trim_end_matches('.').len());
    }
    segment.name = clean_name(&name);
    let words = first_spelling(&words);
    segment.marks = TITLE_MARKS
        .find(words)
        .and_then(|found| found.get("marks").map(str::to_owned))
        .unwrap_or_default();
    segment.title = clean_title(words);
    let gundam = |title: &str| title.to_lowercase().split(' ').any(|word| word == "gundam");
    if let Some(rest) = segment.title.strip_prefix("MS ") {
        if gundam(rest) {
            segment.title = format!("Mobile Suit {rest}");
        }
    }
    if folder {
        segment.title = PACK_SUFFIX.replace_with(&segment.title, "");
    }
    // "Dragon Ball - COMPLETE (001-153)"
    if segment.first.is_some() {
        for own in [&mut segment.title, &mut segment.name] {
            *own = COMPLETE_TAIL.replace_with(own, "");
        }
    }
    let format_tail = FORMAT_TAIL
        .find(&segment.title)
        .map(|found| (found.start(), found.get("tv").is_some()));
    if let Some((at, tv)) = format_tail {
        segment.title = TRAILING.replace_with(&segment.title[..at], "");
        let format = if tv { Format::Tv } else { Format::Movie };
        segment.format = segment.format.or(Some(format));
    }
    if !folder && segment.episode.is_none() && segment.season.is_none() {
        let named_movie = NAMED_MOVIE.is_match(region).then_some(Format::Movie);
        segment.format = segment.format.or(named_movie);
    }
    if !folder {
        // "Jetix Opening" is an extra, but "Happy Ending" and "Grand Opening - 05" are titles
        let of_the_title = |word: &str| match word.to_lowercase().as_str() {
            "opening" => segment.marked,
            "ending" => segment.marked || !segment.name.to_lowercase().ends_with("- ending"),
            _ => false,
        };
        let extra_title = EXTRA_TITLE
            .find(&segment.title)
            .filter(|found| !of_the_title(found.text()))
            .map(|found| found.start());
        if let Some(at) = extra_title {
            segment.extra = true;
            segment.title = segment.title[..at].trim().to_owned();
            let at = EXTRA_TITLE.find(&segment.name).map(|found| found.start());
            segment.name.truncate(at.unwrap_or(segment.name.len()));
            segment.name = clean_name(&segment.name);
        }
    }
    if let Some(marker) = &marker {
        // "Clannad Episode 49 OVA2 Another World Kyou Chapter": a disc's number, then the OVA's own
        // title
        if matches!(segment.format, Some(Format::Ova | Format::Ona)) {
            if let Some(found) = FORMAT.find(text).filter(|at| at.start() >= marker.start) {
                let after = text[found.end()..].split(GAP).next().unwrap_or_default();
                let own_title = clean_title(after);
                if has_latin(&own_title) {
                    segment.title = format!("{} {own_title}", segment.title);
                    segment.name = format!("{} {own_title}", segment.name);
                    segment.episode = Some(1);
                }
            }
        }
        // "[Group] [Oshi no Ko] - 01": the title is the bracket before the marker
        if segment.title.is_empty() && !gaps.is_empty() {
            let before = &groups[..gaps.len().min(groups.len())];
            segment.name = title_from_groups(before);
            if segment.name.is_empty() {
                // "[Group] 【推しの子】 - 05"
                let last = before.iter().rfind(|group| kind_of(group) == Kind::Title);
                segment.name = last.map(|group| clean_title(group)).unwrap_or_default();
            }
            let (title, season, part) = strip_season(&segment.name);
            segment.title = title;
            segment.season = segment.season.or(season);
            segment.part = segment.part.or(part);
        }
        let rest = text[marker.end..].trim_start();
        let word = marker.text.to_lowercase();
        if segment.title.is_empty()
            && ["episode", "episódio", "épisode"]
                .iter()
                .any(|own| word.starts_with(own))
            && !rest.starts_with(['-', '~', ':', GAP])
        {
            segment.episode_title = clean_title(rest.split(GAP).next().unwrap_or_default());
        }
    }
    for group in groups {
        read_group(&mut segment, group.trim());
    }
    segment
}

/// The episode of a trailing number: the last one of "13-15" or "493-498 & 500-507".
fn trailing_value(found: &Found<'_>) -> Option<u32> {
    let more = found.get("more").unwrap_or_default();
    more.split(|c: char| !c.is_ascii_digit())
        .rfind(|digits| !digits.is_empty())
        .and_then(|digits| digits.parse().ok())
        .or_else(|| found.number("last"))
        .or_else(|| found.number("ep"))
}

/// "Gundam 0079", "Gundam 00": the number is the show's.
fn is_gundam_number(before: &str, number: &str) -> bool {
    (number.len() == 4 || number == "00") && before.to_lowercase().trim_end().ends_with("gundam")
}

/// A number ending the title.
///
/// Without a leading zero it needs a title before it, and not "Movie 26"; a single digit also needs
/// a checksum after it ("Eve no Jikan 2 [88F4F7F0]"), and a year or resolution is never an episode.
fn trailing_episode<'t>(region: &'t str, groups: &[String]) -> Option<Found<'t>> {
    // "Ranma 1-2 (2024) 2nd Season 04": the title has a half, "1/2"
    let half = |found: &Found<'_>| found.get("ep") == Some("1") && found.get("last") == Some("2");
    let found = PADDED_EPISODE
        .find_all(region)
        .into_iter()
        .find(|found| !half(found))?;
    let episode = found.get("ep").unwrap_or_default();
    let before = &region[..found.start()];
    // "Season 1-4", "Season 08v2", "Season 1 to 23"
    let of_a_season = || {
        let seasons = SEASONS.find_all(region);
        let within = |own: &Found<'_>| (own.start()..own.end()).contains(&found.start());
        ENDS_IN_SEASON.is_match(before) || seasons.iter().any(within)
    };
    if of_a_season() || is_gundam_number(before, episode) {
        return None;
    }
    if episode.starts_with('0') {
        return Some(found);
    }
    // "Mob Psycho 100 (2016)", "Mob Psycho 100 (Season 1-2)", but not "Show 1-200 (Season 1-5)"
    let of_the_title = || {
        region[found.end()..].starts_with(GAP)
            && groups
                .get(before.matches(GAP).count())
                .is_some_and(|group| {
                    GROUP_YEAR.is_match(group.trim())
                        || (found.get("last").is_none() && is_season_pack(group.trim()))
                })
    };
    // "One Piece 720 [720p]"
    let resolution_apart = || {
        found.number("ep").is_some_and(is_resolution)
            && groups.iter().any(|group| RESOLUTION.is_match(group))
    };
    if before.trim_matches(is_leading).is_empty()
        || NUMBERED_WORD.is_match(before)
        || (bare_episode(&found).is_none() && !resolution_apart())
        || of_the_title()
    {
        return None;
    }
    let several = found.get("more").is_some_and(|more| !more.is_empty())
        || found.number("last") > found.number("ep");
    let checksum = || {
        let following = before.matches(GAP).count();
        groups
            .get(following)
            .is_some_and(|group| CRC.is_match(group.trim()))
    };
    (several || episode.len() > 1 || checksum()).then_some(found)
}

/// Finds an episode in a name without a marker, and returns where the title must end when the
/// episode was part of the text.
fn fall_back(
    segment: &mut Segment,
    text: &str,
    region: &str,
    format: Option<&Found<'_>>,
) -> Option<usize> {
    if let Some(number) = format.and_then(|found| last_season(found)) {
        segment.episode = Some(number);
        return None;
    }
    let trailing = trailing_episode(region, &segment.groups);
    if let Some(found) = segment
        .groups
        .iter()
        .find_map(|group| GROUP_SEASON_EPISODE.find(group.trim()))
    {
        let season = found.number("season").or_else(|| found.number("other"));
        segment.episode = found.number("ep");
        segment.season = segment.season.or(season);
        return trailing.map(|number| number.start());
    }
    // "Rebel 3199 (23-26)": a range in brackets after a bare number outranks it, while one before it
    // ("[1097-1098] Egghead 23") counts something else
    let ranged = |found: &Found<'_>| {
        let before = region[..found.start()].matches(GAP).count();
        group_episode(segment.groups.get(before..).unwrap_or_default())
            .is_some_and(|(_, first)| first.is_some())
    };
    // "179. Amagai vs. Gotei 13": the number in front is the episode
    let indexed = EPISODE_INDEX.is_match(region);
    let outranked = |found: &Found<'_>| indexed || ranged(found);
    if let Some(found) = trailing.filter(|found| is_padded(found) || !outranked(found)) {
        segment.episode = trailing_value(&found);
        segment.first = found.number("ep").filter(|&ep| Some(ep) < segment.episode);
        return Some(found.start());
    }
    let after_title = |pattern: &'static Pattern| {
        pattern
            .find(region)
            .filter(|found| {
                let (before, number) = (&region[..found.start()], found.get("ep"));
                !NUMBERED_WORD.is_match(before)
                    && !ENDS_IN_SEASON.is_match(before)
                    && !is_gundam_number(before, number.unwrap_or_default())
            })
            .map(|found| (found.number("ep"), found.start(), found.get("title")))
    };
    // "Yamato 2202 - Warriors of Love": the title's own number
    let numbered =
        after_title(&TITLE_NUMBER_DASH).filter(|(episode, ..)| !episode.is_some_and(is_year_like));
    if let Some((episode, first)) = group_episode(&segment.groups) {
        // "[1097-1098] Egghead 23 - Extended Cut": a range past the title's number counts something
        // else
        match numbered {
            Some((number, at, _)) if first > number => {
                segment.episode = number;
                return Some(at);
            }
            _ => {
                segment.episode = Some(episode);
                segment.first = first;
                return None;
            }
        }
    }
    if let Some(found) = AFTER_GAP.find(text) {
        if let Some(episode) = bare_episode(&found) {
            segment.episode = Some(episode);
            segment.first = first_of_range(&found);
            return Some(found.start());
        }
    }
    if let Some((episode, at, _)) = numbered {
        segment.episode = episode;
        return Some(at);
    }
    // The name starts with the episode, so it has no title of its own
    if let Some(found) = LEADING_EPISODE.find(region) {
        segment.episode = found.number("ep");
        let rest = region[found.end()..].split(GAP).next().unwrap_or_default();
        segment.episode_title = clean_title(rest);
        return Some(0);
    }
    if let Some(found) = LONE_NUMBER.find(region.replace(GAP, " ").trim()) {
        segment.episode = found.number("ep").filter(|&value| !is_resolution(value));
        return Some(0);
    }
    let (episode, at, title) =
        after_title(&QUOTED_EPISODE).or_else(|| after_title(&PADDED_WORDS))?;
    segment.episode = episode;
    if let Some(title) = title {
        segment.episode_title = clean_title(title);
    }
    Some(at)
}

fn read_group(segment: &mut Segment, group: &str) {
    if let Some(last) = seasons_of_pack(group) {
        segment.season = segment.season.or(Some(last));
        segment.several_seasons = true;
        return;
    }
    if let Some(found) = GROUP_SEASON
        .find(group)
        .or_else(|| GROUP_SEASON_PACK.find(group))
    {
        segment.season = segment.season.or_else(|| found.number("season"));
        segment.part = segment.part.or_else(|| found.number("part"));
        return;
    }
    if let Some(found) = GROUP_YEAR.find(group).filter(|_| segment.year.is_none()) {
        segment.year = found.number("year");
        return;
    }
    if GROUP_MOVIE.is_match(group) {
        segment.format = segment.format.or(Some(Format::Movie));
        return;
    }
    if let Some(found) = GROUP_FORMAT
        .find(group)
        .filter(|_| segment.format.is_none())
    {
        segment.format = found.get("format").map(Format::written);
        if !segment.marked && segment.episode.is_none() {
            segment.episode = found.get("n").and_then(|digits| digits.parse().ok());
        }
        return;
    }
    if let Some(found) = GROUP_FULL_EPISODE.find(group).filter(|_| segment.marked) {
        // "- 87 (S04E24)": the season's own number is in the brackets
        if segment.season.is_none() {
            segment.season = found.number("season");
            let own = found.number("ep").filter(|_| segment.episode.is_some());
            if own.is_some() && own != segment.episode {
                segment.absolute = segment.episode;
                segment.episode = own;
            }
        }
        return;
    }
    let bracketed = BRACKETED_EPISODE.find(group);
    if let Some(absolute) = bracketed
        .as_ref()
        .and_then(|found| found.number("absolute"))
    {
        segment.absolute = Some(absolute);
    } else if let Some(kind) = bracketed.as_ref().and_then(|found| found.get("kind")) {
        // "[13(OVA)]"
        segment.format = segment.format.or(Some(Format::written(kind)));
    } else if segment.marked
        && segment.season.is_some_and(|season| season > 0)
        && segment.absolute.is_none()
        && (2..=4).contains(&group.len())
        && group.bytes().all(|b| b.is_ascii_digit())
    {
        // "S02E12 (063)": a bare number after a season's episode is the absolute one
        segment.absolute = group.parse().ok().filter(|&value| {
            value > segment.episode.unwrap_or(0) && !is_resolution(value) && !is_year_like(value)
        });
    }
}

/// The Latin one of the names in "死神/Bleach/ブリーチ". "命运之夜/Fate/stay night" goes on after its
/// slash.
fn latin_spelling(group: &str) -> &str {
    if !group.contains(is_native) {
        return group;
    }
    let (mut own, mut at): (Option<(usize, usize)>, _) = (None, 0);
    for name in group.split('/') {
        let end = at + name.len();
        let latin = has_latin(name) && !name.contains(is_native);
        match own {
            None if latin => own = Some((at, end)),
            Some((start, _)) if latin && name.starts_with(char::is_lowercase) => {
                own = Some((start, end));
            }
            Some(_) => break,
            None => {}
        }
        at = end + 1;
    }
    own.map_or(group, |(start, end)| &group[start..end])
}

/// Names made only of brackets ("[Group][国漫][Title][2025]...") keep the title in one of them.
fn title_from_groups(groups: &[String]) -> String {
    groups
        .iter()
        .find_map(|group| {
            let words = clean_title(latin_spelling(group));
            // "3.0" looks like audio channels, so a long group of words is a title all the same
            let titled = match kind_of(group) {
                Kind::Title => true,
                Kind::Tech => words.split(' ').count() > 3,
                _ => false,
            };
            (titled
                && words.chars().filter(|&c| is_latin(c)).count() >= 3
                && !TECH.is_match(&words)
                && !TAG.is_match(&words)
                && !ENCODED.is_match(&words))
            .then_some(words)
        })
        .unwrap_or_default()
}

/// Takes "S2" and "Part 2" out of a title found in a bracket, where `analyse` never looked.
fn strip_season(title: &str) -> (String, Option<u32>, Option<u32>) {
    let mut title = title.to_owned();
    let mut take = |patterns: &[&'static Pattern], read: fn(&Found<'_>) -> Option<u32>| {
        let found = patterns.iter().find_map(|pattern| pattern.find(&title))?;
        let (value, span) = (read(&found), found.start()..found.end());
        drop(found);
        title.replace_range(span, "");
        value
    };
    let season = take(
        &[&SEASON_ORDINAL, &SEASONS, &SEASON, &SEASON_ROMAN],
        |found| last_season(found).or_else(|| found.get("roman").and_then(roman)),
    );
    let part = take(&[&PART], |found| found.get("n").and_then(number));
    (single_spaced(&title), season, part)
}

/// Whether a folder holds bonus material.
pub(crate) fn is_extra_folder(name: &str) -> bool {
    EXTRA_FOLDER.is_match(prepare(&INDEXED.replace_with(name, "")).trim())
}

/// Reads one file or torrent name, without its directory. A known video extension is dropped.
pub fn parse_release(name: &str) -> Release {
    parse(name, false)
}

/// Reads the name of a folder, which has no episode of its own.
pub fn parse_folder(name: &str) -> Release {
    parse(name, true)
}

fn parse(name: &str, folder: bool) -> Release {
    let mut text;
    if folder {
        // "01. Season 1 + Special", "02. OVA": the index orders the folders and is no title
        text = prepare(&INDEXED.replace_with(name, ""));
        text = SEASON_FOLDER.replace(&text, |found| {
            format!("{} ", found.get("season").unwrap_or_default())
        });
        if MOVIE_FOLDER.is_match(text.trim()) {
            return Release {
                format: Some(Format::Movie),
                ..Release::default()
            };
        }
    } else {
        text = prepare(name);
    }
    let decimal = DECIMAL_EPISODE.is_match(&text);
    let counted = OF_TOTAL.replace(&unscene(&text), |found| {
        found.get("count").unwrap_or_default().to_owned()
    });
    let (free, groups, release_group) = extract_groups(&counted);
    let release_group = release_group
        .or_else(|| scene_group(&free))
        .or_else(|| trailing_group(&counted));

    // Alternatives ("Title / 标题 - 02", "Title | Other title") each get their own groups
    let mut segments = Vec::new();
    let (mut from, mut offset) = (0, 0);
    let mut add = |part: &str| {
        let end = (offset + part.matches(GAP).count()).min(groups.len());
        segments.push(analyse(part, &groups[offset..end], folder));
        offset = end;
    };
    for separator in ALTERNATIVES.find_all(&free) {
        add(&free[from..separator.start()]);
        from = separator.end();
    }
    add(&free[from..]);

    let marked = segments
        .iter()
        .position(|segment| segment.marked)
        .or_else(|| {
            segments
                .iter()
                .position(|segment| has_latin(&segment.title))
        })
        .unwrap_or(0);
    let used = &segments[..=marked];
    let main = &segments[marked];

    let (mut title, mut name) = used
        .iter()
        .find(|segment| has_latin(&segment.title) && !segment.title.contains(is_native))
        .or_else(|| used.iter().find(|segment| has_latin(&segment.title)))
        .or_else(|| used.iter().find(|segment| !segment.title.is_empty()))
        .map(|segment| (segment.title.clone(), segment.name.clone()))
        .unwrap_or_default();
    let episode_title = used
        .iter()
        .map(|segment| &segment.episode_title)
        .find(|title| !title.is_empty());
    let (mut grouped_season, mut grouped_part) = (None, None);
    if title.is_empty() && !main.marked {
        let own_groups: Vec<String> = used.iter().flat_map(|own| own.groups.clone()).collect();
        let mut from_groups = title_from_groups(&own_groups);
        // "[Group][名侦探柯南][第1223集]" has no other name. Without a group in front the folder
        // may have it: "Show/[DVDRIP][示例][01]"
        if from_groups.is_empty() && release_group.is_some() {
            let native =
                |group: &&String| kind_of(group) == Kind::Title && group.contains(is_native);
            let named = own_groups.iter().find(native);
            from_groups = named.map(|group| clean_title(group)).unwrap_or_default();
        }
        // "01. Angel Beats! (2010) [BD][kuchikirukia]": the text after the number outranks a lone
        // word in brackets, and "374. The Shooting Star Project (Zero Mix)" is an episode's title
        let outranks = from_groups.contains(' ') && !EPISODE_INDEX.is_match(&free);
        if outranks || episode_title.is_none() {
            (title, grouped_season, grouped_part) = strip_season(&from_groups);
            name = from_groups;
        }
    }

    // "Show | Шоу [11 of 12]": without a marker, any alternative may hold the number, unless the
    // name is a season's: "Show Season 1 | Dai 08 Show"
    let numbered = if main.marked {
        Some(main)
    } else {
        let numbered = |own: &&Segment| own.episode.is_some();
        let own = used.iter().find(numbered);
        own.or_else(|| {
            segments
                .iter()
                .find(numbered)
                .filter(|_| main.season.is_none())
        })
    };
    let episode = numbered.and_then(|segment| segment.episode);
    let first_episode = numbered.and_then(|segment| segment.first);
    // "[Mobile Suit Gundam Seed Destiny HD REMASTER][07][720p]": all brackets, and the first is the
    // show; "[Oshi no Ko] Season 3"
    let numbered = episode.is_some() || main.season.is_some();
    let named_by_group = title.is_empty()
        && numbered
        && release_group
            .as_deref()
            .is_some_and(|group| group.split_whitespace().count() > 2);
    if named_by_group {
        title = clean_title(release_group.as_deref().unwrap_or_default());
        name = title.clone();
    }
    if name.is_empty() {
        name.clone_from(&title);
    }
    // Without an episode the name describes a pack or a movie, and any alternative may carry the
    // details
    let pool = if main.marked { used } else { &segments };
    let season = pool.iter().find_map(|own| own.season).or(grouped_season);
    // A format can sit in a trailing alternative: "... | Title | Other title (S02E00) (OVA 2)"
    let format = pool.iter().find_map(|own| own.format).or_else(|| {
        groups.iter().find_map(|group| {
            let found = GROUP_FORMAT.find(group.trim())?;
            found.get("format").map(Format::written)
        })
    });

    let skip = if folder {
        EXTRA_FOLDER.is_match(text.trim()).then_some(Skip::Extra)
    } else if format.is_none()
        && (decimal || (episode.is_none() && BRACKETED_DECIMAL.is_match(&text)))
    {
        Some(Skip::BetweenEpisodes)
    } else if used.iter().any(|segment| segment.extra) || SAMPLE.is_match(&text) {
        // "Sample (+Intro).mkv" is a clip of the release
        Some(Skip::Extra)
    } else if season == Some(0) && format.is_none() {
        Some(Skip::SeasonZero)
    } else if episode == Some(0) && format.is_none() {
        // AniList has no episode 0; "Movie 00" and "OVA 00" name a format
        Some(Skip::EpisodeZero)
    } else {
        None
    };
    let body = if release_group.is_some() && text.trim_start().starts_with('[') {
        text.split_once(']').map_or(text.as_str(), |(_, body)| body)
    } else {
        &text
    };
    let first = |pattern: &'static Pattern| pattern.find(body).map(|found| found.text().to_owned());
    let (mut tags, mut alt_titles) = (Vec::new(), Vec::new());
    for group in groups.iter().map(|group| group.trim()) {
        match kind_of(group) {
            Kind::Tag => tags.push(group.to_owned()),
            // "Show [GRP]": the release group is no name
            Kind::Title if release_group.as_deref() != Some(group) => {
                let (name, notes) = split_notes(group);
                alt_titles.push(name.to_owned());
                tags.extend(notes.map(str::to_owned));
            }
            _ => {}
        }
    }
    Release {
        name: (!title.is_empty()).then_some(name),
        title: (!title.is_empty()).then_some(title),
        episode,
        first_episode,
        season,
        part: pool.iter().find_map(|own| own.part).or(grouped_part),
        year: pool.iter().find_map(|own| own.year),
        format,
        absolute: used.iter().find_map(|own| own.absolute),
        skip,
        group: release_group.filter(|_| !named_by_group),
        crc: groups
            .iter()
            .map(|group| group.trim())
            .find(|group| CRC.is_match(group))
            .map(str::to_owned),
        version: main.version.or_else(|| release_version(&text)),
        batch: first_episode.is_some_and(|first| episode > first.checked_add(1))
            || (episode.is_none() && pool.iter().any(|own| own.several_seasons))
            || BATCH.is_match(&text)
            || (episode.is_none() && COMPLETE.is_match(&counted)),
        resolution: first(&RESOLUTION),
        source: first(&SOURCE),
        tags,
        alt_titles,
        episode_title: episode_title.cloned(),
        marks: used
            .iter()
            .find(|own| !own.title.is_empty())
            .map(|own| own.marks.clone())
            .unwrap_or_default(),
    }
}
