//! The icon and version details Windows shows for this program, and the
//! wallpaper transitions' shaders.
//!
//! Each `shaders/wall/<id>.wgsl` is joined to `prelude.wgsl`, turned into
//! HLSL (Shader Model 5.0) and GLSL ES 3.00 by naga, and the HLSL compiled
//! with Windows' own `D3DCompile` (d3dcompiler_47, in every Windows), so
//! nothing compiles while Project Night Sky runs and a shader error fails the build.

#[path = "shaders/compile.rs"]
mod compile;
#[path = "shaders/fixup.rs"]
mod fixup;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use naga::back::{glsl, hlsl};
use naga::valid::{Capabilities, ValidationFlags, Validator};

use compile::d3d_compile;

fn main() {
    // Windows' N editions come without these: loaded when first used, so the
    // program starts there all the same (`nightsky_win::video::start` looks first).
    for dll in ["mfplat", "mfreadwrite"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    let mut resource = tauri_winres::WindowsResource::new();
    resource.set_icon("../../assets/icon/nightsky.ico");
    resource.set("ProductName", "Project Night Sky");
    resource.set("FileDescription", "Project Night Sky");
    if let Err(e) = resource.compile() {
        println!("cargo:warning=no icon or version details: {e}");
    }
    shaders();
    picker_shaders();
    let paper = [("vs_main", "vs_5_0", "PAPER_VS"), ("fade", "ps_5_0", "PAPER_FADE"), ("matte", "ps_5_0", "PAPER_MATTE")];
    hlsl_shaders("paper", &paper);
    let fly = [("genie_vs", "vs_5_0", "GENIE_VS"), ("dust_vs", "vs_5_0", "DUST_VS"), ("ps", "ps_5_0", "PS"), ("shadow_vs", "vs_5_0", "SHADOW_VS"), ("shadow_ps", "ps_5_0", "SHADOW_PS")];
    hlsl_shaders("fly", &fly);
}

/// Shaders written in HLSL, `shaders/<name>/<name>.hlsl`: the paper's own
/// (the full-screen vertex shader, skwd-paper's built-in fade and the matte
/// over a live one) and window motion's. Each entry is its name, what it's
/// compiled for, and the constant it's read by.
fn hlsl_shaders(name: &str, entries: &[(&str, &str, &str)]) {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let src = std::fs::read_to_string(format!("shaders/{name}/{name}.hlsl")).unwrap_or_else(|e| panic!("{name}.hlsl: {e}"));
    let mut rs = String::new();
    for (entry, target, constant) in entries {
        let code = d3d_compile(&src, entry, target).unwrap_or_else(|e| panic!("{name} {entry}: {e}"));
        let file = format!("{name}_{entry}.cso");
        std::fs::write(out.join(&file), &code).unwrap();
        writeln!(rs, "pub const {constant}: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}\"));").unwrap();
    }
    std::fs::write(out.join(format!("{name}_shaders.rs")), rs).unwrap();
}

/// The wallpaper picker's card shader (`shaders/pick/item.wgsl`): its vertex
/// and pixel shaders, as the transitions' are made, and the HLSL naga wrote,
/// for reading when a draw goes wrong.
fn picker_shaders() {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let src = std::fs::read_to_string("shaders/pick/item.wgsl").expect("shaders/pick/item.wgsl");
    let (module, info) = parse(&src).unwrap_or_else(|e| panic!("pick item: {e}"));
    let mut rs = String::new();
    for (stage, entry, target, file) in [(naga::ShaderStage::Vertex, "vs_main", "vs_5_0", "pick_item.vs"), (naga::ShaderStage::Fragment, "fs_main", "ps_5_0", "pick_item.ps")] {
        let (h, name) = to_hlsl(&module, &info, stage, entry).unwrap_or_else(|e| panic!("pick item {entry}: {e}"));
        let h = fixup::d3d11_fixup(&h);
        std::fs::write(out.join(format!("{file}.hlsl")), &h).unwrap();
        let code = d3d_compile(&h, &name, target).unwrap_or_else(|e| panic!("pick item {target}: {e}"));
        std::fs::write(out.join(format!("{file}.cso")), &code).unwrap();
        let constant = if stage == naga::ShaderStage::Vertex { "ITEM_VS" } else { "ITEM_PS" };
        writeln!(rs, "pub const {constant}: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}.cso\"));").unwrap();
    }
    std::fs::write(out.join("pick_shaders.rs"), rs).unwrap();
}

fn shaders() {
    println!("cargo:rerun-if-changed=shaders");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let dir = Path::new("shaders/wall");
    let prelude = std::fs::read_to_string(dir.join("prelude.wgsl")).expect("prelude.wgsl");
    let mut ids: Vec<String> = std::fs::read_dir(dir)
        .expect("shaders/wall")
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.strip_suffix(".wgsl").filter(|n| *n != "prelude").map(str::to_string)
        })
        .collect();
    ids.sort();
    let mut rs = String::new();
    let mut json = String::from("{\n");
    writeln!(rs, "pub const ALL: &[Shader] = &[").unwrap();
    for (i, id) in ids.iter().enumerate() {
        let src = format!("{prelude}\n{}", std::fs::read_to_string(dir.join(format!("{id}.wgsl"))).unwrap());
        let (module, info) = parse(&src).unwrap_or_else(|e| panic!("{id}: {e}"));
        let (h, entry) = to_hlsl(&module, &info, naga::ShaderStage::Fragment, "fs_main").unwrap_or_else(|e| panic!("{id}: {e}"));
        let h = fixup::d3d11_fixup(&h);
        let ps = d3d_compile(&h, &entry, "ps_5_0").unwrap_or_else(|e| panic!("{id} ps_5_0: {e}"));
        let file = id.replace('-', "_");
        std::fs::write(out.join(format!("{file}.ps.cso")), &ps).unwrap();
        let fs = to_glsl(&module, &info, naga::ShaderStage::Fragment, "fs_main").unwrap_or_else(|e| panic!("{id} glsl: {e}"));
        std::fs::write(out.join(format!("{file}.fs.glsl")), &fs).unwrap();
        writeln!(rs, "    Shader {{ id: {id:?}, ps: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}.ps.cso\")), #[cfg(test)] glsl: include_str!(concat!(env!(\"OUT_DIR\"), \"/{file}.fs.glsl\")) }},").unwrap();
        writeln!(json, "  {}: {},", quote(id), quote(&fs)).unwrap();
        if i == 0 {
            let (hv, ev) = to_hlsl(&module, &info, naga::ShaderStage::Vertex, "vs_main").unwrap();
            let hv = fixup::d3d11_fixup(&hv);
            let vs = d3d_compile(&hv, &ev, "vs_5_0").unwrap_or_else(|e| panic!("vs_5_0: {e}"));
            std::fs::write(out.join("wall.vs.cso"), &vs).unwrap();
            let gv = to_glsl(&module, &info, naga::ShaderStage::Vertex, "vs_main").unwrap();
            std::fs::write(out.join("wall.vs.glsl"), &gv).unwrap();
            writeln!(json, "  \"\": {},", quote(&gv)).unwrap();
        }
    }
    writeln!(rs, "];").unwrap();
    writeln!(rs, "pub const VS: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/wall.vs.cso\"));").unwrap();
    // The settings app's copy: a JSON object of id to GLSL, the vertex shader under "".
    if json.ends_with(",\n") {
        json.truncate(json.len() - 2);
        json.push('\n');
    }
    json.push_str("}\n");
    std::fs::write(out.join("wall-shaders.json"), &json).unwrap();
    writeln!(rs, "#[cfg(test)]\npub const SETTINGS_JSON: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/wall-shaders.json\"));").unwrap();
    std::fs::write(out.join("wall_shaders.rs"), rs).unwrap();
}

