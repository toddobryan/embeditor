//! The structure of a WXME file.
//!
//! It starts with a list of the classes of snips. Then comes an editor:
//! styles, which we ignore, and its snips. A run of text is a snip too. Boxes
//! are snips with an editor inside.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use embeditor_core::builtin::{Comment, Image, NestedEditor, TextBlock};
use embeditor_core::{Document, Embed, Parts, UnknownEmbed};
use serde_json::json;

use crate::datum::{Datum, Reader};
use crate::drawing::draw;
use crate::picture::{from_argb, recognize};
use crate::{Converted, Error};

const READER: &[u8] = b"#reader(lib\"read.ss\"\"wxme\")";

/// Limits on hostile files. Boxes are read recursively.
const MAX_DEPTH: usize = 100;
const MAX_BYTES: usize = 512 << 20;

/// The version, and where the contents start.
pub fn version(bytes: &[u8]) -> Result<(u32, usize), Error> {
    let start = if bytes.starts_with(READER) {
        READER.len()
    } else {
        0
    };
    let version = bytes[start..].strip_prefix(b"WXME01").and_then(|rest| {
        let digits = std::str::from_utf8(rest.get(..2)?).ok()?;
        digits.parse().ok()
    });
    Ok((version.ok_or(Error::NotWxme)?, start + 8))
}

pub fn file(bytes: &[u8]) -> Result<Converted, Error> {
    let (version, start) = version(bytes)?;
    match version {
        // These are binary.
        0..8 => return Err(Error::TooOld),
        8..=11 => {}
        _ => return Err(Error::TooNew(version)),
    }
    let mut data = Reader::new(bytes, start);
    if data.take(3)? != b" ##" {
        return Err(Error::NotWxme);
    }
    let mut file = File {
        data,
        version,
        classes: Vec::new(),
        data_classes: Vec::new(),
        style_lists: HashSet::new(),
        strings: HashMap::new(),
        budget: MAX_BYTES,
        depth: 0,
        notes: BTreeMap::new(),
    };
    for _ in 0..file.integer()? {
        let name = file.name()?;
        let version = file.integer()?;
        file.integer()?; // whether it's required
        let kind = Kind::of(&name);
        file.classes.push(Class {
            name,
            kind,
            version,
        });
    }
    for _ in 0..file.integer()? {
        let name = file.name()?;
        file.data_classes.push(name);
    }
    let document = file.editor()?;
    let notes = file.notes.into_iter().map(|(note, n)| match n {
        1 => note,
        n => format!("{note} ({n} times)"),
    });
    let notes = notes.collect();
    Ok(Converted { document, notes })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Text,
    Image,
    Drawing,
    OldDrawing,
    Box,
    Comment,
    String,
    Xml,
    Racket,
    Fraction,
    /// An expression shown as `(...)`.
    Collapsed,
    Other,
}

