use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use anim_core::{
    build_oklab_lut, tick, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface,
};

use super::StackStr;

pub const META: AnimationMeta = AnimationMeta {
    slug: "circuit",
    title: "Live CPU Datapath & Logic Bus",
    description: "Full-screen PCB (CLK, I/O, ALU, MEM, SMT passives, chamfered buses) wired into an ultra-detailed open CPU core (Prefetch, Decode, Reg File, V-notched carry-ripple ALU).",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "engineering",
    palettes: &["solder", "amber", "cyber"],
    palette_swatches: &[
        [(32, 138, 82), (250, 236, 112), (96, 232, 152)],
        [(164, 82, 20), (255, 202, 78), (242, 164, 48)],
        [(32, 136, 196), (144, 84, 236), (122, 246, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    trace: [Rgb; 4],
    bit1: [Rgb; 4],
    bit0: [Rgb; 4],
    clock: [Rgb; 4],
    ic: [Rgb; 3],
    alu: [Rgb; 4],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "amber" => PaletteSpec {
            trace: [(74, 34, 10), (164, 82, 20), (242, 164, 48), (255, 238, 192)],
            bit1: [(98, 32, 14), (222, 92, 32), (255, 202, 78), (255, 248, 224)],
            bit0: [(64, 34, 14), (126, 72, 28), (192, 128, 56), (232, 186, 124)],
            clock: [
                (88, 52, 12),
                (206, 134, 34),
                (255, 224, 108),
                (255, 250, 228),
            ],
            ic: [(92, 54, 24), (186, 132, 68), (252, 222, 168)],
            alu: [
                (108, 46, 14),
                (218, 118, 34),
                (255, 206, 84),
                (255, 250, 228),
            ],
        },
        "cyber" => PaletteSpec {
            trace: [
                (20, 52, 92),
                (32, 136, 196),
                (102, 228, 252),
                (236, 252, 255),
            ],
            bit1: [
                (54, 36, 112),
                (144, 84, 236),
                (122, 246, 255),
                (246, 252, 255),
            ],
            bit0: [(24, 48, 86), (44, 96, 156), (92, 166, 224), (176, 224, 252)],
            clock: [
                (24, 78, 104),
                (48, 188, 206),
                (152, 248, 255),
                (242, 254, 255),
            ],
            ic: [(42, 68, 108), (116, 168, 214), (222, 242, 255)],
            alu: [
                (38, 62, 126),
                (96, 148, 242),
                (138, 244, 255),
                (248, 254, 255),
            ],
        },
        _ => PaletteSpec {
            trace: [(18, 66, 40), (32, 138, 82), (96, 232, 152), (232, 255, 240)],
            bit1: [
                (72, 62, 18),
                (196, 168, 42),
                (250, 236, 112),
                (255, 252, 224),
            ],
            bit0: [(18, 56, 44), (36, 112, 86), (86, 182, 144), (168, 228, 202)],
            clock: [
                (22, 86, 68),
                (52, 198, 152),
                (144, 248, 212),
                (240, 255, 248),
            ],
            ic: [(40, 78, 64), (108, 170, 146), (210, 240, 226)],
            alu: [
                (44, 96, 78),
                (92, 206, 158),
                (248, 232, 128),
                (255, 252, 232),
            ],
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opcode {
    Add,
    Sub,
    Xor,
    And,
    Or,
    Shl,
    Rol,
}

impl Opcode {
    const fn sym(self) -> char {
        match self {
            Self::Add => '+',
            Self::Sub => '-',
            Self::Xor => '⊕',
            Self::And => '&',
            Self::Or => '|',
            Self::Shl => '«',
            Self::Rol => '↻',
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Add => 0b001,
            Self::Sub => 0b010,
            Self::Xor => 0b011,
            Self::And => 0b100,
            Self::Or => 0b101,
            Self::Shl => 0b110,
            Self::Rol => 0b111,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Add => "ADD",
            Self::Sub => "SUB",
            Self::Xor => "XOR",
            Self::And => "AND",
            Self::Or => "OR",
            Self::Shl => "SHL",
            Self::Rol => "ROL",
        }
    }
}

impl std::fmt::Display for Opcode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[inline]
fn nibble_bits(val: u8) -> [char; 4] {
    [
        if (val & 0b1000) != 0 { '1' } else { '0' },
        if (val & 0b0100) != 0 { '1' } else { '0' },
        if (val & 0b0010) != 0 { '1' } else { '0' },
        if (val & 0b0001) != 0 { '1' } else { '0' },
    ]
}

const PROGRAM: [(Opcode, usize, usize, usize); 16] = [
    (Opcode::Add, 2, 0, 1),
    (Opcode::Xor, 3, 2, 1),
    (Opcode::Shl, 1, 3, 0),
    (Opcode::Sub, 0, 2, 3),
    (Opcode::And, 2, 0, 1),
    (Opcode::Or, 3, 2, 0),
    (Opcode::Add, 1, 3, 2),
    (Opcode::Rol, 0, 1, 3),
    (Opcode::Xor, 2, 0, 3),
    (Opcode::Add, 3, 1, 2),
    (Opcode::Sub, 1, 3, 0),
    (Opcode::And, 0, 1, 2),
    (Opcode::Or, 2, 0, 3),
    (Opcode::Shl, 3, 2, 1),
    (Opcode::Add, 0, 3, 1),
    (Opcode::Xor, 1, 0, 2),
];

#[derive(Clone, Copy)]
enum PinDir {
    Up,
    Down,
    Left,
    Right,
}

impl PinDir {
    fn glyph(self) -> char {
        match self {
            PinDir::Up => '┴',
            PinDir::Down => '┬',
            PinDir::Left => '┤',
            PinDir::Right => '├',
        }
    }
}

#[derive(Clone, Copy)]
enum RoleColor {
    TraceDim,
    Via,
    BoardDim,
    BoardVia,
    IcFrame,
    IcLabel,
    IcPin,
    CoreFrame,
    CoreLabel,
    AluFrame,
    AluDim,
}

#[derive(Clone)]
struct StepState {
    pc: u8,
    op: Opcode,
    rd: usize,
    rs1: usize,
    rs2: usize,
    val_a: u8,
    val_b: u8,
    result: u8,
    carry: u8,
    carry_bits: [u8; 4],
    zero: u8,
    neg: u8,
    ovf: u8,
    inst_word: u8,
    regs_before: [u8; 4],
    regs_after: [u8; 4],
    mem_before: [u8; 4],
    mem_after: [u8; 4],
}

fn build_trace_program() -> Vec<StepState> {
    let mut regs = [0b1011u8, 0b0110, 0b1101, 0b0011];
    let mut mem = [0b1011u8, 0b0110, 0b1101, 0b0011];
    let mut steps = Vec::with_capacity(32);
    for i in 0..32 {
        let (op, rd, rs1, rs2) = PROGRAM[i % PROGRAM.len()];
        let a = regs[rs1] & 0xF;
        let b = regs[rs2] & 0xF;
        let mut carry = 0u8;
        let mut ovf = 0u8;
        let mut c_out = [0u8; 4];
        let mut res: u8;

        match op {
            Opcode::Add => {
                let mut c = 0u8;
                for bit in 0..4 {
                    let ab = (a >> bit) & 1;
                    let bb = (b >> bit) & 1;
                    c = if ab + bb + c >= 2 { 1 } else { 0 };
                    c_out[3 - bit] = c;
                }
                let raw = a + b;
                res = raw & 0xF;
                carry = if raw > 0xF { 1 } else { 0 };
                ovf = if (!(a ^ b) & (a ^ res) & 0x8) != 0 {
                    1
                } else {
                    0
                };
            }
            Opcode::Sub => {
                res = a.wrapping_sub(b) & 0xF;
                carry = if a >= b { 1 } else { 0 };
                ovf = if ((a ^ b) & (a ^ res) & 0x8) != 0 {
                    1
                } else {
                    0
                };
                for bit in 0..4 {
                    c_out[3 - bit] = if ((a >> bit) & 1) < ((b >> bit) & 1) {
                        1
                    } else {
                        0
                    };
                }
            }
            Opcode::Xor => {
                res = (a ^ b) & 0xF;
            }
            Opcode::And => {
                res = (a & b) & 0xF;
            }
            Opcode::Or => {
                res = (a | b) & 0xF;
            }
            Opcode::Shl => {
                carry = (a >> 3) & 1;
                res = ((a << 1) | (b & 1)) & 0xF;
                c_out = [carry, (a >> 2) & 1, (a >> 1) & 1, a & 1];
            }
            Opcode::Rol => {
                carry = (a >> 3) & 1;
                res = ((a << 1) | carry) & 0xF;
                c_out = [carry, (a >> 2) & 1, (a >> 1) & 1, a & 1];
            }
        }

        if res == 0 && !matches!(op, Opcode::Sub | Opcode::And) {
            res = ((a ^ 0b0101) + 1) & 0xF;
        }

        let zero = if res == 0 { 1 } else { 0 };
        let neg = (res >> 3) & 1;
        let inst_word = ((op.code() & 0x7) << 5)
            | (((rd as u8) & 0x3) << 3)
            | (((rs1 as u8) & 0x3) << 1)
            | ((rs2 as u8) & 1);

        let rb = regs;
        let mb = mem;
        regs[rd] = res;
        mem[rd] = res;
        let ra = regs;
        let ma = mem;

        steps.push(StepState {
            pc: ((i * 4) & 0xFF) as u8,
            op,
            rd,
            rs1,
            rs2,
            val_a: a,
            val_b: b,
            result: res,
            carry,
            carry_bits: c_out,
            zero,
            neg,
            ovf,
            inst_word,
            regs_before: rb,
            regs_after: ra,
            mem_before: mb,
            mem_after: ma,
        });
    }
    steps
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoxRole {
    Periph,
    Core,
}

#[derive(Clone)]
struct BoxSpec {
    name: &'static str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    role: BoxRole,
}

/// Named IC boxes, used to index per-frame pulse state without hashing (M11, L10).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BoxId {
    Clk,
    Io,
    Alu,
    Mem,
    Pc,
    Decode,
    Pipe,
    Reg,
}

impl BoxId {
    const COUNT: usize = 8;

    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "CLK" => Self::Clk,
            "I/O" => Self::Io,
            "ALU" => Self::Alu,
            "MEM" => Self::Mem,
            "PC" => Self::Pc,
            "DECODE" => Self::Decode,
            "PIPE" => Self::Pipe,
            "REG" => Self::Reg,
            _ => return None,
        })
    }

    const fn idx(self) -> usize {
        self as usize
    }
}

/// Pipeline stage of a bus trace, precomputed from its stage string (M11).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Clk,
    PcDec,
    Ctrl,
    OpA,
    OpB,
    AluExt,
    MemExt,
    Wb,
    AluMem,
    Dma,
    Other,
}

impl Stage {
    fn from_name(name: &str) -> Self {
        match name {
            "clk" => Self::Clk,
            "pc_dec" => Self::PcDec,
            "ctrl" => Self::Ctrl,
            "op_a" => Self::OpA,
            "op_b" => Self::OpB,
            "alu_ext" => Self::AluExt,
            "mem_ext" => Self::MemExt,
            "wb" => Self::Wb,
            "alu_mem" => Self::AluMem,
            "dma" => Self::Dma,
            _ => Self::Other,
        }
    }
}

struct BitTrace {
    points: Vec<(i32, i32)>,
    /// `is_via[i]` is true when `points[i]` is one of this trace's via positions.
    is_via: Vec<bool>,
    src: Option<BoxId>,
    dst: Option<BoxId>,
    src_is_exec: bool,
    /// Indices into `FullLayout::pins` (deduplicated pin positions).
    src_pin: Option<usize>,
    dst_pin: Option<usize>,
    stage: Stage,
    bit_idx: usize,
    speed: f64,
    period: f64,
    phase: f64,
    trail_len: f64,
}

struct StaticCell {
    x: i32,
    y: i32,
    glyph: char,
    role: RoleColor,
    attrs: u8,
}

struct FullLayout {
    cols: usize,
    rows: usize,
    boxes: HashMap<&'static str, BoxSpec>,
    alu_x: i32,
    alu_y: i32,
    alu_w: i32,
    alu_h: i32,
    alu_notch_y: i32,
    traces: Vec<BitTrace>,
    static_cells: Vec<StaticCell>,
    /// Unique trace endpoint pin positions, in first-seen order.
    pins: Vec<(i32, i32)>,
}

fn append_seg(pts: &mut Vec<(i32, i32)>, x0: i32, y0: i32, x1: i32, y1: i32) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs());
    if steps == 0 {
        if pts.last().copied() != Some((x0, y0)) {
            pts.push((x0, y0));
        }
        return;
    }
    let sx = dx.signum();
    let sy = dy.signum();
    let start = if pts.last().copied() == Some((x0, y0)) {
        1
    } else {
        0
    };
    for s in start..=steps {
        pts.push((x0 + sx * s, y0 + sy * s));
    }
}

