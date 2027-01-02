use embeditor_core::builtin::{Image, NestedEditor, TextBlock};
use embeditor_core::*;

fn img() -> Box<dyn Embed> {
    Box::new(Image {
        mime: "image/png".into(),
        bytes: (*b"PNG bytes").into(),
        width: 32,
        height: 32,
        extra: Default::default(),
    })
}
fn ctx() -> ExportCtx {
    ExportCtx::new("racket")
}
fn src(ed: &Editor) -> String {
    export(ed.root(), &ctx()).unwrap().text
}
fn go(ed: &mut Editor, at: usize) {
    ed.move_to(Pos::new(vec![], at), false);
}
/// Root text `(f [x])`, where `[x]` is a box; caret after the x, in the box.
fn boxed() -> Editor {
    let mut ed = Editor::new(Document::from_plain_text("(f )"));
    go(&mut ed, 3);
    ed.insert_box().unwrap();
    ed.type_text("x");
    ed
}

#[test]
fn typing_undoes_as_one_step_until_the_caret_moves() {
    let mut ed = Editor::default();
    ed.type_text("a");
    ed.type_text("b");
    ed.move_left(false, false);
    ed.type_text("c");
    assert_eq!(src(&ed), "acb");
    ed.undo();
    assert_eq!(src(&ed), "ab");
    ed.undo();
    assert_eq!(src(&ed), "");
    assert!(!ed.can_undo());
    ed.redo();
    ed.redo();
    assert_eq!(src(&ed), "acb");
}

#[test]
fn undo_spans_nested_boxes() {
    let mut ed = boxed();
    ed.insert_box().unwrap();
    ed.type_text("deep");
    assert_eq!(ed.selection().path.len(), 2);
    assert_eq!(src(&ed), "(f xdeep)");
    // Delete the outer box, then bring everything back and undo inside it.
    go(&mut ed, 4);
    ed.backspace(false);
    assert_eq!(src(&ed), "(f )");
    ed.undo();
    assert_eq!(src(&ed), "(f xdeep)");
    ed.undo();
    assert_eq!(src(&ed), "(f x)");
    while ed.can_undo() {
        ed.undo();
    }
    assert_eq!(src(&ed), "(f )");
    while ed.can_redo() {
        ed.redo();
    }
    assert_eq!(src(&ed), "(f )"); // the deletion was redone too
    ed.undo();
    assert_eq!(src(&ed), "(f xdeep)");
}

#[test]
fn arrows_go_through_a_box() {
    let mut ed = boxed();
    go(&mut ed, 3);
    ed.move_right(false, false);
    assert_eq!((ed.selection().path.len(), ed.selection().head), (1, 0));
    ed.move_right(false, false);
    ed.move_right(false, false);
    assert_eq!(ed.selection(), &Selection::caret(Pos::new(vec![], 4)));
    ed.move_left(false, false);
    assert_eq!((ed.selection().path.len(), ed.selection().head), (1, 1));
    ed.move_left(false, false);
    ed.move_left(false, false);
    assert_eq!(ed.selection(), &Selection::caret(Pos::new(vec![], 3)));
}

#[test]
fn selecting_across_a_box_edge_covers_the_box() {
    let mut ed = boxed();
    let inside = ed.selection().head_pos();
    for (outside, range, head) in [(0, 0..4, 0), (5, 3..5, 5)] {
        ed.select(inside.clone(), Pos::new(vec![], outside));
        assert!(ed.selection().path.is_empty());
        assert_eq!(ed.selection().range(), range);
        assert_eq!(ed.selection().head, head);
        ed.select(Pos::new(vec![], outside), inside.clone());
        assert_eq!(ed.selection().range(), range);
        assert_eq!(ed.selection().anchor, outside);
    }
    ed.move_to(inside, false);
    ed.move_right(false, true);
    assert_eq!(ed.selection().range(), 3..4);
}

