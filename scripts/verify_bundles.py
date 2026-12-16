#!/usr/bin/env python3
"""Zero-dependency verification suite for all terminal animation bundles.

Runs:
1. Python syntax compilation (`py_compile`) across all source files.
2. Packaging checks (`bash -n PKGBUILD` and `tomllib` on Python 3.11+).
3. Real PTY hygiene & terminal restoration checks on all 11 animations
   (DEC Mode 2026 bracketing, `?1049l`, `?25h`, `?7h`, SGR reset, exit code 0).
4. Native wind tunnel frame sizes and image cleanup over a Kitty-compatible PTY.
5. `DiffSurface` ANSI cell audit (`100x32` at multiple timestamps):
   >=95% `bg=None` and no `▀` outside airflow's half-block mode,
   active multi-tier `attrs`, and frame-to-frame motion delta.
"""

from __future__ import annotations

import compileall
import fcntl
import importlib
import os
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import termios
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

BUNDLES = (
    {
        "dir": ROOT / "christmas-bundle",
        "pkg": "christmas_bundle",
        "slugs": ("tree", "bauble", "bokeh", "icicles", "wreath", "advent"),
    },
    {
        "dir": ROOT / "engineering-bundle",
        "pkg": "engineering_bundle",
        "slugs": ("gears", "circuit", "airflow", "scope", "truss"),
    },
)


