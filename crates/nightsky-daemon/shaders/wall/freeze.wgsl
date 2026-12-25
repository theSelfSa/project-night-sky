// Freeze: frost ferns grow over the old picture from the origin and the
// screen's edges; under the ice it cools and bends a little. Then the ice
// cracks along its ferns and thaws away to the new picture. The crystals are
// light drawn on top, so they show over a live old picture too. With a
// cutout known, the old subject freezes last and the new one thaws first.
fn ridged(p0: vec2<f32>) -> f32 {
    // Thin bright veins: 1 on a ridge, falling off either side.
    var p = p0;
    var v = 0.0;
    var a = 0.6;
    for (var k = 0; k < 3; k++) {
        let n = 1.0 - abs(vnoise(p) * 2.0 - 1.0);
        v += a * n * n * n;
        p = rot(p * 2.1, 0.9) + vec2<f32>(3.7, 1.3);
        a = a * 0.5;
    }
    return v / 1.05;
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let d0 = c - origin();
    let from_origin = length(d0);
    // Feathers: veins stretched along the way the frost grows (out from the
    // origin), bent by a slow warp.
    let warp = vec2<f32>(fbm(c * 2.0 + seed() * 7.0), fbm(c * 2.0 + seed() * 13.0)) - 0.47;
    let a = atan2(d0.y, d0.x);
    let feather = vec2<f32>(from_origin * 9.0, a * (1.5 + from_origin * 7.0)) + warp * 3.0;
    let veins = ridged(feather + seed() * 31.0);
    let fern = smoothstep(0.42, 0.85, veins);
    // Frost creeps in from the origin and from the screen's edges at once.
    let e = min(min(uv.x, 1.0 - uv.x) * u.screen.z * canvas_ratio(), min(uv.y, 1.0 - uv.y) * u.screen.w);
    let d = min(from_origin, e * 1.6) - veins * 0.1 + from_subject(uv) * 0.2;
    let grow = mix(-0.2, reach() * 0.8, smoothstep(0.0, 0.42, p));
    let frost = 1.0 - soft(grow, 0.08, d);
    // The thaw follows the cracks: along the ferns first.
    let t = from_origin * 0.85 - fern * 0.3 + (fbm(c * 4.0 + seed() * 3.0) - 0.47) * 0.16 - to_subject(uv) * 0.25;
    let thaw = mix(-0.35, reach() + 0.25, smoothstep(0.36, 1.0, p));
    var r = masked(uv, 1.0 - soft(thaw, 0.03, t));
    // Under the ice: cooler, paler, and bent a little by the crystals.
    let bend = (vec2<f32>(vnoise(c * 21.0 + 5.0), vnoise(c * 21.0 + 9.0)) - 0.5) * 0.005 * frost;
    let under = from_at(uv + bend);
    let cold = vec3<f32>(0.74, 0.86, 1.0) * (0.3 + 0.7 * luma(under));
    r.from_c = vec4<f32>(mix(under.rgb, cold * under.a, frost * 0.32), under.a);
    // The crystals, brightest where they are newest, and a rim where the ice gives way.
    let ice = vec4<f32>(0.86, 0.94, 1.0, 1.0);
    let fresh = 1.0 + 1.2 * exp(-pow((d - grow) / 0.05, 2.0));
    let edge = exp(-pow((t - thaw) / 0.015, 2.0));
    let left = 1.0 - r.m;
    r.deco = light(ice, (fern * 0.45 * fresh + 0.04) * frost * left * bell(p) * 1.2) + light(u.edge, edge * 0.45 * bell(p));
    return r;
}
