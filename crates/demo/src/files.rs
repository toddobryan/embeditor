//! Opening and saving, and asking first when that would lose changes.

use dioxus::html::FileData;
use dioxus::prelude::*;
#[cfg(not(feature = "desktop"))]
use embeditor_core::ZIP_EXTENSION;
use embeditor_core::{Document, Editor, EmbedRegistry, load};

#[cfg(feature = "desktop")]
use crate::folder::{self, Place};

/// The open document's connection to its file. Get one from [`use_files`].
#[derive(Clone, Copy, PartialEq)]
pub struct Files {
    editor: Signal<Editor>,
    /// What to tell the user, usually nothing.
    message: Signal<String>,
    /// The file's name, or empty.
    name: Signal<String>,
    #[cfg(feature = "desktop")]
    place: Signal<Option<Place>>,
    /// What we'll do once the user has decided about unsaved changes.
    pending: Signal<Option<Action>>,
}

/// Something that discards the open document.
enum Action {
    Open(Opened),
    #[cfg(feature = "desktop")]
    Close,
}

struct Opened {
    doc: Document,
    name: String,
    /// Where to save it, unless the user should choose.
    #[cfg(feature = "desktop")]
    place: Option<Place>,
    message: String,
}

/// Read a file of any kind we know. If it's from DrRacket, also returns what
/// to say about that.
fn read(bytes: &[u8]) -> Result<(Document, Option<String>), String> {
    if !embeditor_wxme::is_wxme(bytes) {
        let doc = load(bytes, &EmbedRegistry::with_builtins()).map_err(|e| e.to_string())?;
        return Ok((doc, None));
    }
    let converted = embeditor_wxme::convert(bytes).map_err(|e| e.to_string())?;
    let mut message = "Converted from DrRacket. Saving makes a new copy.".to_owned();
    for note in converted.notes {
        message += &format!(" Note: {note}.");
    }
    Ok((converted.document, Some(message)))
}

#[cfg(feature = "desktop")]
fn file_name(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

pub fn use_files(editor: Signal<Editor>, message: Signal<String>) -> Files {
    let files = Files {
        editor,
        message,
        name: use_signal(String::new),
        #[cfg(feature = "desktop")]
        place: use_signal(|| None),
        pending: use_signal(|| None),
    };
    let modified = use_memo(move || editor.read().is_modified());

    use_effect(move || {
        let name = files.name.read();
        let name = if name.is_empty() { "Untitled" } else { &name };
        let mark = if modified() { "*" } else { "" };
        document::document().set_title(format!("{mark}{name} – embeditor"));
    });

    // A browser asks in its own words before leaving the page.
    #[cfg(not(feature = "desktop"))]
    use_effect(move || {
        document::eval(if modified() {
            "window.onbeforeunload = (ev) => { ev.preventDefault(); return true; };"
        } else {
            "window.onbeforeunload = null;"
        });
    });

    // This runs just before Dioxus acts on the request. It can't be refused,
    // but the window can be hidden instead of closed, and then shown again.
    #[cfg(feature = "desktop")]
    {
        use dioxus::desktop::tao::event::{Event, WindowEvent};
        use dioxus::desktop::{WindowCloseBehaviour, use_wry_event_handler, window};
        let mut pending = files.pending;
        use_wry_event_handler(move |event, _| {
            if let Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } = event
                && editor.peek().is_modified()
            {
                window().set_close_behavior(WindowCloseBehaviour::WindowHides);
                pending.set(Some(Action::Close));
                spawn(async { window().set_visible(true) });
            }
        });
    }

    files
}

impl Files {
    fn begin(mut self, action: Action) {
        if self.editor.peek().is_modified() {
            self.pending.set(Some(action));
        } else {
            self.finish(action);
        }
    }

    fn finish(mut self, action: Action) {
        match action {
            Action::Open(opened) => {
                self.editor.write().set_document(opened.doc);
                self.name.set(opened.name);
                #[cfg(feature = "desktop")]
                self.place.set(opened.place);
                self.message.set(opened.message);
            }
            #[cfg(feature = "desktop")]
            Action::Close => {
                use dioxus::desktop::{WindowCloseBehaviour, window};
                window().set_close_behavior(WindowCloseBehaviour::WindowCloses);
                window().close();
            }
        }
    }

    async fn open_file(mut self, file: FileData) {
        let name = file.name();
        let doc = match file.read_bytes().await {
            Ok(bytes) => read(&bytes),
            Err(e) => Err(e.to_string()),
        };
        match doc {
            Ok((doc, message)) => self.begin(Action::Open(Opened {
                // Never save over a file from DrRacket.
                #[cfg(feature = "desktop")]
                place: match message {
                    None => Some(Place::of_file(file.path(), &doc)),
                    Some(_) => None,
                },
                doc,
                name,
                message: message.unwrap_or_default(),
            })),
            Err(e) => self.message.set(format!("Can't open {name}: {e}")),
        }
    }

    /// Returns whether the document was saved.
    async fn save(self) -> bool {
        #[cfg(feature = "desktop")]
        {
            // Not in one line: `place` would stay borrowed during the save,
            // which sets it.
            let place = self.place.peek().clone();
            self.save_to(place).await
        }
        #[cfg(not(feature = "desktop"))]
        return self.download();
    }