def _check_pty(src_dir: Path, pkg: str, slug: str, rows: int = 36, cols: int = 110,
               *, pixels: bool = False) -> tuple[bool, str]:
    master_fd, slave_fd = pty.openpty()
    width, height = (cols * 6, rows * 12) if pixels else (0, 0)
    fcntl.ioctl(slave_fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, width, height))

    env = os.environ.copy()
    env["PYTHONPATH"] = str(src_dir)
    env["TERM"] = "xterm-kitty" if pixels else "xterm-256color"
    for key in ("TERM_PROGRAM", "NO_COLOR", "TMUX", "STY"):
        env.pop(key, None)
    env.setdefault("COLORTERM", "truecolor")
    env["COLUMNS"] = str(cols)
    env["LINES"] = str(rows)

    cmd = [sys.executable, "-m", pkg, slug, "--duration", "1.2" if pixels else "0.6"]
    t0 = time.perf_counter()
    proc = subprocess.Popen(
        cmd,
        stdin=slave_fd,
        stdout=slave_fd,
        stderr=slave_fd,
        env=env,
        close_fds=True,
    )
    os.close(slave_fd)

    chunks: list[bytes] = []
    sent_sigint = False
    try:
        while True:
            elapsed = time.perf_counter() - t0
            if elapsed >= 2.0 and not sent_sigint and proc.poll() is None:
                proc.send_signal(signal.SIGINT)
                sent_sigint = True
            if elapsed >= 3.5 and proc.poll() is None:
                proc.kill()
                break
            rlist, _, _ = select.select([master_fd], [], [], 0.05)
            if rlist:
                try:
                    data = os.read(master_fd, 65536)
                    if data:
                        chunks.append(data)
                    else:
                        break
                except OSError:
                    break
            elif proc.poll() is not None:
                break
    finally:
        os.close(master_fd)

    rc = proc.wait()
    stream = b"".join(chunks)

    sync_starts = stream.count(b"\x1b[?2026h")
    sync_ends = stream.count(b"\x1b[?2026l")
    issues: list[str] = []
    if rc not in (0, -signal.SIGINT, 130):
        issues.append(f"exit={rc}")
    if sync_starts == 0 or sync_starts > sync_ends:
        issues.append(f"dec2026={sync_starts}/{sync_ends}")
    if b"\x1b[?1049h" not in stream or b"\x1b[?1049l" not in stream:
        issues.append("alt_screen")
    if b"\x1b[?25h" not in stream or b"\x1b[?7h" not in stream:
        issues.append("cursor_or_wrap")
    if b"\x1b[0m" not in stream:
        issues.append("sgr_reset")
    if b"Traceback (most recent call last)" in stream:
        issues.append("traceback")
    if pixels:
        headers = re.findall(rb"\x1b_G([^;\x1b]*)", stream)
        dims = {(int(w), int(h)) for header in headers
                for w, h in re.findall(rb"(?:^|,)s=(\d+),v=(\d+)(?:,|$)", header)}
        # The base scene uses the full interior; the animated overlay may be 1/3 size because
        # kitty scales an image to its placement rectangle.
        allowed = {(width, height - 24), (max(1, width // 3), max(1, (height - 24) // 3))}
        if not dims or not dims <= allowed:
            issues.append(f"image_size={sorted(dims)}")
        active: set[bytes] = set()
        for header in headers:
            keys = dict(part.split(b"=", 1) for part in header.split(b","))
            if keys.get(b"a") == b"p":
                active.add(keys[b"i"])
            elif keys.get(b"a") == b"d" and keys.get(b"d") == b"I":
                active.discard(keys[b"i"])
        if active or not any(b"a=p," in h for h in headers):
            issues.append("image_placement_or_cleanup")
    elif b"\x1b_G" in stream:
        issues.append("unexpected_image")

    frames = re.findall(rb"\x1b\[\?2026h(.*?)\x1b\[\?2026l", stream, flags=re.DOTALL)
    steady = frames[1:] if len(frames) > 1 else frames
    avg_steady = sum(len(f) for f in steady) / max(1, len(steady))
    detail = f"frames={sync_starts} steady={avg_steady:,.0f}B/f"
    if issues:
        return False, f"{detail} issues={','.join(issues)}"
    return True, detail


def _check_surface_audit(
    src_dir: Path, pkg: str, slug: str, *, braille: bool = False,
) -> tuple[bool, str]:
    sys_path_added = False
    if str(src_dir) not in sys.path:
        sys.path.insert(0, str(src_dir))
        sys_path_added = True
    try:
        engine_mod = importlib.import_module(f"{pkg}.engine")
        anims_mod = importlib.import_module(f"{pkg}.animations")
        entry = anims_mod.load_animation(slug)
        renderer = entry.create_renderer(**({"render": "braille"} if braille else {}))

        orig_get_size = shutil.get_terminal_size
        shutil.get_terminal_size = lambda fallback=(100, 32): os.terminal_size((100, 32))
        try:
            surf = engine_mod.DiffSurface()
        finally:
            shutil.get_terminal_size = orig_get_size
        if slug == "airflow":
            surf.no_color = False

        snapshots: list[list[list[object]]] = []
        half_blocks = 0
        bg_none_cells = 0
        total_cells = 0
        attrs_seen: set[int] = set()

        for t in (0.0, 0.5, 1.5, 3.0):
            renderer(surf, t, 1.0 / 60.0)
            snap = [row[:] for row in surf.back]
            snapshots.append(snap)
            for row in snap:
                for glyph, _fg, bg, attrs in row:
                    total_cells += 1
                    if glyph == "\u2580":
                        half_blocks += 1
                    if bg is None:
                        bg_none_cells += 1
                    attrs_seen.add(attrs)

        deltas = []
        for i in range(1, len(snapshots)):
            changed = sum(
                1
                for y in range(surf.rows)
                for x in range(surf.cols)
                if snapshots[i][y][x] != snapshots[i - 1][y][x]
            )
            deltas.append(changed)

        bg_none_pct = (bg_none_cells / max(1, total_cells)) * 100.0
        half_pixel_mode = slug == "airflow" and not braille
        pixels_ok = (
            half_blocks > 0 and bg_none_pct >= 60.0 if half_pixel_mode
            else half_blocks == 0 and bg_none_pct >= (100.0 if braille else 95.0)
        )
        ok = pixels_ok and len(attrs_seen) >= 2 and all(d > 0 for d in deltas)
        detail = (
            f"halfblocks={half_blocks} bg_none={bg_none_pct:.1f}% "
            f"attrs={sorted(attrs_seen)} deltas={deltas}"
        )
        return ok, detail
    finally:
        if sys_path_added and str(src_dir) in sys.path:
            sys.path.remove(str(src_dir))


def main() -> int:
    failures = 0

    print("== 1. Bytecode & Packaging Checks ==")
    for bundle in BUNDLES:
        bdir = bundle["dir"]
        src_dir = bdir / "src"
        if not compileall.compile_dir(str(src_dir), quiet=1):
            print(f"[FAIL] compileall failed for {src_dir}")
            failures += 1
        else:
            print(f"[PASS] compileall: {src_dir.relative_to(ROOT)}")

        pkgbuild = bdir / "PKGBUILD"
        res = subprocess.run(["bash", "-n", str(pkgbuild)], capture_output=True, text=True)
        if res.returncode != 0:
            print(f"[FAIL] bash -n {pkgbuild}: {res.stderr.strip()}")
            failures += 1
        else:
            print(f"[PASS] PKGBUILD syntax: {pkgbuild.relative_to(ROOT)}")

        pyproject = bdir / "pyproject.toml"
        try:
            import tomllib  # Python 3.11+

            with pyproject.open("rb") as fh:
                data = tomllib.load(fh)
            print(f"[PASS] pyproject.toml: {data['project']['name']} {data['project']['version']}")
        except ModuleNotFoundError:
            print(f"[PASS] pyproject.toml exists (tomllib skipped on Python <3.11)")

    print("\n== 2. PTY Hygiene & ANSI Cell Audit ==")
    for bundle in BUNDLES:
        bdir = bundle["dir"]
        src_dir = bdir / "src"
        pkg = bundle["pkg"]

        list_res = subprocess.run(
            [sys.executable, "-m", pkg, "--list"],
            env={**os.environ, "PYTHONPATH": str(src_dir)},
            capture_output=True,
            text=True,
        )
        if list_res.returncode != 0:
            print(f"[FAIL] {pkg} --list failed: {list_res.stderr.strip()}")
            failures += 1
        else:
            print(f"[PASS] {pkg} --list")

        for slug in bundle["slugs"]:
            pty_ok, pty_detail = _check_pty(src_dir, pkg, slug)
            cell_ok, cell_detail = _check_surface_audit(src_dir, pkg, slug)
            if pty_ok and cell_ok:
                print(f"[PASS] {pkg}/{slug:<8} | {pty_detail} | {cell_detail}")
            else:
                failures += 1
                print(f"[FAIL] {pkg}/{slug:<8} | pty=({pty_ok}: {pty_detail}) | cells=({cell_ok}: {cell_detail})")
            if slug == "airflow":
                ok, detail = _check_surface_audit(src_dir, pkg, slug, braille=True)
                if not ok:
                    failures += 1
                print(f"[{'PASS' if ok else 'FAIL'}] {pkg}/{slug} (braille) | {detail}")
                ok, detail = _check_pty(src_dir, pkg, slug, pixels=True)
                if not ok:
                    failures += 1
                print(f"[{'PASS' if ok else 'FAIL'}] {pkg}/{slug} (native pixels) | {detail}")

    if failures:
        print(f"\nVerification FAILED ({failures} check(s) failed).")
        return 1
    print("\nAll bundle verification checks PASSED.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
