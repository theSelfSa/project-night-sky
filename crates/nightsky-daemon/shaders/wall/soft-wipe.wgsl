// Soft wipe: a soft front crosses the screens along the axis, with a thin
// glass rim and the theme's glow just behind it.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let s = span();
    let w = 0.06;
    let d = dot(canvas_at(uv), axis());
    let front = mix(s.x - w, s.y + w, p);
    // New where the front has passed.
    var r = masked(uv, 1.0 - soft(front, w, d));
    let x = (d - front) / w;
    let rim = exp(-x * x * 18.0);
    let glow = exp(-max(-x, 0.0) * 1.6) * select(0.0, 1.0, x < 0.0) * 0.35;
    r.deco = light(u.edge, rim * 0.55 * bell(p) * 2.0) + light(u.tint, glow * bell(p));
    return r;
}
