//! The starter scenes, as one HLSL source: a full-screen triangle and one
//! pixel shader per scene. Every scene draws only from the frame constants
//! (theme colours, time, the sun, the PC's state), so a scene is cheap: no
//! textures, no history. "Ink in water" is a domain-warped field rather than
//! a fluid simulation, for the same reason.

/// (id, name, pixel shader entry).
pub const SCENES: [(&str, &str, &str); 6] = [
    ("mesh", "Breathing gradient mesh", "ps_mesh"),
    ("aurora", "Aurora curtains", "ps_aurora"),
    ("sun", "Solar sky", "ps_sun"),
    ("ink", "Ink in water", "ps_ink"),
    ("synth", "Synthwave grid", "ps_synth"),
    ("hud", "Tactical HUD", "ps_hud"),
];

pub fn entry(id: &str) -> Option<&'static str> {
    SCENES.iter().find(|s| s.0 == id).map(|s| s.2)
}

/// The frame constants, laid out as the shader's `Frame`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub size: [f32; 2],
    pub time: f32,
    /// The scene's knob, 0–1 (speed, turbulence…; 0.5 is as designed).
    pub knob: f32,
    pub screen: [f32; 4],
    pub ink: [f32; 4],
    pub accent: [f32; 4],
    pub signal: [f32; 4],
    pub cool: [f32; 4],
    pub grain: f32,
    pub scanlines: f32,
    pub seed: f32,
    pub snap: f32,
    /// Degrees above the horizon, and from north.
    pub sun_alt: f32,
    pub sun_az: f32,
    /// 0–1.
    pub cpu: f32,
    /// 0–1, or below 0 with no battery.
    pub battery: f32,
    pub hours: f32,
    pub minutes: f32,
    pub seconds: f32,
    pub charging: f32,
}

/// `#rrggbb` as linear-ish floats (the swapchain isn't sRGB, so colours go
/// through as written).
pub fn colour(hex: &str) -> Option<[f32; 4]> {
    let h = hex.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([((n >> 16) & 255) as f32 / 255.0, ((n >> 8) & 255) as f32 / 255.0, (n & 255) as f32 / 255.0, 1.0])
}

pub const SOURCE: &str = r#"
cbuffer Frame : register(b0) {
    float2 size; float time; float knob;
    float4 c_screen; float4 c_ink; float4 c_accent; float4 c_signal; float4 c_cool;
    float grain; float scanlines; float seed; float snap;
    float sun_alt; float sun_az; float cpu; float battery;
    float hours; float minutes; float seconds; float charging;
};

struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; };

V vs(uint id : SV_VertexID) {
    V o;
    float2 p = float2((id << 1) & 2, id & 2);
    o.uv = p;
    o.pos = float4(p * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

static const float TAU = 6.2831853;

float hash(float2 p) { p = frac(p * float2(123.34, 456.21) + seed); p += dot(p, p + 45.32); return frac(p.x * p.y); }
float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    float2 u = f * f * (3 - 2 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), u.x), lerp(hash(i + float2(0, 1)), hash(i + 1), u.x), u.y);
}
float fbm(float2 p) {
    float v = 0, a = 0.5;
    [unroll] for (int i = 0; i < 5; i++) { v += a * noise(p); p = mul(float2x2(1.6, 1.2, -1.2, 1.6), p); a *= 0.5; }
    return v;
}
// Pixels as a share of the short side, centred, y up.
float2 frame_uv(float2 uv) {
    float2 p = (uv - 0.5) * size / min(size.x, size.y);
    return float2(p.x, -p.y);
}
float speed() { return lerp(0.25, 2.0, knob); }
float3 finish(float3 c, float2 uv) {
    float2 px = uv * size;
    // Film grain moves with time (held when snapped), scanlines stay put.
    c += (hash(px + frac(time * 7.13)) - 0.5) * grain * 0.18;
    c *= 1 - scanlines * 0.35 * step(0.5, frac(px.y * 0.5));
    // A little dither against banding in dark gradients.
    c += (hash(px.yx + 0.37) - 0.5) / 255;
    return saturate(c);
}
float3 stars(float2 p, float dense) {
    float2 g = floor(p * 90), f = frac(p * 90) - 0.5;
    float h = hash(g);
    float s = step(1 - dense, h) * smoothstep(0.12, 0, length(f + (hash(g + 3.1) - 0.5) * 0.6));
    return s * (0.6 + 0.4 * sin(time * (1 + h * 3) + h * TAU)) * c_ink.rgb;
}

