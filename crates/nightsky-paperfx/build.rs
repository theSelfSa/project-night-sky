//! skwd-paper's transition shaders, made for Direct3D 11 at build time.
//!
//! 1. The GLSL in `skwd/` is skwd-paper's own, byte for byte (each file only
//!    gains a `//!` notice, taken off again before anything else).
//! 2. It is composed into the Vulkan GLSL skwd-paper's renderer compiles, by a
//!    port of skwd-paper's composer (`effect_frag_vk`, `desin_hashes`, the sand
//!    composer): the `vk_hash1/vk_hash2` hash rewrite, the texA/texB cover-crop
//!    with clamp, the push constants. That source is the look the user sees.
//! 3. Declarations are then edited for Direct3D (see `d3d_*` below): push
//!    constants become a constant buffer, each combined sampler a texture and a
//!    sampler, vertex shaders flip Y (Vulkan's NDC Y points down, Direct3D's up),
//!    and sand grains, drawn as points by skwd, become instanced quads with the
//!    point's own size and point coordinate. No statement of an effect changes.
//! 4. naga (GLSL in, HLSL out) translates, and Windows' own `D3DCompile`
//!    (d3dcompiler_47) compiles Shader Model 5.0, so a shader error fails the
//!    build and nothing compiles while Project Night Sky runs.
//!
//! The composer port is from skwd-paper (https://github.com/liixini/skwd-paper),
//! commit ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/vulkan.rs and crates/paper-shaders/src/sand.rs.
//! Copyright (c) 2025-2026 liixini, MIT License (skwd/LICENSE). Its strings and
//! patterns are kept byte-identical to skwd-paper's.

#[path = "../nightsky-daemon/shaders/compile.rs"]
mod compile;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use naga::back::hlsl;
use naga::valid::{Capabilities, ValidationFlags, Validator};

use compile::d3d_compile;

/// skwd-paper's EFFECTS order (catalog.rs), without `drawing` (index 30), which
/// needs pen strokes. The index is what skwd pushes as `u_style`.
const EFFECTS: [(&str, usize); 35] = [
    ("pixelate", 0),
    ("iris", 1),
    ("glitch", 2),
    ("voronoi-shatter", 3),
    ("heat-melt", 4),
    ("plasma-flow", 5),
    ("ink-splash", 6),
    ("smoke", 7),
    ("chromatic-bloom", 8),
    ("inkwell-drop", 9),
    ("pixelfade-wave", 10),
    ("soft-warp-fade", 11),
    ("zoom-blur-pull", 12),
    ("mosaic-tumble", 13),
    ("crosswarp", 14),
    ("morph", 15),
    ("circle-crop", 16),
    ("colour-distance", 17),
    ("crossfade", 18),
    ("directional", 19),
    ("directional-scaled", 20),
    ("glitch-displace", 21),
    ("polka-dots-curtain", 22),
    ("puzzle-right", 23),
    ("crosshatch", 24),
    ("directional-wipe", 25),
    ("fadecolor", 26),
    ("parametric-glitch", 27),
    ("perlin", 28),
    ("randomsquares", 29),
    ("photo-cutout", 31),
    ("slat-turn", 32),
    ("crop-relay", 33),
    ("sunlit-arcade", 34),
    ("paper-heart", 35),
];

/// skwd-paper studio.rs: which parts make each studio effect.
fn studio_parts(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "photo-cutout" => &["common.glsl", "photo_cutout.glsl"],
        "crop-relay" => &["common.glsl", "crop_relay.glsl"],
        "paper-heart" => &["common.glsl", "paper_heart.glsl"],
        "slat-turn" => &["common.glsl", "environment.glsl", "world.glsl", "slat_turn.glsl"],
        "sunlit-arcade" => &["common.glsl", "environment.glsl", "world.glsl", "sunlit_arcade.glsl"],
        _ => return None,
    })
}

