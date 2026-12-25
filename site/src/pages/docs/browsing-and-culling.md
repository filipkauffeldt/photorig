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
| Grid | <kbd data-windows="G" data-mac="G">G</kbd> | Thumbnail grid of whole pictures, or of their crops where a photo has one. Scale thumbnails with the footer slider, <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> + scroll wheel, trackpad pinch, or <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="=" data-mac="=">=</kbd> / <kbd data-windows="-" data-mac="-">-</kbd>. |
| Single | <kbd data-windows="E" data-mac="E">E</kbd> or <kbd data-windows="Enter" data-mac="↵">Enter</kbd> | Full-stage preview with a filmstrip below. Scroll the mouse wheel or use mouse Back and Forward buttons to move between photos. |
| Compare | <kbd data-windows="V" data-mac="V">V</kbd> | Shows up to four selected photos side by side, or the current photo paired with its neighbor when only one is selected. Zoom and pan stay synchronized across panes. |

The footer counts files in the open folders that PhotoRig does not show (such as GIF or AVIF files), naming their types on hover, and an empty grid repeats the count and file types below "No images".

Videos are listed with the photos and can be rated, captioned, renamed, copied and uploaded like them. PhotoRig does not play them. Where the camera stored a JPEG of the clip in the movie file, it is shown with a video mark and the length, never larger than the camera made it; no frame of the clip itself is decoded. A clip without one shows the `.THM` beside it, or on a Sony card the picture in `THMBNL`. Other videos show a tile with their type and, where the file states it, their length. A video has no histogram, focus points, 100% zoom, rotate or crop.

TIFF, PNG and Photoshop files (`.tif`, `.tiff`, `.png`, `.psd`, `.psb`) are listed as photos of their own, also beside a raw or JPEG of the same name. A Photoshop file is shown by the merged picture saved in it with **Maximize Compatibility** on. A file PhotoRig can't open, such as a CMYK one, shows a tile, and Single and Compare say why. Ratings, labels and captions are saved in a sidecar: metadata inside these files is neither read nor written.

HEIF files (`.hif`, `.heif`, `.heic`) are listed too. Their pictures are HEVC, which PhotoRig does not decode: the grid and filmstrip show the small preview the camera stored, where it stored one, and Single and Compare show a tile. A Canon raw shot in HDR PQ holds its previews as HEVC as well, so it stands as a tile in every view. A HEIF beside a raw of the same name belongs to that raw, as a paired JPEG does; with both there, the JPEG is the raw's companion and the HEIF is listed on its own.

Press <kbd data-windows="Tab" data-mac="Tab">Tab</kbd> to hide or restore both sidebars. Toggle them individually with <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="B" data-mac="B">B</kbd> (left) and <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="B" data-mac="B">B</kbd> (metadata). Drag the edge of either sidebar or the filmstrip to resize it, and double-click the handle to reset.

### Zoom, focus point, and voice memos

Press <kbd data-windows="Z" data-mac="Z">Z</kbd> in Single or Compare view (or double-click in Single view) to toggle 100% zoom. In Compare view, double-clicking a pane opens that photo in Single view. Use <kbd data-windows="+" data-mac="+">+</kbd> and <kbd data-windows="-" data-mac="-">-</kbd> in either view, or <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> + scroll wheel and pinch in Single view, to zoom up to 400%. Drag or trackpad-scroll to pan. Moving to the next photo keeps the current zoom level and position.

On Nikon NEF, Canon CR2 and CR3, and Sony ARW files with AF point data, pressing <kbd data-windows="Z" data-mac="Z">Z</kbd> centers 100% zoom on the active focus point. Turn on the focus point overlay in **Settings → General → Show focus point**.

To find the sharpest frame of a burst without zooming, press <kbd data-windows="F" data-mac="F">F</kbd> or turn on **Settings → General → Show focus peaking**: it marks the sharp edges of the photo in Single and Compare view. The marks are read from the full-size picture, so they appear a moment after the photo.

Photos with a matching camera `.wav` voice memo display a speaker icon. Press <kbd data-windows="P" data-mac="P">P</kbd> or click the play button in the **Memo** row of the metadata sidebar to listen while continuing to cull.

## Crop and straighten

Press <kbd data-windows="C" data-mac="C">C</kbd> to crop the current photo, or choose **Crop** in its right-click menu. <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> + <kbd data-windows="C" data-mac="C">C</kbd> also works while you are typing in a metadata field. The whole picture shows, dimmed outside the frame. Focus peaking is hidden while you crop.

- **Draw:** on an uncropped photo, drag on the picture.
- **Resize:** drag a side or a corner. Dragging a corner of a fixed shape past the diagonal swaps landscape and portrait.
- **Move:** drag inside a crop, or use the arrow keys (<kbd data-windows="Shift" data-mac="⇧">Shift</kbd> for one pixel).
- **Straighten:** drag outside the frame, where the cursor is an arrow curving around it, use the slider, or type the angle, in steps of 0.1° up to 45°. Double-click the slider to level the picture. The frame never takes in the empty corners.
- **Shape:** Original, Free, 3:2, 4:3, 5:4, 1:1 or 16:9, with **Swap** for the other way up. **Custom…** takes a ratio such as `7:5`, `4x5` or `1.91:1`, up to 20:1, and keeps it in the list until you remove it with **✕**. The next photo starts with the shape used last.

