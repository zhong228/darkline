#!/usr/bin/env python3
"""Trim the fixed-version WebView2 runtime down to what a document editor needs.

The runtime shipped by Microsoft is a full Edge browser: 143 UI languages, a DRM
plugin, an ML inference engine, Copilot, and feedback telemetry. A document editor
embedded in it uses none of that, so shipping all of it inflates the installer by
~170 MiB for nothing.

This script copies the runtime to a staging directory and drops only what is
unrelated to rendering documents. Everything that could affect the editor is kept:

  kept on purpose
    EBWebView            the embedded browser itself; removing it makes WebView2
                         fail with 0x80070002 ("file not found") -- verified.
    msedge*.dll          the rendering engine.
    resources.pak        the editor's own UI strings and images.
    dxcompiler.dll       compiles the WebGL shaders the editor's canvas needs.
    mspdf.dll            Chromium's PDF engine; ONLYOFFICE renders PDFs through it.
    icudtl.dat           Unicode/collation tables; Chinese text needs them.
    onnxruntime.dll      the ML inference engine. It is only ~11 MiB, and Chromium
                         may load it for autofill, accessibility and IME helpers,
                         so it stays: a missing DLL there is a hard failure, not a
                         slow path.
    learning_tools.dll   depends on onnxruntime.dll; kept for the same reason.
    oneauth.dll          sign-in helper; harmless to keep and cheap.
    textInputMethod.sccd the IME table; Chinese input needs it.
    v8_context_snapshot.bin, vk_swiftshader_icd.json, vk_swiftshader.dll
                         V8 startup snapshot and the software GPU fallback, both
                         needed when the machine has no usable GPU.
    *.dat, *.sig, Extensions, MEIPreload
                         runtime bookkeeping; left alone.

  removed
    Locales/*.pak        every UI language but the fifteen the app itself ships
                        in, plus en-US. The editor is Chinese-first, and the
                        runtime falls back to en-US for a missing locale rather
                        than failing. 138 MiB of the 947 MiB runtime is these
                        files, and none of them are the language of a user who
                        can run this app.
    WidevineCdm/        the DRM plugin for protected media; a document editor
                         plays no DRM content.
    unified_copilot_telemetry.dll, copilotapp.exe, mscopilot.exe, Copilot.dat,
    copilot_overlay_*.pak
                         Copilot and its overlay; the editor never shows them.
    edge_feedback/       the feedback-report helper.
    Trust Protection Lists/
                         SmartScreen download lists; the editor loads nothing
                         from the network.
    microsoft_shell_integration.dll
                         the File Explorer shell extension; not used in-process.
    Installer/           the runtime's own updater installer; the runtime is
                         already unpacked.
    PdfPreview/          the Edge PDF preview shell extension; the editor has
                         its own PDF view.

Usage: trim-webview2.py <runtime-dir> <staging-dir>
"""
import os
import shutil
import sys

# Locales kept: the fifteen languages the app ships in, and the fallback the
# runtime uses for any other locale.
KEEP_LOCALES = {
    "ar.pak", "de.pak", "en-US.pak", "es.pak", "fr.pak", "hi.pak", "id.pak",
    "it.pak", "ja.pak", "ko.pak", "pt-BR.pak", "ru.pak", "tr.pak",
    "zh-CN.pak", "zh-TW.pak",
}

# Files and directories removed from the runtime root.
REMOVE = [
    "WidevineCdm",
    "edge_feedback",
    "Trust Protection Lists",
    "microsoft_shell_integration.dll",
    "Installer",
    "PdfPreview",
    "unified_copilot_telemetry.dll",
    "copilotapp.exe",
    "mscopilot.exe",
    "Copilot.dat",
    "copilot_overlay_images_100_percent.pak",
    "copilot_overlay_images_200_percent.pak",
    "copilot_overlay_unscaled_images.pak",
]

# Files that must survive the trim; a missing one means the runtime is broken.
REQUIRED = [
    "msedgewebview2.exe",
    "msedge.dll",
    "msedge_renderer.dll",
    "resources.pak",
    "EBWebView/x64/EmbeddedBrowserWebView.dll",
    "dxcompiler.dll",
    "icudtl.dat",
    "onnxruntime.dll",
    "textInputMethod.sccd",
    "Locales/en-US.pak",
    "Locales/zh-CN.pak",
]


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
        print("usage: trim-webview2.py <runtime-dir> <staging-dir>", file=sys.stderr)
        return 2
    src, dst = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    if not os.path.isdir(src):
        print(f"no WebView2 runtime at {src}", file=sys.stderr)
        return 2
    before = dir_size(src)

    # Nothing is copied that will be thrown away: the staging tree is made
    # with the unwanted parts left out, not copied and then deleted. The
    # staging folder is expected to be a fresh one (the release script makes
    # it with `mktemp -d`), so this script never deletes anything.
    def ignore(directory, names):
        rel_dir = os.path.relpath(directory, src).replace("\\", "/")
        if rel_dir == ".":
            rel_dir = ""
        out = []
        for name in names:
            rel = f"{rel_dir}/{name}" if rel_dir else name
            if rel in REMOVE:
                out.append(name)
            elif rel_dir == "Locales" and name not in KEEP_LOCALES:
                out.append(name)
        return out

    # The staging folder must be empty (the release script makes one with
    # `mktemp -d`), so this script never overwrites or deletes anything.
    if os.path.exists(dst):
        if not os.path.isdir(dst) or os.listdir(dst):
            print(f"staging folder {dst} is not empty; give a fresh one.", file=sys.stderr)
            return 2
    shutil.copytree(src, dst, symlinks=False, ignore=ignore, dirs_exist_ok=True)

    missing = [name for name in REQUIRED if not os.path.exists(os.path.join(dst, name))]
    if missing:
        print(f"trimmed runtime is missing {', '.join(missing)}", file=sys.stderr)
        return 1

    after = dir_size(dst)
    print(f"trimmed WebView2: {before / 1048576:.0f} MiB -> {after / 1048576:.0f} MiB "
          f"(saved {(before - after) / 1048576:.0f} MiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
