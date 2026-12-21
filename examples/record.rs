//! Records the studio, or one animation fullscreen, as raw terminal cells.
//!
//! `scripts/make_demos.py` turns these recordings into the README's GIFs. The studio runs
//! headless on ratatui's `TestBackend` with a fixed 60 Hz clock, so a recording is the exact
//! frame sequence a real terminal would show, free of capture timing jitter.
//!
//! ```text
//! cargo run --release --example record -- OUT --slug SLUG [--palette NAME] [--cols 100]
//!     [--rows 30] [--fps 25] [--seconds 4] [--warmup 0] [--studio] [--speed 1.0]
//!     [--actions "1.5:down,3:tab,4.2:/,4.4:key=c,6:enter"]
//! ```
//!
//! Output: `CELLS1`, then `cols:u16 rows:u16 fps:f32` and one block per frame of `cols * rows`
//! cells, each `glyph:u32 flags:u8 fg:[u8; 3] bg:[u8; 3] modifiers:u8` (little endian; `flags`
//! bit 0 = fg set, bit 1 = bg set; `modifiers` bit 0 = bold, bit 1 = dim, bit 2 = reversed).

use anim_core::tui::{StudioMode, StudioState};
use anim_core::{AirflowOpts, ColorMode};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::io::{BufWriter, Write};
use std::process::ExitCode;

const TICK: f64 = 1.0 / 60.0;

