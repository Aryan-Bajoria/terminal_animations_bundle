pub mod animation;
pub mod color;
pub mod math;
pub mod surface;
pub mod terminal;
pub mod timing;
pub mod tui;

pub use animation::{
    AirflowOpts, AnimError, Animation, AnimationMeta, KeyAction, RenderMode, UpAxis,
};
pub use color::{add_rgb, build_oklab_lut, lerp_rgb, scale_rgb, ColorMode, Rgb};
pub use math::{
    braille_char, ease_in_out_cubic, ease_out_back, ease_out_cubic, hash2d, smoothstep, tick,
    value_noise2d, BAYER4, BRAILLE_BIT, QUADRANT_LUT, SHADE_BLOCKS, SPARKLE_GLYPHS, TICK_PERIOD,
};
pub use surface::{
    AnimCell, BoxStyle, Surface, SurfaceWidget, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, EMPTY_CELL,
};
pub use timing::CpuTimer;
pub use tui::run_cli;
