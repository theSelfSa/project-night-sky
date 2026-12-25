//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/classic.rs, COLOUR_DISTANCE_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! skwd-paper ported it from gl-transitions (https://github.com/gl-transitions/gl-transitions),
//! transitions/ColourDistance.glsl at d46ed97aadcb686466821bd98fa2359761de4bb5;
//! MIT License, Copyright (c) 2017-present gl-transitions contributors: skwd/GL-TRANSITIONS-LICENSE.
//! The original header, which skwd-paper left out:
//! // Author: P-Seebauer
//! // License: MIT

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform float u_progress;
const float power = 5.0;

vec4 transition(vec2 p) {
  vec4 fTex = texture(u_tex_old, p);
  vec4 tTex = texture(u_tex_new, p);
  float m = step(distance(fTex, tTex), u_progress);
  return mix(
    mix(fTex, tTex, m),
    tTex,
    pow(u_progress, power)
  );
}
void main() {
    frag = transition(v_uv);
}