struct Args {
    out: String,
    slug: String,
    palette: Option<String>,
    cols: u16,
    rows: u16,
    fps: f64,
    seconds: f64,
    warmup: f64,
    studio: bool,
    speed: f64,
    actions: Vec<(f64, String)>,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let mut a = Args {
        out: it.next().ok_or("missing OUT path")?,
        slug: String::new(),
        palette: None,
        cols: 100,
        rows: 30,
        fps: 25.0,
        seconds: 4.0,
        warmup: 0.0,
        studio: false,
        speed: 1.0,
        actions: Vec::new(),
    };
    while let Some(flag) = it.next() {
        if flag == "--studio" {
            a.studio = true;
            continue;
        }
        let val = it.next().ok_or(format!("{flag} needs a value"))?;
        let num = |v: &str| v.parse::<f64>().map_err(|e| format!("{flag} {v}: {e}"));
        match flag.as_str() {
            "--slug" => a.slug = val,
            "--palette" => a.palette = Some(val),
            "--cols" => a.cols = num(&val)? as u16,
            "--rows" => a.rows = num(&val)? as u16,
            "--fps" => a.fps = num(&val)?,
            "--seconds" => a.seconds = num(&val)?,
            "--warmup" => a.warmup = num(&val)?,
            "--speed" => a.speed = num(&val)?,
            "--actions" => {
                for item in val.split(',').filter(|s| !s.is_empty()) {
                    let (t, act) = item.split_once(':').ok_or(format!("bad action {item}"))?;
                    a.actions.push((num(t)?, act.to_string()));
                }
                a.actions.sort_by(|x, y| x.0.total_cmp(&y.0));
            }
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    if a.slug.is_empty() {
        return Err("--slug is required".into());
    }
    Ok(a)
}

/// The subset of the studio's key handling a scripted demo needs.
fn apply(state: &mut StudioState<'_>, action: &str) -> Result<(), String> {
    if state.search_active {
        match action {
            "enter" => state.search_active = false,
            "esc" => {
                state.search_active = false;
                state.search_query.clear();
                state.recompute_filter();
            }
            "backspace" => {
                state.search_query.pop();
                state.recompute_filter();
            }
            _ => match action.strip_prefix("key=") {
                Some(c) => {
                    state.search_query.push_str(c);
                    state.recompute_filter();
                }
                None => return Err(format!("action {action} is not valid while searching")),
            },
        }
        state.ensure_active_matches();
        return Ok(());
    }
    match action {
        "down" => state.move_selection(1),
        "up" => state.move_selection(-1),
        "tab" => state.cycle_tab(),
        "right" => state.cycle_palette(1),
        "left" => state.cycle_palette(-1),
        "/" => state.search_active = true,
        "enter" => state.mode = StudioMode::Fullscreen,
        "esc" => state.mode = StudioMode::Picker,
        "faster" => state.adjust_speed(1),
        "slower" => state.adjust_speed(-1),
        _ => return Err(format!("unknown action {action}")),
    }
    state.ensure_active_matches();
    Ok(())
}

/// xterm's default 16 colors and 256-color cube, for any named or indexed studio color.
fn rgb(c: Color) -> Option<[u8; 3]> {
    const BASE: [[u8; 3]; 16] = [
        [0x1d, 0x20, 0x27],
        [0xe0, 0x6c, 0x75],
        [0x98, 0xc3, 0x79],
        [0xe5, 0xc0, 0x7b],
        [0x61, 0xaf, 0xef],
        [0xc6, 0x78, 0xdd],
        [0x56, 0xb6, 0xc2],
        [0xab, 0xb2, 0xbf],
        [0x5c, 0x63, 0x70],
        [0xf0, 0x7f, 0x88],
        [0xb5, 0xe0, 0x96],
        [0xf2, 0xd4, 0x9b],
        [0x82, 0xc4, 0xf8],
        [0xd9, 0x9c, 0xeb],
        [0x7d, 0xd3, 0xdc],
        [0xe6, 0xe9, 0xef],
    ];
    let idx = |i: u8| -> [u8; 3] {
        match i {
            0..=15 => BASE[i as usize],
            16..=231 => {
                let v = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
                let n = i - 16;
                [v(n / 36), v((n / 6) % 6), v(n % 6)]
            }
            _ => [8 + (i - 232) * 10; 3],
        }
    };
    Some(match c {
        Color::Reset => return None,
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(i) => idx(i),
        Color::Black => BASE[0],
        Color::Red => BASE[1],
        Color::Green => BASE[2],
        Color::Yellow => BASE[3],
        Color::Blue => BASE[4],
        Color::Magenta => BASE[5],
        Color::Cyan => BASE[6],
        Color::Gray => BASE[7],
        Color::DarkGray => BASE[8],
        Color::LightRed => BASE[9],
        Color::LightGreen => BASE[10],
        Color::LightYellow => BASE[11],
        Color::LightBlue => BASE[12],
        Color::LightMagenta => BASE[13],
        Color::LightCyan => BASE[14],
        Color::White => BASE[15],
    })
}

fn write_frame(out: &mut impl Write, buf: &Buffer) -> std::io::Result<()> {
    for cell in buf.content() {
        let glyph = cell.symbol().chars().next().unwrap_or(' ');
        let fg = rgb(cell.fg);
        let bg = rgb(cell.bg);
        let flags = fg.is_some() as u8 | (bg.is_some() as u8) << 1;
        let m = cell.modifier;
        let mods = m.contains(Modifier::BOLD) as u8
            | (m.contains(Modifier::DIM) as u8) << 1
            | (m.contains(Modifier::REVERSED) as u8) << 2;
        out.write_all(&(glyph as u32).to_le_bytes())?;
        out.write_all(&[flags])?;
        out.write_all(&fg.unwrap_or_default())?;
        out.write_all(&bg.unwrap_or_default())?;
        out.write_all(&[mods])?;
    }
    Ok(())
}

/// Advance one 60 Hz tick and draw the studio.
fn step(term: &mut Terminal<TestBackend>, state: &mut StudioState<'_>) -> Result<(), String> {
    if !state.paused {
        state.sim_time += TICK * state.speed;
    }
    term.draw(|f| state.render_studio(f))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn run(a: Args) -> Result<(), String> {
    let all = anim_studio::all_animations();
    let entry = all
        .iter()
        .position(|m| m.slug == a.slug)
        .ok_or(format!("no animation {}", a.slug))?;
    let mut state = StudioState::new(
        "Terminal Animations Studio (Ratatui + Rust)",
        &all,
        AirflowOpts::default(),
        Some(&a.slug),
    );
    // Record true color whatever the host terminal advertises.
    let surf = &mut state.preview_surface;
    surf.color_mode = ColorMode::TrueColor;
    surf.truecolor = true;
    surf.no_color = false;
    if let Some(p) = &a.palette {
        let p_idx = all[entry]
            .palettes
            .iter()
            .position(|n| n == p)
            .ok_or(format!("{} has no palette {p}", a.slug))?;
        state.palette_indices[entry] = p_idx;
        state.rebuild_active_anim();
    }
    if !a.studio {
        state.mode = StudioMode::Fullscreen;
        state.show_hud = false;
    }
    state.speed = a.speed;
    state.last_dt = TICK;

    let mut term = Terminal::new(TestBackend::new(a.cols, a.rows)).map_err(|e| e.to_string())?;
    while state.sim_time < a.warmup {
        step(&mut term, &mut state)?;
    }

    let file = std::fs::File::create(&a.out).map_err(|e| format!("{}: {e}", a.out))?;
    let mut out = BufWriter::new(file);
    let io = |e: std::io::Error| e.to_string();
    out.write_all(b"CELLS1").map_err(io)?;
    out.write_all(&a.cols.to_le_bytes()).map_err(io)?;
    out.write_all(&a.rows.to_le_bytes()).map_err(io)?;
    out.write_all(&(a.fps as f32).to_le_bytes()).map_err(io)?;

    let frames = (a.seconds * a.fps).round() as usize;
    let mut actions = a.actions.iter().peekable();
    let mut clock = 0.0;
    for k in 0..frames {
        let capture_at = k as f64 / a.fps;
        // Advance on the 60 Hz tick the animations are tuned for, firing due actions.
        while clock + TICK <= capture_at + 1e-9 {
            clock += TICK;
            while let Some((_, act)) = actions.next_if(|(t, _)| *t <= clock) {
                apply(&mut state, act)?;
            }
            step(&mut term, &mut state)?;
        }
        if k == 0 {
            step(&mut term, &mut state)?;
        }
        write_frame(&mut out, term.backend().buffer()).map_err(io)?;
    }
    out.flush().map_err(io)
}

fn main() -> ExitCode {
    match parse_args().and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("record: {e}");
            ExitCode::FAILURE
        }
    }
}
