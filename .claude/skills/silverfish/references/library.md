# The silverfish-core library

`silverfish-core` is the library behind the command line, the terminal UI
and the window. Everything they do goes through it, so anything in
SKILL.md about naming tags, values, backups and limits applies here too.
This file covers depending on it and calling it.

Every Rust block below is compiled by `cargo test --workspace` (they are
included into `silverfish-core` as doc-tests), so they match the code.

## Contents

- Depending on it
- Reading: `read`, and the document it returns
- Editing bytes: `edit` and `Op`
- Editing files: the `files` services, backups and restore
- Comparing, previewing, reporting
- Errors
- Things that are easy to get wrong

## Depending on it

It is not on crates.io. Depend on it by path. Unlike building inside the
silverfish repository, this does not need rime checked out beside it:

```toml
[dependencies]
silverfish-core = { path = "../silverfish/crates/silverfish-core" }
```

## Reading

`read` takes a file's bytes and returns a `MetadataDoc`; it never touches
the filesystem and never panics on any input.

```rust
use silverfish_core::{read, IfdKind, MetadataDoc, Value};

fn summary(bytes: &[u8]) -> silverfish_core::Result<()> {
    let doc: MetadataDoc = read(bytes)?;
    println!("{}, {} bytes", doc.format, doc.file_bytes);

    // One tag, by section and name as `show` lists them.
    if let Some(date) = doc.entry("Exif", "DateTimeOriginal") {
        println!("taken {}", date.display);
    }
    // Typed values: an XMP or IPTC list is Ascii with one item each.
    if let Some(Value::Ascii(keywords)) = doc.entry("IPTC", "Keywords").map(|e| &e.value) {
        println!("{} keywords", keywords.len());
    }
    // Every section: the IFDs, a maker's, IPTC, one per XMP namespace.
    for section in &doc.sections {
        let kind = match section.ifd {
            IfdKind::Iptc => "IPTC",
            IfdKind::Xmp => "XMP",
            IfdKind::MakerNote => "maker",
            _ => "EXIF",
        };
        println!("{} ({kind}, from {}): {} tags", section.name, section.source, section.entries.len());
        // What could not be read in this section alone.
        for problem in &section.problems {
            println!("  ! {problem}");
        }
    }
    // What could not be read in the file: a file with problems is not edited.
    for problem in &doc.problems {
        println!("! {problem}");
    }
    Ok(())
}
```

An `Entry` has `tag` (its number; an IPTC dataset is `record << 8 |
dataset`; 0 for XMP), `name`, `type_name`, `count`, `value` (typed),
`display` (how it reads), `offset` and `raw` (the bytes as stored).
`doc.container` lists the segments or chunks, each with `name`, `bytes` and
what it `holds`.

## Editing bytes

`edit` takes the bytes and a list of `Op`s and returns the edited file,
already verified; it writes nothing. The easy way to build ops is from the
same text the command line takes, parsed against the document:

```rust
use silverfish_core::edit::{parse_assignment, parse_removal};
use silverfish_core::{edit, read, Op, Preset};

fn scrub(bytes: &[u8]) -> silverfish_core::Result<Vec<u8>> {
    let doc = read(bytes)?;
    let ops = vec![
        parse_assignment(&doc, "Artist=Ana Ruiz")?,
        parse_assignment(&doc, "IPTC:Keywords=dusk, boats")?,
        parse_assignment(&doc, "XMP-dc:title=Evening")?,
        parse_removal(&doc, "Exif:LensSerialNumber")?,
        Op::Strip(Preset::Gps),
    ];
    let edited = edit(bytes, &ops)?;
    for change in &edited.changes {
        println!("{}", silverfish_core::report::change_line(change));
    }
    for note in &edited.notes {
        println!("Note: {note}");
    }
    Ok(edited.bytes)
}
```

- `parse_removal` fails if the file does not have the tag; check with
  `doc.entry` first when that is expected.
- `Op` can be built directly too: `Op::Set { ifd, tag, value }` and
  `Op::Delete { ifd, tag }` for EXIF and IPTC (a `TagRef` from
  `TagRef::parse("Exif:FNumber")` gives `ifd` and `tag`), `Op::SetXmp {
  section, path, items }` and `Op::DeleteXmp { section, path }` for XMP,
  and `Op::Strip(Preset::Gps | Preset::Serials | Preset::All)`. The parsers
  check values (dates, lengths, counts); a hand-built `Op` skips that, and
  `edit` refuses what does not fit the file.
- An edit that changes nothing returns the input's bytes and no changes.
- `write_unchanged(bytes)` is the no-op round trip: it returns the bytes
  only if rebuilding the file gives them back exactly, and refuses otherwise.

## Editing files

