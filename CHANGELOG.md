# Changelog

What changed in each release of silverfish. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

The first release, to be 0.1.0.

### Reading

- JPEG, PNG, WebP and TIFF files: the container, segment by segment or
  chunk by chunk, with what each one carries (Exif, XMP, IPTC, ICC, text).
- EXIF from all four formats (JPEG APP1, PNG `eXIf`, WebP `EXIF`, a TIFF's
  own IFDs): the TIFF, Exif, GPS, Interoperability and thumbnail IFDs, every
  value typed, with its stored type, count and offset. GPS coordinates read
  as degrees, minutes and seconds.
- Canon MakerNotes: the image type, firmware, owner, serial numbers, lens
  model and 18 camera settings, read only. Every other MakerNote is kept as
  it is and shown as one entry.
- IPTC from a JPEG's Photoshop APP13 and a TIFF's IPTC-NAA tag, with
  ExifTool's names, lists as lists, and UTF-8 or Latin-1 as the file says.
- XMP from all four formats, a PNG's compressed packet and a JPEG's
  Extended XMP included, in sections named as ExifTool groups them, with
  arrays, language alternatives and structures as paths
  (`XMP-xmpMM:History[2]/action`).
- A damaged section is read as far as it goes and its problems listed, on
  their own, without stopping the rest of the file. Text from a file is
  shown with control characters and bidirectional overrides escaped.

### Editing

- `set TAG=VALUE`, `rm TAG` and `strip gps|serials|all`, for EXIF, IPTC
  (JPEG and TIFF) and XMP, each with `--dry-run` and `--out PATH`. Values
  are checked on the way in: EXIF and XMP dates, number ranges and counts,
  IPTC lengths, no control characters.
- Edits are made in place: nothing already in the EXIF block moves, so
  MakerNote and thumbnail offsets stay valid; a TIFF's image data never
  moves; XMP is edited as text, every untouched property keeping every
  byte; IPTC keeps its character set and Photoshop's digest stays current.
- Every save is verified before it is written: only the named tags may
  differ, and everything else must be byte for byte the same.
- `strip gps` and `strip serials` reach the XMP's copies of the location
  and the serial numbers too, and say when a Canon MakerNote still holds a
  serial. Removed bytes are zeroed or cut, not just unlinked. `strip all`
  keeps what the image needs to look the same.

### Saving

- The first save keeps the original as `<name>.bak`, never replaced after;
  `restore` puts it back. The `backup` setting (`config backup on|off`, or
  `--backup` / `--no-backup` for one run) turns this off. Writes are atomic.

### Frontends

- The `silverfish` command line: `show`, `get`, `set`, `rm`, `strip`,
  `diff`, `restore`, `config` and `tui`; `--json` for `show`, `get` and
  `diff`.
- `silverfish tui`: a terminal UI over files or folders, with a detail and
  hex pane, a filter, edits that wait (marked) until saved, undo and
  discard, strip, restore, and the backup setting.
- `silverfish-gui`: a window, on rime, with a preview of each file (decoded
  with a deadline, turned by its orientation), tabbed tags with a filter,
  edit, add, remove and strip, unsaved changes listed until saved, Restore
  original, and settings for backups and the appearance.
- An agent skill for the command line and the `silverfish-core` library,
  in `.claude/skills/silverfish`.