    /// Offer the document to the user as a download. We can't tell whether
    /// they keep it.
    #[cfg(not(feature = "desktop"))]
    fn download(mut self) -> bool {
        use base64::prelude::*;
        let (zip, bytes) = {
            let editor = self.editor.peek();
            let zip = embeditor_core::archive_files(editor.root()).is_some();
            (zip, embeditor_core::save(editor.root()))
        };
        let name = self.name.peek().clone();
        let (stem, extension) = match name.rsplit_once('.') {
            Some((stem, extension)) => (stem, extension),
            None if name.is_empty() => ("program", ZIP_EXTENSION),
            None => (&*name, ""),
        };
        let name = if zip {
            format!("{stem}.{ZIP_EXTENSION}")
        } else if [ZIP_EXTENSION, "zip"].contains(&extension) {
            // It's only text now.
            format!("{stem}.rkt")
        } else {
            name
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
        if let Err(e) = page.send((&name, BASE64_STANDARD.encode(bytes))) {
            self.message.set(format!("Can't save: {e}"));
            return false;
        }
        self.editor.write().mark_saved();
        self.name.set(name);
        self.message.set(String::new());
        true
    }

    #[cfg(feature = "desktop")]
    async fn open_folder(mut self) {
        let Some(dir) = rfd::AsyncFileDialog::new().pick_folder().await else {
            return;
        };
        match folder::open(dir.path()) {
            Ok((doc, dir)) => self.begin(Action::Open(Opened {
                doc,
                name: file_name(dir),
                place: Some(Place::Folder(dir.to_owned())),
                message: String::new(),
            })),
            Err(e) => {
                let dir = dir.path().display();
                self.message.set(format!("Can't open {dir}: {e}"));
            }
        }
    }

    /// Save to `place`, or ask for a folder if there is none or it can't hold
    /// the document.
    #[cfg(feature = "desktop")]
    async fn save_to(mut self, place: Option<Place>) -> bool {
        let saved = match &place {
            Some(place) => folder::save(self.editor.peek().root(), place),
            None => Ok(false),
        };
        let result = match (saved, place) {
            (Ok(true), Some(place)) => Ok(place),
            (Ok(_), _) => {
                let dialog = rfd::AsyncFileDialog::new().set_title("Choose an empty folder");
                let Some(dir) = dialog.pick_folder().await else {
                    return false;
                };
                folder::save_new(self.editor.peek().root(), dir.path())
            }
            (Err(e), _) => Err(e),
        };
        match result {
            Ok(place) => {
                self.editor.write().mark_saved();
                let path = place.path();
                self.message.set(format!("Saved to {}", path.display()));
                self.name.set(file_name(path));
                self.place.set(Some(place));
                true
            }
            Err(e) => {
                self.message.set(format!("Can't save: {e}"));
                false
            }
        }
    }
}

/// A button for choosing a file.
#[component]
pub fn FilePicker(
    label: String,
    #[props(default)] accept: String,
    onpick: EventHandler<FileData>,
) -> Element {
    // Browsers don't report choosing the same file twice in a row, so use a
    // new input each time.
    let mut uses = use_signal(|| 0);
    rsx! {
        label { class: "file",
            "{label}"
            for n in [uses()] {
                input {
                    key: "{n}",
                    r#type: "file",
                    accept: "{accept}",
                    onchange: move |ev| {
                        if let Some(file) = ev.files().into_iter().next() {
                            uses += 1;
                            onpick(file);
                        }
                    },
                }
            }
        }
    }
}

#[component]
pub fn FileButtons(files: Files) -> Element {
    #[cfg(feature = "desktop")]
    let (open_folder, save_as) = (
        rsx! {
            button { onclick: move |_| files.open_folder(), "Open folder…" }
        },
        rsx! {
            button {
                onclick: move |_| async move {
                    files.save_to(None).await;
                },
                "Save as…"
            }
        },
    );
    #[cfg(not(feature = "desktop"))]
    let (open_folder, save_as) = (rsx! {}, rsx! {});

    rsx! {
        FilePicker { label: "Open file…", onpick: move |file| files.open_file(file) }
        {open_folder}
        button {
            onclick: move |_| async move {
                files.save().await;
            },
            "Save"
        }
        {save_as}
    }
}

/// Asks what to do about unsaved changes, when there's something pending.
#[component]
pub fn UnsavedDialog(files: Files) -> Element {
    let mut pending = files.pending;
    if pending.read().is_none() {
        return rsx! {};
    }
    // Takes what was pending, which closes the dialog.
    let mut close = move || {
        // Nothing outside the dialog can have the focus until it's closed.
        document::eval(
            "document.getElementById('unsaved')?.close();
            document.querySelector('.em-input')?.focus();",
        );
        pending.take()
    };
    rsx! {
        dialog {
            id: "unsaved",
            aria_labelledby: "unsaved-question",
            onmounted: |_| {
                document::eval("document.getElementById('unsaved').showModal();");
            },
            onkeydown: move |ev| {
                if ev.key() == Key::Escape {
                    ev.prevent_default();
                    close();
                }
            },
            p { id: "unsaved-question", "Save your changes first?" }
            p { "If you don't, they'll be lost." }
            div { class: "toolbar",
                button {
                    autofocus: true,
                    onclick: move |_| async move {
                        let action = close();
                        if files.save().await && let Some(action) = action {
                            files.finish(action);
                        }
                    },
                    "Save"
                }
                button {
                    onclick: move |_| {
                        if let Some(action) = close() {
                            files.finish(action);
                        }
                    },
                    "Don't save"
                }
                button {
                    onclick: move |_| {
                        close();
                    },
                    "Cancel"
                }
            }
        }
    }
}
