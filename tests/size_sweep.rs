//! Registry-driven robustness sweep (M7).
//!
//! Every animation from `anim_studio::all_animations()` is rendered at every
//! terminal size from 1x1 to 60x30, at 500x150, and at extreme timestamps
//! (t = 0, 3600 s, 1e7 s). Run in debug (`cargo test --workspace`) so integer
//! overflow checks are active, and in release. The studio TUI (picker, help
//! modal, fullscreen) is swept across the same small sizes.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use anim_core::tui::{StudioMode, StudioState};
use anim_core::{AirflowOpts, Animation, AnimationMeta, Surface};
use ratatui::{backend::TestBackend, Terminal};

const MAX_COLS: usize = 60;
const MAX_ROWS: usize = 30;
const DT: f64 = 1.0 / 60.0;
const EXTREME_TIMES: [f64; 3] = [0.0, 3600.0, 1e7];

fn build(meta: &AnimationMeta) -> Box<dyn Animation> {
    (meta.build)(meta.default_palette(), &AirflowOpts::default())
        .unwrap_or_else(|e| panic!("failed to build {}: {e}", meta.slug))
}

fn new_surface(meta: &AnimationMeta, cols: usize, rows: usize) -> Surface {
    let mut surf = Surface::new(cols, rows);
    if meta.slug == "airflow" {
        // Force the character rasterizer (no Kitty TTY in tests).
        surf.is_preview = true;
    }
    surf
}

fn panic_message(err: &(dyn std::any::Any + Send)) -> String {
    err.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| err.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<non-string panic>".into())
}

/// Run `job` for every animation on a pool of threads, collecting failure strings.
fn for_each_animation_parallel<F>(job: F) -> Vec<String>
where
    F: Fn(&AnimationMeta, &mut Vec<String>) + Sync,
{
    let all = anim_studio::all_animations();
    assert!(!all.is_empty(), "registry is empty");
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(all.len());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(meta) = all.get(i) else { break };
                let mut local = Vec::new();
                job(meta, &mut local);
                failures.lock().unwrap().extend(local);
            });
        }
    });
    failures.into_inner().unwrap()
}

fn report(kind: &str, failures: Vec<String>) {
    assert!(
        failures.is_empty(),
        "{kind}: {} failure(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_animation_survives_every_small_size() {
    // Keep panic output readable: failures are collected and reported once.
    let failures = for_each_animation_parallel(|meta, failures| {
        let mut anim = build(meta);
        let mut surf = new_surface(meta, 1, 1);
        let mut per_slug = 0;
        for cols in 1..=MAX_COLS {
            for rows in 1..=MAX_ROWS {
                let res = catch_unwind(AssertUnwindSafe(|| {
                    surf.resize(cols, rows);
                    anim.render(&mut surf, 1.0, DT);
                    anim.render(&mut surf, 1.0 + DT, DT);
                    assert_eq!(surf.cells.len(), surf.cols * surf.rows);
                }));
                if let Err(err) = res {
                    failures.push(format!(
                        "{} @ {cols}x{rows}: {}",
                        meta.slug,
                        panic_message(err.as_ref())
                    ));
                    per_slug += 1;
                    // State may be poisoned after a panic: rebuild.
                    anim = build(meta);
                    surf = new_surface(meta, 1, 1);
                    if per_slug >= 5 {
                        return;
                    }
                }
            }
        }
    });
    report("small-size sweep", failures);
}

#[test]
fn every_animation_survives_large_sizes_and_extreme_times() {
    let failures = for_each_animation_parallel(|meta, failures| {
        for (cols, rows) in [(80usize, 24usize), (500, 150)] {
            for t in EXTREME_TIMES {
                let res = catch_unwind(AssertUnwindSafe(|| {
                    let mut anim = build(meta);
                    let mut surf = new_surface(meta, cols, rows);
                    anim.render(&mut surf, t, DT);
                    anim.render(&mut surf, t + DT, DT);
                    if meta.slug != "airflow" {
                        for c in &surf.cells {
                            assert_ne!(c.glyph, '\u{2580}', "upper half block emitted");
                        }
                    }
                }));
                if let Err(err) = res {
                    failures.push(format!(
                        "{} @ {cols}x{rows} t={t}: {}",
                        meta.slug,
                        panic_message(err.as_ref())
                    ));
                }
            }
        }
    });
    report("large/extreme-time sweep", failures);
}

#[test]
fn studio_renders_at_every_small_size_including_help_modal() {
    let all = anim_studio::all_animations();
    let mut failures = Vec::new();
    let mut state = StudioState::new("Sweep", &all, AirflowOpts::default(), None);
    for w in 1..=MAX_COLS as u16 {
        for h in 1..=MAX_ROWS as u16 {
            for (mode, mode_name, help) in [
                (StudioMode::Picker, "picker", false),
                (StudioMode::Picker, "picker", true),
                (StudioMode::Fullscreen, "fullscreen", false),
                (StudioMode::Fullscreen, "fullscreen", true),
            ] {
                let res = catch_unwind(AssertUnwindSafe(|| {
                    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                    state.mode = mode;
                    state.show_help = help;
                    terminal.draw(|f| state.render_studio(f)).unwrap();
                }));
                if let Err(err) = res {
                    failures.push(format!(
                        "studio {mode_name} help={help} @ {w}x{h}: {}",
                        panic_message(err.as_ref())
                    ));
                    state = StudioState::new("Sweep", &all, AirflowOpts::default(), None);
                    if failures.len() >= 20 {
                        report("studio sweep", failures);
                        return;
                    }
                }
            }
        }
    }
    report("studio sweep", failures);
}
