use embeditor_core::builtin::{Image, TextBlock};
use embeditor_core::*;

fn img() -> Box<dyn Embed> {
    Box::new(Image {
        mime: "image/png".into(),
        bytes: (*b"PNG bytes").into(),
        width: 32,
        height: 32,
    })
}

fn sample() -> (Document, EmbedId) {
    let mut doc = Document::from_plain_text("(define cat )\n");
    let id = doc.insert_embed(12, img()).unwrap();
    (doc, id)
}

#[test]
fn id_char_mapping_covers_both_planes() {
    for n in [0, 1, 0xFFFD, 0xFFFE, EmbedId::COUNT - 1] {
        let id = EmbedId::new(n).unwrap();
        let c = id.to_char();
        assert_eq!(EmbedId::from_char(c), Some(id));
        assert_eq!(EmbedId::from_hex(&id.hex()), Some(id));
        assert_ne!(c as u32 & 0xFFFE, 0xFFFE, "never a noncharacter");
    }
    assert_eq!(EmbedId::new(EmbedId::COUNT), None);
    assert_eq!(EmbedId::new(0).unwrap().to_string(), "U+F0000");
    assert_eq!(EmbedId::new(0xFFFE).unwrap().to_string(), "U+100000");
    assert!(!is_embed_char('a'));
    assert!(!is_embed_char('\u{E000}')); // BMP PUA is left alone
}

#[test]
fn plain_files_round_trip_unchanged() {
    let src = "fn main() {}\n";
    let doc = load(src.as_bytes(), &EmbedRegistry::with_builtins()).unwrap();
    assert_eq!(save(&doc), src.as_bytes());
}

#[test]
fn save_and_load_round_trip() {
    let (doc, id) = sample();
    let saved = save(&doc);
    assert!(saved.starts_with(b"PK"));
    let files = archive_files(&doc).unwrap();
    let names: Vec<_> = files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "embeditor.json",
            "snips/F0000/image.png",
            "snips/F0000/snip.json",
            "text.txt",
            "view.html"
        ]
    );

    let back = load(&saved, &EmbedRegistry::with_builtins()).unwrap();
    assert_eq!(back.text().to_string(), doc.text().to_string());
    let e = back
        .embed(id)
        .unwrap()
        .as_any()
        .downcast_ref::<Image>()
        .unwrap();
    assert_eq!(&*e.bytes, b"PNG bytes");
    assert_eq!(save(&back), saved);
}

#[test]
fn unknown_kinds_survive_a_round_trip() {
    let (doc, _) = sample();
    let saved = save(&doc);
    let back = load(&saved, &EmbedRegistry::new()).unwrap(); // no loaders
    // Only the rendering differs: it shows a placeholder.
    let files = |doc| {
        let mut files = archive_files(doc).unwrap();
        files.remove("view.html").unwrap();
        files
    };
    assert_eq!(files(&back), files(&doc));
    assert!(export(&back, &ExportCtx::new("racket")).is_err());
}

