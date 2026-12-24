//! An editor component for [`embeditor_core`] documents.
//!
//! The browser never edits our DOM. A hidden textarea receives keystrokes,
//! input-method text and clipboard events; they change the [`Editor`]; Leptos
//! redraws the lines that changed; and we draw the caret and selection on top.
//! There is one textarea for the whole tree, so moving between nested boxes
//! never moves browser focus.
//!
//! - [`view`]: documents, lines and embeds as elements.
//! - [`geometry`]: converting between document positions and pixels.
//! - [`image`]: turning image files into embeds.

mod geometry;
mod image;
mod view;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use embeditor_core::{EmbedRegistry, ExportCtx, Pos};
use geometry::Geometry;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

pub use embeditor_core as core;
pub use image::{insert_image_file, read_file};

/// The editor's state. Read it to follow changes, update it to run commands.
pub type EditorSignal = RwSignal<embeditor_core::Editor, LocalStorage>;

/// Styles for the component. [`EditorView`] includes them itself.
pub const STYLE: &str = include_str!("style.css");

/// Holds a base64 copy of [`embeditor_core::Clip::rich`], since clipboard
/// data here must be text.
const RICH_MIME: &str = "application/x-embeditor";

#[component]
pub fn EditorView(
    editor: EditorSignal,
    /// Target language, which decides how embeds are copied as plain text.
    #[prop(into)]
    language: String,
    /// Accessible name.
    #[prop(into, default = "Code editor".into())]
    label: String,
) -> impl IntoView {
    let urls = image::ImageUrls::default();
    provide_context(urls);
    on_cleanup(move || urls.revoke_all());

    let scroll = NodeRef::<html::Div>::new();
    let content = NodeRef::<html::Div>::new();
    let input = NodeRef::<html::Textarea>::new();

    let focused = RwSignal::new(false);
    let composing = RwSignal::new(false);
    // Caret and selection rectangles, relative to `content`.
    let caret = RwSignal::new(geometry::Rect::default());
    let selection = RwSignal::new(Vec::<geometry::Rect>::new());
    let blink = RwSignal::new(false);
    // Horizontal target for consecutive up/down moves.
    let goal_x = StoredValue::new(None::<f64>);
    // Where a mouse drag began.
    let drag = StoredValue::new_local(None::<Pos>);
    // Escape at the root lets the next Tab leave the editor.
    let release_tab = StoredValue::new(false);

    let ctx = StoredValue::new(ExportCtx::new(language));
    let geo = move || content.get_untracked().map(|el| Geometry::new(el.into()));

    // Measure after Leptos has updated the DOM, but before the paint.
    Effect::new(move |_| {
        editor.track();
        request_animation_frame(move || {
            if editor.is_disposed() {
                return;
            }
            let (Some(geo), Some(scroll)) = (geo(), scroll.get_untracked()) else {
                return;
            };
            editor.with_untracked(|ed| {
                selection.set(geo.selection_rects(ed));
                if let Some(r) = geo.caret(ed, &ed.selection().head_pos()) {
                    caret.set(r);
                    geometry::reveal(&scroll, r);
                }
            });
            blink.update(|b| *b = !*b);
        });
    });

    let edit = move |f: &dyn Fn(&mut embeditor_core::Editor)| {
        goal_x.set_value(None);
        editor.update(|ed| f(ed));
    };

    let vertical = move |down: bool, lines: usize, extend: bool| {
        let Some(geo) = geo() else { return };
        let target = editor.with_untracked(|ed| {
            let mut pos = ed.selection().head_pos();
            let x = goal_x
                .get_value()
                .or_else(|| geo.caret(ed, &pos).map(|r| r.x))?;
            goal_x.set_value(Some(x));
            for _ in 0..lines {
                pos = geo.vertical(ed, pos, x, down, extend);
            }
            Some(pos)
        });
        if let Some(pos) = target {
            editor.update(|ed| ed.move_to(pos, extend));
        }
    };

    let on_keydown = move |ev: ev::KeyboardEvent| {
        if ev.is_composing() {
            return;
        }
        let shift = ev.shift_key();
        let ctrl = ev.ctrl_key() || ev.meta_key();
        let word = ctrl || ev.alt_key();
        let leaving = release_tab.get_value();
        release_tab.set_value(false);
        let page = || {
            let h = scroll.get_untracked().map_or(0, |s| s.client_height());
            (f64::from(h) / caret.get_untracked().h.max(16.0) * 0.75) as usize
        };
        match ev.key().as_str() {
            "ArrowLeft" => edit(&|ed| ed.move_left(word, shift)),
            "ArrowRight" => edit(&|ed| ed.move_right(word, shift)),
            "ArrowUp" => vertical(false, 1, shift),
            "ArrowDown" => vertical(true, 1, shift),
            "PageUp" => vertical(false, page().max(1), shift),
            "PageDown" => vertical(true, page().max(1), shift),
            "Home" if ctrl => edit(&|ed| ed.move_doc_edge(false, shift)),
            "End" if ctrl => edit(&|ed| ed.move_doc_edge(true, shift)),
            "Home" => edit(&|ed| ed.move_home(shift)),
            "End" => edit(&|ed| ed.move_end(shift)),
            "Backspace" => edit(&|ed| ed.backspace(word)),
            "Delete" => edit(&|ed| ed.delete(word)),
            "Enter" => edit(&|ed| ed.newline()),
            "Tab" if !leaving && !shift && !ctrl => edit(&|ed| ed.tab()),
            "Escape" => {
                let mut left = false;
                goal_x.set_value(None);
                editor.update(|ed| left = ed.exit_box());
                release_tab.set_value(!left);
            }
            k if ctrl && !ev.alt_key() => match k.to_lowercase().as_str() {
                "z" if shift => edit(&|ed| ed.redo()),
                "z" => edit(&|ed| ed.undo()),
                "y" => edit(&|ed| ed.redo()),
                "a" => edit(&|ed| ed.select_all()),
                _ => return,
            },
            _ => return,
        }
        ev.prevent_default();
    };

    // Take whatever the browser put in the textarea.
    let take_input = move || {
        let Some(el) = input.get_untracked() else {
            return;
        };
        let text = el.value();
        el.set_value("");
        if !text.is_empty() {
            edit(&|ed| ed.type_text(&text));
        }
    };

    let copy = move |ev: &web_sys::ClipboardEvent| -> bool {
        let clip = editor.with_untracked(|ed| ctx.with_value(|ctx| ed.copy(ctx)));
        let (Some(clip), Some(data)) = (clip, ev.clipboard_data()) else {
            return false;
        };
        ev.prevent_default();
        data.set_data("text/plain", &clip.plain).is_ok()
            && data
                .set_data(RICH_MIME, &BASE64_STANDARD.encode(&clip.rich))
                .is_ok()
    };

    let on_paste = move |ev: web_sys::ClipboardEvent| {
        ev.prevent_default();
        let Some(data) = ev.clipboard_data() else {
            return;
        };
        let rich = data.get_data(RICH_MIME).unwrap_or_default();
        if let Ok(rich) = BASE64_STANDARD.decode(rich)
            && !rich.is_empty()
        {
            let mut ok = false;
            goal_x.set_value(None);
            editor.update(|ed| {
                ok = ed
                    .paste_rich(&rich, &EmbedRegistry::with_builtins())
                    .is_ok()
            });
            if ok {
                return;
            }
        }
        let plain = data.get_data("text/plain").unwrap_or_default();
        if !plain.is_empty() {
            edit(&|ed| ed.paste_plain(&plain));
        } else if let Some(file) = data.files().and_then(|f| f.get(0)) {
            insert_image_file(editor, file);
        }
    };

    let hit = move |ev: &web_sys::MouseEvent| {
        let (x, y) = (ev.client_x().into(), ev.client_y().into());
        editor.with_untracked(|ed| geo()?.hit(ed, x, y))
    };

    let on_mousedown = move |ev: ev::MouseEvent| {
        // Keep the browser from moving focus or starting its own selection.
        ev.prevent_default();
        if let Some(el) = input.get_untracked() {
            let options = web_sys::FocusOptions::new();
            options.set_prevent_scroll(true);
            let _ = el.focus_with_options(&options);
        }
        if ev.button() != 0 {
            return;
        }
        let Some(pos) = hit(&ev) else { return };
        drag.set_value(None);
        match ev.detail() {
            2 => edit(&|ed| ed.select_word(pos.clone())),
            3.. => edit(&|ed| ed.select_line(pos.clone())),
            _ => {
                edit(&|ed| ed.move_to(pos.clone(), ev.shift_key()));
                let anchor = editor.with_untracked(|ed| ed.selection().anchor_pos());
                drag.set_value(Some(anchor));
            }
        }
    };

    let on_pointermove = move |ev: ev::PointerEvent| {
        if ev.buttons() & 1 == 0 {
            return;
        }
        let (Some(anchor), Some(pos)) = (drag.get_value(), hit(&ev)) else {
            return;
        };
        edit(&|ed| ed.select(anchor.clone(), pos.clone()));
    };

    let box_style = |r: geometry::Rect| {
        format!(
            "left:{}px;top:{}px;width:{}px;height:{}px",
            r.x, r.y, r.w, r.h
        )
    };

    view! {
        <div class="em-scroll" class:em-focused=focused node_ref=scroll>
            <style>{STYLE}</style>
            <div
                class="em-content"
                node_ref=content
                on:pointerdown=move |ev| {
                    if let Some(el) = content.get_untracked() {
                        let _ = el.set_pointer_capture(ev.pointer_id());
                    }
                }
                on:mousedown=on_mousedown
                on:pointermove=on_pointermove
            >
                <view::DocView editor path=vec![] />
                <For each=move || selection.get().into_iter().enumerate() key=|(i, r)| (*i, r.key()) let((_, r))>
                    <div class="em-selection" style=box_style(r)></div>
                </For>
                <div
                    class="em-caret"
                    class:em-blink=blink
                    style=move || box_style(caret.get())
                ></div>
                <textarea
                    class="em-input"
                    class:em-composing=composing
                    style=move || {
                        let r = caret.get();
                        format!("left:{}px;top:{}px;height:{}px", r.x, r.y, r.h)
                    }
                    node_ref=input
                    aria-label=label
                    autocapitalize="off"
                    autocomplete="off"
                    spellcheck="false"
                    rows="1"
                    on:keydown=on_keydown
                    on:input=move |ev| {
                        let ev: web_sys::InputEvent = ev.unchecked_into();
                        if !ev.is_composing() {
                            take_input();
                        }
                    }
                    on:compositionstart=move |_| composing.set(true)
                    on:compositionend=move |_| {
                        composing.set(false);
                        take_input();
                    }
                    on:copy=move |ev| {
                        copy(&ev.unchecked_into());
                    }
                    on:cut=move |ev| {
                        if copy(&ev.unchecked_into()) {
                            edit(&|ed| ed.delete_selection());
                        }
                    }
                    on:paste=move |ev| on_paste(ev.unchecked_into())
                    on:focus=move |_| focused.set(true)
                    on:blur=move |_| focused.set(false)
                ></textarea>
            </div>
        </div>
    }
}
