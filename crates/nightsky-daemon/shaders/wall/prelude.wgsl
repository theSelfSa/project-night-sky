// Project Night Sky's wallpaper transitions: one source for Direct3D 11 (HLSL SM 5.0,
// compiled when Project Night Sky is built) and Settings' WebGL2 preview (GLSL ES 3.00).
//
// Bindings as gl-transitions: uniforms b0, sampler s1, from t2, to t3;
// then each picture's subject mask, t4 (from) and t5 (to), when it has one.
// Rules: textureSampleLevel only; output premultiplied; no resolution
// uniform. Each transition writes `fn transition(uv) -> Mix`; the entry
// point here draws exactly the old picture at progress 0 and exactly the
// new one at 1, so every transition keeps that contract.
//
// Space: `uv` runs 0..1 across this screen. `canvas_at(uv)` is the same
// point in the virtual desktop (every screen together), in units of the
// canvas height, so one iris or wave crosses every screen without a seam.

struct Uniforms {
    // progress (eased, maybe stepped), screen width / height, seed, seconds since the start
    head: vec4<f32>,
    // where each picture sits on this screen (fractions: x, y, w, h)
    from_place: vec4<f32>,
    to_place: vec4<f32>,
    // the colour round each picture (Fit, Centre), premultiplied
    from_fill: vec4<f32>,
    to_fill: vec4<f32>,
    // this screen in the canvas (fractions of the canvas: x, y, w, h)
    screen: vec4<f32>,
    // canvas width and height in pixels; judder (pixels); island form (0 clamp, 1 shutter, 2 elbow, 3 vee)
    canvas: vec4<f32>,
    // origin (canvas fractions), axis (a unit direction)
    origin: vec4<f32>,
    // glow (rgb, strength), edge (rgb, strength), flash (rgb, strength): straight colours
    tint: vec4<f32>,
    edge: vec4<f32>,
    flash: vec4<f32>,
    // own_from, own_to (1: Project Night Sky draws it; 0: it's live underneath), opacity, tiles (1 from, 2 to)
    own: vec4<f32>,
    // grain, scanlines, outline width (px), glitch
    look: vec4<f32>,
    // the old and new pictures have a subject mask (1) or not (0)
    masks: vec4<f32>,
    // the new picture's subject: centre (canvas fractions), spread (canvas heights), 1 when known
    subject: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var from_tex: texture_2d<f32>;
@group(0) @binding(3) var to_tex: texture_2d<f32>;
@group(0) @binding(4) var from_mask_tex: texture_2d<f32>;
@group(0) @binding(5) var to_mask_tex: texture_2d<f32>;

fn progress() -> f32 {
    return u.head.x;
}

fn ratio() -> f32 {
    return u.head.y;
}

fn seed() -> f32 {
    return u.head.z;
}

fn seconds() -> f32 {
    return u.head.w;
}

// A picture's colour at a point of the screen, placed as Windows places it.
fn placed(t: texture_2d<f32>, place: vec4<f32>, fill: vec4<f32>, tile: bool, uv: vec2<f32>) -> vec4<f32> {
    var p = (uv - place.xy) / max(place.zw, vec2<f32>(1e-6, 1e-6));
    if (tile) {
        p = fract(p);
    } else if (p.x < 0.0 || p.y < 0.0 || p.x > 1.0 || p.y > 1.0) {
        return fill;
    }
    return textureSampleLevel(t, samp, p, 0.0);
}

fn tiles(bit: f32) -> bool {
    return (u32(u.own.w) & u32(bit)) != 0u;
}

fn from_at(uv: vec2<f32>) -> vec4<f32> {
    return placed(from_tex, u.from_place, u.from_fill, tiles(1.0), uv);
}

fn to_at(uv: vec2<f32>) -> vec4<f32> {
    return placed(to_tex, u.to_place, u.to_fill, tiles(2.0), uv);
}

// How much of a picture's subject is at a point of the screen (0 to 1),
// placed as the picture is; 0 off the picture or with no mask.
fn subject_in(t: texture_2d<f32>, place: vec4<f32>, tile: bool, uv: vec2<f32>) -> f32 {
    var p = (uv - place.xy) / max(place.zw, vec2<f32>(1e-6, 1e-6));
    if (tile) {
        p = fract(p);
    } else if (p.x < 0.0 || p.y < 0.0 || p.x > 1.0 || p.y > 1.0) {
        return 0.0;
    }
    return textureSampleLevel(t, samp, p, 0.0).r;
}

fn has_from_mask() -> bool {
    return u.masks.x > 0.5;
}

fn has_to_mask() -> bool {
    return u.masks.y > 0.5;
}

fn from_subject(uv: vec2<f32>) -> f32 {
    if (!has_from_mask()) {
        return 0.0;
    }
    return subject_in(from_mask_tex, u.from_place, tiles(1.0), uv);
}

fn to_subject(uv: vec2<f32>) -> f32 {
    if (!has_to_mask()) {
        return 0.0;
    }
    return subject_in(to_mask_tex, u.to_place, tiles(2.0), uv);
}

// The canvas, in units of its height.
fn canvas_ratio() -> f32 {
    return u.canvas.x / max(u.canvas.y, 1.0);
}

fn canvas_at(uv: vec2<f32>) -> vec2<f32> {
    let c = u.screen.xy + uv * u.screen.zw;
    return vec2<f32>(c.x * canvas_ratio(), c.y);
}

fn origin() -> vec2<f32> {
    return vec2<f32>(u.origin.x * canvas_ratio(), u.origin.y);
}

fn axis() -> vec2<f32> {
    let a = u.origin.zw;
    if (dot(a, a) < 1e-6) {
        return vec2<f32>(1.0, 0.0);
    }
    return normalize(a);
}

// The new picture's subject centre, in canvas units (the origin without one).
fn subject_centre() -> vec2<f32> {
    if (u.subject.w < 0.5) {
        return origin();
    }
    return vec2<f32>(u.subject.x * canvas_ratio(), u.subject.y);
}

// The farthest any point of the canvas is from the origin.
fn reach() -> f32 {
    let o = origin();
    let w = canvas_ratio();
    let a = length(o);
    let b = length(o - vec2<f32>(w, 0.0));
    let c = length(o - vec2<f32>(0.0, 1.0));
    let d = length(o - vec2<f32>(w, 1.0));
    return max(max(a, b), max(c, d));
}

// The canvas spread along the axis: (lowest, highest) of dot(point, axis).
fn span() -> vec2<f32> {
    let ax = axis();
    let w = canvas_ratio();
    let a = 0.0;
    let b = dot(vec2<f32>(w, 0.0), ax);
    let c = dot(vec2<f32>(0.0, 1.0), ax);
    let d = dot(vec2<f32>(w, 1.0), ax);
    return vec2<f32>(min(min(a, b), min(c, d)), max(max(a, b), max(c, d)));
}

// One pixel, in canvas units.
fn px() -> f32 {
    return 1.0 / max(u.canvas.y, 1.0);
}

// Sine-free hash: the same on every GPU and in WebGL.
fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q = q + dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, w.x), mix(c, d, w.x), w.y);
}

