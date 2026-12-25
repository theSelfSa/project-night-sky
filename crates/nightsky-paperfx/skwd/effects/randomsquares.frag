//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/classic.rs, RANDOMSQUARES_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! skwd-paper ported it from gl-transitions (https://github.com/gl-transitions/gl-transitions),
//! transitions/randomsquares.glsl at d46ed97aadcb686466821bd98fa2359761de4bb5;
//! MIT License, Copyright (c) 2017-present gl-transitions contributors: skwd/GL-TRANSITIONS-LICENSE.
//! The original header, which skwd-paper left out:
//! // Author: gre
//! // License: MIT

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform float u_progress;
const ivec2 size = ivec2(10, 10);
const float smoothness = 0.5;
 
float rand (vec2 co) {
  return fract(sin(dot(co.xy ,vec2(12.9898,78.233))) * 43758.5453);
}

vec4 transition(vec2 p) {
  float r = rand(floor(vec2(size) * p));
  float m = smoothstep(0.0, -smoothness, r - (u_progress * (1.0 + smoothness)));
  return mix(texture(u_tex_old, p), texture(u_tex_new, p), m);
}
void main() {
    frag = transition(v_uv);
}
