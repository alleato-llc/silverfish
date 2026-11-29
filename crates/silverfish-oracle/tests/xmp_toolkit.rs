//! Adobe's XMP Toolkit as the oracle for silverfish's XMP: what silverfish
//! reads, the toolkit reads (both ways), and what silverfish writes, the
//! toolkit reads as asked, with every other property as it was.
//!
//! The toolkit opens each file itself (XMPFiles, with its own handlers for
//! JPEG, PNG, WebP and TIFF, Extended XMP included), so this checks where
//! silverfish finds the packet as well as how it reads it. Run it with
//! `cargo test` in this directory; it needs a C++ toolchain, which is why it
//! is outside the workspace.

use std::collections::BTreeMap;
use std::path::Path;

use silverfish_core::edit::{parse_assignment, parse_removal};
use silverfish_core::{edit, read, xmp, IfdKind, MetadataDoc, Op, Preset, Value};
use silverfish_fixtures::corpus::CorpusLoader;
use silverfish_fixtures::xmp::{jpeg_with_extended_xmp, with_xmp, PACKET};
use silverfish_fixtures::Kind;
use xmp_toolkit::{IterOptions, OpenFileOptions, XmpFile};

/// XMP values by (group, path): one, or an array's items.
type Values = BTreeMap<(String, String), Vec<String>>;
/// An array's items as the toolkit lists them: index, value, language.
type Items = Vec<(usize, String, Option<String>)>;

/// Every value the toolkit reads in the file at `path`, as silverfish names
/// it: (group, path) to the values, a list for an array.
fn toolkit(path: &Path) -> Values {
    // Only the XMP: XMPFiles otherwise reconciles the EXIF and IPTC into
    // what it returns, which is not in the packet.
    let mut file = XmpFile::new().unwrap();
    if file
        .open_file(
            path,
            OpenFileOptions::default()
                .for_read()
                .only_xmp()
                .use_packet_scanning(),
        )
        .is_err()
    {
        return BTreeMap::new();
    }
    let Some(meta) = file.xmp() else {
        return BTreeMap::new();
    };
    // XPath steps without their prefixes: `xmpMM:History[1]/stEvt:action`
    // is `History[1]/action`.
    let ours = |name: &str| -> String {
        name.split('/')
            .map(|step| step.split_once(':').map_or(step, |(_, l)| l))
            .collect::<Vec<_>>()
            .join("/")
    };
    let mut simple: Values = BTreeMap::new();
    // Arrays: (group, path) to (index, value, language).
    let mut arrays: BTreeMap<(String, String), Items> = BTreeMap::new();
    let mut langs: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut structs: Vec<(String, String)> = Vec::new();
    for p in meta.iter(IterOptions::default()) {
        if p.name.is_empty() {
            continue;
        }
        let prefix = p.name.split(':').next().unwrap_or("");
        let group = xmp::group(&p.schema_ns, prefix);
        if let Some((item, qualifier)) = p.name.rsplit_once("/?") {
            if qualifier == "xml:lang" {
                langs.insert((group, ours(item)), p.value.value.clone());
            }
            continue;
        }
        let path = ours(&p.name);
        if p.value.is_array() {
            arrays.entry((group, path)).or_default();
            continue;
        }
        if p.value.is_struct() {
            // An array of structures: its fields are read on their own.
            if let Some((array, _)) = path.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
                structs.push((group, array.to_string()));
            }
            continue;
        }
        match path.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
            Some((array, index)) => arrays
                .entry((group.clone(), array.to_string()))
                .or_default()
                .push((index.parse().unwrap(), p.value.value.clone(), None)),
            None => {
                simple.insert((group, path), vec![p.value.value.clone()]);
            }
        }
    }
    for ((group, path), mut items) in arrays {
        if items.is_empty() && structs.contains(&(group.clone(), path.clone())) {
            continue;
        }
        items.sort_by_key(|i| i.0);
        for item in &mut items {
            item.2 = langs
                .get(&(group.clone(), format!("{path}[{}]", item.0)))
                .cloned();
        }
        if !items.is_empty() && items.iter().all(|i| i.2.is_some()) {
            // A language alternative: the default, then each other language.
            let default = items
                .iter()
                .find(|i| {
                    i.2.as_deref()
                        .is_some_and(|l| l.eq_ignore_ascii_case("x-default"))
                })
                .unwrap_or(&items[0]);
            simple.insert((group.clone(), path.clone()), vec![default.1.clone()]);
            for i in &items {
                let lang = i.2.as_deref().unwrap();
                if !lang.eq_ignore_ascii_case("x-default") {
                    simple.insert((group.clone(), format!("{path}-{lang}")), vec![i.1.clone()]);
                }
            }
        } else {
            simple.insert((group, path), items.into_iter().map(|i| i.1).collect());
        }
    }
    simple
}

