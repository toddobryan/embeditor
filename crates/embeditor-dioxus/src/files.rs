//! Opening and saving, and asking first when that would lose changes.
//!
//! An app calls [`use_files`], and shows [`FileButtons`] and [`UnsavedDialog`].
//! In a browser, saving is a download. With the feature `desktop`, a document
//! with snips goes in a folder, and any other in a text file.

use dioxus::html::FileData;
use dioxus::prelude::*;
use embeditor_core::{Document, Editor, EmbedRegistry, ZIP_EXTENSION, archive_files, load};

#[cfg(feature = "desktop")]
use crate::folder::{self, Place};

/// What's different in each app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileSettings {
    /// The app's name, for the window's title.
    pub app: &'static str,
    /// Of a file that's only text, without the `.`.
    pub extension: &'static str,
    /// The text that a new document starts with.
    pub template: &'static str,
}

/// The open document's connection to its file. Get one from [`use_files`].
#[derive(Clone, Copy, PartialEq)]
pub struct Files {
    settings: FileSettings,
    editor: Signal<Editor>,
    on_open: Callback<()>,
    /// What to tell the user, usually nothing.
    message: Signal<String>,
    /// The file's name, or empty.
    name: Signal<String>,
    #[cfg(feature = "desktop")]
    place: Signal<Option<Place>>,
    /// Whether the user is choosing a file or folder in a dialog of ours.
    #[cfg(feature = "desktop")]
    choosing: Signal<bool>,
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
fn new_dialog(title: &str) -> rfd::AsyncFileDialog {
    // Without a parent, it can open behind the window.
    rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_parent(&dioxus::desktop::window().window)
}

#[cfg(feature = "desktop")]
fn file_name(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// The name for a file, given the one it had, or an empty one.
fn name_to_save(name: &str, zip: bool, extension: &str) -> String {
    let (stem, old) = match name.rsplit_once('.') {
        Some((stem, old)) => (stem, old),
        None if name.is_empty() => ("program", ZIP_EXTENSION),
        None => (name, ""),
    };
    if zip {
        format!("{stem}.{ZIP_EXTENSION}")
    } else if [ZIP_EXTENSION, "zip"].contains(&old) {
        // It's only text now, or always was.
        format!("{stem}.{extension}")
    } else {
        name.to_owned()
    }
}

/// `message` is where to tell the user things. `on_open` is called after another
/// document has replaced the one in `editor`.
pub fn use_files(
    settings: FileSettings,
    editor: Signal<Editor>,
    message: Signal<String>,
    on_open: Callback<()>,
) -> Files {
    let files = Files {
        settings,
        editor,
        on_open,
        message,
        name: use_signal(String::new),
        #[cfg(feature = "desktop")]
        place: use_signal(|| None),
        #[cfg(feature = "desktop")]
        choosing: use_signal(|| false),
        pending: use_signal(|| None),
    };
    let modified = use_memo(move || editor.read().is_modified());

    use_effect(move || {
        let name = files.name.read();
        let name = if name.is_empty() { "Untitled" } else { &name };
        let mark = if modified() { "*" } else { "" };
        document::document().set_title(format!("{mark}{name} – {}", settings.app));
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
    /// The file's name, or empty if the document has none yet.
    pub fn name(&self) -> String {
        self.name.peek().clone()
    }

    /// Saves for Ctrl+S, or Command+S on a Mac. Call it for every key pressed in
    /// the app.
    pub fn on_key(self, ev: &KeyboardEvent) {
        let modifiers = ev.modifiers();
        let is_s = matches!(ev.key(), Key::Character(c) if c.eq_ignore_ascii_case("s"));
        if !is_s || !(modifiers.ctrl() || modifiers.meta()) || modifiers.alt() {
            return;
        }
        // Or a browser would save the page.
        ev.prevent_default();
        if !ev.is_auto_repeating() {
            spawn(async move {
                self.save().await;
            });
        }
    }

    fn start_new(self) {
        self.begin(Action::Open(Opened {
            doc: Document::from_plain_text(self.settings.template),
            name: String::new(),
            #[cfg(feature = "desktop")]
            place: None,
            message: String::new(),
        }));
    }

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
                {
                    let mut editor = self.editor.write();
                    editor.set_document(opened.doc);
                    if opened.name.is_empty() {
                        // After what every new one starts with.
                        editor.move_doc_edge(true, false);
                    }
                }
                self.name.set(opened.name);
                #[cfg(feature = "desktop")]
                self.place.set(opened.place);
                self.message.set(opened.message);
                self.on_open.call(());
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
            Err(e) => self.message.set(format!("Cannot open {name}: {e}")),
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
            let zip = archive_files(editor.root()).is_some();
            (zip, embeditor_core::save(editor.root()))
        };
        let name = name_to_save(&self.name.peek(), zip, self.settings.extension);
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
            self.message.set(format!("Cannot save: {e}"));
            return false;
        }
        self.editor.write().mark_saved();
        self.name.set(name);
        self.message.set(String::new());
        true
    }

    /// What the user chooses in a dialog, or `None` if they cancel it or another
    /// one is still open.
    #[cfg(feature = "desktop")]
    async fn choose(
        mut self,
        dialog: impl Future<Output = Option<rfd::FileHandle>>,
    ) -> Option<rfd::FileHandle> {
        if self.choosing.replace(true) {
            return None;
        }
        let chosen = dialog.await;
        self.choosing.set(false);
        chosen
    }

    #[cfg(feature = "desktop")]
    async fn open_folder(mut self) {
        let dialog = new_dialog("Open folder").pick_folder();
        let Some(dir) = self.choose(dialog).await else {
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
                self.message.set(format!("Cannot open {dir}: {e}"));
            }
        }
    }

