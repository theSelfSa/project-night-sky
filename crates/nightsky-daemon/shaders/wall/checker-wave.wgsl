// Checker wave: squares flip to the new picture in a wave from the origin.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let cell = 1.0 / 9.0;
    let c = canvas_at(uv);
    let id = floor(c / cell);
    let centre = (id + 0.5) * cell;
    let far = length(centre - origin()) / max(reach(), 1e-4);
    // Alternate squares lag a little: a checkerboard rides on the wave.
    let odd = fract((id.x + id.y) * 0.5) * 2.0;
    let start = far * 0.55 + odd * 0.08 + hash21(id + seed()) * 0.05;
    let t = clamp((p - start) / 0.3, 0.0, 1.0);
    // Each square shrinks the old away from its centre as it flips.
    let q = abs(c - centre) / (cell * 0.5);
    let edge = max(q.x, q.y);
    let w = 0.06;
    // Grown past its corners a little before its time is up: no old outline stays.
    let g = t * 1.25;
    var r = masked(uv, 1.0 - soft(g - w, w, edge));
    r.deco = light(u.edge, exp(-pow((edge - g) / 0.05, 2.0)) * bell(t) * 0.35);
    return r;
}
