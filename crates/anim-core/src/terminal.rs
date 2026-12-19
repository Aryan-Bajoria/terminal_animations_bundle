use crate::animation::{Animation, KeyAction};
use crate::math::Rng64;
use crate::surface::{Surface, SurfaceWidget};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    terminal,
};
use ratatui::{
    backend::{Backend, ClearType as BackendClearType, CrosstermBackend, WindowSize},
    buffer::Cell,
    layout::{Position, Size},
    Terminal,
};
use std::{
    io::{self, IsTerminal, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Once,
    },
    time::{Duration, Instant},
};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static SIGNAL_INIT: Once = Once::new();
static PANIC_HOOK_INIT: Once = Once::new();
static ACTIVE_KITTY_CLEANUP: Mutex<Vec<u8>> = Mutex::new(Vec::new());

#[cfg(unix)]
extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
pub fn install_signal_handlers() {
    SIGNAL_INIT.call_once(|| unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = handle_stop_signal as *const () as libc::sighandler_t;
        libc::sigemptyset(&mut sa.sa_mask);
        sa.sa_flags = 0;
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
    });
}

#[cfg(not(unix))]
pub fn install_signal_handlers() {
    SIGNAL_INIT.call_once(|| {});
}

pub fn stop_requested() -> bool {
    STOP_REQUESTED.load(Ordering::SeqCst)
}

pub fn reset_stop_flag() {
    STOP_REQUESTED.store(false, Ordering::SeqCst);
}

pub fn set_active_kitty_cleanup(bytes: Vec<u8>) {
    if let Ok(mut guard) = ACTIVE_KITTY_CLEANUP.lock() {
        *guard = bytes;
    }
}

pub fn take_active_kitty_cleanup() -> Vec<u8> {
    if let Ok(mut guard) = ACTIVE_KITTY_CLEANUP.lock() {
        std::mem::take(&mut *guard)
    } else {
        Vec::new()
    }
}

#[derive(Clone, Default)]
pub struct SyncFrameWriter {
    inner: Arc<Mutex<SyncFrameInner>>,
}

#[derive(Default)]
struct SyncFrameInner {
    buf: Vec<u8>,
    pending_graphics: Vec<u8>,
    payload: Vec<u8>,
}

impl SyncFrameWriter {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SyncFrameInner {
                buf: Vec::with_capacity(16 * 1024),
                pending_graphics: Vec::new(),
                payload: Vec::with_capacity(16 * 1024),
            })),
        }
    }

    pub fn set_pending_graphics(&self, graphics: Vec<u8>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending_graphics = graphics;
    }

    pub fn finish_frame(&self) -> io::Result<usize> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let has_cells = !guard.buf.is_empty();
        let has_gfx = !guard.pending_graphics.is_empty();
        if !has_cells && !has_gfx {
            return Ok(0);
        }

        let SyncFrameInner {
            buf,
            pending_graphics,
            payload,
        } = &mut *guard;

        payload.clear();
        payload.extend_from_slice(b"\x1b[?2026h");
        payload.extend_from_slice(buf);
        if has_gfx {
            payload.extend_from_slice(pending_graphics);
            pending_graphics.clear();
        }
        payload.extend_from_slice(b"\x1b[?2026l");
        buf.clear();

        let len = payload.len();
        let mut out = io::stdout().lock();
        out.write_all(payload)?;
        out.flush()?;
        Ok(len)
    }
}

impl Write for SyncFrameWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_restore_sequences() {
    let cleanup = take_active_kitty_cleanup();
    let mut payload = Vec::with_capacity(cleanup.len() + 48);
    payload.extend_from_slice(&cleanup);
    payload.extend_from_slice(b"\x1b[?2026l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l");
    let mut out = io::stdout().lock();
    let _ = out.write_all(&payload);
    let _ = out.flush();
}

#[cfg(unix)]
fn query_fd_window_size() -> Option<WindowSize> {
    for fd in [libc::STDOUT_FILENO, libc::STDIN_FILENO, libc::STDERR_FILENO] {
        unsafe {
            let mut ws: libc::winsize = std::mem::zeroed();
            if libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                return Some(WindowSize {
                    columns_rows: Size {
                        width: ws.ws_col,
                        height: ws.ws_row,
                    },
                    pixels: Size {
                        width: ws.ws_xpixel,
                        height: ws.ws_ypixel,
                    },
                });
            }
        }
    }
    None
}

