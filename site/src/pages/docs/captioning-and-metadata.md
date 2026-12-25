---
layout: ../../layouts/Doc.astro
title: Captioning and metadata
description: Caption photo sequences from the keyboard, copy and paste IPTC fields, and run find and replace across photos.
---

The metadata sidebar on the right shows camera info, a histogram, and editable IPTC fields for the active photo. PhotoRig saves edits to `<basename>.xmp` sidecars for RAW files without touching the RAW file, and embeds metadata inside JPEG and DNG files (matching Lightroom and Camera Raw) without altering image data.

TIFF files take their metadata inside too, as XMP and IPTC-IIM, so it travels with the file and shows in Photoshop, Lightroom, Bridge and Photo Mechanic. The pixels, layers, profiles and further pages are not moved or changed. Where the file already repeats a caption, creator or copyright in its EXIF tags or in Photoshop's own copies, those follow your edit. An existing sidecar is treated as for a DNG.

A TIFF that cannot be rewritten safely is left exactly as it was, and the change goes into its `<name>.<type>.xmp` sidecar instead: a read-only or damaged file, one cut off before its end, a BigTIFF, one whose pages form a loop, or one that would pass 4 GB or leave the disk full. Each save makes the file a little larger. Save and close a file in Photoshop before captioning it: PhotoRig cannot tell that it is open, and Photoshop's next save would write over the change.

Photoshop files (`.psd`, `.psb`) take their metadata inside in the same way. Layers, masks, channels, profiles and the picture stay byte for byte. Ratings, color labels and turns are usually written over the few bytes that change, which is quick at any size. A caption, keywords or other text write a whole new copy beside the file and put it in place once it is complete, so such a save needs as much free space as the file takes and, for a large file, some seconds; other changes wait their turn meanwhile. Save and close the file in Photoshop first, as for a TIFF. A file that is read-only, damaged or cut off, or on a disk without room for the copy, is left as it was and gets the sidecar. A turned picture shows turned in Photoshop only if the file already holds camera data, as files saved by Photoshop do.

PNG files take their metadata inside as XMP alone, which is all Adobe programs read from one. The picture and everything else in the file stay byte for byte, and every save, a rating too, writes a whole new copy. A turn goes into the file's camera data as well where it has some. A file that cannot be rewritten safely gets the sidecar, as for a Photoshop file.

## Metadata panel

At the top of the panel, info rows show File, Size, Taken, Camera, Lens, Exposure, Focal, Rating, and a histogram with highlight and shadow clipping marks. You can hide individual rows in **Settings → Display → Info**.

The **Caption** group (Caption, Keywords, Headline, and Object name) stays open. The other groups start folded; click a header to expand or collapse one. A folded header shows its populated values. When several photos are selected, fields show their shared value or **Differs**.

| Group | Fields |
| --- | --- |
| **Caption** | Caption, Keywords, Headline, Object name |
| **Credits** | Byline, Byline title, Credit, Source, Copyright, Caption writer |
| **Location** | City, State / province, Country, Country code, Location |
| **Event / job** | Event, Persons shown, Job ID, Instructions, Date created |
| **Categories** | Category, Supplemental categories, Urgency (1 to 8) |
| **Rights** | Usage terms, Web statement, Digital source type |
| **Contact** | Creator address, city, state / province, postal code, country, email, phone, and website |
| **Accessibility** | Alt text, Extended description |

Rights, Contact, and Accessibility fields save to XMP only (not IPTC-IIM), and any extra metadata written by other apps is preserved. If a save fails, such as on a full or read-only drive, PhotoRig holds your edits and lets you **Retry** or **Discard** them from the notice.

## Captioning a sequence

You can caption a run of photos without touching the mouse:

1. With one photo selected, press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="I" data-mac="I">I</kbd> to focus **Caption**. If the metadata sidebar is hidden, PhotoRig opens it first. The cursor skips any matching [caption start rules](/docs/templates-and-codes#caption-start-rules).
2. Type your caption. In the **Caption** field, known [code replacements](/docs/templates-and-codes#code-replacements) like `=23=` expand as soon as you type the closing `=`.
3. Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd> right after an expansion to remove the replacement and collapse any doubled space.
4. Press <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> + <kbd data-windows="0" data-mac="0">0</kbd> to <kbd data-windows="5" data-mac="5">5</kbd> to rate the photo while keeping focus in the text box.
5. Press <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="→" data-mac="→">→</kbd> or <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="←" data-mac="←">←</kbd> to save, expand any remaining codes or [variables](/docs/variables), move to the next or previous photo, and focus the same field ready to type.
6. Press <kbd data-windows="Esc" data-mac="Esc">Esc</kbd> to leave the field and return to culling shortcuts.

## Spelling

PhotoRig underlines misspelled words in red across Caption, Headline, Object name, Instructions, Alt text, and Extended description, both in the metadata panel and in the template editor. It ignores `{variables}`, `=codes=`, [Hot Codes](/docs/templates-and-codes#hot-codes), and any words that appear in your loaded code replacement lists (such as player names). Right-click a marked word to pick a correction or add it to your dictionary. Turn spell checking off in **Settings → General → Check spelling**.

Windows and macOS use the built-in system spell checker. Linux uses installed Hunspell dictionaries, so install a language package such as `hunspell-en-us` if none is present, then restart PhotoRig.

To remove a word you added by mistake:

- **Linux:** Close PhotoRig and delete the word from `added_words` in `~/.config/photorig/settings.toml`.
- **Windows:** Open `%APPDATA%\Microsoft\Spelling`, open your language folder, and delete the word's line from `default.dic`.
- **macOS:** Type the word in TextEdit, Control-click it, and choose **Unlearn Spelling**.

## Keywords

Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="K" data-mac="K">K</kbd> to focus the inline keyword input. Press <kbd data-windows="Enter" data-mac="↵">Enter</kbd> or leave the input to add a keyword chip without duplicates. Press <kbd data-windows="Backspace" data-mac="⌫">Backspace</kbd> in an empty input to remove the last chip, or click **✕** on any chip.

As you type in **Keywords**, PhotoRig suggests up to eight matching keywords already used in the open folders. Use <kbd data-windows="↓" data-mac="↓">↓</kbd> / <kbd data-windows="↑" data-mac="↑">↑</kbd> and <kbd data-windows="Enter" data-mac="↵">Enter</kbd> (or click a suggestion) to insert it with its existing capitalization, or press <kbd data-windows="Enter" data-mac="↵">Enter</kbd> directly to add what you typed.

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
