// Whip pan: the camera whips along the axis; the old picture flies off and
// the new one flies in, both smeared by the speed, and the new one settles
// with a small push in and back. Its subject, when its cutout is known,
// comes out of the smear first.
fn scene_at(c: vec2<f32>, travel: f32, len: f32, settle: f32) -> vec4<f32> {
    let ax = axis();
    let along = dot(c, ax) - span().x;
    let uv = uv_of(c);
    if (along < travel) {
        // Pushed in a touch about the screen's middle, never past its edges.
        let at = uv + canvas_to_uv(ax * (len - travel));
        return to_at(vec2<f32>(0.5) + (at - vec2<f32>(0.5)) / (1.0 + settle));
    }
    return from_at(uv - canvas_to_uv(ax * travel));
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let ax = axis();
    let s = span();
    let len = s.y - s.x;
    let travel = smoothstep(0.06, 0.72, p) * len;
    let settle = sin(clamp((p - 0.6) / 0.36, 0.0, 1.0) * 3.14159) * 0.025;
    // The smear follows the speed.
    let speed = smoothstep(0.06, 0.39, p) * (1.0 - smoothstep(0.39, 0.74, p));
    let c = canvas_at(uv);
    // The new subject, where it is now in its flight, smears less.
    let held = select(0.0, to_subject(uv + canvas_to_uv(ax * (len - travel))), dot(c, ax) - s.x < travel);
    let blur = 0.16 * speed * (1.0 - 0.75 * held * smoothstep(0.1, 0.35, p));
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let k = (f32(i) / 7.0 - 0.5) * blur;
        sum = sum + scene_at(c + ax * k, travel, len, settle);
    }
    let col = sum / 8.0;
    var r: Mix;
    r.from_c = col;
    r.to_c = col;
    r.m = 0.0;
    r.deco = vec4<f32>(0.0);
    return r;
}
