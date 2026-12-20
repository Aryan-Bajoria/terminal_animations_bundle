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
        let cols_i = self.cols as i64;
        for (cx, ch) in (x as i64..).zip(text.chars()) {
            if cx >= cols_i {
                break;
            }
            if cx >= 0 {
                self.cells[row_start + cx as usize] = AnimCell {
                    glyph: ch,
                    fg,
                    bg,
                    attrs,
                };
            }
        }
    }

    #[inline]
    fn set_cell_i64(&mut self, x: i64, y: i64, cell: AnimCell) {
        if x >= 0 && y >= 0 && (x as u64) < self.cols as u64 && (y as u64) < self.rows as u64 {
            self.cells[y as usize * self.cols + x as usize] = cell;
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
        let cell = |glyph| AnimCell {
            glyph,
            fg,
            bg,
            attrs,
        };
        let (x0, y0) = (x as i64, y as i64);
        let x1 = x0 + w as i64 - 1;
        let y1 = y0 + h as i64 - 1;
        let (cols, rows) = (self.cols as i64, self.rows as i64);
        self.set_cell_i64(x0, y0, cell(tl));
        self.set_cell_i64(x1, y0, cell(tr));
        self.set_cell_i64(x0, y1, cell(bl));
        self.set_cell_i64(x1, y1, cell(br));
        // Interior ranges clamped to the surface so huge boxes stay O(cols*rows).
        let cx_lo = (x0 + 1).max(0);
        let cx_hi = x1.min(cols);
        let cy_lo = (y0 + 1).max(0);
        let cy_hi = y1.min(rows);
        for cx in cx_lo..cx_hi {
            self.set_cell_i64(cx, y0, cell(hz));
            self.set_cell_i64(cx, y1, cell(hz));
        }
        for cy in cy_lo..cy_hi {
            self.set_cell_i64(x0, cy, cell(vt));
            self.set_cell_i64(x1, cy, cell(vt));
            if fill {
                for cx in cx_lo..cx_hi {
                    self.set_cell_i64(cx, cy, cell(' '));
                }
            }
        }
    }

    /// Bresenham line. Coordinates may be anything in `i32`: math is done in `i64` and
    /// segments reaching outside `[-1, cols] x [-1, rows]` are Liang–Barsky clipped first, so the
    /// walk is bounded by the surface size.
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
        let dx_total = x1 as i64 - x0 as i64;
        let dy_total = y1 as i64 - y0 as i64;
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
        let cell = AnimCell {
            glyph: ch,
            fg,
            bg,
            attrs,
        };

        let (xmin, ymin) = (-1i64, -1i64);
        let (xmax, ymax) = (self.cols as i64, self.rows as i64);
        let inside = |x: i64, y: i64| x >= xmin && x <= xmax && y >= ymin && y <= ymax;
        let (mut ax, mut ay, mut bx, mut by) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
        if !inside(ax, ay) || !inside(bx, by) {
            // Liang–Barsky against the slightly enlarged surface rectangle.
            let (fx0, fy0) = (ax as f64, ay as f64);
            let (fdx, fdy) = (dx_total as f64, dy_total as f64);
            let mut t0 = 0.0f64;
            let mut t1 = 1.0f64;
            for (p, q) in [
                (-fdx, fx0 - xmin as f64),
                (fdx, xmax as f64 - fx0),
                (-fdy, fy0 - ymin as f64),
                (fdy, ymax as f64 - fy0),
            ] {
                if p == 0.0 {
                    if q < 0.0 {
                        return;
                    }
                } else {
                    let r = q / p;
                    if p < 0.0 {
                        if r > t1 {
                            return;
                        }
                        t0 = t0.max(r);
                    } else {
                        if r < t0 {
                            return;
                        }
                        t1 = t1.min(r);
                    }
                }
            }
            let clamp_x = |v: f64| (v.round() as i64).clamp(xmin, xmax);
            let clamp_y = |v: f64| (v.round() as i64).clamp(ymin, ymax);
            ax = clamp_x(fx0 + t0 * fdx);
            ay = clamp_y(fy0 + t0 * fdy);
            bx = clamp_x(fx0 + t1 * fdx);
            by = clamp_y(fy0 + t1 * fdy);
        }

        let dx = (bx - ax).abs();
        let dy = -(by - ay).abs();
        let sx = if ax < bx { 1 } else { -1 };
        let sy = if ay < by { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (ax, ay);
        // Endpoints are within the clip box, so the walk is at most dx - dy + 1 steps.
        for _ in 0..=(dx - dy) {
            self.set_cell_i64(x, y, cell);
            if x == bx && y == by {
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

    /// Replace this frame's graphics payload and cleanup sequence.
    ///
    /// Prefer [`Surface::graphics_buf_mut`] + [`Surface::set_graphics_cleanup`], which reuse
    /// buffers and never allocate in steady state.
    pub fn set_graphics(&mut self, frame: Vec<u8>, cleanup: Vec<u8>) {
        self.graphics = frame;
        if self.graphics_cleanup != cleanup {
            self.graphics_cleanup = cleanup;
            self.cleanup_dirty = true;
        }
    }

    /// Reusable graphics (e.g. Kitty) payload for the current frame. It is emptied (capacity
    /// kept) every time the runner flushes or discards a frame; append this frame's bytes.
    pub fn graphics_buf_mut(&mut self) -> &mut Vec<u8> {
        &mut self.graphics
    }

    /// Set the cleanup sequence that removes the currently shown graphics; copies only when it
    /// changed, reusing the existing allocation.
    pub fn set_graphics_cleanup(&mut self, cleanup: &[u8]) {
        if self.graphics_cleanup != cleanup {
            self.graphics_cleanup.clear();
            self.graphics_cleanup.extend_from_slice(cleanup);
            self.cleanup_dirty = true;
        }
    }

    pub fn take_graphics(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.graphics)
    }

    /// Swap the pending graphics payload into `out` (after clearing `out`), so both buffers
    /// keep their capacity across frames.
    pub fn swap_graphics(&mut self, out: &mut Vec<u8>) {
        out.clear();
        std::mem::swap(&mut self.graphics, out);
    }

    /// Drop this frame's graphics payload, keeping the allocation.
    pub fn discard_graphics(&mut self) {
        self.graphics.clear();
    }

    /// Force animations that cache terminal-side state (e.g. Kitty images keyed on
    /// `resize_epoch`) to resend everything, e.g. after the terminal was suspended.
    pub fn invalidate(&mut self) {
        self.resize_epoch = self.resize_epoch.wrapping_add(1);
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
                // Never pass control characters (ESC, CR, BEL, ...) through to the terminal.
                let glyph = if ac.glyph.is_control() { ' ' } else { ac.glyph };
                cell.set_symbol(glyph.encode_utf8(&mut sym_buf));

                let fg = if glyph == ' ' && ac.bg.is_none() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn count_non_empty(s: &Surface) -> usize {
        s.cells.iter().filter(|c| c.glyph != ' ').count()
    }

    #[test]
    fn draw_line_inside_matches_plain_bresenham() {
        let mut s = Surface::new(20, 10);
        s.draw_line(1, 1, 8, 5, Some('#'), None, None, 0);
        // classic Bresenham touches max(|dx|,|dy|)+1 cells
        assert_eq!(count_non_empty(&s), 8);
        assert_eq!(s.get(1, 1).unwrap().glyph, '#');
        assert_eq!(s.get(8, 5).unwrap().glyph, '#');
    }

    #[test]
    fn draw_line_extreme_coordinates_are_clipped_and_fast() {
        let mut s = Surface::new(40, 20);
        let t0 = Instant::now();
        for &(a, b, c, d) in &[
            (i32::MIN, i32::MIN, i32::MAX, i32::MAX),
            (i32::MAX, i32::MIN, i32::MIN, i32::MAX),
            (-1_000_000_000, 5, 1_000_000_000, 5),
            (5, -1_000_000_000, 5, 1_000_000_000),
            (i32::MIN, 0, i32::MIN, 0),
            (i32::MAX, i32::MAX, i32::MAX - 1, i32::MAX),
            (-5, -5, -100, -100),
        ] {
            s.draw_line(a, b, c, d, None, None, None, 0);
        }
        assert!(t0.elapsed().as_millis() < 200);
        assert!(s.get(20, 5).is_some_and(|c| c.glyph == '─'));
        assert!(s.get(5, 10).is_some_and(|c| c.glyph == '│'));
    }

    #[test]
    fn draw_box_huge_is_bounded() {
        let mut s = Surface::new(30, 10);
        let t0 = Instant::now();
        s.draw_box(
            i32::MIN,
            i32::MIN,
            i32::MAX,
            i32::MAX,
            None,
            None,
            0,
            BoxStyle::Single,
            true,
        );
        s.draw_box(
            -5,
            -5,
            i32::MAX,
            i32::MAX,
            None,
            None,
            0,
            BoxStyle::Double,
            true,
        );
        s.draw_box(2, 2, 10, 5, None, None, 0, BoxStyle::Rounded, false);
        assert!(t0.elapsed().as_millis() < 200);
        assert_eq!(s.get(2, 2).unwrap().glyph, '╭');
        assert_eq!(s.get(11, 6).unwrap().glyph, '╯');
    }

    #[test]
    fn draw_text_saturates_and_clips() {
        let mut s = Surface::new(10, 2);
        s.draw_text(i32::MAX, 0, "overflow", None, None, 0);
        s.draw_text(i32::MAX - 2, 0, "overflow", None, None, 0);
        s.draw_text(-3, 1, "abcdefghijklmnop", None, None, 0);
        assert_eq!(s.get(0, 1).unwrap().glyph, 'd');
        assert_eq!(s.get(9, 1).unwrap().glyph, 'm');
        assert_eq!(count_non_empty(&s), 10);
    }

    #[test]
    fn widget_filters_control_chars() {
        let mut s = Surface::new(4, 1);
        s.draw_text(0, 0, "a\x1b\rb", Some((255, 0, 0)), None, 0);
        let area = Rect::new(0, 0, 4, 1);
        let mut buf = Buffer::empty(area);
        SurfaceWidget::new(&s).render(area, &mut buf);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert_eq!(text, "a  b");
    }

    #[test]
    fn graphics_buffers_are_reused() {
        let mut s = Surface::new(4, 4);
        let mut out = Vec::with_capacity(64);
        s.graphics_buf_mut().extend_from_slice(b"frame1");
        s.set_graphics_cleanup(b"cleanup");
        assert_eq!(s.take_cleanup_if_dirty().as_deref(), Some(&b"cleanup"[..]));
        s.set_graphics_cleanup(b"cleanup");
        assert!(s.take_cleanup_if_dirty().is_none());
        s.swap_graphics(&mut out);
        assert_eq!(out, b"frame1");
        assert!(s.graphics_buf_mut().is_empty());
        assert!(s.graphics_buf_mut().capacity() >= 64);
    }
}
