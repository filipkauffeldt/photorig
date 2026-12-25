---
layout: ../../layouts/Doc.astro
title: Switching from Photo Mechanic
description: What carries over from Photo Mechanic, key differences, and what is not yet implemented in PhotoRig.
---

PhotoRig is built around the same folder-based ingest, culling, captioning, and wire-delivery workflow as Photo Mechanic. Because camera RAW files other than DNG are never modified and XMP metadata follows shared conventions, you can run both applications side by side on the same folders.

## What works right away

- **XMP sidecars and embedded metadata:** PhotoRig reads and writes `<basename>.xmp` sidecars next to RAW files and embeds XMP and IPTC-IIM metadata inside JPEG, DNG, TIFF and Photoshop files, and XMP inside PNG files.
- **Tags, ratings, and color labels:** Uses `photomechanic:Tagged`, `xmp:Rating`, and `xmp:Label`, so selects made in one application appear in the other.
- **Crop and straighten:** Crops and straightening write as Lightroom crop settings (`crs:`) without altering the original pixels. See [Crop and straighten](/docs/browsing-and-culling#crop-and-straighten).
- **IPTC templates (`.xmp`):** Compatible with Photo Mechanic `.xmp` metadata templates, which can be loaded and applied directly during ingest or in the library. See [Templates and code replacements](/docs/templates-and-codes).
- **Code replacements (`.txt` / `.tsv`):** Uses the same tab-delimited file format, `//` comments, `=` delimiter, and `#2` / `#3` alternate column selectors.
- **Hot Codes:** Code files with `//==`, `//##`, `//??`, and `//$$` lines work directly with the [variables](/docs/variables) PhotoRig supports. See [Hot Codes](/docs/templates-and-codes#hot-codes).
- **Variables:** Supports Photo Mechanic-style `{variable}` tokens and character slices in metadata templates and renaming patterns.
- **Multi-card and live ingest:** Copies multiple cards in parallel to primary and backup drives with checksum verification, incremental ingest, and culling while files copy. You can also watch hot folders for incoming tethered or FTP shots. See [Ingest](/docs/ingest).
- **Transmit:** Sends originals or converted JPEGs over FTP, FTPS, and SFTP with optional crop, resize, sRGB conversion, watermark, renaming, XMP sidecars, and auto-send on tag. See [Transmit](/docs/transmit).
- **External editors and voice memos:** Launches Photoshop, Lightroom, darktable, or any editor on your selection, and plays camera voice memos directly in the app.
- **Full keyboard workflow:** Navigate, cull, caption, apply templates, and upload without leaving the keyboard, with every binding customizable in **Settings → Keyboard**.

## Key differences

- **Color labels:** PhotoRig currently supports five color labels (`Red`, `Yellow`, `Green`, `Blue`, `Purple`) using standard Adobe/XMP label names, rather than Photo Mechanic's eight customizable color classes.
- **Folder-based only:** Like classic Photo Mechanic, PhotoRig browses folders directly with no database catalog (there is no Photo Mechanic Plus-style cross-drive catalog).
- **Watched folders:** Live ingest from watched folders stays active while PhotoRig is open, but does not restart automatically when you reopen the app.

## Not yet implemented

If your workflow depends on any of the following, keep them in mind before switching completely:

- **Video playback and HEVC decoding:** Videos appear in the grid with any camera-stored JPEG thumbnail, and HEIF files and HDR PQ RAWs appear as tiles, but PhotoRig does not play video or decode HEVC frames.
- **Structured keywords:** Flat keyword lists are supported today.
- **GPS / map view**
- **Contact sheet PDFs, web galleries, and slideshows**