fn route_chamfer_h(x0: i32, y0: i32, x1: i32, y1: i32, diag_left_x: i32) -> Vec<(i32, i32)> {
    if x0 > x1 {
        let mut rev = route_chamfer_h(x1, y1, x0, y0, diag_left_x);
        rev.reverse();
        return rev;
    }
    let mut pts = Vec::new();
    let ady = (y1 - y0).abs();
    if ady == 0 {
        append_seg(&mut pts, x0, y0, x1, y1);
        return pts;
    }
    if x1 - x0 <= ady + 1 {
        let mid_x = (x0 + x1).div_euclid(2);
        append_seg(&mut pts, x0, y0, mid_x, y0);
        append_seg(&mut pts, mid_x, y0, mid_x, y1);
        append_seg(&mut pts, mid_x, y1, x1, y1);
        return pts;
    }
    let dlx = x0.max(diag_left_x.min(x1 - ady - 1));
    let drx = dlx + ady;
    append_seg(&mut pts, x0, y0, dlx, y0);
    append_seg(&mut pts, dlx, y0, drx, y1);
    append_seg(&mut pts, drx, y1, x1, y1);
    pts
}

fn route_ortho(waypoints: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut pts = Vec::new();
    for w in waypoints.windows(2) {
        append_seg(&mut pts, w[0].0, w[0].1, w[1].0, w[1].1);
    }
    pts
}

fn glyphs_for_path(
    pts: &[(i32, i32)],
    src_pin: Option<(i32, i32)>,
    dst_pin: Option<(i32, i32)>,
    single_glyph: char,
) -> Vec<char> {
    let n = pts.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![single_glyph];
    }
    if pts[0].0 > pts[n - 1].0 {
        let mut reversed: Vec<(i32, i32)> = pts.iter().copied().rev().collect();
        let mut rev = glyphs_for_path(&reversed, dst_pin, src_pin, single_glyph);
        let _ = &mut reversed;
        rev.reverse();
        return rev;
    }

    fn step_glyph(dx0: i32, dy0: i32, dx1: i32, dy1: i32) -> char {
        if dx0 != 0 && dy0 != 0 {
            return if dx0 * dy0 > 0 { '\\' } else { '/' };
        }
        if dx1 != 0 && dy1 != 0 {
            return if dx0 != 0 { '─' } else { '│' };
        }
        if dx0 == dx1 && dy0 == dy1 {
            return if dx0 != 0 { '─' } else { '│' };
        }
        let a = (-dx0, -dy0);
        let b = (dx1, dy1);
        let has = |p: (i32, i32), q: (i32, i32)| (a == p && b == q) || (a == q && b == p);
        if has((1, 0), (0, 1)) {
            '┌'
        } else if has((-1, 0), (0, 1)) {
            '┐'
        } else if has((1, 0), (0, -1)) {
            '└'
        } else if has((-1, 0), (0, -1)) {
            '┘'
        } else if dx1 != 0 {
            '─'
        } else {
            '│'
        }
    }

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i == 0 {
            let dx1 = pts[1].0 - pts[0].0;
            let dy1 = pts[1].1 - pts[0].1;
            if let Some(sp) = src_pin {
                out.push(step_glyph(pts[0].0 - sp.0, pts[0].1 - sp.1, dx1, dy1));
            } else if dx1 != 0 && dy1 != 0 {
                out.push(if dx1 * dy1 > 0 { '\\' } else { '/' });
            } else {
                out.push(if dx1 != 0 { '─' } else { '│' });
            }
        } else if i == n - 1 {
            let dx0 = pts[n - 1].0 - pts[n - 2].0;
            let dy0 = pts[n - 1].1 - pts[n - 2].1;
            if let Some(dp) = dst_pin {
                out.push(step_glyph(
                    dx0,
                    dy0,
                    dp.0 - pts[n - 1].0,
                    dp.1 - pts[n - 1].1,
                ));
            } else if dx0 != 0 && dy0 != 0 {
                out.push(if dx0 * dy0 > 0 { '\\' } else { '/' });
            } else {
                out.push(if dx0 != 0 { '─' } else { '│' });
            }
        } else {
            out.push(step_glyph(
                pts[i].0 - pts[i - 1].0,
                pts[i].1 - pts[i - 1].1,
                pts[i + 1].0 - pts[i].0,
                pts[i + 1].1 - pts[i].1,
            ));
        }
    }
    out
}

fn add_box_frame(cells: &mut Vec<StaticCell>, b: &BoxSpec, pin_map: &HashMap<(i32, i32), char>) {
    let x0 = b.x;
    let y0 = b.y;
    let x1 = x0 + b.w - 1;
    let y1 = y0 + b.h - 1;
    let frame_role = if b.role == BoxRole::Periph {
        RoleColor::IcFrame
    } else {
        RoleColor::CoreFrame
    };
    let label_role = if b.role == BoxRole::Periph {
        RoleColor::IcLabel
    } else {
        RoleColor::CoreLabel
    };

    cells.push(StaticCell {
        x: x0,
        y: y0,
        glyph: '┌',
        role: frame_role,
        attrs: 0,
    });
    cells.push(StaticCell {
        x: x1,
        y: y0,
        glyph: '┐',
        role: frame_role,
        attrs: 0,
    });
    cells.push(StaticCell {
        x: x0,
        y: y1,
        glyph: '└',
        role: frame_role,
        attrs: 0,
    });
    cells.push(StaticCell {
        x: x1,
        y: y1,
        glyph: '┘',
        role: frame_role,
        attrs: 0,
    });

    let padded = format!(" {} ", b.name);
    let label_chars: Vec<char> = if (padded.chars().count() as i32) > b.w - 2 {
        b.name.chars().take((b.w - 2).max(1) as usize).collect()
    } else {
        padded.chars().collect()
    };
    let lx = x0 + ((b.w - label_chars.len() as i32) / 2).max(1);

    for cx in (x0 + 1)..x1 {
        if let Some(&pg) = pin_map.get(&(cx, y0)) {
            cells.push(StaticCell {
                x: cx,
                y: y0,
                glyph: pg,
                role: RoleColor::IcPin,
                attrs: 0,
            });
        } else if cx >= lx && cx < lx + label_chars.len() as i32 {
            cells.push(StaticCell {
                x: cx,
                y: y0,
                glyph: label_chars[(cx - lx) as usize],
                role: label_role,
                attrs: 1,
            });
        } else {
            cells.push(StaticCell {
                x: cx,
                y: y0,
                glyph: '─',
                role: frame_role,
                attrs: 0,
            });
        }
        if let Some(&bg) = pin_map.get(&(cx, y1)) {
            cells.push(StaticCell {
                x: cx,
                y: y1,
                glyph: bg,
                role: RoleColor::IcPin,
                attrs: 0,
            });
        } else {
            cells.push(StaticCell {
                x: cx,
                y: y1,
                glyph: '─',
                role: frame_role,
                attrs: 0,
            });
        }
    }

    for cy in (y0 + 1)..y1 {
        if let Some(&lg) = pin_map.get(&(x0, cy)) {
            cells.push(StaticCell {
                x: x0,
                y: cy,
                glyph: lg,
                role: RoleColor::IcPin,
                attrs: 0,
            });
        } else {
            cells.push(StaticCell {
                x: x0,
                y: cy,
                glyph: '│',
                role: frame_role,
                attrs: 0,
            });
        }
        if let Some(&rg) = pin_map.get(&(x1, cy)) {
            cells.push(StaticCell {
                x: x1,
                y: cy,
                glyph: rg,
                role: RoleColor::IcPin,
                attrs: 0,
            });
        } else {
            cells.push(StaticCell {
                x: x1,
                y: cy,
                glyph: '│',
                role: frame_role,
                attrs: 0,
            });
        }
    }
}

