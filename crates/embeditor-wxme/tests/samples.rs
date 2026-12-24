//! Tests on files made by Racket itself. See `samples/make.rkt`.

use std::process::Command;

use embeditor_core::builtin::{Comment, Image, NestedEditor, TextBlock};
use embeditor_core::{
    Document, Embed, EmbedRegistry, ExportCtx, UnknownEmbed, export, folder, is_embed_char, load,
    save,
};
use embeditor_wxme::{Error, convert, is_wxme};

const BOXES: &[u8] = include_bytes!("samples/boxes.rkt");
const DRAWINGS: &[u8] = include_bytes!("samples/drawings.rkt");

/// The text with `@` for each embed, and the embeds in order.
fn contents(doc: &Document) -> (String, Vec<&dyn Embed>) {
    let text = doc.text().to_string();
    let embeds = (0..doc.len_chars())
        .filter_map(|i| doc.embed(doc.embed_at(i)?))
        .collect();
    (text.replace(is_embed_char, "@"), embeds)
}

fn as_a<T: 'static>(embed: &dyn Embed) -> &T {
    embed.as_any().downcast_ref().expect("another kind")
}

#[test]
fn every_kind_of_box() {
    let converted = convert(BOXES).unwrap();
    let (text, embeds) = contents(&converted.document);
    assert_eq!(
        text,
        "#lang racket\n; λ and 🐈\n@\n(define third 1/3)\n(define photo @)\n\
         (define words @)\n@\n@\nend\n"
    );
    let [comment, photo, words, code, xml] = embeds[..] else {
        panic!("{embeds:?}");
    };

    let (text, embeds) = contents(&as_a::<Comment>(comment).doc);
    assert_eq!(text, "Two lines\nand @ a picture");
    let picture = as_a::<Image>(embeds[0]);
    assert_eq!(
        (&*picture.mime, picture.width, picture.height),
        ("image/png", 3, 2)
    );

    // Still the JPEG it was made from.
    let photo = as_a::<Image>(photo);
    assert_eq!(
        (&*photo.mime, photo.width, photo.height),
        ("image/jpeg", 3, 2)
    );
    assert!(photo.bytes.starts_with(&[0xFF, 0xD8]));

    assert_eq!(as_a::<TextBlock>(words).text, "say \"hi\"\n");
    let (text, embeds) = contents(&as_a::<NestedEditor>(code).doc);
    assert_eq!(text, "(+ 1 @)");
    assert_eq!(contents(&as_a::<NestedEditor>(embeds[0]).doc).0, "(* 2 3)");

    let xml = as_a::<UnknownEmbed>(xml);
    assert_eq!(
        (&*xml.kind, xml.parts.data["trim"].as_bool()),
        ("racket-xml", Some(true))
    );
    assert_eq!(converted.notes.len(), 2); // that box and the one inside it
}

#[test]
fn drawings() {
    let converted = convert(DRAWINGS).unwrap();
    assert_eq!(converted.notes, [""; 0]);
    let doc = converted.document;
    let (_, embeds) = contents(&doc);
    assert_eq!(embeds.len(), 36);
    for embed in embeds {
        let image = as_a::<Image>(embed);
        assert_eq!(image.mime, "image/svg+xml");
        assert!(image.extra.contains_key(Image::RACKET_DRAWING));
    }
    // It's named for the variable it defines.
    let star = doc.embed_at(doc.text().line_to_char(2) + "(define star ".len());
    assert!(doc.folder_name(star.unwrap()).ends_with("-star"));
}

#[test]
fn results_can_be_saved() {
    for sample in [BOXES, DRAWINGS] {
        let doc = convert(sample).unwrap().document;
        let saved = save(&doc);
        let again = load(&saved, &EmbedRegistry::with_builtins()).unwrap();
        assert_eq!(save(&again), saved);
    }
}

#[test]
fn comments_export_as_comments() {
    let mut doc = Document::from_plain_text("(f 1)\n");
    let comment = Comment::new(Document::from_plain_text("why\n(not)"));
    doc.insert_embed(3, Box::new(comment)).unwrap();
    let exported = |language| export(&doc, &ExportCtx::new(language)).map(|e| e.text);
    assert_eq!(exported("racket").unwrap(), "(f ; why\n; (not)\n1)\n");
    assert!(exported("latin").is_err());
}

