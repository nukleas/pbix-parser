//! Integration tests for `vertipaq` dictionary decoding against corpus files.

use std::path::Path;

use vertipaq::Dictionary;

#[test]
fn decodes_corpus_dictionary_files() {
    let paths = [
        "../../fixtures/corpus/pbixray/data/padded-dictionary-page.dictionary",
        "../../fixtures/corpus/pbixray/data/xlsx/VertiPaq_C12222B9186F44A3A59B/B95BB70B758547B488E4.2.db/Vendor_2df0e7da-f463-4f68-a14f-0beeffc54b37.0.dim/5.Vendor_2df0e7da-f463-4f68-a14f-0beeffc54b37.Vendor.dictionary",
        "../../fixtures/corpus/pbixray/data/xlsx/VertiPaq_C12222B9186F44A3A59B/B95BB70B758547B488E4.2.db/Vendor_2df0e7da-f463-4f68-a14f-0beeffc54b37.0.dim/5.Vendor_2df0e7da-f463-4f68-a14f-0beeffc54b37.Vendor ID.dictionary",
    ];
    for p in paths {
        let path = Path::new(p);
        if !path.exists() {
            continue;
        }
        let raw = std::fs::read(path).expect("read dictionary");
        let dict = Dictionary::parse(&raw).expect("parse dictionary");
        match &dict {
            Dictionary::String(s) => {
                assert!(!s.is_empty(), "expected non-empty string dictionary in {p}");
                println!(
                    "{p}: String dictionary ({} entries), sample: {:?}",
                    s.len(),
                    &s[..s.len().min(5)]
                );
            }
            Dictionary::Int64(v) => {
                assert!(!v.is_empty(), "expected non-empty int dictionary in {p}");
                println!(
                    "{p}: Int64 dictionary ({} entries), sample: {:?}",
                    v.len(),
                    &v[..v.len().min(5)]
                );
            }
            Dictionary::Float64(v) => {
                assert!(!v.is_empty(), "expected non-empty float dictionary in {p}");
                println!(
                    "{p}: Float64 dictionary ({} entries), sample: {:?}",
                    v.len(),
                    &v[..v.len().min(5)]
                );
            }
        }
    }
}
