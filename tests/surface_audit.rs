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
    let half_pixel_mode = meta.slug == "airflow" && !braille;

    if half_pixel_mode {
        assert!(
            half_blocks > 0 && bg_none_pct >= 60.0,
            "{} halfblock check failed: halfblocks={}, bg_none={:.1}%",
            meta.slug,
            half_blocks,
            bg_none_pct
        );
    } else {
        let min_bg = if braille { 100.0 } else { 95.0 };
        assert!(
            half_blocks == 0 && bg_none_pct >= min_bg,
            "{} (braille={}) cell check failed: halfblocks={}, bg_none={:.1}%",
            meta.slug,
            braille,
            half_blocks,
            bg_none_pct
        );
    }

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
    let mut all = christmas_bundle::animations();
    all.extend(engineering_bundle::animations());
    all.extend(food_bundle::animations());
    all.extend(cats_bundle::animations());
    all.extend(matrixes_bundle::animations());
    all.extend(gameplay_bundle::animations());
    all
}

#[test]
fn all_35_animations_pass_surface_audit() {
    let all = collect_all_animations();
    assert_eq!(all.len(), 35);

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
    assert_eq!(all.len(), 35);

    let expected_tab_labels = [
        ("All 35", 35usize),
        ("Christmas 6", 6),
        ("Engineering 5", 5),
        ("Food 6", 6),
        ("Cats 6", 6),
        ("Matrixes 6", 6),
        ("Gameplay 6", 6),
    ];

    for (w, h) in [(80, 24), (120, 40)] {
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
        if w >= 120 {
            for (label, _) in &expected_tab_labels {
                assert!(
                    text.contains(label),
                    "missing or clipped tab label {label:?} at {w}x{h}"
                );
            }
        } else {
            assert!(
                text.contains("All 35"),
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
            assert!(
                scrolled_text.contains("[35]"),
                "missing [35] after scrolling to end at {w}x{h}"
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

        // Tab filtering & adaptive tab visibility across all 7 tabs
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
                tab_text.contains(expected_label),
                "active tab label {expected_label:?} missing/clipped at {w}x{h}"
            );
            assert!(
                tab_text.contains("Search"),
                "search box squeezed on tab {expected_label:?} at {w}x{h}"
            );
        }
        state.cycle_tab();
        assert_eq!(state.filtered.len(), 35);

        // Fullscreen mode
        state.mode = StudioMode::Fullscreen;
        state.sim_time = 0.5;
        terminal.draw(|f| state.render_studio(f)).unwrap();
    }
}
