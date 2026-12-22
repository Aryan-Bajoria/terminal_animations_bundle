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
    fn all_cat_animations_pass_surface_audit() {
        let all = animations();
        assert!(!all.is_empty());
        let unique: BTreeSet<&str> = all.iter().map(|m| m.slug).collect();
        assert_eq!(unique.len(), all.len(), "duplicate animation slugs");
        for meta in &all {
            assert!(!meta.slug.is_empty());
            assert_eq!(meta.bundle, "cats");
            assert!(!meta.palettes.is_empty(), "{} palettes", meta.slug);
            assert_eq!(
                meta.palette_swatches.len(),
                meta.palettes.len(),
                "{} palette swatches",
                meta.slug
            );
            audit_animation(meta);
        }
    }

    #[test]
    fn all_cat_animations_survive_small_and_all_palettes() {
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

    /// M7/H1 regression net: every size in 1..=60 x 1..=30 (incl. rows 8-9 with cols >= 16),
    /// a huge 500x150 surface, far-future times, and a resize after a long run.
    #[test]
    fn size_and_time_sweep_is_panic_free() {
        let n = animations().len();
        assert!(n > 0);
        for meta in &animations() {
            let mut anim = (meta.build)(meta.default_palette(), &AirflowOpts::default())
                .unwrap_or_else(|e| panic!("failed to build {}: {}", meta.slug, e));
            let mut surf = Surface::new(1, 1);
            for cols in 1..=60usize {
                for rows in 1..=30usize {
                    surf.resize(cols, rows);
                    let t0 = [0.0, 3600.0, 1e7][(cols + rows) % 3];
                    anim.render(&mut surf, t0, 1.0 / 60.0);
                    anim.render(&mut surf, t0 + 1.0 / 60.0, 1.0 / 60.0);
                }
            }
            surf.resize(500, 150);
            for t in [0.0, 3600.0, 1e7] {
                anim.render(&mut surf, t, 1.0 / 60.0);
                anim.render(&mut surf, t + 1.0 / 60.0, 1.0 / 60.0);
            }
            for t in [0.0, 3600.0, 1e7, 1e12, -5.0] {
                for (w, h) in [(16, 8), (16, 9), (40, 8), (60, 9), (80, 24)] {
                    surf.resize(w, h);
                    anim.render(&mut surf, t, 1.0 / 60.0);
                    anim.render(&mut surf, t + 1.0 / 60.0, 1.0 / 60.0);
                }
            }
        }
    }

    /// Resize after a long run: 80x24 to t=600, then 200x60; each of the next 10 frames
    /// must stay under 8 ms in release builds.
    #[test]
    fn resize_after_long_run_stays_fast() {
        for meta in &animations() {
            let mut anim = (meta.build)(meta.default_palette(), &AirflowOpts::default())
                .unwrap_or_else(|e| panic!("failed to build {}: {}", meta.slug, e));
            let mut surf = Surface::new(80, 24);
            let mut t = 0.0;
            while t < 600.0 {
                anim.render(&mut surf, t, 1.0 / 60.0);
                t += 0.25;
            }
            surf.resize(200, 60);
            for i in 0..10 {
                let start = anim_core::CpuTimer::start();
                anim.render(&mut surf, 600.0 + i as f64 / 60.0, 1.0 / 60.0);
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                if cfg!(not(debug_assertions)) {
                    assert!(
                        ms < 8.0,
                        "{} frame {i} after resize took {ms:.2} ms",
                        meta.slug
                    );
                }
            }
        }
    }
}
