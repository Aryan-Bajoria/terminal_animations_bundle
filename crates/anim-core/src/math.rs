use std::time::{SystemTime, UNIX_EPOCH};

/// Period after which integer animation ticks wrap (~12 days): keeps (t*rate) and downstream arithmetic far from i32 overflow.
pub const TICK_PERIOD: f64 = 1_048_576.0;

/// Overflow-safe integer tick: `(t.rem_euclid(TICK_PERIOD) * rate) as i32`; returns 0 for non-finite `t`.
///
/// Combine results with `wrapping_add` / `wrapping_mul`. Out-of-range products saturate
/// (Rust float->int casts never panic) and a NaN product (e.g. non-finite `rate`) yields 0.
#[inline]
#[must_use]
pub fn tick(t: f64, rate: f64) -> i32 {
    if !t.is_finite() {
        return 0;
    }
    let p = t.rem_euclid(TICK_PERIOD) * rate;
    if p.is_finite() {
        p as i32
    } else {
        0
    }
}

pub const SHADE_BLOCKS: [char; 5] = [' ', '░', '▒', '▓', '█'];
pub const SPARKLE_GLYPHS: [char; 6] = ['·', '.', '+', '*', '✧', '✦'];

#[allow(clippy::eq_op)]
pub const BAYER4: [[f64; 4]; 4] = [
    [
        0.0 / 16.0 - 0.5,
        8.0 / 16.0 - 0.5,
        2.0 / 16.0 - 0.5,
        10.0 / 16.0 - 0.5,
    ],
    [
        12.0 / 16.0 - 0.5,
        4.0 / 16.0 - 0.5,
        14.0 / 16.0 - 0.5,
        6.0 / 16.0 - 0.5,
    ],
    [
        3.0 / 16.0 - 0.5,
        11.0 / 16.0 - 0.5,
        1.0 / 16.0 - 0.5,
        9.0 / 16.0 - 0.5,
    ],
    [
        15.0 / 16.0 - 0.5,
        7.0 / 16.0 - 0.5,
        13.0 / 16.0 - 0.5,
        5.0 / 16.0 - 0.5,
    ],
];

pub const BRAILLE_BIT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

pub const QUADRANT_LUT: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

#[inline]
#[must_use]
pub fn braille_char(mask: u8) -> char {
    // 0x2800..=0x28FF are always valid Unicode scalar values.
    char::from_u32(0x2800 + mask as u32).unwrap_or(' ')
}

#[inline]
#[must_use]
pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge0 - edge1).abs() < f64::EPSILON {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
#[must_use]
pub fn ease_out_cubic(t: f64) -> f64 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
#[must_use]
pub fn ease_in_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

#[inline]
#[must_use]
pub fn ease_out_back(t: f64) -> f64 {
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + c3 * u * u * u + c1 * u * u
}

#[inline]
#[must_use]
pub fn hash2d(ix: i32, iy: i32, seed: i32) -> f64 {
    let mut n = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add((seed as u32).wrapping_mul(1_442_695_041));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    n as f64 / 4_294_967_296.0
}

#[inline]
#[must_use]
pub fn value_noise2d(x: f64, y: f64, seed: i32) -> f64 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f64;
    let fy = y - iy as f64;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2d(ix, iy, seed);
    let b = hash2d(ix + 1, iy, seed);
    let c = hash2d(ix, iy + 1, seed);
    let d = hash2d(ix + 1, iy + 1, seed);
    a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

pub struct Rng64(u64);

impl Rng64 {
    pub fn from_entropy() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let pid = std::process::id() as u64;
        let seed = nanos ^ pid.wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ 0x9E37_79B9_7F4A_7C15;
        Self(if seed == 0 {
            0xCAFE_BABE_DEAD_BEEF
        } else {
            seed
        })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn gen_index(&mut self, len: usize) -> usize {
        if len <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_small_t_matches_plain_cast() {
        assert_eq!(tick(0.0, 10.0), 0);
        assert_eq!(tick(1.25, 8.0), 10);
        assert_eq!(tick(123.9, 1.0), 123);
    }

    #[test]
    fn tick_large_t_wraps_and_stays_bounded() {
        for &t in &[1e7, 1e9, 1e12, 1e15, 1e300, f64::MAX] {
            let v = tick(t, 60.0);
            assert!(
                (0..=(TICK_PERIOD * 60.0) as i32).contains(&v),
                "t={t} v={v}"
            );
            // downstream combination must not overflow when wrapping ops are used
            let _ = v.wrapping_mul(1_000_003).wrapping_add(i32::MAX);
        }
        assert_eq!(tick(TICK_PERIOD + 2.0, 3.0), 6);
    }

    #[test]
    fn tick_negative_t_is_non_negative() {
        assert_eq!(tick(-1.0, 1.0), (TICK_PERIOD - 1.0) as i32);
        for &t in &[-0.5, -1e9, -1e300, f64::MIN] {
            assert!(tick(t, 10.0) >= 0, "t={t}");
        }
    }

    #[test]
    fn tick_non_finite_is_zero() {
        assert_eq!(tick(f64::NAN, 10.0), 0);
        assert_eq!(tick(f64::INFINITY, 10.0), 0);
        assert_eq!(tick(f64::NEG_INFINITY, 10.0), 0);
        assert_eq!(tick(5.0, f64::NAN), 0);
        assert_eq!(tick(5.0, f64::INFINITY), 0);
    }

    #[test]
    fn tick_huge_rate_saturates_without_panic() {
        assert_eq!(tick(1000.0, 1e300), i32::MAX);
        assert_eq!(tick(1000.0, -1e300), i32::MIN);
    }
}
