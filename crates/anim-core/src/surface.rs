use crate::color::{to_ratatui_color, ColorMode, Rgb};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color as RatatuiColor, Modifier},
    widgets::Widget,
};

pub const ATTR_NORMAL: u8 = 0;
pub const ATTR_BOLD: u8 = 1;
pub const ATTR_DIM: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AnimCell {
    pub glyph: char,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    /// Bitmask using [`ATTR_NORMAL`], [`ATTR_BOLD`], and [`ATTR_DIM`].
    pub attrs: u8,
}

pub const EMPTY_CELL: AnimCell = AnimCell {
    glyph: ' ',
    fg: None,
    bg: None,
    attrs: 0,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoxStyle {
    Single,
    Double,
    Rounded,
}

impl BoxStyle {
    fn chars(self) -> (char, char, char, char, char, char) {
        match self {
            BoxStyle::Single => ('┌', '┐', '└', '┘', '─', '│'),
            BoxStyle::Double => ('╔', '╗', '╚', '╝', '═', '║'),
            BoxStyle::Rounded => ('╭', '╮', '╰', '╯', '─', '│'),
        }
    }
}

pub struct Surface {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<AnimCell>,
    pub color_mode: ColorMode,
    pub no_color: bool,
    pub truecolor: bool,
    pub is_preview: bool,
    pub resize_epoch: u64,
    graphics: Vec<u8>,
    graphics_cleanup: Vec<u8>,
    cleanup_dirty: bool,
}

impl Surface {
    pub fn new(cols: usize, rows: usize) -> Self {
        let color_mode = ColorMode::detect();
        let no_color = color_mode == ColorMode::NoColor;
        let truecolor = color_mode == ColorMode::TrueColor;
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            cols,
            rows,
            cells: vec![EMPTY_CELL; cols * rows],
            color_mode,
            no_color,
            truecolor,
            is_preview: false,
            resize_epoch: 1,
            graphics: Vec::new(),
            graphics_cleanup: Vec::new(),
            cleanup_dirty: false,
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if cols != self.cols || rows != self.rows {
            self.cols = cols;
            self.rows = rows;
            self.cells.resize(cols * rows, EMPTY_CELL);
            self.cells.fill(EMPTY_CELL);
            self.resize_epoch = self.resize_epoch.wrapping_add(1);
        }
    }

    pub fn clear_back(&mut self, bg: Option<Rgb>) {
        let cell = AnimCell {
            glyph: ' ',
            fg: None,
            bg,
            attrs: 0,
        };
        self.cells.fill(cell);
    }

    pub fn clear_row(&mut self, y: usize) {
        if y < self.rows {
            let start = y * self.cols;
            self.cells[start..start + self.cols].fill(EMPTY_CELL);
        }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Option<AnimCell> {
        if x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows {
            Some(self.cells[y as usize * self.cols + x as usize])
        } else {
            None
        }
    }

    #[inline]
    pub fn set_cell(
        &mut self,
        x: i32,
        y: i32,
        glyph: char,
        fg: Option<Rgb>,
        bg: Option<Rgb>,
        attrs: u8,
    ) {
        if x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows {
            self.cells[y as usize * self.cols + x as usize] = AnimCell {
                glyph,
                fg,
                bg,
                attrs,
            };
        }
    }

    #[inline]
    pub fn set_glyph(&mut self, x: i32, y: i32, glyph: char, fg: Option<Rgb>, attrs: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows {
            self.cells[y as usize * self.cols + x as usize] = AnimCell {
                glyph,
                fg,
                bg: None,
                attrs,
            };
        }
    }

    #[inline]
    pub fn set_glyph_bg(
        &mut self,
        x: i32,
        y: i32,
        glyph: char,
        fg: Option<Rgb>,
        attrs: u8,
        bg: Option<Rgb>,
    ) {
        self.set_cell(x, y, glyph, fg, bg, attrs);
    }

    pub fn draw_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        fg: Option<Rgb>,
        bg: Option<Rgb>,
        attrs: u8,
    ) {
        if y < 0 || (y as usize) >= self.rows {
            return;
        }
        let row_start = y as usize * self.cols;
        let cols_i = self.cols as i32;
        for (i, ch) in text.chars().enumerate() {
            let cx = x + i as i32;
            if cx >= 0 && cx < cols_i {
                self.cells[row_start + cx as usize] = AnimCell {
                    glyph: ch,
                    fg,
                    bg,
                    attrs,
                };
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_box(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        fg: Option<Rgb>,
        bg: Option<Rgb>,
        attrs: u8,
        style: BoxStyle,
        fill: bool,
    ) {
        if w < 2 || h < 2 {
            return;
        }
        let (tl, tr, bl, br, hz, vt) = style.chars();
        let x1 = x + w - 1;
        let y1 = y + h - 1;
        self.set_cell(x, y, tl, fg, bg, attrs);
        self.set_cell(x1, y, tr, fg, bg, attrs);
        self.set_cell(x, y1, bl, fg, bg, attrs);
        self.set_cell(x1, y1, br, fg, bg, attrs);
        for cx in (x + 1)..x1 {
            self.set_cell(cx, y, hz, fg, bg, attrs);
            self.set_cell(cx, y1, hz, fg, bg, attrs);
        }
        for cy in (y + 1)..y1 {
            self.set_cell(x, cy, vt, fg, bg, attrs);
            self.set_cell(x1, cy, vt, fg, bg, attrs);
            if fill {
                for cx in (x + 1)..x1 {
                    self.set_cell(cx, cy, ' ', fg, bg, attrs);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_line(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        glyph: Option<char>,
        fg: Option<Rgb>,
        bg: Option<Rgb>,
        attrs: u8,
    ) {
        let dx_total = x1 - x0;
        let dy_total = y1 - y0;
        let ch = match glyph {
            Some(c) => c,
            None => {
                let adx = (dx_total.abs() as f64) * 0.5;
                let ady = dy_total.abs() as f64;
                if adx < 0.35 * ady.max(1.0) {
                    '│'
                } else if ady < 0.35 * adx.max(1.0) {
                    '─'
                } else if (dx_total > 0 && dy_total > 0) || (dx_total < 0 && dy_total < 0) {
                    '\\'
                } else {
                    '/'
                }
            }
        };

        let dx = dx_total.abs();
        let dy = -dy_total.abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut x = x0;
        let mut y = y0;
        loop {
            self.set_cell(x, y, ch, fg, bg, attrs);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    pub fn set_graphics(&mut self, frame: Vec<u8>, cleanup: Vec<u8>) {
        self.graphics = frame;
        if self.graphics_cleanup != cleanup {
            self.graphics_cleanup = cleanup;
            self.cleanup_dirty = true;
        }
    }

    pub fn take_graphics(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.graphics)
    }

    pub fn graphics_cleanup(&self) -> &[u8] {
        &self.graphics_cleanup
    }

    pub fn take_cleanup_if_dirty(&mut self) -> Option<Vec<u8>> {
        if self.cleanup_dirty {
            self.cleanup_dirty = false;
            Some(self.graphics_cleanup.clone())
        } else {
            None
        }
    }

    pub fn clear_graphics_cleanup(&mut self) {
        if !self.graphics_cleanup.is_empty() {
            self.graphics_cleanup.clear();
            self.cleanup_dirty = true;
        }
    }
}

pub struct SurfaceWidget<'a> {
    pub surface: &'a Surface,
}

impl<'a> SurfaceWidget<'a> {
    pub fn new(surface: &'a Surface) -> Self {
        Self { surface }
    }
}

impl Widget for SurfaceWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let w = (area.width as usize).min(self.surface.cols);
        let h = (area.height as usize).min(self.surface.rows);
        let mode = self.surface.color_mode;
        let mut sym_buf = [0u8; 4];

        for row in 0..h {
            let row_slice =
                &self.surface.cells[row * self.surface.cols..row * self.surface.cols + w];
            let py = area.y + row as u16;
            for (col, ac) in row_slice.iter().enumerate() {
                let px = area.x + col as u16;
                let cell = &mut buf[(px, py)];
                cell.set_symbol(ac.glyph.encode_utf8(&mut sym_buf));

                let fg = if ac.glyph == ' ' && ac.bg.is_none() {
                    RatatuiColor::Reset
                } else {
                    to_ratatui_color(ac.fg, mode)
                };
                let bg = to_ratatui_color(ac.bg, mode);
                cell.set_fg(fg);
                cell.set_bg(bg);

                let mut mods = Modifier::empty();
                if (ac.attrs & ATTR_BOLD) != 0 {
                    mods.insert(Modifier::BOLD);
                }
                if (ac.attrs & ATTR_DIM) != 0 {
                    mods.insert(Modifier::DIM);
                }
                cell.modifier = mods;
            }
        }
    }
}
