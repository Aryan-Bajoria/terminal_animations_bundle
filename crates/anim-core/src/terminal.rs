use crate::animation::{AirflowOpts, AnimError, Animation, AnimationMeta, KeyAction};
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
    cell::Cell as StdCell,
    io::{self, IsTerminal, Write},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, Once,
    },
    time::{Duration, Instant},
};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static SUSPEND_REQUESTED: AtomicBool = AtomicBool::new(false);
static RESUMED: AtomicBool = AtomicBool::new(false);
static SIGNAL_INIT: Once = Once::new();
static PANIC_HOOK_INIT: Once = Once::new();
static ACTIVE_KITTY_CLEANUP: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// Last queried window size packed as `cols | rows << 16 | xpx << 32 | ypx << 48` (0 = unknown).
static LAST_WINDOW_SIZE: AtomicU64 = AtomicU64::new(0);

const ENTER_SEQUENCES: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J";
const RESTORE_SEQUENCES: &[u8] = b"\x1b[?2026l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l";

#[cfg(unix)]
extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
extern "C" fn handle_tstp_signal(_sig: libc::c_int) {
    SUSPEND_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
extern "C" fn handle_cont_signal(_sig: libc::c_int) {
    RESUMED.store(true, Ordering::SeqCst);
}

/// SIGINT/SIGTERM/SIGHUP/SIGQUIT request a clean exit (the session's Drop restores the
/// terminal). SIGTSTP requests a suspend that the frame loop performs via
/// [`TerminalSession::handle_suspend_resume`] (leave raw mode + alt screen, then SIGSTOP);
/// SIGCONT re-enters raw mode + alt screen and forces a full redraw.
#[cfg(unix)]
pub fn install_signal_handlers() {
    SIGNAL_INIT.call_once(|| unsafe {
        let install = |sig: libc::c_int, handler: extern "C" fn(libc::c_int)| {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = handler as *const () as libc::sighandler_t;
            libc::sigemptyset(&mut sa.sa_mask);
            sa.sa_flags = libc::SA_RESTART;
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        };
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            install(sig, handle_stop_signal);
        }
        install(libc::SIGTSTP, handle_tstp_signal);
        install(libc::SIGCONT, handle_cont_signal);
    });
}

#[cfg(not(unix))]
pub fn install_signal_handlers() {
    SIGNAL_INIT.call_once(|| {});
}

/// Ask the frame loop to suspend the process (used for the Ctrl-Z key, which raw mode delivers
/// as a key event instead of SIGTSTP).
pub fn request_suspend() {
    SUSPEND_REQUESTED.store(true, Ordering::SeqCst);
}

pub fn is_suspend_key(key: KeyEvent) -> bool {
    cfg!(unix) && key.code == KeyCode::Char('z') && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Last window size seen by the runner (queried once per frame):
/// `(cols, rows, pixel_width, pixel_height)`. Pixel values are 0 when the terminal does not
/// report them. Lets animations avoid their own TIOCGWINSZ ioctl.
pub fn last_window_size() -> Option<(u16, u16, u16, u16)> {
    let v = LAST_WINDOW_SIZE.load(Ordering::Relaxed);
    if v == 0 {
        return None;
    }
    Some((
        v as u16,
        (v >> 16) as u16,
        (v >> 32) as u16,
        (v >> 48) as u16,
    ))
}

fn store_window_size(ws: &WindowSize) {
    let v = ws.columns_rows.width as u64
        | (ws.columns_rows.height as u64) << 16
        | (ws.pixels.width as u64) << 32
        | (ws.pixels.height as u64) << 48;
    LAST_WINDOW_SIZE.store(v, Ordering::Relaxed);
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

    /// Hand this frame's graphics payload to the writer by swapping buffers: `graphics` comes
    /// back empty but with the capacity of the previously flushed payload (no allocation).
    pub fn swap_pending_graphics(&self, graphics: &mut Vec<u8>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending_graphics.clear();
        std::mem::swap(&mut guard.pending_graphics, graphics);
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
    payload.extend_from_slice(RESTORE_SEQUENCES);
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

pub struct PtyAwareBackend {
    inner: CrosstermBackend<SyncFrameWriter>,
    /// Size cached by [`PtyAwareBackend::refresh_size`] (once per frame), so ratatui's
    /// autoresize inside `Terminal::draw` does not issue more ioctls.
    cached: StdCell<Option<WindowSize>>,
}

impl PtyAwareBackend {
    fn query(&self) -> WindowSize {
        if let Some(ws) = query_fd_window_size() {
            return ws;
        }
        let columns_rows = self.fallback_size();
        WindowSize {
            columns_rows,
            pixels: Size::default(),
        }
    }

    fn fallback_size(&self) -> Size {
        if let Ok(sz) = self.inner.size() {
            if sz.width > 0 && sz.height > 0 {
                return sz;
            }
        }
        if let (Ok(cols), Ok(rows)) = (std::env::var("COLUMNS"), std::env::var("LINES")) {
            if let (Ok(w), Ok(h)) = (cols.parse::<u16>(), rows.parse::<u16>()) {
                if w > 0 && h > 0 {
                    return Size {
                        width: w,
                        height: h,
                    };
                }
            }
        }
        Size {
            width: 80,
            height: 24,
        }
    }

    /// Query the terminal size once and cache it for this frame.
    pub fn refresh_size(&self) -> Size {
        let ws = self.query();
        store_window_size(&ws);
        self.cached.set(Some(ws));
        ws.columns_rows
    }
}

impl Backend for PtyAwareBackend {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: BackendClearType) -> io::Result<()> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> io::Result<Size> {
        if let Some(ws) = self.cached.get() {
            return Ok(ws.columns_rows);
        }
        Ok(self.refresh_size())
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        if let Some(ws) = self.cached.get() {
            return Ok(ws);
        }
        self.refresh_size();
        Ok(self.cached.get().unwrap_or_else(|| self.query()))
    }

    fn flush(&mut self) -> io::Result<()> {
        Backend::flush(&mut self.inner)
    }
}

pub struct TerminalSession {
    pub terminal: Terminal<PtyAwareBackend>,
    writer: SyncFrameWriter,
    raw_enabled: bool,
}

/// Disables raw mode on drop unless disarmed: protects the error paths of
/// [`TerminalSession::enter`] before the session (and its Drop) exists.
struct RawModeGuard(bool);

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        if self.0 {
            let _ = terminal::disable_raw_mode();
        }
    }
}

