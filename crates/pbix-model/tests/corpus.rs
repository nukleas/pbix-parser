//! Integration tests verifying pure-Rust SQLite + TMSCHEMA extraction against corpus databases.

use std::path::Path;

use pbix_model::extract_from_sqlitedb;

#[test]
fn extracts_tmschema_from_corpus_sqlitedbs() {
    let paths = [
        "../../fixtures/corpus/pbixray/data/output/metadata.sqlitedb",
        "../../fixtures/corpus/pbixray/data/output/blog.sqlitedb",
        "../../fixtures/corpus/pbixray/data/output/sales.sqlitedb",
        "../../fixtures/corpus/pbixray/data/output/work.sqlitedb",
    ];
    for p in paths {
        let path = Path::new(p);
        if !path.exists() {
            continue;
        }
        let bytes = std::fs::read(path).expect("read sqlitedb");
        let extracted = extract_from_sqlitedb(&bytes).expect("extract TMSCHEMA");
        assert!(!extracted.model.tables.is_empty(), "expected tables in {p}");
        assert!(
            !extracted.storage_bindings.is_empty(),
            "expected storage bindings in {p}"
        );
        println!(
            "{p}: {} tables, {} relationships, {} roles, {} storage bindings",
            extracted.model.tables.len(),
            extracted.model.relationships.len(),
            extracted.model.roles.len(),
            extracted.storage_bindings.len()
        );
    }
}
