// Anime speed-lines: focus lines rush in from the screen's edges toward the
// origin and thicken to a near white-out in the theme's impact colour; the
// new picture slams in under them and the lines pull back out. The lines
// boil twelve times a second, as drawn ones do.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let d = canvas_at(uv) - origin();
    let r = length(d);
    let a = atan2(d.y, d.x);
    let boil = floor(seconds() * 12.0);
    // The lines: thin wedges round the origin, of uneven width.
    let n = vnoise(vec2<f32>(a * 38.0, boil * 7.13 + seed() * 50.0));
    let thick = mix(0.86, 0.6, bell(p));
    let line = smoothstep(thick, thick + 0.05, n);
    // They reach in from the edge: the clear centre shrinks, then grows back.
    let inward = smoothstep(0.0, 0.46, p);
    let outward = smoothstep(0.54, 1.0, p);
    let clear = mix(reach() * 1.05, 0.08, inward) + outward * reach();
    let reach_in = smoothstep(clear, clear + 0.12, r);
    let lines = line * reach_in * bell(p);
    var mx = masked(uv, smoothstep(0.47, 0.53, p));
    // The white-out at the slam.
    let white = exp(-pow((p - 0.5) * 14.0, 2.0));
    mx.deco = light(u.flash, lines * 0.95 + white * 0.85 * smoothstep(0.0, 0.6, r / max(reach(), 1e-3) + 0.3));
    return mx;
}
