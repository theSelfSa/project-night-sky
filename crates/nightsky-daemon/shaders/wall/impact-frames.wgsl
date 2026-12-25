// Impact frames: a few held frames of the old picture as stark black and
// white (the anime impact cut), then the new picture with a flash.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    var r = masked(uv, select(0.0, 1.0, p > 0.62));
    let hit = p > 0.12 && p < 0.62;
    if (hit) {
        // Four held frames, alternating the way round.
        let frame = floor((p - 0.12) / 0.125);
        let flip = fract(frame * 0.5) > 0.25;
        let d = canvas_at(uv) - origin();
        // Speed lines out of the origin.
        let lines = step(0.82, vnoise(vec2<f32>(atan2(d.y, d.x) * 22.0, frame * 7.0 + seed())));
        let ink = select(0.0, 1.0, luma(r.from_c) > 0.42) * (1.0 - lines * 0.85);
        let v = select(ink, 1.0 - ink, flip);
        let c = solid(mix(vec3<f32>(0.02), u.flash.rgb, v));
        r.from_c = c;
        r.to_c = c;
    }
    r.deco = light(u.flash, exp(-pow((p - 0.64) * 22.0, 2.0)) * 0.8);
    return r;
}
