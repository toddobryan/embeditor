//! Core document model for a code editor whose buffer is plain text plus
//! single-character embeds (images, text blocks, widgets).
//!
//! Layering:
//! - [`embed`]: the `Embed` trait, ids, and the char <-> id mapping.
//! - [`document`]: the rope buffer plus the embed table; editing ops.
//! - [`format`]: files: plain text, or a zip when there are embeds.
//! - [`folder`]: the same files unpacked in a folder, for version control.
//! - [`html`]: the read-only page included in that zip.
//! - [`export`]: projection to plain source for external tools, with a source map.
//! - [`racket`]: loading images in exported Racket programs.
//! - [`syntax`]: splitting programs into tokens, to color them.
//! - [`builtin`]: built-in embed kinds, including the nested editor box.
//! - [`editor`]: selection, movement, editing commands and undo over a tree of documents.
//!
//! This crate knows nothing about rendering. A UI crate adds measuring and
//! painting by downcasting embeds (`Embed::as_any`) to types it knows how to draw.

pub mod builtin;
pub mod document;
pub mod editor;
pub mod embed;
pub mod export;
pub mod folder;
pub mod format;
pub mod html;
pub mod names;
pub mod racket;
pub mod syntax;

pub use document::{DocError, Document, Fragment};
pub use editor::{Clip, Editor, Path, Pos, Selection};
pub use embed::{Embed, EmbedId, EmbedRegistry, UnknownEmbed, is_embed_char};
pub use export::{ExportCtx, ExportError, Exported, SourceMap, export};
pub use format::{FormatError, Parts, ZIP_EXTENSION, archive_files, load, save};