impl Kind {
    /// Names have varied over the years.
    fn of(name: &str) -> Self {
        match name {
            "wxtext" | "wxtab" => Self::Text,
            "wximage" => Self::Image,
            "wxmedia" => Self::Box,
            "drscheme:number" => Self::Fraction,
            "drscheme:xml-snip" => Self::Xml,
            "drscheme:scheme-snip" => Self::Racket,
            "text-box%" => Self::String,
            "drscheme:sexp-snip" => Self::Collapsed,
            _ => {
                let known = [
                    ("\"image-core.", Self::Drawing),
                    ("\"cache-image-snip.", Self::OldDrawing),
                    ("\"comment-snip.", Self::Comment),
                    ("\"number-snip.", Self::Fraction),
                    ("\"xml-snipclass.", Self::Xml),
                    ("\"scheme-snipclass.", Self::Racket),
                    ("\"text-snipclass.", Self::String),
                    ("\"collapsed-snipclass.", Self::Collapsed),
                ];
                let found = known.iter().find(|(part, _)| name.contains(part));
                found.map_or(Self::Other, |(_, kind)| *kind)
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Class {
    name: String,
    kind: Kind,
    version: i64,
}

struct File<'a> {
    data: Reader<'a>,
    version: u32,
    classes: Vec<Class>,
    data_classes: Vec<String>,
    /// Those already read, which aren't repeated.
    style_lists: HashSet<i64>,
    /// Byte strings that may be referred to again.
    strings: HashMap<i64, Arc<[u8]>>,
    /// How much more text and image data we'll accept.
    budget: usize,
    depth: usize,
    notes: BTreeMap<String, usize>,
}

impl File<'_> {
    fn note(&mut self, note: impl Into<String>) {
        *self.notes.entry(note.into()).or_default() += 1;
    }

    fn datum(&mut self) -> Result<Datum, Error> {
        self.data.clear();
        let r = self.data.read()?;
        Ok(self.data.get(r).clone())
    }

    fn real(&mut self) -> Result<f64, Error> {
        match self.datum()? {
            Datum::Number(n) => Ok(n),
            _ => Err(self.data.error("a number")),
        }
    }

    fn integer(&mut self) -> Result<i64, Error> {
        Ok(self.real()? as i64)
    }

    fn numbers(&mut self, n: usize) -> Result<(), Error> {
        for _ in 0..n {
            self.real()?;
        }
        Ok(())
    }

    fn bytes(&mut self) -> Result<Arc<[u8]>, Error> {
        let length = self.integer()?;
        let bytes = match self.raw_bytes()? {
            Some(bytes) => bytes,
            None => self.quoted_bytes()?,
        };
        if bytes.len() as i64 != length {
            return Err(self.data.error("a byte string of the length given"));
        }
        self.budget = self.budget.checked_sub(bytes.len()).ok_or(Error::TooBig)?;
        Ok(bytes)
    }

    /// Since version 10, long byte strings can be stored as they are:
    /// a parenthesis, a number to refer to them by, their length, and on the
    /// next line the bytes. Otherwise returns `None`, having read nothing.
    fn raw_bytes(&mut self) -> Result<Option<Arc<[u8]>>, Error> {
        self.data.skip_space()?;
        let start = self.data.pos();
        if self.version < 10 || !self.starts_raw() {
            self.data.rewind(start);
            return Ok(None);
        }
        self.data.rewind(start + 1);
        let id = self.integer()?;
        let length = self.integer()?;
        self.data.expect(b'\n', "a line break")?;
        let length = usize::try_from(length).map_err(|_| self.data.error("a length"))?;
        let bytes = Arc::<[u8]>::from(self.data.take(length)?);
        self.data.expect(b'\n', "a line break")?;
        self.data.expect(b')', "a closing parenthesis")?;
        self.strings.insert(id, bytes.clone());
        Ok(Some(bytes))
    }

    /// Is this a parenthesis followed by two numbers?
    fn starts_raw(&mut self) -> bool {
        let data = &mut self.data;
        if data.expect(b'(', "a parenthesis").is_err() {
            return false;
        }
        let mut number = || {
            data.skip_space()?;
            data.digits()?;
            data.take(1)
        };
        let mut is_number = || number().is_ok_and(|after| after[0].is_ascii_whitespace());
        is_number() && is_number()
    }

    /// A byte string, a list of them to be joined, the same with a number to
    /// refer to it by, or such a number.
    fn quoted_bytes(&mut self) -> Result<Arc<[u8]>, Error> {
        self.data.clear();
        let r = self.data.read()?;
        match self.data.get(r) {
            Datum::Bytes(bytes) => Ok(bytes.clone()),
            Datum::Number(id) => match self.strings.get(&(*id as i64)) {
                Some(bytes) => Ok(bytes.clone()),
                None => Err(self.data.error("a known byte string")),
            },
            Datum::List(items) => {
                let (id, items) = match items.split_first() {
                    Some((first, rest)) => match self.data.get(*first) {
                        Datum::Number(id) => (Some(*id as i64), rest),
                        _ => (None, &items[..]),
                    },
                    None => (None, &items[..]),
                };
                let mut joined = Vec::new();
                for item in items {
                    match self.data.get(*item) {
                        Datum::Bytes(bytes) => joined.extend_from_slice(bytes),
                        _ => return Err(self.data.error("byte strings")),
                    }
                }
                let joined = Arc::<[u8]>::from(joined);
                if let Some(id) = id {
                    self.strings.insert(id, joined.clone());
                }
                Ok(joined)
            }
            _ => Err(self.data.error("a byte string")),
        }
    }

    /// A byte string that ends with an extra zero.
    fn terminated(&mut self) -> Result<Vec<u8>, Error> {
        let bytes = self.bytes()?;
        match bytes.split_last() {
            Some((_, bytes)) => Ok(bytes.to_vec()),
            None => Err(self.data.error("a byte string that isn't empty")),
        }
    }

    fn name(&mut self) -> Result<String, Error> {
        Ok(String::from_utf8_lossy(&self.terminated()?).into_owned())
    }

    fn skip(&mut self, count: i64) -> Result<(), Error> {
        for _ in 0..count {
            if self.raw_bytes()?.is_none() {
                self.data.clear();
                self.data.read()?;
            }
        }
        Ok(())
    }

    fn skip_sections(&mut self) -> Result<(), Error> {
        for _ in 0..self.integer()? {
            let length = self.integer()?;
            self.skip(length)?;
        }
        Ok(())
    }

    fn editor(&mut self) -> Result<Document, Error> {
        if self.depth == MAX_DEPTH {
            return Err(Error::TooBig);
        }
        self.depth += 1;
        self.skip_sections()?;
        self.styles()?;
        for _ in 0..self.integer()? {
            self.integer()?; // a class
            let length = self.integer()?;
            self.skip(length)?;
        }
        let mut doc = Document::new();
        for _ in 0..self.integer()? {
            self.snip(&mut doc)?;
        }
        self.skip_sections()?;
        self.depth -= 1;
        Ok(doc)
    }

    fn styles(&mut self) -> Result<(), Error> {
        let id = self.integer()?;
        if !self.style_lists.insert(id) {
            return Ok(());
        }
        for _ in 1..self.integer()? {
            self.integer()?; // the style it's based on
            self.name()?;
            if self.integer()? != 0 {
                self.integer()?; // another style, joined with that one
                continue;
            }
            self.integer()?; // family
            self.name()?; // font
            // Size, weight, slant, smoothing, underlining, transparency,
            // colors, and alignment.
            self.numbers(if self.version < 11 { 28 } else { 32 })?;
        }
        Ok(())
    }

    fn class(&self, index: i64) -> Result<Class, Error> {
        let class = usize::try_from(index)
            .ok()
            .and_then(|i| self.classes.get(i));
        class.cloned().ok_or(self.data.error("a known class"))
    }

    fn snip(&mut self, doc: &mut Document) -> Result<(), Error> {
        let index = self.integer()?;
        let class = self.class(index)?;
        let mut length = 0;
        if !["wxtext", "wxtab", "wxmedia"].contains(&&*class.name) {
            length = self.integer()?;
        }
        if class.kind == Kind::Other {
            self.data.skip_space()?;
            let start = self.data.pos();
            self.skip(length)?;
            let saved = self.data.since(start).to_vec();
            self.note(format!("kept a snip we can't show: {}", class.name));
            return insert(
                doc,
                UnknownEmbed {
                    kind: "wxme".into(),
                    parts: Parts {
                        data: json!({ "class": class.name }),
                        files: [("wxme.txt".into(), saved)].into(),
                    },
                },
            );
        }
        self.integer()?; // style
        self.content(&class, doc)?;
        // Data attached to the snip, such as its position in a pasteboard.
        loop {
            let index = self.integer()?;
            if index == 0 {
                return Ok(());
            }
            let name = usize::try_from(index).ok();
            let name = name.and_then(|i| self.data_classes.get(i));
            if name.is_some_and(|name| name == "wxloc") {
                self.numbers(2)?;
            } else {
                let length = self.integer()?;
                self.skip(length)?;
            }
        }
    }

    fn content(&mut self, class: &Class, doc: &mut Document) -> Result<(), Error> {
        match class.kind {
            Kind::Text => {
                self.integer()?; // flags
                let bytes = self.bytes()?;
                let text = match class.version {
                    1 => bytes.iter().map(|b| *b as char).collect(),
                    2 => utf_32(&bytes),
                    _ => String::from_utf8_lossy(&bytes).into_owned(),
                };
                doc.insert_text(doc.len_chars(), &text);
                Ok(())
            }
            Kind::Image => self.image(class.version, doc),
            Kind::Drawing => {
                let bytes = self.bytes()?;
                self.drawing(&bytes, doc)
            }
            Kind::OldDrawing => {
                let bytes = self.terminated()?;
                match pixels(&bytes) {
                    Some(png) => self.picture(png.into(), 1.0, doc),
                    None => self.drawing(&bytes, doc),
                }
            }
            Kind::Box => {
                self.numbers(match class.version {
                    ..=1 => 14,
                    2 => 15,
                    3 => 16,
                    _ => 17,
                })?;
                let inner = self.editor()?;
                insert(doc, NestedEditor::new(inner))
            }
            Kind::Comment => {
                let inner = self.editor()?;
                insert(doc, Comment::new(inner))
            }
            Kind::String => {
                let inner = self.editor()?;
                if inner.live_embed_ids().is_empty() {
                    let text = inner.text().to_string();
                    return insert(doc, TextBlock { text });
                }
                self.language_box("racket-text", None, inner, doc)
            }
            Kind::Xml => {
                let trim = self.integer()? == 0;
                let inner = self.editor()?;
                self.language_box("racket-xml", Some(("trim", trim)), inner, doc)
            }
            Kind::Racket => {
                let splice = self.integer()? == 0;
                let inner = self.editor()?;
                self.language_box("racket-code", Some(("splice", splice)), inner, doc)
            }
            Kind::Fraction => {
                let number = self.name()?;
                for _ in 0..3 {
                    self.bytes()?; // how it's shown
                }
                doc.insert_text(doc.len_chars(), &number);
                Ok(())
            }
            Kind::Collapsed => {
                self.terminated()?; // brackets, which are also in the contents
                self.terminated()?;
                if self.depth == MAX_DEPTH {
                    return Err(Error::TooBig);
                }
                self.depth += 1;
                for _ in 0..self.integer()? {
                    let name = self.name()?;
                    let class = self.classes.iter().find(|class| class.name == name);
                    let class = class.cloned();
                    let class = class.filter(|class| class.kind != Kind::Other);
                    let class = class.ok_or(self.data.error("a known class"))?;
                    self.content(&class, doc)?;
                }
                self.depth -= 1;
                Ok(())
            }
            Kind::Other => Err(self.data.error("a known class")),
        }
    }

    fn image(&mut self, version: i64, doc: &mut Document) -> Result<(), Error> {
        let file = self.name()?;
        let kind = self.integer()?;
        // The size and offset crop it, and whether its name is relative.
        self.numbers(5)?;
        if !file.is_empty() || version < 2 || kind == 0 {
            self.note(format!("an image is in another file: {file}"));
            return insert(
                doc,
                UnknownEmbed {
                    kind: "racket-image-file".into(),
                    parts: Parts {
                        data: json!({ "file": file }),
                        ..Parts::default()
                    },
                },
            );
        }
        let pieces = self.integer()?;
        // Pixels per unit, for screens with small ones.
        let density = if kind == 4 { self.real()? } else { 1.0 };
        let mut bytes = Vec::new();
        for _ in 0..pieces {
            bytes.extend_from_slice(&self.bytes()?);
        }
        self.picture(bytes.into(), density, doc)
    }

    /// Insert an image file.
    fn picture(&mut self, bytes: Arc<[u8]>, density: f64, doc: &mut Document) -> Result<(), Error> {
        let Some(picture) = recognize(&bytes) else {
            self.note("kept an image of a kind we can't show");
            return insert(
                doc,
                UnknownEmbed {
                    kind: "racket-image".into(),
                    parts: Parts {
                        files: [("image.bin".into(), bytes.to_vec())].into(),
                        ..Parts::default()
                    },
                },
            );
        };
        let side = |n: u32| (n as f64 / density).round().max(1.0) as u32;
        let image = Image {
            mime: picture.mime.into(),
            bytes,
            width: side(picture.width),
            height: side(picture.height),
            extra: Default::default(),
        };
        insert_image(doc, image)
    }

    fn drawing(&mut self, bytes: &[u8], doc: &mut Document) -> Result<(), Error> {
        let extra = [(Image::RACKET_DRAWING.to_owned(), bytes.to_vec())].into();
        let Some(drawing) = draw(bytes) else {
            self.note("kept a drawing we can't show");
            return insert(
                doc,
                UnknownEmbed {
                    kind: "racket-image".into(),
                    parts: Parts {
                        files: extra,
                        ..Parts::default()
                    },
                },
            );
        };
        // Parts used repeatedly can make it much larger than its description.
        self.budget = self
            .budget
            .checked_sub(drawing.svg.len())
            .ok_or(Error::TooBig)?;
        let image = Image {
            mime: "image/svg+xml".into(),
            bytes: drawing.svg.into_bytes().into(),
            width: drawing.width,
            height: drawing.height,
            extra,
        };
        insert_image(doc, image)
    }

    /// Keep a box of something other than ordinary code. The editor can't
    /// show its contents yet, but they're saved as a document's are.
    fn language_box(
        &mut self,
        kind: &str,
        setting: Option<(&str, bool)>,
        inner: Document,
        doc: &mut Document,
    ) -> Result<(), Error> {
        self.note(format!("kept a box we can't show yet: {kind}"));
        let mut parts = NestedEditor::new(inner).save();
        if let Some((name, value)) = setting {
            parts.data = json!({ name: value });
        }
        let kind = kind.into();
        insert(doc, UnknownEmbed { kind, parts })
    }
}

fn insert(doc: &mut Document, embed: impl Embed + 'static) -> Result<(), Error> {
    doc.insert_embed(doc.len_chars(), Box::new(embed))?;
    Ok(())
}

/// Insert an image, named for the variable if it's being defined as one.
fn insert_image(doc: &mut Document, image: Image) -> Result<(), Error> {
    let text = doc.text();
    let line = text.line(text.len_lines() - 1).to_string();
    let name = match line.split_whitespace().collect::<Vec<_>>()[..] {
        [.., "(define", name] => name,
        _ => "",
    };
    doc.insert_named_embed(doc.len_chars(), name, Box::new(image))?;
    Ok(())
}

/// Text from old files, in whichever byte order makes sense.
fn utf_32(bytes: &[u8]) -> String {
    let decode = |order: fn([u8; 4]) -> u32| {
        let units = bytes.as_chunks::<4>().0.iter();
        units
            .map(|c| char::from_u32(order(*c)))
            .collect::<Option<String>>()
    };
    decode(u32::from_le_bytes)
        .or_else(|| decode(u32::from_be_bytes))
        .unwrap_or_else(|| char::REPLACEMENT_CHARACTER.into())
}

/// A PNG for `(#(a r g b ...) width x y)`.
fn pixels(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut data = Reader::new(bytes, 0);
    let image = data.read().ok()?;
    let Datum::List(parts) = data.get(image) else {
        return None;
    };
    let [argb, width, _, _] = parts[..] else {
        return None;
    };
    let (Datum::Vector(argb), Datum::Number(width)) = (data.get(argb), data.get(width)) else {
        return None;
    };
    let argb = argb.iter().map(|r| match data.get(*r) {
        Datum::Number(n) => Some(*n as u8),
        _ => None,
    });
    let argb = argb.collect::<Option<Vec<_>>>()?;
    let width = *width as u32;
    let height = (argb.len() / 4).checked_div(width as usize)?;
    from_argb(&argb, width, height as u32)
}
