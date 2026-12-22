---
layout: ../../layouts/Doc.astro
title: Captioning and metadata
description: Caption photo sequences from the keyboard, copy and paste IPTC fields, and run find and replace across photos.
---

The metadata sidebar on the right shows camera info, a histogram, and editable IPTC fields for the active photo. PhotoRig saves edits to `<basename>.xmp` sidecars for RAW files without touching the RAW file, and embeds XMP and IPTC-IIM metadata inside JPEGs, including the companion JPEG of a RAW + JPEG pair.

## Metadata panel

At the top of the panel, info rows show File, Size, Taken, Camera, Lens, Exposure, Focal, Rating, and a histogram with highlight and shadow clipping marks. You can hide individual rows in **Settings → Display → Info**.

The **Caption** group (Caption, Keywords, Headline, and Object name) stays open. **Credits**, **Location**, and **Event / job** fold closed on click and display any populated values on their collapsed header line. When several photos are selected, fields show their shared value or **Differs**.

If an edit cannot be written, for example because a drive is full or unplugged, PhotoRig keeps it and shows that it is not saved. **Retry** writes it again, and so does the next edit of the same photo. Copying, sending and exporting try to write it first. If it still is not saved, the copy or send fails that photo and the export stops there. Quitting with unsaved edits asks first.

## Captioning a sequence

You can caption a run of photos without touching the mouse:

1. With one photo selected, press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="I" data-mac="I">I</kbd> to focus **Caption**. If the metadata sidebar is hidden, PhotoRig opens it first. The cursor skips any matching [caption start rules](/docs/templates-and-codes#caption-start-rules).
2. Type your caption. In the **Caption** field, known [code replacements](/docs/templates-and-codes#code-replacements) like `=23=` expand as soon as you type the closing `=`.
3. Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd> right after an expansion to remove the replacement and collapse any doubled space.
4. Press <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> + <kbd data-windows="0" data-mac="0">0</kbd> to <kbd data-windows="5" data-mac="5">5</kbd> to rate the photo while keeping focus in the text box.
5. Press <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="→" data-mac="→">→</kbd> or <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="←" data-mac="←">←</kbd> to save, expand any remaining codes or [variables](/docs/variables), move to the next or previous photo, and focus the same field ready to type.
6. Press <kbd data-windows="Esc" data-mac="Esc">Esc</kbd> to leave the field and return to culling shortcuts.

## Keywords

Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="K" data-mac="K">K</kbd> to focus the inline keyword input. Press <kbd data-windows="Enter" data-mac="↵">Enter</kbd> or leave the input to add a keyword chip without duplicates. Press <kbd data-windows="Backspace" data-mac="⌫">Backspace</kbd> in an empty input to remove the last chip, or click **✕** on any chip.

While you type in **Keywords**, PhotoRig suggests up to eight keywords used by photos in the open folders; press <kbd data-windows="↓" data-mac="↓">↓</kbd>/<kbd data-windows="↑" data-mac="↑">↑</kbd> and <kbd data-windows="Enter" data-mac="↵">Enter</kbd> or click one to add it in its original spelling. <kbd data-windows="Enter" data-mac="↵">Enter</kbd> without choosing adds exactly what you typed.

## Expanding codes and variables

Press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Space" data-mac="Space">Space</kbd> inside any metadata field to expand codes and `{variables}` immediately. Press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="Space" data-mac="Space">Space</kbd> to open the code replacements viewer and search loaded entries.

## Copy, paste, and templates

The bar pinned to the bottom of the metadata sidebar propagates IPTC fields across your selection. Copy and paste never touch capture times, EXIF camera data, filenames, ratings, labels, or tags.

| Action | Shortcut | Behavior |
| --- | --- | --- |
| Copy | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="C" data-mac="C">C</kbd> | Copies the selected IPTC field set from the active photo. Click the **⋯** half of **Copy** to choose which fields to copy. |
| Paste | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="V" data-mac="V">V</kbd> | Writes the copied fields onto every selected photo. |
| Previous | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="V" data-mac="V">V</kbd> | Applies the chosen field set from the photo immediately before the selection in the current sort order. |
| Apply template | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="T" data-mac="T">T</kbd> | Applies the active [IPTC template](/docs/templates-and-codes) to every selected photo, expanding codes and variables per photo. Click the template name to switch templates without applying. |

Every paste, **Same as previous**, and template apply is a single undo step (<kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd>) across all photos it touched.

## Find and replace

Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="H" data-mac="H">H</kbd> to find and replace metadata text across your selection, or across the visible folder when only one photo is selected.

Choose **Caption**, **Headline**, **Keywords**, or **All text fields**, and toggle **Match case** or **Whole word** as needed. PhotoRig previews the current match and its replacement inline. Use **Find next** and **Replace** to step through matches one at a time, or **Replace all** to apply every change in a single undo step. Clearing all text from a field or keyword removes it.
