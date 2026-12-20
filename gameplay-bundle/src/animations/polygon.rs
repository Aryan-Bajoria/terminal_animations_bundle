use anim_core::{
    braille_char, build_oklab_lut, lerp_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BRAILLE_BIT,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "polygon",
    title: "Bouncing Wireframe Polygon",
    description: "Rotating 3D wireframe cube and octahedron projected in crisp Braille vectors, bouncing cleanly off terminal walls and shifting ANSI color on every impact.",
    modality: "Braille 3D Wireframe + Physics",
    bundle: "gameplay",
    palettes: &["arcade", "prism", "phosphor"],
    palette_swatches: &[
        [(82, 232, 255), (255, 98, 178), (255, 214, 78)],
        [(120, 248, 172), (124, 158, 255), (255, 138, 92)],
        [(98, 255, 148), (255, 198, 72), (112, 224, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const CUBE_VERTS: [[f64; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];

const CUBE_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 2),
    (2, 3),
    (3, 0),
    (4, 5),
    (5, 6),
    (6, 7),
    (7, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

const DIAMOND_VERTS: [[f64; 3]; 6] = [
    [0.0, -1.35, 0.0],
    [0.0, 1.35, 0.0],
    [-1.15, 0.0, 0.0],
    [1.15, 0.0, 0.0],
    [0.0, 0.0, -1.15],
    [0.0, 0.0, 1.15],
];

const DIAMOND_EDGES: [(usize, usize); 12] = [
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 5),
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (2, 4),
    (4, 3),
    (3, 5),
    (5, 2),
];

fn palette_stops(palette: &str) -> [Rgb; 6] {
    match palette {
        "prism" => [
            (120, 248, 172),
            (124, 158, 255),
            (255, 138, 92),
            (242, 112, 224),
            (92, 228, 248),
            (255, 222, 108),
        ],
        "phosphor" => [
            (98, 255, 148),
            (255, 198, 72),
            (112, 224, 255),
            (176, 255, 92),
            (255, 128, 96),
            (142, 255, 218),
        ],
        _ => [
            (82, 232, 255),
            (255, 98, 178),
            (255, 214, 78),
            (116, 246, 158),
            (174, 124, 255),
            (255, 136, 82),
        ],
    }
}

#[derive(Clone, Copy)]
struct BounceResult {
    pos: f64,
    bounces: i64,
    since_impact: f64,
    hit_high: bool,
}

fn bounce_1d(start: f64, vel: f64, min_v: f64, max_v: f64, t: f64) -> BounceResult {
    let span = (max_v - min_v).max(0.5);
    let t_safe = if t.is_finite() { t.max(0.0) } else { 0.0 };
    let raw = (start - min_v) + vel * t_safe;
    if !raw.is_finite() {
        return BounceResult {
            pos: start.clamp(min_v, max_v),
            bounces: 0,
            since_impact: 1.0,
            hit_high: false,
        };
    }
    let period = (raw / span).floor() as i64;
    let frac = (raw - (period as f64) * span).clamp(0.0, span);
    let even = period.rem_euclid(2) == 0;
    let pos = if even { min_v + frac } else { max_v - frac };
    let since_impact = frac / vel.abs().max(0.01);
    let hit_high = !even;
    BounceResult {
        pos,
        bounces: period.unsigned_abs() as i64,
        since_impact,
        hit_high,
    }
}

/// Precomputed sin/cos of the three Euler angles (L1: once per polyhedron, not per vertex).
#[derive(Clone, Copy)]
struct Rotation {
    sx: f64,
    cx: f64,
    sy: f64,
    cy: f64,
    sz: f64,
    cz: f64,
}

impl Rotation {
    fn new(ax: f64, ay: f64, az: f64) -> Self {
        let (sx, cx) = ax.sin_cos();
        let (sy, cy) = ay.sin_cos();
        let (sz, cz) = az.sin_cos();
        Self {
            sx,
            cx,
            sy,
            cy,
            sz,
            cz,
        }
    }
}

fn rotate_point(p: [f64; 3], rot: Rotation) -> [f64; 3] {
    let Rotation {
        sx,
        cx,
        sy,
        cy,
        sz,
        cz,
    } = rot;

    // Rotate X
    let y1 = p[1] * cx - p[2] * sx;
    let z1 = p[1] * sx + p[2] * cx;
    let x1 = p[0];

    // Rotate Y
    let x2 = x1 * cy + z1 * sy;
    let z2 = -x1 * sy + z1 * cy;
    let y2 = y1;

    // Rotate Z
    let x3 = x2 * cz - y2 * sz;
    let y3 = x2 * sz + y2 * cz;
    [x3, y3, z2]
}

struct PolygonAnim {
    cycle_colors: [Rgb; 6],
    flash_lut: Vec<Rgb>,
    cols: usize,
    rows: usize,
    braille_masks: Vec<u8>,
    cell_tier: Vec<u8>,
}

impl PolygonAnim {
    fn new(palette: &str) -> Self {
        let cycle_colors = palette_stops(palette);
        let flash_lut = build_oklab_lut(&[(255, 255, 255), cycle_colors[0]], 8);
        Self {
            cycle_colors,
            flash_lut,
            cols: 0,
            rows: 0,
            braille_masks: Vec::new(),
            cell_tier: Vec::new(),
        }
    }

    fn ensure_buffers(&mut self, cols: usize, rows: usize) {
        if self.cols != cols || self.rows != rows {
            self.cols = cols;
            self.rows = rows;
            let len = cols * rows;
            self.braille_masks.resize(len, 0);
            self.cell_tier.resize(len, 0);
        }
        self.braille_masks.fill(0);
        self.cell_tier.fill(0);
    }

    #[inline]
    fn plot_dot(&mut self, px: i32, py: i32, tier: u8) {
        if px < 0 || py < 0 {
            return;
        }
        let cx = (px / 2) as usize;
        let cy = (py / 4) as usize;
        if cx >= self.cols || cy >= self.rows {
            return;
        }
        let idx = cy * self.cols + cx;
        let bit = BRAILLE_BIT[(py % 4) as usize][(px % 2) as usize];
        self.braille_masks[idx] |= bit;
        if tier > self.cell_tier[idx] {
            self.cell_tier[idx] = tier;
        }
    }

    fn draw_braille_line(&mut self, p0: (i32, i32, f64), p1: (i32, i32, f64), tier: u8) {
        let (x0, y0, _) = p0;
        let (x1, y1, _) = p1;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut x = x0;
        let mut y = y0;
        let mut step = 0;

        loop {
            self.plot_dot(x, y, tier);
            if x == x1 && y == y1 || step > 1000 {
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
            step += 1;
        }
    }

    fn project_polyhedron(
        &mut self,
        center: (f64, f64),
        radius: (f64, f64),
        t: f64,
        tier_base: u8,
        draw_inner: bool,
    ) {
        let (cx_cell, cy_cell) = center;
        let (radius_x_dots, radius_y_dots) = radius;
        let ax = t * 1.15;
        let ay = t * 1.72;
        let az = t * 0.78;
        let cam_dist = 4.2;

        let cx_dot = cx_cell * 2.0;
        let cy_dot = cy_cell * 4.0;

        let mut proj_cube = [(0i32, 0i32, 0.0f64); 8];
        let cube_rot = Rotation::new(ax, ay, az);
        for (i, &v) in CUBE_VERTS.iter().enumerate() {
            let r = rotate_point(v, cube_rot);
            let persp = cam_dist / (cam_dist - r[2]);
            let sx = (cx_dot + r[0] * radius_x_dots * 0.56 * persp).round() as i32;
            let sy = (cy_dot + r[1] * radius_y_dots * 0.56 * persp).round() as i32;
            proj_cube[i] = (sx, sy, r[2]);
        }

        for &(a, b) in &CUBE_EDGES {
            let p0 = proj_cube[a];
            let p1 = proj_cube[b];
            let avg_z = (p0.2 + p1.2) * 0.5;
            let edge_tier = if tier_base == 0 {
                0
            } else if avg_z > 0.1 {
                2
            } else {
                1
            };
            self.draw_braille_line(p0, p1, edge_tier);
        }

        if draw_inner {
            let mut proj_dia = [(0i32, 0i32, 0.0f64); 6];
            let dia_rot = Rotation::new(-ax * 1.2, ay * 1.4, az * 0.9);
            for (i, &v) in DIAMOND_VERTS.iter().enumerate() {
                let r = rotate_point(v, dia_rot);
                let persp = cam_dist / (cam_dist - r[2]);
                let sx = (cx_dot + r[0] * radius_x_dots * 0.42 * persp).round() as i32;
                let sy = (cy_dot + r[1] * radius_y_dots * 0.42 * persp).round() as i32;
                proj_dia[i] = (sx, sy, r[2]);
            }
            for &(a, b) in &DIAMOND_EDGES {
                let p0 = proj_dia[a];
                let p1 = proj_dia[b];
                let avg_z = (p0.2 + p1.2) * 0.5;
                let edge_tier = if avg_z > 0.0 { 3 } else { 1 };
                self.draw_braille_line(p0, p1, edge_tier);
            }
        }
    }
}

impl Animation for PolygonAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 6 || surf.rows < 4 {
            return;
        }
        self.ensure_buffers(surf.cols, surf.rows);

        let cols = surf.cols as f64;
        let rows = surf.rows as f64;

        // Bound radius proportionally to terminal size (cells are ~1:2 aspect ratio)
        let rad_y = (rows * 0.24).clamp(2.4, 7.2);
        let rad_x = (rad_y * 2.0).min(cols * 0.22);

        let min_x = rad_x + 1.0;
        let max_x = (cols - rad_x - 1.0).max(min_x + 1.0);
        let min_y = rad_y + 0.8;
        let max_y = (rows - rad_y - 0.8).max(min_y + 1.0);

        let vx = 21.0_f64.min((max_x - min_x) * 0.85 + 6.0);
        let vy = 11.2_f64.min((max_y - min_y) * 0.85 + 3.5);
        let start_x = min_x + (max_x - min_x) * 0.34;
        let start_y = min_y + (max_y - min_y) * 0.28;

        let bx = bounce_1d(start_x, vx, min_x, max_x, t);
        let by = bounce_1d(start_y, vy, min_y, max_y, t);

        let total_bounces = (bx.bounces as u64).wrapping_add(by.bounces as u64) as usize;
        let color_idx = total_bounces % self.cycle_colors.len();
        let active_col = self.cycle_colors[color_idx];
        let prev_col =
            self.cycle_colors[(color_idx + self.cycle_colors.len() - 1) % self.cycle_colors.len()];

        let since_any = bx.since_impact.min(by.since_impact);
        let impact_flash = if total_bounces > 0 && since_any < 0.22 {
            1.0 - since_any / 0.22
        } else {
            0.0
        };

        let rad_x_dots = rad_x * 2.0;
        let rad_y_dots = rad_y * 4.0;

        // Render two faint trailing ghost polyhedra
        for (ghost_i, dt_back) in [0.16, 0.08].iter().enumerate() {
            let gt = (t - dt_back).max(0.0);
            let gbx = bounce_1d(start_x, vx, min_x, max_x, gt);
            let gby = bounce_1d(start_y, vy, min_y, max_y, gt);
            let scale = 0.88 + ghost_i as f64 * 0.06;
            self.project_polyhedron(
                (gbx.pos, gby.pos),
                (rad_x_dots * scale, rad_y_dots * scale),
                gt,
                0,
                false,
            );
        }

        // Render primary 3D compound wireframe
        self.project_polyhedron((bx.pos, by.pos), (rad_x_dots, rad_y_dots), t, 2, true);

        let dim_col = lerp_rgb((26, 30, 44), prev_col, 0.38);
        let back_col = lerp_rgb((36, 42, 58), active_col, 0.58);
        let front_col = lerp_rgb(active_col, self.flash_lut[0], impact_flash * 0.65);
        let core_col = lerp_rgb(active_col, (255, 255, 255), 0.55 + impact_flash * 0.4);

        for cy in 0..self.rows {
            for cx in 0..self.cols {
                let idx = cy * self.cols + cx;
                let mask = self.braille_masks[idx];
                if mask == 0 {
                    continue;
                }
                let ch = braille_char(mask);
                let tier = self.cell_tier[idx];
                let (fg, attrs) = match tier {
                    0 => (dim_col, ATTR_DIM),
                    1 => (back_col, ATTR_NORMAL),
                    2 => (front_col, ATTR_BOLD),
                    _ => (core_col, ATTR_BOLD),
                };
                surf.set_glyph(cx as i32, cy as i32, ch, Some(fg), attrs);
            }
        }

        // Subtle boundary corners & wall impact ripple
        let max_c = surf.cols as i32 - 1;
        let max_r = surf.rows as i32 - 1;
        let border_col = lerp_rgb((58, 66, 86), active_col, 0.35);
        surf.set_glyph(0, 0, '┌', Some(border_col), ATTR_DIM);
        surf.set_glyph(max_c, 0, '┐', Some(border_col), ATTR_DIM);
        surf.set_glyph(0, max_r, '└', Some(border_col), ATTR_DIM);
        surf.set_glyph(max_c, max_r, '┘', Some(border_col), ATTR_DIM);

        if impact_flash > 0.05 {
            if bx.since_impact <= by.since_impact {
                let wx = if bx.hit_high { max_c } else { 0 };
                let wy = by.pos.round() as i32;
                surf.set_glyph(wx, wy, '✦', Some(core_col), ATTR_BOLD);
                surf.set_glyph(wx, wy - 1, '·', Some(front_col), ATTR_NORMAL);
                surf.set_glyph(wx, wy + 1, '·', Some(front_col), ATTR_NORMAL);
            } else {
                let wx = bx.pos.round() as i32;
                let wy = if by.hit_high { max_r } else { 0 };
                surf.set_glyph(wx, wy, '✦', Some(core_col), ATTR_BOLD);
                surf.set_glyph(wx - 1, wy, '·', Some(front_col), ATTR_NORMAL);
                surf.set_glyph(wx + 1, wy, '·', Some(front_col), ATTR_NORMAL);
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PolygonAnim::new(palette)))
}
