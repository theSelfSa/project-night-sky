//! Minimal Win32 HID access: enumerate interfaces, identify the dial's vendor
//! channel, open handles.

use std::{io, mem, ptr};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid,
    HidD_GetPreparsedData, HidP_GetCaps,
};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::core::GUID;

/// USB-IF style IDs the dial reports over Bluetooth LE.
pub const VENDOR_ID: u16 = 0xFFF1;
pub const PRODUCT_ID: u16 = 0x0082;
/// Usage page of the vendor collection that carries report 0xFB.
const VENDOR_USAGE_PAGE: u16 = 0xFFFD;

/// A Win32 handle closed on drop.
pub struct OwnedHandle(HANDLE);

// SAFETY: Win32 file and event handles may be used from any thread.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    pub fn raw(&self) -> HANDLE {
        self.0
    }

    pub fn from_raw(handle: HANDLE) -> io::Result<Self> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and valid.
        unsafe { CloseHandle(self.0) };
    }
}

/// Null-terminated path of the dial's vendor channel, or `None` when the dial
/// is not connected (off, asleep or unpaired).
pub fn find_vendor_channel() -> io::Result<Option<Vec<u16>>> {
    for path in hid_interface_paths()? {
        if let Ok((vid, pid, usage_page)) = probe(&path) {
            if vid == VENDOR_ID && pid == PRODUCT_ID && usage_page == VENDOR_USAGE_PAGE {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

/// Opens a HID interface for reading or for writing, overlapped either way: no
/// read or write may wait on the radio for ever.
pub fn open(path: &[u16], write: bool) -> io::Result<OwnedHandle> {
    let access = if write { GENERIC_READ | GENERIC_WRITE } else { GENERIC_READ };
    open_raw(path, access, FILE_FLAG_OVERLAPPED)
}

fn open_raw(path: &[u16], access: u32, flags: u32) -> io::Result<OwnedHandle> {
    // SAFETY: `path` is null-terminated; other arguments are plain values.
    let handle = unsafe {
        CreateFileW(path.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, flags, ptr::null_mut())
    };
    OwnedHandle::from_raw(handle)
}

/// Returns (vendor ID, product ID, top-level usage page) of one interface.
fn probe(path: &[u16]) -> io::Result<(u16, u16, u16)> {
    // Zero access is enough for attributes and caps, and works even on
    // collections Windows keeps for itself (keyboard, mouse).
    let handle = open_raw(path, 0, 0)?;
    // SAFETY: valid handle and out-pointers to stack values.
    unsafe {
        let mut attrs: HIDD_ATTRIBUTES = mem::zeroed();
        attrs.Size = mem::size_of::<HIDD_ATTRIBUTES>() as u32;
        if !HidD_GetAttributes(handle.raw(), &mut attrs) {
            return Err(io::Error::last_os_error());
        }
        let mut preparsed = 0;
        if !HidD_GetPreparsedData(handle.raw(), &mut preparsed) {
            return Err(io::Error::last_os_error());
        }
        let mut caps: HIDP_CAPS = mem::zeroed();
        let status = HidP_GetCaps(preparsed, &mut caps);
        HidD_FreePreparsedData(preparsed);
        if status != HIDP_STATUS_SUCCESS {
            return Err(io::Error::other("HidP_GetCaps failed"));
        }
        Ok((attrs.VendorID, attrs.ProductID, caps.UsagePage))
    }
}

/// Null-terminated device paths of every present HID interface.
fn hid_interface_paths() -> io::Result<Vec<Vec<u16>>> {
    // SAFETY: SetupAPI calls with correctly sized structs; the detail buffer is
    // u64-aligned and as large as SetupAPI asked for.
    unsafe {
        let mut guid: GUID = mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, ptr::null(), ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE as isize {
            return Err(io::Error::last_os_error());
        }
        let mut paths = Vec::new();
        let mut index = 0;
        loop {
            let mut iface: SP_DEVICE_INTERFACE_DATA = mem::zeroed();
            iface.cbSize = mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, ptr::null(), &guid, index, &mut iface) == 0 {
                break;
            }
            index += 1;
            let mut needed = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &iface, ptr::null_mut(), 0, &mut needed, ptr::null_mut());
            if needed == 0 {
                continue;
            }
            let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &iface, detail, needed, ptr::null_mut(), ptr::null_mut()) == 0 {
                continue;
            }
            let start = ptr::addr_of!((*detail).DevicePath).cast::<u16>();
            let mut len = 0;
            while *start.add(len) != 0 {
                len += 1;
            }
            let mut path = std::slice::from_raw_parts(start, len).to_vec();
            path.push(0);
            paths.push(path);
        }
        SetupDiDestroyDeviceInfoList(set);
        Ok(paths)
    }
}
