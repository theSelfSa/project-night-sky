// Hanko: a seal stamps down at the origin in the theme's glow colour, and
// the new picture spreads out from under it as the ink lifts.
fn seal(q: vec2<f32>, size: f32) -> f32 {
    // A solid square of ink with a frame line and strokes left as paper,
    // as a seal prints: 1 ink, 0 paper.
    let a = abs(q) / size;
    let box = max(a.x, a.y);
    let inside = 1.0 - smoothstep(0.97, 1.0, box);
    let frame = (1.0 - smoothstep(0.8, 0.83, box)) * smoothstep(0.72, 0.75, box);
    // Strokes: a cross and two short bars, in the frame.
    let cross = (1.0 - smoothstep(0.07, 0.1, a.x)) + (1.0 - smoothstep(0.07, 0.1, abs(q.y / size + 0.2)));
    let bars = (1.0 - smoothstep(0.06, 0.09, abs(abs(q.x / size) - 0.4))) * (1.0 - smoothstep(0.3, 0.33, abs(q.y / size - 0.32)));
    let paper = clamp(frame + (cross + bars) * step(box, 0.68), 0.0, 1.0);
    // Worn edges: the ink doesn't take everywhere.
    let wear = smoothstep(0.08, 0.2, vnoise(q * 90.0 / size) + (1.0 - box) * 0.3);
    return inside * (1.0 - paper) * wear;
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let q = canvas_at(uv) - origin();
    // The stamp lands at 25 %, a little smaller as it presses.
    let press = smoothstep(0.1, 0.24, p);
    let size = 0.2 * (1.3 - 0.3 * press);
    let ink = seal(q, size) * press * (1.0 - smoothstep(0.72, 0.92, p));
    // The new picture bleeds out from the seal.
    let d = length(q) + (fbm(q * 6.0 + seed() * 5.0) - 0.47) * 0.12;
    let front = mix(-0.1, reach() + 0.15, smoothstep(0.3, 1.0, p));
    var r = masked(uv, 1.0 - soft(front, 0.02, d));
    let ink_c = solid(u.tint.rgb * 0.9);
    r.from_c = mix(r.from_c, ink_c, ink);
    r.to_c = mix(r.to_c, ink_c, ink);
    return r;
}
