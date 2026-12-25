//! What the program gives up before it does anything else.

use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories, SetDllDirectoryW};
use windows::Win32::System::SystemServices::{PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_IMAGE_LOAD_POLICY};
use windows::Win32::System::Threading::{ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy, SetProcessMitigationPolicy};
use windows::core::w;

/// DLLs from System32 only, whoever asks for them; none that other programs
/// hook in; none from the network or marked as from a sandbox. False if Windows
/// refuses the first, which the rest leans on.
pub fn up() -> bool {
    // SAFETY: process-wide settings, made once before anything else runs; each
    // policy is a plain set of flags of the size given.
    unsafe {
        let ours = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32).is_ok() && SetDllDirectoryW(w!("")).is_ok();
        let mut hooks = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
        hooks.Anonymous.Flags = 1; // DisableExtensionPoints
        let _ = SetProcessMitigationPolicy(ProcessExtensionPointDisablePolicy, (&raw const hooks).cast(), size_of_val(&hooks));
        let mut images = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
        images.Anonymous.Flags = 0b111; // NoRemoteImages, NoLowMandatoryLabelImages, PreferSystem32Images
        let _ = SetProcessMitigationPolicy(ProcessImageLoadPolicy, (&raw const images).cast(), size_of_val(&images));
        ours
    }
}
