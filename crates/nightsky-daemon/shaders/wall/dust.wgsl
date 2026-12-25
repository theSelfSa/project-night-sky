// Dust: the old picture crumbles into grains that blow away along the axis
// in a wind wave, uncovering the new one. When the old picture's subject is
// known, the background goes first and the subject holds a beat, then goes
// last. Each pixel looks back upwind for a grain drifting over it, so no
// particles are needed.
const GRAIN: f32 = 0.0065;
const LOOK: i32 = 9;

// When a grain lets go (0 to 0.78), and how long it lives.
fn release(id: vec2<f32>) -> f32 {
    let centre = (id + 0.5) * GRAIN;
    let s = span();
    let along = clamp((dot(centre, axis()) - s.x) / max(s.y - s.x, 1e-4), 0.0, 1.0);
    let held = from_subject(uv_of(centre));
    // Two octaves: finer ones move a grain by under 0.02, unseen at its size.
    let w = centre * 4.0 + seed() * 11.0;
    let wave = ((vnoise(w) * 0.5 + vnoise(w * 2.0) * 0.25) / 0.75 - 0.5) * 0.11;
    return clamp(along * 0.46 + hash21(id + seed() * 5.0) * 0.1 + held * 0.22 + wave, 0.0, 0.78);
}

const LIFE: f32 = 0.22;

// The earliest a grain can let go, from its place alone: the noise and the
// subject only ever move it later by at most these, so a grain whose window
// can't hold `p` is passed over without them (it looks exactly the same).
fn earliest(id: vec2<f32>) -> f32 {
    let centre = (id + 0.5) * GRAIN;
    let s = span();
    let along = clamp((dot(centre, axis()) - s.x) / max(s.y - s.x, 1e-4), 0.0, 1.0);
    return along * 0.46 - 0.07;
}

fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let ax = axis();
    let across = vec2<f32>(-ax.y, ax.x);
    let q = c / GRAIN;
    let own = floor(q);
    var r: Mix;
    r.from_c = from_at(uv);
    r.to_c = to_at(uv);
    // Its own grain is still here until it lets go.
    r.m = select(0.0, 1.0, p > release(own));
    r.deco = vec4<f32>(0.0);
    // A grain from upwind drifting over this pixel.
    for (var k = 1; k <= LOOK; k++) {
        let back = q - ax * f32(k) + across * (hash21(own + f32(k) * 3.7) - 0.5) * 1.2;
        let id = floor(back);
        let lo = earliest(id);
        if (p <= max(lo, 0.0) || p >= min(lo + 0.1 + 0.22 + 0.14, 0.78) + LIFE) {
            continue;
        }
        let t0 = release(id);
        let age = clamp((p - t0) / LIFE, 0.0, 1.0);
        if (age <= 0.0 || age >= 1.0) {
            continue;
        }
        let h = hash21(id * 1.31 + seed());
        let travel = pow(age, 1.5) * f32(LOOK) * (0.7 + 0.3 * h);
        let sway = sin(age * 6.0 + h * 30.0) * age * 1.3;
        let centre = id + 0.5 + ax * travel + across * sway;
        let size = 0.5 * (1.0 - age) * (0.8 + 0.4 * h);
        let off = q - centre;
        if (abs(dot(off, ax)) < size && abs(dot(off, across)) < size) {
            // The grain carries the bit of picture it came from.
            let src = uv_of((id + 0.5 + off) * GRAIN);
            let fade = 1.0 - age * age;
            r.from_c = from_at(src);
            r.m = 1.0 - fade;
            r.deco = light(u.tint, 0.18 * fade * bell(p));
            break;
        }
    }
    return r;
}
