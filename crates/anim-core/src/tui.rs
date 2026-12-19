use crate::animation::{AirflowOpts, Animation, AnimationMeta, KeyAction, RenderMode, UpAxis};
use crate::color::to_ratatui_color;
use crate::math::Rng64;
use crate::surface::{Surface, SurfaceWidget};
use crate::terminal::{
    is_quit_key, run_fullscreen_animation, run_shuffle_session, stop_requested,
    take_active_kitty_cleanup, TerminalSession,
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
    io::{self, IsTerminal, Write},
    time::{Duration, Instant},
};

#[derive(Parser, Debug)]
#[command(about = "60 FPS ANSI & Ratatui terminal animations bundle.")]
struct CliArgs {
    /// Animation slug to launch directly
    slug: Option<String>,

    /// List all bundled animations and exit
    #[arg(long)]
    list: bool,

    /// Play a randomly selected animation
    #[arg(long)]
    random: bool,

    /// Cycle through all animations automatically (n/p to skip, q/Esc to quit)
    #[arg(long)]
    shuffle: bool,

    /// Seconds per animation in --shuffle mode
    #[arg(long, default_value_t = 15.0)]
    interval: f64,

    /// Target frame rate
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
        };
        state.rebuild_active_anim();
        state
    }

    pub fn has_multi_bundle(&self) -> bool {
        self.bundle_tabs.len() > 1
    }

    pub fn recompute_filter(&mut self) {
        let q = self.search_query.to_lowercase();
        let prev_entry = self.selected_entry_idx();
        let active_bundle = self
            .active_tab
            .checked_sub(1)
            .and_then(|i| self.bundle_tabs.get(i).copied());
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if let Some(bundle) = active_bundle {
                    if e.bundle != bundle {
                        return false;
                    }
                }
                if q.is_empty() {
                    return true;
                }
                e.slug.to_lowercase().contains(&q)
                    || e.title.to_lowercase().contains(&q)
                    || e.description.to_lowercase().contains(&q)
                    || e.modality.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();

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
        if let Some(entry_idx) = self.selected_entry_idx() {
            let meta = &self.entries[entry_idx];
            let p_idx = self.palette_indices[entry_idx] % meta.palettes.len().max(1);
            let pal = meta.palettes[p_idx];
            if let Ok(anim) = (meta.build)(pal, &self.opts) {
                self.active_anim = Some((entry_idx, p_idx, anim));
                self.sim_time = 0.0;
            }
        } else {
            self.active_anim = None;
        }
    }

    pub fn ensure_active_matches(&mut self) {
        match (self.selected_entry_idx(), &self.active_anim) {
            (Some(entry_idx), Some((cur_idx, cur_pal, _))) => {
                let p_idx = self.palette_indices[entry_idx];
                if *cur_idx != entry_idx || *cur_pal != p_idx {
                    self.rebuild_active_anim();
                }
            }
            (Some(_), None) => self.rebuild_active_anim(),
            (None, Some(_)) => self.active_anim = None,
            (None, None) => {}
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
            let plen = self.entries[entry_idx].palettes.len().max(1) as isize;
            let cur = self.palette_indices[entry_idx] as isize;
            self.palette_indices[entry_idx] = (cur + delta).rem_euclid(plen) as usize;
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

    pub fn render_studio(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let step_dt = if self.paused {
            0.0
        } else {
            self.last_dt * self.speed
        };
        if self.mode == StudioMode::Fullscreen {
            self.preview_surface.is_preview = false;
            self.preview_surface
                .resize(area.width.max(20) as usize, area.height.max(8) as usize);
            let t0 = Instant::now();
            if let Some((_, _, anim)) = &mut self.active_anim {
                anim.render(&mut self.preview_surface, self.sim_time, step_dt);
            } else {
                self.preview_surface.clear_back(None);
            }
            self.render_ms = t0.elapsed().as_secs_f64() * 1000.0;
            frame.render_widget(SurfaceWidget::new(&self.preview_surface), area);

            if self.show_hud {
                if let Some(entry_idx) = self.selected_entry_idx() {
                    let meta = &self.entries[entry_idx];
                    let pal = meta.palettes[self.palette_indices[entry_idx]];
                    let hud_txt = format!(
                        " {} · {} · {:.0}fps {} · [Esc/q] studio · [i] hud ",
                        meta.slug,
                        pal,
                        self.fps_estimate,
                        if self.paused { "PAUSED" } else { "LIVE" }
                    );
                    let w = (hud_txt.chars().count() as u16 + 2).min(area.width);
                    if w > 8 && area.height > 2 {
                        let hud_rect = Rect::new(area.x + area.width - w, area.y, w, 1);
                        frame.render_widget(Clear, hud_rect);
                        frame.render_widget(
                            Paragraph::new(hud_txt).style(
                                Style::default()
                                    .fg(Color::Cyan)
                                    .bg(Color::Reset)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            hud_rect,
                        );
                    }
                }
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

        let multi_bundle = self.has_multi_bundle();
        let (full_titles, compact_titles): (Vec<Line<'static>>, Vec<Line<'static>>) =
            if multi_bundle {
                let mut full = Vec::with_capacity(self.bundle_tabs.len() + 1);
                let mut compact = Vec::with_capacity(self.bundle_tabs.len() + 1);
                full.push(Line::from(format!("All ({})", self.entries.len())));
                compact.push(Line::from(format!("All {}", self.entries.len())));
                for &bundle in &self.bundle_tabs {
                    let count = self.entries.iter().filter(|e| e.bundle == bundle).count();
                    let label = capitalize_label(bundle);
                    full.push(Line::from(format!("{label} ({count})")));
                    compact.push(Line::from(format!("{label} {count}")));
                }
                (full, compact)
            } else {
                (Vec::new(), Vec::new())
            };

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
                &full_titles,
                &compact_titles,
                self.active_tab,
                avail_w as usize,
            );
            let source = if use_compact {
                &compact_titles
            } else {
                &full_titles
            };
            let total = source.len();
            let has_left = start > 0;
            let has_right = end < total;
            let natural_w = tab_window_width(source, start, end, total) as u16;
            let left_width = natural_w.min(inner.width.saturating_sub(status_w));
            let visible = source[start..end].to_vec();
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

    fn draw_sidebar(&self, frame: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(7),    // Animation list
                Constraint::Length(5), // Palette swatches
                Constraint::Length(8), // Inspector / Playback metadata
            ])
            .split(area);

        // 1. Animation List
        let num_w = self.filtered.len().max(1).to_string().len();
        let items: Vec<ListItem> = self
            .filtered
            .iter()
            .enumerate()
            .map(|(row_i, &entry_idx)| {
                let entry = &self.entries[entry_idx];
                let pal = entry.palettes[self.palette_indices[entry_idx]];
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
                        entry.title,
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
                format!(" Animations ({}) ", self.filtered.len()),
                Style::default()
                    .fg(Color::LightBlue)
                    .add_modifier(Modifier::BOLD),
            ));
        let list = List::new(items)
            .block(list_block)
            .highlight_style(Style::default().add_modifier(Modifier::BOLD));

        let mut list_state = ListState::default();
        if !self.filtered.is_empty() {
            list_state.select(Some(self.cursor));
        }
        frame.render_stateful_widget(list, chunks[0], &mut list_state);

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

        if let Some(entry_idx) = self.selected_entry_idx() {
            let entry = &self.entries[entry_idx];
            let active_pal = self.palette_indices[entry_idx];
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

        if let Some(entry_idx) = self.selected_entry_idx() {
            let entry = &self.entries[entry_idx];
            let lines = vec![
                Line::from(vec![
                    Span::styled("Mode: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(entry.modality, Style::default().fg(Color::Green)),
                ]),
                Line::from(vec![
                    Span::styled("Speed: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        format!("{:.2}×", self.speed),
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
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
                Line::from(Span::styled(
                    entry.description,
                    Style::default().fg(Color::Gray),
                )),
                Line::from(Span::styled(
                    entry.controls_hint,
                    Style::default().fg(Color::Cyan),
                )),
            ];
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), info_inner);
        } else {
            frame.render_widget(
                Paragraph::new("No animations match filter.")
                    .style(Style::default().fg(Color::Red)),
                info_inner,
            );
        }
    }

    fn draw_preview(&mut self, frame: &mut Frame, area: Rect) {
        let title = if let Some(entry_idx) = self.selected_entry_idx() {
            let entry = &self.entries[entry_idx];
            let pal = entry.palettes[self.palette_indices[entry_idx]];
            format!(" Live Preview — {} [{}] ", entry.title, pal)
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
        let w = area.width.clamp(30, 68);
        let h = area.height.clamp(10, 18);
        let rect = Rect::new(
            area.x + (area.width.saturating_sub(w)) / 2,
            area.y + (area.height.saturating_sub(h)) / 2,
            w,
            h,
        );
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
            Line::from("  - / +             Adjust playback speed (0.25x .. 2.5x)"),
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

        let now = Instant::now();
        let dt = (now - last_tick).as_secs_f64().min(0.1);
        last_tick = now;
        state.last_dt = dt;
        if !state.paused {
            state.sim_time += dt * state.speed;
        }

        session.terminal.draw(|frame| state.render_studio(frame))?;
        let graphics = if state.mode == StudioMode::Fullscreen {
            if let Some(cleanup) = state.preview_surface.take_cleanup_if_dirty() {
                crate::terminal::set_active_kitty_cleanup(cleanup);
            }
            state.preview_surface.take_graphics()
        } else {
            let _ = state.preview_surface.take_graphics();
            Vec::new()
        };
        session.flush_frame(graphics)?;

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

        if event::poll(sleep_for)? {
            while event::poll(Duration::ZERO)? {
                if let Event::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        return Ok(());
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
                            KeyCode::Char(c) => {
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
                        KeyCode::Char('-') | KeyCode::Char('_') => {
                            state.speed = (state.speed - 0.25).clamp(0.25, 2.5);
                        }
                        KeyCode::Char('+') | KeyCode::Char('=') => {
                            state.speed = (state.speed + 0.25).clamp(0.25, 2.5);
                        }
                        KeyCode::Enter | KeyCode::Char('f') | KeyCode::Char('F') => {
                            if state.selected_entry_idx().is_some() {
                                state.mode = StudioMode::Fullscreen;
                                let _ = session.clear_screen();
                            }
                        }
                        KeyCode::Char('s') | KeyCode::Char('S') => {
                            let subset: Vec<AnimationMeta> =
                                state.filtered.iter().map(|&i| state.entries[i]).collect();
                            let _ = session.clear_screen();
                            run_shuffle_session(
                                session, &subset, fps, 15.0, None, None, &opts, false,
                            )?;
                            let _ = session.clear_screen();
                            state.rebuild_active_anim();
                        }
                        KeyCode::Char('r') | KeyCode::Char('R') => {
                            if !state.filtered.is_empty() {
                                let mut rng = Rng64::from_entropy();
                                let pick = state.filtered[rng.gen_index(state.filtered.len())];
                                let meta = &state.entries[pick];
                                if let Ok(mut anim) = (meta.build)(meta.default_palette(), &opts) {
                                    let _ = session.clear_screen();
                                    run_fullscreen_animation(
                                        session,
                                        anim.as_mut(),
                                        fps,
                                        None,
                                        false,
                                    )?;
                                    let cleanup = take_active_kitty_cleanup();
                                    if !cleanup.is_empty() {
                                        let mut out = io::stdout().lock();
                                        let _ = out.write_all(&cleanup);
                                        let _ = out.flush();
                                    }
                                    let _ = session.clear_screen();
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
    let cleanup = take_active_kitty_cleanup();
    if !cleanup.is_empty() {
        let mut out = io::stdout().lock();
        let _ = out.write_all(&cleanup);
        let _ = out.flush();
    }
    state.preview_surface.clear_graphics_cleanup();
    state.mode = StudioMode::Picker;
    session.clear_screen()
}

pub fn run_cli(title: &str, entries: &[AnimationMeta]) -> i32 {
    let args = CliArgs::parse();
    let fps = args.fps.max(1);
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
        if !args.shuffle && !args.random {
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
            let mut session = match TerminalSession::enter() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Terminal error: {e}");
                    return 1;
                }
            };
            let _ =
                run_fullscreen_animation(&mut session, anim.as_mut(), fps, args.duration, false);
            return 0;
        }
    }

    if args.shuffle {
        let mut session = match TerminalSession::enter() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Terminal error: {e}");
                return 1;
            }
        };
        let _ = run_shuffle_session(
            &mut session,
            entries,
            fps,
            args.interval,
            args.duration,
            args.palette.as_deref(),
            &opts,
            false,
        );
        return 0;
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
        let mut session = match TerminalSession::enter() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Terminal error: {e}");
                return 1;
            }
        };
        let _ = run_fullscreen_animation(&mut session, anim.as_mut(), fps, args.duration, false);
        return 0;
    }

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let mut session = match TerminalSession::enter() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Terminal error: {e}");
                return 1;
            }
        };
        let initial_slug = if has_airflow_opts {
            Some("airflow")
        } else {
            None
        };
        let _ = run_tui_studio(&mut session, title, entries, fps, opts, initial_slug);
        return 0;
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
}
