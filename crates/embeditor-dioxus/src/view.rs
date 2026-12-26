//! Documents as elements.
//!
//! ```text
//! .em-doc[data-path]          one per document, root or nested
//!   .em-line                  one per line, in order
//!     .em-text                a run of text, in one color
//!     .em-embed[data-embed]   an embed; a nested box contains an .em-doc
//! ```
//!
//! `page.js` relies on this shape. An embed is one char in its line, so
//! editing inside a box leaves the enclosing line's text unchanged and only
//! the box's own lines are redrawn.

use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use embeditor_core::builtin::{Comment, Image, TextBlock};
use embeditor_core::syntax::{Colorer, Kind};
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

/// How a run of text looks. `None` is for text that isn't in any color.
type Style = Option<(Kind, bool)>;

/// Part of a line, shown by one element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    Text(Style),
    Embed(EmbedId),
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    /// The line's text, its number among equal lines, and the generation (see
    /// [`Editor::generation`]). Inserting a line changes none of the others'
    /// keys, so they aren't redrawn.
    key: String,
    text: Rc<str>,
    /// Each with its length in bytes. These can change without the key, as when
    /// a comment starts above.
    pieces: Rc<[(usize, Piece)]>,
}

fn lines(doc: &Document, generation: u64, colorer: Option<Colorer>) -> Vec<Line> {
    let text = doc.text().to_string();
    let tokens = colorer.map_or(vec![], |Colorer(tokens)| tokens(&text));
    let mut tokens = tokens.iter().peekable();
    let mut seen = HashMap::<&str, usize>::new();
    let mut at = 0;
    let mut pieces = Vec::new();
    text.split('\n')
        .map(|line| {
            let line = line.strip_suffix('\r').inspect(|_| at += 1).unwrap_or(line);
            pieces.clear();
            let mut blank = true;
            for c in line.chars() {
                while tokens.next_if(|token| token.range.end <= at).is_some() {}
                let piece = EmbedId::from_char(c).map_or_else(
                    || {
                        let token = tokens.peek().filter(|token| token.range.start <= at);
                        let style = token.map(|token| (token.kind, token.ignored));
                        Piece::Text(style.filter(|&style| style != (Kind::Other, false)))
                    },
                    Piece::Embed,
                );
                add(&mut pieces, &mut blank, c, piece);
                at += 1;
            }
            at += 1;
            let n = seen.entry(line).or_default();
            *n += 1;
            Line {
                key: format!("{generation}.{n}.{line}"),
                text: line.into(),
                pieces: pieces.as_slice().into(),
            }
        })
        .collect()
}

/// Add a char, to the last piece if it can take it, to have fewer elements.
/// White space looks the same in any color. `blank` is whether the last piece
/// has only that.
fn add(pieces: &mut Vec<(usize, Piece)>, blank: &mut bool, c: char, piece: Piece) {
    let space = c.is_whitespace();
    if let (Some((len, last @ Piece::Text(_))), Piece::Text(_)) = (pieces.last_mut(), piece) {
        if *blank {
            *last = piece;
        }
        if *last == piece || space {
            *len += c.len_utf8();
            *blank &= space;
            return;
        }
    }
    pieces.push((c.len_utf8(), piece));
    *blank = space;
}

fn class(style: Style) -> &'static str {
    let Some((kind, ignored)) = style else {
        return "em-text";
    };
    // In two versions, the second for what's commented out.
    macro_rules! class {
        ($name:literal) => {
            if ignored {
                concat!("em-text em-tok-ignored", $name)
            } else {
                concat!("em-text", $name)
            }
        };
    }
    match kind {
        Kind::Comment => class!(" em-tok-comment"),
        Kind::String => class!(" em-tok-string"),
        Kind::Constant => class!(" em-tok-constant"),
        Kind::Symbol => class!(" em-tok-symbol"),
        Kind::Keyword => class!(" em-tok-keyword"),
        Kind::Paren => class!(" em-tok-paren"),
        Kind::Error => class!(" em-tok-error"),
        Kind::Other => class!(""),
    }
}

