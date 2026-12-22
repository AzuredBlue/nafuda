//! Regular expressions that compile on first use and can be dropped again.

use std::sync::{Arc, Mutex, PoisonError};

use fancy_regex::{Captures, Regex};

/// What part of the text a pattern has to match.
#[derive(Clone, Copy)]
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
    /// What a text must have for the pattern to match it, see `has_shape`; empty for no such rule.
    needs: &'static [&'static str],
    compiled: Mutex<Option<Arc<Regex>>>,
}

/// Defines patterns as `NAME: Anchor = source;`, and `patterns()` to list them all.
///
/// A pattern with look-around takes microseconds to find nothing. `NAME: Anchor["s9"] = source;`
/// runs it only on texts that have one of the shapes, which takes a fraction of that. Every match
/// must have one.
macro_rules! patterns {
    ($($(#[$doc:meta])* $visible:vis $name:ident: $anchor:ident $([$($need:literal),*])? = $source:expr;)*) => {
        $(
            $(#[$doc])*
            $visible static $name: $crate::pattern::Pattern =
                $crate::pattern::Pattern::new($source, $crate::pattern::Anchor::$anchor)
                    $(.needs(&[$($need),*]))?;
        )*

        pub(crate) fn patterns() -> Vec<&'static $crate::pattern::Pattern> {
            vec![$(&$name),*]
        }
    };
}
pub(crate) use patterns;

/// One match and its groups. Asking for a group the pattern does not have gives `None`, as for
/// one that took no part in the match.
pub(crate) struct Found<'t> {
    captures: Captures<'t, str>,
    start: usize,
    end: usize,
}

impl<'t> Found<'t> {
    fn new(captures: Captures<'t, str>) -> Option<Self> {
        let (start, end) = captures.get(0).map(|whole| (whole.start(), whole.end()))?;
        Some(Self {
            captures,
            start,
            end,
        })
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn text(&self) -> &'t str {
        self.captures.get(0).map_or("", |whole| whole.as_str())
    }

    pub fn get(&self, group: &str) -> Option<&'t str> {
        self.captures.name(group).map(|found| found.as_str())
    }

    pub fn span(&self, group: &str) -> Option<(usize, usize)> {
        self.captures
            .name(group)
            .map(|found| (found.start(), found.end()))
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
            needs: &[],
            compiled: Mutex::new(None),
        }
    }

    pub const fn needs(mut self, shapes: &'static [&'static str]) -> Self {
        self.needs = shapes;
        self
    }

    fn may_match(&self, text: &str) -> bool {
        self.needs.is_empty() || self.needs.iter().any(|shape| has_shape(text, shape))
    }

    fn compile(&self) -> Result<Regex, Box<fancy_regex::Error>> {
        let source = ascii_digits(self.source);
        let source = match self.anchor {
            Anchor::Search => source,
            Anchor::Start => format!(r"\A(?:{source})"),
            Anchor::Full => format!(r"\A(?:{source})\z"),
        };
        Regex::new(&source).map_err(Box::new)
    }

    /// The compiled pattern; `None` if it does not compile, which the tests rule out.
    fn regex(&self) -> Option<Arc<Regex>> {
        let mut compiled = self.compiled.lock().unwrap_or_else(PoisonError::into_inner);
        if compiled.is_none() {
            *compiled = self.compile().ok().map(Arc::new);
        }
        compiled.clone()
    }

    pub fn release(&self) {
        *self.compiled.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    // A search gives up with an error only after a million steps back, and then counts as no match.

    pub fn is_match(&self, text: &str) -> bool {
        self.may_match(text)
            && self
                .regex()
                .is_some_and(|regex| regex.is_match(text).unwrap_or(false))
    }

    pub fn find<'t>(&self, text: &'t str) -> Option<Found<'t>> {
        self.find_from(text, 0)
    }

    /// The first match that starts at `from` or later; look-behind sees what comes before.
    pub fn find_from<'t>(&self, text: &'t str, from: usize) -> Option<Found<'t>> {
        if !self.may_match(text) {
            return None;
        }
        let found = self.regex()?.captures_from_pos(text, from).ok().flatten()?;
        Found::new(found)
    }

    pub fn find_all<'t>(&self, text: &'t str) -> Vec<Found<'t>> {
        if !self.may_match(text) {
            return Vec::new();
        }
        self.regex().map_or_else(Vec::new, |regex| {
            regex
                .captures_iter(text)
                .map_while(Result::ok)
                .filter_map(Found::new)
                .collect()
        })
    }

    /// Every match replaced by what `with` returns for it.
    pub fn replace(&self, text: &str, mut with: impl FnMut(&Found<'_>) -> String) -> String {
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

    pub fn replace_with(&self, text: &str, with: &str) -> String {
        self.replace(text, |_| with.to_owned())
    }
}

/// Whether the text has the shape: "9" stands for a digit, "_" for any spaces, dots and dashes or
/// none, and a letter for itself in either case.
fn has_shape(text: &str, shape: &str) -> bool {
    let (text, shape) = (text.as_bytes(), shape.as_bytes());
    (0..text.len()).any(|from| {
        let mut at = from;
        shape.iter().all(|&wanted| {
            if wanted == b'_' {
                let gap = |b: &&u8| b.is_ascii_whitespace() || matches!(b, b'.' | b'-' | b'\x0b');
                at += text[at..].iter().take_while(gap).count();
                return true;
            }
            let fits = text.get(at).is_some_and(|&b| match wanted {
                b'9' => b.is_ascii_digit(),
                _ => b.eq_ignore_ascii_case(&wanted),
            });
            at += 1;
            fits
        })
    })
}

/// The pattern with `\d` as the ASCII digits: those of every script would make it several times
/// larger, and are no numbers to Rust.
fn ascii_digits(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let (mut in_class, mut chars) = (false, source.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('d') if in_class => out.push_str("0-9"),
                Some('d') => out.push_str("[0-9]"),
                Some(other) => out.extend(['\\', other]),
                None => out.push('\\'),
            },
            '[' | ']' => {
                in_class = c == '[';
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_compiles() {
        let all = [
            crate::release::patterns(),
            crate::path::patterns(),
            crate::resolve::patterns(),
        ];
        for pattern in all.concat() {
            if let Err(error) = pattern.compile() {
                panic!("{}: {error}", pattern.source);
            }
        }
    }

    /// Names strung together at random from the pieces the patterns look for.
    #[test]
    fn a_need_never_hides_a_match() {
        const PIECES: &str = " | | | |-|-|.|.|_|[|]|(|)|~|+|&|#|\t|\0|0|1|2|5|05|10|100|1999|2024|a|b|é|第|話|期|\
            E|e|EP|ep|Ep.|Episode|Episodio|Épisode|Folge|Capítulo|S|s|S2|s01|Season|Saison|Temporada|\
            Staffel|2nd|3rd|st|II|iii|IV|Part|Vol|Volume.|Movie|- movie|Film|of|v|v2|V|ver|version|\
            REPACK|proper|PROPER|Batch|complete|Series|collection|(Collection)|OVA|OAD|SP|Special|\
            Specials |EX|x|2x05|12.5|04.1| - 05| - 01-02 | -011 |S01E05|s01ova02|S2 - 05|#01|1080p|\
            Movie 01 of 03|2nd Season|Vol 2 06| - Special - ";
        let pieces: Vec<&str> = PIECES.split('|').collect();
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % below as u64).unwrap()
        };
        let names: Vec<String> = (0..20_000)
            .map(|_| {
                let length = 1 + next(9);
                (0..length).map(|_| pieces[next(pieces.len())]).collect()
            })
            .collect();
        let all = [
            crate::release::patterns(),
            crate::path::patterns(),
            crate::resolve::patterns(),
        ];
        for pattern in all.concat().iter().filter(|own| !own.needs.is_empty()) {
            let regex = pattern.regex().unwrap();
            let matching: Vec<&String> = names
                .iter()
                .filter(|name| regex.is_match(name).unwrap_or(false))
                .collect();
            assert!(!matching.is_empty(), "no name tests {}", pattern.source);
            for name in matching {
                assert!(pattern.may_match(name), "{name:?} in {}", pattern.source);
            }
        }
    }

    #[test]
    fn digits_are_ascii_ones() {
        assert_eq!(
            ascii_digits(r"\d[^\W\d_]\\d[\[\d]\d"),
            r"[0-9][^\W0-9_]\\d[\[0-9][0-9]"
        );
    }

    #[test]
    fn a_released_pattern_works_again() {
        static NUMBER: Pattern = Pattern::new(r"(?P<n>\d+)", Anchor::Full);
        assert_eq!(
            NUMBER.find("12").and_then(|found| found.number("n")),
            Some(12)
        );
        NUMBER.release();
        assert!(NUMBER.is_match("7") && !NUMBER.is_match("7 "));
    }
}