fn main() {
    println!("cargo:rerun-if-changed=skwd");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../nightsky-daemon/shaders/compile.rs");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    for dir in ["vk", "hlsl"] {
        std::fs::create_dir_all(out.join(dir)).unwrap();
    }
    let mut rs = String::new();

    // Effects and studio: skwd's fullscreen triangle and the composed fragment.
    let effect_vs = d3d_vertex(&read("skwd/vk/sand_base.vert"));
    build(&out, &mut rs, "EFFECT_VS", "sand_base.vert", &read("skwd/vk/sand_base.vert"), &effect_vs, naga::ShaderStage::Vertex);
    writeln!(rs, "/// Every effect's pixel shader, in skwd-paper's EFFECTS order: (name, skwd index, bytecode).").unwrap();
    let mut table = String::from("pub const EFFECT_PS: [(&str, i32, &[u8]); 35] = [\n");
    for (name, index) in EFFECTS {
        let gl = match studio_parts(name) {
            Some(parts) => parts.iter().map(|p| read(&format!("skwd/studio/{p}"))).collect::<String>(),
            None => read(&format!("skwd/effects/{name}.frag")),
        };
        let vk = effect_frag_vk(&gl);
        let d3d = d3d_fragment(&vk);
        let file = name.replace('-', "_");
        let cso = compile(&out, &file, "frag", &vk, &d3d, naga::ShaderStage::Fragment);
        writeln!(table, "    ({name:?}, {index}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{cso}\"))),").unwrap();
    }
    table.push_str("];\n");
    rs.push_str(&table);

    // Sand: skwd's base pass and its point grains.
    let base = read("skwd/glsl/sand_base_vk.frag");
    build(&out, &mut rs, "SAND_BASE_PS", "sand_base.frag", &base, &d3d_fragment(&base), naga::ShaderStage::Fragment);
    let gvert = sand_grain_point_vert_vk(&read("skwd/glsl/sand_grain.vert"));
    build(&out, &mut rs, "GRAIN_VS", "sand_grain_point.vert", &gvert, &d3d_grain_vertex(&gvert), naga::ShaderStage::Vertex);
    let gfrag = sand_grain_point_frag_vk(&read("skwd/glsl/sand_grain_vk.frag"));
    build(&out, &mut rs, "GRAIN_PS", "sand_grain_point.frag", &gfrag, &d3d_grain_fragment(&gfrag), naga::ShaderStage::Fragment);

    // Sand with a live side: both passes once, for black and for white there.
    let (base2, gfrag2) = (sand_pair(&base), sand_pair(&gfrag));
    build(&out, &mut rs, "SAND_BASE_PAIR_PS", "sand_base_pair.frag", &base2, &d3d_fragment(&base2), naga::ShaderStage::Fragment);
    build(&out, &mut rs, "GRAIN_PAIR_PS", "sand_grain_point_pair.frag", &gfrag2, &d3d_grain_fragment(&gfrag2), naga::ShaderStage::Fragment);

    // The built-in fade: skwd's blit, drawn twice.
    let fvert = read("skwd/vk/fullscreen.vert");
    build(&out, &mut rs, "FADE_VS", "fullscreen.vert", &fvert, &d3d_vertex(&fvert), naga::ShaderStage::Vertex);
    let ffrag = read("skwd/vk/rgba.frag");
    build(&out, &mut rs, "FADE_PS", "rgba.frag", &ffrag, &d3d_fade_fragment(&ffrag), naga::ShaderStage::Fragment);

    std::fs::write(out.join("shaders.rs"), rs).unwrap();
}

/// A vendored file without its `//!` notice.
fn read(path: &str) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n");
    let mut rest = text.as_str();
    let mut had = false;
    while rest.starts_with("//!") {
        had = true;
        rest = rest.find('\n').map_or("", |at| &rest[at + 1..]);
    }
    if had {
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    rest.to_string()
}

fn build(out: &Path, rs: &mut String, constant: &str, file: &str, vk: &str, d3d: &str, stage: naga::ShaderStage) {
    let (stem, ext) = file.split_once('.').unwrap();
    let cso = compile(out, stem, ext, vk, d3d, stage);
    writeln!(rs, "pub const {constant}: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{cso}\"));").unwrap();
}

