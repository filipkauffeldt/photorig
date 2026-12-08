---
layout: ../../layouts/Doc.astro
title: Templates and code replacements
description: Use XMP metadata templates and tab-delimited code replacement files in PhotoRig, compatible with Photo Mechanic.
---

PhotoRig is compatible with Photo Mechanic IPTC templates (`.xmp`) and tab-delimited code replacement files, both during ingest and while captioning in the library.

## IPTC templates

Open **Settings → Metadata** to pick an active template, click **Edit** to create or edit templates in the built-in template editor, or press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="T" data-mac="T">T</kbd> in the library to apply a template to the current selection.

### Supported formats

- **XMP templates (`.xmp`):** Compatible with Photo Mechanic IPTC templates, so you can open and apply your existing `.xmp` templates directly or create new ones in PhotoRig's template editor.
- **TOML templates (`.toml`):** PhotoRig's plain-text template format.

Templates saved inside PhotoRig are stored in the `templates` folder inside your configuration directory, and you can also browse to templates saved anywhere on disk.

### Field apply modes

Each field in a template has an apply mode controlling how it interacts with existing metadata:

| Mode | Behavior |
| --- | --- |
| Replace | Overwrites the field with the template value. Leaving a Replace field blank clears existing text. |
| Fill empty | Writes the value only when the field is currently empty. |
| Append | Appends to existing text, or merges into list fields like Keywords without duplicating entries. |

Templates can also optionally set a star rating, color label, or tag mark, and can contain variables and code replacement tokens that expand when the template is applied.

### Caption start rules

In **Settings → Metadata → Caption start**, you can add **Text** or **Pattern** rules that match standard datelines or boilerplate prefixes at the start of a caption. When you focus the caption box (<kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="I" data-mac="I">I</kbd>), PhotoRig places the cursor right after the matched prefix so you can start typing immediately.

## Code replacements

Code replacements let you type short codes (such as player jersey numbers or team abbreviations) and expand them into full names and titles.

### File format

PhotoRig reads standard tab-delimited text files (`.txt`, `.tsv`, or any plain text file using tab separators), matching Photo Mechanic's format:

- Each line contains a code followed by a tab character (`\t`) and one or more replacement columns.
- Lines starting with `//` are treated as comments and ignored. A trailing column starting with `//` is also ignored as a comment.
- UTF-8, UTF-16 (LE and BE), and Windows-1252 encodings are decoded automatically.

```
// Home roster
23	Jane Doe (23)	Jane Doe	#23 Jane Doe
7	Alex Rivera (7)	Alex Rivera
fc	FC Example	// club name
```

### Loading code replacement files

Open **Settings → Metadata** and click **Add** next to **Code files** to attach one or more `.txt` or `.tsv` files. Multiple files are merged in order, so if the same code appears in more than one file, the later file takes precedence.

### Expanding codes

Wrap a code in the delimiter (`=` by default) while typing in any metadata field:

- `=23=` expands to the first replacement column: `Jane Doe (23)`
- `=23#2=` selects the second replacement column: `Jane Doe`
- `=23#3=` selects the third replacement column: `#23 Jane Doe`

Press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Space" data-mac="Space">Space</kbd> to expand codes in the active field, or press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="Space" data-mac="Space">Space</kbd> to open the code replacements viewer and inspect loaded entries.
