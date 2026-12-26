#!/usr/bin/env python3
"""Trim the ONLYOFFICE offline bundle down to what the Word and Excel editors use.

The bundle ONLYOFFICE ships is the whole server-side suite: the Presentation,
PDF and Visio editors, their SDKs, the SDK's own documentation folder, and a
set of engines for Internet Explorer. None of that is loaded by a document
editor running in Chromium, and it is about 60 MiB of the installer.

Every removal below was checked against the code that loads it, not guessed.

  removed
    web-apps/apps/presentationeditor, pdfeditor, visioeditor
                        The other three editors. The app opens documents and
                        spreadsheets; the PDF side of the product is Rune's own
                        canvas, not ONLYOFFICE's. Verified: the shipped build
                        carries only these two editors and both work.
    sdkjs/pdf, sdkjs/slide, sdkjs/visio
                        The SDKs behind those three editors.
    docs/, office.html, precompress.sh
                        The bundle's documentation and its standalone
                        editor page. The app frames `onlyoffice.html`.
    sdkjs/common/libfont/engine/fonts_ie.js
                        Loaded only as `fonts_ie.js` when the browser lacks
                        `WebAssembly.instantiateStreaming` — that is IE11.
                        Chromium has it, so the wasm engine is always used.
                        6.6 MiB.
    sdkjs/common/spell/spell/spell_ie.js
                        Loaded as `spell_ie.js` when `useWasm` is false, which
                        is set from the same WebAssembly test. 0.75 MiB.
    sdkjs/common/zlib/engine/zlib_ie.js
                        The same test again: `zlib_ie.js` or `zlib.js`.
                        2.8 MiB.
    sdkjs/common/hash/hash/engine_ie.js
                        The same test again: `engine.js` or `engine_ie.js`.
                        0.18 MiB.
    web-apps/vendor/monaco/monaco-for-ie
                        Monaco picks its folder by user agent
                        (`isIE ? "monaco-for-ie" : "monaco"`). 8.2 MiB.
    web-apps/vendor/monaco/libs/slide
                        The Presentation editor's Monaco library. There is no
                        presentation editor in this bundle. 0.2 MiB.

  kept on purpose
    sdkjs/word/sdk-all.js, sdkjs/cell/sdk-all.js
                        The SDK implementations. `sdk-all-min.js` next to them
                        is the public API and the loader; the implementation
                        lives in the unminified file and is fetched at run
                        time (`AscCommon.loadSdk`). An earlier revision of this
                        script deleted these and the editors stopped with
                        "some components could not be loaded" — they are not
                        redundant, and the minified file does not stand in for
                        them.
    sdkjs/word/sdk-all-min.js, sdkjs/cell/sdk-all-min.js
                        The API the editors load first.
    sdkjs/common/libfont/engine/fonts.js, fonts.wasm
                        The font engine, and the 267 font files with it:
                        they are what renders a document's own typefaces,
                        Chinese included. Cutting them would change how a
                        document looks, which is not a trade this makes.
    web-apps/vendor/monaco/monaco    the code editor (formulas, code blocks).
    web-apps/vendor/monaco/libs/cell, libs/word   their libraries.
    sdkjs/common/Images, SmartArts, Charts, wasm   the editors' own assets.
    sdkjs/common/AllFonts.js         the font manifest the editors read.

  moved
    vendor/document_editor_service_worker.js
                        The editor registers the service worker at `vendor/`,
                        and the shipped build has no file there: the version at
                        the version root is an older script and the one that
                        matches this build sits under
                        `vendor/sdkjs/common/serviceworker/`. Without it the
                        request 404'd, the worker never registered, and the
                        Word editor waited for its document for ever over an
                        empty page.

Usage: trim-onlyoffice.py <bundle-dir> <staging-dir>
"""
import os
import shutil
import sys

# Files and directories removed from the bundle, relative to the version root
# (the folder holding `vendor/`). The paths are written without the version
# folder and resolved at run time.
REMOVE = [
    # The three editors this app does not open.
    "vendor/web-apps/apps/presentationeditor",
    "vendor/web-apps/apps/pdfeditor",
    "vendor/web-apps/apps/visioeditor",
    # Their SDKs.
    "vendor/sdkjs/pdf",
    "vendor/sdkjs/slide",
    "vendor/sdkjs/visio",
    # The engines Internet Explorer loads instead of the wasm ones.
    "vendor/sdkjs/common/libfont/engine/fonts_ie.js",
    "vendor/sdkjs/common/spell/spell/spell_ie.js",
    "vendor/sdkjs/common/zlib/engine/zlib_ie.js",
    "vendor/sdkjs/common/hash/hash/engine_ie.js",
    # Monaco's Internet Explorer build, and the Presentation editor's library.
    "vendor/web-apps/vendor/monaco/monaco-for-ie",
    "vendor/web-apps/vendor/monaco/libs/slide",
]

