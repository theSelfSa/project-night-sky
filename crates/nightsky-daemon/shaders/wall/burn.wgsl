// Burn: a char front eats the old picture outward from the origin. Just
// ahead of it the picture browns, the front itself glows ember-hot, the new
// picture behind it is sooty for a moment, and embers lift off the edge and
// drift up. The old picture's subject, when its cutout is known, burns last.
fn ember_colour() -> vec3<f32> {
    // The theme's glow, pulled toward fire so it always reads as burning.
    return mix(u.tint.rgb, vec3<f32>(1.0, 0.42, 0.08), 0.6);
}

// Embers: one spark per cell of a field that rises with time; a spark shows
// only while it is close behind the burning edge.
fn embers(c: vec2<f32>, front: f32) -> f32 {
    let cell = 0.03;
    let rise = seconds() * 0.22;
    let q = (c + vec2<f32>(0.0, rise)) / cell;
    let base = floor(q);
    var glow = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let id = base + vec2<f32>(f32(i), f32(j));
            let h = hash21(id + seed() * 17.0);
            if (h < 0.55) {
                continue;
            }
            let jitter = vec2<f32>(hash21(id * 1.7 + 3.1), hash21(id * 2.3 + 7.7));
            let sway = vec2<f32>(sin(seconds() * 3.0 + h * 40.0) * 0.25, 0.0);
            let at = (id + jitter + sway) * cell - vec2<f32>(0.0, rise);
            // Where the spark is now, measured against the edge.
            let d = length(at - origin()) + (fbm(at * 3.0 + seed() * 9.0) - 0.47) * 0.25;
            let behind = smoothstep(0.02, -0.04, d - front) * smoothstep(-0.22, -0.06, d - front);
            let size = cell * (0.06 + 0.05 * h);
            let r = length(c - at);
            let twinkle = 0.6 + 0.4 * sin(seconds() * 9.0 + h * 63.0);
            glow += exp(-r * r / (size * size)) * behind * twinkle;
        }
    }
    return glow;
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let d = length(c - origin()) + (fbm(c * 3.0 + seed() * 9.0) - 0.47) * 0.25 + (vnoise(c * 30.0 + seed()) - 0.5) * 0.012 + from_subject(uv) * 0.3;
    let front = mix(-0.25, reach() + 0.55, p);
    let w = 0.012;
    var r = masked(uv, 1.0 - soft(front, w, d));
    let x = d - front;
    // Ahead of the front, the old picture browns and darkens; at the edge it chars.
    let brown = smoothstep(0.09, 0.0, x) * select(0.0, 1.0, x > 0.0) * bell(p);
    let charred = vec3<f32>(0.16, 0.07, 0.03) * r.from_c.a;
    r.from_c = vec4<f32>(mix(r.from_c.rgb, r.from_c.rgb * vec3<f32>(0.9, 0.62, 0.36), brown * 0.8), r.from_c.a);
    r.from_c = vec4<f32>(mix(r.from_c.rgb, charred, smoothstep(0.03, 0.0, x) * bell(p)), r.from_c.a);
    // Soot on the new picture, just behind the front, clearing quickly.
    r.to_c = shade(r.to_c, 1.0 - 0.6 * smoothstep(-0.06, 0.0, x) * bell(p));
    // The glowing edge: a hot core and an ember halo.
    let core = exp(-pow(x / 0.006, 2.0));
    let halo = exp(-pow(x / 0.03, 2.0));
    let fire = vec4<f32>(ember_colour(), 1.0);
    // Sparks live only near the edge: elsewhere none is looked for.
    var sparks = 0.0;
    if (x > -0.32 && x < 0.1 && bell(p) > 0.0) {
        sparks = embers(c, front);
    }
    r.deco = light(fire, (halo * 0.9 + sparks * 1.6) * bell(p)) + light(u.edge, core * 0.7 * bell(p));
    return r;
}