#[cfg(not(unix))]
fn query_fd_window_size() -> Option<WindowSize> {
    None
}

pub struct PtyAwareBackend(CrosstermBackend<SyncFrameWriter>);

impl Backend for PtyAwareBackend {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.0.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.0.append_lines(n)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.0.hide_cursor()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.0.show_cursor()
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.0.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.0.set_cursor_position(position)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.0.clear()
    }

    fn clear_region(&mut self, clear_type: BackendClearType) -> io::Result<()> {
        self.0.clear_region(clear_type)
    }

    fn size(&self) -> io::Result<Size> {
        if let Some(ws) = query_fd_window_size() {
            return Ok(ws.columns_rows);
        }
        if let Ok(sz) = self.0.size() {
            if sz.width > 0 && sz.height > 0 {
                return Ok(sz);
            }
        }
        if let (Ok(cols), Ok(rows)) = (std::env::var("COLUMNS"), std::env::var("LINES")) {
            if let (Ok(w), Ok(h)) = (cols.parse::<u16>(), rows.parse::<u16>()) {
                if w > 0 && h > 0 {
                    return Ok(Size {
                        width: w,
                        height: h,
                    });
                }
            }
        }
        Ok(Size {
            width: 80,
            height: 24,
        })
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        if let Some(ws) = query_fd_window_size() {
            return Ok(ws);
        }
        self.0.window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        Backend::flush(&mut self.0)
    }
}

pub struct TerminalSession {
    pub terminal: Terminal<PtyAwareBackend>,
    writer: SyncFrameWriter,
    raw_enabled: bool,
}

