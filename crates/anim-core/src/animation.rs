use crate::color::Rgb;
use crate::surface::Surface;
use crossterm::event::KeyEvent;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyAction {
    Quit,
    Next,
    Prev,
    Handled,
}

pub trait Animation: Send {
    fn render(&mut self, surf: &mut Surface, t: f64, dt: f64);

    fn on_key(&mut self, _key: KeyEvent) -> Option<KeyAction> {
        None
    }
}

#[derive(Clone, Default, Debug)]
pub struct AirflowOpts {
    pub model: Option<String>,
    pub render: Option<String>,
    pub up: Option<String>,
}

pub type BuildAnimationFn = fn(palette: &str, opts: &AirflowOpts) -> Result<Box<dyn Animation>, String>;

#[derive(Clone, Copy)]
pub struct AnimationMeta {
    pub slug: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub modality: &'static str,
    pub bundle: &'static str,
    pub palettes: &'static [&'static str],
    pub palette_swatches: &'static [[Rgb; 3]],
    pub controls_hint: &'static str,
    pub build: BuildAnimationFn,
}

impl AnimationMeta {
    pub fn default_palette(&self) -> &'static str {
        self.palettes.first().copied().unwrap_or("")
    }
}