The `files` services read and write through `storage::Source` and
`storage::Sink`. `storage::Disk` is the filesystem (writes are atomic, a
temporary renamed over the destination); `storage::Memory` is an in-memory
store for tests. These are what the frontends call, and they own the
backup rules.

```rust
use std::path::{Path, PathBuf};

use silverfish_core::files::{self, EditRequest, EditSpec};
use silverfish_core::storage::Memory;
use silverfish_core::Preset;

fn retitle(path: &Path) -> silverfish_core::Result<()> {
    let request = EditRequest {
        path: path.to_path_buf(),
        specs: vec![
            EditSpec::Set("XMP-dc:title=Evening".into()),
            EditSpec::Remove("Exif:LensSerialNumber".into()),
            EditSpec::Strip(Preset::Serials),
        ],
        out: None,      // Some(path) writes a copy instead
        dry_run: false, // true reports and writes nothing
        backup: true,   // keep path.bak the first time (the user's setting)
        force: false,   // with `out`, replace an existing copy
    };
    let report = files::edit_file(&request)?;
    for line in silverfish_core::report::edit_lines(&report, path) {
        println!("{line}");
    }
    Ok(())
}

fn undo(path: &Path) -> silverfish_core::Result<PathBuf> {
    // Puts path.bak back over path; the .bak is used up.
    files::restore_file(path)
}

fn in_memory(bytes: Vec<u8>) -> silverfish_core::Result<Vec<u8>> {
    let store = Memory::new();
    store.insert("photo.jpg", bytes);
    let request = EditRequest {
        path: "photo.jpg".into(),
        specs: vec![EditSpec::Strip(Preset::Gps)],
        out: None,
        dry_run: false,
        backup: true,
        force: false,
    };
    files::edit_with(&store, &store, &request)?;
    // The store now holds photo.jpg (edited) and photo.jpg.bak (the original).
    Ok(store.get("photo.jpg").expect("written"))
}
```

`report.saved` says what happened (`Saved::DryRun`, `Unchanged`,
`Copy(path)`, `InPlace(Backup::Made(bak) | Backup::Kept(bak) | Backup::Off)`).
Respect the user's `backup` setting: `settings::load(&path)` with
`settings::default_path()` gives it.

## Comparing, previewing, reporting

```rust
use std::path::Path;

use silverfish_core::files::{self, EditSpec};
use silverfish_core::storage::Disk;
use silverfish_core::{diff, read};

fn compare(a: &[u8], b: &[u8]) -> silverfish_core::Result<()> {
    // What differs between two documents, tag by tag (and XMP by path).
    for change in diff(&read(a)?, &read(b)?) {
        println!("{}:{} {:?} -> {:?}", change.section, change.name, change.before, change.after);
    }
    Ok(())
}

fn what_if(path: &Path) -> silverfish_core::Result<()> {
    // The document as it would be after these edits, verified, nothing written.
    let preview = files::preview_with(&Disk, path, &[EditSpec::Set("XMP-xmp:Rating=5".into())])?;
    println!("{} changes", preview.changes.len());
    // A picture of the image to show beside it (decoded with a deadline).
    let picture = files::picture_with(&Disk, path)?;
    println!("{} x {} pixels", picture.size.0, picture.size.1);
    Ok(())
}
```

`report` holds the sentences the frontends print (`show_lines`,
`change_line`, `edit_lines`, `diff_lines`, `restore_line`) and `printable`,
which escapes control characters in text taken from a file. Use them rather
than writing new ones, so every frontend says the same thing.

## Errors

`silverfish_core::Error`:

- `Unsupported`: not a JPEG, PNG, WebP or TIFF file.
- `Malformed`: it claims to be one but does not hold together.
- `InvalidEdit`: the edit cannot be made as asked; the message says why
  (a bad value, a tag the file does not have, a damaged section, a limit).
- `Exists`: `out` names a file that exists and `force` is false.
- `Verification`: the edited file failed the check that only the requested
  changes were made, so nothing was returned or written. A silverfish bug;
  report it with the file.
- `Io`: reading or writing failed.

## Things that are easy to get wrong

- **`read` never fails on a damaged section**: it reports it in
  `section.problems` or `doc.problems`. Check those before trusting that a
  tag is absent.
- **XMP is named, not numbered.** Its entries have `tag` 0; find them by
  section (`XMP-dc`) and path (`title`, `History[2]/action`).
- **Lists replace whole.** Setting `IPTC:Keywords` or `XMP-dc:subject`
  replaces every item.
- **MakerNotes are read only**, and `Make` or `Model` changes can make
  other tools misread them; `edited.notes` says so.
- **Do not decode pixels for metadata.** Nothing in reading or editing
  touches them; `preview::picture` is only for showing the image.
