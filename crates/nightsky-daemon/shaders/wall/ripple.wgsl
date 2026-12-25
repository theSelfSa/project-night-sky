// Ripple: a ring of waves spreads from the origin like a drop on water; the
// new picture shows behind the leading wave, bent as the waves pass and
// flat again once they have. Waves run softer over the new picture's subject.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let o = origin();
    let d = length(c - o);
    let front = mix(-0.08, reach() + 0.08, p);
    // Ahead of the front (x > 0) the water is still; behind it the waves
    // trail off over a short way.
    let x = d - front;
    let trail = 1.0 - clamp(-x / 0.3, 0.0, 1.0);
    let amp = 0.011 * bell(p) * trail * smoothstep(0.05, 0.0, x) * (1.0 - 0.6 * to_subject(uv));
    let phase = x * 75.0;
    let dir = (c - o) / max(d, 1e-4);
    let at = uv + canvas_to_uv(dir * sin(phase) * amp);
    var r: Mix;
    r.from_c = from_at(at);
    r.to_c = to_at(at);
    r.m = 1.0 - soft(front, 0.02, d);
    // Light on the crests.
    r.deco = light(u.edge, max(cos(phase), 0.0) * amp * 28.0);
    return r;
}
