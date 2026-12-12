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
| Skip ingested | Enables incremental ingest so files copied in earlier sessions are skipped when you re-insert a card. |
| Template | Optional [IPTC metadata template](/docs/templates-and-codes) applied automatically during ingest. |
| Verify | Checks copied files with checksum verification. |
| Eject when done | Ejects each card automatically after its files finish copying. |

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

## Metadata on ingest

When a template is selected, PhotoRig writes an XMP sidecar (`<basename>.xmp`) next to each RAW file without modifying the RAW file itself. For JPEGs, XMP and IPTC-IIM metadata are embedded directly into the file as it is written.
