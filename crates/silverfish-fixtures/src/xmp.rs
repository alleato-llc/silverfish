//! XMP fixtures: one packet with every shape silverfish reads, placed
//! where each format keeps XMP.

use crate::{encode, layout, Field, Kind, Order};
use image::ImageFormat;

/// A packet with the shapes XMP takes: properties as attributes and as
/// elements, a bag, a sequence, a language alternative, a structure, a
/// sequence of structures, a qualified value, a resource, and escaped text.
pub const PACKET: &str = r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="silverfish fixtures">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:ph="http://ns.adobe.com/photoshop/1.0/"
    xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"
    xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
    xmlns:stEvt="http://ns.adobe.com/xap/1.0/sType/ResourceEvent#"
    xmlns:xmpRights="http://ns.adobe.com/xap/1.0/rights/"
    xmp:CreatorTool="Fixture &amp; Co"
    xmp:CreateDate="2020-02-20T20:20:20+01:00">
   <ph:City>Gen&#xE8;ve</ph:City>
   <dc:subject>
    <rdf:Bag>
     <rdf:li>lake</rdf:li>
     <rdf:li>boats</rdf:li>
    </rdf:Bag>
   </dc:subject>
   <dc:creator>
    <rdf:Seq>
     <rdf:li>Ana Ruiz</rdf:li>
    </rdf:Seq>
   </dc:creator>
   <dc:title>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">Evening</rdf:li>
     <rdf:li xml:lang="fr">Soir</rdf:li>
    </rdf:Alt>
   </dc:title>
   <Iptc4xmpCore:CreatorContactInfo rdf:parseType="Resource">
    <Iptc4xmpCore:CiAdrCity>Basel</Iptc4xmpCore:CiAdrCity>
    <Iptc4xmpCore:CiEmailWork>ana@example.com</Iptc4xmpCore:CiEmailWork>
   </Iptc4xmpCore:CreatorContactInfo>
   <xmpMM:History>
    <rdf:Seq>
     <rdf:li stEvt:action="created" stEvt:when="2020-02-20T20:20:20+01:00"/>
     <rdf:li rdf:parseType="Resource">
      <stEvt:action>saved</stEvt:action>
      <stEvt:softwareAgent>Fixture 1.0</stEvt:softwareAgent>
     </rdf:li>
    </rdf:Seq>
   </xmpMM:History>
   <xmpRights:WebStatement rdf:resource="https://example.com/licence"/>
   <xmpRights:Marked>
    <rdf:Description>
     <rdf:value>True</rdf:value>
    </rdf:Description>
   </xmpRights:Marked>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

/// What [`PACKET`] says, as silverfish's sections and paths name it:
/// (section, path, display).
pub const KNOWN_XMP: &[(&str, &str, &str)] = &[
    ("XMP-x", "XMPToolkit", "silverfish fixtures"),
    ("XMP-xmp", "CreatorTool", "Fixture & Co"),
    ("XMP-xmp", "CreateDate", "2020-02-20T20:20:20+01:00"),
    ("XMP-photoshop", "City", "Genève"),
    ("XMP-dc", "subject", "lake, boats"),
    ("XMP-dc", "creator", "Ana Ruiz"),
    ("XMP-dc", "title", "Evening"),
    ("XMP-dc", "title-fr", "Soir"),
    ("XMP-iptcCore", "CreatorContactInfo/CiAdrCity", "Basel"),
    (
        "XMP-iptcCore",
        "CreatorContactInfo/CiEmailWork",
        "ana@example.com",
    ),
    ("XMP-xmpMM", "History[1]/action", "created"),
    ("XMP-xmpMM", "History[1]/when", "2020-02-20T20:20:20+01:00"),
    ("XMP-xmpMM", "History[2]/action", "saved"),
    ("XMP-xmpMM", "History[2]/softwareAgent", "Fixture 1.0"),
    (
        "XMP-xmpRights",
        "WebStatement",
        "https://example.com/licence",
    ),
    ("XMP-xmpRights", "Marked", "True"),
];

