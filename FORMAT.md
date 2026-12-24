# The embeditor file format, version 1

A document is text with *snips* embedded in it: images, boxes of nested code,
and so on. Without the editor you can still read everything in it.

A document takes one of three forms:

| Form | Use |
|---|---|
| Plain text file | Any document with no snips. It's an ordinary source file. |
| Zip archive, `.mbdz` | A document with snips, as a single file for sharing. |
| Folder | The archive's contents unpacked, for version control. |

A program can tell a zip from plain text by its first four bytes, `PK\x03\x04`.
It should go by those, not by the name. To unpack a `.mbdz` file with a program
that only accepts `.zip`, rename it.

## Contents

```text
embeditor.json                 {"format": "embeditor", "version": 1}
text.txt                       the text
snips/F3A91-cat/snip.json      what one snip is
snips/F3A91-cat/image.png      a file belonging to it
snips/10C204/snip.json
snips/10C204/text.txt          a box's text
snips/10C204/snips/F71D8/...   a snip inside that box
view.html                      a read-only rendering
embeditor-images.rkt           in some Racket programs, a helper for loading images
```

**`text.txt`** is UTF-8. Each snip is a single character from Unicode's
supplementary private-use areas: U+F0000 to U+FFFFD, or U+100000 to U+10FFFD.
These will never be assigned a standard meaning. An editor must replace any
that arrive in ordinary typed or pasted text (we use U+FFFD).

**`snips/<hex>/`** or **`snips/<hex>-<name>/`** holds the snip for the
character with that code point, in uppercase hex. Every such character in the
text must have exactly one folder. Numbers mean nothing beyond matching text
to folder. A program adding a snip should pick an unused number at random, so
that two people adding snips to copies of the same document are unlikely to
pick the same one.

The name is optional, and only for people: programs match folders by number
alone, so two snips can share a name, and you can rename a folder by hand.
Names have at most 60 characters, all of them ASCII letters, digits, `_`, or
`-`. A program may change a name that breaks these rules, but should otherwise
keep it.

**`snip.json`** has a `kind` and, optionally, `data`, whose shape depends on
the kind. All other files in the folder also belong to the kind. A program
that doesn't know a kind must keep its `data` and files unchanged when saving.

**`view.html`** is regenerated on each save and ignored on loading. It links
to the images beside it, so unpack the zip before opening it.

**`embeditor-images.rkt`** is also regenerated and ignored. It's present if the
text is a Racket program with images, in a language that can use it. Programs
exported from the document require it, and it finds the images beside it.

Files not described here are ignored. A program that reads a `version` it
doesn't know should refuse the file.

## Kinds

| `kind` | `data` | Files | Meaning in source code |
|---|---|---|---|
| `image` | `file`, `mime`, and display `width` and `height` in pixels | the image, unmodified | an expression that loads the file |
| `comment` | none | the same as `editor` | a comment |
| `editor` | none | `text.txt` and `snips/`, exactly as at the top level | the code inside it |
| `text-block` | none | `text.txt` | a string literal |

An image's folder can have other files, which programs should keep. Two are
defined:

- `drawing.rktd` describes an image made with Racket's `2htdp/image`, as Racket
  itself saves it. The image beside it is only a picture of that, for programs
  other than Racket.
- `copy.png` is the same image as a PNG, at its natural size. Racket can only
  load PNG, JPEG, GIF, and BMP files, so exported Racket programs use the copy
  of any other kind, such as SVG. A program that inserts one should add a copy,
  and one that replaces the image must replace or remove the copy.

Files converted from DrRacket can also have the kinds `racket-xml`,
`racket-code`, and `racket-text` (boxes, with files like `editor`),
`racket-image` and `racket-image-file` (images that couldn't be converted), and
`wxme` (anything else, with its class and the original data). None of these has
a settled meaning yet.

## Folders

A folder may contain other files, such as a README or `.git`. A program saving
to one must leave them alone, removing only files in snips' folders that are
no longer in use. A new folder gets a `.gitignore` listing `view.html`.

Two branches that each add a snip could still choose the same number for it,
though random numbers make that rare. Git then reports conflicts within that
snip's folder or, if the names differ, leaves two folders with that number,
which programs should refuse to load. One of the two snips has to be
renumbered by hand, in both the folder name and the text.

## Reading files safely

Archives may come from strangers. Reject names with `..`, `.`, or empty parts,
backslashes, or colons; limit the total unpacked size and the nesting depth;
and in folders, don't follow symbolic links.
