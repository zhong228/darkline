#!/usr/bin/env python3
"""Stage the ONLYOFFICE package into the bundle the app serves.

The app does not run the ONLYOFFICE desktop application: it serves the
editors' own files from a loopback HTTP server and frames them in a
WebView2. That needs a particular shape, which the packages do not have:

    <staging>/
      onlyoffice.html              the page that frames the editor
      assets/                      the page's icon and its configuration
      blank/blank.docx, blank.xlsx the templates a new document starts from
      <version>/
        vendor/web-apps             the editors
        vendor/sdkjs                the SDKs (the implementation behind them)
        vendor/fonts                the fonts a document renders with
        vendor/document_editor_service_worker.js

The package's own layout differs between the distributions (the desktop
application puts `web-apps` and `sdkjs` under `editors/`, the document server
puts them at the root), so this script finds the payload instead of assuming
where it is, and then checks the result against what the editors need. A
package that does not carry what the editors load fails here, in the build,
rather than in a user's window.

Usage: office-stage.py <package-dir> <staging-dir>
"""
import os
import shutil
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "apps", "desktop", "assets", "office")

# The page's own version path: the SDK's API script lives under it.
VERSION_PLACEHOLDER = "{{ONLYOFFICE_VERSION}}"

# What the editors must find in the staged tree, and where.
REQUIRED = [
    "onlyoffice.html",
    "assets/favicon.ico",
    "assets/office-config.js",
    "blank/blank.docx",
    "blank/blank.xlsx",
]
# Under the version folder, with `vendor/` as the root of the payload.
REQUIRED_PAYLOAD = [
    "vendor/web-apps/apps/api/documents/api.js",
    "vendor/web-apps/apps/documenteditor/embed/index.html",
    "vendor/web-apps/apps/spreadsheeteditor/embed/index.html",
    "vendor/sdkjs/word/sdk-all-min.js",
    "vendor/sdkjs/word/sdk-all.js",
    "vendor/sdkjs/cell/sdk-all-min.js",
    "vendor/sdkjs/cell/sdk-all.js",
    "vendor/sdkjs/common/libfont/engine/fonts.js",
    "vendor/sdkjs/common/libfont/engine/fonts.wasm",
    "vendor/document_editor_service_worker.js",
]

# The font cache: hundreds of numbered files. Its own size tells the font
# directory from any other directory that happens to be called `fonts`.
FONTS_MIN_FILES = 50


def find_payload(package):
    """The folder holding the editors' `web-apps` and `sdkjs`."""
    best = None
    for dirpath, dirnames, _ in os.walk(package):
        dirnames[:] = [d for d in dirnames if not d.startswith(".")]
        if "web-apps" in dirnames and "sdkjs" in dirnames:
            depth = dirpath[len(package):].count(os.sep)
            if best is None or depth < best[0]:
                best = (depth, dirpath)
            # The shallowest one is the payload; deeper copies (a version
            # folder inside it) are not.
            dirnames[:] = []
    return best[1] if best else None


def find_version(package, payload):
    """The version the bundle's folder is named after."""
    for base in (payload, os.path.dirname(payload), package):
        for name in ("version.txt", "build.txt"):
            path = os.path.join(base, name)
            if os.path.isfile(path):
                try:
                    text = open(path, encoding="utf-8", errors="replace").read().strip()
                except OSError:
                    continue
                for line in text.splitlines():
                    line = line.strip()
                    if line and all(c.isdigit() or c in ".-+abcdef" for c in line):
                        return line
    # The payload sits in a folder of its own: that folder is the version.
    parent = os.path.dirname(payload)
    if os.path.abspath(parent) != os.path.abspath(package):
        return os.path.basename(parent)
    return ""


