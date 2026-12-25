// Zoom-through: the camera rushes into the old picture at the origin, a
// flash, and pulls out of the new one.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let o = uv_of(origin());
    let into = smoothstep(0.0, 0.5, p);
    let out = 1.0 - smoothstep(0.5, 1.0, p);
    let zf = 1.0 + into * into * 5.0;
    let zt = 1.0 + out * out * 5.0;
    // A short streak: three samples along the rush.
    var fc = vec4<f32>(0.0);
    var tc = vec4<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let k = 1.0 + f32(i) * 0.04 * bell(p);
        fc = fc + from_at(o + (uv - o) / (zf * k));
        tc = tc + to_at(o + (uv - o) / (zt * k));
    }
    var r: Mix;
    r.from_c = fc / 3.0;
    r.to_c = tc / 3.0;
    r.m = smoothstep(0.44, 0.56, p);
    r.deco = light(u.flash, exp(-pow((p - 0.5) * 14.0, 2.0)) * 0.85);
    return r;
}
