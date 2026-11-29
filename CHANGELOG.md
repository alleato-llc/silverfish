# Changelog

What changed in each release of silverfish. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `silverfish show FILE` lists a JPEG, PNG, WebP or TIFF file's container:
  each segment or chunk, its size, and whether it carries Exif, XMP, ICC,
  IPTC or text. `--json` prints the same as one JSON object.