/// Zip up arbitrary files, to imitate ones made elsewhere.
fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in files {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file(*name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn bad_archives_are_refused() {
    let header = |v: u32| format!("{{\"format\": \"embeditor\", \"version\": {v}}}");
    let load = |files: &[(&str, &str)]| load(&archive(files), &EmbedRegistry::with_builtins());
    let (v1, v9) = (header(1), header(9));

    let text = ("text.txt", "a\u{F0000}");
    let r = load(&[("embeditor.json", &v1), text]);
    assert!(matches!(r, Err(FormatError::MissingEmbed(_))));
    let r = load(&[("embeditor.json", &v9), text]);
    assert!(matches!(r, Err(FormatError::Version(9))));
    assert!(matches!(load(&[text]), Err(FormatError::NotOurs)));
    let deep = "snips/F0000/".repeat(5000) + "text.txt";
    let r = load(&[("embeditor.json", &v1), text, (&deep, "")]);
    assert!(matches!(r, Err(FormatError::TooBig)));
    let r = load(&[
        ("embeditor.json", &v1),
        text,
        ("snips/F0000/snip.json", "{\"kind\": \"image\"}"),
    ]);
    assert!(matches!(r, Err(FormatError::Load { .. })));
}

#[test]
fn unknown_files_and_folders_do_not_stop_loading() {
    let doc = load(
        &archive(&[
            (
                "embeditor.json",
                "{\"format\": \"embeditor\", \"version\": 1}",
            ),
            ("text.txt", "hi"),
            ("notes.md", "?"),
            ("snips/zzz/x", "?"),
        ]),
        &EmbedRegistry::with_builtins(),
    );
    assert_eq!(doc.unwrap().text().to_string(), "hi");
}

#[test]
fn the_html_view_escapes_text() {
    let mut doc = Document::from_plain_text("<script>&");
    let text = "</span><b>".into();
    doc.insert_embed(0, Box::new(TextBlock { text })).unwrap();
    let files = archive_files(&doc).unwrap();
    let html = String::from_utf8_lossy(&files["view.html"]);
    assert!(html.contains("&lt;/span&gt;&lt;b&gt;</span>&lt;script&gt;&amp;"));
}

#[test]
fn typed_text_cannot_forge_embeds() {
    let mut doc = Document::new();
    doc.insert_text(0, "a\u{F0000}b");
    assert_eq!(doc.text().to_string(), "a\u{FFFD}b");
    assert!(doc.live_embed_ids().is_empty());
}

#[test]
fn delete_keeps_object_for_undo_until_gc() {
    let (mut doc, id) = sample();
    doc.remove(12..13);
    assert!(doc.embed(id).is_some());
    assert!(archive_files(&doc).is_none()); // not written
    doc.insert_text(0, ""); // no-op
    doc.collect_garbage();
    assert!(doc.embed(id).is_none());
}

#[test]
fn paste_gives_fresh_independent_ids() {
    let (mut doc, id) = sample();
    let frag = doc.copy(8..13); // "cat " + image
    let n = doc.paste(doc.len_chars(), &frag).unwrap();
    assert_eq!(n, 5);
    let ids = doc.live_embed_ids();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&id));
}

#[test]
fn parse_view_preserves_byte_offsets() {
    let (mut doc, _) = sample();
    doc.insert_text(0, "λ ");
    let view = doc.parse_view(b'_');
    assert_eq!(view.len(), doc.text().len_bytes());
    assert_eq!(view, "λ (define cat ____)\n");
}

#[test]
fn export_and_source_map() {
    let mut doc = Document::from_plain_text("(f  x)");
    doc.insert_embed(3, Box::new(TextBlock { text: "hi".into() }))
        .unwrap();
    // editor: "(f " [embed] " x)"
    let out = export(&doc, &ExportCtx::new("racket")).unwrap();
    assert_eq!(out.text, "(f \"hi\" x)");

    // exported "(f " is verbatim
    assert_eq!(out.map.to_source(1), 1);
    // anywhere in "\"hi\"" maps to the embed char
    for o in 3..7 {
        assert_eq!(out.map.to_source(o), 3);
    }
    // " x)" shifts back by 3 (4-char projection of a 1-char embed)
    assert_eq!(out.map.to_source(8), 5);
    assert_eq!(out.map.to_output(3), 3..7);
    assert_eq!(out.map.to_output(5), 8..9);
}

#[test]
fn image_export_depends_on_language() {
    let (doc, _) = sample();
    let r = export(&doc, &ExportCtx::new("racket")).unwrap();
    assert_eq!(
        r.text,
        "(define cat (bitmap/file \"snips/F0000/image.png\"))\n"
    );
    let err = export(&doc, &ExportCtx::new("cobol")).unwrap_err();
    assert!(err.message.contains("cobol"));
}
