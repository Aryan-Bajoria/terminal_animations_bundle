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
    fn all_6_animations_pass_surface_audit() {
        let entries = animations();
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
}
