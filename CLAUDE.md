# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

A Cargo workspace of 60 FPS ANSI terminal animations (Rust + ratatui 0.29 + crossterm). Each themed bundle crate ships its own CLI/studio binary; the root crate `anim-studio` aggregates every bundle into one TUI.

Note: `CONTRIBUTING.md` and `.github/PULL_REQUEST_TEMPLATE.md` still describe the old Python 0.1.0 implementation (`create_renderer`, `PYTHONPATH=...`). They are stale. Its visual rules still apply, translated to Rust (see "Rendering rules" below). `christmas-bundle-realistic/`, `.agents/` and `ANIMATION_SUGGESTIONS.md` are gitignored, local-only, and are not workspace members.

## Commands

```bash
cargo run --release --bin anim-studio                 # unified studio (all bundles)
cargo run --release --bin food-anim -- ramen          # one animation directly
cargo run --release --bin eng-anim -- gears --palette brass
cargo run --release --bin anim-studio -- --list       # slugs, modalities, palettes

cargo fmt --all -- --check                            # CI lint
cargo clippy --workspace --all-targets -- -D warnings # CI lint (warnings are errors)

cargo test --workspace            # debug: integer overflow checks active
cargo test --workspace --release  # release: also enforces the 8 ms frame budget
python3 scripts/verify_bundles.py # PTY hygiene, signal restore, Kitty, PKGBUILD, --list checks (needs Python 3.11+ for tomllib)
python3 scripts/verify_bundles.py --skip-cargo   # if release build + tests already ran
```

Targeted tests:

```bash
cargo test -p food-bundle                              # one bundle's inline tests
cargo test -p food-bundle surface_audit                # one test by name filter
cargo test --test size_sweep                           # one root integration test file
cargo test --release --test frame_budget               # frame budget only asserts in release
```

CI (`.github/workflows/ci.yml`) runs fmt + clippy, then debug and release tests on Ubuntu and macOS, then `verify_bundles.py --skip-cargo`.

## Architecture

**`crates/anim-core`** is the shared engine. Everything else depends on it.
- `animation.rs`: the `Animation` trait (`render(&mut self, surf, t, dt)`, optional `on_key`) and `AnimationMeta`, the static descriptor every animation exports (slug, title, palettes, `palette_swatches`, `build` fn pointer). `AirflowOpts` carries the extra CLI flags (`--model`, `--render`, `--up`) that only the `airflow` animation uses, but every `build` fn takes it.
- `surface.rs`: `Surface`, the cell buffer animations draw into (`AnimCell` = glyph, fg/bg `Option<Rgb>`, attrs), and `SurfaceWidget`, which blits it into a ratatui buffer. It also carries out-of-band Kitty graphics bytes and their cleanup sequence.
- `terminal.rs`: the fullscreen run loop, signal handlers (`libc::sigaction`), suspend/resume, terminal restore on drop/panic, and `SyncFrameWriter`, which wraps each frame in DEC mode 2026 and flushes it with a single write.
- `tui.rs`: the ratatui studio (`StudioState`, tabs, search filter, preview, help modal) and `run_cli`, the clap entry point every binary calls.
- `color.rs` / `math.rs`: OKLab gradient LUTs, color-mode detection (truecolor / 256 / 16 / `NO_COLOR`), Bayer dither, noise, Braille helpers, `tick()`.

**Bundle crates** (`*-bundle/`) all have the same shape:
- `src/animations/<slug-ish>.rs` exports `pub const META: AnimationMeta` and `pub fn build(palette, &AirflowOpts) -> Result<Box<dyn Animation>, AnimError>`. Palettes are matched by name in the file, and the first palette is the default.
- `src/animations/mod.rs` has `pub fn animations() -> Vec<AnimationMeta>` listing each `META` in display order, plus inline `#[cfg(test)]` audits (metadata, surface audit, size/time sweep, resize budget).
- Simulation helpers (`SeededRng`, `sim_target`, `run_budgeted`, `resync_seed`) live in `gameplay-bundle`'s `animations/mod.rs` and in `animations/util.rs` of `biology-bundle` and `algorithms-bundle`. Stepped sims must cap catch-up: `tests/frame_budget.rs` jumps straight from t ≈ 0.5 to t = 600.
- `src/main.rs` calls `anim_core::run_cli(title, &animations())`. `src/bin/<bundle>.rs` is an alias binary that just `include!("../main.rs")`.
- `engineering-bundle`'s `airflow` (`wind_tunnel/`) is the outlier: a 3D software rasterizer with an OBJ/STL loader, Kitty pixel graphics (`flate2` + `base64`), and halfblock/braille fallbacks. Tests force the character path with `surf.is_preview = true`.

**Single registry.** `src/lib.rs` (`anim_studio::all_bundles()` / `all_animations()`) is the only list of bundles. The root integration tests (`tests/surface_audit.rs`, `size_sweep.rs`, `frame_budget.rs`) iterate it. `verify_bundles.py` finds bundle crates from the workspace `members` that end in `-bundle` and gets slugs by parsing `<bin> --list`. Don't hard-code animation counts anywhere.

### Adding an animation or bundle

- New animation: add the module, `pub mod` it, and append its `META` in that bundle's `animations()`. Registry-driven tests pick it up automatically. Update the bundle README, the root README catalog and counts, and CHANGELOG.
- New bundle: create the crate with the same layout (primary `[[bin]]` first, since the verify script uses it), add it to the workspace `members` and `[workspace.dependencies]`, add it as a root dependency, and add a `Bundle` entry in `src/lib.rs`. Each bundle also has a `PKGBUILD` and `LICENSE`.

## Rendering rules (enforced by tests)

The surface audits and sweeps fail when an animation breaks these rules:
- **No `▀` (U+2580) half-blocks.** Use character art, shaded blocks `░▒▓█`, box drawing, or 2×4 Braille. Only `airflow` in halfblock mode is exempt.
- **Transparent background.** At least 95% of cells must keep `bg: None`. Clear with `surf.clear_back(None)`.
- **Multi-tier intensity.** Use at least two of `ATTR_BOLD` / `ATTR_NORMAL` / `ATTR_DIM` (highlights / bodies / shadows and wakes).
- **Visible motion** between frames at t = 0, 0.5, 1.5 and 3.0.
- **No panics at any size or time.** Tests cover every size from 1×1 to 60×30, plus 500×150, at t = 0, 3600, 1e7, 1e12 and negative t, in debug builds with overflow checks on. For integer time math use `anim_core::tick(t, rate)`, which wraps at `TICK_PERIOD`, and combine the results with `wrapping_*` ops. Don't cast `t * rate` to an integer yourself.
- **Frame budget.** In release, each of the 10 frames after a resize from 80×24 (run to t = 600) to 200×60 must take under 8 ms. Cache per-size layouts and rebuild them only on resize.
- **Aspect ratio.** Terminal cells are about 1:2, so scale horizontal deltas by about 0.5 for circular or orbital shapes.
- **Output support.** Animations must also look right under `NO_COLOR=1` and in 256-color and 16-color modes. `SurfaceWidget` downsamples colors, so draw in `Rgb`.
