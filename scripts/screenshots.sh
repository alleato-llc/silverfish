#!/bin/sh
# Regenerate the app screenshots in web/public/screenshots/.
#
# Draws the sample photograph (a lake at dusk, made by the repository, so no
# third-party image is ever captured), gives it EXIF, GPS, IPTC and XMP with
# the silverfish CLI, and renders the window headless through
# crates/silverfish-gui/examples/shot.rs: iced's simulator and software
# renderer, so no window opens and no display or permission is needed. The
# window shows file names only, never the folder.
#
# Four captures: the tags, and an unsaved edit, each in light and dark.
# Everything intermediate goes under target/sample/, which git ignores.
#
# macOS only: the downscale uses `sips` (the render itself runs anywhere).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work="$root/target/sample"
shots="$root/web/public/screenshots"
mkdir -p "$work" "$shots"

cd "$root"
cargo build --quiet -p silverfish-cli
cargo build --quiet -p silverfish-gui --example shot
cargo run --quiet -p silverfish-fixtures --example sample -- "$work/lake.jpg" >/dev/null

# Metadata a camera and a photo library would leave. The camera, place and
# name are made up for the sample.
silverfish="$root/target/debug/silverfish"
"$silverfish" set "$work/lake.jpg" --no-backup \
    "TIFF:Make=Example" "TIFF:Model=Sample One" \
    "Artist=Ana Ruiz" "Copyright=CC BY 4.0, Ana Ruiz" \
    "Exif:DateTimeOriginal=2026:11:29 17:42:10" \
    "Exif:ExposureTime=1/250" "Exif:FNumber=5.6" \
    "GPS:GPSLatitudeRef=N" "GPS:GPSLatitude=46 12 30" \
    "GPS:GPSLongitudeRef=E" "GPS:GPSLongitude=6 9 0" >/dev/null
"$silverfish" set "$work/lake.jpg" --no-backup \
    "IPTC:Keywords=lake, dusk, sunset" "IPTC:City=Genève" \
    "IPTC:Country-PrimaryLocationName=Switzerland" \
    "IPTC:Caption-Abstract=The lake at dusk, from the north shore." >/dev/null
"$silverfish" set "$work/lake.jpg" --no-backup \
    "XMP-dc:title=Lake at dusk" "XMP-dc:subject=lake, dusk, sunset" \
    "XMP-dc:creator=Ana Ruiz" "XMP-dc:rights=CC BY 4.0" "XMP-xmp:Rating=4" >/dev/null

shot="$root/target/debug/examples/shot"
for appearance in light dark; do
    SILVERFISH_SHOT="$shots/tags-$appearance.png" SILVERFISH_SHOT_THEME=$appearance \
        "$shot" "$work/lake.jpg" >/dev/null
    SILVERFISH_SHOT="$shots/edit-$appearance.png" SILVERFISH_SHOT_THEME=$appearance \
        SILVERFISH_SHOT_TAB=xmp SILVERFISH_SHOT_SET="XMP-dc:title=Lake at dusk, north shore" \
        SILVERFISH_SHOT_ROW=3 "$shot" "$work/lake.jpg" >/dev/null
done

# Rendered at twice the window's size; 1620 wide is plenty for a web page.
for name in tags-light tags-dark edit-light edit-dark; do
    sips --resampleWidth 1620 "$shots/$name.png" >/dev/null
done
ls -l "$shots"