impl TerminalSession {
    pub fn enter() -> io::Result<Self> {
        install_signal_handlers();
        reset_stop_flag();
        SUSPEND_REQUESTED.store(false, Ordering::SeqCst);
        RESUMED.store(false, Ordering::SeqCst);

        PANIC_HOOK_INIT.call_once(|| {
            let default_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                let _ = terminal::disable_raw_mode();
                write_restore_sequences();
                default_hook(info);
            }));
        });

        let mut raw_guard = RawModeGuard(if io::stdin().is_terminal() {
            terminal::enable_raw_mode().is_ok()
        } else {
            false
        });

        let alt_result = (|| {
            let mut out = io::stdout().lock();
            out.write_all(ENTER_SEQUENCES)?;
            out.flush()
        })();
        if let Err(e) = alt_result {
            write_restore_sequences();
            return Err(e);
        }

        let writer = SyncFrameWriter::new();
        let backend = PtyAwareBackend {
            inner: CrosstermBackend::new(writer.clone()),
            cached: StdCell::new(None),
        };
        let built = (|| {
            let mut term = Terminal::new(backend)?;
            term.clear()?;
            Ok::<_, io::Error>(term)
        })();
        let term = match built {
            Ok(t) => t,
            Err(e) => {
                write_restore_sequences();
                return Err(e);
            }
        };
        // Write the initial Terminal::new/clear sequences now, so the first real frame starts
        // from a cleared screen and an empty diff buffer.
        let _ = writer.finish_frame();
        let raw_enabled = raw_guard.0;
        raw_guard.0 = false;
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

    /// Query the real terminal size once (a single ioctl in the common case) and cache it for
    /// ratatui's autoresize. Call once per frame. Never clamps: tiny terminals get tiny
    /// surfaces (minimum 1x1).
    pub fn query_size(&self) -> (usize, usize) {
        let sz = self.terminal.backend().refresh_size();
        (sz.width.max(1) as usize, sz.height.max(1) as usize)
    }

    /// Flush the frame written by `Terminal::draw`, followed by `surface`'s graphics payload.
    /// Buffers are swapped, not reallocated.
    pub fn flush_frame(&mut self, surface: Option<&mut Surface>) -> io::Result<usize> {
        if let Some(surface) = surface {
            self.writer
                .swap_pending_graphics(surface.graphics_buf_mut());
        }
        self.writer.finish_frame()
    }

    /// Perform a pending SIGTSTP / Ctrl-Z suspend or a SIGCONT resume. Returns `true` when the
    /// screen was re-entered and everything must be redrawn (callers should also
    /// [`Surface::invalidate`] their surfaces so graphics are resent).
    pub fn handle_suspend_resume(&mut self) -> io::Result<bool> {
        let suspend = SUSPEND_REQUESTED.swap(false, Ordering::SeqCst);
        let resumed = RESUMED.swap(false, Ordering::SeqCst);
        if !suspend && !resumed {
            return Ok(false);
        }
        if suspend {
            write_restore_sequences();
            if self.raw_enabled {
                let _ = terminal::disable_raw_mode();
            }
            #[cfg(unix)]
            unsafe {
                libc::raise(libc::SIGSTOP);
            }
            // Execution continues here after SIGCONT.
            RESUMED.store(false, Ordering::SeqCst);
        }
        if self.raw_enabled {
            let _ = terminal::enable_raw_mode();
        }
        {
            let mut out = io::stdout().lock();
            out.write_all(ENTER_SEQUENCES)?;
            out.flush()?;
        }
        self.terminal.clear()?;
        let _ = self.writer.finish_frame();
        Ok(true)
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
            set_active_kitty_cleanup(surface.graphics_cleanup().to_vec());
            return Ok(LoopExit::Quit);
        }
        if session.handle_suspend_resume()? {
            surface.invalidate();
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

        // Single size query per frame; ratatui's autoresize reuses the cached value.
        let (cols, rows) = session.query_size();
        if cols != surface.cols || rows != surface.rows {
            surface.resize(cols, rows);
            let _ = session.terminal.clear();
        }

        anim.render(&mut surface, t, dt);
        if let Some(cleanup) = surface.take_cleanup_if_dirty() {
            set_active_kitty_cleanup(cleanup);
        }

        session.terminal.draw(|frame| {
            let area = frame.area();
            frame.render_widget(SurfaceWidget::new(&surface), area);
        })?;
        session.flush_frame(Some(&mut surface))?;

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

        let poll_ready = match event::poll(sleep_for) {
            Ok(ready) => ready,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if poll_ready {
            loop {
                match event::poll(Duration::ZERO) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
                    Err(e) => return Err(e),
                }
                let ev = match event::read() {
                    Ok(ev) => ev,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
                    Err(e) => return Err(e),
                };
                // Resize events need no handling: the next frame's size query picks them up.
                if let Event::Key(key) = ev {
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        set_active_kitty_cleanup(surface.graphics_cleanup().to_vec());
                        return Ok(LoopExit::Quit);
                    }
                    if is_suspend_key(key) {
                        request_suspend();
                        continue;
                    }
                    let exit = if shuffle_mode {
                        match key.code {
                            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Right => {
                                Some(LoopExit::Next)
                            }
                            KeyCode::Char('p') | KeyCode::Char('P') | KeyCode::Left => {
                                Some(LoopExit::Prev)
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let exit = exit.or_else(|| match anim.on_key(key) {
                        Some(KeyAction::Quit) => Some(LoopExit::Quit),
                        Some(KeyAction::Next) => Some(LoopExit::Next),
                        Some(KeyAction::Prev) => Some(LoopExit::Prev),
                        Some(KeyAction::Handled) => None,
                        None if is_quit_key(key) => Some(LoopExit::Quit),
                        None => None,
                    });
                    if let Some(exit) = exit {
                        set_active_kitty_cleanup(surface.graphics_cleanup().to_vec());
                        return Ok(exit);
                    }
                }
            }
        }
    }
}

/// Write any pending Kitty cleanup bytes straight to stdout.
pub fn flush_active_kitty_cleanup() {
    let cleanup = take_active_kitty_cleanup();
    if !cleanup.is_empty() {
        let mut out = io::stdout().lock();
        let _ = out.write_all(&cleanup);
        let _ = out.flush();
    }
}

/// Position in the shuffle order plus the animation built for it.
pub type BuiltAnimation = (usize, Box<dyn Animation>);

/// Build the first buildable animation starting at `order[start]`, trying each entry at most
/// once. `abort` is polled between failed attempts (return `true` to stop). Returns the
/// position in `order` that was built, or the last build error once every entry failed
/// (`Ok(None)` when aborted).
pub fn build_next_animation(
    entries: &[AnimationMeta],
    order: &[usize],
    start: usize,
    palette: Option<&str>,
    opts: &AirflowOpts,
    mut abort: impl FnMut() -> bool,
) -> Result<Option<BuiltAnimation>, AnimError> {
    let mut last_err = AnimError::LoadFailed("no animations to play".into());
    for attempt in 0..order.len() {
        let pos = (start + attempt) % order.len();
        let Some(meta) = order.get(pos).and_then(|&i| entries.get(i)) else {
            continue;
        };
        let chosen_pal = match palette {
            Some(p) if meta.palettes.contains(&p) => p,
            _ => meta.default_palette(),
        };
        match (meta.build)(chosen_pal, opts) {
            Ok(anim) => return Ok(Some((pos, anim))),
            Err(e) => {
                last_err = AnimError::LoadFailed(format!("{}: {e}", meta.slug));
                if abort() {
                    return Ok(None);
                }
            }
        }
    }
    Err(last_err)
}

/// Non-blocking check for quit input between shuffle build attempts.
fn quit_input_pending() -> bool {
    if stop_requested() {
        return true;
    }
    while let Ok(true) = event::poll(Duration::ZERO) {
        if let Ok(Event::Key(key)) = event::read() {
            if key.kind != KeyEventKind::Release && is_quit_key(key) {
                return true;
            }
        }
    }
    false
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
    let mut forward = true;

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

        // Skip failing entries (in the direction of travel) without spinning: every entry is
        // tried at most once, input is polled between attempts, and if all fail the error is
        // reported to the caller.
        let built = if forward {
            build_next_animation(entries, &order, idx, palette, opts, quit_input_pending)
        } else {
            let rev: Vec<usize> = (0..order.len())
                .map(|k| order[(idx + order.len() - k) % order.len()])
                .collect();
            build_next_animation(entries, &rev, 0, palette, opts, quit_input_pending)
                .map(|r| r.map(|(pos, a)| ((idx + order.len() - pos) % order.len(), a)))
        };
        let mut anim = match built {
            Ok(Some((pos, anim))) => {
                idx = pos;
                anim
            }
            Ok(None) => break,
            Err(e) => return Err(io::Error::other(e)),
        };

        let res = run_fullscreen_animation(session, anim.as_mut(), fps, Some(step_dur), true)?;
        flush_active_kitty_cleanup();
        let _ = session.clear_screen();

        match res {
            LoopExit::Quit => break,
            LoopExit::Prev => {
                idx = if idx == 0 { order.len() - 1 } else { idx - 1 };
                forward = false;
            }
            LoopExit::Next | LoopExit::Duration => {
                idx = (idx + 1) % order.len();
                forward = true;
            }
        }
    }
    Ok(())
}

