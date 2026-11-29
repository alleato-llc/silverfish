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
- PNG and WebP files are edited like JPEG: the EXIF chunk is replaced where
  it is, or added after IHDR (PNG) or after the image data (WebP); a simple
  WebP gains a VP8X header with its size and alpha flag. `strip all` keeps
  the chunks a decoder needs and removes the rest.
- Canon MakerNotes are read: `show` lists a `Canon` section (image type,
  firmware, owner, serial numbers, lens model) and `Canon camera settings`
  (18 settings as Canon's codes), and `get Canon:LensModel` reads one. They
  are read only. `strip serials` notes the serials a Canon MakerNote still
  holds.
- TIFF files are edited like the others, in place: their strips and tiles
  never move, grown metadata is appended at the end of the file, and every
  save checks that the image data is where it was, byte for byte. The tags
  the image is decoded by are refused (resolution aside), and `strip all`
  keeps them with the colour profile. Image data that runs past the end of
  a file is reported as a problem, and such a file is not edited.
- IPTC is read from a JPEG's Photoshop APP13 and a TIFF's IPTC-NAA tag,
  with ExifTool's names, lists (Keywords) as lists, and dates and times
  as ExifTool shows them; UTF-8 or Latin-1 as its 1:90 says. `set` and `rm`
  edit it in JPEG and TIFF files (`IPTC:Keywords="one, two"`), with the
  specification's lengths, other Photoshop resources kept, and the IPTC
  digest kept current. PNG and WebP refuse IPTC, having no place for it.
- XMP is read from all four formats (a PNG's compressed iTXt and a JPEG's
  Extended XMP included) into sections named as ExifTool groups them, with
  arrays, language alternatives and structures as paths
  (`XMP-xmpMM:History[2]/action`). `get` reads it and `diff` compares it.
- XMP is written: `set` and `rm` by group and path (`XMP-dc:title=…`,
  `XMP-dc:subject="a, b"`, a structure's field), in place, with every
  untouched property byte for byte as it was. A file without XMP gains a
  padded packet. Dates are checked, and EXIF's form is written as ISO 8601.
- `strip gps` and `strip serials` also remove XMP's copies of the location
  and the serial numbers, which they used to leave.
- A strip on a file with no EXIF no longer adds an empty EXIF block.
- `silverfish-gui`: the window, on rime, with the open files and a preview
  of each (decoded with a deadline, turned by its orientation), tabbed tags
  with a filter, a detail pane with the bytes, edit, add, remove and strip,
  unsaved changes listed until saved, Restore original, and settings for
  backups and the appearance.
- `silverfish tui`: a terminal UI over files or folders, with a file list,
  each file's sections and tags, a detail and hex pane, a filter, edits
  that wait (marked) until saved, undo and discard, strip, restore of the
  `.bak`, and the backup setting.
- Text values end at their first NUL, as readers take them: makers' fixed
  fields no longer show their padding.
