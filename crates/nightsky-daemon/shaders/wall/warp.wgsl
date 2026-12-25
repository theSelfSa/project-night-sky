// Warp: the old picture is pulled into a pinch at the origin, its colours
// fringing; at the peak the new picture punches out of the same point,
// overshoots a little and settles flat. The canvas's edges stay put, so the
// pictures always fill it.
// How far the canvas's edge is from the origin, going along `dir`: the
// nearer of the two edges ahead, blended near the corners (a smooth minimum
// is never more than the true one) so the lens has no crease there.
fn edge_along(dir: vec2<f32>) -> f32 {
    let o = origin();
    let w = canvas_ratio();
    var tx = 1e3;
    var ty = 1e3;
    if (dir.x > 1e-5) {
        tx = (w - o.x) / dir.x;
    } else if (dir.x < -1e-5) {
        tx = -o.x / dir.x;
    }
    if (dir.y > 1e-5) {
        ty = (1.0 - o.y) / dir.y;
    } else if (dir.y < -1e-5) {
        ty = -o.y / dir.y;
    }
    let k = 0.35;
    let h = max(k - abs(tx - ty), 0.0) / k;
    return max(min(tx, ty) - h * h * k * 0.25, 1e-3);
}

fn lens(c: vec2<f32>, k: f32) -> vec2<f32> {
    // A pinch strongest at the origin and nothing at the canvas's edge:
    // r' = r (1 + k (1 - r/B)²) with B the edge's distance that way, which
    // never folds and never reaches past the edge for k up to 3.
    let o = origin();
    let d = c - o;
    let r = length(d);
    if (r < 1e-6) {
        return o;
    }
    let f = 1.0 - clamp(r / edge_along(d / r), 0.0, 1.0);
    return o + d * (1.0 + k * f * f);
}

fn fringed(t: texture_2d<f32>, place: vec4<f32>, fill: vec4<f32>, tile: bool, c: vec2<f32>, k: f32, fringe: f32) -> vec4<f32> {
    let a = placed(t, place, fill, tile, uv_of(lens(c, k * (1.0 + fringe))));
    let b = placed(t, place, fill, tile, uv_of(lens(c, k)));
    let cc = placed(t, place, fill, tile, uv_of(lens(c, k * (1.0 - fringe))));
    return vec4<f32>(a.r, b.g, cc.b, b.a);
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let into = smoothstep(0.0, 0.5, p);
    // Out: from the full pinch to flat, passing a little beyond flat.
    let q = smoothstep(0.5, 0.92, p);
    let out = (1.0 - q) * 2.4 - sin(q * 3.14159) * 0.18;
    let fringe = 0.08 * bell(p);
    var r: Mix;
    r.from_c = fringed(from_tex, u.from_place, u.from_fill, tiles(1.0), c, into * into * 2.4, fringe);
    r.to_c = fringed(to_tex, u.to_place, u.to_fill, tiles(2.0), c, out, fringe);
    // The new picture fills from the centre out as it punches through.
    let d = length(c - origin());
    let front = mix(-0.05, reach() * 1.1, smoothstep(0.47, 0.75, p));
    r.m = 1.0 - soft(front, 0.05, d);
    r.deco = light(u.flash, exp(-pow((p - 0.5) * 18.0, 2.0)) * 0.6 * exp(-d * 4.0));
    return r;
}
