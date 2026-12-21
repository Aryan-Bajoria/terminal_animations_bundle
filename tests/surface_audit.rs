use anim_core::tui::{StudioMode, StudioState};
use anim_core::{AirflowOpts, AnimationMeta, RenderMode, Surface};
use ratatui::{backend::TestBackend, Terminal};

fn audit_animation(meta: &AnimationMeta, braille: bool) {
    let mut opts = AirflowOpts::default();
    if braille {
        opts.render = Some(RenderMode::Braille);
    }
    let mut anim = (meta.build)(meta.default_palette(), &opts)
        .unwrap_or_else(|e| panic!("failed to build {} (braille={}): {}", meta.slug, braille, e));

    let mut surf = Surface::new(100, 32);
    if meta.slug == "airflow" {
        surf.no_color = false;
        surf.is_preview = true; // forces character/braille rasterizer even without Kitty TTY
    }

    let mut snapshots = Vec::new();
    let mut half_blocks = 0usize;
    let mut bg_none_cells = 0usize;
    let mut total_cells = 0usize;
    let mut attrs_seen = std::collections::BTreeSet::new();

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
    let min_bg = if braille { 100.0 } else { 95.0 };
    assert!(
        half_blocks == 0 && bg_none_pct >= min_bg,
        "{} (braille={}) cell check failed: halfblocks={}, bg_none={:.1}%",
        meta.slug,
        braille,
        half_blocks,
        bg_none_pct
    );

    assert!(
        attrs_seen.len() >= 2,
        "{} expected multi-tier attrs, saw {:?}",
        meta.slug,
        attrs_seen
    );
    assert!(
        deltas.iter().all(|&d| d > 0),
        "{} expected motion on every timestamp delta, got {:?}",
        meta.slug,
        deltas
    );
}

fn collect_all_animations() -> Vec<AnimationMeta> {
    anim_studio::all_animations()
}

/// Expected studio tab labels derived from the registry: ("All N", N) then ("Bundle n", n).
fn expected_tab_labels(all: &[AnimationMeta]) -> Vec<(String, usize)> {
    let mut labels = vec![(format!("All {}", all.len()), all.len())];
    for bundle in anim_studio::all_bundles() {
        let n = all.iter().filter(|m| m.bundle == bundle.name).count();
        let mut name = bundle.name.to_string();
        name[..1].make_ascii_uppercase();
        labels.push((format!("{name} {n}"), n));
    }
    labels
}

/// The tab strip renders "Name (n)" when it has room and the compact "Name n" otherwise.
fn has_tab_label(text: &str, compact: &str) -> bool {
    let full = compact
        .rsplit_once(' ')
        .map(|(name, n)| format!("{name} ({n})"));
    text.contains(compact) || full.is_some_and(|f| text.contains(&f))
}

#[test]
fn registry_is_consistent() {
    let all = collect_all_animations();
    assert!(!all.is_empty());
    let total: usize = anim_studio::all_bundles()
        .iter()
        .map(|b| {
            let anims = (b.animations)();
            assert!(!anims.is_empty(), "bundle {} has no animations", b.name);
            for m in &anims {
                assert_eq!(
                    m.bundle, b.name,
                    "{} registered under the wrong bundle",
                    m.slug
                );
            }
            anims.len()
        })
        .sum();
    assert_eq!(total, all.len());
    let mut slugs: Vec<_> = all.iter().map(|m| m.slug).collect();
    slugs.sort_unstable();
    slugs.dedup();
    assert_eq!(slugs.len(), all.len(), "duplicate animation slugs");
}

#[test]
fn all_animations_pass_surface_audit() {
    let all = collect_all_animations();

    for meta in &all {
        audit_animation(meta, false);
        if meta.slug == "airflow" {
            audit_animation(meta, true);
        }
    }
}

