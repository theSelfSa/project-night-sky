// Hive: hexagonal cells close over the old picture and open on the new, in
// a wave from the origin.
// The centre of the hexagon a point is in (pointy-top, `size` across).
fn hex_centre(c: vec2<f32>, size: f32) -> vec2<f32> {
    let r = vec2<f32>(1.0, 1.7320508) * size;
    let h = r * 0.5;
    let a = (fract(c / r + 0.5) - 0.5) * r;
    let b = (fract((c - h) / r + 0.5) - 0.5) * r;
    if (dot(a, a) < dot(b, b)) {
        return c - a;
    }
    return c - b;
}

// Sides face 0, 60 and 120 degrees (the lattice above): 1 on a side.
fn hex_edge(q0: vec2<f32>) -> f32 {
    let q = abs(q0);
    return max(q.x, q.x * 0.5 + q.y * 0.8660254);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let size = 1.0 / 12.0;
    let c = canvas_at(uv);
    let centre = hex_centre(c, size);
    let far = length(centre - origin()) / max(reach(), 1e-4);
    // One key per cell, snapped: every pixel of a cell must agree on its start.
    let key = floor(centre / size * 4.0 + 0.5);
    let start = far * 0.5 + hash21(key * 0.37 + seed()) * 0.08;
    let t = clamp((p - start) / 0.4, 0.0, 1.0);
    let e = hex_edge(c - centre) / (size * 0.5);
    // Each cell's rim lights as it turns over.
    let flip = smoothstep(0.35, 0.65, t);
    var r = masked(uv, flip);
    let rim = smoothstep(0.82, 0.98, e) * bell(t) * 1.4;
    r.from_c = shade(r.from_c, 1.0 - 0.35 * bell(t));
    r.to_c = shade(r.to_c, 1.0 - 0.35 * bell(t));
    r.deco = light(u.tint, rim * 0.5) + light(u.edge, smoothstep(0.92, 1.0, e) * bell(t) * 0.3);
    return r;
}
