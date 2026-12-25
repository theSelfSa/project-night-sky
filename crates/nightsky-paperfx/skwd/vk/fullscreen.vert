//! skwd-paper (https://github.com/liixini/skwd-paper) at ab6d71d6abaeb0f519003c11ff968c9dc296ed11,
//! crates/paper-vk/shaders/fullscreen.vert, byte for byte.
//! Copyright (c) 2025-2026 liixini. MIT License: skwd/LICENSE.

#version 450
layout(location = 0) out vec2 v_uv;
layout(push_constant) uniform PC { vec2 uv_scale; vec2 uv_off; int fill; float blur; float dim; float background_blur; vec4 background; } pc;
void main() {
    vec2 pos = vec2((gl_VertexIndex << 1) & 2, gl_VertexIndex & 2);
    gl_Position = vec4(pos * 2.0 - 1.0, 0.0, 1.0);
    v_uv = pos * pc.uv_scale + pc.uv_off;
}
