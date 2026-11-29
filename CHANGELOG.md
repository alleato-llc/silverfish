# Changelog

What changed in each release of silverfish. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `silverfish show FILE` lists a JPEG, PNG, WebP or TIFF file's container:
  each segment or chunk, its size, and whether it carries Exif, XMP, ICC,
  IPTC or text. `--json` prints the same as one JSON object.
- `show` reads EXIF from all four formats (JPEG APP1, PNG `eXIf`, WebP
  `EXIF`, and a TIFF file's own IFDs): the TIFF, Exif, GPS,
  Interoperability and thumbnail IFDs, every value typed, with its stored
  type, count and offset. GPS coordinates read as degrees, minutes and
  seconds. A damaged block is read as far as it goes, and what could not be
  read is listed.
- Text from a file is shown with control characters and bidirectional
  overrides escaped.
- JPEG editing: `set TAG=VALUE`, `rm TAG`, and `strip gps|serials|all`, each
  with `--dry-run` and `--out PATH`. Values are checked on the way in (EXIF
  dates, number ranges, no control characters). Nothing already in the EXIF
  block moves, and every save is verified before it is written.
- The first save keeps the original as `<name>.bak`; `restore` puts it back.
  The `backup` setting (`config backup on|off`, or `--backup` /
  `--no-backup` for one run) turns this off.
- `get FILE TAG` prints one value; `diff A B` shows how two files' metadata
  differ.
