pub mod camera;
pub mod field;
pub mod glyph;
pub mod kitty;
pub mod mesh;
pub mod native;
pub mod raster;

use std::env;
use std::fmt::Write as FmtWrite;
use std::path::PathBuf;
use std::sync::Arc;

use anim_core::{
    build_oklab_lut, AirflowOpts, AnimError, Animation, AnimationMeta, KeyAction, RenderMode, Rgb,
    Surface, UpAxis,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use camera::{DEFAULT_AZ, DEFAULT_EL, DEFAULT_ZOOM};
use field::{build_flow, Flow};
use glyph::GlyphView;
use kitty::KittyCanvas;
use mesh::{discover_user_models, get_preset, load_model_file, prepare, Mesh, PRESET_NAMES};
use native::PixelView;
use raster::View;

pub const META: AnimationMeta = AnimationMeta {
    slug: "airflow",
    title: "3D Aerodynamic Wind Tunnel",
    description: "Pressure-colored models and animated streamlines around a NACA wing, cow, car, sphere, or your own OBJ/STL.",
    modality: "Native Pixels / ANSI",
    bundle: "engineering",
    palettes: &["cfd", "tunnel", "thermal"],
    palette_swatches: &[
        [(28, 113, 232), (129, 222, 89), (252, 58, 60)],
        [(81, 152, 219), (177, 218, 240), (255, 245, 217)],
        [(76, 42, 155), (230, 100, 72), (255, 230, 150)],
    ],
    controls_hint: "↑↓←→ orbit · [/] yaw · +/- zoom · m model · r mode",
    build,
};

const CFD_SURFACE: [Rgb; 7] = [
    (65, 62, 202),
    (28, 113, 232),
    (10, 193, 207),
    (129, 222, 89),
    (246, 218, 67),
    (243, 104, 39),
    (252, 58, 60),
];
const CFD_STREAM: [Rgb; 6] = [
    (89, 110, 250),
    (44, 152, 241),
    (37, 187, 226),
    (87, 202, 195),
    (186, 231, 105),
    (255, 187, 84),
];
const CFD_FRAME: Rgb = (113, 145, 170);

const TUNNEL_SURFACE: [Rgb; 4] = [
    (40, 60, 130),
    (81, 152, 219),
    (177, 218, 240),
    (255, 245, 217),
];
const TUNNEL_STREAM: [Rgb; 4] = [
    (36, 94, 155),
    (39, 160, 218),
    (98, 232, 250),
    (236, 252, 255),
];
const TUNNEL_FRAME: Rgb = (98, 145, 178);

const THERMAL_SURFACE: [Rgb; 4] = [
    (76, 42, 155),
    (163, 62, 149),
    (230, 100, 72),
    (255, 230, 150),
];
const THERMAL_STREAM: [Rgb; 4] = [
    (74, 52, 160),
    (187, 64, 141),
    (246, 132, 52),
    (255, 242, 186),
];
const THERMAL_FRAME: Rgb = (148, 109, 153);

const LIGHT: Rgb = (225, 237, 246);
const MUTED: Rgb = (142, 169, 190);

fn palette_defs(palette: &str) -> (&'static [Rgb], &'static [Rgb], Rgb) {
    match palette {
        "tunnel" => (&TUNNEL_SURFACE, &TUNNEL_STREAM, TUNNEL_FRAME),
        "thermal" => (&THERMAL_SURFACE, &THERMAL_STREAM, THERMAL_FRAME),
        _ => (&CFD_SURFACE, &CFD_STREAM, CFD_FRAME),
    }
}

fn is_wide_or_combining_or_control(c: char) -> bool {
    if c.is_control() {
        return true;
    }
    let u = c as u32;
    matches!(
        u,
        0x0300..=0x036F
            | 0x1100..=0x115F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x20D0..=0x20FF
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFE00..=0xFE1F
            | 0xFE20..=0xFE2F
            | 0xFE30..=0xFE6F
            | 0xFEFF
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1B000..=0x1B2FF
            | 0x1F000..=0x1FAFF
            | 0x20000..=0x3FFFF
    )
}

fn terminal_label(text: &str) -> String {
    text.chars()
        .map(|c| {
            if is_wide_or_combining_or_control(c) {
                '?'
            } else {
                c
            }
        })
        .collect()
}

fn expand_and_absolutize(raw: &str) -> PathBuf {
    let expanded = if raw == "~" {
        env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(raw))
    } else if let Some(rest) = raw.strip_prefix("~/") {
        env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(&expanded))
            .unwrap_or(expanded)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum ModelSource {
    Preset(String),
    File(PathBuf),
}

impl ModelSource {
    fn display_name(&self) -> String {
        match self {
            ModelSource::Preset(name) => name.clone(),
            ModelSource::File(p) => p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("model")
                .to_string(),
        }
    }
}

#[allow(clippy::large_enum_variant)]
enum ActiveView {
    Pixels(PixelView),
    Glyph(GlyphView),
    Text(View),
}

fn truncate_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

#[derive(Default)]
struct HudCache {
    status_key: Option<(bool, RenderMode, bool, (usize, usize))>,
    status: String,
    status_chars: usize,
    name_key: Option<u64>,
    name: String,
    metrics_key: Option<(u64, i32, bool, u64)>,
    metrics: String,
    metrics_chars: usize,
}

type ViewKey = ((usize, usize), u64, u64, u64, RenderMode, u64, i32);

type CachedFlow = ((ModelSource, i32), (Arc<Mesh>, Arc<Flow>));
type CachedMesh = (ModelSource, Arc<Mesh>, bool);

const MAX_CACHED_MESHES: usize = 16;
const MAX_CACHED_FLOWS: usize = 16;

struct Tunnel {
    canvas: Option<KittyCanvas>,
    resize_epoch: u64,
    cached_px_size: Option<(u64, usize, usize, (usize, usize))>,
    modes: Vec<RenderMode>,
    surface_lut: Vec<Rgb>,
    stream_lut: Vec<Rgb>,
    frame: Rgb,
    mode: RenderMode,
    up: Option<UpAxis>,
    sources: Vec<ModelSource>,
    index: usize,
    source: ModelSource,
    model_gen: u64,
    mesh: Arc<Mesh>,
    on_floor: bool,
    az: f64,
    el: f64,
    zoom: f64,
    yaw: i32,
    view: Option<ActiveView>,
    view_key: Option<ViewKey>,
    mesh_cache: Vec<CachedMesh>,
    flows: Vec<CachedFlow>,
    hud: HudCache,
    message: String,
    message_until: f64,
    last_t: f64,
    motion_t: f64,
    paused: bool,
}

impl Tunnel {
    fn new(
        palette: &str,
        model: Option<&str>,
        render_mode: RenderMode,
        up: Option<UpAxis>,
    ) -> Result<Self, AnimError> {
        let canvas = if kitty::available() {
            Some(KittyCanvas::new())
        } else {
            None
        };
        if render_mode == RenderMode::Pixels && canvas.is_none() {
            return Err(AnimError::InvalidOption(
                "native pixels require a Kitty-graphics terminal with color enabled; use --render glyph, halfblock or braille"
                    .to_string(),
            ));
        }
        let modes: Vec<RenderMode> = if canvas.is_some() {
            vec![
                RenderMode::Pixels,
                RenderMode::Glyph,
                RenderMode::Halfblock,
                RenderMode::Braille,
            ]
        } else {
            vec![
                RenderMode::Glyph,
                RenderMode::Halfblock,
                RenderMode::Braille,
            ]
        };
        let (surface, stream, frame) = palette_defs(palette);
        let surface_lut = build_oklab_lut(surface, 64);
        let stream_lut = build_oklab_lut(stream, 64);
        let mode = if render_mode == RenderMode::Auto {
            modes[0]
        } else {
            render_mode
        };

        let mut sources: Vec<ModelSource> = PRESET_NAMES
            .iter()
            .map(|&name| ModelSource::Preset(name.to_string()))
            .collect();
        for p in discover_user_models() {
            sources.push(ModelSource::File(p));
        }

        let source = match model {
            Some(m) => {
                if get_preset(m).is_some() {
                    ModelSource::Preset(m.to_string())
                } else {
                    ModelSource::File(expand_and_absolutize(m))
                }
            }
            None => ModelSource::Preset("wing".to_string()),
        };

        let (mesh, on_floor) = Self::load_source(&source, up)?;
        let mesh = Arc::new(mesh);
        if !sources.contains(&source) {
            sources.push(source.clone());
        }
        let index = sources.iter().position(|s| s == &source).unwrap_or(0);
        let mesh_cache = vec![(source.clone(), Arc::clone(&mesh), on_floor)];

        Ok(Self {
            canvas,
            resize_epoch: 0,
            cached_px_size: None,
            modes,
            surface_lut,
            stream_lut,
            frame,
            mode,
            up,
            sources,
            index,
            source,
            model_gen: 1,
            mesh,
            on_floor,
            az: DEFAULT_AZ,
            el: DEFAULT_EL,
            zoom: DEFAULT_ZOOM,
            yaw: 0,
            view: None,
            view_key: None,
            mesh_cache,
            flows: Vec::new(),
            hud: HudCache::default(),
            message: String::new(),
            message_until: 0.0,
            last_t: 0.0,
            motion_t: 0.0,
            paused: false,
        })
    }

    fn load_source(source: &ModelSource, up: Option<UpAxis>) -> Result<(Mesh, bool), AnimError> {
        match source {
            ModelSource::File(path) => {
                let loaded = load_model_file(path, up.map(UpAxis::as_str))?;
                let prepped = prepare(&loaded, true, 0.0)?;
                Ok((prepped, true))
            }
            ModelSource::Preset(name) => {
                let (factory, on_floor) = get_preset(name).ok_or_else(|| {
                    AnimError::InvalidOption(format!("unknown model preset {name:?}"))
                })?;
                let prepped = prepare(&factory(), on_floor, 0.0)?;
                Ok((prepped, on_floor))
            }
        }
    }

    fn load_cached_source(&mut self, source: &ModelSource) -> Result<(Arc<Mesh>, bool), AnimError> {
        if let Some(pos) = self.mesh_cache.iter().position(|(s, _, _)| s == source) {
            let entry = self.mesh_cache.remove(pos);
            let res = (Arc::clone(&entry.1), entry.2);
            self.mesh_cache.push(entry);
            return Ok(res);
        }
        let (mesh, on_floor) = Self::load_source(source, self.up)?;
        let mesh = Arc::new(mesh);
        self.mesh_cache
            .push((source.clone(), Arc::clone(&mesh), on_floor));
        if self.mesh_cache.len() > MAX_CACHED_MESHES {
            self.mesh_cache.remove(0);
        }
        Ok((mesh, on_floor))
    }

    fn next_model(&mut self) {
        if self.sources.is_empty() {
            return;
        }
        let mut idx = (self.index + 1) % self.sources.len();
        loop {
            let Some(source) = self.sources.get(idx).cloned() else {
                return;
            };
            match self.load_cached_source(&source) {
                Ok((mesh, on_floor)) => {
                    self.index = idx;
                    self.source = source;
                    self.model_gen = self.model_gen.wrapping_add(1);
                    self.mesh = mesh;
                    self.on_floor = on_floor;
                    self.yaw = 0;
                    return;
                }
                Err(exc) => {
                    let msg = format!("Skipped {}: {exc}", source.display_name());
                    self.message = terminal_label(&msg);
                    self.message_until = self.last_t + 3.0;
                    self.sources.remove(idx);
                    if self.sources.is_empty() {
                        self.index = 0;
                        return;
                    }
                    idx %= self.sources.len();
                }
            }
        }
    }

    fn draw_hud(
        &mut self,
        surf: &mut Surface,
        flow: &Flow,
        mode: RenderMode,
        t: f64,
        size: (usize, usize),
    ) {
        let (cols, rows) = (surf.cols, surf.rows);
        surf.clear_row(0);
        surf.clear_row(rows - 1);

        let status_key = (self.paused, mode, surf.truecolor, size);
        if self.hud.status_key != Some(status_key) {
            self.hud.status.clear();
            if self.paused {
                self.hud.status.push_str("PAUSED");
            } else if mode == RenderMode::Pixels {
                let _ = write!(&mut self.hud.status, "HD {}×{}", size.0, size.1);
            } else if mode == RenderMode::Braille {
                self.hud.status.push_str("BRAILLE");
            } else if mode == RenderMode::Glyph {
                self.hud.status.push_str("GLYPH");
            } else if surf.truecolor {
                self.hud.status.push_str("TRUECOLOR");
            } else {
                self.hud.status.push_str("HALF-BLOCK");
            }
            self.hud.status_chars = self.hud.status.chars().count();
            self.hud.status_key = Some(status_key);
        }

        surf.draw_text(1, 0, "WIND TUNNEL", Some(LIGHT), None, 1);
        let status_len = self.hud.status_chars;
        surf.draw_text(
            cols as i32 - status_len as i32 - 1,
            0,
            &self.hud.status,
            Some(MUTED),
            None,
            0,
        );

        if self.hud.name_key != Some(self.model_gen) {
            self.hud.name.clear();
            if matches!(&self.source, ModelSource::Preset(s) if s == "wing") {
                self.hud.name.push_str("NACA 4417");
            } else {
                for c in self.mesh.name.chars() {
                    if is_wide_or_combining_or_control(c) {
                        self.hud.name.push('?');
                    } else {
                        for uc in c.to_uppercase() {
                            self.hud.name.push(uc);
                        }
                    }
                }
            }
            self.hud.name_key = Some(self.model_gen);
        }
        let max_name = cols.saturating_sub(17 + status_len);
        let name_trunc = truncate_chars(&self.hud.name, max_name);
        let name_color = self.surface_lut[self.surface_lut.len().saturating_sub(3)];
        surf.draw_text(15, 0, name_trunc, Some(name_color), None, 1);

        let y = (rows - 1) as i32;
        let show_area = cols >= 90;
        let metrics_key = (flow.cd.to_bits(), self.yaw, show_area, flow.a_ref.to_bits());
        if self.hud.metrics_key != Some(metrics_key) {
            self.hud.metrics.clear();
            let _ = write!(
                &mut self.hud.metrics,
                "Cd~ {:.2}  ·  {:03}°",
                flow.cd, self.yaw
            );
            if show_area {
                let _ = write!(&mut self.hud.metrics, "  ·  A {:.3}", flow.a_ref);
            }
            self.hud.metrics_chars = self.hud.metrics.chars().count();
            self.hud.metrics_key = Some(metrics_key);
        }
        let metrics_len = self.hud.metrics_chars as i32;
        let right = cols as i32 - 1 - metrics_len;
        surf.draw_text(right, y, &self.hud.metrics, Some(LIGHT), None, 1);

        if !self.message.is_empty() && t < self.message_until {
            let max_msg = (right - 2).max(0) as usize;
            let msg_trunc = truncate_chars(&self.message, max_msg);
            surf.draw_text(
                1,
                y,
                msg_trunc,
                Some(*self.surface_lut.last().unwrap_or(&LIGHT)),
                None,
                0,
            );
            return;
        }

        let levels = if cols >= 65 { 16 } else { 6 };
        surf.draw_text(1, y, "Cp -1.2", Some(MUTED), None, 0);
        for j in 0..levels {
            let lut_idx = j * (self.surface_lut.len() - 1) / (levels - 1);
            surf.set_glyph((9 + j) as i32, y, '█', Some(self.surface_lut[lut_idx]), 0);
        }
        surf.draw_text((10 + levels) as i32, y, "+1.0", Some(MUTED), None, 0);

        for hint in [
            "↑↓←→ orbit  [ ] yaw  +/- zoom  m model  r render  Space pause",
            "m model  r render  Space pause",
            "m model  r render",
        ] {
            if (16 + levels + hint.chars().count()) as i32 <= right {
                surf.draw_text((16 + levels) as i32, y, hint, Some(MUTED), None, 2);
                break;
            }
        }
    }
}

impl Animation for Tunnel {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        if !self.paused {
            self.motion_t += (t - self.last_t).max(0.0);
        }
        self.last_t = t;

        if surf.cols < 40 || surf.rows < 12 {
            if let Some(ref mut canvas) = self.canvas {
                if surf.is_preview {
                    canvas.clear();
                } else if canvas.has_live() {
                    canvas.clear_into(surf.graphics_buf_mut());
                    surf.set_graphics_cleanup(&[]);
                }
            }
            self.view = None;
            surf.clear_back(None);
            surf.draw_text(
                1,
                (surf.rows / 2) as i32,
                "Wind tunnel: use ≥40×12 cells",
                Some(MUTED),
                None,
                0,
            );
            return;
        }

        let mode = if surf.no_color {
            RenderMode::Braille
        } else if surf.is_preview && self.mode == RenderMode::Pixels {
            RenderMode::Glyph
        } else {
            self.mode
        };

        if surf.is_preview {
            if let Some(ref mut canvas) = self.canvas {
                if canvas.has_live() {
                    canvas.clear();
                }
            }
        }

        let size = if mode == RenderMode::Pixels {
            if let Some((ep, c, r, sz)) = self.cached_px_size {
                if ep == surf.resize_epoch && c == surf.cols && r == surf.rows {
                    sz
                } else {
                    let sz = kitty::pixel_size(surf.cols, surf.rows);
                    self.cached_px_size = Some((surf.resize_epoch, surf.cols, surf.rows, sz));
                    sz
                }
            } else {
                let sz = kitty::pixel_size(surf.cols, surf.rows);
                self.cached_px_size = Some((surf.resize_epoch, surf.cols, surf.rows, sz));
                sz
            }
        } else {
            (surf.cols, surf.rows)
        };
        let view_key: ViewKey = (
            size,
            self.az.to_bits(),
            self.el.to_bits(),
            self.zoom.to_bits(),
            mode,
            self.model_gen,
            self.yaw,
        );

        let (mesh, flow) = if let Some(pos) = self
            .flows
            .iter()
            .position(|(k, _)| k.0 == self.source && k.1 == self.yaw)
        {
            let entry = self.flows.remove(pos);
            let pair = (Arc::clone(&entry.1 .0), Arc::clone(&entry.1 .1));
            self.flows.push(entry);
            pair
        } else {
            let mesh = if self.yaw != 0 {
                Arc::new(
                    prepare(&self.mesh, self.on_floor, self.yaw as f64)
                        .unwrap_or_else(|_| (*self.mesh).clone()),
                )
            } else {
                Arc::clone(&self.mesh)
            };
            let flow = Arc::new(build_flow(&mesh));
            self.flows.push((
                (self.source.clone(), self.yaw),
                (Arc::clone(&mesh), Arc::clone(&flow)),
            ));
            if self.flows.len() > MAX_CACHED_FLOWS {
                self.flows.remove(0);
            }
            (mesh, flow)
        };

        if self.view.is_none() || self.view_key != Some(view_key) {
            if mode == RenderMode::Pixels {
                if let Some(ActiveView::Pixels(ref mut pv)) = self.view {
                    pv.rebuild(
                        &mesh,
                        &flow,
                        size.0,
                        size.1,
                        self.az,
                        self.el,
                        self.zoom,
                        &self.surface_lut,
                        &self.stream_lut,
                        self.frame,
                    );
                } else {
                    self.view = Some(ActiveView::Pixels(PixelView::new(
                        &mesh,
                        &flow,
                        size.0,
                        size.1,
                        self.az,
                        self.el,
                        self.zoom,
                        &self.surface_lut,
                        &self.stream_lut,
                        self.frame,
                    )));
                }
                surf.clear_back(None);
            } else if mode == RenderMode::Glyph {
                self.view = Some(ActiveView::Glyph(GlyphView::new(
                    &mesh,
                    &flow,
                    size.0,
                    size.1,
                    self.az,
                    self.el,
                    self.zoom,
                    &self.surface_lut,
                    &self.stream_lut,
                    self.frame,
                )));
            } else {
                self.view = Some(ActiveView::Text(View::new(
                    &mesh,
                    &flow,
                    size.0,
                    size.1,
                    self.az,
                    self.el,
                    self.zoom,
                    mode.as_str(),
                    &self.surface_lut,
                    &self.stream_lut,
                    self.frame,
                )));
            }
            self.view_key = Some(view_key);
        }

        match self.view.as_mut() {
            Some(ActiveView::Pixels(pv)) => {
                if let Some(ref mut canvas) = self.canvas {
                    if surf.resize_epoch != self.resize_epoch {
                        self.resize_epoch = surf.resize_epoch;
                        canvas.invalidate();
                    }
                    let (cols, rows) = (surf.cols, surf.rows);
                    let buf = surf.graphics_buf_mut();
                    let before = buf.len();
                    canvas.update_into(pv, self.motion_t, cols, rows, buf);
                    if buf.len() > before {
                        surf.set_graphics_cleanup(canvas.cleanup_bytes());
                    }
                }
            }
            Some(ActiveView::Text(tv)) => {
                if let Some(ref mut canvas) = self.canvas {
                    if !surf.is_preview && canvas.has_live() {
                        canvas.clear_into(surf.graphics_buf_mut());
                        surf.set_graphics_cleanup(&[]);
                    }
                }
                tv.write(surf, self.motion_t);
            }
            Some(ActiveView::Glyph(gv)) => {
                if let Some(ref mut canvas) = self.canvas {
                    if !surf.is_preview && canvas.has_live() {
                        canvas.clear_into(surf.graphics_buf_mut());
                        surf.set_graphics_cleanup(&[]);
                    }
                }
                gv.write(surf, self.motion_t);
            }
            None => {}
        }

        self.draw_hud(surf, &flow, mode, t, size);
    }

    fn on_key(&mut self, key: KeyEvent) -> Option<KeyAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return None;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => None,
            KeyCode::Left => {
                self.az = (self.az - 15.0).rem_euclid(360.0);
                Some(KeyAction::Handled)
            }
            KeyCode::Right => {
                self.az = (self.az + 15.0).rem_euclid(360.0);
                Some(KeyAction::Handled)
            }
            KeyCode::Up => {
                self.el = (self.el + 8.0).min(60.0);
                Some(KeyAction::Handled)
            }
            KeyCode::Down => {
                self.el = (self.el - 8.0).max(2.0);
                Some(KeyAction::Handled)
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.zoom = (self.zoom * 1.15).clamp(0.5, 2.5);
                Some(KeyAction::Handled)
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                self.zoom = (self.zoom / 1.15).clamp(0.5, 2.5);
                Some(KeyAction::Handled)
            }
            KeyCode::Char('[') => {
                self.yaw = (self.yaw - 90).rem_euclid(360);
                Some(KeyAction::Handled)
            }
            KeyCode::Char(']') => {
                self.yaw = (self.yaw + 90).rem_euclid(360);
                Some(KeyAction::Handled)
            }
            KeyCode::Char('m') | KeyCode::Char('M') => {
                self.next_model();
                Some(KeyAction::Handled)
            }
            KeyCode::Char('r') | KeyCode::Char('R') => {
                if let Some(pos) = self.modes.iter().position(|&m| m == self.mode) {
                    self.mode = self.modes[(pos + 1) % self.modes.len()];
                }
                Some(KeyAction::Handled)
            }
            KeyCode::Char(' ') => {
                self.paused = !self.paused;
                Some(KeyAction::Handled)
            }
            _ => None,
        }
    }
}