<kbd data-windows="Enter" data-mac="↵">Enter</kbd> or **Done** keeps the crop, as does moving to another photo or sending. <kbd data-windows="Esc" data-mac="Esc">Esc</kbd> drops it. Each kept crop is one undo step. **Reset** followed by **Done** removes the crop.

The crop is written as Lightroom's crop settings (`crs:`), to the sidecar of a RAW file and inside a JPEG or DNG, and the picture's pixels are not changed. A photo with a crop made here or in Lightroom is shown cropped and straightened in the grid, the filmstrip, Single and Compare, with a small crop icon under its thumbnail in the grid and filmstrip; turn **Settings → General → Show crop** off to see whole pictures. Zooming in shows the whole picture, unstraightened: a double-click keeps the point you clicked under the pointer, and <kbd data-windows="Z" data-mac="Z">Z</kbd> opens on the focus point or else the middle of the crop. The histogram is of the whole picture. A photo exported from Lightroom with its crop already applied is shown as it is.

A Canon camera set to 1:1, 4:3 or 16:9 keeps the whole RAW frame and records the part you framed, and a DNG can carry a default crop of its own. PhotoRig shows that as the photo's crop until the photo or its sidecar says something else. Change or remove it like any crop: nothing is written until you do. In a RAW + JPEG pair the camera has already cut the JPEG, so a crop goes to the RAW alone. Sending as JPEG uses the camera's JPEG while the crop is the camera's, and renders from the RAW once you change or remove it. [Export](/docs/file-operations-and-export) copies a RAW unchanged when its only crop is the camera's framing, which the copy still holds. With **Resize** on it cuts the framing.

Cropping a DNG changes its crop settings only; other Camera Raw edits in it stay as they are. Adobe software cuts a crop into the previews it renders, so PhotoRig draws a DNG's crop, and lets you change it, only where the preview shows the whole photo. Otherwise it says why it can't: the preview is already cropped or may be, it doesn't show the whole RAW frame, or the crop is part of the image.

To give a burst or a row of portraits the same crop, choose **Copy crop** on one photo, select the others and choose **Paste crop**; one undo takes back the whole paste. The crop lands where you see it, whichever way the camera was held. Photos shown in another shape, such as a portrait among landscapes, are skipped, as are videos and photos that cannot be cropped, such as a DNG whose preview is already cropped. Their keys are <kbd data-windows="Shift+C" data-mac="⇧C">Shift+C</kbd> and <kbd data-windows="Shift+V" data-mac="⇧V">Shift+V</kbd>. In the crop tool, **Copy** or <kbd data-windows="Shift+C" data-mac="⇧C">Shift+C</kbd> copies the frame as it is drawn and leaves the tool open; a frame around the whole picture at no angle is no crop to copy. Once a crop is copied, **Paste** or <kbd data-windows="Shift+V" data-mac="⇧V">Shift+V</kbd> in the tool puts it on the frame of the photo you are cropping, as if you had drawn it: <kbd data-windows="Enter" data-mac="↵">Enter</kbd> or **Done** keeps it and <kbd data-windows="Esc" data-mac="Esc">Esc</kbd> drops it. A photo shown in another shape keeps its frame.

A RAW + JPEG pair whose two pictures have different shapes cannot be cropped, unless the camera cut the JPEG to what it framed. Videos cannot be cropped either.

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

A photo is either rejected or has stars: rejecting replaces the stars, and rating it takes the rejection away. Rejected photos are dimmed in the grid and filmstrip, and are written as `xmp:Rating="-1"`, the value Lightroom, Bridge, and Capture One use.

Turn on **Auto-advance** in the footer or in **Settings → General → Auto-advance** to step to the next photo automatically after tagging, rating, or labeling a single photo.

## Filtering, sorting, and search

The header filter bar has three groups: **Tags**, **Stars** (rejected, and 0 to 5), and **Color labels** (including unlabelled). PhotoRig shows photos that match the checked options across all active groups. Click a group's icon to disable that group temporarily without losing its checkboxes.

Quick filter shortcuts:

- <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="T" data-mac="T">T</kbd> shows tagged photos only
- <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="R" data-mac="R">R</kbd> shows rated photos only
- <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Shift" data-mac="⇧">Shift</kbd> <kbd data-windows="Backspace" data-mac="⌫">Backspace</kbd> turns all mark filters off, along with the filters described below

Click any camera model under **Cameras** in the left sidebar to filter to that body, and click again to clear. Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="F" data-mac="F">F</kbd> to filter the view by filename, caption, or keywords (case-insensitive).

The funnel button beside the header filters narrows by **lens**, **ISO** range, capture **time** range, and **No caption**; in a narrow window these are inside the **Filter** button. Both ends of a range are included and either may be left empty; type a time as `14:30`, or with the day as `2026-12-01 14:30`. Without a day, `22:00` to `02:00` runs past midnight.

Change the sort order (**Capture time**, **Filename**, **Rating**, **Label**, or **Tagged**) from the header sort menu or **Settings → General**, and turn on **Reverse order** in either place to reverse it.
