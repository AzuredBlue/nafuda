//! A small regular expression engine.
//!
//! The crate has about a hundred patterns that read names of some 100 characters. A general engine
//! prepares each of them for megabytes of text, which took 2 MB in all; here a pattern is a list of
//! 8-byte steps, tried one after the other with a step back when one fails, and all take 40 KB.
//!
//! It knows the syntax the patterns use, with the usual meaning: literals, `.`, classes, `\d` (the
//! ASCII digits), `\s`, `\w`, `\b`, `\A` or `^`, `\z` or `$`, named groups, alternatives, greedy
//! and lazy repeats, `(?i)`, look-ahead, and look-behind of a fixed length. Anything else is an
//! error, and the tests compile every pattern and compare its matches with another engine's.

use unicode_normalization::char::is_combining_mark;

/// A search that takes more steps than this counts as no match: some patterns could otherwise try
/// for very long on a text made to provoke it.
const MAX_STEPS: u32 = 1_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Range(char, char),
    /// `\d`, `\s` or `\w`, or the opposite if false.
    Digit(bool),
    Space(bool),
    Word(bool),
}

#[derive(Clone, Copy)]
enum Assertion {
    Start,
    End,
    Boundary,
}

/// A pattern as it is written.
enum Node {
    Char(char),
    /// A letter in either case; this is the lowercase one.
    Letter(char),
    Any,
    Set {
        items: Vec<Item>,
        negated: bool,
        any_case: bool,
    },
    Assert(Assertion),
    Capture(usize, Box<Node>),
    Look {
        behind: bool,
        negated: bool,
        node: Box<Node>,
    },
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    },
    Concat(Vec<Node>),
    Either(Vec<Node>),
}

#[derive(Clone, Copy)]
enum Step {
    Char(char),
    Letter(char),
    Any,
    /// A character in, or not in, `items[start..start + length]`.
    Set {
        start: u16,
        length: u8,
        negated: bool,
        any_case: bool,
    },
    Assert(Assertion),
    /// Keeps the position as a start or end of a group.
    Save(u8),
    /// Goes on with the first, and with the second if that fails.
    Split(u16, u16),
    Jump(u16),
    /// Tries the steps after it from `back` characters earlier, and goes on at `next`.
    Look {
        negated: bool,
        back: u8,
        next: u16,
    },
    Done,
}

/// A compiled pattern.
pub(crate) struct Regex {
    steps: Box<[Step]>,
    items: Box<[Item]>,
    groups: Box<[&'static str]>,
    /// The ASCII characters a match can start with, one bit each.
    first: u128,
}

/// Where a match and its groups are: the start and end of the match, then of each group.
pub(crate) type Slots = Vec<Option<usize>>;

type Result<T> = std::result::Result<T, &'static str>;

impl Regex {
    /// Compiles the pattern; one for the whole text also has to end where the text does.
    pub fn new(source: &'static str, whole: bool) -> Result<Self> {
        let mut parser = Parser {
            source,
            at: 0,
            any_case: false,
            groups: Vec::new(),
        };
        let node = parser.either()?;
        if parser.at < source.len() {
            return Err("an unopened parenthesis");
        }
        let mut compiler = Compiler::default();
        compiler.add(&node)?;
        if whole {
            compiler.steps.push(Step::Assert(Assertion::End));
        }
        compiler.steps.push(Step::Done);
        let mut first = 0;
        if node.starts(&mut first) {
            return Err("a pattern that matches nothing at all");
        }
        Ok(Self {
            steps: compiler.steps.into(),
            items: compiler.items.into(),
            groups: parser.groups.into(),
            first,
        })
    }

    pub fn groups(&self) -> &[&'static str] {
        &self.groups
    }

