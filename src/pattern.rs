//! Regular expressions that compile on first use.

use std::sync::OnceLock;

use crate::regex::{Regex, Slots};

/// What part of the text a pattern has to match.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Anchor {
    /// Any part.
    Search,
    /// A part at the start.
    Start,
    /// All of it.
    Full,
}

pub(crate) struct Pattern {
    source: &'static str,
    anchor: Anchor,
    /// `None` inside if it does not compile, which the tests rule out.
    compiled: OnceLock<Option<Regex>>,
}

/// Defines patterns as `NAME: Anchor = source;`, and `patterns()` to list them all for the tests.
macro_rules! patterns {
    ($($(#[$doc:meta])* $visible:vis $name:ident: $anchor:ident = $source:expr;)*) => {
        $(
            $(#[$doc])*
            $visible static $name: $crate::pattern::Pattern =
                $crate::pattern::Pattern::new($source, $crate::pattern::Anchor::$anchor);
        )*

        #[cfg(test)]
        pub(crate) fn patterns() -> Vec<&'static $crate::pattern::Pattern> {
            vec![$(&$name),*]
        }
    };
}
pub(crate) use patterns;

/// One match and its groups. Asking for a group the pattern does not have gives `None`, as for
/// one that took no part in the match.
pub(crate) struct Found<'t> {
    all: &'t str,
    start: usize,
    end: usize,
    names: &'static [&'static str],
    slots: Slots,
}

impl<'t> Found<'t> {
    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn text(&self) -> &'t str {
        &self.all[self.start..self.end]
    }

    pub fn get(&self, group: &str) -> Option<&'t str> {
        self.span(group).map(|(start, end)| &self.all[start..end])
    }

    pub fn span(&self, group: &str) -> Option<(usize, usize)> {
        let index = self.names.iter().position(|name| *name == group)?;
        let slot = 2 + 2 * index;
        self.slots[slot].zip(self.slots[slot + 1])
    }

    /// A group of digits; a number too large is the largest one.
    pub fn number(&self, group: &str) -> Option<u32> {
        self.get(group)
            .map(|digits| digits.parse().unwrap_or(u32::MAX))
    }
}

impl Pattern {
    pub const fn new(source: &'static str, anchor: Anchor) -> Self {
        Self {
            source,
            anchor,
            compiled: OnceLock::new(),
        }
    }