/// Every XMP value silverfish reads, named the same way. The toolkit's
/// name and `rdf:about` are packet details, not properties.
fn silverfish(doc: &MetadataDoc) -> Values {
    doc.sections
        .iter()
        .filter(|s| s.ifd == IfdKind::Xmp && s.name != "XMP-x" && s.name != "XMP-rdf")
        .flat_map(|s| {
            s.entries.iter().map(move |e| {
                let Value::Ascii(items) = &e.value else {
                    unreachable!("XMP is text")
                };
                ((s.name.clone(), e.name.clone()), items.clone())
            })
        })
        // The toolkit drops this once it has merged the extension it names.
        .filter(|((s, n), _)| !(s == "XMP-xmpNote" && n == "HasExtendedXMP"))
        .collect()
}

/// Both readings with what the toolkit does differently from the packet
/// set aside, each for a reason checked here:
///
/// - It drops empty items (`<rdf:li/>`), which silverfish and ExifTool show
///   as empty text, as stored.
/// - It gives every language of an alternative the `x-default` text (its
///   own serialization of `<rdf:li xml:lang="fr">Soir</rdf:li>` says
///   `Evening`, the default): only the default is compared, and ExifTool's
///   comparison checks the other languages.
/// - It invents `xmpMM:InstanceID` from an old-style `rdf:about="uuid:…"`.
fn comparable(mut theirs: Values, mut ours: Values, about: Option<&str>) -> (Values, Values) {
    for map in [&mut theirs, &mut ours] {
        for items in map.values_mut() {
            items.retain(|i| !i.is_empty());
        }
        map.retain(|_, items| !items.is_empty());
    }
    let defaults: Vec<(String, String)> = ours.keys().chain(theirs.keys()).cloned().collect();
    let other_language = |(s, n): &(String, String)| {
        n.rsplit_once('-').is_some_and(|(base, _)| {
            !base.contains(['/', '[']) && defaults.contains(&(s.clone(), base.to_string()))
        })
    };
    theirs.retain(|k, _| !other_language(k));
    ours.retain(|k, _| !other_language(k));
    let instance = ("XMP-xmpMM".to_string(), "InstanceID".to_string());
    if !ours.contains_key(&instance)
        && about.is_some_and(|a| theirs.get(&instance) == Some(&vec![a.to_string()]))
    {
        theirs.remove(&instance);
    }
    (theirs, ours)
}

fn disagreements(name: &str, path: &Path) -> (Vec<String>, usize) {
    let doc = read(&std::fs::read(path).unwrap()).unwrap();
    let about = doc.entry("XMP-rdf", "About").map(|e| e.display.clone());
    let (theirs, ours) = comparable(toolkit(path), silverfish(&doc), about.as_deref());
    let mut found = Vec::new();
    for (key, value) in &theirs {
        match ours.get(key) {
            None => found.push(format!(
                "{name}: {}:{} = {value:?}: silverfish lacks it",
                key.0, key.1
            )),
            Some(v) if v != value => found.push(format!(
                "{name}: {}:{}: the toolkit reads {value:?}, silverfish {v:?}",
                key.0, key.1
            )),
            Some(_) => {}
        }
    }
    for key in ours.keys() {
        if !theirs.contains_key(key) {
            found.push(format!("{name}: {}:{}: the toolkit lacks it", key.0, key.1));
        }
    }
    (found, theirs.len())
}

/// The fixtures, and the corpus files that have XMP, as files on disk.
fn files(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let mut out: Vec<(String, Vec<u8>)> = vec![
        ("fixture.jpg".into(), with_xmp(Kind::Jpeg, PACKET, false)),
        ("fixture.png".into(), with_xmp(Kind::Png, PACKET, false)),
        ("fixture-z.png".into(), with_xmp(Kind::Png, PACKET, true)),
        ("fixture.webp".into(), with_xmp(Kind::WebP, PACKET, false)),
        ("fixture.tiff".into(), with_xmp(Kind::Tiff, PACKET, false)),
        ("extended.jpg".into(), jpeg_with_extended_xmp(50, false)),
    ];
    if let Some(corpus) = CorpusLoader::from_env() {
        let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
        for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
            let bytes = corpus.load(entry).unwrap();
            if read(&bytes)
                .unwrap()
                .sections
                .iter()
                .any(|s| s.ifd == IfdKind::Xmp)
            {
                out.push((entry.key.replace('/', "-"), bytes));
            }
        }
    }
    out.into_iter()
        .map(|(name, bytes)| {
            let path = dir.join(&name);
            std::fs::write(&path, bytes).unwrap();
            (name, path)
        })
        .collect()
}

#[test]
fn the_toolkit_and_silverfish_read_the_same_xmp() {
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    let mut compared = 0;
    for (name, path) in files(dir.path()) {
        let (mismatches, n) = disagreements(&name, &path);
        // The toolkit finds a packet by its `<?xpacket` wrapper: not one
        // that is compressed (the XMP specification has PNG's plain, and
        // silverfish writes it back plain; see the edit test), and not
        // Extended XMP, whose main packet here has no wrapper. ExifTool's
        // comparison covers both (`silverfish-core/tests/oracle_xmp.rs`).
        let extended = read(&std::fs::read(&path).unwrap())
            .unwrap()
            .container
            .iter()
            .any(|i| i.holds.as_deref() == Some("Extended XMP"));
        if name == "fixture-z.png" || name == "extended.jpg" {
            assert_eq!(n, 0, "{name}: the toolkit now reads it; compare it");
            continue;
        }
        // A scan finds the main packet, not its extension.
        if extended {
            continue;
        }
        assert!(n > 0, "{name}: the toolkit read nothing");
        compared += n;
        found.extend(mismatches);
    }
    eprintln!("{compared} XMP values compared with the toolkit");
    assert!(
        found.is_empty(),
        "{} disagreements:\n{}",
        found.len(),
        found.join("\n")
    );
}

