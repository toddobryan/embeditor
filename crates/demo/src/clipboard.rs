//! Pasting from DrRacket.
//!
//! DrRacket copies text, in which each image is only a dot, and also its own
//! format for files, with everything in it. A page isn't allowed to see the
//! latter, so we ask the system for it. So far this is only written for Linux.

use dioxus::prelude::*;
use embeditor_core::Document;
use futures_channel::oneshot;
use gtk::gdk::{Atom, SELECTION_CLIPBOARD};

/// What DrRacket copied, or `None` if that's not where the clipboard is from.
pub async fn from_drracket(mut message: Signal<String>) -> Option<Document> {
    let (sender, receiver) = oneshot::channel();
    // Not one of the functions that wait: they'd handle other events meanwhile.
    gtk::Clipboard::get(&SELECTION_CLIPBOARD).request_contents(
        &Atom::intern("WXME"),
        move |_, contents| {
            // Negative if there's nothing in this format.
            let bytes = (contents.length() > 0).then(|| contents.data());
            let _ = sender.send(bytes);
        },
    );
    let bytes = receiver.await.ok()??;
    match embeditor_wxme::convert(&bytes) {
        Ok(converted) => {
            if !converted.notes.is_empty() {
                let notes = converted.notes.join(". ");
                message.set(format!("Pasted from DrRacket. Note: {notes}."));
            }
            Some(converted.document)
        }
        Err(e) => {
            message.set(format!("Pasted only the text from DrRacket: {e}"));
            None
        }
    }
}
