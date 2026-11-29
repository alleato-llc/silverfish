# silverfish

An image metadata editor, with viewing built in, for JPEG, PNG, WebP and
TIFF files: EXIF, GPS, IPTC and XMP, edited without re-encoding a single
pixel, and anything it does not understand kept exactly as it was. A command
line, a terminal UI and a desktop window, sharing one engine.

**Status: early.** `silverfish show` lists what a file is made of (its
segments or chunks, and which of them carry Exif, XMP, ICC, IPTC or text)
and reads its EXIF: the TIFF, Exif, GPS, Interoperability and thumbnail
tags, each value typed. Editing comes next; [PLAN.md](PLAN.md) has the
design and the build order.

## Building

```sh
cargo build --release      # target/release/silverfish
cargo test --workspace
```

## Using it

```sh
silverfish show photo.jpg          # the file's container, item by item
silverfish show photo.jpg --json   # the same, as one JSON object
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

Results go to stdout and errors to stderr, as one line starting
`silverfish: `. The exit status is 0 on success, 1 on failure and 2 for a
command-line mistake.

## License

MIT; see [LICENSE](LICENSE).
