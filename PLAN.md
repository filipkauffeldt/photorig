# PhotoRig: plan

A personal, open-source (GPL-3.0-or-later) photo ingest and culling tool in the spirit of Photo
Mechanic, built in Rust on [Rune](https://github.com/anomalyco/rune). This is rapid prototyping:
the goal is a build the owner can test with real cards, not polish.

## What it must do

1. **Ingest up to five cards at once** (CFexpress Type B, XQD, SD). Each card copies in filename
   order, and images appear in the browser as they land, so culling starts while ingest runs.
2. **Apply an IPTC metadata template during ingest.**
3. **Code replacement** in metadata text (`=23=` → "Jane Doe (23)"), Photo Mechanic-style.
4. **Copy and paste metadata** between images, per field.
5. **Fast previews** from the JPEG embedded in each RAW file.
6. **Upload** over FTP, FTPS and SFTP.
7. **Every key is remappable**, from a TOML file and from an in-app editor.
8. Runs on macOS, Windows and Linux.

Cameras that must work: **Nikon D5, Nikon Z6, Nikon D750**.

Raw formats that open like NEF: **NEF, NRW, CR2, CR3, ARW, DNG, ORF, PEF, RW2 and SRW**. All
but CR3 are TIFF-based and carry an embedded JPEG preview; one raw reader in `cull-preview` handles
them, with per-format code only where a format stores its preview or header differently (CR2 and
DNG JPEG strips, DNG SubIFDs, the Olympus and Pentax maker notes, Panasonic's own TIFF magic and
`JpgFromRaw` tag). CR3 is an ISO base media file: the same reader walks its boxes, reads the
CMT1 and CMT2 TIFF blocks with the TIFF code, and takes the THMB thumbnail, the PRVW preview and
the full-size JPEG of the first track. Nikon-only extras (focus point, in-camera rating, the lens
table) stay Nikon-only. Fujifilm RAF is not planned.

## Decisions

- **No catalog.** Folders are the library. Metadata lives in XMP sidecars (`<basename>.xmp`) next
  to raw files and embedded in JPEGs; raw files are never modified. SQLite holds only app state (thumbnail
  cache index, ingest ledger, upload queue).
- **Ingest order:** each card copies in sorted relative-path order (`DCIM/100NCZ_6/_DSC0001.NEF`,
  …). The browser sorts by capture time then filename by default, with a toggle for per-card
  filename order. Two bodies can both produce `DSC_0001.NEF`; rename-on-ingest handles collisions.
- **One copy worker per card**, never parallel reads within a card.
- **One read per file:** the bytes read from the card feed the primary write, the backup write,
  the hash and the preview extraction. No second read from the card.
- **Metadata at ingest:** XMP sidecar for raw files; XMP + IPTC-IIM embedded for JPEG while
  streaming.
- **Pure Rust where practical**, even though GPL is fine, because C dependencies make
  three-platform builds painful. Exceptions need a reason in the PR.
  Exceptions so far:
  - **libjpeg-turbo** (cull-app's default `turbojpeg` feature): thumbnail and screen-size decodes
    are faster, and peaks on large JPEGs are much lower, because it decodes at a fraction of full
    size instead of decoding in full and shrinking. Needs CMake and NASM; `--no-default-features` builds with zune-jpeg instead.
- **No network without opt-in.** No telemetry. The app makes no network call the user didn't
  ask for: uploads, and the update check once the user has switched it on (see Wave 5).
- **Ratings, labels and tags** go to XMP: `xmp:Rating`, `xmp:Label`, and `photomechanic:Tagged`
  (namespace `http://ns.camerabits.com/photomechanic/1.0/`) for interoperability.

## Design: OpenCode Desktop style, monochrome

The owner chose this direction. Every UI PR is reviewed on screenshots, and "works but looks
rough" is sent back. Reference mockups (PNG + HTML source) live on the owner's
machine, outside the repo: `o1-library.png` (grid) and `o2-single.png` (single view). Match them.

- **Base Rune's OpenCode theme.** Build the app's `Kit` from `rune-theme-opencode` (in the Rune
  checkout under `themes/opencode`) and use `rune-kit` components (buttons, segmented control,
  selects, text fields, keybind chips, tooltips, menus). Override the accent to white. Define it
  once in `crates/app/src/theme.rs`; views never hard-code colours or sizes.
- **Structure:** the left sidebar sits directly on a near-black base (~`#0a0a0b`), with no
  border. All content lives in one raised sheet (~`#161617`) with ~12 px rounded corners and a
  hairline border, inset 8 px from the window edge. Inside the sheet: a header row (breadcrumb
  `Library / <folder>`, filter pills, sort, a Grid/Single/Compare segmented control), the body,
  and a muted footer (folder path, counts).
- **No superfluous copy.** No explanatory sentences, helper text, empty-state essays or
  labels that repeat what is visible. Short nouns for labels ("Caption", "Keywords"), counts as
  numbers. **No keyboard shortcut hints anywhere in the UI** (no `Ctrl+G` chips, no `Tab Panels`
  footer hint): shortcuts live only in the ? / F1 overlay and Settings → Keyboard. If an element needs a
  sentence to be understood, redesign the element. Status text is terse ("copying", "3 / 1,248").
- **Very little colour.** Grey surfaces with no tint. White is the only accent: selection
  outline, filled tag square, active pill and segment, primary button, progress fill. Colour
  appears only in the photos and in 7 px colour-label dots. No blue buttons or coloured badges.
- **Sidebar:** icon + label nav rows (Ingest, Search, Uploads) with soft rounded (~7 px)
  hover and selected fills. Sections Cards (per card: name, MB/s, a 2 px white progress line,
  `done / total`, media type, ETA), Folders and Cameras, each with counts.
- **Grid:** bare thumbnails, with no cell boxes and never cropped, on the sheet background.
  Generous gutters. Caption line under each image: filename in mono (dim; bright when selected),
  stars, label dot, tag square. Selection is a 2 px white outline with a 3 px offset. Files
  still copying show as plain raised placeholders labelled "copying".
- **Scrolling in single view moves through the photos**: wheel down / right = next,
  up / left = previous, one photo per notch, at Fit and zoomed (zoomed, the next photo keeps the
  zoom and spot). Trackpad deltas accumulate to a threshold at Fit so a flick doesn't skip ten;
  zoomed, the trackpad pans. Drag pans. Filmstrip wheel scrolls the strip.
- **Voice memos:** a photo with a memo shows a small speaker mark on its cell and filmstrip
  frame. In single view a play button (and a remappable key) plays it; playback never blocks
  culling.
- **Single view:** the photo fits the stage, with a filmstrip below (current frame outlined,
  others dimmed). Every filmstrip frame shows the same marks as a grid cell, small: tag square,
  stars and colour-label dot, on a slim line under the frame (or a subtle overlay at the
  bottom edge), readable at a glance while culling. Frames keep their own aspect ratio:
  portrait frames are narrower, with no filled boxes or black gaps beside them. The metadata sidebar sits on
  the right.
- **Metadata sidebar (right, inside the sheet, hairline divider):** filename, stars, label,
  tag; Taken / Camera / Exposure rows; Caption (filled rounded box); Keywords
  (rounded chips with ✕, then an inline "Add keyword…" field); IPTC fields as filled
  rounded inputs, with the active template name. When a code was replaced, a quiet hint line
  shows `=code= → replacement`.
- **Tab** hides both side panels and leaves the full-width grid or photo.
- **A collapsed panel can always be reopened** by the same button. When the left sidebar is
  collapsed, its toggle moves into the sheet header just before the breadcrumb (as OpenCode
  Desktop does: `demo/opencode/sidebar-closed.png` in the Rune checkout). ⌘B toggles the left
  sidebar, ⌘⇧B the metadata sidebar, Tab both. Panel visibility is remembered.
- **Scalable grid:** thumbnail size is continuous, from about 6 small thumbnails per row up to
  2 large ones. ⌘= / ⌘− step it (in single view the same keys zoom the photo),
  ⌘ + wheel or pinch scale smoothly around the pointer, and a slim slider sits in the footer.
  The focused photo stays in view while scaling. The size is remembered.
- **Type:** Inter (13 px body, 12 px secondary, 14 px breadcrumb). Mono for filenames, counts
  and timestamps (JetBrains Mono, or Rune's bundled mono), with tabular figures.
- **Motion:** snappy. Key presses update instantly, and culling never waits on an animation.
- Every UI PR attaches headless `--snap` screenshots of each screen it touches.

## Metadata sidebar contents (same as editing-experiment)

Port the panel from `editing-experiment/apps/desktop/src/renderer/metadata-fields.ts`,
`components/MetadataPanel.tsx` and `components/LibraryInspector.tsx`. Labels in the UI are the
ones below; the `MetadataFields` field each maps to is in parentheses.

- **Info rows:** File, Size (`w × h`), Taken (with sub-seconds), Camera, Lens, Rating.
- **Caption group, always open:** Caption (`description`, multi-line), Keywords (chips),
  Headline (`headline`), Object name (`title`).
- **Folded groups, opened on click, remembered:**
  - Credits: Byline (`creator`), Byline title (`creator_job_title`), Credit (`credit_line`),
    Source (`source`), Copyright (`copyright_notice`), Caption writer (`description_writer`).
  - Location: City, State / province (`province_state`), Country, Country code, Location
    (`sublocation`).
  - Event / job: Event, Job id, Instructions, Date created.

  A folded group's header shows the values that are set in a dim single line, so nothing is
  hidden by folding.
- **Template differences:** a field whose value differs from the active template gets a quiet
  `≠ template` mark next to its label (hover shows the template value), and a folded group
  shows the mark in its header.
- **Several photos selected:** the info rows summarise (shared value, or "Differs"); fields
  show the shared value or a dim "Differs"; ⌘I / ⌘K open batch caption.

## Filters (Photo Mechanic style)

- **Stars:** six checkboxes, 0 (unrated) to 5, all checked by default, plus one on/off toggle
  box for the whole star filter. **Colour labels:** one checkbox per label plus a grey "no
  label" option, all checked by default, plus their own on/off toggle. Tag: tagged / untagged.
- Semantics are "show what is checked": unchecking red shows everything except red; unchecking
  0 stars shows only rated photos. Groups combine with AND. A group's toggle turns that group
  off without losing its checkboxes.
- Compact in the header: tiny star digits and colour dots that dim when unchecked; counts
  per option on hover or in a popover.

## Right-click menu and file management

Right-click on a photo (grid cell, filmstrip frame, single view) opens a compact OpenCode-style
context menu acting on the selection (right-clicking an unselected photo selects it first):

- **Marks:** Tag / Untag; a rating row (0–5); a colour-label row (dots, grey = clear).
- **Metadata:** Copy metadata, Paste metadata, Same as previous, Apply template…
- **Rotate** left / right.
- **Open:** Open in editor, Open with default app, Reveal in file manager, Copy path.
- **Files:** Rename… (one photo: inline name; several: a rename template with `{variables}`
  and a live preview of the first names), Copy to folder…, Move to folder…, Delete… (to the
  system trash, after a terse confirm).
- **Send:** Upload…, Export…
- **Shift capture time…** (sign, h, m, s; previewed on the active photo; NEF via sidecar, JPEG
  via EXIF/XMP/IPTC dates), as in editing-experiment.

Every file operation moves its companions with it: RAW+JPEG pair, XMP sidecar, WAV voice memo.
Name clashes get a numeric suffix, never overwrite. The library updates in place (no reload,
selection and scroll kept). Rename and move are undoable (⌘Z); delete relies on the trash.
Keys: Delete (confirm), F2 rename; both remappable. Right-click on a sidebar folder: Reveal,
Remove from list and, on a folder with others nested under it, Remove with subfolders.

## Folders in the sidebar

The folders the user opened (⌘O or the + button), most recent first, each with the count of its
own photos; an open folder inside another open one is nested under it. Opening a folder shows only
the photos directly in it. After an ingest the app opens the destination folder, or the one folder
the folder template put the photos in.

- The open-folder dialog has an "Include subfolders" box, unticked each time. Ticked, every
  subfolder with photos of its own is listed too, nested, siblings by name. Hidden folders and
  symlinks are skipped. It is Rune's own file dialog with a checkbox (`Tx::show_file_dialog`) on
  every platform; when none can show (Linux without a desktop portal) the app says so.
- The dialog takes several folders at once (Ctrl/Cmd-click, Shift-click). Each opens as its own
  row, the box applies to all, the first chosen is shown, one that can't open doesn't stop the
  rest.
- The list has no size limit: a folder leaves it only when the user closes or removes it. When
  the list doesn't fit, the Folders section scrolls on its own between its header and Cameras,
  keeping room for about three rows; Cameras and Settings stay put, and only when even that
  doesn't fit does the whole sidebar scroll. Opening or switching to a folder scrolls its row
  into view. The folder switcher lists every folder, most recent first, and scrolls to the
  selected card.
- Counting stays off the UI thread: rows show at once, counts fill in as they arrive, and only
  folders whose contents changed since their last count are counted again.

- A folder is stored and compared in one form: canonicalized, with no `\\?\` prefix and no
  trailing separator, and case-insensitive for Windows paths. The recent list is deduplicated
  when settings load, so the same folder never appears twice.
- Folders close like tabs. A ✕ shows on hover of every row and always on the open folder's row;
  a middle click closes a row; `CloseFolder` (`mod+w`, remappable) closes the open folder;
  right-click keeps Reveal and Remove from list. Those remove one folder; Remove with subfolders,
  shown with the number of folders it takes, removes the row and every folder nested under it.
- Closing only removes the folder from the list; nothing on disk is touched. Closing the open
  folder opens the folder that was open before it, the same one the folder switcher
  (`ctrl+Tab`) goes to, or shows an empty library with an Open folder button when none are left.
- While the folder switcher is open, `CloseFolder` closes the highlighted card's view exactly as
  it would with that view open (a set closes all its folders, All asks first). The switcher stays
  open without that card, the selection moves to the next card (the previous one at the end), and
  it closes once no cards are left.

## Resizable panels

Both sidebars and the single-view filmstrip resize by dragging their edge (a hairline handle
that brightens on hover, cursor changes). Double-click resets. Sizes are remembered. The
filmstrip's thumbnails scale with its height.

## Caption and keyword editing (port from editing-experiment)

The owner's previous app, editing-experiment (Electron + TS; read-only
reference), has the caption and keyword behaviour to copy. Port the logic, not the code style:
`apps/desktop/src/renderer/components/CaptionArea.tsx`, `caption-expansion.ts`,
`caption-caret.ts`, `keyboard.ts`, `components/LibraryInspector.tsx` (KeywordsEditor), and
`packages/metadata/src/{code-replacement-tokens,caption,variables,template}.ts`.

- **⌘I** focuses the caption. The caret skips the caption start rules from Settings → Metadata
  (Text or Pattern, stacked; default a 6- or 8-digit date) and the spaces after them; otherwise
  it goes to the start. Nothing is selected.
  If panels are hidden (Tab), they are shown first. With several photos selected, ⌘I opens
  batch caption instead.
- **⌘K** focuses the keyword input, empty, ready for a new keyword. Enter adds it (no
  duplicates); Backspace in an empty input removes the last chip; blur adds what was typed.
  Several selected: batch caption on keywords.
- **Instant code replacement:** the code delimiter is `=` (Photo Mechanic 6+). A known `=code=`
  is replaced the moment a typed edit completes it: typing its closing `=`, or a character,
  Backspace or Delete leaving the caret inside or right after it. Pastes, undo/redo and IME
  composition never trigger it. The code must sit on one line.
- **⌘Z right after a replacement** removes the code and what it wrote, as if the code had never
  been typed (one of two spaces collapses). The next ⌘Z continues with normal undo; Redo brings
  the replacement back.
- **`{variables}` and unknown codes** expand on blur or **Ctrl+Space** (expand everything now).
  Codes expand before variables, so a code's replacement may contain variables. Unresolved
  tokens are listed under the field.
- **Alt+→ / Alt+←: save and move on.** Works while a field has focus (it is a command, not
  text). It commits the field as a blur would (expanding codes and variables, saving), moves to
  the next / previous photo in the current order, and puts focus back in the same field on the
  new photo, with the caret placed as ⌘I / ⌘K would. Outside a field it just saves and moves.
  For captioning a sequence without touching the mouse.
- **Alt+0–5 sets the rating even while a text field has focus** (a command, not text), so
  photos can be rated mid-caption. Plain 0–5 still rate outside fields.
- **Escape** leaves a field. While a text field has focus, plain-key shortcuts (T, 1–5, G…)
  type text; `mod` chords still work. Dead keys, IME composition and AltGr never fire shortcuts.
- **Auto-advance** (off by default): tagging, rating or labelling a single photo moves to the
  next one.
- Default shortcuts are in `cull_core::Keymap::default_bindings()` (from editing-experiment):
  T tag; 0–5 rating; ⌘1–5 labels, ⌘0 clears; G / E / V grid / single / compare; Tab panels;
  ? and F1 shortcut list; ⌘F search; ⌘←/→ rotate; ⌘Z / ⌘⇧Z undo / redo; ⌘I / ⌘K caption /
  keywords; Ctrl+Space expand; Alt+→ / Alt+← save and move to next / previous; ⌘⇧C copy metadata (default fields), ⌘⇧V paste, ⌘⌥V same as previous (all undoable); ⌘E open in editor; ⌘⌥U upload
  dialog; ⌘⇧E export; ⌘, settings. Everything is remappable.

## Settings, external editor, metadata copy/paste, upload dialog

- **Settings window** (⌘, and an app menu entry), OpenCode-style sheet with a tab list on the
  left: General (theme, auto-advance, sort), Ingest (destination and backup folders, rename and
  folder templates, default template), Metadata (templates, code replacement files, delimiter),
  Keyboard (the keymap editor: search actions, click to record a chord, conflict warning,
  reset to defaults), Upload (destination presets; passwords via the OS keychain), Editor,
  Cache. Settings persist as TOML in the platform config dir.
- **Open in external editor** (⌘E): opens the selected photos in a configurable app
  (Settings → Editor: app path or command, arguments with `{files}`; default to the OS
  "open with" when unset). Option for which file to send for RAW+JPEG pairs (RAW or JPEG).
- **Copy / paste metadata:** ⌘⇧C copies the focused photo's default field set at once,
  with no dialog; the default set is configured in Settings → Metadata (initially all IPTC
  fields). It never copies capture time, camera / EXIF data, file names, ratings, labels or
  tags. ⌘⇧V writes the copied fields to every selected photo. Plain ⌘C / ⌘V are never bound
  to metadata: they stay text copy and paste. A per-copy field picker is deferred;
  `CopyMetadata` stays unbound until then.
- **Apply template** (⌘T, and an "Apply" button beside the template name in the metadata
  sidebar's IPTC header): applies the active template at once to every selected photo, with
  codes and variables expanded per photo. The template alone decides, as in Photo Mechanic: the
  fields it ticks are set, each in its own mode from the template editor (Replace unless set
  otherwise), and the rest are untouched. No dialog; one undo step, with the same toast as
  paste. The right-click menu's "Apply template", the editor's Apply, ingest and uploads follow
  the same rule. **Clicking the template name** opens the picker (saved and recent templates,
  Photo Mechanic `.xmp` or TOML, Browse…) only to *choose* the active template: choosing
  applies nothing. With no active template the
  row reads "No template", and Apply, ⌘T and the menu entry (shown as "Apply template…") open
  the picker, and picking one applies it once and makes it active. The active template is the
  one used for `≠ template` marks and is the same template the ingest sheet applies: one
  setting, `metadata_template`, shared by the sidebar, Settings → Metadata and the ingest
  sheet's Template field. An older `[ingest] template` is moved into it on load.
- **Buttons at the bottom of the metadata sidebar:** Copy, Paste, Previous, pinned to the
  sidebar's bottom edge. **Copy is a split button**: the main area copies the default field set;
  a small `⋯` area inside the button's right edge (a button within the button, divided by a
  hairline) opens a field picker popover (checkboxes per field, All / None, remembered) and the
  copy uses the checked fields. Paste is disabled until something is copied. Previous = same as
  previous. Same undo and toast as the keyboard versions.
- **Same as previous** (⌘⌥V): fills the selected photo(s) with the default field set of the
  photo just before the first selected one in the current sort order, without copying first.
  For captioning a sequence: caption one, step to the next, ⌘⌥V, tweak.
- **Every paste can be undone.** Each ⌘⇧V or ⌘⌥V is one undo step covering all photos
  it touched: ⌘Z restores every field it overwrote, exactly as before (sidecars and embedded
  metadata included), and ⌘⇧Z redoes it. After a paste a quiet toast says "Pasted 6 fields to
  12 photos" with an Undo button. Applying a template to existing photos follows the same rule.
- **Upload without a popup** (⌘U, and the right-click menu / sidebar "Send"): sends the
  selection straight to the default destination (the last one used, or the one marked default
  in Settings → Upload) with its saved options. No dialog, no modal anything. Progress shows in
  the sidebar Uploads row (count + thin progress line) and as a tiny per-photo mark; the list of
  jobs opens as a non-modal side panel or popover only when clicked. Culling continues
  uninterrupted. The dialog below is only for choosing a different destination or options.
- **Send options** (Photo Mechanic's uploader as the reference), saved per destination and used by
  both ⌘U and the dialog, which shows them grouped (Destination / Transmit / Operations):
  - **If the file exists on the server:** Replace / Skip / Rename uniquely.
  - **Transmit:** Original, or Saved as JPEG with a quality slider and an optional "limit file
    size to N MB" (re-encode down until it fits). RAW+JPEG: both / RAW only / JPEG only.
    Send WAV voice memos (off by default).
  - **Image processing** (only for Saved as JPEG): apply the crop (`crs:` crop, as the crop
    preview reads it), optional resize (off by default).
  - **Apply a metadata template** to the transmitted copy only (originals untouched).
  - **Rename as** a `{variables}` template, with a `{seq}` counter per destination.
  - **Save a copy of transmitted photos** in a subfolder (default `sent`) or a chosen folder.
  - **Upload log** to a chosen folder (one line per file: time, destination, name, result).
- **Upload dialog** (⌘⌥U): destination preset picker, the selection count, rename/resize
  options, Send. Progress goes to the sidebar's Uploads row and never blocks culling.

## Crates

| Crate | Path | Owns |
|---|---|---|
| `cull-core` | `crates/core` | Shared types: `ImageRecord`, `IngestEvent`, `MetadataFields`, `Action`, `Keymap`. **Coordinator-owned.** |
| `cull-preview` | `crates/preview` | Raw parsing (NEF, NRW, CR2, CR3, ARW, DNG, ORF, PEF, RW2, SRW), embedded JPEG extraction, scaled decode, thumbnail cache |
| `cull-meta` | `crates/meta` | XMP sidecars, IPTC-IIM, JPEG embedding, templates, variables, code replacement |
| `cull-ingest` | `crates/ingest` | Card detection, per-card copy pipeline, backup, verify, ledger, rename |
| `cull-transfer` | `crates/transfer` | FTP / FTPS / SFTP upload queue |
| `cull-app` | `crates/app` | The Rune UI |
| `cull-cli` | `crates/cli` | `cull` binary; one module per package (`src/<package>.rs`) |

Library crates never depend on Rune. Only `cull-app` does.

## Prior art

editing-experiment is the owner's earlier Electron app with the same goals and a
Rust core. Use it as a read-only reference for behaviour and formats: `crates/core/src/`
(`preview.rs`, `drives.rs`, `orient.rs`, `info.rs`), `packages/ingest`, `packages/metadata`.
Port logic into idiomatic Rust; don't copy its architecture.

## Test data

- Sample photos live outside the repo. Tests find them through environment variables and skip
  when unset: `PHOTORIG_SAMPLES` is a folder of NEFs, `PHOTORIG_RAW_SAMPLES` a folder of other
  raw formats. **Read-only**: copy into a temp dir before anything writes.
- Fake cards: a folder with a `DCIM/` tree. Ingest must accept a folder path as a card. Tests may
  use a test-only slow reader; production code never rate-limits.

## Work packages

### Wave 1 (independent; at most two running at once to spare the machine)

#### A. `cull-preview`: NEF previews
- Parse NEF (TIFF, little or big endian). Find:
  - the full-size `JpgFromRaw` (tags 0x0201/0x0202 in a SubIFD, via tag 0x014A in IFD0),
  - the smaller preview in the Nikon MakerNote `PreviewIFD` (MakerNote starts with `Nikon\0`
    and contains its own TIFF header; offsets are relative to it),
  - the 160 px thumbnail as a last resort.
- Parse the basics for `ImageRecord`: `DateTimeOriginal` + `SubSecTimeOriginal`, `Orientation`,
  `Model`, body serial (Exif 0xA431 or Nikon MakerNote 0x001D).
- Work from a byte slice (`&[u8]`, for ingest's in-memory path) and from a file (read only the
  header and the JPEG range; don't read 25 MB to get a 200 KB preview).
- Decode JPEG to RGBA at reduced size. Prefer libjpeg-turbo's DCT scaling (`turbojpeg` crate) if
  it builds cleanly; otherwise `zune-jpeg` + resize. Measure both on the sample NEFs and report.
- Apply orientation from the NEF's EXIF.
- Disk cache: thumbnails (longest edge ~320 px) and screen previews (~2048 px) keyed by path +
  size + mtime, under the platform cache dir.
- `cull preview <file.NEF>… --out <dir>` writes the extracted JPEGs and prints sizes and timings.
- Done when: all four sample NEFs yield a full-size JPEG and a small preview, correct
  orientation and capture time, with per-file extraction and decode timings in the PR.

#### B. `cull-meta`: metadata, templates, code replacement
- XMP read/write with `quick-xml`. Map every `MetadataFields` field to IPTC Core/Extension XMP
  properties, plus rating, label and tag.
- **Merging into an existing sidecar must preserve unknown properties** (Lightroom's `crs:`
  develop settings and anything else). Never clobber.
- IPTC-IIM encode/decode (record 2 datasets, `1:90` UTF-8 marker), wrapped in a Photoshop IRB
  (`8BIM` 0x0404) for JPEG APP13.
- JPEG embedding: rewrite APP1 (XMP) and APP13 (IIM) segments, preferably as a streaming
  transform (`reader -> writer`) so ingest can apply it while copying.
- Templates: `MetadataFields` values plus a per-field mode (replace / fill empty / append); a
  field the template leaves out is untouched. Variables such as `{filename}`, `{filenamebase}`,
  `{camera}`, `{serial}`, `{date:%Y-%m-%d}`, `{seq}`, `{city}`. Templates save/load as TOML.
- Code replacement: Photo Mechanic format and semantics, delimiter `=` by default (configurable);
  tab-delimited files with `code<TAB>replacement` per line; several files active at once (later
  ones override). Provide `instant_replacement(text, caret)` for as-you-type replacement and
  `expand(text, context)` (codes first, then variables, reporting replaced ranges and unresolved
  tokens) for blur / Ctrl+Space / templates. Port the rules from editing-experiment's
  `packages/metadata/src/code-replacement-tokens.ts` and `variables.ts` (see "Caption and
  keyword editing").
- Import Photo Mechanic `.XMP` metadata templates (editing-experiment's `template.ts` shows how).
  Every field replaces unless Cull saved per-field modes in the file (`cull:FieldModes`);
  `cull meta apply-template --mode` picks another mode for a file without them.
- Copy/paste: given source fields, a per-field mask and a mode, produce the result for a target.
- `cull meta read|write|apply-template|expand` subcommands.
- If `exiftool` is installed, tests use it as an oracle for round trips; skip those tests when
  it isn't.
- Done when: a template with variables and codes applies to a NEF (sidecar) and a JPEG
  (embedded), and the result reads back identically, including into an existing sidecar with
  extra properties.

#### C. `cull-ingest`: multi-card ingest
- Card detection: poll mounted volumes (~1 s) for ones containing `DCIM/` (`sysinfo` disks or
  per-OS mount lists); folders can be added as cards manually.
- Per card: list `DCIM/` recursively, sort by relative path, emit `IngestEvent::CardListed`, then
  copy one file at a time: read fully into memory → write primary and backup (optional) as
  `.part`, `fsync`, rename → hash (xxh3) → optional verify by re-reading destinations → emit
  `FileCopied`.
- Up to five cards concurrently, one worker thread each. Bounded memory (e.g. at most two
  in-flight files per card).
- Destination layout and renaming with variables (`{date}`, `{camera}`, `{card}`, `{seq}`,
  `{filename}`), sequence numbers that continue across cards in one session, collision safety.
- **Renaming is optional and off by default:** files keep their camera names. A Rename toggle
  enables the rename template; the folder template is optional too (empty = straight into the
  destination). A name clash only adds a numeric suffix.
- **Ingest options** (per ingest, remembered): file types RAW / JPEG / All; lock state
  Locked only / Unlocked only / All (camera-protected files carry the read-only attribute);
  **incremental ingest**, i.e. skip what the ledger says was already copied (on by default).
  The card list has a refresh button, and folders added as cards can be removed (✕), not only
  unticked.
- RAW+JPEG pairs (same basename) become one record. A WAV voice memo with the same basename
  (Nikon `DSC_0001.WAV`) is copied with it and attached as `ImageRecord::voice_memo`.
- Everything in `DCIM` is copied, videos included, through a streaming path for large files.
  Ingest is never throttled; read and write as fast as the hardware allows.
- Ledger in SQLite (`rusqlite` with the `bundled` feature) keyed by card identity + relative path
  + size + mtime: re-inserting a card copies only new files; an interrupted ingest resumes.
- Hooks so wave 2 can plug in preview extraction and metadata writing without `cull-ingest`
  depending on those crates: e.g. a `FileProcessor` trait called with the in-memory bytes that
  can return parsed info, a preview JPEG, sidecar bytes, or a transformed JPEG.
- Never delete or modify anything on a card. Eject is out of scope for now.
- `cull ingest <card-or-folder>… --dest <dir> [--backup <dir>]` prints
  events as they happen.
- Done when: three fake cards (copies of the samples, renamed into hundreds of files) ingest at
  once, events arrive in filename order per card, a re-run skips everything,
  and killing it mid-run then re-running completes cleanly.

#### D. `cull-app`: Rune grid and loupe spike (decides whether Rune works for this)
- Window with a thumbnail grid (contact sheet) and a loupe view.
- Grid: virtualized. Rune documents `virtual_rows`, not a 2D grid; try rows of N cells and
  report. Must handle 10,000 items: use synthetic RGBA thumbnails plus a `--folder <dir>` mode
  that decodes real JPEGs/NEF previews (use the `image` crate or the embedded-JPEG bytes
  directly until `cull-preview` lands).
- Decode off the UI thread (`rune::task` / `Latest<T>` / `Live<T>`); show placeholders until
  pixels arrive. Drop textures for rows far off-screen; report GPU/RAM use.
- Loupe: one image fit-to-window, `z` toggles 100%, left/right moves with prefetch of neighbors.
- Keyboard: dispatch through `cull_core::Keymap` (chords parsed with Rune's `Chord`), loading
  user overrides from the config dir as TOML. Tag (`t`), rating (`0`–`5`) and label shown on
  cells.
- Headless check: Rune can render to PNG (`--snap`); attach screenshots to the PR.
- Done when: the PR reports scroll smoothness and memory with 10,000 items, loupe switch time,
  and any Rune limitations found, with a clear "Rune is fine / Rune is a problem because…".

#### E. `cull-transfer`: upload queue
- FTP and FTPS (`suppaftp`), SFTP (`russh` + `russh-sftp`). Keep any async runtime inside the
  crate; expose a plain API: enqueue jobs, receive progress events over a channel, cancel.
- Destination presets (host, port, protocol, user, remote dir, passive mode); passwords via the
  `keyring` crate, never in config files.
- Retries with backoff, resume where the protocol allows, upload to a temp name and rename.
- Tests against in-process servers where possible (e.g. `libunftp` as a dev-dependency); SFTP
  against `localhost` sshd when available, skipped otherwise.
- `cull upload <files>… --to sftp://user@host/path` (or a preset name).
- Done when: FTP and SFTP uploads of the sample NEFs succeed in tests or a documented manual run,
  including a retry after a dropped connection.

### Wave 2 (after A, C and D merge): first testable build

- **F. Live ingest in the app (headline feature):** ingest panel (choose cards and destinations,
  template), wire `cull-ingest` hooks to `cull-preview` and `cull-meta`, grid fills live as files
  land, cull while copying.
- **G. Metadata UI:** the right sidebar's caption and keyword editing exactly as in "Caption and
  keyword editing", IPTC fields, batch caption, template editor, metadata copy/paste/same-as-previous with undo.
- **H. Settings window and culling polish:** the Settings window (all tabs, including the keymap
  editor with conflict detection), open in external editor, ratings/labels/tags filters, sort
  toggle, multi-select, auto-advance.
- **I. Upload dialog and export:** ⌘⌥U upload dialog, destination presets, auto-send tagged,
  export (copy/rename, resized JPEG with metadata).

### Wave 3: driven by the owner's testing
Capture time sync between bodies, compare view, settings, eject, packaging.

### Wave 4: from the 2026-12-03 review

Mockups: `wave4-review.png` (HTML source next to it, on the owner's machine). Real Z 6 match
samples: 91 NEFs next to the `PHOTORIG_SAMPLES` folder (read-only; copy before writing).

- **J. Camera data in the info panel.**
  - Exposure row: shutter, aperture, ISO, exposure compensation (`1/500  f/4  ISO 1600  −0.3`);
    Focal row (`35 mm`). Read from Exif in NEFs **and JPEGs**; JPEGs currently show no info.
  - Lens row shows the lens model name (Exif LensModel, else a Nikon lens ID table), not the
    focal/aperture range.
  - Histogram under the info rows, computed from the screen preview off the UI thread, with
    small corner marks that light when highlights or shadows clip.
  - Template variables `{shutter}`, `{aperture}`, `{iso}`, `{exposurecomp}`, `{focallength}`,
    `{lenstype}` (lens name), `{lens}` (focal length, as in Photo Mechanic).
  - Focus point: draw the focus point (and fainter other active AF points) from the Nikon
    MakerNote AF info as a thin frame in the single view. **Off by default**; a toggle action
    (unbound) and a Settings switch. Zoom to 100% centres on the focus point when one is known.
- **K. Polish and ingest.**
  - Filter bar: each group starts with its icon (tag, star, label circle); clicking the icon
    toggles the group, dimmed when off. Remove the "All n" chip; a "Clear" text action appears
    only while something is filtered out.
  - Sidebar: remove the "Send" button on the Uploads row; while sending show `5 / 12` and a thin
    progress line.
  - Switches: on = light track with dark knob, off = dark track with grey knob.
  - Ingest sheet: "Folder" becomes "Subfolder" with a "None" placeholder and a muted line with
    the resulting path; an eject icon per card row; "Eject when done" switch that ejects each
    card after its copy and verify finish (Linux udisks/umount, Windows, macOS diskutil).
  - Templates show their name everywhere (sidebar, upload dialog, ingest sheet, settings): the
    template's own name if it has one, else the file stem; never `.toml`/`.xmp`.
- **L. Capture time, pairs, watermark** (after J and K).
  - Capture time: "Shift capture time…" (right-click, from PR #15) already does the flow the
    owner wants (filter by camera, select all, shift by a typed offset, written to XMP). Fix:
    the shift is undoable with Ctrl+Z like metadata edits; the corrected time must win
    everywhere (reading shooting info must not overwrite `record.capture_time` with the NEF's
    time, and the cached "Taken" text refreshes after a shift); a shifted photo shows a muted
    `camera 18:27:37` line under "Taken".
  - RAW+JPEG pairs: metadata edits and capture-time shifts also update the companion JPEG's
    embedded XMP/IPTC.
  - Watermark in send options: off by default; PNG logo or text, 3 × 3 position, size, opacity.

### Wave 5: CI, releases and updates

Modelled on pixlad's `.github/` (CI, Package, Build packages, Release, Labeler). Same platforms:
macOS arm64 dmg, Windows x64 nsis installer, Linux x64 rpm and AppImage. Nothing is signed with a
certificate a vendor trusts: Windows shows SmartScreen, the Mac build is signed ad hoc, and the
first Mac install needs System Settings → Privacy & Security → Open Anyway. Every release file is
signed with the owner's own minisign key instead, so the updater and users can check it.

The repo keeps `version = "0.0.0-dev"`. Pull request and `main` builds are `0.0.0-dev.g<sha>`;
the release workflow writes the release version into `Cargo.toml` for its build only and tags the
commit. Nothing is committed back. `.github/` and packaging metadata are coordinator-owned.

- **M. CI** (`chore/ci`).
  - `ci.yml` on pull requests and `main`: `cargo fmt --check`, `cargo clippy --workspace
    --all-targets -- -D warnings` and `cargo test --workspace` on Linux, Windows and macOS.
    CMake and NASM for libjpeg-turbo; `Swatinem/rust-cache`; toolchain from
    `rust-toolchain.toml`. Runners may use `--workspace`; the rule against it is for the shared
    build machine.
  - Sample tests skip in CI (no `PHOTORIG_*` set). A later option: a small set of freely
    licensed raws from raw.pixls.us, downloaded and cached. Never the owner's NEFs.
  - `labeler.yml` and `.github/release.yml`: `internal` and `website` labels keep pull requests
    that change nothing shipped out of the release notes. Shipped: `crates/**`, `assets/**`,
    `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `LICENSE`, `THIRD_PARTY_NOTICES.txt`.
- **N. About and licences** (`feature/about-and-licences`, after M).
  - `THIRD_PARTY_NOTICES.txt` generated from `Cargo.lock` with `cargo-about`, plus what is not a
    crate (Inter, libjpeg-turbo). CI fails when it is out of date. Compiled into the binary and
    copied into every package.
  - Settings → About: version and commit, copyright, the GPL, a filterable list of every part with
    its licence and the text beside it (pixlad's About as the reference). The update controls
    from Q live here.
  - Version from `CARGO_PKG_VERSION` everywhere (diagnostics hardcodes `0.0.1` today);
    `Cargo.toml` to `0.0.0-dev`.
- **O. Packages** (`chore/packages`, after M; parallel with N).
  - Reusable `build-packages.yml` (inputs: version, optional release tag) and `package.yml`
    calling it on every pull request and push to `main`, uploading workflow artifacts only.
  - cargo-packager for dmg (ad hoc `codesign -s -`), nsis and AppImage; `cargo-generate-rpm` for
    the rpm, which cargo-packager cannot build. A `.desktop` file and a hicolor icon set for Linux.
  - File names as in pixlad: `photorig-<version>-mac-arm64.dmg`, `-win-x64.exe`,
    `-linux-x86_64.rpm`, `-linux-x86_64.AppImage`.
  - Smoke test per package: run the packaged binary with `--synthetic 50 --snap out.png --settle
    --config <tmp>` (Linux under Xvfb and mesa) and check the PNG. If the macOS or Windows runner
    has no usable GPU adapter, fall back to a start-and-quit check there and say so.
  - Check first: NSIS may reject a prerelease version like `0.0.0-dev.gabc1234`.
- **P. Release workflow** (`chore/release-workflow`, after O; needs the signing secrets).
  - `release.yml` as in pixlad: run by hand with patch/minor/major and Dry run; refuses any ref
    but `main` or a moved `main`; next version from `vX.Y.Z` tags (first release 0.1.0); tag,
    draft, build, check every file is in the draft, publish as Latest; remove the draft and the
    tag on any failure.
  - Sign every update file with the minisign key (`CARGO_PACKAGER_SIGN_PRIVATE_KEY` and
    `CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD`), write and sign `latest.json` for the updater, and a
    `SHA256SUMS` with a plain minisign `.minisig` so users can verify with `minisign -Vm`. The
    public key goes in the README.
  - The owner generates the key once (`cargo packager signer generate`) and keeps it and its
    password in a password manager. Losing it means installed copies refuse every later update.
- **Q. Updater** (`feature/auto-update`, after N and P; can start against a local feed).
  - A `photorig-update` crate: parse `latest.json`, compare versions (stable releases only, never
    a downgrade), download, verify the minisign signatures of `latest.json` and the package
    against the built-in public key,
    install. `cargo-packager-updater` for the Mac `.app` (replaced in place), nsis and AppImage;
    the rpm downloads, checks, and installs through `pkexec dnf install`. AppImage vs rpm is told
    apart by `APPIMAGE`/`APPDIR`, as in pixlad. HTTP through `ureq` with rustls.
  - Mac fallback: if replacing the `.app` fails, download the dmg and open it. Test on a real Mac.
  - Only release builds can check. Dev builds and source runs never do; a
    `PHOTORIG_TEST_UPDATES` variable points a source run at a local feed for tests.
  - **Opt-in only.** The first time a release build starts, it asks once whether to check for
    updates at startup ("Recommended", but nothing is preselected). The answer is saved and the
    question never comes back; Settings → About switches it later. Until the user agrees, the app
    makes no update request at all, not even at startup. "Check for updates" in About always
    works, because the user asked.
  - The user decides every step: the new version and its notes, Download (with progress),
    Restart. Nothing downloads or installs by itself.
  - Cut v0.1.0 after Q merges, so the first public release can already update itself.
