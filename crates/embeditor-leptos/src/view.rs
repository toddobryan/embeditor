//! Documents as elements.
//!
//! ```text
//! .em-doc[data-path]          one per document, root or nested
//!   .em-line                  one per line, in order
//!     .em-text                a run of text
//!     .em-embed[data-embed]   an embed; a nested box contains an .em-doc
//! ```
//!
//! [`crate::geometry`] relies on this shape. An embed is one char in its
//! line, so editing inside a box leaves the enclosing line's text unchanged
//! and only the box's own lines are redrawn.

use std::collections::HashMap;

use embeditor_core::builtin::{Image, TextBlock};
use embeditor_core::{Document, EmbedId, Path};
use leptos::prelude::*;

use crate::EditorSignal;
use crate::image::ImageUrls;

/// Identifies a document within its editor, e.g. `r-0-3`.
pub fn path_key(path: &[EmbedId]) -> String {
    path.iter()
        .fold("r".to_owned(), |key, id| format!("{key}-{}", id.index()))
}

pub fn parse_path_key(key: &str) -> Option<Path> {
    key.split('-')
        .skip(1)
        .map(|n| EmbedId::new(n.parse().ok()?))
        .collect()
}

/// Line texts, numbered among equal ones. Those plus the generation (see
/// [`embeditor_core::Editor::generation`]) are the line's identity, so
/// inserting a line doesn't redraw those after it.
fn lines(doc: &Document, generation: u64) -> Vec<(String, usize, u64)> {
    let mut seen = HashMap::<String, usize>::new();
    doc.text()
        .lines()
        .map(|line| {
            let text = line.to_string();
            let text = text.trim_end_matches(['\r', '\n']).to_owned();
            let n = seen.entry(text.clone()).or_default();
            *n += 1;
            (text, *n, generation)
        })
        .collect()
}

#[component]
pub fn DocView(editor: EditorSignal, path: Path) -> impl IntoView {
    let key = path_key(&path);
    let path = StoredValue::new(path);
    let revision = Memo::new(move |_| editor.with(|ed| ed.revision()));
    let lines = Memo::new(move |_| {
        // Reading matters: a memo that is only tracked never runs.
        revision.get();
        editor.with_untracked(|ed| {
            path.with_value(|p| {
                ed.doc_at(p)
                    .map(|doc| lines(doc, ed.generation()))
                    .unwrap_or_default()
            })
        })
    });
    view! {
        <div class="em-doc" data-path=key>
            <For each=move || lines.get() key=|line| line.clone() let((text, ..))>
                <div class="em-line">{line_view(editor, path.get_value(), &text)}</div>
            </For>
        </div>
    }
}

fn line_view(editor: EditorSignal, path: Path, line: &str) -> Vec<AnyView> {
    let mut out = Vec::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut Vec<AnyView>| {
        if !run.is_empty() {
            let text = std::mem::take(run);
            out.push(view! { <span class="em-text">{text}</span> }.into_any());
        }
    };
    for c in line.chars() {
        match EmbedId::from_char(c) {
            Some(id) => {
                flush(&mut run, &mut out);
                out.push(embed_view(editor, &path, id));
            }
            None => run.push(c),
        }
    }
    flush(&mut run, &mut out);
    out
}

fn embed_view(editor: EditorSignal, path: &Path, id: EmbedId) -> AnyView {
    let key = id.index().to_string();
    editor.with_untracked(|ed| {
        let embed = ed.doc_at(path).and_then(|doc| doc.embed(id));
        let Some(embed) = embed else {
            return view! { <span class="em-embed em-unknown" data-embed=key>"?"</span> }
                .into_any();
        };
        if embed.nested().is_some() {
            let mut inner = path.clone();
            inner.push(id);
            let here = inner.clone();
            let active =
                Memo::new(move |_| editor.with(|ed| ed.selection().path.starts_with(&here)));
            return view! {
                <div class="em-embed em-box" class:em-active=active data-embed=key>
                    <DocView editor path=inner />
                </div>
            }
            .into_any();
        }
        if let Some(img) = embed.as_any().downcast_ref::<Image>() {
            // The size is known up front, so lines don't move as images load.
            let (src, w, h) = (
                expect_context::<ImageUrls>().url(img),
                img.width,
                img.height,
            );
            return view! {
                <img
                    class="em-embed em-image"
                    data-embed=key
                    src=src
                    width=w
                    height=h
                    alt="Embedded image"
                    draggable="false"
                />
            }
            .into_any();
        }
        if let Some(block) = embed.as_any().downcast_ref::<TextBlock>() {
            let text = block.text.clone();
            return view! { <span class="em-embed em-text-block" data-embed=key>{text}</span> }
                .into_any();
        }
        let kind = embed.kind().to_owned();
        view! { <span class="em-embed em-unknown" data-embed=key>{kind}</span> }.into_any()
    })
}
