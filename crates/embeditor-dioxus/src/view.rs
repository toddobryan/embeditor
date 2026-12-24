//! Documents as elements.
//!
//! ```text
//! .em-doc[data-path]          one per document, root or nested
//!   .em-line                  one per line, in order
//!     .em-text                a run of text
//!     .em-embed[data-embed]   an embed; a nested box contains an .em-doc
//! ```
//!
//! `page.js` relies on this shape. An embed is one char in its line, so
//! editing inside a box leaves the enclosing line's text unchanged and only
//! the box's own lines are redrawn.

use std::collections::HashMap;

use dioxus::prelude::*;
use embeditor_core::builtin::{Comment, Image, TextBlock};
use embeditor_core::{Document, Editor, EmbedId, Path};

use crate::image::Images;

/// Identifies a document within its editor, e.g. `r-0-3`.
pub fn path_key(path: &[EmbedId]) -> String {
    path.iter()
        .fold("r".to_owned(), |key, id| format!("{key}-{}", id.index()))
}

pub fn parse_path_key(key: &str) -> Option<Path> {
    key.split('-')
        .skip(1)
        .map(|n| EmbedId::new(n.parse().ok()?))
        .collect()
}

/// Line texts, each with a key made of its text, its number among equal
/// lines, and the generation (see [`Editor::generation`]). Inserting a line
/// changes none of the others' keys, so they aren't redrawn.
fn lines(doc: &Document, generation: u64) -> Vec<(String, String)> {
    let mut seen = HashMap::<String, usize>::new();
    doc.text()
        .lines()
        .map(|line| {
            let text = line.to_string();
            let text = text.trim_end_matches(['\r', '\n']).to_owned();
            let n = seen.entry(text.clone()).or_default();
            *n += 1;
            (format!("{generation}.{n}.{text}"), text)
        })
        .collect()
}

#[component]
pub fn DocView(editor: Signal<Editor>, path: Path) -> Element {
    let key = path_key(&path);
    let revision = use_memo(move || editor.read().revision());
    // A DocView always shows the same path: its line is redrawn from scratch
    // if the snips in it change.
    let shown = path.clone();
    let lines = use_memo(move || {
        revision();
        let ed = editor.peek();
        ed.doc_at(&shown)
            .map(|doc| lines(doc, ed.generation()))
            .unwrap_or_default()
    });
    rsx! {
        div { class: "em-doc", "data-path": key,
            for (key , text) in lines() {
                LineView { key: "{key}", editor, path: path.clone(), text }
            }
        }
    }
}

enum Piece {
    Text(String),
    Embed(EmbedId),
}

fn pieces(line: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    for c in line.chars() {
        match (EmbedId::from_char(c), out.last_mut()) {
            (Some(id), _) => out.push(Piece::Embed(id)),
            (None, Some(Piece::Text(run))) => run.push(c),
            (None, _) => out.push(Piece::Text(c.into())),
        }
    }
    out
}

#[component]
fn LineView(editor: Signal<Editor>, path: Path, text: String) -> Element {
    rsx! {
        div { class: "em-line",
            for piece in pieces(&text) {
                match piece {
                    Piece::Text(run) => rsx! {
                        span { class: "em-text", "{run}" }
                    },
                    Piece::Embed(id) => rsx! {
                        EmbedView { editor, path: path.clone(), id }
                    },
                }
            }
        }
    }
}

#[component]
fn EmbedView(editor: Signal<Editor>, path: Path, id: EmbedId) -> Element {
    let key = id.index();
    let images = use_context::<Images>();
    // Within a generation an id always means the same object, and boxes
    // follow their own contents, so there's no need to subscribe.
    let ed = editor.peek();
    let Some(embed) = ed.doc_at(&path).and_then(|doc| doc.embed(id)) else {
        return rsx! {
            span { class: "em-embed em-unknown", "data-embed": key, "?" }
        };
    };
    if embed.nested().is_some() {
        let mut inner = path;
        inner.push(id);
        let comment = embed.as_any().is::<Comment>();
        return rsx! {
            BoxView { editor, path: inner, id, comment }
        };
    }
    if let Some(img) = embed.as_any().downcast_ref::<Image>() {
        // page.js fills in the source. The size is known up front, so lines don't move as images load.
        return rsx! {
            img {
                class: "em-embed em-image",
                "data-embed": key,
                "data-image": images.key(img),
                width: img.width,
                height: img.height,
                alt: "Embedded image",
                draggable: false,
            }
        };
    }
    if let Some(block) = embed.as_any().downcast_ref::<TextBlock>() {
        return rsx! {
            span { class: "em-embed em-text-block", "data-embed": key, "{block.text}" }
        };
    }
    rsx! {
        span { class: "em-embed em-unknown", "data-embed": key, "{embed.kind()}" }
    }
}

#[component]
fn BoxView(editor: Signal<Editor>, path: Path, id: EmbedId, comment: bool) -> Element {
    let here = path.clone();
    let active = use_memo(move || editor.read().selection().path.starts_with(&here));
    rsx! {
        div {
            class: "em-embed em-box",
            class: if comment { "em-comment" },
            class: if active() { "em-active" },
            "data-embed": id.index(),
            DocView { editor, path }
        }
    }
}
