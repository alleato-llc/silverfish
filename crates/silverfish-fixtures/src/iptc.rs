//! IPTC fixtures: IIM blocks built by hand, in a JPEG's Photoshop APP13 or
//! a TIFF's IPTC-NAA tag.

use crate::{layout, Field, Ifd, Kind, Order};

/// One dataset: record, dataset number, data.
pub type Dataset<'a> = (u8, u8, &'a [u8]);

/// The IPTC values of [`known_block`], as they read.
pub struct KnownIptc {
    /// 2:25 Keywords, three of them.
    pub keywords: [&'static str; 3],
    /// 2:90 City, with a character outside ASCII.
    pub city: &'static str,
    /// 2:80 By-line.
    pub byline: &'static str,
    /// 2:55 DateCreated as stored.
    pub date: &'static str,
    /// 2:120 Caption-Abstract.
    pub caption: &'static str,
}

/// What [`known_block`] holds.
pub const KNOWN_IPTC: KnownIptc = KnownIptc {
    keywords: ["sunset", "beach", "harbour"],
    city: "Zürich",
    byline: "Ana Ruiz",
    date: "20200220",
    caption: "Boats in the harbour at dusk",
};

/// An IIM block of `datasets`, in the order given.
pub fn block(datasets: &[Dataset]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(record, dataset, data) in datasets {
        out.extend([0x1C, record, dataset]);
        out.extend((data.len() as u16).to_be_bytes());
        out.extend(data);
    }
    out
}

/// [`KNOWN_IPTC`] as an IIM block: UTF-8 with 1:90 saying so, or with no
/// character set and its text in Latin-1.
pub fn known_block(utf8: bool) -> Vec<u8> {
    let k = KNOWN_IPTC;
    let city: Vec<u8> = if utf8 {
        k.city.as_bytes().to_vec()
    } else {
        k.city.chars().map(|c| c as u32 as u8).collect()
    };
    let mut datasets: Vec<Dataset> = Vec::new();
    if utf8 {
        datasets.push((1, 90, b"\x1b%G"));
    }
    datasets.push((2, 0, &[0, 4]));
    for kw in &k.keywords {
        datasets.push((2, 25, kw.as_bytes()));
    }
    datasets.extend([
        (2, 55, k.date.as_bytes()),
        (2, 80, k.byline.as_bytes()),
        (2, 90, &city[..]),
        (2, 120, k.caption.as_bytes()),
    ]);
    block(&datasets)
}

/// The Photoshop resource 0x03ED (ResolutionInfo) a real APP13 usually
/// holds beside the IPTC: something an IPTC edit must leave alone.
pub const RESOLUTION_INFO: [u8; 16] = [0, 72, 0, 0, 0, 1, 0, 1, 0, 72, 0, 0, 0, 1, 0, 1];

fn resource(id: u16, data: &[u8]) -> Vec<u8> {
    let mut out = b"8BIM".to_vec();
    out.extend(id.to_be_bytes());
    out.extend([0, 0]);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// How the IPTC digest (resource 0x0425) of a fixture reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digest {
    /// No digest.
    None,
    /// The MD5 of the IPTC, as Photoshop leaves it.
    Current,
    /// Sixteen bytes that are not the IPTC's MD5: another tool changed it.
    Stale,
}

/// A JPEG whose APP13 holds ResolutionInfo, `iptc` and a digest.
pub fn jpeg_with_iptc(iptc: &[u8], digest: Digest) -> Vec<u8> {
    use md5::{Digest as _, Md5};
    let mut resources = resource(0x03ED, &RESOLUTION_INFO);
    resources.extend(resource(0x0404, iptc));
    match digest {
        Digest::None => {}
        Digest::Current => resources.extend(resource(0x0425, &Md5::digest(iptc))),
        Digest::Stale => resources.extend(resource(0x0425, &[0xAB; 16])),
    }
    jpeg_with_photoshop(&resources)
}

/// A JPEG whose APP13 holds `resources` after `Photoshop 3.0\0`, whatever
/// they are: for resources that lie.
pub fn jpeg_with_photoshop(resources: &[u8]) -> Vec<u8> {
    let mut contents = b"Photoshop 3.0\0".to_vec();
    contents.extend(resources);
    let jpeg = crate::plain(Kind::Jpeg);
    // After JFIF's APP0, as Photoshop writes it.
    let app0_end = 4 + u16::from_be_bytes([jpeg[4], jpeg[5]]) as usize;
    let mut out = jpeg[..app0_end].to_vec();
    out.extend([0xFF, 0xED]);
    out.extend(((contents.len() + 2) as u16).to_be_bytes());
    out.extend(contents);
    out.extend(&jpeg[app0_end..]);
    out
}

/// The strip TIFF of [`crate::with_exif`] with `iptc` in IFD0's IPTC-NAA
/// tag, stored as LONGs as Photoshop does (padded with zeros).
pub fn tiff_with_iptc(order: Order, iptc: &[u8]) -> Vec<u8> {
    let mut ifds: Vec<Ifd> = crate::tiff_ifds(true);
    let mut padded = iptc.to_vec();
    padded.resize(iptc.len().div_ceil(4) * 4, 0);
    ifds[0].push((0x83BB, Field::LongBytes(padded)));
    layout(order, &ifds, crate::pixels().as_raw())
}