/// Writes the Vulkan source (for comparing with skwd's), translates and
/// compiles; returns the bytecode's file name in OUT_DIR.
fn compile(out: &Path, stem: &str, ext: &str, vk: &str, d3d: &str, stage: naga::ShaderStage) -> String {
    std::fs::write(out.join("vk").join(format!("{stem}.vk450.{ext}")), vk).unwrap();
    let module = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(stage), d3d)
        .unwrap_or_else(|e| panic!("{stem}.{ext}: {}", e.emit_to_string(d3d)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{stem}.{ext}: {}", e.emit_to_string(d3d)));
    let h = to_hlsl(&module, &info, stage).unwrap_or_else(|e| panic!("{stem}.{ext}: {e}"));
    let h = hlsl_fixup(&h);
    std::fs::write(out.join("hlsl").join(format!("{stem}.{ext}.hlsl")), &h).unwrap();
    let target = if stage == naga::ShaderStage::Vertex { "vs_5_0" } else { "ps_5_0" };
    let code = d3d_compile(&h, "main", target).unwrap_or_else(|e| panic!("{stem}.{ext} {target}: {e}"));
    let name = format!("{stem}.{ext}.cso");
    std::fs::write(out.join(&name), &code).unwrap();
    name
}

// ---------------------------------------------------------------------------
// skwd-paper's composer (effects/vulkan.rs), byte-identical strings.
// ---------------------------------------------------------------------------

const VK_EFFECT_HEADER: &str = "#version 450
layout(push_constant) uniform PC {
    vec2 u_res;
    float u_progress;
    int u_style;
    int u_pid_base;
    int u_fill;
    int u_rgba_a;
    int u_rgba_b;
    vec4 u_uv_a;
    vec4 u_uv_b;
    uint u_paper;
    uint u_ink;
    float u_clock;
    int u_ink_style;
};
layout(set = 0, binding = 0) uniform sampler2D luma_a;
layout(set = 0, binding = 1) uniform sampler2D chroma_a;
layout(set = 1, binding = 0) uniform sampler2D luma_b;
layout(set = 1, binding = 1) uniform sampler2D chroma_b;
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 frag;
vec3 nv12_fx(float y, vec2 c) {
    float yf = (y - 16.0 / 255.0) * (255.0 / 219.0);
    float u = c.x - 0.5;
    float v = c.y - 0.5;
    return clamp(vec3(yf + 1.5748 * v, yf - 0.1873 * u - 0.4681 * v, yf + 1.8556 * u), 0.0, 1.0);
}
bool fill_oob(vec2 uv) {
    return u_fill == 1 && (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0))));
}
vec2 fill_wrap(vec2 uv) {
    return u_fill == 2 ? fract(uv) : uv;
}
vec4 texA(vec2 p) {
    vec2 uv = clamp(p, vec2(0.0), vec2(1.0)) * u_uv_a.xy + u_uv_a.zw;
    if (fill_oob(uv)) return vec4(0.0, 0.0, 0.0, 1.0);
    uv = fill_wrap(uv);
    if (u_rgba_a == 1) return texture(luma_a, uv);
    return vec4(nv12_fx(texture(luma_a, uv).r, texture(chroma_a, uv).rg), 1.0);
}
vec4 texB(vec2 p) {
    vec2 uv = clamp(p, vec2(0.0), vec2(1.0)) * u_uv_b.xy + u_uv_b.zw;
    if (fill_oob(uv)) return vec4(0.0, 0.0, 0.0, 1.0);
    uv = fill_wrap(uv);
    if (u_rgba_b == 1) return texture(luma_b, uv);
    return vec4(nv12_fx(texture(luma_b, uv).r, texture(chroma_b, uv).rg), 1.0);
}
float vk_hash1(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}
vec2 vk_hash2(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}
";

const ENVIRONMENT_UNIFORM: &str = "uniform sampler2D u_studio_environment;";
const VK_ENVIRONMENT_HEADER: &str = "
layout(set = 2, binding = 0) uniform StudioPalette { vec4 studio_palette[4]; };
layout(set = 2, binding = 1) uniform sampler2D u_studio_environment;
#define u_studio_surface studio_palette[0].rgb
#define u_studio_surface_variant studio_palette[1].rgb
#define u_studio_primary_container studio_palette[2].rgb
#define u_studio_secondary_container studio_palette[3].rgb
";

// skwd-paper drawing.rs: the markers effect_frag_vk replaces (drawing itself is not built).
const DRAWING_PAPER_START: f32 = 0.08;
const DRAWING_BUILD_END: f32 = 0.64;
const DRAWING_PAPER_MARKER: &str = "DRAWING_PAPER_START";
const DRAWING_BUILD_MARKER: &str = "DRAWING_BUILD_END";

