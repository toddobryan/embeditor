//! Tokens, which decide the colors of a program.
//!
//! This crate knows no languages. A program using the editor supplies a
//! [`Colorer`] for its own.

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

/// What a token is, by DrRacket's categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    String,
    /// A number, a character, a quote mark, and so on.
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
