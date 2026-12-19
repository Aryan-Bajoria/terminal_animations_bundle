pub mod defense;
pub mod dungeon;
pub mod life;
pub mod polygon;
pub mod sand;
pub mod warp;

use anim_core::AnimationMeta;

/// Deterministic 64-bit xorshift PRNG for reproducible time-driven simulations.
#[derive(Clone, Copy)]
pub(crate) struct SeededRng(u64);

impl SeededRng {
    pub(crate) fn from_seed(seed: u64) -> Self {
        Self(if seed == 0 {
            0xCAFE_BABE_DEAD_BEEF
        } else {
            seed
        })
    }

    #[inline]
    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline]
    pub(crate) fn gen_index(&mut self, len: usize) -> usize {
        if len <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % len
    }

    #[inline]
    pub(crate) fn gen_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }
}

pub fn animations() -> Vec<AnimationMeta> {
    vec![
        dungeon::META,
        warp::META,
        polygon::META,
        sand::META,
        life::META,
        defense::META,
    ]
}

#[cfg(test)]
mod tests {
    use super::animations;
    use anim_core::{AirflowOpts, Surface};
    use std::collections::BTreeSet;

    #[test]
    fn exact_slug_order_and_metadata() {
        let metas = animations();
        let slugs: Vec<&str> = metas.iter().map(|m| m.slug).collect();
        assert_eq!(
            slugs,
            vec!["dungeon", "warp", "polygon", "sand", "life", "defense"]
        );
        for m in &metas {
            assert_eq!(m.bundle, "gameplay");
            assert_eq!(m.palettes.len(), 3);
            assert_eq!(m.palette_swatches.len(), 3);
        }
    }

    #[test]
    fn all_six_pass_100x32_surface_audit() {
        let metas = animations();
        let opts = AirflowOpts::default();

        for meta in &metas {
            let mut anim = (meta.build)(meta.default_palette(), &opts)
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
                "{} expected >=2 attrs tiers, saw {:?}",
                meta.slug,
                attrs_seen
            );
            assert!(
                deltas.iter().all(|&d| d > 0),
                "{} expected non-zero motion deltas, got {:?}",
                meta.slug,
                deltas
            );
        }
    }

    #[test]
    fn responsive_small_and_all_palettes_panic_free() {
        let metas = animations();
        let opts = AirflowOpts::default();
        for meta in &metas {
            for &pal in meta.palettes {
                let mut anim = (meta.build)(pal, &opts).unwrap();
                for (w, h) in [(1, 1), (40, 12), (80, 24)] {
                    let mut surf = Surface::new(w, h);
                    anim.render(&mut surf, 0.0, 1.0 / 60.0);
                    anim.render(&mut surf, 1.0, 1.0 / 60.0);
                }
            }
        }
    }
}
