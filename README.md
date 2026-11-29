# silverfish

An image metadata editor, with viewing built in, for JPEG, PNG, WebP and
TIFF files: EXIF, GPS, IPTC and XMP, edited without re-encoding a single
pixel, and anything it does not understand kept exactly as it was. A command
line, a terminal UI and a desktop window, sharing one engine.

**Status: early.** `silverfish show` reads JPEG, PNG, WebP and TIFF files:
their container, segment by segment, their EXIF, every value typed (with a
Canon MakerNote's lens, serial numbers, firmware, owner and camera settings
read out too), their IPTC, and their XMP, namespace by namespace.
All four can be edited: set, remove and strip EXIF and XMP, and IPTC in
JPEG and TIFF files, with the original kept as a `.bak` the first time,
from the command line or in a terminal UI.
[PLAN.md](PLAN.md) has the design and the build order.

## Building

```sh
cargo build --release      # target/release/silverfish
cargo test --workspace
```

## Using it

```sh
silverfish show photo.jpg                           # everything the file holds
silverfish show photo.jpg --json                    # the same, as one JSON object
silverfish get photo.jpg Exif:DateTimeOriginal      # one value
silverfish set photo.jpg Artist="Ana Ruiz" Exif:DateTimeOriginal="2020:02:20 20:20:20"
silverfish rm photo.jpg Exif:LensSerialNumber
silverfish set photo.jpg IPTC:Keywords="dusk, boats" IPTC:City="Genève"
silverfish set photo.jpg XMP-dc:title="Evening" XMP-dc:subject="lake, boats"
silverfish get photo.jpg XMP-dc:title               # XMP: by namespace and path
silverfish strip photo.jpg gps                      # also: serials, all
silverfish strip photo.jpg gps --dry-run            # what would change; nothing written
silverfish diff photo.jpg.bak photo.jpg             # how two files' metadata differ
silverfish restore photo.jpg                        # undo every change since the first save
silverfish config backup off                        # stop keeping .bak files
```

```
photo.png: PNG, 575 bytes, 4 container items
  IHDR         25 bytes
  eXIf        310 bytes  Exif
  IDAT        220 bytes
  IEND         12 bytes

TIFF (5 entries, from eXIf)
  Make               Canon
  Model              Canon EOS R6
  Orientation        1
  ExifIFDPointer     94
  GPSInfoIFDPointer  184

Exif (4 entries, from eXIf)
  ExposureTime      1/125
  FNumber           28/10
  ExifVersion       0232
  DateTimeOriginal  2026:11:29 10:15:00

GPS (5 entries, from eXIf)
  GPSVersionID     2 3 0 0
  GPSLatitudeRef   N
  GPSLatitude      40° 44' 54.82"
  GPSLongitudeRef  W
  GPSLongitude     73° 59' 10.56"
```

A chunk silverfish does not know is listed and left alone; a damaged EXIF
block is read as far as it goes, with what could not be read listed after
it. Text from the file is shown with control characters escaped, so a
crafted value cannot drive your terminal.

## Editing safely

- **The original is kept.** The first save of a file keeps the original as
  `photo.jpg.bak`; later saves leave that `.bak` alone, so `silverfish
  restore` always goes back to the file as it was before silverfish touched
  it. `config backup off` (or `--no-backup` for one run) turns this off;
  `--out PATH` writes a copy and leaves the file alone.
- **Nothing already in the EXIF moves.** A new value that fits replaces the
  old one where it was; one that does not is added at the end of the block.
  MakerNotes, which hold offsets of their own, keep working without
  silverfish having to understand them.
- **Every save is checked first.** The edited file is read back before
  anything is written: only the tags you named may differ, every other
  segment (the image itself included) must be byte for byte the same, and
  the MakerNote and thumbnail must be untouched.
- **Removed means removed.** `strip gps` zeroes the location's bytes; it does
  not just unlink them.
