#!/usr/bin/env python3
"""Append the setup payload container to the setup exe, with a 32-byte footer.

`apps/setup/src/install.rs` reads the tail at install time, so the payload never has to be
compiled into the binary (a ~900 MB `include_bytes!` makes LLVM run out of memory).
Windows PE ignores trailing bytes; the uninstaller carried inside the payload has no footer.
"""
import os
import struct
import sys

MAGIC = b"RDRSETPAYLOAD1__"


def main():
    if len(sys.argv) != 3:
        print("usage: setup-payload.py <setup.exe> <payload.bin>", file=sys.stderr)
        return 2
    exe, payload = sys.argv[1], sys.argv[2]
    offset = os.path.getsize(exe)
    size = os.path.getsize(payload)
    with open(exe, "ab") as out, open(payload, "rb") as src:
        while True:
            chunk = src.read(1024 * 1024)
            if not chunk:
                break
            out.write(chunk)
        out.write(MAGIC + struct.pack("<QQ", offset, size))
    print(f"appended {size / 1048576:.1f} MiB setup payload to {exe} (offset {offset})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
