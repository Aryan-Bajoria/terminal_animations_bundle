use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, smoothstep, tick, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "hexdump",
    title: "Hexadecimal Memory Dump",
    description: "Rapidly scrolling columns of hex memory addresses that periodically lock onto a corrupted block, flash red, and self-repair.",
    modality: "ANSI Character Art",
    bundle: "matrixes",
    palettes: &["terminal", "cobalt", "amber"],
    palette_swatches: &[
        [(28, 152, 82), (255, 68, 76), (178, 255, 214)],
        [(46, 158, 224), (255, 74, 112), (255, 226, 128)],
        [(208, 134, 34), (255, 62, 58), (186, 255, 148)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const HEX_CHARS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
];

struct PaletteSpec {
    normal: &'static [Rgb],
    addr: Rgb,
    sep: Rgb,
    fault: &'static [Rgb],
    repair: &'static [Rgb],
    header: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "cobalt" => PaletteSpec {
            normal: &[(24, 62, 102), (46, 158, 224), (132, 224, 255)],
            addr: (116, 198, 248),
            sep: (38, 86, 128),
            fault: &[(142, 22, 54), (255, 74, 112), (255, 210, 224)],
            repair: &[(220, 172, 48), (255, 226, 128), (244, 252, 255)],
            header: (168, 232, 255),
        },
        "amber" => PaletteSpec {
            normal: &[(88, 52, 16), (208, 134, 34), (255, 206, 104)],
            addr: (246, 184, 78),
            sep: (116, 72, 24),
            fault: &[(146, 20, 20), (255, 62, 58), (255, 212, 202)],
            repair: &[(84, 184, 62), (186, 255, 148), (246, 255, 232)],
            header: (255, 224, 146),
        },
        _ => PaletteSpec {
            normal: &[(16, 68, 38), (28, 152, 82), (98, 238, 148)],
            addr: (96, 218, 142),
            sep: (26, 94, 54),
            fault: &[(148, 20, 28), (255, 68, 76), (255, 212, 216)],
            repair: &[(88, 224, 148), (178, 255, 214), (246, 255, 250)],
            header: (152, 248, 192),
        },
    }
}

struct HexDump {
    normal_lut: Vec<Rgb>,
    fault_lut: Vec<Rgb>,
    repair_lut: Vec<Rgb>,
    addr_fg: Rgb,
    sep_fg: Rgb,
    header_fg: Rgb,
}

impl HexDump {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            normal_lut: build_oklab_lut(spec.normal, 32),
            fault_lut: build_oklab_lut(spec.fault, 32),
            repair_lut: build_oklab_lut(spec.repair, 32),
            addr_fg: spec.addr,
            sep_fg: spec.sep,
            header_fg: spec.header,
        }
    }
}

#[inline]
fn draw_hex_u16(surf: &mut Surface, x: i32, y: i32, val: u16, fg: Rgb, attrs: u8) {
    surf.set_glyph(x, y, '0', Some(fg), attrs);
    surf.set_glyph(x + 1, y, 'x', Some(fg), attrs);
    surf.set_glyph(
        x + 2,
        y,
        HEX_CHARS[((val >> 12) & 0xF) as usize],
        Some(fg),
        attrs,
    );
    surf.set_glyph(
        x + 3,
        y,
        HEX_CHARS[((val >> 8) & 0xF) as usize],
        Some(fg),
        attrs,
    );
    surf.set_glyph(
        x + 4,
        y,
        HEX_CHARS[((val >> 4) & 0xF) as usize],
        Some(fg),
        attrs,
    );
    surf.set_glyph(x + 5, y, HEX_CHARS[(val & 0xF) as usize], Some(fg), attrs);
}

#[inline]
fn draw_hex_u8(surf: &mut Surface, x: i32, y: i32, val: u8, fg: Rgb, attrs: u8) {
    surf.set_glyph(
        x,
        y,
        HEX_CHARS[((val >> 4) & 0xF) as usize],
        Some(fg),
        attrs,
    );
    surf.set_glyph(x + 1, y, HEX_CHARS[(val & 0xF) as usize], Some(fg), attrs);
}

