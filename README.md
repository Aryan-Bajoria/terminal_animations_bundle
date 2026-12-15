# Terminal Animations Bundle

[![Python 3.10+](https://img.shields.io/badge/python-3.10%2B-blue.svg)](https://www.python.org/downloads/)
[![Zero Dependencies](https://img.shields.io/badge/dependencies-none-brightgreen.svg)](#architecture)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![60 FPS ANSI](https://img.shields.io/badge/render-60%20FPS%20ANSI-cyan.svg)](#architecture)

Two zero-dependency Python 3.10+ collections of **11** flicker-free, **60 FPS** ANSI terminal animations—combining Matrix-inspired living character art, selective shaded blocks (`░ ▒ ▓ █`), directional ASCII/Unicode contours, and `2×4` Braille traces over a **native transparent terminal background** (`bg=None`).

- **[`christmas-bundle`](christmas-bundle/README.md)** (`xmas-anim`) — 6 festive Christmas animations
- **[`engineering-bundle`](engineering-bundle/README.md)** (`eng-anim`) — 5 mechanical, electrical, aerospace, signal, and structural engineering simulations

---

## Quick Start

Run directly from a clone with **zero dependencies** and **no installation required**:

```bash
# Christmas Bundle — interactive TUI picker or direct launch
PYTHONPATH=christmas-bundle/src python3 -m christmas_bundle
PYTHONPATH=christmas-bundle/src python3 -m christmas_bundle tree --palette frost

# Engineering Bundle — interactive TUI picker or direct launch
PYTHONPATH=engineering-bundle/src python3 -m engineering_bundle
PYTHONPATH=engineering-bundle/src python3 -m engineering_bundle gears --palette brass
```

### Install via `pip`

```bash
pip install ./christmas-bundle ./engineering-bundle

xmas-anim     # interactive Christmas picker
eng-anim      # interactive Engineering picker
```

### Arch Linux (`makepkg` / AUR)

Each bundle includes a PEP 517 `PKGBUILD`:

```bash
# Build & install locally from a tagged release tarball
cd christmas-bundle && makepkg -si
cd engineering-bundle && makepkg -si
```

---

## Animation Catalog

### Christmas Bundle (`christmas-bundle` / `xmas-anim`)

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `tree` | Glowing Evergreen Christmas Tree | ANSI Character Art + Shaded Blocks | `classic`, `frost`, `hearth` |
| `bauble` | Swinging Glass Bauble Caustics | ANSI Character Art + Shaded Blocks | `ruby`, `emerald`, `sapphire` |
| `bokeh` | Fairy-Light Bokeh Curtain | ANSI Character Art + Shaded Blocks | `warm`, `festive`, `arctic` |
| `icicles` | Cascading Icicle Lights | ANSI Character Art + Shaded Blocks | `glacial`, `aurora`, `candlelight` |
| `wreath` | Festive Pine and Holly Wreath | ANSI Character Art + Shaded Blocks | `traditional`, `winterberry`, `gilded` |
| `advent` | Visual Advent Calendar Reveal | ANSI Character Art + Shaded Blocks | `heirloom`, `nordic`, `evergreen` |

### Engineering Bundle (`engineering-bundle` / `eng-anim`)

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `gears` | Interlocking Mechanical Gear Train | ANSI Character Art + Shaded Blocks | `blueprint`, `brass`, `titanium` |
| `circuit` | Live CPU Datapath & Logic Bus | ANSI Character Art + Shaded Blocks | `solder`, `amber`, `cyber` |
| `airflow` | [3D Aerodynamic Wind Tunnel](engineering-bundle/README.md#3d-wind-tunnel) | Native Pixels / ANSI | `cfd`, `tunnel`, `thermal` |
| `scope` | Phosphor Lissajous & Harmonic Oscilloscope | ANSI Braille + Character Art | `phosphor`, `amber`, `ice` |
| `truss` | Structural Bridge Truss & Load-Path Stress | ANSI Character Art + Shaded Blocks | `fea`, `blueprint`, `monolith` |

---

## CLI & Interactive Controls

Both `xmas-anim` (alias `christmas-bundle`) and `eng-anim` (alias `engineering-bundle`) share a unified CLI:

```bash
xmas-anim --list                            # list slugs, modalities, and palettes
xmas-anim bauble --palette emerald          # run a specific animation & palette
xmas-anim --shuffle --interval 15           # cycle all animations in the bundle
xmas-anim --random --duration 20            # pick one animation at random
NO_COLOR=1 eng-anim scope --fps 60          # pure monochrome glyph/intensity mode
```

### Interactive TUI Picker Keybindings

| Key | Action |
| :--- | :--- |
| `↑` / `↓`, `j` / `k`, `1`–`6` | Select animation |
| `←` / `→`, `p` | Cycle palette for highlighted animation |
| `Enter` | Launch selected animation |
| `s` | Start shuffle mode (`n`/`p` skips next/previous while playing) |
| `r` | Launch a random animation |
| `q`, `Esc`, `Ctrl+C` | Exit cleanly and restore terminal state |

---

## Architecture

Both bundles implement a shared zero-dependency differential ANSI engine (`engine.py`) built around five rendering invariants:

1. **DEC Mode 2026 Synchronized Output + Single-Syscall Flush**: Every frame is bracketed in `\x1b[?2026h` / `\x1b[?2026l` and emitted in one `os.write()` call for zero tearing or flicker.
2. **Double-Buffered `DiffSurface`**: Tracks `front` and `back` cell grids, coalesces horizontal runs, uses short-skip cursor advances (`\x1b[{n}C`) for `1–4` column gaps, and emits `0` bytes when no cells change.
3. **Virtual Pen SGR Deduplication & Native Transparency**: Tracks `(fg, bg, attrs)` across the frame using delta SGR sequences (`22`/`39`/`49`), preserves your native terminal background (`bg=None`), and falls back cleanly across 24-bit truecolor, 256-color, ANSI 16-color, and `NO_COLOR`.
4. **Perceptual OKLab Gradients & 1:2 Aspect Compensation**: Computes smooth foreground color ramps in OKLab, applies `4×4` Bayer dithering where needed, and scales horizontal offsets (`dx * 0.5`) so circular/orbital geometry stays round in monospace cells.
5. **Monotonic Deadline Pacing & Guaranteed Cleanup**: Drives physics from `time.perf_counter()` (`dt`-independent) and restores alt-screen, cursor visibility, auto-wrap, SGR attributes, and `termios` stdin settings on `q`, `Esc`, `SIGINT`, `SIGTERM`, and `SIGWINCH`.

---

## Repository Layout

```text
.
├── .github/
│   ├── ISSUE_TEMPLATE/
│   ├── PULL_REQUEST_TEMPLATE.md
│   └── workflows/ci.yml
├── christmas-bundle/
│   ├── PKGBUILD
│   ├── pyproject.toml
│   ├── README.md
│   └── src/christmas_bundle/
│       ├── cli.py
│       ├── engine.py
│       └── animations/{christmas_tree,glass_bauble,fairy_bokeh,icicle_lights,holly_wreath,advent_calendar}/
├── engineering-bundle/
│   ├── PKGBUILD
│   ├── pyproject.toml
│   ├── README.md
│   └── src/engineering_bundle/
│       ├── cli.py
│       ├── engine.py
│       └── animations/{gear_train,pcb_traces,wind_tunnel,oscilloscope,stress_truss}/
├── scripts/
│   └── verify_bundles.py
├── CHANGELOG.md
├── CODE_OF_CONDUCT.md
├── CONTRIBUTING.md
├── LICENSE
└── SECURITY.md
```

---

## Verification

Run the automated PTY hygiene, terminal restoration, and ANSI cell-audit suite across all 11 animations:

```bash
python3 scripts/verify_bundles.py
```

---

## Community & License

- [Contributing Guide](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md)
- [Code of Conduct](CODE_OF_CONDUCT.md)
- [Security Policy](SECURITY.md)
- [MIT License](LICENSE)
