//! Racket's tokens, exactly as DrRacket's `syntax-color/racket-lexer` finds
//! them. `tests/tokens.rkt` compares the two.
//!
//! That lexer takes the longest match of several patterns, or the first of
//! equals. Here, the first char or two decide which ones could match.

use super::{Kind, Token};
use crate::is_embed_char;

pub fn tokens(text: &[char]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut ignored = Ignored::default();
    let mut at = 0;
    while let Some(&c) = text.get(at) {
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        if is_embed_char(c) {
            ignored.after(Part::Datum);
            at += 1;
            continue;
        }
        let (kind, len, part) = Lexer { text, at }.token();
        out.push(Token {
            range: at..at + len,
            kind,
            ignored: ignored.now(),
        });
        ignored.after(part);
        at += len;
    }
    out
}

/// What a token does to the expression around it.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// It's an expression by itself.
    Datum,
    /// More has to follow, or it doesn't count, as with quotes and comments.
    Continue,
    Open,
    Close,
    /// `#;`, which comments out the next expression.
    Ignore,
}

/// For each `#;` whose expression hasn't ended, how many parentheses are open
/// in that expression.
#[derive(Default)]
struct Ignored(Vec<i32>);

impl Ignored {
    fn now(&self) -> bool {
        !self.0.is_empty()
    }

    fn after(&mut self, part: Part) {
        if part == Part::Ignore {
            self.0.push(0);
            return;
        }
        let Some(open) = self.0.last_mut() else {
            return;
        };
        match part {
            Part::Open => *open += 1,
            Part::Close => *open -= 1,
            _ => {}
        }
        if *open == 0 && matches!(part, Part::Close | Part::Datum) {
            self.0.pop();
        }
    }
}

fn delimits(c: char) -> bool {
    "\",'`()[]{};".contains(c) || c.is_whitespace()
}

/// One token, starting at `at`. An embed matches no pattern, so most tokens
/// end before one.
#[derive(Clone, Copy)]
struct Lexer<'a> {
    text: &'a [char],
    at: usize,
}

type Found = (Kind, usize, Part);

