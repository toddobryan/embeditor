//! Loading images in exported Racket programs.
//!
//! The teaching languages have no function that can load an image made with
//! `2htdp/image`. But they can require a file, so documents are saved with one
//! that can, and exported programs require it.

use crate::builtin::Image;
use crate::document::Document;

/// A generated file, like the read-only view.
pub const HELPER_FILE: &str = "embeditor-images.rkt";
pub(crate) const HELPER: &str = include_str!("embeditor-images.rkt");

/// Where in a document to require the helper: in the line with the language,
/// so that the numbers of the lines don't change. `None` if it has no images,
/// or isn't a program in a language we know.
pub(crate) fn helper_place(doc: &Document) -> Option<usize> {
    if !has_images(doc) {
        return None;
    }
    let text = doc.text();
    for (n, line) in text.lines().enumerate() {
        let line = line.to_string();
        // DrRacket puts comments before its older form of header.
        if line.trim().is_empty() || line.starts_with(';') {
            continue;
        }
        let end = if line.starts_with("#reader(lib \"htdp-") {
            line.trim_end().chars().count()
        } else {
            let name = line.strip_prefix("#lang ")?.split_whitespace().next()?;
            let known = ["htdp/", "racket/"]
                .iter()
                .any(|start| name.starts_with(start));
            if !known && name != "racket" {
                return None;
            }
            // What follows on the line might be a comment.
            let before = line.find(name)? + name.len();
            line[..before].chars().count()
        };
        return Some(text.line_to_char(n) + end);
    }
    None
}

fn has_images(doc: &Document) -> bool {
    doc.live_embed_ids().into_iter().any(|id| {
        doc.embed(id).is_some_and(|embed| {
            embed.as_any().is::<Image>() || embed.nested().is_some_and(has_images)
        })
    })
}
