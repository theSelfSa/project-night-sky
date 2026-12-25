//! Reading the drives: which there are, what's in a folder, and what changed
//! since, from each drive's change journal. Nothing here needs an
//! administrator, and nothing opens a file's contents.

use std::collections::HashSet;

use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ExtendedFileIdType, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_128, FILE_ID_DESCRIPTOR, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, FileNameInfo,
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetDriveTypeW, GetFileInformationByHandleEx, GetFileSizeEx, GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING, OpenFileById, WIN32_FIND_DATAW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_QUERY_USN_JOURNAL, READ_USN_JOURNAL_DATA_V1, USN_JOURNAL_DATA_V2, USN_REASON_FILE_CREATE, USN_REASON_FILE_DELETE, USN_REASON_RENAME_NEW_NAME, USN_REASON_RENAME_OLD_NAME,
};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile};
use windows::core::{HRESULT, PCWSTR};

use crate::rules::{FOLDER, REPARSE, Rules};

/// In winioctl.h, with no page of its own: the journal's records without
/// names, for anyone who can open a folder on the drive.
const FSCTL_READ_UNPRIVILEGED_USN_JOURNAL: u32 = (9 << 16) | (234 << 2) | 3;
/// `DRIVE_FIXED`.
const FIXED: u32 = 3;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A path any length works with.
fn long(path: &str) -> String {
    if path.starts_with("\\\\") { path.to_string() } else { format!("\\\\?\\{path}") }
}

/// A handle closed when it's done with.
struct Held(HANDLE);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// This PC's own drives, as their paths start, with each volume's number.
pub fn drives() -> Vec<(String, u32)> {
    // SAFETY: plain queries.
    let there = unsafe { GetLogicalDrives() };
    (0..26u32)
        .filter(|i| there & (1 << i) != 0)
        .filter_map(|i| {
            let root = format!("{}:\\", char::from(b'A' + i as u8));
            let w = wide(&root);
            let mut serial = 0;
            // SAFETY: the string ends in a nought and `serial` is ours.
            unsafe { (GetDriveTypeW(PCWSTR(w.as_ptr())) == FIXED && GetVolumeInformationW(PCWSTR(w.as_ptr()), None, Some(&mut serial), None, None, None).is_ok()).then_some((root, serial)) }
        })
        .collect()
}

/// What's in a folder that the rules let in: names, and whether each is a
/// folder. None when it can't be listed.
pub fn list(path: &str, rules: &Rules) -> Option<Vec<(String, bool)>> {
    let dir = if path.ends_with('\\') { path.to_string() } else { format!("{path}\\") };
    let pattern = wide(&long(&format!("{dir}*")));
    let mut found = WIN32_FIND_DATAW::default();
    // SAFETY: the pattern ends in a nought and `found` is ours.
    let handle = match unsafe { FindFirstFileExW(PCWSTR(pattern.as_ptr()), FindExInfoBasic, (&mut found as *mut WIN32_FIND_DATAW).cast(), FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) } {
        Ok(h) => h,
        // An empty drive has not even the two dots.
        Err(e) => return (e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)).then(Vec::new),
    };
    let mut out = Vec::new();
    let whole = loop {
        let len = found.cFileName.iter().position(|&c| c == 0).unwrap_or(found.cFileName.len());
        // A name that isn't text can't be shown or typed.
        if let Ok(name) = String::from_utf16(&found.cFileName[..len])
            && name != "."
            && name != ".."
        {
            let folder = found.dwFileAttributes & FOLDER != 0;
            let tag = if found.dwFileAttributes & REPARSE != 0 { found.dwReserved0 } else { 0 };
            if !rules.leaves_out(&name, found.dwFileAttributes, tag) && !(folder && rules.off(&format!("{dir}{name}"))) {
                out.push((name, folder));
            }
        }
        // SAFETY: the handle from above.
        if let Err(e) = unsafe { FindNextFileW(handle, &mut found) } {
            break e.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0);
        }
    };
    // SAFETY: the handle from above, closed once.
    let _ = unsafe { FindClose(handle) };
    whole.then_some(out)
}

