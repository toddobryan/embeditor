//! Built-in embed kinds. Others (widgets, 2htdp-style images) follow the
//! same pattern: a struct, an `Embed` impl, and a registered loader.

use std::any::Any;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::document::Document;
use crate::embed::{Embed, EmbedRegistry};
use crate::export::{ExportCtx, export};
use crate::format::{Files, Parts, document_files, load_document};
use crate::html;

pub fn register(r: &mut EmbedRegistry) {
    r.register("text-block", TextBlock::load);
    r.register("image", Image::load);
    r.register("editor", NestedEditor::load);
    r.register("comment", Comment::load);
}

/// A JSON string literal is valid (or close enough) in most languages.
fn string_literal(s: &str) -> String {
    serde_json::to_string(s).expect("strings serialize")
}

/// A block of free text (prose, a docstring, test data) shown as a box.
/// Exports as a string literal.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlock {
    pub text: String,
}

impl TextBlock {
    const FILE: &str = "text.txt";

    fn load(mut parts: Parts, _: &EmbedRegistry) -> Result<Box<dyn Embed>, String> {
        let text = parts.take_text(Self::FILE)?;
        Ok(Box::new(Self { text }))
    }
}

impl Embed for TextBlock {
    fn kind(&self) -> &str {
        "text-block"
    }
    fn save(&self) -> Parts {
        Parts {
            files: [(Self::FILE.into(), self.text.clone().into_bytes())].into(),
            ..Parts::default()
        }
    }
    fn to_plain_text(&self, _ctx: &ExportCtx) -> Result<String, String> {
        Ok(string_literal(&self.text))
    }
    fn to_html(&self, _dir: &str) -> String {
        format!("<span class=\"text\">{}</span>", html::escape(&self.text))
    }
    fn clone_box(&self) -> Box<dyn Embed> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// An image, held as the original file's bytes. `width` and `height` are
/// the size to show it at.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub mime: String,
    pub bytes: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    /// Other files that belong to it: [`Image::RACKET_DRAWING`] or
    /// [`Image::PNG_COPY`], or any that we don't know.
    pub extra: Files,
}

#[derive(Serialize, Deserialize)]
struct ImageData {
    file: String,
    mime: String,
    width: u32,
    height: u32,
}

impl Image {
    /// The name of a file with the instructions for drawing an image made
    /// with Racket's `2htdp/image`, as Racket saves them.
    pub const RACKET_DRAWING: &str = "drawing.rktd";

    /// The name of a file with the same image as a PNG, for Racket. Whoever
    /// makes an `Image` should add it if [`Image::needs_png_copy`].
    pub const PNG_COPY: &str = "copy.png";

    /// Whether Racket can't load images of this type.
    pub fn needs_png_copy(mime: &str) -> bool {
        !matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/bmp")
    }

    /// The file that Racket should load.
    fn racket_file(&self) -> &'static str {
        if self.extra.contains_key(Self::RACKET_DRAWING) {
            Self::RACKET_DRAWING
        } else if Self::needs_png_copy(&self.mime) && self.extra.contains_key(Self::PNG_COPY) {
            Self::PNG_COPY
        } else {
            self.file_name()
        }
    }

    fn file_name(&self) -> &'static str {
        match self.mime.as_str() {
            "image/png" => "image.png",
            "image/jpeg" => "image.jpg",
            "image/gif" => "image.gif",
            "image/webp" => "image.webp",
            "image/avif" => "image.avif",
            "image/svg+xml" => "image.svg",
            "image/bmp" => "image.bmp",
            _ => "image.bin",
        }
    }

    fn load(mut parts: Parts, _: &EmbedRegistry) -> Result<Box<dyn Embed>, String> {
        let data = std::mem::take(&mut parts.data);
        let data: ImageData = serde_json::from_value(data).map_err(|e| e.to_string())?;
        Ok(Box::new(Self {
            bytes: parts.take(&data.file)?.into(),
            mime: data.mime,
            width: data.width,
            height: data.height,
            extra: parts.files,
        }))
    }
}

