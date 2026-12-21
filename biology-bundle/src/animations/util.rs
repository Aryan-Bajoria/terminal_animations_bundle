//! Shared simulation helpers: budgeted catch-up stepping and a deterministic PRNG.
#![allow(dead_code)]

use std::time::{Duration, Instant};

/// Wall-clock budget per frame for catch-up simulation steps (H4). Any debt left
/// over is carried to the next frame instead of stalling this one.
pub const SIM_STEP_BUDGET: Duration = Duration::from_millis(4);

/// Steps always run per frame (when owed) so debt drains faster than the
/// target grows (every sim runs at <= 28 steps/s, i.e. < 1 step per 60 Hz frame).
const SIM_MIN_STEPS: u64 = 2;

/// Runs `step` up to `steps` times, stopping early once [`SIM_STEP_BUDGET`] has
/// elapsed (after at least [`SIM_MIN_STEPS`]). Returns the number of steps run.
pub fn run_budgeted(steps: u64, mut step: impl FnMut()) -> u64 {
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
pub fn sim_target(t: f64, rate: f64, offset: u64) -> u64 {
    let steps = if !t.is_finite() || t <= 0.0 {
        0.0
    } else {
        (t * rate).floor()
    };
    offset.saturating_add(steps as u64)
}

/// Deterministic seed mix for resyncing a simulation at an arbitrary step.
pub fn resync_seed(base: u64, cols: usize, rows: usize, step: u64) -> u64 {
    base ^ ((cols as u64) << 16) ^ (rows as u64) ^ step.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Deterministic 64-bit xorshift PRNG for reproducible time-driven simulations.
#[derive(Clone, Copy)]
pub struct SeededRng(u64);

impl SeededRng {
    pub fn from_seed(seed: u64) -> Self {
        Self(if seed == 0 {
            0xCAFE_BABE_DEAD_BEEF
        } else {
            seed
        })
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline]
    pub fn gen_index(&mut self, len: usize) -> usize {
        if len <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % len
    }

    #[inline]
    pub fn gen_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }
}