impl TerminalSession {
    pub fn enter() -> io::Result<Self> {
        install_signal_handlers();
        reset_stop_flag();

        PANIC_HOOK_INIT.call_once(|| {
            let default_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                let _ = terminal::disable_raw_mode();
                write_restore_sequences();
                default_hook(info);
            }));
        });

        let raw_enabled = if io::stdin().is_terminal() {
            terminal::enable_raw_mode().is_ok()
        } else {
            false
        };

        {
            let mut out = io::stdout().lock();
            out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J")?;
            out.flush()?;
        }

        let writer = SyncFrameWriter::new();
        let backend = PtyAwareBackend(CrosstermBackend::new(writer.clone()));
        let mut term = Terminal::new(backend)?;
        term.clear()?;
        // Discard initial Terminal::new/clear sequences from the diff buffer before first frame
        let _ = writer.finish_frame();
        Ok(Self {
            terminal: term,
            writer,
            raw_enabled,
        })
    }

    pub fn clear_screen(&mut self) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(b"\x1b[0m\x1b[2J\x1b[H")?;
        out.flush()?;
        self.terminal.clear()
    }

    pub fn query_size(&self) -> (usize, usize) {
        let area = self.terminal.size().unwrap_or_default();
        (area.width.max(20) as usize, area.height.max(8) as usize)
    }

    pub fn flush_frame(&mut self, graphics: Vec<u8>) -> io::Result<usize> {
        self.writer.set_pending_graphics(graphics);
        self.writer.finish_frame()
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        write_restore_sequences();
        if self.raw_enabled {
            let _ = terminal::disable_raw_mode();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoopExit {
    Quit,
    Duration,
    Next,
    Prev,
}

pub fn is_quit_key(key: KeyEvent) -> bool {
    matches!(
        key.code,
        KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc
    ) || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

pub fn run_fullscreen_animation(
    session: &mut TerminalSession,
    anim: &mut dyn Animation,
    fps: u32,
    duration: Option<f64>,
    shuffle_mode: bool,
) -> io::Result<LoopExit> {
    let (init_cols, init_rows) = session.query_size();
    let mut surface = Surface::new(init_cols, init_rows);
    surface.is_preview = false;

    let frame_budget = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
    let t0 = Instant::now();
    let mut prev = t0;
    let mut next_deadline = t0;

    loop {
        if stop_requested() {
            return Ok(LoopExit::Quit);
        }

        let now = Instant::now();
        let t = (now - t0).as_secs_f64();
        if let Some(dur) = duration {
            if t >= dur {
                set_active_kitty_cleanup(surface.graphics_cleanup().to_vec());
                return Ok(LoopExit::Duration);
            }
        }
        let dt = (now - prev).as_secs_f64().min(0.1);
        prev = now;

        let (cols, rows) = session.query_size();
        if cols != surface.cols || rows != surface.rows {
            surface.resize(cols, rows);
            let _ = session.terminal.clear();
        }

        anim.render(&mut surface, t, dt);
        if let Some(cleanup) = surface.take_cleanup_if_dirty() {
            set_active_kitty_cleanup(cleanup);
        }
        let graphics = surface.take_graphics();

        session.terminal.draw(|frame| {
            let area = frame.area();
            frame.render_widget(SurfaceWidget::new(&surface), area);
        })?;
        session.flush_frame(graphics)?;

        next_deadline += frame_budget;
        let now_after = Instant::now();
        let sleep_for = if next_deadline > now_after {
            next_deadline - now_after
        } else {
            if now_after - next_deadline > frame_budget {
                next_deadline = now_after;
            }
            Duration::ZERO
        };

        if event::poll(sleep_for)? {
            while event::poll(Duration::ZERO)? {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        if key.code == KeyCode::Char('c')
                            && key.modifiers.contains(KeyModifiers::CONTROL)
                        {
                            return Ok(LoopExit::Quit);
                        }
                        if shuffle_mode {
                            match key.code {
                                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Right => {
                                    return Ok(LoopExit::Next);
                                }
                                KeyCode::Char('p') | KeyCode::Char('P') | KeyCode::Left => {
                                    return Ok(LoopExit::Prev);
                                }
                                _ => {}
                            }
                        }
                        if let Some(act) = anim.on_key(key) {
                            match act {
                                KeyAction::Quit => return Ok(LoopExit::Quit),
                                KeyAction::Next => return Ok(LoopExit::Next),
                                KeyAction::Prev => return Ok(LoopExit::Prev),
                                KeyAction::Handled => continue,
                            }
                        }
                        if is_quit_key(key) {
                            return Ok(LoopExit::Quit);
                        }
                    }
                    Event::Resize(w, h) => {
                        surface.resize(w.max(20) as usize, h.max(8) as usize);
                        let _ = session.terminal.clear();
                    }
                    _ => {}
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_shuffle_session(
    session: &mut TerminalSession,
    entries: &[crate::animation::AnimationMeta],
    fps: u32,
    interval: f64,
    total_duration: Option<f64>,
    palette: Option<&str>,
    opts: &crate::animation::AirflowOpts,
    randomize_order: bool,
) -> io::Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let interval = interval.max(0.1);
    let mut order: Vec<usize> = (0..entries.len()).collect();
    if randomize_order {
        let mut rng = Rng64::from_entropy();
        for i in (1..order.len()).rev() {
            let j = rng.gen_index(i + 1);
            order.swap(i, j);
        }
    }

    let start = Instant::now();
    let mut idx = 0usize;

    loop {
        if stop_requested() {
            break;
        }
        let step_dur = if let Some(total) = total_duration {
            let rem = total - start.elapsed().as_secs_f64();
            if rem <= 0.02 {
                break;
            }
            interval.min(rem)
        } else {
            interval
        };

        let meta = &entries[order[idx]];
        let chosen_pal = match palette {
            Some(p) if meta.palettes.contains(&p) => p,
            _ => meta.default_palette(),
        };
        let mut anim = match (meta.build)(chosen_pal, opts) {
            Ok(a) => a,
            Err(_) => {
                idx = (idx + 1) % order.len();
                continue;
            }
        };

        let res = run_fullscreen_animation(session, anim.as_mut(), fps, Some(step_dur), true)?;
        let cleanup = take_active_kitty_cleanup();
        if !cleanup.is_empty() {
            let mut out = io::stdout().lock();
            let _ = out.write_all(&cleanup);
            let _ = out.flush();
        }
        let _ = session.clear_screen();

        match res {
            LoopExit::Quit => break,
            LoopExit::Prev => {
                idx = if idx == 0 { order.len() - 1 } else { idx - 1 };
            }
            LoopExit::Next | LoopExit::Duration => {
                idx = (idx + 1) % order.len();
            }
        }
    }
    Ok(())
}
