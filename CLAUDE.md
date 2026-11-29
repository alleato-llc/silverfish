# CLAUDE.md

silverfish: an image metadata editor, with viewing built in, for JPEG, PNG,
WebP and TIFF. A Cargo workspace of one engine and its frontends, built the
way the sibling `../katydid` is. `PLAN.md` is the design and the build
order; read it before starting a step, and keep it current when a decision
changes. `README.md` is the user-facing description.

## Map

- `crates/silverfish-core`: everything that matters.
  - The engine: `lib.rs` (`read`: bytes in, `MetadataDoc` out), `format.rs`
    (which format bytes are, from their signature), `container.rs` (the
    segments or chunks a file is made of, through img-parts; TIFF's header
    by hand), `doc.rs` (`MetadataDoc`), `error.rs` (the one `Error`).
  - The shared application layer the frontends call: `files.rs` (the
    services), `report.rs` (the sentences every frontend shows),
    `storage.rs` (`Source`, with `Disk` and `Memory`; `Sink` and atomic
    writes arrive with saving, step 3).
- `crates/silverfish-cli`: `args` (clap grammar) -> `main` (parse, route,
  one-line errors) -> `commands/<name>` (call the service) -> the report or
  JSON on stdout.
- `crates/silverfish-fixtures`: dev-only. Images in every format with known
  EXIF (`KNOWN`), built from the specifications. It must not depend on
  `silverfish-core`: a fixture made with the engine would agree with its
  bugs.
- Coming, per `PLAN.md`: `silverfish-tui`, `silverfish-gui` (on
  `../rime/rime`, inside the workspace), and `silverfish-oracle`, which
  stays outside the workspace because it links Adobe's C++ XMP toolkit.

## Gate

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`.github/workflows/ci.yml` runs exactly this on macOS with toolchain 1.99.1,
pinned like katydid's; bump it on purpose.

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
- **Nothing is written that was not verified.** (From step 3.) A save
  re-parses its output and proves only the requested edits changed before
  the user's file is touched. The first save keeps the original as `.bak`
  unless the user turned backups off.

## Conventions

- Tests live in each crate's `tests/` directory, never inline. They cover
  behaviour through the public surface: the CLI by running the binary.
- Test inputs come from `silverfish-fixtures`; do not paste a generator into
  a test file.
- Anything that parses bytes it did not write gets a property test in
  `crates/silverfish-core/tests/properties.rs`: no input may panic.
- The real-world corpus is a sibling repo, `../silverfish-corpus`, with no
  remote. Tests that need it skip with a note when it is absent; CI never
  has it. Never commit a photo to this repo.
- `[profile.dev.package."*"] opt-level = 3` keeps the image codecs fast
  under `cargo test`; do not remove it.
- Comments explain why. No fabricated numbers in docs.
- Record user-visible changes in `CHANGELOG.md` under Unreleased.
