//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-shaders/src/effects/resources/classic.rs, CROSSWARP_FRAG, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.
//! skwd-paper ported it from gl-transitions (https://github.com/gl-transitions/gl-transitions),
//! transitions/crosswarp.glsl at d46ed97aadcb686466821bd98fa2359761de4bb5;
//! MIT License, Copyright (c) 2017-present gl-transitions contributors: skwd/GL-TRANSITIONS-LICENSE.
//! The original header, which skwd-paper left out:
//! // Author: Eke Péter <peterekepeter@gmail.com>
//! // License: MIT

#version 330 core
in vec2 v_uv;
out vec4 frag;
uniform sampler2D u_tex_old;
uniform sampler2D u_tex_new;
uniform float u_progress;
void main() {
    float x = u_progress;
    x = smoothstep(0.0, 1.0, (x * 2.0 + v_uv.x - 1.0));
    frag = mix(
        texture(u_tex_old, (v_uv - 0.5) * (1.0 - x) + 0.5),
        texture(u_tex_new, (v_uv - 0.5) * x + 0.5),
        x
    );
}