    /// The first match that starts at `from` or later, or only at the start of the text.
    pub fn find(&self, text: &str, from: usize, at_start: bool) -> Option<Slots> {
        let mut search = Search {
            regex: self,
            text,
            slots: vec![None; 2 + 2 * self.groups.len()],
            undo: Vec::new(),
            steps_left: MAX_STEPS,
        };
        for (start, c) in text[from..].char_indices() {
            let start = from + start;
            if at_start && start > 0 {
                return None;
            }
            if c.is_ascii() && self.first >> u32::from(c) & 1 == 0 {
                continue;
            }
            if let Some(end) = search.run(0, start) {
                search.slots[0] = Some(start);
                search.slots[1] = Some(end);
                return Some(search.slots);
            }
            if search.steps_left == 0 {
                return None;
            }
        }
        None
    }
}

/// What to go back to when a step fails.
enum Undo {
    /// The step and position to try next.
    Branch(usize, usize),
    /// A slot and what it held.
    Slot(usize, Option<usize>),
}

struct Search<'r, 't> {
    regex: &'r Regex,
    text: &'t str,
    slots: Slots,
    undo: Vec<Undo>,
    steps_left: u32,
}

impl Search<'_, '_> {
    /// Runs the steps from there until they are done, and returns where in the text that is.
    fn run(&mut self, mut step: usize, mut at: usize) -> Option<usize> {
        let base = self.undo.len();
        loop {
            if self.steps_left == 0 {
                return None;
            }
            self.steps_left -= 1;
            let next = match self.regex.steps[step] {
                Step::Done => return Some(at),
                Step::Jump(to) => Some((usize::from(to), at)),
                Step::Split(first, second) => {
                    self.undo.push(Undo::Branch(second.into(), at));
                    Some((first.into(), at))
                }
                Step::Save(slot) => {
                    let slot = usize::from(slot);
                    self.undo.push(Undo::Slot(slot, self.slots[slot]));
                    self.slots[slot] = Some(at);
                    Some((step + 1, at))
                }
                Step::Assert(assertion) => self.holds(assertion, at).then_some((step + 1, at)),
                Step::Look {
                    negated,
                    back,
                    next,
                } => {
                    (self.look(step + 1, at, back, negated) != negated).then_some((next.into(), at))
                }
                one => char_at(self.text, at)
                    .filter(|&c| self.fits(one, c))
                    .map(|c| (step + 1, at + c.len_utf8())),
            };
            (step, at) = match next {
                Some(next) => next,
                None => self.step_back(base)?,
            };
        }
    }

    /// The last branch not tried yet, with the slots as they were then.
    fn step_back(&mut self, base: usize) -> Option<(usize, usize)> {
        while self.undo.len() > base {
            match self.undo.pop()? {
                Undo::Branch(step, at) => return Some((step, at)),
                Undo::Slot(slot, old) => self.slots[slot] = old,
            }
        }
        None
    }

    /// Whether the steps match from `back` characters before the position.
    fn look(&mut self, step: usize, at: usize, back: u8, negated: bool) -> bool {
        let mut start = at;
        for _ in 0..back {
            match self.text[..start].chars().next_back() {
                Some(c) => start -= c.len_utf8(),
                None => return false,
            }
        }
        let base = self.undo.len();
        let found = self.run(step, start).is_some();
        if negated {
            while self.step_back(base).is_some() {}
        } else {
            // What it matched stands, so its other branches are not tried
            let mut index = base;
            while let Some(undo) = self.undo.get(index) {
                match undo {
                    Undo::Branch(..) => _ = self.undo.remove(index),
                    Undo::Slot(..) => index += 1,
                }
            }
        }
        found
    }

    fn holds(&self, assertion: Assertion, at: usize) -> bool {
        match assertion {
            Assertion::Start => at == 0,
            Assertion::End => at == self.text.len(),
            Assertion::Boundary => {
                let before = self.text[..at].chars().next_back();
                before.is_some_and(is_word) != char_at(self.text, at).is_some_and(is_word)
            }
        }
    }

    fn fits(&self, step: Step, c: char) -> bool {
        match step {
            Step::Char(own) => c == own,
            Step::Letter(own) => lowercase(c) == own,
            Step::Any => c != '\n',
            Step::Set {
                start,
                length,
                negated,
                any_case,
            } => {
                let start = usize::from(start);
                let items = &self.regex.items[start..start + usize::from(length)];
                in_set(items, any_case, c) != negated
            }
            _ => false,
        }
    }
}

fn char_at(text: &str, at: usize) -> Option<char> {
    match text.as_bytes().get(at) {
        Some(&byte) if byte < 128 => Some(char::from(byte)),
        _ => text[at..].chars().next(),
    }
}

fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    c.is_alphanumeric() || is_combining_mark(c) || matches!(c, '\u{200c}' | '\u{200d}')
}