def find_fonts(package, payload):
    """The font cache the editors render a document's own typefaces with."""
    candidates = [
        os.path.join(payload, "fonts"),
        os.path.join(os.path.dirname(payload), "fonts"),
        os.path.join(package, "fonts"),
        os.path.join(package, "core-fonts"),
        os.path.join(os.path.dirname(payload), "core-fonts"),
    ]
    for path in candidates:
        if os.path.isdir(path) and len(os.listdir(path)) >= FONTS_MIN_FILES:
            return path
    # Anywhere else, but only a directory that really holds a font cache.
    for dirpath, dirnames, _ in os.walk(package):
        dirnames[:] = [d for d in dirnames if not d.startswith(".")]
        if os.path.basename(dirpath) in ("fonts", "core-fonts") and len(os.listdir(dirpath)) >= FONTS_MIN_FILES:
            return dirpath
    return None


def copy_tree(src, dst):
    if os.path.isdir(dst):
        shutil.rmtree(dst)
    shutil.copytree(src, dst, symlinks=False)


def main():
    if len(sys.argv) != 3:
        print("usage: office-stage.py <package-dir> <staging-dir>", file=sys.stderr)
        return 2
    package = os.path.abspath(sys.argv[1])
    staging = os.path.abspath(sys.argv[2])
    if not os.path.isdir(package):
        print(f"no package at {package}", file=sys.stderr)
        return 2
    if os.path.exists(staging) and os.listdir(staging):
        print(f"staging folder {staging} is not empty; give a fresh one.", file=sys.stderr)
        return 2

    payload = find_payload(package)
    if payload is None:
        print(f"no editors in {package}: no folder holds both web-apps and sdkjs", file=sys.stderr)
        return 1
    version = find_version(package, payload)
    if not version:
        print(f"no version in {package}: the bundle's folder cannot be named", file=sys.stderr)
        return 1
    fonts = find_fonts(package, payload)
    if fonts is None:
        print(f"no font cache in {package}: the editors would render documents with the wrong typefaces", file=sys.stderr)
        return 1

    print(f"staging {version} from {os.path.relpath(payload, package)} and {os.path.relpath(fonts, package)}", file=sys.stderr)
    base = os.path.join(staging, version)
    vendor = os.path.join(base, "vendor")
    os.makedirs(vendor, exist_ok=True)
    copy_tree(os.path.join(payload, "web-apps"), os.path.join(vendor, "web-apps"))
    copy_tree(os.path.join(payload, "sdkjs"), os.path.join(vendor, "sdkjs"))
    if os.path.abspath(fonts) != os.path.abspath(os.path.join(vendor, "fonts")):
        copy_tree(fonts, os.path.join(vendor, "fonts"))

    # The service worker, where the editor asks for it and where the shipped
    # build had it: neither request may miss.
    worker = os.path.join(vendor, "sdkjs", "common", "serviceworker", "document_editor_service_worker.js")
    if os.path.isfile(worker):
        shutil.copy2(worker, os.path.join(vendor, "document_editor_service_worker.js"))
        shutil.copy2(worker, os.path.join(base, "document_editor_service_worker.js"))

    # The package's own licence and readme: the editors are AGPL, and their
    # licence travels with them.
    for name in ("LICENSE.txt", "LICENSE", "README.md", "README_EN.md"):
        for base in (os.path.dirname(payload), package):
            path = os.path.join(base, name)
            if os.path.isfile(path):
                shutil.copy2(path, os.path.join(staging, name))
                break

    # The page, its icon and its configuration, and the templates a new
    # document starts from: the app's own files, not the package's.
    page = open(os.path.join(ASSETS, "onlyoffice.html"), encoding="utf-8").read()
    page = page.replace(VERSION_PLACEHOLDER, version)
    with open(os.path.join(staging, "onlyoffice.html"), "w", encoding="utf-8", newline="\n") as f:
        f.write(page)
    copy_tree(os.path.join(ASSETS, "bundle-assets"), os.path.join(staging, "assets"))
    copy_tree(os.path.join(ASSETS, "blank"), os.path.join(staging, "blank"))

    missing = [rel for rel in REQUIRED if not os.path.exists(os.path.join(staging, rel))]
    missing += [rel for rel in REQUIRED_PAYLOAD if not os.path.exists(os.path.join(base, rel))]
    if missing:
        print(f"staged bundle is missing {', '.join(missing)}", file=sys.stderr)
        return 1
    print(f"staged ONLYOFFICE {version}: {staging}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
