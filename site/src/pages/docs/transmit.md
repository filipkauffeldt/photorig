---
layout: ../../layouts/Doc.astro
title: Transmit
description: Configure FTP, FTPS, and SFTP upload presets and send photos directly from PhotoRig.
---

PhotoRig uploads selected photos over FTP, FTPS, or SFTP using reusable destination presets. Uploads run in the background so you can keep culling while files send.

## Set up a destination preset

Open **Settings → Upload** and click **Add** next to **Destinations**.

| Setting | Description |
| --- | --- |
| Name | Label shown in the Upload dialog and queue. |
| Default destination | Marks this preset for one-key upload (<kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="U" data-mac="U">U</kbd>). |
| Protocol | Choose **FTP**, **FTPS**, or **SFTP**. |
| Host & Port | Server hostname and port (defaults to `21` for FTP/FTPS and `22` for SFTP). |
| User | Login name on the server. |
| Sign-in | *(SFTP only)* **Password**, **Key file**, or **SSH agent**. FTP and FTPS use a password. |
| Password | Stored in your operating system keychain, not in plain text. |
| Key file | Path to a private SSH key, such as `~/.ssh/id_ed25519`. |
| Passphrase | For a key file that has one. Stored in your operating system keychain. |
| Directory | Remote folder path, such as `/incoming`. |
| Passive | Uses passive mode for FTP and FTPS transfers (enabled by default). |
| Auto-send tagged | Automatically queues photos for this preset as soon as you tag them. |
| XMP sidecar | Uploads matching `.xmp` sidecar files alongside photos. A metadata template goes into a copy of a DNG instead of into a sidecar. |

Click **Test** to verify the connection before saving.

## Security and credentials

- **Passwords and key passphrases** are saved in Windows Credential Manager, macOS Keychain, or the Linux Secret Service. PhotoRig binds each saved password to the server it was saved for, so changing a preset's host requires re-entering the password.
- **SFTP host keys** are verified against your trusted keys stored alongside your saved presets. Before the first upload, click **Test** in the destination settings to inspect the server fingerprint and choose **Trust**. If a server later presents a different key, PhotoRig refuses the connection until you review and trust the new fingerprint.
- **FTPS certificates** can be pinned by SHA-256 fingerprint when connecting to servers with self-signed or private certificates.

## Key files and the SSH agent

Key files support OpenSSH, PEM, PKCS#8, and PuTTY formats. With **SSH agent**, PhotoRig uses `SSH_AUTH_SOCK` on Linux and macOS, or the Windows OpenSSH agent and Pageant on Windows.

## Sending options

Each preset also stores default sending options, which you can override per batch in the Upload dialog:

- **If it exists**: Choose whether to **Replace**, **Skip**, or **Rename** when a file with the same name already exists on the server.
- **Send as**: Send the **Original** file or convert to **JPEG** with configurable **Quality** and optional **Size limit**. Videos always upload as originals.
- **RAW + JPEG**: For paired files, send **Both**, **RAW**, or **JPEG** only.
- **Voice memos**: Optionally include attached camera voice memos.
- **Operations**: When sending as JPEG, you can apply the photo's [**Crop**](/docs/browsing-and-culling#crop-and-straighten) and straightening, **Resize**, **Convert to sRGB**, and add a **Watermark**. For all transfers, you can apply a **Template**, **Rename** files on upload, **Save copy** locally, and write an **Upload log**.

On cameras that embed smaller RAW previews (such as the Sony α7 III, α9 II, and α6400), JPEGs converted from RAWs are limited to that preview size, which the Upload dialog notes. Shoot RAW + JPEG and send the **JPEG** for full resolution.

## Uploading photos

- Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="U" data-mac="U">U</kbd> to send the current selection immediately to your default destination.
- Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="U" data-mac="U">U</kbd> to open the Upload dialog, choose a destination preset, or adjust sending options for the current batch.

Thumbnails show queued, failed, and sent badges matching the **Sent**, **Unsent**, and **Failed** filters. Open **Uploads** in the left sidebar to track progress, retry failed transfers (with a row's retry icon or **Retry all**), or cancel items. Completed uploads stay dimmed with a checkmark. If a server is unreachable or busy, uploads wait and resume automatically once it responds, even after restarting PhotoRig.

You can rename or move photos while they upload without breaking queued transfers; deleting a photo cancels its pending uploads. Retrying uses your preset's current server settings and credentials while keeping the original remote path and filename.

With **Auto-send tagged** enabled, tagging a photo before both halves of a RAW + JPEG pair arrive automatically queues the second half once it lands, following the preset's **RAW + JPEG** and **Send as** settings and matching the first file's name.
