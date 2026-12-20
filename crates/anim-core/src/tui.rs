use crate::animation::{
    AirflowOpts, AnimError, Animation, AnimationMeta, KeyAction, RenderMode, UpAxis,
};
use crate::color::to_ratatui_color;
use crate::math::Rng64;
use crate::surface::{Surface, SurfaceWidget};
use crate::terminal::{
    anim_error_of, flush_active_kitty_cleanup, is_quit_key, is_suspend_key, request_suspend,
    run_fullscreen_animation, run_shuffle_session, stop_requested, TerminalSession,
};
use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap,
    },
    Frame,
};
use std::{
    io::{self, IsTerminal},
    time::{Duration, Instant},
};

/// Smallest terminal the studio picker layout is designed for (header 3 + list/preview 10 +
/// footer 2 rows). Below this a centered "terminal too small" notice is drawn instead.
pub const MIN_STUDIO_COLS: u16 = 40;
pub const MIN_STUDIO_ROWS: u16 = 15;
/// Allowed `--fps` range.
pub const FPS_RANGE: std::ops::RangeInclusive<u32> = 1..=240;

#[derive(Parser, Debug)]
#[command(about = "60 FPS ANSI & Ratatui terminal animations bundle.")]
struct CliArgs {
    /// Animation slug to launch directly
    slug: Option<String>,

    /// List all bundled animations and exit
    #[arg(long, conflicts_with_all = ["slug", "random", "shuffle", "duration", "interval"])]
    list: bool,

    /// Play a randomly selected animation
    #[arg(long, conflicts_with_all = ["slug", "shuffle", "interval"])]
    random: bool,

    /// Cycle through all animations automatically (n/p to skip, q/Esc to quit)
    #[arg(long, conflicts_with = "slug")]
    shuffle: bool,

    /// Seconds per animation in --shuffle mode
    #[arg(long, default_value_t = 15.0, requires = "shuffle")]
    interval: f64,

    /// Target frame rate (clamped to 1..=240)
    #[arg(long, default_value_t = 60)]
    fps: u32,

    /// Auto-exit after DURATION seconds
    #[arg(long)]
    duration: Option<f64>,

    /// Color palette name
    #[arg(long)]
    palette: Option<String>,

    /// Wind-tunnel 3D model (wing, cow, car, sphere, or OBJ/STL path)
    #[arg(long)]
    model: Option<String>,

    /// Wind-tunnel render mode (auto, pixels, halfblock, braille)
    #[arg(long, value_enum)]
    render: Option<RenderMode>,

    /// Imported 3D model vertical axis (y or z)
    #[arg(long, value_enum)]
    up: Option<UpAxis>,
}

