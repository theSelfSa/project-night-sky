//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/cinematic.rs, IRIS_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! No gl-transitions original was found for it.

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform float u_progress;
void main() {
    vec2 c = v_uv - vec2(0.5);
    c.x *= 1.7777;
    float d = length(c);
    float r = u_progress * 1.2;
    float feather = 0.05;
    float t = smoothstep(r + feather, r - feather, d);
    float edge = exp(-abs(d - r) * 100.0);
    vec3 chrom = vec3(
        texture(u_tex_new, v_uv + vec2(0.012, 0.0) * edge).r,
        texture(u_tex_new, v_uv).g,
        texture(u_tex_new, v_uv - vec2(0.012, 0.0) * edge).b
    );
    vec4 a = texture(u_tex_old, v_uv);
    frag = mix(a, vec4(chrom, 1.0), t);
}
