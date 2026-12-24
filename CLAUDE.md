# embeditor

A code editor with embedded snips, like DrRacket's, in Rust. It should work both
as a native app and embedded in a web page. Read `README.md` for the design and
crate layout, and `FORMAT.md` for the file format.

## Commands

```bash
cargo test -p embeditor-core
cargo clippy --workspace --all-targets --target wasm32-unknown-unknown
cargo fmt --all
cd crates/demo && trunk serve          # http://localhost:8087
```

## Decisions

Made by the maintainer:
- Leptos for the interface.
- The file is a zip: the text with one private-use character per snip, plus the
  files each snip needs, unencoded. Its contents should be readable without the
  editor, and the format published so others can write handlers.
- Locally, a document is the unzipped folder, kept in Git. The zip can be
  recreated on save or open.
- New snips get random unused numbers, so that Git branches which each add snips
  rarely collide. Tests must look ids up, not assume them.
- A snip's folder is its number, then an optional name: `snips/F3A91-cat/`. Only
  the number matters for loading. A table of names in `text.txt` was rejected:
  branches would conflict in it, and the file would no longer be just the text.
  Images are named after their files. Boxes can only be named by renaming the
  folder so far; a command for it would need to be undoable.

Proposed by Claude and built, but not specifically confirmed:
- Each snip has a folder, not a single file.
- Names are limited to ASCII letters, digits, `_`, and `-`.
- Documents without snips are saved as plain text.
- `view.html` links to the images beside it, so the zip must be unpacked first.
- Tauri for the desktop app (not started). It would open and save folders; the
  web version would use zips.
- Exporting a box gives the code inside it. The demo's language is Racket.

Open:
- The file extension. `.emb` is out: Wilcom embroidery software uses it.
  `.embeditor` was suggested but not checked. The demo saves `program.zip`.
- Which language or languages to support, and which snips matter most after
  boxes and images.

## Relation to `eddy`

`embeditor-core` began as a copy of `eddy-core`, from an earlier project that has
a winit + Parley + Vello front end. The copies have diverged (nesting, undo, zip
format). Don't change `eddy` from here.

## Things to know

- **Read memos; don't just track them.** In Leptos, a memo that is only
  `.track()`ed never runs, so its dependents never update. Use `.get()`.
- **Every edit goes through `Editor::replace`**, which records undo. Embeds stay
  in their document's table after deletion because undo refers to them by id.
  Don't call `collect_garbage` on a document that has undo history.
- **Open files with `Editor::set_document`**, not by storing a new `Editor`. It
  bumps `revision` and `generation`; without that, lines with the same text and
  snip ids would keep showing the old document's snips.
- **`geometry.rs` depends on the DOM shape** described at the top of `view.rs`.
  Change them together.
- **Measuring happens in `requestAnimationFrame`**, after Leptos updates the DOM.
- **Archives are untrusted.** `check_name` and the refusal of symbolic links in
  `folder.rs` stop them from reading or writing outside their folder.

## Testing so far

The core has tests, including random edits fully undone and redone. The interface
has none. It was tried in one Chromium-based browser, with real clicks and keys
but simulated clipboard, file picking, and input-method events. Those need trying
by hand, as do Firefox and Safari.

## Next

The desktop app was recommended next, since it makes the Git folders usable from
the editor; syntax highlighting was the alternative. Not decided. The
README lists everything not done.
