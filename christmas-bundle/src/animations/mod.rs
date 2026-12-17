pub mod advent_calendar;
pub mod christmas_tree;
pub mod fairy_bokeh;
pub mod glass_bauble;
pub mod holly_wreath;
pub mod icicle_lights;

use anim_core::AnimationMeta;

pub fn animations() -> Vec<AnimationMeta> {
    vec![
        christmas_tree::META,
        glass_bauble::META,
        fairy_bokeh::META,
        icicle_lights::META,
        holly_wreath::META,
        advent_calendar::META,
    ]
}