impl Lexer<'_> {
    /// The char this far into the token. `None` at an embed or the end.
    fn get(self, i: usize) -> Option<char> {
        let c = *self.text.get(self.at + i)?;
        (!is_embed_char(c)).then_some(c)
    }

    /// Where the chars that fit end, going on from `i`.
    fn skip(self, mut i: usize, fits: impl Fn(char) -> bool) -> usize {
        while self.get(i).is_some_and(&fits) {
            i += 1;
        }
        i
    }

    fn starts_with(self, s: &str) -> bool {
        s.chars().enumerate().all(|(i, c)| self.get(i) == Some(c))
    }

    fn token(self) -> Found {
        use Kind::*;
        let first = self.get(0).expect("not at an embed or the end");
        match first {
            '(' | '[' | '{' => (Paren, 1, Part::Open),
            ')' | ']' | '}' => (Paren, 1, Part::Close),
            ';' => (Comment, self.line(1), Part::Continue),
            '"' => self.string(0),
            '\'' | '`' => (Constant, 1, Part::Continue),
            ',' if self.get(1) == Some('@') => (Other, 2, Part::Continue),
            ',' => (Other, 1, Part::Continue),
            '#' => self.hash(),
            _ => self.name(),
        }
    }

    /// The end of the line, going on from `i`, whatever embeds are in it.
    fn line(self, i: usize) -> usize {
        let rest = &self.text[self.at + i..];
        i + rest.iter().take_while(|&&c| c != '\n').count()
    }

    fn hash(self) -> Found {
        use Kind::*;
        let second = self.get(1);
        match second {
            Some('\\') => return self.character(),
            Some(';') => return (Comment, 2, Part::Ignore),
            Some('|') => return self.block_comment(),
            Some('\'' | '`' | '&') => return (Constant, 2, Part::Continue),
            Some(',') if self.get(2) == Some('@') => return (Other, 3, Part::Continue),
            Some(',') => return (Other, 2, Part::Continue),
            Some('t' | 'f' | 'T' | 'F') => return self.boolean(),
            Some('"') => return self.string(1),
            Some('!') if matches!(self.get(2), Some(' ' | '/')) => return self.script(),
            Some('!') => {
                // Between `|`s, white space doesn't end a name.
                let (lang, name) = (self.lang(2), self.name());
                return if name.1 > lang.1 { name } else { lang };
            }
            _ => {}
        }
        if self.starts_with("#px\"") || self.starts_with("#rx\"") {
            return self.string(3);
        }
        if self.starts_with("#px#\"") || self.starts_with("#rx#\"") {
            return self.string(4);
        }
        if self.starts_with("#<<") {
            return self.here_string();
        }
        if self.starts_with("#lang ") {
            return self.lang(6);
        }
        if matches!(second, Some('c' | 'C')) && matches!(self.get(2), Some('s' | 'S' | 'i' | 'I')) {
            return (Other, 3, Part::Continue);
        }
        let digits = self.skip(1, |c| c.is_ascii_digit());
        if digits > 1 {
            // `#1=` and `#1#`.
            let end = self.skip(digits, |c| c == '#');
            if self.get(end) == Some('=') {
                return (Other, end + 1, Part::Continue);
            }
            if end > digits {
                return (Other, end, Part::Continue);
            }
        }
        // A vector, a hash table, or a structure.
        let prefix = ["#hasheqv", "#hashalw", "#hasheq", "#hash", "#s"]
            .into_iter()
            .find(|p| self.starts_with(p) && matches!(self.get(p.len()), Some('(' | '[' | '{')))
            .map_or(digits, str::len);
        if matches!(self.get(prefix), Some('(' | '[' | '{')) {
            return (Paren, prefix + 1, Part::Open);
        }
        self.name()
    }

    /// `#lang` or `#!`, whose length is `start`, and a language.
    fn lang(self, start: usize) -> Found {
        let end = self.skip(start, |c| !c.is_whitespace());
        let lang = |c: char| c.is_ascii_alphanumeric() || "+-_/".contains(c);
        let good = end > start
            && self.skip(start, lang) == end
            && self.get(start) != Some('/')
            && self.get(end - 1) != Some('/');
        let kind = if good { Kind::Other } else { Kind::Error };
        (kind, end, Part::Continue)
    }

    /// `#! ` or `#!/`, to the end of the line. A backslash continues it.
    fn script(self) -> Found {
        let mut i = 3;
        while let Some(c) = self.get(i) {
            if c == '\n' && self.get(i - 1) != Some('\\') {
                break;
            }
            i += 1;
        }
        (Kind::Comment, i, Part::Continue)
    }

    fn block_comment(self) -> Found {
        let rest = &self.text[self.at..];
        let mut depth = 1;
        let mut i = 2;
        while depth > 0 {
            match rest.get(i..i + 2) {
                Some(['#', '|']) => (depth, i) = (depth + 1, i + 2),
                Some(['|', '#']) => (depth, i) = (depth - 1, i + 2),
                Some(_) => i += 1,
                None => return (Kind::Error, rest.len(), Part::Continue),
            }
        }
        (Kind::Comment, i, Part::Continue)
    }

    fn boolean(self) -> Found {
        let end = self.skip(2, |c| !delimits(c));
        let good = end == 2 || self.starts_with("#true") && end == 5;
        if good || self.starts_with("#false") && end == 6 {
            (Kind::Constant, end, Part::Datum)
        } else {
            (Kind::Error, end, Part::Datum)
        }
    }

    fn character(self) -> Found {
        const NAMES: [&str; 11] = [
            "space",
            "newline",
            "nul",
            "null",
            "backspace",
            "tab",
            "linefeed",
            "vtab",
            "page",
            "return",
            "rubout",
        ];
        let Some(c) = self.get(2) else {
            return (Kind::Error, 2, Part::Datum);
        };
        let octal = |c: char| c.is_digit(8);
        let up_to = |start: usize, max: usize, fits: fn(char) -> bool| {
            self.skip(start, fits).min(start + max)
        };
        // The longest that's right, and the longest that's wrong.
        let mut good = 3;
        for name in NAMES {
            let same = name
                .chars()
                .enumerate()
                .all(|(i, n)| self.get(2 + i).is_some_and(|c| c.eq_ignore_ascii_case(&n)));
            if same {
                good = good.max(2 + name.len());
            }
        }
        let mut bad = self.skip(2, char::is_alphabetic);
        if ('0'..='3').contains(&c) {
            match up_to(3, 2, octal) {
                5 => good = 5,
                4 => bad = 4,
                _ => {}
            }
        }
        if let Some(max) = match c {
            'u' => Some(4),
            'U' => Some(8),
            _ => None,
        } {
            good = good.max(up_to(3, max, |c| c.is_ascii_hexdigit()));
        }
        if bad > good {
            (Kind::Error, bad, Part::Datum)
        } else {
            (Kind::Constant, good, Part::Datum)
        }
    }

    /// A string whose quote mark is at `quote`, after `#`, `#rx`, and so on.
    fn string(self, quote: usize) -> Found {
        let bytes = quote > 0 && self.get(quote - 1) == Some('#');
        let mut good = true;
        let mut i = quote + 1;
        loop {
            match self.get(i) {
                None => return (Kind::Error, i, Part::Datum),
                Some('"') => break,
                Some('\\') => {
                    let hex = self.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit());
                    good &= match self.get(i + 1) {
                        None => return (Kind::Error, i + 1, Part::Datum),
                        Some('x') => hex,
                        Some('u' | 'U') => hex && !bytes,
                        Some(c) => "\"\\abtnvfre'\n01234567".contains(c),
                    };
                    i += 2;
                }
                Some(c) => {
                    good &= !bytes || c <= '\u{ff}';
                    i += 1;
                }
            }
        }
        let kind = if good { Kind::String } else { Kind::Error };
        (kind, i + 1, Part::Datum)
    }

    /// `#<<END`, then lines until one is `END`.
    fn here_string(self) -> Found {
        let mut end = self.skip(3, |c| c != '\n');
        let ender = &self.text[self.at + 3..self.at + end];
        if ender.is_empty() || self.get(end) != Some('\n') {
            return (Kind::Error, end, Part::Datum);
        }
        loop {
            let start = end + 1;
            end = self.skip(start, |c| c != '\n');
            let embed = self.get(end).is_none() && self.at + end < self.text.len();
            if !embed && self.text[self.at + start..self.at + end] == *ender {
                return (Kind::String, end, Part::Datum);
            }
            if self.get(end).is_none() {
                return (Kind::Error, end, Part::Datum);
            }
        }
    }

    /// A name, a number, or a keyword: what's left, up to a delimiter.
    fn name(self) -> Found {
        let mut good = true;
        let mut i = 0;
        while let Some(c) = self.get(i) {
            match c {
                '\\' if self.get(i + 1).is_some() => i += 2,
                '\\' => {
                    good = false;
                    i += 1;
                }
                '|' => {
                    i = self.skip(i + 1, |c| c != '|');
                    if self.get(i).is_none() {
                        good = false;
                        break;
                    }
                    i += 1;
                }
                c if delimits(c) => break,
                _ => i += 1,
            }
        }
        let text = &self.text[self.at..self.at + i];
        let kind = match text {
            ['.'] => return (Kind::Other, 1, Part::Continue),
            _ if is_number(text) => Kind::Constant,
            _ if !good => Kind::Error,
            ['#', ':', ..] => Kind::Keyword,
            ['#', '%', ..] => Kind::Symbol,
            ['#', ..] => Kind::Error,
            _ => Kind::Symbol,
        };
        (kind, i, Part::Datum)
    }
}

