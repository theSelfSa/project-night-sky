//! A picture's content key: what pins, readings and cutouts are kept under.
//! It comes from the file's bytes, not its path, so renaming or moving a
//! picture keeps its pins, and an edited picture gets a new key.
//!
//! Reading a whole 4K picture on every change would cost; the key reads the
//! file's length and its first and last 64 KiB, which is where an image
//! file's header, its tables and its last scan lie. Two different pictures
//! sharing all three is not a case worth a full read.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

/// How much of each end is read.
pub const END_BYTES: u64 = 64 * 1024;

/// The key of the bytes `len` long, starting `head` and ending `tail`.
pub fn of_parts(len: u64, head: &[u8], tail: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(len.to_le_bytes());
    h.update(head);
    h.update(tail);
    let digest = h.finalize();
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A file's key; none when it can't be read.
pub fn of_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; len.min(END_BYTES) as usize];
    f.read_exact(&mut head).ok()?;
    let mut tail = Vec::new();
    if len > END_BYTES {
        let from = len.saturating_sub(END_BYTES).max(END_BYTES);
        f.seek(SeekFrom::Start(from)).ok()?;
        f.take(END_BYTES).read_to_end(&mut tail).ok()?;
    }
    Some(of_parts(len, &head, &tail))
}

/// A Wallpaper Engine item's key: its id and the key of its preview, so a
/// renamed folder keeps it and an updated item gets a new one.
pub fn of_engine(id: &str, preview: Option<&Path>) -> String {
    match preview.and_then(of_file) {
        Some(k) => format!("we:{id}:{k}"),
        None => format!("we:{id}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nightsky-desk-key-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn bytes(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    #[test]
    fn a_renamed_or_moved_copy_keeps_its_key() {
        let d = temp("move");
        let data = bytes(300_000, 7);
        let a = d.join("sea.jpg");
        std::fs::write(&a, &data).unwrap();
        let k = of_file(&a).unwrap();
        std::fs::create_dir_all(d.join("elsewhere")).unwrap();
        let b = d.join("elsewhere").join("renamed.jpg");
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(of_file(&b).unwrap(), k);
        assert_eq!(k.len(), 16);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_changed_byte_at_either_end_or_another_length_changes_it() {
        let d = temp("edit");
        let data = bytes(300_000, 3);
        let p = d.join("p.png");
        std::fs::write(&p, &data).unwrap();
        let k = of_file(&p).unwrap();
        for at in [0usize, 10, data.len() - 1, data.len() - 5000] {
            let mut edited = data.clone();
            edited[at] ^= 0xFF;
            std::fs::write(&p, &edited).unwrap();
            assert_ne!(of_file(&p).unwrap(), k, "byte {at}");
        }
        let mut longer = data.clone();
        longer.push(0);
        std::fs::write(&p, &longer).unwrap();
        assert_ne!(of_file(&p).unwrap(), k);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn small_files_are_read_whole_and_missing_ones_have_none() {
        let d = temp("small");
        let p = d.join("tiny.png");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(of_file(&p).unwrap(), of_parts(3, b"abc", b""));
        assert!(of_file(&d.join("gone.png")).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_engine_item_is_keyed_by_its_id_and_preview() {
        let d = temp("we");
        let p = d.join("preview.jpg");
        std::fs::write(&p, bytes(1000, 1)).unwrap();
        let k = of_engine("2850239065", Some(&p));
        assert!(k.starts_with("we:2850239065:"));
        std::fs::write(&p, bytes(1000, 2)).unwrap();
        assert_ne!(of_engine("2850239065", Some(&p)), k, "an updated item");
        assert_eq!(of_engine("1", None), "we:1");
        let _ = std::fs::remove_dir_all(&d);
    }
}
