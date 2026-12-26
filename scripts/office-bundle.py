#!/usr/bin/env python3
"""Append the offline ONLYOFFICE bundle + fixed WebView2 runtime to the exe.

The bundle is a ZIP compressed with zstd level 1, followed by a 32-byte footer
(`JIANJIOFFICEPAY2`). Windows PE ignores trailing bytes; `office/bundle.rs`
unpacks it into the app's cache on first use.
"""
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile

MAGIC = b"JIANJIOFFICEPAY2"


def main():
    if len(sys.argv) < 4:
        print("usage: office-bundle.py <exe> <onlyoffice-dir> <webview2-dir> [zst-out]", file=sys.stderr)
        return 2
    exe, office, webview = sys.argv[1:4]
    zst_out = sys.argv[4] if len(sys.argv) > 4 else None
    if not os.path.isfile(exe):
        print(f"no exe: {exe}", file=sys.stderr)
        return 2
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    with tempfile.TemporaryDirectory() as tmp:
        zp = os.path.join(tmp, "bundle.zip")
        zst = os.path.join(tmp, "bundle.zip.zst")
        with zipfile.ZipFile(zp, "w", allowZip64=True) as zf:
            for src, prefix in ((office, "onlyoffice"), (webview, "webview2")):
                for dp, dns, fns in os.walk(src):
                    dns.sort()
                    for name in sorted(fns):
                        full = os.path.join(dp, name)
                        rel = os.path.relpath(full, src).replace("\\", "/")
                        zf.write(full, arcname=f"{prefix}/{rel}",
                                 compress_type=zipfile.ZIP_STORED)
        env = os.environ.copy()
        # A local checkout keeps its toolchain on D:; anywhere else (CI) cargo
        # is already on the PATH and the environment must be left alone.
        if os.path.isdir("D:/cargo") and os.path.isdir("D:/rustup"):
            env["RUSTUP_HOME"] = "D:/rustup"
            env["CARGO_HOME"] = "D:/cargo"
            env["RUSTUP_TOOLCHAIN"] = "1.99.1-x86_64-pc-windows-msvc"
            env["PATH"] = "D:/cargo/bin;" + env.get("PATH", "")
        subprocess.run(["cargo", "run", "--quiet", "--profile", "dist", "--example", "office-pack", "--", zp, zst],
                       cwd=root, env=env, check=True)
        if zst_out:
            shutil.copy2(zst, zst_out)
        offset = os.path.getsize(exe)
        with open(zst, "rb") as f, open(exe, "ab") as out:
            while True:
                chunk = f.read(1024 * 1024)
                if not chunk:
                    break
                out.write(chunk)
    size = os.path.getsize(exe) - offset
    with open(exe, "ab") as f:
        f.write(MAGIC + struct.pack("<QQ", offset, size))
    print(f"bundled {size / 1048576:.1f} MiB into {exe} (offset {offset})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
