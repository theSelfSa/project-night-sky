// Fade: one picture into the other.
fn transition(uv: vec2<f32>) -> Mix {
    return masked(uv, progress());
}
