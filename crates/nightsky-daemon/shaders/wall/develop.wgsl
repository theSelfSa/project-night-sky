// Develop: the new picture comes up like a print in the tray, its darks
// first, under a warm wash.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    var r = plain(uv, 0.0);
    let l = luma(r.to_c);
    // Darks arrive first, highlights last.
    let start = 0.15 + l * 0.45;
    let m = smoothstep(start - 0.15, start + 0.25, p * 1.05);
    r.m = clamp(m * smoothstep(0.0, 0.12, p) + smoothstep(0.85, 1.0, p), 0.0, 1.0);
    r.from_c = shade(r.from_c, 1.0 - 0.5 * smoothstep(0.0, 0.5, p));
    r.deco = light(u.tint, 0.1 * bell(p));
    return r;
}
