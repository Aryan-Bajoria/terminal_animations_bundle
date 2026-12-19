pub mod ambush;
pub mod common;
pub mod fishbowl;
pub mod laser;
pub mod loaf;
pub mod napper;
pub mod yarn;

use anim_core::AnimationMeta;

/// Returns all six cat-themed animations in exact bundle order.
pub fn animations() -> Vec<AnimationMeta> {
    vec![
        napper::META,
        laser::META,
        loaf::META,
        ambush::META,
        fishbowl::META,
        yarn::META,
    ]
}

#[cfg(test)]
mod tests {
    use super::animations;
    use anim_core::{AirflowOpts, AnimationMeta, Surface};
    use std::collections::BTreeSet;

    fn audit_animation(meta: &AnimationMeta) {
        let mut anim = (meta.build)(meta.default_palette(), &AirflowOpts::default())
            .unwrap_or_else(|e| panic!("failed to build {}: {}", meta.slug, e));

        let mut surf = Surface::new(100, 32);
        let mut snapshots = Vec::new();
        let mut half_blocks = 0usize;
        let mut bg_none_cells = 0usize;
        let mut total_cells = 0usize;
        let mut attrs_seen = BTreeSet::new();

        for t in [0.0, 0.5, 1.5, 3.0] {
            anim.render(&mut surf, t, 1.0 / 60.0);
            let snap = surf.cells.clone();
            for c in &snap {
                total_cells += 1;
                if c.glyph == '\u{2580}' {
                    half_blocks += 1;
                }
                if c.bg.is_none() {
                    bg_none_cells += 1;
                }
                attrs_seen.insert(c.attrs);
            }
            snapshots.push(snap);
        }

        let mut deltas = Vec::new();
        for i in 1..snapshots.len() {
            let changed = snapshots[i]
                .iter()
                .zip(snapshots[i - 1].iter())
                .filter(|(a, b)| a != b)
                .count();
            deltas.push(changed);
        }

        let bg_none_pct = (bg_none_cells as f64 / total_cells.max(1) as f64) * 100.0;
        assert!(
            half_blocks == 0 && bg_none_pct >= 95.0,
            "{} cell check failed: halfblocks={}, bg_none={:.1}%",
            meta.slug,
            half_blocks,
            bg_none_pct
        );
        assert!(
            attrs_seen.len() >= 2,
            "{} expected multi-tier attrs, saw {:?}",
            meta.slug,
            attrs_seen
        );
        assert!(
            deltas.iter().all(|&d| d > 0),
            "{} expected motion on every timestamp delta, got {:?}",
            meta.slug,
            deltas
        );
    }

    #[test]
    fn all_6_cat_animations_pass_surface_audit() {
        let all = animations();
        let slugs: Vec<&str> = all.iter().map(|m| m.slug).collect();
        assert_eq!(
            slugs,
            vec!["napper", "laser", "loaf", "ambush", "fishbowl", "yarn"]
        );
        for meta in &all {
            assert_eq!(meta.bundle, "cats");
            assert_eq!(meta.palettes.len(), 3);
            assert_eq!(meta.palette_swatches.len(), 3);
            audit_animation(meta);
        }
    }

    #[test]
    fn all_6_cat_animations_survive_small_and_all_palettes() {
        for meta in &animations() {
            for &pal in meta.palettes {
                let mut anim = (meta.build)(pal, &AirflowOpts::default()).unwrap_or_else(|e| {
                    panic!("failed to build {} palette {}: {}", meta.slug, pal, e)
                });
                for (w, h) in [(1, 1), (40, 12), (80, 24)] {
                    let mut surf = Surface::new(w, h);
                    for t in [0.0, 0.5, 1.5, 3.0, 12.5] {
                        anim.render(&mut surf, t, 1.0 / 60.0);
                    }
                }
            }
        }
    }
}