#[component]
pub fn DocView(
    editor: Signal<Editor>,
    path: Path,
    /// Whether it's a comment box, whose text isn't code.
    #[props(default)]
    comment: bool,
) -> Element {
    let key = path_key(&path);
    let colorer = use_context::<Option<Colorer>>().filter(|_| !comment);
    let revision = use_memo(move || editor.read().revision());
    // A DocView always shows the same path: its line is redrawn from scratch
    // if the snips in it change.
    let shown = path.clone();
    let lines = use_memo(move || {
        revision();
        let ed = editor.peek();
        ed.doc_at(&shown)
            .map(|doc| lines(doc, ed.generation(), colorer))
            .unwrap_or_default()
    });
    rsx! {
        div { class: "em-doc", "data-path": key,
            for line in lines.read().iter() {
                LineView {
                    key: "{line.key}",
                    editor,
                    path: path.clone(),
                    text: line.text.clone(),
                    pieces: line.pieces.clone(),
                }
            }
        }
    }
}

#[component]
fn LineView(
    editor: Signal<Editor>,
    path: Path,
    text: Rc<str>,
    pieces: Rc<[(usize, Piece)]>,
) -> Element {
    // With keys, an embed is moved rather than made to show another one when
    // the number of pieces before it changes.
    let mut at = 0;
    let pieces = pieces.iter().enumerate().map(|(i, &(len, piece))| {
        let run = &text[at..at + len];
        at += len;
        match piece {
            Piece::Text(style) => rsx! {
                span { key: "{i}", class: class(style), "{run}" }
            },
            Piece::Embed(id) => rsx! {
                EmbedView { key: "embed-{id.index()}", editor, path: path.clone(), id }
            },
        }
    });
    rsx! {
        div { class: "em-line", {pieces} }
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
            DocView { editor, path, comment }
        }
    }
}

#[cfg(test)]
mod tests {
    use embeditor_core::syntax::Token;

    use super::*;

    fn token(range: std::ops::Range<usize>, kind: Kind) -> Token {
        Token {
            range,
            kind,
            ignored: false,
        }
    }

    /// Each line's pieces, with their colors. An asterisk is an embed.
    fn show(text: &str, tokens: fn(&str) -> Vec<Token>) -> Vec<String> {
        let mut doc = Document::from_plain_text(&text.replace('*', ""));
        for (at, _) in text.char_indices().filter(|&(_, c)| c == '*') {
            let block = TextBlock { text: "".into() };
            doc.insert_embed(at, Box::new(block)).unwrap();
        }
        let show = |line: Line| {
            let mut rest = &*line.text;
            let pieces = line.pieces.iter().map(|&(len, piece)| {
                let (run, after) = rest.split_at(len);
                rest = after;
                match piece {
                    Piece::Text(style) => format!("{run}:{}", class(style).replace("em-tok-", "")),
                    Piece::Embed(_) => "*".to_owned(),
                }
            });
            pieces.collect::<Vec<_>>().join("|").replace("em-text ", "")
        };
        let lines = lines(&doc, 0, Some(Colorer(tokens)));
        lines.into_iter().map(show).collect()
    }

    #[test]
    fn runs_are_as_long_as_they_can_be() {
        let tokens = |_: &str| {
            vec![
                token(2..3, Kind::Paren),
                token(3..4, Kind::Symbol),
                token(5..6, Kind::Symbol),
                token(8..9, Kind::Constant),
                token(9..10, Kind::Paren),
                token(12..24, Kind::Other),
            ]
        };
        assert_eq!(
            show("  (f x* 1)\n\n#lang racket", tokens),
            [
                "  (:paren|f x:symbol|*| 1:constant|):paren",
                "",
                "#lang racket:em-text"
            ]
        );
    }

    #[test]
    fn tokens_can_go_on_for_lines() {
        let tokens = |_: &str| {
            let ignored = Token {
                ignored: true,
                ..token(18..19, Kind::Symbol)
            };
            vec![
                token(0..13, Kind::Comment),
                token(14..15, Kind::Symbol),
                token(16..18, Kind::Comment),
                ignored,
            ]
        };
        assert_eq!(
            show("#| a\n  * b\n|# c #;d", tokens),
            [
                "#| a:comment",
                "  :comment|*| b:comment",
                "|# :comment|c :symbol|#;:comment|d:ignored symbol"
            ]
        );
    }
}
