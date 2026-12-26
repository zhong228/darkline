#!/usr/bin/env python3
"""Replace ONLYOFFICE's user-visible branding with 简极Office in a staged bundle.

The editors are AGPL software: their copyright headers and LICENSE.txt stay intact.
What this removes is the branding a user sees -- the header and About-dialog logos,
the About company name/address/phone/website, window titles, the loader customer
tag and visible error strings. Running it twice is harmless (idempotent).

Usage: brand-onlyoffice.py <staged-bundle-dir>
"""
import glob
import os
import shutil
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OWN_FAVICON = os.path.join(ROOT, "apps", "desktop", "assets", "office", "bundle-assets", "favicon.ico")

BRAND = "简极Office"

LOGO_HEADER_LIGHT = """<svg xmlns="http://www.w3.org/2000/svg" width="85" height="20" viewBox="0 0 85 20">
<rect x="0" y="2" width="16" height="16" rx="4" fill="#16a34a"/>
<text x="8" y="14" text-anchor="middle" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="11" font-weight="700" fill="#ffffff">简</text>
<text x="21" y="14.5" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="11" font-weight="700" fill="#1f2937">简极Office</text>
</svg>
"""

# The editor's light toolbar applies `.logo-light` (dark-logo_s.svg) on a pale
# background, so this wordmark uses dark ink for legibility there too.
LOGO_HEADER_DARK = """<svg xmlns="http://www.w3.org/2000/svg" width="85" height="20" viewBox="0 0 85 20">
<rect x="0" y="2" width="16" height="16" rx="4" fill="#16a34a"/>
<text x="8" y="14" text-anchor="middle" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="11" font-weight="700" fill="#ffffff">简</text>
<text x="21" y="14.5" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="11" font-weight="700" fill="#1f2937">简极Office</text>
</svg>
"""

LOGO_ABOUT_LIGHT = """<svg xmlns="http://www.w3.org/2000/svg" width="225" height="45" viewBox="0 0 225 45">
<rect x="0" y="4" width="37" height="37" rx="9" fill="#16a34a"/>
<text x="18.5" y="30" text-anchor="middle" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="23" font-weight="700" fill="#ffffff">简</text>
<text x="48" y="31" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="25" font-weight="600" fill="#333333">简极Office</text>
</svg>
"""

LOGO_ABOUT_DARK = """<svg xmlns="http://www.w3.org/2000/svg" width="225" height="45" viewBox="0 0 225 45">
<rect x="0" y="4" width="37" height="37" rx="9" fill="#16a34a"/>
<text x="18.5" y="30" text-anchor="middle" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="23" font-weight="700" fill="#ffffff">简</text>
<text x="48" y="31" font-family="Microsoft YaHei,SimHei,sans-serif" font-size="25" font-weight="600" fill="#ffffff">简极Office</text>
</svg>
"""

LOGOS = {
    "web-apps/apps/common/main/resources/img/header/header-logo_s.svg": LOGO_HEADER_LIGHT,
    "web-apps/apps/common/main/resources/img/header/dark-logo_s.svg": LOGO_HEADER_DARK,
    "web-apps/apps/common/main/resources/img/about/logo_s.svg": LOGO_ABOUT_LIGHT,
    "web-apps/apps/common/main/resources/img/about/logo-white_s.svg": LOGO_ABOUT_DARK,
    "web-apps/apps/common/embed/resources/img/logo.svg": LOGO_HEADER_LIGHT,
}

# Exact user-visible strings only; copyright headers are intentionally untouched.
REPLACEMENTS = [
    ('publishername:"Ascensio System SIA"', 'publishername:"简极Office"'),
    ('publisheraddr:"20A-12 Ernesta Birznieka-Upisha street, Riga, Latvia, EU, LV-1050"',
     'publisheraddr:"简极Office 本地套件"'),
    ('publisherurl:"https://www.onlyoffice.com"', 'publisherurl:"简极Office"'),
    ('supportemail:"support@onlyoffice.com"', 'supportemail:""'),
    ('phonenum:"+371 633-99867"', 'phonenum:""'),
    ('t.defaultTitleText="ONLYOFFICE"', 't.defaultTitleText="简极Office"'),
    ('.replace(/%1/g,"ONLYOFFICE")', '.replace(/%1/g,"简极Office")'),
    ('params += "&customer=ONLYOFFICE"', 'params += "&customer=JianjiOffice"'),
    ('<title>ONLYOFFICE Document Editor</title>', '<title>简极Office 文档编辑器</title>'),
    ('<title>ONLYOFFICE Documents</title>', '<title>简极Office</title>'),
    ('<title>ONLYOFFICE</title>', '<title>简极Office</title>'),
    ('<title>OnlyOffice</title>', '<title>简极Office</title>'),
    ('Sorry, ONLYOFFICE Document is currently only supported',
     '对不起，简极Office 编辑器仅支持新版浏览器'),
    ("alert('OnlyOffice API 未加载，请检查文档服务器地址')",
     "alert('简极Office 编辑器组件未加载，请检查安装是否完整')"),
    ("params += \"&customer=ONLYOFFICE\"", "params += \"&customer=JianjiOffice\""),
    ('.replace(/%1/g, "ONLYOFFICE")', '.replace(/%1/g, "简极Office")'),
    ('defaultTitleText: "ONLYOFFICE"', 'defaultTitleText: "简极Office"'),
    ('defaultTitleText="ONLYOFFICE"', 'defaultTitleText="简极Office"'),
    # The header logos in embedded/forms pages still linked to the vendor site.
    ('href="http://www.onlyoffice.com/" target="_blank"', 'href="javascript:void(0)"'),
    ('href="https://www.onlyoffice.com/" target="_blank"', 'href="javascript:void(0)"'),
    ('href=\\"https://api.onlyoffice.com/editors/callback\\" target=\\"_blank\\"',
     'href=\\"javascript:void(0)\\"'),
]

