//! XMP: Adobe's RDF/XML metadata packet, read into sections by namespace.
//!
//! A packet is found where each format keeps it (a JPEG's APP1 after
//! `http://ns.adobe.com/xap/1.0/\0`, a PNG's `iTXt` chunk
//! `XML:com.adobe.xmp`, WebP's `XMP ` chunk, a TIFF's IFD0 tag 700), parsed
//! as XML by quick-xml, and read the way XMP uses RDF: every
//! `rdf:Description` under `rdf:RDF` holds properties, as attributes or as
//! elements, and a property is text, an array (`rdf:Seq`, `rdf:Bag`,
//! `rdf:Alt`, a language alternative when its items carry `xml:lang`) or a
//! structure. Qualifiers other than a language are not shown.
//!
//! Sections are named as ExifTool groups them, `XMP-` and the namespace's
//! usual prefix (`XMP-dc`, `XMP-iptcCore`), whatever prefix the packet
//! uses; a namespace silverfish does not know is named by the packet's.
//! A property in a structure or an array of structures is named by its
//! path: `CreatorContactInfo/CiAdrCity`, `History[2]/action`.
//!
//! Read only: a packet is never written (XMP writing is step 8 of
//! `PLAN.md`). The packet is untrusted: no DTD is accepted, so no entity can
//! expand, and nesting and size are bounded.

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::NsReader;

use crate::doc::{Entry, Section};
use crate::tiff::IfdKind;
use crate::value::Value;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const META: &str = "adobe:ns:meta/";

/// Deeper than this is not a real packet.
const MAX_DEPTH: usize = 64;
/// More elements than this is not a real packet.
const MAX_NODES: usize = 200_000;

/// The namespaces silverfish names as ExifTool does, by URI.
const PREFIXES: &[(&str, &str)] = &[
    ("http://purl.org/dc/elements/1.1/", "dc"),
    ("http://ns.adobe.com/xap/1.0/", "xmp"),
    ("http://ns.adobe.com/xap/1.0/mm/", "xmpMM"),
    ("http://ns.adobe.com/xap/1.0/rights/", "xmpRights"),
    ("http://ns.adobe.com/xmp/note/", "xmpNote"),
    ("http://ns.adobe.com/xap/1.0/bj/", "xmpBJ"),
    ("http://ns.adobe.com/xap/1.0/t/pg/", "xmpTPg"),
    ("http://ns.adobe.com/xmp/1.0/DynamicMedia/", "xmpDM"),
    ("http://ns.adobe.com/pdf/1.3/", "pdf"),
    ("http://ns.adobe.com/photoshop/1.0/", "photoshop"),
    ("http://ns.adobe.com/camera-raw-settings/1.0/", "crs"),
    ("http://ns.adobe.com/tiff/1.0/", "tiff"),
    ("http://ns.adobe.com/exif/1.0/", "exif"),
    ("http://cipa.jp/exif/1.0/", "exifEX"),
    ("http://ns.adobe.com/exif/1.0/aux/", "aux"),
    ("http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/", "iptcCore"),
    ("http://iptc.org/std/Iptc4xmpExt/2008-02-29/", "iptcExt"),
    ("http://ns.adobe.com/lightroom/1.0/", "lr"),
    ("http://ns.useplus.org/ldf/xmp/1.0/", "plus"),
    ("http://ns.google.com/photos/1.0/panorama/", "GPano"),
    ("http://ns.google.com/photos/1.0/camera/", "GCamera"),
    ("http://ns.google.com/photos/1.0/image/", "GImage"),
    ("http://ns.google.com/photos/1.0/depthmap/", "GDepth"),
    ("http://ns.google.com/photos/1.0/container/", "GContainer"),
    ("http://ns.adobe.com/hdr-gain-map/1.0/", "hdrgm"),
    (
        "http://www.metadataworkinggroup.com/schemas/regions/",
        "mwg-rs",
    ),
    (
        "http://www.metadataworkinggroup.com/schemas/keywords/",
        "mwg-kw",
    ),
    (
        "http://www.metadataworkinggroup.com/schemas/collections/",
        "mwg-coll",
    ),
];

