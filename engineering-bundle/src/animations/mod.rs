/// `format!` replacement that formats into a stack [`StackStr`] (no heap allocation).
macro_rules! sfmt {
    ($($arg:tt)*) => {
        $crate::animations::StackStr::<128>::fmt(format_args!($($arg)*))
    };
}

pub mod gear_train;
pub mod oscilloscope;
pub mod pcb_traces;
pub mod stress_truss;
pub mod wind_tunnel;

use anim_core::AnimationMeta;

pub fn animations() -> Vec<AnimationMeta> {
    vec![
        gear_train::META,
        pcb_traces::META,
        wind_tunnel::META,
        oscilloscope::META,
        stress_truss::META,
    ]
}

/// Fixed-capacity, stack-allocated UTF-8 text buffer used for per-frame HUD
/// formatting without heap allocation (M11). Writes past capacity are
/// truncated on a char boundary instead of failing.
#[derive(Clone, Copy)]
pub(crate) struct StackStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackStr<N> {
    pub(crate) const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    /// Builds a buffer from preformatted arguments: `StackStr::<32>::fmt(format_args!(..))`.
    pub(crate) fn fmt(args: std::fmt::Arguments<'_>) -> Self {
        let mut s = Self::new();
        let _ = std::fmt::Write::write_fmt(&mut s, args);
        s
    }

    pub(crate) fn as_str(&self) -> &str {
        // Only whole UTF-8 sequences are ever copied in, so this cannot fail.
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    pub(crate) fn char_len(&self) -> usize {
        self.as_str().chars().count()
    }
}

impl<const N: usize> std::fmt::Write for StackStr<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let room = N - self.len;
        let mut take = s.len().min(room);
        while take > 0 && !s.is_char_boundary(take) {
            take -= 1;
        }
        self.buf[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

impl<const N: usize> std::fmt::Display for StackStr<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `pad` honours width/alignment (counted in chars), like `str`'s Display.
        f.pad(self.as_str())
    }
}

/// Longest prefix of `s` with at most `max_chars` chars, without allocating.
pub(crate) fn take_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

impl<const N: usize> std::ops::Deref for StackStr<N> {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::{AirflowOpts, Animation, Surface};
    use std::fmt::Write;
    use std::time::Instant;

    const TIMES: [f64; 3] = [0.0, 3600.0, 1e7];

    fn build_all() -> Vec<(&'static str, Box<dyn Animation>)> {
        animations()
            .iter()
            .map(|m| {
                let a = (m.build)(m.default_palette(), &AirflowOpts::default())
                    .unwrap_or_else(|e| panic!("{} failed to build: {e}", m.slug));
                (m.slug, a)
            })
            .collect()
    }

    #[test]
    fn registry_is_consistent() {
        let metas = animations();
        assert!(!metas.is_empty());
        let built = build_all();
        assert_eq!(built.len(), metas.len());
        for (i, m) in metas.iter().enumerate() {
            assert!(!m.palettes.is_empty(), "{} has no palettes", m.slug);
            assert_eq!(m.palettes.len(), m.palette_swatches.len(), "{}", m.slug);
            for other in &metas[i + 1..] {
                assert_ne!(m.slug, other.slug);
            }
        }
    }

    #[test]
    fn stack_str_truncates_on_char_boundary() {
        let mut s = StackStr::<5>::new();
        let _ = write!(s, "ab→cd");
        assert_eq!(s.as_str(), "ab→");
        assert_eq!(StackStr::<8>::fmt(format_args!("x{}", 1)).char_len(), 2);
        let r = StackStr::<16>::fmt(format_args!("1:2→3"));
        assert_eq!(sfmt!("[{r:<7}]").as_str(), "[1:2→3  ]");
        assert_eq!(take_chars("a→bc", 2), "a→");
        assert_eq!(take_chars("ab", 9), "ab");
        assert_eq!(take_chars("ab", 0), "");
    }

    fn check_surface(slug: &str, s: &Surface) {
        // The wind tunnel keeps the body colour behind arrowheads that pass in front of it.
        let body_backed_glyphs = slug == "airflow";
        for c in &s.cells {
            if !body_backed_glyphs {
                assert!(c.bg.is_none(), "{slug}: background colour set");
            }
            assert_ne!(c.glyph, '\u{2580}', "{slug}: emitted U+2580");
            assert!(
                !('\u{E000}'..='\u{F8FF}').contains(&c.glyph),
                "{slug}: private-use glyph"
            );
        }
    }

    #[test]
    fn size_sweep_all_animations() {
        let mut anims = build_all();
        let mut i = 0usize;
        for cols in 1..=60usize {
            for rows in 1..=30usize {
                let t0 = TIMES[i % TIMES.len()];
                i += 1;
                for (slug, a) in anims.iter_mut() {
                    let mut s = Surface::new(cols, rows);
                    a.render(&mut s, t0, 1.0 / 60.0);
                    a.render(&mut s, t0 + 1.0 / 60.0, 1.0 / 60.0);
                    check_surface(slug, &s);
                }
            }
        }
    }

    #[test]
    fn large_and_long_running() {
        for (slug, mut a) in build_all() {
            for &(cols, rows) in &[(500usize, 150usize), (80, 24), (200, 60)] {
                let mut s = Surface::new(cols, rows);
                for &t in &TIMES {
                    a.render(&mut s, t, 1.0 / 60.0);
                    a.render(&mut s, t + 1.0 / 60.0, 1.0 / 60.0);
                    check_surface(slug, &s);
                }
            }
        }
    }

    #[test]
    fn resize_after_run_stays_fast() {
        for (slug, mut a) in build_all() {
            let mut s = Surface::new(80, 24);
            let mut t = 0.0;
            while t <= 600.0 {
                a.render(&mut s, t, 1.0 / 60.0);
                t += 0.5;
            }
            s.resize(200, 60);
            // The first frame after a resize may rebuild layout caches.
            a.render(&mut s, t, 1.0 / 60.0);
            for k in 1..=10 {
                let start = Instant::now();
                a.render(&mut s, t + k as f64 / 60.0, 1.0 / 60.0);
                let ms = start.elapsed().as_secs_f64() * 1e3;
                if !cfg!(debug_assertions) {
                    assert!(ms < 8.0, "{slug}: frame {k} after resize took {ms:.2} ms");
                }
            }
            check_surface(slug, &s);
        }
    }
}
