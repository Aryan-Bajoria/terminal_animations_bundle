pub mod gear_train;
pub mod oscilloscope;
pub mod pcb_traces;
pub mod stress_truss;
pub mod wind_tunnel;

use anim_core::AnimationMeta;

pub fn animations() -> Vec<AnimationMeta> {
    vec![
        gear_train::META,
        pcb_traces::META,
        wind_tunnel::META,
        oscilloscope::META,
        stress_truss::META,
    ]
}
