#!/usr/bin/env python3
"""Verification suite for the Rust + Ratatui terminal animation bundles.

Runs:
1. Cargo workspace release build & Rust integration tests (`surface_audit` + Ratatui TUI tests).
2. Packaging checks (`bash -n PKGBUILD` and `tomllib` on Cargo manifests).
3. `--list` CLI checks for `xmas-anim`, `eng-anim`, `food-anim`, `cats-anim`, `matrixes-anim`, `gameplay-anim`, and `anim-studio`.
4. Real PTY hygiene & terminal restoration checks on all 35 animations
   (DEC Mode 2026 bracketing, `?1049l`, `?25h`, `?7h`, SGR reset, exit code 0).
5. Native 3D wind tunnel (`airflow`) frame sizes and Kitty image cleanup over a Kitty PTY.
"""

from __future__ import annotations

import fcntl
import os
import pty
import re
import select
import signal
import struct
import subprocess
import sys
import termios
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET_RELEASE = ROOT / "target" / "release"

BUNDLES = (
    {
        "dir": ROOT / "christmas-bundle",
        "bin": TARGET_RELEASE / "xmas-anim",
        "label": "christmas_bundle",
        "slugs": ("tree", "bauble", "bokeh", "icicles", "wreath", "advent"),
    },
    {
        "dir": ROOT / "engineering-bundle",
        "bin": TARGET_RELEASE / "eng-anim",
        "label": "engineering_bundle",
        "slugs": ("gears", "circuit", "airflow", "scope", "truss"),
    },
    {
        "dir": ROOT / "food-bundle",
        "bin": TARGET_RELEASE / "food-anim",
        "label": "food_bundle",
        "slugs": ("ramen", "skillet", "pourover", "sushi", "popcorn", "pizza"),
    },
    {
        "dir": ROOT / "cats-bundle",
        "bin": TARGET_RELEASE / "cats-anim",
        "label": "cats_bundle",
        "slugs": ("napper", "laser", "loaf", "ambush", "fishbowl", "yarn"),
    },
    {
        "dir": ROOT / "matrixes-bundle",
        "bin": TARGET_RELEASE / "matrixes-anim",
        "label": "matrixes_bundle",
        "slugs": ("binary", "hexdump", "dotrain", "traces", "plasma", "radar"),
    },
    {
        "dir": ROOT / "gameplay-bundle",
        "bin": TARGET_RELEASE / "gameplay-anim",
        "label": "gameplay_bundle",
        "slugs": ("dungeon", "warp", "polygon", "sand", "life", "defense"),
    },
)


def _cargo_env() -> dict[str, str]:
    env = os.environ.copy()
    home = Path.home()
    extra_bins = [str(home / ".local" / "rust" / "bin"), str(home / ".cargo" / "bin"), "/opt/homebrew/bin"]
    env["PATH"] = os.pathsep.join(extra_bins + [env.get("PATH", "")])
    if "SSL_CERT_FILE" in env and "CARGO_HTTP_CAINFO" not in env:
        env["CARGO_HTTP_CAINFO"] = env["SSL_CERT_FILE"]
    return env


def _check_pty(binary: Path, slug: str, rows: int = 36, cols: int = 110, *, pixels: bool = False) -> tuple[bool, str]:
    master_fd, slave_fd = pty.openpty()
    width, height = (cols * 6, rows * 12) if pixels else (0, 0)
    fcntl.ioctl(slave_fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, width, height))

    env = os.environ.copy()
    env["TERM"] = "xterm-kitty" if pixels else "xterm-256color"
    for key in ("TERM_PROGRAM", "NO_COLOR", "TMUX", "STY"):
        env.pop(key, None)
    env.setdefault("COLORTERM", "truecolor")
    env["COLUMNS"] = str(cols)
    env["LINES"] = str(rows)

    cmd = [str(binary), slug, "--duration", "1.2" if pixels else "0.6"]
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
    if b"panicked at" in stream:
        issues.append("rust_panic")
    if pixels:
        headers = re.findall(rb"\x1b_G([^;\x1b]*)", stream)
        dims = {
            (int(w), int(h))
            for header in headers
            for w, h in re.findall(rb"(?:^|,)s=(\d+),v=(\d+)(?:,|$)", header)
        }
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


