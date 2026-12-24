//! Demo of the Dioxus editor, in a browser or a desktop window, with live
//! views of the exported source and the saved file. The desktop version opens
//! and saves folders; the web version, zips.

#[cfg(feature = "desktop")]
mod folder;

use dioxus::html::FileData;
use dioxus::prelude::*;
use embeditor_core::builtin::Image;
use embeditor_core::{
    Document, Editor, EmbedRegistry, ExportCtx, Pos, archive_files, export, load, save,
};
use embeditor_dioxus::{EditorView, insert_image_file};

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

/// Read a file the user chose.
async fn read(file: &FileData) -> Result<Document, String> {
    let bytes = file.read_bytes().await.map_err(|e| e.to_string())?;
    load(&bytes, &EmbedRegistry::with_builtins()).map_err(|e| e.to_string())
}

/// Offer the document to the user as a download.
#[cfg(not(feature = "desktop"))]
fn download(doc: &Document) -> Result<(), String> {
    use base64::prelude::*;
    let name = match archive_files(doc) {
        Some(_) => "program.zip",
        None => "program.rkt",
    };
    let page = document::eval(
        "const [name, data] = await dioxus.recv();
        const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
        const link = document.createElement('a');
        link.href = URL.createObjectURL(new Blob([bytes]));
        link.download = name;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 1000);",
    );
    page.send((name, BASE64_STANDARD.encode(save(doc))))
        .map_err(|e| e.to_string())
}

#[component]
fn FileButtons(editor: Signal<Editor>, message: Signal<String>) -> Element {
    #[cfg(feature = "desktop")]
    let mut place = use_signal(|| None::<folder::Place>);

    let open_file = move |ev: FormEvent| async move {
        let Some(file) = ev.files().into_iter().next() else {
            return;
        };
        match read(&file).await {
            Ok(doc) => {
                #[cfg(feature = "desktop")]
                place.set(Some(folder::Place::of_file(file.path(), &doc)));
                editor.write().set_document(doc);
                message.set(String::new());
            }
            Err(e) => message.set(format!("Can't open {}: {e}", file.name())),
        }
    };

    #[cfg(not(feature = "desktop"))]
    let buttons = rsx! {
        button {
            onclick: move |_| {
                let result = download(editor.peek().root());
                message.set(result.map_or_else(|e| format!("Can't save: {e}"), |()| String::new()));
            },
            "Save"
        }
    };

    #[cfg(feature = "desktop")]
    let buttons = {
        let open_folder = move |_| async move {
            let Some(dir) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            match folder::open(dir.path()) {
                Ok(doc) => {
                    editor.write().set_document(doc);
                    place.set(Some(folder::Place::Folder(dir.path().to_owned())));
                    message.set(String::new());
                }
                Err(e) => message.set(format!("Can't open {}: {e}", dir.path().display())),
            }
        };
        let save = move |elsewhere: bool| async move {
            let current = place.peek().clone().filter(|_| !elsewhere);
            let saved = match &current {
                Some(place) => folder::save(editor.peek().root(), place),
                None => Ok(false),
            };
            let result = match saved {
                Ok(true) => Ok(()),
                Ok(false) => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("Choose an empty folder");
                    let Some(dir) = dialog.pick_folder().await else {
                        return;
                    };
                    folder::save_new(editor.peek().root(), dir.path())
                        .map(|new| place.set(Some(new)))
                }
                Err(e) => Err(e),
            };
            message.set(match (result, &*place.peek()) {
                (Ok(()), Some(place)) => format!("Saved to {}", place.path().display()),
                (Ok(()), None) => String::new(),
                (Err(e), _) => format!("Can't save: {e}"),
            });
        };
        rsx! {
            button { onclick: open_folder, "Open folder…" }
            button { onclick: move |_| save(false), "Save" }
            button { onclick: move |_| save(true), "Save as…" }
        }
    };

    rsx! {
        label { class: "file",
            "Open file…"
            input { r#type: "file", onchange: open_file }
        }
        {buttons}
    }
}

#[component]
fn App() -> Element {
    let mut editor = use_signal(sample);
    let mut message = use_signal(String::new);
    let revision = use_memo(move || editor.read().revision());
    let exported = use_memo(move || {
        revision();
        export(editor.peek().root(), &ExportCtx::new(LANGUAGE))
            .map(|e| e.text)
            .map_err(|e| e.to_string())
    });
    let contents = use_memo(move || {
        revision();
        let Some(files) = archive_files(editor.peek().root()) else {
            return "Plain text: there are no snips to store.".to_owned();
        };
        files
            .iter()
            .map(|(name, bytes)| format!("{:>7}  {name}\n", bytes.len()))
            .collect()
    });
    rsx! {
        style { {include_str!("../demo.css")} }
        main {
            // Clicking a button shouldn't take focus from the editor.
            div { class: "toolbar", onmousedown: |ev| ev.prevent_default(),
                FileButtons { editor, message }
                button {
                    onclick: move |_| {
                        if let Err(e) = editor.write().insert_box() {
                            error!("can't insert box: {e}");
                        }
                    },
                    "Insert box"
                }
                label { class: "file",
                    "Insert image…"
                    input {
                        r#type: "file",
                        // The desktop's own list for image/* leaves out the last two.
                        accept: "image/*,.svg,.avif",
                        onchange: move |ev| async move {
                            let Some(file) = ev.files().into_iter().next() else {
                                return;
                            };
                            let name = file.name();
                            if let Err(e) = insert_image_file(editor, file).await {
                                message.set(format!("Can't insert {name}: {e}"));
                            }
                        },
                    }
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
                span { role: "status", "{message}" }
            }
            div { class: "editor",
                EditorView { editor, language: LANGUAGE }
            }
            div { class: "panes",
                section {
                    h2 { "Exported Racket" }
                    pre { class: if exported.read().is_err() { "error" },
                        match &*exported.read() {
                            Ok(text) | Err(text) => rsx! { "{text}" },
                        }
                    }
                }
                section {
                    h2 { "Contents of the saved file" }
                    pre { "{contents}" }
                }
            }
        }
    }
}

fn main() {
    dioxus::launch(App);
}
