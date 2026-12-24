//! Projection to plain source for external tools, plus a source map so
//! positions in tool output (compiler errors, stack traces) can be mapped
//! back into the editor.
//!
//! Positions are char indices on both sides. Converting a tool's
//! line:column into a char index is the caller's job (`Rope::line_to_char`
//! on the exported text does it).

use thiserror::Error;

use crate::document::Document;
use crate::embed::EmbedId;
use crate::racket::{HELPER_FILE, helper_place};

/// What the export is for. Embeds use this to pick their projection.
#[derive(Clone, Debug)]
pub struct ExportCtx {
    /// e.g. `"racket"`, `"python"`, `"rust"`.
    pub language: String,
    /// The folder holding the exported document's files, empty or ending in
    /// `/`, as in a saved archive. When passed to an embed, it's the embed's
    /// own folder. `None` if there are no files to refer to.
    pub files: Option<String>,
    /// If the program can use [`HELPER_FILE`], the folder with that file.
    pub(crate) helper: Option<String>,
}

impl ExportCtx {
    pub fn new(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            files: Some(String::new()),
            helper: None,
        }
    }

    pub fn without_files(self) -> Self {
        Self {
            files: None,
            ..self
        }
    }

    fn for_embed(&self, doc: &Document, id: EmbedId) -> Self {
        Self {
            language: self.language.clone(),
            files: self
                .files
                .as_ref()
                .map(|dir| format!("{dir}snips/{}/", doc.folder_name(id))),
            helper: self.helper.clone(),
        }
    }
}

#[derive(Debug, Error)]
#[error("can't export {id}: {message}")]
pub struct ExportError {
    pub id: EmbedId,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Segment {
    src: usize,
    out: usize,
    src_len: usize,
    out_len: usize,
    is_embed: bool,
}

/// Maps between editor char positions and exported char positions.
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    segments: Vec<Segment>,
    src_total: usize,
    out_total: usize,
}

impl SourceMap {
    fn push(&mut self, src_len: usize, out_len: usize, is_embed: bool) {
        if src_len == 0 && out_len == 0 {
            return;
        }
        self.segments.push(Segment {
            src: self.src_total,
            out: self.out_total,
            src_len,
            out_len,
            is_embed,
        });
        self.src_total += src_len;
        self.out_total += out_len;
    }

    /// Editor position for an exported position. Anywhere inside an
    /// embed's projection maps to the embed's char.
    pub fn to_source(&self, out: usize) -> usize {
        let i = self.segments.partition_point(|s| s.out + s.out_len <= out);
        match self.segments.get(i) {
            Some(s) if s.is_embed => s.src,
            Some(s) => s.src + (out - s.out),
            None => self.src_total,
        }
    }

    /// Exported range covering an editor position (a whole projection for
    /// an embed, one char otherwise).
    pub fn to_output(&self, src: usize) -> std::ops::Range<usize> {
        let i = self.segments.partition_point(|s| s.src + s.src_len <= src);
        match self.segments.get(i) {
            Some(s) if s.is_embed => s.out..s.out + s.out_len,
            Some(s) => {
                let o = s.out + (src - s.src);
                o..o + 1
            }
            None => self.out_total..self.out_total,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Exported {
    pub text: String,
    pub map: SourceMap,
}

/// Paths in the result (to images, say) are relative to an unpacked archive
/// of the same document.
pub fn export(doc: &Document, ctx: &ExportCtx) -> Result<Exported, ExportError> {
    let mut text = String::with_capacity(doc.text().len_bytes());
    let mut map = SourceMap::default();
    let mut run = 0; // length of the current verbatim run, in chars

    let mut ctx = ctx.clone();
    let mut helper = None;
    if ctx.language == "racket"
        && ctx.helper.is_none()
        && let (Some(dir), Some(at)) = (&ctx.files, helper_place(doc))
    {
        helper = Some((at, format!(" (require \"{dir}{HELPER_FILE}\")")));
        ctx.helper = Some(dir.clone());
    }

    for (i, c) in doc.text().chars().enumerate() {
        if let Some((_, require)) = helper.take_if(|(at, _)| *at == i) {
            map.push(run, run, false);
            run = 0;
            map.push(0, require.chars().count(), true);
            text.push_str(&require);
        }
        let Some(id) = EmbedId::from_char(c) else {
            text.push(c);
            run += 1;
            continue;
        };
        map.push(run, run, false);
        run = 0;
        let embed = doc.embed(id).ok_or_else(|| ExportError {
            id,
            message: "no table entry".into(),
        })?;
        let projected = embed
            .to_plain_text(&ctx.for_embed(doc, id))
            .map_err(|message| ExportError { id, message })?;
        map.push(1, projected.chars().count(), true);
        text.push_str(&projected);
    }
    map.push(run, run, false);
    Ok(Exported { text, map })
}
