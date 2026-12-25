//! The handshake. The host sends 5 random bytes; the dial answers with an
//! index into a fixed table and `table[index] XOR challenge[1..5]`. This proves
//! the dial is genuine; the dial does not check the host.

const TABLE: [u32; 16] = [
    0x2014_1107, 0xC138_BF6D, 0xA8AB_23C7, 0x7316_5329, 0x3062_9139, 0xD9F4_E04C, 0xEC8C_35BF,
    0x6410_1856, 0x4720_1988, 0x9821_1053, 0xF0D4_ECA9, 0x8299_1136, 0x0915_3583, 0x1614_1925,
    0xBF8A_7CED, 0x5455_7049,
];

/// The 5 random bytes sent in a handshake request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Challenge(pub [u8; 5]);

impl Challenge {
    /// True when the dial's reply proves it knows the table.
    pub fn verify(&self, index: u8, value: u32) -> bool {
        let mixed = u32::from_le_bytes([self.0[1], self.0[2], self.0[3], self.0[4]]);
        index < 16 && TABLE[index as usize] ^ mixed == value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_both_captured_handshakes() {
        let first = Challenge([0x34, 0x2C, 0x0E, 0x61, 0x4D]);
        assert!(first.verify(8, u32::from_le_bytes([0xA4, 0x17, 0x41, 0x0A])));
        let second = Challenge([0x10, 0xB8, 0x4E, 0x13, 0x37]);
        assert!(second.verify(0, u32::from_le_bytes([0xBF, 0x5F, 0x07, 0x17])));
    }

    #[test]
    fn rejects_wrong_values_and_indices() {
        let c = Challenge([0x34, 0x2C, 0x0E, 0x61, 0x4D]);
        assert!(!c.verify(8, 0));
        assert!(!c.verify(16, u32::from_le_bytes([0xA4, 0x17, 0x41, 0x0A])));
    }
}