/// The [`AnimError`] wrapped in an I/O error returned by [`run_shuffle_session`], if any.
pub fn anim_error_of(e: &io::Error) -> Option<&AnimError> {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<AnimError>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::Surface;

    struct Dummy;
    impl Animation for Dummy {
        fn render(&mut self, _surf: &mut Surface, _t: f64, _dt: f64) {}
    }

    fn ok_build(_: &str, _: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
        Ok(Box::new(Dummy))
    }
    fn bad_build(_: &str, _: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
        Err(AnimError::LoadFailed("boom".into()))
    }

    fn meta(slug: &'static str, build: crate::animation::BuildAnimationFn) -> AnimationMeta {
        AnimationMeta {
            slug,
            title: slug,
            description: "",
            modality: "",
            bundle: "",
            palettes: &["a"],
            palette_swatches: &[],
            controls_hint: "",
            build,
        }
    }

    #[test]
    fn shuffle_build_skips_failures_and_reports_when_all_fail() {
        let entries = [
            meta("x", bad_build),
            meta("y", ok_build),
            meta("z", bad_build),
        ];
        let order = [0, 1, 2];
        let opts = AirflowOpts::default();
        let mut polls = 0;
        let r = build_next_animation(&entries, &order, 2, None, &opts, || {
            polls += 1;
            false
        });
        assert!(matches!(r, Ok(Some((1, _)))));
        assert_eq!(polls, 2, "input polled between each failed attempt");

        let all_bad = [meta("x", bad_build), meta("z", bad_build)];
        let mut polls = 0;
        let r = build_next_animation(&all_bad, &[0, 1], 0, None, &opts, || {
            polls += 1;
            false
        });
        assert!(matches!(r, Err(AnimError::LoadFailed(ref m)) if m.contains("boom")));
        assert_eq!(polls, 2, "each entry tried exactly once");

        let r = build_next_animation(&all_bad, &[0, 1], 0, None, &opts, || true);
        assert!(matches!(r, Ok(None)), "abort stops immediately");

        let err = io::Error::other(AnimError::LoadFailed("boom".into()));
        assert!(anim_error_of(&err).is_some());
    }

    #[test]
    fn window_size_packing_round_trips() {
        store_window_size(&WindowSize {
            columns_rows: Size {
                width: 321,
                height: 99,
            },
            pixels: Size {
                width: 2560,
                height: 1600,
            },
        });
        assert_eq!(last_window_size(), Some((321, 99, 2560, 1600)));
    }
}
