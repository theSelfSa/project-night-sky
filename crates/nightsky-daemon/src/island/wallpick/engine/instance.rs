// Adapted from skwd-wall by liixini (MIT), src/contracts/rendering/snapshot.rs and
// src/rendering/scene/pipeline/geometry.rs at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! One card as the card shader (`shaders/pick/item.wgsl`) reads it: fifteen
//! four-wide attributes a card, one instanced draw for them all.

/// `misc[3]` bits the shader reads.
pub const HEX: u32 = 1;
pub const WOBBLE: u32 = 32;
pub const PROJECTED: u32 = 128;
pub const RIBBON_COLUMNS: u32 = 4096;
pub const GHOST: u32 = 8192;
pub const BACKFACE: u32 = 32768;
pub const UNFRAMED_RECT: u32 = 131_072;
pub const CHAMFER: u32 = 262_144;
/// Which of `misc` holds the bits above.
pub const INSTANCE_FLAGS: usize = 3;
/// A shape code in bits 8 to 11: 0 hexagon, 1-4 triangle (by direction),
/// 5 diamond, 6 rhombus, 7 circle.
pub const SHAPE_SHIFT: u32 = 8;
pub const CIRCLE: u32 = 7;

/// `misc[0]`: where the card's picture comes from.
pub const SOURCE_NONE: u32 = 0;
pub const SOURCE_NEAR: u32 = 1;
pub const SOURCE_FAR: u32 = 2;
/// The full-size picture (t4): what plays on a card.
pub const SOURCE_FULL: u32 = 3;

/// A card for the shader: rect is centre and half extents (pixels); fill the
/// colour under the picture (premultiplied by nothing: straight); params is
/// skew, border width, opacity, picture fade; uv the atlas rectangle; crop
/// the cover crop inside it; misc source, layer, clip, flags.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstanceRaw {
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub fill: [f32; 4],
    pub tint: [f32; 4],
    pub border: [f32; 4],
    pub params: [f32; 4],
    pub uv: [f32; 4],
    pub crop: [f32; 4],
    pub misc: [u32; 4],
    pub flip: [f32; 4],
    pub shape: [f32; 4],
    pub quad_a: [f32; 4],
    pub quad_b: [f32; 4],
    pub quad_w: [f32; 4],
    pub quad_l: [f32; 4],
}

impl Default for InstanceRaw {
    fn default() -> Self {
        Self {
            rect: [0.0; 4],
            radii: [0.0; 4],
            fill: [0.0; 4],
            tint: [0.0; 4],
            border: [0.0; 4],
            params: [0.0; 4],
            uv: [0.0, 0.0, 1.0, 1.0],
            crop: [0.0, 0.0, 1.0, 1.0],
            misc: [0; 4],
            flip: [0.0; 4],
            shape: [0.0; 4],
            quad_a: [0.0; 4],
            quad_b: [0.0; 4],
            quad_w: [1.0; 4],
            quad_l: [0.0; 4],
        }
    }
}

/// The shader's globals: the target's size, seconds (for nothing that
/// runs at rest), the whole picker's visibility, and the grid's clip.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Globals {
    pub resolution: [f32; 2],
    pub time: f32,
    pub vis: f32,
    pub clip: [f32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_what_the_shader_reads() {
        assert_eq!(size_of::<InstanceRaw>(), 15 * 16);
        assert_eq!(size_of::<Globals>(), 32);
        let wgsl = include_str!("../../../../shaders/pick/item.wgsl");
        for (name, value) in [("PROJECTED", PROJECTED), ("RIBBON_COLUMNS", RIBBON_COLUMNS), ("GHOST", GHOST), ("BACKFACE", BACKFACE), ("UNFRAMED_RECT", UNFRAMED_RECT), ("CHAMFER", CHAMFER)] {
            assert!(wgsl.contains(&format!("const {name}: u32 = {value}u;")), "{name}");
        }
        assert!(wgsl.contains("shape == 7u"));
    }
}
