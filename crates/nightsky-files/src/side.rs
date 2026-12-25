//! The sidebar: the folders pinned in Explorer, your usual ones, and the
//! drives. Only read: pinning is done from a folder's own menu, and shows in
//! both.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath,
    SIGDN_NORMALDISPLAY,
};
use windows::core::{GUID, HSTRING, Interface, w};

use crate::shell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Pinned,
    Folders,
    Drives,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Pinned => "Pinned",
            Group::Folders => "Folders",
            Group::Drives => "Drives",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub group: Group,
    pub name: String,
    pub path: PathBuf,
    /// A drive's bytes free, and all it has.
    pub room: Option<(u64, u64)>,
}

/// Reads them, on a thread joined to COM: a drive that's asleep, or on the
/// network, can take its time, so what's quick is handed over first.
pub fn read(send: impl Fn(Vec<Place>)) {
    if let Some(b) = crate::bounds::boxed() {
        send(made_up(b));
        return;
    }
    let mut all = pinned();
    for id in [FOLDERID_Desktop, FOLDERID_Downloads, FOLDERID_Documents, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos] {
        if let Some(path) = known(&id).filter(|p| !all.iter().any(|a| same(&a.path, p))) {
            let name = shell::item(&path).ok().and_then(|i| shell::name(&i, SIGDN_NORMALDISPLAY)).unwrap_or_else(|| last(&path));
            all.push(Place { group: Group::Folders, name, path, room: None });
        }
    }
    let from = all.len();
    // SAFETY: a plain query.
    let letters = unsafe { GetLogicalDrives() };
    for n in (0..26).filter(|n| letters & (1 << n) != 0) {
        let letter = char::from(b'A' + n as u8);
        all.push(Place { group: Group::Drives, name: format!("{letter}:"), path: PathBuf::from(format!("{letter}:\\")), room: None });
    }
    send(all.clone());
    for d in &mut all[from..] {
        if let Some(name) = shell::item(&d.path).ok().and_then(|i| shell::name(&i, SIGDN_NORMALDISPLAY)) {
            d.name = name;
        }
        d.room = room(&d.path);
    }
    send(all);
}

/// What a test sees: its own folder and those in it.
fn made_up(dir: &Path) -> Vec<Place> {
    let mut all = vec![Place { group: Group::Folders, name: "Made up".into(), path: dir.to_path_buf(), room: None }];
    let mut inner: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    inner.sort();
    all.extend(inner.into_iter().take(4).map(|p| Place { group: Group::Pinned, name: last(&p), path: p, room: None }));
    all.sort_by_key(|p| p.group as u8);
    all
}

/// Those pinned in Explorer's own sidebar, in its order.
fn pinned() -> Vec<Place> {
    // SAFETY: COM calls on this thread with our own arguments.
    unsafe {
        let list = || -> windows::core::Result<Vec<Place>> {
            let home: IShellItem = SHCreateItemFromParsingName(w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"), None)?;
            let mut key = Default::default();
            PSGetPropertyKeyFromName(w!("System.Home.IsPinned"), &mut key)?;
            let items: IEnumShellItems = home.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = Vec::new();
            loop {
                let mut one = [None];
                let mut got = 0;
                if items.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                    return Ok(out);
                }
                let Some(item) = one[0].take() else { return Ok(out) };
                let is_pinned = item.cast::<IShellItem2>().and_then(|i| i.GetBool(&key)).is_ok_and(|b| b.as_bool());
                if let (true, Some(path), Some(name)) = (is_pinned, shell::path(&item), shell::name(&item, SIGDN_NORMALDISPLAY)) {
                    out.push(Place { group: Group::Pinned, name, path, room: None });
                }
            }
        };
        list().unwrap_or_default()
    }
}

fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows hands over the string, and it's freed once copied.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.as_ptr().cast()));
        text.map(PathBuf::from)
    }
}

/// Where a window with no folder asked for opens.
pub fn home() -> PathBuf {
    crate::bounds::boxed().map(Path::to_path_buf).or_else(|| known(&FOLDERID_Profile)).unwrap_or_else(|| PathBuf::from("C:\\"))
}

fn room(drive: &Path) -> Option<(u64, u64)> {
    const REMOTE: u32 = 4;
    let name = HSTRING::from(drive);
    let (mut free, mut all) = (0, 0);
    // SAFETY: the name outlives the calls, which write to our own numbers.
    unsafe {
        if GetDriveTypeW(&name) == REMOTE || GetDiskFreeSpaceExW(&name, Some(&mut free), Some(&mut all), None).is_err() || all == 0 {
            return None;
        }
    }
    Some((free, all))
}

/// Two paths of one folder, as Windows sees letters.
pub fn same(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

/// A folder's name, or a drive's letter.
pub fn last(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().trim_end_matches('\\').to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_folder_has_one_name() {
        let p = Path::new;
        assert!(same(p(r"C:\Users"), p(r"c:\users\")));
        assert!(!same(p(r"C:\Users"), p(r"C:\Users\x")));
        assert_eq!((last(p(r"C:\")), last(p(r"C:\a b"))), ("C:".into(), "a b".into()));
    }
}
