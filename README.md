# Terminal Animations Bundle (Rust + Ratatui Edition)

[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org/)
[![Ratatui](https://img.shields.io/badge/TUI-ratatui%200.29-cyan.svg)](https://ratatui.rs/)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![60 FPS ANSI](https://img.shields.io/badge/render-60%20FPS%20DEC--2026-brightgreen.svg)](#architecture)

A compiled Rust workspace of **53** flicker-free, **60 FPS** ANSI terminal animations powered by a **Ratatui Animation Studio TUI** (`anim-studio`, `xmas-anim`, `eng-anim`, `food-anim`, `cats-anim`, `matrixes-anim`, `gameplay-anim`, `bio-anim`, `algo-anim`)—combining living character art, selective shaded blocks (`░ ▒ ▓ █`), directional ASCII/Unicode contours, `2×4` Braille traces, and native Kitty pixel graphics over a **native transparent terminal background** (`Color::Reset`).

- **`anim-studio`** — Unified Ratatui studio across **all 53 animations** with adaptive bundle filter tabs
- **[`christmas-bundle`](christmas-bundle/README.md)** (`xmas-anim` / `christmas-bundle`) — 6 festive Christmas animations
- **[`engineering-bundle`](engineering-bundle/README.md)** (`eng-anim` / `engineering-bundle`) — 5 mechanical, electrical, aerospace, signal, and structural engineering simulations
- **[`food-bundle`](food-bundle/README.md)** (`food-anim` / `food-bundle`) — 6 culinary and kitchen animations
- **[`cats-bundle`](cats-bundle/README.md)** (`cats-anim` / `cats-bundle`) — 6 playful feline animations
- **[`matrixes-bundle`](matrixes-bundle/README.md)** (`matrixes-anim` / `matrixes-bundle`) — 6 digital rain, circuit trace, wave plasma, and radar animations
- **[`gameplay-bundle`](gameplay-bundle/README.md)** (`gameplay-anim` / `gameplay-bundle`) — 6 autonomous retro arcade & cellular simulation animations
- **[`biology-bundle`](biology-bundle/README.md)** (`bio-anim` / `biology-bundle`) — 12 molecular, genetic, physiological and ecological biology animations
- **[`algorithms-bundle`](algorithms-bundle/README.md)** (`algo-anim` / `algorithms-bundle`) — 6 live pathfinding, sorting, data structure, graph and neural network visualizations

---

## Quick Start

Build and run directly with Cargo:

```bash
# Unified Ratatui Animation Studio (all 53 animations, live preview + palette swatches)
cargo run --release --bin anim-studio

# Christmas Bundle — Ratatui Studio or direct launch
cargo run --release --bin xmas-anim
cargo run --release --bin xmas-anim -- tree --palette frost

# Engineering Bundle — Ratatui Studio or direct launch
cargo run --release --bin eng-anim
cargo run --release --bin eng-anim -- gears --palette brass

# Food Bundle — Ratatui Studio or direct launch
cargo run --release --bin food-anim
cargo run --release --bin food-anim -- ramen

# Cats Bundle — Ratatui Studio or direct launch
cargo run --release --bin cats-anim
cargo run --release --bin cats-anim -- napper

# Matrixes Bundle — Ratatui Studio or direct launch
cargo run --release --bin matrixes-anim
cargo run --release --bin matrixes-anim -- binary

# Gameplay Bundle — Ratatui Studio or direct launch
cargo run --release --bin gameplay-anim
cargo run --release --bin gameplay-anim -- dungeon

# Biology Bundle — Ratatui Studio or direct launch
cargo run --release --bin bio-anim
cargo run --release --bin bio-anim -- cardiac

# Algorithms Bundle — Ratatui Studio or direct launch
cargo run --release --bin algo-anim
cargo run --release --bin algo-anim -- sorting
```

### Install Locally via Cargo

```bash
cargo install --path .
cargo install --path christmas-bundle
cargo install --path engineering-bundle
cargo install --path food-bundle
cargo install --path cats-bundle
cargo install --path matrixes-bundle
cargo install --path gameplay-bundle
cargo install --path biology-bundle
cargo install --path algorithms-bundle

anim-studio     # unified 53-animation Ratatui Studio
xmas-anim       # Christmas Ratatui Studio
eng-anim        # Engineering Ratatui Studio
food-anim       # Food Ratatui Studio
cats-anim       # Cats Ratatui Studio
matrixes-anim   # Matrixes Ratatui Studio
gameplay-anim   # Gameplay Ratatui Studio
bio-anim        # Biology Ratatui Studio
algo-anim       # Algorithms Ratatui Studio
```

### Arch Linux (`makepkg` / AUR)

The studio and each bundle include a Cargo `PKGBUILD` (source: the GitHub `v$pkgver` tag archive, with a `check()` that runs the crate's tests; run `updpkgsums` once the tag is published):

```bash
makepkg -p PKGBUILD -si                     # anim-studio
makepkg -p christmas-bundle/PKGBUILD -si
makepkg -p engineering-bundle/PKGBUILD -si
makepkg -p food-bundle/PKGBUILD -si
makepkg -p cats-bundle/PKGBUILD -si
makepkg -p matrixes-bundle/PKGBUILD -si
makepkg -p gameplay-bundle/PKGBUILD -si
makepkg -p biology-bundle/PKGBUILD -si
makepkg -p algorithms-bundle/PKGBUILD -si
```

#### Publishing a release to the AUR

Each `PKGBUILD` sits beside its `.SRCINFO`, and each pair is one AUR package (`anim-studio`, `christmas-bundle`, ... `algorithms-bundle`). `check()` skips the wall-clock `resize_after*` frame-budget tests, which CI covers, so slow build machines don't fail the package.

1. Set `version` in the root `Cargo.toml` and `pkgver` (with `pkgrel=1`) in all nine `PKGBUILD`s to the same version, and date its `CHANGELOG.md` entry.
2. Tag and push: `git tag v<version> && git push origin v<version>`.
3. On Arch, in each package directory: `updpkgsums` (replaces `SKIP` with the tag archive's sha256), then `makepkg --printsrcinfo > .SRCINFO`, then `makepkg -sci` to build and test from the real archive.
4. Copy `PKGBUILD` and `.SRCINFO` into a clone of `ssh://aur@aur.archlinux.org/<pkgname>.git`, then commit and push.

`python3 scripts/verify_bundles.py` checks that every `.SRCINFO` agrees with its `PKGBUILD`'s name, version and release.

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

### Food Bundle (`food-bundle` / `food-anim`)

| Slug | Title | Description |
| :--- | :--- | :--- |
| `ramen` | Ramen Steam & Slurp | Noodle bowl with rising dissipating steam wisps and chopsticks lifting noodles |
| `skillet` | Sizzling Skillet | Cast-iron pan with outward popping grease sparks and heat shimmer |
| `pourover` | Coffee Pour-Over | Carafe steadily filling with dripping dark brew from a cone filter |
| `sushi` | Conveyor Belt Sushi | Horizontal ticker of nigiri, maki rolls, and tamago gliding across a track |
| `popcorn` | Popcorn Popper | Kernels popping upward in parabolic arcs into fluffy bursts |
| `pizza` | Pizza Oven Flicker | Brick oven on a log-store base with a smoking chimney and a pizza turning on its peel, beside a woodpile, a shelf of jars, a prep table and café string lights |

### Cats Bundle (`cats-bundle` / `cats-anim`)

| Slug | Title | Description |
| :--- | :--- | :--- |
| `napper` | Keyboard Napper | Curled-up cat sleeping on a stylized keyboard with breathing cycle and drifting `z`/`Z` |
| `laser` | Laser Pointer Chase | Bright red dot darting across the floor while a silhouette cat dashes and pounces |
| `loaf` | Tail-Swish Loaf | Front-facing cat loaf blinking periodically while its tail swishes side to side |
| `ambush` | Box Ambush | Cardboard box with glowing eyes, hooked paws, and sudden ambush pounces |
| `fishbowl` | Fishbowl Watch | Cat in profile tracking a tiny fish swimming figure-eight loops in a bubbling bowl |
| `yarn` | Yarn Ball Unravel | Cat batting a yarn ball across the screen, leaving trailing wiggly thread |

### Matrixes Bundle (`matrixes-bundle` / `matrixes-anim`)

| Slug | Title | Description |
| :--- | :--- | :--- |
| `binary` | Binary Cascade | Falling `0`/`1` columns with bright leading heads and parallax speeds |
| `hexdump` | Hexadecimal Memory Dump | Scrolling hex address columns locking onto and repairing corrupted blocks |
| `dotrain` | Braille Rain | High-resolution Unicode Braille (`U+2800`–`U+28FF`) digital waterfalls and bottom ripples |
| `traces` | Circuit Board Trace | Orthogonal glowing pulses expanding from a central CPU node to light terminal nodes |
| `plasma` | ASCII Plasma & Wave Interference | Full-screen multi-sine interference grid with shifting density ramps |
| `radar` | Telemetry Radar Sweep | Rotating coordinate radar beam revealing decaying target blips |

### Gameplay Bundle (`gameplay-bundle` / `gameplay-anim`)

| Slug | Title | Description |
| :--- | :--- | :--- |
| `dungeon` | Zero-Player Dungeon Crawler | Autonomous `@` adventurer exploring a procedural maze, battling enemies, and collecting `*` |
| `warp` | Starfield Warp & Dogfight | Streaming first-person stars with banking fighter ships firing dashed laser bolts |
| `polygon` | Bouncing Wireframe Polygon | Rotating 3D wireframe polyhedron bouncing off terminal walls and shifting colors |
| `sand` | Gravity Sand & Falling Powder | Cellular automata with pouring sand, water, and fire interacting around obstacles |
| `life` | Cellular Life Automaton | Conway's Game of Life with age-graded color gradients and clean re-seeding |
| `defense` | Tower Defense Micro-Loop | Walled road from a spawn portal to a fortress, with waves of scouts, grunts and brutes shot down by rotating blaster (`◉`) and laser (`◈`) turrets |

### Biology Bundle (`biology-bundle` / `bio-anim`)

| Slug | Title | Description |
| :--- | :--- | :--- |
| `ribosome` | Transcription & Translation | DNA helix unzipped by RNA polymerase into an mRNA ticker; a ribosome steps codon by codon as tRNAs dock and the protein coils up |
| `axon` | Saltatory Conduction | Action potentials leap node to node down a myelinated axon (`┥═══┝`) with Na⁺/K⁺ flux, a refractory tail, vesicle release and a live mV trace |
| `atp` | ATP Synthase Turbine | Electron-transport complexes pump `+` protons across a bilayer; they trickle back through the spinning Fo rotor and the F1 head flashes `ADP + Pᵢ → ATP` |
| `meiosis` | Meiosis & Crossing-Over | Homologs pair, swap segments at `╳` chiasmata and are hauled through two divisions into four recombinant haploid cells |
| `drift` | Wright-Fisher Allele Drift | Stacked Muller streams contrast drift and selection across population sizes as alleles wander, fix, vanish or sweep |
| `cladogram` | Phylogenetic Cladogram Growth | A tree of life grows across a Mya axis with mutation ticks, extinctions (`✕`) and convergent traits pulsing in matching accents |
| `peristalsis` | Peristaltic Wave | Phase-lagged ring contractions push boluses down an esophagus above a metachronal carpet of cilia sweeping mucus to the pharynx |
| `capillary` | Capillary Gas Exchange | Red cells fade scarlet → violet through a capillary as `O₂` diffuses into tissue mitochondria and `CO₂` returns, with a pO₂/pCO₂ gauge |
| `cardiac` | Cardiac Conduction Loop | SA → AV → His → Purkinje firing on a Braille heart, with a ladder diagram, a P-QRS-T ECG and occasional PVCs |
| `lotka` | Lotka-Volterra Phase Spirals | Hare/lynx time series beside a phase-space orbit over a flow field, shifting between closed cycles and damped spirals |
| `epidemic` | Epidemic SIR Contagion | `·` susceptible, `!` infected and `+` recovered agents roam walled towns; outbreaks stall at a vaccinated herd-immunity town, charted live |
| `mycelium` | Mycelial Anastomosis | Hyphae explore a nutrient bed, fuse into loops, thicken toward rich ground and fruit mushrooms while starved branches fade |

### Algorithms Bundle (`algorithms-bundle` / `algo-anim`)

| Slug | Title | Description |
| :--- | :--- | :--- |
| `pathfind` | Pathfinding Search Race | A*, Dijkstra, BFS and greedy best-first flood mazes and weighted terrain, racing side by side on wide terminals |
| `sorting` | Sorting Algorithm Parade | Bubble, insertion, selection, quick, merge, heap, shell and radix sort with compare markers, swap arcs and live counters |
| `structures` | Data Structures in Motion | AVL rotations, hash-table chaining and rehash, stack & queue, linked-list splices and heap sifts with gliding nodes |
| `graphs` | Graph Algorithms | BFS, Dijkstra, Kruskal, DFS and Prim on a settling weighted graph with a live queue/heap/edge-list panel |
| `neuralnet` | Neural Network Forward Pass | A trained MLP reads noisy 5×7 digits: pulses propagate layer by layer to a softmax bar chart, then gradients flow back |
| `training` | Model Training | A tiny net trains live on moons, circles, XOR and spirals as its decision field sharpens and the loss curve falls |

---

## CLI & Ratatui Animation Studio Controls

All nine binaries (`anim-studio`, `xmas-anim`, `eng-anim`, `food-anim`, `cats-anim`, `matrixes-anim`, `gameplay-anim`, `bio-anim`, `algo-anim`) share a unified `clap` CLI:

```bash
anim-studio --list                          # list all 53 slugs, modalities, and palettes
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
| `Tab` | Switch bundle tab (`All`, `Christmas`, `Engineering`, `Food`, `Cats`, `Matrixes`, `Gameplay` in `anim-studio`) |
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

Run the Rust tests in debug (integer overflow checks on) and release, then the full PTY hygiene, signal-restore and Kitty graphics verification suite:

```bash
cargo test --workspace            # debug: overflow checks, 1x1..60x30 + 500x150 size sweep, t up to 1e7 s
cargo test --workspace --release  # release: also asserts the 8 ms resize-after-run frame budget
python3 scripts/verify_bundles.py # add --skip-cargo if the release build/tests already ran
```

Bundle and animation lists come from one registry, `anim_studio::all_animations()` / `all_bundles()` in [`src/lib.rs`](src/lib.rs); tests and `verify_bundles.py` (which parses `--list`) derive their counts from it.

---

## Community & License

- [Contributing Guide](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md)
- [Code of Conduct](CODE_OF_CONDUCT.md)
- [Security Policy](SECURITY.md)
- [MIT License](LICENSE)
