//! Demo of the editor, in a browser or a desktop window, with live
//! views of the exported source and the saved file. The desktop version opens
//! and saves folders; the web version, zips.

#[cfg(all(feature = "desktop", target_os = "linux"))]
mod clipboard;
mod colors;

use dioxus::html::FileData;
use dioxus::prelude::*;
use embeditor_core::builtin::Image;
use embeditor_core::syntax::Colorer;
use embeditor_core::{
    Document, Editor, EmbedRegistry, ExportCtx, Pos, archive_files, export, load, save,
};
use embeditor_dioxus::files::{FileButtons, FilePicker, FileSettings, UnsavedDialog, use_files};
use embeditor_dioxus::{EditorView, PasteSource, TextSize, change_text_size, insert_image_file};

/// A new document is empty.
const SETTINGS: FileSettings = FileSettings {
    app: "embeditor",
    extension: "rkt",
    template: "",
};

const LANGUAGE: &str = "racket";

fn sample() -> Editor {
    let image = || {
        Box::new(Image {
            mime: "image/svg+xml".into(),
            bytes: include_bytes!("../cat.svg").as_slice().into(),
            width: 64,
            height: 64,
            // Made by the editor when inserting the SVG.
            extra: [(
                Image::PNG_COPY.to_owned(),
                include_bytes!("../cat.png").to_vec(),
            )]
            .into(),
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
        ed.paste_plain(" cat)\n\n");
        ed.paste_plain(
            "(define (grade score)\n  (cond [(>= score 90) \"A\"]\n        \
             [(and (>= score 80) (< score 90)) \"B\"] ; brackets (here don't count\n        \
             [else (string-append \"C\" (if (< score 70) \"-\" \"\"))]))\n\n(define passing? (if (>= 1/2 0.5) #true #false))\n",
        );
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
    let mut message = use_signal(String::new);
    let files = use_files(SETTINGS, editor, message, use_callback(|()| {}));
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    let paste_from: Option<PasteSource> = Some(use_callback(move |()| {
        Box::pin(clipboard::from_drracket(message)) as _
    }));
    #[cfg(not(all(feature = "desktop", target_os = "linux")))]
    let paste_from: Option<PasteSource> = None;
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
            onkeydown: move |ev| files.on_key(&ev),
            // Clicking a button shouldn't take focus from the editor.
            div { class: "toolbar", onmousedown: |ev| ev.prevent_default(),
                FileButtons { files }
                button {
                    onclick: move |_| {
                        if let Err(e) = editor.write().insert_box() {
                            error!("can't insert box: {e}");
                        }
                    },
                    "Insert box"
                }
                FilePicker {
                    label: "Insert image…",
                    // The desktop's own list for image/* leaves out the last two.
                    accept: "image/*,.svg,.avif",
                    onpick: move |file: FileData| async move {
                        let name = file.name();
                        if let Err(e) = insert_image_file(editor, file).await {
                            message.set(format!("Can't insert {name}: {e}"));
                        }
                    },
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
                TextSizeButton { change: TextSize::Smaller, label: "Smaller text", sign: "M7 10h6" }
                TextSizeButton { change: TextSize::Larger, label: "Larger text", sign: "M7 10h6M10 7v6" }
                span { role: "status", "{message}" }
            }
            div { class: "editor",
                EditorView {
                    editor,
                    language: LANGUAGE,
                    colorer: Colorer(colors::tokens),
                    paste_from,
                }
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
            UnsavedDialog { files }
        }
    }
}

/// A button with a magnifying glass. `sign` is the path drawn in it.
#[component]
fn TextSizeButton(change: TextSize, label: String, sign: String) -> Element {
    rsx! {
        button {
            class: "icon",
            title: "{label}",
            aria_label: "{label}",
            onclick: move |_| change_text_size(change),
            svg {
                view_box: "0 0 24 24",
                width: "20",
                height: "20",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "2",
                stroke_linecap: "round",
                path { d: "M15.5 15.5L21 21" }
                circle { cx: "10", cy: "10", r: "7" }
                path { d: sign }
            }
        }
    }
}

#[cfg(not(feature = "desktop"))]
fn main() {
    dioxus::launch(App);
}

#[cfg(feature = "desktop")]
fn main() {
    use dioxus::desktop::{Config, LogicalSize, WindowBuilder};
    // Wide enough for the toolbar.
    let window = WindowBuilder::new()
        .with_title("embeditor")
        .with_inner_size(LogicalSize::new(920.0, 700.0));
    let mut config = Config::new().with_window(window);
    // Dioxus's default menus don't suit us, but on a Mac the keyboard
    // shortcuts for the clipboard depend on them.
    if !cfg!(target_os = "macos") {
        config = config.with_menu(None);
    }
    LaunchBuilder::desktop().with_cfg(config).launch(App);
}