/// Where a drive's change journal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Journal {
    pub id: u64,
    /// The oldest it still has, and the next to come.
    pub first: i64,
    pub next: i64,
    /// The most it keeps, in bytes: its numbers go up by a byte a byte.
    pub size: u64,
}

/// The drive's top folder: that much needs no administrator.
fn root_handle(root: &str) -> Option<Held> {
    let w = wide(root);
    // SAFETY: the string ends in a nought.
    unsafe { CreateFileW(PCWSTR(w.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.ok().map(Held)
}

/// None on a drive without a journal.
pub fn journal(root: &str) -> Option<Journal> {
    journal_of(&root_handle(root)?)
}

fn journal_of(h: &Held) -> Option<Journal> {
    let mut d = USN_JOURNAL_DATA_V2::default();
    let mut got = 0;
    // SAFETY: fills our own struct, sized as said.
    unsafe { DeviceIoControl(h.0, FSCTL_QUERY_USN_JOURNAL, None, 0, Some((&mut d as *mut USN_JOURNAL_DATA_V2).cast()), size_of::<USN_JOURNAL_DATA_V2>() as u32, Some(&mut got), None) }.ok()?;
    Some(Journal { id: d.UsnJournalID, first: d.FirstUsn, next: d.NextUsn, size: d.MaximumSize })
}

/// The folders on `root` where something came, went or was renamed since
/// `from` in journal `id`, as paths, and where the journal is now. None when
/// the journal no longer goes back that far.
pub fn changed(root: &str, id: u64, from: i64) -> Option<(Vec<String>, i64)> {
    let h = root_handle(root)?;
    let now = journal_of(&h)?;
    if now.id != id || from < now.first || from > now.next {
        return None;
    }
    let mut parents: HashSet<[u8; 16]> = HashSet::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut at = from;
    while at < now.next {
        let ask = READ_USN_JOURNAL_DATA_V1 {
            StartUsn: at,
            ReasonMask: USN_REASON_FILE_CREATE | USN_REASON_FILE_DELETE | USN_REASON_RENAME_OLD_NAME | USN_REASON_RENAME_NEW_NAME,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: id,
            MinMajorVersion: 2,
            MaxMajorVersion: 3,
        };
        let mut got = 0u32;
        // SAFETY: reads our own struct and fills our own buffer, both sized as said.
        unsafe { DeviceIoControl(h.0, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, Some((&ask as *const READ_USN_JOURNAL_DATA_V1).cast()), size_of::<READ_USN_JOURNAL_DATA_V1>() as u32, Some(buf.as_mut_ptr().cast()), buf.len() as u32, Some(&mut got), None) }.ok()?;
        let (next, found) = records(&buf[..(got as usize).min(buf.len())]);
        parents.extend(found);
        if next <= at {
            break;
        }
        at = next;
    }
    let drive = root.get(..2).unwrap_or_default();
    let mut out: Vec<String> = parents.iter().filter_map(|id| path_of(&h, id)).map(|p| format!("{drive}{p}")).collect();
    // A folder before what's in it.
    out.sort_by_key(String::len);
    Some((out, now.next))
}

/// One answer from the journal: where to go on from, and the folders named.
fn records(buf: &[u8]) -> (i64, Vec<[u8; 16]>) {
    let Some(next) = buf.get(..8).and_then(|b| b.try_into().ok()).map(i64::from_le_bytes) else { return (0, Vec::new()) };
    let mut out = Vec::new();
    let mut at = 8;
    while let Some(head) = buf.get(at..at + 8) {
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let Some(record) = buf.get(at..at + len).filter(|_| len >= 8) else { break };
        // After the eight bytes of head: its own id, then its folder's.
        let id = match u16::from_le_bytes([head[4], head[5]]) {
            2 => record.get(16..24).map(|b| {
                let mut id = [0; 16];
                id[..8].copy_from_slice(b);
                id
            }),
            3 => record.get(24..40).and_then(|b| b.try_into().ok()),
            _ => None,
        };
        out.extend(id);
        at += len;
    }
    (next, out)
}

/// The path of a folder by its id, without the drive: none when it's gone.
fn path_of(volume: &Held, id: &[u8; 16]) -> Option<String> {
    let mut d = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: ExtendedFileIdType, ..Default::default() };
    d.Anonymous.ExtendedFileId = FILE_ID_128 { Identifier: *id };
    // SAFETY: the descriptor is ours; access 0 reads nothing of the folder.
    let folder = unsafe { OpenFileById(volume.0, &d, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, FILE_FLAG_BACKUP_SEMANTICS) }.ok().map(Held)?;
    // A length in bytes, then the letters. In u32s, so it's lined up.
    let mut buf = vec![0u32; 1 << 14];
    // SAFETY: fills our own buffer, sized as said.
    unsafe { GetFileInformationByHandleEx(folder.0, FileNameInfo, buf.as_mut_ptr().cast(), (buf.len() * 4) as u32) }.ok()?;
    let letters = buf[0] as usize / 2;
    let name: Vec<u16> = buf[1..].iter().flat_map(|p| [*p as u16, (*p >> 16) as u16]).take(letters).collect();
    String::from_utf16(&name).ok()
}

/// A file mapped to read: only the pages looked at are in memory, and
/// Windows takes them back when it needs to.
pub struct Map {
    at: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// SAFETY: read-only memory, unmapped only on drop.
unsafe impl Send for Map {}
// SAFETY: as above.
unsafe impl Sync for Map {}

impl Map {
    pub fn open(path: &std::path::Path) -> Option<Map> {
        let w = wide(&path.display().to_string());
        // SAFETY: the handles are closed as this ends; the view keeps the file.
        unsafe {
            let file = CreateFileW(PCWSTR(w.as_ptr()), GENERIC_READ.0, FILE_SHARE_READ, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok().map(Held)?;
            let mut len = 0i64;
            GetFileSizeEx(file.0, &mut len).ok()?;
            if len <= 0 {
                return None;
            }
            let mapping = CreateFileMappingW(file.0, None, PAGE_READONLY, 0, 0, None).ok().map(Held)?;
            let at = MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, 0);
            (!at.Value.is_null()).then_some(Map { at, len: len as usize })
        }
    }
}

impl AsRef<[u8]> for Map {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: the view is this long and lives as long as `self`; nobody
        // writes to it, as the file is open with only reading shared.
        unsafe { std::slice::from_raw_parts(self.at.Value.cast::<u8>(), self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: mapped by us, unmapped once.
        let _ = unsafe { UnmapViewOfFile(self.at) };
    }
}

/// Writes a file whole, then puts it in its place.
pub fn write_whole(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_give_the_folders() {
        let mut buf = 900i64.to_le_bytes().to_vec();
        // Version 3: 16 bytes of id, 16 of the folder's, the rest nought.
        let mut r = vec![0u8; 80];
        r[0] = 80;
        r[4] = 3;
        r[24..40].copy_from_slice(&[7; 16]);
        buf.extend(&r);
        // Version 2: eight and eight.
        let mut r = vec![0u8; 64];
        r[0] = 64;
        r[4] = 2;
        r[16..24].copy_from_slice(&[9; 8]);
        buf.extend(&r);
        let (next, found) = records(&buf);
        assert_eq!(next, 900);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], [7; 16]);
        assert_eq!(&found[1][..9], &[9, 9, 9, 9, 9, 9, 9, 9, 0]);
        // Cut short, it stops.
        assert_eq!(records(&buf[..50]).1.len(), 0);
        assert_eq!(records(&[]).1.len(), 0);
    }

    #[test]
    fn a_file_mapped_reads_as_it_was_written() {
        let dir = std::env::temp_dir().join(format!("nightsky-index-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.idx");
        write_whole(&path, b"some bytes").unwrap();
        let m = Map::open(&path).unwrap();
        assert_eq!(m.as_ref(), b"some bytes");
        drop(m);
        write_whole(&path, b"").unwrap();
        assert!(Map::open(&path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
