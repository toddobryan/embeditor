//! Splitting programs into tokens, to color them.
//!
//! To add a language, write a module with a function like [`racket::tokens`],
//! and add a variant to [`Language`].

use std::ops::Range;

mod racket;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Racket,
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

impl Language {
    /// By the name that [`ExportCtx`](crate::ExportCtx) uses.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "racket" => Some(Self::Racket),
            _ => None,
        }
    }

    /// A whole document's tokens, in order. White space and embeds aren't in
    /// any, unless they're inside one.
    ///
    /// There's no way to do only part of a document: one quote mark can change
    /// everything after it.
    pub fn tokens(self, text: &str) -> Vec<Token> {
        let text: Vec<char> = text.chars().collect();
        match self {
            Self::Racket => racket::tokens(&text),
        }
    }
}
