//! CRC-32C (Castagnoli, polynomial `0x82F6_3B78`) used to verify XPress9 block headers.
//!
//! Algorithm matches Microsoft's MIT-licensed Extensible Storage Engine (`Xpress9Misc.c`).

const CRC32C_POLY: u32 = 0x82F6_3B78;

/// Computes CRC-32C over `data` with initial seed `init`.
#[must_use]
pub fn crc32c(data: &[u8], init: u32) -> u32 {
    let mut crc = !init;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (CRC32C_POLY & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32c_known_vector() {
        // Standard RFC 3720 / Castagnoli check value for "123456789".
        assert_eq!(crc32c(b"123456789", 0), 0xE306_9283);
    }
}
