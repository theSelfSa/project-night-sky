// Clock sweep: a hand turns once round the origin, leaving the new picture
// behind it.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let q = canvas_at(uv) - origin();
    // 0 at twelve o'clock, rising clockwise to 1.
    let a = fract(atan2(q.x, -q.y) / 6.2831853 + 1.0);
    let w = 0.004 + 0.02 / (1.0 + length(q) * 40.0);
    let sweep = mix(-w, 1.0 + w, p);
    var r = masked(uv, 1.0 - soft(sweep, w, a));
    let x = (a - sweep) / w;
    r.deco = light(u.edge, exp(-x * x * 2.0) * 0.6 * bell(p) * 1.6) + light(u.tint, exp(-max(-x, 0.0) * 0.08) * select(0.0, 1.0, x < 0.0) * 0.12 * bell(p));
    return r;
}
