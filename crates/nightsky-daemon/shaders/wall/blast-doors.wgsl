// Blast doors: two heavy doors slam shut over the old picture, lock, and
// part on the new one.
fn door(uv: vec2<f32>, top: bool, seam: f32) -> vec4<f32> {
    let c = canvas_at(uv);
    // Plate: dark steel, a little lighter near the seam.
    let from_seam = abs(c.y - seam);
    var steel = vec3<f32>(0.11, 0.115, 0.125) + vec3<f32>(0.05) * exp(-from_seam * 18.0);
    // Rivets in rows along the plate.
    let rivet = length(fract(c * vec2<f32>(14.0, 14.0)) - 0.5);
    steel = steel + vec3<f32>(0.06) * (1.0 - smoothstep(0.06, 0.1, rivet));
    // Hazard stripes along the leading edge.
    let band = select(c.y - seam, seam - c.y, top);
    let stripe = fract((c.x + c.y) * 9.0);
    let hazard = (1.0 - smoothstep(0.035, 0.04, band)) * step(0.5, stripe);
    let warn = u.edge.rgb * 0.85;
    return solid(mix(steel, warn, hazard));
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    // Shut over the first 40 %, held, then open from 60 %.
    let shut = smoothstep(0.0, 0.4, p) * (1.0 - smoothstep(0.6, 1.0, p));
    // A hard landing: a small overshoot as they meet.
    let close = min(shut * 1.04, 1.0);
    let c = canvas_at(uv);
    let seam = 0.5;
    let gap = (1.0 - close) * 0.5 + 0.0005;
    var r = masked(uv, select(0.0, 1.0, p >= 0.5));
    if (c.y < seam - gap) {
        let d = door(uv, true, seam - gap);
        r.from_c = d;
        r.to_c = d;
    } else if (c.y > seam + gap) {
        let d = door(uv, false, seam + gap);
        r.from_c = d;
        r.to_c = d;
    }
    // The seam glows while they're locked.
    let locked = smoothstep(0.38, 0.42, p) * (1.0 - smoothstep(0.58, 0.62, p));
    r.deco = light(u.tint, exp(-abs(c.y - seam) * 90.0) * locked * 0.9);
    return r;
}
