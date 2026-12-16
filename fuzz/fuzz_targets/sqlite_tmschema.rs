#![no_main]

use libfuzzer_sys::fuzz_target;
use pbix_model::{DataMashup, extract_from_sqlitedb, parse_bim_bytes};

fuzz_target!(|data: &[u8]| {
    let _ = extract_from_sqlitedb(data);
    let _ = DataMashup::parse(data);
    let _ = parse_bim_bytes(data);
});
