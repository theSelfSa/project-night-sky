// Iris: a circle opens from the origin across every screen, with a bright rim.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let w = 0.012;
    let r0 = mix(-w, reach() + w, p);
    let d = length(canvas_at(uv) - origin());
    var r = masked(uv, 1.0 - soft(r0, w, d));
    let x = (d - r0) / (w * 2.0);
    r.deco = light(u.edge, exp(-x * x * 4.0) * 0.7 * bell(p) * 1.6);
    return r;
}
