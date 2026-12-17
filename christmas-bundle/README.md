# Christmas Bundle — Rust + Ratatui Edition (`xmas-anim`)

A compiled Rust bundle of six 60 FPS ANSI character-art, Matrix-inspired living trail, and shaded-block (`░ ▒ ▓ █`) Christmas terminal animations rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `tree` | Glowing Evergreen Christmas Tree | ANSI Character Art + Shaded Blocks | `classic`, `frost`, `hearth` |
| `bauble` | Swinging Glass Bauble Caustics | ANSI Character Art + Shaded Blocks | `ruby`, `emerald`, `sapphire` |
| `bokeh` | Fairy-Light Bokeh Curtain | ANSI Character Art + Shaded Blocks | `warm`, `festive`, `arctic` |
| `icicles` | Cascading Icicle Lights | ANSI Character Art + Shaded Blocks | `glacial`, `aurora`, `candlelight` |
| `wreath` | Festive Pine and Holly Wreath | ANSI Character Art + Shaded Blocks | `traditional`, `winterberry`, `gilded` |
| `advent` | Visual Advent Calendar Reveal | ANSI Character Art + Shaded Blocks | `heirloom`, `nordic`, `evergreen` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release --bin xmas-anim

# Or install binaries (`xmas-anim` & `christmas-bundle`)
cargo install --path .
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
xmas-anim

# Launch a specific animation
xmas-anim tree --palette frost --fps 60

# List all animations and palettes
xmas-anim --list

# Cycle through all six animations every 15 seconds (n/p to skip, q/Esc to quit)
xmas-anim --shuffle --interval 15

# Pick a random animation
xmas-anim --random --duration 20
```

### Ratatui Studio Controls

- `↑`/`↓`, `j`/`k`, or `1`–`6`: Select animation (updates live preview pane)
- `←`/`→` or `p`: Cycle palette with live OKLab color swatches
- `Enter` / `f`: Fullscreen mode (`i` toggles HUD, `Esc`/`q` returns to Studio)
- `Space` / `-`/`+`: Pause/resume & adjust playback speed (`0.25×`..`2.50×`)
- `/`: Search filter · `s`: Shuffle · `r`: Random · `?`: Help · `q`/`Esc`: Quit