# Removed from the bundle root, next to `onlyoffice.html`.
REMOVE_ROOT = [
    "docs",
    "office.html",
    "precompress.sh",
]

# The bundle's own page and its configuration must survive the trim.
REQUIRED = [
    "onlyoffice.html",
    "assets/office-config.js",
    "blank/blank.docx",
    "blank/blank.xlsx",
]

# The SDK the editors load first, and the implementation they fetch after it.
REQUIRED_SDK = [
    "vendor/sdkjs/word/sdk-all-min.js",
    "vendor/sdkjs/word/sdk-all.js",
    "vendor/sdkjs/cell/sdk-all-min.js",
    "vendor/sdkjs/cell/sdk-all.js",
    # The Word editor registers this at `vendor/`; without it the editor waits
    # for its document for ever.
    "vendor/document_editor_service_worker.js",
]


def version_root(root):
    """The folder holding `vendor/`, whether it is named or the root itself."""
    if os.path.isdir(os.path.join(root, "vendor")):
        return root
    for name in sorted(os.listdir(root)):
        inner = os.path.join(root, name)
        if os.path.isdir(os.path.join(inner, "vendor")):
            return inner
    return root


def dir_size(path):
    total = 0
    for root, _, files in os.walk(path):
        for name in files:
            try:
                total += os.path.getsize(os.path.join(root, name))
            except OSError:
                pass
    return total


def main():
    if len(sys.argv) != 3:
        print("usage: trim-onlyoffice.py <bundle-dir> <staging-dir>", file=sys.stderr)
        return 2
    src, dst = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    if not os.path.isdir(src):
        print(f"no ONLYOFFICE bundle at {src}", file=sys.stderr)
        return 2
    before = dir_size(src)

    # The version folder's name is part of the paths below, so it is read
    # first: the removals are written without it and resolved here.
    version = os.path.basename(version_root(src))
    skip = {rel for rel in REMOVE_ROOT}
    skip |= {f"{version}/{rel}" for rel in REMOVE}

    def ignore(directory, names):
        rel_dir = os.path.relpath(directory, src).replace("\\", "/")
        if rel_dir == ".":
            rel_dir = ""
        out = []
        for name in names:
            rel = f"{rel_dir}/{name}" if rel_dir else name
            if rel in skip:
                out.append(name)
        return out

    # Nothing is copied that will be thrown away: the staging tree is made
    # with the unwanted parts left out, not copied and then deleted. The
    # staging folder must be empty (the release script makes one with
    # `mktemp -d`), so this script never overwrites or deletes anything.
    if os.path.exists(dst):
        if not os.path.isdir(dst) or os.listdir(dst):
            print(f"staging folder {dst} is not empty; give a fresh one.", file=sys.stderr)
            return 2
    shutil.copytree(src, dst, symlinks=False, ignore=ignore, dirs_exist_ok=True)

    base = version_root(dst)
    # The service worker: the editor registers it at `vendor/`, and the shipped
    # build has no file there. The version at the root is an older script, and
    # the one that matches this build sits under
    # `vendor/sdkjs/common/serviceworker/`. Without the file under `vendor/`
    # the request 404'd, the worker never registered, and the Word editor
    # waited for its document for ever over an empty page.
    worker = os.path.join(base, "vendor", "sdkjs", "common", "serviceworker",
                          "document_editor_service_worker.js")
    if os.path.isfile(worker):
        shutil.copy2(worker, os.path.join(base, "vendor", "document_editor_service_worker.js"))

    missing = [rel for rel in REQUIRED if not os.path.exists(os.path.join(dst, rel))]
    missing += [rel for rel in REQUIRED_SDK if not os.path.exists(os.path.join(base, rel))]
    if missing:
        print(f"trimmed bundle is missing {', '.join(missing)}", file=sys.stderr)
        return 1

    after = dir_size(dst)
    print(f"trimmed ONLYOFFICE: {before / 1048576:.0f} MiB -> {after / 1048576:.0f} MiB "
          f"(saved {(before - after) / 1048576:.0f} MiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
