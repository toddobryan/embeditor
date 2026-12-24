//! `view.html`: a read-only rendering for people without the editor. It
//! links to the archive's own files, so the archive must be unpacked.

use crate::document::Document;
use crate::embed::EmbedId;

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// A document's contents. `dir` is where its files are: empty or ending
/// in `/`.
pub fn fragment(doc: &Document, dir: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for c in doc.text().chars() {
        match EmbedId::from_char(c).and_then(|id| Some((id, doc.embed(id)?))) {
            Some((id, embed)) => {
                out.push_str(&escape(&std::mem::take(&mut run)));
                out.push_str(&embed.to_html(&format!("{dir}snips/{}/", doc.folder_name(id))));
            }
            None => run.push(c),
        }
    }
    out + &escape(&run)
}

pub(crate) fn page(doc: &Document) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>Read-only view</title>
<style>
:root {{ color-scheme: light dark; }}
body {{ margin: 24px; font: 15px/1.5 ui-monospace, Menlo, Consolas, "DejaVu Sans Mono", monospace; }}
.doc {{ white-space: pre; tab-size: 4; }}
.box, .text, .unknown {{
  display: inline-block; vertical-align: baseline; margin: 2px; padding: 1px 6px;
  border: 1px solid #7b8cab; border-radius: 4px;
}}
/* Shows a last line that is empty. */
.box::after {{ content: "\200b"; }}
.comment {{ border-style: dotted; opacity: 0.75; }}
.text {{ font-family: system-ui, sans-serif; }}
.unknown {{ border-style: dashed; }}
img {{ vertical-align: text-bottom; margin: 0 2px; }}
</style>
<div class="doc">{}</div>
</html>
"#,
        fragment(doc, "")
    )
}
