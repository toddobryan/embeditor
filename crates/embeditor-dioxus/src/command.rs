//! Messages between Rust and `page.js`: what the page asks the editor to do,
//! and what it gets back.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use dioxus::prelude::*;
use embeditor_core::{Clip, Editor, EmbedRegistry, ExportCtx, Pos, editor::line_end};
use serde::{Deserialize, Serialize};

use crate::PasteSource;
use crate::image::insert_image;
use crate::view::parse_path_key;

/// Sent to the page.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Reply<'a> {
    /// Answers [`Command::Copy`]. `None` if nothing was selected.
    Clip { clip: Option<PageClip> },
    /// Bytes for the `img` elements with this `data-image`.
    Image {
        key: usize,
        mime: &'a str,
        data: String,
    },
}

/// A [`Clip`] with `rich` in base64, since clipboard data must be text.
#[derive(Serialize)]
pub struct PageClip {
    plain: String,
    rich: String,
}

impl From<Clip> for PageClip {
    fn from(clip: Clip) -> Self {
        Self {
            plain: clip.plain,
            rich: BASE64_STANDARD.encode(clip.rich),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Message {
    /// Counts up from 1. The page is told the last one handled, so it can
    /// tell whether what it measures is up to date.
    pub seq: u64,
    pub command: Command,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    Text {
        text: String,
    },
    /// The Enter key, and whether it was with Shift.
    Newline {
        shift: bool,
    },
    Tab,
    Backspace {
        word: bool,
    },
    Delete {
        word: bool,
    },
    Left {
        word: bool,
        extend: bool,
    },
    Right {
        word: bool,
        extend: bool,
    },
    Home {
        extend: bool,
    },
    End {
        extend: bool,
    },
    DocEdge {
        end: bool,
        extend: bool,
    },
    /// Up and down depend on layout, so the page works out the destination.
    MoveTo {
        pos: PagePos,
        extend: bool,
    },
    /// The mouse button goes down, perhaps starting a drag.
    Press {
        pos: PagePos,
        extend: bool,
    },
    Drag {
        pos: PagePos,
    },
    SelectWord {
        pos: PagePos,
    },
    SelectLine {
        pos: PagePos,
    },
    SelectAll,
    /// Send back the selection. The page asks for it to be deleted, if
    /// cutting, once it's on the clipboard.
    Copy,
    DeleteSelection,
    /// Either may be empty. `rich` is preferred.
    Paste {
        rich: String,
        plain: String,
    },
    /// `data` is base64.
    PasteImage {
        name: String,
        mime: String,
        data: String,
    },
    CompleteName,
    ExitBox,
    Undo,
    Redo,
}

/// A position as the page knows it.
#[derive(Debug, Deserialize)]
pub struct PagePos {
    path: String,
    line: usize,
    /// In chars from the start of the line.
    col: usize,
}

impl PagePos {
    /// `None` if the document isn't there any more. Otherwise the nearest
    /// position that exists.
    fn resolve(&self, ed: &Editor) -> Option<Pos> {
        let path = parse_path_key(&self.path)?;
        let doc = ed.doc_at(&path)?;
        let line = self.line.min(doc.text().len_lines() - 1);
        let at = (doc.text().line_to_char(line) + self.col).min(line_end(doc, line));
        Some(Pos::new(path, at))
    }
}

/// Apply a command that needs only the editor. `drag` holds where the current
/// mouse drag began.
fn run(command: Command, ed: &mut Editor, drag: &mut Option<Pos>) {
    match command {
        Command::Text { text } => ed.type_text(&text),
        Command::Newline { .. } => ed.newline(),
        Command::Tab => ed.tab(),
        Command::Backspace { word } => ed.backspace(word),
        Command::Delete { word } => ed.delete(word),
        Command::Left { word, extend } => ed.move_left(word, extend),
        Command::Right { word, extend } => ed.move_right(word, extend),
        Command::Home { extend } => ed.move_home(extend),
        Command::End { extend } => ed.move_end(extend),
        Command::DocEdge { end, extend } => ed.move_doc_edge(end, extend),
        Command::MoveTo { pos, extend } => {
            if let Some(pos) = pos.resolve(ed) {
                ed.move_to(pos, extend);
            }
        }
        Command::Press { pos, extend } => {
            if let Some(pos) = pos.resolve(ed) {
                ed.move_to(pos, extend);
                *drag = Some(ed.selection().anchor_pos());
            }
        }
        Command::Drag { pos } => {
            if let (Some(anchor), Some(pos)) = (drag.clone(), pos.resolve(ed)) {
                ed.select(anchor, pos);
            }
        }
        Command::SelectWord { pos } => {
            *drag = None;
            if let Some(pos) = pos.resolve(ed) {
                ed.select_word(pos);
            }
        }
        Command::SelectLine { pos } => {
            *drag = None;
            if let Some(pos) = pos.resolve(ed) {
                ed.select_line(pos);
            }
        }
        Command::SelectAll => ed.select_all(),
        Command::DeleteSelection => ed.delete_selection(),
        Command::Paste { rich, plain } => {
            let pasted = !rich.is_empty()
                && BASE64_STANDARD.decode(rich).is_ok_and(|rich| {
                    ed.paste_rich(&rich, &EmbedRegistry::with_builtins())
                        .is_ok()
                });
            if !pasted && !plain.is_empty() {
                ed.paste_plain(&plain);
            }
        }
        Command::Copy | Command::PasteImage { .. } => unreachable!("handled by `follow`"),
        Command::ExitBox => {
            ed.exit_box();
        }
        Command::CompleteName => ed.complete_name(),
        Command::Undo => ed.undo(),
        Command::Redo => ed.redo(),
    }
}

/// Follow the page's commands until it stops sending them.
pub async fn follow(
    mut page: document::Eval,
    mut editor: Signal<Editor>,
    mut ack: Signal<u64>,
    ctx: ExportCtx,
    paste_from: Option<PasteSource>,
    on_enter: Option<Callback<()>>,
) {
    let mut drag = None;
    loop {
        match page.recv::<Message>().await {
            Ok(Message { seq, command }) => {
                match command {
                    Command::Copy => {
                        let clip = editor.peek().copy(&ctx).map(PageClip::from);
                        if let Err(e) = page.send(Reply::Clip { clip }) {
                            error!("can't copy: {e}");
                        }
                    }
                    Command::PasteImage { name, mime, data } => {
                        spawn(async move {
                            let result = match BASE64_STANDARD.decode(data) {
                                Ok(bytes) => insert_image(editor, &name, &mime, bytes).await,
                                Err(e) => Err(e.to_string()),
                            };
                            if let Err(e) = result {
                                warn!("can't paste the image: {e}");
                            }
                        });
                    }
                    Command::Paste { rich, plain } => {
                        let doc = match paste_from {
                            Some(source) if rich.is_empty() => source.call(()).await,
                            _ => None,
                        };
                        let pasted =
                            doc.is_some_and(|doc| editor.write().paste_document(&doc).is_ok());
                        if !pasted {
                            let command = Command::Paste { rich, plain };
                            run(command, &mut editor.write(), &mut drag);
                        }
                    }
                    Command::Newline { shift: false } if let Some(on_enter) = on_enter => {
                        on_enter.call(());
                    }
                    command => run(command, &mut editor.write(), &mut drag),
                }
                ack.set(seq);
            }
            Err(e) => {
                error!("the editor has stopped receiving input: {e}");
                return;
            }
        }
    }
}