#[inline]
fn byte_to_ascii(b: u8) -> char {
    if (0x21..=0x7E).contains(&b) {
        b as char
    } else {
        '.'
    }
}

#[inline]
fn gen_byte(addr: u16, byte_idx: i32, bank_id: i32) -> u8 {
    let h = hash2d(addr as i32, byte_idx.wrapping_add(bank_id * 17), 733);
    (h * 256.0) as u8
}

/// Compute continuous scroll row offset where scrolling slows/locks during fault/repair.
fn compute_scroll_steps(t: f64, period: f64, scroll_rate: f64) -> (f64, i32, f64) {
    let t_w = if t.is_finite() {
        t.rem_euclid(TICK_PERIOD)
    } else {
        0.0
    };
    let cycle = (t_w / period).floor();
    let cycle_idx = cycle as i32;
    let phase = (t_w / period) - cycle;

    // Active scrolling only occupies [0.0 .. 0.36] of each cycle; [0.36 .. 1.0] locks onto block
    let scroll_window = 0.36;
    let rows_per_cycle = period * scroll_rate * scroll_window;
    let phase_scroll = if phase < scroll_window {
        phase / scroll_window
    } else {
        1.0
    };
    let total_rows = cycle * rows_per_cycle + phase_scroll * rows_per_cycle;
    (total_rows, cycle_idx, phase)
}

impl Animation for HexDump {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 12 || surf.rows < 4 {
            return;
        }

        let cols = surf.cols as i32;
        let rows = surf.rows as i32;
        let period = 2.2;
        let scroll_rate = 26.0;

        let (scroll_pos, cycle_idx, phase) = compute_scroll_steps(t, period, scroll_rate);
        let base_scroll = scroll_pos.floor() as i32;

        // Determine fault state from phase
        // 0.00..0.34: scrolling
        // 0.34..0.66: locked onto corrupted block, flashing red
        // 0.66..0.94: sweeping ECC repair through block
        // 0.94..1.00: verified flash before unlocking
        let is_locked = phase >= 0.34;
        let is_fault = (0.34..0.66).contains(&phase);
        let is_repair = (0.66..0.94).contains(&phase);
        let is_verified = phase >= 0.94;

        let n_max = self.normal_lut.len() - 1;
        let f_max = self.fault_lut.len() - 1;
        let r_max = self.repair_lut.len() - 1;

        // Choose layout based on width
        let (num_banks, bytes_per_row, show_ascii) = if cols >= 92 {
            (2, 8, true)
        } else if cols >= 76 {
            (2, 6, true)
        } else if cols >= 48 {
            (1, 8, true)
        } else {
            (1, 4, false)
        };

        let bank_width = if show_ascii {
            // marker(2) + addr(6) + sep(3) + bytes(bytes*3 - 1 + mid_gap) + sep(3) + ascii(bytes)
            let mid_gap = if bytes_per_row >= 6 { 1 } else { 0 };
            2 + 6 + 3 + (bytes_per_row * 3 - 1 + mid_gap) + 3 + bytes_per_row
        } else {
            2 + 6 + 3 + (bytes_per_row * 3 - 1)
        };

        let total_w = if num_banks == 2 {
            bank_width * 2 + 3
        } else {
            bank_width
        };
        let start_x = ((cols - total_w) / 2).max(0);

        // Header bar (y = 0) and rule (y = 1)
        let spinner = ['|', '/', '-', '\\'][(tick(t, 10.0) & 3) as usize];
        let fault_flash = 0.5 + 0.5 * (t * 22.0).sin();

        let (status_str, status_fg, status_attr) = if is_fault {
            let fg = lerp_rgb(
                self.fault_lut[f_max / 2],
                self.fault_lut[f_max],
                fault_flash,
            );
            ("FAULT LOCK // ECC SCAN", fg, ATTR_BOLD)
        } else if is_repair {
            ("ECC REPAIR // PATCHING", self.repair_lut[r_max], ATTR_BOLD)
        } else if is_verified {
            ("BLOCK VERIFIED // OK", self.repair_lut[r_max], ATTR_BOLD)
        } else {
            ("MEM_BUS // STREAMING", self.header_fg, ATTR_NORMAL)
        };