float4 ps_mesh(V v) : SV_Target {
    float2 p = frame_uv(v.uv);
    float t = time * 0.12 * speed();
    float3 cols[4] = { c_accent.rgb, c_cool.rgb, c_signal.rgb, lerp(c_screen.rgb, c_cool.rgb, 0.35) };
    float3 c = 0; float wsum = 0;
    [unroll] for (int i = 0; i < 4; i++) {
        float a = t * (0.7 + i * 0.23) + i * 1.7 + seed;
        float2 q = float2(cos(a), sin(a * 1.3)) * float2(0.55, 0.38) + float2(sin(t + i), cos(t * 0.8 + i)) * 0.12;
        float d = length(p - q);
        float w = 1 / (0.02 + d * d * (2.2 + sin(t * 2 + i) * 0.6));
        c += cols[i] * w; wsum += w;
    }
    c /= wsum;
    // Breathing: the whole field dims and swells slowly, kept dark under icons.
    float breathe = 0.5 + 0.5 * sin(time * 0.35 * speed());
    c = lerp(c_screen.rgb, c, 0.42 + 0.12 * breathe);
    c *= 1 - 0.35 * dot(p, p);
    return float4(finish(c, v.uv), 1);
}

float4 ps_aurora(V v) : SV_Target {
    float2 p = frame_uv(v.uv);
    float t = time * 0.05 * speed();
    float3 sky = lerp(c_screen.rgb * 1.6, c_screen.rgb * 0.5, saturate(p.y + 0.5));
    float3 c = sky + stars(p * 0.7, 0.012) * 0.6;
    [unroll] for (int i = 0; i < 3; i++) {
        float k = i / 3.0;
        float x = p.x * (1.4 + k) + t * (1 + k) + i * 3.1;
        float y0 = -0.14 + 0.16 * k + 0.16 * (fbm(float2(x * 0.6, t + i)) - 0.5);
        float band = exp(-pow(max(p.y - y0, 0) * (5 - k * 2), 2)) * smoothstep(-0.04, 0.02, p.y - y0);
        float rays = 0.55 + 0.45 * fbm(float2(x * 6, p.y * 0.8 - t * 3));
        float3 col = lerp(c_cool.rgb, c_accent.rgb, k * 0.8 + 0.2 * sin(x));
        c += col * band * rays * (0.55 - k * 0.12);
    }
    c *= 0.85;
    // Hills, with the sky's glow caught on still water in front of them.
    float hill = -0.3 + 0.05 * fbm(float2(p.x * 2.5 + seed * 7, 2.0));
    float3 glow = lerp(c_cool.rgb, c_accent.rgb, 0.25) * 0.18;
    if (p.y < hill) {
        float w = -0.36;
        c = c_screen.rgb * 0.7;
        if (p.y < w) {
            float depth = w - p.y;
            float shimmer = 0.6 + 0.4 * noise(float2(p.x * 40, p.y * 200 + time * 0.8));
            c += glow * exp(-depth * 6) * shimmer;
        }
    }
    return float4(finish(c, v.uv), 1);
}

float4 ps_sun(V v) : SV_Target {
    float2 p = frame_uv(v.uv);
    float alt = sun_alt / 90; // -1..1
    float day = smoothstep(-0.12, 0.25, alt);
    float dusk = exp(-pow(alt * 6, 2));
    // East on the left, west on the right, south in the middle.
    float sx = clamp((sun_az - 180) / 120, -1.2, 1.2) * 0.6 * size.x / min(size.x, size.y);
    float2 sp = float2(sx, -0.25 + alt * 0.9);
    float h = saturate(p.y + 0.5);
    float3 night = lerp(c_screen.rgb * 1.4, c_screen.rgb * 0.4, h);
    float3 dayc = lerp(lerp(c_cool.rgb, float3(1, 1, 1), 0.35) * 0.75, c_cool.rgb * 0.45, h);
    float3 c = lerp(night, dayc, day);
    float horizon = exp(-pow((p.y + 0.25) * 7, 2));
    c += lerp(c_accent.rgb, c_signal.rgb, 0.4) * horizon * (dusk * 0.9 + day * 0.15);
    float d = length(p - sp);
    c += lerp(c_accent.rgb, float3(1, 0.97, 0.9), day) * (smoothstep(0.06, 0.05, d) + 0.25 * exp(-d * 6)) * smoothstep(-0.3, -0.24, sp.y);
    c += stars(p, 0.01) * (1 - day) * smoothstep(-0.25, 0, p.y);
    // Ground below the horizon.
    float g = smoothstep(-0.245, -0.255, p.y + 0.02 * fbm(float2(p.x * 4 + seed, 0)));
    float3 ground = lerp(c_screen.rgb * 0.8, lerp(c_screen.rgb, c_cool.rgb, 0.18), day);
    ground += lerp(c_accent.rgb, c_signal.rgb, 0.4) * dusk * 0.12 * exp((p.y + 0.25) * 6);
    c = lerp(c, ground, g);
    return float4(finish(c, v.uv), 1);
}

