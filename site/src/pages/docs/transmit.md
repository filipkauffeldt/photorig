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

- **Passwords and key passphrases** are saved in Windows Credential Manager, macOS Keychain, or the Linux Secret Service. A saved password is sent only to the server it was saved for: a preset that comes to name another server needs the password typed again.
- **SFTP host keys** are verified against the ones you have trusted, which PhotoRig keeps with its saved presets. Before the first upload, click **Test** in the destination settings to inspect the server fingerprint and choose **Trust**. If a server later presents a different key, PhotoRig refuses the connection until you review and trust the new fingerprint.
- **FTPS certificates** can be pinned by SHA-256 fingerprint when connecting to servers with self-signed or private certificates.

## Key files and the SSH agent

Key files can be in OpenSSH, PEM, PKCS#8, or PuTTY format. An old PEM key with a passphrase is read only if it is an RSA key encrypted with AES-128, and a PKCS#8 key only if it is not encrypted with Triple DES. Rewrite any other with `ssh-keygen -p -f <key>`.

With **SSH agent**, PhotoRig uses the agent named by `SSH_AUTH_SOCK` on Linux and macOS, and on Windows the OpenSSH agent, then Pageant. It offers the agent's keys in the agent's order until the server accepts one. Servers end a sign-in after a few refused keys, so put the key for the server early in the agent. Certificates are not used.

## Sending options

Each preset also stores default sending options, which you can override per batch in the Upload dialog:

- **If it exists**: Choose whether to **Replace**, **Skip**, or **Rename** when a file with the same name already exists on the server.
- **Send as**: Send the **Original** file or convert to **JPEG** with configurable **Quality** and optional **Size limit**. Videos are always sent as they are.
- **RAW + JPEG**: For paired files, send **Both**, **RAW**, or **JPEG** only. A paired HEIF is sent where the JPEG would be, but a conversion to JPEG is always made from the RAW.
- **Voice memos**: Optionally include attached camera voice memos.
- **Operations**: When sending as JPEG, you can apply the photo's [**Crop**](/docs/browsing-and-culling#crop-and-straighten) with its straightening, **Resize**, **Convert to sRGB**, and add a **Watermark**. For all transfers, you can apply a **Template**, **Rename** files on upload, **Save copy** locally, and write an **Upload log**.

Some cameras, such as the Sony α7 III, α9 II and α6400, put only a 1616 px preview in their raw files, so a JPEG made from such a raw is no larger than that. The Upload dialog says how many photos this applies to. For full size, shoot RAW + JPEG on those cameras and send the **JPEG**, or export from a raw editor.

**Convert to sRGB** is off by default. It converts pictures from Adobe RGB and other RGB color profiles, and marks the sent file as sRGB with an embedded profile. A watermark keeps its own colors. Originals sent unchanged are never converted. A photo whose colors cannot be converted, because its profile is damaged, is neither RGB nor grey, or it is marked uncalibrated and has no profile, is not sent and shows the reason. A JPEG made from a picture with a grey profile is converted whether this is on or not.

## Uploading photos

- Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="U" data-mac="U">U</kbd> to send the current selection immediately to your default destination.
- Press <kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="Alt" data-mac="⌥">Alt</kbd> <kbd data-windows="U" data-mac="U">U</kbd> to open the Upload dialog, choose a destination preset, or adjust sending options for the current batch.

A photo's thumbnail shows where its upload stands: sending or waiting while any of its files is still to go, then failed while one of them is listed as failed under **Uploads** and can be retried, even if another file arrived. A photo with nothing left in that list is shown as sent once any send of it has arrived. The **Sent**, **Unsent** and **Failed** filters follow the same mark.

Select **Uploads** in the left sidebar at any time to check progress, view completed transfers, or retry failed items. If the server cannot be reached, or is too full to take the connection, uploads show **Waiting for connection** and carry on by themselves once it can be, also after you restart PhotoRig; press **Retry** to try at once or **Cancel** to stop. A connection that breaks during a transfer is retried, and the upload fails after five tries in which the server got no further into the file. When two or more uploads have failed, **Retry all** starts them again in the order they were sent. It leaves canceled and waiting uploads as they are.

You can rename or move photos, or undo either, while they upload: each upload stays with its photo and arrives under the name it had when you sent it. Deleting a photo ends its unfinished uploads with **Photo deleted**, except a file that is already going out. If PhotoRig closes while photos are being renamed or moved, their unfinished uploads ask to be sent again.

Retry uses the server, user name, sign-in, and trusted certificate the destination has now, so you can correct a destination or trust its certificate and send again. The remote folder and file name stay as they were. An upload that had already sent part of a file is not moved to another server: send the photo again. When a saved destination starts to name another server, its unfinished uploads fail instead of signing in to the old one; one that is already transferring may finish.

### When the second file of a pair arrives later

With **Auto-send tagged** on, a photo you tag while only its RAW or only its JPEG has arrived is completed when the other file lands, also in a folder you aren't looking at. This is for presets that have already taken the photo, whether it is still waiting or has been sent, and it follows the preset's **RAW + JPEG** choice:

- A file that hasn't started going out is swapped or added to, so the server gets what a send of the pair would give it. What has gone out stays, and the other file is added if the preset wants it. A failed file waits for your retry.
- With **Save as JPEG** the client gets one picture: nothing more is sent once it has gone out.
- Canceled sends, untagged photos and presets whose **Auto-send tagged** you have since turned off get nothing.

The second file gets the same name as the first, without using another `{seq}` number. The exception is a `{seq}` name whose first send is no longer in the uploads list, for instance after a restart: the second file then takes the next number. A send you started yourself stays as it was queued, unless it went to a preset that has Auto-send on: that preset counts as having taken the photo.