#[test]
fn the_toolkit_reads_every_silverfish_xmp_edit_as_asked() {
    use silverfish_fixtures::with_exif;
    let dir = tempfile::tempdir().unwrap();
    let mut targets = files(dir.path());
    // Files with no XMP, which gain a packet.
    for (name, kind) in [
        ("plain.jpg", Kind::Jpeg),
        ("plain.png", Kind::Png),
        ("plain.webp", Kind::WebP),
        ("plain.tiff", Kind::Tiff),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, with_exif(kind, silverfish_fixtures::Order::Little)).unwrap();
        targets.push((name.to_string(), path));
    }
    let mut found = Vec::new();
    let mut edited = 0;
    for (name, path) in targets {
        let bytes = std::fs::read(&path).unwrap();
        let doc = read(&bytes).unwrap();
        // Extended XMP: a scan does not see the extension, so the toolkit's
        // before and after are not comparable here (ExifTool checks it).
        if doc
            .container
            .iter()
            .any(|i| i.holds.as_deref() == Some("Extended XMP"))
        {
            continue;
        }
        let set = [
            "XMP-dc:title=Evening on the lake",
            "XMP-dc:subject=lake, boats, dusk",
            "XMP-xmp:Rating=4",
            "XMP-photoshop:City=Zürich & <Basel>",
            "XMP-xmp:CreateDate=2020:02:20 20:20:20",
        ];
        let mut ops: Vec<Op> = set
            .iter()
            .map(|a| parse_assignment(&doc, a).unwrap())
            .collect();
        let has = |section: &str, path: &str| doc.entry(section, path).is_some();
        if has("XMP-iptcCore", "CreatorContactInfo/CiAdrCity") {
            ops.push(
                parse_assignment(&doc, "XMP-iptcCore:CreatorContactInfo/CiAdrCity=Bern").unwrap(),
            );
        }
        if has("XMP-dc", "format") {
            ops.push(parse_removal(&doc, "XMP-dc:format").unwrap());
        }
        ops.push(Op::Strip(Preset::Gps));
        let out = match edit(&bytes, &ops) {
            Ok(out) => out,
            Err(e) => {
                found.push(format!("{name}: silverfish refused: {e}"));
                continue;
            }
        };
        let after_path = dir.path().join(format!("edited-{name}"));
        std::fs::write(&after_path, &out.bytes).unwrap();

        let after_doc = read(&out.bytes).unwrap();
        let about = after_doc
            .entry("XMP-rdf", "About")
            .map(|e| e.display.clone());
        // What the toolkit read before (nothing for a compressed packet,
        // whose values silverfish read instead) and after.
        let before_view = if name == "fixture-z.png" {
            silverfish(&doc)
        } else {
            toolkit(&path)
        };
        let (mut expected, _) = comparable(before_view, BTreeMap::new(), about.as_deref());
        let (got, _) = comparable(toolkit(&after_path), BTreeMap::new(), about.as_deref());
        let key = |s: &str, n: &str| (s.to_string(), n.to_string());
        expected.retain(|(s, n), _| !(s == "XMP-exif" && n.starts_with("GPS")));
        expected.remove(&key("XMP-dc", "format"));
        for (s, n, v) in [
            ("XMP-dc", "title", vec!["Evening on the lake"]),
            ("XMP-dc", "subject", vec!["lake", "boats", "dusk"]),
            ("XMP-xmp", "Rating", vec!["4"]),
            ("XMP-photoshop", "City", vec!["Zürich & <Basel>"]),
            ("XMP-xmp", "CreateDate", vec!["2020-02-20T20:20:20"]),
        ] {
            expected.insert(key(s, n), v.into_iter().map(String::from).collect());
        }
        if has("XMP-iptcCore", "CreatorContactInfo/CiAdrCity") {
            expected.insert(
                key("XMP-iptcCore", "CreatorContactInfo/CiAdrCity"),
                vec!["Bern".into()],
            );
        }
        for (k, v) in &expected {
            match got.get(k) {
                Some(g) if g == v => {}
                other => found.push(format!(
                    "{name}: {}:{}: wanted {v:?}, the toolkit reads {other:?}",
                    k.0, k.1
                )),
            }
        }
        for k in got.keys() {
            if !expected.contains_key(k) {
                found.push(format!("{name}: {}:{} appeared", k.0, k.1));
            }
        }
        edited += 1;
    }
    eprintln!("{edited} files edited and read back by the toolkit");
    assert!(edited >= 15, "only {edited} files edited");
    assert!(
        found.is_empty(),
        "{} disagreements:\n{}",
        found.len(),
        found.join("\n")
    );
}
