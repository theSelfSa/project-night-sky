// Blinds: slats across the axis turn open one after another.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let s = span();
    let n = 14.0;
    let along = (dot(canvas_at(uv), axis()) - s.x) / max(s.y - s.x, 1e-4);
    let slat = floor(along * n);
    let local = fract(along * n);
    // Each slat starts a little after the one before it.
    let lag = slat / n * 0.45;
    let t = clamp((p - lag) / 0.55, 0.0, 1.0);
    let open = abs(local - 0.5) * 2.0;
    let w = 0.03;
    var r = masked(uv, 1.0 - soft(t * (1.0 + 2.0 * w) - w, w, open));
    // A thin shade on each slat's edge while it turns.
    let edge = exp(-pow((open - t) / 0.05, 2.0)) * bell(t);
    r.deco = light(u.edge, edge * 0.35);
    return r;
}