fn quote(s: &str) -> String {
    let mut q = String::with_capacity(s.len() + 2);
    q.push('"');
    for c in s.chars() {
        match c {
            '"' => q.push_str("\\\""),
            '\\' => q.push_str("\\\\"),
            '\n' => q.push_str("\\n"),
            '\r' => {}
            '\t' => q.push_str("\\t"),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

fn parse(src: &str) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
    let module = naga::front::wgsl::parse_str(src).map_err(|e| format!("wgsl: {}", e.emit_to_string(src)))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module).map_err(|e| format!("validate: {e:?}"))?;
    Ok((module, info))
}

fn to_hlsl(module: &naga::Module, info: &naga::valid::ModuleInfo, stage: naga::ShaderStage, entry: &str) -> Result<(String, String), String> {
    let options = hlsl::Options { shader_model: hlsl::ShaderModel::V5_0, ..Default::default() };
    let pipeline = hlsl::PipelineOptions { entry_point: Some((stage, entry.to_string())), multisampled: false };
    let mut out = String::new();
    let mut w = hlsl::Writer::new(&mut out, &options, &pipeline);
    let refl = w.write(module, info, None).map_err(|e| format!("hlsl: {e:?}"))?;
    let name = refl.entry_point_names.into_iter().flatten().next().ok_or("no entry point")?;
    Ok((out, name))
}

fn to_glsl(module: &naga::Module, info: &naga::valid::ModuleInfo, stage: naga::ShaderStage, entry: &str) -> Result<String, String> {
    let options = glsl::Options { version: glsl::Version::Embedded { version: 300, is_webgl: true }, writer_flags: glsl::WriterFlags::empty(), ..Default::default() };
    let pipeline = glsl::PipelineOptions { shader_stage: stage, entry_point: entry.to_string(), multiview: None };
    let mut out = String::new();
    let mut w = glsl::Writer::new(&mut out, module, info, &options, &pipeline, naga::proc::BoundsCheckPolicies::default()).map_err(|e| format!("glsl: {e:?}"))?;
    w.write().map_err(|e| format!("glsl: {e:?}"))?;
    Ok(out)
}
