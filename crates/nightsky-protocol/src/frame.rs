//! HID report framing: report ID, two encrypted blocks, zero padding.

use crate::tea::{decrypt_block, encrypt_block};

/// Report ID of the vendor channel.
pub const REPORT_ID: u8 = 0xFB;
/// Full report length the HID driver expects (ID byte + 64 bytes).
pub const REPORT_LEN: usize = 65;
/// Plaintext bytes carried by one report.
pub const PLAIN_LEN: usize = 16;

/// Builds the 65-byte output report for a plaintext message.
pub fn encode_report(plain: &[u8; PLAIN_LEN]) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = REPORT_ID;
    for (i, chunk) in plain.chunks_exact(8).enumerate() {
        let mut block: [u8; 8] = chunk.try_into().expect("chunks_exact yields 8 bytes");
        encrypt_block(&mut block);
        report[1 + i * 8..9 + i * 8].copy_from_slice(&block);
    }
    report
}

/// Returns the plaintext of an input report, or `None` when it is not a
/// vendor-channel report.
pub fn decode_report(report: &[u8]) -> Option<[u8; PLAIN_LEN]> {
    if report.len() < 1 + PLAIN_LEN || report[0] != REPORT_ID {
        return None;
    }
    let mut plain = [0u8; PLAIN_LEN];
    for i in 0..2 {
        let mut block: [u8; 8] = report[1 + i * 8..9 + i * 8].try_into().ok()?;
        decrypt_block(&mut block);
        plain[i * 8..i * 8 + 8].copy_from_slice(&block);
    }
    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn decodes_a_captured_unlock_request() {
        // Written by Ulanzi Studio's library on 2026-11-02 (first 17 bytes of the report).
        let report = hex("fb 20 40 b9 2a e0 b6 0e 65 8b e5 df 53 93 0c 52 ad");
        let plain = decode_report(&report).unwrap();
        assert_eq!(plain[..9], hex("06 02 05 01 34 2c 0e 61 4d")[..]);
        assert!(plain[9..].iter().all(|&b| b == 0));
    }

    #[test]
    fn encodes_the_captured_heartbeat() {
        let mut plain = [0u8; PLAIN_LEN];
        plain[..5].copy_from_slice(&[0x06, 0x01, 0x23, 0x00, 0x01]);
        let report = encode_report(&plain);
        assert_eq!(report[..17], hex("fb 24 56 9e f2 28 e1 45 a1 38 90 c4 99 a3 60 aa ad")[..]);
        assert!(report[17..].iter().all(|&b| b == 0));
    }

    #[test]
    fn ignores_other_reports() {
        assert_eq!(decode_report(&[0x02, 0xE9, 0x00]), None);
        assert_eq!(decode_report(&[REPORT_ID, 1, 2]), None);
    }
}
