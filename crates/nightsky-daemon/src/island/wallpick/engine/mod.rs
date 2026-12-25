//! The wallpaper picker's card engine, adapted from skwd-wall by liixini
//! (MIT; the files that came from it say so at their top, with the commit;
//! the licence is in THIRD-PARTY-NOTICES.md).
//!
//! - `scene`, `views`, `view_hand`: where every card is each frame, as
//!   instances for one draw.
//! - `layout`, `hand`, `geom`: the views' looks and the hand's 3D maths.
//! - `anim`: curves and springs (Project Night Sky's own).
//! - `atlas`: where each card's picture sits on the graphics card.
//! - `instance`: one card as the shader reads it.
//! - `pipeline`: the Direct3D 11 draw (the shader is `shaders/pick/item.wgsl`).

pub mod anim;
pub mod atlas;
mod geom;
pub mod hand;
pub mod instance;
pub mod layout;
pub mod pipeline;
pub mod scene;
pub mod style;
#[cfg(test)]
mod tests;
mod view_hand;
mod views;

/// The card shader, compiled by build.rs: `ITEM_VS` and `ITEM_PS`.
pub mod shaders {
    include!(concat!(env!("OUT_DIR"), "/pick_shaders.rs"));
}
