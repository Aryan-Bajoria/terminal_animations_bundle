//! Encode a static scene and moving flow overlay for the Kitty graphics protocol.

use std::collections::HashSet;
use std::env;
use std::io::{self, IsTerminal, Write};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use flate2::{Compress, Compression, FlushCompress, Status};

use super::native::PixelView;

const CHUNK: usize = 4096;
/// 3072 raw bytes base64-encode to exactly 4096 bytes (multiple of 3 -> no mid-stream padding).
const RAW_CHUNK: usize = 3072;
const MAX_W: f64 = 1920.0;
const MAX_H: f64 = 1080.0;
const FALLBACK_CELL: (f64, f64) = (9.0, 18.0);
const ID_BASE: u32 = 0x5C00_0000;
const Z_BACKDROP: i32 = -2;
const Z_OVERLAY: i32 = -1;
const PLACEMENT: u32 = 1;
const MAX_OVERLAY_FPS: f64 = 60.0;

pub fn available() -> bool {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return false;
    }
    if !env::var("NO_COLOR").unwrap_or_default().is_empty()
        || !env::var("TMUX").unwrap_or_default().is_empty()
        || !env::var("STY").unwrap_or_default().is_empty()
    {
        return false;
    }
    let term = env::var("TERM").unwrap_or_default();
    if term.starts_with("screen") || term.starts_with("tmux") {
        return false;
    }
    let term_prog = env::var("TERM_PROGRAM").unwrap_or_default().to_lowercase();
    matches!(term.as_str(), "xterm-kitty" | "xterm-ghostty")
        || matches!(term_prog.as_str(), "kitty" | "ghostty")
}

fn query_cell_pixels() -> (f64, f64) {
    if let Some((cols, rows, px_w, px_h)) = anim_core::terminal::last_window_size() {
        if cols > 0 && rows > 0 && px_w > 0 && px_h > 0 {
            return (px_w as f64 / cols as f64, px_h as f64 / rows as f64);
        }
    }
    #[cfg(unix)]
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) == 0
            && ws.ws_col > 0
            && ws.ws_row > 0
            && ws.ws_xpixel > 0
            && ws.ws_ypixel > 0
        {
            return (
                ws.ws_xpixel as f64 / ws.ws_col as f64,
                ws.ws_ypixel as f64 / ws.ws_row as f64,
            );
        }
    }
    FALLBACK_CELL
}

pub fn pixel_size(cols: usize, rows: usize) -> (usize, usize) {
    let (cw, ch) = query_cell_pixels();
    let w = cols.max(1) as f64 * cw;
    let h = rows.saturating_sub(2).max(1) as f64 * ch;
    let scale = 1.0_f64.min(MAX_W / w).min(MAX_H / h);
    (
        ((w * scale).round() as usize).max(1),
        ((h * scale).round() as usize).max(1),
    )
}

fn write_place(out: &mut Vec<u8>, image_id: u32, cols: usize, rows: usize, z: i32) {
    let _ = write!(
        out,
        "\x1b_Ga=p,i={image_id},p={PLACEMENT},c={cols},r={rows},z={z},C=1,q=2\x1b\\"
    );
}

fn write_delete(out: &mut Vec<u8>, image_id: u32) {
    let _ = write!(out, "\x1b_Ga=d,d=I,i={image_id},q=2\x1b\\");
}

pub struct KittyCanvas {
    ids: [[u32; 2]; 2],
    deletes: Vec<u8>,
    slot: [usize; 2],
    live: HashSet<u32>,
    view_id: Option<u64>,
    place_key: Option<(usize, usize)>,
    last_t: Option<f64>,
    last_ov_t: Option<f64>,
    compressor: Compress,
    zbuf: Vec<u8>,
}

impl KittyCanvas {
    pub fn new() -> Self {
        let base = ID_BASE + (std::process::id() & 0xFFFF) * 4;
        let ids = [[base, base + 1], [base + 2, base + 3]];
        let mut deletes = Vec::with_capacity(128);
        for pair in &ids {
            for &id in pair {
                write_delete(&mut deletes, id);
            }
        }
        Self {
            ids,
            deletes,
            slot: [0, 0],
            live: HashSet::new(),
            view_id: None,
            place_key: None,
            last_t: None,
            last_ov_t: None,
            compressor: Compress::new(Compression::new(1), true),
            zbuf: Vec::new(),
        }
    }

    fn current_id(&self, layer: usize) -> u32 {
        self.ids[layer][self.slot[layer]]
    }

    fn compress_rgba(&mut self, rgba: &[u8]) {
        self.compressor.reset();
        self.zbuf.clear();
        let mut in_pos = 0usize;
        loop {
            if self.zbuf.capacity() - self.zbuf.len() < 4096 {
                self.zbuf.reserve(65536);
            }
            let before_in = self.compressor.total_in();
            let before_out = self.compressor.total_out();
            let status = self
                .compressor
                .compress_vec(&rgba[in_pos..], &mut self.zbuf, FlushCompress::Finish)
                .unwrap_or(Status::StreamEnd);
            in_pos += (self.compressor.total_in() - before_in) as usize;
            match status {
                Status::StreamEnd => break,
                Status::Ok => {}
                Status::BufError => {
                    if self.compressor.total_out() == before_out
                        && self.compressor.total_in() == before_in
                    {
                        let extra = self.zbuf.capacity().max(65536);
                        self.zbuf.reserve(extra);
                    }
                }
            }
        }
    }

