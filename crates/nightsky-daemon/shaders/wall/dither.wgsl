// Dither: the new picture comes in through an ordered (Bayer) dither, in
// pixels four screen pixels wide.
fn bayer2(a0: vec2<f32>) -> f32 {
    let a = floor(a0);
    return fract(dot(a, vec2<f32>(0.5, a.y * 0.75)));
}

// 0 to 63/64 over an 8 x 8 tile.
fn bayer8(a: vec2<f32>) -> f32 {
    let b4 = bayer2(a * 0.25) * 0.25 + bayer2(a * 0.5);
    return b4 * 0.25 + bayer2(a);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let q = floor(uv * screen_px() / 4.0);
    let threshold = bayer8(q);
    // A slow lean across the screen so it reads as a sweep, not a flicker.
    let lean = (dot(canvas_at(uv), vec2<f32>(0.6, 0.8)) / (canvas_ratio() + 1.0) - 0.5) * 0.2;
    let t = p * 1.3 - 0.15 - lean;
    return masked(uv, select(0.0, 1.0, threshold < t));
}
