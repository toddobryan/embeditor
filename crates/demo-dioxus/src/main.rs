//! Demo of the Dioxus editor, in a browser or a desktop window, with a live
//! view of the exported source.

use dioxus::prelude::*;
use embeditor_core::builtin::Image;
use embeditor_core::{Document, Editor, EmbedRegistry, ExportCtx, Pos, export, load, save};
use embeditor_dioxus::EditorView;

const LANGUAGE: &str = "racket";

fn sample() -> Editor {
    let image = || {
        Box::new(Image {
            mime: "image/svg+xml".into(),
            bytes: include_bytes!("../cat.svg").as_slice().into(),
            width: 64,
            height: 64,
        })
    };
    let mut ed = Editor::new(Document::new());
    let build = |ed: &mut Editor| -> Result<(), embeditor_core::DocError> {
        ed.paste_plain("#lang racket\n(require 2htdp/image)\n\n(define cat ");
        ed.insert_named_embed("cat", image())?;
        ed.paste_plain(")\n\n(define (area r)\n  ");
        ed.insert_box()?;
        ed.paste_plain("(* pi\n   ");
        ed.insert_box()?;
        ed.paste_plain("(* r r)");
        ed.exit_box();
        ed.paste_plain(")");
        ed.exit_box();
        ed.paste_plain(")\n\n(beside cat ");
        ed.insert_named_embed("cat", image())?;
        ed.paste_plain(" cat)\n");
        Ok(())
    };
    build(&mut ed).expect("the sample has only a few embeds");
    // Start with a clean undo history.
    let doc =
        load(&save(ed.root()), &EmbedRegistry::with_builtins()).expect("saved documents load");
    let mut ed = Editor::new(doc);
    ed.move_to(Pos::default(), false);
    ed
}

#[component]
fn App() -> Element {
    let mut editor = use_signal(sample);
    let revision = use_memo(move || editor.read().revision());
    let exported = use_memo(move || {
        revision();
        export(editor.peek().root(), &ExportCtx::new(LANGUAGE))
            .map_or_else(|e| e.to_string(), |e| e.text)
    });
    rsx! {
        style { {include_str!("../demo.css")} }
        main {
            // Clicking a button shouldn't take focus from the editor.
            div { class: "toolbar", onmousedown: |ev| ev.prevent_default(),
                button {
                    onclick: move |_| {
                        if let Err(e) = editor.write().insert_box() {
                            error!("can't insert box: {e}");
                        }
                    },
                    "Insert box"
                }
                button {
                    disabled: !editor.read().can_undo(),
                    onclick: move |_| editor.write().undo(),
                    "Undo"
                }
                button {
                    disabled: !editor.read().can_redo(),
                    onclick: move |_| editor.write().redo(),
                    "Redo"
                }
            }
            div { class: "editor", EditorView { editor } }
            h2 { "Exported Racket" }
            pre { "{exported}" }
        }
    }
}

fn main() {
    dioxus::launch(App);
}