    fn regex(&'static self) -> Option<&'static Regex> {
        self.compiled
            .get_or_init(|| Regex::new(self.source, self.anchor == Anchor::Full).ok())
            .as_ref()
    }

    pub fn is_match(&'static self, text: &str) -> bool {
        self.find(text).is_some()
    }

    pub fn find<'t>(&'static self, text: &'t str) -> Option<Found<'t>> {
        self.find_from(text, 0)
    }

    /// The first match that starts at `from` or later; look-behind sees what comes before.
    pub fn find_from<'t>(&'static self, text: &'t str, from: usize) -> Option<Found<'t>> {
        let regex = self.regex()?;
        let slots = regex.find(text, from, self.anchor != Anchor::Search)?;
        let (start, end) = slots[0].zip(slots[1])?;
        Some(Found {
            all: text,
            start,
            end,
            names: regex.groups(),
            slots,
        })
    }

    pub fn find_all<'t>(&'static self, text: &'t str) -> Vec<Found<'t>> {
        let mut all = Vec::new();
        let mut from = 0;
        while let Some(found) = self.find_from(text, from) {
            // `Regex` takes no pattern that matches an empty part, so this always moves on
            from = found.end;
            all.push(found);
        }
        all
    }

    /// Every match replaced by what `with` returns for it.
    pub fn replace(
        &'static self,
        text: &str,
        mut with: impl FnMut(&Found<'_>) -> String,
    ) -> String {
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        for found in self.find_all(text) {
            out.push_str(&text[copied..found.start()]);
            out.push_str(&with(&found));
            copied = found.end();
        }
        out.push_str(&text[copied..]);
        out
    }

    pub fn replace_with(&'static self, text: &str, with: &str) -> String {
        self.replace(text, |_| with.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use fancy_regex::Regex as Reference;

    use super::*;

    fn all() -> Vec<&'static Pattern> {
        let all = [
            crate::release::patterns(),
            crate::path::patterns(),
            crate::resolve::patterns(),
        ];
        all.concat()
    }

    #[test]
    fn every_pattern_compiles() {
        for pattern in all() {
            if let Err(error) = Regex::new(pattern.source, false) {
                panic!("{}: {error}", pattern.source);
            }
        }
    }

    /// The same pattern in another engine, where `\d` is the digits of every script.
    fn reference(pattern: &Pattern) -> Reference {
        let source = pattern.source.replace(r"^\W\d", r"^\W0-9");
        let source = source
            .replace(r"十\d]", "十0-9]")
            .replace(r"\s.\d]", r"\s.0-9]");
        let source = source.replace(r"[\d.]", "[0-9.]").replace(r"\d", "[0-9]");
        let source = match pattern.anchor {
            Anchor::Search => source,
            Anchor::Start => format!(r"\A(?:{source})"),
            Anchor::Full => format!(r"\A(?:{source})\z"),
        };
        Reference::new(&source).unwrap()
    }

    /// The names of the test data, some strung together at random from the pieces that the patterns
    /// look for, and what neither has.
    fn names() -> Vec<String> {
        const OTHERS: [&str; 21] = [
            "ES-EN",
            "国漫",
            "中文配音",
            "简繁内封",
            "Show Complete Series + Specials",
            "sample (Intro)",
            "[05.5v2]",
            "S04E24",
            "Show \0 05 - 06 \0",
            "Show 05 \"Its Title\" \0",
            "Season 1-3 + OVA",
            "S01-S03",
            "ED075920",
            "Dual",
            "11.Season.05",
            "Season 2 (Part 1) - Some Arc",
            "Show Season 1",
            "Show x2",
            "01-24TV全集+SP",
            "第05话",
            "179. Amagai vs. Gotei 13",
        ];
        const PIECES: &str = " | | | |-|-|.|.|_|[|]|(|)|~|+|&|#|\t|\0|0|1|2|5|05|10|100|1999|2024|a|b|é|第|話|期|\
            E|e|EP|ep|Ep.|Episode|Episodio|Épisode|Folge|Capítulo|S|s|S2|s01|Season|Saison|Temporada|\
            Staffel|2nd|3rd|st|II|iii|IV|Part|Vol|Volume.|Movie|- movie|Film|of|v|v2|V|ver|version|\
            REPACK|proper|PROPER|Batch|complete|Series|collection|(Collection)|OVA|OAD|SP|Special|\
            Specials |EX|x|2x05|12.5|04.1| - 05| - 01-02 | -011 |S01E05|s01ova02|S2 - 05|#01|1080p|\
            Movie 01 of 03|2nd Season|Vol 2 06| - Special - |OP|ED1|NCOP|PV|Menu|Ending|Trailer|x265|\
            BD|WEB-DL|AAC|ÉPISODE|ß|İ|ก่|!|?|'|\"|,|TV|END|the |san|Extras|Making of|第二季|Cour";
        let pieces: Vec<&str> = PIECES.split('|').collect();
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % below as u64).unwrap()
        };
        let random = (0..3_000).map(|_| {
            let length = 1 + next(9);
            (0..length).map(|_| pieces[next(pieces.len())]).collect()
        });
        let data = concat!(
            include_str!("../tests/data/names.json"),
            include_str!("../tests/data/filenames.json"),
            include_str!("../tests/data/hacks.json"),
        );
        let known = data.split('"').filter(|text| text.len() > 8);
        let known = known.chain(OTHERS).map(str::to_owned);
        random.chain(known).collect()
    }

    #[test]
    fn patterns_match_as_in_another_engine() {
        let names = names();
        let mut untested = Vec::new();
        for pattern in all() {
            let reference = reference(pattern);
            let mut matches = 0;
            for name in &names {
                let expected: Vec<_> = reference.captures_iter(name).map(Result::unwrap).collect();
                let found = pattern.find_all(name);
                let spans = |found: &Found<'_>| (found.start, found.end);
                let expected_spans = expected.iter().map(|own| own.get(0).unwrap());
                assert_eq!(
                    found.iter().map(spans).collect::<Vec<_>>(),
                    expected_spans
                        .map(|own| (own.start(), own.end()))
                        .collect::<Vec<_>>(),
                    "{name:?} in {}",
                    pattern.source
                );
                for (found, expected) in found.iter().zip(&expected) {
                    for group in found.names {
                        let own = expected.name(group).map(|own| (own.start(), own.end()));
                        assert_eq!(
                            found.span(group),
                            own,
                            "{group} of {name:?} in {}",
                            pattern.source
                        );
                    }
                }
                matches += found.len();
            }
            if matches == 0 {
                untested.push(pattern.source);
            }
        }
        assert!(untested.is_empty(), "no name tests {untested:#?}");
    }
}
