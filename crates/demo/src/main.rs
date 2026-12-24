//! Demo page: the editor, with live views of the exported source and the
//! saved file.

use embeditor_core::builtin::Image;
use embeditor_core::{
    Document, Editor, EmbedRegistry, ExportCtx, Pos, archive_files, export, load, save,
};
use embeditor_leptos::{EditorSignal, EditorView, insert_image_file, read_file};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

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

/// Offer bytes to the user as a download.
fn download(bytes: &[u8], name: &str) -> Option<()> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).ok()?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
    let link: web_sys::HtmlAnchorElement = document().create_element("a").ok()?.unchecked_into();
    link.set_href(&url);
    link.set_download(name);
    link.click();
    web_sys::Url::revoke_object_url(&url).ok()
}

#[component]
fn App() -> impl IntoView {
    let editor: EditorSignal = RwSignal::new_local(sample());
    let revision = Memo::new(move |_| editor.with(|ed| ed.revision()));
    let exported = Memo::new(move |_| {
        revision.get();
        editor.with_untracked(|ed| {
            export(ed.root(), &ExportCtx::new(LANGUAGE))
                .map(|e| e.text)
                .map_err(|e| e.to_string())
        })
    });
    let contents = Memo::new(move |_| {
        revision.get();
        let files = editor.with_untracked(|ed| archive_files(ed.root()));
        let Some(files) = files else {
            return "Plain text: there are no snips to store.".to_owned();
        };
        files
            .iter()
            .map(|(name, bytes)| format!("{:>7}  {name}\n", bytes.len()))
            .collect()
    });
    let message = RwSignal::new(String::new());

    let open = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let file = input.files().and_then(|f| f.get(0));
        input.set_value("");
        let Some(file) = file else { return };
        leptos::task::spawn_local(async move {
            let loaded = match read_file(&file).await {
                Some(bytes) => {
                    load(&bytes, &EmbedRegistry::with_builtins()).map_err(|e| e.to_string())
                }
                None => Err("the browser could not read the file".to_owned()),
            };
            match loaded {
                Ok(doc) => {
                    editor.update(|ed| ed.set_document(doc));
                    message.set(String::new());
                }
                Err(e) => message.set(format!("Can't open {}: {e}", file.name())),
            }
        });
    };
    let save_file = move |_| {
        let (bytes, zipped) = editor.with_untracked(|ed| {
            let zipped = archive_files(ed.root()).is_some();
            (save(ed.root()), zipped)
        });
        let name = if zipped { "program.zip" } else { "program.rkt" };
        if download(&bytes, name).is_none() {
            message.set("The browser could not save the file.".into());
        }
    };

    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        if let Some(file) = input.files().and_then(|f| f.get(0)) {
            insert_image_file(editor, file);
        }
        input.set_value("");
    };
    // Clicking a button shouldn't take focus from the editor.
    let keep_focus = |ev: leptos::ev::MouseEvent| ev.prevent_default();

    view! {
        <main>
            <div class="toolbar" on:mousedown=keep_focus>
                <label class="file">"Open…" <input type="file" on:change=open /></label>
                <button on:click=save_file>"Save"</button>
                <button on:click=move |_| {
                    editor.update(|ed| {
                        if let Err(e) = ed.insert_box() {
                            leptos::logging::error!("can't insert box: {e}");
                        }
                    })
                }>"Insert box"</button>
                <label class="file">
                    "Insert image…" <input type="file" accept="image/*" on:change=pick />
                </label>
                <button
                    disabled=move || editor.with(|ed| !ed.can_undo())
                    on:click=move |_| editor.update(|ed| ed.undo())
                >
                    "Undo"
                </button>
                <button
                    disabled=move || editor.with(|ed| !ed.can_redo())
                    on:click=move |_| editor.update(|ed| ed.redo())
                >
                    "Redo"
                </button>
                <span role="status">{message}</span>
            </div>
            <div class="editor">
                <EditorView editor language=LANGUAGE />
            </div>
            <div class="panes">
                <section>
                    <h2>"Exported Racket"</h2>
                    <pre class:error=move || {
                        exported.with(|e| e.is_err())
                    }>{move || exported.get().unwrap_or_else(|e| e)}</pre>
                </section>
                <section>
                    <h2>"Contents of the saved file"</h2>
                    <pre>{contents}</pre>
                </section>
            </div>
        </main>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
