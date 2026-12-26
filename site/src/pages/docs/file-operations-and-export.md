---
layout: ../../layouts/Doc.astro
title: File operations and export
description: Rename, copy, move, delete, export, drag out, and shift capture times across photos and their companion files.
---

Right-click any photo or selection in Grid, Single, or Filmstrip view to manage files, shift capture times, or export copies.

## Companion files

Rename, copy, move, and delete act on a photo's complete file set: the primary file, its paired JPEG or HEIF, its `.xmp` sidecar, any `.wav` voice memo, and a video clip's `.THM` thumbnail.

| File type | Where metadata is saved |
| --- | --- |
| RAW (and paired HEIF) | `<name>.xmp` sidecar |
| JPEG, DNG, TIFF, and Photoshop | Embedded inside the file |
| Standalone HEIF, PNG, and video | `<name>.<ext>.xmp` (such as `poster.png.xmp` or `DSC_0001.MOV.xmp`) |

A TIFF or Photoshop file that [cannot be written into](/docs/captioning-and-metadata) gets a `<name>.<ext>.xmp` sidecar too.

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

Rename and move update the library in place and support undo with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd>. File operations run one at a time without overwriting existing files, and you can keep rating and captioning while they run.

## Shift capture time

When two camera bodies had out-of-sync clocks or the wrong time zone, you can shift capture timestamps in bulk:

1. Click a camera body under **Cameras** in the left sidebar and press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="A" data-mac="A">A</kbd> if you want to select only that body's shots.
2. Right-click and choose **Shift capture time…**.
3. Pick **+** or **-**, enter hours, minutes, and seconds, and check the **Now** and **After** preview on the active photo.
4. Click **Shift**.

PhotoRig writes the corrected capture time to `.xmp` sidecars without modifying RAW files, writes it inside DNG, TIFF and Photoshop files, and embeds it into JPEGs, including companion JPEGs of RAW + JPEG pairs. Shifted photos show their original camera time below **Taken** in the metadata sidebar, sort by the corrected time everywhere, and support undo with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd>.

## Export

Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="E" data-mac="E">E</kbd> or right-click and choose **Export…** to write copies of the selection to a folder.

| Option | Description |
| --- | --- |
| Folder | Destination folder for exported files. |
| Rename | Optional filename template using [variables](/docs/variables). Defaults to `{filenamebase}`. |
| Resize | Off by default. When off, copies the original file unless **Apply crop** renders a cropped JPEG. When on, writes a resized `.jpg` with embedded metadata up to the target long edge. |
| Apply crop | On by default. Writes cropped RAW and JPEG photos as `.jpg` files cut to their [crop](/docs/browsing-and-culling#crop-and-straighten) and straightening (RAWs with only in-camera framing copy unchanged unless **Resize** is on). Videos, HEIF, TIFF, PNG, and PSD files are exported uncropped. |
| Convert to sRGB | Available when resizing or applying crops (off by default). Converts Adobe RGB and other RGB color profiles to sRGB and embeds an sRGB profile. |

HEIF files and HDR PQ RAWs cannot be converted to JPEG. On cameras that embed smaller RAW previews (such as the Sony α7 III, α9 II, and α6400), exported JPEGs from RAWs are limited to that preview size, which the Export dialog notes. Export never overwrites existing files.

## Drag and drop

Drag any thumbnail or multi-photo selection out of PhotoRig into another application, browser upload dialog, or file manager window.
