//! Documents as elements.
//!
//! ```text
//! .em-doc[data-path]          one per document, root or nested. Its
//!                             data-shades has what to shade in it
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
use embeditor_core::syntax::{Brackets, Colorer, Kind, Token};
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

/// How a run of text looks, and whether it's commented out. `None` is for text
/// that isn't in any color.
type Style = Option<(Look, bool)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Kind(Kind),
    /// A bracket, by its [`bracket_color`].
    Bracket(usize),
}

/// How many there are in `style.css`, both for brackets and for the shades that
/// go with them.
const BRACKET_COLORS: usize = 6;

/// Which color a bracket has. After the last one, they start again.
fn bracket_color(depth: usize) -> usize {
    depth % BRACKET_COLORS
}

/// What the colorer found in a document.
#[derive(Debug, Default, PartialEq)]
struct Syntax {
    tokens: Vec<Token>,
    brackets: Brackets,
}

impl Syntax {
    fn new(doc: &Document, Colorer(tokens): Colorer) -> Self {
        let text = doc.text().to_string();
        let tokens = tokens(&text);
        let brackets = Brackets::new(&text, &tokens);
        Self { tokens, brackets }
    }

    /// Each token's place and style, in order.
    fn styles(&self) -> impl Iterator<Item = (&std::ops::Range<usize>, Style)> {
        let mut brackets = self.brackets.iter();
        self.tokens.iter().map(move |token| {
            let look = match token.kind {
                Kind::Paren => match brackets.next() {
                    Some(bracket) if bracket.wrong => Look::Kind(Kind::Error),
                    Some(bracket) => Look::Bracket(bracket_color(bracket.depth)),
                    None => Look::Kind(Kind::Paren),
                },
                kind => Look::Kind(kind),
            };
            let plain = (Look::Kind(Kind::Other), false);
            let style = Some((look, token.ignored)).filter(|&style| style != plain);
            (&token.range, style)
        })
    }

