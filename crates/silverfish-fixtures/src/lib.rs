//! Test inputs: small images in every format silverfish reads, carrying
//! EXIF whose values are known in advance ([`KNOWN`]).
//!
//! Everything here is built without `silverfish-core`, from the format
//! specifications: the EXIF block is laid out by hand ([`exif`]), and so is a
//! whole TIFF file. Only the pixels of the JPEG, PNG and WebP fixtures come
//! from the `image` crate. A fixture made with the engine could agree with the
//! engine's mistakes; one made independently can catch them.

pub mod corpus;
pub mod iptc;
pub mod xmp;

use std::io::Cursor;

use image::{ImageFormat, RgbImage};

/// Width and height of every fixture, in pixels.
pub const SIZE: (u32, u32) = (32, 24);

/// The file formats a fixture can be made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// JPEG, with the EXIF in an APP1 segment right after SOI.
    Jpeg,
    /// PNG, with the EXIF in an `eXIf` chunk before the image data.
    Png,
    /// Extended WebP: a `VP8X` header with its EXIF flag set, the lossless
    /// image, then an `EXIF` chunk.
    WebP,
    /// An uncompressed RGB TIFF whose first IFD also holds the EXIF tags.
    Tiff,
}

impl Kind {
    /// Every kind.
    pub const ALL: [Kind; 4] = [Kind::Jpeg, Kind::Png, Kind::WebP, Kind::Tiff];
}

/// The byte order of the EXIF block (and, for [`Kind::Tiff`], of the file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// `II`, as most cameras, Canon's included, write it.
    Little,
    /// `MM`.
    Big,
}

impl Order {
    /// Both orders.
    pub const ALL: [Order; 2] = [Order::Little, Order::Big];

    fn u16(self, v: u16) -> [u8; 2] {
        match self {
            Order::Little => v.to_le_bytes(),
            Order::Big => v.to_be_bytes(),
        }
    }

    fn u32(self, v: u32) -> [u8; 4] {
        match self {
            Order::Little => v.to_le_bytes(),
            Order::Big => v.to_be_bytes(),
        }
    }
}

/// The metadata every fixture with EXIF carries.
#[derive(Clone, Copy, Debug)]
pub struct Known {
    /// IFD0 `Make` (0x010F).
    pub make: &'static str,
    /// IFD0 `Model` (0x0110).
    pub model: &'static str,
    /// IFD0 `Orientation` (0x0112).
    pub orientation: u16,
    /// Exif IFD `ExposureTime` (0x829A), a rational.
    pub exposure_time: (u32, u32),
    /// Exif IFD `FNumber` (0x829D), a rational.
    pub f_number: (u32, u32),
    /// Exif IFD `ExifVersion` (0x9000), four ASCII digits as UNDEFINED.
    pub exif_version: &'static [u8; 4],
    /// Exif IFD `DateTimeOriginal` (0x9003).
    pub date_time_original: &'static str,
    /// GPS IFD `GPSVersionID` (0x0000).
    pub gps_version: [u8; 4],
    /// GPS IFD `GPSLatitudeRef` (0x0001).
    pub latitude_ref: &'static str,
    /// GPS IFD `GPSLatitude` (0x0002): degrees, minutes, seconds.
    pub latitude: [(u32, u32); 3],
    /// GPS IFD `GPSLongitudeRef` (0x0003).
    pub longitude_ref: &'static str,
    /// GPS IFD `GPSLongitude` (0x0004): degrees, minutes, seconds.
    pub longitude: [(u32, u32); 3],
}

/// The values in every fixture's EXIF: a Canon body, in New York.
pub const KNOWN: Known = Known {
    make: "Canon",
    model: "Canon EOS R6",
    orientation: 1,
    exposure_time: (1, 125),
    f_number: (28, 10),
    exif_version: b"0232",
    date_time_original: "2026:11:29 10:15:00",
    gps_version: [2, 3, 0, 0],
    latitude_ref: "N",
    latitude: [(40, 1), (44, 1), (5482, 100)],
    longitude_ref: "W",
    longitude: [(73, 1), (59, 1), (1056, 100)],
};