/// The letter in lowercase, if that is one letter.
fn lowercase(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    single(c.to_lowercase()).unwrap_or(c)
}

fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
    chars.next().filter(|_| chars.next().is_none())
}

fn in_set(items: &[Item], any_case: bool, c: char) -> bool {
    let holds = |c: char| {
        items.iter().any(|&item| match item {
            Item::Range(first, last) => (first..=last).contains(&c),
            Item::Digit(is) => c.is_ascii_digit() == is,
            Item::Space(is) => c.is_whitespace() == is,
            Item::Word(is) => is_word(c) == is,
        })
    };
    holds(c) || any_case && (holds(lowercase(c)) || single(c.to_uppercase()).is_some_and(holds))
}

impl Node {
    /// Adds the ASCII characters it can start with to the bits, and says whether it can be empty.
    fn starts(&self, first: &mut u128) -> bool {
        let mut add = |fits: &dyn Fn(char) -> bool| {
            for byte in 0..128u8 {
                *first |= u128::from(fits(char::from(byte))) << byte;
            }
            false
        };
        match self {
            Self::Char(own) => add(&|c| c == *own),
            Self::Letter(own) => add(&|c| lowercase(c) == *own),
            Self::Any => add(&|c| c != '\n'),
            Self::Set {
                items,
                negated,
                any_case,
            } => add(&|c| in_set(items, *any_case, c) != *negated),
            Self::Assert(_) | Self::Look { .. } => true,
            Self::Capture(_, node) => node.starts(first),
            Self::Repeat { node, min, .. } => node.starts(first) || *min == 0,
            Self::Concat(nodes) => nodes.iter().all(|node| node.starts(first)),
            Self::Either(nodes) => {
                let empty = nodes.iter().filter(|node| node.starts(first));
                empty.count() > 0
            }
        }
    }

    /// How many characters it matches, if that is always the same.
    fn length(&self) -> Option<usize> {
        match self {
            Self::Char(_) | Self::Letter(_) | Self::Any | Self::Set { .. } => Some(1),
            Self::Assert(_) | Self::Look { .. } => Some(0),
            Self::Capture(_, node) => node.length(),
            Self::Repeat { node, min, max, .. } => {
                (Some(*min) == *max).then_some(node.length()? * min)
            }
            Self::Concat(nodes) => nodes.iter().map(Self::length).sum(),
            Self::Either(nodes) => {
                let length = nodes.first()?.length()?;
                let same = nodes.iter().all(|node| node.length() == Some(length));
                same.then_some(length)
            }
        }
    }
}

#[derive(Default)]
struct Compiler {
    steps: Vec<Step>,
    items: Vec<Item>,
}

impl Compiler {
    /// Where the next step goes.
    fn next(&self) -> Result<u16> {
        u16::try_from(self.steps.len()).map_err(|_| "too many steps")
    }

    /// Adds a step whose target is only known later, see `set`.
    fn reserve(&mut self) -> usize {
        self.steps.push(Step::Done);
        self.steps.len() - 1
    }

