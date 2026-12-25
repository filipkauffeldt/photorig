---
layout: ../../layouts/Doc.astro
title: File operations and export
description: Rename, copy, move, delete, export, drag out, and shift capture times across photos and their companion files.
---

Right-click any photo or selection in Grid, Single, or Filmstrip view to manage files, shift capture times, or export copies.

## Companion files

Rename, copy, move, and delete always act on a photo's complete file set: the primary file, its paired JPEG or HEIF, its `.xmp` sidecar, and any attached `.wav` voice memo. A clip takes its `.THM` picture with it, unless a clip of another type has the same name. The picture is never uploaded or dragged out. A raw and its paired HEIF share the raw's sidecar. A HEIF listed on its own leaves `<name>.xmp` to a raw or JPEG of its name, and uses `<name>.<type>.xmp` (such as `DSC_0001.HIF.xmp`). A video's sidecar is `<name>.xmp`, or `<name>.<type>.xmp` (such as `DSC_0001.MOV.xmp`) when the video already has one or a raw, JPEG or HEIF of the same name sits beside it. Ingest always writes the longer name, while the first edit of a video that stands alone and has no sidecar creates the shorter one. A TIFF, PNG or Photoshop file always writes `<name>.<type>.xmp` (such as `poster.psd.xmp`), so exporting a JPEG beside it leaves its caption with it. A `<name>.xmp` already there is read and kept while no other photo or video of that name sits beside it.

If a target filename already exists on disk, PhotoRig appends a numeric suffix (`_1`, `_2`, and so on) instead of overwriting.

## Rename, copy, move, and delete

| Operation | Shortcut | Behavior |
| --- | --- | --- |
| Rename | <kbd data-windows="F2" data-mac="F2">F2</kbd> | Edits the base name directly for one photo. For several photos, takes a template with [variables](/docs/variables) and previews the resulting names. |
| Copy to folder | | Copies the selected photos and their companions to a chosen folder. |
| Move to folder | | Moves the selected photos and their companions to a chosen folder. |
| Delete | <kbd data-windows="Delete" data-mac="⌫">Delete</kbd> | Prompts to confirm, then moves the files to the system trash. |
| Reveal in file manager | | Opens the photo's folder in Explorer, Finder, or your file manager. |
| Copy path | | Copies the selected file path(s) to the clipboard. |

Rename and move update the library in place and support undo with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd>.

Copy, move, rename, delete and capture time shifts run one at a time. You can keep rating and captioning meanwhile: edits to the photos in the operation are written when it ends, wherever their files are by then.

An operation never replaces a file, even one that appears after it has started. If a photo fails and some of its files cannot be put back, the error names them and where they are now.

## Shift capture time

When two camera bodies had out-of-sync clocks or the wrong time zone, you can shift capture timestamps in bulk:

1. Click a camera body under **Cameras** in the left sidebar and press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="A" data-mac="A">A</kbd> if you want to select only that body's shots.
2. Right-click and choose **Shift capture time…**.
3. Pick **+** or **-**, enter hours, minutes, and seconds, and check the **Now** and **After** preview on the active photo.
4. Click **Shift**.

PhotoRig writes the corrected capture time to the `.xmp` sidecar without modifying RAW files, writes it into DNG files, and embeds it into JPEGs, including companion JPEGs of RAW + JPEG pairs. Shifted photos show their original camera time below **Taken** in the metadata sidebar, sort by the corrected time everywhere, and support undo with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd>. A file that an undo or redo cannot rewrite keeps its time, and the next one tries it again.

## Export

Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="E" data-mac="E">E</kbd> or right-click and choose **Export…** to write copies of the selection to a folder.

| Option | Description |
| --- | --- |
| Folder | Destination folder for exported files. |
| Rename | Optional filename template using [variables](/docs/variables). Defaults to `{filenamebase}`. |
| Resize | Off by default. When off, PhotoRig copies the original file with its existing extension, unless its crop is applied. When on, PhotoRig writes a resized `.jpg` with embedded metadata up to the target long edge in pixels (maximum 10,000 px). |
| Apply crop | On each time the dialog opens. A RAW or JPEG photo with a [crop](/docs/browsing-and-culling#crop-and-straighten) is written as a `.jpg` cut to it, straightening included, at full size or at the Resize long edge. A RAW whose only crop is the [camera's own framing](/docs/browsing-and-culling#crop-and-straighten) is copied unchanged unless Resize is on. The dialog says how many photos this applies to. Videos, HEIF, TIFF, PNG and PSD files are not cut. |
| Convert to sRGB | Offered when Resize is on or a crop is applied, and off by default. Converts from Adobe RGB and other RGB color profiles and marks the exported file as sRGB with an embedded profile. A photo whose colors cannot be converted, because its profile is damaged, is neither RGB nor grey, or it is marked uncalibrated and has no profile, stops the export with the reason. A picture with a grey profile is converted whether this is on or not. |

A JPEG cannot be made from a HEIF or from a raw shot in HDR PQ, so resizing one fails with that reason. A raw paired with a HEIF is converted from the raw.

Some cameras, such as the Sony α7 III, α9 II and α6400, put only a 1616 px preview in their raw files, so a resized or cropped JPEG from such a raw is no larger than that, and a crop makes it smaller. The Export dialog says how many of the selected photos this applies to. For full size, export from a raw editor.

Export never overwrites existing files in the destination folder. An export that needs the metadata of a photo, to rename or resize it, stops with an error when that metadata cannot be read.

## Drag and drop

Drag any thumbnail or multi-photo selection out of PhotoRig into another application, browser upload dialog, or file manager window.
