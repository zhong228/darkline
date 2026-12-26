#!/usr/bin/env python3
"""Add the system tray's menu words to every locale (idempotent)."""
import io
import os

WORDS = {
    "en": ("Show window", "Quit"),
    "zh-Hans": ("显示主窗口", "退出"),
    "zh-Hant": ("顯示主視窗", "結束"),
    "ja": ("ウィンドウを表示", "終了"),
    "ko": ("창 표시", "종료"),
    "de": ("Fenster anzeigen", "Beenden"),
    "fr": ("Afficher la fenêtre", "Quitter"),
    "es": ("Mostrar ventana", "Salir"),
    "it": ("Mostra finestra", "Esci"),
    "ru": ("Показать окно", "Выход"),
    "pt-BR": ("Mostrar janela", "Sair"),
    "tr": ("Pencereyi göster", "Çık"),
    "id": ("Tampilkan jendela", "Keluar"),
    "ar": ("إظهار النافذة", "إنهاء"),
    "hi": ("विंडो दिखाएँ", "बाहर निकलें"),
}

KEYS = ("tray-show", "tray-quit")


def main():
    root = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "crates", "i18n", "locales")
    for tag, (show, quit) in WORDS.items():
        path = os.path.join(root, f"{tag}.ftl")
        text = io.open(path, encoding="utf-8").read()
        lines = [l for l in text.split("\n") if l.split("=")[0].strip() not in KEYS or "=" not in l]
        while lines and lines[-1].strip() == "":
            lines.pop()
        lines.append("")
        lines.append("# System tray (src/tray.rs)")
        lines.append(f"tray-show = {show}")
        lines.append(f"tray-quit = {quit}")
        io.open(path, "w", encoding="utf-8", newline="\n").write("\n".join(lines) + "\n")
        print(f"{tag}: +{len(KEYS)} keys")


if __name__ == "__main__":
    main()
