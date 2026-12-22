---
layout: ../../layouts/Doc.astro
title: Ingest
description: Copy photos from multiple memory cards to primary and backup destinations with incremental ingest and renaming.
---

Open the Ingest dialog with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="G" data-mac="G">G</kbd> or select **Ingest** in the left sidebar. PhotoRig detects inserted memory cards automatically, or you can add any folder manually as a source.

When you select multiple cards, PhotoRig copies them in parallel with one worker per card. Photos appear in the library as soon as they finish copying, so you can begin tagging, rating, and captioning while ingest is still running.

## What is taken from a card

A card with a `DCIM` folder, or with clips in one of the folders below, is read from those folders. Any other folder you add is read whole.

| Folder | What is taken |
| --- | --- |
| `DCIM` | Every file |
| `PRIVATE/M4ROOT/CLIP`, `M4ROOT/CLIP` | Videos (Sony XAVC S) |
| `PRIVATE/XDROOT/Clip`, `XDROOT/Clip` | Videos (Sony XAVC) |
| `PRIVATE/AVCHD/BDMV/STREAM` | Videos (AVCHD) |
| `XFVC/REEL_*`, `CRM/REEL_*` | Videos (Canon XF-HEVC S, XF-AVC S and RAW) |
| `CONTENTS/CLIPS*` | Videos (Canon XF) |

Everything else stays on the card, including Sony's proxy clips and the XML file beside each clip.

A clip's picture comes with it, as `<name>.THM` beside the copied clip: Sony keeps it in `THMBNL` (`Thmbnl` under `XDROOT`), and some older cameras write a `.THM` next to the clip. It isn't counted as a file. If it can't be copied, the clip is copied all the same. Ingesting a card again adds the pictures that clips copied earlier lack.

If photos or videos lie in other folders of such a card, the card's row in the Ingest dialog says how many stay behind. Hover over the line to see which folders. To copy them, add their folder as a source.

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
| Rated only | Copy only photos rated 1 to 5 stars in the camera, along with their paired files. Videos are left out. If PhotoRig can't tell whether a photo is rated, it is copied. Off by default. |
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

Both also take [Hot Codes](/docs/templates-and-codes#hot-codes) such as `[editor]`, and a [slice](/docs/variables#part-of-a-value) such as `{filename:0,3}`.

Characters that are invalid in filenames (such as `/` or `:`) are replaced with `_`, and subfolder templates cannot escape outside the chosen destination folder. For the full set of tokens supported in metadata templates, captions, batch rename, and export, see [Variables](/docs/variables).

## Incremental ingest

When **Skip ingested** is enabled, PhotoRig records each ingested file in its local ingest ledger (`ingest-ledger.sqlite` in your configuration folder). If you pull a card mid-assignment, copy the first batch, put the card back in the camera, and ingest it again later, only the new shots are copied.

The ledger alone never causes a file to be skipped. PhotoRig also checks that the file is still there:

- **Backup.** A file that the backup does not have is copied to it, including when you add a backup after the first ingest. The copy in the destination is left as it is.
- **Destination.** A file you have since deleted, moved, or renamed is copied again. If you cull after ingest and want those files to stay gone, turn **Copy missing files** off. They are then reported as missing.
- **Edited files.** Sidecars, and images that carry their metadata inside (JPEG, TIFF, HEIC, DNG), can be edited in the destination without being copied again or overwritten.
- **Unreadable folders.** If the destination or backup cannot be read, the files fail with an error instead of being skipped.

## RAW and JPEG on two cards

A camera that writes RAW to one card and JPEG to the other gives you one photo. Ingest both cards, together or one after the other in either order: the second file takes the folder and name of the first, whatever **Rename** would have given it.

PhotoRig joins two files only when their contents show that they are one shot:

- The original filename, camera and capture time are the same, including the fraction of a second and the serial number where the camera writes them.
- A camera that writes no serial number or no fraction of a second must also agree on lens, shutter speed, aperture, ISO and focal length.

Otherwise the second file is its own photo. So is a JPEG whose RAW you have deleted, moved or renamed in the destination or the backup, and one whose RAW was ingested before PhotoRig could join them. No file is overwritten in any of these cases.

The joined file uses no number of its own, so with `{seq}` the numbering can have gaps.

The two files then behave as any RAW and JPEG pair: one photo that you rename, move, delete and send as one. What you set on the first file while you waited for the second (rating, tag, color label, caption, keywords) is written to the second, and undoing it changes both. What only the camera wrote into the first file stays there.

A send you started yourself before the second file arrived stays as it was queued: send the photo again to include the other file. [Auto-send](/docs/transmit) adds it for you.

## Summary and ejecting

The summary after an ingest counts files: copied, already there, missing, failed, without metadata (the template could not be applied), and verified from cache (the system would not read the file back past its memory cache, so the check did not reach the drive). Only counts above zero are shown, and a file can be in more than one.

**Eject when done** leaves a card in place if any file failed, is missing, or was copied without its metadata, or if the ingest was cancelled. You can still eject it yourself.

## Watched folders

When a camera sends photos by FTP, or tethering software saves them into a folder, PhotoRig can ingest them as they arrive. Add the folder in the Ingest dialog, tick **Watch** on its row and press **Ingest**. PhotoRig ingests what is already there and keeps watching until you stop it, with the options you had when you started. You can close the dialog: the sidebar shows each watched folder, how many files it has ingested and a button that stops it.

- **Only finished files are taken.** A file has to keep its size and modification time for a few seconds. For JPEG, TIFF-based RAW, CR3, CRM, RAF, HEIF, MP4, M4V, MOV, NEV, BRAW, MXF, R3D, WAV and AVI files it also has to be as long as the format says. MTS and M2TS clips do not state their length. They are taken after a minute without change, as PNG and Photoshop files are. So is an MXF, R3D, NEV or BRAW clip whose end cannot be told for certain. A file that stays unfinished for a minute is listed as incomplete; an ordinary ingest of the folder copies it anyway.
- **Pairs can arrive apart.** A RAW, its JPEG and its voice memo get the same name and number, whichever comes first. A video is taken on its own, so one that is still arriving holds nothing back.
- **Nothing is ingested twice.** **Skip ingested** is always on. **Copy missing files** applies to what is in the folder when watching starts, so a photo you delete while culling does not come back.
- **The watched folder is only read.** The destination and backup cannot be inside it, or it inside them.
- **Interruptions.** If the folder becomes unavailable, PhotoRig waits and carries on when it is back. A file that failed to copy is tried again when it changes, or when you start watching again.

Only photos, videos, voice memos and camera sidecars are taken, so temporary upload files are left alone. **Eject when done** does not apply, and PhotoRig does not resume watching after a restart.

## Metadata on ingest

When a template is selected, PhotoRig writes an XMP sidecar (`<basename>.xmp`) next to each RAW file without modifying the RAW file itself. For JPEG and DNG files, the metadata goes into the copy as it is written; the file on the card is not changed. A DNG that cannot be written safely is copied as it is and reported. A HEIF beside a RAW is ingested with it and shares the RAW's sidecar. A TIFF, PNG or Photoshop file, and a video, get a sidecar named after the whole file, such as `poster.psd.xmp` or `DSC_0002.MOV.xmp`.