impl Embed for Image {
    fn kind(&self) -> &str {
        "image"
    }
    fn save(&self) -> Parts {
        let data = ImageData {
            file: self.file_name().into(),
            mime: self.mime.clone(),
            width: self.width,
            height: self.height,
        };
        let mut files = self.extra.clone();
        files.insert(self.file_name().into(), self.bytes.to_vec());
        Parts {
            data: serde_json::to_value(data).expect("serializes"),
            files,
        }
    }
    fn to_plain_text(&self, ctx: &ExportCtx) -> Result<String, String> {
        let dir = ctx.files.as_ref().ok_or("there is no file to refer to")?;
        let racket_file = self.racket_file();
        if let Some(name) = ctx.helper.as_ref().and_then(|root| dir.strip_prefix(root)) {
            let p = string_literal(&format!("{name}{racket_file}"));
            return Ok(format!("(embeditor-image {p})"));
        }
        match ctx.language.as_str() {
            "racket" => {
                let p = string_literal(&format!("{dir}{racket_file}"));
                Ok(if racket_file == Self::RACKET_DRAWING {
                    // The image itself, which a picture of it might not equal.
                    format!(
                        "((dynamic-require 'mrlib/image-core 'snipclass-bytes->image) \
                         (call-with-input-file {p} (lambda (in) (read-bytes (file-size {p}) in))))"
                    )
                } else {
                    format!("(bitmap/file {p})")
                })
            }
            "python" => {
                let p = string_literal(&format!("{dir}{}", self.file_name()));
                Ok(format!("load_image({p})"))
            }
            other => Err(format!("no image projection for language {other:?}")),
        }
    }
    fn to_html(&self, dir: &str) -> String {
        format!(
            "<img src=\"{}{}\" width=\"{}\" height=\"{}\" alt=\"Embedded image\">",
            html::escape(dir),
            self.file_name(),
            self.width,
            self.height
        )
    }
    fn clone_box(&self) -> Box<dyn Embed> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A box holding a whole document of its own, which may hold further boxes.
/// Exports as its contents, so a box is purely visual grouping of code.
#[derive(Clone, Debug, Default)]
pub struct NestedEditor {
    pub doc: Document,
}

impl NestedEditor {
    pub fn new(doc: Document) -> Self {
        Self { doc }
    }

    fn load(parts: Parts, registry: &EmbedRegistry) -> Result<Box<dyn Embed>, String> {
        let doc = load_document(parts.files, registry).map_err(|e| e.to_string())?;
        Ok(Box::new(Self { doc }))
    }
}

impl Embed for NestedEditor {
    fn kind(&self) -> &str {
        "editor"
    }
    fn save(&self) -> Parts {
        Parts {
            files: document_files(&self.doc),
            ..Parts::default()
        }
    }
    fn to_plain_text(&self, ctx: &ExportCtx) -> Result<String, String> {
        export(&self.doc, ctx)
            .map(|e| e.text)
            .map_err(|e| e.to_string())
    }
    fn to_html(&self, dir: &str) -> String {
        format!(
            "<span class=\"box\">{}</span>",
            html::fragment(&self.doc, dir)
        )
    }
    fn clone_box(&self) -> Box<dyn Embed> {
        // Deleted embeds are kept only for undo, which doesn't cover copies.
        let mut copy = self.clone();
        copy.doc.collect_garbage();
        Box::new(copy)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn nested(&self) -> Option<&Document> {
        Some(&self.doc)
    }
    fn nested_mut(&mut self) -> Option<&mut Document> {
        Some(&mut self.doc)
    }
}

/// A box holding a comment. What's in it can be edited like code, but it
/// exports as comments.
#[derive(Clone, Debug, Default)]
pub struct Comment {
    pub doc: Document,
}

impl Comment {
    pub fn new(doc: Document) -> Self {
        Self { doc }
    }

    fn load(parts: Parts, registry: &EmbedRegistry) -> Result<Box<dyn Embed>, String> {
        let doc = load_document(parts.files, registry).map_err(|e| e.to_string())?;
        Ok(Box::new(Self { doc }))
    }
}

impl Embed for Comment {
    fn kind(&self) -> &str {
        "comment"
    }
    fn save(&self) -> Parts {
        Parts {
            files: document_files(&self.doc),
            ..Parts::default()
        }
    }
    /// Ends with a line break, so that what follows isn't in the comment.
    fn to_plain_text(&self, ctx: &ExportCtx) -> Result<String, String> {
        let mark = match ctx.language.as_str() {
            "racket" => ";",
            "python" => "#",
            "rust" => "//",
            other => return Err(format!("no comments for language {other:?}")),
        };
        let inner = export(&self.doc, ctx).map_err(|e| e.to_string())?;
        // Racket also ends a comment at a lone carriage return, among others.
        let lines = inner
            .text
            .split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']);
        Ok(lines.map(|line| format!("{mark} {line}\n")).collect())
    }
    fn to_html(&self, dir: &str) -> String {
        format!(
            "<span class=\"box comment\">{}</span>",
            html::fragment(&self.doc, dir)
        )
    }
    fn clone_box(&self) -> Box<dyn Embed> {
        // Deleted embeds are kept only for undo, which doesn't cover copies.
        let mut copy = self.clone();
        copy.doc.collect_garbage();
        Box::new(copy)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn nested(&self) -> Option<&Document> {
        Some(&self.doc)
    }
    fn nested_mut(&mut self) -> Option<&mut Document> {
        Some(&mut self.doc)
    }
}
