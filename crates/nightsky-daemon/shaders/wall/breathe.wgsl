// Breathe: the old picture breathes in (a slow 3.5 % swell, its highlights
// lifting), and the new one breathes out from the same swell to rest,
// coming in where it is brightest first, and its subject (when its cutout
// is known) before the rest.
fn breathed(at_to: bool, uv: vec2<f32>, swell: f32) -> vec4<f32> {
    let o = origin();
    let c = canvas_at(uv);
    let at = uv_of(o + (c - o) / (1.0 + swell));
    if (at_to) {
        return to_at(at);
    }
    return from_at(at);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let inhale = smoothstep(0.0, 0.7, p);
    let exhale = 1.0 - smoothstep(0.3, 1.0, p);
    var r: Mix;
    r.from_c = breathed(false, uv, 0.035 * inhale);
    r.to_c = breathed(true, uv, 0.035 * exhale);
    let lift = 0.08 * bell(p);
    r.from_c = vec4<f32>(min(r.from_c.rgb * (1.0 + lift * luma(r.from_c)), vec3<f32>(r.from_c.a)), r.from_c.a);
    // A luminance-weighted cross: bright parts of the new picture lead.
    let lead = ((luma(r.to_c) - 0.5) * 0.5 + to_subject(uv) * 0.35) * bell(p);
    r.m = smoothstep(0.0, 1.0, clamp(p * 1.25 - 0.12 + lead, 0.0, 1.0));
    r.deco = vec4<f32>(0.0);
    return r;
}
