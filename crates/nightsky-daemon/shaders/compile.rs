//! Windows' own shader compiler, for the build scripts of the daemon and of
//! nightsky-paperfx.

/// Windows' own compiler (d3dcompiler_47.dll); no SDK needed.
pub fn d3d_compile(src: &str, entry: &str, target: &str) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
    use windows::Win32::Graphics::Direct3D::ID3DBlob;
    use windows::core::PCSTR;
    let entry = std::ffi::CString::new(entry).unwrap();
    let target = std::ffi::CString::new(target).unwrap();
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: compiles our own source; the blobs are read while held.
    let made = unsafe { D3DCompile(src.as_ptr() as _, src.len(), PCSTR::null(), None, None, PCSTR(entry.as_ptr() as _), PCSTR(target.as_ptr() as _), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut errors)) };
    // SAFETY: a blob's pointer and size, read while the blob is held.
    let bytes = |b: &ID3DBlob| unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec() };
    match made {
        Ok(()) => code.as_ref().map(bytes).ok_or_else(|| "no code".to_string()),
        Err(e) => Err(format!("{e}: {}\n{src}", errors.as_ref().map(|b| String::from_utf8_lossy(&bytes(b)).into_owned()).unwrap_or_default())),
    }
}