pub fn format_list(title: &str, entries: &[AnimationMeta]) -> String {
    let mut lines = vec![
        title.to_string(),
        "=".repeat(78),
        format!("{:<10} {:<36} {}", "SLUG", "TITLE", "MODALITY"),
        "-".repeat(78),
    ];
    for entry in entries {
        lines.push(format!(
            "{:<10} {:<36} {}",
            entry.slug, entry.title, entry.modality
        ));
        lines.push(format!(
            "           Palettes: {}",
            entry.palettes.join(", ")
        ));
        if !entry.description.is_empty() {
            lines.push(format!("           {}", entry.description));
        }
        lines.push(String::new());
    }
    lines.join("\n").trim_end().to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StudioMode {
    Picker,
    Fullscreen,
}

fn tabs_total_width(titles: &[Line<'_>]) -> usize {
    titles.iter().map(|l| l.width() + 2).sum::<usize>() + titles.len().saturating_sub(1)
}

fn tab_window_width(titles: &[Line<'_>], start: usize, end: usize, total: usize) -> usize {
    let left_ind = usize::from(start > 0);
    let right_ind = usize::from(end < total);
    left_ind + tabs_total_width(&titles[start..end]) + right_ind
}

fn select_tab_window(
    full_titles: &[Line<'static>],
    compact_titles: &[Line<'static>],
    active_tab: usize,
    avail_w: usize,
) -> (usize, usize, bool) {
    if tabs_total_width(full_titles) <= avail_w {
        return (0, full_titles.len(), false);
    }
    if tabs_total_width(compact_titles) <= avail_w {
        return (0, compact_titles.len(), true);
    }
    let total = compact_titles.len();
    let active = active_tab.min(total.saturating_sub(1));
    let mut start = active;
    let mut end = active + 1;
    let mut prefer_right = true;
    loop {
        let can_right =
            end < total && tab_window_width(compact_titles, start, end + 1, total) <= avail_w;
        let can_left =
            start > 0 && tab_window_width(compact_titles, start - 1, end, total) <= avail_w;
        if !can_right && !can_left {
            break;
        }
        if prefer_right {
            if can_right {
                end += 1;
            } else if can_left {
                start -= 1;
            }
        } else if can_left {
            start -= 1;
        } else if can_right {
            end += 1;
        }
        prefer_right = !prefer_right;
    }
    (start, end, true)
}

fn capitalize_label(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub struct StudioState<'a> {
    pub title: &'a str,
    pub entries: &'a [AnimationMeta],
    pub opts: AirflowOpts,
    /// Distinct bundle names discovered from `entries` in insertion order.
    pub bundle_tabs: Vec<&'static str>,
    /// `0` = All, `1..=bundle_tabs.len()` = specific bundle tab.
    pub active_tab: usize,
    pub search_active: bool,
    pub search_query: String,
    pub filtered: Vec<usize>,
    pub cursor: usize,
    pub palette_indices: Vec<usize>,
    pub mode: StudioMode,
    pub paused: bool,
    pub speed: f64,
    pub show_hud: bool,
    pub show_help: bool,
    pub preview_surface: Surface,
    pub active_anim: Option<(usize, usize, Box<dyn Animation>)>,
    pub sim_time: f64,
    pub last_dt: f64,
    pub fps_estimate: f64,
    pub render_ms: f64,
    /// Persistent list scroll state (absolute offset and selection into `filtered`).
    pub list_state: ListState,
    /// Error from the last failed animation build or shuffle, shown in place of the preview.
    pub build_error: Option<AnimError>,
    /// Lowercased `slug \u{1} title \u{1} description \u{1} modality` per entry.
    haystacks: Vec<String>,
    tab_full: Vec<Line<'static>>,
    tab_compact: Vec<Line<'static>>,
    /// `(ptr, len)` of `entries` the caches above were built from.
    cache_key: (usize, usize),
}

pub const SPEED_MIN: f64 = 0.25;
pub const SPEED_MAX: f64 = 2.5;
pub const SPEED_STEP: f64 = 0.25;
pub const SPEED_LEVELS: usize = 10;
pub const SPEED_BAR_WIDTH: usize = 30;

fn speed_bar(level: usize, width: usize) -> (String, &'static str, String) {
    let w = width.max(1);
    let filled = (level.clamp(1, SPEED_LEVELS) * w + SPEED_LEVELS / 2)
        .div_euclid(SPEED_LEVELS)
        .clamp(1, w);
    ("━".repeat(filled - 1), "●", "─".repeat(w - filled))
}

impl<'a> StudioState<'a> {
    pub fn new(
        title: &'a str,
        entries: &'a [AnimationMeta],
        opts: AirflowOpts,
        initial_slug: Option<&str>,
    ) -> Self {
        let mut bundle_tabs: Vec<&'static str> = Vec::new();
        for entry in entries {
            if !entry.bundle.is_empty() && !bundle_tabs.contains(&entry.bundle) {
                bundle_tabs.push(entry.bundle);
            }
        }

        let filtered: Vec<usize> = (0..entries.len()).collect();
        let cursor = initial_slug
            .and_then(|s| filtered.iter().position(|&idx| entries[idx].slug == s))
            .unwrap_or(0);

        let mut state = Self {
            title,
            entries,
            opts,
            bundle_tabs,
            active_tab: 0,
            search_active: false,
            search_query: String::new(),
            filtered,
            cursor,
            palette_indices: vec![0; entries.len()],
            mode: StudioMode::Picker,
            paused: false,
            speed: 1.0,
            show_hud: true,
            show_help: false,
            preview_surface: Surface::new(60, 20),
            active_anim: None,
            sim_time: 0.0,
            last_dt: 1.0 / 60.0,
            fps_estimate: 60.0,
            render_ms: 0.0,
            list_state: ListState::default(),
            build_error: None,
            haystacks: Vec::new(),
            tab_full: Vec::new(),
            tab_compact: Vec::new(),
            cache_key: (0, usize::MAX),
        };
        state.ensure_caches();
        state.rebuild_active_anim();
        state
    }

    /// Rebuild entry-derived caches (search haystacks, bundle counts / tab labels) if
    /// `entries` changed since they were built.
    pub fn ensure_caches(&mut self) {
        let key = (self.entries.as_ptr() as usize, self.entries.len());
        if key == self.cache_key {
            return;
        }
        self.cache_key = key;
        self.bundle_tabs.clear();
        for entry in self.entries {
            if !entry.bundle.is_empty() && !self.bundle_tabs.contains(&entry.bundle) {
                self.bundle_tabs.push(entry.bundle);
            }
        }
        if self.palette_indices.len() != self.entries.len() {
            self.palette_indices.resize(self.entries.len(), 0);
        }
        self.haystacks = self
            .entries
            .iter()
            .map(|e| {
                format!(
                    "{}\u{1}{}\u{1}{}\u{1}{}",
                    e.slug, e.title, e.description, e.modality
                )
                .to_lowercase()
            })
            .collect();
        self.tab_full.clear();
        self.tab_compact.clear();
        if self.has_multi_bundle() {
            let total = self.entries.len();
            self.tab_full.push(Line::from(format!("All ({total})")));
            self.tab_compact.push(Line::from(format!("All {total}")));
            for &bundle in &self.bundle_tabs {
                let count = self.entries.iter().filter(|e| e.bundle == bundle).count();
                let label = capitalize_label(bundle);
                self.tab_full.push(Line::from(format!("{label} ({count})")));
                self.tab_compact
                    .push(Line::from(format!("{label} {count}")));
            }
        }
        if self.active_tab > self.bundle_tabs.len() {
            self.active_tab = 0;
        }
    }

    fn palette_index(&self, entry_idx: usize) -> usize {
        self.palette_indices.get(entry_idx).copied().unwrap_or(0)
    }

    /// Name of the active palette of `entry_idx` ("" if the entry has no palettes).
    pub fn palette_name(&self, entry_idx: usize) -> &'static str {
        self.entries
            .get(entry_idx)
            .and_then(|m| {
                let n = m.palettes.len().max(1);
                m.palettes.get(self.palette_index(entry_idx) % n).copied()
            })
            .unwrap_or("")
    }

    pub fn has_multi_bundle(&self) -> bool {
        self.bundle_tabs.len() > 1
    }

    pub fn recompute_filter(&mut self) {
        self.ensure_caches();
        let q = self.search_query.to_lowercase();
        let prev_entry = self.selected_entry_idx();
        let active_bundle = self
            .active_tab
            .checked_sub(1)
            .and_then(|i| self.bundle_tabs.get(i).copied());
        let haystacks = &self.haystacks;
        self.filtered.clear();
        self.filtered.extend(
            self.entries
                .iter()
                .enumerate()
                .filter(|(i, e)| {
                    if let Some(bundle) = active_bundle {
                        if e.bundle != bundle {
                            return false;
                        }
                    }
                    q.is_empty() || haystacks.get(*i).is_some_and(|h| h.contains(&q))
                })
                .map(|(i, _)| i),
        );
        // Filter changed: restart scrolling from the top (the cursor is re-clamped into view
        // on the next render).
        *self.list_state.offset_mut() = 0;

        if let Some(prev) = prev_entry {
            if let Some(pos) = self.filtered.iter().position(|&idx| idx == prev) {
                self.cursor = pos;
            } else {
                self.cursor = 0;
            }
        } else {
            self.cursor = 0;
        }
        self.ensure_active_matches();
    }

    pub fn selected_entry_idx(&self) -> Option<usize> {
        self.filtered.get(self.cursor).copied()
    }

    pub fn rebuild_active_anim(&mut self) {
        if self.mode == StudioMode::Fullscreen {
            // The old animation may have a Kitty image on screen: remove it before swapping.
            if let Some(cleanup) = self.preview_surface.take_cleanup_if_dirty() {
                crate::terminal::set_active_kitty_cleanup(cleanup);
            }
            flush_active_kitty_cleanup();
            self.preview_surface.clear_graphics_cleanup();
            let _ = self.preview_surface.take_cleanup_if_dirty();
        }
        self.preview_surface.discard_graphics();
        let selected = self
            .selected_entry_idx()
            .and_then(|i| self.entries.get(i).map(|m| (i, m)));
        if let Some((entry_idx, meta)) = selected {
            let p_idx = self.palette_index(entry_idx) % meta.palettes.len().max(1);
            let pal = meta.palettes.get(p_idx).copied().unwrap_or("");
            match (meta.build)(pal, &self.opts) {
                Ok(anim) => {
                    self.active_anim = Some((entry_idx, p_idx, anim));
                    self.build_error = None;
                }
                Err(e) => {
                    self.active_anim = None;
                    self.build_error = Some(e);
                }
            }
            self.sim_time = 0.0;
        } else {
            self.active_anim = None;
            self.build_error = None;
        }
    }

    pub fn ensure_active_matches(&mut self) {
        match (self.selected_entry_idx(), &self.active_anim) {
            (Some(entry_idx), Some((cur_idx, cur_pal, _))) => {
                let p_idx = self.palette_index(entry_idx);
                if *cur_idx != entry_idx || *cur_pal != p_idx {
                    self.rebuild_active_anim();
                }
            }
            (Some(_), None) => self.rebuild_active_anim(),
            (None, Some(_)) => {
                self.active_anim = None;
                self.build_error = None;
            }
            (None, None) => self.build_error = None,
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let next = (self.cursor as isize + delta).rem_euclid(len) as usize;
        if next != self.cursor {
            self.cursor = next;
            self.rebuild_active_anim();
        }
    }

    pub fn cycle_palette(&mut self, delta: isize) {
        if let Some(entry_idx) = self.selected_entry_idx() {
            let plen = self
                .entries
                .get(entry_idx)
                .map_or(1, |m| m.palettes.len().max(1)) as isize;
            let cur = self.palette_index(entry_idx) as isize;
            if let Some(slot) = self.palette_indices.get_mut(entry_idx) {
                *slot = (cur + delta).rem_euclid(plen) as usize;
            }
            self.rebuild_active_anim();
        }
    }

    pub fn cycle_tab(&mut self) {
        if !self.has_multi_bundle() {
            return;
        }
        self.active_tab = (self.active_tab + 1) % (self.bundle_tabs.len() + 1);
        self.recompute_filter();
    }

    /// Current discrete playback speed level in `1..=SPEED_LEVELS` (`0.25×`..`2.50×`).
    pub fn speed_level(&self) -> usize {
        ((self.speed / SPEED_STEP).round() as isize).clamp(1, SPEED_LEVELS as isize) as usize
    }

    /// Step playback speed by `delta_levels` (`-1` or `+1`), snapped to `SPEED_STEP`
    /// and clamped to `SPEED_MIN..=SPEED_MAX`.
    pub fn adjust_speed(&mut self, delta_levels: isize) {
        let next = (self.speed_level() as isize + delta_levels).clamp(1, SPEED_LEVELS as isize);
        self.speed = (next as f64 * SPEED_STEP).clamp(SPEED_MIN, SPEED_MAX);
    }

    pub fn render_studio(&mut self, frame: &mut Frame) {
        self.ensure_caches();
        let area = frame.area();
        let step_dt = if self.paused {
            0.0
        } else {
            self.last_dt * self.speed
        };
        if self.mode == StudioMode::Fullscreen {
            self.preview_surface.is_preview = false;
            // True terminal size (no phantom 20x8 minimum).
            self.preview_surface
                .resize(area.width.max(1) as usize, area.height.max(1) as usize);
            let t0 = Instant::now();
            if let Some((_, _, anim)) = &mut self.active_anim {
                anim.render(&mut self.preview_surface, self.sim_time, step_dt);
            } else {
                self.preview_surface.clear_back(None);
            }
            self.render_ms = t0.elapsed().as_secs_f64() * 1000.0;
            frame.render_widget(SurfaceWidget::new(&self.preview_surface), area);
            if self.active_anim.is_none() {
                if let Some(err) = &self.build_error {
                    draw_error_notice(frame, area, err);
                }
            }

            if self.show_hud {
                if let Some(entry_idx) = self.selected_entry_idx() {
                    let slug = self.entries.get(entry_idx).map_or("", |m| m.slug);
                    let pal = self.palette_name(entry_idx);
                    let lvl = self.speed_level();
                    let (bar_on, bar_knob, bar_off) = speed_bar(lvl, SPEED_BAR_WIDTH);
                    let prefix = format!("  {} · {} ·  ", slug, pal);
                    let speed_lbl = format!("  {:.2}×", self.speed);
                    let suffix = format!(
                        "  · {:.0}fps {} · [Esc/q] studio · [i] hud  ",
                        self.fps_estimate,
                        if self.paused { "PAUSED" } else { "LIVE" }
                    );
                    let hud_len = prefix.chars().count()
                        + SPEED_BAR_WIDTH
                        + speed_lbl.chars().count()
                        + suffix.chars().count();
                    let w = (hud_len as u16).min(area.width);
                    let right_pad = if area.width > w + 1 { 1 } else { 0 };
                    if w > 8 && area.height > 2 {
                        let hud_rect = Rect::new(area.x + area.width - w - right_pad, area.y, w, 1);
                        let cyan_bold = Style::default()
                            .fg(Color::Cyan)
                            .bg(Color::Reset)
                            .add_modifier(Modifier::BOLD);
                        let white_bold = Style::default()
                            .fg(Color::White)
                            .bg(Color::Reset)
                            .add_modifier(Modifier::BOLD);
                        let track_dim = Style::default().fg(Color::DarkGray).bg(Color::Reset);
                        let hud_line = Line::from(vec![
                            Span::styled(prefix, cyan_bold),
                            Span::styled(bar_on, white_bold),
                            Span::styled(bar_knob, white_bold),
                            Span::styled(bar_off, track_dim),
                            Span::styled(speed_lbl, white_bold),
                            Span::styled(suffix, cyan_bold),
                        ]);
                        frame.render_widget(Clear, hud_rect);
                        frame.render_widget(Paragraph::new(hud_line), hud_rect);
                    }
                }
            }
            return;
        }

        if area.width < MIN_STUDIO_COLS || area.height < MIN_STUDIO_ROWS {
            draw_too_small_notice(frame, area);
            if self.show_help {
                self.draw_help_modal(frame, area);
            }
            return;
        }

        // Studio Split-Pane Layout
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3), // Top header + tabs / search
                Constraint::Min(10),   // Main split pane
                Constraint::Length(2), // Footer keybindings
            ])
            .split(area);

        self.draw_header(frame, outer[0]);

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(36), Constraint::Percentage(64)])
            .split(outer[1]);

        self.draw_sidebar(frame, body[0]);
        self.draw_preview(frame, body[1]);
        self.draw_footer(frame, outer[2]);

        if self.show_help {
            self.draw_help_modal(frame, area);
        }
    }

    fn draw_header(&self, frame: &mut Frame, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan))
            .title(Span::styled(
                format!(" ✦ {} ", self.title),
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let multi_bundle = self.has_multi_bundle() && !self.tab_compact.is_empty();
        let full_titles = &self.tab_full;
        let compact_titles = &self.tab_compact;

        let status_txt = format!(
            "{:.0} FPS │ {:.1}ms {}",
            self.fps_estimate,
            self.render_ms,
            if self.paused { "⏸" } else { "●" }
        );
        let status_w = (status_txt.chars().count() as u16).max(18);
        let min_search_w: u16 = 16;
        let avail_w = inner.width.saturating_sub(status_w + min_search_w);

        let tab_layout = if multi_bundle {
            let (start, end, use_compact) = select_tab_window(
                full_titles,
                compact_titles,
                self.active_tab,
                avail_w as usize,
            );
            let source = if use_compact {
                compact_titles
            } else {
                full_titles
            };
            let total = source.len();
            let has_left = start > 0;
            let has_right = end < total;
            let natural_w = tab_window_width(source, start, end, total) as u16;
            let left_width = natural_w.min(inner.width.saturating_sub(status_w));
            let visible = source.get(start..end).unwrap_or_default().to_vec();
            let selected = self
                .active_tab
                .saturating_sub(start)
                .min(visible.len().saturating_sub(1));
            Some((visible, selected, has_left, has_right, left_width))
        } else {
            None
        };

        let left_width: u16 = tab_layout.as_ref().map(|(_, _, _, _, w)| *w).unwrap_or(14);

        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(left_width),
                Constraint::Min(0),
                Constraint::Length(status_w),
            ])
            .split(inner);

        if let Some((visible_titles, selected, has_left, has_right, _)) = tab_layout {
            let mut constraints = Vec::with_capacity(3);
            if has_left {
                constraints.push(Constraint::Length(1));
            }
            constraints.push(Constraint::Min(0));
            if has_right {
                constraints.push(Constraint::Length(1));
            }
            let tab_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints(constraints)
                .split(chunks[0]);

            let mut idx = 0;
            if has_left {
                frame.render_widget(
                    Paragraph::new("‹").style(Style::default().fg(Color::DarkGray)),
                    tab_chunks[idx],
                );
                idx += 1;
            }
            let tabs = Tabs::new(visible_titles)
                .select(selected)
                .style(Style::default().fg(Color::DarkGray))
                .highlight_style(
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                )
                .padding(" ", " ")
                .divider("│");
            frame.render_widget(tabs, tab_chunks[idx]);
            idx += 1;
            if has_right {
                frame.render_widget(
                    Paragraph::new("›").style(Style::default().fg(Color::DarkGray)),
                    tab_chunks[idx],
                );
            }
        } else {
            let badge = Paragraph::new(format!(" {} animations", self.entries.len()))
                .style(Style::default().fg(Color::Gray));
            frame.render_widget(badge, chunks[0]);
        }

        let search_line = if self.search_active {
            Line::from(vec![
                Span::styled(
                    " / ",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(&self.search_query, Style::default().fg(Color::White)),
                Span::styled("▌", Style::default().fg(Color::LightCyan)),
            ])
        } else if !self.search_query.is_empty() {
            Line::from(vec![
                Span::styled(" Filter: ", Style::default().fg(Color::Cyan)),
                Span::styled(&self.search_query, Style::default().fg(Color::White)),
                Span::styled(" (Esc clear)", Style::default().fg(Color::DarkGray)),
            ])
        } else {
            Line::from(Span::styled(
                " [/] Search animations…",
                Style::default().fg(Color::DarkGray),
            ))
        };
        frame.render_widget(Paragraph::new(search_line), chunks[1]);

        let status = Paragraph::new(status_txt)
            .style(
                Style::default()
                    .fg(if self.paused {
                        Color::Yellow
                    } else {
                        Color::LightGreen
                    })
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(ratatui::layout::Alignment::Right);
        frame.render_widget(status, chunks[2]);
    }

    fn draw_sidebar(&mut self, frame: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(7),    // Animation list
                Constraint::Length(5), // Palette swatches
                Constraint::Length(8), // Inspector / Playback metadata
            ])
            .split(area);

        // 1. Animation List: persistent scroll offset, only the visible rows are built.
        let visible_h = chunks[0].height.saturating_sub(2) as usize;
        let len = self.filtered.len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
        let mut offset = self.list_state.offset().min(len.saturating_sub(1));
        if visible_h > 0 {
            if self.cursor < offset {
                offset = self.cursor;
            } else if self.cursor >= offset + visible_h {
                offset = self.cursor + 1 - visible_h;
            }
            // Don't leave empty rows at the bottom when the list could fill them.
            offset = offset.min(len.saturating_sub(visible_h));
        }
        *self.list_state.offset_mut() = offset;
        self.list_state
            .select(if len == 0 { None } else { Some(self.cursor) });

        let num_w = len.max(1).to_string().len();
        let end = (offset + visible_h).min(len);
        let items: Vec<ListItem> = self.filtered[offset.min(end)..end]
            .iter()
            .enumerate()
            .map(|(vis_i, &entry_idx)| {
                let row_i = offset + vis_i;
                let title = self.entries.get(entry_idx).map_or("", |e| e.title);
                let pal = self.palette_name(entry_idx);
                let is_sel = row_i == self.cursor;
                let num_tag = format!("[{:>width$}] ", row_i + 1, width = num_w);
                let line = Line::from(vec![
                    Span::styled(
                        if is_sel { "▶ " } else { "  " },
                        Style::default()
                            .fg(Color::LightYellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        num_tag,
                        Style::default().fg(if is_sel { Color::Cyan } else { Color::DarkGray }),
                    ),
                    Span::styled(
                        title,
                        Style::default()
                            .fg(if is_sel { Color::White } else { Color::Gray })
                            .add_modifier(if is_sel {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                    Span::styled(format!(" ({})", pal), Style::default().fg(Color::DarkGray)),
                ]);
                ListItem::new(line)
            })
            .collect();

        let list_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Blue))
            .title(Span::styled(
                format!(" Animations ({}) ", len),
                Style::default()
                    .fg(Color::LightBlue)
                    .add_modifier(Modifier::BOLD),
            ));
        let list = List::new(items)
            .block(list_block)
            .highlight_style(Style::default().add_modifier(Modifier::BOLD));

        // The items are already the visible window, so render them with a window-relative
        // state (offset 0); the absolute state lives in `self.list_state`.
        let mut window_state = ListState::default().with_selected(
            self.cursor
                .checked_sub(offset)
                .filter(|&v| v < end - offset.min(end)),
        );
        frame.render_stateful_widget(list, chunks[0], &mut window_state);

        // 2. Palette Swatches Card
        let pal_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Magenta))
            .title(Span::styled(
                " Palette (←/→ or p) ",
                Style::default()
                    .fg(Color::LightMagenta)
                    .add_modifier(Modifier::BOLD),
            ));
        let pal_inner = pal_block.inner(chunks[1]);
        frame.render_widget(pal_block, chunks[1]);

        if let Some(entry) = self.selected_entry_idx().and_then(|i| self.entries.get(i)) {
            let entry_idx = self.selected_entry_idx().unwrap_or(0);
            let active_pal = self.palette_index(entry_idx) % entry.palettes.len().max(1);
            let cm = self.preview_surface.color_mode;
            let mut lines = Vec::new();
            for (pi, &pname) in entry.palettes.iter().enumerate() {
                let sw = entry
                    .palette_swatches
                    .get(pi)
                    .copied()
                    .unwrap_or([(200, 200, 200); 3]);
                let is_p = pi == active_pal;
                let mut spans = vec![
                    Span::styled(
                        if is_p { " ● " } else { " ○ " },
                        Style::default().fg(if is_p { Color::Yellow } else { Color::DarkGray }),
                    ),
                    Span::styled(
                        format!("{:<12}", pname),
                        Style::default()
                            .fg(if is_p { Color::White } else { Color::Gray })
                            .add_modifier(if is_p {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                ];
                for rgb in sw {
                    spans.push(Span::styled(
                        "██",
                        Style::default().fg(to_ratatui_color(Some(rgb), cm)),
                    ));
                    spans.push(Span::raw(" "));
                }
                lines.push(Line::from(spans));
            }
            frame.render_widget(Paragraph::new(lines), pal_inner);
        }

        // 3. Inspector & Playback Controls Card
        let info_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan))
            .title(Span::styled(
                " Telemetry & Details ",
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD),
            ));
        let info_inner = info_block.inner(chunks[2]);
        frame.render_widget(info_block, chunks[2]);
        let pad_x = if info_inner.width > 4 { 1 } else { 0 };
        let info_padded = Rect::new(
            info_inner.x + pad_x,
            info_inner.y,
            info_inner.width.saturating_sub(pad_x * 2),
            info_inner.height,
        );

        if let Some(entry) = self.selected_entry_idx().and_then(|i| self.entries.get(i)) {
            let lvl = self.speed_level();
            let bar_w = (info_padded.width as usize)
                .saturating_sub(2)
                .clamp(10, SPEED_BAR_WIDTH);
            let (bar_on, bar_knob, bar_off) = speed_bar(lvl, bar_w);
            let white_bold = Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD);
            let lines = vec![
                Line::from(vec![
                    Span::styled("Mode: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(entry.modality, Style::default().fg(Color::Green)),
                    Span::styled("  State: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        if self.paused { "PAUSED" } else { "PLAYING" },
                        Style::default().fg(if self.paused {
                            Color::Red
                        } else {
                            Color::LightGreen
                        }),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Speed: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(format!("{:.2}×", self.speed), white_bold),
                ]),
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled(bar_on, white_bold),
                    Span::styled(bar_knob, white_bold),
                    Span::styled(bar_off, Style::default().fg(Color::DarkGray)),
                ]),
                Line::from(Span::styled(
                    entry.description,
                    Style::default().fg(Color::Gray),
                )),
                Line::from(Span::styled(
                    entry.controls_hint,
                    Style::default().fg(Color::Cyan),
                )),
            ];
            frame.render_widget(
                Paragraph::new(lines).wrap(Wrap { trim: false }),
                info_padded,
            );
        } else {
            frame.render_widget(
                Paragraph::new("No animations match filter.")
                    .style(Style::default().fg(Color::Red)),
                info_padded,
            );
        }
    }

    fn draw_preview(&mut self, frame: &mut Frame, area: Rect) {
        let title = if let Some(entry_idx) = self.selected_entry_idx() {
            let entry_title = self.entries.get(entry_idx).map_or("", |e| e.title);
            let pal = self.palette_name(entry_idx);
            format!(" Live Preview — {} [{}] ", entry_title, pal)
        } else {
            " Live Preview ".to_string()
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::LightCyan))
            .title(Span::styled(
                title,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        if inner.width >= 10 && inner.height >= 4 {
            self.preview_surface.is_preview = true;
            self.preview_surface
                .resize(inner.width as usize, inner.height as usize);
            let step_dt = if self.paused {
                0.0
            } else {
                self.last_dt * self.speed
            };
            let t0 = Instant::now();
            if let Some((_, _, anim)) = &mut self.active_anim {
                anim.render(&mut self.preview_surface, self.sim_time, step_dt);
            } else {
                self.preview_surface.clear_back(None);
            }
            self.render_ms = t0.elapsed().as_secs_f64() * 1000.0;
            frame.render_widget(SurfaceWidget::new(&self.preview_surface), inner);
        }
        if self.active_anim.is_none() {
            if let Some(err) = &self.build_error {
                draw_error_notice(frame, inner, err);
            }
        }
    }

    fn draw_footer(&self, frame: &mut Frame, area: Rect) {
        let tab_hint = if self.has_multi_bundle() {
            "Tab Bundle │ "
        } else {
            ""
        };
        let txt = format!(
            " ↑↓/jk Select │ ←→/p Palette │ {}Enter/f Fullscreen │ Space Pause │ -/+ Speed │ / Search │ s Shuffle │ r Random │ ? Help │ q Quit",
            tab_hint
        );
        let p = Paragraph::new(txt)
            .style(Style::default().fg(Color::Cyan))
            .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
    }

    fn draw_help_modal(&self, frame: &mut Frame, area: Rect) {
        if area.width < 10 || area.height < 4 {
            return;
        }
        let w = area.width.min(68);
        let h = area.height.min(18);
        let rect = Rect::new(
            area.x + (area.width - w) / 2,
            area.y + (area.height - h) / 2,
            w,
            h,
        )
        .intersection(area);
        frame.render_widget(Clear, rect);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Double)
            .border_style(Style::default().fg(Color::Yellow))
            .title(Span::styled(
                " Ratatui Animation Studio — Shortcuts ",
                Style::default()
                    .fg(Color::LightYellow)
                    .add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(rect);
        frame.render_widget(block, rect);

        let lines = vec![
            Line::from("  ↑/↓, j/k, 1-9     Select animation"),
            Line::from("  ←/→, p            Cycle color palette live"),
            Line::from("  Tab               Switch bundle tab (All / bundles)"),
            Line::from("  /                 Filter animations by name/modality"),
            Line::from("  Enter / f         Toggle borderless Fullscreen mode"),
            Line::from("  Space             Pause / resume playback"),
            Line::from("  - / +             Adjust playback speed (10 levels: 0.25× .. 2.50×)"),
            Line::from("  s / r             Shuffle all / Launch random animation"),
            Line::from("  i                 Toggle HUD in Fullscreen"),
            Line::from("  Esc / q           Back from Fullscreen, or Quit Studio"),
            Line::from(""),
            Line::from(Span::styled(
                "  3D Wind Tunnel (airflow) fullscreen keys:",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from("  ←/→/↑/↓ Orbit · [/] Yaw · +/- Zoom · m Model · r Mode"),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
    }
}

/// Centered red error text (no background) inside `area`.
fn draw_error_notice(frame: &mut Frame, area: Rect, err: &AnimError) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let text = format!("Failed to start animation: {err}");
    let w = area.width;
    let lines_needed = (text.chars().count() as u16).div_ceil(w.max(1)).max(1);
    let h = lines_needed.min(area.height);
    let rect = Rect::new(area.x, area.y + (area.height - h) / 2, w, h).intersection(area);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(text)
            .style(Style::default().fg(Color::LightRed))
            .alignment(ratatui::layout::Alignment::Center)
            .wrap(Wrap { trim: true }),
        rect,
    );
}

/// Centered notice used when the terminal is below [`MIN_STUDIO_COLS`]x[`MIN_STUDIO_ROWS`].
fn draw_too_small_notice(frame: &mut Frame, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let lines = [
        Line::from(Span::styled(
            "Terminal too small",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "{}x{} (need {}x{})",
            area.width, area.height, MIN_STUDIO_COLS, MIN_STUDIO_ROWS
        )),
    ];
    let h = (lines.len() as u16).min(area.height);
    let rect = Rect::new(area.x, area.y + (area.height - h) / 2, area.width, h);
    frame.render_widget(
        Paragraph::new(lines.to_vec()).alignment(ratatui::layout::Alignment::Center),
        rect,
    );
}

fn run_tui_studio(
    session: &mut TerminalSession,
    title: &str,
    entries: &[AnimationMeta],
    fps: u32,
    opts: AirflowOpts,
    initial_slug: Option<&str>,
) -> io::Result<()> {
    let mut state = StudioState::new(title, entries, opts.clone(), initial_slug);
    let frame_budget = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
    let mut next_deadline = Instant::now();
    let mut last_tick = Instant::now();
    let mut fps_frames = 0u32;
    let mut fps_timer = Instant::now();

    loop {
        if stop_requested() {
            return Ok(());
        }
        if session.handle_suspend_resume()? {
            state.preview_surface.invalidate();
        }

        let now = Instant::now();
        let dt = (now - last_tick).as_secs_f64().min(0.1);
        last_tick = now;
        state.last_dt = dt;
        if !state.paused {
            state.sim_time += dt * state.speed;
        }

        // Single size query per frame (cached for ratatui's autoresize).
        let _ = session.query_size();
        session.terminal.draw(|frame| state.render_studio(frame))?;
        if state.mode == StudioMode::Fullscreen {
            if let Some(cleanup) = state.preview_surface.take_cleanup_if_dirty() {
                crate::terminal::set_active_kitty_cleanup(cleanup);
            }
            session.flush_frame(Some(&mut state.preview_surface))?;
        } else {
            state.preview_surface.discard_graphics();
            session.flush_frame(None)?;
        }

        fps_frames += 1;
        let fps_elapsed = fps_timer.elapsed().as_secs_f64();
        if fps_elapsed >= 0.4 {
            state.fps_estimate = fps_frames as f64 / fps_elapsed;
            fps_frames = 0;
            fps_timer = Instant::now();
        }

        next_deadline += frame_budget;
        let now_after = Instant::now();
        let sleep_for = if next_deadline > now_after {
            next_deadline - now_after
        } else {
            if now_after - next_deadline > frame_budget {
                next_deadline = now_after;
            }
            Duration::ZERO
        };

        let poll_ready = match event::poll(sleep_for) {
            Ok(ready) => ready,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if poll_ready {
            loop {
                match event::poll(Duration::ZERO) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
                    Err(e) => return Err(e),
                }
                let ev = match event::read() {
                    Ok(ev) => ev,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
                    Err(e) => return Err(e),
                };
                if let Event::Key(key) = ev {
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        return Ok(());
                    }
                    if is_suspend_key(key) {
                        request_suspend();
                        continue;
                    }

                    // Search bar input mode
                    if state.search_active {
                        match key.code {
                            KeyCode::Esc => {
                                state.search_active = false;
                                state.search_query.clear();
                                state.recompute_filter();
                            }
                            KeyCode::Enter => {
                                state.search_active = false;
                            }
                            KeyCode::Backspace => {
                                state.search_query.pop();
                                state.recompute_filter();
                            }
                            KeyCode::Char(c) if !c.is_control() => {
                                state.search_query.push(c);
                                state.recompute_filter();
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if state.show_help {
                        if matches!(
                            key.code,
                            KeyCode::Char('?') | KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')
                        ) {
                            state.show_help = false;
                        }
                        continue;
                    }

                    if state.mode == StudioMode::Fullscreen {
                        // Allow interactive animations (like airflow) to handle arrows/keys first
                        let handled = if let Some((_, _, anim)) = &mut state.active_anim {
                            anim.on_key(key)
                        } else {
                            None
                        };
                        match handled {
                            Some(KeyAction::Quit) => {
                                leave_fullscreen(&mut state, session)?;
                                continue;
                            }
                            Some(KeyAction::Handled) => continue,
                            _ => {}
                        }

                        match key.code {
                            KeyCode::Char('i') | KeyCode::Char('I') => {
                                state.show_hud = !state.show_hud
                            }
                            KeyCode::Char(' ') => state.paused = !state.paused,
                            KeyCode::Char('f')
                            | KeyCode::Char('F')
                            | KeyCode::Backspace
                            | KeyCode::Esc
                            | KeyCode::Char('q')
                            | KeyCode::Char('Q') => {
                                leave_fullscreen(&mut state, session)?;
                            }
                            KeyCode::Char('n') | KeyCode::Char('N') => state.move_selection(1),
                            KeyCode::Char('p') | KeyCode::Char('P') => state.cycle_palette(1),
                            KeyCode::Char('-') | KeyCode::Char('_') => state.adjust_speed(-1),
                            KeyCode::Char('+') | KeyCode::Char('=') => state.adjust_speed(1),
                            _ => {}
                        }
                        continue;
                    }

                    // Picker Mode keys
                    match key.code {
                        KeyCode::Char('?') => state.show_help = true,
                        KeyCode::Char('/') => state.search_active = true,
                        KeyCode::Tab => state.cycle_tab(),
                        KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('K') => {
                            state.move_selection(-1)
                        }
                        KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('J') => {
                            state.move_selection(1)
                        }
                        KeyCode::Left => state.cycle_palette(-1),
                        KeyCode::Right | KeyCode::Char('p') | KeyCode::Char('P') => {
                            state.cycle_palette(1)
                        }
                        KeyCode::Char(' ') => state.paused = !state.paused,
                        KeyCode::Char('-') | KeyCode::Char('_') => state.adjust_speed(-1),
                        KeyCode::Char('+') | KeyCode::Char('=') => state.adjust_speed(1),
                        KeyCode::Enter | KeyCode::Char('f') | KeyCode::Char('F') => {
                            if state.selected_entry_idx().is_some() {
                                state.mode = StudioMode::Fullscreen;
                                let _ = session.clear_screen();
                            }
                        }
                        KeyCode::Char('s') | KeyCode::Char('S') => {
                            let subset: Vec<AnimationMeta> = state
                                .filtered
                                .iter()
                                .filter_map(|&i| state.entries.get(i).copied())
                                .collect();
                            let _ = session.clear_screen();
                            let res = run_shuffle_session(
                                session, &subset, fps, 15.0, None, None, &opts, false,
                            );
                            let _ = session.clear_screen();
                            state.rebuild_active_anim();
                            match res {
                                Ok(()) => {}
                                Err(e) => match anim_error_of(&e) {
                                    Some(ae) => {
                                        state.build_error = Some(AnimError::LoadFailed(format!(
                                            "shuffle stopped, no animation could start ({ae})"
                                        )));
                                        state.active_anim = None;
                                    }
                                    None => return Err(e),
                                },
                            }
                        }
                        KeyCode::Char('r') | KeyCode::Char('R') => {
                            let mut rng = Rng64::from_entropy();
                            let pick = state
                                .filtered
                                .get(rng.gen_index(state.filtered.len()))
                                .and_then(|&i| state.entries.get(i));
                            if let Some(meta) = pick {
                                match (meta.build)(meta.default_palette(), &opts) {
                                    Ok(mut anim) => {
                                        let _ = session.clear_screen();
                                        run_fullscreen_animation(
                                            session,
                                            anim.as_mut(),
                                            fps,
                                            None,
                                            false,
                                        )?;
                                        flush_active_kitty_cleanup();
                                        let _ = session.clear_screen();
                                    }
                                    Err(e) => {
                                        state.build_error = Some(e);
                                        state.active_anim = None;
                                    }
                                }
                            }
                        }
                        KeyCode::Esc => {
                            if !state.search_query.is_empty() {
                                state.search_query.clear();
                                state.recompute_filter();
                            } else {
                                return Ok(());
                            }
                        }
                        KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                            let idx = (c as u8 - b'1') as usize;
                            if idx < state.filtered.len() && idx != state.cursor {
                                state.cursor = idx;
                                state.rebuild_active_anim();
                            }
                        }
                        _ => {
                            if is_quit_key(key) {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
    }
}

fn leave_fullscreen(state: &mut StudioState<'_>, session: &mut TerminalSession) -> io::Result<()> {
    flush_active_kitty_cleanup();
    state.preview_surface.clear_graphics_cleanup();
    state.mode = StudioMode::Picker;
    session.clear_screen()
}

/// Map the result of a terminal session to an exit code, reporting errors on stderr. Must be
/// called after the session was dropped (terminal restored) so the message is visible.
fn report_session_result(res: io::Result<()>) -> i32 {
    match res {
        Ok(()) => 0,
        Err(e) => {
            if let Some(ae) = anim_error_of(&e) {
                eprintln!("No animation could be started: {ae}");
                2
            } else {
                eprintln!("Terminal error: {e}");
                1
            }
        }
    }
}

fn run_in_session(f: impl FnOnce(&mut TerminalSession) -> io::Result<()>) -> i32 {
    let res = match TerminalSession::enter() {
        Ok(mut session) => {
            let r = f(&mut session);
            drop(session);
            r
        }
        Err(e) => Err(e),
    };
    report_session_result(res)
}

pub fn run_cli(title: &str, entries: &[AnimationMeta]) -> i32 {
    let args = CliArgs::parse();
    let fps = args.fps.clamp(*FPS_RANGE.start(), *FPS_RANGE.end());
    if let Some(d) = args.duration {
        if !d.is_finite() || d < 0.0 {
            eprintln!("--duration must be a finite, non-negative number of seconds");
            return 2;
        }
    }
    if !args.interval.is_finite() || args.interval <= 0.0 {
        eprintln!("--interval must be a finite, positive number of seconds");
        return 2;
    }
    let opts = AirflowOpts {
        model: args.model.clone(),
        render: args.render,
        up: args.up,
    };
    let has_airflow_opts = opts.has_any();

    if args.list {
        println!("{}", format_list(title, entries));
        return 0;
    }

    if let Some(slug) = args.slug.as_deref() {
        let Some(meta) = entries.iter().find(|e| e.slug == slug) else {
            let slugs: Vec<&str> = entries.iter().map(|e| e.slug).collect();
            eprintln!(
                "Unknown animation {:?}. Choose from: {}",
                slug,
                slugs.join(", ")
            );
            return 2;
        };
        let pal = match args.palette.as_deref() {
            Some(p) => {
                if !meta.palettes.contains(&p) {
                    eprintln!(
                        "Invalid palette {:?} for {:?}. Choose from: {}",
                        p,
                        meta.slug,
                        meta.palettes.join(", ")
                    );
                    return 2;
                }
                p
            }
            None => meta.default_palette(),
        };
        if has_airflow_opts && meta.slug != "airflow" {
            eprintln!("--model/--render/--up apply only to the airflow animation");
            return 2;
        }
        let mut anim = match (meta.build)(pal, &opts) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{e}");
                return 2;
            }
        };
        return run_in_session(|session| {
            run_fullscreen_animation(session, anim.as_mut(), fps, args.duration, false).map(|_| ())
        });
    }

    if args.shuffle {
        return run_in_session(|session| {
            run_shuffle_session(
                session,
                entries,
                fps,
                args.interval,
                args.duration,
                args.palette.as_deref(),
                &opts,
                false,
            )
        });
    }

    if args.random {
        let pool: Vec<&AnimationMeta> = match args.palette.as_deref() {
            Some(p) => entries.iter().filter(|e| e.palettes.contains(&p)).collect(),
            None => entries.iter().collect(),
        };
        if pool.is_empty() {
            eprintln!("No animation supports palette {:?}", args.palette);
            return 2;
        }
        let mut rng = Rng64::from_entropy();
        let meta = pool[rng.gen_index(pool.len())];
        let pal = args
            .palette
            .as_deref()
            .unwrap_or_else(|| meta.default_palette());
        let mut anim = match (meta.build)(pal, &opts) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{e}");
                return 2;
            }
        };
        return run_in_session(|session| {
            run_fullscreen_animation(session, anim.as_mut(), fps, args.duration, false).map(|_| ())
        });
    }

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let initial_slug = if has_airflow_opts {
            Some("airflow")
        } else {
            None
        };
        return run_in_session(|session| {
            run_tui_studio(session, title, entries, fps, opts, initial_slug)
        });
    }

    println!("{}", format_list(title, entries));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_tab_window_keeps_active_unclipped() {
        let bundles = [
            ("All", 35),
            ("Christmas", 6),
            ("Engineering", 5),
            ("Food", 6),
            ("Cats", 6),
            ("Matrixes", 6),
            ("Gameplay", 6),
        ];
        let full: Vec<Line<'static>> = bundles
            .iter()
            .map(|(l, n)| Line::from(format!("{l} ({n})")))
            .collect();
        let compact: Vec<Line<'static>> = bundles
            .iter()
            .map(|(l, n)| Line::from(format!("{l} {n}")))
            .collect();

        // Wide terminal (120 cols -> avail_w ~ 84): all 7 compact tabs fit without windowing
        let (start, end, use_compact) = select_tab_window(&full, &compact, 0, 84);
        assert_eq!((start, end, use_compact), (0, 7, true));
        assert!(tabs_total_width(&compact) <= 84);

        // Narrow terminal (80 cols -> avail_w ~ 44): windowed compact tabs, always includes active_tab
        for active in 0..7 {
            let (s, e, uc) = select_tab_window(&full, &compact, active, 44);
            assert!(uc);
            assert!(s <= active && active < e, "active {active} not in {s}..{e}");
            assert!(tab_window_width(&compact, s, e, compact.len()) <= 44);
        }
    }

    struct DummyAnim;
    impl Animation for DummyAnim {
        fn render(&mut self, surf: &mut Surface, _t: f64, _dt: f64) {
            surf.clear_back(None);
            surf.draw_text(0, 0, "ok", None, None, 0);
        }
    }

    fn ok_build(_: &str, _: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
        Ok(Box::new(DummyAnim))
    }

    fn err_build(_: &str, _: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
        Err(AnimError::LoadFailed("bad model file".into()))
    }

    fn sample_meta(
        slug: &'static str,
        title: &'static str,
        bundle: &'static str,
        palettes: &'static [&'static str],
        build: crate::animation::BuildAnimationFn,
    ) -> AnimationMeta {
        AnimationMeta {
            slug,
            title,
            description: "sample description",
            modality: "ASCII",
            bundle,
            palettes,
            palette_swatches: &[],
            controls_hint: "",
            build,
        }
    }

    fn render_to_string(state: &mut StudioState<'_>, w: u16, h: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| state.render_studio(f)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn help_modal_and_small_terminals_never_panic() {
        let entries = [sample_meta("a", "Alpha", "b1", &["p1"], ok_build)];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        state.show_help = true;
        for (w, h) in [
            (1, 1),
            (9, 3),
            (10, 4),
            (29, 24),
            (80, 9),
            (30, 10),
            (80, 24),
        ] {
            let text = render_to_string(&mut state, w, h);
            if w < 10 || h < 4 {
                assert!(!text.contains("Shortcuts"), "should skip modal at {w}x{h}");
            }
            if w < MIN_STUDIO_COLS || h < MIN_STUDIO_ROWS {
                // At 10x4..29x24 help modal may cover notice; without help notice must appear.
                state.show_help = false;
                let small_text = render_to_string(&mut state, w, h);
                if w >= 18 && h >= 2 {
                    assert!(
                        small_text.contains("Terminal too small"),
                        "missing small-terminal notice at {w}x{h}: {small_text:?}"
                    );
                }
                state.show_help = true;
            }
        }
    }

    #[test]
    fn fullscreen_uses_true_surface_size() {
        let entries = [sample_meta("a", "Alpha", "b1", &["p1"], ok_build)];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        state.mode = StudioMode::Fullscreen;
        let _ = render_to_string(&mut state, 10, 4);
        assert_eq!(
            (state.preview_surface.cols, state.preview_surface.rows),
            (10, 4)
        );
    }

    #[test]
    fn persistent_list_state_scrolls_up_without_sticking() {
        let entries: Vec<AnimationMeta> = (0..25)
            .map(|_| sample_meta("a", "Alpha", "b1", &["p1"], ok_build))
            .collect();
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        // 80x24 -> outer[1] is 19 rows, list chunk is 6 rows -> 4 visible rows.
        let _ = render_to_string(&mut state, 80, 24);
        assert_eq!(state.list_state.offset(), 0);
        // Move down to index 10 -> offset advances so 10 is visible at bottom of viewport.
        for _ in 0..10 {
            state.move_selection(1);
            let _ = render_to_string(&mut state, 80, 24);
        }
        let off_at_10 = state.list_state.offset();
        assert!(off_at_10 > 0);
        // Move up by 1 -> offset must stay put (selection moves up inside viewport, not stuck).
        state.move_selection(-1);
        let _ = render_to_string(&mut state, 80, 24);
        assert_eq!(state.list_state.offset(), off_at_10);
        assert_eq!(state.list_state.selected(), Some(9));
    }

    #[test]
    fn failed_build_clears_active_anim_and_renders_error() {
        let entries = [
            sample_meta("ok", "Good", "b1", &["p1"], ok_build),
            sample_meta("bad", "Broken", "b1", &["p1"], err_build),
        ];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        assert!(state.active_anim.is_some());
        assert!(state.build_error.is_none());

        state.move_selection(1);
        assert!(state.active_anim.is_none());
        assert!(state.build_error.is_some());

        let picker_text = render_to_string(&mut state, 80, 24);
        assert!(
            picker_text.contains("bad model file"),
            "missing error in picker preview: {picker_text}"
        );

        state.mode = StudioMode::Fullscreen;
        let full_text = render_to_string(&mut state, 80, 24);
        assert!(
            full_text.contains("bad model file"),
            "missing error in fullscreen: {full_text}"
        );
    }

    #[test]
    fn empty_palettes_do_not_panic() {
        let entries = [sample_meta("empty", "EmptyPal", "b1", &[], ok_build)];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        state.cycle_palette(1);
        let _ = render_to_string(&mut state, 80, 24);
        state.mode = StudioMode::Fullscreen;
        let _ = render_to_string(&mut state, 80, 24);
    }

    #[test]
    fn fullscreen_swap_clears_kitty_cleanup() {
        let entries = [
            sample_meta("a", "Alpha", "b1", &["p1", "p2"], ok_build),
            sample_meta("b", "Beta", "b1", &["p1"], ok_build),
        ];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        state.mode = StudioMode::Fullscreen;
        state.preview_surface.set_graphics_cleanup(b"");
        state.preview_surface.set_graphics_cleanup(b"kitty-del");
        // Clear pending kitty cleanup via fullscreen move_selection (M5)
        state.move_selection(1);
        assert!(state.preview_surface.graphics_cleanup().is_empty());
        assert!(crate::terminal::take_active_kitty_cleanup().is_empty());
    }

    #[test]
    fn precomputed_haystacks_filter_case_insensitively() {
        let entries = [
            sample_meta("alpha", "Fireworks", "b1", &["p1"], ok_build),
            sample_meta("beta", "Ocean Wave", "b2", &["p1"], ok_build),
        ];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        state.search_query = "OCEAN".into();
        state.recompute_filter();
        assert_eq!(state.filtered, vec![1]);
    }

    #[test]
    fn cli_flag_conflicts_and_valid_combinations() {
        assert!(CliArgs::try_parse_from(["bin"]).is_ok());
        assert!(CliArgs::try_parse_from(["bin", "--list"]).is_ok());
        assert!(CliArgs::try_parse_from(["bin", "matrix", "--fps", "9999"]).is_ok());
        assert!(CliArgs::try_parse_from(["bin", "--random"]).is_ok());
        assert!(CliArgs::try_parse_from(["bin", "--shuffle", "--interval", "5"]).is_ok());

        // Conflicting flags must be rejected by clap.
        assert!(CliArgs::try_parse_from(["bin", "--list", "--random"]).is_err());
        assert!(CliArgs::try_parse_from(["bin", "--list", "--shuffle"]).is_err());
        assert!(CliArgs::try_parse_from(["bin", "--list", "matrix"]).is_err());
        assert!(CliArgs::try_parse_from(["bin", "--random", "--shuffle"]).is_err());
        assert!(CliArgs::try_parse_from(["bin", "--random", "matrix"]).is_err());
        assert!(CliArgs::try_parse_from(["bin", "--shuffle", "matrix"]).is_err());
        assert!(CliArgs::try_parse_from(["bin", "--interval", "5"]).is_err());
    }

    #[test]
    fn speed_level_meter_renders_in_picker_and_fullscreen() {
        let entries = [sample_meta("a", "Alpha", "b1", &["p1"], ok_build)];
        let mut state = StudioState::new("Test", &entries, AirflowOpts::default(), None);
        assert_eq!(state.speed_level(), 4);

        let picker = render_to_string(&mut state, 120, 30);
        assert!(
            picker.contains("━━━━━━━━━━━●──────────────────"),
            "missing speed bar in picker"
        );
        assert!(picker.contains("1.00×"), "missing speed label in picker");
        assert!(
            !picker.contains("(4/10)"),
            "unexpected x/10 suffix in picker"
        );

        state.adjust_speed(10);
        assert_eq!(state.speed_level(), SPEED_LEVELS);
        assert!((state.speed - SPEED_MAX).abs() < 1e-9);

        state.mode = StudioMode::Fullscreen;
        let fs = render_to_string(&mut state, 120, 30);
        assert!(
            fs.contains("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━●"),
            "missing max speed bar in fullscreen"
        );
        assert!(
            fs.contains("2.50×"),
            "missing max speed label in fullscreen"
        );
        assert!(
            !fs.contains("(10/10)"),
            "unexpected x/10 suffix in fullscreen"
        );

        state.adjust_speed(-20);
        assert_eq!(state.speed_level(), 1);
        assert!((state.speed - SPEED_MIN).abs() < 1e-9);
    }
}
