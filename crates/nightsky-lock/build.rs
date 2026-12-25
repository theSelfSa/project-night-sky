//! The icon and version details Windows shows for this program, and how its
//! DLLs are found: this one is started by SYSTEM.

fn main() {
    // What it links to comes from System32 alone, whatever lies beside it.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // The half that runs as SYSTEM never touches graphics, so never loads it.
    for dll in ["d2d1", "d3d11", "dcomp", "dwmapi", "dwrite", "dxgi"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    let mut resource = tauri_winres::WindowsResource::new();
    resource.set_icon("../../assets/icon/nightsky.ico");
    resource.set("ProductName", "Project Night Sky");
    resource.set("FileDescription", "Project Night Sky lock screen");
    if let Err(e) = resource.compile() {
        println!("cargo:warning=no icon or version details: {e}");
    }
}