fn is_number(text: &[char]) -> bool {
    // Most names aren't, and can be told from numbers by how they start.
    if !matches!(text, ['0'..='9' | '+' | '-' | '.' | '#', ..]) {
        return false;
    }
    let mut radix = None;
    let mut exactness = false;
    let mut rest = text;
    while let ['#', c, tail @ ..] = rest {
        match c.to_ascii_lowercase() {
            'b' if radix.is_none() => radix = Some(2),
            'o' if radix.is_none() => radix = Some(8),
            'd' if radix.is_none() => radix = Some(10),
            'x' if radix.is_none() => radix = Some(16),
            'e' | 'i' if !exactness => exactness = true,
            _ => return false,
        }
        rest = tail;
    }
    let digits = Digits {
        text: rest,
        radix: radix.unwrap_or(10),
        extended: false,
    };
    let extended = Digits {
        extended: true,
        ..digits
    };
    digits.is_complex() || !exactness && extended.real(0) == Some(rest.len())
}

/// Each method finds where something that starts at `i` ends.
#[derive(Clone, Copy)]
struct Digits<'a> {
    text: &'a [char],
    radix: u32,
    /// An extflonum, with `t` as its exponent marker.
    extended: bool,
}

impl Digits<'_> {
    fn get(self, i: usize) -> Option<char> {
        self.text.get(i).copied()
    }

    fn skip(self, mut i: usize, fits: impl Fn(char) -> bool) -> usize {
        while self.get(i).is_some_and(&fits) {
            i += 1;
        }
        i
    }

    fn is_sign(self, i: usize) -> bool {
        matches!(self.get(i), Some('+' | '-'))
    }

    /// Whether only an `i` is left.
    fn ends_with_i(self, i: usize) -> bool {
        matches!(self.text.get(i..), Some(['i' | 'I']))
    }

    fn is_complex(self) -> bool {
        if self.is_sign(0) && self.ends_with_i(1) {
            return true;
        }
        let Some(end) = self.real(0) else {
            return false;
        };
        match self.get(end) {
            None => true,
            Some('i' | 'I') => self.is_sign(0) && self.ends_with_i(end),
            Some('@') => self.real(end + 1) == Some(self.text.len()),
            Some('+' | '-') => {
                self.ends_with_i(end + 1) || self.real(end).is_some_and(|end| self.ends_with_i(end))
            }
            _ => false,
        }
    }

    fn real(self, i: usize) -> Option<usize> {
        if !self.is_sign(i) {
            return self.unsigned(i);
        }
        self.special(i + 1).or_else(|| self.unsigned(i + 1))
    }

    /// `inf.0` and so on.
    fn special(self, i: usize) -> Option<usize> {
        let text: String = self.text.get(i..i + 5)?.iter().collect();
        let good = match &*text.to_ascii_lowercase() {
            "inf.0" | "nan.0" | "inf.f" | "nan.f" => !self.extended,
            "inf.t" | "nan.t" => self.extended,
            _ => false,
        };
        good.then_some(i + 5)
    }

    fn digits(self, i: usize) -> usize {
        self.skip(i, |c| c.is_digit(self.radix))
    }

    fn hashes(self, i: usize) -> usize {
        self.skip(i, |c| c == '#')
    }

    fn unsigned(self, i: usize) -> Option<usize> {
        let whole = self.digits(i);
        if whole == i {
            // `.5`
            let end = self.digits(i + 1);
            let good = self.get(i) == Some('.') && end > i + 1;
            return good.then(|| self.exponent(self.hashes(end)));
        }
        let end = self.hashes(whole);
        match self.get(end) {
            Some('/') => {
                let bottom = self.digits(end + 1);
                (bottom > end + 1).then(|| self.exponent(self.hashes(bottom)))
            }
            Some('.') if end > whole => Some(self.exponent(self.hashes(end + 1))),
            Some('.') => Some(self.exponent(self.hashes(self.digits(end + 1)))),
            _ => Some(self.exponent(end)),
        }
    }

    /// Goes past an exponent, if there is one.
    fn exponent(self, i: usize) -> usize {
        let markers = match (self.extended, self.radix) {
            (true, _) => "t",
            (false, 16) => "sl",
            (false, _) => "esfdl",
        };
        let marked = self
            .get(i)
            .is_some_and(|c| markers.contains(c.to_ascii_lowercase()));
        let start = i + 1 + usize::from(self.is_sign(i + 1));
        let end = self.digits(start);
        if marked && end > start { end } else { i }
    }
}
