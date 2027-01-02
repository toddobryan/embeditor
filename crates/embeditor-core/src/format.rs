//! Reading and writing files. `FORMAT.md` describes the format in full.
//!
//! A document without embeds is a plain text file. Otherwise it is a zip, named
//! `*.mbdz`:
//!
//! ```text
//! embeditor.json            format name and version
//! text.txt                  the text, one private-use char per embed
//! snips/F3A91-cat/snip.json kind and settings of the embed U+F3A91, named "cat"
//! snips/F3A91-cat/image.png its files, named by its kind
//! snips/10C204/text.txt     a box is a document itself, so this repeats
//! snips/10C204/snips/F71D8/...
//! view.html                 read-only rendering; ignored when loading
//! embeditor-images.rkt      if needed; see [`crate::racket`]
//! ```
//!
//! [`crate::folder`] keeps the same files unpacked, for version control.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};

use ropey::Rope;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::document::{Document, Entry, clean, clean_name, parse_folder_name};
use crate::embed::{EmbedId, EmbedRegistry};
use crate::racket::{HELPER, HELPER_FILE, helper_place};

/// The file extension of zipped documents. Loading doesn't depend on it.
pub const ZIP_EXTENSION: &str = "mbdz";

const FORMAT: &str = "embeditor";
const VERSION: u32 = 1;
pub(crate) const HEADER_FILE: &str = "embeditor.json";
const TEXT_FILE: &str = "text.txt";
const SNIP_FILE: &str = "snip.json";
pub(crate) const VIEW_FILE: &str = "view.html";

/// Limits on what we'll load, so a hostile file can't exhaust memory or
/// (through boxes nested absurdly deep) the stack.
pub(crate) const MAX_BYTES: u64 = 512 << 20;
const MAX_DEPTH: usize = 200;

/// File contents by name, relative to whatever they belong to.
pub type Files = BTreeMap<String, Vec<u8>>;

/// An embed as saved: settings plus files of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub data: Value,
    pub files: Files,
}

impl Parts {
    /// Remove and return a file, or explain that it's missing.
    pub fn take(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.files
            .remove(name)
            .ok_or_else(|| format!("{name} is missing"))
    }

