# embeditor

A code editor with embedded snips, like DrRacket's, in Rust. It should work both
as a native app and embedded in a web page. Read `README.md` for the design and
crate layout, and `FORMAT.md` for the file format.

## Commands

```bash
cargo test -p embeditor-core
cargo test -p embeditor-demo-dioxus --features desktop    # opening and saving
cargo clippy --workspace --all-targets --target wasm32-unknown-unknown
cargo fmt --all
cd crates/demo-dioxus && dx serve --platform web       # or --platform desktop
cd crates/demo && trunk serve          # the old Leptos demo, port 8087
```

## Decisions

Made by the maintainer:
- Dioxus for the interface, in the browser and (with Dioxus desktop, not Tauri)
  in a native window. The port from Leptos is under way:
  `embeditor-leptos` and `demo` go once `embeditor-dioxus` does all they do.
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
- The desktop app would open and save folders; the web version would use zips.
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

## The Dioxus version

- **Same code on both platforms**, so no `web-sys`: on the desktop, Rust runs
  outside the page. What must happen in the page is in `page.js`, which talks to
  Rust through `eval`. Rust can't answer page events in time, so `page.js`
  decides alone whether to cancel them.
- **All input goes through one ordered queue.** Jobs that measure the page wait
  until `data-ack` shows that Rust has handled everything sent before.
- **The selection reaches the page as attributes** of `.em-content`, in the same
  update as the text. A `MutationObserver` then draws the caret.
- **Speed** (optimized, this Linux machine, 2026-12-23): Rust's reply takes about
  1 ms on the desktop, 4 ms with 2,000 lines. Desktop updates are then applied at
  the next screen refresh.
- **Copying takes a round trip.** The clipboard can only be filled during a copy
  event, so `page.js` asks Rust for the clip, then starts a copy itself. The
  queue waits meanwhile, so a cut deletes only what was copied.
- **Images are sent to the page once each**, by key (`image.rs`), not in the
  elements, which are redrawn on every edit to their line.
- **Desktop saving** (`demo-dioxus/src/folder.rs`): a source file opened on its
  own is never turned into a zip; once it has snips, Save asks for a folder.
  *Save as* only accepts an empty folder.
- **Tested** on Linux with real keys and clipboard, in Chrome, Firefox, and the
  desktop app. Not yet tried: input methods, the desktop's file dialogs, Safari,
  Windows, and macOS. (Firefox's headless clipboard drops our format; a real
  window doesn't.)
- **Left to do:** remove the Leptos crates and rewrite the README. Neither
  version warns about unsaved changes.

## Things to know

Those about Leptos and `geometry.rs` apply only to the old version.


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
the editor. It now comes after the rest of the Dioxus port. The README, which still
describes the Leptos version, lists everything not done.
