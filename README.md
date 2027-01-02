# embeditor

A code editor whose text can contain *snips*, in the manner of DrRacket:
images, and boxes that hold more code, nested as deep as you like. It's
written in Rust with [Dioxus](https://dioxuslabs.com), and the same code runs
in a web page and in a desktop app.

This is a prototype.

## Try it

You need the Dioxus command-line tool, `dx`, version 0.7.

```bash
cd crates/demo
dx serve --platform web
dx serve --platform desktop
```

The web version opens and saves plain text files and `.mbdz` files, which are
zips. The desktop version opens those too, and keeps documents with snips as
folders, which suit Git. Both ask before discarding unsaved changes. Opening or
pasting text turns each tab into two spaces.

| Key | Action |
|---|---|
| Arrows | Move, going into and out of boxes |
| Ctrl+arrows | Move by word |
| Escape | Leave the current box. In the outermost document, let the next Tab leave the editor |
| Backspace in an empty box | Remove the box |
| Ctrl+A | Select the box's contents, then the enclosing document |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste. Other programs get plain code. You can paste images. Copies from DrRacket keep their images and boxes in the desktop app on Linux, but not in a browser, which can't see them |
| Ctrl+S | Save |
| Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y | Undo, redo |
| Ctrl+plus, Ctrl+minus, Ctrl+0 | Larger, smaller, or normal text. In a browser, these zoom the page, and the buttons change only the text |
| `\lambda`, then Alt+\ | λ. The names are DrRacket's and more of LaTeX's, listed in `crates/embeditor-core/src/names.rs`. The start of a name is enough if only one fits. Also `\R` or `\bR` for ℝ, `\^2` for ², `\_1` for ₁, and `\frac12` for ½ |

On a Mac, use Command instead of Ctrl. *Insert box* puts the selection inside
the new box.

## Programs from DrRacket

DrRacket saves programs with images or boxes in its own format, WXME. *Open
file* converts these, and saving makes a new copy. To convert many at once,
into a folder for each:

```bash
cargo run --release -p embeditor-wxme -- -o converted/ homework/
```

Add `--zip` for `.mbdz` files instead, or `--program` to also put a
`program.rkt` in each folder, which Racket can run. It isn't updated if you edit
the document later, and any other files the program requires must be copied
there. The originals are never changed.

| In DrRacket | Here |
|---|---|
| Images | The original image file |
| Images made with `2htdp/image` | An SVG to look at, with Racket's own description beside it as `drawing.rktd` |
| Comment boxes, boxes of code, text boxes | The same |
| Fractions | Text, like `1/3` |
| XML and Racket boxes | Kept, but shown only as a label |
| Anything else | Kept as it was in the file, and shown only as a label |

Fonts and colors are dropped. Very old files (before version 8 of WXME) must
first be opened and saved in a current DrRacket. There's no way to convert back
to WXME.

An exported program loads its images with `embeditor-images.rkt`, which is saved
with the document. Those made with `2htdp/image` are rebuilt exactly, so tests
like `check-expect` treat them as they did the originals. This works in
`#lang racket` and the teaching languages.

## Use it in a Dioxus app

```rust
let editor = use_signal(|| Editor::new(Document::from_plain_text("(+ 1 2)")));
rsx! {
    EditorView { editor, language: "racket" }
}
```

Read the signal to follow changes, and write to it to run commands such as
`undo`. The component fills its container, so give that a height. `language`
decides what images and other snips become when code is copied to another
program. To color the text, also pass a `colorer`, which holds a function that splits it
into tokens. For Racket, that's `Colorer(racket_lexer::tokens)`, from the
`rust-racket` project.

## Layout

| Crate | Contents |
|---|---|
| `embeditor-core` | Documents, editing, undo, files, and export. No interface code. |
| `embeditor-wxme` | Converts DrRacket's files: a library, and the command `embeditor-convert`. |
| `embeditor-dioxus` | The `EditorView` component, and buttons for opening and saving files. |
| `demo` | An app showing the editor, the exported source, and the saved file's contents. |

`embeditor-core` began as a copy of `eddy-core`, from the `eddy` project.

## How it works

- **A snip is one character.** Each is a private-use code point standing for an
  object in the document's table, so movement, selection, and deletion treat it
  like any other character.
- **Boxes are documents.** The cursor's position is a path of boxes plus an
  index. A selection stays within one document: dragging across a box's edge
  selects the whole box.
- **One undo history covers all boxes.** Deleted snips stay in the table so
  that undo can bring them back under the same id.
- **Colors come from splitting the text into tokens**, without parsing it. The
  program using the editor supplies the function that does so: see
  `crates/embeditor-core/src/syntax.rs`. Each box is colored on its own. Brackets
  are paired from the tokens too, for their colors and for the shading when the
  cursor is next to one.
- **The browser never edits the page.** One hidden textarea takes all input,
  and we draw the caret and selection.
- **Rust holds the document; a script handles the page.** In a desktop app,
  Rust runs outside the page and can't measure it. So `page.js` takes input,
  measures text, and draws the caret, exchanging messages with Rust. The web
  version works the same way.
- **Files** are plain text, or a zip (`.mbdz`) when there are snips. The same
  contents can be kept as a folder for Git. See [FORMAT.md](FORMAT.md).

To convert between the zip and the folder:

```bash
cargo run -p embeditor-core --example convert -- program.mbdz program/
```

## Adding a kind of snip

Implement `Embed`, register a loader in `EmbedRegistry`, and add a case to
`EmbedView` in `crates/embeditor-dioxus/src/view.rs`. Host programs can't yet
supply their own views or registries to the component.

## Not done yet

- Language-aware indentation.
- Making comment boxes in the editor. They only come from converted files.
- Naming boxes from the editor. For now, rename the box's folder.
- A way to embed the editor in pages not written with Dioxus.
- Pasting images and boxes from DrRacket in a browser, and in the desktop app on
  Windows and macOS. For browsers, DrRacket would need a script that copies them
  in a form that pages can read.
- A scroll bar that's always there, for moving through long files quickly.
- Drawing only the visible lines; every line is in the page now, so files of
  thousands of lines are slow on older computers.
- Touch selection, screen reader support, line wrapping, and right-to-left text.
- Testing on Windows, macOS, and Safari, and with input methods. So far it has
  been tested on Linux, in Chrome, Firefox, and the desktop app.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The fonts in `crates/embeditor-dioxus/fonts` are parts of Google Sans Code, Noto
Sans Mono, Roboto Mono, and JuliaMono, under the SIL Open Font License 1.1, and
of DejaVu Sans Mono, under the Bitstream Vera and Arev licenses. The license and
copyright of each are beside it.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this work by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
