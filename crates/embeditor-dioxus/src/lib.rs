//! An editor component for [`embeditor_core`] documents, for the web and for
//! desktop apps.
//!
//! On the desktop this code runs outside the page, and can neither read
//! layout nor answer the page's events in time. So the work is split:
//!
//! - `page.js` runs in the page. It takes input through one hidden textarea,
//!   turns it into [`command`]s, and draws the caret and selection.
//! - Everything else is here: commands change the [`Editor`], and Dioxus
//!   redraws the lines that changed.
//!
//! The selection reaches the page as attributes of `.em-content`, in the same
//! update as the lines it refers to, so the page never sees one without the
//! other.

mod command;
pub mod files;
#[cfg(feature = "desktop")]
mod folder;
mod fonts;
mod image;
mod view;

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;
use embeditor_core::syntax::Colorer;
use embeditor_core::{Document, Editor, ExportCtx, Pos};

pub use embeditor_core as core;
pub use image::insert_image_file;
pub use view::CodeText;

/// Styles for the component. [`EditorView`] includes them itself, and the fonts.
pub const STYLE: &str = include_str!("style.css");

const PAGE_JS: &str = include_str!("page.js");

/// Finds what another program put on the clipboard, if the page can't see it or
/// it needs converting.
pub type PasteSource = Callback<(), Pin<Box<dyn Future<Output = Option<Document>>>>>;

/// See [`change_text_size`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSize {
    Larger,
    Smaller,
    /// The size it was at first.
    Normal,
}

/// Change the size of the text in every editor on the page. On the desktop,
/// the editor also does this for Ctrl+plus, Ctrl+minus, and Ctrl+0, which in a
/// browser zoom the page.
pub fn change_text_size(change: TextSize) {
    let change = match change {
        TextSize::Larger => "larger",
        TextSize::Smaller => "smaller",
        TextSize::Normal => "normal",
    };
    document::eval(&format!(
        "window.dispatchEvent(new CustomEvent('embeditor-text-size', {{ detail: '{change}' }}));"
    ));
}

/// A position as `page.js` reads it.
fn line_col(ed: &Editor, pos: &Pos) -> String {
    let text = ed.current().text();
    let line = text.char_to_line(pos.at);
    format!("{line}:{}", pos.at - text.line_to_char(line))
}

#[component]
pub fn EditorView(
    /// Read it to follow changes, write to it to run commands.
    editor: Signal<Editor>,
    /// The language decides how embeds are copied as plain text.
    language: String,
    /// Finds the tokens, to color them. Without one, text has no colors.
    #[props(default)]
    colorer: Option<Colorer>,
    /// Accessible name.
    #[props(default = "Code editor".into())]
    label: String,
    /// Asked first when pasting text that wasn't copied from an editor. If it
    /// has nothing, the text is pasted.
    #[props(default)]
    paste_from: Option<PasteSource>,
    /// Called for Enter, instead of starting a new line, which Shift+Enter still
    /// does. Everything typed before it is in the editor by then.
    #[props(default)]
    on_enter: Option<Callback<()>>,
) -> Element {
    let id = use_hook(|| {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        format!("embeditor-{}", NEXT.fetch_add(1, Ordering::Relaxed))
    });
    let ack = use_signal(|| 0);
    let images = use_context_provider(image::Images::default);
    use_context_provider(|| colorer);

    let mut page = use_signal(|| None::<document::Eval>);
    let target = id.clone();
    use_effect(move || {
        let eval = document::eval(PAGE_JS);
        if let Err(e) = eval.send(&target) {
            error!("can't start the editor: {e}");
        }
        images.connect(eval);
        page.set(Some(eval));
        let ctx = ExportCtx::new(language.clone());
        spawn(command::follow(
            eval, editor, ack, ctx, paste_from, on_enter,
        ));
    });
    use_drop(move || {
        if let Some(page) = *page.peek() {
            // An empty message makes the script finish.
            let _ = page.send(());
        }
    });

    let ed = editor.read();
    let sel = ed.selection();
    rsx! {
        div { id, class: "em-scroll",
            style { "{*fonts::FONT_FACES}" }
            style { "{STYLE}" }
            div {
                class: "em-content",
                "data-path": view::path_key(&sel.path),
                "data-anchor": line_col(&ed, &sel.anchor_pos()),
                "data-head": line_col(&ed, &sel.head_pos()),
                "data-ack": ack(),
                view::DocView { editor, path: vec![] }
                // Filled in by page.js.
                div { class: "em-overlay" }
                textarea {
                    class: "em-input",
                    aria_label: label,
                    autocapitalize: "off",
                    autocomplete: "off",
                    spellcheck: false,
                    rows: 1,
                }
            }
        }
    }
}
