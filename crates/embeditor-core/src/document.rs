//! The buffer: a rope of chars plus a table of embeds keyed by id.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use ropey::Rope;
use thiserror::Error;

use crate::embed::{Embed, EmbedId};

/// What the Tab key types, and what a tab in a file becomes.
pub(crate) const INDENT: &str = "  ";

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
    pub(crate) embeds: Vec<(EmbedId, Entry)>,
}

/// An embed and its name, which is empty or as [`clean_name`] leaves it.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub name: String,
    pub embed: Box<dyn Embed>,
}

const MAX_NAME: usize = 60;

/// Reduce a name to ASCII letters, digits, `_`, and single `-`s between
/// them. Such names are safe in paths and URLs, and file systems don't alter
/// them. The result may be empty.
pub(crate) fn clean_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if out.len() == MAX_NAME {
            break;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else if (c.is_ascii() || c.is_whitespace()) && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

/// Inverse of [`Document::folder_name`], except that the name is returned as
/// found. `None` if it isn't the name of a snip's folder.
pub(crate) fn parse_folder_name(folder: &str) -> Option<(EmbedId, &str)> {
    let (hex, name) = folder.split_once('-').unwrap_or((folder, ""));
    let id = EmbedId::from_hex(hex).filter(|id| id.hex() == hex)?;
    Some((id, name))
}

/// Text with single-char embeds. All positions are char indices.
///
/// Deleting an embed's char does *not* drop the object from the table,
/// so undo can simply reinsert the char. [`Document::collect_garbage`]
/// prunes unreferenced entries; saving only writes referenced ones.
#[derive(Clone, Debug, Default)]
pub struct Document {
    text: Rope,
    embeds: HashMap<EmbedId, Entry>,
}

/// Make each line break a `\n`, and each tab two spaces, as the Tab key types. So nothing
/// else has to know about `\r`, and a position in the text is the same column for everyone.
pub(crate) fn clean(s: &str) -> Cow<'_, str> {
    if s.contains(['\r', '\t']) {
        s.replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', INDENT)
            .into()
    } else {
        s.into()
    }
}

/// [`clean`], and replace any embed-range code points with U+FFFD so that typed
/// or pasted plain text can't forge references to embeds.
pub(crate) fn sanitize(s: &str) -> Cow<'_, str> {
    let s = clean(s);
    if s.chars().any(crate::is_embed_char) {
        let replaced = s.chars().map(|c| match c {
            c if crate::is_embed_char(c) => '\u{FFFD}',
            c => c,
        });
        replaced.collect::<String>().into()
    } else {
        s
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
    pub(crate) fn from_parts(text: Rope, embeds: HashMap<EmbedId, Entry>) -> Self {
        Self { text, embeds }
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
        self.insert_named_embed(at, "", embed)
    }

    /// Insert an embed whose saved folder will include a name. Characters
    /// that aren't allowed there are replaced or dropped.
    pub fn insert_named_embed(
        &mut self,
        at: usize,
        name: &str,
        embed: Box<dyn Embed>,
    ) -> Result<EmbedId, DocError> {
        let id = self.add_embed(name, embed)?;
        self.text.insert_char(at, id.to_char());
        Ok(id)
    }

    /// Add an embed to the table without placing it in the text.
    pub(crate) fn add_embed(
        &mut self,
        name: &str,
        embed: Box<dyn Embed>,
    ) -> Result<EmbedId, DocError> {
        let id = self.alloc_id()?;
        let name = clean_name(name);
        self.embeds.insert(id, Entry { name, embed });
        Ok(id)
    }

    /// The folder within `snips` for an embed's files: its number, then its
    /// name if it has one, e.g. `F3A91-cat`.
    pub fn folder_name(&self, id: EmbedId) -> String {
        match self.embeds.get(&id) {
            Some(e) if !e.name.is_empty() => format!("{}-{}", id.hex(), e.name),
            _ => id.hex(),
        }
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
        self.embeds.get(&id).map(|e| e.embed.as_ref())
    }

    pub fn embed_mut(&mut self, id: EmbedId) -> Option<&mut Box<dyn Embed>> {
        self.embeds.get_mut(&id).map(|e| &mut e.embed)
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
        for (old, entry) in &frag.embeds {
            let new = self.alloc_id()?;
            self.embeds.insert(new, entry.clone());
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

    /// An id not in the table, which includes deleted embeds that undo may
    /// bring back. It's chosen at random so that embeds added on separate
    /// Git branches are unlikely to get the same one.
    fn alloc_id(&self) -> Result<EmbedId, DocError> {
        // Without a source of randomness, any unused id will still do.
        let start = getrandom::u32().unwrap_or(0) % EmbedId::COUNT;
        (start..EmbedId::COUNT)
            .chain(0..start)
            .filter_map(EmbedId::new)
            .find(|id| !self.embeds.contains_key(id))
            .ok_or(DocError::OutOfIds)
    }
}