#[test]
fn other_files() {
    assert!(!is_wxme(b"#lang racket\n"));
    assert!(!is_wxme(b""));
    assert!(matches!(convert(b"#lang racket"), Err(Error::NotWxme)));
    assert!(matches!(convert(b"WXME0104 ## "), Err(Error::TooOld)));
    assert!(matches!(convert(b"WXME0112 ## "), Err(Error::TooNew(12))));
}

/// Damaged files must give errors, or a document, but never a panic.
#[test]
fn damaged_files() {
    for sample in [BOXES, DRAWINGS] {
        for n in 0..300 {
            assert!(convert(&sample[..sample.len() * n / 301]).is_err());
        }
        let mut seed = 1u32;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below
        };
        for _ in 0..400 {
            let mut bytes = sample.to_vec();
            for _ in 0..=random(3) {
                let at = random(bytes.len());
                match random(4) {
                    0 => bytes[at] = b"0123456789-( )#\""[random(16)],
                    1 => bytes[at] = random(256) as u8,
                    2 => drop(bytes.remove(at)),
                    _ => bytes.insert(at, b'9'),
                }
            }
            if let Ok(converted) = convert(&bytes) {
                save(&converted.document);
            }
        }
    }
}

#[test]
fn boxes_nested_too_deeply() {
    // One class, no data classes, no headers, style list 0 with no styles in
    // it, and one snip: a box.
    let start = "WXME0108 ## 1 8 #\"wxmedia\\0\" 4 1 0 0 0 1 0 1 ";
    // Its settings, and then the same again inside, without the style list.
    let nested = format!("0 0 {}0 0 0 1 ", "0 ".repeat(17));
    let file = |depth| start.to_owned() + &nested.repeat(depth);
    let result = |depth| convert(file(depth).as_bytes()).err().unwrap();
    assert!(matches!(result(50), Error::Malformed { .. })); // it just stops
    assert!(matches!(result(100_000), Error::TooBig));
}

#[test]
fn the_command() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("homework");
    std::fs::create_dir_all(dir.join("unit 1")).unwrap();
    std::fs::write(dir.join("unit 1/boxes.rkt"), BOXES).unwrap();
    std::fs::write(dir.join("plain.rkt"), "#lang racket\n").unwrap();
    let out = tmp.path().join("out");
    let run = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_embeditor-convert"));
        command.args(args).arg("-o").arg(&out).arg(&dir);
        command.output().unwrap()
    };
    let result = run(&[]);
    assert!(result.status.success(), "{result:?}");
    let last = String::from_utf8(result.stdout).unwrap();
    assert!(
        last.ends_with("1 converted, 1 skipped, 0 failed\n"),
        "{last}"
    );
    folder::load(&out.join("unit 1/boxes"), &EmbedRegistry::with_builtins()).unwrap();
    assert_eq!(std::fs::read(dir.join("unit 1/boxes.rkt")).unwrap(), BOXES);

    // It won't overwrite that, but a zip is something else.
    assert!(!run(&[]).status.success());
    assert!(run(&["--zip"]).status.success());
    assert!(!out.join("unit 1/boxes/program.rkt").exists());
    let zip = std::fs::read(out.join("unit 1/boxes.mbdz")).unwrap();
    load(&zip, &EmbedRegistry::with_builtins()).unwrap();
}

#[test]
fn the_command_makes_programs() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |name: &str, sample: &[u8]| {
        std::fs::write(tmp.path().join(name), sample).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_embeditor-convert"));
        command.arg("--program").arg(tmp.path().join(name));
        let result = command.output().unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    run("drawings.rkt", DRAWINGS);
    let dir = tmp.path().join("drawings");
    let program = std::fs::read_to_string(dir.join("program.rkt")).unwrap();
    assert!(program.starts_with("#lang racket (require \"embeditor-images.rkt\")\n"));
    assert_eq!(program.matches("(embeditor-image \"snips/").count(), 36);
    assert!(dir.join("embeditor-images.rkt").exists());

    // An XML box can't be exported, but the rest is still converted.
    assert!(run("boxes.rkt", BOXES).contains("there's no program.rkt"));
    assert!(tmp.path().join("boxes/text.txt").exists());
}
