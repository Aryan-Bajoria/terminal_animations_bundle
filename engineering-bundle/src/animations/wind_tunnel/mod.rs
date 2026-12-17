pub mod camera;
pub mod field;
pub mod kitty;
pub mod mesh;
pub mod native;
pub mod raster;

use std::env;
use std::path::PathBuf;
use std::sync::Arc;

use anim_core::{
    build_oklab_lut, clamp, py_mod_f64, py_mod_i32, AirflowOpts, Animation, AnimationMeta,
    KeyAction, Rgb, Surface,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use camera::{DEFAULT_AZ, DEFAULT_EL, DEFAULT_ZOOM};
use field::{build_flow, Flow};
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

const RENDER_MODES: [&str; 4] = ["auto", "pixels", "halfblock", "braille"];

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

enum ActiveView {
    Pixels(PixelView),
    Text(View),
}

type ViewKey = ((usize, usize), u64, u64, u64, &'static str, (ModelSource, i32));

struct Tunnel {
    canvas: Option<KittyCanvas>,
    resize_epoch: u64,
    modes: Vec<&'static str>,
    surface_lut: Vec<Rgb>,
    stream_lut: Vec<Rgb>,
    frame: Rgb,
    mode: &'static str,
    up: Option<String>,
    sources: Vec<ModelSource>,
    index: usize,
    mesh: Arc<Mesh>,
    on_floor: bool,
    az: f64,
    el: f64,
    zoom: f64,
    yaw: i32,
    view: Option<ActiveView>,
    view_key: Option<ViewKey>,
    flows: Vec<((ModelSource, i32), (Arc<Mesh>, Arc<Flow>))>,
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
        render_mode: &str,
        up: Option<&str>,
    ) -> Result<Self, String> {
        if !RENDER_MODES.contains(&render_mode) {
            return Err(format!(
                "unknown render mode {render_mode:?} (use {})",
                RENDER_MODES.join(", ")
            ));
        }
        let canvas = if kitty::available() {
            Some(KittyCanvas::new())
        } else {
            None
        };
        if render_mode == "pixels" && canvas.is_none() {
            return Err(
                "native pixels require a Kitty-graphics terminal with color enabled; use --render halfblock or braille"
                    .to_string(),
            );
        }
        let modes: Vec<&'static str> = if canvas.is_some() {
            vec!["pixels", "halfblock", "braille"]
        } else {
            vec!["halfblock", "braille"]
        };
        let (surface, stream, frame) = palette_defs(palette);
        let surface_lut = build_oklab_lut(surface, 64);
        let stream_lut = build_oklab_lut(stream, 64);
        let mode = if render_mode == "auto" {
            modes[0]
        } else {
            RENDER_MODES
                .iter()
                .copied()
                .find(|&m| m == render_mode)
                .unwrap_or(modes[0])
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

        let up_owned = up.map(|s| s.to_string());
        let (mesh, on_floor) = Self::load_source(&source, up_owned.as_deref())?;
        if !sources.contains(&source) {
            sources.push(source.clone());
        }
        let index = sources.iter().position(|s| s == &source).unwrap_or(0);

        Ok(Self {
            canvas,
            resize_epoch: 0,
            modes,
            surface_lut,
            stream_lut,
            frame,
            mode,
            up: up_owned,
            sources,
            index,
            mesh: Arc::new(mesh),
            on_floor,
            az: DEFAULT_AZ,
            el: DEFAULT_EL,
            zoom: DEFAULT_ZOOM,
            yaw: 0,
            view: None,
            view_key: None,
            flows: Vec::new(),
            message: String::new(),
            message_until: 0.0,
            last_t: 0.0,
            motion_t: 0.0,
            paused: false,
        })
    }

    fn load_source(source: &ModelSource, up: Option<&str>) -> Result<(Mesh, bool), String> {
        match source {
            ModelSource::File(path) => {
                let loaded = load_model_file(path, up)?;
                let prepped = prepare(&loaded, true, 0.0)?;
                Ok((prepped, true))
            }
            ModelSource::Preset(name) => {
                let (factory, on_floor) = get_preset(name)
                    .ok_or_else(|| format!("unknown model preset {name:?}"))?;
                let prepped = prepare(&factory(), on_floor, 0.0)?;
                Ok((prepped, on_floor))
            }
        }
    }

    fn next_model(&mut self) {
        if self.sources.is_empty() {
            return;
        }
        let mut idx = (self.index + 1) % self.sources.len();
        loop {
            let source = self.sources[idx].clone();
            match Self::load_source(&source, self.up.as_deref()) {
                Ok((mesh, on_floor)) => {
                    if let ModelSource::File(_) = source {
                        self.flows.retain(|(k, _)| k.0 != source);
                    }
                    self.index = idx;
                    self.mesh = Arc::new(mesh);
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
                        return;
                    }
                    idx %= self.sources.len();
                }
            }
        }
    }

    fn draw_hud(
        &self,
        surf: &mut Surface,
        flow: &Flow,
        mode: &str,
        t: f64,
        size: (usize, usize),
    ) {
        let (cols, rows) = (surf.cols, surf.rows);
        surf.clear_row(0);
        surf.clear_row(rows - 1);

        let status = if self.paused {
            "PAUSED".to_string()
        } else if mode == "pixels" {
            format!("HD {}×{}", size.0, size.1)
        } else if mode == "braille" {
            "BRAILLE".to_string()
        } else if surf.truecolor {
            "TRUECOLOR".to_string()
        } else {
            "HALF-BLOCK".to_string()
        };

        surf.draw_text(1, 0, "WIND TUNNEL", Some(LIGHT), None, 1);
        let status_len = status.chars().count();
        surf.draw_text(
            cols as i32 - status_len as i32 - 1,
            0,
            &status,
            Some(MUTED),
            None,
            0,
        );

        let name = if matches!(&self.sources[self.index], ModelSource::Preset(s) if s == "wing") {
            "NACA 4417".to_string()
        } else {
            terminal_label(&self.mesh.name).to_uppercase()
        };
        let max_name = cols.saturating_sub(17 + status_len);
        let name_trunc: String = name.chars().take(max_name).collect();
        let name_color = self.surface_lut[self.surface_lut.len().saturating_sub(3)];
        surf.draw_text(15, 0, &name_trunc, Some(name_color), None, 1);

        let y = (rows - 1) as i32;
        let mut metrics = format!("Cd~ {:.2}  ·  {:03}°", flow.cd, self.yaw);
        if cols >= 90 {
            metrics.push_str(&format!("  ·  A {:.3}", flow.a_ref));
        }
        let metrics_len = metrics.chars().count() as i32;
        let right = cols as i32 - 1 - metrics_len;
        surf.draw_text(right, y, &metrics, Some(LIGHT), None, 1);

        if !self.message.is_empty() && t < self.message_until {
            let max_msg = (right - 2).max(0) as usize;
            let msg_trunc: String = self.message.chars().take(max_msg).collect();
            surf.draw_text(
                1,
                y,
                &msg_trunc,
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
                } else {
                    surf.set_graphics(canvas.clear(), Vec::new());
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

        let flow_key = (self.sources[self.index].clone(), self.yaw);
        let mode = if surf.no_color {
            "braille"
        } else if surf.is_preview && self.mode == "pixels" {
            "halfblock"
        } else {
            self.mode
        };

        if surf.is_preview {
            if let Some(ref mut canvas) = self.canvas {
                canvas.clear();
            }
        }

        let size = if mode == "pixels" {
            kitty::pixel_size(libc::STDOUT_FILENO, surf.cols, surf.rows)
        } else {
            (surf.cols, surf.rows)
        };
        let view_key: ViewKey = (
            size,
            self.az.to_bits(),
            self.el.to_bits(),
            self.zoom.to_bits(),
            mode,
            flow_key.clone(),
        );

        let (mesh, flow) = if let Some(pos) = self.flows.iter().position(|(k, _)| k == &flow_key) {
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
            self.flows
                .push((flow_key, (Arc::clone(&mesh), Arc::clone(&flow))));
            if self.flows.len() > 4 {
                self.flows.remove(0);
            }
            (mesh, flow)
        };

        if self.view.is_none() || self.view_key.as_ref() != Some(&view_key) {
            if mode == "pixels" {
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
                surf.clear_back(None);
            } else {
                self.view = Some(ActiveView::Text(View::new(
                    &mesh,
                    &flow,
                    size.0,
                    size.1,
                    self.az,
                    self.el,
                    self.zoom,
                    mode,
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
                    let frame = canvas.update(pv, self.motion_t, surf.cols, surf.rows);
                    if !frame.is_empty() {
                        surf.set_graphics(frame, canvas.cleanup());
                    }
                }
            }
            Some(ActiveView::Text(tv)) => {
                if let Some(ref mut canvas) = self.canvas {
                    if !surf.is_preview && !canvas.cleanup().is_empty() {
                        surf.set_graphics(canvas.clear(), Vec::new());
                    }
                }
                tv.write(surf, self.motion_t);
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
                self.az = py_mod_f64(self.az - 15.0, 360.0);
                Some(KeyAction::Handled)
            }
            KeyCode::Right => {
                self.az = py_mod_f64(self.az + 15.0, 360.0);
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
                self.zoom = clamp(self.zoom * 1.15, 0.5, 2.5);
                Some(KeyAction::Handled)
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                self.zoom = clamp(self.zoom / 1.15, 0.5, 2.5);
                Some(KeyAction::Handled)
            }
            KeyCode::Char('[') => {
                self.yaw = py_mod_i32(self.yaw - 90, 360);
                Some(KeyAction::Handled)
            }
            KeyCode::Char(']') => {
                self.yaw = py_mod_i32(self.yaw + 90, 360);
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

pub fn build(palette: &str, opts: &AirflowOpts) -> Result<Box<dyn Animation>, String> {
    let tunnel = Tunnel::new(
        palette,
        opts.model.as_deref(),
        opts.render.as_deref().unwrap_or("auto"),
        opts.up.as_deref(),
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
                for mode in ["halfblock", "braille"] {
                    let opts = AirflowOpts {
                        model: Some(preset.to_string()),
                        render: Some(mode.to_string()),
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
            render: Some("halfblock".to_string()),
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
}