#[test]
fn boxing_a_selection_keeps_its_contents_and_undoes() {
    let mut ed = Editor::new(Document::from_plain_text("(f )"));
    go(&mut ed, 3);
    ed.insert_embed(Box::new(TextBlock { text: "t".into() }))
        .unwrap();
    let before = src(&ed);
    ed.select(Pos::new(vec![], 1), Pos::new(vec![], 4));
    ed.insert_box().unwrap();
    assert_eq!(src(&ed), before);
    assert_eq!(ed.root().len_chars(), 3);
    ed.undo();
    assert_eq!(src(&ed), before);
    assert_eq!(ed.root().len_chars(), 5);
}

#[test]
fn erasing_in_an_empty_box_removes_it() {
    let mut ed = boxed();
    ed.backspace(false);
    assert_eq!(ed.root().len_chars(), 5);
    ed.backspace(false);
    assert_eq!(ed.selection(), &Selection::caret(Pos::new(vec![], 3)));
    assert_eq!(ed.root().len_chars(), 4);
}

#[test]
fn copies_of_a_box_are_independent() {
    let mut ed = boxed();
    ed.select(Pos::new(vec![], 3), Pos::new(vec![], 4));
    let clip = ed.copy(&ctx()).unwrap();
    assert_eq!(clip.plain, "x");
    go(&mut ed, 4);
    ed.paste_rich(&clip.rich, &EmbedRegistry::with_builtins())
        .unwrap();
    ed.move_left(false, false); // into the copy
    ed.type_text("y");
    assert_eq!(src(&ed), "(f xxy)");
}

#[test]
fn a_box_can_be_pasted_into_itself() {
    let mut ed = boxed();
    let inside = ed.selection().head_pos();
    ed.select(Pos::new(vec![], 3), Pos::new(vec![], 4));
    let clip = ed.copy(&ctx()).unwrap();
    ed.move_to(inside, false);
    ed.paste_rich(&clip.rich, &EmbedRegistry::with_builtins())
        .unwrap();
    assert_eq!(src(&ed), "(f xx)");
}

#[test]
fn nested_documents_round_trip_through_the_file_format() {
    let mut ed = boxed();
    ed.insert_embed(img()).unwrap();
    ed.insert_box().unwrap();
    ed.type_text("\"q\"\n");
    let saved = save(ed.root());
    let back = load(&saved, &EmbedRegistry::with_builtins()).unwrap();
    assert_eq!(save(&back), saved);
    assert_eq!(export(&back, &ctx()).unwrap().text, src(&ed));
}

#[test]
fn deleted_embeds_inside_a_box_are_not_saved() {
    let mut ed = boxed();
    ed.insert_embed(img()).unwrap();
    ed.backspace(false);
    let files = archive_files(ed.root()).unwrap();
    assert!(!files.keys().any(|name| name.contains("image")));
}

#[test]
fn text_comes_in_without_tabs_or_carriage_returns() {
    let (text, clean) = ("a\r\n\tb\rc\n\n", "a\n  b\nc\n\n");
    let doc = Document::from_plain_text(text);
    assert_eq!(doc.text().to_string(), clean);

    let mut ed = Editor::default();
    ed.paste_plain(text);
    assert_eq!(ed.root().text().to_string(), clean);

    // In a saved document too, where the text has snips.
    ed.insert_embed(img()).unwrap();
    let mut files = archive_files(ed.root()).unwrap();
    let saved = files.get_mut("text.txt").unwrap();
    *saved = String::from_utf8(saved.clone())
        .unwrap()
        .replace('\n', "\r\n")
        .into_bytes();
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let doc = folder::load(dir.path(), &EmbedRegistry::with_builtins()).unwrap();
    assert_eq!(doc.text(), ed.root().text());
}

#[test]
fn caret_moves_by_grapheme() {
    let mut ed = Editor::new(Document::from_plain_text("e\u{301}👩‍👩‍👧\nz"));
    let mut stops = vec![0];
    while ed.selection().head < ed.root().len_chars() {
        ed.move_right(false, false);
        stops.push(ed.selection().head);
    }
    assert_eq!(stops, [0, 2, 7, 8, 9]);
    let mut back = vec![9];
    while ed.selection().head > 0 {
        ed.move_left(false, false);
        back.push(ed.selection().head);
    }
    back.reverse();
    assert_eq!(back, stops);
}

