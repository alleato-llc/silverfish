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
//! A packet is edited in place, as text (see `rewrite`): untouched
//! properties keep every byte, and Extended XMP is read but never written.
//! The packet is untrusted: no DTD is accepted, so no entity can expand,
//! and nesting and size are bounded.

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

/// The namespaces silverfish names as ExifTool does: URI, ExifTool's group
/// (`XMP-` and this), and the prefix a new property in it is written with.
const PREFIXES: &[(&str, &str, &str)] = &[
    ("http://purl.org/dc/elements/1.1/", "dc", "dc"),
    ("http://ns.adobe.com/xap/1.0/", "xmp", "xmp"),
    ("http://ns.adobe.com/xap/1.0/mm/", "xmpMM", "xmpMM"),
    (
        "http://ns.adobe.com/xap/1.0/rights/",
        "xmpRights",
        "xmpRights",
    ),
    ("http://ns.adobe.com/xmp/note/", "xmpNote", "xmpNote"),
    ("http://ns.adobe.com/xap/1.0/bj/", "xmpBJ", "xmpBJ"),
    ("http://ns.adobe.com/xap/1.0/t/pg/", "xmpTPg", "xmpTPg"),
    (
        "http://ns.adobe.com/xmp/1.0/DynamicMedia/",
        "xmpDM",
        "xmpDM",
    ),
    ("http://ns.adobe.com/pdf/1.3/", "pdf", "pdf"),
    (
        "http://ns.adobe.com/photoshop/1.0/",
        "photoshop",
        "photoshop",
    ),
    ("http://ns.adobe.com/camera-raw-settings/1.0/", "crs", "crs"),
    ("http://ns.adobe.com/tiff/1.0/", "tiff", "tiff"),
    ("http://ns.adobe.com/exif/1.0/", "exif", "exif"),
    ("http://cipa.jp/exif/1.0/", "exifEX", "exifEX"),
    ("http://ns.adobe.com/exif/1.0/aux/", "aux", "aux"),
    (
        "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/",
        "iptcCore",
        "Iptc4xmpCore",
    ),
    (
        "http://iptc.org/std/Iptc4xmpExt/2008-02-29/",
        "iptcExt",
        "Iptc4xmpExt",
    ),
    ("http://ns.adobe.com/lightroom/1.0/", "lr", "lr"),
    ("http://ns.useplus.org/ldf/xmp/1.0/", "plus", "plus"),
    (
        "http://ns.google.com/photos/1.0/panorama/",
        "GPano",
        "GPano",
    ),
    (
        "http://ns.google.com/photos/1.0/camera/",
        "GCamera",
        "GCamera",
    ),
    ("http://ns.google.com/photos/1.0/image/", "GImage", "GImage"),
    (
        "http://ns.google.com/photos/1.0/depthmap/",
        "GDepth",
        "GDepth",
    ),
    (
        "http://ns.google.com/photos/1.0/container/",
        "GContainer",
        "Container",
    ),
    ("http://ns.adobe.com/hdr-gain-map/1.0/", "hdrgm", "hdrgm"),
    (
        "http://www.metadataworkinggroup.com/schemas/regions/",
        "mwg-rs",
        "mwg-rs",
    ),
    (
        "http://www.metadataworkinggroup.com/schemas/keywords/",
        "mwg-kw",
        "mwg-kw",
    ),
    (
        "http://www.metadataworkinggroup.com/schemas/collections/",
        "mwg-coll",
        "mwg-coll",
    ),
];

/// An element as parsed: its namespace, prefix and local name, its
/// attributes, children and text, the namespaces it declares, and where it
/// lies in the packet (byte offsets, for editing it in place).
#[derive(Debug, Default)]
struct Node {
    ns: String,
    prefix: String,
    local: String,
    attrs: Vec<Attr>,
    children: Vec<Node>,
    text: String,
    /// `xmlns:prefix="uri"` declarations on this element.
    decls: Vec<(String, String)>,
    /// The whole element, start tag to end tag.
    span: (usize, usize),
    /// Between its start and end tags; `None` for an empty element
    /// (`<a/>`).
    content: Option<(usize, usize)>,
}