    fn add(&mut self, node: &Node) -> Result<()> {
        match node {
            Node::Char(c) => self.steps.push(Step::Char(*c)),
            Node::Letter(c) => self.steps.push(Step::Letter(*c)),
            Node::Any => self.steps.push(Step::Any),
            Node::Set {
                items,
                negated,
                any_case,
            } => {
                let known = self.items.windows(items.len()).position(|own| own == items);
                let start = known.unwrap_or(self.items.len());
                if known.is_none() {
                    self.items.extend(items);
                }
                self.steps.push(Step::Set {
                    start: u16::try_from(start).map_err(|_| "too many classes")?,
                    length: u8::try_from(items.len()).map_err(|_| "too large a class")?,
                    negated: *negated,
                    any_case: *any_case,
                });
            }
            Node::Assert(assertion) => self.steps.push(Step::Assert(*assertion)),
            Node::Capture(index, node) => {
                let slot = u8::try_from(2 + 2 * index).map_err(|_| "too many groups")?;
                self.steps.push(Step::Save(slot));
                self.add(node)?;
                self.steps.push(Step::Save(slot + 1));
            }
            Node::Look {
                behind,
                negated,
                node,
            } => {
                let back = if *behind { node.length() } else { Some(0) };
                let back = back.ok_or("a look-behind of no fixed length")?;
                let look = self.reserve();
                self.add(node)?;
                self.steps.push(Step::Done);
                self.steps[look] = Step::Look {
                    negated: *negated,
                    back: u8::try_from(back).map_err(|_| "too long a look-behind")?,
                    next: self.next()?,
                };
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => self.repeat(node, *min, *max, *greedy)?,
            Node::Concat(nodes) => {
                for node in nodes {
                    self.add(node)?;
                }
            }
            Node::Either(nodes) => {
                let mut jumps = Vec::new();
                for (index, node) in nodes.iter().enumerate() {
                    if index + 1 == nodes.len() {
                        self.add(node)?;
                        break;
                    }
                    let split = self.reserve();
                    self.add(node)?;
                    jumps.push(self.reserve());
                    self.branch(split, true)?;
                }
                for jump in jumps {
                    self.steps[jump] = Step::Jump(self.next()?);
                }
            }
        }
        Ok(())
    }

    fn repeat(&mut self, node: &Node, min: usize, max: Option<usize>, greedy: bool) -> Result<()> {
        for _ in 0..min {
            self.add(node)?;
        }
        let Some(max) = max else {
            if node.starts(&mut 0) {
                return Err("an endless repeat of what can be empty");
            }
            let split = self.reserve();
            self.add(node)?;
            self.steps.push(Step::Jump(
                u16::try_from(split).map_err(|_| "too many steps")?,
            ));
            return self.branch(split, greedy);
        };
        let mut splits = Vec::new();
        for _ in min..max {
            splits.push(self.reserve());
            self.add(node)?;
        }
        splits
            .into_iter()
            .try_for_each(|split| self.branch(split, greedy))
    }

    /// Makes the step choose between the one after it and the next one added.
    fn branch(&mut self, split: usize, inside_first: bool) -> Result<()> {
        let after = self.next()?;
        let inside = u16::try_from(split + 1).map_err(|_| "too many steps")?;
        self.steps[split] = if inside_first {
            Step::Split(inside, after)
        } else {
            Step::Split(after, inside)
        };
        Ok(())
    }
}

struct Parser {
    source: &'static str,
    at: usize,
    /// Whether a `(?i)` is in force.
    any_case: bool,
    groups: Vec<&'static str>,
}

impl Parser {
    fn rest(&self) -> &'static str {
        &self.source[self.at..]
    }

    fn eat(&mut self, token: &str) -> bool {
        let found = self.rest().starts_with(token);
        if found {
            self.at += token.len();
        }
        found
    }

    fn next(&mut self) -> Result<char> {
        let c = self.rest().chars().next().ok_or("an unfinished pattern")?;
        self.at += c.len_utf8();
        Ok(c)
    }