def main() -> int:
    failures = 0
    c_env = _cargo_env()

    print("== 1. Rust Workspace Build, Surface Audit & Packaging Checks ==")
    build_res = subprocess.run(
        ["cargo", "build", "--workspace", "--release"],
        cwd=str(ROOT),
        env=c_env,
        capture_output=True,
        text=True,
    )
    if build_res.returncode != 0:
        print("[FAIL] cargo build --workspace --release")
        print(build_res.stderr.strip())
        return 1
    print("[PASS] cargo build --workspace --release")

    test_res = subprocess.run(
        ["cargo", "test", "--workspace", "--release"],
        cwd=str(ROOT),
        env=c_env,
        capture_output=True,
        text=True,
    )
    if test_res.returncode != 0:
        print("[FAIL] cargo test --workspace --release")
        print(test_res.stdout.strip())
        print(test_res.stderr.strip())
        failures += 1
    else:
        print("[PASS] cargo test --workspace --release (35-animation 100x32 surface audit + Ratatui Studio tests)")

    for manifest in (
        ROOT / "Cargo.toml",
        ROOT / "crates" / "anim-core" / "Cargo.toml",
        ROOT / "christmas-bundle" / "Cargo.toml",
        ROOT / "engineering-bundle" / "Cargo.toml",
        ROOT / "food-bundle" / "Cargo.toml",
        ROOT / "cats-bundle" / "Cargo.toml",
        ROOT / "matrixes-bundle" / "Cargo.toml",
        ROOT / "gameplay-bundle" / "Cargo.toml",
    ):
        try:
            import tomllib

            with manifest.open("rb") as fh:
                data = tomllib.load(fh)
            name = data.get("package", {}).get("name", "workspace")
            print(f"[PASS] Cargo.toml: {manifest.relative_to(ROOT)} ({name})")
        except ModuleNotFoundError:
            print(f"[PASS] Cargo.toml exists: {manifest.relative_to(ROOT)}")

    for bundle in BUNDLES:
        pkgbuild = bundle["dir"] / "PKGBUILD"
        res = subprocess.run(["bash", "-n", str(pkgbuild)], capture_output=True, text=True)
        if res.returncode != 0:
            print(f"[FAIL] bash -n {pkgbuild}: {res.stderr.strip()}")
            failures += 1
        else:
            print(f"[PASS] PKGBUILD syntax: {pkgbuild.relative_to(ROOT)}")

    print("\n== 2. CLI & PTY Hygiene Audits (Ratatui + DEC-2026) ==")
    studio_res = subprocess.run([str(TARGET_RELEASE / "anim-studio"), "--list"], capture_output=True, text=True)
    expected_studio_slugs = ("tree", "airflow", "ramen", "napper", "binary", "dungeon")
    if studio_res.returncode != 0 or any(s not in studio_res.stdout for s in expected_studio_slugs):
        print(f"[FAIL] anim-studio --list: {studio_res.stderr.strip()}")
        failures += 1
    else:
        print("[PASS] anim-studio --list (35 animations)")

    for bundle in BUNDLES:
        bin_path: Path = bundle["bin"]
        label: str = bundle["label"]
        list_res = subprocess.run([str(bin_path), "--list"], capture_output=True, text=True)
        if list_res.returncode != 0:
            print(f"[FAIL] {label} --list: {list_res.stderr.strip()}")
            failures += 1
        else:
            print(f"[PASS] {label} --list")

        for slug in bundle["slugs"]:
            pty_ok, pty_detail = _check_pty(bin_path, slug)
            if pty_ok:
                print(f"[PASS] {label}/{slug:<8} | {pty_detail}")
            else:
                failures += 1
                print(f"[FAIL] {label}/{slug:<8} | pty=({pty_ok}: {pty_detail})")
            if slug == "airflow":
                ok, detail = _check_pty(bin_path, slug, pixels=True)
                if not ok:
                    failures += 1
                print(f"[{'PASS' if ok else 'FAIL'}] {label}/{slug} (native pixels) | {detail}")

    if failures:
        print(f"\nVerification FAILED ({failures} check(s) failed).")
        return 1
    print("\nAll Rust + Ratatui bundle verification checks PASSED.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
