// Slash: a blade cuts across on the diagonal; the old picture slides apart
// along the cut and the new one is behind it. Twice, for about two frames,
// the old picture tears in bands with its colours split (the glitch).
fn torn(uv: vec2<f32>, tear: f32, band: f32) -> vec4<f32> {
    if (tear <= 0.0) {
        return from_at(uv);
    }
    let h = hash21(vec2<f32>(band, seed() * 9.0));
    let slip = (h - 0.5) * 0.05 * tear * step(0.5, h);
    let at = uv + vec2<f32>(slip, 0.0);
    let shift = 0.006 * tear;
    let a = from_at(at + vec2<f32>(shift, 0.0));
    let b = from_at(at);
    let c = from_at(at - vec2<f32>(shift, 0.0));
    return vec4<f32>(a.r, b.g, c.b, b.a);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let dir = normalize(rot(axis(), 0.5));
    let across = vec2<f32>(-dir.y, dir.x);
    let c = canvas_at(uv);
    // The cut runs through the origin; it opens after the blade has crossed.
    let side = dot(c - origin(), across);
    let cut = smoothstep(0.0, 0.25, p);
    let open = smoothstep(0.25, 1.0, p);
    // Each half of the old picture slides away along the cut.
    let slide = dir * sign(side) * open * 1.4;
    let at = uv - canvas_to_uv(slide);
    let gap = open * 0.9;
    // The tears: as the blade lands and as the halves are mid-flight.
    let tear = exp(-pow((p - 0.27) / 0.018, 2.0)) + exp(-pow((p - 0.58) / 0.015, 2.0)) * 0.8;
    let band = floor(c.y * 23.0 + floor(p * 40.0) * 7.0);
    var r: Mix;
    r.from_c = torn(at, tear * u.own.x, band);
    r.to_c = to_at(uv);
    let in_gap = abs(side) < gap * 0.5 * (1.0 + open);
    r.m = select(0.0, 1.0, in_gap || open > 0.995 || at.x < 0.0 || at.x > 1.0 || at.y < 0.0 || at.y > 1.0);
    if (!in_gap && open > 0.0) {
        r.m = max(r.m, smoothstep(0.9, 1.0, p));
    }
    // The blade: a white line racing along the cut.
    let along = dot(c - origin(), dir);
    let head = mix(-reach(), reach(), cut);
    let blade = exp(-pow(side * 400.0, 2.0)) * step(along, head) * (1.0 - open);
    r.deco = light(u.edge, blade * 2.0 * bell(p)) + light(u.tint, exp(-abs(side) * 60.0) * bell(p) * 0.3 * (1.0 - open) * select(0.0, 1.0, in_gap));
    return r;
}
