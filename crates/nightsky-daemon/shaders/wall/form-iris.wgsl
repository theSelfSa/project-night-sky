// Form iris: the new picture opens from the origin in the shape of the
// theme's island (capsule, shutter, elbow or vee), rimmed in the edge colour.
fn form_distance(q0: vec2<f32>, form: f32) -> f32 {
    let q = abs(q0);
    // Every shape is 1.6 wide for 1 high, so the island's look carries.
    let half = vec2<f32>(1.6, 1.0);
    if (form < 0.5) {
        // Capsule.
        let c = max(q - vec2<f32>(half.x - half.y, 0.0), vec2<f32>(0.0));
        return length(c) - half.y;
    } else if (form < 1.5) {
        // Shutter: a hard rectangle.
        let d = q - half;
        return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
    } else if (form < 2.5) {
        // Elbow: rounded on one diagonal, square on the other.
        let rr = select(0.05, 0.7, q0.x * q0.y > 0.0);
        let d = q - half + vec2<f32>(rr);
        return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - rr;
    }
    // Vee: a diamond.
    return (q.x / half.x + q.y / half.y - 1.0) * 0.8;
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let size = mix(0.0, reach() * 1.05, p);
    let w = 0.01;
    let q = (canvas_at(uv) - origin()) / max(size, 1e-4);
    let d = form_distance(q, u.canvas.w) * size;
    var r = masked(uv, 1.0 - soft(0.0, w, d + w * (1.0 - p) * 2.0));
    let x = d / (w * 2.0);
    r.deco = light(u.edge, exp(-x * x * 3.0) * 0.8 * bell(p) * 1.5) + light(u.tint, exp(-abs(d) * 9.0) * 0.25 * bell(p));
    return r;
}
