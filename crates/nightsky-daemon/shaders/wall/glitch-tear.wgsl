// Glitch tear: the screen tears into bands that slip sideways with split
// colour, each band snapping to the new picture at its own moment. With a
// cutout known, the old subject holds together while its band slips and
// the new subject snaps in first.
fn split(t: texture_2d<f32>, place: vec4<f32>, fill: vec4<f32>, tile: bool, uv: vec2<f32>, shift: f32) -> vec4<f32> {
    let a = placed(t, place, fill, tile, uv + vec2<f32>(shift, 0.0));
    let b = placed(t, place, fill, tile, uv);
    let c = placed(t, place, fill, tile, uv - vec2<f32>(shift, 0.0));
    return vec4<f32>(a.r, b.g, c.b, b.a);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let b = bell(p);
    let c = canvas_at(uv);
    // Bands of uneven height, reshuffled a dozen times a second.
    let beat = floor(p * 14.0);
    let rows = 9.0 + floor(hash21(vec2<f32>(beat, seed())) * 18.0);
    let band = floor(c.y * rows);
    let h = hash21(vec2<f32>(band, beat + seed() * 13.0));
    let slip = (h - 0.5) * 0.16 * b * step(0.45, hash21(vec2<f32>(band * 3.1, beat))) * (1.0 - 0.6 * from_subject(uv));
    let shift = 0.012 * b * (0.4 + h);
    let at = uv + canvas_to_uv(vec2<f32>(slip, 0.0));
    let when = 0.3 + hash21(vec2<f32>(band, seed() * 7.0)) * 0.4 - to_subject(uv) * 0.2;
    var r: Mix;
    r.from_c = split(from_tex, u.from_place, u.from_fill, tiles(1.0), at, shift);
    r.to_c = split(to_tex, u.to_place, u.to_fill, tiles(2.0), at, shift);
    r.m = select(0.0, 1.0, p > when);
    // Thin bright scan lines at the tears.
    let tear = 1.0 - smoothstep(0.0, 0.08, abs(fract(c.y * rows) - 0.5) * 2.0 - 0.9);
    r.deco = light(u.edge, tear * abs(slip) * 6.0 * b);
    return r;
}
