# Cats Bundle — Rust + Ratatui Edition (`cats-anim`)

A compiled Rust bundle of six 60 FPS ANSI character-art and shaded-block (`░ ▒ ▓ █`) cat-themed terminal animations rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `napper` | Keyboard Napper | ANSI Character Art + Shaded Blocks | `ginger`, `tuxedo`, `siamese` |
| `laser` | Laser Pointer Chase | ANSI Character Art + Shaded Blocks | `crimson`, `emerald`, `magenta` |
| `loaf` | Tail-Swish Loaf | ANSI Character Art + Shaded Blocks | `calico`, `lavender`, `tabby` |
| `ambush` | Box Ambush | ANSI Character Art + Shaded Blocks | `cardboard`, `midnight`, `pastel` |
| `fishbowl` | Fishbowl Watch | ANSI Character Art + Shaded Blocks | `aquarium`, `koi`, `reef` |
| `yarn` | Yarn Ball Unravel | ANSI Character Art + Shaded Blocks | `rose`, `teal`, `sunflower` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release -p cats-bundle --bin cats-anim

# Or install binaries (`cats-anim` & `cats-bundle`)
cargo install --path cats-bundle
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
cats-anim

# Launch a specific animation
cats-anim napper --palette ginger --fps 60

# List all animations and palettes
cats-anim --list

# Cycle through all six animations every 15 seconds (n/p to skip, q/Esc to quit)
cats-anim --shuffle --interval 15

# Pick a random animation
cats-anim --random --duration 20
```

### Ratatui Studio Controls

- `↑`/`↓`, `j`/`k`, or `1`–`6`: Select animation (updates live preview pane)
- `←`/`→` or `p`: Cycle palette with live OKLab color swatches
- `Enter` / `f`: Fullscreen mode (`i` toggles HUD, `Esc`/`q` returns to Studio)
- `Space` / `-`/`+`: Pause/resume & adjust playback speed (`0.25×`..`2.50×`)
- `/`: Search filter · `s`: Shuffle · `r`: Random · `?`: Help · `q`/`Esc`: Quit
