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

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{AirflowOpts, Surface};
    use std::collections::BTreeSet;
    use std::time::Instant;

    #[test]
    fn all_christmas_animations_render_cleanly() {
        let metas = animations();
        assert!(!metas.is_empty());

        let mut slugs = BTreeSet::new();
        for meta in &metas {
            assert!(slugs.insert(meta.slug), "duplicate slug {}", meta.slug);
            assert!(!meta.palettes.is_empty(), "{} has no palettes", meta.slug);

            for &pal in meta.palettes {
                let mut anim = (meta.build)(pal, &AirflowOpts::default())
                    .unwrap_or_else(|e| panic!("failed to build {} ({pal}): {e}", meta.slug));

                let mut surf = Surface::new(100, 32);
                let mut snapshots = Vec::new();
                for t in [0.0, 0.5, 1.5, 3.0] {
                    anim.render(&mut surf, t, 1.0 / 60.0);
                    for c in &surf.cells {
                        assert_ne!(c.glyph, '\u{2580}', "{} ({pal}) emitted U+2580", meta.slug);
                        assert!(
                            c.bg.is_none(),
                            "{} ({pal}) set non-None bg {:?}",
                            meta.slug,
                            c.bg
                        );
                        let cp = c.glyph as u32;
                        assert!(
                            !(0xE000..=0xF8FF).contains(&cp),
                            "{} ({pal}) emitted PUA glyph U+{cp:04X}",
                            meta.slug
                        );
                    }
                    snapshots.push(surf.cells.clone());
                }

                for i in 1..snapshots.len() {
                    let changed = snapshots[i]
                        .iter()
                        .zip(snapshots[i - 1].iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    assert!(
                        changed > 0,
                        "{} ({pal}) expected motion between step {} and {}",
                        meta.slug,
                        i - 1,
                        i
                    );
                }
            }
        }
        assert_eq!(slugs.len(), metas.len());
    }

    #[test]
    fn sweep_small_sizes_large_size_and_high_t() {
        let metas = animations();
        assert!(!metas.is_empty());
        let opts = AirflowOpts::default();

        for meta in &metas {
            let pal = meta.palettes[0];
            let mut anim = (meta.build)(pal, &opts)
                .unwrap_or_else(|e| panic!("failed to build {} ({pal}): {e}", meta.slug));

            // Every (cols, rows) in 1..=60 x 1..=30, 2 frames each.
            let mut surf = Surface::new(1, 1);
            for cols in 1..=60 {
                for rows in 1..=30 {
                    surf.resize(cols, rows);
                    anim.render(&mut surf, 0.0, 1.0 / 60.0);
                    anim.render(&mut surf, 1.25, 1.0 / 60.0);
                }
            }

            // Large 500x150 surface and large timestamps t in {0, 3600, 1e7}.
            surf.resize(500, 150);
            for &t in &[0.0_f64, 3600.0, 1e7] {
                anim.render(&mut surf, t, 1.0 / 60.0);
                for c in &surf.cells {
                    assert_ne!(c.glyph, '\u{2580}', "{} emitted U+2580 at t={t}", meta.slug);
                    assert!(c.bg.is_none(), "{} set bg at t={t}", meta.slug);
                }
            }
        }
    }

    #[test]
    fn resize_after_long_run_meets_frame_budget() {
        let metas = animations();
        let opts = AirflowOpts::default();

        for meta in &metas {
            let pal = meta.palettes[0];
            let mut anim = (meta.build)(pal, &opts)
                .unwrap_or_else(|e| panic!("failed to build {} ({pal}): {e}", meta.slug));

            // Run at 80x24 up to t=600.
            let mut surf = Surface::new(80, 24);
            for &t in &[0.0, 60.0, 300.0, 600.0] {
                anim.render(&mut surf, t, 1.0 / 60.0);
            }

            // Resize to 200x60 and check next 10 frames.
            surf.resize(200, 60);
            for i in 0..10 {
                let t = 600.0 + (i as f64 + 1.0) / 60.0;
                let start = Instant::now();
                anim.render(&mut surf, t, 1.0 / 60.0);
                let elapsed = start.elapsed();
                if !cfg!(debug_assertions) {
                    assert!(
                        elapsed.as_secs_f64() * 1000.0 < 8.0,
                        "{} frame {i} after resize took {:.2} ms (>= 8 ms)",
                        meta.slug,
                        elapsed.as_secs_f64() * 1000.0
                    );
                }
            }
        }
    }
}
