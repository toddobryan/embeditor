//! What the page asks the editor to do. `page.js` builds these.

use dioxus::prelude::*;
use embeditor_core::{Editor, Pos, editor::line_end};
use serde::Deserialize;

use crate::view::parse_path_key;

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
    Newline,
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

/// Apply a command. `drag` holds where the current mouse drag began.
pub fn run(command: Command, ed: &mut Editor, drag: &mut Option<Pos>) {
    match command {
        Command::Text { text } => ed.type_text(&text),
        Command::Newline => ed.newline(),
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
        Command::ExitBox => {
            ed.exit_box();
        }
        Command::Undo => ed.undo(),
        Command::Redo => ed.redo(),
    }
}

/// Follow the page's commands until it stops sending them.
pub async fn follow(mut page: document::Eval, mut editor: Signal<Editor>, mut ack: Signal<u64>) {
    let mut drag = None;
    loop {
        match page.recv::<Message>().await {
            Ok(Message { seq, command }) => {
                run(command, &mut editor.write(), &mut drag);
                ack.set(seq);
            }
            Err(e) => {
                error!("the editor has stopped receiving input: {e}");
                return;
            }
        }
    }
}
