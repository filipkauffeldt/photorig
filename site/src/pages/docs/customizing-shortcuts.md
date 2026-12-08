---
layout: ../../layouts/Doc.astro
title: Customizing shortcuts
description: Rebind keyboard shortcuts in Settings or edit keymap.toml directly.
---

Every action in PhotoRig can be bound to the keys you prefer. See the [Shortcuts](/shortcuts) reference for the full list of default bindings.

## Remap shortcuts in Settings

Open **Settings → Keyboard** (<kbd data-windows="Ctrl" data-mac="⌘">Ctrl</kbd> <kbd data-windows="," data-mac=",">,</kbd>).

1. Use **Search actions** to filter by action name or current key.
2. Click the key binding next to an action until it shows **Press keys**.
3. Press the new shortcut combination.
4. If that shortcut is already assigned to another action, choose **Replace** to move it.

Click **Reset to defaults** at any time to restore the built-in keymap.

## Editing `keymap.toml` directly

For sharing a keymap between machines or managing bindings in version control, PhotoRig stores custom shortcuts in `keymap.toml` inside your configuration directory:

| Platform | Path |
| --- | --- |
| Windows | `%APPDATA%\photorig\keymap.toml` |
| macOS | `~/Library/Application Support/photorig/keymap.toml` |
| Linux | `~/.config/photorig/keymap.toml` |

You can also point PhotoRig at a separate configuration folder on launch with `--config <dir>`.

### File format

`keymap.toml` contains a `[bindings]` table mapping lowercase key chords to `snake_case` action names:

```toml
[bindings]
"t" = "toggle_tag"
"mod+g" = "ingest"
"mod+u" = "upload_to_default_destination"
"mod+shift+c" = "copy_metadata_default"
"alt+right" = "save_and_next_image"
```

### Modifiers and key names

- **`mod`** maps to `Ctrl` on Windows and Linux, and `⌘` (Command) on macOS.
- **`ctrl`**, **`shift`**, and **`alt`** map to their platform modifier keys (`⌃`, `⇧`, `⌥` on macOS).
- Named keys include `right`, `left`, `up`, `down`, `pagedown`, `pageup`, `home`, `end`, `enter`, `escape`, `tab`, `space`, `backspace`, `delete`, and function keys `f1`–`f12`.

When you change shortcuts in **Settings → Keyboard**, PhotoRig writes the updated file automatically. Before overwriting an existing `keymap.toml` on reset, PhotoRig saves a backup copy as `keymap.toml.bak`.