fn desin_hashes(body: &str) -> String {
    let two = regex_lite::Regex::new(
        r"fract\(sin\(vec2\(dot\((\w[\w.]*),\s*vec2\([\d.]+,\s*[\d.]+\)\),\s*dot\(\w[\w.]*,\s*vec2\([\d.]+,\s*[\d.]+\)\)\)\)\s*\*\s*[\d.]+\)",
    )
    .unwrap();
    let body = two.replace_all(body, "vk_hash2($1)");
    let one = regex_lite::Regex::new(
        r"fract\(sin\(dot\((\w+)(?:\.xy)?\s*,\s*vec2\([\d.]+\s*,\s*[\d.]+\)\)\)\s*\*\s*[\d.]+\)",
    )
    .unwrap();
    one.replace_all(&body, "vk_hash1($1)").into_owned()
}

fn effect_frag_vk(gl_src: &str) -> String {
    let mut body = String::new();
    let mut skip_fn = false;
    for line in gl_src.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#version") || trimmed.starts_with("uniform ") {
            continue;
        }
        if trimmed == "in vec2 v_uv;" || trimmed == "out vec4 frag;" {
            continue;
        }
        if trimmed.starts_with("vec4 sample_thumb(") {
            skip_fn = true;
            continue;
        }
        if skip_fn {
            if trimmed == "}" {
                skip_fn = false;
            }
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }
    let body = body
        .replace("texture(u_tex_old,", "texA(")
        .replace("texture(u_tex_new,", "texB(")
        .replace("sample_thumb(idx, mrp)", "texB(mrp)")
        .replace("u_thumb_count", "0");
    let body = desin_hashes(&body)
        .replace(DRAWING_BUILD_MARKER, &DRAWING_BUILD_END.to_string())
        .replace(DRAWING_PAPER_MARKER, &DRAWING_PAPER_START.to_string());
    let environment = if gl_src.contains(ENVIRONMENT_UNIFORM) { VK_ENVIRONMENT_HEADER } else { "" };
    format!("{VK_EFFECT_HEADER}{environment}{body}")
}

// ---------------------------------------------------------------------------
// skwd-paper's sand composer (sand.rs), Vulkan450 dialect, byte-identical strings.
// ---------------------------------------------------------------------------

const GL_VERT_PROLOG: &str = "#version 330 core
uniform float u_progress;
uniform vec2 u_res;
uniform int u_style;
uniform int u_pid_base;
out vec2 v_uv;
out float v_alpha;
out float v_bright;
out float v_mix;
";

const VK_VERT_PROLOG: &str = "#version 450
layout(push_constant) uniform PC {
    vec2 u_res;
    float u_progress;
    int u_style;
    int u_pid_base;
    int u_fill;
    vec4 u_uv_a;
    vec4 u_uv_b;
};
layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_alpha;
layout(location = 2) out float v_bright;
layout(location = 3) out float v_mix;
";

fn sand_grain_vert_vk(gl: &str) -> String {
    let body = gl.strip_prefix(GL_VERT_PROLOG).expect("sand_grain.vert prolog drifted from the composer");
    let body = body
        .replace("gl_VertexID", "gl_VertexIndex")
        // GL NDC Y points up; a positive-height Vulkan viewport points it down.
        .replace("1.0 - world8.y / u_res.y * 2.0", "world8.y / u_res.y * 2.0 - 1.0")
        .replace("1.0 - worldN.y / u_res.y * 2.0", "worldN.y / u_res.y * 2.0 - 1.0")
        .replace("1.0 - world.y / u_res.y * 2.0", "world.y / u_res.y * 2.0 - 1.0");
    format!("{VK_VERT_PROLOG}{body}")
}

fn sand_grain_point_vert_vk(gl: &str) -> String {
    sand_grain_vert_vk(gl)
        .replace("int pid = gl_VertexIndex / 6 + u_pid_base;", "int pid = gl_VertexIndex + u_pid_base;")
        .replace("vec2 off = offs[corner];", "vec2 off = vec2(0.0);\n    gl_PointSize = 1.0;")
        .replace(
            "vec2 size8 = u_res / vec2(float(GW), float(GH)) * 1.15;",
            "vec2 size8 = u_res / vec2(float(GW), float(GH)) * 1.15;\n        gl_PointSize = max(size8.x, size8.y);",
        )
        .replace(
            "vec2 sizeN = u_res / vec2(float(GW), float(GH)) * 1.15 * mix(1.0, psize, form);",
            "vec2 sizeN = u_res / vec2(float(GW), float(GH)) * 1.15 * mix(1.0, psize, form);\n        gl_PointSize = max(sizeN.x, sizeN.y);",
        )
        .replace(
            "vec2 size = u_res / vec2(float(GW), float(GH)) * 1.15;",
            "vec2 size = u_res / vec2(float(GW), float(GH)) * 1.15;\n    gl_PointSize = max(size.x, size.y);",
        )
}

