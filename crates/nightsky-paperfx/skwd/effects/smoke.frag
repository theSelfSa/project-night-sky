//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/organic.rs, SMOKE_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! No gl-transitions original was found for it.

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform float u_progress;
float hash(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}
float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
               mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
float fbm(vec2 p) {
    float v = 0.0;
    float amp = 0.5;
    for (int i = 0; i < 6; i++) {
        v += amp * noise(p);
        p *= 2.0;
        amp *= 0.5;
    }
    return v;
}
vec2 warp_r;
float warpedFbm(vec2 p, float t) {
    vec2 q = vec2(fbm(p), fbm(p + vec2(5.2, 1.3)));
    warp_r = vec2(fbm(p + 6.0 * q + vec2(1.7, 9.2) + 0.25 * t),
                  fbm(p + 6.0 * q + vec2(8.3, 2.8) + 0.22 * t));
    return fbm(p + 5.0 * warp_r);
}
void main() {
    float p = u_progress;
    vec2 uv = v_uv;
    float t = p * 12.0;
    float fluid = warpedFbm(uv * 2.0, t);
    vec2 center = uv - 0.5;
    float dist = length(center * vec2(1.0, 0.7));
    float visibility = (1.0 - dist) * 1.2 + fluid * 0.7;
    float reveal_progress = p * 2.5 - 0.4;
    float reveal_mask = smoothstep(visibility - 0.4, visibility + 0.4, reveal_progress);
    float distort_strength = sin(p * 3.14159) * 0.35;
    vec2 warped_uv = uv + (warp_r - 0.5) * distort_strength;
    vec4 a = texture(u_tex_old, warped_uv);
    vec4 b = texture(u_tex_new, warped_uv);
    frag = mix(a, b, reveal_mask);
}
