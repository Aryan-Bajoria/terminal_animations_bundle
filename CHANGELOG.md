# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **README media**: an animated hero montage, a recorded studio session and a gallery GIF per bundle in `assets/demo/`, plus a rewritten first screen (one-line install, gallery, bundle table). `examples/record.rs` records the real studio headless on a fixed 60 Hz clock and `scripts/make_demos.py` rasterizes the cells (Braille, block and box-drawing glyphs drawn as exact shapes) and encodes the GIFs with ffmpeg.
- `.gitattributes` keeps `assets/` out of tag archives, so AUR builds don't download the GIFs.

### Fixed
- **Flaky frame-budget tests**: the `resize_after*` tests now measure the test thread's CPU time (`anim_core::CpuTimer`) instead of wall-clock time, so a busy CI runner pausing the thread no longer counts as a slow frame. The 8 ms limit on every frame is unchanged.
- `defense` computes its wall cells once per layout instead of on every lookup, which makes the first frame after a resize about twice as fast. Its output is unchanged.

## [0.2.0] - 2026-12-21

### Added
- **Two New Bundle Crates (18 New Animations, 53 Total)**:
  - `biology-bundle` (`bio-anim`): `ribosome`, `axon`, `atp`, `meiosis`, `drift`, `cladogram`, `peristalsis`, `capillary`, `cardiac`, `lotka`, `epidemic`, `mycelium`
  - `algorithms-bundle` (`algo-anim`): `pathfind`, `sorting`, `structures`, `graphs`, `neuralnet`, `training`
  - The studio tab strip now holds 9 tabs; the studio render test checks every tab label at 170 columns and accepts either the full `Name (n)` or the compact `Name n` form.
- **Four New Bundle Crates (24 New Animations, 35 Total)**:
  - `food-bundle` (`food-anim`): `ramen`, `skillet`, `pourover`, `sushi`, `popcorn`, `pizza`
  - `cats-bundle` (`cats-anim`): `napper`, `laser`, `loaf`, `ambush`, `fishbowl`, `yarn`
  - `matrixes-bundle` (`matrixes-anim`): `binary`, `hexdump`, `dotrain`, `traces`, `plasma`, `radar`
  - `gameplay-bundle` (`gameplay-anim`): `dungeon`, `warp`, `polygon`, `sand`, `life`, `defense`

### Changed
- **Complete Rust + Ratatui Rewrite**: Rewrote the shared engine (`crates/anim-core`), `christmas-bundle` (`xmas-anim`), `engineering-bundle` (`eng-anim`), and added unified `anim-studio` launcher in Rust using `ratatui` + `crossterm` with DEC Mode 2026 synchronized atomic flushes via `SyncFrameWriter`.
- **Upgraded Ratatui Animation Studio TUI**: Added real-time 60 FPS split-pane preview, OKLab palette swatch pills, bundle filter tabs (`All` / `Christmas` / `Engineering`), live `/` search filter, playback speed (`0.25×..2.50×`) & pause controls, fullscreen HUD toggle, and centered help modal.
- **1:1 Port of All 11 Animations**: Preserved all 6 Christmas animations (`tree`, `bauble`, `bokeh`, `icicles`, `wreath`, `advent`) and all 5 Engineering animations (`gears`, `circuit`, `airflow`, `scope`, `truss`), including `airflow`'s 3D software rasterizer, OBJ/STL loader, and native Kitty pixel graphics protocol.
- **Pizza oven scene**: `pizza` now stands on the floor at the bottom of the screen. The oven sits on a masonry base with an arched log store, and has a chimney trailing smoke and sparks. Around it are café string lights, hanging chili strings, a shelf of jars, a woodpile and a stump with an axe, and a prep table with dough, tomatoes, basil, olive oil and a flour sack.
- **Tower defense redesign**: `defense` now has an auto-tiled walled road (3 cells wide on larger terminals) through `♣` forest, a pulsing spawn portal and a battlemented fortress whose core reflects base health. Blaster (`◉`) and laser (`◈`) turrets sit in 3×3 housings whose barrels track targets. Scouts, grunts and brutes point the way they march. The animation adds spark bursts, `+score` pop-ups, a wave-incoming banner and a legend, and motion is interpolated between sim steps. Waves are larger and tougher (`CREEP_MAX_HP` is now 12).
- **Wind tunnel character-art mode**: `airflow` gains `--render glyph`, now the default outside Kitty/Ghostty and in the studio preview. Bodies are pressure-coloured cells whose outlines use the closest block-element shape; streamlines are `─ ╲ │ ╱` line glyphs (`~` in the wake) with arrow-headed comets that move with the local flow speed. The half-block mode also draws fewer, depth-faded streamlines. `airflow` now passes the same no-`▀` surface checks as every other animation.
- **Single animation registry (L17)**: new `anim_studio` library (`src/lib.rs`) exposes `all_bundles()` / `all_animations()`; `anim-studio`, the integration tests, and `scripts/verify_bundles.py` (which now parses `--list` and discovers bundles from the workspace manifest) no longer hard-code bundle or animation counts.
- **Leaner bundle crates (L18)**: dropped the unused `crossterm` dependency from the christmas, food, cats, matrixes and gameplay bundles; the alias binaries (`christmas-bundle`, ...) now `include!` the primary `src/main.rs` instead of duplicating it, and PKGBUILDs install the alias as a symlink.
- **Packaging (L21)**: PKGBUILDs download the GitHub `v$pkgver` tag archive and run `cargo test` in `check()` (skipping the wall-clock frame-budget tests, which depend on build-machine speed); new root `PKGBUILD` for `anim-studio`; every package depends on `gcc-libs` and `glibc` and ships a `.SRCINFO`; bundle `LICENSE` files now name the project's copyright holder.
- **CI (M7, L21)**: separate lint job; tests run in debug (overflow checks) and release on `ubuntu-latest` and `macos-latest`; `verify_bundles.py --skip-cargo` avoids rebuilding/retesting; PTY runs without `--duration` are stopped by SIGINT and SIGTERM to exercise the restore path.
- **Robustness tests (M7)**: `tests/size_sweep.rs` renders every registered animation at every size 1x1..60x30, at 500x150, and at t = 0 / 3600 / 1e7 s, and sweeps the studio (picker, fullscreen, help modal) across small sizes; `tests/frame_budget.rs` asserts frames after a resize following a long run stay under 8 ms in release.
- **Adaptive Ratatui Studio Tab Bar**: `crates/anim-core/src/tui.rs` (`draw_header`) gracefully switches from `"Label (n)"` to compact `"Label n"` and a sliding `‹` / `›` tab window around the active tab on narrow terminals so tab labels are never clipped mid-word and the search bar retains at least 16 columns.

## [0.1.0] - 2026-12-14

### Added
- Initial Python 3.10+ release with 6 Christmas animations and 5 Engineering animations.