/// An element as parsed: its namespace, prefix and local name, its
/// attributes, children and text.
#[derive(Debug, Default)]
struct Node {
    ns: String,
    prefix: String,
    local: String,
    attrs: Vec<Attr>,
    children: Vec<Node>,
    text: String,
}

#[derive(Debug)]
struct Attr {
    ns: String,
    prefix: String,
    local: String,
    value: String,
}

impl Node {
    fn is(&self, ns: &str, local: &str) -> bool {
        self.ns == ns && self.local == local
    }

    fn attr(&self, ns: &str, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.ns == ns && a.local == local)
            .map(|a| a.value.as_str())
    }

    /// Attributes that are properties: not RDF's, XML's or a namespace
    /// declaration.
    fn property_attrs(&self) -> impl Iterator<Item = &Attr> {
        self.attrs
            .iter()
            .filter(|a| a.ns != RDF && a.ns != XML && !a.ns.is_empty())
    }
}

/// A property's value.
#[derive(Debug)]
enum Prop {
    Text(String),
    Array(&'static str, Vec<Prop>),
    LangAlt(Vec<(String, String)>),
    /// Fields: their prefix-free names and values.
    Struct(Vec<(String, Prop)>),
}

/// Parse `xml` into its root elements, or say why it is not XML silverfish
/// reads.
fn parse_xml(xml: &[u8]) -> Result<Vec<Node>, String> {
    let xml = xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml);
    let text = std::str::from_utf8(xml).map_err(|_| "XMP: the packet is not UTF-8".to_string())?;
    let mut reader = NsReader::from_str(text);
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut nodes = 0usize;
    let node =
        |reader: &NsReader<&[u8]>, e: &quick_xml::events::BytesStart| -> Result<Node, String> {
            let (ns, local) = reader.resolve_element(e.name());
            let mut out = Node {
                ns: namespace(ns),
                prefix: prefix_of(e.name().as_ref()),
                local: String::from_utf8_lossy(local.as_ref()).into_owned(),
                ..Node::default()
            };
            for a in e.attributes() {
                let a = a.map_err(|e| format!("XMP: {e}"))?;
                let key = a.key.as_ref();
                if key == b"xmlns" || key.starts_with(b"xmlns:") {
                    continue;
                }
                let (ns, local) = reader.resolve_attribute(a.key);
                let value = a
                    .unescape_value()
                    .map_err(|e| format!("XMP: {e}"))?
                    .into_owned();
                out.attrs.push(Attr {
                    ns: namespace(ns),
                    prefix: prefix_of(key),
                    local: String::from_utf8_lossy(local.as_ref()).into_owned(),
                    value,
                });
            }
            Ok(out)
        };
    loop {
        let event = reader
            .read_event()
            .map_err(|e| format!("XMP: not well-formed XML ({e})"))?;
        match event {
            Event::Start(e) => {
                nodes += 1;
                if stack.len() > MAX_DEPTH || nodes > MAX_NODES {
                    return Err("XMP: nested too deeply or too large to be a real packet".into());
                }
                stack.push(node(&reader, &e)?);
            }
            Event::Empty(e) => {
                nodes += 1;
                if nodes > MAX_NODES {
                    return Err("XMP: too large to be a real packet".into());
                }
                let n = node(&reader, &e)?;
                stack.last_mut().expect("the root").children.push(n);
            }
            Event::End(_) => {
                let n = stack.pop().expect("quick-xml matches ends to starts");
                stack
                    .last_mut()
                    .ok_or_else(|| "XMP: an end tag with no start".to_string())?
                    .children
                    .push(n);
            }
            Event::Text(t) => {
                let t = t.xml_content().map_err(|e| format!("XMP: {e}"))?;
                stack.last_mut().expect("the root").text.push_str(&t);
            }
            // `&amp;` and the like: a character, or one of XML's five
            // entities. With no DTD there are no others.
            Event::GeneralRef(r) => {
                let c = match r.resolve_char_ref().map_err(|e| format!("XMP: {e}"))? {
                    Some(c) => c,
                    None => match r.as_ref() {
                        b"lt" => '<',
                        b"gt" => '>',
                        b"amp" => '&',
                        b"apos" => '\'',
                        b"quot" => '"',
                        other => {
                            return Err(format!(
                                "XMP: the entity &{}; is not defined",
                                String::from_utf8_lossy(other)
                            ))
                        }
                    },
                };
                stack.last_mut().expect("the root").text.push(c);
            }
            Event::CData(t) => {
                stack
                    .last_mut()
                    .expect("the root")
                    .text
                    .push_str(&String::from_utf8_lossy(&t));
            }
            Event::DocType(_) => {
                return Err("XMP: the packet declares a DTD, which XMP does not allow".into())
            }
            Event::Eof => break,
            // The xpacket processing instructions, comments, the declaration.
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err("XMP: the packet ends inside an element".into());
    }
    Ok(stack.pop().expect("the root").children)
}

fn namespace(ns: ResolveResult) -> String {
    match ns {
        ResolveResult::Bound(ns) => String::from_utf8_lossy(ns.as_ref()).into_owned(),
        _ => String::new(),
    }
}

fn prefix_of(qname: &[u8]) -> String {
    let q = String::from_utf8_lossy(qname);
    q.split_once(':')
        .map(|(p, _)| p.to_string())
        .unwrap_or_default()
}

/// A property element's value.
fn value(node: &Node, depth: usize) -> Prop {
    if depth > MAX_DEPTH {
        return Prop::Text(String::new());
    }
    if let Some(uri) = node.attr(RDF, "resource") {
        return Prop::Text(uri.to_string());
    }
    let elements: Vec<&Node> = node.children.iter().collect();
    if node.attr(RDF, "parseType") == Some("Resource") {
        return structure(node.property_attrs(), &elements, depth);
    }
    match elements.first() {
        Some(first) if first.ns == RDF && matches!(first.local.as_str(), "Seq" | "Bag" | "Alt") => {
            let items: Vec<&Node> = first.children.iter().filter(|c| c.is(RDF, "li")).collect();
            if first.local == "Alt"
                && !items.is_empty()
                && items.iter().all(|i| i.attr(XML, "lang").is_some())
            {
                return Prop::LangAlt(
                    items
                        .iter()
                        .map(|i| {
                            (
                                i.attr(XML, "lang").unwrap_or("").to_string(),
                                i.text.clone(),
                            )
                        })
                        .collect(),
                );
            }
            let kind = match first.local.as_str() {
                "Seq" => "Seq",
                "Bag" => "Bag",
                _ => "Alt",
            };
            Prop::Array(
                kind,
                items.into_iter().map(|i| value(i, depth + 1)).collect(),
            )
        }
        Some(first) if first.is(RDF, "Description") => {
            let children: Vec<&Node> = first.children.iter().collect();
            structure(first.property_attrs(), &children, depth)
        }
        Some(_) => structure(node.property_attrs(), &elements, depth),
        None => {
            if node.property_attrs().next().is_some() {
                structure(node.property_attrs(), &[], depth)
            } else {
                Prop::Text(node.text.clone())
            }
        }
    }
}

/// A structure from its attribute fields and element fields. One holding
/// `rdf:value` is a qualified simple value: its value is that.
fn structure<'a>(attrs: impl Iterator<Item = &'a Attr>, elements: &[&Node], depth: usize) -> Prop {
    if let Some(v) = elements.iter().find(|e| e.is(RDF, "value")) {
        return value(v, depth + 1);
    }
    let mut fields: Vec<(String, Prop)> = attrs
        .map(|a| (a.local.clone(), Prop::Text(a.value.clone())))
        .collect();
    fields.extend(
        elements
            .iter()
            .filter(|e| e.ns != RDF)
            .map(|e| (e.local.clone(), value(e, depth + 1))),
    );
    Prop::Struct(fields)
}

