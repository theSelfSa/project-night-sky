//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/organic.rs, ZOOM_BLUR_PULL_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! skwd-paper ported it from gl-transitions (https://github.com/gl-transitions/gl-transitions),
//! transitions/CrossZoom.glsl at d46ed97aadcb686466821bd98fa2359761de4bb5;
//! MIT License, Copyright (c) 2017-present gl-transitions contributors: skwd/GL-TRANSITIONS-LICENSE.
//! The original header, which skwd-paper left out:
//! // License: MIT
//! // Author: rectalogic

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform float u_progress;
const float PI = 3.14159265358979;
const float strength_v = 0.4;
float Linear_ease(float begin, float change, float duration, float time) {
    return change * time / duration + begin;
}
float Exponential_easeInOut(float begin, float change, float duration, float time) {
    if (time == 0.0) return begin;
    if (time == duration) return begin + change;
    time = time / (duration / 2.0);
    if (time < 1.0) return change / 2.0 * pow(2.0, 10.0 * (time - 1.0)) + begin;
    return change / 2.0 * (-pow(2.0, -10.0 * (time - 1.0)) + 2.0) + begin;
}
float Sinusoidal_easeInOut(float begin, float change, float duration, float time) {
    return -change / 2.0 * (cos(PI * time / duration) - 1.0) + begin;
}
float rand(vec2 co) {
    return fract(sin(dot(co.xy, vec2(12.9898, 78.233))) * 43758.5453);
}
vec4 crossFade(vec2 uv, float dissolve) {
    return mix(texture(u_tex_old, uv), texture(u_tex_new, uv), dissolve);
}
void main() {
    vec2 texCoord = v_uv;
    vec2 center = vec2(Linear_ease(0.25, 0.5, 1.0, u_progress), 0.5);
    float dissolve = Exponential_easeInOut(0.0, 1.0, 1.0, u_progress);
    float strength = Sinusoidal_easeInOut(0.0, strength_v, 0.5, u_progress);
    if (strength < 0.005) {
        frag = crossFade(texCoord, dissolve);
        return;
    }
    vec4 color = vec4(0.0);
    float total = 0.0;
    vec2 toCenter = center - texCoord;
    float offset = rand(v_uv);
    for (float t = 0.0; t <= 12.0; t++) {
        float percent = (t + offset) / 12.0;
        float weight = 4.0 * (percent - percent * percent);
        color += crossFade(texCoord + toCenter * percent * strength, dissolve) * weight;
        total += weight;
    }
    frag = color / total;
}
