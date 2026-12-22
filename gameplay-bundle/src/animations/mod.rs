pub mod defense;
pub mod dungeon;
pub mod life;
pub mod polygon;
pub mod sand;
pub mod warp;

use anim_core::AnimationMeta;
use std::time::{Duration, Instant};

/// Wall-clock budget per frame for catch-up simulation steps (H4). Any debt left
/// over is carried to the next frame instead of stalling this one.
pub(crate) const SIM_STEP_BUDGET: Duration = Duration::from_millis(4);

/// Steps always run per frame (when owed) so debt drains faster than the
/// target grows (every sim runs at <= 28 steps/s, i.e. < 1 step per 60 Hz frame).
const SIM_MIN_STEPS: u64 = 2;

/// Runs `step` up to `steps` times, stopping early once [`SIM_STEP_BUDGET`] has
/// elapsed (after at least [`SIM_MIN_STEPS`]). Returns the number of steps run.
pub(crate) fn run_budgeted(steps: u64, mut step: impl FnMut()) -> u64 {
    let start = Instant::now();
    let mut done = 0;
    while done < steps {
        step();
        done += 1;
        if done >= SIM_MIN_STEPS && start.elapsed() >= SIM_STEP_BUDGET {
            break;
        }
    }
    done
}

/// Converts animation time to a simulation step target (`offset + floor(t*rate)`),
/// treating negative/non-finite time as 0 and saturating instead of overflowing.
pub(crate) fn sim_target(t: f64, rate: f64, offset: u64) -> u64 {
    let steps = if !t.is_finite() || t <= 0.0 {
        0.0
    } else {
        (t * rate).floor()
    };
    offset.saturating_add(steps as u64)
}

/// Deterministic seed mix for resyncing a simulation at an arbitrary step.
pub(crate) fn resync_seed(base: u64, cols: usize, rows: usize, step: u64) -> u64 {
    base ^ ((cols as u64) << 16) ^ (rows as u64) ^ step.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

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
        assert_eq!(slugs.len(), animations().len());
        for m in &metas {
            assert_eq!(m.bundle, "gameplay");
            assert_eq!(m.palettes.len(), 3);
            assert_eq!(m.palette_swatches.len(), 3);
        }
    }

    #[test]
    fn every_registered_animation_passes_100x32_surface_audit() {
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

    /// M7/L17: every registered animation, every size 1..=60 x 1..=30, 2 frames each.
    #[test]
    fn size_sweep_panic_free() {
        let metas = animations();
        let opts = AirflowOpts::default();
        for meta in &metas {
            let mut anim = (meta.build)(meta.default_palette(), &opts).unwrap();
            let mut surf = Surface::new(1, 1);
            for cols in 1..=60 {
                for rows in 1..=30 {
                    surf.resize(cols, rows);
                    anim.render(&mut surf, 0.0, 1.0 / 60.0);
                    anim.render(&mut surf, 1.25, 1.0 / 60.0);
                }
            }
        }
    }

    /// M3/M7: huge surfaces and huge/odd times must not panic (debug overflow checks).
    #[test]
    fn large_surface_and_extreme_times_panic_free() {
        let metas = animations();
        let opts = AirflowOpts::default();
        for meta in &metas {
            for &(w, h) in &[(500usize, 150usize), (80, 24)] {
                let mut anim = (meta.build)(meta.default_palette(), &opts).unwrap();
                let mut surf = Surface::new(w, h);
                for t in [
                    0.0,
                    3600.0,
                    1e7,
                    1e7 + 1.0 / 60.0,
                    0.5,
                    f64::NAN,
                    f64::INFINITY,
                ] {
                    anim.render(&mut surf, t, 1.0 / 60.0);
                    assert!(
                        surf.cells
                            .iter()
                            .all(|c| c.glyph != '\u{2580}' && c.bg.is_none()),
                        "{} emitted bg or U+2580 at {}x{} t={}",
                        meta.slug,
                        w,
                        h,
                        t
                    );
                }
            }
        }
    }

    /// H4: after running a while, a resize must not trigger a catch-up stall.
    #[test]
    fn resize_after_run_stays_within_frame_budget() {
        let metas = animations();
        let opts = AirflowOpts::default();
        for meta in &metas {
            let mut anim = (meta.build)(meta.default_palette(), &opts).unwrap();
            let mut surf = Surface::new(80, 24);
            let mut t = 0.0;
            while t <= 600.0 {
                anim.render(&mut surf, t, 0.5);
                t += 0.5;
            }
            surf.resize(200, 60);
            for k in 0..10 {
                let start = anim_core::CpuTimer::start();
                anim.render(&mut surf, 600.0 + k as f64 / 60.0, 1.0 / 60.0);
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                if !cfg!(debug_assertions) {
                    assert!(
                        ms < 8.0,
                        "{} frame {} after resize took {:.2} ms",
                        meta.slug,
                        k,
                        ms
                    );
                }
            }
        }
    }
}
