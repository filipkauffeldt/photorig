---
layout: ../../layouts/Doc.astro
title: Browsing and culling
description: Open folders, switch views, compare frames side by side, and filter photos with tags, ratings, and color labels.
---

PhotoRig browses folders directly on disk with no catalog import. Open one or more folders to start culling.

## Folders

Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="O" data-mac="O">O</kbd> or click **+** next to **Folders** in the left sidebar. You can select several folders at once and tick **Include subfolders** to also list every subfolder that contains photos, nested under its parent.

Click a folder row to view it alone. Hold <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> and click folders to view several together, or <kbd data-windows="Shift" data-mac="⇧">Shift</kbd>-click to select a range. When two or more folders are listed, an **All** row appears at the top to show every open folder at once. In **Settings → Display**, choose whether multi-folder views appear **Mixed** or **Grouped by folder**.

Folders behave like tabs. Closing a folder removes it from the sidebar without touching files on disk. Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="W" data-mac="W">W</kbd>, middle-click a row, click **✕**, or right-click a folder for **Remove from list** or **Remove with subfolders**.

## Folder switcher

Press <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Tab" data-mac="Tab">Tab</kbd> (or <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="Tab" data-mac="Tab">Tab</kbd> backwards) to cycle through your recent folders and multi-folder views with thumbnail previews. Release <kbd data-windows="Ctrl" data-mac="⌃">Ctrl</kbd>, press <kbd data-windows="Enter" data-mac="↵">Enter</kbd>, or click a card to switch to it.

While the switcher is open, press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="W" data-mac="W">W</kbd>, press <kbd data-windows="Delete" data-mac="⌫">Delete</kbd>, or click **✕** on any card other than the currently open view to hide it from the switcher without removing the folder from the sidebar. You can set how many views the switcher displays (2 to 10) in **Settings → Display → Switcher**.

## Views and panels

| View | Shortcut | Behavior |
| --- | --- | --- |
| Grid | <kbd data-windows="G" data-mac="G">G</kbd> | Thumbnail grid showing full photos, or cropped previews where a photo has a crop. Scale thumbnails with the footer slider, <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> + scroll wheel, trackpad pinch, or <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="=" data-mac="=">=</kbd> / <kbd data-windows="-" data-mac="-">-</kbd>. |
| Single | <kbd data-windows="E" data-mac="E">E</kbd> or <kbd data-windows="Enter" data-mac="↵">Enter</kbd> | Full-stage preview with a filmstrip below. Scroll the mouse wheel or use mouse Back and Forward buttons to move between photos. |
| Compare | <kbd data-windows="V" data-mac="V">V</kbd> | Shows up to four selected photos side by side, or the current photo paired with its neighbor when only one is selected. Zoom and pan stay synchronized across panes. |

Press <kbd data-windows="Tab" data-mac="Tab">Tab</kbd> to hide or restore both sidebars. Toggle them individually with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="B" data-mac="B">B</kbd> (left) and <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="B" data-mac="B">B</kbd> (metadata). Drag the edge of either sidebar or the filmstrip to resize it, and double-click the handle to reset.

### Supported file types

PhotoRig opens camera RAW files (NEF, NRW, CR2, CR3, ARW, DNG, ORF, PEF, RAF, RW2, and SRW) and JPEGs directly. Other formats in open folders behave as follows:

- **TIFF, PNG, and Photoshop (`.tif`, `.tiff`, `.png`, `.psd`, `.psb`):** Listed as standalone photos (PSD/PSB files use the preview saved with **Maximize Compatibility**). Metadata saves to an `.xmp` sidecar without modifying the file.
- **HEIF (`.hif`, `.heif`, `.heic`) and HDR PQ RAW:** PhotoRig does not decode HEVC, so these show a camera thumbnail or placeholder tile. A HEIF beside a RAW with the same name pairs with it unless a JPEG is also present.
- **Videos:** Listed alongside photos so you can rate, caption, rename, copy, and upload them, showing any camera-stored thumbnail and duration (no playback, zoom, rotate, or crop).
- **Unsupported files:** Hidden from the grid and counted in the footer, with file types shown on hover.

### Zoom, focus point, and voice memos

Press <kbd data-windows="Z" data-mac="Z">Z</kbd> in Single or Compare view (or double-click in Single view) to toggle 100% zoom. In Compare view, double-clicking a pane opens that photo in Single view. Use <kbd data-windows="+" data-mac="+">+</kbd> and <kbd data-windows="-" data-mac="-">-</kbd> in either view, or <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> + scroll wheel and pinch in Single view, to zoom up to 400%. Drag or trackpad-scroll to pan. Moving to the next photo keeps the current zoom level and position.

On Nikon NEF, Canon CR2 and CR3, and Sony ARW files with AF point data, pressing <kbd data-windows="Z" data-mac="Z">Z</kbd> centers 100% zoom on the active focus point. Turn on the focus point overlay in **Settings → General → Show focus point**.

To spot the sharpest frame in a burst without zooming, press <kbd data-windows="F" data-mac="F">F</kbd> or enable **Settings → General → Show focus peaking** to highlight sharp edges in Single and Compare view.

Photos with a matching camera `.wav` voice memo display a speaker icon. Press <kbd data-windows="P" data-mac="P">P</kbd> or click the play button in the **Memo** row of the metadata sidebar to listen while continuing to cull.

