//! Documents as folders holding the same files as the zip, unpacked. This
//! is the form to keep in version control; [`crate::save`] makes the zip
//! from the loaded document whenever one is needed.
//!
//! The folder may hold other files too. We own only `embeditor.json`,
//! `text.txt`, `view.html`, `embeditor-images.rkt`, and the folders in `snips` whose names start with
//! a snip's number.
//!
//! Symbolic links among our files are refused: following one could read or
//! overwrite something outside the folder.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use crate::document::{Document, parse_folder_name};
use crate::embed::{Embed, EmbedId, EmbedRegistry};
use crate::format::{
    Files, FormatError, HEADER_FILE, MAX_BYTES, VIEW_FILE, all_files, check_name, load_files,
};
use crate::racket::HELPER_FILE;

/// Is there a document in this folder?
pub fn is_document(dir: &Path) -> bool {
    dir.join(HEADER_FILE).is_file()
}

/// Write a document to a folder, creating it if necessary and deleting the
/// files of snips no longer in use. Files that haven't changed are left
/// alone. Refuses a folder that has something in it but isn't a document.
pub fn save(doc: &Document, dir: &Path) -> Result<(), FormatError> {
    let files = all_files(doc);
    for name in files.keys() {
        check_name(name)?;
    }
    let is_new = !is_document(dir);
    if is_new {
        fs::create_dir_all(dir)?;
        if fs::read_dir(dir)?.next().is_some() {
            return Err(FormatError::NotOurs);
        }
    }

    our_files(dir)?; // refuses links, so do it before moving anything
    rename_snips(doc, dir)?;
    let old = our_files(dir)?;
    // Text goes last, so if we're interrupted it still matches its snips.
    let (text, snips): (Vec<_>, Vec<_>) = files
        .iter()
        .partition(|(name, _)| !name.starts_with("snips/"));
    for (name, bytes) in snips.into_iter().chain(text) {
        write_if_changed(&dir.join(name), bytes)?;
    }
    if is_new {
        // The view is regenerated on every save, so it's noise in a diff.
        write_if_changed(&dir.join(".gitignore"), format!("{VIEW_FILE}\n").as_bytes())?;
    }
    for name in old.iter().filter(|name| !files.contains_key(*name)) {
        fs::remove_file(dir.join(name))?;
        // Remove the folders this leaves empty.
        let mut parent = Path::new(name).parent();
        while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
            if fs::remove_dir(dir.join(p)).is_err() {
                break;
            }
            parent = p.parent();
        }
    }
    Ok(())
}

/// Move the folders of snips whose names have changed. Writing a new folder
/// and deleting the old would lose files where `Cat` and `cat` are the same
/// folder, and if interrupted would leave two folders for one snip.
fn rename_snips(doc: &Document, dir: &Path) -> Result<(), FormatError> {
    let snips = dir.join("snips");
    if !snips.is_dir() {
        return Ok(());
    }
    let mut present = HashMap::<EmbedId, Vec<String>>::new();
    for entry in fs::read_dir(&snips)? {
        let entry = entry?;
        if let Some(folder) = entry.file_name().to_str()
            && let Some((id, _)) = parse_folder_name(folder)
            && entry.file_type()?.is_dir()
        {
            present.entry(id).or_default().push(folder.to_owned());
        }
    }
    for id in doc.live_embed_ids() {
        let Some(folders) = present.get(&id) else {
            continue;
        };
        let current = doc.folder_name(id);
        if !folders.contains(&current) {
            fs::rename(snips.join(&folders[0]), snips.join(&current))?;
        }
        if let Some(inner) = doc.embed(id).and_then(Embed::nested) {
            rename_snips(inner, &snips.join(current))?;
        }
    }
    Ok(())
}

pub fn load(dir: &Path, registry: &EmbedRegistry) -> Result<Document, FormatError> {
    if !is_document(dir) {
        return Err(FormatError::NotOurs);
    }
    let mut files = Files::new();
    let mut budget = MAX_BYTES;
    for name in our_files(dir)? {
        let mut data = Vec::new();
        fs::File::open(dir.join(&name))?
            .take(budget + 1)
            .read_to_end(&mut data)?;
        budget = budget
            .checked_sub(data.len() as u64)
            .ok_or(FormatError::TooBig)?;
        files.insert(name, data);
    }
    load_files(files, registry)
}

/// Names of the files present that belong to the document, apart from the
/// view.
fn our_files(dir: &Path) -> Result<Vec<String>, FormatError> {
    let mut out = Vec::new();
    for name in [HEADER_FILE, "text.txt", HELPER_FILE] {
        if regular(&dir.join(name), name)?.is_some_and(|t| t.is_file()) {
            out.push(name.to_owned());
        }
    }
    regular(&dir.join(VIEW_FILE), VIEW_FILE)?;
    if regular(&dir.join("snips"), "snips")?.is_some_and(|t| t.is_dir()) {
        for entry in fs::read_dir(dir.join("snips"))? {
            let entry = entry?;
            if let Some(folder) = entry.file_name().to_str()
                && parse_folder_name(folder).is_some()
            {
                walk(&entry.path(), format!("snips/{folder}"), &mut out)?;
            }
        }
    }
    Ok(out)
}

fn walk(path: &Path, name: String, out: &mut Vec<String>) -> Result<(), FormatError> {
    check_name(&name)?;
    match regular(path, &name)? {
        Some(t) if t.is_dir() => {
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let file = entry.file_name();
                let file = file
                    .to_str()
                    .ok_or_else(|| FormatError::BadName(name.clone()))?;
                // Left by file managers; not ours to load or delete.
                if matches!(file, ".DS_Store" | "Thumbs.db" | "desktop.ini") {
                    continue;
                }
                walk(&entry.path(), format!("{name}/{file}"), out)?;
            }
        }
        Some(t) if t.is_file() => out.push(name),
        _ => {}
    }
    Ok(())
}

/// The type of what's at `path`, if anything. Links are an error.
fn regular(path: &Path, name: &str) -> Result<Option<fs::FileType>, FormatError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(FormatError::BadName(name.to_owned())),
        Ok(m) => Ok(Some(m.file_type())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Replace a file all at once, so a crash can't leave half of it.
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    if fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let result = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temp)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    Ok(result?)
}
