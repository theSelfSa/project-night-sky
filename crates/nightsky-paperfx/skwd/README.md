# skwd-paper's shaders

Everything in this folder comes from skwd-paper (https://github.com/liixini/skwd-paper)
at commit `ab6d71d6abaeb0f519003c11ff968c9dc296ed11`, MIT License, Copyright (c)
2025-2026 liixini (`LICENSE`). build.rs turns it into Direct3D 11 shaders.

- `effects/*.frag`: the 30 effects "random" picks from, each the GLSL 3.30 text of one
  string constant in `crates/paper-shaders/src/effects/resources/{classic,cinematic,organic}.rs`.
- `studio/*.glsl`: `crates/paper-shaders/src/effects/resources/studio/`, joined as
  skwd's `studio.rs` joins them.
- `studio/environment.rgba.z`: `studio/environment.rgba` (1536×1024 RGBA8, three.js,
  MIT, `studio/THREE-LICENSE`), zlib-compressed. Its SHA-256 uncompressed is
  `a50383269b3993a29dd1a988d3eac67411b1fef17c38eb5cd3b27347fca5f463`, as upstream.
- `glsl/`: `crates/paper-shaders/glsl/` (the sand shaders).
- `vk/`: `crates/paper-vk/shaders/` (the fullscreen vertex shaders and the fade's blit).

Each file is byte for byte upstream's, with CRLF made LF, after a `//!` notice that
build.rs removes before use. Nineteen effects are skwd-paper's ports of gl-transitions
(https://github.com/gl-transitions/gl-transitions, MIT, `GL-TRANSITIONS-LICENSE`);
skwd-paper left their author headers out, and each file's notice restores the one of
the upstream file it matches. heat-melt also carries webgl-noise's simplex noise
(MIT, `WEBGL-NOISE-LICENSE`). `drawing` is not here: it needs pen strokes.
