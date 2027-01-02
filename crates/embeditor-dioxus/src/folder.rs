//! Where a desktop app keeps a document: a folder, or a plain text or zip file.

use std::fs;
use std::path::{Path, PathBuf};

use embeditor_core::{Document, EmbedRegistry, archive_files, folder};

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Folder(PathBuf),
    File { path: PathBuf, zip: bool },
}

impl Place {
    pub fn path(&self) -> &Path {
        match self {
            Self::Folder(path) | Self::File { path, .. } => path,
        }
    }

    pub fn of_file(path: PathBuf, doc: &Document) -> Self {
        let zip = archive_files(doc).is_some();
        Self::File { path, zip }
    }
}

/// Open the document in a folder. Also returns the folder, which may not be
/// the one given: file choosers tend to select `snips` in a document's folder.
pub fn open(dir: &Path) -> Result<(Document, &Path), String> {
    let dir = match dir.parent() {
        Some(parent) if dir.ends_with("snips") && folder::is_document(parent) => parent,
        _ => dir,
    };
    if !folder::is_document(dir) {
        return Err("it is not a saved document. To open a file in it, use Open file.".into());
    }
    let doc = folder::load(dir, &EmbedRegistry::with_builtins()).map_err(|e| e.to_string())?;
    Ok((doc, dir))
}

/// Save a document where it came from. Returns false, having done nothing, if
/// that's a file that can no longer hold it: a source file shouldn't turn into
/// a zip because a snip was added.
pub fn save(doc: &Document, place: &Place) -> Result<bool, String> {
    match place {
        Place::Folder(dir) => folder::save(doc, dir).map_err(|e| e.to_string())?,
        Place::File { path, zip } => {
            if archive_files(doc).is_some() != *zip {
                return Ok(false);
            }
            fs::write(path, embeditor_core::save(doc)).map_err(|e| e.to_string())?;
        }
    }
    Ok(true)
}

/// Save a document to a folder that must be empty or not exist yet.
pub fn save_new(doc: &Document, dir: &Path) -> Result<Place, String> {
    if fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err("that folder is not empty. Choose or make an empty one.".into());
    }
    folder::save(doc, dir).map_err(|e| e.to_string())?;
    Ok(Place::Folder(dir.to_owned()))
}

/// Save a document that's only text to a file, replacing it if it's there: the
/// dialog has asked about that. A name without an extension gets this one.
pub fn save_new_file(doc: &Document, path: PathBuf, extension: &str) -> Result<Place, String> {
    let path = if path.extension().is_some() {
        path
    } else {
        // The dialog didn't ask about this name.
        let path = path.with_extension(extension);
        if path.exists() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("there is already a file named {name}"));
        }
        path
    };
    if fs::read(&path).is_ok_and(|bytes| embeditor_wxme::is_wxme(&bytes)) {
        return Err(
            "that file is from DrRacket, and would lose something. Use another name.".into(),
        );
    }
    fs::write(&path, embeditor_core::save(doc)).map_err(|e| e.to_string())?;
    Ok(Place::of_file(path, doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use embeditor_core::builtin::TextBlock;

    fn with_snip() -> Document {
        let mut doc = Document::from_plain_text("ab");
        let text = "hi".into();
        doc.insert_embed(1, Box::new(TextBlock { text })).unwrap();
        doc
    }

    #[test]
    fn folders_open_and_save() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("program");
        let place = save_new(&with_snip(), &dir).unwrap();
        assert_eq!(place, Place::Folder(dir.clone()));
        let (mut doc, _) = open(&dir).unwrap();
        doc.insert_text(0, "new ");
        assert_eq!(save(&doc, &place), Ok(true));
        let text = open(&dir).unwrap().0.text().to_string();
        assert_eq!(text, doc.text().to_string());
        // Choosing the folder inside it is an easy mistake.
        assert_eq!(open(&dir.join("snips")).unwrap().1, dir);
    }

    #[test]
    fn a_new_document_never_replaces_anything() {
        let tmp = tempfile::tempdir().unwrap();
        save_new(&with_snip(), tmp.path()).unwrap();
        let before = open(tmp.path()).unwrap().0.text().to_string();
        assert!(save_new(&Document::new(), tmp.path()).is_err());
        let after = open(tmp.path()).unwrap().0.text().to_string();
        assert_eq!(after, before);
        let snips = tmp.path().join("snips");
        let snip = fs::read_dir(snips).unwrap().next().unwrap().unwrap();
        assert!(open(&snip.path()).is_err());
    }

    #[test]
    fn a_new_program_is_saved_as_text() {
        let tmp = tempfile::tempdir().unwrap();
        let doc = Document::from_plain_text("(f)");
        let place = save_new_file(&doc, tmp.path().join("a"), "rkt").unwrap();
        let path = tmp.path().join("a.rkt");
        let zip = false;
        assert_eq!(place, Place::File { path, zip });
        assert_eq!(fs::read_to_string(place.path()).unwrap(), "(f)");

        // Without an extension, nobody was asked about replacing `a.rkt`.
        let other = Document::from_plain_text("(g)");
        assert!(save_new_file(&other, tmp.path().join("a"), "rkt").is_err());
        assert_eq!(fs::read_to_string(place.path()).unwrap(), "(f)");
        save_new_file(&other, tmp.path().join("a.rkt"), "rkt").unwrap();
        assert_eq!(fs::read_to_string(place.path()).unwrap(), "(g)");

        let drracket = tmp.path().join("b.rkt");
        let sample = "../embeditor-wxme/tests/samples/boxes.rkt";
        fs::copy(sample, &drracket).unwrap();
        assert!(save_new_file(&doc, drracket.clone(), "rkt").is_err());
        assert_eq!(fs::read(drracket).unwrap(), fs::read(sample).unwrap());
    }

    #[test]
    fn a_source_file_never_becomes_a_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.rkt");
        let mut doc = Document::from_plain_text("(f)");
        let place = Place::of_file(path.clone(), &doc);
        assert_eq!(save(&doc, &place), Ok(true));
        doc.insert_embed(0, Box::new(TextBlock { text: "".into() }))
            .unwrap();
        assert_eq!(save(&doc, &place), Ok(false));
        assert_eq!(fs::read_to_string(path).unwrap(), "(f)");
    }
}