// 0 .. 0.9375
fn fbm(p0: vec2<f32>) -> f32 {
    var p = p0;
    var v = 0.0;
    var a = 0.5;
    for (var k = 0; k < 4; k++) {
        v += a * vnoise(p);
        p = p * 2.0;
        a = a * 0.5;
    }
    return v;
}

// 0 at either end, 1 in the middle: decorations live only mid-way.
fn bell(p: f32) -> f32 {
    return clamp(4.0 * p * (1.0 - p), 0.0, 1.0);
}

// A soft step from 0 to 1 as x crosses edge, `w` wide.
fn soft(edge: f32, w: f32, x: f32) -> f32 {
    return smoothstep(edge - w, edge + w, x);
}

fn rot(v: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * v.x - s * v.y, s * v.x + c * v.y);
}

// Brightness of a premultiplied colour.
fn luma(c: vec4<f32>) -> f32 {
    return dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// A colour darkened (k 0) or kept (k 1); its alpha stays.
fn shade(c: vec4<f32>, k: f32) -> vec4<f32> {
    return vec4<f32>(c.rgb * k, c.a);
}

// An opaque straight colour.
fn solid(rgb: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// This screen's size in pixels.
fn screen_px() -> vec2<f32> {
    return max(u.canvas.xy * u.screen.zw, vec2<f32>(1.0, 1.0));
}

// A move in canvas units as a move in this screen's uv.
fn canvas_to_uv(d: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(d.x / max(u.screen.z * canvas_ratio(), 1e-6), d.y / max(u.screen.w, 1e-6));
}

// A point of the canvas as this screen's uv.
fn uv_of(c: vec2<f32>) -> vec2<f32> {
    let f = vec2<f32>(c.x / max(canvas_ratio(), 1e-6), c.y);
    return (f - u.screen.xy) / max(u.screen.zw, vec2<f32>(1e-6, 1e-6));
}

// What a transition gives back for one point: the old and new colours it
// wants there (they may be warped or shaded), how much of the new shows,
// and decoration added on top (premultiplied).
struct Mix {
    from_c: vec4<f32>,
    to_c: vec4<f32>,
    m: f32,
    deco: vec4<f32>,
}

fn plain(uv: vec2<f32>, m: f32) -> Mix {
    var r: Mix;
    r.from_c = from_at(uv);
    r.to_c = to_at(uv);
    r.m = m;
    r.deco = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    return r;
}

// A mask transition: the plain pictures, `m` of the new.
fn masked(uv: vec2<f32>, m: f32) -> Mix {
    return plain(uv, clamp(m, 0.0, 1.0));
}

// A straight colour as additive premultiplied light.
fn light(c: vec4<f32>, amount: f32) -> vec4<f32> {
    let a = clamp(amount * c.a, 0.0, 1.0);
    return vec4<f32>(c.rgb * a, 0.0);
}

// Film grain and scanlines, mid-way only.
fn overlays(uv: vec2<f32>, p: f32) -> vec4<f32> {
    let b = bell(p);
    let g = (hash21(uv * u.canvas.xy + vec2<f32>(seconds() * 61.0, seed())) - 0.5) * u.look.x * 0.25 * b;
    let line = select(0.0, 1.0, fract(uv.y * u.canvas.y * u.screen.w / 3.0) < 0.5);
    let s = -line * u.look.y * 0.18 * b;
    return vec4<f32>(vec3<f32>(g + s), 0.0);
}

fn compose(r: Mix) -> vec4<f32> {
    let own_from = u.own.x > 0.5;
    let own_to = u.own.y > 0.5;
    var c: vec4<f32>;
    if (own_from && own_to) {
        c = mix(r.from_c, r.to_c, r.m);
    } else if (own_to) {
        // The old picture is live underneath: only the new, as a mask.
        c = r.to_c * r.m;
    } else if (own_from) {
        // The new picture is live underneath: only the old, with a hole.
        c = r.from_c * (1.0 - r.m);
    } else {
        c = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let lit = c.rgb + r.deco.rgb;
    let a = clamp(max(c.a, r.deco.a), 0.0, 1.0);
    return vec4<f32>(clamp(lit, vec3<f32>(0.0), vec3<f32>(max(a, length(r.deco.rgb)))), a);
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// Full-screen triangle; uv (0,0) is the top left of the screen.
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}

@fragment
fn fs_main(v: VsOut) -> @location(0) vec4<f32> {
    let p = progress();
    var r: Mix;
    var extra = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    if (p <= 0.0) {
        r = plain(v.uv, 0.0);
    } else if (p >= 1.0) {
        r = plain(v.uv, 1.0);
    } else {
        r = transition(v.uv);
        extra = overlays(v.uv, p);
    }
    var c = compose(r);
    c = vec4<f32>(clamp(c.rgb + extra.rgb * c.a, vec3<f32>(0.0), vec3<f32>(c.a)), c.a);
    return c * u.own.z;
}
