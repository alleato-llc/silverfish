# silverfish

An image metadata editor for JPEG, PNG, WebP and TIFF files. It shows what
an image carries besides its pixels (the EXIF a camera writes, the IPTC and
XMP a photo library adds, where it was taken and with which camera) and
edits it in place, without re-encoding a pixel, checking every save before
it writes it and keeping the original. One engine, with a command line, a
terminal UI and a desktop window on top.

![The silverfish window: a photo of a lake at dusk, its EXIF tags in a table, and a preview of the image.](web/public/screenshots/tags-light.png)

**Status:** 0.1.0 is being prepared. Everything below works and is tested;
the release waits on a last check on real files. [PLAN.md](PLAN.md) has the
design and the build order, and [CHANGELOG.md](CHANGELOG.md) what each
release holds.

## Contents

- [Building](#building)
- [The command line](#the-command-line)
- [The terminal UI](#the-terminal-ui)
- [The window](#the-window)
- [What it guarantees](#what-it-guarantees)
- [Privacy](#privacy)
- [How it is checked](#how-it-is-checked)
- [What it does not do](#what-it-does-not-do)
- [For agents](#for-agents)

## Building

```sh
cargo build --release -p silverfish-cli   # target/release/silverfish (and `silverfish tui`)
cargo build --release -p silverfish-gui   # target/release/silverfish-gui
```

The window is built on [rime](https://github.com/alleato-llc/rime), and
because it is a member of the workspace, any build here needs rime checked
out beside this repository (`../rime`), even of the command line alone.
Another project that depends on `silverfish-core` by path does not.

## The command line

```sh
silverfish show photo.jpg                           # everything the file holds
silverfish show photo.jpg --json                    # the same, as one JSON object
silverfish get photo.jpg Exif:DateTimeOriginal      # one value
silverfish get photo.jpg XMP-dc:title               # XMP: by group and path
silverfish set photo.jpg Artist="Ana Ruiz" Exif:DateTimeOriginal="2020:02:20 20:20:20"
silverfish set photo.jpg IPTC:Keywords="dusk, boats" IPTC:City="Genève"
silverfish set photo.jpg XMP-dc:title="Evening" XMP-dc:subject="lake, boats" XMP-xmp:Rating=4
silverfish rm photo.jpg Exif:LensSerialNumber
silverfish strip photo.jpg gps                      # also: serials, all
silverfish strip photo.jpg gps --dry-run            # what would change; nothing written
silverfish diff photo.jpg.bak photo.jpg             # how two files' metadata differ
silverfish restore photo.jpg                        # undo every change since the first save
silverfish config backup off                        # stop keeping .bak files
```

`show` lists the container, then every section and tag:

```
$ silverfish show lake.jpg
lake.jpg: JPEG, 84336 bytes, 13 container items
  SOI            2 bytes
  APP0          18 bytes
  APP1         332 bytes  Exif
  APP1        3001 bytes  XMP
  APP13        138 bytes  IPTC
  ...
GPS (4 entries, from APP1)
  GPSLatitudeRef   N
  GPSLatitude      46° 12' 30"
  GPSLongitudeRef  E
  GPSLongitude     6° 9' 0"

IPTC (5 entries, from APP13)
  ApplicationRecordVersion     4
  Keywords                     lake, dusk, sunset
  City                         Genève
  ...
```

(The sample photograph, `lake.jpg`, is drawn by the repository and its
metadata is made up; `scripts/screenshots.sh` makes it.)

**Naming a tag:** `SECTION:NAME`, as `show` lists it, with ExifTool's
names: `TIFF:Make`, `Exif:FNumber`, `GPS:GPSLatitude`, `IPTC:Keywords`,
`XMP-dc:title`, `Canon:LensModel` (read only). A bare name works when only
one section has it. XMP structures are paths
(`XMP-iptcCore:CreatorContactInfo/CiAdrCity`); a tag with no name is given
by number in its section (`TIFF:0xEA1C`).

**Values** are checked on the way in, and a bad one is refused with the
reason. EXIF dates are `YYYY:MM:DD HH:MM:SS`; a decimal becomes an exact
fraction (`Exif:FNumber=2.8` is stored as 14/5); a GPS coordinate is three
numbers (`"40 44 54.82"`). IPTC lists and XMP arrays take values separated
by commas and replace the whole list. XMP dates are ISO 8601, and EXIF's
form is accepted.

**Saving:** every edit takes `--dry-run` (show what would change, write
nothing) and `--out PATH` (write a copy, `--force` to replace one). The
first save of a file keeps the original as `photo.jpg.bak`; later saves
leave that alone, and `restore` puts it back. `--no-backup` and `--backup`
override the `backup` setting for one run.

**Scripting:** results go to stdout and errors to stderr, as one line
starting `silverfish: `. The exit status is 0 on success, 1 on failure and
2 for a command-line mistake. `show`, `get` and `diff` take `--json`. The
settings file is `$SILVERFISH_SETTINGS`, else
`$XDG_CONFIG_HOME/silverfish/settings`, else
`~/.config/silverfish/settings`.

## The terminal UI

`silverfish tui` (or `silverfish tui photos/ a.jpg`) opens the files, or a
folder's images, side by side with each one's sections and tags and a
detail pane with the bytes. `e` edits the tag under the cursor, `a` adds
one (`TAG=VALUE`), `d` removes it, `x` strips GPS, serials or everything,
`/` filters. Edits wait, marked, until `w` saves them (verified, with the
`.bak` as for `set`); `u` undoes the last, `r` restores the `.bak`, `b`
turns backups on or off, `?` lists the keys.

## The window

`silverfish-gui [files]` shows the open files with a preview of each, each
file's tags on EXIF, IPTC, XMP and Container tabs with a filter, and the
selected tag's type, place and bytes. Edit, add, remove and strip as in the
terminal; unsaved changes are listed and marked until Save. Restore
original appears when a file has a `.bak`; Settings holds the backup
setting (shared with the command line and the terminal UI) and the
appearance. Files can be dropped on the window.

![An unsaved edit in the window: the XMP title changed, and a card listing it with Save, Undo and Discard.](web/public/screenshots/edit-dark.png)

## What it guarantees

- **Nothing already there moves.** A new value that fits replaces the old
  one where it was; one that does not is added at the end of the block.
  Offsets other data relies on (a MakerNote's, a thumbnail's, a TIFF's
  strips and tiles) stay valid without silverfish having to understand
  them. A TIFF's image data never moves, and the tags it is decoded by are
  not edited, apart from its resolution.
- **Every save is checked first.** The edited file is read back before
  anything is written: only the tags you named may differ, every other
  segment or chunk must be byte for byte the same, and the MakerNote, the
  thumbnail and a TIFF's image data must be where they were. A failure
  writes nothing and is reported as a silverfish bug.
- **The original is kept**, as `name.bak`, the first time a file is saved,
  and never replaced after. Writes are atomic: a crash leaves the old file
  or the new one, never half of one.
- **XMP is edited as text, in place.** A set value replaces only its own
  bytes, a removed property's bytes go, a new one is added at the end of
  its description; every other property keeps every byte, which the save
  checks. The packet's padding absorbs the change in length where it can.
  A PNG's packet is written uncompressed, as the XMP specification asks.
- **IPTC keeps its character set.** Text is written as UTF-8 when the IPTC
  says so, else in its Latin-1; a Latin-1 IPTC that cannot hold new text,
  and whose other text is not plain ASCII, is not changed. Lengths are the
  IIM specification's. A JPEG's other Photoshop resources are kept byte for
  byte, and Photoshop's IPTC digest is updated when it was current.
- **What is not understood is kept.** Unknown segments, chunks, tags and
  MakerNotes are listed and written back byte for byte.
- **Files are not trusted.** Every count and offset is bounded before use,
  IFD loops are caught, XMP accepts no DTD, and the preview is decoded with
  its size capped and a deadline. A damaged section is reported on its own
  and does not stop the rest of the file being read; a file with damaged
  EXIF is not edited. Text from a file is shown with control characters
  escaped, so a crafted value cannot drive your terminal.

## Privacy

A photo can carry where it was taken, the serial numbers of the camera and
lens that took it, and the name of their owner, often twice: once in the
EXIF and again in the XMP.

- `strip gps` removes the GPS IFD and XMP's copies of it. The bytes are
  zeroed or cut, not just unlinked.
- `strip serials` removes serial numbers and owner names from the EXIF and
  the XMP, and says when a Canon MakerNote still holds one: MakerNotes are
  kept byte for byte, so only `strip all` removes those.
- `strip all` removes every tag but what the image needs to look the same:
  a JPEG's JFIF, ICC and Adobe segments, a PNG's colour, transparency and
  animation chunks, a WebP's image, alpha, animation and colour profile, a
  TIFF's image tags and colour profile.

## How it is checked

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- **Against ExifTool:** every EXIF value ExifTool reports in the corpus,
  silverfish reads the same, as it does 93 IPTC values and 868 XMP values.
  ExifTool reads every edit silverfish makes to the corpus with no new
  warnings and the MakerNotes unchanged. These tests skip when ExifTool is
  not installed (`brew install exiftool`).
- **Against Adobe's XMP Toolkit:** `crates/silverfish-oracle`, outside the
  workspace because it builds the toolkit from source (a C++ compiler is
  needed), agrees on 819 XMP values and reads every XMP edit silverfish
  made to 26 files as asked: `cd crates/silverfish-oracle && cargo test`.
- **The corpus** is 27 real camera, phone and edited files, kept in a
  sibling repository (`../silverfish-corpus`, or `SILVERFISH_CORPUS`) and
  never committed here. Without it, the tests run on generated fixtures.
- **Randomized tests** feed every parser damaged and arbitrary input:
  nothing may panic, and what is written must read back.
- **The window** is tested and pinned to golden images, all rendered
  headless through iced's simulator and software renderer
  (`SILVERFISH_UPDATE_GOLDENS=1` accepts a deliberate change; look at it
  first). `SILVERFISH_SHOT=/tmp/x.png cargo run -p silverfish-gui --example
  shot -- photo.jpg` renders a review capture.

## What it does not do

- Canon is the one maker whose MakerNote is decoded, and it is read only.
  Changing `Make` or `Model` can make other tools misread a MakerNote,
  since they decode it by camera; silverfish says so when it happens.
- Extended XMP (a JPEG packet over 64 KB) is read but not written, and an
  edit that would need to change it is refused.
- XMP is set as whole properties or a structure's fields; one item of an
  array cannot be set on its own.
- PNG and WebP have no standard place for IPTC, so it is not written there;
  the XMP equivalents carry the same fields.
- No HEIC, AVIF or raw files.

## For agents

[`.claude/skills/silverfish`](.claude/skills/silverfish/SKILL.md) is an
agent skill for the command line, with a reference for the
`silverfish-core` library
([references/library.md](.claude/skills/silverfish/references/library.md)),
whose Rust examples are compiled by `cargo test --workspace`.

## The landing page

`web/` is the project's landing page (Astro; `cd web && npm install && npm
run build`). Its screenshots come from `scripts/screenshots.sh`, rendered
headless from the sample photograph.

## License

MIT; see [LICENSE](LICENSE).
