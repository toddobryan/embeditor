//! Image files: inserting them, and getting them to the page.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use dioxus::html::FileData;
use dioxus::prelude::*;
use embeditor_core::Editor;
use embeditor_core::builtin::Image;

use crate::command::Reply;

const MAX_SIDE: f64 = 320.0;

/// The images on display. Each is sent to the page once, however often the
/// lines showing it are redrawn.
#[derive(Clone, Default)]
pub struct Images(Rc<RefCell<Table>>);

#[derive(Default)]
struct Table {
    /// By the address of their bytes, which stays unique because the table
    /// holds on to them.
    sent: HashMap<*const u8, (usize, Image)>,
    page: Option<document::Eval>,
}

impl Images {
    /// What to put in an `img` element's `data-image`.
    pub fn key(&self, img: &Image) -> usize {
        let mut table = self.0.borrow_mut();
        let next = table.sent.len();
        let address = Arc::as_ptr(&img.bytes).cast();
        if let Some((key, _)) = table.sent.get(&address) {
            return *key;
        }
        if let Some(page) = &table.page {
            send(page, next, img);
        }
        table.sent.insert(address, (next, img.clone()));
        next
    }

    /// The page is ready for images.
    pub fn connect(&self, page: document::Eval) {
        let mut table = self.0.borrow_mut();
        for (key, img) in table.sent.values() {
            send(&page, *key, img);
        }
        table.page = Some(page);
    }
}

fn send(page: &document::Eval, key: usize, img: &Image) {
    let reply = Reply::Image {
        key,
        mime: &img.mime,
        data: BASE64_STANDARD.encode(&img.bytes),
    };
    if let Err(e) = page.send(reply) {
        error!("can't show an image: {e}");
    }
}

/// Insert an image file the user chose at the selection, named after itself.
/// The error is a message for the user.
pub async fn insert_image_file(editor: Signal<Editor>, file: FileData) -> Result<(), String> {
    let bytes = file.read_bytes().await.map_err(|e| e.to_string())?;
    let name = file.name();
    // Desktop systems may not say what type a file is.
    let mime = file
        .content_type()
        .filter(|mime| mime.starts_with("image/"))
        .or_else(|| mime_of(&name).map(str::to_owned))
        .ok_or("it isn't an image")?;
    insert_image(editor, &name, &mime, bytes.to_vec()).await
}

fn mime_of(file_name: &str) -> Option<&'static str> {
    let (_, extension) = file_name.rsplit_once('.')?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

pub async fn insert_image(
    mut editor: Signal<Editor>,
    file_name: &str,
    mime: &str,
    bytes: Vec<u8>,
) -> Result<(), String> {
    // Only the page can tell whether it can show the image, and its size.
    let measure = document::eval(
        "const img = new Image();
        img.src = await dioxus.recv();
        await img.decode();
        return [img.naturalWidth, img.naturalHeight];",
    );
    let url = format!("data:{mime};base64,{}", BASE64_STANDARD.encode(&bytes));
    measure.send(url).map_err(|e| e.to_string())?;
    let (w, h) = measure
        .join::<(f64, f64)>()
        .await
        .map_err(|_| "it can't be shown as an image")?;

    // An SVG without a size of its own reports 0.
    let side = |n: f64| if n == 0.0 { 100.0 } else { n };
    let (w, h) = (side(w), side(h));
    let scale = (MAX_SIDE / w.max(h)).min(1.0);
    let image = Image {
        mime: mime.to_owned(),
        bytes: bytes.into(),
        width: (w * scale).round().max(1.0) as u32,
        height: (h * scale).round().max(1.0) as u32,
        extra: Default::default(),
    };
    let name = match file_name.rsplit_once('.').map_or(file_name, |(n, _)| n) {
        "image" => "", // what browsers call a pasted image that isn't a file
        name => name,
    };
    editor
        .write()
        .insert_named_embed(name, Box::new(image))
        .map(|_| ())
        .map_err(|e| e.to_string())
}
