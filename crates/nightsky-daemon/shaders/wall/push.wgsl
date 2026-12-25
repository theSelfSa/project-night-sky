// Push: the new picture pushes the old one off along the axis.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let ax = axis();
    let s = span();
    let len = s.y - s.x;
    let c = canvas_at(uv);
    let along = dot(c, ax) - s.x;
    let travel = p * len;
    var r: Mix;
    r.from_c = from_at(uv - canvas_to_uv(ax * travel));
    r.to_c = to_at(uv + canvas_to_uv(ax * (len - travel)));
    r.m = select(0.0, 1.0, along < travel);
    // A thin shadow on the old picture's leading edge.
    let x = (along - travel) / 0.02;
    r.from_c = shade(r.from_c, 1.0 - 0.4 * exp(-max(x, 0.0)) * bell(p));
    r.deco = vec4<f32>(0.0);
    return r;
}