    /// Save to `place`, or ask for another if there is none or it can't hold
    /// the document.
    #[cfg(feature = "desktop")]
    async fn save_to(mut self, place: Option<Place>) -> bool {
        let saved = match &place {
            Some(place) => folder::save(self.editor.peek().root(), place),
            None => Ok(false),
        };
        let result = match (saved, place) {
            (Ok(true), Some(place)) => Ok(place),
            (Ok(_), _) if archive_files(self.editor.peek().root()).is_some() => {
                let dialog = new_dialog("Choose an empty folder").pick_folder();
                let Some(dir) = self.choose(dialog).await else {
                    return false;
                };
                folder::save_new(self.editor.peek().root(), dir.path())
            }
            (Ok(_), _) => {
                let extension = self.settings.extension;
                let name = name_to_save(&self.name.peek(), false, extension);
                let dialog = new_dialog("Save as").set_file_name(name).save_file();
                let Some(file) = self.choose(dialog).await else {
                    return false;
                };
                let path = file.path().to_owned();
                folder::save_new_file(self.editor.peek().root(), path, extension)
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
                self.message.set(format!("Cannot save: {e}"));
                false
            }
        }
    }
}

/// A button for choosing a file. [`FileButtons`] has its styles, and the app
/// can style `.em-file` like its other buttons.
#[component]
pub fn FilePicker(
    label: String,
    #[props(default)] accept: String,
    #[props(default)] disabled: bool,
    onpick: EventHandler<FileData>,
) -> Element {
    // Browsers don't report choosing the same file twice in a row, so use a
    // new input each time.
    let mut uses = use_signal(|| 0);
    rsx! {
        label { class: "em-file",
            "{label}"
            for n in [uses()] {
                input {
                    key: "{n}",
                    r#type: "file",
                    accept: "{accept}",
                    disabled,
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
    // A document mustn't be replaced while the user chooses where to save it.
    #[cfg(feature = "desktop")]
    let disabled = (files.choosing)();
    #[cfg(not(feature = "desktop"))]
    let disabled = false;
    #[cfg(feature = "desktop")]
    let (open_folder, save_as) = (
        rsx! {
            button { disabled, onclick: move |_| files.open_folder(), "Open folder…" }
        },
        rsx! {
            button {
                disabled,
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
        style { {include_str!("files.css")} }
        button { disabled, onclick: move |_| files.start_new(), "New" }
        FilePicker { label: "Open file…", disabled, onpick: move |file| files.open_file(file) }
        {open_folder}
        button {
            disabled,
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
            class: "em-unsaved",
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
            p { "Otherwise, they will be lost." }
            div {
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
                    "Discard"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_what_is_saved() {
        for (name, zip, expected) in [
            ("", false, "program.rkt"),
            ("", true, "program.mbdz"),
            ("area.rkt", false, "area.rkt"),
            ("area.rkt", true, "area.mbdz"),
            ("area.mbdz", false, "area.rkt"),
            ("my.area.zip", false, "my.area.rkt"),
            ("notes.txt", false, "notes.txt"),
            ("area", false, "area"),
        ] {
            assert_eq!(name_to_save(name, zip, "rkt"), expected, "{name} {zip}");
        }
    }
}