fn sand_grain_point_frag_vk(vk: &str) -> String {
    vk.replace(
        "vec2 uv = clamp(v_uv, vec2(0.0), vec2(1.0));",
        "vec2 uv = clamp(v_uv + (gl_PointCoord - 0.5) * vec2(1.15 / 1920.0, 1.15 / 1080.0), vec2(0.0), vec2(1.0));",
    )
}

// ---------------------------------------------------------------------------
// Project Night Sky's edits for Direct3D 11: declarations and entry wrappers only.
// ---------------------------------------------------------------------------

/// A sand pass that draws two pictures at once: the side a live wallpaper
/// takes (pushed as `u_rgba_a` or `u_rgba_b` 2) black in the first and white
/// in the second. What it draws is skwd's own code run for each, so each is
/// what that side's one-pixel picture gives; the grains, most of sand's work,
/// are moved once.
fn sand_pair(vk: &str) -> String {
    let s = rep(vk, "layout(location = 0) out vec4 frag;", "layout(location = 0) out vec4 frag_dark;\nlayout(location = 1) out vec4 frag_light;\nvec4 frag;\nfloat live;");
    let s = rep(&s, "    if (u_rgba_a == 1) {", "    if (u_rgba_a == 2) {\n        return vec3(live);\n    }\n    if (u_rgba_a == 1) {");
    let s = rep(&s, "    if (u_rgba_b == 1) {", "    if (u_rgba_b == 2) {\n        return vec3(live);\n    }\n    if (u_rgba_b == 1) {");
    let s = rep(&s, "void main() {", "void shade() {");
    format!("{s}void main() {{\n    live = 0.0;\n    shade();\n    frag_dark = frag;\n    live = 1.0;\n    shade();\n    frag_light = frag;\n}}\n")
}

/// `str::replace` that insists the pattern is there, so a drift fails the build.
fn rep(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "pattern not found: {from:?}");
    src.replace(from, to)
}

/// Register layout (set 0 throughout; build.rs maps each binding to a register):
/// b0 the push constants, b1 the studio palette; t0/s0 luma_a, t1/s1 chroma_a,
/// t2/s2 luma_b, t3/s3 chroma_b, t4/s4 the studio environment.
const SAMPLERS: [(&str, u32); 6] =
    [("luma_a", 2), ("chroma_a", 4), ("luma_b", 6), ("chroma_b", 8), ("u_studio_environment", 10), ("src", 2)];

