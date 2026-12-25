//! The designs' typefaces: which each uses, and where it is found.
//!
//! To change a typeface, change its line here. A name is looked for in the
//! fonts this crate brings and then in Windows' own; the next one in the line
//! is used when it is in neither.

use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Interface, Result};

#[derive(Clone, Copy, Debug)]
pub struct Face {
    names: &'static [&'static str],
    pub weight: i32,
    /// 1 to 9 as DirectWrite counts: 5 is normal, 3 is 75%.
    pub stretch: i32,
}

const fn face(names: &'static [&'static str], weight: i32) -> Face {
    Face { names, weight, stretch: 5 }
}

impl Face {
    pub const fn at(self, weight: i32) -> Face {
        Face { weight, ..self }
    }
    pub const fn narrow(self) -> Face {
        Face { stretch: 4, ..self }
    }
}

pub const SEGOE: Face = face(&["Segoe UI"], 400);
pub const BAHN: Face = face(&["Bahnschrift", "Segoe UI"], 400);
pub const GOTHIC: Face = face(&["Yu Gothic UI", "Yu Gothic", "Meiryo"], 700);
pub const PETCH: Face = face(&["Chakra Petch", "Bahnschrift"], 600);
pub const MONO: Face = face(&["Cascadia Mono", "Consolas"], 400);
/// Paper's brush. It has only the letters Paper is known to draw.
pub const BRUSH: Face = face(&["Yuji Syuku", "Shippori Mincho B1", "Yu Mincho"], 400);
/// Neon's tubes and the date above them.
pub const NEON: Face = face(&["Tilt Neon", "Segoe UI"], 400);

static FILES: [&[u8]; 5] = [
    include_bytes!("../../../assets/fonts/chakra_petch_medium.ttf"),
    include_bytes!("../../../assets/fonts/chakra_petch_semibold.ttf"),
    include_bytes!("../../../assets/fonts/chakra_petch_bold.ttf"),
    include_bytes!("../../../assets/fonts/yuji_syuku.ttf"),
    include_bytes!("../../../assets/fonts/tilt_neon.ttf"),
];

type All = (IDWriteFactory, Option<IDWriteFontCollection>, IDWriteFontCollection);

thread_local! {
    static KEPT: std::cell::RefCell<Option<All>> = const { std::cell::RefCell::new(None) };
}

/// DirectWrite, our own fonts and Windows'. Kept for the thread: every loader
/// told to DirectWrite stays with it.
pub fn all() -> Result<All> {
    KEPT.with_borrow_mut(|kept| {
        if let Some(all) = kept {
            return Ok(all.clone());
        }
        let mut system = None;
        // SAFETY: plain calls; `system` is ours.
        let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        // SAFETY: as above.
        unsafe { write.GetSystemFontCollection(&mut system, false)? };
        let all = (write.clone(), ours(&write).ok(), system.ok_or_else(windows::core::Error::empty)?);
        Ok(kept.insert(all).clone())
    })
}

fn ours(write: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    // SAFETY: the font bytes are there as long as the program.
    unsafe {
        let write: IDWriteFactory5 = write.cast()?;
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let set = write.CreateFontSetBuilder()?;
        for data in FILES {
            set.AddFontFile(&loader.CreateInMemoryFontFileReference(&write, data.as_ptr().cast(), data.len() as u32, None)?)?;
        }
        write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()
    }
}

fn has(c: &IDWriteFontCollection, name: &str) -> bool {
    let (mut i, mut there) = (0, false.into());
    // SAFETY: fills our own locals.
    unsafe { c.FindFamilyName(&HSTRING::from(name), &mut i, &mut there).is_ok() && there.as_bool() }
}

/// The first of the face's names there is, and the collection it is in.
pub fn find<'a>(face: Face, ours: Option<&'a IDWriteFontCollection>, system: &'a IDWriteFontCollection) -> (&'static str, Option<&'a IDWriteFontCollection>) {
    for name in face.names {
        if let Some(c) = ours.filter(|c| has(c, name)) {
            return (name, Some(c));
        }
        if has(system, name) {
            return (name, Some(system));
        }
    }
    ("Segoe UI", Some(system))
}
