# CLAUDE.md

silverfish: an image metadata editor, with viewing built in, for JPEG, PNG,
WebP and TIFF. A Cargo workspace of one engine and its frontends, built the
way the sibling `../katydid` is. `PLAN.md` is the design and the build
order; read it before starting a step, and keep it current when a decision
changes. `README.md` is the user-facing description.

## Map

- `crates/silverfish-core`: everything that matters.
  - The engine: `lib.rs` (`read`: bytes in, `MetadataDoc` out;
    `write_unchanged`, the no-op write, which refuses rather than return
    anything but its input), `format.rs` (which format bytes are, from their
    signature), `container.rs` (the segments or chunks a file is made of,
    through img-parts; TIFF's header by hand; the EXIF block they hold;
    rebuilding a JPEG, PNG or WebP with its EXIF changed, chunk placement
    and WebP's VP8X header done here, not by img-parts' `set_exif`, which
    moves chunks),
    `tiff.rs` (the IFD parser: bounded, loop-safe, problems not panics),
    `value.rs` (typed values), `tags.rs` (names and readings by IFD),
    `exif.rs` (IFDs to sections), `preview.rs` (the one place pixels are
    decoded: a picture for the window, capped and given a deadline),
    `iptc.rs` (IIM datasets: names, the
    parser, character sets, rewriting a block with untouched datasets byte
    for byte), `photoshop.rs` (a JPEG APP13's resources and the IPTC
    digest), `xmp.rs` (the packet through quick-xml into sections by
    namespace; read only), `makernote.rs` (the `MakerNote` trait
    and its registry, chosen by `Make`; Canon, read only), `doc.rs`
    (`MetadataDoc`, `Section`,
    `Entry`), `error.rs` (the one `Error`), `edit.rs` (ops, tag
    references, text to typed values), `writer.rs` (the EXIF block written
    without moving anything), `compare.rs` (what differs between two
    documents), and `edit` in `lib.rs`, which runs the writer and then
    verifies the result.
  - The shared application layer the frontends call: `files.rs` (the
    services), `report.rs` (the sentences every frontend shows),
    `storage.rs` (`Source` and `Sink`, with `Disk`, whose writes are atomic,
    and `Memory`), `settings.rs` (the one settings file: `backup`).
- `crates/silverfish-cli`: `args` (clap grammar) -> `main` (parse, route,
  one-line errors) -> `commands/<name>` (call the service) -> the report or
  JSON on stdout. `silverfish tui` hands off to `silverfish-tui`.
- `crates/silverfish-tui`: `App` is plain state (keys in, frame out:
  `app.rs`); `ui.rs` draws it; `run` is the terminal loop. Edits wait as
  `EditSpec`s per file, shown through `files::preview_with` (the core's
  verified edit, in memory), and are saved with `files::edit_with`; tags
  are named for editing by `edit::reference` and `edit::edit_text`. Tested
  by key events against a `TestBackend`, checking the files on disk.
- `crates/silverfish-fixtures`: dev-only. Images in every format with known
  EXIF (`KNOWN`), built from the specifications, and the IFD builder
  (`layout`, `Field`, `known_ifds`, `wrap`) a test uses to make a block that
  lies. `cargo run -p silverfish-fixtures --example write_fixtures -- DIR`
  writes them all out to look at. It must not depend on
  `silverfish-core`: a fixture made with the engine would agree with its
  bugs.
- `.claude/skills/silverfish`: the agent skill for the CLI (`SKILL.md`) and
  the library (`references/library.md`). Its commands, flags, value syntax
  and JSON shapes must match what the build does: after changing the CLI's
  arguments or output, or the library's public calls, update it. The
  library reference's Rust blocks are compiled as doc-tests of
  `silverfish-core` (`SkillLibrary` in `lib.rs`), so `cargo test
  --workspace` fails when they drift; the shell commands are not, so run
  the ones you touch. The README and the landing page link to it.
- `web`: the landing page, an Astro site modeled on katydid's (same stack,
  palette and class names). It has its own `web/CLAUDE.md`; its claims and
  numbers must stay in step with the README and the tests.
  `.github/workflows/deploy-site.yml` deploys it to `silverfish.alleato.dev` with
  salpa (`salpa.yaml`) on pushes to `main` that touch it.
  `scripts/screenshots.sh` rebuilds its four window captures, headless, of
  a sample photograph the repository draws
  (`crates/silverfish-fixtures/examples/sample.rs`); never commit a capture
  of a third-party image or one showing a folder path.
