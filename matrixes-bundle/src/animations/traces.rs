use anim_core::{
    build_oklab_lut, hash2d, smoothstep, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "traces",
    title: "Circuit Board Trace",
    description: "Orthogonal circuit traces growing outward from a central CPU hub like glowing electrical pulses, lighting terminal nodes before fading out.",
    modality: "ANSI Character Art",
    bundle: "matrixes",
    palettes: &["emerald", "gold", "plasma"],
    palette_swatches: &[
        [(20, 118, 66), (72, 242, 146), (236, 255, 242)],
        [(138, 78, 18), (252, 198, 68), (255, 250, 224)],
        [(36, 118, 204), (168, 92, 255), (242, 252, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const DIR_N: u8 = 1;
const DIR_E: u8 = 2;
const DIR_S: u8 = 4;
const DIR_W: u8 = 8;

struct PaletteSpec {
    trace: &'static [Rgb],
    pulse_head: Rgb,
    terminal: Rgb,
    cpu_frame: Rgb,
    etched: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "gold" => PaletteSpec {
            trace: &[(52, 28, 10), (138, 78, 18), (252, 198, 68), (255, 236, 152)],
            pulse_head: (255, 252, 234),
            terminal: (255, 242, 178),
            cpu_frame: (236, 176, 56),
            etched: (64, 38, 14),
        },
        "plasma" => PaletteSpec {
            trace: &[(18, 44, 88), (36, 118, 204), (92, 218, 255), (168, 92, 255)],
            pulse_head: (244, 252, 255),
            terminal: (218, 184, 255),
            cpu_frame: (98, 216, 255),
            etched: (28, 52, 92),
        },
        _ => PaletteSpec {
            trace: &[(12, 48, 28), (20, 118, 66), (72, 242, 146), (184, 255, 212)],
            pulse_head: (242, 255, 248),
            terminal: (208, 255, 228),
            cpu_frame: (68, 212, 132),
            etched: (18, 56, 36),
        },
    }
}

#[derive(Clone, Copy)]
struct TraceCell {
    x: i32,
    y: i32,
    glyph: char,
    dist: f64,
    bus_id: u8,
    is_terminal: bool,
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    cy: i32,
    cpu_half_w: i32,
    cpu_half_h: i32,
    max_dist: f64,
    /// Number of distinct bus ids (max bus_id + 1) used by `trace_cells`.
    n_buses: usize,
    trace_cells: Vec<TraceCell>,
}

/// Per-(bus, wave) state hoisted out of the per-cell loop (L1): everything
/// here depends only on t, the bus id and the layout.
#[derive(Clone, Copy, Default)]
struct WaveState {
    active: bool,
    phase: f64,
    front_dist: f64,
    fade: f64,
}

#[inline]
fn dir_vec(d: u8) -> (i32, i32, u8, f64) {
    match d {
        DIR_N => (0, -1, DIR_S, 1.0),
        DIR_E => (1, 0, DIR_W, 0.56),
        DIR_S => (0, 1, DIR_N, 1.0),
        _ => (-1, 0, DIR_E, 0.56),
    }
}

#[inline]
fn mask_to_box_char(mask: u8) -> char {
    match mask & 0x0F {
        m if m == (DIR_N | DIR_S) => '│',
        m if m == (DIR_E | DIR_W) => '─',
        m if m == (DIR_S | DIR_E) => '┌',
        m if m == (DIR_S | DIR_W) => '┐',
        m if m == (DIR_N | DIR_E) => '└',
        m if m == (DIR_N | DIR_W) => '┘',
        m if m == (DIR_N | DIR_S | DIR_E) => '├',
        m if m == (DIR_N | DIR_S | DIR_W) => '┤',
        m if m == (DIR_E | DIR_W | DIR_S) => '┬',
        m if m == (DIR_E | DIR_W | DIR_N) => '┴',
        m if m == (DIR_N | DIR_S | DIR_E | DIR_W) => '┼',
        m if m == DIR_N || m == DIR_S => '│',
        _ => '─',
    }
}

#[derive(Clone, Copy)]
struct Walker {
    x: i32,
    y: i32,
    dir: u8,
    dist: f64,
    steps_remaining: i32,
    straight_run: i32,
    depth: u8,
    bus_id: u8,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;
    let cy = rows / 2;
    let cpu_half_w = if cols >= 56 { 3 } else { 2 };
    let cpu_half_h = 1;

    let total = cols_u * rows_u;
    let mut mask_grid = vec![0u8; total];
    let mut dist_grid = vec![0.0_f64; total];
    let mut bus_grid = vec![0u8; total];
    let mut term_grid = vec![false; total];
    let mut cpu_grid = vec![false; total];

    for py in (cy - cpu_half_h).max(0)..=(cy + cpu_half_h).min(rows - 1) {
        for px in (cx - cpu_half_w).max(0)..=(cx + cpu_half_w).min(cols - 1) {
            cpu_grid[py as usize * cols_u + px as usize] = true;
        }
    }

    let mut queue: Vec<Walker> = Vec::with_capacity(64);
    let mut bus_counter = 0u8;

    // Seed orthogonal traces from CPU package pins on all 4 sides
    let h_pins: &[i32] = if cpu_half_w >= 3 {
        &[-2, 0, 2]
    } else {
        &[-1, 1]
    };
    for &dx in h_pins {
        // North pin
        if cy - cpu_half_h > 1 {
            queue.push(Walker {
                x: cx + dx,
                y: cy - cpu_half_h - 1,
                dir: DIR_N,
                dist: 1.0,
                steps_remaining: (rows / 2 - 1).max(3),
                straight_run: 1,
                depth: 0,
                bus_id: bus_counter,
            });
            bus_counter = bus_counter.wrapping_add(1);
        }
        // South pin
        if cy + cpu_half_h + 1 < rows - 1 {
            queue.push(Walker {
                x: cx + dx,
                y: cy + cpu_half_h + 1,
                dir: DIR_S,
                dist: 1.0,
                steps_remaining: (rows / 2 - 1).max(3),
                straight_run: 1,
                depth: 0,
                bus_id: bus_counter,
            });
            bus_counter = bus_counter.wrapping_add(1);
        }
    }

    for &dy in &[-1, 0, 1] {
        if cx + cpu_half_w + 1 < cols - 1 {
            queue.push(Walker {
                x: cx + cpu_half_w + 1,
                y: cy + dy,
                dir: DIR_E,
                dist: 0.6,
                steps_remaining: (cols / 2 - 2).max(4),
                straight_run: 1,
                depth: 0,
                bus_id: bus_counter,
            });
            bus_counter = bus_counter.wrapping_add(1);
        }
        if cx - cpu_half_w > 1 {
            queue.push(Walker {
                x: cx - cpu_half_w - 1,
                y: cy + dy,
                dir: DIR_W,
                dist: 0.6,
                steps_remaining: (cols / 2 - 2).max(4),
                straight_run: 1,
                depth: 0,
                bus_id: bus_counter,
            });
            bus_counter = bus_counter.wrapping_add(1);
        }
    }

    let mut step_serial = 0i32;
    let mut head = 0usize;
    while head < queue.len() {
        let mut w = queue[head];
        head += 1;

        if w.x < 1 || w.x >= cols - 1 || w.y < 1 || w.y >= rows - 1 {
            continue;
        }
        let start_idx = w.y as usize * cols_u + w.x as usize;
        if cpu_grid[start_idx] || mask_grid[start_idx] != 0 {
            continue;
        }

        // Mark initial connection back toward source
        let (_, _, opp, _) = dir_vec(w.dir);
        mask_grid[start_idx] |= opp;
        dist_grid[start_idx] = w.dist;
        bus_grid[start_idx] = w.bus_id;

        loop {
            step_serial += 1;
            let cur_idx = w.y as usize * cols_u + w.x as usize;
            if w.steps_remaining <= 0 {
                term_grid[cur_idx] = true;
                break;
            }

            // Decide whether to turn or spawn a branch
            let turn_roll = hash2d(w.x * 7 + step_serial, w.y * 13, 811 + w.bus_id as i32);
            let branch_roll = hash2d(w.x * 11, w.y * 17 + step_serial, 907 + w.depth as i32);

            let (left_dir, right_dir) = match w.dir {
                DIR_N | DIR_S => (DIR_W, DIR_E),
                _ => (DIR_N, DIR_S),
            };

            // Try spawning an orthogonal side branch on long straight runs
            if w.depth < 2 && w.straight_run >= 3 && branch_roll > 0.72 && queue.len() < 96 {
                let b_dir = if turn_roll > 0.5 { left_dir } else { right_dir };
                let (bdx, bdy, _, bcost) = dir_vec(b_dir);
                let bx = w.x + bdx;
                let by = w.y + bdy;
                if bx >= 1 && bx < cols - 1 && by >= 1 && by < rows - 1 {
                    let b_idx = by as usize * cols_u + bx as usize;
                    if !cpu_grid[b_idx] && mask_grid[b_idx] == 0 {
                        mask_grid[cur_idx] |= b_dir;
                        queue.push(Walker {
                            x: bx,
                            y: by,
                            dir: b_dir,
                            dist: w.dist + bcost,
                            steps_remaining: (w.steps_remaining * 2 / 3).max(3),
                            straight_run: 0,
                            depth: w.depth + 1,
                            bus_id: w.bus_id,
                        });
                    }
                }
            }

            // Decide next direction (prefer continuing straight, turn occasionally)
            let mut next_dir = w.dir;
            if w.straight_run >= 3 && turn_roll > 0.76 {
                next_dir = if turn_roll > 0.88 {
                    left_dir
                } else {
                    right_dir
                };
            }

            let (ndx, ndy, nopp, ncost) = dir_vec(next_dir);
            let nx = w.x + ndx;
            let ny = w.y + ndy;

            let can_step = nx >= 1 && nx < cols - 1 && ny >= 1 && ny < rows - 1 && {
                let n_idx = ny as usize * cols_u + nx as usize;
                !cpu_grid[n_idx] && mask_grid[n_idx] == 0
            };

            if !can_step {
                // Try turning to an open orthogonal neighbor before terminating
                let mut found_alt = None;
                for alt in [left_dir, right_dir] {
                    let (adx, ady, _, _) = dir_vec(alt);
                    let ax = w.x + adx;
                    let ay = w.y + ady;
                    if ax >= 1 && ax < cols - 1 && ay >= 1 && ay < rows - 1 {
                        let a_idx = ay as usize * cols_u + ax as usize;
                        if !cpu_grid[a_idx] && mask_grid[a_idx] == 0 {
                            found_alt = Some(alt);
                            break;
                        }
                    }
                }
                if let Some(alt_dir) = found_alt {
                    let (adx, ady, aopp, acost) = dir_vec(alt_dir);
                    let ax = w.x + adx;
                    let ay = w.y + ady;
                    let a_idx = ay as usize * cols_u + ax as usize;
                    mask_grid[cur_idx] |= alt_dir;
                    mask_grid[a_idx] |= aopp;
                    dist_grid[a_idx] = w.dist + acost;
                    bus_grid[a_idx] = w.bus_id;
                    w.x = ax;
                    w.y = ay;
                    w.dir = alt_dir;
                    w.dist += acost;
                    w.steps_remaining -= 1;
                    w.straight_run = 0;
                    continue;
                } else {
                    term_grid[cur_idx] = true;
                    break;
                }
            }

            let n_idx = ny as usize * cols_u + nx as usize;
            mask_grid[cur_idx] |= next_dir;
            mask_grid[n_idx] |= nopp;
            dist_grid[n_idx] = w.dist + ncost;
            bus_grid[n_idx] = w.bus_id;

            if next_dir == w.dir {
                w.straight_run += 1;
            } else {
                w.straight_run = 0;
            }
            w.x = nx;
            w.y = ny;
            w.dir = next_dir;
            w.dist += ncost;
            w.steps_remaining -= 1;
        }
    }

    let mut max_dist = 1.0_f64;
    let mut n_buses = 0usize;
    let mut trace_cells = Vec::new();
    for y in 0..rows {
        for x in 0..cols {
            let idx = y as usize * cols_u + x as usize;
            let mask = mask_grid[idx];
            if mask == 0 {
                continue;
            }
            let d = dist_grid[idx];
            if d > max_dist {
                max_dist = d;
            }
            let is_term = term_grid[idx];
            n_buses = n_buses.max(bus_grid[idx] as usize + 1);
            let glyph = if is_term {
                '◉'
            } else {
                mask_to_box_char(mask)
            };
            trace_cells.push(TraceCell {
                x,
                y,
                glyph,
                dist: d,
                bus_id: bus_grid[idx],
                is_terminal: is_term,
            });
        }
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        cy,
        cpu_half_w,
        cpu_half_h,
        max_dist,
        n_buses,
        trace_cells,
    }
}

struct CircuitTraces {
    trace_lut: Vec<Rgb>,
    pulse_head: Rgb,
    terminal: Rgb,
    cpu_frame: Rgb,
    etched: Rgb,
    cached_layout: Option<Layout>,
    wave_buf: Vec<[WaveState; 2]>,
}

impl CircuitTraces {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            trace_lut: build_oklab_lut(spec.trace, 64),
            pulse_head: spec.pulse_head,
            terminal: spec.terminal,
            cpu_frame: spec.cpu_frame,
            etched: spec.etched,
            cached_layout: None,
            wave_buf: Vec::new(),
        }
    }
}

impl Animation for CircuitTraces {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 10 || surf.rows < 6 {
            return;
        }
        let cols_u = surf.cols;
        let rows_u = surf.rows;

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let lut_max = self.trace_lut.len() - 1;
        let period = 2.6;

        // L1: per-bus wave timing computed once per frame instead of per cell.
        if self.wave_buf.len() != layout.n_buses {
            self.wave_buf
                .resize(layout.n_buses, [WaveState::default(); 2]);
        }
        for (bus_id, waves) in self.wave_buf.iter_mut().enumerate() {
            let bus_jitter = (bus_id as f64 * 0.13).rem_euclid(0.35);
            for (wave_idx, ws) in waves.iter_mut().enumerate() {
                let wave_t = t + wave_idx as f64 * (period * 0.5) - bus_jitter;
                if wave_t < 0.0 {
                    *ws = WaveState::default();
                    continue;
                }
                let phase = (wave_t / period).rem_euclid(1.0);

                // Growth wavefront sweeps 0..max_dist during phase 0.0..0.58
                let grow_phase = (phase / 0.58).min(1.0);
                let front_dist = grow_phase * (layout.max_dist + 2.0);
                let fade = if phase > 0.66 {
                    1.0 - smoothstep(0.66, 0.98, phase)
                } else {
                    1.0
                };
                *ws = WaveState {
                    active: true,
                    phase,
                    front_dist,
                    fade,
                };
            }
        }

        // Draw all orthogonal trace cells with two overlapping staggered wave trains
        for cell in &layout.trace_cells {
            let mut best_energy = 0.0_f64;
            let mut is_head = false;
            let mut term_flare = 0.0_f64;

            for ws in &self.wave_buf[cell.bus_id as usize] {
                if !ws.active {
                    continue;
                }
                let (phase, front_dist, fade) = (ws.phase, ws.front_dist, ws.fade);

                if cell.dist <= front_dist && fade > 0.02 {
                    let behind = front_dist - cell.dist;
                    if behind < 1.8 && phase < 0.60 {
                        is_head = true;
                        best_energy = 1.0;
                    } else {
                        let tail = (-behind * 0.12).exp() * 0.65 + 0.35;
                        let e = tail * fade;
                        if e > best_energy {
                            best_energy = e;
                        }
                    }

                    if cell.is_terminal && (0.0..5.5).contains(&behind) {
                        let tf = (1.0 - behind / 5.5) * fade;
                        if tf > term_flare {
                            term_flare = tf;
                        }
                    }
                }
            }

            if best_energy <= 0.04 {
                // Faint etched copper substrate so the board geometry whispers in negative space
                let glyph = if cell.is_terminal { '○' } else { cell.glyph };
                surf.set_glyph(cell.x, cell.y, glyph, Some(self.etched), ATTR_DIM);
            } else if cell.is_terminal {
                if term_flare > 0.35 || is_head {
                    surf.set_glyph(cell.x, cell.y, '◉', Some(self.pulse_head), ATTR_BOLD);
                } else {
                    let idx = ((best_energy * lut_max as f64) as usize).min(lut_max);
                    let fg = if best_energy > 0.65 {
                        self.terminal
                    } else {
                        self.trace_lut[idx]
                    };
                    let attr = if best_energy > 0.55 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(cell.x, cell.y, '◉', Some(fg), attr);
                }
            } else if is_head {
                surf.set_glyph(cell.x, cell.y, cell.glyph, Some(self.pulse_head), ATTR_BOLD);
            } else {
                let idx = ((best_energy.clamp(0.0, 1.0) * lut_max as f64) as usize).min(lut_max);
                let attr = if best_energy > 0.72 {
                    ATTR_BOLD
                } else if best_energy > 0.30 {
                    ATTR_NORMAL
                } else {
                    ATTR_DIM
                };
                surf.set_glyph(cell.x, cell.y, cell.glyph, Some(self.trace_lut[idx]), attr);
            }
        }

        // Draw central CPU hub node with pulsing clock heart
        let x0 = layout.cx - layout.cpu_half_w;
        let x1 = layout.cx + layout.cpu_half_w;
        let y0 = layout.cy - layout.cpu_half_h;
        let y1 = layout.cy + layout.cpu_half_h;

        let core_pulse = 0.5 + 0.5 * (t * (std::f64::consts::TAU / (period * 0.5))).sin();
        let frame_fg = if core_pulse > 0.78 {
            self.pulse_head
        } else {
            self.cpu_frame
        };
        let frame_attr = if core_pulse > 0.55 {
            ATTR_BOLD
        } else {
            ATTR_NORMAL
        };

        surf.set_glyph(x0, y0, '╔', Some(frame_fg), frame_attr);
        surf.set_glyph(x1, y0, '╗', Some(frame_fg), frame_attr);
        surf.set_glyph(x0, y1, '╚', Some(frame_fg), frame_attr);
        surf.set_glyph(x1, y1, '╝', Some(frame_fg), frame_attr);
        for x in (x0 + 1)..x1 {
            let top_ch = if (x - layout.cx).abs() % 2 == 0 {
                '╧'
            } else {
                '═'
            };
            let bot_ch = if (x - layout.cx).abs() % 2 == 0 {
                '╤'
            } else {
                '═'
            };
            surf.set_glyph(x, y0, top_ch, Some(frame_fg), frame_attr);
            surf.set_glyph(x, y1, bot_ch, Some(frame_fg), frame_attr);
        }
        surf.set_glyph(x0, layout.cy, '╢', Some(frame_fg), frame_attr);
        surf.set_glyph(x1, layout.cy, '╟', Some(frame_fg), frame_attr);
        for x in (x0 + 1)..x1 {
            let ch = if x == layout.cx {
                '◉'
            } else if layout.cpu_half_w >= 3 && (x == layout.cx - 1 || x == layout.cx + 1) {
                '·'
            } else {
                ' '
            };
            let fg = if x == layout.cx && core_pulse > 0.45 {
                self.pulse_head
            } else {
                self.terminal
            };
            surf.set_glyph(x, layout.cy, ch, Some(fg), ATTR_BOLD);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(CircuitTraces::new(palette)))
}
