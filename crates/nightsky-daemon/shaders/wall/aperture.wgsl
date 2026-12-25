// Aperture: six blades turn open from the centre like a lens.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let q = canvas_at(uv) - origin();
    let turn = (1.0 - p) * 1.2;
    let qr = rot(q, turn);
    // A regular hexagon's distance: the largest of three projections.
    let a = abs(qr);
    let hexd = max(a.x * 0.8660254 + a.y * 0.5, a.y);
    let size = mix(-0.01, reach() * 1.02, p);
    let w = 0.006;
    var r = masked(uv, 1.0 - soft(size, w, hexd));
    // The blades: darker, with a lit edge and a line where two meet.
    let ang = atan2(qr.y, qr.x);
    let blade_line = abs(fract(ang / 1.0471976 + 0.5) - 0.5);
    let outside = soft(size, w, hexd);
    r.from_c = shade(r.from_c, 1.0 - 0.45 * outside * bell(p));
    let x = (hexd - size) / (w * 2.0);
    r.deco = light(u.edge, (exp(-x * x * 3.0) * 0.7 + (1.0 - smoothstep(0.0, 0.02, blade_line)) * outside * 0.15) * bell(p) * 1.5);
    return r;
}
