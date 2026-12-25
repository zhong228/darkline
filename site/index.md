# 简极Office

A free, open source (MIT / Apache-2.0) PDF viewer, editor, CLI, and MCP server for macOS, Windows, Linux, and the web, by 简极Office. Edit text directly in the content stream, mark up, fill and author forms, sign, permanently redact, run 100% offline OCR, compare revisions, and export to Markdown, Word, and Excel. Everything 简极Office does is also a `jianji` CLI command (80 commands) and available to agents through `jianji mcp`. No account, no uploads, no ads, and no built-in AI features.

Source on GitHub: https://github.com/zhong228/jianji.PDF

## Download

Every link below is the newest build (`%RELEASE_CHANNEL%`).

### macOS (universal: Apple silicon and Intel)

- Disk image (.dmg): https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/macos-arm64-dmg
- Archive (.zip): https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/macos-arm64

### Windows

- Installer, x64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/windows-x64-setup
- Installer, ARM64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/windows-arm64-setup
- Portable .exe, x64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/windows-x64-portable
- Portable .exe, ARM64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/windows-arm64-portable

### Linux

- AppImage, x64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-x64-appimage
- AppImage, ARM64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-arm64-appimage
- .deb (Debian, Ubuntu), x64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-x64-deb
- .deb (Debian, Ubuntu), ARM64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-arm64-deb
- .rpm (Fedora, RHEL), x64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-x64-rpm
- .rpm (Fedora, RHEL), ARM64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-arm64-rpm
- .tar.gz, x64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-x64
- .tar.gz, ARM64: https://github.com/zhong228/release/jianji/desktop/%RELEASE_CHANNEL%/linux-arm64

### Install from a terminal

Installs the app and the `jianji` CLI, checked against the release's SHA-256 checksums:

- macOS, Linux: `curl -fsSL https://github.com/zhong228/release/jianji/cli/%RELEASE_CHANNEL%/install-sh | sh`
- Windows PowerShell: `irm https://github.com/zhong228/release/jianji/cli/%RELEASE_CHANNEL%/install-ps1 | iex`

## Guides & Pages

- Home: %SITE_URL%/
<!--app-->
- Browser app: %SITE_URL%/app/
<!--/app-->
- Complete feature hub: %SITE_URL%/features/
- In-place PDF editing: %SITE_URL%/edit-pdf/
- Permanent PDF redaction: %SITE_URL%/redact-pdf/
- Offline on-device OCR: %SITE_URL%/ocr-pdf/
- Headless CLI & MCP server: %SITE_URL%/cli-mcp/
- Local-first security architecture: %SITE_URL%/security/
- Privacy policy: %SITE_URL%/privacy/

## Machine-Readable & Source

- LLM index (`llms.txt`): %SITE_URL%/llms.txt
- Full reference (`llms-full.txt`): %SITE_URL%/llms-full.txt
- XML sitemap: %SITE_URL%/sitemap.xml
- Source code: https://github.com/zhong228/jianji.PDF
- 简极Office: https://github.com/zhong228
