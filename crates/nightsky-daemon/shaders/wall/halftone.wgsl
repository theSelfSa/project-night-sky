// Halftone: the new picture prints in as a screen of dots that swell from
// the origin until they close up.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let cell = 1.0 / 70.0;
    let c = rot(canvas_at(uv) - origin(), 0.785398);
    let id = floor(c / cell);
    let centre = (id + 0.5) * cell;
    let far = length(centre) / max(reach(), 1e-4);
    // Dots near the origin start first; each grows to cover its cell.
    let t = clamp((p - far * 0.4) / 0.6, 0.0, 1.0);
    let radius = t * 0.75 * cell;
    let d = length(c - centre);
    let w = cell * 0.08;
    var r = masked(uv, 1.0 - soft(radius, w, d + w * (1.0 - t)));
    // The ink a little darker while it prints.
    r.to_c = shade(r.to_c, 1.0 - 0.25 * bell(t));
    return r;
}