## Crop and straighten

Press <kbd data-windows="C" data-mac="C">C</kbd> to crop the current photo, right-click it and choose **Crop**, or press <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="C" data-mac="C">C</kbd> while typing in a metadata field.

- **Draw and resize:** Drag across an uncropped photo to draw a frame, or drag any edge or corner to resize it.
- **Move:** Drag inside the frame, or nudge it with the arrow keys (hold <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> for finer steps).
- **Straighten:** Drag outside the frame or use the angle slider (double-click the slider to reset).
- **Aspect ratio:** Pick a preset, flip orientation with **Swap**, or add a custom ratio such as `7:5` or `1.91:1`.
- **Save or cancel:** Press <kbd data-windows="Enter" data-mac="↵">Enter</kbd> or **Done** to keep the crop, <kbd data-windows="Esc" data-mac="Esc">Esc</kbd> to cancel, or **Reset** then **Done** to clear it. Moving to another photo or uploading also saves.

Crops save non-destructively as Lightroom crop settings (`crs:`) in RAW sidecars and inside JPEG and DNG files, and every crop supports undo. If a Canon camera recorded an in-camera aspect crop (such as 1:1, 4:3, or 16:9) or a DNG carries a default crop, PhotoRig starts with that framing until you edit or clear it. Cropped photos appear cropped in the grid, filmstrip, Single, and Compare views with a crop icon under the thumbnail; toggle **Settings → General → Show crop** to view full frames. Zooming to 100% shows the full unstraightened photo. Videos, DNGs with pre-cropped previews, and RAW + JPEG pairs with mismatched aspect ratios (outside camera-cropped pairs) cannot be cropped.

### Copy and paste crops

Press <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="C" data-mac="C">C</kbd> (or **Copy crop**) on one photo, select others, and press <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="V" data-mac="V">V</kbd> (or **Paste crop**) to apply the same crop across a burst or series. Both shortcuts also work inside the crop tool so you can adjust a pasted frame before saving. PhotoRig skips videos and photos with a different orientation, and one undo reverts the entire paste.

## Tagging, ratings, and color labels

Marks write immediately to XMP sidecars for RAW files and into JPEG and DNG files, using Photo Mechanic conventions. Every mark supports undo with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Z" data-mac="Z">Z</kbd>.

| Action | Shortcut |
| --- | --- |
| Tag / Untag | <kbd data-windows="T" data-mac="T">T</kbd> |
| Star rating (0 clears) | <kbd data-windows="0" data-mac="0">0</kbd> to <kbd data-windows="5" data-mac="5">5</kbd> |
| Reject (press again to undo) | <kbd data-windows="X" data-mac="X">X</kbd> |
| Rate while typing in a metadata field | <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> + <kbd data-windows="0" data-mac="0">0</kbd> to <kbd data-windows="5" data-mac="5">5</kbd>, or <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> + <kbd data-windows="X" data-mac="X">X</kbd> to reject |
| Color label (Red, Yellow, Green, Blue, Purple) | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="1" data-mac="1">1</kbd> to <kbd data-windows="5" data-mac="5">5</kbd> |
| Clear color label | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="0" data-mac="0">0</kbd> |
| Rotate left / right | <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="←" data-mac="←">←</kbd> / <kbd data-windows="→" data-mac="→">→</kbd> |

Rejecting a photo clears its star rating, and giving a rejected photo a star rating removes the rejection. Tagged and rejected photos appear with flags (an outlined flag appears when pointing at an untagged photo), and rejected photos appear dimmed in the grid and filmstrip and save as `xmp:Rating="-1"`, matching Lightroom, Bridge, and Capture One.

Toggle the **Auto-advance** icon in the bottom bar (or **Settings → General → Auto-advance**) to step to the next photo automatically after tagging, rating, or labeling a single photo.

## Filtering, sorting, and search

The header filter bar shows three flags (**Tagged**, **Untagged**, and **Rejected**), five **stars**, the **color labels** (including unlabeled), and the funnel button:

- **Click** a flag or color to show only that one; click it again to clear. Hold <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> and click to add another, or **right-click** to hide it (shown with a slash).
- **Click a star** for that rating and up, or **right-click a star** for photos with fewer stars (including unrated and rejected). Exact ratings and unrated are in the funnel popover.
- A star filter leaves rejected photos out unless **Rejected** is also picked.

Quick filter shortcuts:

- <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="T" data-mac="T">T</kbd> shows tagged photos only
- <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="R" data-mac="R">R</kbd> shows rated photos only
- <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="Backspace" data-mac="⌫">Backspace</kbd> clears all mark and detail filters (**Clear filters**)

Click any camera model under **Cameras** in the left sidebar to filter to that body, and click again to clear. Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="F" data-mac="F">F</kbd> to filter the view by filename, caption, or keywords (case-insensitive).

Click the funnel button beside the header filters (or **Filter** in a narrow window) to filter by **exact star ratings**, **lens**, **ISO** range, capture **time** range (such as `14:30` or `2026-12-01 14:30`), or **No caption**.

Click the sort icon in the header (or open **Settings → General**) to change the sort order (**Capture time**, **Filename**, **Rating**, **Label**, or **Tagged**) and toggle **Reverse order**. The sort menu stays open while you switch orders.
