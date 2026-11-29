//! The corpus loader over a store, and the local store itself.

use std::collections::HashMap;
use std::io;

use silverfish_fixtures::corpus::{
    sha256_hex, BlobStore, CorpusError, CorpusLoader, LocalBlobStore, COLUMNS, CORPUS_ENV, MANIFEST,
};

/// A store in memory, written here: the loader must work over any store,
/// not only the ones this crate ships.
struct Memory(HashMap<String, Vec<u8>>);

impl BlobStore for Memory {
    fn get(&self, key: &str) -> io::Result<Vec<u8>> {
        self.0
            .get(key)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such key"))
    }
    fn location(&self) -> String {
        "memory".into()
    }
}

fn manifest(rows: &[(&str, &[u8])]) -> String {
    let mut text = format!("# a test corpus\n{}\n", COLUMNS.join("\t"));
    for (key, bytes) in rows {
        text.push_str(&format!(
            "{key}\t{}\t{}\tcanon\tCanon EOS R6\tCC0\tsomeone\thttps://example.org/{key}\n",
            sha256_hex(bytes),
            bytes.len()
        ));
    }
    text
}

fn store(files: &[(&str, &[u8])], manifest_text: &str) -> Box<Memory> {
    let mut map: HashMap<String, Vec<u8>> = files
        .iter()
        .map(|(k, b)| (k.to_string(), b.to_vec()))
        .collect();
    map.insert(MANIFEST.into(), manifest_text.as_bytes().to_vec());
    Box::new(Memory(map))
}

#[test]
fn the_loader_lists_the_manifest_and_loads_checked_files_from_any_store() {
    let files: &[(&str, &[u8])] = &[("files/a.jpg", b"first"), ("files/b.png", b"second")];
    let corpus = CorpusLoader::new(store(files, &manifest(files))).unwrap();
    assert_eq!(corpus.location(), "memory");
    let keys: Vec<&str> = corpus.entries().iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, ["files/a.jpg", "files/b.png"]);
    assert_eq!(corpus.group("canon").count(), 2);
    let first = &corpus.entries()[0];
    assert_eq!(first.license, "CC0");
    assert_eq!(corpus.load(first).unwrap(), b"first");
}

#[test]
fn a_file_that_is_not_the_one_the_manifest_describes_is_refused() {
    let listed: &[(&str, &[u8])] = &[("files/a.jpg", b"first"), ("files/b.jpg", b"other")];
    // Same size, different bytes; and a different size.
    let actual: &[(&str, &[u8])] = &[("files/a.jpg", b"FIRST"), ("files/b.jpg", b"longer!")];
    let corpus = CorpusLoader::new(store(actual, &manifest(listed))).unwrap();
    let [a, b] = corpus.entries() else { panic!() };
    match corpus.load(a) {
        Err(CorpusError::Mismatch { why, .. }) => assert!(why.contains("SHA-256"), "{why}"),
        other => panic!("{other:?}"),
    }
    match corpus.load(b) {
        Err(CorpusError::Mismatch { why, .. }) => assert!(why.contains("bytes"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_missing_file_or_manifest_names_its_key() {
    let listed: &[(&str, &[u8])] = &[("files/gone.jpg", b"x")];
    let corpus = CorpusLoader::new(store(&[], &manifest(listed))).unwrap();
    let err = corpus.load(&corpus.entries()[0]).unwrap_err();
    assert!(err.to_string().starts_with("files/gone.jpg: "), "{err}");

    let err = CorpusLoader::new(Box::new(Memory(HashMap::new())))
        .err()
        .unwrap();
    assert!(err.to_string().starts_with("manifest.tsv: "), "{err}");
}

#[test]
fn a_malformed_manifest_says_which_line() {
    for (text, needle) in [
        ("key\tsha256\n", "the header must be"),
        (
            &format!(
                "{}\nfiles/a.jpg\tnot-a-hash\t1\tg\tc\tl\ta\ts\n",
                COLUMNS.join("\t")
            )[..],
            "line 2",
        ),
        (
            &format!("{}\nfiles/a.jpg\tonly three\tcolumns\n", COLUMNS.join("\t"))[..],
            "3 columns",
        ),
    ] {
        let err = CorpusLoader::new(store(&[], text)).err().unwrap();
        assert!(err.to_string().contains(needle), "{err}");
    }
}

#[test]
fn the_local_store_reads_only_inside_its_root() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("files")).unwrap();
    std::fs::write(dir.path().join("files/a.jpg"), b"inside").unwrap();
    let local = LocalBlobStore::new(dir.path().join("files"));
    assert_eq!(local.get("a.jpg").unwrap(), b"inside");
    for key in ["../files/a.jpg", "/etc/hosts", "", "a/../../x"] {
        let err = local.get(key).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{key:?}");
    }
}

#[test]
fn the_environment_chooses_the_store() {
    // One test, since the environment is shared by every test in this file.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.jpg"), b"x").unwrap();
    std::fs::write(dir.path().join(MANIFEST), manifest(&[("a.jpg", b"x")])).unwrap();

    std::env::set_var(CORPUS_ENV, dir.path());
    let corpus = CorpusLoader::from_env().unwrap().unwrap();
    assert_eq!(corpus.entries().len(), 1);

    std::env::set_var(CORPUS_ENV, dir.path().join("nothing-here"));
    assert!(CorpusLoader::from_env().is_none(), "no corpus is a skip");

    std::env::set_var(CORPUS_ENV, "s3://bucket/corpus");
    assert!(matches!(
        CorpusLoader::from_env(),
        Some(Err(CorpusError::Unsupported(_)))
    ));
    std::env::remove_var(CORPUS_ENV);
}
