# silverfish

An image metadata editor, with viewing built in, for JPEG, PNG, WebP and
TIFF files: EXIF, GPS, IPTC and XMP, edited without re-encoding a single
pixel, and anything it does not understand kept exactly as it was. A command
line, a terminal UI and a desktop window, sharing one engine.

**Status: early.** `silverfish show` lists what a file is made of (its
segments or chunks, and which of them carry Exif, XMP, ICC, IPTC or text).
Reading the metadata itself and editing it come next; [PLAN.md](PLAN.md)
has the design and the build order.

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
photo.png: PNG, 1667607 bytes, 4 container items
  IHDR         25 bytes
  IDAT    1667455 bytes
  ktYd        107 bytes
  IEND         12 bytes
```

Results go to stdout and errors to stderr, as one line starting
`silverfish: `. The exit status is 0 on success, 1 on failure and 2 for a
command-line mistake.

## License

MIT; see [LICENSE](LICENSE).
