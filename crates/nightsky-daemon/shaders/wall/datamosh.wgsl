// Datamosh: the old picture's blocks start sliding along the new picture's
// edges, smearing like a broken video stream, while its colours bleed toward
// the new one; then the new picture's blocks key in, a few at a time, sharp,
// its subject's first.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let size = 0.032;
    let cell = floor(c / size);
    let h = hash21(cell + seed() * 11.0);
    // Each block slides along the new picture's brightness slope at its
    // middle, plus a little of its own.
    let mid = uv_of((cell + 0.5) * size);
    let e = canvas_to_uv(vec2<f32>(0.006, 0.006));
    let gx = luma(to_at(mid + vec2<f32>(e.x, 0.0))) - luma(to_at(mid - vec2<f32>(e.x, 0.0)));
    let gy = luma(to_at(mid + vec2<f32>(0.0, e.y))) - luma(to_at(mid - vec2<f32>(0.0, e.y)));
    let own = vec2<f32>(hash21(cell * 1.3 + 2.0), hash21(cell * 2.7 + 5.0)) - 0.5;
    let flow = vec2<f32>(gx, gy) * 0.5 + own * 0.05;
    let smear = smoothstep(0.0, 0.55, p) * bell(p);
    let at = uv - canvas_to_uv(flow * smear);
    var r: Mix;
    r.from_c = mix(from_at(at), to_at(at), smoothstep(0.15, 0.7, p) * 0.45);
    r.to_c = to_at(uv);
    let key = 0.3 + h * 0.55 - to_subject(uv) * 0.2;
    r.m = smoothstep(key - 0.03, key + 0.03, p);
    // A thin line where a block has just keyed in.
    let edge = fract(c / size);
    let rim = max(step(edge.x, 0.04), step(edge.y, 0.04)) * exp(-pow((p - key) / 0.05, 2.0));
    r.deco = light(u.edge, rim * 0.5);
    return r;
}
