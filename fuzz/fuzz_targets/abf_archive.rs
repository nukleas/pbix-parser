#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use ms_abf::AbfArchive;
use ms_abf::xpress8::decompress_chunked;

fuzz_target!(|data: &[u8]| {
    let _ = decompress_chunked(data, None);
    if let Ok(mut abf) = AbfArchive::open(Cursor::new(data)) {
        let entries: Vec<_> = abf.entries().iter().take(4).cloned().collect();
        for entry in entries {
            let _ = abf.read_entry(&entry);
        }
    }
});
