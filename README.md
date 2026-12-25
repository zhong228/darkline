# 简极Office

A free, native Office suite built in Rust on [Rune](https://github.com/zhong228/rune): PDF reading/editing/OCR/signatures plus Word and Excel editing. Everything the PDF engine does is also a command (`jianji`), for scripts and agents. No AI features.

## 文档与表格编辑器（ONLYOFFICE）
Word / Excel / PPT 编辑能力基于 [ONLYOFFICE](https://www.onlyoffice.com/) 的离线静态产物（`web-apps`、`sdkjs`、`x2t.wasm`），通过本机回环 HTTP 与内嵌 WebView2 集成，文档全程留在本机。依据 ONLYOFFICE 的 **AGPL-3.0** 及其附加条款：本软件以 AGPL-3.0 分发，保留 ONLYOFFICE 的原始版权、许可与商标声明，不去除其署名与 Logo；详见 `LICENSE-AGPL-3.0.txt` 与内置离线包根目录的 `LICENSE.txt`。Windows 安装包另附微软固定版 WebView2 Runtime，遵循其随附许可。

## Build

Rust comes from `rust-toolchain.toml`; use rustup's `cargo`. On Linux, linking needs `libxkbcommon-dev` (and X11 needs `libxkbcommon-x11-0` at run time).

```sh
cargo build --release
scripts/fetch-corpus.sh   # optional: test PDFs into corpus/
```

With [Nix](https://nixos.org) (flakes), `nix build` makes the app and the CLI, `nix build .#cli` the CLI alone, and `nix develop` opens a shell with the toolchain.

## Run

```sh
target/release/reader-desktop file.pdf other.pdf   # the app; READER_GPU=0 draws with CPU tiles
target/release/jianji info file.pdf --json      # the CLI; jianji --help lists every command
target/release/jianji sign file.pdf --cert signer.p12 --password-stdin -o signed.pdf
target/release/jianji verify signed.pdf --json  # checks signer trust against local system roots
nix run . -- file.pdf                             # the app, built by Nix
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.
