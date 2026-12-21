#!/usr/bin/env python3
"""Verification suite for the Rust + Ratatui terminal animation bundles.

Runs:
1. Cargo workspace release build & Rust integration tests (`surface_audit` + Ratatui TUI tests).
2. Packaging checks (`bash -n PKGBUILD` and `tomllib` on Cargo manifests).
3. `--list` CLI checks for every bundle binary discovered from the workspace
   manifest, and `anim-studio --list` == union of the bundle lists.
4. Real PTY hygiene & terminal restoration checks on every listed animation
   (DEC Mode 2026 bracketing, `?1049l`, `?25h`, `?7h`, SGR reset, exit code 0).
5. Native 3D wind tunnel (`airflow`) frame sizes and Kitty image cleanup over a Kitty PTY.
6. Signal restore: runs without `--duration`, killed by SIGINT and SIGTERM.

Pass `--skip-cargo` when the release build and tests already ran (CI).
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



def _bundle_crates() -> list[dict]:
    """Discover bundle crates from the workspace manifest (L17: no hard-coded lists).

    Each workspace member ending in ``-bundle`` contributes its first ``[[bin]]``
    as the CLI to exercise; animation slugs are later parsed from ``<bin> --list``.
    """
    import tomllib

    with (ROOT / "Cargo.toml").open("rb") as fh:
        members = tomllib.load(fh)["workspace"]["members"]
    bundles = []
    for member in members:
        if not member.endswith("-bundle"):
            continue
        crate_dir = ROOT / member
        with (crate_dir / "Cargo.toml").open("rb") as fh:
            manifest = tomllib.load(fh)
        bins = manifest.get("bin") or [{"name": manifest["package"]["name"]}]
        bundles.append(
            {
                "dir": crate_dir,
                "bin": TARGET_RELEASE / bins[0]["name"],
                "label": manifest["package"]["name"].replace("-", "_"),
            }
        )
    return bundles


def _parse_list(stdout: str) -> list[str]:
    """Extract animation slugs from `--list` output (rows starting at column 0 after the dashed rule)."""
    slugs: list[str] = []
    in_table = False
    for line in stdout.splitlines():
        if line.startswith("-----"):
            in_table = True
            continue
        if in_table and line and not line[0].isspace():
            slugs.append(line.split()[0])
    return slugs


def _cargo_env() -> dict[str, str]:
    env = os.environ.copy()
    home = Path.home()
    extra_bins = [str(home / ".local" / "rust" / "bin"), str(home / ".cargo" / "bin"), "/opt/homebrew/bin"]
    env["PATH"] = os.pathsep.join(extra_bins + [env.get("PATH", "")])
    if "SSL_CERT_FILE" in env and "CARGO_HTTP_CAINFO" not in env:
        env["CARGO_HTTP_CAINFO"] = env["SSL_CERT_FILE"]
    return env


def _check_pty(
    binary: Path,
    slug: str,
    rows: int = 36,
    cols: int = 110,
    *,
    pixels: bool = False,
    kill_signal: int | None = None,
) -> tuple[bool, str]:
    """Run one animation in a real PTY and audit the byte stream.

    With ``kill_signal`` set, the animation runs without ``--duration`` and is
    stopped by that signal after ~1 s, exercising the signal restore path (M7).
    """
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

    if kill_signal is None:
        cmd = [str(binary), slug, "--duration", "1.2" if pixels else "0.6"]
    else:
        cmd = [str(binary), slug]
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
            stop_at = 1.0 if kill_signal is not None else 2.0
            if elapsed >= stop_at and not sent_sigint and proc.poll() is None:
                proc.send_signal(kill_signal if kill_signal is not None else signal.SIGINT)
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
    allowed_rc = {0, -signal.SIGINT, 130}
    if kill_signal is not None:
        allowed_rc |= {-kill_signal, 128 + kill_signal}
        if not sent_sigint:
            issues.append("exited_before_signal")
    if rc not in allowed_rc:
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


def main(argv: list[str] | None = None) -> int:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument(
        "--skip-cargo",
        action="store_true",
        help="skip `cargo build/test --release` (CI already ran them); binaries must exist in target/release",
    )
    args = parser.parse_args(argv)

    failures = 0
    c_env = _cargo_env()
    bundles = _bundle_crates()

    print("== 1. Rust Workspace Build, Surface Audit & Packaging Checks ==")
    if args.skip_cargo:
        print("[SKIP] cargo build/test --release (--skip-cargo)")
    else:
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
            print("[PASS] cargo test --workspace --release (registry-driven surface audit, size sweep + Ratatui Studio tests)")

    import tomllib

    for manifest in [ROOT / "Cargo.toml"] + [b["dir"] / "Cargo.toml" for b in bundles]:
        with manifest.open("rb") as fh:
            data = tomllib.load(fh)
        name = data.get("package", {}).get("name", "workspace")
        print(f"[PASS] Cargo.toml: {manifest.relative_to(ROOT)} ({name})")

    def srcinfo_matches(pkgbuild: Path, text: str) -> bool:
        """The AUR reads metadata from .SRCINFO, so it must agree with the PKGBUILD it sits beside."""
        srcinfo = pkgbuild.with_name(".SRCINFO")
        if not srcinfo.is_file():
            return False
        fields = dict(
            line.strip().split(" = ", 1) for line in srcinfo.read_text().splitlines() if " = " in line
        )
        wanted = {k: re.search(rf"^{k}=(\S+)$", text, re.M) for k in ("pkgname", "pkgver", "pkgrel")}
        return all(m and fields.get(k) == m.group(1) for k, m in wanted.items() if k != "pkgname") and bool(
            wanted["pkgname"] and fields.get("pkgbase") == wanted["pkgname"].group(1)
        )

    pkgbuilds = [ROOT / "PKGBUILD"] + [b["dir"] / "PKGBUILD" for b in bundles]
    for pkgbuild in pkgbuilds:
        res = subprocess.run(["bash", "-n", str(pkgbuild)], capture_output=True, text=True)
        if res.returncode != 0:
            print(f"[FAIL] bash -n {pkgbuild}: {res.stderr.strip()}")
            failures += 1
            continue
        text = pkgbuild.read_text()
        missing = [
            what
            for what, ok in (
                ("check()", "check()" in text),
                ("tag-archive source", "/archive/refs/tags/" in text),
                (".SRCINFO matching pkgver/pkgrel", srcinfo_matches(pkgbuild, text)),
            )
            if not ok
        ]
        if missing:
            print(f"[FAIL] PKGBUILD {pkgbuild.relative_to(ROOT)}: missing {', '.join(missing)}")
            failures += 1
        else:
            print(f"[PASS] PKGBUILD syntax + check() + tag source + .SRCINFO: {pkgbuild.relative_to(ROOT)}")

    print("\n== 2. CLI & PTY Hygiene Audits (Ratatui + DEC-2026) ==")
    bundle_slugs: dict[str, list[str]] = {}
    for bundle in bundles:
        label: str = bundle["label"]
        list_res = subprocess.run([str(bundle["bin"]), "--list"], capture_output=True, text=True)
        slugs = _parse_list(list_res.stdout)
        if list_res.returncode != 0 or not slugs:
            print(f"[FAIL] {label} --list: rc={list_res.returncode} {list_res.stderr.strip()}")
            failures += 1
        else:
            print(f"[PASS] {label} --list ({len(slugs)} animations)")
        bundle_slugs[label] = slugs

    expected_all = [s for slugs in bundle_slugs.values() for s in slugs]
    studio_res = subprocess.run([str(TARGET_RELEASE / "anim-studio"), "--list"], capture_output=True, text=True)
    studio_slugs = _parse_list(studio_res.stdout)
    if studio_res.returncode != 0 or studio_slugs != expected_all:
        print(
            f"[FAIL] anim-studio --list: rc={studio_res.returncode} "
            f"studio={len(studio_slugs)} bundles={len(expected_all)} {studio_res.stderr.strip()}"
        )
        failures += 1
    else:
        print(f"[PASS] anim-studio --list ({len(studio_slugs)} animations = union of {len(bundles)} bundles)")

    for bundle in bundles:
        bin_path: Path = bundle["bin"]
        label = bundle["label"]
        for slug in bundle_slugs[label]:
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

    print("\n== 3. Signal Restore Audits (no --duration, killed by SIGINT / SIGTERM) ==")
    for bundle in bundles:
        slugs = bundle_slugs[bundle["label"]]
        if not slugs:
            continue
        for sig in (signal.SIGINT, signal.SIGTERM):
            ok, detail = _check_pty(bundle["bin"], slugs[0], kill_signal=sig)
            if not ok:
                failures += 1
            print(f"[{'PASS' if ok else 'FAIL'}] {bundle['label']}/{slugs[0]} {sig.name} | {detail}")
    if studio_slugs:
        for sig in (signal.SIGINT, signal.SIGTERM):
            ok, detail = _check_pty(TARGET_RELEASE / "anim-studio", studio_slugs[-1], kill_signal=sig)
            if not ok:
                failures += 1
            print(f"[{'PASS' if ok else 'FAIL'}] anim-studio/{studio_slugs[-1]} {sig.name} | {detail}")

    if failures:
        print(f"\nVerification FAILED ({failures} check(s) failed).")
        return 1
    print("\nAll Rust + Ratatui bundle verification checks PASSED.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
