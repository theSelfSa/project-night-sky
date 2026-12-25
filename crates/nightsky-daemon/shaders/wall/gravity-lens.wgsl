// Gravity lens: a mass falls in at the new picture's subject (the origin
// without one) and bends the old picture round it into a bright ring; the
// ring widens across the screen and leaves the new picture behind it, still
// bent a little near the mass until it settles.
fn lensed(at_to: bool, c: vec2<f32>, o: vec2<f32>, e: f32) -> vec4<f32> {
    // A point lens: what shows at distance r comes from r - e² / r.
    let d = c - o;
    let r = max(length(d), 1e-4);
    let at = uv_of(o + d / r * (r - e * e / r));
    if (at_to) {
        return to_at(at);
    }
    return from_at(at);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let o = subject_centre();
    let r = length(c - o);
    let horizon = mix(-0.04, reach() + 0.05, smoothstep(0.12, 1.0, p));
    var m: Mix;
    m.from_c = lensed(false, c, o, 0.03 + 0.16 * smoothstep(0.0, 0.5, p) * bell(p));
    m.to_c = lensed(true, c, o, 0.1 * (1.0 - smoothstep(0.45, 1.0, p)));
    m.m = 1.0 - soft(horizon, 0.012, r);
    // The photon ring at the horizon.
    let ring = exp(-pow((r - horizon) / 0.008, 2.0)) + 0.35 * exp(-pow((r - horizon) / 0.03, 2.0));
    m.deco = light(u.tint, ring * bell(p));
    return m;
}
