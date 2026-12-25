// Hyperspace: the old picture rushes past as the jump starts, pulled into
// streaks toward the origin with stars streaking out of it, a flash at the
// peak, and the new picture drops out of the streaks to rest. The new
// picture's subject, when its cutout is known, comes out of the streaks first.
fn rushed(at_to: bool, uv: vec2<f32>, scale: f32, pull: f32) -> vec4<f32> {
    // A zoom blur along the line to the origin: six taps.
    let o = origin();
    let q = o + (canvas_at(uv) - o) / scale;
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 6; i++) {
        let at = uv_of(o + (q - o) * (1.0 - pull * f32(i) / 5.0));
        if (at_to) {
            sum = sum + to_at(at);
        } else {
            sum = sum + from_at(at);
        }
    }
    return sum / 6.0;
}

// Stars: one thin streak in each of many narrow wedges round the origin,
// flying outward and stretching with the speed.
fn stars(c: vec2<f32>, speed: f32) -> f32 {
    let d = c - origin();
    let r = length(d);
    let wedges = 220.0;
    let a = (atan2(d.y, d.x) / 6.2831853 + 0.5) * wedges;
    let id = floor(a);
    let h = hash21(vec2<f32>(id, seed() * 7.0));
    let across = abs(fract(a) - 0.5) * 2.0;
    let thin = 1.0 - smoothstep(0.08, 0.3, across);
    let head = fract(h * 3.7 + progress() * (0.6 + h)) * reach();
    let tail = 0.02 + 0.45 * speed * (0.4 + h);
    let on = smoothstep(head - tail, head, r) * (1.0 - smoothstep(head, head + 0.004, r));
    return on * thin * step(0.45, h);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let go = smoothstep(0.0, 0.5, p);
    let land = 1.0 - smoothstep(0.42, 1.0, p);
    let subject = to_subject(uv);
    var r: Mix;
    r.from_c = rushed(false, uv, 1.0 + 0.35 * go * go, 0.26 * go);
    r.to_c = rushed(true, uv, 1.0 + 0.18 * land * land, 0.24 * land * (1.0 - 0.85 * subject));
    r.m = smoothstep(0.42, 0.58, p);
    let speed = go * land;
    let flash = exp(-pow((p - 0.5) / 0.06, 2.0));
    let white = vec4<f32>(mix(u.tint.rgb, vec3<f32>(1.0), 0.6), 1.0);
    r.deco = light(white, stars(canvas_at(uv), speed) * bell(p) * 1.4 + flash * 0.55);
    return r;
}
