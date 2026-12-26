---
layout: ../../layouts/Doc.astro
title: Ingest
description: Copy photos from multiple memory cards to primary and backup destinations with incremental ingest and renaming.
---

Open the Ingest dialog with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="G" data-mac="G">G</kbd> or select **Ingest** in the left sidebar. PhotoRig detects inserted memory cards automatically, or you can add any folder manually as a source.

When you select multiple cards, PhotoRig copies them in parallel with one worker per card. Photos appear in the library as soon as they finish copying, so you can begin tagging, rating, and captioning while ingest is still running.

## Card folders

When a memory card contains a `DCIM` folder or camera video folders from the list below, PhotoRig reads only those folders. Any other folder you add manually is read in full.

| Folder | Copied files |
| --- | --- |
| `DCIM` | All files |
| `PRIVATE/M4ROOT/CLIP`, `M4ROOT/CLIP` | Videos (Sony XAVC S) |
| `PRIVATE/XDROOT/Clip`, `XDROOT/Clip` | Videos (Sony XAVC) |
| `PRIVATE/AVCHD/BDMV/STREAM` | Videos (AVCHD) |
| `XFVC/REEL_*`, `CRM/REEL_*` | Videos (Canon XF-HEVC S, XF-AVC S, and RAW) |
| `CONTENTS/CLIPS*` | Videos (Canon XF) |

PhotoRig leaves proxy clips, XML files, and other card folders untouched, and copies video thumbnails (`.THM` or Sony `THMBNL`) alongside their clips automatically. If other folders on the card contain photos or videos, the card's row shows how many will be skipped; hover to see which folders, or add a folder manually as a source.

## Ingest options

Default ingest settings are remembered between sessions and can also be edited in **Settings → Ingest**.

| Option | Description |
| --- | --- |
| Destination | Primary folder where photos are copied. Displays available disk space and warns when space is low. |
| Backup | Optional secondary drive or folder written during the same pass. |
| Subfolder | Optional subfolder pattern created inside the destination, with a live preview of where the first file will land. |
| Rename | Enable to rename files on ingest instead of keeping camera filenames. |
| Types | Copy **RAW**, **JPEG**, or **All** image files. |
| Lock | Filter by camera-protected status: **Locked**, **Unlocked**, or **All**. |
| Rated only | Copies only photos rated 1 to 5 stars in the camera (Nikon, Canon, Sony, and Fujifilm) and their paired files, skipping videos. Off by default. |
| Skip ingested | Enables incremental ingest so files copied in earlier sessions are skipped when you re-insert a card. See [Incremental ingest](#incremental-ingest). |
| Copy missing files | Copies an already-ingested file again if it is no longer in the destination folder. On by default; unavailable when **Skip ingested** is off. |
| Template | Optional [IPTC metadata template](/docs/templates-and-codes) applied automatically during ingest. |
| Verify | Reads every written file back and compares checksums. On by default. |
| Eject when done | Ejects each card automatically once all selected files are copied to both the destination and the backup. |

## Subfolder and filename variables

Both **Subfolder** and **Rename** accept variables wrapped in curly braces. Hover a row and click the icon on the right to copy one.

<div data-copy-column="0">

| Variable | Output | Example |
| --- | --- | --- |
| `{date}` | Capture date as `YYYY-MM-DD` | `2026-12-01` |
| `{date:FORMAT}` | Capture date using `strftime` tokens | `{date:%Y/%m/%d}` → `2026/12/01` |
| `{camera}` | Camera model name | `NIKON Z 6` |
| `{card}` | Source card label | `XQD_1` |
| `{seq}` | Four-digit sequence number | `0007` |
| `{seq:WIDTH}` | Zero-padded sequence number (up to 12 digits) | `{seq:6}` → `000007` |
| `{filename}` | Original filename without extension | `_DSC0001` |

</div>

For example, setting **Subfolder** to `{date:%Y}/{date}/{camera}` and **Rename** to `{date:%Y%m%d}_{seq}_{filename}` places files at:

```
2026/2026-12-01/NIKON Z 6/20261201_0001__DSC0001.NEF
```

Both fields also support [Hot Codes](/docs/templates-and-codes#hot-codes) such as `[editor]`, and [slices](/docs/variables#part-of-a-value) such as `{filename:0,3}`.

Characters that are invalid in filenames (such as `/` or `:`) are replaced with `_`, and subfolder templates cannot escape outside the chosen destination folder. For the full set of tokens supported in metadata templates, captions, batch rename, and export, see [Variables](/docs/variables).

## Incremental ingest

When **Skip ingested** is enabled, PhotoRig tracks copied files in its local ingest ledger (`ingest-ledger.sqlite` in your configuration folder), so re-inserting a card mid-assignment copies only new shots. PhotoRig still checks your destination and backup folders before skipping:

- **Backup:** Files missing from a backup drive (including a backup added later) are copied without touching the primary destination.
- **Destination:** Files you deleted, moved, or renamed re-copy unless you turn **Copy missing files** off.
- **Edited files:** Editing captions, ratings, or sidecars in the destination never causes PhotoRig to overwrite or re-copy those files.

## RAW and JPEG on two cards

If your camera writes RAW to one card and JPEG to the other, you can ingest both cards together or one after the other in either order. PhotoRig matches the two files using their filename and camera metadata, places the second file alongside the first with the same name (even with **Rename** enabled), and carries over any ratings, tags, color labels, or captions you already added.

A manual upload started before the second file arrived stays as queued; upload again to include the other file, or use [Auto-send](/docs/transmit) to send it automatically.

## Summary and ejecting

When ingest finishes, the summary reports copied, skipped, missing, and failed files. **Eject when done** leaves a card mounted if any file failed, went missing, or if you canceled the ingest.

## Watched folders

To ingest tethered or camera-FTP shots as they arrive, add the folder in the Ingest dialog, check **Watch**, and click **Ingest**. PhotoRig copies existing files first and keeps watching with the same options until you stop it from the left sidebar.

- **Waits for complete files:** PhotoRig waits until incoming files finish writing before copying them and ignores temporary upload files.
- **Pairs and videos:** RAW, JPEG, and voice memo files that arrive separately receive the same filename, and slow video transfers do not block photos.
- **No duplicates:** **Skip ingested** is always on, and photos you delete while culling are not re-copied.
- **Disconnects and restarts:** PhotoRig resumes automatically if a watched folder briefly goes offline, but watched folders do not restart automatically when you reopen the app.

## Metadata on ingest

When a template is selected, PhotoRig writes an XMP sidecar (`<basename>.xmp`) next to each RAW file without modifying the RAW file itself, and embeds metadata directly into copied JPEG, DNG, TIFF and Photoshop files without changing the files on the card. A TIFF or Photoshop file over 256 MB, or one that cannot be written safely, is copied as it is and gets a sidecar. That sidecar, like those of PNG and video files, is named after the full filename, such as `poster.png.xmp` or `DSC_0002.MOV.xmp`.