float4 ps_ink(V v) : SV_Target {
    float2 p = frame_uv(v.uv) * 2.2;
    float t = time * 0.06 * speed();
    float turb = lerp(1.5, 5.5, knob);
    float2 q = float2(fbm(p + float2(0, t)), fbm(p + float2(5.2, 1.3) - t));
    float2 r = float2(fbm(p + turb * q + float2(1.7, 9.2) + t * 0.7), fbm(p + turb * q + float2(8.3, 2.8) - t * 0.5));
    float f = fbm(p + turb * r);
    float3 c = c_screen.rgb * 1.2;
    c = lerp(c, c_cool.rgb * 0.55, smoothstep(0.35, 0.8, f) * 0.8);
    c = lerp(c, c_accent.rgb * 0.7, smoothstep(0.55, 0.95, length(q)) * 0.55);
    c = lerp(c, c_signal.rgb * 0.6, smoothstep(0.7, 1.0, r.x) * 0.35);
    c *= 0.65 + 0.45 * f;
    return float4(finish(c, v.uv), 1);
}

float4 ps_synth(V v) : SV_Target {
    float2 p = frame_uv(v.uv);
    float hz = -0.08;
    float t = time * 0.4 * speed();
    float3 c;
    if (p.y > hz) {
        float h = p.y - hz;
        c = lerp(lerp(c_signal.rgb, c_accent.rgb, 0.3) * 0.35, c_screen.rgb, saturate(h * 1.8));
        c += stars(p, 0.008) * smoothstep(0.1, 0.4, h);
        // The sun, cut by bands that widen towards the horizon.
        float2 sp = p - float2(0, hz + 0.2);
        float d = length(sp);
        float bands = step(0.5, frac((sp.y + t * 0.05) * 22)) + step(0.06, sp.y);
        float3 sunc = lerp(c_signal.rgb, c_accent.rgb, saturate(sp.y * 4 + 0.5));
        c = lerp(c, sunc, smoothstep(0.205, 0.2, d) * saturate(bands));
        c += sunc * exp(-d * 5) * 0.25;
        // Mountains.
        float m = hz + 0.05 + 0.08 * fbm(float2(p.x * 3 + seed, 1.0)) - 0.03 * abs(p.x);
        c = lerp(c, c_screen.rgb * 0.7, smoothstep(m + 0.002, m - 0.002, p.y));
    } else {
        float d = hz - p.y;
        float z = 0.25 / max(d, 0.001);
        float2 g = float2(p.x * z, z + t);
        float2 w = abs(frac(g) - 0.5) / fwidth(g);
        float grid = 1 - saturate(min(w.x, w.y));
        c = c_screen.rgb * 0.8 + c_cool.rgb * grid * saturate(d * 4) * 0.9;
        c += c_accent.rgb * exp(-d * 18) * 0.35;
    }
    return float4(finish(c, v.uv), 1);
}

// Seven-segment digit d at p (cell 0..1 x 0..1.8).
float seg(float2 p, float2 a, float2 b) {
    float2 pa = p - a, ba = b - a;
    float h = saturate(dot(pa, ba) / dot(ba, ba));
    return smoothstep(0.09, 0.05, length(pa - ba * h));
}
float digit(float2 p, int d) {
    // Segments a..g as bits.
    static const int MAP[10] = { 0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F };
    int m = MAP[clamp(d, 0, 9)];
    float v = 0;
    if (m & 1) v = max(v, seg(p, float2(0.1, 1.7), float2(0.9, 1.7)));
    if (m & 2) v = max(v, seg(p, float2(0.9, 1.7), float2(0.9, 0.9)));
    if (m & 4) v = max(v, seg(p, float2(0.9, 0.9), float2(0.9, 0.1)));
    if (m & 8) v = max(v, seg(p, float2(0.1, 0.1), float2(0.9, 0.1)));
    if (m & 16) v = max(v, seg(p, float2(0.1, 0.9), float2(0.1, 0.1)));
    if (m & 32) v = max(v, seg(p, float2(0.1, 1.7), float2(0.1, 0.9)));
    if (m & 64) v = max(v, seg(p, float2(0.1, 0.9), float2(0.9, 0.9)));
    return v;
}
float ring(float r, float at, float w) { return smoothstep(w, 0, abs(r - at)); }
float arc_of(float a, float from, float share) { float x = frac((a - from) / TAU); return step(x, share); }