- `crates/silverfish-oracle`: outside the workspace (its own `Cargo.lock`),
  because it builds Adobe's C++ XMP Toolkit (`xmp_toolkit`). Its tests
  compare silverfish's XMP reading and writing with the toolkit's.
- `crates/silverfish-gui`: the window, on `../rime/rime` (built against
  rime `e7485a8` or later, which the goldens show and which has `rime::testing`, `notice`,
  `empty_state`, `image_view_fitted` and `hex_view`; read
  `../rime/ICED.md` before writing iced code). A widget another app
  could use goes to rime, not here.
  `App::step` (`app.rs`) is a pure transition returning `Effect`s
  (copying, and decoding a preview off the window's thread);
  `view.rs` draws it from rime's components; `main.rs` turns effects into
  iced tasks and supplies the native Open dialog. Like the TUI it previews
  pending edits through `files::preview_with` and saves through
  `files::edit_with`. Tests drive `App::step` and click and type through
  `rime::testing::Harness`, which the test session implements
  (`tests/gui.rs`; text inputs are found by their ids, `view::FILTER` and
  the like).

## Gate

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`.github/workflows/ci.yml` runs exactly this on macOS with toolchain 1.99.1,
pinned like katydid's; bump it on purpose.

After touching XMP, also run the oracle, which needs a C++ toolchain and is
outside the workspace: `cd crates/silverfish-oracle && cargo test` (Adobe's
XMP Toolkit, read and edit). Its tests say where the toolkit departs from
the packet (empty items, languages, `&#xE8;`-style references), and why
those are set aside rather than matched.

## Invariants

- **Frontends do not decide anything.** A frontend maps its input to a call
  into `files`, and shows `report`'s lines. A new rule about what is valid,
  a new sentence, or a new way a file is read or written goes in
  `silverfish-core`, never in one frontend.
- **Services never touch the filesystem directly.** They go through
  `storage`, so they run against `Memory` in tests.
- **Everything read from a file is untrusted.** Bound every count, length
  and offset before using it; detect loops in IFD chains; a file that does
  not hold together is `Error::Malformed`, never a panic.
- **What is not understood is kept.** Unknown chunks, segments, tags and
  MakerNotes are listed and written back byte for byte. That includes
  katydid's private chunks (PNG `ktYd`, WebP `ktyD`, JPEG APP15, TIFF tag
  65210).
- **Nothing already in an EXIF block moves.** The writer overwrites in place
  or appends; it never lays a block out again. That is what keeps MakerNote
  offsets valid without decoding MakerNotes. Do not "simplify" it into a
  rewrite.
- **Nothing is written that was not verified.** `edit` re-reads its output
  and returns it only if every untouched entry is byte-identical (a
  MakerNote at the same offset), every other segment is byte-identical, the
  thumbnail is unchanged, and the named entries hold what was asked. In a
  TIFF file, which is its own EXIF block, the image data must also be at
  the same offsets byte for byte, and no byte outside the IFD tables and
  values silverfish parsed may change (`tiff::known_ranges`): SubIFDs and
  pages past the second are not followed, so they are kept by this rule,
  not by understanding them. A failure is `Error::Verification`, a
  silverfish bug.
- **Where image data is, is not editable** (`tiff::DATA_TAGS`, in any
  format), and in a TIFF file neither is how it is decoded
  (`tiff::IMAGE_TAGS`, resolution aside). `strip all` on a TIFF keeps
  `IMAGE_TAGS`. Image data that runs past the end of its block is a
  problem, so such a file is not edited: anything appended would land in it.
- **Removed data is zeroed**, where nothing else in the block points at it
  and never inside image data.
- **Sections are keyed by `IfdKind`, IPTC and XMP included.** An IPTC
  dataset is the tag `record << 8 | dataset`, so its edits are ordinary
  `Op`s and verify checks them like EXIF entries; a TIFF's IPTC edit
  becomes an edit of IFD0's 0x83BB and is verified as one. XMP is named,
  not numbered: its ops are `Op::SetXmp` and `Op::DeleteXmp`, `compare`
  diffs it by section and path, and a TIFF's XMP edit becomes an edit of
  IFD0's 0x02BC.
- **XMP is edited as text, in place** (`xmp::rewrite`): replace a value's
  bytes, cut a removed property's, insert a new one at the end of its
  rdf:Description; never re-serialize a packet. Verify checks every
  untouched top-level property's bytes (`xmp::property_sources`), not just
  its value. Extended XMP is never written: an edit that would need to
  change it is refused. `strip gps` and `strip serials` reach XMP's copies.
