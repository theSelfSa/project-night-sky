//! The icon and version details Windows shows for this program, and what it
//! can start without.

fn main() {
    // Windows' N editions come without this one: loaded when first used, so the
    // program starts there all the same (`nightsky_win::video::start` looks first).
    println!("cargo:rustc-link-arg-bins=/DELAYLOAD:mfplat.dll");
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    let mut resource = tauri_winres::WindowsResource::new();
    resource.set_icon("../../assets/icon/nightsky.ico");
    resource.set("ProductName", "Project Night Sky");
    resource.set("FileDescription", "Project Night Sky live wallpapers");
    if let Err(e) = resource.compile() {
        println!("cargo:warning=no icon or version details: {e}");
    }
}
