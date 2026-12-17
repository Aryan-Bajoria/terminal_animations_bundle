//! Encode a static scene and moving flow overlay for the Kitty graphics protocol.

use std::collections::HashSet;
use std::env;
use std::io::{self, IsTerminal, Write};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::native::PixelView;

const CHUNK: usize = 4096;
const MAX_W: f64 = 1920.0;
const MAX_H: f64 = 1080.0;
const FALLBACK_CELL: (f64, f64) = (9.0, 18.0);
const ID_BASE: u32 = 0x5C00_0000;
const Z_BACKDROP: i32 = -2;
const Z_OVERLAY: i32 = -1;
const PLACEMENT: u32 = 1;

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

#[cfg(unix)]
fn query_cell_pixels() -> (f64, f64) {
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

#[cfg(not(unix))]
fn query_cell_pixels() -> (f64, f64) {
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

fn transmit(image_id: u32, w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(1));
    let _ = encoder.write_all(rgba);
    let compressed = encoder.finish().unwrap_or_default();
    let encoded = STANDARD.encode(&compressed);
    let data = encoded.as_bytes();
    let head = format!("a=t,f=32,o=z,s={w},v={h},i={image_id},q=2");
    let mut out = Vec::with_capacity(data.len() + 256);
    let n = data.len();
    for pos in (0..n).step_by(CHUNK) {
        let end = (pos + CHUNK).min(n);
        let more = if end < n { "1" } else { "0" };
        out.extend_from_slice(b"\x1b_G");
        if pos == 0 {
            out.extend_from_slice(head.as_bytes());
            out.extend_from_slice(b",m=");
            out.extend_from_slice(more.as_bytes());
        } else {
            out.extend_from_slice(b"m=");
            out.extend_from_slice(more.as_bytes());
            out.extend_from_slice(b",q=2");
        }
        out.push(b';');
        out.extend_from_slice(&data[pos..end]);
        out.extend_from_slice(b"\x1b\\");
    }
    out
}

fn place(image_id: u32, cols: usize, rows: usize, z: i32) -> Vec<u8> {
    format!("\x1b_Ga=p,i={image_id},p={PLACEMENT},c={cols},r={rows},z={z},C=1,q=2\x1b\\")
        .into_bytes()
}

fn delete(image_id: u32) -> Vec<u8> {
    format!("\x1b_Ga=d,d=I,i={image_id},q=2\x1b\\").into_bytes()
}

pub struct KittyCanvas {
    ids: [[u32; 2]; 2],
    deletes: Vec<u8>,
    slot: [usize; 2],
    live: HashSet<u32>,
    view_id: Option<u64>,
    place_key: Option<(usize, usize)>,
    last_t: Option<f64>,
}

impl KittyCanvas {
    pub fn new() -> Self {
        let base = ID_BASE + (std::process::id() & 0xFFFF) * 4;
        let ids = [[base, base + 1], [base + 2, base + 3]];
        let mut deletes = Vec::new();
        for pair in &ids {
            for &id in pair {
                deletes.extend_from_slice(&delete(id));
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
        }
    }

    fn current_id(&self, layer: usize) -> u32 {
        self.ids[layer][self.slot[layer]]
    }

    fn swap(
        &mut self,
        layer: usize,
        w: usize,
        h: usize,
        rgba: &[u8],
        cols: usize,
        rows: usize,
    ) -> Vec<u8> {
        let current = self.current_id(layer);
        let old = if self.live.contains(&current) {
            Some(current)
        } else {
            None
        };
        self.slot[layer] ^= 1;
        let new_id = self.current_id(layer);
        let mut out = transmit(new_id, w, h, rgba);
        let z = if layer == 0 { Z_BACKDROP } else { Z_OVERLAY };
        out.extend_from_slice(&place(new_id, cols, rows, z));
        self.live.insert(new_id);
        if let Some(old_id) = old {
            out.extend_from_slice(&delete(old_id));
            self.live.remove(&old_id);
        }
        out
    }

    pub fn update(&mut self, view: &mut PixelView, t: f64, cols: usize, rows: usize) -> Vec<u8> {
        let interior = rows.saturating_sub(2);
        if cols < 1 || interior < 1 {
            return Vec::new();
        }
        let key = (cols, rows);
        let mut body = Vec::new();
        let mut force_overlay = false;
        if self.view_id != Some(view.id) {
            let (w, h) = (view.width, view.height);
            body.extend_from_slice(&self.swap(0, w, h, &view.rgba, cols, interior));
            self.view_id = Some(view.id);
            force_overlay = true;
        } else if self.place_key != Some(key) {
            let id0 = self.current_id(0);
            body.extend_from_slice(&place(id0, cols, interior, Z_BACKDROP));
            force_overlay = true;
        }
        self.place_key = Some(key);
        if force_overlay || self.last_t != Some(t) {
            let ov_w = view.ov_width;
            let ov_h = view.ov_height;
            let ov_bytes = view.overlay(t);
            body.extend_from_slice(&self.swap(1, ov_w, ov_h, ov_bytes, cols, interior));
            self.last_t = Some(t);
        }
        if body.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(body.len() + 12);
        out.extend_from_slice(b"\x1b7\x1b[2;1H");
        out.extend_from_slice(&body);
        out.extend_from_slice(b"\x1b8");
        out
    }

    pub fn invalidate(&mut self) {
        self.view_id = None;
        self.place_key = None;
        self.last_t = None;
    }

    pub fn cleanup(&self) -> Vec<u8> {
        if self.live.is_empty() {
            Vec::new()
        } else {
            self.deletes.clone()
        }
    }

    pub fn clear(&mut self) -> Vec<u8> {
        let out = self.cleanup();
        self.slot = [0, 0];
        self.live.clear();
        self.invalidate();
        out
    }
}

impl Default for KittyCanvas {
    fn default() -> Self {
        Self::new()
    }
}