- **IPTC is rewritten, EXIF is not.** An IPTC block holds no offsets, so
  `iptc::rewrite` lays it out again, but every untouched dataset keeps its
  bytes and order, the record version comes first, and text stays in the
  block's character set. A JPEG's other Photoshop resources are verified
  byte for byte, and a current IPTC digest must stay current; a stale one is
  left stale, as it was.
- **Pixels are decoded only for a preview, and never trusted.**
  `preview::picture` caps an image's sides and memory before decoding and
  runs the decoder on its own thread with a deadline; one that overruns is
  abandoned with an error, never waited on. Metadata is never read or
  written through it. A frontend decodes off its own thread
  (`Effect::Decode` in the GUI).
- **XMP accepts no DTD**, so no entity expands; depth and size are bounded.
  A packet that does not read is a problem on its XMP section, never on the
  file. Extended XMP is read only when its chunks fit together and its MD5
  is its GUID.
- **MakerNotes are read, never written.** A maker's reader (`makernote.rs`)
  only turns bytes into sections; maker values cannot be set, and diff and
  verify leave maker sections out, since the MakerNote's raw bytes are
  compared already. A MakerNote that does not decode is a problem on its
  own section, never on the file: it must not block editing the rest.
  Names follow ExifTool's; every value is checked against ExifTool's
  `Canon` group (`tests/exiftool.rs`).
- **The first save keeps the original as `.bak`**, and a later save never
  replaces an existing `.bak`; `restore` renames it back. Unless the user
  turned backups off.

## The GUI is checked headless

Every test, golden and review capture of the window renders through
`iced_test`'s simulator with the software renderer, by way of
`rime::testing` (`render`, `check_golden` and the `Harness`), which forces
tiny-skia, since iced would take a GPU when it can.
`tests/support/headless.rs` only adds silverfish's theme and effects. No window opens and nothing needs a display or a screen-recording
permission. For that to be the whole truth the window draws everything
itself: do not add native window material, a custom title bar or anything
else only a real window shows.

- `tests/golden.rs` compares four states, pixel for pixel, with
  `crates/silverfish-gui/golden/*.png` (macOS only, where they were drawn).
  On a mismatch it writes `<name>.actual.png`: look at it, and if the change
  is meant, accept it with `SILVERFISH_UPDATE_GOLDENS=1 cargo test -p
  silverfish-gui --test golden` and commit the goldens with the change.
- To look at a state: `SILVERFISH_SHOT=/tmp/x.png cargo run -p
  silverfish-gui --example shot -- photo.jpg` (options in
  `examples/shot.rs`). Look at the picture after any change to the view.

## Conventions

- Tests live in each crate's `tests/` directory, never inline. They cover
  behaviour through the public surface: the CLI by running the binary.
- Test inputs come from `silverfish-fixtures`; do not paste a generator into
  a test file.
- Anything that parses bytes it did not write gets a property test in
  `crates/silverfish-core/tests/properties.rs`: no input may panic.
- Until ExifTool is the oracle (PLAN.md), kamadak-exif checks every EXIF
  value silverfish reads (`tests/exif.rs`). It hides IFD pointer tags;
  silverfish keeps them, since the writer has to update them.
- Text from a file reaches a terminal only through `report::printable`.
- The real-world corpus is a sibling repo, `../silverfish-corpus`, with no
  remote, listed in its `manifest.tsv` and rebuilt by its `tools/build.py`.
  Tests reach it through `silverfish_fixtures::corpus::CorpusLoader`, which
  composes a generic `BlobStore` (`LocalBlobStore` now, S3 later) and checks
  every file's SHA-256. Tests that need it skip with a note when it is
  absent; CI never has it. Never commit a photo to this repo.
- ExifTool is the reading oracle (`tests/exiftool.rs`): every EXIF value it
  reports, silverfish must read the same, matched by IFD and tag id. Where
  ExifTool converts a stored value even under `-n`, the test converts
  silverfish's the same way, one documented case at a time; never loosen it
  into a tolerance.
- `[profile.dev.package."*"] opt-level = 3` keeps the image codecs fast
  under `cargo test`; do not remove it.
- Comments explain why. No fabricated numbers in docs.
- Record user-visible changes in `CHANGELOG.md` under Unreleased.
