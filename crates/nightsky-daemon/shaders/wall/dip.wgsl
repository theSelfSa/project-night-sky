// Dip: the old picture sinks into a dark wash of the theme's glow, and the
// new one rises out of it.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let k = 1.0 - 0.88 * bell(p);
    var r = masked(uv, smoothstep(0.42, 0.58, p));
    r.from_c = shade(r.from_c, k);
    r.to_c = shade(r.to_c, k);
    r.deco = light(u.tint, 0.18 * bell(p) * bell(p));
    return r;
}
