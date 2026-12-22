---
layout: ../../layouts/Doc.astro
title: Ingest
description: Copy photos from multiple memory cards to primary and backup destinations with incremental ingest and renaming.
---

Open the Ingest dialog with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="G" data-mac="G">G</kbd> or select **Ingest** in the left sidebar. PhotoRig detects inserted memory cards automatically, or you can add any folder manually as a source.

When you select multiple cards, PhotoRig copies them in parallel with one worker per card. Photos appear in the library as soon as they finish copying, so you can begin tagging, rating, and captioning while ingest is still running.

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
| Rated only | Copy only shots rated 1 to 5 stars in the camera, with everything that belongs to them. Videos are left out. A photo whose rating cannot be told (a damaged file, a format PhotoRig reads no rating from, or no rating field) is copied, unless the other half of its RAW + JPEG pair is unrated. Off by default. |
| Skip ingested | Enables incremental ingest so files copied in earlier sessions are skipped when you re-insert a card. See [Incremental ingest](#incremental-ingest). |
| Copy missing files | Copies an ingested file again when it is no longer where it was put in the destination. On by default; unavailable when **Skip ingested** is off. |
| Template | Optional [IPTC metadata template](/docs/templates-and-codes) applied automatically during ingest. |
| Verify | Reads every written file back and compares checksums. On by default. |
| Eject when done | Ejects each card automatically once all its selected files are in the destination and the backup. |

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

Characters that are invalid in filenames (such as `/` or `:`) are replaced with `_`, and subfolder templates cannot escape outside the chosen destination folder. For the full set of tokens supported in metadata templates, captions, batch rename, and export, see [Variables](/docs/variables).

## Incremental ingest

When **Skip ingested** is enabled, PhotoRig records each ingested file in its local ingest ledger (`ingest-ledger.sqlite` in your configuration folder). If you pull a card mid-assignment, copy the first batch, put the card back in the camera, and ingest it again later, only the new shots are copied.

The ledger alone never causes a file to be skipped. PhotoRig also checks that the file is still there:

- **Backup.** A file that the backup does not have is copied to it, including when you add a backup after the first ingest. The copy in the destination is left as it is.
- **Destination.** A file you have since deleted, moved, or renamed is copied again. If you cull after ingest and want those files to stay gone, turn **Copy missing files** off. They are then reported as missing.
- **Edited files.** Sidecars, and images that carry their metadata inside (JPEG, TIFF, HEIC, DNG), can be edited in the destination without being copied again or overwritten.
- **Unreadable folders.** If the destination or backup cannot be read, the files fail with an error instead of being skipped.

## Summary and ejecting

The summary after an ingest counts files: copied, already there, missing, failed, without metadata (the template could not be applied), and verified from cache (the system would not read the file back past its memory cache, so the check did not reach the drive). Only counts above zero are shown, and a file can be in more than one.

**Eject when done** leaves a card in place if any file failed, is missing, or was copied without its metadata, or if the ingest was cancelled. You can still eject it yourself.

## Metadata on ingest

When a template is selected, PhotoRig writes an XMP sidecar (`<basename>.xmp`) next to each RAW file without modifying the RAW file itself. For JPEGs, XMP and IPTC-IIM metadata are embedded directly into the file as it is written.
