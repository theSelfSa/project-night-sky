// Noise dissolve: the old picture breaks up in soft noise, with a glowing
// edge where it gives way.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let n = fbm(canvas_at(uv) * 6.0 + vec2<f32>(seed() * 37.0, seed() * 11.0)) / 0.9375;
    let w = 0.035;
    let t = mix(-w, 1.0 + w, p);
    var r = masked(uv, 1.0 - soft(t, w, n));
    let x = (n - t) / w;
    r.deco = light(u.tint, exp(-x * x * 1.5) * 0.7 * bell(p) * 1.4);
    return r;
}
