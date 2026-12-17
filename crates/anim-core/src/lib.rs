pub mod animation;
pub mod color;
pub mod math;
pub mod surface;
pub mod terminal;
pub mod tui;

pub use animation::{AirflowOpts, Animation, AnimationMeta, KeyAction};
pub use color::{add_rgb, build_oklab_lut, clamp01, lerp_rgb, scale_rgb, ColorMode, Rgb};
pub use math::{
    braille_char, clamp, ease_in_out_cubic, ease_out_back, ease_out_cubic, hash2d, py_mod_f64,
    py_mod_i32, smoothstep, value_noise2d, BAYER4, BRAILLE_BIT, QUADRANT_LUT, SHADE_BLOCKS,
    SPARKLE_GLYPHS,
};
pub use surface::{AnimCell, BoxStyle, Surface, SurfaceWidget, EMPTY_CELL};
pub use tui::run_cli;
