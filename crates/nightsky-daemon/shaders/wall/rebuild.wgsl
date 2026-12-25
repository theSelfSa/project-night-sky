// Rebuild: the new picture assembles tile by tile, each growing from its
// centre, outward from the origin.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let cell = 1.0 / 10.0;
    let c = canvas_at(uv);
    let id = floor(c / cell);
    let centre = (id + 0.5) * cell;
    let far = length(centre - origin()) / max(reach(), 1e-4);
    let start = far * 0.45 + hash21(id + seed() * 3.0) * 0.15;
    let t = clamp((p - start) / 0.35, 0.0, 1.0);
    // An overshoot as each tile lands.
    let grow = (t + sin(t * 3.14159) * 0.12) * 1.15;
    let q = abs(c - centre) / (cell * 0.5);
    let inside = max(q.x, q.y) < grow + select(0.0, 1.0, t >= 1.0);
    var r = masked(uv, select(0.0, 1.0, inside));
    // A lit rim on the tiles still landing.
    let rim = smoothstep(0.85, 1.0, max(q.x, q.y) / max(grow, 0.01)) * select(0.0, 1.0, inside) * bell(t);
    r.deco = light(u.edge, rim * 0.6) + light(u.tint, bell(t) * 0.08);
    return r;
}