    /// The text up to the token, which is left out.
    fn until(&mut self, token: char) -> Result<&'static str> {
        let (text, _) = self.rest().split_once(token).ok_or("an unfinished group")?;
        self.at += text.len() + token.len_utf8();
        Ok(text)
    }

    /// Alternatives, up to the end of the group or the pattern.
    fn either(&mut self) -> Result<Node> {
        let any_case = self.any_case;
        let mut nodes = vec![self.concat()?];
        while self.eat("|") {
            nodes.push(self.concat()?);
        }
        self.any_case = any_case;
        Ok(if nodes.len() == 1 {
            nodes.remove(0)
        } else {
            Node::Either(nodes)
        })
    }

    fn concat(&mut self) -> Result<Node> {
        let mut nodes = Vec::new();
        while !self.rest().is_empty() && !self.rest().starts_with(['|', ')']) {
            if self.eat("(?i)") {
                self.any_case = true;
                continue;
            }
            let node = self.single()?;
            nodes.push(self.repeated(node)?);
        }
        Ok(Node::Concat(nodes))
    }

    fn repeated(&mut self, node: Node) -> Result<Node> {
        let (min, max) = if self.eat("*") {
            (0, None)
        } else if self.eat("+") {
            (1, None)
        } else if self.eat("?") {
            (0, Some(1))
        } else if self.eat("{") {
            let bounds = self.until('}')?;
            let number = |digits: &str| digits.parse().map_err(|_| "a repeat without a number");
            match bounds.split_once(',') {
                Some((min, "")) => (number(min)?, None),
                Some((min, max)) => (number(min)?, Some(number(max)?)),
                None => (number(bounds)?, Some(number(bounds)?)),
            }
        } else {
            return Ok(node);
        };
        Ok(Node::Repeat {
            node: Box::new(node),
            min,
            max,
            greedy: !self.eat("?"),
        })
    }

    fn single(&mut self) -> Result<Node> {
        Ok(match self.next()? {
            '(' => return self.group(),
            '[' => return self.class(),
            '.' => Node::Any,
            '^' => Node::Assert(Assertion::Start),
            '$' => Node::Assert(Assertion::End),
            '*' | '+' | '?' | '{' => return Err("a repeat of nothing"),
            '\\' if self.eat("b") => Node::Assert(Assertion::Boundary),
            '\\' if self.eat("A") => Node::Assert(Assertion::Start),
            '\\' if self.eat("z") => Node::Assert(Assertion::End),
            '\\' => match self.escape()? {
                Item::Range(c, _) => self.literal(c),
                item => Node::Set {
                    items: vec![item],
                    negated: false,
                    any_case: false,
                },
            },
            c => self.literal(c),
        })
    }

    fn literal(&self, c: char) -> Node {
        if self.any_case && (lowercase(c) != c || single(c.to_uppercase()) != Some(c)) {
            Node::Letter(lowercase(c))
        } else {
            Node::Char(c)
        }
    }

    /// What follows a backslash, inside a class or not.
    fn escape(&mut self) -> Result<Item> {
        Ok(match self.next()? {
            'd' => Item::Digit(true),
            'D' => Item::Digit(false),
            's' => Item::Space(true),
            'S' => Item::Space(false),
            'w' => Item::Word(true),
            'W' => Item::Word(false),
            'x' => {
                let digits = self.rest().get(..2).ok_or("an unfinished \\x")?;
                self.at += 2;
                let c = u8::from_str_radix(digits, 16).map_err(|_| "a \\x without a number")?;
                Item::Range(c.into(), c.into())
            }
            c if c.is_ascii_punctuation() => Item::Range(c, c),
            _ => return Err("an unknown escape"),
        })
    }

    fn group(&mut self) -> Result<Node> {
        let any_case = self.any_case;
        let look = [
            ("?=", false, false),
            ("?!", false, true),
            ("?<=", true, false),
            ("?<!", true, true),
        ];
        let look = look.into_iter().find(|&(token, ..)| self.eat(token));
        let node = if let Some((_, behind, negated)) = look {
            Node::Look {
                behind,
                negated,
                node: Box::new(self.either()?),
            }
        } else if self.eat("?P<") {
            let index = self.groups.len();
            let name = self.until('>')?;
            self.groups.push(name);
            Node::Capture(index, Box::new(self.either()?))
        } else if self.eat("?:") {
            self.either()?
        } else if self.eat("?i:") {
            self.any_case = true;
            self.either()?
        } else {
            return Err("an unknown kind of group");
        };
        self.any_case = any_case;
        if self.eat(")") {
            Ok(node)
        } else {
            Err("an unclosed parenthesis")
        }
    }

    fn class(&mut self) -> Result<Node> {
        let negated = self.eat("^");
        let mut items = Vec::new();
        while !self.eat("]") {
            let mut one = || match self.next()? {
                '\\' => self.escape(),
                c => Ok(Item::Range(c, c)),
            };
            let item = one()?;
            let range = self.rest().starts_with('-') && !self.rest().starts_with("-]");
            items.push(match item {
                Item::Range(first, _) if range => {
                    self.at += 1;
                    match self.next()? {
                        '\\' => return Err("an escape as the end of a range"),
                        last => Item::Range(first, last),
                    }
                }
                item => item,
            });
        }
        Ok(Node::Set {
            items,
            negated,
            any_case: self.any_case,
        })
    }
}
