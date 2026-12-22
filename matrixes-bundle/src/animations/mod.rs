pub mod binary;
pub mod dotrain;
pub mod hexdump;
pub mod plasma;
pub mod radar;
pub mod traces;

use anim_core::AnimationMeta;

pub fn animations() -> Vec<AnimationMeta> {
    vec![
        binary::META,
        hexdump::META,
        dotrain::META,
        traces::META,
        plasma::META,
        radar::META,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{AirflowOpts, Surface};
    use std::collections::BTreeSet;

    #[test]
    fn matrixes_animations_register_in_exact_order() {
        let entries = animations();
        let slugs: Vec<&str> = entries.iter().map(|m| m.slug).collect();
        assert_eq!(
            slugs,
            vec!["binary", "hexdump", "dotrain", "traces", "plasma", "radar"]
        );
        for meta in &entries {
            assert_eq!(meta.bundle, "matrixes");
            assert_eq!(meta.palettes.len(), 3);
            assert_eq!(meta.palette_swatches.len(), 3);
        }
    }

    #[test]
    fn every_registered_animation_passes_surface_audit() {
        let entries = animations();
        assert!(!entries.is_empty());
        let unique: BTreeSet<&str> = entries.iter().map(|m| m.slug).collect();
        assert_eq!(unique.len(), entries.len(), "duplicate slugs registered");
        for meta in &entries {
            for &palette in meta.palettes {
                let mut anim = (meta.build)(palette, &AirflowOpts::default()).unwrap_or_else(|e| {
                    panic!("failed to build {} ({}): {}", meta.slug, palette, e)
                });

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

                let bg_none_pct = (bg_none_cells as f64 / total_cells.max(1) as f64) * 100.0;
                assert!(
                    half_blocks == 0 && bg_none_pct >= 95.0,
                    "{} ({}) cell check failed: halfblocks={}, bg_none={:.1}%",
                    meta.slug,
                    palette,
                    half_blocks,
                    bg_none_pct
                );
                assert!(
                    attrs_seen.len() >= 2,
                    "{} ({}) expected >=2 attrs, saw {:?}",
                    meta.slug,
                    palette,
                    attrs_seen
                );

                for i in 1..snapshots.len() {
                    let changed = snapshots[i]
                        .iter()
                        .zip(snapshots[i - 1].iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    assert!(
                        changed > 0,
                        "{} ({}) had zero cell delta on step {}",
                        meta.slug,
                        palette,
                        i
                    );
                }
            }

            // Small-terminal panic-free guard (40x12 and 80x24)
            for (w, h) in [(40, 12), (80, 24)] {
                let mut anim = (meta.build)(meta.default_palette(), &AirflowOpts::default())
                    .expect("build small");
                let mut surf = Surface::new(w, h);
                anim.render(&mut surf, 0.0, 1.0 / 60.0);
                anim.render(&mut surf, 1.5, 1.0 / 60.0);
            }
        }
    }

    fn assert_surface_clean(slug: &str, surf: &Surface, ctx: &str) {
        for c in &surf.cells {
            assert!(
                c.glyph != '\u{2580}',
                "{slug} {ctx}: emitted U+2580 half block"
            );
            assert!(c.bg.is_none(), "{slug} {ctx}: set a background colour");
            let cp = c.glyph as u32;
            assert!(
                !(0xE000..=0xF8FF).contains(&cp),
                "{slug} {ctx}: emitted private-use glyph U+{cp:04X}"
            );
        }
    }

    /// M7: every size from 1x1 to 60x30 (two frames each), a huge surface, and
    /// far-future timestamps must render without panicking (debug builds check
    /// arithmetic overflow, catching M3-class bugs).
    #[test]
    fn size_and_time_sweep_never_panics() {
        let entries = animations();
        let times = [0.0, 3600.0, 1e7];
        for meta in &entries {
            let mut anim =
                (meta.build)(meta.default_palette(), &AirflowOpts::default()).expect("build sweep");
            for cols in 1..=60usize {
                for rows in 1..=30usize {
                    let mut surf = Surface::new(cols, rows);
                    for (i, &t) in times.iter().enumerate() {
                        // Two frames per size per timestamp; vary which pair.
                        let t1 = t + (cols * 31 + rows * 7 + i) as f64 * 0.013;
                        anim.render(&mut surf, t1, 1.0 / 60.0);
                        anim.render(&mut surf, t1 + 1.0 / 60.0, 1.0 / 60.0);
                    }
                    let ctx = format!("{cols}x{rows}");
                    assert_surface_clean(meta.slug, &surf, &ctx);
                }
            }
            let mut big = Surface::new(500, 150);
            for &t in &times {
                anim.render(&mut big, t, 1.0 / 60.0);
                anim.render(&mut big, t + 1.0 / 60.0, 1.0 / 60.0);
                assert_surface_clean(meta.slug, &big, &format!("500x150 t={t}"));
            }
        }
    }

    /// M7: run at 80x24 for 600 s of animation time, then resize to 200x60. The
    /// first frames after the resize (layout rebuild) must stay within budget.
    #[test]
    fn resize_after_long_run_stays_within_frame_budget() {
        let entries = animations();
        for meta in &entries {
            let mut anim = (meta.build)(meta.default_palette(), &AirflowOpts::default())
                .expect("build resize");
            let mut small = Surface::new(80, 24);
            let dt = 1.0 / 60.0;
            let mut t = 0.0;
            // Sparse frames up to t = 600 (layouts depend on size, not history).
            while t < 600.0 {
                anim.render(&mut small, t, dt);
                t += 0.75;
            }
            for _ in 0..60 {
                anim.render(&mut small, t, dt);
                t += dt;
            }
            let mut big = Surface::new(200, 60);
            for frame in 0..10 {
                let st = anim_core::CpuTimer::start();
                anim.render(&mut big, t, dt);
                let ms = st.elapsed().as_secs_f64() * 1000.0;
                t += dt;
                if !cfg!(debug_assertions) {
                    assert!(
                        ms < 8.0,
                        "{} frame {} after resize took {:.2} ms (budget 8 ms)",
                        meta.slug,
                        frame,
                        ms
                    );
                }
            }
            assert_surface_clean(meta.slug, &big, "after resize");
        }
    }
}