/// A file of `kind` with `packet` where that format keeps XMP. A PNG's
/// iTXt is zlib-compressed when `compressed`.
pub fn with_xmp(kind: Kind, packet: &str, compressed: bool) -> Vec<u8> {
    match kind {
        Kind::Jpeg => jpeg_with_app1s(&[[XMP_HEADER, packet.as_bytes()].concat()]),
        Kind::Png => {
            let png = encode(ImageFormat::Png);
            let mut body = b"iTXt".to_vec();
            body.extend(b"XML:com.adobe.xmp\0");
            body.extend([u8::from(compressed), 0, 0, 0]);
            if compressed {
                body.extend(miniz_oxide::deflate::compress_to_vec_zlib(
                    packet.as_bytes(),
                    6,
                ));
            } else {
                body.extend(packet.as_bytes());
            }
            let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
            chunk.extend(&body);
            chunk.extend(crc32fast::hash(&body).to_be_bytes());
            // After IHDR.
            [&png[..33], &chunk, &png[33..]].concat()
        }
        Kind::WebP => {
            let webp = encode(ImageFormat::WebP);
            let (w, h) = crate::SIZE;
            let mut vp8x = vec![0x04, 0, 0, 0]; // flags: XMP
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
            body.extend(chunk(b"XMP ", packet.as_bytes()));
            let mut out = b"RIFF".to_vec();
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
            out
        }
        Kind::Tiff => {
            let mut ifds = crate::tiff_ifds(true);
            ifds[0].push((0x02BC, Field::Byte(packet.as_bytes().to_vec())));
            layout(Order::Little, &ifds, crate::pixels().as_raw())
        }
    }
}

const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const EXTENSION_HEADER: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";

/// A JPEG with `app1s` as APP1 segments after its APP0.
fn jpeg_with_app1s(app1s: &[Vec<u8>]) -> Vec<u8> {
    let jpeg = crate::plain(Kind::Jpeg);
    let app0_end = 4 + u16::from_be_bytes([jpeg[4], jpeg[5]]) as usize;
    let mut out = jpeg[..app0_end].to_vec();
    for contents in app1s {
        out.extend([0xFF, 0xE1]);
        out.extend(((contents.len() + 2) as u16).to_be_bytes());
        out.extend(contents);
    }
    out.extend(&jpeg[app0_end..]);
    out
}

/// A property only the extension holds, and its value.
pub const EXTENDED: (&str, &str, &str) = ("XMP-photoshop", "Instructions", "Hold for release");

/// A JPEG whose XMP continues in Extended XMP: the main packet names the
/// extension's GUID (the MD5 of it, in hex) and the extension is split
/// into `chunk`-byte pieces, written out of order. With `wrong_digest`,
/// the GUID is not the extension's MD5.
pub fn jpeg_with_extended_xmp(chunk: usize, wrong_digest: bool) -> Vec<u8> {
    use md5::{Digest, Md5};
    let extension = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" photoshop:{}="{}"/></rdf:RDF></x:xmpmeta>"#,
        EXTENDED.1, EXTENDED.2
    );
    let mut guid: String = Md5::digest(extension.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    if wrong_digest {
        guid.replace_range(..1, if guid.starts_with('0') { "1" } else { "0" });
    }
    let main = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmpNote="http://ns.adobe.com/xmp/note/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" xmpNote:HasExtendedXMP="{guid}" photoshop:City="Basel"/></rdf:RDF></x:xmpmeta>"#
    );
    let mut app1s = vec![[XMP_HEADER, main.as_bytes()].concat()];
    let bytes = extension.as_bytes();
    let mut pieces: Vec<Vec<u8>> = bytes
        .chunks(chunk)
        .enumerate()
        .map(|(i, piece)| {
            let mut c = EXTENSION_HEADER.to_vec();
            c.extend(guid.as_bytes());
            c.extend((bytes.len() as u32).to_be_bytes());
            c.extend(((i * chunk) as u32).to_be_bytes());
            c.extend(piece);
            c
        })
        .collect();
    pieces.reverse();
    app1s.extend(pieces);
    jpeg_with_app1s(&app1s)
}
