# The embeditor file format, version 1

A document is text with *snips* embedded in it: images, boxes of nested code,
and so on. Without the editor you can still read everything in it.

A document takes one of three forms:

| Form | Use |
|---|---|
| Plain text file | Any document with no snips. It's an ordinary source file. |
| Zip archive | A document with snips, as a single file for sharing. |
| Folder | The archive's contents unpacked, for version control. |

A program can tell a zip from plain text by its first four bytes, `PK\x03\x04`.
No file extension has been settled on.

## Contents

```text
embeditor.json                 {"format": "embeditor", "version": 1}
text.txt                       the text
snips/F0000/snip.json          what the first snip is
snips/F0000/image.png          a file belonging to it
snips/F0001/snip.json
snips/F0001/text.txt           a box's text
snips/F0001/snips/F0000/...    a snip inside that box
view.html                      a read-only rendering
```

**`text.txt`** is UTF-8. Each snip is a single character from Unicode's
supplementary private-use areas: U+F0000 to U+FFFFD, or U+100000 to U+10FFFD.
These will never be assigned a standard meaning. An editor must replace any
that arrive in ordinary typed or pasted text (we use U+FFFD).

**`snips/<hex>/`** holds the snip for the character with that code point, in
uppercase hex. Every such character in the text must have a folder. Numbers
need not be consecutive, and mean nothing beyond matching text to folder.

**`snip.json`** has a `kind` and, optionally, `data`, whose shape depends on
the kind. All other files in the folder also belong to the kind. A program
that doesn't know a kind must keep its `data` and files unchanged when saving.

**`view.html`** is regenerated on each save and ignored on loading. It links
to the images beside it, so unpack the zip before opening it.

Files not described here are ignored. A program that reads a `version` it
doesn't know should refuse the file.

## Kinds

| `kind` | `data` | Files | Meaning in source code |
|---|---|---|---|
| `image` | `file`, `mime`, and display `width` and `height` in pixels | the image, unmodified | an expression that loads the file |
| `editor` | none | `text.txt` and `snips/`, exactly as at the top level | the code inside it |
| `text-block` | none | `text.txt` | a string literal |

## Folders

A folder may contain other files, such as a README or `.git`. A program saving
to one must leave them alone, removing only `snips/<hex>` files no longer in
use. A new folder gets a `.gitignore` listing `view.html`.

Two branches that each add a snip may choose the same number for it. Git then
reports conflicts within that snip's folder, and one of the two has to be
renumbered by hand, in both the folder name and the text.

## Reading files safely

Archives may come from strangers. Reject names with `..`, `.`, or empty parts,
backslashes, or colons; limit the total unpacked size and the nesting depth;
and in folders, don't follow symbolic links.
