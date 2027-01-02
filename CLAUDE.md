# embeditor

A code editor with embedded snips, like DrRacket's, in Rust. It should work both
as a native app and embedded in a web page. Read `README.md` for the design and
crate layout, and `FORMAT.md` for the file format.

## Commands

```bash
cargo test -p embeditor-core -p embeditor-wxme -p embeditor-dioxus
cargo test -p embeditor-dioxus --features desktop  # opening and saving
cargo clippy --workspace --all-targets --target wasm32-unknown-unknown
cargo clippy -p embeditor-demo --all-targets --features desktop
cargo fmt --all
cd crates/demo && dx serve --platform web          # or --platform desktop
```

## Decisions

Made by the maintainer:
- Dioxus for the interface, in the browser and (with Dioxus desktop, not Tauri)
  in a native window. The first commits have a Leptos version, since removed.
- The file is a zip: the text with one private-use character per snip, plus the
  files each snip needs, unencoded. Its contents should be readable without the
  editor, and the format published so others can write handlers.
- Locally, a document is the unzipped folder, kept in Git. The zip can be
  recreated on save or open.
- The zip's extension is `.mbdz` (`ZIP_EXTENSION`). A web search on 2026-12-24
  found no other use of it. Wilcom embroidery software uses `.emb`, and Moodle's
  course backups `.mbz`. Files are recognized by their contents, so documents
  named `.zip` still open.
- New snips get random unused numbers, so that Git branches which each add snips
  rarely collide. Tests must look ids up, not assume them.
- A snip's folder is its number, then an optional name: `snips/F3A91-cat/`. Only
  the number matters for loading. A table of names in `text.txt` was rejected:
  branches would conflict in it, and the file would no longer be just the text.
  Images are named after their files. Boxes can only be named by renaming the
  folder so far; a command for it would need to be undoable.
- The font for code is Google Sans Code, with Noto Sans Mono for Greek and symbols,
  which it lacks. `∑∏∫` are from Roboto Mono. Symbols that Noto lacks or makes two
  columns wide, like `∅` and `⇔`, are from DejaVu Sans Mono, or else JuliaMono, so
  every character is one column. Google Sans Code's italic and bold have the same
  widths. `make.py` draws one character itself, the combining overline U+0305, for
  the digits of a decimal that repeat, because a bar from another font lands beside
  the digit. All are part of the program (192 KB,
  `fonts/make.py`), so that it looks the same everywhere.
  `view.html` uses the reader's own font, to keep saved documents small.
- Text is 12 points. Two buttons change it, and on the desktop Ctrl+plus,
  Ctrl+minus, and Ctrl+0. In browsers those keys still zoom the page.
- Characters are entered as in DrRacket: `\lambda`, then Alt+\. The names are
  DrRacket's, plus LaTeX's that it lacks (`names.rs`), and `make.py` fails if a
  named character isn't in the fonts.
- Racket's tokens are DrRacket's, but the colors aren't: the maintainer never liked
  them, and strings and comments looked like brackets. Strings are teal, comments
  gray and italic, numbers gold and bold, booleans pink, and names plain, so
  `define` looks like any other name. Racket has priority, but other languages
  will come later. The code that finds Racket's tokens moved to
  `../rust-racket/crates/racket-lexer` on 2026-12-26. Don't depend on it here: it
  depends on `embeditor-core`. The demo colors only brackets, strings,
  numbers, booleans, and comments (`demo/src/colors.rs`).
- The brackets of a pair (`()`, `[]`, or `{}`) have the same color, by depth, as in
  VS Code. With the cursor next to one, what's inside the pair is shaded, and what's
  in each pair inside that, as in DrRacket.
- Brackets are the color of plain text, orange, green, blue, indigo, and violet, by
  depth, and then plain again. The shades are gray and pastels of the other five. A single color getting
  darker was tried first, but the brackets were too hard to tell apart.

Proposed by Claude and built, but not specifically confirmed:
- Each snip has a folder, not a single file.
- Names are limited to ASCII letters, digits, `_`, and `-`.
- Documents without snips are saved as plain text.
- `view.html` links to the images beside it, so the zip must be unpacked first.
- The desktop app opens and saves folders; the web version uses zips.
- Exporting a box gives the code inside it. The demo's language is Racket.
- Images made with `2htdp/image` are converted to SVG with Racket's description
  kept beside it. Racket can't load SVG, so its export uses the description.
- SVG, WebP, and AVIF images get a PNG copy, `copy.png`, when they're inserted,
  because Racket can't load them. The web view makes it: that needs no library
  and draws text in the computer's own fonts. An image inserted before
  2026-12-24 has none, so its exported program stops with an error.
