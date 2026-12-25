// Brush: broad strokes sweep along the axis, row by row, painting the new
// picture in with dry, broken edges.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let ax = axis();
    let across = vec2<f32>(-ax.y, ax.x);
    let c = canvas_at(uv);
    let s = span();
    let along = (dot(c, ax) - s.x) / max(s.y - s.x, 1e-4);
    let rows = 6.0;
    let side = dot(c, across) * rows / 1.2;
    let row = floor(side);
    let start = (row - floor(dot(origin(), across) * rows / 1.2)) * 0.035;
    let lag = abs(start) + hash21(vec2<f32>(row, seed())) * 0.12;
    let t = clamp((p - lag) / max(1.0 - 0.45, 0.01), 0.0, 1.0);
    // The brush's edge: bristle streaks along the stroke.
    let bristle = vnoise(vec2<f32>(along * 3.0, side * 30.0)) * 0.12 + vnoise(vec2<f32>(along * 50.0, side * 4.0)) * 0.04;
    let head = mix(-0.2, 1.2, t);
    let w = 0.025;
    var r = masked(uv, 1.0 - soft(head, w, along + bristle - 0.08));
    // Paint is a little heavier at the head of the stroke.
    let x = (along + bristle - 0.08 - head) / 0.06;
    r.to_c = shade(r.to_c, 1.0 - 0.3 * exp(-x * x) * bell(t));
    return r;
}
