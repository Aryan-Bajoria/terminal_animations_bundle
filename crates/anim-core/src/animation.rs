use crate::color::Rgb;
use crate::surface::Surface;
use clap::ValueEnum;
use crossterm::event::KeyEvent;
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyAction {
    Quit,
    Next,
    Prev,
    Handled,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AnimError {
    InvalidOption(String),
    LoadFailed(String),
}

impl fmt::Display for AnimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOption(msg) | Self::LoadFailed(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for AnimError {}

impl From<String> for AnimError {
    fn from(msg: String) -> Self {
        Self::LoadFailed(msg)
    }
}

impl From<&str> for AnimError {
    fn from(msg: &str) -> Self {
        Self::LoadFailed(msg.to_owned())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, ValueEnum)]
pub enum RenderMode {
    #[default]
    Auto,
    Pixels,
    Glyph,
    Halfblock,
    Braille,
}

impl RenderMode {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Pixels,
        Self::Glyph,
        Self::Halfblock,
        Self::Braille,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Pixels => "pixels",
            Self::Glyph => "glyph",
            Self::Halfblock => "halfblock",
            Self::Braille => "braille",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Pixels,
            Self::Pixels => Self::Glyph,
            Self::Glyph => Self::Halfblock,
            Self::Halfblock => Self::Braille,
            Self::Braille => Self::Auto,
        }
    }
}

impl fmt::Display for RenderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RenderMode {
    type Err = AnimError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "pixels" => Ok(Self::Pixels),
            "glyph" => Ok(Self::Glyph),
            "halfblock" => Ok(Self::Halfblock),
            "braille" => Ok(Self::Braille),
            other => Err(AnimError::InvalidOption(format!(
                "invalid --render mode {other:?} (expected auto, pixels, glyph, halfblock, or braille)"
            ))),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum UpAxis {
    Y,
    Z,
}

impl UpAxis {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}

impl fmt::Display for UpAxis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UpAxis {
    type Err = AnimError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "y" => Ok(Self::Y),
            "z" => Ok(Self::Z),
            other => Err(AnimError::InvalidOption(format!(
                "invalid --up axis {other:?} (expected y or z)"
            ))),
        }
    }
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
    pub render: Option<RenderMode>,
    pub up: Option<UpAxis>,
}

impl AirflowOpts {
    pub fn has_any(&self) -> bool {
        self.model.is_some() || self.render.is_some() || self.up.is_some()
    }
}

pub type BuildAnimationFn =
    fn(palette: &str, opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError>;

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
