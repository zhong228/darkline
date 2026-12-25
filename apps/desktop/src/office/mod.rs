//! Embedded ONLYOFFICE offline editor (AGPLv3) hosted by a loopback HTTP server.
//!
//! The PDF reader's own canvas is Rune/Direct2D; the Office editors run in a
//! WebView2 window loading ONLYOFFICE's static bundle (`web-apps`, `sdkjs`,
//! `x2t.wasm`) served from 127.0.0.1 on an ephemeral port. Files are injected as
//! base64 buffers and saved back via `onlyoffice-saved` file streams, so no
//! document bytes ever leave the machine.

mod http;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use base64::Engine;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::EventLoopBuilderExtWindows;
use tao::window::WindowBuilder;
use wry::{WebViewBuilder, WebContext, WebViewBuilderExtWindows, http::Request};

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
        match self { Kind::Doc => "docx", Kind::Sheet => "xlsx" }
    }
    fn blank(self) -> &'static str {
        match self { Kind::Doc => "blank/blank.docx", Kind::Sheet => "blank/blank.xlsx" }
    }
}

pub struct Handle {
    pub tx: Sender<()>,
}

fn diag(msg: &str) {
    use std::io::Write;
    if std::env::var_os("JIANJI_OFFICE_DIAG").is_none() { return; }
    let path = std::env::temp_dir().join("jianji-office-diag.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", msg);
    }
}

/// Use a bundled fixed-version WebView2 runtime when present, so the editors work
/// even if the system evergreen runtime is damaged or not installed.
/// Called once at process startup, before any threads exist (env::set_var is UB
/// in a multithreaded process).
pub fn prepare() {
    let candidates = [
        std::env::var_os("JIANJI_WEBVIEW2_DIR").map(PathBuf::from),
        std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("webview2"))),
        office_root().map(|r| r.join("webview2")),
    ];
    for dir in candidates.into_iter().flatten() {
        if dir.join("msedgewebview2.exe").exists() {
            // Win32 SetEnvironmentVariableW is safe to call after threads start;
            // Rust's env::set_var mutates the CRT environment and is UB here.
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
            }
            let name: Vec<u16> = "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER\0".encode_utf16().collect();
            let value: Vec<u16> = dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
            unsafe { SetEnvironmentVariableW(name.as_ptr(), value.as_ptr()); }
            diag(&format!("fixed webview2 runtime: {}", dir.display()));
            return;
        }
    }
}

fn office_root() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("JIANJI_OFFICE_WEB") {
        let path = PathBuf::from(p);
        if path.join("onlyoffice.html").exists() { return Some(path); }
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join("onlyoffice");
    if beside.join("onlyoffice.html").exists() { Some(beside) } else { None }
}

fn save_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let dir = PathBuf::from(home).join("Documents").join("简极Office");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn save_stream(kind: Kind, raw: &str) -> Result<PathBuf, String> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let b64 = v.get("bufferB64").and_then(|x| x.as_str()).unwrap_or("");
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
    let name = v.get("fileName").and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            format!("简极Office-{}-{stamp}.{}", kind.label(), kind.ext())
        });
    let name = Path::new(&name).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name);
    let dir = save_dir().ok_or_else(|| "无法定位文档保存目录".to_string())?;
    let path = dir.join(name);
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Open an embedded ONLYOFFICE Word or Excel editor window.
pub fn open(kind: Kind) -> Option<Handle> {
    diag("open enter");
    let root = office_root()?;
    diag(&format!("root={}", root.display()));
    let server = http::serve(root.clone())?;
    diag("server ready");
    let port = server.port;
    let template = fs::read(root.join(kind.blank())).ok()?;
    diag(&format!("template {} bytes", template.len()));
    let b64 = base64::engine::general_purpose::STANDARD.encode(&template);
    let title = format!("简极Office · {}（基于 ONLYOFFICE）", kind.label());
    let init = format!(
        "window.__officeTemplate = {}; {}",
        serde_json::json!({ "b64": b64, "title": format!("未命名{}.{}", kind.label(), kind.ext()), "fileType": kind.ext() }),
        include_str!("../../assets/office/onlyoffice-bridge.js")
    );
    let (tx, _rx) = std::sync::mpsc::channel::<()>();
    diag(&format!("open kind={kind:?} root={} port={port}", root.display()));

    std::thread::Builder::new()
        .name(format!("office-{kind:?}"))
        .spawn(move || {
            // WebView2's COM objects are !Send, so the whole window lives on its own UI thread.
            let event_loop = EventLoopBuilder::new().with_any_thread(true).build();
            let window = match WindowBuilder::new()
                .with_title(title.clone())
                .with_inner_size(LogicalSize::new(1360, 880))
                .build(&event_loop)
            {
                Ok(w) => w,
                Err(e) => { diag(&format!("window failed: {e}")); return; }
            };
            let _server = server;
            let mut ctx = WebContext::new(Some(std::env::temp_dir().join("jianji-office-webview2")));
            let webview = WebViewBuilder::new_with_web_context(&mut ctx)
                .with_additional_browser_args(
                    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Vulkan,UseSkiaRenderer --disable-gpu --disable-gpu-compositing"
                )
                .with_initialization_script(init)
                .with_url(format!("http://127.0.0.1:{port}/host.html"))
                .with_ipc_handler(move |req: Request<String>| {
                    let body = req.body();
                    diag(&format!("ipc {}", &body[..body.len().min(160)]));
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body)
                        && let Some(t) = v.get("type").and_then(|x| x.as_str())
                        && (t == "onlyoffice-saved" || t == "onlyoffice-saveas")
                        && v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false)
                    {
                        match save_stream(kind, body) {
                            Ok(path) => diag(&format!("saved {}", path.display())),
                            Err(e) => diag(&format!("save failed: {e}")),
                        }
                    }
                })
                .build(&window);
            match webview {
                Ok(_wv) => diag("webview built"),
                Err(e) => { diag(&format!("webview build failed: {e}")); return; }
            }
            event_loop.run(move |event, _, control_flow| {
                *control_flow = ControlFlow::Wait;
                if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
                    *control_flow = ControlFlow::Exit;
                }
            });
        })
        .ok()?;
    Some(Handle { tx })
}
