# Terminal Animations Bundle (Rust + Ratatui Edition)

[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org/)
[![Ratatui](https://img.shields.io/badge/TUI-ratatui%200.29-cyan.svg)](https://ratatui.rs/)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![60 FPS ANSI](https://img.shields.io/badge/render-60%20FPS%20DEC--2026-brightgreen.svg)](#architecture)

A compiled Rust workspace of **11** flicker-free, **60 FPS** ANSI terminal animations powered by a **Ratatui Animation Studio TUI** (`anim-studio`, `xmas-anim`, `eng-anim`)—combining living character art, selective shaded blocks (`░ ▒ ▓ █`), directional ASCII/Unicode contours, `2×4` Braille traces, and native Kitty pixel graphics over a **native transparent terminal background** (`Color::Reset`).

- **`anim-studio`** — Unified Ratatui studio across **all 11 animations** with bundle filter tabs
- **[`christmas-bundle`](christmas-bundle/README.md)** (`xmas-anim` / `christmas-bundle`) — 6 festive Christmas animations
- **[`engineering-bundle`](engineering-bundle/README.md)** (`eng-anim` / `engineering-bundle`) — 5 mechanical, electrical, aerospace, signal, and structural engineering simulations

---

## Quick Start

Build and run directly with Cargo:

```bash
# Unified Ratatui Animation Studio (all 11 animations, live preview + palette swatches)
cargo run --release --bin anim-studio

# Christmas Bundle — Ratatui Studio or direct launch
cargo run --release --bin xmas-anim
cargo run --release --bin xmas-anim -- tree --palette frost

# Engineering Bundle — Ratatui Studio or direct launch
cargo run --release --bin eng-anim
cargo run --release --bin eng-anim -- gears --palette brass
```

### Install Locally via Cargo

```bash
cargo install --path .
cargo install --path christmas-bundle
cargo install --path engineering-bundle

anim-studio   # unified 11-animation Ratatui Studio
xmas-anim     # Christmas Ratatui Studio
eng-anim      # Engineering Ratatui Studio
```

### Arch Linux (`makepkg` / AUR)

Each bundle includes a Cargo `PKGBUILD`:

```bash
makepkg -p christmas-bundle/PKGBUILD -si
makepkg -p engineering-bundle/PKGBUILD -si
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

## CLI & Ratatui Animation Studio Controls

All three binaries (`anim-studio`, `xmas-anim`, `eng-anim`) share a unified `clap` CLI:

```bash
anim-studio --list                          # list all slugs, modalities, and palettes
xmas-anim bauble --palette emerald          # run a specific animation & palette
eng-anim --shuffle --interval 15            # cycle all animations in the bundle
anim-studio --random --duration 20          # pick one animation at random
NO_COLOR=1 eng-anim scope --fps 60          # pure monochrome glyph/intensity mode
```

### Ratatui Studio Keybindings

| Key | Action |
| :--- | :--- |
| `↑` / `↓`, `j` / `k`, `1`–`9` | Select animation (live 60 FPS split-pane preview) |
| `←` / `→`, `p` | Cycle palette with live OKLab color swatch preview |
| `Tab` | Switch bundle tab (`All`, `Christmas`, `Engineering` in `anim-studio`) |
| `/` | Filter animations by slug, title, or modality |
| `Enter` / `f` | Toggle borderless Fullscreen mode |
| `Space` | Pause / resume animation |
| `-` / `+` | Adjust playback speed (`0.25×` .. `2.50×`) |
| `s` / `r` | Start shuffle mode (`n`/`p` skips) / Launch random animation |
| `i` | Toggle compact HUD overlay in Fullscreen mode |
| `?` | Toggle centered Ratatui help modal |
| `q`, `Esc`, `Ctrl+C` | Back from Fullscreen, or exit cleanly and restore terminal state |

---

## Architecture

- **`crates/anim-core`**: Shared `Surface` cell buffer, perceptual **OKLab** gradient builder, `4×4` Bayer dithering, `hash2d`/`value_noise2d`, **Ratatui** `SurfaceWidget` + Studio UI (`Layout`, `Tabs`, `List`, `Block`, `Clear` modals), and a custom `SyncFrameWriter` wrapping Ratatui's `CrosstermBackend` output in **DEC Mode 2026** (`\x1b[?2026h` ... `\x1b[?2026l`) single-`write_all` flushes.
- **Native Terminal Transparency**: Background stays `Color::Reset` across the Studio and all ANSI animations, adapting across 24-bit truecolor, 256-color, ANSI-16, and `NO_COLOR`.
- **Signal & Cleanup Safety**: `SIGINT`/`SIGTERM` handlers via `libc::sigaction`, panic hook restoration, and `Drop` guarantees for alt-screen (`?1049l`), cursor (`?25h`), wrap (`?7h`), SGR reset (`\x1b[0m`), raw mode, and Kitty graphics deletion (`a=d,d=I`).

---

## Verification

Run Rust unit/surface-audit tests and the full PTY hygiene + Kitty graphics verification suite:

```bash
cargo test --workspace --release
python3 scripts/verify_bundles.py
```

---

## Community & License

- [Contributing Guide](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md)
- [Code of Conduct](CODE_OF_CONDUCT.md)
- [Security Policy](SECURITY.md)
- [MIT License](LICENSE)
