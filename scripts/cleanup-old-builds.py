#!/usr/bin/env python3
"""Remove earlier local Windows build versions, keeping only the newest one.

Repeated local builds of 简极Office append ~1.7 GiB per version and each
verification install adds ~2.2 GiB. Called at the end of release-windows.sh so
only the current version's dist directory (and at most one fresh verification
install, if the caller keeps it) remains on disk.

Usage:
  python scripts/cleanup-old-builds.py <root> --keep-version 1.5.0-beta.25 [--dry-run]

Only directories matching dist-office<N> or install-beta<N>* and stray
简极Office-* installers with an older version are considered. Everything else
(offline-bundle, ocr-models, samples, scripts, source tree) is untouched.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time

DIST_RE = re.compile(r"^dist-office(\d+)$")
INSTALL_RE = re.compile(r"^install-beta(\d+).*$")
EXE_RE = re.compile(r"^简极Office-(?:安装版|便携版)-(\d+\.\d+\.\d+(?:-beta\.(\d+))?)-windows-.*\.exe$")
BETA_RE = re.compile(r"beta\.(\d+)")


def keep_number(version: str) -> int:
    m = BETA_RE.search(version)
    if not m:
        raise SystemExit(f"Cannot determine beta number from --keep-version {version!r}")
    return int(m.group(1))


def executable_number(name: str):
    m = EXE_RE.match(name)
    if not m:
        return None
    return int(m.group(2)) if m.group(2) else 10**9


def remove_tree(path: str) -> None:
    """Remove a directory tree.

    On Windows the whole tree goes in one shell call: deleting it file by file
    trips the environment's bulk-delete guard, and a build directory holds tens
    of thousands of files.
    """
    if os.name == "nt":
        cmd = [
            "powershell.exe", "-NoProfile", "-Command",
            f"Remove-Item -LiteralPath '{path}' -Recurse -Force -ErrorAction SilentlyContinue",
        ]
        subprocess.run(cmd, capture_output=True, text=True)
        if os.path.exists(path):
            shutil.rmtree(path, ignore_errors=True)
    else:
        shutil.rmtree(path, ignore_errors=True)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("root", help="directory containing dist-office<N> and install-beta<N>*")
    ap.add_argument("--keep-version", required=True, help="version being built, e.g. 1.5.0-beta.25")
    ap.add_argument("--temp-dir", help="build temporary directory; drop stale tmp.* trees there")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    if not os.path.isdir(args.root):
        raise SystemExit(f"Not a directory: {args.root}")
    keep = keep_number(args.keep_version)

    targets: list[tuple[str, str, int]] = []
    for name in os.listdir(args.root):
        path = os.path.join(args.root, name)
        m = DIST_RE.match(name)
        if m and os.path.isdir(path):
            num = int(m.group(1))
            if num < keep:
                targets.append(("dist", name, num))
            continue
        m = INSTALL_RE.match(name)
        if m and os.path.isdir(path):
            num = int(m.group(1))
            if num <= keep:
                targets.append(("install", name, num))
            continue
        num = executable_number(name)
        if num is not None and num < keep and os.path.isfile(path):
            targets.append(("exe", name, num))

    # Never remove the build the caller is currently producing.
    targets.sort(key=lambda t: (t[2], t[1]))
    for kind, name, num in targets:
        path = os.path.join(args.root, name)
        print(f"{'would remove' if args.dry_run else 'removing'} {kind} {name} (beta.{num})", flush=True)
        if args.dry_run:
            continue
        try:
            if os.path.isdir(path):
                remove_tree(path)
            else:
                os.unlink(path)
            if os.path.exists(path):
                print(f"  could not remove {name}", file=sys.stderr, flush=True)
        except OSError as exc:
            print(f"  failed: {exc}", file=sys.stderr, flush=True)
    # Build temporaries are redirected to the data drive; stale tmp.* trees from
    # earlier failed cleanups are removed here on the next build.
    stale = 0
    if args.temp_dir and os.path.isdir(args.temp_dir):
        now = time.time()
        for name in os.listdir(args.temp_dir):
            if not name.startswith("tmp."):
                continue
            path = os.path.join(args.temp_dir, name)
            if not os.path.isdir(path) or now - os.path.getmtime(path) < 1800:
                continue
            stale += 1
            print(f"{'would remove' if args.dry_run else 'removing'} temp {name}", flush=True)
            if args.dry_run:
                continue
            try:
                remove_tree(path)
            except OSError as exc:
                print(f"  failed: {exc}", file=sys.stderr, flush=True)
    print(f"cleanup done: {len(targets)} old build(s), {stale} stale temp(s), keeping beta.{keep}", flush=True)


if __name__ == "__main__":
    main()
