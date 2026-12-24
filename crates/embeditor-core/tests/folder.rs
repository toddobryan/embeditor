use std::fs;
use std::io::Write;
use std::path::Path;

use embeditor_core::builtin::{Image, NestedEditor, TextBlock};
use embeditor_core::*;

fn registry() -> EmbedRegistry {
    EmbedRegistry::with_builtins()
}

fn sample() -> Document {
    let mut inner = Document::from_plain_text("(+ 1 2)");
    let image = Image {
        mime: "image/png".into(),
        bytes: (*b"PNG bytes").into(),
        width: 3,
        height: 4,
        extra: Default::default(),
    };
    inner.insert_embed(0, Box::new(image)).unwrap();
    let mut doc = Document::from_plain_text("ab\n");
    doc.insert_embed(1, Box::new(NestedEditor::new(inner)))
        .unwrap();
    doc.insert_embed(3, Box::new(TextBlock { text: "hi".into() }))
        .unwrap();
    doc
}

/// The folders of the sample's box, the image inside it, and its text block.
fn snip_dirs(doc: &Document) -> [String; 3] {
    let dir = |doc: &Document, at| format!("snips/{}", doc.folder_name(doc.embed_at(at).unwrap()));
    let inner = doc.embed(doc.embed_at(1).unwrap()).unwrap();
    let (outer, block) = (dir(doc, 1), dir(doc, 3));
    let image = format!("{outer}/{}", dir(inner.nested().unwrap(), 0));
    [outer, image, block]
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn folder_and_zip_hold_the_same_document() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("new/doc");
    let doc = sample();
    folder::save(&doc, &dir).unwrap();
    let [_, image, _] = snip_dirs(&doc);
    assert_eq!(read(&dir, "text.txt"), doc.text().to_string());
    assert_eq!(read(&dir, &format!("{image}/image.png")), "PNG bytes");
    assert_eq!(read(&dir, ".gitignore"), "view.html\n");
    let back = folder::load(&dir, &registry()).unwrap();
    assert_eq!(save(&back), save(&doc));
}

#[test]
fn saving_removes_stale_snips_but_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = sample();
    folder::save(&doc, dir).unwrap();
    for (name, text) in [
        ("README.md", "mine"),
        ("snips/notes.txt", "mine"),
        (".gitignore", "x"),
    ] {
        fs::write(dir.join(name), text).unwrap();
    }
    fs::create_dir(dir.join(".git")).unwrap();
    let [outer, _, block] = snip_dirs(&doc);
    doc.remove(1..2);
    folder::save(&doc, dir).unwrap();
    assert!(!dir.join(outer).exists());
    assert!(dir.join(block).join("text.txt").exists());
    assert!(dir.join(".git").exists());
    assert_eq!(read(dir, "README.md"), "mine");
    assert_eq!(read(dir, "snips/notes.txt"), "mine");
    assert_eq!(read(dir, ".gitignore"), "x");
}

#[test]
fn unchanged_files_are_not_rewritten() {
    let tmp = tempfile::tempdir().unwrap();
    let mut doc = sample();
    folder::save(&doc, tmp.path()).unwrap();
    let time = |name: &str| {
        fs::metadata(tmp.path().join(name))
            .unwrap()
            .modified()
            .unwrap()
    };
    let [_, image, _] = snip_dirs(&doc);
    let (image, text) = (&format!("{image}/image.png"), "text.txt");
    let before = (time(image), time(text));
    std::thread::sleep(std::time::Duration::from_millis(20));
    doc.insert_text(0, "x");
    folder::save(&doc, tmp.path()).unwrap();
    assert_eq!(time(image), before.0);
    assert_ne!(time(text), before.1);
}

#[test]
fn a_folder_of_other_things_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("text.txt"), "precious").unwrap();
    assert!(matches!(
        folder::save(&sample(), tmp.path()),
        Err(FormatError::NotOurs)
    ));
    assert!(matches!(
        folder::load(tmp.path(), &registry()),
        Err(FormatError::NotOurs)
    ));
    assert_eq!(read(tmp.path(), "text.txt"), "precious");
}

#[test]
fn archives_cannot_name_files_outside_the_folder() {
    for bad in [
        "snips/F0000/../../../evil",
        "/evil",
        "snips/F0000/a\\..\\evil",
        "C:/evil",
    ] {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in [
            (
                "embeditor.json",
                "{\"format\": \"embeditor\", \"version\": 1}",
            ),
            ("text.txt", "\u{F0000}"),
            ("snips/F0000/snip.json", "{\"kind\": \"mystery\"}"),
            (bad, "evil"),
        ] {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let result = load(&bytes, &registry());
        assert!(matches!(result, Err(FormatError::BadName(_))), "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn links_are_refused() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let (dir, outside) = (tmp.path().join("doc"), tmp.path().join("outside"));
    let doc = sample();
    folder::save(&doc, &dir).unwrap();
    fs::write(&outside, "secret").unwrap();
    let [_, _, block] = snip_dirs(&doc);
    let text = dir.join(block).join("text.txt");
    fs::remove_file(&text).unwrap();
    symlink(&outside, &text).unwrap();
    assert!(folder::load(&dir, &registry()).is_err());
    assert!(folder::save(&doc, &dir).is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), "secret");
}

#[test]
fn folders_can_be_named_by_hand() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = sample();
    let [outer, image, block] = snip_dirs(&doc);
    folder::save(&doc, dir).unwrap();
    let rename = |a: &str, b: &str| fs::rename(dir.join(a), dir.join(b)).unwrap();
    rename(&image, &format!("{image}-My cat"));
    rename(&outer, &format!("{outer}-area"));

    doc = folder::load(dir, &registry()).unwrap();
    let image = image.replace(&outer, &format!("{outer}-area")) + "-My-cat";
    let outer = outer + "-area";
    assert_eq!(snip_dirs(&doc), [outer.clone(), image.clone(), block]);

    // Names the document doesn't have, on disk, are replaced by its own.
    rename(&outer, &outer.replace("area", "Area"));
    folder::save(&doc, dir).unwrap();
    assert_eq!(fs::read_dir(dir.join("snips")).unwrap().count(), 2);
    let inner = dir.join(&outer).join("snips");
    assert_eq!(fs::read_dir(inner).unwrap().count(), 1);
    assert_eq!(read(dir, &format!("{image}/image.png")), "PNG bytes");
    let back = folder::load(dir, &registry()).unwrap();
    assert_eq!(save(&back), save(&doc));
}
