//! Independent CRC polynomial and published AES-128 known-answer inputs.

/// Normal polynomial representation of CRC32C. The ISA exposes the reflected
/// representation. Reverse bits at the input and output of this oracle.
pub fn crc32c_expected(data: &[u8]) -> u32 {
    !crc32c_update(u32::MAX, data)
}

pub fn crc32c_update(state: u32, data: &[u8]) -> u32 {
    let mut crc = state.reverse_bits();
    for &byte in data {
        crc ^= u32::from(byte.reverse_bits()) << 24;
        for _ in 0..8 {
            crc = (crc << 1) ^ (0x1edc_6f41 & 0u32.wrapping_sub(crc >> 31));
        }
    }
    crc.reverse_bits()
}

fn parse_hex(s: &str) -> Vec<u8> {
    let (pairs, remainder) = s.as_bytes().as_chunks::<2>();
    assert!(remainder.is_empty());
    pairs
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

const AES_KEYS: [&str; 11] = [
    "000102030405060708090a0b0c0d0e0f",
    "d6aa74fdd2af72fadaa678f1d6ab76fe",
    "b692cf0b643dbdf1be9bc5006830b3fe",
    "b6ff744ed2c2c9bf6c590cbf0469bf41",
    "47f7f7bc95353e03f96c32bcfd058dfd",
    "3caaa3e8a99f9deb50f3af57adf622aa",
    "5e390f7df7a69296a7553dc10aa31f6b",
    "14f9701ae35fe28c440adf4d4ea9c026",
    "47438735a41c65b9e016baf4aebf7ad2",
    "549932d1f08557681093ed9cbe2c974e",
    "13111d7fe3944a17f307a78b4d2b30c5",
];

pub fn aes_known_answer() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let input = parse_hex("00112233445566778899aabbccddeeff00000000000000000000000000000000");
    let output = parse_hex("69c4e0d86a7b0430d8cdb78070b4c55ac6a13b37878f5b826f4f8162a1c8d879");
    let keys = AES_KEYS
        .iter()
        .flat_map(|round| parse_hex(round).repeat(2))
        .collect();
    (input, output, keys)
}