#[test]
fn combining_mark_after_an_embed_does_not_merge_with_it() {
    let mut ed = Editor::default();
    ed.insert_embed(img()).unwrap();
    ed.type_text("\u{301}");
    ed.backspace(false);
    assert_eq!(ed.root().len_chars(), 1);
    ed.type_text("\u{301}");
    go(&mut ed, 0);
    ed.move_right(false, false);
    assert_eq!(ed.selection().head, 1);
}

#[test]
fn newline_keeps_indentation_and_home_toggles() {
    let mut ed = Editor::new(Document::from_plain_text("  ab"));
    go(&mut ed, 4);
    ed.newline();
    ed.type_text("c");
    assert_eq!(src(&ed), "  ab\n  c");
    ed.move_home(false);
    assert_eq!(ed.selection().head, 7);
    ed.move_home(false);
    assert_eq!(ed.selection().head, 5);
}

#[test]
fn word_movement_and_selection() {
    let mut ed = Editor::new(Document::from_plain_text("foo  bar(x)"));
    ed.move_right(true, false);
    assert_eq!(ed.selection().head, 3);
    ed.move_right(true, false);
    assert_eq!(ed.selection().head, 8);
    ed.backspace(true);
    assert_eq!(src(&ed), "foo  (x)");
    ed.select_word(Pos::new(vec![], 1));
    assert_eq!(ed.selection().range(), 0..3);
    Editor::default().select_word(Pos::default());
    Editor::default().select_line(Pos::default());
}

#[test]
fn select_all_widens_from_box_to_root() {
    let mut ed = boxed();
    ed.select_all();
    assert_eq!(
        (ed.selection().path.len(), ed.selection().range()),
        (1, 0..1)
    );
    ed.select_all();
    assert_eq!(
        (ed.selection().path.len(), ed.selection().range()),
        (0, 0..5)
    );
}

#[test]
fn exported_paths_follow_the_archive_through_boxes() {
    let mut doc = Document::new();
    let mut inner = Document::new();
    let image = inner.insert_embed(0, img()).unwrap();
    let outer = doc
        .insert_embed(0, Box::new(NestedEditor::new(inner)))
        .unwrap();
    let text = export(&doc, &ctx()).unwrap().text;
    let path = &format!("snips/{}/snips/{}/image.png", outer.hex(), image.hex());
    assert_eq!(text, format!("(bitmap/file \"{path}\")"));
    let files = archive_files(&doc).unwrap();
    assert_eq!(files[path], b"PNG bytes");
    assert!(String::from_utf8_lossy(&files["view.html"]).contains(path));
}

#[test]
fn images_copy_as_a_placeholder_in_plain_text() {
    let mut ed = Editor::default();
    ed.insert_embed(img()).unwrap();
    ed.select_all();
    assert_eq!(ed.copy(&ctx()).unwrap().plain, "\u{FFFC}");
}

#[test]
fn undoing_to_the_saved_document_counts_as_unmodified() {
    let mut ed = Editor::new(Document::from_plain_text("x"));
    assert!(!ed.is_modified());
    ed.type_text("a");
    assert!(ed.is_modified());
    ed.mark_saved();
    assert!(!ed.is_modified());
    ed.type_text("b"); // mustn't join the step before it
    assert!(ed.is_modified());
    ed.undo();
    assert!(!ed.is_modified());
    ed.undo();
    assert!(ed.is_modified());
    ed.redo();
    assert!(!ed.is_modified());

    // As many steps as when saved, but different ones.
    ed.undo();
    ed.type_text("c");
    assert!(ed.is_modified());
    ed.mark_saved();
    assert!(!ed.is_modified());
}