#[derive(Debug)]
struct Attr {
    ns: String,
    prefix: String,
    local: String,
    value: String,
    /// The whole attribute, `name="value"`.
    span: (usize, usize),
    /// Its value, between the quotes.
    value_span: (usize, usize),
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
/// reads. Offsets in the nodes count from the start of `xml`.
fn parse_xml(xml: &[u8]) -> Result<Vec<Node>, String> {
    let base = if xml.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    let text = std::str::from_utf8(&xml[base..])
        .map_err(|_| "XMP: the packet is not UTF-8".to_string())?;
    let origin = text.as_ptr() as usize;
    // Where a slice of `text` (as quick-xml hands it back, borrowed) lies.
    let at = |s: &[u8]| s.as_ptr() as usize - origin + base;
    let mut reader = NsReader::from_str(text);
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut nodes = 0usize;
    let node = |reader: &NsReader<&[u8]>,
                e: &quick_xml::events::BytesStart,
                span: (usize, usize)|
     -> Result<Node, String> {
        let (ns, local) = reader.resolve_element(e.name());
        let mut out = Node {
            ns: namespace(ns),
            prefix: prefix_of(e.name().as_ref()),
            local: String::from_utf8_lossy(local.as_ref()).into_owned(),
            span,
            ..Node::default()
        };
        for a in e.attributes() {
            let a = a.map_err(|e| format!("XMP: {e}"))?;
            let key = a.key.as_ref();
            let std::borrow::Cow::Borrowed(raw) = &a.value else {
                return Err("XMP: an attribute could not be located".into());
            };
            let value_span = (at(raw), at(raw) + raw.len());
            if key == b"xmlns" || key.starts_with(b"xmlns:") {
                let prefix = String::from_utf8_lossy(key.get(6..).unwrap_or_default()).into_owned();
                out.decls
                    .push((prefix, String::from_utf8_lossy(raw).into_owned()));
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
                // The closing quote ends it.
                span: (at(key), value_span.1 + 1),
                value_span,
            });
        }
        Ok(out)
    };
    loop {
        let before = reader.buffer_position() as usize + base;
        let event = reader
            .read_event()
            .map_err(|e| format!("XMP: not well-formed XML ({e})"))?;
        let after = reader.buffer_position() as usize + base;
        match event {
            Event::Start(e) => {
                nodes += 1;
                if stack.len() > MAX_DEPTH || nodes > MAX_NODES {
                    return Err("XMP: nested too deeply or too large to be a real packet".into());
                }
                let mut n = node(&reader, &e, (before, after))?;
                n.content = Some((after, after));
                stack.push(n);
            }
            Event::Empty(e) => {
                nodes += 1;
                if nodes > MAX_NODES {
                    return Err("XMP: too large to be a real packet".into());
                }
                let n = node(&reader, &e, (before, after))?;
                stack.last_mut().expect("the root").children.push(n);
            }
            Event::End(_) => {
                if stack.len() == 1 {
                    return Err("XMP: an end tag with no start".into());
                }
                let mut n = stack.pop().expect("checked above");
                n.span.1 = after;
                n.content = n.content.map(|(s, _)| (s, before));
                stack.last_mut().expect("the root").children.push(n);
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

/// The group a namespace's properties are shown in: `XMP-` and ExifTool's
/// prefix for a namespace silverfish knows, else the packet's `prefix`.
pub fn group(ns: &str, prefix: &str) -> String {
    section_name(ns, prefix)
}

fn section_name(ns: &str, prefix: &str) -> String {
    let prefix = PREFIXES
        .iter()
        .find(|(uri, _, _)| *uri == ns)
        .map_or(prefix, |(_, group, _)| group);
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

// Writing. A packet is edited as text, in place: a set value replaces the
// old one's bytes, a removed property's bytes (and the whitespace before
// them) go, a new property is inserted at the end of an rdf:Description.
// Every other byte stays where it is, so every untouched property is byte
// for byte what it was. The packet's trailing padding then absorbs the
// change in length when it can, so a small edit leaves the packet, and the
// segment or chunk holding it, the same size.

const EXIF_NS: &str = "http://ns.adobe.com/exif/1.0/";
const AUX_NS: &str = "http://ns.adobe.com/exif/1.0/aux/";
const EXIFEX_NS: &str = "http://cipa.jp/exif/1.0/";

/// The serial numbers and owner names XMP can repeat from the EXIF, which
/// `strip serials` removes with it.
const SERIALS: &[(&str, &str)] = &[
    (AUX_NS, "SerialNumber"),
    (AUX_NS, "LensSerialNumber"),
    (AUX_NS, "OwnerName"),
    (EXIFEX_NS, "BodySerialNumber"),
    (EXIFEX_NS, "LensSerialNumber"),
    (EXIFEX_NS, "CameraOwnerName"),
];

/// One change to a packet.
#[derive(Clone, Debug)]
pub(crate) enum Change {
    /// Give the property or structure field at `path` in the group
    /// `section` these values (one, or a list for an array).
    Set {
        section: String,
        path: String,
        items: Vec<String>,
    },
    /// Remove the property `path` in `section`, whatever it holds.
    Delete { section: String, path: String },
    /// Remove the GPS properties (`exif:GPS*`).
    StripGps,
    /// Remove the serial numbers and owner names.
    StripSerials,
}

/// How a property is shaped, for writing one the packet does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One text value.
    Text,
    /// An unordered list.
    Bag,
    /// An ordered list.
    Seq,
    /// Text in languages, of which silverfish writes the default.
    LangAlt,
}

/// The shape of a property in the namespace `uri` that a packet does not
/// have yet: the standard ones that are lists or languages, else text.
fn new_shape(uri: &str, local: &str) -> Shape {
    const DC: &str = "http://purl.org/dc/elements/1.1/";
    match (uri, local) {
        (DC, "title" | "description" | "rights") => Shape::LangAlt,
        (DC, "creator" | "date") => Shape::Seq,
        (DC, "subject" | "contributor" | "publisher" | "type" | "language") => Shape::Bag,
        ("http://ns.adobe.com/photoshop/1.0/", "SupplementalCategories") => Shape::Bag,
        ("http://ns.adobe.com/xap/1.0/", "Identifier") => Shape::Bag,
        ("http://ns.adobe.com/xap/1.0/rights/", "Owner") => Shape::Bag,
        ("http://ns.adobe.com/lightroom/1.0/", "hierarchicalSubject") => Shape::Bag,
        ("http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/", "SubjectCode" | "Scene") => Shape::Bag,
        _ => Shape::Text,
    }
}

/// The shape a property at `path` in `section` has, or would have: what
/// the file stores (`type_name` of its entry), else the standard one.
pub fn shape(section: &str, path: &str, stored: Option<&str>) -> Shape {
    match stored {
        Some("Bag") => Shape::Bag,
        Some("Seq") => Shape::Seq,
        Some("Lang Alt") => Shape::LangAlt,
        Some(_) => Shape::Text,
        None => match group_namespace(section) {
            Some((uri, _)) if !path.contains(['/', '[']) => new_shape(uri, path),
            _ => Shape::Text,
        },
    }
}

/// The URI and prefix to write for an ExifTool group (`XMP-dc`).
fn group_namespace(section: &str) -> Option<(&'static str, &'static str)> {
    let group = section.strip_prefix("XMP-")?;
    PREFIXES
        .iter()
        .find(|(_, g, _)| g.eq_ignore_ascii_case(group))
        .map(|&(uri, _, prefix)| (uri, prefix))
}

/// The namespace a group names: one silverfish knows, or one the packet
/// uses under that prefix.
fn namespace_for(section: &str, roots: &[Node]) -> Option<(String, String)> {
    if let Some((uri, prefix)) = group_namespace(section) {
        return Some((uri.into(), prefix.into()));
    }
    let mut stack: Vec<&Node> = roots.iter().collect();
    while let Some(n) = stack.pop() {
        if !n.ns.is_empty() && section_name(&n.ns, &n.prefix) == section {
            return Some((n.ns.clone(), n.prefix.clone()));
        }
        for a in &n.attrs {
            if !a.ns.is_empty() && section_name(&a.ns, &a.prefix) == section {
                return Some((a.ns.clone(), a.prefix.clone()));
            }
        }
        stack.extend(&n.children);
    }
    None
}

/// A new, empty packet, with the padding Adobe's writers leave so later
/// edits fit in place.
fn template() -> Vec<u8> {
    let mut out = String::from(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"/>\n </rdf:RDF>\n</x:xmpmeta>\n",
    );
    for _ in 0..20 {
        out.push_str(&" ".repeat(99));
        out.push('\n');
    }
    out.push_str("<?xpacket end=\"w\"?>");
    out.into_bytes()
}

/// `packet` (a new one when `None`) with `changes` applied, in order.
pub(crate) fn rewrite(packet: Option<&[u8]>, changes: &[Change]) -> Result<Vec<u8>, String> {
    // `end="r"` asks that the packet not be edited in place, where it lies
    // in a file; silverfish writes its segment or chunk anew, which the
    // XMP specification allows.
    let mut bytes = packet.map_or_else(template, <[u8]>::to_vec);
    let length = bytes.len();
    for change in changes {
        bytes = apply(&bytes, change)?;
    }
    if packet.is_some() {
        fit_padding(&mut bytes, length);
    }
    Ok(bytes)
}

/// The rdf:RDF element, and its prefix's declarations in scope there.
fn rdf_of(roots: &[Node]) -> Option<(&Node, Vec<(String, String)>)> {
    fn walk<'a>(n: &'a Node, scope: &mut Vec<(String, String)>) -> Option<&'a Node> {
        let mark = scope.len();
        scope.extend(n.decls.iter().cloned());
        if n.is(RDF, "RDF") {
            return Some(n);
        }
        for c in &n.children {
            if let Some(found) = walk(c, scope) {
                return Some(found);
            }
        }
        scope.truncate(mark);
        None
    }
    let mut scope = Vec::new();
    for r in roots {
        if let Some(found) = walk(r, &mut scope) {
            return Some((found, scope));
        }
    }
    None
}

/// Where a top-level property is: an attribute or an element of an
/// rdf:Description.
enum Found<'a> {
    Attr(&'a Attr),
    Elem(&'a Node),
}

fn find<'a>(descriptions: &[&'a Node], uri: &str, local: &str) -> Option<Found<'a>> {
    for d in descriptions {
        if let Some(a) = d.attrs.iter().find(|a| a.ns == uri && a.local == local) {
            return Some(Found::Attr(a));
        }
        if let Some(e) = d.children.iter().find(|c| c.is(uri, local)) {
            return Some(Found::Elem(e));
        }
    }
    None
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The whitespace before `at` on its line: an element's indent.
fn indent_at(bytes: &[u8], at: usize) -> String {
    let line = bytes[..at]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let ws: Vec<u8> = bytes[line..at]
        .iter()
        .take_while(|b| **b == b' ' || **b == b'\t')
        .copied()
        .collect();
    String::from_utf8(ws).unwrap_or_default()
}

/// Back from `at` over whitespace: where a removal starts.
fn back_over_space(bytes: &[u8], at: usize) -> usize {
    let mut i = at;
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

/// An element's qualified name as the packet writes it.
fn qname(bytes: &[u8], node: &Node) -> String {
    let tag = &bytes[node.span.0 + 1..node.span.1];
    let end = tag
        .iter()
        .position(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>')
        .unwrap_or(tag.len());
    String::from_utf8_lossy(&tag[..end]).into_owned()
}

/// Edits that set `node`, a simple element, to `text`.
fn set_element(bytes: &[u8], node: &Node, text: &str) -> (usize, usize, String) {
    match node.content {
        Some((s, e)) => (s, e, escape(text)),
        None => {
            let q = qname(bytes, node);
            // `<a b="c"/>` becomes `<a b="c">text</a>`.
            let tag = &bytes[node.span.0..node.span.1];
            let open = String::from_utf8_lossy(&tag[..tag.len() - 2])
                .trim_end()
                .to_string();
            (
                node.span.0,
                node.span.1,
                format!("{open}>{}</{q}>", escape(text)),
            )
        }
    }
}

/// An array's content (`kind` is `Bag`, `Seq` or `Alt`, of languages with
/// `lang`), indented under `indent`.
fn array_body(rdf: &str, kind: &str, lang: bool, items: &[String], indent: &str) -> String {
    let mut out = format!("\n{indent} <{rdf}:{kind}>");
    for item in items {
        let attr = if lang { " xml:lang=\"x-default\"" } else { "" };
        out.push_str(&format!(
            "\n{indent}  <{rdf}:li{attr}>{}</{rdf}:li>",
            escape(item)
        ));
    }
    out.push_str(&format!("\n{indent} </{rdf}:{kind}>\n{indent}"));
    out
}

fn apply(bytes: &[u8], change: &Change) -> Result<Vec<u8>, String> {
    let roots = parse_xml(bytes)?;
    let (rdf, scope) = rdf_of(&roots).ok_or("the packet has no rdf:RDF")?;
    let descriptions: Vec<&Node> = rdf
        .children
        .iter()
        .filter(|c| c.is(RDF, "Description"))
        .collect();
    let first = *descriptions
        .first()
        .ok_or("the packet has no rdf:Description")?;
    let r = if rdf.prefix.is_empty() {
        "rdf".to_string()
    } else {
        rdf.prefix.clone()
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let removal = |found: &Found| match found {
        Found::Attr(a) => (back_over_space(bytes, a.span.0), a.span.1, String::new()),
        Found::Elem(e) => (back_over_space(bytes, e.span.0), e.span.1, String::new()),
    };
    match change {
        Change::Set {
            section,
            path,
            items,
        } => {
            let (uri, prefix) = namespace_for(section, &roots)
                .ok_or_else(|| format!("{section} is not a namespace silverfish knows"))?;
            let (head, field) = match path.split_once('/') {
                Some((h, f)) => (h, Some(f)),
                None => (path.as_str(), None),
            };
            if path.contains(['[', '-']) || field.is_some_and(|f| f.contains('/')) {
                return Err(format!(
                    "{section}:{path}: silverfish sets whole properties and the fields of a structure, not items of an array"
                ));
            }
            let one = || -> Result<&String, String> {
                match &items[..] {
                    [one] => Ok(one),
                    _ => Err(format!("{section}:{path} takes one value")),
                }
            };
            match (find(&descriptions, &uri, head), field) {
                (None, Some(_)) => {
                    return Err(format!(
                        "{section}:{path}: the file has no {head} to set it in"
                    ))
                }
                (None, None) => {
                    // A new property, in the Description that already holds
                    // this namespace, else the first.
                    let d = descriptions
                        .iter()
                        .find(|d| {
                            d.attrs.iter().any(|a| a.ns == uri)
                                || d.children.iter().any(|c| c.ns == uri)
                        })
                        .copied()
                        .unwrap_or(first);
                    let declared = scope
                        .iter()
                        .chain(&d.decls)
                        .rev()
                        .find(|(p, _)| *p == prefix)
                        .is_some_and(|(_, u)| *u == uri);
                    let decl = if declared {
                        String::new()
                    } else {
                        format!(" xmlns:{prefix}=\"{}\"", escape(&uri))
                    };
                    let indent = match d.children.first() {
                        Some(c) => indent_at(bytes, c.span.0),
                        None => format!("{} ", indent_at(bytes, d.span.0)),
                    };
                    let body = match new_shape(&uri, head) {
                        Shape::Text => escape(one()?),
                        Shape::Bag => array_body(&r, "Bag", false, items, &indent),
                        Shape::Seq => array_body(&r, "Seq", false, items, &indent),
                        Shape::LangAlt => {
                            array_body(&r, "Alt", true, std::slice::from_ref(one()?), &indent)
                        }
                    };
                    let element = format!("<{prefix}:{head}{decl}>{body}</{prefix}:{head}>");
                    match d.content {
                        Some((s, e)) => {
                            let at = back_over_space(bytes, e).max(s);
                            edits.push((at, at, format!("\n{indent}{element}")));
                        }
                        None => {
                            let tag = &bytes[d.span.0..d.span.1];
                            let open = String::from_utf8_lossy(&tag[..tag.len() - 2])
                                .trim_end()
                                .to_string();
                            let dindent = indent_at(bytes, d.span.0);
                            edits.push((
                                d.span.0,
                                d.span.1,
                                format!("{open}>\n{indent}{element}\n{dindent}</{r}:Description>"),
                            ));
                        }
                    }
                }
                (Some(Found::Attr(a)), None) => {
                    edits.push((a.value_span.0, a.value_span.1, escape(one()?)));
                }
                (Some(Found::Attr(_)), Some(_)) => {
                    return Err(format!("{section}:{head} is text, not a structure"))
                }
                (Some(Found::Elem(e)), Some(field)) => {
                    let holder = e
                        .children
                        .iter()
                        .find(|c| c.is(RDF, "Description"))
                        .unwrap_or(e);
                    if let Some(a) = holder.property_attrs().find(|a| a.local == field) {
                        edits.push((a.value_span.0, a.value_span.1, escape(one()?)));
                    } else if let Some(c) = holder
                        .children
                        .iter()
                        .find(|c| c.ns != RDF && c.local == field && c.children.is_empty())
                    {
                        edits.push(set_element(bytes, c, one()?));
                    } else {
                        return Err(format!(
                            "{section}:{path}: {head} has no text field {field}; silverfish sets the fields a structure has"
                        ));
                    }
                }
                (Some(Found::Elem(e)), None) => {
                    if let Some(a) = e
                        .attrs
                        .iter()
                        .find(|a| a.ns == RDF && a.local == "resource")
                    {
                        edits.push((a.value_span.0, a.value_span.1, escape(one()?)));
                    } else if let Some(array) = e.children.first().filter(|c| {
                        c.ns == RDF && matches!(c.local.as_str(), "Seq" | "Bag" | "Alt")
                    }) {
                        let lis: Vec<&Node> =
                            array.children.iter().filter(|c| c.is(RDF, "li")).collect();
                        let lang = array.local == "Alt"
                            && !lis.is_empty()
                            && lis.iter().all(|l| l.attr(XML, "lang").is_some());
                        if lang {
                            let li = lis
                                .iter()
                                .find(|l| {
                                    l.attr(XML, "lang")
                                        .is_some_and(|x| x.eq_ignore_ascii_case("x-default"))
                                })
                                .or(lis.first())
                                .expect("not empty");
                            edits.push(set_element(bytes, li, one()?));
                        } else {
                            // The array keeps its kind and its prefix.
                            let (s, end) = e.content.expect("an element with children");
                            let arp = if array.prefix.is_empty() {
                                r.clone()
                            } else {
                                array.prefix.clone()
                            };
                            let indent = indent_at(bytes, e.span.0);
                            edits.push((
                                s,
                                end,
                                array_body(&arp, &array.local, false, items, &indent),
                            ));
                        }
                    } else if e
                        .children
                        .iter()
                        .any(|c| c.ns != RDF || c.is(RDF, "Description"))
                        || e.attr(RDF, "parseType").is_some()
                    {
                        return Err(format!(
                            "{section}:{head} is a structure; set one of its fields, as in {section}:{head}/Field"
                        ));
                    } else if e.children.is_empty() {
                        edits.push(set_element(bytes, e, one()?));
                    } else {
                        return Err(format!("{section}:{head} is not a value silverfish sets"));
                    }
                }
            }
        }
        Change::Delete { section, path } => {
            if path.contains(['/', '[']) {
                return Err(format!(
                    "{section}:{path}: silverfish removes whole properties"
                ));
            }
            let (uri, _) = namespace_for(section, &roots)
                .ok_or_else(|| format!("{section} is not a namespace silverfish knows"))?;
            let found = find(&descriptions, &uri, path)
                .ok_or_else(|| format!("{section}:{path}: the file does not have it"))?;
            edits.push(removal(&found));
        }
        Change::StripGps | Change::StripSerials => {
            for d in &descriptions {
                let doomed = |ns: &str, local: &str| match change {
                    Change::StripGps => ns == EXIF_NS && local.starts_with("GPS"),
                    _ => SERIALS.contains(&(ns, local)),
                };
                for a in d.attrs.iter().filter(|a| doomed(&a.ns, &a.local)) {
                    edits.push(removal(&Found::Attr(a)));
                }
                for c in d.children.iter().filter(|c| doomed(&c.ns, &c.local)) {
                    edits.push(removal(&Found::Elem(c)));
                }
            }
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = bytes.to_vec();
    for (s, e, text) in edits {
        out.splice(s..e, text.into_bytes());
    }
    // What was written must still be a packet silverfish reads.
    parse_xml(&out).map_err(|why| format!("the edited packet does not read: {why}"))?;
    Ok(out)
}

/// Grow or shrink the whitespace before `<?xpacket end` so the packet is
/// `length` bytes again, as far as that padding allows (one newline stays).
fn fit_padding(bytes: &mut Vec<u8>, length: usize) {
    let Some(end) = bytes.windows(14).rposition(|w| w == b"<?xpacket end=") else {
        return;
    };
    let start = back_over_space(bytes, end);
    if bytes.len() > length {
        let removable = (end - start).saturating_sub(1);
        let cut = (bytes.len() - length).min(removable);
        bytes.drain(end - cut..end);
    } else if bytes.len() < length {
        let add = length - bytes.len();
        bytes.splice(end..end, std::iter::repeat_n(b' ', add));
    }
}

/// Each top-level property of a packet as stored, by group and name: what
/// an edit must leave byte for byte unless it names it.
pub(crate) fn property_sources(packet: &[u8]) -> Vec<(String, String, Vec<u8>)> {
    let Ok(roots) = parse_xml(packet) else {
        return Vec::new();
    };
    let Some((rdf, _)) = rdf_of(&roots) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for d in rdf.children.iter().filter(|c| c.is(RDF, "Description")) {
        for a in d.property_attrs() {
            out.push((
                section_name(&a.ns, &a.prefix),
                a.local.clone(),
                packet[a.span.0..a.span.1].to_vec(),
            ));
        }
        for c in &d.children {
            out.push((
                section_name(&c.ns, &c.prefix),
                c.local.clone(),
                packet[c.span.0..c.span.1].to_vec(),
            ));
        }
    }
    out
}

/// What `strip gps` or `strip serials` would remove from a packet's
/// properties, by group and name.
pub(crate) fn stripped_by(packet: &[u8], gps: bool) -> Vec<(String, String)> {
    let Ok(roots) = parse_xml(packet) else {
        return Vec::new();
    };
    let Some((rdf, _)) = rdf_of(&roots) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for d in rdf.children.iter().filter(|c| c.is(RDF, "Description")) {
        let names = d
            .property_attrs()
            .map(|a| (&a.ns, &a.prefix, &a.local))
            .chain(d.children.iter().map(|c| (&c.ns, &c.prefix, &c.local)));
        for (ns, prefix, local) in names {
            let hit = if gps {
                ns == EXIF_NS && local.starts_with("GPS")
            } else {
                SERIALS.contains(&(ns.as_str(), local.as_str()))
            };
            if hit {
                out.push((section_name(ns, prefix), local.clone()));
            }
        }
    }
    out
}

/// A value for the XMP property at `path` in `section` from text: a list
/// (comma-separated) for an array, else one value. Dates are ISO 8601, and
/// EXIF's `YYYY:MM:DD HH:MM:SS` is taken and written as ISO 8601.
pub fn parse_value(
    section: &str,
    path: &str,
    text: &str,
    stored: Option<&str>,
) -> Result<Vec<String>, String> {
    let label = format!("{section}:{path}");
    if text.chars().any(char::is_control) {
        return Err(format!("{label}: text cannot hold control characters"));
    }
    let items: Vec<String> = match shape(section, path, stored) {
        Shape::Bag | Shape::Seq => text
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => vec![text.to_string()],
    };
    if items.is_empty() {
        return Err(format!("{label}: needs a value"));
    }
    let leaf = path.rsplit('/').next().unwrap_or(path);
    let is_date = leaf.contains("Date") || leaf == "date" || leaf == "when";
    items
        .into_iter()
        .map(|item| {
            if is_date {
                iso_date(&item).ok_or_else(|| {
                    format!("{label}: write a date as YYYY-MM-DDThh:mm:ss (an offset such as +01:00 may follow), or as YYYY:MM:DD HH:MM:SS")
                })
            } else if section == "XMP-xmp" && path == "Rating" {
                match item.parse::<i32>() {
                    Ok(n) if (-1..=5).contains(&n) => Ok(item),
                    _ => Err(format!("{label}: a rating is a whole number from -1 to 5")),
                }
            } else {
                Ok(item)
            }
        })
        .collect()
}

/// An XMP date (ISO 8601, `YYYY` to `YYYY-MM-DDThh:mm:ss.sTZD`), checked;
/// EXIF's form becomes ISO 8601.
fn iso_date(text: &str) -> Option<String> {
    let b = text.as_bytes();
    // EXIF's form.
    if b.len() == 19 && b[4] == b':' && b[7] == b':' && b[10] == b' ' {
        let iso = format!(
            "{}-{}-{}T{}",
            &text[..4],
            &text[5..7],
            &text[8..10],
            &text[11..]
        );
        return iso_date(&iso);
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let s = text.get(r)?;
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    digits(0..4)?;
    if b.len() == 4 {
        return Some(text.into());
    }
    (b[4] == b'-' && (1..=12).contains(&digits(5..7)?)).then_some(())?;
    if b.len() == 7 {
        return Some(text.into());
    }
    (b[7] == b'-' && (1..=31).contains(&digits(8..10)?)).then_some(())?;
    if b.len() == 10 {
        return Some(text.into());
    }
    (b[10] == b'T' && digits(11..13)? < 24 && b.get(13) == Some(&b':') && digits(14..16)? < 60)
        .then_some(())?;
    let mut rest = &text[16..];
    if let Some(sec) = rest.strip_prefix(':') {
        let n = sec.bytes().take_while(u8::is_ascii_digit).count();
        (n == 2 && sec[..2].parse::<u32>().ok()? < 60).then_some(())?;
        rest = &sec[2..];
        if let Some(frac) = rest.strip_prefix('.') {
            let n = frac.bytes().take_while(u8::is_ascii_digit).count();
            (n > 0).then_some(())?;
            rest = &frac[n..];
        }
    }
    let zone_ok = rest.is_empty()
        || rest == "Z"
        || (rest.len() == 6
            && matches!(rest.as_bytes()[0], b'+' | b'-')
            && rest.as_bytes()[3] == b':'
            && rest[1..3].parse::<u32>().is_ok_and(|h| h < 24)
            && rest[4..6].parse::<u32>().is_ok_and(|m| m < 60));
    zone_ok.then(|| text.into())
}
