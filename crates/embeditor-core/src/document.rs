//! The buffer: a rope of chars plus a table of embeds keyed by id.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use ropey::Rope;
use thiserror::Error;

use crate::embed::{Embed, EmbedId};

#[derive(Debug, Error)]
pub enum DocError {
    #[error("all {} embed ids are in use", EmbedId::COUNT)]
    OutOfIds,
}

/// A copied range: text plus the embeds its chars refer to.
/// Ids inside a fragment are only meaningful relative to `text`;
/// pasting assigns fresh ids, so copies are independent objects.
#[derive(Clone, Debug)]
pub struct Fragment {
    pub text: String,
    pub embeds: Vec<(EmbedId, Box<dyn Embed>)>,
}

/// Text with single-char embeds. All positions are char indices.
///
/// Deleting an embed's char does *not* drop the object from the table,
/// so undo can simply reinsert the char. [`Document::collect_garbage`]
/// prunes unreferenced entries; saving only writes referenced ones.
#[derive(Clone, Debug, Default)]
pub struct Document {
    text: Rope,
    embeds: HashMap<EmbedId, Box<dyn Embed>>,
    next_id: u32,
}

/// Replace any embed-range code points with U+FFFD so that typed or
/// pasted plain text can't forge references to embeds.
pub(crate) fn sanitize(s: &str) -> std::borrow::Cow<'_, str> {
    if s.chars().any(crate::is_embed_char) {
        s.chars()
            .map(|c| {
                if crate::is_embed_char(c) {
                    '\u{FFFD}'
                } else {
                    c
                }
            })
            .collect::<String>()
            .into()
    } else {
        s.into()
    }
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open an ordinary source file (no embeds).
    pub fn from_plain_text(s: &str) -> Self {
        Self {
            text: Rope::from_str(&sanitize(s)),
            ..Self::default()
        }
    }

    /// Used by the loader; caller guarantees every embed char in `text`
    /// has a table entry.
    pub(crate) fn from_parts(text: Rope, embeds: HashMap<EmbedId, Box<dyn Embed>>) -> Self {
        let next_id = embeds.keys().map(|id| id.index() + 1).max().unwrap_or(0);
        Self {
            text,
            embeds,
            next_id,
        }
    }

    pub fn text(&self) -> &Rope {
        &self.text
    }

    pub fn len_chars(&self) -> usize {
        self.text.len_chars()
    }

    pub fn insert_text(&mut self, at: usize, s: &str) {
        self.text.insert(at, &sanitize(s));
    }

    pub fn insert_embed(&mut self, at: usize, embed: Box<dyn Embed>) -> Result<EmbedId, DocError> {
        let id = self.alloc_id()?;
        self.embeds.insert(id, embed);
        self.text.insert_char(at, id.to_char());
        Ok(id)
    }

    /// Add an embed to the table without placing it in the text.
    pub(crate) fn add_embed(&mut self, embed: Box<dyn Embed>) -> Result<EmbedId, DocError> {
        let id = self.alloc_id()?;
        self.embeds.insert(id, embed);
        Ok(id)
    }

    /// Replace a range with text that may contain embed chars from *this*
    /// document's table. This is what lets undo bring back a deleted embed
    /// under its original id.
    pub(crate) fn splice_raw(&mut self, range: Range<usize>, raw: &str) {
        debug_assert!(
            raw.chars()
                .filter_map(EmbedId::from_char)
                .all(|id| self.embeds.contains_key(&id))
        );
        let at = range.start;
        self.text.remove(range);
        self.text.insert(at, raw);
    }

    /// Where an embed's char currently is.
    pub fn position_of(&self, id: EmbedId) -> Option<usize> {
        self.text.chars().position(|c| c == id.to_char())
    }

    pub fn remove(&mut self, range: Range<usize>) {
        self.text.remove(range);
    }

    pub fn embed(&self, id: EmbedId) -> Option<&dyn Embed> {
        self.embeds.get(&id).map(|b| b.as_ref())
    }

    pub fn embed_mut(&mut self, id: EmbedId) -> Option<&mut Box<dyn Embed>> {
        self.embeds.get_mut(&id)
    }

    /// The embed at a char position, if that char is an embed.
    pub fn embed_at(&self, char_idx: usize) -> Option<EmbedId> {
        self.text
            .get_char(char_idx)
            .and_then(EmbedId::from_char)
            .filter(|id| self.embeds.contains_key(id))
    }

    /// Ids whose chars currently appear in the text.
    pub fn live_embed_ids(&self) -> BTreeSet<EmbedId> {
        self.text.chars().filter_map(EmbedId::from_char).collect()
    }

    /// Drop table entries whose chars no longer appear. Call when the undo
    /// history no longer needs them.
    pub fn collect_garbage(&mut self) {
        let live = self.live_embed_ids();
        self.embeds.retain(|id, _| live.contains(id));
    }

    pub fn copy(&self, range: Range<usize>) -> Fragment {
        let text = self.text.slice(range).to_string();
        let ids: BTreeSet<EmbedId> = text.chars().filter_map(EmbedId::from_char).collect();
        let embeds = ids
            .into_iter()
            .filter_map(|id| self.embeds.get(&id).map(|e| (id, e.clone())))
            .collect();
        Fragment { text, embeds }
    }

    /// Insert a fragment, giving each embed a fresh id. Returns the number
    /// of chars inserted.
    pub fn paste(&mut self, at: usize, frag: &Fragment) -> Result<usize, DocError> {
        let text = self.import(frag)?;
        self.text.insert(at, &text);
        Ok(text.chars().count())
    }

    /// Add a fragment's embeds to the table under fresh ids, returning its
    /// text rewritten to use them.
    pub(crate) fn import(&mut self, frag: &Fragment) -> Result<String, DocError> {
        let mut remap = HashMap::new();
        for (old, embed) in &frag.embeds {
            let new = self.alloc_id()?;
            self.embeds.insert(new, embed.clone());
            remap.insert(*old, new);
        }
        // Embed chars with no entry in the fragment become U+FFFD.
        Ok(frag
            .text
            .chars()
            .map(|c| match EmbedId::from_char(c) {
                Some(old) => remap.get(&old).map_or('\u{FFFD}', |new| new.to_char()),
                None => c,
            })
            .collect())
    }

    /// Text for a syntax parser such as tree-sitter. Each embed char
    /// (4 bytes in UTF-8) becomes 4 copies of `fill`, so **byte offsets are
    /// preserved** and parser ranges map straight back onto the buffer.
    /// Pick a `fill` the grammar accepts, e.g. `b'_'` reads as an identifier.
    pub fn parse_view(&self, fill: u8) -> String {
        assert!(fill.is_ascii(), "fill byte must be ASCII");
        let fill = fill as char;
        let mut out = String::with_capacity(self.text.len_bytes());
        for c in self.text.chars() {
            if EmbedId::from_char(c).is_some() {
                debug_assert_eq!(c.len_utf8(), 4);
                for _ in 0..4 {
                    out.push(fill);
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    pub(crate) fn embeds(&self) -> &HashMap<EmbedId, Box<dyn Embed>> {
        &self.embeds
    }

    fn alloc_id(&mut self) -> Result<EmbedId, DocError> {
        if let Some(id) = EmbedId::new(self.next_id) {
            self.next_id += 1;
            return Ok(id);
        }
        // Counter exhausted: reuse the lowest id not in the table.
        (0..EmbedId::COUNT)
            .filter_map(EmbedId::new)
            .find(|id| !self.embeds.contains_key(id))
            .ok_or(DocError::OutOfIds)
    }
}
