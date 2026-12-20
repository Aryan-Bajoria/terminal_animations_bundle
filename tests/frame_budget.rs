//! Resize-after-run frame budget (M7 / H4).
//!
//! Each animation runs at 80x24 up to t = 600 s, then the terminal is resized
//! to 200x60 and the next 10 frames are timed. In release builds every frame
//! must finish under 8 ms; debug builds only exercise the code path.
//! Kept in its own test binary so it is not timed concurrently with the
//! multithreaded size sweep.

use std::time::{Duration, Instant};

use anim_core::{AirflowOpts, Surface};

const DT: f64 = 1.0 / 60.0;
const BUDGET: Duration = Duration::from_millis(8);

#[test]
fn resize_after_long_run_stays_within_frame_budget() {
    let mut failures = Vec::new();
    for meta in anim_studio::all_animations() {
        let mut anim = (meta.build)(meta.default_palette(), &AirflowOpts::default())
            .unwrap_or_else(|e| panic!("failed to build {}: {e}", meta.slug));
        let mut surf = Surface::new(80, 24);
        if meta.slug == "airflow" {
            surf.is_preview = true;
        }
        // Warm up briefly, then jump to t = 600 s (as after a long session / suspend).
        let mut t = 0.0;
        for _ in 0..30 {
            anim.render(&mut surf, t, DT);
            t += DT;
        }
        t = 600.0;
        for _ in 0..5 {
            anim.render(&mut surf, t, DT);
            t += DT;
        }

        surf.resize(200, 60);
        let mut worst = Duration::ZERO;
        for _ in 0..10 {
            let start = Instant::now();
            anim.render(&mut surf, t, DT);
            worst = worst.max(start.elapsed());
            t += DT;
        }
        if cfg!(not(debug_assertions)) && worst > BUDGET {
            failures.push(format!("{}: worst frame {worst:?} > {BUDGET:?}", meta.slug));
        }
    }
    assert!(
        failures.is_empty(),
        "frames after resize exceeded the budget:\n{}",
        failures.join("\n")
    );
}
