//! Embedded WebView2 host for the Word / Excel editors.
//!
//! The PDF reader's own canvas is Rune/Direct2D; mixing Chromium's HWND into it would
//! break focus and paint ordering. Instead each Office editor gets its own top-level
//! WebView2 window on a dedicated UI thread, loading local HTML/JS bundles embedded in
//! this binary (Tiptap/Umo for Word, x-data-spreadsheet for Excel). The WebView talks
//! back through `window.ipc.postMessage`, which writes the edited file to disk.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use url::Url;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};
use wry::{WebView, WebViewBuilder, dpi::LogicalSize, http::Request};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Doc,
    Sheet,
}

impl Kind {
    fn label(self) -> &'static str {
        match self { Kind::Doc => "文档", Kind::Sheet => "表格" }
    }
    fn ext(self) -> &'static str {
        match self { Kind::Doc => "html", Kind::Sheet => "xlsx" }
    }
}

const DOC_HTML: &str = include_str!("../../assets/office/doc.html");
const DOC_JS: &[u8] = include_bytes!("../../assets/office/doc.bundle.js");
const DOC_CSS: &[u8] = include_bytes!("../../assets/office/doc.bundle.css");
const SHEET_HTML: &str = include_str!("../../assets/office/sheet.html");
const SHEET_JS: &[u8] = include_bytes!("../../assets/office/sheet.bundle.js");
const VENDOR_JS: &[u8] = include_bytes!("../../assets/office/vendor/xspreadsheet.js");
const VENDOR_CSS: &[u8] = include_bytes!("../../assets/office/vendor/xspreadsheet.css");
const VENDOR_LOCALE: &[u8] = include_bytes!("../../assets/office/vendor/zh-cn.js");
const VENDOR_SVG: &[u8] = include_bytes!("../../assets/office/vendor/58eaeb4e52248a5c75936c6f4c33a370.svg");

pub struct Handle {
    pub tx: Sender<()>,
}

fn assets_dir() -> Option<PathBuf> {
    let dir = std::env::temp_dir().join("jianji-office-web-v1");
    if dir.join("doc.html").exists() && dir.join("sheet.html").exists() {
        return Some(dir);
    }
    fs::create_dir_all(dir.join("vendor")).ok()?;
    fs::write(dir.join("doc.html"), DOC_HTML).ok()?;
    fs::write(dir.join("doc.bundle.js"), DOC_JS).ok()?;
    fs::write(dir.join("doc.bundle.css"), DOC_CSS).ok()?;
    fs::write(dir.join("sheet.html"), SHEET_HTML).ok()?;
    fs::write(dir.join("sheet.bundle.js"), SHEET_JS).ok()?;
    fs::write(dir.join("vendor/xspreadsheet.js"), VENDOR_JS).ok()?;
    fs::write(dir.join("vendor/xspreadsheet.css"), VENDOR_CSS).ok()?;
    fs::write(dir.join("vendor/zh-cn.js"), VENDOR_LOCALE).ok()?;
    fs::write(dir.join("vendor/58eaeb4e52248a5c75936c6f4c33a370.svg"), VENDOR_SVG).ok()?;
    Some(dir)
}

fn save_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let dir = PathBuf::from(home).join("Documents").join("简极Office");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn save_payload(kind: Kind, raw: &str) -> Result<PathBuf, String> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let dir = save_dir().ok_or_else(|| "无法定位文档保存目录".to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = format!("简极Office-{}-{stamp}.{}", kind.label(), kind.ext());
    let path = dir.join(name);
    match kind {
        Kind::Doc => {
            let html = v.get("html").and_then(|x| x.as_str()).unwrap_or("");
            fs::write(&path, format!("<!doctype html><html lang=\"zh-CN\"><meta charset=\"utf-8\"><title>简极Office 文档</title><body>{html}</body></html>"))
                .map_err(|e| e.to_string())?;
        }
        Kind::Sheet => {
            let b64 = v.get("base64").and_then(|x| x.as_str()).unwrap_or("");
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
            fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(path)
}

struct EditorApp {
    kind: Kind,
    title: String,
    url: Url,
    window: Option<Window>,
    webview: Option<WebView>,
}

impl ApplicationHandler for EditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let attrs = WindowAttributes::default()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(1280.0, 840.0));
        let Ok(window) = event_loop.create_window(attrs) else { return; };
        let kind = self.kind;
        let webview = WebViewBuilder::new()
            .with_url(self.url.as_str())
            .with_ipc_handler(move |req: Request<String>| {
                if let Ok(path) = save_payload(kind, req.body()) {
                    let _ = fs::write(
                        std::env::temp_dir().join("jianji-office-last-saved.txt"),
                        path.to_string_lossy().as_bytes(),
                    );
                }
            })
            .build(&window);
        match webview {
            Ok(wv) => { self.webview = Some(wv); self.window = Some(window); }
            Err(e) => tracing::error!("office webview: {e}"),
        }
    }
    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}
}

/// Open an embedded Word or Excel editor window.
pub fn open(kind: Kind) -> Option<Handle> {
    let dir = assets_dir()?;
    let page = dir.join(if kind == Kind::Doc { "doc.html" } else { "sheet.html" });
    let url = Url::from_file_path(&page).ok()?;
    let (tx, _rx) = std::sync::mpsc::channel::<()>();
    let title = format!("简极Office · {}", kind.label());

    std::thread::Builder::new()
        .name(format!("office-{kind:?}"))
        .spawn(move || {
            // WebView2's COM objects are !Send, so construct the app on its own UI thread.
            let mut app = EditorApp { kind, title, url, window: None, webview: None };
            if let Ok(event_loop) = EventLoop::new()
                && let Err(e) = event_loop.run_app(&mut app)
            {
                tracing::error!("office event loop: {e}");
            }
        })
        .ok()?;
    Some(Handle { tx })
}