float4 ps_hud(V v) : SV_Target {
    float2 p = frame_uv(v.uv);
    float px = 1 / min(size.x, size.y);
    float3 c = c_screen.rgb;
    // A faint grid.
    float2 g = abs(frac(p * 12) - 0.5) / (px * 12);
    c += c_cool.rgb * (1 - saturate(min(g.x, g.y))) * 0.05;
    float r = length(p), a = atan2(p.y, p.x);
    // Rings and ticks, slowly turning.
    float spin = time * 0.15 * speed();
    float ticks = step(0.85, frac((a + spin) / TAU * 72)) * ring(r, 0.26, 0.01);
    c += c_cool.rgb * (ring(r, 0.23, px * 1.5) * 0.6 + ring(r, 0.29, px * 1.2) * 0.35 + ticks * 0.5);
    // The radar sweep.
    float sw = frac((a - time * 0.6 * speed()) / TAU);
    c += c_cool.rgb * pow(1 - sw, 8) * step(r, 0.23) * 0.25;
    // CPU (left) and battery (right) gauges.
    float2 lp = p - float2(-0.62, 0), rp = p - float2(0.62, 0);
    float lr = length(lp), la = atan2(lp.y, lp.x);
    float rr = length(rp), ra = atan2(rp.y, rp.x);
    float3 cpuc = lerp(c_cool.rgb, c_signal.rgb, step(0.85, cpu));
    c += c_cool.rgb * ring(lr, 0.14, px * 1.2) * 0.4;
    c += cpuc * ring(lr, 0.12, 0.01) * arc_of(-la, -2.4, cpu * 0.75);
    if (battery >= 0) {
        float3 batc = battery < 0.2 && charging < 0.5 ? c_signal.rgb : c_accent.rgb;
        c += c_accent.rgb * ring(rr, 0.14, px * 1.2) * 0.4;
        c += batc * ring(rr, 0.12, 0.01) * arc_of(-ra, -2.4, battery * 0.75);
    }
    // The clock, HH:MM, above the rings.
    float2 cp = (p - float2(-0.147, 0.335)) / 0.06;
    int hh = (int)hours, mm = (int)minutes;
    float d = 0;
    d = max(d, digit(cp, hh / 10));
    d = max(d, digit(cp - float2(1.2, 0), hh % 10));
    d = max(d, digit(cp - float2(2.7, 0), mm / 10));
    d = max(d, digit(cp - float2(3.9, 0), mm % 10));
    float colon = smoothstep(0.1, 0.06, length(cp - float2(2.35, 0.55))) + smoothstep(0.1, 0.06, length(cp - float2(2.35, 1.25)));
    colon *= step(0.5, frac(seconds / 2) + 0.5 * (1 - snap));
    c += c_accent.rgb * (d + colon) * 0.9;
    // A seconds bar under the clock.
    float2 bp = p - float2(-0.147, 0.315);
    c += c_accent.rgb * step(0, bp.x) * step(bp.x, 0.294 * seconds / 60) * step(abs(bp.y), px * 2) * 0.7;
    c *= 1 - 0.3 * dot(p, p);
    return float4(finish(c, v.uv), 1);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_is_laid_out_as_the_shader_reads_it() {
        assert_eq!(size_of::<Frame>(), 144);
        assert_eq!(size_of::<Frame>() % 16, 0);
    }

    #[test]
    fn every_scene_has_an_entry_in_the_source() {
        for (id, _, e) in SCENES {
            assert!(SOURCE.contains(&format!("float4 {e}(V v)")), "{id}");
            assert_eq!(entry(id), Some(e));
        }
        assert_eq!(entry("nope"), None);
        assert_eq!(colour("#ff8000"), Some([1.0, 128.0 / 255.0, 0.0, 1.0]));
        assert_eq!(colour("ff8000"), None);
    }
}
