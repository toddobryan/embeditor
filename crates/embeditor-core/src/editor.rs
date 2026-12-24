//! Editing over a tree of documents: selection, movement, commands, undo.
//!
//! A nested box is an embed containing a [`Document`]. A [`Path`] names a
//! document by the embeds to go through from the root. A selection always
//! lies within a single document; dragging across a box's edge selects the
//! whole box. One undo history covers the entire tree.
//!
//! Vertical movement depends on layout, so the UI does that and calls
//! [`Editor::move_to`].

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::builtin::NestedEditor;
use crate::document::{DocError, Document, sanitize};
use crate::embed::{Embed, EmbedId, EmbedRegistry, is_embed_char};
use crate::export::ExportCtx;
use crate::format::{self, FormatError};
use crate::names::{self, Completion};

pub type Path = Vec<EmbedId>;

const INDENT: &str = "  ";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pos {
    pub path: Path,
    pub at: usize,
}

impl Pos {
    pub fn new(path: Path, at: usize) -> Self {
        Self { path, at }
    }
}

/// `anchor` stays put while `head` (where the caret is) moves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub path: Path,
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(pos: Pos) -> Self {
        Self {
            path: pos.path,
            anchor: pos.at,
            head: pos.at,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn anchor_pos(&self) -> Pos {
        Pos::new(self.path.clone(), self.anchor)
    }
    pub fn head_pos(&self) -> Pos {
        Pos::new(self.path.clone(), self.head)
    }
}

/// Clipboard contents: `plain` for other programs, `rich` (the file format)
/// for pasting back into an editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub plain: String,
    pub rich: Vec<u8>,
}

/// One replacement. The strings may contain embed chars; the embeds stay in
/// their document's table after deletion, so the chars are enough to undo.
#[derive(Clone, Debug)]
struct Edit {
    path: Path,
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Type,
    Erase,
    Other,
}

/// Edits undone together.
#[derive(Clone, Debug)]
struct Step {
    edits: Vec<Edit>,
    before: Selection,
    after: Selection,
    kind: Kind,
}

#[derive(Debug, Default)]
pub struct Editor {
    root: Document,
    sel: Selection,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Whether the next edit may join the last undo step.
    open: bool,
    /// How many undo steps led to the saved document.
    saved_at: usize,
    /// The saved document can't be reached by undoing or redoing any more.
    saved_lost: bool,
    revision: u64,
    generation: u64,
}

impl Editor {
    pub fn new(root: Document) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    /// Start over with another document, forgetting the undo history.
    pub fn set_document(&mut self, root: Document) {
        *self = Self {
            root,
            revision: self.revision + 1,
            generation: self.generation + 1,
            ..Self::default()
        };
    }

