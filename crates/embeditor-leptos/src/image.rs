//! Image files: inserting them, and giving the browser URLs to show them.

use std::collections::HashMap;
use std::sync::Arc;

use embeditor_core::builtin::Image;
use leptos::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, BlobPropertyBag, File, HtmlImageElement, Url};

use crate::EditorSignal;

const MAX_SIDE: f64 = 320.0;

type UrlTable = HashMap<*const u8, (Arc<[u8]>, String)>;

/// Object URLs for the images on display, one per distinct image, so that
/// redrawing a line doesn't make its images load again.
#[derive(Clone, Copy)]
pub struct ImageUrls(StoredValue<UrlTable, LocalStorage>);

impl Default for ImageUrls {
    fn default() -> Self {
        Self(StoredValue::new_local(HashMap::new()))
    }
}

impl ImageUrls {
    /// Empty (a broken image) if the browser refuses to make a URL.
    pub fn url(self, img: &Image) -> String {
        // The table holds on to the bytes, so their address stays unique.
        let key = img.bytes.as_ptr();
        if let Some(url) = self.0.with_value(|m| m.get(&key).map(|e| e.1.clone())) {
            return url;
        }
        let url = object_url(&img.bytes, &img.mime).unwrap_or_default();
        self.0.update_value(|m| {
            m.insert(key, (img.bytes.clone(), url.clone()));
        });
        url
    }

    pub fn revoke_all(self) {
        let _ = self.0.try_update_value(|m| {
            for (_, (_, url)) in m.drain() {
                let _ = Url::revoke_object_url(&url);
            }
        });
    }
}

fn object_url(bytes: &[u8], mime: &str) -> Option<String> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
    Url::create_object_url_with_blob(&blob).ok()
}

/// The contents of a file the user chose.
pub async fn read_file(file: &File) -> Option<Vec<u8>> {
    let buffer = JsFuture::from(file.array_buffer()).await.ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Read an image and insert it at the selection, named after its file. Files that aren't images
/// the browser can show are ignored.
pub fn insert_image_file(editor: EditorSignal, file: File) {
    if !file.type_().starts_with("image/") {
        return;
    }
    leptos::task::spawn_local(async move {
        let Some(image) = load_image(&file).await else {
            leptos::logging::warn!("{} can't be shown as an image", file.name());
            return;
        };
        if editor.is_disposed() {
            return;
        }
        let file_name = file.name();
        let name = match file_name.rsplit_once('.').map_or(&*file_name, |(n, _)| n) {
            "image" => "", // what browsers call a pasted image that isn't a file
            name => name,
        };
        editor.update(|ed| {
            if let Err(e) = ed.insert_named_embed(name, Box::new(image)) {
                leptos::logging::error!("can't insert image: {e}");
            }
        });
    });
}

async fn load_image(file: &File) -> Option<Image> {
    let bytes = read_file(file).await?;
    let url = object_url(&bytes, &file.type_())?;
    let el = HtmlImageElement::new().ok()?;
    el.set_src(&url);
    let decoded = JsFuture::from(el.decode()).await;
    let _ = Url::revoke_object_url(&url);
    decoded.ok()?;

    // An SVG without a size of its own reports 0.
    let side = |n: u32| if n == 0 { 100.0 } else { f64::from(n) };
    let (w, h) = (side(el.natural_width()), side(el.natural_height()));
    let scale = (MAX_SIDE / w.max(h)).min(1.0);
    Some(Image {
        mime: file.type_(),
        bytes: bytes.into(),
        width: (w * scale).round().max(1.0) as u32,
        height: (h * scale).round().max(1.0) as u32,
    })
}