/// A fixture of `kind` carrying [`KNOWN`] as EXIF in byte order `order`.
pub fn with_exif(kind: Kind, order: Order) -> Vec<u8> {
    match kind {
        Kind::Jpeg => jpeg_with_app1(&encode(ImageFormat::Jpeg), &exif(order)),
        Kind::Png => png_with_exif(&encode(ImageFormat::Png), &exif(order)),
        Kind::WebP => webp_with_exif(&encode(ImageFormat::WebP), &exif(order)),
        Kind::Tiff => tiff(order, true),
    }
}

/// The values of the Canon MakerNote in [`with_canon_makernote`].
pub struct KnownCanon {
    /// 0x0006 CanonImageType.
    pub image_type: &'static str,
    /// 0x0007 CanonFirmwareVersion.
    pub firmware: &'static str,
    /// 0x0009 OwnerName.
    pub owner: &'static str,
    /// 0x000C SerialNumber.
    pub serial: u32,
    /// 0x0010 CanonModelID.
    pub model_id: u32,
    /// 0x0095 LensModel, written into a fixed 70-byte field as Canon does,
    /// with leftover bytes after its NUL.
    pub lens: &'static str,
    /// 0x0096 InternalSerialNumber.
    pub internal_serial: &'static str,
    /// 0x0001 CameraSettings, by position (position 0 is its size in bytes).
    pub camera_settings: [i16; 25],
}

/// The Canon MakerNote's values.
pub const KNOWN_CANON: KnownCanon = KnownCanon {
    image_type: "Canon EOS R6",
    firmware: "Firmware Version 1.5.0",
    owner: "Ana Ruiz",
    serial: 123_456_789,
    model_id: 0x8000_0453,
    lens: "RF24-105mm F4 L IS USM",
    internal_serial: "AB1234567",
    camera_settings: [
        50,
        2,
        0,
        4,
        0,
        0,
        -1,
        1,
        -1,
        1,
        0,
        0,
        0,
        0,
        0,
        -1,
        0,
        3,
        2,
        -1,
        0,
        -1,
        61182u16 as i16,
        105,
        24,
    ],
};

/// A JPEG whose EXIF carries a Canon MakerNote holding [`KNOWN_CANON`],
/// laid out as Canon writes it: an IFD with no header, its offsets counted
/// from the TIFF header.
pub fn with_canon_makernote(order: Order) -> Vec<u8> {
    let k = KNOWN_CANON;
    let mut lens = k.lens.as_bytes().to_vec();
    lens.resize(70, 0);
    lens[60..64].copy_from_slice(b"\xff\x10\xa0\x01"); // leftovers past the NUL
    let canon: Ifd = vec![
        (
            0x0001,
            Field::Short(k.camera_settings.iter().map(|&v| v as u16).collect()),
        ),
        (0x0006, Field::Ascii(k.image_type)),
        (0x0007, Field::Ascii(k.firmware)),
        (0x0009, Field::Ascii(k.owner)),
        (0x000C, Field::Long(vec![k.serial])),
        (0x0010, Field::Long(vec![k.model_id])),
        (0x0095, Field::AsciiBytes(lens)),
        (0x0096, Field::Ascii(k.internal_serial)),
    ];
    let mut ifds = known_ifds();
    ifds[1].push((0x927C, Field::Embedded(3)));
    ifds.push(canon);
    wrap(Kind::Jpeg, &layout(order, &ifds, &[]))
}

/// A fixture of `kind` with no metadata at all.
pub fn plain(kind: Kind) -> Vec<u8> {
    match kind {
        Kind::Jpeg => encode(ImageFormat::Jpeg),
        Kind::Png => encode(ImageFormat::Png),
        Kind::WebP => encode(ImageFormat::WebP),
        Kind::Tiff => tiff(Order::Little, false),
    }
}