    pub fn take_text(&mut self, name: &str) -> Result<String, String> {
        String::from_utf8(self.take(name)?).map_err(|_| format!("{name} is not UTF-8"))
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: String,
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Snip {
    kind: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    data: Value,
}

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("the file is not UTF-8 text")]
    NotText,
    #[error("can't read the archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("can't read the archive: {0}")]
    Io(#[from] std::io::Error),
    #[error("this archive is not an embeditor file")]
    NotOurs,
    #[error("this file uses format version {0}; only version {VERSION} is supported")]
    Version(u32),
    #[error("the file is too large or too deeply nested")]
    TooBig,
    #[error("unsafe file name {0:?}")]
    BadName(String),
    #[error("the text uses {0} but there is no snip for it")]
    MissingEmbed(String),
    #[error("snips/{0} and snips/{1} have the same number; remove or renumber one")]
    DuplicateEmbed(String, String),
    #[error("failed to load {id}: {message}")]
    Load { id: String, message: String },
}

/// The files that make up a document, apart from the header and view.
pub(crate) fn document_files(doc: &Document) -> Files {
    let mut out = Files::new();
    out.insert(TEXT_FILE.into(), doc.text().to_string().into_bytes());
    for id in doc.live_embed_ids() {
        let Some(embed) = doc.embed(id) else { continue };
        let dir = format!("snips/{}/", doc.folder_name(id));
        let parts = embed.save();
        let snip = Snip {
            kind: embed.kind().to_owned(),
            data: parts.data,
        };
        let json = serde_json::to_vec_pretty(&snip).expect("JSON values serialize");
        out.insert(format!("{dir}{SNIP_FILE}"), json);
        for (name, bytes) in parts.files {
            out.insert(format!("{dir}{name}"), bytes);
        }
    }
    out
}

/// Inverse of [`document_files`]. Unrecognized files are ignored.
pub(crate) fn load_document(
    mut files: Files,
    registry: &EmbedRegistry,
) -> Result<Document, FormatError> {
    let text = files.remove(TEXT_FILE).ok_or(FormatError::NotOurs)?;
    let text = String::from_utf8(text).map_err(|_| FormatError::NotText)?;
    let text = clean(&text);

    let mut folders = BTreeMap::<String, Files>::new();
    for (name, bytes) in files {
        if let Some((folder, name)) = name.strip_prefix("snips/").and_then(|r| r.split_once('/')) {
            let folder = folders.entry(folder.to_owned()).or_default();
            folder.insert(name.to_owned(), bytes);
        }
    }
    let mut snips = HashMap::<EmbedId, Vec<(String, Files)>>::new();
    for (folder, files) in folders {
        if let Some((id, _)) = parse_folder_name(&folder)
            && files.contains_key(SNIP_FILE)
        {
            snips.entry(id).or_default().push((folder, files));
        }
    }

    let mut embeds = HashMap::new();
    for id in text.chars().filter_map(EmbedId::from_char) {
        if embeds.contains_key(&id) {
            continue;
        }
        let error = |message: String| FormatError::Load {
            id: id.to_string(),
            message,
        };
        let missing = || FormatError::MissingEmbed(id.to_string());
        let mut found = snips.remove(&id).unwrap_or_default();
        let (folder, mut files) = found.pop().ok_or_else(missing)?;
        if let Some((other, _)) = found.pop() {
            return Err(FormatError::DuplicateEmbed(other, folder));
        }
        let json = files.remove(SNIP_FILE).ok_or_else(missing)?;
        let snip: Snip = serde_json::from_slice(&json).map_err(|e| error(e.to_string()))?;
        let parts = Parts {
            data: snip.data,
            files,
        };
        let embed = registry.load(&snip.kind, parts).map_err(error)?;
        let name = parse_folder_name(&folder).map_or("", |(_, name)| name);
        let name = clean_name(name);
        embeds.insert(id, Entry { name, embed });
    }
    Ok(Document::from_parts(Rope::from_str(&text), embeds))
}

/// Every file in the archive for a document, or `None` if it has no embeds
/// and would be saved as plain text.
pub fn archive_files(doc: &Document) -> Option<Files> {
    (!doc.live_embed_ids().is_empty()).then(|| all_files(doc))
}

pub(crate) fn all_files(doc: &Document) -> Files {
    let header = Header {
        format: FORMAT.into(),
        version: VERSION,
    };
    let mut files = document_files(doc);
    files.insert(
        HEADER_FILE.into(),
        serde_json::to_vec_pretty(&header).expect("serializes"),
    );
    files.insert(VIEW_FILE.into(), crate::html::page(doc).into_bytes());
    if helper_place(doc).is_some() {
        files.insert(HELPER_FILE.into(), HELPER.into());
    }
    files
}

pub fn save(doc: &Document) -> Vec<u8> {
    let Some(files) = archive_files(doc) else {
        return doc.text().to_string().into_bytes();
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        // These formats are compressed already.
        let packed = [".png", ".jpg", ".gif", ".webp", ".avif"];
        let method = if packed.iter().any(|ext| name.ends_with(ext)) {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default().compression_method(method);
        zip.start_file(name, options)
            .and_then(|()| Ok(zip.write_all(&bytes)?))
            .expect("writing to memory succeeds");
    }
    zip.finish()
        .expect("writing to memory succeeds")
        .into_inner()
}

/// Load a file of either sort.
pub fn load(bytes: &[u8], registry: &EmbedRegistry) -> Result<Document, FormatError> {
    if !bytes.starts_with(b"PK\x03\x04") {
        let text = std::str::from_utf8(bytes).map_err(|_| FormatError::NotText)?;
        return Ok(Document::from_plain_text(text));
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    let mut files = Files::new();
    let mut budget = MAX_BYTES;
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        let name = file.name().to_owned();
        if file.is_dir() || name == VIEW_FILE {
            continue;
        }
        check_name(&name)?;
        // Count what is actually read; the declared size can lie.
        let mut data = Vec::new();
        file.take(budget + 1).read_to_end(&mut data)?;
        budget = budget
            .checked_sub(data.len() as u64)
            .ok_or(FormatError::TooBig)?;
        files.insert(name, data);
    }
    load_files(files, registry)
}

/// Accept only names that stay inside the archive on every system, since
/// snips of unknown kinds keep theirs and may be written to a folder.
pub(crate) fn check_name(name: &str) -> Result<(), FormatError> {
    let bad = |part: &str| matches!(part, "" | "." | "..") || part.contains(['\\', ':', '\0']);
    if name.split('/').any(bad) {
        return Err(FormatError::BadName(name.to_owned()));
    }
    if name.split('/').filter(|part| *part == "snips").count() > MAX_DEPTH {
        return Err(FormatError::TooBig);
    }
    Ok(())
}

/// Inverse of [`all_files`].
pub(crate) fn load_files(
    mut files: Files,
    registry: &EmbedRegistry,
) -> Result<Document, FormatError> {
    let header = files.remove(HEADER_FILE).ok_or(FormatError::NotOurs)?;
    let header: Header = serde_json::from_slice(&header).map_err(|_| FormatError::NotOurs)?;
    if header.format != FORMAT {
        return Err(FormatError::NotOurs);
    }
    if header.version != VERSION {
        return Err(FormatError::Version(header.version));
    }
    load_document(files, registry)
}
