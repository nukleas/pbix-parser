#![no_main]

use libfuzzer_sys::fuzz_target;
use vertipaq::{
    Dictionary, IdfMeta,
    idf::{decode_segment, parse_idf_segments},
};

fuzz_target!(|data: &[u8]| {
    let _ = Dictionary::parse(data);
    let meta = IdfMeta::parse(data).ok();
    if let Ok(segs) = parse_idf_segments(data)
        && let Some(m) = meta
    {
        for (raw_seg, seg_meta) in segs.iter().zip(&m.segments) {
            let _ = decode_segment(raw_seg, seg_meta);
        }
    }
});