    fn transmit_into(&mut self, image_id: u32, w: usize, h: usize, rgba: &[u8], out: &mut Vec<u8>) {
        self.compress_rgba(rgba);
        let zlen = self.zbuf.len();
        if zlen == 0 {
            return;
        }
        let est_b64 = zlen.div_ceil(3) * 4;
        let est_chunks = zlen.div_ceil(RAW_CHUNK);
        out.reserve(est_b64 + est_chunks * 24 + 64);

        let mut b64_buf = [0u8; CHUNK];
        for pos in (0..zlen).step_by(RAW_CHUNK) {
            let end = (pos + RAW_CHUNK).min(zlen);
            let more = if end < zlen { '1' } else { '0' };
            let encoded_len = STANDARD
                .encode_slice(&self.zbuf[pos..end], &mut b64_buf)
                .unwrap_or(0);
            if pos == 0 {
                let _ = write!(
                    out,
                    "\x1b_Ga=t,f=32,o=z,s={w},v={h},i={image_id},q=2,m={more};"
                );
            } else {
                let _ = write!(out, "\x1b_Gm={more},q=2;");
            }
            out.extend_from_slice(&b64_buf[..encoded_len]);
            out.extend_from_slice(b"\x1b\\");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn swap_into(
        &mut self,
        layer: usize,
        w: usize,
        h: usize,
        rgba: &[u8],
        cols: usize,
        rows: usize,
        out: &mut Vec<u8>,
    ) {
        let current = self.current_id(layer);
        let old = if self.live.contains(&current) {
            Some(current)
        } else {
            None
        };
        self.slot[layer] ^= 1;
        let new_id = self.current_id(layer);
        self.transmit_into(new_id, w, h, rgba, out);
        let z = if layer == 0 { Z_BACKDROP } else { Z_OVERLAY };
        write_place(out, new_id, cols, rows, z);
        self.live.insert(new_id);
        if let Some(old_id) = old {
            write_delete(out, old_id);
            self.live.remove(&old_id);
        }
    }

    pub fn update_into(
        &mut self,
        view: &mut PixelView,
        t: f64,
        cols: usize,
        rows: usize,
        out: &mut Vec<u8>,
    ) {
        let interior = rows.saturating_sub(2);
        if cols < 1 || interior < 1 {
            return;
        }
        let start_len = out.len();
        out.extend_from_slice(b"\x1b7\x1b[2;1H");
        let body_start = out.len();

        let key = (cols, rows);
        let mut force_overlay = false;
        if self.view_id != Some(view.id) {
            let (w, h) = (view.width, view.height);
            self.swap_into(0, w, h, &view.rgba, cols, interior, out);
            self.view_id = Some(view.id);
            force_overlay = true;
        } else if self.place_key != Some(key) {
            let id0 = self.current_id(0);
            write_place(out, id0, cols, interior, Z_BACKDROP);
            force_overlay = true;
        }
        self.place_key = Some(key);

        let ov_due = force_overlay
            || (self.last_t != Some(t)
                && self
                    .last_ov_t
                    .is_none_or(|lt| t < lt || (t - lt) >= (1.0 / MAX_OVERLAY_FPS) - 1e-6));
        if ov_due {
            let ov_w = view.ov_width;
            let ov_h = view.ov_height;
            let _ = view.overlay(t);
            let changed = view.overlay_changed();
            self.last_t = Some(t);
            if force_overlay || changed {
                self.swap_into(1, ov_w, ov_h, view.overlay_bytes(), cols, interior, out);
                self.last_ov_t = Some(t);
            }
        }

        if out.len() == body_start {
            out.truncate(start_len);
        } else {
            out.extend_from_slice(b"\x1b8");
        }
    }

    pub fn update(&mut self, view: &mut PixelView, t: f64, cols: usize, rows: usize) -> Vec<u8> {
        let mut out = Vec::new();
        self.update_into(view, t, cols, rows, &mut out);
        out
    }

    pub fn invalidate(&mut self) {
        self.view_id = None;
        self.place_key = None;
        self.last_t = None;
        self.last_ov_t = None;
    }

    pub fn has_live(&self) -> bool {
        !self.live.is_empty()
    }

    pub fn cleanup_bytes(&self) -> &[u8] {
        if self.live.is_empty() {
            &[]
        } else {
            &self.deletes
        }
    }

    pub fn cleanup(&self) -> Vec<u8> {
        self.cleanup_bytes().to_vec()
    }

    pub fn clear_into(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.cleanup_bytes());
        self.slot = [0, 0];
        self.live.clear();
        self.invalidate();
    }

    pub fn clear(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.clear_into(&mut out);
        out
    }
}

impl Default for KittyCanvas {
    fn default() -> Self {
        Self::new()
    }
}
