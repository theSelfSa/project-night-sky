// Ink bleed: the new picture spreads from the origin like ink in wet paper,
// with a dark rim of pigment at its edge. When the new picture's subject is
// known, the ink gathers in the subject first (it resolves out of a dark
// wash) and then bleeds outward from the subject's edge.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let rough = fbm(c * 5.0 + seed() * 19.0) - 0.47;
    let fine = vnoise(c * 40.0 + seed() * 7.0) - 0.5;
    let w = 0.02;
    if (!has_to_mask()) {
        let d = length(c - origin()) + rough * 0.28 + fine * 0.02;
        let front = mix(-0.2 - w, reach() + 0.2 + w, p);
        var r = masked(uv, 1.0 - soft(front, w, d));
        // Pigment pools at the edge (darkening), and the paper wets just ahead.
        let x = (d - front) / w;
        let pool = exp(-x * x * 0.8) * bell(p);
        r.to_c = shade(r.to_c, 1.0 - 0.55 * pool);
        r.from_c = shade(r.from_c, 1.0 - 0.15 * exp(-max(x, 0.0) * 0.4) * select(0.0, 1.0, x > 0.0) * bell(p));
        return r;
    }
    // How near the subject is: a ring of taps round the point, so the ink
    // leaves the subject's own outline rather than a circle round it.
    let s = to_subject(uv);
    var near = s;
    for (var k = 0; k < 6; k++) {
        let a = f32(k) * 1.0472 + seed() * 6.2832;
        let o = vec2<f32>(cos(a), sin(a));
        near = max(near, to_subject(uv + canvas_to_uv(o * 0.035)) * 0.75);
        near = max(near, to_subject(uv + canvas_to_uv(o * 0.085)) * 0.45);
    }
    // The subject first: ink soaks into it, fibre by fibre.
    let n = (rough + 0.47) / 0.9375;
    let gather = mix(-0.12, 1.08, smoothstep(0.0, 0.42, p));
    let m_subject = s * (1.0 - soft(gather, 0.06, n));
    // Then the background, out from the subject's edge.
    let spread = u.subject.z * 1.4;
    let d = length(c - subject_centre()) - spread - near * 0.12 + rough * 0.22 + fine * 0.02;
    let start = -(spread + 0.12 + 0.2) - w;
    let front = mix(start, reach() + 0.25 + w, smoothstep(0.28, 1.0, p));
    let m_ground = 1.0 - soft(front, w, d);
    var r = masked(uv, max(m_subject, m_ground));
    // The subject comes up out of a dark wash; pigment pools at the front.
    let wash = s * (1.0 - smoothstep(0.12, 0.62, p));
    let x = (d - front) / w;
    let pool = exp(-x * x * 0.8) * bell(p) * (1.0 - s);
    r.to_c = shade(r.to_c, (1.0 - 0.7 * wash) * (1.0 - 0.55 * pool));
    r.from_c = shade(r.from_c, 1.0 - 0.15 * exp(-max(x, 0.0) * 0.4) * select(0.0, 1.0, x > 0.0) * bell(p));
    return r;
}