- **`strip all` keeps what the image needs to look the same:** a JPEG's
  JFIF, ICC and Adobe segments, a PNG's colour, transparency and animation
  chunks, a WebP's image, alpha, animation and colour profile, and a TIFF's
  image tags (size, layout, compression, colour, resolution) and colour
  profile. Everything else goes, katydid notes included.
- **A TIFF's image stays where it is.** Its strips and tiles are never moved
  or rewritten: grown metadata goes at the end of the file. The tags the
  image is decoded by cannot be edited, apart from its resolution.
- **A WebP becomes extended only when it has to.** Adding EXIF to a simple
  WebP gives it a VP8X header with the image's own size and alpha flag.
- Tools decode a MakerNote by Make and Model, so changing those can make its
  values unreadable even though its bytes are kept; silverfish says so when
  it happens.
- **IPTC keeps its character set.** Text is written as UTF-8 when the IPTC
  says so (dataset 1:90), else in its Latin-1; a Latin-1 IPTC that is all
  ASCII gains 1:90 when new text needs it, and one that is not refuses
  rather than change what its text means. Lengths are the IIM
  specification's. A JPEG's other Photoshop resources are kept byte for
  byte, and Photoshop's IPTC digest is updated when it was current.
- **XMP is edited in place.** A set value replaces only the old one's bytes,
  a removed property's bytes go, and a new one is added at the end of its
  description; every other property is byte for byte what it was, and the
  packet's padding absorbs the change in length where it can. Arrays,
  language defaults and the fields of a structure can be set; Extended XMP
  is read but not written. A PNG's packet is written uncompressed, as the
  XMP specification asks. `strip gps` and `strip serials` remove the XMP
  copies too (`exif:GPS*`, `aux:SerialNumber` and the like).
- **XMP is read as ExifTool groups it** (`XMP-dc`, `XMP-iptcCore`), arrays,
  language alternatives and structures included (`History[2]/action`), and
  a JPEG's Extended XMP with it. A packet that is not XMP is reported on its
  own section and never stops the rest of the file from being edited.
- **MakerNotes are read, never written.** Canon's values show in `show` and
  `get Canon:LensModel`, but cannot be set. `strip serials` removes the
  standard EXIF serials and says which serials a Canon MakerNote still
  holds; only `strip all` removes those, with the whole MakerNote.

### In a window

`silverfish-gui [files]` (`cargo run --release -p silverfish-gui`) shows the
open files with a preview of each, each file's tags on EXIF, IPTC, XMP and
Container tabs with a filter, and the selected tag's type, place and bytes. Edit, add, remove and
strip as in the terminal; unsaved changes are listed and marked until Save.
Restore original appears when a file has a `.bak`; Settings holds the
backup setting (shared with the command line) and the appearance. Files can
be dropped on the window.

### In the terminal

`silverfish tui` (or `silverfish tui photos/ a.jpg`) opens the files, or a
folder's images, side by side with each one's sections and tags and a
detail pane with the bytes. `e` edits the tag under the cursor, `a` adds
one (`TAG=VALUE`), `d` removes it, `x` strips GPS, serials or everything,
`/` filters. Edits wait, marked, until `w` saves them (verified, with the
`.bak` as for `set`); `u` undoes the last, `r` restores the `.bak`, `b`
turns backups on or off, `?` lists the keys.

Results go to stdout and errors to stderr, as one line starting
`silverfish: `. The exit status is 0 on success, 1 on failure and 2 for a
command-line mistake.

## Checking XMP against Adobe's toolkit

`crates/silverfish-oracle` compares silverfish's XMP, read and written,
with Adobe's XMP Toolkit. It builds the toolkit from source, so it needs a
C++ compiler, and stays outside the workspace:

```sh
cd crates/silverfish-oracle && cargo test
```

## The landing page

`web/` is the project's landing page (Astro; `cd web && npm install && npm
run build`). Its screenshots come from `scripts/screenshots.sh`, rendered
headless from a sample photograph the repository draws.

## License

MIT; see [LICENSE](LICENSE).