/// The sections of an XMP packet found in `source`, or no sections and
/// one problem when it cannot be read.
pub fn sections(xml: &[u8], source: &str) -> Vec<Section> {
    let roots = match parse_xml(xml) {
        Ok(roots) => roots,
        Err(why) => {
            return vec![Section {
                name: "XMP".into(),
                ifd: IfdKind::Xmp,
                source: source.into(),
                entries: Vec::new(),
                problems: vec![why],
            }]
        }
    };
    let mut out: Vec<Section> = Vec::new();
    let mut add = |section: String, entry: Entry| match out.iter_mut().find(|s| s.name == section) {
        Some(s) => s.entries.push(entry),
        None => out.push(Section {
            name: section,
            ifd: IfdKind::Xmp,
            source: source.into(),
            entries: vec![entry],
            problems: Vec::new(),
        }),
    };
    let mut stack: Vec<&Node> = roots.iter().collect();
    let mut about_seen = false;
    while let Some(node) = stack.pop() {
        if node.is(META, "xmpmeta") {
            if let Some(toolkit) = node.attr(META, "xmptk") {
                add(
                    "XMP-x".into(),
                    entry("XMPToolkit", "Text", vec![toolkit.into()]),
                );
            }
        }
        if node.is(RDF, "RDF") {
            for description in node.children.iter().filter(|c| c.is(RDF, "Description")) {
                // What the packet describes, when it says.
                if let Some(about) = description.attr(RDF, "about").filter(|a| !a.is_empty()) {
                    if !about_seen {
                        about_seen = true;
                        add("XMP-rdf".into(), entry("About", "Text", vec![about.into()]));
                    }
                }
                for a in description.property_attrs() {
                    add(
                        section_name(&a.ns, &a.prefix),
                        entry(&a.local, "Text", vec![a.value.clone()]),
                    );
                }
                for p in &description.children {
                    let mut entries = Vec::new();
                    flatten(&p.local, &value(p, 0), &mut entries);
                    let name = section_name(&p.ns, &p.prefix);
                    for e in entries {
                        add(name.clone(), e);
                    }
                }
            }
            continue;
        }
        stack.extend(node.children.iter().rev());
    }
    out
}

