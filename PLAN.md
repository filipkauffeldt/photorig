# Culling experiment: plan

A personal, open-source (GPL-3.0-or-later) photo ingest and culling tool in the spirit of Photo
Mechanic, built in Rust on [Rune](https://github.com/anomalyco/rune). This is rapid prototyping:
the goal is a build the owner can test with real cards, not polish.

## What it must do

1. **Ingest up to five cards at once** (CFexpress Type B, XQD, SD). Each card copies in filename
   order, and images appear in the browser as they land, so culling starts while ingest runs.
2. **Apply an IPTC metadata template during ingest.**
3. **Code replacement** in metadata text (`\23\` → "Jane Doe (23)"), Photo Mechanic-style.
4. **Copy and paste metadata** between images, per field.
5. **Fast previews** from the JPEG embedded in each RAW file.
6. **Upload** over FTP, FTPS and SFTP.
7. **Every key is remappable**, from a TOML file and from an in-app editor.
8. Runs on macOS, Windows and Linux.

Cameras that must work: **Nikon D5, Nikon Z6, Nikon D750** (NEF only to start).

## Decisions

- **No catalog.** Folders are the library. Metadata lives in XMP sidecars (`<basename>.xmp`) next
  to NEFs and embedded in JPEGs; NEFs are never modified. SQLite holds only app state (thumbnail
  cache index, ingest ledger, upload queue).
- **Ingest order:** each card copies in sorted relative-path order (`DCIM/100NCZ_6/_DSC0001.NEF`,
  …). The browser sorts by capture time then filename by default, with a toggle for per-card
  filename order. Two bodies can both produce `DSC_0001.NEF`; rename-on-ingest handles collisions.
- **One copy worker per card**, never parallel reads within a card.
- **One read per file:** the bytes read from the card feed the primary write, the backup write,
  the hash and the preview extraction. No second read from the card.
- **Metadata at ingest:** XMP sidecar for NEF; XMP + IPTC-IIM embedded for JPEG while streaming.
- **Pure Rust where practical**, even though GPL is fine, because C dependencies make
  three-platform builds painful. Exceptions need a reason in the PR.
- **Ratings, labels and tags** go to XMP: `xmp:Rating`, `xmp:Label`, and `photomechanic:Tagged`
  (namespace `http://ns.camerabits.com/photomechanic/1.0/`) for interoperability.

## Design: clean and stylish

The UI must look deliberate and calm, like a modern pro photo tool, not a prototype. Every UI PR
is reviewed on screenshots, and "works but looks rough" is sent back.

- **Neutral dark chrome.** Photos are judged on screen, so surfaces are neutral greys with no
  colour cast (background around `#1c1c1e`, cells and panels a step lighter). One restrained
  accent colour, used only for focus, selection and primary actions. Colour labels and the tag
  are the only other colours. A light theme can come later.
- **Images first.** Thumbnails and the loupe image get the space; chrome is thin. No gradients,
  glass or shadows on or around photos. Even, generous grid gutters; images letterboxed inside
  square-ish cells, never cropped.
- **Quiet metadata on cells.** Filename, stars, colour label and tag as small, low-contrast
  overlays or a slim caption row that brightens on hover/selection. Selection is a clear
  accent ring, not a fill.
- **Type and spacing.** Inter (Rune's default), a small type scale (11/12/13/15/20 pt),
  tabular numerals for counts and progress. One spacing scale (4/8/12/16/24), consistent
  corner radii, hairline 1 px separators.
- **Components from `rune-kit`** (buttons, selects, switches, segmented controls, keybind
  chips, tooltips, menus) themed through one `Kit` built with `Kit::from_palette`, defined
  once in `crates/app/src/theme.rs`. No ad-hoc colours or sizes in views; read them from the
  theme.
- **Motion:** snappy and short. Culling must never wait on an animation; key presses update
  instantly, and springs are only for panel and overlay transitions.
- **Progress:** ingest and upload progress is calm and informative (per-card rows with thin
  progress bars, counts, MB/s), never modal.
- Every UI PR attaches headless `--snap` screenshots of each screen it touches.

## Crates

| Crate | Path | Owns |
|---|---|---|
| `cull-core` | `crates/core` | Shared types: `ImageRecord`, `IngestEvent`, `MetadataFields`, `Action`, `Keymap`. **Coordinator-owned.** |
| `cull-preview` | `crates/preview` | NEF parsing, embedded JPEG extraction, scaled decode, thumbnail cache |
| `cull-meta` | `crates/meta` | XMP sidecars, IPTC-IIM, JPEG embedding, templates, variables, code replacement |
| `cull-ingest` | `crates/ingest` | Card detection, per-card copy pipeline, backup, verify, ledger, rename |
| `cull-transfer` | `crates/transfer` | FTP / FTPS / SFTP upload queue |
| `cull-app` | `crates/app` | The Rune UI |
| `cull-cli` | `crates/cli` | `cull` binary; one module per package (`src/<package>.rs`) |

Library crates never depend on Rune. Only `cull-app` does.

## Test data

- `~/ee-samples/nef/`: four Nikon Z 6 NEFs. **Read-only**: copy into a temp dir before anything
  writes. D5 and D750 samples will be added under the same folder when available.
- Fake cards: a folder with a `DCIM/` tree. Ingest must accept a folder path as a card, and offer
  a throttled reader (e.g. `--throttle-mbps 90`) to simulate a slow card.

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
- Templates: `MetadataFields` values plus a per-field mode (replace / append / leave). Variables
  such as `{filename}`, `{filenamebase}`, `{camera}`, `{serial}`, `{date:%Y-%m-%d}`, `{seq}`,
  `{city}`. Templates save/load as TOML.
- Code replacement: configurable delimiter (default `\`); tab-delimited files with
  `code<TAB>replacement` per line; several files active at once; an `expand(text)` function used
  both while typing and when applying templates.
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
- RAW+JPEG pairs (same basename) become one record.
- Ledger in SQLite (`rusqlite` with the `bundled` feature) keyed by card identity + relative path
  + size + mtime: re-inserting a card copies only new files; an interrupted ingest resumes.
- Hooks so wave 2 can plug in preview extraction and metadata writing without `cull-ingest`
  depending on those crates: e.g. a `FileProcessor` trait called with the in-memory bytes that
  can return parsed info, a preview JPEG, sidecar bytes, or a transformed JPEG.
- Never delete or modify anything on a card. Eject is out of scope for now.
- `cull ingest <card-or-folder>… --dest <dir> [--backup <dir>] [--throttle-mbps N]` prints
  events as they happen.
- Done when: three fake cards (copies of the samples, renamed into hundreds of files) ingest at
  once with throttling, events arrive in filename order per card, a re-run skips everything,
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
- **G. Metadata UI:** info panel for selected images, template editor, code replacement while
  typing, copy/paste metadata with field picker.
- **H. Keymap editor and culling polish:** in-app key binding editor with conflict detection,
  ratings/labels/tags filters, sort toggle, multi-select.
- **I. Upload and export UI:** destination presets, send selection, auto-send tagged, export
  (copy/rename, resized JPEG with metadata).

### Wave 3: driven by the owner's testing
Capture time sync between bodies, compare view, settings, eject, packaging.
