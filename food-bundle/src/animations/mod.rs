pub mod pizza;
pub mod popcorn;
pub mod pourover;
pub mod ramen;
pub mod skillet;
pub mod sushi;

use anim_core::AnimationMeta;

pub fn animations() -> Vec<AnimationMeta> {
    vec![
        ramen::META,
        skillet::META,
        pourover::META,
        sushi::META,
        popcorn::META,
        pizza::META,
    ]
}

#[cfg(test)]
mod tests {
    use super::animations;
    use anim_core::{AirflowOpts, Surface};
    use std::collections::BTreeSet;

    #[test]
    fn exact_slug_order_and_metadata() {
        let list = animations();
        let slugs: Vec<&str> = list.iter().map(|m| m.slug).collect();
        assert_eq!(
            slugs,
            vec!["ramen", "skillet", "pourover", "sushi", "popcorn", "pizza"]
        );
        for meta in &list {
            assert_eq!(meta.bundle, "food");
            assert_eq!(meta.palettes.len(), 3, "{} palettes", meta.slug);
            assert_eq!(
                meta.palette_swatches.len(),
                3,
                "{} palette swatches",
                meta.slug
            );
        }
    }

    #[test]
    fn surface_audit_all_food_animations() {
        for meta in &animations() {
            for &pal in meta.palettes {
                let mut anim = (meta.build)(pal, &AirflowOpts::default())
                    .unwrap_or_else(|e| panic!("failed to build {} ({pal}): {e}", meta.slug));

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
                assert_eq!(
                    half_blocks, 0,
                    "{} ({pal}) emitted U+2580 half-block",
                    meta.slug
                );
                assert!(
                    bg_none_pct >= 95.0,
                    "{} ({pal}) bg_none={bg_none_pct:.1}% < 95%",
                    meta.slug
                );
                assert!(
                    attrs_seen.len() >= 2,
                    "{} ({pal}) expected multi-tier attrs, saw {attrs_seen:?}",
                    meta.slug
                );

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

                // Responsive & panic-free check at 40x12 and tiny 1x1
                for (w, h) in [(40, 12), (80, 24), (1, 1)] {
                    surf.resize(w, h);
                    anim.render(&mut surf, 0.75, 1.0 / 60.0);
                }
            }
        }
    }
}