        surf.draw_text(start_x, 0, "HEX_MON", Some(self.header_fg), None, ATTR_BOLD);
        surf.set_glyph(start_x + 8, 0, spinner, Some(self.addr_fg), ATTR_BOLD);
        let status_x = start_x + 11;
        if status_x + 8 < cols {
            surf.draw_text(status_x, 0, status_str, Some(status_fg), None, status_attr);
        }

        for x in 0..cols {
            let ch = if num_banks == 2 && x == start_x + bank_width + 1 {
                '┬'
            } else {
                '─'
            };
            surf.set_glyph(x, 1, ch, Some(self.sep_fg), ATTR_DIM);
        }

        let data_top = 2;
        let data_rows = (rows - data_top).max(1);

        // Target block (bank + rows) deterministic per cycle
        let fault_bank = if num_banks == 2 && hash2d(cycle_idx, 3, 911) > 0.5 {
            1
        } else {
            0
        };
        let block_len = 4.min(data_rows);
        let max_start = (data_rows - block_len).max(1);
        let block_start_rel = ((hash2d(cycle_idx, 19, 911) * max_start as f64) as i32)
            .clamp(0, (data_rows - block_len).max(0));
        let repair_progress = if is_repair {
            smoothstep(0.66, 0.92, phase) * block_len as f64
        } else if is_verified {
            block_len as f64 + 1.0
        } else {
            0.0
        };