- A bracket that opens at the start of a line has the first color, whatever is open
  above it. Otherwise, typing `(` at the top would change the colors of everything
  below. An opening bracket with no partner has its usual color, since it may only
  be unfinished. A closing one that has no partner or the wrong one is red.
- On a dark background, the shades get stronger with depth, not darker, or the
  deepest would be the hardest to see.
- Exported Racket programs load images through `embeditor-images.rkt`, a
  generated file saved with the document (`racket.rs`), because the teaching
  languages can't call what's needed. It's required on the `#lang` line, so that
  line numbers in Racket's errors still match the editor's.

Open:
- Which languages to add after Racket, and which snips matter most after boxes
  and images.

## Relation to `eddy`

`embeditor-core` began as a copy of `eddy-core`, from an earlier project that has
a winit + Parley + Vello front end. The copies have diverged (nesting, undo, zip
format). Don't change `eddy` from here.

## The interface

- **Same code on both platforms**, so no `web-sys`: on the desktop, Rust runs
  outside the page. What must happen in the page is in `page.js`, which talks to
  Rust through `eval`. Those messages can't be answered while an event is being
  handled, so `page.js` decides alone whether to cancel it.
- **`page.js` depends on the elements** described at the top of `view.rs`. Change
  them together.
- **All input goes through one ordered queue.** Jobs that measure the page wait
  until `data-ack` shows that Rust has handled everything sent before.
- **The selection reaches the page as attributes** of `.em-content`, in the same
  update as the text. A `MutationObserver` then draws the caret.
- **Speed** (optimized, this Linux machine, 2026-12-23): Rust's reply takes about
  1 ms on the desktop, 4 ms with 2,000 lines. Desktop updates are then applied at
  the next screen refresh.
- **Coloring** (`core/src/syntax.rs`): the program using the editor passes
  `EditorView` a `Colorer`. The whole document is split into tokens again
  after each edit, since one quote mark can change all that follows, and it's
  fast enough. `view.rs` gives each line its pieces, and only lines that look
  different are redrawn. A comment box's text isn't colored.
- **Brackets** are paired from the tokens (`Brackets` in `core/src/syntax.rs`), so
  a language needs nothing more for them. What to shade reaches the page as
  `data-shades` on the `.em-doc` that has the cursor, and `page.js` draws it behind
  the text. The lines aren't redrawn for it.
- **For a REPL**, as in `../rust-racket/crates/racket-app`: `EditorView`'s `on_enter`
  is called for Enter, and Shift+Enter still starts a line. `CodeText` shows text
  in the editor's font and colors, without an editor.
- **Memos that use `syntax()` must read `revision()` first**, or it may still be for
  the text before the last edit. That crashed when a shorter document replaced one.
- **Copying takes a round trip.** The clipboard can only be filled during a copy
  event, so `page.js` asks Rust for the clip, then starts a copy itself. The
  queue waits meanwhile, so a cut deletes only what was copied.
- **Pasting from DrRacket** (`demo/src/clipboard.rs`): its plain text has only a
  dot for each image, but it also copies WXME, which pages can't see. So on the
  desktop, `EditorView`'s `paste_from` asks GTK for it and converts it. Only
  written for Linux.
- **Images are sent to the page once each**, by key (`image.rs`), not in the
  elements, which are redrawn on every edit to their line.
- **Opening and saving** (`files.rs` and `folder.rs` in `embeditor-dioxus`) are
  shared by the demo and `../rust-racket`'s app. An app calls `use_files` with its
  `FileSettings`, shows `FileButtons` and `UnsavedDialog`, and passes the keys
  pressed anywhere in it to `Files::on_key`, for Ctrl+S. `on_open` runs when
  another document has replaced the old one.
- **Desktop saving:** a document without snips is saved as a text file. A source
  file opened on its own is never turned into a zip; once it has snips, Save asks
  for a folder, which must be empty.
- **The system's dialogs need the app's window as parent** (`new_dialog`), or they
  can open behind it, and the user types into the document instead. Only one is
  open at a time. Dioxus opens the one for *Open file* itself, without a parent.
- **Text is cleaned when it comes in** (`clean` in `document.rs`): opening and
  pasting turn `\r\n` and `\r` into `\n`, and a tab into two spaces. So saving a
  file from Windows changes its line breaks. Opening it doesn't count as a change.
  A language that needs tabs would need a setting.
- **Unsaved changes** (`files.rs`): `Editor::is_modified` compares the
  undo history with where it was when saved. Dioxus can't refuse to close a
  window, so with unsaved changes it's hidden and at once shown again, and a
  dialog asks. In a browser, `beforeunload` makes the browser ask.

## Converting from DrRacket