    /// Changes when [`Editor::set_document`] is called. Within a generation,
    /// an embed's id always refers to the same object.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn root(&self) -> &Document {
        &self.root
    }

    pub fn selection(&self) -> &Selection {
        &self.sel
    }

    /// Changes whenever any document in the tree does, but not when only
    /// the selection moves.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the document differs from when it was opened or last saved.
    /// Undoing back to that point counts as unmodified.
    pub fn is_modified(&self) -> bool {
        self.saved_lost || self.undo.len() != self.saved_at
    }

    /// The document as it is now has been saved.
    pub fn mark_saved(&mut self) {
        self.saved_at = self.undo.len();
        self.saved_lost = false;
        // Typing on must start a new step, or it would seem to be saved.
        self.open = false;
    }

    pub fn doc_at(&self, path: &[EmbedId]) -> Option<&Document> {
        path.iter()
            .try_fold(&self.root, |doc, id| doc.embed(*id)?.nested())
    }

    fn doc_at_mut(&mut self, path: &[EmbedId]) -> Option<&mut Document> {
        path.iter()
            .try_fold(&mut self.root, |doc, id| doc.embed_mut(*id)?.nested_mut())
    }

    /// The document containing the selection.
    pub fn current(&self) -> &Document {
        self.doc_at(&self.sel.path)
            .expect("the selection's path is always valid")
    }

    /// Position of the box that `path` leads into, within its parent.
    pub fn box_pos(&self, path: &[EmbedId]) -> Option<Pos> {
        let (id, parent) = path.split_last()?;
        let at = self.doc_at(parent)?.position_of(*id)?;
        Some(Pos::new(parent.to_vec(), at))
    }

    // ---- selection ----

    /// Select between two positions, which may be in different documents.
    /// The result is in their closest common document, covering in full any
    /// box that only one end is inside. Invalid positions are ignored.
    pub fn select(&mut self, anchor: Pos, head: Pos) {
        self.open = false;
        let depth = anchor
            .path
            .iter()
            .zip(&head.path)
            .take_while(|(a, b)| a == b)
            .count();
        let (Some(a), Some(h)) = (self.lift(&anchor, depth), self.lift(&head, depth)) else {
            return;
        };
        let forward = a.start <= h.start;
        self.sel = Selection {
            path: head.path[..depth].to_vec(),
            anchor: if forward { a.start } else { a.end },
            head: if forward { h.end } else { h.start },
        };
    }

    /// What `pos` occupies in its ancestor document at `depth`: a point if
    /// it is directly there, otherwise the char of the box containing it.
    fn lift(&self, pos: &Pos, depth: usize) -> Option<Range<usize>> {
        let doc = self.doc_at(&pos.path)?;
        if pos.path.len() == depth {
            let at = pos.at.min(doc.len_chars());
            Some(at..at)
        } else {
            let at = self.box_pos(&pos.path[..=depth])?.at;
            Some(at..at + 1)
        }
    }

    /// Move the caret, or just the head if `extend`.
    pub fn move_to(&mut self, pos: Pos, extend: bool) {
        let anchor = if extend {
            self.sel.anchor_pos()
        } else {
            pos.clone()
        };
        self.select(anchor, pos);
    }

    /// Select everything in the current box; if it already is selected,
    /// widen to the enclosing document.
    pub fn select_all(&mut self) {
        let len = self.current().len_chars();
        if self.sel.range() == (0..len)
            && let Some(pos) = self.box_pos(&self.sel.path)
        {
            let len = self.doc_at(&pos.path).map_or(0, Document::len_chars);
            self.select(Pos::new(pos.path.clone(), 0), Pos::new(pos.path, len));
            return;
        }
        let path = self.sel.path.clone();
        self.select(Pos::new(path.clone(), 0), Pos::new(path, len));
    }

    /// Select the word (or run of punctuation, or embed) at a position.
    pub fn select_word(&mut self, pos: Pos) {
        let Some(doc) = self.doc_at(&pos.path) else {
            return;
        };
        let text = doc.text();
        let line = text.char_to_line(pos.at.min(text.len_chars()));
        let (start, end) = (text.line_to_char(line), line_end(doc, line));
        let at = if pos.at >= end && pos.at > start {
            pos.at - 1
        } else {
            pos.at
        };
        if at >= end {
            return self.move_to(pos, false);
        }
        let class = Class::of(text.char(at));
        let (mut a, mut b) = (at, at + 1);
        if class != Class::Embed {
            while a > start && Class::of(text.char(a - 1)) == class {
                a -= 1;
            }
            while b < end && Class::of(text.char(b)) == class {
                b += 1;
            }
        }
        self.select(Pos::new(pos.path.clone(), a), Pos::new(pos.path, b));
    }

    pub fn select_line(&mut self, pos: Pos) {
        let Some(doc) = self.doc_at(&pos.path) else {
            return;
        };
        let text = doc.text();
        let line = text.char_to_line(pos.at.min(text.len_chars()));
        let (a, b) = (text.line_to_char(line), text.line_to_char(line + 1));
        self.select(Pos::new(pos.path.clone(), a), Pos::new(pos.path, b));
    }

    /// Leave the current box, putting the caret after it. Returns false at
    /// the root.
    pub fn exit_box(&mut self) -> bool {
        let Some(mut pos) = self.box_pos(&self.sel.path) else {
            return false;
        };
        pos.at += 1;
        self.move_to(pos, false);
        true
    }

    // ---- horizontal movement ----

    pub fn move_left(&mut self, word: bool, extend: bool) {
        self.step(false, word, extend);
    }

    pub fn move_right(&mut self, word: bool, extend: bool) {
        self.step(true, word, extend);
    }

    fn step(&mut self, right: bool, word: bool, extend: bool) {
        let Selection { path, head, .. } = self.sel.clone();
        if !extend && !word && !self.sel.is_empty() {
            let r = self.sel.range();
            let at = if right { r.end } else { r.start };
            return self.move_to(Pos::new(path, at), false);
        }
        let doc = self.current();

        // At the edge of a box: step out, or select the box if extending.
        if head == if right { doc.len_chars() } else { 0 } {
            let Some(outer) = self.box_pos(&path) else {
                return self.move_to(Pos::new(path, head), extend);
            };
            let before = outer.clone();
            let after = Pos::new(outer.path, outer.at + 1);
            let (from, to) = if right {
                (before, after)
            } else {
                (after, before)
            };
            return self.select(if extend { from } else { to.clone() }, to);
        }

        // Facing a box: step in.
        let facing = if right { head } else { head - 1 };
        if !extend
            && let Some(id) = doc.embed_at(facing)
            && let Some(inner) = doc.embed(id).and_then(Embed::nested)
        {
            let at = if right { 0 } else { inner.len_chars() };
            let mut path = path;
            path.push(id);
            return self.move_to(Pos::new(path, at), false);
        }

        let at = boundary(doc, head, right, word);
        self.move_to(Pos::new(path, at), extend);
    }

    /// Start of the line's text, or of the line itself if already there.
    pub fn move_home(&mut self, extend: bool) {
        let doc = self.current();
        let line = doc.text().char_to_line(self.sel.head);
        let start = doc.text().line_to_char(line);
        let text = start + indent_of(doc, line).chars().count();
        let at = if self.sel.head == text { start } else { text };
        self.move_to(Pos::new(self.sel.path.clone(), at), extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        let doc = self.current();
        let at = line_end(doc, doc.text().char_to_line(self.sel.head));
        self.move_to(Pos::new(self.sel.path.clone(), at), extend);
    }

    /// Start or end of the current document.
    pub fn move_doc_edge(&mut self, end: bool, extend: bool) {
        let at = if end { self.current().len_chars() } else { 0 };
        self.move_to(Pos::new(self.sel.path.clone(), at), extend);
    }

    // ---- editing ----

    /// Type text over the selection. Consecutive typing undoes as one step.
    pub fn type_text(&mut self, s: &str) {
        self.replace_selection(sanitize(s).into_owned(), Kind::Type);
    }

    pub fn newline(&mut self) {
        let doc = self.current();
        let at = self.sel.range().start;
        let line = doc.text().char_to_line(at);
        let before = at - doc.text().line_to_char(line);
        let indent: String = indent_of(doc, line).chars().take(before).collect();
        self.replace_selection(format!("\n{indent}"), Kind::Other);
    }

    pub fn tab(&mut self) {
        self.type_text(INDENT);
    }

    /// Replace a name before the caret, like `\lambda`, with its character, as
    /// DrRacket does. If there are several names it could become, only adds
    /// what they have in common. See [`names`](crate::names).
    pub fn complete_name(&mut self) {
        if !self.sel.is_empty() {
            return;
        }
        let at = self.sel.range().start;
        let longest = names::all().map(|(name, _)| name.len()).max().unwrap_or(0);
        let start = at.saturating_sub(longest + 1);
        let before = self.current().text().slice(start..at).to_string();
        let Some((_, entered)) = before.rsplit_once('\\') else {
            return;
        };
        let name = at - entered.chars().count();
        let path = self.sel.path.clone();
        match names::complete(entered) {
            Some(Completion::Char(c)) => {
                self.replace(path, name - 1..at, c.to_string(), Kind::Other);
            }
            Some(Completion::Name(longer)) if longer != entered => {
                self.replace(path, name..at, longer.to_owned(), Kind::Other);
            }
            _ => {}
        }
    }

    pub fn backspace(&mut self, word: bool) {
        self.erase(false, word);
    }

    pub fn delete(&mut self, word: bool) {
        self.erase(true, word);
    }

    fn erase(&mut self, right: bool, word: bool) {
        let head = self.sel.head;
        let doc = self.current();
        let len = doc.len_chars();
        if !self.sel.is_empty() {
            self.replace_selection(String::new(), Kind::Other);
        } else if len == 0 {
            // Erasing inside an empty box removes the box.
            if let Some(pos) = self.box_pos(&self.sel.path) {
                self.replace(pos.path, pos.at..pos.at + 1, String::new(), Kind::Other);
            }
        } else if head != if right { len } else { 0 } {
            let to = boundary(doc, head, right, word);
            let range = head.min(to)..head.max(to);
            self.replace(self.sel.path.clone(), range, String::new(), Kind::Erase);
        }
    }

    pub fn insert_embed(&mut self, embed: Box<dyn Embed>) -> Result<EmbedId, DocError> {
        self.insert_named_embed("", embed)
    }

    /// See [`Document::insert_named_embed`].
    pub fn insert_named_embed(
        &mut self,
        name: &str,
        embed: Box<dyn Embed>,
    ) -> Result<EmbedId, DocError> {
        let path = self.sel.path.clone();
        let doc = self.doc_at_mut(&path).expect("valid path");
        let id = doc.add_embed(name, embed)?;
        self.replace_selection(id.to_char().to_string(), Kind::Other);
        Ok(id)
    }

    /// Put the selection (possibly empty) in a new box and move into it.
    pub fn insert_box(&mut self) -> Result<(), DocError> {
        let mut inner = Document::new();
        inner.paste(0, &self.current().copy(self.sel.range()))?;
        let at = inner.len_chars();
        let mut path = self.sel.path.clone();
        path.push(self.insert_embed(Box::new(NestedEditor::new(inner)))?);
        self.move_to(Pos::new(path, at), false);
        Ok(())
    }

    /// `ctx` decides how embeds appear in the plain-text version. Those that
    /// can't be expressed become U+FFFC, the object replacement character.
    pub fn copy(&self, ctx: &ExportCtx) -> Option<Clip> {
        if self.sel.is_empty() {
            return None;
        }
        let mut doc = Document::new();
        doc.paste(0, &self.current().copy(self.sel.range())).ok()?;
        let ctx = ctx.clone().without_files();
        let mut plain = String::new();
        for c in doc.text().chars() {
            match EmbedId::from_char(c).and_then(|id| doc.embed(id)) {
                Some(e) => plain.push_str(&e.to_plain_text(&ctx).unwrap_or("\u{FFFC}".into())),
                None => plain.push(c),
            }
        }
        Some(Clip {
            plain,
            rich: format::save(&doc),
        })
    }

    pub fn delete_selection(&mut self) {
        if !self.sel.is_empty() {
            self.replace_selection(String::new(), Kind::Other);
        }
    }

    pub fn paste_plain(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        self.replace_selection(sanitize(&s).into_owned(), Kind::Other);
    }

    /// Paste [`Clip::rich`].
    pub fn paste_rich(
        &mut self,
        bytes: &[u8],
        registry: &EmbedRegistry,
    ) -> Result<(), FormatError> {
        let doc = format::load(bytes, registry)?;
        self.paste_document(&doc).map_err(|e| FormatError::Load {
            id: "clipboard".into(),
            message: e.to_string(),
        })
    }

    /// Paste everything in another document.
    pub fn paste_document(&mut self, doc: &Document) -> Result<(), DocError> {
        let frag = doc.copy(0..doc.len_chars());
        let path = self.sel.path.clone();
        let raw = self.doc_at_mut(&path).expect("valid path").import(&frag)?;
        self.replace_selection(raw, Kind::Other);
        Ok(())
    }

    fn replace_selection(&mut self, raw: String, kind: Kind) {
        self.replace(self.sel.path.clone(), self.sel.range(), raw, kind);
    }

    /// Every edit goes through here. `raw` may contain embed chars already
    /// in the target document's table. The caret ends up after `raw`.
    fn replace(&mut self, path: Path, range: Range<usize>, raw: String, kind: Kind) {
        if range.is_empty() && raw.is_empty() {
            return;
        }
        let doc = self.doc_at_mut(&path).expect("valid path");
        let edit = Edit {
            path: path.clone(),
            at: range.start,
            removed: doc.text().slice(range.clone()).to_string(),
            inserted: raw,
        };
        doc.splice_raw(range, &edit.inserted);
        let at = edit.at + edit.inserted.chars().count();
        let before = std::mem::replace(&mut self.sel, Selection::caret(Pos::new(path, at)));
        let after = self.sel.clone();

        // If the saved document was ahead, among the steps to redo, it's gone.
        self.saved_lost |= self.undo.len() < self.saved_at;
        self.redo.clear();
        self.revision += 1;
        match self.undo.last_mut() {
            Some(step) if self.open && kind != Kind::Other && step.kind == kind => {
                step.edits.push(edit);
                step.after = after;
            }
            _ => self.undo.push(Step {
                edits: vec![edit],
                before,
                after,
                kind,
            }),
        }
        self.open = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        let Some(step) = self.undo.pop() else { return };
        for e in step.edits.iter().rev() {
            self.apply(&e.path, e.at, &e.inserted, &e.removed);
        }
        self.sel = step.before.clone();
        self.redo.push(step);
    }

    pub fn redo(&mut self) {
        let Some(step) = self.redo.pop() else { return };
        for e in &step.edits {
            self.apply(&e.path, e.at, &e.removed, &e.inserted);
        }
        self.sel = step.after.clone();
        self.undo.push(step);
    }

    fn apply(&mut self, path: &[EmbedId], at: usize, old: &str, new: &str) {
        let doc = self
            .doc_at_mut(path)
            .expect("embeds outlive the edits that refer to them");
        doc.splice_raw(at..at + old.chars().count(), new);
        self.open = false;
        self.revision += 1;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Space,
    Word,
    Punct,
    Embed,
}

impl Class {
    fn of(c: char) -> Self {
        if is_embed_char(c) {
            Self::Embed
        } else if c.is_whitespace() {
            Self::Space
        } else if c.is_alphanumeric() || c == '_' {
            Self::Word
        } else {
            Self::Punct
        }
    }
}

/// Char index of the end of a line's text, before its line break.
pub fn line_end(doc: &Document, line: usize) -> usize {
    let text = doc.text();
    let start = text.line_to_char(line);
    let mut end = start + text.line(line).len_chars();
    if end > start && text.char(end - 1) == '\n' {
        end -= 1;
        if end > start && text.char(end - 1) == '\r' {
            end -= 1;
        }
    }
    end
}

fn indent_of(doc: &Document, line: usize) -> String {
    let chars = doc.text().line(line).chars();
    chars.take_while(|c| matches!(c, ' ' | '\t')).collect()
}

/// The next caret stop from `at`, which must not be at that edge already.
fn boundary(doc: &Document, at: usize, right: bool, word: bool) -> usize {
    let text = doc.text();
    if word {
        // Skip spaces, then one run of a single class (or one embed).
        let len = text.len_chars();
        let mut at = at;
        let mut run = None;
        while at != if right { len } else { 0 } {
            let class = Class::of(text.char(if right { at } else { at - 1 }));
            match run {
                None if class != Class::Space => run = Some(class),
                Some(r) if r != class || r == Class::Embed => break,
                _ => {}
            }
            at = if right { at + 1 } else { at - 1 };
        }
        return at;
    }

    // Embeds always stand alone, even next to a combining mark.
    let line = text.char_to_line(at);
    if right {
        let rest = text.slice(at..text.line_to_char(line + 1)).to_string();
        let g = rest.graphemes(true).next().map_or(1, |g| {
            if is_embed_char(g.chars().next().unwrap_or(' ')) {
                1
            } else {
                g.chars().count()
            }
        });
        at + g
    } else {
        let mut start = text.line_to_char(line);
        if start == at {
            start = text.line_to_char(line - 1);
        }
        let before = text.slice(start..at).to_string();
        let last = before.graphemes(true).next_back().unwrap_or(" ");
        let marks = last
            .chars()
            .rev()
            .take_while(|c| !is_embed_char(*c))
            .count();
        at - marks.max(1)
    }
}
