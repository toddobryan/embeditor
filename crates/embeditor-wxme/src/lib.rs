//! Converts files from DrRacket to embeditor documents.
//!
//! DrRacket saves a program as plain text if it can, and as WXME if it has
//! images or boxes. Racket's `wxme-lib` was the guide to that format.
//!
//! - [`datum`]: the notation in which it's written.
//! - [`read`]: its structure.
//! - [`drawing`]: images made with `2htdp/image`.
//! - [`picture`]: ordinary images.

mod colors;
mod datum;
mod drawing;
mod picture;
mod read;

use embeditor_core::{DocError, Document};
use thiserror::Error;

pub struct Converted {
    pub document: Document,
    /// What the user should know about, such as snips we didn't recognize.
    pub notes: Vec<String>,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("this isn't a WXME file")]
    NotWxme,
    #[error(
        "this file is from an old version of DrRacket or DrScheme; \
         open it in a current one and save it again first"
    )]
    TooOld,
    #[error("this file uses WXME version {0}, which is newer than we know")]
    TooNew(u32),
    #[error("not a valid WXME file: expected {expected} at byte {at}")]
    Malformed { expected: &'static str, at: usize },
    #[error("the file is too large or too deeply nested")]
    TooBig,
    #[error(transparent)]
    Document(#[from] DocError),
}

/// Whether a file is in DrRacket's format for programs with images or boxes.
pub fn is_wxme(bytes: &[u8]) -> bool {
    read::version(bytes).is_ok()
}

pub fn convert(bytes: &[u8]) -> Result<Converted, Error> {
    read::file(bytes)
}