/// A simple (VP8L) WebP with real transparency: its alpha-used bit is set,
/// so a VP8X header made for it must flag alpha.
pub fn webp_with_alpha() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        image::Rgba([
            (x * 8) as u8,
            (y * 10) as u8,
            128,
            if x < 16 { 255 } else { 96 },
        ])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::WebP)
        .expect("encoding a small image");
    out.into_inner()
}

/// A PNG carrying [`KNOWN`] as EXIF plus `extra` chunks (type, data),
/// placed before the image data as ancillary chunks usually are: text,
/// time, a colour profile, a private chunk, whatever a test needs.
pub fn png_with_chunks(order: Order, extra: &[([u8; 4], &[u8])]) -> Vec<u8> {
    let png = with_exif(Kind::Png, order);
    let mut at = 8;
    while &png[at + 4..at + 8] != b"IDAT" {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        at += 12 + len;
    }
    let mut chunks = Vec::new();
    for (kind, data) in extra {
        let mut body = kind.to_vec();
        body.extend(*data);
        chunks.extend((data.len() as u32).to_be_bytes());
        chunks.extend(&body);
        chunks.extend(crc32fast::hash(&body).to_be_bytes());
    }
    [&png[..at], &chunks, &png[at..]].concat()
}

/// The pixels of every fixture: a gradient, so a decoder that gets the
/// layout wrong gives a visibly different image.
pub fn pixels() -> RgbImage {
    RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        image::Rgb([(x * 8) as u8, (y * 10) as u8, 128])
    })
}

fn encode(format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    pixels()
        .write_to(&mut out, format)
        .expect("encoding a small image");
    out.into_inner()
}

/// [`KNOWN`] as a TIFF-structured EXIF block: header, IFD0, the Exif IFD and
/// the GPS IFD. This is what a JPEG's APP1 carries after `Exif\0\0`, and what
/// PNG's `eXIf` and WebP's `EXIF` chunks carry as they are.
pub fn exif(order: Order) -> Vec<u8> {
    layout(order, &exif_ifds(Vec::new()), &[])
}

/// The IFDs [`exif`] lays out (IFD0, the Exif IFD, the GPS IFD), for a
/// test that changes one thing about them and lays them out with
/// [`layout`].
pub fn known_ifds() -> Vec<Ifd> {
    exif_ifds(Vec::new())
}

/// One IFD entry's value, by TIFF type, for building EXIF blocks with
/// [`layout`].
pub enum Field {
    Byte(Vec<u8>),
    Ascii(&'static str),
    /// ASCII written from exactly these bytes, NULs and all: a fixed-size
    /// field as makers fill it.
    AsciiBytes(Vec<u8>),
    Short(Vec<u16>),
    Long(Vec<u32>),
    Rational(Vec<(u32, u32)>),
    Undefined(Vec<u8>),
    /// LONGs whose bytes are exactly these, whatever the byte order: a
    /// byte stream stored as LONGs, as a TIFF's IPTC-NAA is.
    LongBytes(Vec<u8>),
    /// A LONG holding the offset of another IFD in the same layout.
    Ifd(usize),
    /// A LONG holding the offset of the data after the last IFD.
    Tail,
    /// An UNDEFINED value whose bytes are another IFD of the same layout,
    /// as a Canon MakerNote is: the entry points at that IFD, which keeps
    /// offsets counted from the TIFF header like every other IFD.
    Embedded(usize),
    /// An entry written exactly as given: its type code, its count and the
    /// four bytes of its value field. For entries that lie (a count larger
    /// than the block, an offset outside it, a type TIFF does not define).
    Raw {
        /// The type code to store.
        type_code: u16,
        /// The count to store.
        count: u32,
        /// The value field, stored as is.
        field: [u8; 4],
    },
}

impl Field {
    fn type_and_count(&self) -> (u16, u32) {
        match self {
            Field::Byte(v) => (1, v.len() as u32),
            Field::Ascii(s) => (2, s.len() as u32 + 1),
            Field::AsciiBytes(b) => (2, b.len() as u32),
            Field::Short(v) => (3, v.len() as u32),
            Field::Long(v) => (4, v.len() as u32),
            Field::Rational(v) => (5, v.len() as u32),
            Field::Undefined(v) => (7, v.len() as u32),
            Field::LongBytes(v) => (4, v.len() as u32 / 4),
            Field::Ifd(_) | Field::Tail => (4, 1),
            // The count is the embedded IFD's size, filled in by `layout`.
            Field::Embedded(_) => (7, 0),
            Field::Raw {
                type_code, count, ..
            } => (*type_code, *count),
        }
    }