`embeditor-wxme` reads WXME, because the maintainer wants to process DrRacket
programs and our format is much easier to process. `datum.rs` reads Racket's
notation, `read.rs` the structure, and `drawing.rs` turns `2htdp/image` shapes
into SVG, following `mrlib/image-core.rkt`. Racket's `wxme-lib` is the
reference for the format. Only conversion to our format is planned.

`tests/samples/make.rkt` makes the test files, using Racket. It can also save
Racket's own pictures of the drawings to compare with ours: on 2026-12-23 the
shapes matched to within a few edge pixels, and text only roughly, since fonts
differ. A real assignment's 27 images came back equal, by Racket's `equal?`.

Teaching-language tests only run with `raco test program.rkt`, not `racket`. On
2026-12-23, exported programs in all five languages passed right answers and
failed wrong ones, and two of Racket's own test programs (140 tests) gave the
same counts before and after converting.

A converted file must never be saved over the original: on the desktop, it
opens with no place to save, so Save asks for one, and refuses to replace a file
from DrRacket.

## Things to know

- **Never hold a signal's `peek()`, `read()`, or `write()` across an `await`**,
  even as a temporary in the same statement: the next use of it panics.
  `clippy.toml` makes Clippy warn about this, but the desktop's code is only
  checked with `cargo clippy -p embeditor-demo --features desktop`, which checks
  `embeditor-dioxus`'s too.
- **Every edit goes through `Editor::replace`**, which records undo. Embeds stay
  in their document's table after deletion because undo refers to them by id.
  Don't call `collect_garbage` on a document that has undo history.
- **Open files with `Editor::set_document`**, not by storing a new `Editor`. It
  bumps `revision` and `generation`; without that, lines with the same text and
  snip ids would keep showing the old document's snips.
- **Archives are untrusted.** `check_name` and the refusal of symbolic links in
  `folder.rs` stop them from reading or writing outside their folder.

## Testing so far

The core and the desktop's saving have tests, including random edits fully undone
and redone. The interface has none in the repo, but was checked on 2026-12-23 on
Linux with temporary scripts, using real keys and clipboard, in Chrome, Firefox,
and the desktop app. (Firefox's headless clipboard drops our format; a real
window doesn't, but needs a real click first to get the focus.) The desktop app
was run on a separate display with Xephyr, so that tests can't type into other
windows.

The desktop's file dialogs were tested on 2026-12-24 with GTK's real chooser, by
giving the app its own D-Bus session, home, and `XDG_RUNTIME_DIR`. That found
two bugs that no other test could: Save crashed, and WebKit's file input covered
part of the next button.

Not yet tried: input methods, Safari, Windows, and macOS. Older Linux computers
are the main target, so speed matters. On 2026-12-24, with 2,000 lines and a
processor slowed 6 times, a letter took 80 ms to appear in Chrome, or 60 without
the colors. The demo's panes add 60 more. Typing a quote mark at the top, which
recolors everything below, took 480.

## Next

To do, as the maintainer asked:
1. Draw only the visible lines, not the whole file.
2. Give the editor a scroll bar, for moving up and down quickly. The only one now
   is the system's own (`overflow: auto` on `.em-scroll`), which on the desktop is
   thin and seems to hide when it isn't used. Once only some lines are drawn, it
   needs the height of the others, and images and boxes make lines taller.

Other candidates: indenting as DrRacket does (from the same tokens), and Copy for
Web. The README lists everything not done.

**Copy for Web** (the maintainer's idea, not started): a command in DrRacket whose
copies keep their images when pasted in a browser. Pages can't see WXME on the
clipboard, but they can read HTML, so the WXME would go inside that.
- In DrRacket: a Quickscript script, which comes with DrRacket and adds to its
  *Scripts* menu. It would set a `clipboard-client%` with the types `TEXT`, `WXME`,
  and `text/html`, the last being `<pre data-wxme="BASE64">`, so that the copy
  can still be pasted anywhere.
- In the editor: on pasting, `page.js` would look for `data-wxme` in the HTML, and
  the demo would convert it with `embeditor-wxme`.
- When text pasted in a browser seems to have lost its images, the editor should
  mention the script, so that students know to use it (the maintainer's idea).
  The sign is a paste that's only a dot, or a dot where the maintainer's students
  wouldn't write one: anywhere but in a number or a string. Claude suggests also
  allowing dots in comments, which end sentences, and `...`, which templates use.
  The text should still be pasted, and nothing said if `data-wxme` is there.
- Tried on 2026-12-24 on Linux: a program's 1.49 MB of WXME reached a page
  unchanged in Chrome and Firefox. Not tried: Safari, and Windows and macOS,
  which have other names for the HTML format.
