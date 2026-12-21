<div align="center">

# Terminal Animations Bundle

**53 real-time animations for your terminal, from beating hearts and protein synthesis to sorting algorithms, wind tunnels and tower defense, rendered at 60 FPS in Rust.**

<img src="assets/demo/hero.gif" alt="A montage of the animations: a bubble sort, the heart's conduction system with an ECG, a tower defense game, allele frequencies drifting in Muller plots, airflow over a wing, a Christmas tree, a fungal network and a neural net training" width="866">

[![CI](https://github.com/Aryan-Bajoria/terminal_animations_bundle/actions/workflows/ci.yml/badge.svg)](https://github.com/Aryan-Bajoria/terminal_animations_bundle/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org/)
[![Ratatui](https://img.shields.io/badge/TUI-ratatui%200.29-cyan.svg)](https://ratatui.rs/)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)

[Install](#install) · [Gallery](#gallery) · [The studio](#the-studio) · [All 53 animations](#animation-catalog) · [Controls](#controls)

</div>

## Install

With a [Rust toolchain](https://rustup.rs):

```bash
cargo install --git https://github.com/Aryan-Bajoria/terminal_animations_bundle anim-studio
```

Then:

```bash
anim-studio                          # browse all 53 animations with a live preview
anim-studio cardiac                  # play one fullscreen
anim-studio --shuffle --interval 20  # screensaver mode: a new animation every 20 s
```

Each bundle also ships as its own binary (`bio-anim`, `algo-anim`, ...); see [Bundles](#bundles) and [more ways to install](#more-ways-to-install).

## Gallery

<table>
<tr>
<td width="50%"><img src="assets/demo/biology.gif" alt="Biology bundle: transcription and translation, ATP synthase, Wright-Fisher allele drift"><br><b>Biology</b> · 12 animations · <code>bio-anim</code><br><sub>ribosomes, action potentials, ATP synthase, meiosis, genetic drift, phylogenies, peristalsis, gas exchange, the heart, predator-prey cycles, epidemics, mycelium</sub></td>
<td width="50%"><img src="assets/demo/algorithms.gif" alt="Algorithms bundle: graph algorithms, a pathfinding race, a neural network forward and backward pass"><br><b>Algorithms</b> · 6 animations · <code>algo-anim</code><br><sub>A* vs Dijkstra vs BFS, eight sorting algorithms, AVL trees and hash tables, BFS/DFS/Kruskal/Prim, a neural net forward pass, live model training</sub></td>
</tr>
<tr>
<td><img src="assets/demo/engineering.gif" alt="Engineering bundle: a CPU pipeline circuit board, a bridge truss under load, an oscilloscope"><br><b>Engineering</b> · 5 animations · <code>eng-anim</code><br><sub>meshing gear trains, a CPU pipeline on a PCB, a 3D wind tunnel, an XY oscilloscope, a bridge truss under a moving load</sub></td>
<td><img src="assets/demo/gameplay.gif" alt="Gameplay bundle: a dungeon crawler, falling sand, tower defense"><br><b>Gameplay</b> · 6 animations · <code>gameplay-anim</code><br><sub>a self-playing dungeon crawler, a starfield dogfight, a bouncing wireframe polygon, falling sand, Game of Life, tower defense</sub></td>
</tr>
<tr>
<td><img src="assets/demo/food.gif" alt="Food bundle: a wood-fired pizza oven, a pour-over coffee, a sushi conveyor"><br><b>Food</b> · 6 animations · <code>food-anim</code><br><sub>ramen, a sizzling skillet, pour-over coffee, a sushi conveyor, popcorn, a wood-fired pizza oven</sub></td>
<td><img src="assets/demo/matrixes.gif" alt="Matrixes bundle: a radar sweep, circuit traces, a scrolling hex dump"><br><b>Matrixes</b> · 6 animations · <code>matrixes-anim</code><br><sub>binary rain, a hex dump, Braille rain, routed circuit traces, wave plasma, a radar sweep</sub></td>
</tr>
<tr>
<td><img src="assets/demo/cats.gif" alt="Cats bundle: a cat watching a fishbowl, a cat napping on a keyboard, a cat chasing yarn"><br><b>Cats</b> · 6 animations · <code>cats-anim</code><br><sub>a keyboard napper, a laser-pointer chase, a tail-swishing loaf, a box ambush, fishbowl watching, a yarn ball</sub></td>
<td><img src="assets/demo/christmas.gif" alt="Christmas bundle: an advent calendar, a holly wreath, swinging glass baubles"><br><b>Christmas</b> · 6 animations · <code>xmas-anim</code><br><sub>a lit tree, glass baubles, a bokeh curtain, icicle lights, a holly wreath, an advent calendar</sub></td>
</tr>
</table>

## The studio

<img src="assets/demo/studio.gif" alt="The studio: browsing the animation list with a live preview, changing palettes, switching bundle tabs, searching for sort and opening it fullscreen" width="100%">

`anim-studio` (and each bundle binary, run without arguments) opens a picker with a live 60 FPS preview: arrow keys to browse, `←`/`→` to try each animation's three palettes, `Tab` to filter by bundle, `/` to search, `Enter` for fullscreen. See [Controls](#controls) for every key.

**What's under the hood**

- **The science and algorithms are real.** Pathfinding, sorting, graph and tree operations run step by step; the training animation does actual gradient descent; drift, epidemics and predator-prey cycles are Wright-Fisher, SIR and Lotka-Volterra models.
- **Flicker-free at 60 FPS.** Each frame is one synchronized write (DEC mode 2026), and every animation is tested to stay under 8 ms a frame.
- **Your terminal, your background.** Animations draw foreground glyphs over your theme's own background, adapt to any window size, and degrade cleanly to 256 colors, 16 colors and `NO_COLOR`.
- **Small native binaries.** One Rust binary per bundle, with nothing else to install; in Kitty and Ghostty the wind tunnel also renders real pixels.

## Bundles

| Bundle | Binary | Animations |
| :--- | :--- | :--- |
| All of them | `anim-studio` | 53, with a bundle tab for each set below |
| [Biology](biology-bundle/README.md) | `bio-anim` | `ribosome` `axon` `atp` `meiosis` `drift` `cladogram` `peristalsis` `capillary` `cardiac` `lotka` `epidemic` `mycelium` |
| [Algorithms](algorithms-bundle/README.md) | `algo-anim` | `pathfind` `sorting` `structures` `graphs` `neuralnet` `training` |
| [Engineering](engineering-bundle/README.md) | `eng-anim` | `gears` `circuit` `airflow` `scope` `truss` |
| [Gameplay](gameplay-bundle/README.md) | `gameplay-anim` | `dungeon` `warp` `polygon` `sand` `life` `defense` |
| [Food](food-bundle/README.md) | `food-anim` | `ramen` `skillet` `pourover` `sushi` `popcorn` `pizza` |
| [Matrixes](matrixes-bundle/README.md) | `matrixes-anim` | `binary` `hexdump` `dotrain` `traces` `plasma` `radar` |
| [Cats](cats-bundle/README.md) | `cats-anim` | `napper` `laser` `loaf` `ambush` `fishbowl` `yarn` |
| [Christmas](christmas-bundle/README.md) | `xmas-anim` | `tree` `bauble` `bokeh` `icicles` `wreath` `advent` |

## More ways to install

### Just one bundle

```bash
cargo install --git https://github.com/Aryan-Bajoria/terminal_animations_bundle biology-bundle   # bio-anim
cargo install --git https://github.com/Aryan-Bajoria/terminal_animations_bundle algorithms-bundle # algo-anim
```

Swap in any crate from the [Bundles](#bundles) table (`christmas-bundle`, `engineering-bundle`, `food-bundle`, `cats-bundle`, `matrixes-bundle`, `gameplay-bundle`).

### From a clone

```bash
git clone https://github.com/Aryan-Bajoria/terminal_animations_bundle
cd terminal_animations_bundle
cargo run --release                          # the studio, without installing
cargo run --release --bin bio-anim -- drift  # one animation from one bundle
cargo install --path .                       # install anim-studio
cargo install --path algorithms-bundle       # install one bundle
```

### Arch Linux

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

### Regenerating the README media

The GIFs above are recorded from the real studio, not a screen capture: [`examples/record.rs`](examples/record.rs) drives it headless at a fixed 60 Hz clock and [`scripts/make_demos.py`](scripts/make_demos.py) draws the cells the way a terminal does and encodes them with ffmpeg (needs Pillow, numpy, fontTools and ffmpeg):

```bash
python3 scripts/make_demos.py            # all of them, into assets/demo/
python3 scripts/make_demos.py hero       # just one
python3 scripts/make_demos.py --sheet    # a still of every animation, for picking scenes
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

## Controls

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
| `Tab` | Switch bundle tab (`All`, then one per bundle in `anim-studio`) |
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
