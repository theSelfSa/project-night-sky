// Pixelate: the old picture coarsens into big blocks, swaps, and the new
// one sharpens out of them.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let b = bell(p);
    // Up to 64-pixel blocks at the middle, stepping in powers of two.
    let block = exp2(floor(b * b * 6.0 + 0.0001));
    let px = screen_px();
    let q = (floor(uv * px / block) + 0.5) * block / px;
    // Blocks at the edge sample inside the screen, never the fill beyond it.
    let at = select(uv, min(q, vec2<f32>(1.0) - 0.5 / px), block > 1.5);
    var r = plain(at, 0.0);
    // The swap goes across in a quick ripple of blocks.
    let jitter = hash21(floor(uv * px / block) + seed()) * 0.08;
    r.m = select(0.0, 1.0, p > 0.46 + jitter);
    return r;
}
