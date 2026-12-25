//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/organic.rs, SOFT_WARP_FADE_FRAG, byte for byte.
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
void main() {
    float p = u_progress;
    float strength = sin(p * 3.14159) * 0.025;
    vec2 warp = vec2(
        noise(v_uv * 3.0 + vec2(0.0, p * 0.5)),
        noise(v_uv * 3.0 + vec2(p * 0.5, 0.0))
    ) - 0.5;
    vec2 uv_warped = v_uv + warp * strength;
    vec4 a = texture(u_tex_old, uv_warped);
    vec4 b = texture(u_tex_new, uv_warped);
    float t = smoothstep(0.05, 0.95, p);
    t = t * t * (3.0 - 2.0 * t);
    frag = mix(a, b, t);
}
