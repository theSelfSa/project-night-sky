//! A picture's subject, for the transitions that know one (Ink bleed's ink
//! gathers in it first, Dust blows the background away before it).
//!
//! The masks come from your own cutouts (`desk::cutout`), whose reader is
//! registered here once at start-up with [`set_source`]. The reader answers
//! from a small file kept beside each cutout (never a model, never a
//! download) and says None for a picture you gave no cutout. Without one
//! every transition plays its plain form, so nothing here ever waits.

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// A picture's subject: 8-bit coverage over the whole picture as decoded
/// (its EXIF turn applied), row by row from the top; 255 is subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

/// Where masks come from: the file the wall draws for a side (a picture, a
/// Wallpaper Engine item's still, a video's first frame).
pub type Source = fn(&Path) -> Option<Mask>;

static SOURCE: OnceLock<Source> = OnceLock::new();

/// Counts cutouts chosen or forgotten, so a picture made ready with the
/// mask it had then is known to be out of date.
static MADE: AtomicU64 = AtomicU64::new(0);

/// A cutout was chosen or forgotten: masks looked up before are stale.
pub fn changed() {
    MADE.fetch_add(1, Ordering::Relaxed);
}

/// Which round of cutouts a mask looked up now belongs to.
pub fn generation() -> u64 {
    MADE.load(Ordering::Relaxed)
}

/// Called once at start-up with the cutouts' reader.
pub fn set_source(source: Source) {
    let _ = SOURCE.set(source);
}

/// The mask for the picture drawn from `path`, when it has a usable cutout.
pub fn lookup(path: &str) -> Option<Mask> {
    let read = SOURCE.get()?;
    read(Path::new(path)).filter(Mask::usable)
}

/// The largest side a mask may have (cutouts keep at most 1024).
pub const MAX_SIDE: u32 = 4096;

/// Less than this share of subject, or more than [`MOST`], is no subject.
pub const LEAST: f32 = 0.005;
pub const MOST: f32 = 0.9;

/// Where a subject sits in its picture: its weighted centre (fractions of
/// the picture's width and height) and how far it spreads round that centre
/// (the root mean square distance, in fractions of the picture's height).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subject {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

impl Mask {
    /// Its size is sane, its pixels are all there, and it holds a subject.
    pub fn usable(&self) -> bool {
        let sized = (1..=MAX_SIDE).contains(&self.width) && (1..=MAX_SIDE).contains(&self.height);
        sized && self.alpha.len() == (self.width as usize) * (self.height as usize) && self.subject().is_some()
    }

    /// How much of the picture is subject (0 to 1).
    pub fn share(&self) -> f32 {
        if self.alpha.is_empty() {
            return 0.0;
        }
        self.alpha.iter().map(|&a| u64::from(a)).sum::<u64>() as f32 / (self.alpha.len() as f32 * 255.0)
    }

    /// Where its subject sits, or None when there is too little or too much
    /// of one to call a subject.
    pub fn subject(&self) -> Option<Subject> {
        let (w, h) = (self.width as usize, self.height as usize);
        if w == 0 || h == 0 || self.alpha.len() != w * h {
            return None;
        }
        let share = self.share();
        if !(LEAST..=MOST).contains(&share) {
            return None;
        }
        // Every pixel at most every other row and column: a cutout's 1024 is
        // plenty, and this is done once per change.
        let step = (w.max(h) / 512).max(1);
        let (mut sum, mut sx, mut sy) = (0f64, 0f64, 0f64);
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                let a = f64::from(self.alpha[y * w + x]);
                sum += a;
                sx += a * (x as f64 + 0.5);
                sy += a * (y as f64 + 0.5);
            }
        }
        if sum <= 0.0 {
            return None;
        }
        let (cx, cy) = (sx / sum, sy / sum);
        let mut spread = 0f64;
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                let a = f64::from(self.alpha[y * w + x]);
                spread += a * ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2));
            }
        }
        let r = (spread / sum).sqrt() / h as f64;
        Some(Subject { x: (cx / w as f64) as f32, y: (cy / h as f64) as f32, r: r as f32 })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A disc of subject at (cx, cy) (fractions), `r` of the height across.
    pub fn disc(w: u32, h: u32, cx: f32, cy: f32, r: f32) -> Mask {
        let mut alpha = vec![0u8; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let dx = (x as f32 + 0.5) / h as f32 - cx * w as f32 / h as f32;
                let dy = (y as f32 + 0.5) / h as f32 - cy;
                if (dx * dx + dy * dy).sqrt() < r {
                    alpha[(y * w + x) as usize] = 255;
                }
            }
        }
        Mask { width: w, height: h, alpha }
    }

    #[test]
    fn a_disc_has_its_centre_and_spread() {
        let m = disc(400, 250, 0.3, 0.6, 0.2);
        let s = m.subject().expect("a subject");
        assert!((s.x - 0.3).abs() < 0.01 && (s.y - 0.6).abs() < 0.01, "{s:?}");
        // A disc's root mean square radius is r / √2.
        assert!((s.r - 0.2 / 2f32.sqrt()).abs() < 0.01, "{s:?}");
        assert!(m.usable());
    }

    #[test]
    fn too_little_too_much_or_a_bad_size_is_no_subject() {
        let empty = Mask { width: 10, height: 10, alpha: vec![0; 100] };
        assert_eq!(empty.subject(), None);
        assert!(!empty.usable());
        let full = Mask { width: 10, height: 10, alpha: vec![255; 100] };
        assert_eq!(full.subject(), None, "everything is subject: none");
        let short = Mask { width: 10, height: 10, alpha: vec![255; 50] };
        assert!(!short.usable(), "pixels missing");
        let huge = Mask { width: MAX_SIDE + 1, height: 1, alpha: vec![128; (MAX_SIDE + 1) as usize] };
        assert!(!huge.usable());
    }

    #[test]
    fn without_a_source_there_is_no_mask() {
        // The cutouts' reader is registered at start-up; tests never do.
        assert_eq!(lookup("C:\\nowhere\\a.jpg"), None);
    }
}
