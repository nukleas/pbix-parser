//! Integration tests for `ms-abf` against real ABF files from the test corpus.

use std::fs::File;
use std::path::Path;

use ms_abf::AbfArchive;

#[test]
fn opens_adventure_works_abf_and_extracts_metadata_sqlitedb() {
    let path =
        Path::new("../../fixtures/corpus/pbixray/data/Adventure Works Internet Sales Database.abf");
    if !path.exists() {
        return;
    }
    let file = File::open(path).expect("open .abf");
    let mut abf = AbfArchive::open(file).expect("parse ABF archive");
    assert!(!abf.entries().is_empty(), "expected virtual files in ABF");

    let sqlite_bytes = abf
        .read_file("metadata.sqlitedb")
        .expect("extract metadata.sqlitedb");
    assert!(
        sqlite_bytes.starts_with(b"SQLite format 3\0"),
        "extracted metadata.sqlitedb must be a valid SQLite 3 database"
    );
}