fn d3d_declarations(src: &str) -> String {
    let mut s = src.to_string();
    if s.contains("layout(push_constant) uniform PC") {
        s = s.replace("layout(push_constant) uniform PC", "layout(std140, set = 0, binding = 0) uniform PC");
    }
    s = s.replace(
        "layout(set = 2, binding = 0) uniform StudioPalette",
        "layout(std140, set = 0, binding = 1) uniform StudioPalette",
    );
    let mut out = String::with_capacity(s.len() + 512);
    let mut used = Vec::new();
    for line in s.lines() {
        if let Some(at) = line.find("uniform sampler2D ") {
            let name = line[at + "uniform sampler2D ".len()..].trim_end_matches(';').trim();
            let binding = SAMPLERS
                .iter()
                .find(|(n, _)| *n == name)
                .unwrap_or_else(|| panic!("no register for sampler {name}"))
                .1;
            writeln!(out, "layout(set = 0, binding = {binding}) uniform texture2D {name}_t;").unwrap();
            writeln!(out, "layout(set = 0, binding = {}) uniform sampler {name}_s;", binding + 1).unwrap();
            used.push(name.to_string());
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    for name in used {
        for f in ["texture", "texelFetch", "textureSize", "textureLod"] {
            out = out.replace(&format!("{f}({name},"), &format!("{f}(sampler2D({name}_t, {name}_s),"));
        }
    }
    out
}

fn d3d_fragment(vk: &str) -> String {
    hoist_global_initialisers(&d3d_declarations(vk))
}

/// A global (not `const`) with an initialiser, such as circle-crop's
/// `float s = pow(2.0 * abs(u_progress - 0.5), 3.0);`: glslang, which compiles
/// skwd's shaders, runs the initialiser at the start of `main`; naga's GLSL
/// front end would silently leave it zero. So the assignment moves into `main`,
/// in source order.
fn hoist_global_initialisers(src: &str) -> String {
    let global = regex_lite::Regex::new(r"^((?:float|vec[234]|int|ivec[234]|uint|bool|mat[234]) \w+) = (.+);$").unwrap();
    let mut out = String::with_capacity(src.len());
    let mut moved = String::new();
    for line in src.lines() {
        match global.captures(line) {
            Some(c) => {
                writeln!(out, "{};", &c[1]).unwrap();
                let name = c[1].rsplit(' ').next().unwrap();
                writeln!(moved, "    {name} = {};", &c[2]).unwrap();
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if moved.is_empty() { out } else { rep(&out, "void main() {\n", &format!("void main() {{\n{moved}")) }
}

/// skwd's vertex shaders target Vulkan, whose NDC Y points down; Direct3D's points up.
fn d3d_vertex(vk: &str) -> String {
    let s = rep(&d3d_declarations(vk), "void main() {", "void vk_main() {");
    format!("{s}void main() {{\n    vk_main();\n    gl_Position.y = -gl_Position.y;\n}}\n")
}

/// skwd draws each grain as a point of `gl_PointSize` pixels; Direct3D 11 has
/// no point size, so each becomes an instanced 4-vertex strip covering the same
/// square, with the point coordinate (0,0 top left) as `v_pc`. The grain id
/// comes from the instance (`u_pid_base` + instance, as skwd's vertex index from
/// 0). The per-grain outputs are flat, constant over the point as in Vulkan.
///
/// Two details are measured, not from a spec: against the reference renders
/// (skwd's GLSL on an NVIDIA rasteriser) points cover pixels as squares whose
/// side is the point size rounded down to 1/32 px (1.15 px grains are 1.125 px;
/// at 1920×1080, 2560×1440 and 2560×1600 this takes sand from 97.5% of pixels
/// within ±2 to 99.99%), and a point partly off screen still draws its visible
/// part.
fn d3d_grain_vertex(vk: &str) -> String {
    let s = d3d_declarations(vk);
    let s = rep(&s, "int pid = gl_VertexIndex + u_pid_base;", "int pid = int(gl_InstanceIndex) + u_pid_base;");
    let s = rep(&s, "int corner = gl_VertexIndex % 6;", "int corner = 0;");
    let s = rep(&s, "layout(location = 3) out float v_mix;\n", "layout(location = 3) out float v_mix;\nlayout(location = 4) out vec2 v_pc;\nfloat g_point_size = 1.0;\n");
    let s = s.replace("gl_PointSize", "g_point_size");
    let s = flat(&s, "out");
    let s = rep(&s, "void main() {", "void vk_main() {");
    format!(
        "{s}void main() {{
    vk_main();
    vec4 p = gl_Position;
    vec2 corner = vec2(float(int(gl_VertexIndex) & 1), float((int(gl_VertexIndex) >> 1) & 1));
    float side = floor(g_point_size * 32.0) / 32.0;
    p.xy += (corner * 2.0 - 1.0) * side / u_res * p.w;
    v_pc = corner;
    gl_Position = vec4(p.x, -p.y, p.z, p.w);
}}
"
    )
}

fn d3d_grain_fragment(vk: &str) -> String {
    let s = d3d_declarations(vk);
    let s = rep(&s, "layout(location = 3) in float v_mix;\n", "layout(location = 3) in float v_mix;\nlayout(location = 4) in vec2 v_pc;\n");
    let s = rep(&s, "gl_PointCoord", "v_pc");
    flat(&s, "in")
}

fn flat(s: &str, dir: &str) -> String {
    let mut s = s.to_string();
    for (loc, ty, name) in [(0, "vec2", "v_uv"), (1, "float", "v_alpha"), (2, "float", "v_bright"), (3, "float", "v_mix")] {
        s = rep(
            &s,
            &format!("layout(location = {loc}) {dir} {ty} {name};"),
            &format!("layout(location = {loc}) flat {dir} {ty} {name};"),
        );
    }
    s
}

/// naga's GLSL front end takes no sampler as a function argument; skwd's blit
/// only ever passes its one picture, so `filtered` reads it directly.
fn d3d_fade_fragment(vk: &str) -> String {
    let s = rep(vk, "vec4 filtered(sampler2D source, vec2 uv, float radius) {", "vec4 filtered(vec2 uv, float radius) {");
    let s = rep(&s, "texture(source,", "texture(src,");
    let s = rep(&s, "filtered(src, uv, radius)", "filtered(uv, radius)");
    d3d_declarations(&s)
}

// ---------------------------------------------------------------------------
// naga and D3DCompile.
// ---------------------------------------------------------------------------

fn to_hlsl(module: &naga::Module, info: &naga::valid::ModuleInfo, stage: naga::ShaderStage) -> Result<String, String> {
    let mut binding_map = hlsl::BindingMap::default();
    let target = |register: u32| hlsl::BindTarget { space: 0, register, binding_array_size: None, dynamic_storage_buffer_offsets_index: None, restrict_indexing: false };
    binding_map.insert(naga::ResourceBinding { group: 0, binding: 0 }, target(0));
    binding_map.insert(naga::ResourceBinding { group: 0, binding: 1 }, target(1));
    for slot in 0..5u32 {
        // Texture t<slot> and sampler s<slot> (the sampler's register is its index, made a register by hlsl_fixup).
        binding_map.insert(naga::ResourceBinding { group: 0, binding: 2 + slot * 2 }, target(slot));
        binding_map.insert(naga::ResourceBinding { group: 0, binding: 3 + slot * 2 }, target(slot));
    }
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_0,
        binding_map,
        // Only the sampler index buffer goes unmapped, and hlsl_fixup removes it.
        fake_missing_bindings: true,
        force_loop_bounding: false,
        ..Default::default()
    };
    let pipeline = hlsl::PipelineOptions { entry_point: Some((stage, "main".to_string())), multisampled: false };
    let mut out = String::new();
    let mut w = hlsl::Writer::new(&mut out, &options, &pipeline);
    let refl = w.write(module, info, None).map_err(|e| format!("hlsl: {e:?}"))?;
    let name = refl.entry_point_names.into_iter().flatten().next().ok_or("no entry point")?;
    Ok(out.replace(&format!(" {name}("), " main("))
}

/// naga writes samplers as a Direct3D 12 heap indexed through a buffer in
/// `space255`, which Shader Model 5.0 refuses: each becomes a plain
/// `SamplerState x : register(sK)`. Every `Sample` becomes `SampleLevel` 0:
/// the pictures have one mip level and both filters are linear, so the result
/// is the same and no derivative is needed.
fn hlsl_fixup(h: &str) -> String {
    let mut out = String::with_capacity(h.len());
    let decl = regex_lite::Regex::new(r"^static const SamplerState (\w+) = nagaSamplerHeap\[nagaGroup0SamplerIndexArray\[(\d+)\]\];$").unwrap();
    for line in h.lines() {
        let t = line.trim_start();
        if t.starts_with("SamplerState nagaSamplerHeap") || t.starts_with("SamplerComparisonState nagaComparisonSamplerHeap") || (t.starts_with("StructuredBuffer<uint> nagaGroup") && t.contains("SamplerIndexArray")) {
            continue;
        }
        if let Some(c) = decl.captures(t) {
            writeln!(out, "SamplerState {} : register(s{});", &c[1], &c[2]).unwrap();
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    assert!(!out.contains("nagaSamplerHeap"), "a sampler was not rewritten");
    let mut s = out;
    while let Some(at) = s.find(".Sample(") {
        // Find the call's closing parenthesis, nesting counted.
        let open = at + ".Sample(".len();
        let mut depth = 1;
        let mut close = open;
        for (i, c) in s[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                close = open + i;
                break;
            }
        }
        assert!(depth == 0, "unbalanced Sample call");
        let args = s[open..close].to_string();
        s.replace_range(at..close + 1, &format!(".SampleLevel({args}, 0.0)"));
    }
    s.replace(", space0)", ")")
}