        for bank in 0..num_banks {
            let bx = start_x + bank * (bank_width + 3);
            let bank_base: u16 = if bank == 0 { 0x7F00 } else { 0xA400 };
            let bank_scroll = base_scroll.wrapping_add(bank * 7);

            if num_banks == 2 && bank == 1 {
                let div_x = start_x + bank_width + 1;
                for y in data_top..rows {
                    surf.set_glyph(div_x, y, '│', Some(self.sep_fg), ATTR_DIM);
                }
            }

            for r in 0..data_rows {
                let y = data_top + r;
                let row_idx = bank_scroll.wrapping_add(r);
                let addr =
                    bank_base.wrapping_add((row_idx as u16).wrapping_mul(bytes_per_row as u16));

                let in_target = is_locked
                    && bank == fault_bank
                    && r >= block_start_rel
                    && r < block_start_rel + block_len;

                let rel_in_block = (r - block_start_rel) as f64;
                let row_repaired =
                    in_target && (is_verified || rel_in_block + 0.5 < repair_progress);
                let row_repairing = in_target
                    && is_repair
                    && !row_repaired
                    && rel_in_block <= repair_progress + 0.35;

                // Row accent / bracket marker
                if in_target {
                    let (m_ch, m_fg) = if row_repaired {
                        ('✓', self.repair_lut[r_max])
                    } else if row_repairing {
                        ('»', self.repair_lut[r_max / 2])
                    } else {
                        let pulse_fg = lerp_rgb(
                            self.fault_lut[f_max / 2],
                            self.fault_lut[f_max],
                            fault_flash,
                        );
                        ('▶', pulse_fg)
                    };
                    surf.set_glyph(bx, y, m_ch, Some(m_fg), ATTR_BOLD);
                } else {
                    // Subtle live scanline highlight drifting down non-locked rows
                    let scan_dist = ((r as f64 - (t * 9.0).rem_euclid(data_rows as f64)).abs())
                        .min(data_rows as f64);
                    if scan_dist < 1.0 {
                        surf.set_glyph(bx, y, '·', Some(self.addr_fg), ATTR_NORMAL);
                    }
                }

                // Address
                let addr_x = bx + 2;
                let (a_fg, a_attr) = if in_target && !row_repaired {
                    (self.fault_lut[f_max], ATTR_BOLD)
                } else if row_repaired {
                    (self.repair_lut[r_max], ATTR_BOLD)
                } else {
                    (self.addr_fg, ATTR_NORMAL)
                };
                draw_hex_u16(surf, addr_x, y, addr, a_fg, a_attr);

                let sep1_x = addr_x + 6 + 1;
                surf.set_glyph(sep1_x, y, '│', Some(self.sep_fg), ATTR_DIM);

                // Hex bytes + ASCII preview
                let bytes_x = sep1_x + 2;
                let mid_gap = if bytes_per_row >= 6 { 1 } else { 0 };
                let ascii_sep_x = bytes_x + bytes_per_row * 3 - 1 + mid_gap + 1;
                if show_ascii {
                    surf.set_glyph(ascii_sep_x, y, '│', Some(self.sep_fg), ATTR_DIM);
                }
                let ascii_x = ascii_sep_x + 2;

                let scramble_tick = tick(t, 28.0);
                let hot_tick = tick(t, 5.0);
                let shimmer_phase =
                    0.5 + 0.5 * (row_idx as f64 * 0.45 - t * 3.2 + bank as f64).sin();

                for b_idx in 0..bytes_per_row {
                    let gap = if bytes_per_row >= 6 && b_idx >= bytes_per_row / 2 {
                        1
                    } else {
                        0
                    };
                    let cx = bytes_x + b_idx * 3 + gap;
                    let clean_byte = gen_byte(addr, b_idx, bank);

                    let (val, fg, attrs) = if in_target {
                        if row_repaired {
                            let glow =
                                (1.0 - (repair_progress - rel_in_block) * 0.25).clamp(0.4, 1.0);
                            let idx = ((glow * r_max as f64) as usize).min(r_max);
                            (clean_byte, self.repair_lut[idx], ATTR_BOLD)
                        } else if row_repairing {
                            let corr = gen_byte(
                                addr,
                                b_idx.wrapping_add(scramble_tick.wrapping_mul(5)),
                                bank + 3,
                            );
                            let fg = lerp_rgb(self.fault_lut[f_max], self.repair_lut[r_max], 0.5);
                            (corr, fg, ATTR_BOLD)
                        } else {
                            // Corrupted flashing red byte
                            let corr = if hash2d(row_idx, b_idx, scramble_tick) > 0.22 {
                                gen_byte(
                                    addr,
                                    b_idx.wrapping_add(scramble_tick.wrapping_mul(11)),
                                    bank + 9,
                                )
                            } else {
                                clean_byte
                            };
                            let f_idx =
                                (((0.45 + 0.55 * fault_flash) * f_max as f64) as usize).min(f_max);
                            (corr, self.fault_lut[f_idx], ATTR_BOLD)
                        }
                    } else {
                        // Normal live memory byte with subtle activity shimmer
                        let is_hot =
                            hash2d(row_idx, b_idx, hot_tick.wrapping_add(bank * 13)) > 0.93;
                        let intensity = if is_hot {
                            0.95
                        } else if clean_byte == 0 {
                            0.18
                        } else {
                            0.35 + 0.45 * shimmer_phase
                        };
                        let idx = ((intensity * n_max as f64) as usize).min(n_max);
                        let attr = if is_hot {
                            ATTR_BOLD
                        } else if intensity > 0.45 {
                            ATTR_NORMAL
                        } else {
                            ATTR_DIM
                        };
                        (clean_byte, self.normal_lut[idx], attr)
                    };

                    if row_repairing && hash2d(b_idx, r, scramble_tick) > 0.55 {
                        surf.set_glyph(cx, y, '▓', Some(fg), ATTR_BOLD);
                        surf.set_glyph(cx + 1, y, '▒', Some(fg), ATTR_BOLD);
                    } else {
                        draw_hex_u8(surf, cx, y, val, fg, attrs);
                    }

                    if show_ascii {
                        let ach = if in_target && !row_repaired && !row_repairing {
                            if b_idx.wrapping_add(scramble_tick).rem_euclid(3) == 0 {
                                '!'
                            } else {
                                '×'
                            }
                        } else {
                            byte_to_ascii(val)
                        };
                        let a_attr = if in_target { ATTR_BOLD } else { ATTR_DIM };
                        surf.set_glyph(ascii_x + b_idx, y, ach, Some(fg), a_attr);
                    }
                }

                if in_target && !row_repaired {
                    let end_x = bx + bank_width - 1;
                    if end_x < cols {
                        surf.set_glyph(end_x, y, '◀', Some(self.fault_lut[f_max]), ATTR_BOLD);
                    }
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(HexDump::new(palette)))
}
