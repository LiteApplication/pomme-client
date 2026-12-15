//! The drawing calls every surface a mod draws on shares: the HUD, tooltip
//! blocks and screens. Coordinates are gui units; colors are ARGB.

use crate::bindings::pomme::mods::draw::{Op, Rect, Sprite, Text};

pub const OPAQUE_WHITE: u32 = 0xFFFF_FFFF;

/// The draw calls of one element, in the order they are made.
#[derive(Debug, Default)]
pub struct Canvas {
    ops: Vec<Op>,
}

impl Canvas {
    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        self.ops.push(Op::Rect(Rect {
            x,
            y,
            w: width,
            h: height,
            color,
        }));
    }

    /// The whole of `texture` (`namespace:path`) over the rectangle. A texture
    /// in the mod's own namespace is the file `assets/<namespace>/<path>` of
    /// the package.
    pub fn blit(&mut self, texture: &str, x: i32, y: i32, width: i32, height: i32) {
        self.blit_region(
            texture,
            [x, y, width, height],
            [0.0, 0.0, 1.0, 1.0],
            OPAQUE_WHITE,
        );
    }

    /// The part `uv` (`[u0, v0, u1, v1]`, fractions of the texture) of
    /// `texture` over `rect` (`[x, y, width, height]`), multiplied by `tint`.
    pub fn blit_region(&mut self, texture: &str, rect: [i32; 4], uv: [f32; 4], tint: u32) {
        let [x, y, w, h] = rect;
        let [u0, v0, u1, v1] = uv;
        self.ops.push(Op::Sprite(Sprite {
            texture: texture.to_owned(),
            x,
            y,
            w,
            h,
            u0,
            v0,
            u1,
            v1,
            tint,
        }));
    }

    pub fn draw_text(&mut self, text: &str, x: i32, y: i32, color: u32, shadow: bool) {
        self.ops.push(Op::Text(Text {
            x,
            y,
            text: text.to_owned(),
            color,
            shadow,
        }));
    }

    pub(crate) fn into_ops(self) -> Vec<Op> {
        self.ops
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}
