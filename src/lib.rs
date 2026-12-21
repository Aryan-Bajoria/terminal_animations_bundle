//! Single registry of every bundle and animation in the workspace (L17).
//!
//! `anim-studio`, the integration tests and (via `anim-studio --list`) the
//! verification script all derive their animation lists from here, so adding
//! a bundle or animation only requires touching one place.

use anim_core::AnimationMeta;

/// A bundle crate: its display name, the binary that launches it, and its animations.
pub struct Bundle {
    /// Bundle label as used in `AnimationMeta::bundle`.
    pub name: &'static str,
    /// Primary CLI binary name of the bundle crate.
    pub bin: &'static str,
    /// Constructor for the bundle's animation registry.
    pub animations: fn() -> Vec<AnimationMeta>,
}

/// Every bundle in the workspace, in studio display order.
pub fn all_bundles() -> &'static [Bundle] {
    const BUNDLES: &[Bundle] = &[
        Bundle {
            name: "christmas",
            bin: "xmas-anim",
            animations: christmas_bundle::animations,
        },
        Bundle {
            name: "engineering",
            bin: "eng-anim",
            animations: engineering_bundle::animations,
        },
        Bundle {
            name: "food",
            bin: "food-anim",
            animations: food_bundle::animations,
        },
        Bundle {
            name: "cats",
            bin: "cats-anim",
            animations: cats_bundle::animations,
        },
        Bundle {
            name: "matrixes",
            bin: "matrixes-anim",
            animations: matrixes_bundle::animations,
        },
        Bundle {
            name: "gameplay",
            bin: "gameplay-anim",
            animations: gameplay_bundle::animations,
        },
        Bundle {
            name: "biology",
            bin: "bio-anim",
            animations: biology_bundle::animations,
        },
        Bundle {
            name: "algorithms",
            bin: "algo-anim",
            animations: algorithms_bundle::animations,
        },
    ];
    BUNDLES
}

/// Every animation from every bundle, in studio display order.
pub fn all_animations() -> Vec<AnimationMeta> {
    all_bundles()
        .iter()
        .flat_map(|b| (b.animations)())
        .collect()
}
