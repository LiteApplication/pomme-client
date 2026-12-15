//! Vanilla `ARGB` helpers for packed 0xAARRGGBB colors.

pub(super) fn alpha(color: u32) -> f32 {
    channel(color, 24)
}

pub(super) fn red(color: u32) -> f32 {
    channel(color, 16)
}

pub(super) fn green(color: u32) -> f32 {
    channel(color, 8)
}

pub(super) fn blue(color: u32) -> f32 {
    channel(color, 0)
}

pub(super) fn color_from_float(alpha: f32, red: f32, green: f32, blue: f32) -> u32 {
    (as_8_bit_channel(alpha) << 24
        | as_8_bit_channel(red) << 16
        | as_8_bit_channel(green) << 8
        | as_8_bit_channel(blue)) as u32
}

/// `ARGB.scaleRGB(color, scaleR, scaleG, scaleB)`, keeping the alpha.
pub(super) fn scale_rgb(color: u32, scale_r: f32, scale_g: f32, scale_b: f32) -> u32 {
    color & 0xFF00_0000
        | scaled_channel(color, 16, scale_r) << 16
        | scaled_channel(color, 8, scale_g) << 8
        | scaled_channel(color, 0, scale_b)
}

fn scaled_channel(color: u32, shift: u32, scale: f32) -> u32 {
    (((color >> shift & 0xFF) as f32 * scale) as i32).clamp(0, 255) as u32
}

fn channel(color: u32, shift: u32) -> f32 {
    ((color >> shift) & 0xFF) as f32 / 255.0
}

fn as_8_bit_channel(value: f32) -> i32 {
    (value * 255.0).floor() as i32
}