    /// What to shade with the cursor at `caret`, as `page.js` reads it: a color,
    /// then the line and column of each end.
    fn shades(&self, doc: &Document, caret: usize) -> String {
        let text = doc.text();
        let line_col = |at| {
            let line = text.char_to_line(at);
            format!("{line}:{}", at - text.line_to_char(line))
        };
        let shades = self.brackets.shades(caret).into_iter();
        shades
            .map(|shade| {
                let color = match shade.wrong {
                    true => "wrong".to_owned(),
                    false => bracket_color(shade.depth).to_string(),
                };
                let [start, end] = [shade.range.start, shade.range.end].map(line_col);
                format!("{color}:{start}:{end}")
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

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

/// The text of each piece of a line.
fn runs<'a>(text: &'a str, pieces: &'a [(usize, Piece)]) -> impl Iterator<Item = (&'a str, Piece)> {
    let mut rest = text;
    pieces.iter().map(move |&(len, piece)| {
        let (run, after) = rest.split_at(len);
        rest = after;
        (run, piece)
    })
}

fn lines(doc: &Document, generation: u64, syntax: &Syntax) -> Vec<Line> {
    let text = doc.text().to_string();
    let mut tokens = syntax.styles().peekable();
    let mut seen = HashMap::<&str, usize>::new();
    let mut at = 0;
    let mut pieces = Vec::new();
    text.split('\n')
        .map(|line| {
            let line = line.strip_suffix('\r').inspect(|_| at += 1).unwrap_or(line);
            pieces.clear();
            let mut blank = true;
            for c in line.chars() {
                while tokens.next_if(|(range, _)| range.end <= at).is_some() {}
                let piece = EmbedId::from_char(c).map_or_else(
                    || {
                        let token = tokens.peek().filter(|(range, _)| range.start <= at);
                        Piece::Text(token.and_then(|&(_, style)| style))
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
    let Some((look, ignored)) = style else {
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
    let kind = match look {
        Look::Kind(kind) => kind,
        Look::Bracket(0) => return class!(" em-tok-bracket-0"),
        Look::Bracket(1) => return class!(" em-tok-bracket-1"),
        Look::Bracket(2) => return class!(" em-tok-bracket-2"),
        Look::Bracket(3) => return class!(" em-tok-bracket-3"),
        Look::Bracket(4) => return class!(" em-tok-bracket-4"),
        Look::Bracket(_) => return class!(" em-tok-bracket-5"),
    };
    match kind {
        Kind::Comment => class!(" em-tok-comment"),
        Kind::String => class!(" em-tok-string"),
        Kind::Number => class!(" em-tok-number"),
        Kind::Boolean => class!(" em-tok-boolean"),
        Kind::Constant => class!(" em-tok-constant"),
        Kind::Symbol => class!(" em-tok-symbol"),
        Kind::Keyword => class!(" em-tok-keyword"),
        Kind::Paren => class!(" em-tok-paren"),
        Kind::Error => class!(" em-tok-error"),
        Kind::Other => class!(""),
    }
}

/// Text in the same font and colors as an [`EditorView`](crate::EditorView), but
/// only to look at. Its styles come with an `EditorView` on the same page.
#[component]
pub fn CodeText(text: String, colorer: Colorer) -> Element {
    let doc = Document::from_plain_text(&text);
    let lines = lines(&doc, 0, &Syntax::new(&doc, colorer));
    rsx! {
        div { class: "em-code",
            for line in lines {
                div { key: "{line.key}", class: "em-line",
                    for (run, piece) in runs(&line.text, &line.pieces) {
                        // Plain text has no embeds.
                        if let Piece::Text(style) = piece {
                            span { class: class(style), "{run}" }
                        }
                    }
                }
            }
        }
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
    let syntax = use_memo(move || {
        revision();
        let ed = editor.peek();
        let doc = ed.doc_at(&shown).zip(colorer);
        Rc::new(doc.map_or_else(Syntax::default, |(doc, colorer)| Syntax::new(doc, colorer)))
    });
    let shown = path.clone();
    let lines = use_memo(move || {
        revision();
        let syntax = syntax();
        let ed = editor.peek();
        ed.doc_at(&shown)
            .map(|doc| lines(doc, ed.generation(), &syntax))
            .unwrap_or_default()
    });
    let shown = path.clone();
    // Unlike the lines, this changes when only the cursor moves.
    let shades = use_memo(move || {
        // Without this, `syntax` may still be for the text before the last edit,
        // which can be longer.
        revision();
        let ed = editor.read();
        let sel = ed.selection();
        if sel.path != shown || sel.anchor != sel.head {
            return String::new();
        }
        let syntax = syntax();
        ed.doc_at(&shown)
            .map(|doc| syntax.shades(doc, sel.head))
            .unwrap_or_default()
    });
    rsx! {
        div { class: "em-doc", "data-path": key, "data-shades": shades(),
            LinesView { editor, path, lines }
        }
    }
}

/// Apart from [`DocView`], so that it isn't redrawn when only the shades change.
#[component]
fn LinesView(editor: Signal<Editor>, path: Path, lines: ReadSignal<Vec<Line>>) -> Element {
    rsx! {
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

#[component]
fn LineView(
    editor: Signal<Editor>,
    path: Path,
    text: Rc<str>,
    pieces: Rc<[(usize, Piece)]>,
) -> Element {
    // With keys, an embed is moved rather than made to show another one when
    // the number of pieces before it changes.
    let pieces = runs(&text, &pieces)
        .enumerate()
        .map(|(i, (run, piece))| match piece {
            Piece::Text(style) => rsx! {
                span { key: "{i}", class: class(style), "{run}" }
            },
            Piece::Embed(id) => rsx! {
                EmbedView { key: "embed-{id.index()}", editor, path: path.clone(), id }
            },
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
            let pieces = runs(&line.text, &line.pieces).map(|(run, piece)| match piece {
                Piece::Text(style) => format!("{run}:{}", class(style).replace("em-tok-", "")),
                Piece::Embed(_) => "*".to_owned(),
            });
            pieces.collect::<Vec<_>>().join("|").replace("em-text ", "")
        };
        let lines = lines(&doc, 0, &Syntax::new(&doc, Colorer(tokens)));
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
                "  (:bracket-0|f x:symbol|*| 1:constant|):bracket-0",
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

    /// A token for each bracket. What's after a `#` is commented out.
    fn brackets(text: &str) -> Vec<Token> {
        let ignored = text.chars().position(|c| c == '#').unwrap_or(usize::MAX);
        let chars = text.chars().enumerate();
        chars
            .filter(|(_, c)| "()[]".contains(*c))
            .map(|(at, _)| Token {
                ignored: at > ignored,
                ..token(at..at + 1, Kind::Paren)
            })
            .collect()
    }

    #[test]
    fn brackets_have_the_color_of_their_depth() {
        assert_eq!(
            show(" ([(([])) ])", brackets),
            [
                " (:bracket-0|[:bracket-1|(:bracket-2|(:bracket-3|[]:bracket-4|):bracket-3|) :bracket-2|]:bracket-1|):bracket-0"
            ]
        );
        assert_eq!(
            show("(a]\n#(", brackets),
            [
                "(:bracket-0|a:em-text|]:error",
                "#:em-text|(:ignored bracket-0"
            ]
        );
    }

    #[test]
    fn very_deep_brackets_start_again_at_the_first_color() {
        let shown = show(&"(".repeat(8), brackets);
        assert!(shown[0].ends_with("|(:bracket-5|(:bracket-0|(:bracket-1"));
    }

    #[test]
    fn shades_are_as_the_page_reads_them() {
        let text = "a (b\n [c (d (e (f)))] (g]) h";
        let doc = Document::from_plain_text(text);
        let syntax = Syntax::new(&doc, Colorer(brackets));
        assert_eq!(
            syntax.shades(&doc, 2),
            "0:0:2:1:21 1:1:1:1:16 2:1:4:1:15 3:1:7:1:14 4:1:10:1:13 wrong:1:17:1:20"
        );
        assert_eq!(syntax.shades(&doc, 1), "");
    }

    thread_local! {
        static SHOWN: std::cell::Cell<Option<Signal<Editor>>> = const { std::cell::Cell::new(None) };
    }

    /// The brackets are the old document's until they're found again, and the
    /// new one may be too short for them.
    #[test]
    fn a_shorter_document_can_replace_one_with_shades() {
        fn app() -> Element {
            use_context_provider(|| {
                Some(Colorer(|text| {
                    let brackets = text.chars().enumerate().filter(|(_, c)| "()".contains(*c));
                    brackets
                        .map(|(at, _)| token(at..at + 1, Kind::Paren))
                        .collect()
                }))
            });
            let editor = use_signal(|| Editor::new(Document::new()));
            SHOWN.set(Some(editor));
            rsx! {
                DocView { editor, path: vec![] }
            }
        }
        // Which is found first varies.
        for _ in 0..50 {
            let mut dom = VirtualDom::new(app);
            dom.rebuild_in_place();
            let mut editor = SHOWN.get().unwrap();
            dom.in_runtime(|| editor.write().paste_plain("(f (g 1) 2)"));
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            dom.in_runtime(|| editor.write().set_document(Document::new()));
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }
}