fn add_exec_wedge(cells: &mut Vec<StaticCell>, ax: i32, ay: i32, aw: i32, ah: i32) -> i32 {
    let mid_y = ay + ah / 2;
    let x1 = ax + aw - 1;
    let y1 = ay + ah - 1;
    let taper = (ah / 4).max(2);
    let notch_d = (aw / 6).clamp(2, 3);
    let flat_top_end = x1 - taper;

    cells.push(StaticCell {
        x: ax,
        y: ay,
        glyph: '┌',
        role: RoleColor::AluFrame,
        attrs: 1,
    });
    for cx in (ax + 1)..=flat_top_end {
        cells.push(StaticCell {
            x: cx,
            y: ay,
            glyph: '─',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }
    for step in 1..taper {
        cells.push(StaticCell {
            x: flat_top_end + step,
            y: ay + step,
            glyph: '╲',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }
    cells.push(StaticCell {
        x: x1,
        y: ay + taper,
        glyph: '┐',
        role: RoleColor::AluFrame,
        attrs: 1,
    });

    cells.push(StaticCell {
        x: ax,
        y: y1,
        glyph: '└',
        role: RoleColor::AluFrame,
        attrs: 1,
    });
    for cx in (ax + 1)..=flat_top_end {
        cells.push(StaticCell {
            x: cx,
            y: y1,
            glyph: '─',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }
    for step in 1..taper {
        cells.push(StaticCell {
            x: flat_top_end + step,
            y: y1 - step,
            glyph: '╱',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }
    cells.push(StaticCell {
        x: x1,
        y: y1 - taper,
        glyph: '┘',
        role: RoleColor::AluFrame,
        attrs: 1,
    });

    for cy in (ay + taper + 1)..(y1 - taper) {
        cells.push(StaticCell {
            x: x1,
            y: cy,
            glyph: '│',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }

    let notch_top = if ah >= 11 { mid_y - 2 } else { mid_y - 1 };
    let notch_bot = if ah >= 11 { mid_y + 2 } else { mid_y + 1 };
    for cy in (ay + 1)..notch_top {
        cells.push(StaticCell {
            x: ax,
            y: cy,
            glyph: '│',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }
    for cy in (notch_bot + 1)..y1 {
        cells.push(StaticCell {
            x: ax,
            y: cy,
            glyph: '│',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }

    if ah >= 11 {
        cells.push(StaticCell {
            x: ax,
            y: notch_top,
            glyph: '└',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax + 1,
            y: notch_top,
            glyph: '╲',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax + 2,
            y: mid_y - 1,
            glyph: '╲',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax + notch_d.min(3),
            y: mid_y,
            glyph: '>',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax + 2,
            y: mid_y + 1,
            glyph: '╱',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax + 1,
            y: notch_bot,
            glyph: '╱',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax,
            y: notch_bot,
            glyph: '┌',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    } else {
        cells.push(StaticCell {
            x: ax,
            y: notch_top,
            glyph: '╲',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax + 1,
            y: mid_y,
            glyph: '>',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
        cells.push(StaticCell {
            x: ax,
            y: notch_bot,
            glyph: '╱',
            role: RoleColor::AluFrame,
            attrs: 1,
        });
    }

    let alu_tag = " EXEC·ALU ";
    let tx = ax + 3;
    for (i, ch) in alu_tag.chars().enumerate() {
        if tx + i as i32 >= flat_top_end {
            break;
        }
        cells.push(StaticCell {
            x: tx + i as i32,
            y: ay,
            glyph: ch,
            role: RoleColor::CoreLabel,
            attrs: 1,
        });
    }

    for cy in [ay + 1, y1 - 1] {
        for cx in (ax + 2)..flat_top_end {
            if (cx + cy).rem_euclid(2) == 0 {
                cells.push(StaticCell {
                    x: cx,
                    y: cy,
                    glyph: '░',
                    role: RoleColor::AluDim,
                    attrs: 2,
                });
            }
        }
    }

    mid_y
}

fn add_silkscreen_text(
    cells: &mut Vec<StaticCell>,
    occupied: &HashSet<(i32, i32)>,
    x: i32,
    y: i32,
    text: &str,
    cols: i32,
    rows: i32,
) {
    if y < 1 || y >= rows - 1 {
        return;
    }
    for (i, ch) in text.chars().enumerate() {
        let px = x + i as i32;
        if px >= 2 && px < cols - 2 && !occupied.contains(&(px, y)) {
            cells.push(StaticCell {
                x: px,
                y,
                glyph: ch,
                role: RoleColor::BoardDim,
                attrs: 2,
            });
        }
    }
}

fn bundle_diag(
    x_left: i32,
    x_right: i32,
    dy_abs: i32,
    lane: i32,
    n_lanes: i32,
    rising: bool,
) -> i32 {
    let center = (x_left + x_right) / 2 - dy_abs / 2;
    if rising {
        center - (n_lanes - 1) + lane * 2
    } else {
        center + (n_lanes - 1) - lane * 2
    }
}

fn build_layout(cols: usize, rows: usize) -> FullLayout {
    let cols_i = cols as i32;
    let rows_i = rows as i32;
    let mut static_cells: Vec<StaticCell> = Vec::new();
    let mut traces: Vec<BitTrace> = Vec::new();
    let mut pin_map: HashMap<(i32, i32), char> = HashMap::new();

    let mut add_pin = |px: i32, py: i32, dir: PinDir| -> (i32, i32) {
        pin_map.insert((px, py), dir.glyph());
        (px, py)
    };

    struct TraceSpec {
        pts: Vec<(i32, i32)>,
        vias_frac: &'static [f64],
        src: &'static str,
        dst: &'static str,
        src_pin: Option<(i32, i32)>,
        dst_pin: Option<(i32, i32)>,
        stage: &'static str,
        bit_idx: usize,
        speed: f64,
        period: f64,
        phase: f64,
        trail_len: f64,
        single_glyph: char,
    }

    let mut raw_traces: Vec<TraceSpec> = Vec::new();

    let mut push_trace = |pts: Vec<(i32, i32)>,
                          vias_frac: &'static [f64],
                          src: &'static str,
                          dst: &'static str,
                          src_pin: Option<(i32, i32)>,
                          dst_pin: Option<(i32, i32)>,
                          stage: &'static str,
                          bit_idx: usize,
                          speed: f64,
                          period: f64,
                          phase: f64,
                          trail_len: f64,
                          single_glyph: char| {
        if pts.is_empty() {
            return;
        }
        raw_traces.push(TraceSpec {
            pts,
            vias_frac,
            src,
            dst,
            src_pin,
            dst_pin,
            stage,
            bit_idx,
            speed,
            period,
            phase,
            trail_len,
            single_glyph,
        });
    };

    let mut silkscreen_labels: Vec<(i32, i32, String)> = Vec::new();
    let mut passives: Vec<(i32, i32, char)> = Vec::new();
    let mut boxes: HashMap<&'static str, BoxSpec> = HashMap::new();
    let alu_x: i32;
    let alu_y: i32;
    let alu_w: i32;
    let alu_h: i32;
    let mode: &str;

    if cols_i >= 96 && rows_i >= 30 {
        mode = "wide";
        let lx = 2;
        let pw = if cols_i >= 108 { 16 } else { 15 };
        let rx = cols_i - 2 - pw;

        let clk = BoxSpec {
            name: "CLK",
            x: lx,
            y: 4,
            w: pw,
            h: 9,
            role: BoxRole::Periph,
        };
        let io_b = BoxSpec {
            name: "I/O",
            x: lx,
            y: rows_i - 13,
            w: pw,
            h: 9,
            role: BoxRole::Periph,
        };
        let alu_ext = BoxSpec {
            name: "ALU",
            x: rx,
            y: 4,
            w: pw,
            h: 9,
            role: BoxRole::Periph,
        };
        let mem_ext = BoxSpec {
            name: "MEM",
            x: rx,
            y: rows_i - 13,
            w: pw,
            h: 9,
            role: BoxRole::Periph,
        };

        let center_l = lx + pw + 6;
        let center_r = rx - 6;
        let core_w = center_r - center_l + 1;
        let cx0 = center_l + ((core_w - 60) / 2).max(0);
        let cy0 = ((rows_i - 23) / 2).max(5);

        let pc_b = BoxSpec {
            name: "PC / FETCH",
            x: cx0,
            y: cy0,
            w: 17,
            h: 6,
            role: BoxRole::Core,
        };
        let dec_b = BoxSpec {
            name: "DECODE / CTRL",
            x: cx0 + 21,
            y: cy0,
            w: 22,
            h: 6,
            role: BoxRole::Core,
        };
        let pipe_b = BoxSpec {
            name: "PIPELINE",
            x: cx0 + 47,
            y: cy0,
            w: 13,
            h: 6,
            role: BoxRole::Core,
        };
        let reg_b = BoxSpec {
            name: "REG FILE",
            x: cx0,
            y: cy0 + 8,
            w: 21,
            h: 13,
            role: BoxRole::Core,
        };
        alu_x = cx0 + 30;
        alu_y = cy0 + 8;
        alu_w = 22;
        alu_h = 13;

        // --- Outer PCB Peripheral Buses ---
        let clk_tx = clk.x + 2;
        let alu_tx = alu_ext.x + alu_ext.w - 3;
        let sp = add_pin(clk_tx, clk.y, PinDir::Up);
        let dp = add_pin(alu_tx, alu_ext.y, PinDir::Up);
        let pts = route_ortho(&[
            (clk_tx, clk.y - 1),
            (clk_tx, 2),
            (alu_tx, 2),
            (alu_tx, alu_ext.y - 1),
        ]);
        push_trace(
            pts,
            &[0.28, 0.50, 0.72],
            "CLK",
            "ALU",
            Some(sp),
            Some(dp),
            "clk",
            0,
            38.0,
            1.0,
            0.15,
            8.0,
            '─',
        );

        let clk_drop_x = clk.x + 2;
        let sp = add_pin(clk_drop_x, clk.y + clk.h - 1, PinDir::Down);
        let dp = add_pin(clk_drop_x, io_b.y, PinDir::Up);
        let pts = route_ortho(&[(clk_drop_x, clk.y + clk.h), (clk_drop_x, io_b.y - 1)]);
        push_trace(
            pts,
            &[0.5],
            "CLK",
            "I/O",
            Some(sp),
            Some(dp),
            "clk",
            1,
            24.0,
            1.0,
            0.45,
            5.5,
            '│',
        );

        for (lane, vx) in [alu_ext.x + 2, alu_ext.x + alu_ext.w - 3]
            .into_iter()
            .enumerate()
        {
            let sp = add_pin(vx, alu_ext.y + alu_ext.h - 1, PinDir::Down);
            let dp = add_pin(vx, mem_ext.y, PinDir::Up);
            let pts = route_ortho(&[(vx, alu_ext.y + alu_ext.h), (vx, mem_ext.y - 1)]);
            push_trace(
                pts,
                &[0.5],
                "ALU",
                "MEM",
                Some(sp),
                Some(dp),
                "alu_mem",
                3 - lane * 2,
                22.0,
                1.4,
                0.30 + lane as f64 * 0.5,
                5.0,
                '│',
            );
        }

        let base_by = (io_b.y + io_b.h).max(mem_ext.y + mem_ext.h);
        for lane in 0..2 {
            let by = base_by + lane;
            if by >= rows_i - 1 {
                continue;
            }
            let ix = io_b.x + io_b.w - 4 - lane * 4;
            let mx = mem_ext.x + 3 + lane * 4;
            if lane == 0 {
                let sp = add_pin(ix, io_b.y + io_b.h - 1, PinDir::Down);
                let dp = add_pin(mx, mem_ext.y + mem_ext.h - 1, PinDir::Down);
                let pts = route_ortho(&[
                    (ix, io_b.y + io_b.h),
                    (ix, by),
                    (mx, by),
                    (mx, mem_ext.y + mem_ext.h),
                ]);
                push_trace(
                    pts,
                    &[0.30, 0.70],
                    "I/O",
                    "MEM",
                    Some(sp),
                    Some(dp),
                    "dma",
                    3,
                    38.0,
                    1.8,
                    0.20,
                    8.0,
                    '─',
                );
            } else {
                let sp = add_pin(mx, mem_ext.y + mem_ext.h - 1, PinDir::Down);
                let dp = add_pin(ix, io_b.y + io_b.h - 1, PinDir::Down);
                let pts = route_ortho(&[
                    (mx, mem_ext.y + mem_ext.h),
                    (mx, by),
                    (ix, by),
                    (ix, io_b.y + io_b.h),
                ]);
                push_trace(
                    pts,
                    &[0.50],
                    "MEM",
                    "I/O",
                    Some(sp),
                    Some(dp),
                    "dma",
                    1,
                    36.0,
                    1.8,
                    0.95,
                    8.0,
                    '─',
                );
            }
        }

        // --- Peripheral <-> Open CPU Core Chamfered Buses ---
        for lane in 0..2 {
            let sy = clk.y + 3 + lane;
            let dy = pc_b.y + 2 + lane;
            let sp = add_pin(clk.x + clk.w - 1, sy, PinDir::Right);
            let dp = add_pin(pc_b.x, dy, PinDir::Left);
            let dlx = bundle_diag(clk.x + clk.w, pc_b.x - 1, (dy - sy).abs(), lane, 2, false);
            let pts = route_chamfer_h(sp.0 + 1, sy, dp.0 - 1, dy, dlx);
            let vias: &'static [f64] = if lane == 0 { &[0.5] } else { &[] };
            push_trace(
                pts,
                vias,
                "CLK",
                "PC",
                Some(sp),
                Some(dp),
                "clk",
                lane as usize,
                26.0,
                1.0,
                0.10 + lane as f64 * 0.35,
                5.0,
                '─',
            );
        }

        for lane in 0..3 {
            let iy = io_b.y + 2 + lane;
            let ry = reg_b.y + reg_b.h - 4 + lane;
            let dlx = bundle_diag(io_b.x + io_b.w, reg_b.x - 1, (ry - iy).abs(), lane, 3, true);
            if lane != 1 {
                let sp = add_pin(io_b.x + io_b.w - 1, iy, PinDir::Right);
                let dp = add_pin(reg_b.x, ry, PinDir::Left);
                let pts = route_chamfer_h(sp.0 + 1, iy, dp.0 - 1, ry, dlx);
                let vias: &'static [f64] = if lane == 0 { &[0.5] } else { &[] };
                push_trace(
                    pts,
                    vias,
                    "I/O",
                    "REG",
                    Some(sp),
                    Some(dp),
                    "io_ext",
                    (3 - lane) as usize,
                    26.0,
                    1.6,
                    0.25 + lane as f64 * 0.30,
                    5.0,
                    '─',
                );
            } else {
                let sp = add_pin(reg_b.x, ry, PinDir::Left);
                let dp = add_pin(io_b.x + io_b.w - 1, iy, PinDir::Right);
                let pts = route_chamfer_h(sp.0 - 1, ry, dp.0 + 1, iy, dlx);
                push_trace(
                    pts,
                    &[],
                    "REG",
                    "I/O",
                    Some(sp),
                    Some(dp),
                    "io_ext",
                    2,
                    26.0,
                    1.6,
                    0.80,
                    5.0,
                    '─',
                );
            }
        }

        for lane in 0..3 {
            let sy = alu_y + 3 + lane;
            let ay = alu_ext.y + 3 + lane;
            let dlx = bundle_diag(alu_x + alu_w, alu_ext.x - 1, (ay - sy).abs(), lane, 3, true);
            if lane != 1 {
                let sp = (alu_x + alu_w - 1, sy);
                let dp = add_pin(alu_ext.x, ay, PinDir::Left);
                let pts = route_chamfer_h(alu_x + alu_w, sy, dp.0 - 1, ay, dlx);
                let vias: &'static [f64] = if lane == 0 { &[0.5] } else { &[] };
                push_trace(
                    pts,
                    vias,
                    "EXEC",
                    "ALU",
                    Some(sp),
                    Some(dp),
                    "alu_ext",
                    (3 - lane) as usize,
                    28.0,
                    1.6,
                    0.0,
                    6.0,
                    '─',
                );
            } else {
                let sp = add_pin(alu_ext.x, ay, PinDir::Left);
                let dp = (alu_x + alu_w - 1, sy);
                let pts = route_chamfer_h(sp.0 - 1, ay, alu_x + alu_w, sy, dlx);
                push_trace(
                    pts,
                    &[],
                    "ALU",
                    "EXEC",
                    Some(sp),
                    Some(dp),
                    "alu_ext",
                    2,
                    26.0,
                    1.6,
                    0.55,
                    5.5,
                    '─',
                );
            }
        }

        for lane in 0..3 {
            let sy = alu_y + alu_h - 6 + lane;
            let my = mem_ext.y + 2 + lane;
            let dlx = bundle_diag(
                alu_x + alu_w,
                mem_ext.x - 1,
                (my - sy).abs(),
                lane,
                3,
                false,
            );
            if lane != 1 {
                let sp = (alu_x + alu_w - 1, sy);
                let dp = add_pin(mem_ext.x, my, PinDir::Left);
                let pts = route_chamfer_h(alu_x + alu_w, sy, dp.0 - 1, my, dlx);
                let vias: &'static [f64] = if lane == 2 { &[0.5] } else { &[] };
                push_trace(
                    pts,
                    vias,
                    "EXEC",
                    "MEM",
                    Some(sp),
                    Some(dp),
                    "mem_ext",
                    (3 - lane) as usize,
                    28.0,
                    1.6,
                    0.0,
                    6.0,
                    '─',
                );
            } else {
                let sp = add_pin(mem_ext.x, my, PinDir::Left);
                let dp = (alu_x + alu_w - 1, sy);
                let pts = route_chamfer_h(sp.0 - 1, my, alu_x + alu_w, sy, dlx);
                push_trace(
                    pts,
                    &[],
                    "MEM",
                    "EXEC",
                    Some(sp),
                    Some(dp),
                    "mem_ext",
                    1,
                    26.0,
                    1.6,
                    0.65,
                    5.5,
                    '─',
                );
            }
        }

        // --- Internal Open CPU Core Datapath Buses ---
        for bi in 0..4 {
            let ly = pc_b.y + 1 + bi;
            let sp = add_pin(pc_b.x + pc_b.w - 1, ly, PinDir::Right);
            let dp = add_pin(dec_b.x, ly, PinDir::Left);
            let pts = route_ortho(&[(sp.0 + 1, ly), (dp.0 - 1, ly)]);
            push_trace(
                pts,
                &[],
                "PC",
                "DECODE",
                Some(sp),
                Some(dp),
                "pc_dec",
                (3 - bi) as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        for bi in 0..2 {
            let ly = dec_b.y + 2 + bi;
            let sp = add_pin(dec_b.x + dec_b.w - 1, ly, PinDir::Right);
            let dp = add_pin(pipe_b.x, ly, PinDir::Left);
            let pts = route_ortho(&[(sp.0 + 1, ly), (dp.0 - 1, ly)]);
            push_trace(
                pts,
                &[],
                "DECODE",
                "PIPE",
                Some(sp),
                Some(dp),
                "ctrl",
                bi as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        for (bi, tx) in [reg_b.x + 15, alu_x + 5].into_iter().enumerate() {
            let sy = dec_b.y + dec_b.h;
            let dy = (if bi == 0 { reg_b.y } else { alu_y }) - 1;
            let (sp, pts) = if tx > dec_b.x && tx < dec_b.x + dec_b.w - 1 {
                let sp = add_pin(tx, dec_b.y + dec_b.h - 1, PinDir::Down);
                (sp, route_ortho(&[(tx, sy), (tx, dy)]))
            } else {
                let sx = if bi == 0 {
                    dec_b.x + 3
                } else {
                    dec_b.x + dec_b.w - 4
                };
                let sp = add_pin(sx, dec_b.y + dec_b.h - 1, PinDir::Down);
                (sp, route_ortho(&[(sx, sy), (tx, sy), (tx, dy)]))
            };
            push_trace(
                pts,
                &[],
                "DECODE",
                if bi == 0 { "REG" } else { "EXEC" },
                Some(sp),
                None,
                "ctrl",
                bi + 1,
                26.0,
                1.6,
                0.0,
                5.5,
                '│',
            );
        }

        for bi in 0..4 {
            let ly = alu_y + 1 + bi;
            let sp = add_pin(reg_b.x + reg_b.w - 1, ly, PinDir::Right);
            let pts = route_ortho(&[(sp.0 + 1, ly), (alu_x - 1, ly)]);
            let vias: &'static [f64] = if bi == 0 { &[0.5] } else { &[] };
            push_trace(
                pts,
                vias,
                "REG",
                "EXEC",
                Some(sp),
                None,
                "op_a",
                (3 - bi) as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        for bi in 0..4 {
            let ly = alu_y + alu_h - 5 + bi;
            let sp = add_pin(reg_b.x + reg_b.w - 1, ly, PinDir::Right);
            let pts = route_ortho(&[(sp.0 + 1, ly), (alu_x - 1, ly)]);
            let vias: &'static [f64] = if bi == 3 { &[0.5] } else { &[] };
            push_trace(
                pts,
                vias,
                "REG",
                "EXEC",
                Some(sp),
                None,
                "op_b",
                (3 - bi) as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        for bi in 0..2 {
            let tap_x = alu_x + alu_w - 6 + bi * 3;
            let bot_y = alu_y + alu_h + 1 + bi;
            let reg_in_x = reg_b.x + 12 - bi * 4;
            if bot_y < base_by - 1 {
                let dp = add_pin(reg_in_x, reg_b.y + reg_b.h - 1, PinDir::Down);
                let pts = route_ortho(&[
                    (tap_x, alu_y + alu_h),
                    (tap_x, bot_y),
                    (reg_in_x, bot_y),
                    (reg_in_x, reg_b.y + reg_b.h),
                ]);
                push_trace(
                    pts,
                    &[0.4, 0.72],
                    "EXEC",
                    "REG",
                    None,
                    Some(dp),
                    "wb",
                    (3 - bi * 2) as usize,
                    26.0,
                    1.6,
                    0.0,
                    5.5,
                    '─',
                );
            }
        }

        silkscreen_labels.extend([
            (cx0 + 18, 3, "CLK_RAIL 48MHz".to_string()),
            (reg_b.x + reg_b.w + 1, alu_y, "OP_A 4b".to_string()),
            (
                reg_b.x + reg_b.w + 1,
                alu_y + alu_h - 1,
                "OP_B 4b".to_string(),
            ),
            (reg_b.x + 15, alu_y + alu_h + 1, "WB[3:0]".to_string()),
            (cols_i / 2 - 4, base_by - 1, "DMA[3:0]".to_string()),
            (lx + 6, clk.y + clk.h + 2, "C1 ┤├".to_string()),
            (lx + 6, clk.y + clk.h + 4, "R1 ▒▒".to_string()),
            (lx + 6, io_b.y - 3, "C2 ┤├".to_string()),
            (rx + 4, alu_ext.y + alu_ext.h + 2, "C3 ┤├".to_string()),
            (rx + 4, mem_ext.y - 3, "R2 ▒▒".to_string()),
        ]);
        passives.extend([
            (lx + 1, clk.y + clk.h + 3, '⊕'),
            (rx + pw, alu_ext.y + alu_ext.h + 3, '⊕'),
            (cx0 - 2, cy0 - 1, '┌'),
            (cx0 + 61, cy0 - 1, '┐'),
            (cx0 - 2, alu_y + alu_h, '└'),
            (cx0 + 61, alu_y + alu_h, '┘'),
        ]);

        boxes.insert("CLK", clk);
        boxes.insert("I/O", io_b);
        boxes.insert("ALU", alu_ext);
        boxes.insert("MEM", mem_ext);
        boxes.insert("PC", pc_b);
        boxes.insert("DECODE", dec_b);
        boxes.insert("PIPE", pipe_b);
        boxes.insert("REG", reg_b);
    } else if cols_i >= 74 && rows_i >= 22 {
        mode = "std";
        let lx = 1;
        let pw = 11;
        let rx = cols_i - 1 - pw;

        let clk = BoxSpec {
            name: "CLK",
            x: lx,
            y: 3,
            w: pw,
            h: 5,
            role: BoxRole::Periph,
        };
        let io_b = BoxSpec {
            name: "I/O",
            x: lx,
            y: rows_i - 8,
            w: pw,
            h: 5,
            role: BoxRole::Periph,
        };
        let alu_ext = BoxSpec {
            name: "ALU",
            x: rx,
            y: 3,
            w: pw,
            h: 5,
            role: BoxRole::Periph,
        };
        let mem_ext = BoxSpec {
            name: "MEM",
            x: rx,
            y: rows_i - 8,
            w: pw,
            h: 5,
            role: BoxRole::Periph,
        };

        let center_l = lx + pw + 4;
        let center_r = rx - 4;
        let core_w = center_r - center_l + 1;
        let cx0 = center_l + ((core_w - 44) / 2).max(0);
        let cy0 = 3;

        let pc_b = BoxSpec {
            name: "PC",
            x: cx0,
            y: cy0,
            w: 12,
            h: 4,
            role: BoxRole::Core,
        };
        let dec_b = BoxSpec {
            name: "DECODE",
            x: cx0 + 16,
            y: cy0,
            w: 16,
            h: 4,
            role: BoxRole::Core,
        };
        let reg_b = BoxSpec {
            name: "REG FILE",
            x: cx0,
            y: cy0 + 6,
            w: 15,
            h: 11,
            role: BoxRole::Core,
        };
        alu_x = cx0 + 23;
        alu_y = cy0 + 6;
        alu_w = 17;
        alu_h = 11;

        let clk_tx = clk.x + 2;
        let alu_tx = alu_ext.x + alu_ext.w - 3;
        let sp = add_pin(clk_tx, clk.y, PinDir::Up);
        let dp = add_pin(alu_tx, alu_ext.y, PinDir::Up);
        push_trace(
            route_ortho(&[
                (clk_tx, clk.y - 1),
                (clk_tx, 1),
                (alu_tx, 1),
                (alu_tx, alu_ext.y - 1),
            ]),
            &[0.35, 0.65],
            "CLK",
            "ALU",
            Some(sp),
            Some(dp),
            "clk",
            0,
            32.0,
            1.0,
            0.15,
            6.0,
            '─',
        );

        let sp = add_pin(clk_tx, clk.y + clk.h - 1, PinDir::Down);
        let dp = add_pin(clk_tx, io_b.y, PinDir::Up);
        push_trace(
            route_ortho(&[(clk_tx, clk.y + clk.h), (clk_tx, io_b.y - 1)]),
            &[0.5],
            "CLK",
            "I/O",
            Some(sp),
            Some(dp),
            "clk",
            1,
            20.0,
            1.0,
            0.45,
            4.5,
            '│',
        );

        let sp = add_pin(alu_tx, alu_ext.y + alu_ext.h - 1, PinDir::Down);
        let dp = add_pin(alu_tx, mem_ext.y, PinDir::Up);
        push_trace(
            route_ortho(&[(alu_tx, alu_ext.y + alu_ext.h), (alu_tx, mem_ext.y - 1)]),
            &[0.5],
            "ALU",
            "MEM",
            Some(sp),
            Some(dp),
            "alu_mem",
            3,
            20.0,
            1.4,
            0.35,
            4.5,
            '│',
        );

        let by = rows_i - 2;
        let ix = io_b.x + io_b.w - 3;
        let mx = mem_ext.x + 2;
        let sp = add_pin(ix, io_b.y + io_b.h - 1, PinDir::Down);
        let dp = add_pin(mx, mem_ext.y + mem_ext.h - 1, PinDir::Down);
        push_trace(
            route_ortho(&[
                (ix, io_b.y + io_b.h),
                (ix, by),
                (mx, by),
                (mx, mem_ext.y + mem_ext.h),
            ]),
            &[0.5],
            "I/O",
            "MEM",
            Some(sp),
            Some(dp),
            "dma",
            3,
            32.0,
            1.7,
            0.25,
            6.0,
            '─',
        );

        let sp = add_pin(clk.x + clk.w - 1, clk.y + 2, PinDir::Right);
        let dp = add_pin(pc_b.x, pc_b.y + 2, PinDir::Left);
        push_trace(
            route_ortho(&[(sp.0 + 1, sp.1), (dp.0 - 1, dp.1)]),
            &[],
            "CLK",
            "PC",
            Some(sp),
            Some(dp),
            "clk",
            0,
            22.0,
            1.0,
            0.1,
            4.0,
            '─',
        );

        for lane in 0..2 {
            let iy = io_b.y + 1 + lane;
            let ry = reg_b.y + reg_b.h - 3 + lane;
            let sp = add_pin(io_b.x + io_b.w - 1, iy, PinDir::Right);
            let dp = add_pin(reg_b.x, ry, PinDir::Left);
            let dlx = bundle_diag(io_b.x + io_b.w, reg_b.x - 1, (ry - iy).abs(), lane, 2, true);
            push_trace(
                route_chamfer_h(sp.0 + 1, iy, dp.0 - 1, ry, dlx),
                &[],
                "I/O",
                "REG",
                Some(sp),
                Some(dp),
                "io_ext",
                (3 - lane) as usize,
                22.0,
                1.6,
                0.3 + lane as f64 * 0.4,
                4.5,
                '─',
            );
        }

        for lane in 0..2 {
            let sy = alu_y + 2 + lane;
            let ay = alu_ext.y + 2 + lane;
            let dp = add_pin(alu_ext.x, ay, PinDir::Left);
            let dlx = bundle_diag(alu_x + alu_w, alu_ext.x - 1, (ay - sy).abs(), lane, 2, true);
            push_trace(
                route_chamfer_h(alu_x + alu_w, sy, dp.0 - 1, ay, dlx),
                &[],
                "EXEC",
                "ALU",
                None,
                Some(dp),
                "alu_ext",
                (3 - lane) as usize,
                24.0,
                1.6,
                0.0,
                4.5,
                '─',
            );
        }

        for lane in 0..2 {
            let sy = alu_y + alu_h - 4 + lane;
            let my = mem_ext.y + 1 + lane;
            let dp = add_pin(mem_ext.x, my, PinDir::Left);
            let dlx = bundle_diag(
                alu_x + alu_w,
                mem_ext.x - 1,
                (my - sy).abs(),
                lane,
                2,
                false,
            );
            push_trace(
                route_chamfer_h(alu_x + alu_w, sy, dp.0 - 1, my, dlx),
                &[],
                "EXEC",
                "MEM",
                None,
                Some(dp),
                "mem_ext",
                (3 - lane) as usize,
                24.0,
                1.6,
                0.0,
                4.5,
                '─',
            );
        }

        for bi in 0..2 {
            let ly = pc_b.y + 1 + bi;
            let sp = add_pin(pc_b.x + pc_b.w - 1, ly, PinDir::Right);
            let dp = add_pin(dec_b.x, ly, PinDir::Left);
            push_trace(
                route_ortho(&[(sp.0 + 1, ly), (dp.0 - 1, ly)]),
                &[],
                "PC",
                "DECODE",
                Some(sp),
                Some(dp),
                "pc_dec",
                (3 - bi * 2) as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        let sp = add_pin(dec_b.x + 8, dec_b.y + dec_b.h - 1, PinDir::Down);
        push_trace(
            route_ortho(&[(dec_b.x + 8, dec_b.y + dec_b.h), (dec_b.x + 8, alu_y - 1)]),
            &[],
            "DECODE",
            "EXEC",
            Some(sp),
            None,
            "ctrl",
            2,
            26.0,
            1.6,
            0.0,
            5.5,
            '│',
        );

        for bi in 0..3 {
            let ly = alu_y + 1 + bi;
            let sp = add_pin(reg_b.x + reg_b.w - 1, ly, PinDir::Right);
            push_trace(
                route_ortho(&[(sp.0 + 1, ly), (alu_x - 1, ly)]),
                &[],
                "REG",
                "EXEC",
                Some(sp),
                None,
                "op_a",
                (3 - bi) as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }
        for bi in 0..3 {
            let ly = alu_y + alu_h - 4 + bi;
            let sp = add_pin(reg_b.x + reg_b.w - 1, ly, PinDir::Right);
            push_trace(
                route_ortho(&[(sp.0 + 1, ly), (alu_x - 1, ly)]),
                &[],
                "REG",
                "EXEC",
                Some(sp),
                None,
                "op_b",
                (3 - bi) as usize,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        let wb_y = alu_y + alu_h + 1;
        if wb_y < by {
            let dp = add_pin(reg_b.x + 7, reg_b.y + reg_b.h - 1, PinDir::Down);
            push_trace(
                route_ortho(&[
                    (alu_x + 8, alu_y + alu_h),
                    (alu_x + 8, wb_y),
                    (reg_b.x + 7, wb_y),
                    (reg_b.x + 7, reg_b.y + reg_b.h),
                ]),
                &[0.5],
                "EXEC",
                "REG",
                None,
                Some(dp),
                "wb",
                3,
                26.0,
                1.6,
                0.0,
                5.5,
                '─',
            );
        }

        silkscreen_labels.extend([
            (lx + 4, clk.y + clk.h + 2, "C1┤├".to_string()),
            (rx + 2, alu_ext.y + alu_ext.h + 2, "R1▒▒".to_string()),
        ]);

        boxes.insert("CLK", clk);
        boxes.insert("I/O", io_b);
        boxes.insert("ALU", alu_ext);
        boxes.insert("MEM", mem_ext);
        boxes.insert("PC", pc_b);
        boxes.insert("DECODE", dec_b);
        boxes.insert("REG", reg_b);
    } else {
        mode = "compact";
        let rw = (cols_i / 4).clamp(11, 14);
        let rh = (rows_i - 6).clamp(6, 8);
        let cy = ((rows_i - rh) / 2).max(2);
        let reg_b = BoxSpec {
            name: "REG",
            x: 2,
            y: cy,
            w: rw,
            h: rh,
            role: BoxRole::Core,
        };
        alu_w = (cols_i / 3).clamp(11, 15);
        alu_h = (rows_i - 5).clamp(7, 9);
        alu_x = ((cols_i - alu_w) / 2).max(reg_b.x + reg_b.w + 4);
        alu_y = ((rows_i - alu_h) / 2).max(2);
        let mem_ext = BoxSpec {
            name: "MEM",
            x: (alu_x + alu_w + 4).min(cols_i - rw - 2),
            y: cy,
            w: rw,
            h: rh,
            role: BoxRole::Periph,
        };
        push_trace(
            route_ortho(&[(reg_b.x + reg_b.w, alu_y + 1), (alu_x - 1, alu_y + 1)]),
            &[],
            "REG",
            "EXEC",
            None,
            None,
            "op_a",
            3,
            26.0,
            1.6,
            0.0,
            5.5,
            '─',
        );
        push_trace(
            route_ortho(&[
                (reg_b.x + reg_b.w, alu_y + alu_h - 2),
                (alu_x - 1, alu_y + alu_h - 2),
            ]),
            &[],
            "REG",
            "EXEC",
            None,
            None,
            "op_b",
            2,
            26.0,
            1.6,
            0.0,
            5.5,
            '─',
        );
        push_trace(
            route_ortho(&[
                (alu_x + alu_w, alu_y + alu_h / 2),
                (mem_ext.x - 1, alu_y + alu_h / 2),
            ]),
            &[],
            "EXEC",
            "MEM",
            None,
            None,
            "mem_ext",
            3,
            26.0,
            1.6,
            0.0,
            5.5,
            '─',
        );
        boxes.insert("REG", reg_b);
        boxes.insert("MEM", mem_ext);
    }

    // Track occupied cells
    let mut occupied: HashSet<(i32, i32)> = HashSet::new();
    for spec in &raw_traces {
        for &pt in &spec.pts {
            occupied.insert(pt);
        }
    }
    for b in boxes.values() {
        for py in b.y..(b.y + b.h) {
            for px in b.x..(b.x + b.w) {
                occupied.insert((px, py));
            }
        }
    }
    for py in alu_y..(alu_y + alu_h) {
        for px in alu_x..(alu_x + alu_w) {
            occupied.insert((px, py));
        }
    }

    for &(cx, cy, corner) in &[
        (1, 0, '┌'),
        (cols_i - 2, 0, '┐'),
        (1, rows_i - 1, '└'),
        (cols_i - 2, rows_i - 1, '┘'),
    ] {
        static_cells.push(StaticCell {
            x: cx,
            y: cy,
            glyph: corner,
            role: RoleColor::BoardDim,
            attrs: 2,
        });
    }
    for &(cx, cy) in &[
        (3, 0),
        (cols_i - 4, 0),
        (3, rows_i - 1),
        (cols_i - 4, rows_i - 1),
    ] {
        static_cells.push(StaticCell {
            x: cx,
            y: cy,
            glyph: '◎',
            role: RoleColor::BoardVia,
            attrs: 0,
        });
    }

    let header = if mode == "wide" {
        " PCB-REV5 · OPEN CPU CORE · 4-BIT PIPELINE "
    } else {
        " PCB-REV5 · CPU CORE "
    };
    let header_len = header.chars().count() as i32;
    for (idx, ch) in header.chars().enumerate() {
        let tx = 6 + idx as i32;
        if tx < cols_i - 14 {
            static_cells.push(StaticCell {
                x: tx,
                y: 0,
                glyph: ch,
                role: RoleColor::BoardDim,
                attrs: 2,
            });
        }
    }
    if mode == "wide" && cols_i >= 100 {
        for (idx, ch) in "VDD 1.2V · GND".chars().enumerate() {
            let tx = cols_i - 20 + idx as i32;
            if tx > 6 + header_len + 2 {
                static_cells.push(StaticCell {
                    x: tx,
                    y: 0,
                    glyph: ch,
                    role: RoleColor::BoardDim,
                    attrs: 2,
                });
            }
        }
    }

    if mode == "wide" {
        for gx in (cols_i - 18..cols_i - 6).step_by(2) {
            if !occupied.contains(&(gx, rows_i - 1)) {
                static_cells.push(StaticCell {
                    x: gx,
                    y: rows_i - 1,
                    glyph: '╤',
                    role: RoleColor::BoardVia,
                    attrs: 2,
                });
            }
        }
        for gx in (6..18).step_by(2) {
            if !occupied.contains(&(gx, rows_i - 1)) {
                static_cells.push(StaticCell {
                    x: gx,
                    y: rows_i - 1,
                    glyph: '╤',
                    role: RoleColor::BoardVia,
                    attrs: 2,
                });
            }
        }
    }

    for (sx, sy, stext) in &silkscreen_labels {
        add_silkscreen_text(
            &mut static_cells,
            &occupied,
            *sx,
            *sy,
            stext,
            cols_i,
            rows_i,
        );
    }
    for &(px, py, pg) in &passives {
        if px >= 1 && px < cols_i - 1 && py >= 1 && py < rows_i - 1 && !occupied.contains(&(px, py))
        {
            static_cells.push(StaticCell {
                x: px,
                y: py,
                glyph: pg,
                role: RoleColor::BoardDim,
                attrs: 2,
            });
        }
    }

    // Build BitTraces and emit static trace/via cells
    let mut pins: Vec<(i32, i32)> = Vec::new();
    let mut pin_slot = |p: Option<(i32, i32)>| -> Option<usize> {
        let p = p?;
        Some(match pins.iter().position(|&q| q == p) {
            Some(i) => i,
            None => {
                pins.push(p);
                pins.len() - 1
            }
        })
    };
    for spec in raw_traces {
        let mut gl = glyphs_for_path(&spec.pts, spec.src_pin, spec.dst_pin, spec.single_glyph);
        let mut vias = HashSet::new();
        for &frac in spec.vias_frac {
            let idx = (spec.pts.len() as f64 * frac) as usize;
            if idx >= 1 && idx + 1 < spec.pts.len() {
                gl[idx] = '◎';
                vias.insert(spec.pts[idx]);
            }
        }
        for (&(px, py), &g) in spec.pts.iter().zip(gl.iter()) {
            let role = if vias.contains(&(px, py)) {
                RoleColor::Via
            } else {
                RoleColor::TraceDim
            };
            let attrs = if vias.contains(&(px, py)) { 0 } else { 2 };
            static_cells.push(StaticCell {
                x: px,
                y: py,
                glyph: g,
                role,
                attrs,
            });
        }
        let is_via = spec.pts.iter().map(|p| vias.contains(p)).collect();
        traces.push(BitTrace {
            points: spec.pts,
            is_via,
            src: BoxId::from_name(spec.src),
            dst: BoxId::from_name(spec.dst),
            src_is_exec: spec.src == "EXEC",
            src_pin: pin_slot(spec.src_pin),
            dst_pin: pin_slot(spec.dst_pin),
            stage: Stage::from_name(spec.stage),
            bit_idx: spec.bit_idx,
            speed: spec.speed,
            period: spec.period,
            phase: spec.phase,
            trail_len: spec.trail_len,
        });
    }

    for b in boxes.values() {
        add_box_frame(&mut static_cells, b, &pin_map);
    }

    let alu_notch_y = add_exec_wedge(&mut static_cells, alu_x, alu_y, alu_w, alu_h);

    FullLayout {
        cols,
        rows,
        boxes,
        alu_x,
        alu_y,
        alu_w,
        alu_h,
        alu_notch_y,
        traces,
        static_cells,
        pins,
    }
}

/// Per-frame text buffer: large enough for the widest readout (telemetry line).
type Txt = StackStr<128>;

/// Formats into a stack buffer (no heap allocation).
macro_rules! txt {
    ($($arg:tt)*) => {
        Txt::fmt(format_args!($($arg)*))
    };
}

/// Prefix of `s` holding at most `max_chars` chars (borrowed, no allocation).
fn take_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((byte, _)) => &s[..byte],
        None => s,
    }
}

/// `len` chars of `s` rotated left by `shift`, cycling as needed.
fn rot_chars(s: &str, shift: usize, len: usize) -> Txt {
    let mut out = Txt::new();
    let n = s.chars().count();
    if n == 0 {
        return out;
    }
    let sh = shift % n;
    for ch in s.chars().cycle().skip(sh).take(len) {
        let mut b = [0u8; 4];
        let _ = std::fmt::Write::write_str(&mut out, ch.encode_utf8(&mut b));
    }
    out
}

/// Four-cell bar: `on` glyph where the bit (MSB first) of `val` is set.
fn bit_bar(val: u8, bits: u32, on: char, off: char) -> Txt {
    let mut out = Txt::new();
    for i in (0..bits).rev() {
        let ch = if ((val >> i) & 1) != 0 { on } else { off };
        let mut b = [0u8; 4];
        let _ = std::fmt::Write::write_str(&mut out, ch.encode_utf8(&mut b));
    }
    out
}

struct PcbTracesAnim {
    trace_lut: Vec<Rgb>,
    bit1_lut: Vec<Rgb>,
    bit0_lut: Vec<Rgb>,
    clk_lut: Vec<Rgb>,
    ic_lut: Vec<Rgb>,
    alu_lut: Vec<Rgb>,
    exec_trace: Vec<StepState>,
    cached_layout: Option<FullLayout>,
    /// Per-pin strongest spark this frame, indexed like `FullLayout::pins`; reused across frames.
    pin_pulse: Vec<Option<(f64, bool)>>,
}

impl PcbTracesAnim {
    fn role_color(&self, role: RoleColor) -> Rgb {
        match role {
            RoleColor::TraceDim => self.trace_lut[10],
            RoleColor::Via => self.trace_lut[34],
            RoleColor::BoardDim => self.ic_lut[10],
            RoleColor::BoardVia => self.trace_lut[30],
            RoleColor::IcFrame => self.ic_lut[22],
            RoleColor::IcLabel => self.ic_lut[38],
            RoleColor::IcPin => self.trace_lut[36],
            RoleColor::CoreFrame => self.trace_lut[28],
            RoleColor::CoreLabel => self.bit1_lut[40],
            RoleColor::AluFrame => self.alu_lut[28],
            RoleColor::AluDim => self.alu_lut[8],
        }
    }
}

impl Animation for PcbTracesAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols = surf.cols;
        let rows = surf.rows;

        let needs_rebuild = match &self.cached_layout {
            Some(l) => l.cols != cols || l.rows != rows,
            None => true,
        };
        if needs_rebuild {
            let layout = build_layout(cols, rows);
            self.pin_pulse.clear();
            self.pin_pulse.resize(layout.pins.len(), None);
            self.cached_layout = Some(layout);
        }
        let mut pin_pulse = std::mem::take(&mut self.pin_pulse);
        pin_pulse.fill(None);
        if let Some(layout) = self.cached_layout.as_ref() {
            self.render_frame(surf, layout, &mut pin_pulse, t);
        }
        self.pin_pulse = pin_pulse;
    }
}

impl PcbTracesAnim {
    fn render_frame(
        &self,
        surf: &mut Surface,
        layout: &FullLayout,
        pin_pulse: &mut [Option<(f64, bool)>],
        t: f64,
    ) {
        let cols = surf.cols;
        let rows = surf.rows;

        let b1_max = self.bit1_lut.len() - 1;
        let b0_max = self.bit0_lut.len() - 1;
        let clk_max = self.clk_lut.len() - 1;
        let alu_max = self.alu_lut.len() - 1;

        // 1. Stamp static PCB, SMT passives, silkscreen, peripherals, open CPU core, and EXEC wedge.
        for sc in &layout.static_cells {
            surf.set_glyph(
                sc.x,
                sc.y,
                sc.glyph,
                Some(self.role_color(sc.role)),
                sc.attrs,
            );
        }

        // 2. Deterministic real CPU instruction pipeline
        let cycle_sec = 2.0;
        let n_steps = self.exec_trace.len() as i32;
        let step_idx = tick(t, 1.0 / cycle_sec).rem_euclid(n_steps) as usize;
        let phase = t.rem_euclid(cycle_sec) / cycle_sec;
        let cur = &self.exec_trace[step_idx];
        let nxt = &self.exec_trace[(step_idx + 1) % self.exec_trace.len()];
        let prv = &self.exec_trace[(step_idx as i32 - 1).rem_euclid(n_steps) as usize];

        let prog_win = |p: f64, s: f64, e: f64| -> f64 {
            if p < s || p > e {
                -1.0
            } else {
                (p - s) / (e - s).max(1e-6)
            }
        };

        let if_prog = prog_win(phase, 0.00, 0.42);
        let ctrl_prog = prog_win(phase, 0.16, 0.56);
        let op_prog = prog_win(phase, 0.24, 0.68);
        let ex_prog = prog_win(phase, 0.48, 0.85);
        let res_prog = prog_win(phase, 0.64, 0.98);
        let wb_prog = prog_win(phase, 0.72, 1.00);
        let wb_prev = prog_win(phase, 0.00, 0.30);

        // Fixed per-box pulse levels; boxes absent from the layout are never read (L10).
        let mut ic_pulse = [0.0f64; BoxId::COUNT];
        let clk_beat = (1.0 - (t.rem_euclid(0.45) / 0.22)).clamp(0.0, 1.0);
        ic_pulse[BoxId::Clk.idx()] = clk_beat * 0.9;

        // 3. Animate real binary bit shapes & pin sparks on all buses
        let mut active_pkts = 0usize;
        let clk_tick = tick(t, 10.0);
        for (tr_idx, tr) in layout.traces.iter().enumerate() {
            let n_pts = tr.points.len();
            if n_pts == 0 {
                continue;
            }
            let is_clk = tr.stage == Stage::Clk;
            let (prog, bit_val): (f64, u8) = match tr.stage {
                Stage::PcDec => (if_prog, (cur.inst_word >> (tr.bit_idx + 4)) & 1),
                Stage::Ctrl => (ctrl_prog, (cur.op.code() >> (tr.bit_idx % 3)) & 1),
                Stage::OpA => (op_prog, (cur.val_a >> tr.bit_idx) & 1),
                Stage::OpB => (op_prog, (cur.val_b >> tr.bit_idx) & 1),
                Stage::AluExt | Stage::MemExt if tr.src_is_exec => {
                    (res_prog, (cur.result >> tr.bit_idx) & 1)
                }
                Stage::Wb => {
                    if wb_prog >= 0.0 {
                        (wb_prog * 0.55, (cur.result >> tr.bit_idx) & 1)
                    } else if wb_prev >= 0.0 {
                        (0.55 + wb_prev * 0.45, (prv.result >> tr.bit_idx) & 1)
                    } else {
                        (-1.0, 0)
                    }
                }
                _ => {
                    let cyc = (t + tr.phase).rem_euclid(tr.period);
                    let travel = (n_pts as f64 + tr.trail_len) / tr.speed;
                    if cyc >= travel {
                        continue;
                    }
                    let bv = if is_clk {
                        1
                    } else {
                        let word = if matches!(tr.stage, Stage::AluMem | Stage::Dma) {
                            cur.result
                        } else {
                            cur.val_a
                        };
                        (word >> (tr.bit_idx % 4)) & 1
                    };
                    (cyc / travel, bv)
                }
            };

            if prog < 0.0 {
                continue;
            }

            active_pkts += 1;
            if prog < 0.22 {
                let s = 1.0 - prog / 0.22;
                if let Some(id) = tr.src {
                    let v = &mut ic_pulse[id.idx()];
                    *v = v.max(s * 0.8);
                }
                if let Some(slot) = tr.src_pin.and_then(|i| pin_pulse.get_mut(i)) {
                    if slot.is_none_or(|prev| s > prev.0) {
                        *slot = Some((s, is_clk));
                    }
                }
            }
            if prog > 0.76 {
                let s = 1.0 - (prog - 0.76) / 0.24;
                if let Some(id) = tr.dst {
                    let v = &mut ic_pulse[id.idx()];
                    *v = v.max(s);
                }
                if let Some(slot) = tr.dst_pin.and_then(|i| pin_pulse.get_mut(i)) {
                    if slot.is_none_or(|prev| s > prev.0) {
                        *slot = Some((s, is_clk));
                    }
                }
            }

            let trail = tr.trail_len.min((n_pts as f64 * 0.48).max(2.8));
            let head_pos = prog * (n_pts as f64 + trail * 0.65);
            let i_start = ((head_pos - trail) as isize).max(0) as usize;
            let i_end = ((head_pos as isize).min(n_pts as isize - 1)).max(0) as usize;

            let is_high = bit_val == 1;
            let (lut, max_i): (&Vec<Rgb>, usize) = if is_clk {
                (&self.clk_lut, clk_max)
            } else if is_high {
                (&self.bit1_lut, b1_max)
            } else {
                (&self.bit0_lut, b0_max)
            };

            for i in i_start..=i_end {
                let (px, py) = tr.points[i];
                let dist = head_pos - i as f64;
                if dist < 0.0 || dist > trail {
                    continue;
                }
                let energy = 1.0 - dist / trail;
                let is_via = tr.is_via[i];

                if dist < 1.15 {
                    let glyph = if is_clk {
                        if (clk_tick.wrapping_add(tr_idx as i32) & 1) != 0 {
                            '✦'
                        } else {
                            '█'
                        }
                    } else if is_via {
                        if is_high {
                            '●'
                        } else {
                            '○'
                        }
                    } else if is_high {
                        '1'
                    } else {
                        '0'
                    };
                    let attrs = if is_high || is_clk { 1 } else { 0 };
                    surf.set_glyph(px, py, glyph, Some(lut[max_i]), attrs);
                } else if energy >= 0.44 {
                    let (glyph, attrs) = if is_high || is_clk {
                        let g = if energy > 0.78 {
                            '█'
                        } else if energy > 0.60 {
                            '▓'
                        } else {
                            '▒'
                        };
                        (g, if energy > 0.78 { 1 } else { 0 })
                    } else {
                        (
                            if energy > 0.70 { '○' } else { '─' },
                            if energy > 0.70 { 0 } else { 2 },
                        )
                    };
                    let idx = ((energy * max_i as f64) as usize).max(12).min(max_i);
                    surf.set_glyph(px, py, glyph, Some(lut[idx]), attrs);
                } else if energy >= 0.12 {
                    let glyph = if (is_high || is_clk) && energy > 0.25 {
                        '░'
                    } else {
                        '·'
                    };
                    let idx = ((energy * 0.72 * max_i as f64) as usize).max(5).min(max_i);
                    surf.set_glyph(px, py, glyph, Some(lut[idx]), 2);
                }
            }
        }

        // Crisp pin launch/arrival sparks
        for (&(px, py), &pulse) in layout.pins.iter().zip(pin_pulse.iter()) {
            let Some((strength, is_clk_pin)) = pulse else {
                continue;
            };
            if strength < 0.25 {
                continue;
            }
            let lut = if is_clk_pin {
                &self.clk_lut
            } else {
                &self.bit1_lut
            };
            if strength > 0.65 {
                surf.set_glyph(px, py, '✦', Some(lut[lut.len() - 1]), 1);
            } else {
                surf.set_glyph(px, py, '●', Some(lut[lut.len() - 4]), 1);
            }
        }

        // 4. Peripheral Chip Interiors (CLK, I/O, ALU, MEM)
        let cyc_num = tick(t, 24.0) & 0xFFFF;

        if let Some(b) = layout.boxes.get("CLK") {
            let p = ic_pulse[BoxId::Clk.idx()];
            let xtal = if p > 0.55 {
                '✦'
            } else if p > 0.25 {
                '◈'
            } else {
                '○'
            };
            let txt = if b.w >= 14 {
                txt!("{xtal} 48.0MHz")
            } else {
                txt!("{xtal} 48M")
            };
            let max_w = (b.w - 3).max(0) as usize;
            surf.draw_text(
                b.x + 2,
                b.y + 1,
                take_chars(&txt, max_w),
                Some(if p > 0.45 {
                    self.clk_lut[clk_max]
                } else {
                    self.clk_lut[34]
                }),
                None,
                if p > 0.45 { 1 } else { 0 },
            );
            if b.h >= 8 {
                surf.draw_text(
                    b.x + 2,
                    b.y + 2,
                    take_chars("XTAL ┤█├ PLL●", max_w),
                    Some(if p > 0.35 {
                        self.trace_lut[36]
                    } else {
                        self.ic_lut[20]
                    }),
                    None,
                    if p > 0.35 { 0 } else { 2 },
                );
                let wave_hi = "┌─┐_┌─┐_┌─┐_┌─┐_";
                let wave_lo = "└─┘‾└─┘‾└─┘‾└─┘‾";
                let sh = clk_tick.rem_euclid(4) as usize;
                let w_len = (b.w - 4).max(4) as usize;
                surf.draw_text(
                    b.x + 2,
                    b.y + 4,
                    &rot_chars(wave_hi, sh, w_len),
                    Some(if p > 0.35 {
                        self.clk_lut[clk_max]
                    } else {
                        self.clk_lut[26]
                    }),
                    None,
                    if p > 0.45 { 1 } else { 0 },
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 5,
                    &rot_chars(wave_lo, sh, w_len),
                    Some(self.clk_lut[24]),
                    None,
                    2,
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 7,
                    take_chars(&txt!("CYC:{cyc_num:04X}"), max_w),
                    Some(self.ic_lut[22]),
                    None,
                    2,
                );
            }
        }

        if let Some(b) = layout.boxes.get("I/O") {
            let p = ic_pulse[BoxId::Io.idx()];
            let tx_on = clk_tick.rem_euclid(6) < 3 || p > 0.4;
            let rx_on = clk_tick.wrapping_add(3).rem_euclid(6) < 3 || p > 0.3;
            let io_str = txt!(
                "{}TX {}RX",
                if tx_on { '●' } else { '○' },
                if rx_on { '●' } else { '○' }
            );
            let max_w = (b.w - 3).max(0) as usize;
            surf.draw_text(
                b.x + 2,
                b.y + 1,
                take_chars(&io_str, max_w),
                Some(if p > 0.4 {
                    self.bit1_lut[b1_max]
                } else {
                    self.trace_lut[36]
                }),
                None,
                if p > 0.4 { 1 } else { 0 },
            );
            if b.h >= 8 {
                let irq_on = cur.carry == 1 && ex_prog >= 0.0;
                surf.draw_text(
                    b.x + 2,
                    b.y + 2,
                    take_chars(&txt!("IRQ:{} DMA:●", if irq_on { '●' } else { '○' }), max_w),
                    Some(if irq_on {
                        self.bit1_lut[b1_max]
                    } else {
                        self.ic_lut[22]
                    }),
                    None,
                    if irq_on { 1 } else { 2 },
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 4,
                    take_chars(&txt!("IN  {:04b}", cur.val_a), max_w),
                    Some(if p > 0.3 {
                        self.bit1_lut[36]
                    } else {
                        self.ic_lut[26]
                    }),
                    None,
                    if p > 0.3 { 0 } else { 2 },
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 5,
                    take_chars(&txt!("OUT {:04b}", cur.result), max_w),
                    Some(if p > 0.3 {
                        self.trace_lut[40]
                    } else {
                        self.ic_lut[22]
                    }),
                    None,
                    if p > 0.3 { 0 } else { 2 },
                );
                const FIFO_BARS: [&str; 5] = ["░░░░", "▓░░░", "▓▓░░", "▓▓▓░", "▓▓▓▓"];
                let lvl = (((p + 0.25).clamp(0.0, 1.0) * 4.0) as usize).min(4);
                let bar = FIFO_BARS[lvl];
                surf.draw_text(
                    b.x + 2,
                    b.y + 7,
                    take_chars(&txt!("FIFO {bar}"), max_w),
                    Some(self.trace_lut[34]),
                    None,
                    2,
                );
            }
        }

        if let Some(b) = layout.boxes.get("ALU") {
            let p = ic_pulse[BoxId::Alu.idx()];
            let sym = cur.op.sym();
            let op_s = if b.w >= 13 {
                txt!("{sym} {} FPU", cur.op)
            } else {
                txt!("{sym} {}", cur.op)
            };
            let max_w = (b.w - 3).max(0) as usize;
            surf.draw_text(
                b.x + 2,
                b.y + 1,
                take_chars(&op_s, max_w),
                Some(if p > 0.35 {
                    self.alu_lut[alu_max]
                } else {
                    self.alu_lut[34]
                }),
                None,
                if p > 0.35 { 1 } else { 0 },
            );
            if b.h >= 8 {
                let v0 = bit_bar(cur.val_a, 4, '▓', '░');
                let v1 = bit_bar(cur.val_b, 4, '▓', '░');
                let vo = bit_bar(cur.result, 4, '█', '░');
                surf.draw_text(
                    b.x + 2,
                    b.y + 3,
                    take_chars(&txt!("V0  {}", v0.as_str()), max_w),
                    Some(self.bit1_lut[34]),
                    None,
                    0,
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 4,
                    take_chars(&txt!("V1  {}", v1.as_str()), max_w),
                    Some(self.bit0_lut[34]),
                    None,
                    0,
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 5,
                    take_chars(&txt!("RES {}", vo.as_str()), max_w),
                    Some(if p > 0.35 {
                        self.bit1_lut[b1_max]
                    } else {
                        self.trace_lut[40]
                    }),
                    None,
                    if p > 0.35 { 1 } else { 0 },
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 7,
                    take_chars(&txt!("OUT 0x{:X} C{}", cur.result, cur.carry), max_w),
                    Some(self.ic_lut[24]),
                    None,
                    2,
                );
            }
        }

        if let Some(b) = layout.boxes.get("MEM") {
            let p = ic_pulse[BoxId::Mem.idx()];
            let m_now = if phase >= 0.88 {
                &cur.mem_after
            } else {
                &cur.mem_before
            };
            let max_w = (b.w - 3).max(0) as usize;
            if b.h >= 8 {
                let we_on = res_prog >= 0.55;
                surf.draw_text(
                    b.x + 2,
                    b.y + 1,
                    take_chars(
                        &txt!("A:0x0{} W{}", cur.rd, if we_on { '●' } else { '○' }),
                        max_w,
                    ),
                    Some(if we_on {
                        self.bit1_lut[b1_max]
                    } else {
                        self.ic_lut[24]
                    }),
                    None,
                    if we_on { 1 } else { 2 },
                );
                for (mi, &m_val) in m_now.iter().enumerate().take(4) {
                    let ry = b.y + 3 + mi as i32;
                    let hit = (mi == cur.rd) && (we_on || p > 0.35);
                    let mark = if hit { '▸' } else { '░' };
                    surf.set_glyph(
                        b.x + 1,
                        ry,
                        mark,
                        Some(if hit {
                            self.bit1_lut[b1_max]
                        } else {
                            self.trace_lut[18]
                        }),
                        if hit { 1 } else { 2 },
                    );
                    let lbl = txt!("M{mi} {:04b} {:X}", m_val, m_val);
                    surf.draw_text(
                        b.x + 3,
                        ry,
                        take_chars(&lbl, (b.w - 4).max(0) as usize),
                        Some(if hit {
                            self.bit1_lut[b1_max]
                        } else {
                            self.ic_lut[28]
                        }),
                        None,
                        if hit { 1 } else { 0 },
                    );
                }
                surf.draw_text(
                    b.x + 2,
                    b.y + 7,
                    take_chars("SRAM 4x4B", max_w),
                    Some(self.ic_lut[18]),
                    None,
                    2,
                );
            } else {
                let limit = 3.min((b.h - 2).max(0) as usize);
                for (mi, &m_val) in m_now.iter().enumerate().take(limit) {
                    let ry = b.y + 1 + mi as i32;
                    let hit = (mi == cur.rd) && (res_prog >= 0.65 || p > 0.35);
                    surf.draw_text(
                        b.x + 2,
                        ry,
                        take_chars(&txt!("{mi}:{:04b}", m_val), max_w),
                        Some(if hit {
                            self.bit1_lut[b1_max]
                        } else {
                            self.ic_lut[28]
                        }),
                        None,
                        if hit { 1 } else { 0 },
                    );
                }
            }
        }

        // 5. Open Internal CPU Core Units
        if let Some(b) = layout.boxes.get("PC") {
            let hi = if_prog >= 0.0;
            let max_w = (b.w - 3).max(0) as usize;
            surf.draw_text(
                b.x + 2,
                b.y + 1,
                take_chars(&txt!("PC:0x{:02X}", cur.pc), max_w),
                Some(if hi {
                    self.clk_lut[clk_max]
                } else {
                    self.ic_lut[36]
                }),
                None,
                if hi { 1 } else { 0 },
            );
            if b.h >= 5 {
                let ibits = if b.w >= 14 {
                    txt!("{:08b}", cur.inst_word)
                } else {
                    txt!("{:04b}", cur.inst_word >> 4)
                };
                for (bi, ch) in ibits.chars().take((b.w - 4).max(1) as usize).enumerate() {
                    let is_one = ch == '1';
                    let base_lut = if bi < 3 {
                        &self.clk_lut
                    } else {
                        &self.bit1_lut
                    };
                    let fg = if is_one && hi {
                        base_lut[base_lut.len() - 1]
                    } else if is_one {
                        base_lut[32]
                    } else {
                        self.bit0_lut[24]
                    };
                    let attrs = if is_one && hi {
                        1
                    } else if is_one {
                        0
                    } else {
                        2
                    };
                    surf.set_glyph(b.x + 2 + bi as i32, b.y + 2, ch, Some(fg), attrs);
                }
                surf.draw_text(
                    b.x + 2,
                    b.y + 3,
                    take_chars(&txt!("Q0:{} Q1:{}", cur.op, nxt.op), max_w),
                    Some(if hi {
                        self.trace_lut[36]
                    } else {
                        self.ic_lut[20]
                    }),
                    None,
                    if hi { 0 } else { 2 },
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 4,
                    take_chars(&txt!("NEXT ▸ 0x{:02X}", cur.pc.wrapping_add(4)), max_w),
                    Some(self.ic_lut[18]),
                    None,
                    2,
                );
            }
        }

        if let Some(b) = layout.boxes.get("DECODE") {
            let hi = ctrl_prog >= 0.0;
            let max_w = (b.w - 3).max(0) as usize;
            let asm = txt!("{:<3} R{},R{},R{}", cur.op, cur.rd, cur.rs1, cur.rs2);
            surf.draw_text(
                b.x + 2,
                b.y + 1,
                take_chars(&asm, max_w),
                Some(if hi {
                    self.bit1_lut[b1_max]
                } else {
                    self.ic_lut[38]
                }),
                None,
                if hi { 1 } else { 0 },
            );
            if b.h >= 5 {
                surf.draw_text(
                    b.x + 2,
                    b.y + 2,
                    take_chars(&txt!("OP:{:03b} WE:1 ALU:1", cur.op.code()), max_w),
                    Some(if hi {
                        self.clk_lut[40]
                    } else {
                        self.ic_lut[22]
                    }),
                    None,
                    if hi { 0 } else { 2 },
                );
                let uop = bit_bar(cur.inst_word, 8, if hi { '▓' } else { '▒' }, '░');
                surf.draw_text(
                    b.x + 2,
                    b.y + 3,
                    take_chars(&txt!("uOP {}", uop.as_str()), max_w),
                    Some(if hi {
                        self.bit1_lut[38]
                    } else {
                        self.ic_lut[20]
                    }),
                    None,
                    if hi { 0 } else { 2 },
                );
                surf.draw_text(
                    b.x + 2,
                    b.y + 4,
                    take_chars(
                        &txt!("S1:R{} S2:R{} D:R{}", cur.rs1, cur.rs2, cur.rd),
                        max_w,
                    ),
                    Some(if hi {
                        self.trace_lut[40]
                    } else {
                        self.ic_lut[18]
                    }),
                    None,
                    if hi { 0 } else { 2 },
                );
            }
        }

        if let Some(b) = layout.boxes.get("PIPE") {
            let max_w = (b.w - 3).max(0) as usize;
            let stages = [
                ("IF", if_prog),
                ("ID", ctrl_prog),
                ("EX", ex_prog),
                ("WB", if wb_prog >= 0.0 { wb_prog } else { wb_prev }),
            ];
            for (si, &(sname, pval)) in stages.iter().enumerate() {
                let ry = b.y + 1 + si as i32;
                if ry >= b.y + b.h - 1 {
                    break;
                }
                let active = pval >= 0.0;
                let filled = if active {
                    (pval.clamp(0.0, 1.0) * 4.0) as usize
                } else {
                    0
                };
                let mut bar = StackStr::<16>::new();
                for _ in 0..filled {
                    let _ = std::fmt::Write::write_str(&mut bar, "█");
                }
                if active && filled < 4 {
                    let _ = std::fmt::Write::write_str(&mut bar, "▓");
                }
                while bar.char_len() < 4 {
                    let _ = std::fmt::Write::write_str(&mut bar, "░");
                }
                surf.draw_text(
                    b.x + 2,
                    ry,
                    take_chars(&txt!("{sname} {}", bar.as_str()), max_w),
                    Some(if active {
                        self.bit1_lut[b1_max]
                    } else {
                        self.ic_lut[18]
                    }),
                    None,
                    if active { 1 } else { 2 },
                );
            }
        }

        if let Some(b) = layout.boxes.get("REG") {
            const REG_NAMES: [&str; 4] = ["R0", "R1", "R2", "R3"];
            let regs_now = if phase >= 0.90 {
                &cur.regs_after
            } else {
                &cur.regs_before
            };
            let wb_flash = phase >= 0.88 || wb_prev >= 0.72;
            let wb_reg = if phase >= 0.88 { cur.rd } else { prv.rd };
            let step_y = if b.h >= 11 { 2 } else { 1 };
            let start_y = b.y + if b.h >= 11 { 2 } else { 1 };
            for (r_idx, &val) in regs_now.iter().enumerate().take(4) {
                let ry = start_y + r_idx as i32 * step_y;
                if ry >= b.y + b.h - 1 {
                    break;
                }
                let is_a = (0.0..0.48).contains(&op_prog) && r_idx == cur.rs1;
                let is_b = (0.0..0.48).contains(&op_prog) && r_idx == cur.rs2;
                let is_src = is_a || is_b;
                let is_wb = wb_flash && r_idx == wb_reg;
                let tag = if is_a {
                    'A'
                } else if is_b {
                    'B'
                } else if is_wb {
                    '✦'
                } else {
                    ' '
                };
                surf.set_glyph(
                    b.x + 1,
                    ry,
                    tag,
                    Some(if is_src || is_wb {
                        self.bit1_lut[b1_max]
                    } else {
                        self.ic_lut[16]
                    }),
                    if is_src || is_wb { 1 } else { 2 },
                );
                surf.draw_text(
                    b.x + 2,
                    ry,
                    REG_NAMES[r_idx],
                    Some(if is_wb {
                        self.alu_lut[alu_max]
                    } else if is_src {
                        self.bit1_lut[b1_max]
                    } else {
                        self.ic_lut[32]
                    }),
                    None,
                    if is_src || is_wb { 1 } else { 0 },
                );
                let b_bits = nibble_bits(val);
                for (bi, ch) in b_bits.into_iter().enumerate() {
                    if b.x + 5 + bi as i32 >= b.x + b.w - 1 {
                        break;
                    }
                    let is_one = ch == '1';
                    let (fg, at) = if is_src || is_wb {
                        if is_one {
                            (self.bit1_lut[b1_max], 1)
                        } else {
                            (self.bit0_lut[34], 0)
                        }
                    } else if is_one {
                        (self.bit1_lut[34], 0)
                    } else {
                        (self.bit0_lut[22], 2)
                    };
                    surf.set_glyph(b.x + 5 + bi as i32, ry, ch, Some(fg), at);
                }
                if b.w >= 19 {
                    let leds = bit_bar(val, 4, '▓', '░');
                    surf.draw_text(
                        b.x + 10,
                        ry,
                        &leds,
                        Some(if is_src || is_wb {
                            self.trace_lut[40]
                        } else {
                            self.trace_lut[18]
                        }),
                        None,
                        if is_src || is_wb { 0 } else { 2 },
                    );
                    surf.draw_text(
                        b.x + b.w - 4,
                        ry,
                        &txt!("x{val:X}"),
                        Some(if is_src || is_wb {
                            self.trace_lut[42]
                        } else {
                            self.ic_lut[18]
                        }),
                        None,
                        if is_src || is_wb { 0 } else { 2 },
                    );
                }
            }
            if b.h >= 12 {
                let sp_val = 0xFCusize.saturating_sub((step_idx % 8) * 2);
                surf.draw_text(
                    b.x + 2,
                    b.y + b.h - 2,
                    take_chars(
                        &txt!("SP:0x{sp_val:02X}  WB:R{wb_reg}"),
                        (b.w - 3).max(0) as usize,
                    ),
                    Some(self.ic_lut[20]),
                    None,
                    2,
                );
            }
        }

        // 6. V-Notched Internal EXEC Core with Live Carry-Ripple Arrows
        let (ax, ay, aw, ah) = (layout.alu_x, layout.alu_y, layout.alu_w, layout.alu_h);
        let mid_y = layout.alu_notch_y;
        let alu_active = ex_prog >= 0.0;
        let ex_energy = if alu_active {
            (ex_prog.clamp(0.0, 1.0) * PI).sin()
        } else {
            0.0
        };

        let op_label = if aw >= 16 {
            txt!("{} {}", cur.op.sym(), cur.op)
        } else {
            txt!("{}", cur.op.as_str())
        };
        surf.draw_text(
            ax + if aw >= 20 { 6 } else { 4 },
            ay + 2,
            &op_label,
            Some(if alu_active {
                self.alu_lut[alu_max]
            } else {
                self.alu_lut[32]
            }),
            None,
            if alu_active { 1 } else { 0 },
        );

        if aw >= 16 && ah >= 11 {
            let slice_x = ax + if aw >= 20 { 6 } else { 5 };
            let a_bits = nibble_bits(cur.val_a);
            let b_bits = nibble_bits(cur.val_b);
            let r_bits = nibble_bits(cur.result);
            surf.draw_text(slice_x, ay + 3, "A:", Some(self.ic_lut[24]), None, 2);
            surf.draw_text(slice_x, ay + ah - 4, "B:", Some(self.ic_lut[24]), None, 2);
            for bi in 0..4 {
                let a_one = a_bits[bi] == '1';
                let b_one = b_bits[bi] == '1';
                let fg_a = if a_one && (alu_active || op_prog > 0.6) {
                    self.bit1_lut[b1_max]
                } else if a_one {
                    self.bit1_lut[30]
                } else {
                    self.bit0_lut[22]
                };
                let at_a = if a_one && alu_active {
                    1
                } else if a_one {
                    0
                } else {
                    2
                };
                surf.set_glyph(
                    slice_x + 2 + bi as i32 * 2,
                    ay + 3,
                    a_bits[bi],
                    Some(fg_a),
                    at_a,
                );

                let fg_b = if b_one && (alu_active || op_prog > 0.6) {
                    self.bit1_lut[b1_max]
                } else if b_one {
                    self.bit1_lut[30]
                } else {
                    self.bit0_lut[22]
                };
                let at_b = if b_one && alu_active {
                    1
                } else if b_one {
                    0
                } else {
                    2
                };
                surf.set_glyph(
                    slice_x + 2 + bi as i32 * 2,
                    ay + ah - 4,
                    b_bits[bi],
                    Some(fg_b),
                    at_b,
                );
            }

            let ripple_col: i32 = if alu_active {
                (ex_prog.clamp(0.0, 1.0) * 4.5) as i32
            } else {
                -1
            };
            if ah >= 13 {
                let gate_y = mid_y - 1;
                let op_ch = cur.op.sym();
                for bi in 0..4 {
                    let gx = slice_x + 2 + bi as i32 * 2;
                    let r_idx = 3 - bi as i32;
                    let g_hit = alu_active && r_idx == ripple_col;
                    surf.set_glyph(
                        gx,
                        gate_y,
                        op_ch,
                        Some(if g_hit {
                            self.alu_lut[alu_max]
                        } else {
                            self.trace_lut[24]
                        }),
                        if g_hit { 1 } else { 2 },
                    );
                    if bi < 3 {
                        let c_bit = cur.carry_bits[bi + 1];
                        let c_hit = alu_active && (3 - (bi as i32 + 1)) <= ripple_col && c_bit == 1;
                        surf.set_glyph(
                            gx + 1,
                            gate_y,
                            if c_bit != 0 { '←' } else { '·' },
                            Some(if c_hit {
                                self.bit1_lut[b1_max]
                            } else {
                                self.ic_lut[16]
                            }),
                            if c_hit { 1 } else { 2 },
                        );
                    }
                }
            }

            surf.draw_text(
                slice_x,
                mid_y,
                "=",
                Some(if alu_active {
                    self.alu_lut[38]
                } else {
                    self.ic_lut[20]
                }),
                None,
                if alu_active { 1 } else { 0 },
            );
            for (bi, &r_bit) in r_bits.iter().enumerate().take(4) {
                let rx = slice_x + 2 + bi as i32 * 2;
                let r_idx = 3 - bi as i32;
                let r_one = r_bit == '1';
                if alu_active && r_idx == ripple_col {
                    surf.set_glyph(
                        rx,
                        mid_y,
                        if r_one { '█' } else { '▒' },
                        Some(self.alu_lut[alu_max]),
                        1,
                    );
                } else if (alu_active && r_idx < ripple_col) || res_prog >= 0.0 {
                    surf.set_glyph(
                        rx,
                        mid_y,
                        r_bit,
                        Some(if r_one {
                            self.bit1_lut[b1_max]
                        } else {
                            self.bit0_lut[32]
                        }),
                        if r_one { 1 } else { 0 },
                    );
                } else {
                    surf.set_glyph(rx, mid_y, '░', Some(self.alu_lut[14]), 2);
                }
            }

            let flags_y = ay + ah - 3;
            if slice_x + 11 < ax + aw - 2 {
                let mut fx = slice_x;
                for (fch, fv) in [
                    ('Z', cur.zero),
                    ('N', cur.neg),
                    ('C', cur.carry),
                    ('V', cur.ovf),
                ] {
                    let f_hi = fv == 1 && (alu_active || res_prog >= 0.0);
                    surf.draw_text(
                        fx,
                        flags_y,
                        &txt!("{fch}{fv}"),
                        Some(if f_hi {
                            self.bit1_lut[b1_max]
                        } else {
                            self.ic_lut[18]
                        }),
                        None,
                        if f_hi { 1 } else { 2 },
                    );
                    fx += 3;
                }
            }
        } else {
            let ci = ((20.0 + ex_energy * (alu_max - 20) as f64) as usize).min(alu_max);
            surf.draw_text(
                ax + 3,
                mid_y,
                &txt!("{:04b}", cur.result),
                Some(self.alu_lut[ci]),
                None,
                if alu_active { 1 } else { 0 },
            );
        }

        // 7. Bottom telemetry readout centered on bottom rail
        if rows >= 14 {
            let telem = txt!(
                "PC 0x{:02X} · {} R{} = {:04b} {} {:04b} -> {:04b} · PKT {:02}",
                cur.pc,
                cur.op,
                cur.rd,
                cur.val_a,
                cur.op.sym(),
                cur.val_b,
                cur.result,
                active_pkts
            );
            let telem_chars = telem.char_len();
            if telem_chars + 12 < cols {
                let tx = ((cols - telem_chars) / 2) as i32;
                let ry = (rows - 1) as i32;
                surf.draw_text(tx, ry, &telem, Some(self.ic_lut[20]), None, 2);
                let rtok = txt!("-> {:04b}", cur.result);
                if let Some(byte_pos) = telem.as_str().find(rtok.as_str()) {
                    let char_off = telem.as_str()[..byte_pos].chars().count() as i32;
                    surf.draw_text(
                        tx + char_off,
                        ry,
                        &rtok,
                        Some(self.bit1_lut[b1_max]),
                        None,
                        1,
                    );
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let spec = palette_spec(palette);
    Ok(Box::new(PcbTracesAnim {
        trace_lut: build_oklab_lut(&spec.trace, 48),
        bit1_lut: build_oklab_lut(&spec.bit1, 48),
        bit0_lut: build_oklab_lut(&spec.bit0, 48),
        clk_lut: build_oklab_lut(&spec.clock, 48),
        ic_lut: build_oklab_lut(&spec.ic, 48),
        alu_lut: build_oklab_lut(&spec.alu, 48),
        exec_trace: build_trace_program(),
        cached_layout: None,
        pin_pulse: Vec::new(),
    }))
}
