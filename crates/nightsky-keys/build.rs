//! The icon and version details Windows shows for this program.

fn main() {
    let mut resource = tauri_winres::WindowsResource::new();
    resource.set_icon("../../assets/icon/nightsky.ico");
    resource.set("ProductName", "Project Night Sky");
    resource.set("FileDescription", "Project Night Sky keys over administrator windows");
    if let Err(e) = resource.compile() {
        println!("cargo:warning=no icon or version details: {e}");
    }
}