/// Random editing, then undo everything and redo everything.
#[test]
fn undo_and_redo_restore_every_state() {
    let mut seed = 12345u32;
    let mut rand = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % n) as usize
    };
    for _ in 0..50 {
        let mut ed = Editor::new(Document::from_plain_text("one two\nthree\n"));
        let start = save(ed.root());
        let mut saved = start.clone();
        for _ in 0..120 {
            let extend = rand(3) == 0;
            match rand(14) {
                0 | 1 => ed.type_text("ab c"),
                2 => ed.newline(),
                3 => ed.backspace(rand(4) == 0),
                4 => ed.delete(false),
                5 => ed.insert_box().unwrap(),
                6 => drop(ed.insert_embed(img()).unwrap()),
                7 | 8 => ed.move_left(false, extend),
                9 => ed.move_right(rand(2) == 0, extend),
                10 => ed.move_doc_edge(rand(2) == 0, extend),
                11 => {
                    if let Some(c) = ed.copy(&ctx()) {
                        ed.move_right(false, false);
                        ed.paste_rich(&c.rich, &EmbedRegistry::with_builtins())
                            .unwrap();
                    }
                }
                12 => ed.undo(),
                _ => drop(ed.exit_box()),
            }
            if rand(15) == 0 {
                ed.mark_saved();
                saved = save(ed.root());
            }
            assert!(ed.is_modified() || save(ed.root()) == saved);
        }
        let end = save(ed.root());
        while ed.can_undo() {
            ed.undo();
        }
        assert_eq!(save(ed.root()), start);
        while ed.can_redo() {
            ed.redo();
        }
        // If the run ended on an undo, redoing everything overshoots.
        while save(ed.root()) != end {
            assert!(ed.can_undo(), "the final state is somewhere in the history");
            ed.undo();
        }
    }
}

#[test]
fn replacing_the_document_is_visible_and_resets_history() {
    let mut ed = boxed();
    let (revision, generation) = (ed.revision(), ed.generation());
    ed.set_document(Document::from_plain_text("new"));
    assert!(ed.revision() != revision && ed.generation() != generation);
    assert!(!ed.can_undo() && ed.selection() == &Selection::default());
    assert_eq!(src(&ed), "new");
}

#[test]
fn names_become_characters() {
    let mut ed = boxed();
    ed.type_text(" \\lambda");
    ed.complete_name();
    assert_eq!(src(&ed), "(f x λ)");
    // One step to undo, and the caret is after the character.
    ed.type_text("y");
    assert_eq!(src(&ed), "(f x λy)");
    ed.undo();
    ed.undo();
    assert_eq!(src(&ed), "(f x \\lambda)");
    ed.redo();
    assert_eq!(src(&ed), "(f x λ)");

    // Several names start like this, so it takes two steps.
    ed.type_text("\\subs");
    ed.complete_name();
    assert_eq!(src(&ed), "(f x λ\\subset)");
    ed.complete_name();
    assert_eq!(src(&ed), "(f x λ⊂)");
}

#[test]
fn other_text_is_left_alone() {
    // The second has a backslash that's too far back.
    for text in ["lambda", "\\lambda and more than that", "\\", "\\zzz", ""] {
        let mut ed = Editor::new(Document::from_plain_text(text));
        ed.move_doc_edge(true, false);
        ed.complete_name();
        assert_eq!(src(&ed), text);
        assert!(!ed.can_undo());
    }
    // Nor does it look outside the box, or replace a selection.
    let mut ed = Editor::new(Document::from_plain_text("\\lambda"));
    ed.move_doc_edge(true, false);
    ed.move_left(false, true);
    ed.complete_name();
    assert_eq!(src(&ed), "\\lambda");
    ed.move_doc_edge(true, false);
    ed.insert_box().unwrap();
    ed.complete_name();
    assert_eq!(src(&ed), "\\lambda");
}

#[test]
fn a_document_is_pasted_in_one_step() {
    let source = boxed();
    let mut ed = Editor::new(Document::from_plain_text("ab"));
    ed.move_right(false, true);
    ed.paste_document(source.root()).unwrap();
    assert_eq!(src(&ed), "(f x)b");
    ed.undo();
    assert_eq!(src(&ed), "ab");
    ed.redo();
    assert_eq!(src(&ed), "(f x)b");
}
