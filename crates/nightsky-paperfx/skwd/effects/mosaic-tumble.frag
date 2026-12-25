//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/organic.rs, MOSAIC_TUMBLE_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! skwd-paper ported it from gl-transitions (https://github.com/gl-transitions/gl-transitions),
//! transitions/Mosaic.glsl at d46ed97aadcb686466821bd98fa2359761de4bb5;
//! MIT License, Copyright (c) 2017-present gl-transitions contributors: skwd/GL-TRANSITIONS-LICENSE.
//! The original header, which skwd-paper left out:
//! // License: MIT
//! // Author: Xaychru

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform sampler2D u_tex_thumb_0;
uniform sampler2D u_tex_thumb_1;
uniform sampler2D u_tex_thumb_2;
uniform sampler2D u_tex_thumb_3;
uniform sampler2D u_tex_thumb_4;
uniform sampler2D u_tex_thumb_5;
uniform sampler2D u_tex_thumb_6;
uniform sampler2D u_tex_thumb_7;
uniform sampler2D u_tex_thumb_8;
uniform sampler2D u_tex_thumb_9;
uniform sampler2D u_tex_thumb_10;
uniform sampler2D u_tex_thumb_11;
uniform sampler2D u_tex_thumb_12;
uniform sampler2D u_tex_thumb_13;
uniform sampler2D u_tex_thumb_14;
uniform sampler2D u_tex_thumb_15;
uniform sampler2D u_tex_thumb_16;
uniform sampler2D u_tex_thumb_17;
uniform sampler2D u_tex_thumb_18;
uniform sampler2D u_tex_thumb_19;
uniform int u_thumb_count;
uniform float u_progress;
const float PI = 3.14159265358979323;
const int endx = 2;
const int endy = -1;
float Rand(vec2 v) { return fract(sin(dot(v.xy, vec2(12.9898, 78.233))) * 43758.5453); }
vec2 Rotate(vec2 v, float a) {
    mat2 rm = mat2(cos(a), -sin(a), sin(a), cos(a));
    return rm * v;
}
float CosInterpolation(float x) { return -cos(x * PI) / 2.0 + 0.5; }
vec4 sample_thumb(int idx, vec2 uv) {
    if (idx ==  0) return texture(u_tex_thumb_0,  uv);
    if (idx ==  1) return texture(u_tex_thumb_1,  uv);
    if (idx ==  2) return texture(u_tex_thumb_2,  uv);
    if (idx ==  3) return texture(u_tex_thumb_3,  uv);
    if (idx ==  4) return texture(u_tex_thumb_4,  uv);
    if (idx ==  5) return texture(u_tex_thumb_5,  uv);
    if (idx ==  6) return texture(u_tex_thumb_6,  uv);
    if (idx ==  7) return texture(u_tex_thumb_7,  uv);
    if (idx ==  8) return texture(u_tex_thumb_8,  uv);
    if (idx ==  9) return texture(u_tex_thumb_9,  uv);
    if (idx == 10) return texture(u_tex_thumb_10, uv);
    if (idx == 11) return texture(u_tex_thumb_11, uv);
    if (idx == 12) return texture(u_tex_thumb_12, uv);
    if (idx == 13) return texture(u_tex_thumb_13, uv);
    if (idx == 14) return texture(u_tex_thumb_14, uv);
    if (idx == 15) return texture(u_tex_thumb_15, uv);
    if (idx == 16) return texture(u_tex_thumb_16, uv);
    if (idx == 17) return texture(u_tex_thumb_17, uv);
    if (idx == 18) return texture(u_tex_thumb_18, uv);
    return texture(u_tex_thumb_19, uv);
}
void main() {
    vec2 p = v_uv - 0.5;
    vec2 rp = p;
    float rpr = (u_progress * 2.0 - 1.0);
    float z = -(rpr * rpr * 2.0) + 3.0;
    float az = abs(z);
    rp *= az;
    rp += mix(vec2(0.5, 0.5), vec2(float(endx) + 0.5, float(endy) + 0.5),
              CosInterpolation(u_progress) * CosInterpolation(u_progress));
    vec2 mrp = mod(rp, 1.0);
    vec2 crp = rp;
    int cx = int(floor(crp.x));
    int cy = int(floor(crp.y));
    bool onEnd = cx == endx && cy == endy;
    bool onStart = cx == 0 && cy == 0;
    if (onEnd) {
        frag = texture(u_tex_new, mrp);
    } else if (onStart) {
        frag = texture(u_tex_old, mrp);
    } else if (u_thumb_count > 0) {
        int idx = int(Rand(floor(crp) + vec2(7.3, 1.1)) * float(u_thumb_count));
        if (idx >= u_thumb_count) idx = u_thumb_count - 1;
        frag = sample_thumb(idx, mrp);
    } else {
        float ang = float(int(Rand(floor(crp)) * 4.0)) * 0.5 * PI;
        vec2 rotated = vec2(0.5) + Rotate(mrp - vec2(0.5), ang);
        if (Rand(floor(crp)) > 0.5) {
            frag = texture(u_tex_new, rotated);
        } else {
            frag = texture(u_tex_old, rotated);
        }
    }
}
