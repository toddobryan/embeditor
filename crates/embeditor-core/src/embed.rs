//! Embeds: objects that occupy exactly one character in the buffer.

use std::any::Any;
use std::collections::HashMap;
use std::fmt;

use crate::document::Document;
use crate::export::ExportCtx;
use crate::format::Parts;

/// Identifies one embed in a document.
///
/// Each id maps to exactly one code point in the Supplementary Private Use
/// Areas (planes 15 and 16). Unicode guarantees these will never be assigned,
/// so they can't collide with real text in future Unicode versions.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct EmbedId(u32);

const PLANE_15: u32 = 0xF_0000;
const PLANE_16: u32 = 0x10_0000;
/// Usable code points per plane: U+xFFFE and U+xFFFF are noncharacters.
const PER_PLANE: u32 = 0xFFFE;

impl EmbedId {
    /// Number of distinct ids available (131,068).
    pub const COUNT: u32 = 2 * PER_PLANE;

    pub fn new(n: u32) -> Option<Self> {
        (n < Self::COUNT).then_some(Self(n))
    }

    pub fn index(self) -> u32 {
        self.0
    }

    pub fn to_char(self) -> char {
        let cp = if self.0 < PER_PLANE {
            PLANE_15 + self.0
        } else {
            PLANE_16 + (self.0 - PER_PLANE)
        };
        char::from_u32(cp).expect("supplementary PUA code points are valid chars")
    }

    pub fn from_char(c: char) -> Option<Self> {
        let cp = c as u32;
        let off15 = cp.wrapping_sub(PLANE_15);
        if off15 < PER_PLANE {
            return Some(Self(off15));
        }
        let off16 = cp.wrapping_sub(PLANE_16);
        if off16 < PER_PLANE {
            return Some(Self(PER_PLANE + off16));
        }
        None
    }

    /// The code point in hex, e.g. `F3A91`. Begins the name of the embed's
    /// folder in a saved file.
    pub fn hex(self) -> String {
        format!("{:04X}", self.to_char() as u32)
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let cp = u32::from_str_radix(hex, 16).ok()?;
        Self::from_char(char::from_u32(cp)?)
    }
}

impl fmt::Display for EmbedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "U+{}", self.hex())
    }
}

/// True if `c` is one of the code points reserved for embeds.
pub fn is_embed_char(c: char) -> bool {
    EmbedId::from_char(c).is_some()
}

/// Something that lives inline in the text as a single character.
///
/// This trait is renderer-agnostic: it covers identity, persistence, and
/// export. A UI layer downcasts via [`Embed::as_any`] to measure and paint.
pub trait Embed: fmt::Debug {
    /// Stable type tag written to the file, e.g. `"image"`.
    fn kind(&self) -> &str;

    /// Settings and files to save. Must round-trip through the loader
    /// registered for [`Embed::kind`]. The names `snip.json` and, at the
    /// top level, `view.html` are taken.
    fn save(&self) -> Parts;

    /// Text that replaces this embed when exporting for external tools.
    /// Return `Err` with a message if this embed can't be expressed in
    /// `ctx.language`; export fails loudly rather than dropping content.
    fn to_plain_text(&self, ctx: &ExportCtx) -> Result<String, String>;

    /// HTML for the read-only view. `dir` is the folder holding this
    /// embed's files, ending in `/`. Escape any text with
    /// [`crate::html::escape`].
    fn to_html(&self, _dir: &str) -> String {
        format!(
            "<span class=\"unknown\">{}</span>",
            crate::html::escape(self.kind())
        )
    }

    fn clone_box(&self) -> Box<dyn Embed>;

    fn as_any(&self) -> &dyn Any;

    /// The document inside this embed, if the user can edit within it.
    /// Embeds that return `Some` can be entered by the cursor.
    fn nested(&self) -> Option<&Document> {
        None
    }

    /// Must return `Some` exactly when [`Embed::nested`] does.
    fn nested_mut(&mut self) -> Option<&mut Document> {
        None
    }
}

impl Clone for Box<dyn Embed> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

/// Placeholder for an embed whose kind has no registered loader.
/// Preserves everything saved with it, so saving again loses nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct UnknownEmbed {
    pub kind: String,
    pub parts: Parts,
}

impl Embed for UnknownEmbed {
    fn kind(&self) -> &str {
        &self.kind
    }
    fn save(&self) -> Parts {
        self.parts.clone()
    }
    fn to_plain_text(&self, _ctx: &ExportCtx) -> Result<String, String> {
        Err(format!(
            "no loader registered for embed kind {:?}",
            self.kind
        ))
    }
    fn clone_box(&self) -> Box<dyn Embed> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Turns a saved payload back into an embed. The registry is passed along so
/// that embeds containing documents can load their own embeds.
pub type Loader = fn(Parts, &EmbedRegistry) -> Result<Box<dyn Embed>, String>;

/// Maps embed kinds to loaders.
#[derive(Clone, Default)]
pub struct EmbedRegistry {
    loaders: HashMap<String, Loader>,
}

impl EmbedRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the kinds from [`crate::builtin`].
    pub fn with_builtins() -> Self {
        let mut r = Self::new();
        crate::builtin::register(&mut r);
        r
    }

    pub fn register(&mut self, kind: &str, loader: Loader) -> &mut Self {
        self.loaders.insert(kind.to_owned(), loader);
        self
    }

    /// Unknown kinds load as [`UnknownEmbed`] instead of failing.
    pub fn load(&self, kind: &str, parts: Parts) -> Result<Box<dyn Embed>, String> {
        match self.loaders.get(kind) {
            Some(loader) => loader(parts, self),
            None => Ok(Box::new(UnknownEmbed {
                kind: kind.to_owned(),
                parts,
            })),
        }
    }
}
