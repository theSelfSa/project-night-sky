//! TEA, 32 rounds, on two little-endian u32 halves, with the dial's fixed key.

const DELTA: u32 = 0x9E37_79B9;

/// Key bytes `CA BA A5 CA 6D 8A 2A BC BA 9E 5A CA CA 8B B8 9B` read as four
/// little-endian words. Confirmed by the check value enc(0) = 38 90 C4 99 A3 60 AA AD.
const KEY: [u32; 4] = [0xCAA5_BACA, 0xBC2A_8A6D, 0xCA5A_9EBA, 0x9BB8_8BCA];

fn split(block: &[u8; 8]) -> (u32, u32) {
    let v0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
    let v1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    (v0, v1)
}

fn join(block: &mut [u8; 8], v0: u32, v1: u32) {
    block[..4].copy_from_slice(&v0.to_le_bytes());
    block[4..].copy_from_slice(&v1.to_le_bytes());
}

fn mix(v: u32, sum: u32, k0: u32, k1: u32) -> u32 {
    ((v << 4).wrapping_add(k0)) ^ v.wrapping_add(sum) ^ ((v >> 5).wrapping_add(k1))
}

/// Encrypts one 8-byte block in place.
pub fn encrypt_block(block: &mut [u8; 8]) {
    let (mut v0, mut v1) = split(block);
    let mut sum = 0u32;
    for _ in 0..32 {
        sum = sum.wrapping_add(DELTA);
        v0 = v0.wrapping_add(mix(v1, sum, KEY[0], KEY[1]));
        v1 = v1.wrapping_add(mix(v0, sum, KEY[2], KEY[3]));
    }
    join(block, v0, v1);
}

/// Decrypts one 8-byte block in place.
pub fn decrypt_block(block: &mut [u8; 8]) {
    let (mut v0, mut v1) = split(block);
    let mut sum = DELTA.wrapping_mul(32);
    for _ in 0..32 {
        v1 = v1.wrapping_sub(mix(v0, sum, KEY[2], KEY[3]));
        v0 = v0.wrapping_sub(mix(v1, sum, KEY[0], KEY[1]));
        sum = sum.wrapping_sub(DELTA);
    }
    join(block, v0, v1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_value_matches_the_dial() {
        let mut block = [0u8; 8];
        encrypt_block(&mut block);
        assert_eq!(block, [0x38, 0x90, 0xC4, 0x99, 0xA3, 0x60, 0xAA, 0xAD]);
    }

    #[test]
    fn decrypt_reverses_encrypt() {
        let plain = [0x06, 0x01, 0x23, 0x00, 0x01, 0x00, 0x00, 0x00];
        let mut block = plain;
        encrypt_block(&mut block);
        assert_ne!(block, plain);
        decrypt_block(&mut block);
        assert_eq!(block, plain);
    }
}
