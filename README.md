# embeditor

A code editor whose text can contain *snips*, in the manner of DrRacket:
images, and boxes that hold more code, nested as deep as you like. It's
written in Rust, with a Leptos interface that compiles to WASM.

This is a prototype.

## Try it

```bash
cd crates/demo && trunk serve --open
```

Run the core's tests with `cargo test -p embeditor-core`.

| Key | Action |
|---|---|
| Arrows | Move, going into and out of boxes |
| Ctrl+arrows | Move by word |
| Escape | Leave the current box. In the outermost document, let the next Tab leave the editor |
| Backspace in an empty box | Remove the box |
| Ctrl+A | Select the box's contents, then the enclosing document |
| Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y | Undo, redo |

You can paste images. *Insert box* puts the selection inside the new box.

## Layout

| Crate | Contents |
|---|---|
| `embeditor-core` | Documents, editing, undo, files, and export. No interface code. |
| `embeditor-leptos` | The `<EditorView/>` component. |
| `demo` | A page showing the editor, the exported source, and the saved file's contents. |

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
- **The browser never edits the page.** One hidden textarea takes all input,
  and we draw the caret and selection.
- **Files** are plain text, or a zip when there are snips. The same contents
  can be kept as a folder for Git. See [FORMAT.md](FORMAT.md).

To convert between the zip and the folder:

```bash
cargo run -p embeditor-core --example convert -- program.zip program/
```

## Adding a kind of snip

Implement `Embed`, register a loader in `EmbedRegistry`, and add a case to
`embed_view` in `crates/embeditor-leptos/src/view.rs`. Host programs can't yet
supply their own views or registries to the component.

## Not done yet

- Syntax highlighting, bracket matching, and language-aware indentation.
- A desktop app (Tauri), which would open and save folders. In the browser you
  can only open and save zips and plain text.
- A custom element for embedding in pages not written with Leptos.
- Drawing only the visible lines; every line is in the page now, so very large
  files will be slow.
- Touch selection, screen reader support, line wrapping, and right-to-left text.
