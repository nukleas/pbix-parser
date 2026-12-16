#![no_main]

use libfuzzer_sys::fuzz_target;
use xpress9::Decoder;

fuzz_target!(|data: &[u8]| {
    // Cap output to 4 MiB during fuzzing to prevent OOM on adversarial inputs.
    let decoder = Decoder::new().with_max_output_bytes(4 * 1024 * 1024);
    let _ = decoder.decompress_datamodel(data);
});