pub fn build(palette: &str, opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let tunnel = Tunnel::new(
        palette,
        opts.model.as_deref(),
        opts.render.unwrap_or_default(),
        opts.up,
    )?;
    Ok(Box::new(tunnel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, KeyModifiers};

    #[test]
    fn presets_and_render_modes_work() {
        for preset in PRESET_NAMES {
            for pal in META.palettes {
                for mode in [
                    RenderMode::Glyph,
                    RenderMode::Halfblock,
                    RenderMode::Braille,
                ] {
                    let opts = AirflowOpts {
                        model: Some(preset.to_string()),
                        render: Some(mode),
                        up: None,
                    };
                    let mut anim = build(pal, &opts).expect("build preset");
                    let mut surf = Surface::new(80, 24);
                    surf.is_preview = true;
                    anim.render(&mut surf, 0.0, 0.016);
                    anim.render(&mut surf, 0.5, 0.016);
                }
            }
        }
    }

    #[test]
    fn pixel_view_renders_and_overlays() {
        let (factory, on_floor) = get_preset("wing").unwrap();
        let mesh = Arc::new(prepare(&factory(), on_floor, 0.0).unwrap());
        let flow = Arc::new(build_flow(&mesh));
        let surface_lut = build_oklab_lut(&CFD_SURFACE, 64);
        let stream_lut = build_oklab_lut(&CFD_STREAM, 64);
        let mut pv = PixelView::new(
            &mesh,
            &flow,
            320,
            180,
            DEFAULT_AZ,
            DEFAULT_EL,
            DEFAULT_ZOOM,
            &surface_lut,
            &stream_lut,
            CFD_FRAME,
        );
        assert_eq!(pv.rgba.len(), 320 * 180 * 4);
        let ov0 = pv.overlay(0.0).to_vec();
        assert_eq!(ov0.len(), pv.ov_width * pv.ov_height * 4);
        let ov1 = pv.overlay(0.4).to_vec();
        assert_ne!(ov0, ov1);
    }

    #[test]
    fn key_controls_handle_navigation_and_leave_quit() {
        let opts = AirflowOpts {
            model: Some("wing".to_string()),
            render: Some(RenderMode::Halfblock),
            up: None,
        };
        let mut anim = build("cfd", &opts).unwrap();
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
            Some(KeyAction::Handled)
        );
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE)),
            Some(KeyAction::Handled)
        );
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Char(']'), KeyModifiers::NONE)),
            Some(KeyAction::Handled)
        );
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)),
            Some(KeyAction::Handled)
        );
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            None
        );
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            None
        );
        assert_eq!(
            anim.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            None
        );
    }

    #[test]
    #[ignore]
    fn bench_wind_tunnel_perf() {
        use std::time::Instant;
        let (factory, on_floor) = get_preset("wing").unwrap();
        let mesh = Arc::new(prepare(&factory(), on_floor, 0.0).unwrap());
        let flow = Arc::new(build_flow(&mesh));
        let surface_lut = build_oklab_lut(&CFD_SURFACE, 64);
        let stream_lut = build_oklab_lut(&CFD_STREAM, 64);

        // 1. Arrow keypress (PixelView rebuild) at 1280x720
        let t0 = Instant::now();
        let mut pv = PixelView::new(
            &mesh,
            &flow,
            1280,
            720,
            DEFAULT_AZ,
            DEFAULT_EL,
            DEFAULT_ZOOM,
            &surface_lut,
            &stream_lut,
            CFD_FRAME,
        );
        let first_pv = t0.elapsed();
        let mut az = DEFAULT_AZ;
        let t0 = Instant::now();
        for _ in 0..10 {
            az = (az + 15.0).rem_euclid(360.0);
            pv.rebuild(
                &mesh,
                &flow,
                1280,
                720,
                az,
                DEFAULT_EL,
                DEFAULT_ZOOM,
                &surface_lut,
                &stream_lut,
                CFD_FRAME,
            );
        }
        let arrow_1280 = t0.elapsed() / 10;

        // 2. Kitty overlay encode at 1280x720 (60 frames)
        let mut canvas = KittyCanvas::new();
        let mut out = Vec::new();
        canvas.update_into(&mut pv, 0.0, 140, 42, &mut out);
        let mut total_bytes = 0usize;
        let t0 = Instant::now();
        for i in 1..=60 {
            out.clear();
            canvas.update_into(&mut pv, i as f64 * (1.0 / 60.0), 140, 42, &mut out);
            total_bytes += out.len();
        }
        let kitty_ov = t0.elapsed() / 60;

        // 3. Tunnel keypresses (m cycle & ] yaw) in Pixels mode (720x396)
        let mut tunnel = Tunnel::new("cfd", Some("wing"), RenderMode::Halfblock, None).unwrap();
        tunnel.canvas = Some(KittyCanvas::new());
        tunnel.mode = RenderMode::Pixels;
        let mut surf = Surface::new(80, 24);
        tunnel.render(&mut surf, 0.0, 0.016);

        // Arrow keypress through Tunnel::render
        let t0 = Instant::now();
        for i in 1..=10 {
            tunnel.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
            tunnel.render(&mut surf, i as f64 * 0.05, 0.016);
        }
        let arrow_tunnel = t0.elapsed() / 10;

        // ']' yaw keypress (4 cold, then 4 repeat)
        let t0 = Instant::now();
        for i in 0..4 {
            tunnel.on_key(KeyEvent::new(KeyCode::Char(']'), KeyModifiers::NONE));
            tunnel.render(&mut surf, 1.0 + i as f64 * 0.05, 0.016);
        }
        let yaw_cold = t0.elapsed() / 4;
        let t0 = Instant::now();
        for i in 0..4 {
            tunnel.on_key(KeyEvent::new(KeyCode::Char(']'), KeyModifiers::NONE));
            tunnel.render(&mut surf, 2.0 + i as f64 * 0.05, 0.016);
        }
        let yaw_warm = t0.elapsed() / 4;

        // 'm' model cycle (4 cold, then 4 repeat)
        let t0 = Instant::now();
        for i in 0..4 {
            tunnel.on_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
            tunnel.render(&mut surf, 3.0 + i as f64 * 0.05, 0.016);
        }
        let m_cold = t0.elapsed() / 4;
        let t0 = Instant::now();
        for i in 0..4 {
            tunnel.on_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
            tunnel.render(&mut surf, 4.0 + i as f64 * 0.05, 0.016);
        }
        let m_warm = t0.elapsed() / 4;

        eprintln!("BENCH_AFTER first_pv_1280={:.2}ms arrow_1280={:.2}ms kitty_ov_1280={:.2}ms ({}B/f) arrow_720={:.2}ms yaw_cold={:.2}ms yaw_warm={:.2}ms m_cold={:.2}ms m_warm={:.2}ms",
            first_pv.as_secs_f64() * 1e3,
            arrow_1280.as_secs_f64() * 1e3,
            kitty_ov.as_secs_f64() * 1e3,
            total_bytes / 60,
            arrow_tunnel.as_secs_f64() * 1e3,
            yaw_cold.as_secs_f64() * 1e3,
            yaw_warm.as_secs_f64() * 1e3,
            m_cold.as_secs_f64() * 1e3,
            m_warm.as_secs_f64() * 1e3,
        );
    }

    #[test]
    fn empty_sources_does_not_panic() {
        let mut tunnel = Tunnel::new("cfd", Some("wing"), RenderMode::Halfblock, None).unwrap();
        tunnel.sources = vec![ModelSource::File(PathBuf::from(
            "/nonexistent/wind_tunnel_missing_model_12345.obj",
        ))];
        tunnel.index = 0;
        tunnel.next_model();
        assert!(tunnel.sources.is_empty());
        let mut surf = Surface::new(80, 24);
        tunnel.render(&mut surf, 0.0, 0.016);
        tunnel.next_model();
        tunnel.render(&mut surf, 0.5, 0.016);
    }

    #[test]
    fn kitty_skips_unchanged_overlay_and_reuses_buffers() {
        let (factory, on_floor) = get_preset("wing").unwrap();
        let mesh = Arc::new(prepare(&factory(), on_floor, 0.0).unwrap());
        let flow = Arc::new(build_flow(&mesh));
        let surface_lut = build_oklab_lut(&CFD_SURFACE, 64);
        let stream_lut = build_oklab_lut(&CFD_STREAM, 64);
        let mut pv = PixelView::new(
            &mesh,
            &flow,
            320,
            180,
            DEFAULT_AZ,
            DEFAULT_EL,
            DEFAULT_ZOOM,
            &surface_lut,
            &stream_lut,
            CFD_FRAME,
        );
        let mut canvas = KittyCanvas::new();
        let mut out = Vec::new();
        canvas.update_into(&mut pv, 0.0, 80, 24, &mut out);
        assert!(!out.is_empty());
        assert!(canvas.has_live());
        // Same timestamp -> skipped
        out.clear();
        canvas.update_into(&mut pv, 0.0, 80, 24, &mut out);
        assert!(out.is_empty());
        // Tiny dt below 60 fps cap -> skipped
        out.clear();
        canvas.update_into(&mut pv, 0.001, 80, 24, &mut out);
        assert!(out.is_empty());
        // Later timestamp -> emits overlay
        out.clear();
        canvas.update_into(&mut pv, 0.25, 80, 24, &mut out);
        assert!(!out.is_empty());
        // Cleanup bytes are non-empty while live, empty after clear
        assert!(!canvas.cleanup_bytes().is_empty());
        out.clear();
        canvas.clear_into(&mut out);
        assert!(!out.is_empty());
        assert!(!canvas.has_live());
        assert!(canvas.cleanup_bytes().is_empty());
    }

    #[test]
    fn text_mode_size_time_and_resize_sweep() {
        let opts = AirflowOpts {
            model: Some("wing".to_string()),
            render: Some(RenderMode::Halfblock),
            up: None,
        };
        let mut anim = build("cfd", &opts).unwrap();
        for (cols, rows) in [(1, 1), (39, 11), (40, 12), (80, 24), (200, 60)] {
            let mut surf = Surface::new(cols, rows);
            for t in [0.0, 3600.0, 1e7] {
                anim.render(&mut surf, t, 0.016);
            }
        }
        // Resize after run
        let mut surf = Surface::new(80, 24);
        anim.render(&mut surf, 600.0, 0.016);
        surf.resize(200, 60);
        for i in 1..=10 {
            anim.render(&mut surf, 600.0 + i as f64 * 0.016, 0.016);
        }
    }
}
