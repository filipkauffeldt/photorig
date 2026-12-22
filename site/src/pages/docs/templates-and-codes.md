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

Templates can also optionally set a star rating, color label, or tag mark, and can contain [variables](/docs/variables) and code replacement tokens that expand when the template is applied.

### Caption start rules

When you focus the caption box (<kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="I" data-mac="I">I</kbd>) or step into the next photo's caption (<kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="→" data-mac="→">→</kbd>), PhotoRig skips matching prefixes at the start of the caption and places the cursor after them.

Add and edit rules in **Settings → Metadata → Caption start**. Each rule is either **Text** or **Pattern**.

| Kind | Behavior |
| --- | --- |
| Text | Matches exact, case-sensitive literal text at the start of the caption. Special characters match literally. |
| Pattern | Matches a regular expression (Rust `regex` syntax) anchored to the start of the caption. You do not need to write `^`, and multiline flags like `(?m)^` still only match at the start. |

PhotoRig ships with one default **Pattern** rule:

```text
\d{6}(\d{2})?
```

In this regex, `\d{6}` matches six consecutive digits (such as `261201`), and `(\d{2})?` matches two optional extra digits so eight-digit dates (such as `20261201`) also match. PhotoRig skips any spaces, tabs, or line breaks after the match. For `20261201 Fans arrive`, the cursor lands right before `Fans`.

A few matching rules keep prefixes from matching mid-word:

- A match only counts when whitespace or the end of the caption follows it, unless the rule ends with whitespace, punctuation, or a symbol. A **Text** rule for `EXCLUSIVE` skips the prefix in `EXCLUSIVE Fans` (landing the cursor before `Fans`), but does not match `EXCLUSIVELY` or `EXCLUSIVE: Fans`. A rule for `EXCLUSIVE:` skips the prefix in both `EXCLUSIVE: Fans` and `EXCLUSIVE:Fans`, landing the cursor before `Fans` in each.
- Rules stack in any order and repeat until nothing else matches. With both `\d{6}(\d{2})?` and `EXCLUSIVE:`, both `20261201 EXCLUSIVE: Fans` and `EXCLUSIVE: 20261201 Fans` place the cursor before `Fans`.
- When several rules match at the same spot, the longest match wins regardless of row order.
- Settings shows a live preview of where the cursor lands on the current photo's caption. If a regex pattern is invalid, PhotoRig flags that row and skips it while running the remaining rules.

Hover a row and click the icon on the right to copy a rule value, then paste it into **Settings → Metadata → Caption start**.

<div data-copy-column="1">

| Kind | Value | Skips |
| --- | --- | --- |
| Pattern | `\d{6}(\d{2})?` | `261201 ` or `20261201 ` |
| Pattern | `\d{4}-\d{2}-\d{2}` | ISO dates like `2026-12-01 ` |
| Text | `EXCLUSIVE:` | Exact `EXCLUSIVE:` prefix |
| Pattern | `(?i)(exclusive\|embargo):` | Case-insensitive `EXCLUSIVE:` or `Embargo:` |
| Pattern | `[A-ZÅÄÖ ,]+ -` | Wire datelines like `STOCKHOLM, SWEDEN - ` |

</div>

## Code replacements

Code replacements let you type short codes (such as player jersey numbers or team abbreviations) and expand them into full names and titles.

### File format

PhotoRig reads standard tab-delimited text files (`.txt`, `.tsv`, or any plain text file using tab separators), matching Photo Mechanic's format:

- Each line contains a code followed by a tab character (`\t`) and one or more replacement columns.
- Lines starting with `//` are treated as comments and ignored, except the [Hot Codes](#hot-codes) lines. A trailing column starting with `//` is also ignored as a comment.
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

Wrap a code in the delimiter (`=` by default) while typing in a metadata field:

- `=23=` expands to the first replacement column: `Jane Doe (23)`
- `=23#2=` selects the second replacement column: `Jane Doe`
- `=23#3=` selects the third replacement column: `#23 Jane Doe`

In the **Caption** field, known codes expand as soon as you type the closing `=`. Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd> right after an expansion to remove the replacement and collapse any doubled space.

In any metadata field, press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Space" data-mac="Space">Space</kbd> or leave the field to expand codes and [variables](/docs/variables). Codes expand before variables, so a replacement can contain `{variable}` tokens. PhotoRig leaves unresolved codes or variables in place and lists them below the field.

Press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="Space" data-mac="Space">Space</kbd> to open the code replacements viewer and inspect loaded entries.

## Hot Codes

A code file can also say which of a photo's variables to look up. `[name]` in a template, a caption or a file name then becomes that photo's own value, so one template captions and sorts the pictures of every photographer. The lines are Photo Mechanic's, with a tab between the parts.

```
// Look up the camera's serial number, then the first three characters of the file name
//==	{serial}
//==	{fbas:0,3}
// A name for each replacement column, in order
//##	full	last	title	editor
// Used when no lookup finds a row
//??	Unknown	Other		E
6012345	Alex Example	Example	Photographer	A
JDX	Jane Doe	Doe	Photographer	B
```

A photo from camera `6012345` gets `Alex Example` for `[full]`. A file named `JDX_0001.NEF` from another camera gets `Jane Doe`. Any other photo gets `Unknown` for `[full]` and nothing for `[title]`.

| Line | Meaning |
| --- | --- |
| `//==` | One lookup, written with [variables](/docs/variables). What it expands to is used as a code. Lookups are tried in file order and the first that has a row wins; one that expands to nothing, or holds an unknown variable, is skipped. |
| `//##` | The names of the first, second, third replacement column and so on. |
| `//??` | Defaults, in the same order, for when no lookup finds a row. A default may be blank, may hold variables, and may offer alternatives: `{byline}\|Unknown` takes the first that is not empty. |
| `//$$` | Starts a namespace. Names declared after `//$$` and `second` are written `[second.full]` and use only that namespace's lookups and defaults. Rows are shared by all. |

- A row that lacks a name's column, or leaves it empty, gives nothing rather than the default.
- Names ignore case. Brackets around anything no file declares, such as `[sic]`, stay as typed.
- With several code files, a name declared again in the same namespace takes its column and default from the later file, and the namespace's lookups are tried in file order.
- Hot codes expand first, then codes, then variables: `=backup[last]=` looks up the code `backupExample`, and a replacement may hold variables. Codes inside a replacement expand in templates and metadata fields, not in file names. Text read from a photo is never expanded again.
- They work in templates, metadata fields, ingest **Subfolder** and **Rename**, batch rename, export and upload names. Only a `/` typed in **Subfolder** starts a folder, as in `[editor]/{date}`. A `/` or `\` inside a value becomes `_`, except in batch rename, which leaves such a photo under its old name and says so.
- During ingest, `{folder}` and `{fbas}` inside a `//==` lookup mean the folder and file name on the card, while written in a template they mean the destination.
- In ingest **Subfolder** and **Rename**, a lookup can use what the camera wrote in the file's header, such as the serial number, but not caption fields.

The code replacements viewer lists every declared name with the current photo's value. Choosing one pastes `[name]`.
