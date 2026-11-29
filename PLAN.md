# silverfish: plan

silverfish is a Rust image metadata editor, with viewing built in, for
JPEG, PNG, WebP and TIFF files. It has a command line, a terminal UI and a
desktop window on [rime](https://github.com/alleato-llc/rime), and is built
the way katydid is.

Refined on 2026-11-29 from the
[handoff plan](https://claude.ai/artifact/TXLd9scVPNMCCxUSba45XB), whose first
task (reconcile with katydid and rime) is done here: checked against katydid
at `ce6ea09` and rime at `b50b05b`, both read locally.

## Decisions

| Area | Decision | Why |
|---|---|---|
| Name | `silverfish`; crates `silverfish-core`, `-cli` (binary `silverfish`), `-tui` (run as `silverfish tui`), `-gui` (binary `silverfish-gui`), `-fixtures`, `-oracle` | katydid's naming and split: the CLI binary also hosts the TUI. |
| Workspace | One Cargo workspace with the GUI in it; rime as a path dependency on `../rime/rime`. CI checks rime out beside the repo. | Chosen over dorado's and datos's split (GUI excluded, rime pinned by git rev): one `cargo test --workspace` covers everything. |
| The one exclusion | `silverfish-oracle` is outside the workspace, with its own `Cargo.lock`. | It links Adobe's C++ XMP toolkit and shells out to ExifTool. As a member, every `cargo test --workspace` would need a C++ toolchain. |
| Containers | [img-parts](https://crates.io/crates/img-parts) 0.4.2 for JPEG, PNG and WebP. TIFF files are read and written by our own IFD layer. | img-parts is MIT/Apache, active (release Nov 2026) and models segments and chunks. It does not do TIFF, which is our IFD layer anyway. |
| Formats in v1 | JPEG, PNG, WebP and TIFF, all editable. HEIC, AVIF and JPEG XL later. | The first release covers the formats people edit most. |
| Metadata layers | We own TIFF/IFD (EXIF, GPS), IPTC-IIM and XMP (on quick-xml). ICC is read only. | Anything written back has to be ours; see Library vs build. |
| Fixtures | Generated fixtures in `silverfish-fixtures`, committed as code. Real camera and phone files in `../silverfish-corpus`, a sibling git repo with no remote. | katydid commits no images, but MakerNotes and real-world quirks cannot be generated. |
| MakerNotes | Read, never rewritten. Canon's values are decoded in v1, behind a per-maker `MakerNote` trait and registry; other makers' notes are shown as opaque bytes. Every MakerNote is kept byte for byte where it is. | The writer never moves existing data (step 3), so no MakerNote needs its offsets fixed up in v1. What a maker implementation adds is reading: adding a maker is one implementation, with no change to the writer. |
| Saving | The first save keeps the original as `<name>.bak`; later saves edit the file in place and leave that `.bak` alone. `restore` puts the `.bak` back over the edited file. A `backup` setting (on by default) turns backups off for users who opt in. | Every edit can be undone back to the original until the user chooses otherwise. |
| License | MIT, like katydid and rime. | Decided. |

## What the reconciliation found

Where the handoff plan and katydid differ, katydid wins unless the row says
the difference is deliberate.

| Topic | Handoff plan said | katydid / rime does | silverfish does |
|---|---|---|---|
| GUI-only crate | `meta-gui-kit` outside the workspace for app widgets | katydid has none: GUI logic is a pure `App::step`, tested with `iced_test` | No gui-kit. App widgets (hex view, tag row, diff view) live in `silverfish-gui/src/widgets/`. Promote one to rime when a second app wants it (rime's own rule). |
| Shared layer | Edit pipeline in core | Frontends decide nothing; `files` (validation, overwrite rules), `report` (wording), `storage` (`Source`/`Sink`, `Disk`, `Memory`) | Same layer in `silverfish-core`. Every rule about what is valid, every sentence and every way a file is written lives there. |
| Errors | Not specified | One `thiserror` `Error` in core; CLI prints `katydid: <message>`, exits 1, usage errors 2 | Same, with `silverfish:` as the prefix. |
| Config, logging | Not specified | No config file; behaviour from flags and `KATYDID_*` environment variables; no logging | **Deliberate difference:** one settings file, holding `backup` for now. It is read and written by `silverfish-core` (`settings`), so all three frontends share it. Frontends pass its path, as rime's theme persistence does. Flags and `SILVERFISH_*` variables override it per run. No logging. |
| Output flags | `--format table\|json\|ndjson` | `--json` | `--json`. A command that walks several files prints one JSON object per line (NDJSON). Tables are the default. |
| Tests | Not specified | In each crate's `tests/`, never inline. rime: unit tests in a sibling `foo_tests.rs`. Every parser of untrusted bytes gets a proptest in `tests/properties.rs`. | Same. proptest is part of the gate; cargo-fuzz targets are extra, run on demand. |
| Untrusted input | Bounded offsets, loop detection | Every value read from a file is bounded before use; decoding has a deadline | Same: bound every count and offset, detect IFD loops, cap XMP size, decode previews with a deadline. |
| Writing files | Temp file in the same directory, atomic rename | `Disk`: random-named temp opened with `create_new`, synced, renamed | Same, plus: keep the original file's permissions on an in-place save (katydid never edits in place, so it never needed this). |
| Overwriting | In-place save, optional `.orig` | Nothing overwritten without consent; the cover never | **Deliberate difference:** saving over the file is the point of an editor. It happens only after the verify step, and by default the original is kept as `.bak` (see the pipeline). `--out` writes a copy instead. |
| GUI preview | iced's image widget | rime builds iced with `image-without-codecs` and has an `image_view` widget over raw RGBA (`rime::widgets::Rgba`) | Decode with the `image` crate (with a deadline) and show it in rime's `image_view`, as katydid does. |
| GUI tree | Section tree | rime has no tree widget | GUI: `tabs` per namespace over a `grid`. TUI: a ratatui tree. Build a tree in the app if the GUI still wants one. |
| Gate and CI | Not specified | `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; macOS; pinned toolchain | Same, plus a separate oracle job (below). `[profile.dev.package."*"] opt-level = 3` for the codecs. |
| Release notes | Not specified | `CHANGELOG.md`; a skill in `.claude/skills/` | Same, from the first release. |

### rime, verified

Every component the handoff mapped exists in rime, iced 0.14, re-exported as
`rime::iced`:

- Window: `menu_bar`, `status_bar`, `header`, `tabs` (one per namespace:
  Exif, IPTC, XMP, ICC, Container).
- Tag rows: `grid`, a virtualized spreadsheet with frozen headers, column
  resizing and per-cell elements. A 16-column hex view is a second `grid`.
- Summary: `card`, `stat`, `pill` (namespace and dirty state).
- Typed editors: `input`, `select`, `stepper`, `toggle`, `labeled`.
- Flow: `dialog` (save or discard), `modal`, `banner` (write errors),
  `context_menu` (copy), `path_field` (open).
- Preview: `image_view` over decoded RGBA. It is missing from rime's own
  CLAUDE.md component list; katydid uses it.
- Host duties: register `rime::icons::FONT_BYTES`, open the palette once per
  render with `theme::enter`, return `ThemeChoice::theme()` from `theme()`.

Read `../rime/ICED.md` before writing iced code. Its two traps here: content
taller than the window silently stops rendering without a `scrollable`, and
window screenshots drop `text_editor` content.

### Outside crates, checked 2026-11-29

| Crate | Version | License | Use |
|---|---|---|---|
| [img-parts](https://crates.io/crates/img-parts) | 0.4.2 | MIT OR Apache-2.0 | Containers: JPEG, PNG, WebP |
| [quick-xml](https://crates.io/crates/quick-xml) | 0.42.0 | MIT | XMP reader and writer |
| [xmp_toolkit](https://crates.io/crates/xmp_toolkit) | 1.12.1 (the handoff linked 0.7.5) | MIT OR Apache-2.0 | Oracle only; needs Rust 1.88 and a C++ build |
| [kamadak-exif](https://crates.io/crates/kamadak-exif) | 0.6.2 | BSD-2-Clause | Test cross-check |
| [nom-exif](https://crates.io/crates/nom-exif) | 3.8.0 | not listed on crates.io | Test cross-check only once its license is confirmed |
| [little_exif](https://crates.io/crates/little_exif) | 0.6.23 | MIT OR Apache-2.0 | Possible stopgap for HEIC/AVIF/JPEG XL, later |
| [exiftool-rs](https://crates.io/crates/exiftool-rs) | 1.0.0 | GPL-3.0-or-later | Avoid: GPL would force the license |

ExifTool itself is the oracle and is not installed on this machine
(`brew install exiftool`); CI installs it in the oracle job.

### Living beside katydid

katydid's container mode stores notes in private chunks: PNG `ktYd`, WebP
`ktyD`, JPEG APP15 segments, TIFF tag 65210. silverfish must list them as
unknown container items and keep them byte-identical through every edit. A
`strip` that removes everything removes them too, and its help says so. The
corpus should include katydid-made files of each format.

## Workspace layout

```
silverfish/
├── Cargo.toml                 workspace; excludes crates/silverfish-oracle
├── crates/
│   ├── silverfish-core        model, parsers, writers, edit ops, files/report/storage
│   ├── silverfish-cli         `silverfish` binary: args, commands, output; hosts `tui`
│   ├── silverfish-tui         ratatui app: plain state, keys in, frame out
│   ├── silverfish-gui         `silverfish-gui`: App::step + Effects, widgets/, rime
│   ├── silverfish-fixtures    dev-only: generated JPEG/PNG/WebP/TIFF with known metadata
│   └── silverfish-oracle      outside the workspace: xmp_toolkit + ExifTool comparisons
├── CHANGELOG.md
├── CLAUDE.md
└── README.md
```

`silverfish-fixtures` must not depend on `silverfish-core`, so a fixture
cannot agree with a bug by construction (katydid's rule).

The corpus is a sibling checkout, `../silverfish-corpus`, with no remote.
Tests that use it find it through `SILVERFISH_CORPUS` (default
`../silverfish-corpus`) and print a note and skip when it is absent. CI has
no corpus, so CI runs the generated fixtures only, and corpus runs happen on
Javier's machine before each release.

## Core data model and provenance

Unchanged from the handoff. Frontends see one serde-serializable
`MetadataDoc`; edits apply to it and are written from it, so what the user
sees is what gets saved.

- **Sections** by namespace: Exif, Tiff, Gps, Iptc, Xmp, Icc, plus
  container-level items (JPEG segments, PNG chunks, WebP chunks).
- **Entries**: tag id and name, a typed `Value` (ASCII, byte, short, long,
  rational, signed rational, undefined, time, GPS coordinate, raw binary) and
  provenance: source block, byte offset, original bytes.
- **Unknown tags and MakerNotes** stay opaque, with their raw bytes, and are
  written back untouched.
- **`Summary`** (camera, lens, exposure, dates, location) is derived, never
  stored. Conflicts between EXIF, IPTC and XMP are reported, not merged away.
- **Edit ops** (`Set`, `Delete`, `StripGroup`, `CopyFrom`, `ShiftTime`,
  `SetGps`) apply to the doc and produce a diff before anything is written.

## Library vs build

| Layer | Choice | Reason |
|---|---|---|
| JPEG, PNG, WebP containers | img-parts | Reads and writes segments and chunks. Check how it handles WebP's VP8X header: adding EXIF or XMP to a simple VP8/VP8L file needs a VP8X header with the right flag bits. |
| TIFF/IFD, EXIF and GPS tag tables | Build | Editing needs a writable model, MakerNote offsets need our control, and TIFF files are this layer. |
| IPTC-IIM | Build | Small binary format in the JPEG APP13 Photoshop resource (and TIFF tag 33723). |
| XMP | Build on quick-xml | See XMP plan. |
| ICC | Build, read only | Header and tag list. |
| HEIC, AVIF, JPEG XL | Later | Edits can shift item offsets; decide then whether to build or use little_exif. |

## XMP plan

Unchanged from the handoff: pure Rust on quick-xml, checked against Adobe's
toolkit only in `silverfish-oracle`, so no release needs a C++ build.

- **Locate:** JPEG APP1 with the XMP namespace header, PNG iTXt
  (`XML:com.adobe.xmp`), the WebP `XMP ` chunk, TIFF tag 700.
- **Model:** properties by namespace and path; simple, struct, array (seq,
  bag, alt) or language-alt values with qualifiers. Unrecognized subtrees are
  kept as raw XML.
- **Writer:** re-serialize a packet only when it was edited, keeping its
  padding so a small edit fits in place.
- **Refuse what cannot round-trip:** show it read-only with the reason.
  First cases: JPEG ExtendedXMP (packets over 64 KB split across segments)
  and unfamiliar structures.
- **Sequencing:** XMP read ships with `show`; XMP write waits for the oracle.

## Edit pipeline and safety invariants

No save reaches the user's file until a re-parse of the output proves that
only the requested edits changed. The pipeline lives in `silverfish-core`'s
`files` layer and writes only through `storage::Sink`.

1. Read the file through `Source`; parse into container items and a
   `MetadataDoc`.
2. Apply typed edit ops, validating values on the way in: the EXIF date
   format, rational ranges, ASCII with its terminating NUL.
3. Show the diff: CLI `--dry-run`, a review pane in the GUI, a confirm step
   in the TUI.
4. Serialize in memory; pixel data is copied byte for byte.
5. Re-parse the new bytes and assert the only differences from the original
   doc are the requested ops. Nothing is written if this fails.
6. Write through `Disk`: a random-named temp beside the file
   (`create_new`), synced, given the original's permissions.
7. With `backup` on (the default): hard-link the original to `<name>.bak`
   (a copy where links are not supported), then rename the temp over the
   original. Linking first keeps the replacement atomic: at every moment
   the file's name holds either the old file or the new one. With `backup`
   off: rename over the original, no `.bak`. With `--out`: write the new file
   there and leave the original alone.

If `<name>.bak` already exists, step 7 skips the link: the edit is saved in
place and the `.bak` is left exactly as it is. It holds the file as it was
before silverfish first changed it, so however many edits follow, one
restore takes the file back to that original.

**Restore** undoes every change since the backup: it renames `<name>.bak`
over `<name>`, an atomic rename, so afterwards the original is back under
its own name and no `.bak` remains. It works even if `<name>` was deleted.
With no `.bak` (backups off, or already restored) it refuses and says why.
The GUI and TUI ask before restoring, since the edits are lost; the CLI
command is itself the confirmation.

Invariants:

- With no ops, parse then write gives a byte-identical file.
- Unknown tags, MakerNotes, unknown chunks (katydid's among them) and
  unrecognized XMP survive every edit.
- MakerNotes often hold offsets, so a MakerNote is never moved or
  rewritten: the writer leaves every existing byte of the EXIF block where
  it is (step 3). If a later change ever has to move one (laying a block
  out again, say), it must be refused for any maker silverfish cannot fix
  the offsets of; that is a decision to make then, with its own step.
- In a TIFF file, image data never moves: a grown IFD is appended at the end
  and the pointer to it updated, so strip and tile offsets stay valid.
- EXIF, IPTC and XMP stay in sync by policy: editing a title, date or keyword
  updates every place it lives.

## Frontends

All three call the same core services and show `report`'s sentences.

- **CLI (clap):** `show`, `get`, `set`, `rm`, `strip` (presets: GPS, serial
  numbers, everything), `copy`, `shift-time`, `diff`, `restore`, `config`,
  `tui`. Flags: `--json`,
  `--dry-run`, `--no-backup` / `--backup` (override the setting for one
  run), `--out`, `--force`, directory recursion, batch edits from CSV or
  JSON. `silverfish config backup off` changes the setting. Results on stdout, everything else on stderr.
- **TUI (ratatui):** file list, section tree, detail and hex pane, `/`
  filter, an edit modal, dirty markers, save or discard, and restore
  original (shown when a `.bak` exists). Tested by key events against a
  `TestBackend`.
- **GUI (iced 0.14 through rime):** the components listed under "rime,
  verified", plus a "Restore original" action, shown when the file has a
  `.bak` and confirmed in a `dialog`. `App::step` is a pure transition
  returning effects; tests drive it and `iced_test`'s simulator, typing and
  clicking by label as katydid's `tests/gui.rs` does. Everything is checked
  headless, as rime checks itself: tests, golden images and the
  `SILVERFISH_SHOT` review capture all render through `iced_test`'s
  simulator with the tiny-skia software renderer, so no window opens, no
  GPU or screen-recording permission is needed, and a `text_editor`'s text
  shows (a `window::screenshot` capture drops it). For that to be the whole
  truth, the GUI draws everything itself: no native window material or
  custom title bar, which only a real window would show.

## Build order

Each step has an exit criterion; the next starts only when it holds.

1. **Skeleton:** the workspace, the gate, CI, `silverfish-fixtures`
   generating a JPEG, PNG, WebP and TIFF with known EXIF (checked by the
   `image` crate and kamadak-exif). `show` lists each file's container.
   Exit: the gate green on `show`. CI checks rime out only once the GUI
   crate exists (step 10); until then nothing depends on it.
2. **Core on JPEG:** img-parts plus our IFD model and EXIF/GPS tables;
   `show`. **Done**, reading all four formats' EXIF, since they share the
   IFD layer. Exit met on 27 corpus files and the fixtures: every no-op
   round trip is byte-identical, and ExifTool agrees on every EXIF value
   (`tests/exiftool.rs`, which reproduces ExifTool's own conversions, such
   as APEX to f-number, and skips when ExifTool is not installed).
   The img-parts risk noted in step 1 is real: with a JPEG's SOS marker
   damaged, img-parts skips the whole scan as stray bytes, and a rebuilt
   file would lose its image. `write_unchanged` therefore compares its
   output with its input and refuses when they differ, and `read` reports
   bytes no segment accounts for. If the corpus shows real files with
   padding between segments, keep untouched segments' original bytes, or
   parse JPEG ourselves. Exit: no-op round trip byte-identical on fixtures and corpus
   JPEGs; values match ExifTool's JSON.
3. **Edit ops, saving and CLI:** `get`, `set`, `rm`, `strip`, `diff`,
   `--dry-run`, the `.bak` save, `restore` and the `backup` setting. Exit:
   every edit passes the verify step, ExifTool reads the output without
   warnings, and the `.bak` matches the original byte for byte. **Done,
   JPEG only** (PNG, WebP and TIFF writing are steps 5 and 6). The writer
   never moves existing data: values are overwritten in place or appended,
   IFDs rewritten in place or appended, so MakerNote offsets stay valid
   without decoding them. On every corpus JPEG, ExifTool reads the edits
   with no new warnings and every MakerNote value unchanged. Found on the
   way: tools decode a MakerNote by Make and Model, so editing those is
   allowed but reported.
4. **Reading Canon MakerNotes** behind a per-maker `MakerNote` trait and
   registry (chosen by `Make`). `show`, `get` and the JSON gain a `Canon`
   section with the values a person looks for: lens model, body serial
   number, firmware version, owner name, and the camera settings Canon
   keeps there. Read only: Canon values are not editable, and the MakerNote
   stays byte for byte as it is. Other makers' notes stay one opaque entry.
   `strip serials` says when the Canon MakerNote holds a serial it cannot
   remove (`strip all` can). Rescoped from moving MakerNotes, which the
   step 3 writer made unnecessary. Exit: every value in silverfish's Canon
   table matches ExifTool's `Canon` group on the corpus's Canon MakerNote
   (EOS 7D Mark II; more Canon bodies were considered and set aside), the
   Canon parser has a property test, and a fixture builds a Canon-style
   MakerNote so the tests do not rest on one corpus file. **Done:** 7
   top-level tags and 18 camera settings, all matching ExifTool on the 7D
   Mark II and on the fixture in both byte orders (ExifTool confirming the
   fixture is a real Canon MakerNote). Found on the way: ExifTool reads
   lens codes and focal lengths unsigned and the other settings signed, and
   ends text at its first NUL; silverfish does the same.
5. **PNG and WebP** through img-parts (eXIf, iTXt XMP; WebP `EXIF` and
   `XMP ` chunks, VP8X flags). Exit: the round-trip and verify tests pass for
   both. **Done.** Chunk placement and the VP8X header are silverfish's own:
   img-parts' `set_exif` moves PNG's eXIf, appends WebP's EXIF after XMP,
   and leaves a simple WebP invalid when it cannot read its size. Verify
   also checks the VP8X header: only its EXIF and XMP flags may change, and
   a new one must give the image's size. ExifTool reads every edited corpus
   PNG and WebP, and EXIF added to a simple WebP (with alpha too) and a
   plain PNG, without warnings.
6. **TIFF files** on our own IFD layer. Exit: the same, plus strip and tile
   offsets unchanged after every edit. **Done.** The step 3 writer needed
   only `strip all` inside the block (it keeps the tags the image is
   decoded by, `tiff::IMAGE_TAGS`, and the ICC profile). Verify adds two
   TIFF checks: the image data is at the same offsets byte for byte, and no
   byte outside the IFDs and values silverfish parsed changes, which keeps
   SubIFDs and later pages safe without following them. Data tags are
   refused in every format, decoding tags in TIFF. On the corpus TIFFs and
   strip and tiled fixtures, in both byte orders, ExifTool's `-validate`
   reports no new warnings after any edit, `strip all` included, finds the
   strips and tiles where they were, and the `image` crate decodes the
   same pixels. Found on the way, by the property test: a truncated TIFF
   whose strip runs past the end would take appended metadata into its
   image, so image data past the end of a block is now a problem.
7. **IPTC read and write, XMP read.** Exit: values match ExifTool's JSON.
   **Done.** 93 IPTC values and 868 XMP values match ExifTool on the corpus
   and the fixtures (`tests/oracle_iptc.rs`, `tests/oracle_xmp.rs`, which
   model ExifTool's conversions: ISO dates, APEX, renamed properties). IPTC
   sections join the `IfdKind` model as tags `record << 8 | dataset`, so
   IPTC edits are `Op`s verified like EXIF's; ExifTool reads every IPTC
   edit (corpus, Latin-1 and UTF-8 fixtures, IPTC added to a plain JPEG and
   a TIFF) with no new warnings and every other dataset unchanged. A JPEG's
   other Photoshop resources are verified byte for byte, and Photoshop's
   IPTC digest is updated only when it was current, as ExifTool does. XMP
   is read with quick-xml (no DTD, bounded depth and size). Found on the
   way: the corpus's Pixel JPEG keeps half its XMP in Extended XMP, so that
   is read too (chunks reassembled, MD5 checked against the GUID); IPTC's
   CodedCharacterSet is text to ExifTool, not binary.
8. **Oracle, then XMP write.** Exit: edits agree with xmp_toolkit, and
   untouched properties are byte-identical. **Done.** `silverfish-oracle`
   (outside the workspace, Adobe's toolkit built from source) agrees with
   silverfish on 819 XMP values across the corpus and fixtures, and reads
   every silverfish edit of 26 files (new packets in all four formats
   included) as asked, with every other property as it was. The writer
   edits the packet text in place rather than re-serializing it, and verify
   checks each untouched property's bytes. ExifTool reads every XMP edit
   of 32 files with no new warnings. Found on the way: the toolkit departs
   from the packet in three ways (it drops empty items, gives every
   language the default's text, and reads `&#xE8;` as a space), set aside
   in the oracle with the reasons; XMPFiles' smart handlers reconcile EXIF
   into the XMP they return, so the oracle scans for the packet instead;
   ExifTool writes PNG and WebP packets with `end="r"`, which asks only
   that they not be edited in place, so silverfish rewrites them; `strip
   gps` and `strip serials` left XMP's copies, and a strip on a file with
   no EXIF added an empty block. Both fixed.
9. **TUI** with the edit modal and a backup toggle. **Done:** `silverfish
   tui`, the file list, section and tag list, detail and hex pane, `/`
   filter, edit and add dialogs, strip, pending edits marked until saved,
   undo and discard, restore when a `.bak` exists, and the backup setting,
   saved. The frontend decides nothing: pending edits are previewed by a new
   `files::preview_with` (the core's verified edit, in memory), so an edit
   that cannot be made is refused when typed, and tags are named for
   editing by `edit::reference` (tested: every entry's reference and text
   set back changes nothing). 8 tests drive it by keys and check the files
   on disk.
10. **GUI** on rime, with the backup setting in its settings pane.
    Verified headless (tests, goldens and review captures through
    `iced_test`'s simulator), with no native window chrome. **Done:**
    `silverfish-gui`, the file list, segmented EXIF/IPTC/XMP/Container
    tabs over a rime `table` with a filter, the detail card with the hex
    view, edit/add/strip forms, the unsaved-changes card, confirmations for
    Restore original and Discard, and the settings pane (backup, persisted;
    appearance), and the preview, as the decisions table has it:
    `preview.rs` in the core decodes with the `image` crate, its size and
    memory capped before decoding and on a thread with a deadline (a decoder
    that overruns is abandoned), turned by the EXIF orientation and scaled
    to 640 a side; the window decodes off its own thread (`Effect::Decode`)
    and shows it in rime's `image_view`. 9 session tests and 5 golden
    images, all headless. Found on the way: `iced_test` takes the GPU when
    one is there, so the helper forces the software renderer, or goldens
    would depend on the driver; and `image_view` left to fill its box drew
    a small image past it, over the title, so it gets an exact fitted size.
11. **Release 0.1.0:** a corpus run on Javier's machine, README,
    CHANGELOG, the agent skill. **In progress:** the README is rewritten for
    the release, the CHANGELOG is one grouped 0.1.0 entry (still
    Unreleased), and the agent skill (`.claude/skills/silverfish`) is
    written, its every documented command run against the sample image and
    its library examples compiled as doc-tests. Waiting on the corpus run
    and the look at the real window, both Javier's.

## Testing strategy

The writer is the risky part: a bad write silently damages someone's photo.

- **Generated fixtures** (`silverfish-fixtures`): every format with known
  EXIF, GPS, IPTC and XMP, built in code. These run in every `cargo test`.
- **Corpus** (`../silverfish-corpus`, local only, read through
  `CorpusLoader` over a generic `BlobStore`, so it can move to S3): photos from several
  cameras and phones, Canon bodies for the MakerNote work, files saved by
  editing software, katydid-made files, and truncated or corrupt files.
  Only files Javier has the rights to.
- **Saving:** the `.bak` is byte-identical to the original; a second edit
  saves in place and leaves the `.bak` byte-identical; with `backup` off no
  `.bak` appears; the saved file keeps the original's permissions.
- **Restore:** after any number of edits, `restore` leaves the file
  byte-identical to the original and removes the `.bak`; with no `.bak` it
  refuses and changes nothing.
- **Round trip:** no ops gives a byte-identical file.
- **Only intended changes:** after every edit, the re-parsed doc differs
  from the original only by the requested ops.
- **Properties:** a proptest per parser and writer in `tests/properties.rs`:
  no panic on any input, and what is written reads back.
- **Oracles** (`silverfish-oracle`, CI job): ExifTool's JSON for reads,
  xmp_toolkit for XMP edits, kamadak-exif for EXIF reads.
- **Frontends:** the CLI by running the binary, the TUI by key events, the
  GUI by `App::step` plus `iced_test`. An end-to-end test checks the written
  file with an independent reader, not only with silverfish.

## Open questions

All four from the first pass are answered: MIT; the corpus is a local
sibling repo; Canon first, behind a per-maker trait; `.bak` on first save,
in-place edits after it, `restore` to undo, all behind a setting. None are
open now.
