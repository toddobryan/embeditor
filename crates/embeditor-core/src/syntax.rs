//! Tokens, which decide the colors of a program.
//!
//! This crate knows no languages. A program using the editor supplies a
//! [`Colorer`] for its own. [`Brackets`] finds which brackets go together from
//! the tokens alone, so that works for any language.

use std::ops::Range;

/// Finds a whole document's tokens, in order and without overlaps. An embed is
/// one char, for which [`is_embed_char`](crate::is_embed_char) is true. What
/// isn't in a token has no color.
///
/// It's called again after every edit, so it must be fast, and must accept any
/// text, finished or not.
#[derive(Clone, Copy, Debug)]
pub struct Colorer(pub fn(&str) -> Vec<Token>);

/// Dioxus compares properties. If equal functions seem to differ, the only harm
/// is drawing the editor again.
impl PartialEq for Colorer {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// What a token is. These are DrRacket's categories, and two of ours, for
/// numbers and booleans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    String,
    Number,
    Boolean,
    /// A character, a quote mark, and so on. In DrRacket, numbers and booleans too.
    Constant,
    /// Any name, whatever it means.
    Symbol,
    /// Like `#:key`.
    Keyword,
    Paren,
    /// Something the language can't read, such as a string with no end.
    Error,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// In chars.
    pub range: Range<usize>,
    pub kind: Kind,
    /// It's part of an expression that's commented out.
    pub ignored: bool,
}

/// A bracket: a [`Kind::Paren`] token, whose last char is one of `()[]{}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bracket {
    pub range: Range<usize>,
    /// How many others it's inside, for choosing its color. The two of a pair
    /// have the same.
    ///
    /// One that opens at the start of a line counts as inside nothing. So while
    /// something above is unfinished, the colors below stay as they were.
    pub depth: usize,
    /// It closes nothing, or something that needs another kind of bracket.
    pub wrong: bool,
    /// The index of the other one of the pair, even if that's the wrong kind.
    partner: Option<usize>,
}

/// Part of a program to shade, because the cursor is next to its bracket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shade {
    pub range: Range<usize>,
    /// That of its brackets, so that its color can go with theirs.
    pub depth: usize,
    /// Its brackets don't match, or there's only one.
    pub wrong: bool,
}

/// All the brackets of a document, in order: one for each [`Kind::Paren`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brackets(Vec<Bracket>);

impl Brackets {
    /// `tokens` are those of `text`.
    pub fn new(text: &str, tokens: &[Token]) -> Self {
        let mut all: Vec<Bracket> = Vec::new();
        // Those still open: their indexes, and what closes them.
        let mut open: Vec<(usize, char)> = Vec::new();
        // Tokens are in order, so this only goes through the text once.
        let mut chars = text.chars();
        let mut next = 0;
        let mut before = None;
        for token in tokens.iter().filter(|token| token.kind == Kind::Paren) {
            let range = token.range.clone();
            if range.start > next {
                before = chars.nth(range.start - next - 1);
            }
            let Some(last) = chars.nth(range.len().saturating_sub(1)) else {
                break;
            };
            next = range.end;
            let line_start = before.is_none_or(|c| c == '\n');
            before = Some(last);

            let closer = match last {
                '(' => Some(')'),
                '[' => Some(']'),
                '{' => Some('}'),
                _ => None,
            };
            let i = all.len();
            let mut bracket = Bracket {
                range,
                depth: 0,
                wrong: false,
                partner: None,
            };
            if let Some(closer) = closer {
                if let Some(&(outer, _)) = open.last().filter(|_| !line_start) {
                    bracket.depth = all[outer].depth + 1;
                }
                open.push((i, closer));
            } else if let Some((partner, closer)) = open.pop() {
                bracket.depth = all[partner].depth;
                bracket.wrong = last != closer;
                bracket.partner = Some(partner);
                all[partner].partner = Some(i);
            } else {
                bracket.wrong = true;
            }
            all.push(bracket);
        }
        Self(all)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Bracket> {
        self.0.iter()
    }

    /// What to shade when the cursor is at `caret`: the pair that opens just
    /// after it, the pair that closes just before it, and every pair inside
    /// those. Outer ones come before inner ones.
    pub fn shades(&self, caret: usize) -> Vec<Shade> {
        let mut out = Vec::new();
        // The first one that isn't wholly before the cursor.
        let after = self.0.partition_point(|b| b.range.end <= caret);
        if let Some(i) = after.checked_sub(1)
            && self.0[i].range.end == caret
            && !self.opens(i)
        {
            self.shade(self.0[i].partner.unwrap_or(i), &mut out);
        }
        if self.0.get(after).is_some_and(|b| b.range.start == caret) && self.opens(after) {
            self.shade(after, &mut out);
        }
        out
    }

    fn opens(&self, i: usize) -> bool {
        match self.0[i].partner {
            Some(partner) => partner > i,
            None => !self.0[i].wrong,
        }
    }

    /// The pair that the bracket at `first` opens, and all in it.
    fn shade(&self, first: usize, out: &mut Vec<Shade>) {
        let Some(last) = self.0[first].partner else {
            out.push(Shade {
                range: self.0[first].range.clone(),
                depth: self.0[first].depth,
                wrong: true,
            });
            return;
        };
        for bracket in &self.0[first..=last] {
            // Inside a pair, every bracket has a partner.
            let Some(close) = bracket.partner.map(|i| &self.0[i]) else {
                continue;
            };
            if close.range.start < bracket.range.start {
                continue;
            }
            out.push(Shade {
                range: bracket.range.start..close.range.end,
                depth: bracket.depth,
                wrong: close.wrong,
            });
        }
    }
}
