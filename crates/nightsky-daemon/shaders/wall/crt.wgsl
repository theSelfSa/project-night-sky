// CRT: the old picture switches off like a tube (squeezed to a glowing
// line, then a dot) and the new one switches on the same way.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let on = p >= 0.5;
    // 0 at full picture, 1 at the dot.
    let k = select(p * 2.0, (1.0 - p) * 2.0, on);
    let sy = max(1.0 - smoothstep(0.0, 0.45, k), 0.004);
    let sx = max(1.0 - smoothstep(0.4, 0.85, k), 0.004);
    let centre = uv_of(origin());
    let q = (uv - centre) / vec2<f32>(sx, sy) + centre;
    var r = plain(q, select(0.0, 1.0, on));
    // The squeezed picture glows brighter, like the phosphor.
    let boost = 1.0 + k * 1.5;
    let black = solid(vec3<f32>(0.0));
    if (q.x < 0.0 || q.x > 1.0 || q.y < 0.0 || q.y > 1.0) {
        r.from_c = black;
        r.to_c = black;
    } else {
        r.from_c = vec4<f32>(min(r.from_c.rgb * boost, vec3<f32>(r.from_c.a)), r.from_c.a);
        r.to_c = vec4<f32>(min(r.to_c.rgb * boost, vec3<f32>(r.to_c.a)), r.to_c.a);
    }
    let d = canvas_at(uv) - origin();
    // The line while it narrows, then the dot as it fades.
    let half_w = sx * canvas_ratio() * 0.5;
    let line = exp(-pow(d.y * 260.0, 2.0)) * (1.0 - smoothstep(half_w * 0.9, half_w, abs(d.x))) * smoothstep(0.3, 0.45, k);
    let dot_glow = exp(-dot(d, d) * 900.0) * smoothstep(0.75, 0.9, k) * (1.0 - smoothstep(0.92, 1.0, k) * 0.6);
    r.deco = light(u.edge, line * 1.4 + dot_glow * 1.5);
    return r;
}