    fn encode(&self, order: Order, ifd_offsets: &[u32], tail: u32) -> Vec<u8> {
        match self {
            Field::Byte(v) | Field::Undefined(v) | Field::AsciiBytes(v) | Field::LongBytes(v) => {
                v.clone()
            }
            Field::Ascii(s) => {
                let mut b = s.as_bytes().to_vec();
                b.push(0);
                b
            }
            Field::Short(v) => v.iter().flat_map(|&x| order.u16(x)).collect(),
            Field::Long(v) => v.iter().flat_map(|&x| order.u32(x)).collect(),
            Field::Rational(v) => v
                .iter()
                .flat_map(|&(n, d)| [order.u32(n), order.u32(d)].concat())
                .collect(),
            Field::Ifd(i) | Field::Embedded(i) => order.u32(ifd_offsets[*i]).to_vec(),
            Field::Tail => order.u32(tail).to_vec(),
            Field::Raw { field, .. } => field.to_vec(),
        }
    }

    /// Bytes the value takes outside the entry; a raw entry takes none.
    fn len(&self) -> u32 {
        if matches!(self, Field::Raw { .. } | Field::Embedded(_)) {
            return 4;
        }
        let (kind, count) = self.type_and_count();
        let unit = match kind {
            1 | 2 | 7 => 1,
            3 => 2,
            4 => 4,
            _ => 8,
        };
        unit * count
    }
}

/// One IFD: tags and their fields, in any order ([`layout`] sorts them).
pub type Ifd = Vec<(u16, Field)>;

/// The three EXIF IFDs, with `extra` entries added to IFD0 (a TIFF file's
/// image tags).
fn exif_ifds(extra: Ifd) -> Vec<Ifd> {
    let k = KNOWN;
    let mut ifd0: Ifd = vec![
        (0x010F, Field::Ascii(k.make)),
        (0x0110, Field::Ascii(k.model)),
        (0x0112, Field::Short(vec![k.orientation])),
        (0x8769, Field::Ifd(1)),
        (0x8825, Field::Ifd(2)),
    ];
    ifd0.extend(extra);
    let exif = vec![
        (0x829A, Field::Rational(vec![k.exposure_time])),
        (0x829D, Field::Rational(vec![k.f_number])),
        (0x9000, Field::Undefined(k.exif_version.to_vec())),
        (0x9003, Field::Ascii(k.date_time_original)),
    ];
    let gps = vec![
        (0x0000, Field::Byte(k.gps_version.to_vec())),
        (0x0001, Field::Ascii(k.latitude_ref)),
        (0x0002, Field::Rational(k.latitude.to_vec())),
        (0x0003, Field::Ascii(k.longitude_ref)),
        (0x0004, Field::Rational(k.longitude.to_vec())),
    ];
    vec![ifd0, exif, gps]
}

/// Lay `ifds` out after an 8-byte TIFF header, each followed by the values
/// too long to sit in its entries, then `tail` (image data, if any). Entries
/// are written in tag order, as TIFF requires; only IFD0 is in the chain.
pub fn layout(order: Order, ifds: &[Ifd], tail: &[u8]) -> Vec<u8> {
    let padded = |n: u32| n + n % 2;
    let size = |ifd: &Ifd| -> u32 {
        2 + 12 * ifd.len() as u32
            + 4
            + ifd
                .iter()
                .map(|(_, v)| if v.len() > 4 { padded(v.len()) } else { 0 })
                .sum::<u32>()
    };
    let mut offsets = Vec::with_capacity(ifds.len());
    let mut at = 8u32;
    for ifd in ifds {
        offsets.push(at);
        at += size(ifd);
    }
    let tail_at = at;

    let mut out = match order {
        Order::Little => b"II*\0".to_vec(),
        Order::Big => b"MM\0*".to_vec(),
    };
    out.extend(order.u32(8));
    for (i, ifd) in ifds.iter().enumerate() {
        let mut entries: Vec<&(u16, Field)> = ifd.iter().collect();
        entries.sort_by_key(|(tag, _)| *tag);
        let mut data = Vec::new();
        let mut data_at = offsets[i] + 2 + 12 * entries.len() as u32 + 4;
        out.extend(order.u16(entries.len() as u16));
        for (tag, value) in entries {
            let (kind, count) = match value {
                Field::Embedded(i) => (7, size(&ifds[*i])),
                _ => value.type_and_count(),
            };
            let bytes = value.encode(order, &offsets, tail_at);
            out.extend(order.u16(*tag));
            out.extend(order.u16(kind));
            out.extend(order.u32(count));
            if bytes.len() <= 4 {
                let mut inline = bytes.clone();
                inline.resize(4, 0);
                out.extend(inline);
            } else {
                out.extend(order.u32(data_at));
                data.extend(&bytes);
                if bytes.len() % 2 == 1 {
                    data.push(0);
                }
                data_at += padded(bytes.len() as u32);
            }
        }
        out.extend(order.u32(0)); // no next IFD
        out.extend(data);
    }
    debug_assert_eq!(out.len() as u32, tail_at);
    out.extend(tail);
    out
}

/// A whole uncompressed RGB TIFF, its pixels after the IFDs, with the EXIF
/// IFDs when `with_exif`.
fn tiff(order: Order, with_exif: bool) -> Vec<u8> {
    layout(order, &tiff_ifds(with_exif), pixels().as_raw())
}

/// The IFDs of the strip TIFF fixture, its image data in the layout's tail.
fn tiff_ifds(with_exif: bool) -> Vec<Ifd> {
    let (w, h) = SIZE;
    let image_tags: Ifd = vec![
        (0x0100, Field::Long(vec![w])),
        (0x0101, Field::Long(vec![h])),
        (0x0102, Field::Short(vec![8, 8, 8])),
        (0x0103, Field::Short(vec![1])),
        (0x0106, Field::Short(vec![2])),
        (0x0111, Field::Tail),
        (0x0115, Field::Short(vec![3])),
        (0x0116, Field::Long(vec![h])),
        (0x0117, Field::Long(vec![w * h * 3])),
    ];
    if with_exif {
        exif_ifds(image_tags)
    } else {
        vec![image_tags]
    }
}

/// An uncompressed RGB TIFF with [`with_exif`]'s EXIF, in 16x16 tiles
/// rather than strips: four tiles, the bottom two padded past the image.
pub fn tiled_tiff(order: Order) -> Vec<u8> {
    let (w, h) = SIZE;
    const T: u32 = 16;
    let (across, down) = (w.div_ceil(T), h.div_ceil(T));
    let tile_bytes = T * T * 3;
    let ifds = |offsets: Vec<u32>| {
        exif_ifds(vec![
            (0x0100, Field::Long(vec![w])),
            (0x0101, Field::Long(vec![h])),
            (0x0102, Field::Short(vec![8, 8, 8])),
            (0x0103, Field::Short(vec![1])),
            (0x0106, Field::Short(vec![2])),
            (0x0115, Field::Short(vec![3])),
            (0x0142, Field::Long(vec![T])),
            (0x0143, Field::Long(vec![T])),
            (0x0144, Field::Long(offsets)),
            (
                0x0145,
                Field::Long(vec![tile_bytes; (across * down) as usize]),
            ),
        ])
    };
    // Laid out once to learn where the tiles start; the offsets are the
    // same size whatever they hold, so the second layout matches.
    let start = layout(order, &ifds(vec![0; (across * down) as usize]), &[]).len() as u32;
    let start = start + start % 2;
    let offsets = (0..across * down).map(|i| start + i * tile_bytes).collect();
    let img = pixels();
    let mut tiles = Vec::new();
    for ty in 0..down {
        for tx in 0..across {
            for y in ty * T..(ty + 1) * T {
                for x in tx * T..(tx + 1) * T {
                    let px = if x < w && y < h {
                        img.get_pixel(x, y).0
                    } else {
                        [0; 3]
                    };
                    tiles.extend(px);
                }
            }
        }
    }
    let out = layout(order, &ifds(offsets), &tiles);
    debug_assert_eq!(out.len() as u32, start + tiles.len() as u32);
    out
}

/// A file of `kind` carrying `block` as its EXIF, as [`with_exif`] places
/// it. For [`Kind::Tiff`] the block is the file, and comes back as it is.
pub fn wrap(kind: Kind, block: &[u8]) -> Vec<u8> {
    match kind {
        Kind::Jpeg => jpeg_with_app1(&encode(ImageFormat::Jpeg), block),
        Kind::Png => png_with_exif(&encode(ImageFormat::Png), block),
        Kind::WebP => webp_with_exif(&encode(ImageFormat::WebP), block),
        Kind::Tiff => block.to_vec(),
    }
}

/// `jpeg` with an APP1 `Exif` segment holding `exif` inserted right after
/// SOI, where cameras put it.
fn jpeg_with_app1(jpeg: &[u8], exif: &[u8]) -> Vec<u8> {
    let payload_len = 2 + 6 + exif.len();
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend((payload_len as u16).to_be_bytes());
    out.extend(b"Exif\0\0");
    out.extend(exif);
    out.extend(&jpeg[2..]);
    out
}

/// `png` with an `eXIf` chunk holding `exif` inserted before the first IDAT.
fn png_with_exif(png: &[u8], exif: &[u8]) -> Vec<u8> {
    let mut at = 8;
    while &png[at + 4..at + 8] != b"IDAT" {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        at += 12 + len;
    }
    let mut chunk = (exif.len() as u32).to_be_bytes().to_vec();
    let mut body = b"eXIf".to_vec();
    body.extend(exif);
    chunk.extend(&body);
    chunk.extend(crc32fast::hash(&body).to_be_bytes());
    [&png[..at], &chunk, &png[at..]].concat()
}

/// A simple (VP8L) `webp` turned into the extended form so it can carry
/// EXIF: a `VP8X` header with the EXIF flag and the canvas size, the image
/// chunk as it was, then the `EXIF` chunk.
fn webp_with_exif(webp: &[u8], exif: &[u8]) -> Vec<u8> {
    assert_eq!(
        &webp[12..16],
        b"VP8L",
        "the image crate writes lossless WebP"
    );
    let (w, h) = SIZE;
    let mut vp8x = vec![0x08, 0, 0, 0]; // flags: EXIF
    vp8x.extend(&(w - 1).to_le_bytes()[..3]);
    vp8x.extend(&(h - 1).to_le_bytes()[..3]);
    let chunk = |id: &[u8; 4], data: &[u8]| {
        let mut c = id.to_vec();
        c.extend((data.len() as u32).to_le_bytes());
        c.extend(data);
        if data.len() % 2 == 1 {
            c.push(0);
        }
        c
    };
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(b"VP8X", &vp8x));
    body.extend(&webp[12..]);
    body.extend(chunk(b"EXIF", exif));
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