fn section_name(ns: &str, prefix: &str) -> String {
    let prefix = PREFIXES
        .iter()
        .find(|(uri, _)| *uri == ns)
        .map_or(prefix, |(_, p)| p);
    format!("XMP-{prefix}")
}

/// One entry per readable value at `path` in `prop`.
fn flatten(path: &str, prop: &Prop, out: &mut Vec<Entry>) {
    match prop {
        Prop::Text(t) => out.push(entry(path, "Text", vec![t.clone()])),
        Prop::Array(kind, items) if items.iter().all(|i| matches!(i, Prop::Text(_))) => {
            let items = items
                .iter()
                .map(|i| match i {
                    Prop::Text(t) => t.clone(),
                    _ => unreachable!(),
                })
                .collect();
            out.push(entry(path, kind, items));
        }
        Prop::Array(_, items) => {
            for (i, item) in items.iter().enumerate() {
                flatten(&format!("{path}[{}]", i + 1), item, out);
            }
        }
        Prop::LangAlt(langs) => {
            let default = langs
                .iter()
                .find(|(l, _)| l.eq_ignore_ascii_case("x-default"))
                .or(langs.first());
            if let Some((_, text)) = default {
                out.push(entry(path, "Lang Alt", vec![text.clone()]));
            }
            for (lang, text) in langs {
                if !lang.eq_ignore_ascii_case("x-default") {
                    out.push(entry(
                        &format!("{path}-{lang}"),
                        "Lang Alt",
                        vec![text.clone()],
                    ));
                }
            }
        }
        Prop::Struct(fields) => {
            for (name, v) in fields {
                flatten(&format!("{path}/{name}"), v, out);
            }
        }
    }
}

fn entry(name: &str, type_name: &'static str, items: Vec<String>) -> Entry {
    let value = Value::Ascii(items);
    Entry {
        tag: 0,
        name: name.to_string(),
        type_name,
        type_code: 0,
        count: value.len() as u32,
        display: match &value {
            Value::Ascii(items) => items.join(", "),
            _ => unreachable!(),
        },
        raw: match &value {
            Value::Ascii(items) => items.join("\n").into_bytes(),
            _ => unreachable!(),
        },
        value,
        offset: 0,
    }
}
