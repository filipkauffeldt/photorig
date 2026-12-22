---
layout: ../../layouts/Doc.astro
title: External editors
description: Send selected photos from PhotoRig to Photoshop, Lightroom, darktable, or any other editor.
---

Select one or more photos and press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="E" data-mac="E">E</kbd>, or right-click and choose **Open in editor**. PhotoRig launches the editor in the background so you can continue culling without waiting for it to close.

## Configuration

Open **Settings → Editor**.

| Setting | Description |
| --- | --- |
| Application | Path or command name of the editor to launch. Leave blank to use the operating system's default application for the file type. |
| Arguments | Command-line arguments passed to the editor. Write `{files}` as a word of its own where the selected file paths should go. Arguments after it follow the files, and without it the files come last (defaults to `{files}`). |
| RAW + JPEG | Controls which file is sent when a photo is a paired RAW + JPEG. A RAW paired with a HEIF always sends the RAW. |

On macOS, you can select an `.app` bundle directly. The files open in it as documents, and the arguments only apply when the app starts a new instance. An editor that is already running just receives the files.

## Examples

**Adobe Photoshop on Windows:** Select **Browse**, choose `Photoshop.exe`, and keep the default arguments:

```
Application  C:\Program Files\Adobe\Adobe Photoshop 2026\Photoshop.exe
Arguments    {files}
```

**darktable on Linux:**

```
Application  darktable
Arguments    {files}
```

Arguments are split on whitespace. Wrap values containing spaces in double quotes, for example: `--style "News desk" {files}`.