#[test]
fn ratatui_studio_renders_cleanly_at_80x24_and_120x40() {
    let all = collect_all_animations();
    let expected_tab_labels = expected_tab_labels(&all);
    let all_label = expected_tab_labels[0].0.clone();

    // Every bundle tab label fits once the terminal is wide enough; narrower
    // studios window the tab strip around the active tab instead.
    for (w, h) in [(80, 24), (120, 40), (170, 40)] {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = StudioState::new("Studio Test", &all, AirflowOpts::default(), None);

        // Picker mode
        terminal.draw(|f| state.render_studio(f)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(
            text.contains("Studio Test"),
            "missing studio header at {w}x{h}"
        );
        assert!(
            text.contains("Search"),
            "search box squeezed out at {w}x{h}"
        );
        if w >= 170 {
            for (label, _) in &expected_tab_labels {
                assert!(
                    has_tab_label(&text, label),
                    "missing or clipped tab label {label:?} at {w}x{h}"
                );
            }
        } else {
            assert!(
                text.contains(&all_label),
                "missing active All tab label at {w}x{h}"
            );
        }
        if h >= 40 {
            assert!(
                text.contains("[10]") && text.contains("[11]") && text.contains("[12]"),
                "missing list numbers 10..12 at {w}x{h}"
            );
            state.move_selection(-1);
            terminal.draw(|f| state.render_studio(f)).unwrap();
            let scrolled_text: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect();
            let last_label = format!("[{}]", all.len());
            assert!(
                scrolled_text.contains(&last_label),
                "missing {last_label} after scrolling to end at {w}x{h}"
            );
            state.move_selection(1);
        }
        assert!(
            text.contains("Live Preview"),
            "missing live preview pane at {w}x{h}"
        );

        // Help modal
        state.show_help = true;
        terminal.draw(|f| state.render_studio(f)).unwrap();
        let help_text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            help_text.contains("Shortcuts"),
            "missing help modal at {w}x{h}"
        );
        state.show_help = false;

        // Tab filtering & adaptive tab visibility across every tab
        for (expected_label, expected_count) in expected_tab_labels.iter().skip(1) {
            state.cycle_tab();
            assert_eq!(state.filtered.len(), *expected_count);
            terminal.draw(|f| state.render_studio(f)).unwrap();
            let tab_text: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(
                has_tab_label(&tab_text, expected_label),
                "active tab label {expected_label:?} missing/clipped at {w}x{h}"
            );
            assert!(
                tab_text.contains("Search"),
                "search box squeezed on tab {expected_label:?} at {w}x{h}"
            );
        }
        state.cycle_tab();
        assert_eq!(state.filtered.len(), all.len());

        // Fullscreen mode
        state.mode = StudioMode::Fullscreen;
        state.sim_time = 0.5;
        terminal.draw(|f| state.render_studio(f)).unwrap();
    }
}

#[test]
fn studio_small_terminal_notice_and_true_fullscreen_size() {
    let all = collect_all_animations();
    let mut state = StudioState::new("Studio Test", &all, AirflowOpts::default(), None);

    // L16: picker below minimum layout (40x15) shows centered notice instead of a cropped phantom layout.
    let mut terminal = Terminal::new(TestBackend::new(30, 10)).unwrap();
    terminal.draw(|f| state.render_studio(f)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect();
    assert!(
        text.contains("Terminal too small"),
        "expected small-terminal notice at 30x10, got: {text:?}"
    );

    // L16: fullscreen uses the true terminal size rather than clamping to >=20x8.
    let mut tiny = Terminal::new(TestBackend::new(12, 6)).unwrap();
    state.mode = StudioMode::Fullscreen;
    state.sim_time = 0.25;
    tiny.draw(|f| state.render_studio(f)).unwrap();
    assert_eq!(state.preview_surface.cols, 12);
    assert!(state.preview_surface.rows <= 6);
}

#[test]
fn studio_persistent_list_state_scrolls_up_smoothly() {
    // M6: persistent ListState keeps the viewport offset when stepping up from the bottom.
    let all = collect_all_animations();
    let mut state = StudioState::new("Studio Test", &all, AirflowOpts::default(), None);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();

    // Jump to last entry so the list scrolls down.
    state.move_selection(-1);
    terminal.draw(|f| state.render_studio(f)).unwrap();
    let offset_at_end = state.list_state.offset();
    assert!(
        offset_at_end > 0,
        "expected scrolled viewport at end of list"
    );

    // Step up by one: viewport offset should remain anchored instead of resetting.
    state.move_selection(-1);
    terminal.draw(|f| state.render_studio(f)).unwrap();
    assert_eq!(state.list_state.offset(), offset_at_end);
    assert_eq!(state.list_state.selected(), Some(all.len() - 2));
}