TEXT_EXT = (".js", ".html", ".css", ".ejs", ".json", ".htm")
SKIP_NAMES = {"LICENSE.txt", "LICENSE", "README.md", "README_EN.md"}


def vendor_base(root: str) -> str:
    """The staged bundle keeps the editors under <version>/vendor/."""
    matches = glob.glob(os.path.join(root, "*", "vendor"))
    return matches[0] if matches else root


def rebrand(root: str) -> tuple[int, int, int]:
    """Return (files_changed, replacements_applied, logos_replaced)."""
    changed = 0
    total = 0
    for dirpath, dirnames, files in os.walk(root):
        for name in files:
            path = os.path.join(dirpath, name)
            if name in SKIP_NAMES or not name.lower().endswith(TEXT_EXT):
                continue
            try:
                with open(path, "rb") as f:
                    raw = f.read()
            except OSError:
                continue
            if (b"ONLYOFFICE" not in raw and b"OnlyOffice" not in raw
                    and b"Ascensio System SIA" not in raw and b"onlyoffice.com" not in raw):
                continue
            text = raw.decode("utf-8", "replace")
            out = text
            for old, new in REPLACEMENTS:
                if old in out:
                    total += out.count(old)
                    out = out.replace(old, new)
            if out != text:
                with open(path, "w", encoding="utf-8", newline="") as f:
                    f.write(out)
                changed += 1

    favicon = os.path.join(root, "assets", "favicon.ico")
    if os.path.isfile(favicon) and os.path.isfile(OWN_FAVICON):
        shutil.copy2(OWN_FAVICON, favicon)
        changed += 1

    logos = 0
    base = vendor_base(root)
    for rel, svg in LOGOS.items():
        path = os.path.join(base, *rel.split("/"))
        if os.path.isfile(path):
            with open(path, "w", encoding="utf-8", newline="") as f:
                f.write(svg)
            logos += 1
    return changed, total, logos


def verify(root: str) -> None:
    base = vendor_base(root)
    for rel in LOGOS:
        path = os.path.join(base, *rel.split("/"))
        if not os.path.isfile(path):
            raise SystemExit(f"missing logo: {rel}")
        with open(path, encoding="utf-8") as f:
            if BRAND not in f.read():
                raise SystemExit(f"logo not rebranded: {rel}")
    for rel in (
        "web-apps/apps/documenteditor/main/app.js",
        "web-apps/apps/spreadsheeteditor/main/app.js",
    ):
        path = os.path.join(base, *rel.split("/"))
        if os.path.isfile(path):
            with open(path, encoding="utf-8", errors="replace") as f:
                text = f.read()
            if 'publishername:"Ascensio System SIA"' in text:
                raise SystemExit(f"About dialog still branded: {rel}")
            if 't.defaultTitleText="ONLYOFFICE"' in text:
                raise SystemExit(f"Title still branded: {rel}")
    for rel in (
        "web-apps/apps/documenteditor/embed/index.html",
        "web-apps/apps/spreadsheeteditor/embed/index.html",
    ):
        path = os.path.join(base, *rel.split("/"))
        if os.path.isfile(path):
            with open(path, encoding="utf-8", errors="replace") as f:
                if "onlyoffice.com" in f.read().lower():
                    raise SystemExit(f"header logo still links to vendor: {rel}")


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: brand-onlyoffice.py <staged-bundle-dir>", file=sys.stderr)
        return 2
    root = sys.argv[1]
    if not os.path.isdir(root):
        print(f"no bundle at {root}", file=sys.stderr)
        return 2
    changed, total, logos = rebrand(root)
    verify(root)
    print(f"rebranded {changed} files ({total} strings) and {logos} logos in {root}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
